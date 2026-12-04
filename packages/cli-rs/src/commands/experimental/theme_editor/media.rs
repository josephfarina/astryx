//! Port of the auto media surface's side (`autoMediaPart`, `autoMediaSide`,
//! `mediaSurfaceSides`, `settleMediaSides` in `_settings.mjs`): the side
//! Core's `MediaTheme mode="auto"` takes inside a part, which a static
//! render cannot measure.

use super::context::Ctx;
use super::css_color::{alpha_of, composite_over, parse_color, ratio, Rgb};
use super::err::R;
use super::jsr;
use super::types::ThemeData;
use indexmap::IndexMap;

/// part -> condition -> mode -> side (`off`, `light` or `dark`).
pub type Sides = IndexMap<String, IndexMap<String, IndexMap<String, &'static str>>>;

/// `autoMediaPart(ctx, part)`.
pub fn auto_media_part(ctx: &Ctx, part: &str) -> bool {
    super::jsv::truthy(ctx.c.map.get(part).and_then(|p| p.get("media")))
        && ctx.c.part_reads(part, Some("background")).iter().any(|r| jsr::test("^--color-background-(error-)?inverted$", "", &r.token))
}

/// `autoMediaSide(fill, tokens, {mode, error})`.
pub fn auto_media_side(fill: Option<&str>, tokens: &IndexMap<String, String>, mode: &str, error: bool) -> &'static str {
    let tok = |k: &str| tokens.get(k).cloned().unwrap_or_default();
    let page = parse_color(&tok("--color-background-body"));
    let opaque = |v: &str| -> Option<Rgb> {
        let c = parse_color(v)?;
        let a = alpha_of(v);
        if a >= 1.0 {
            return Some(c);
        }
        page.map(|p| composite_over(&c, a, &p))
    };
    let pick = |back: &Rgb, ambient: bool| -> Option<&'static str> {
        let on_dark = opaque(&tok("--color-on-dark"))?;
        let on_light = opaque(&tok("--color-on-light"))?;
        let text = if ambient { opaque(&tok("--color-text-primary")) } else { None };
        if let Some(t) = text {
            if ratio(&t, back) >= 3.0 {
                return Some("off");
            }
        }
        Some(if ratio(&on_dark, back) >= ratio(&on_light, back) { "dark" } else { "light" })
    };
    let v = jsr::trim(fill.unwrap_or("")).to_string();
    let back = if !v.is_empty() && !jsr::test(r"gradient\(|url\(", "", &v) { opaque(&v) } else { None };
    if let Some(m) = back.and_then(|b| pick(&b, true)) {
        return m;
    }
    let surface = tok(if error { "--color-background-error-inverted" } else { "--color-background-inverted" });
    let from_tokens = match parse_color(&surface) {
        Some(s) if alpha_of(&surface) >= 1.0 => pick(&s, false),
        _ => None,
    };
    if let Some(t) = from_tokens.filter(|t| *t != "off") {
        return t;
    }
    if error || mode == "light" {
        "dark"
    } else {
        "light"
    }
}

/// `mediaSurfaceSides(ctx, slug, data)`.
pub fn media_surface_sides(ctx: &Ctx, slug: &str, data: &ThemeData) -> R<Sides> {
    let mut out = Sides::new();
    let parts: Vec<String> = ctx.c.map.keys().filter(|t| auto_media_part(ctx, t)).cloned().collect();
    if parts.is_empty() {
        return Ok(out);
    }
    let Ok(res) = super::resolved::resolved_tokens(ctx, slug) else { return Ok(out) };
    let fills: Vec<&super::types::Setting> = data
        .settings
        .iter()
        .filter(|x| x.str("source") == Some("property") && jsr::test("^background(-color|-image)?$", "", &super::names::kebab(x.str("thing").unwrap_or(""))) && !super::jsv::truthy(x.fields.get("state")) && super::jsv::truthy(x.fields.get("on")))
        .collect();
    let of_mode = |m: &str| if m == "dark" { &res.dark } else { &res.light };
    let color_of = |raw: &str, m: &str| -> Option<String> {
        let t = jsr::trim(raw).to_string();
        let side = match jsr::exec(r"^light-dark\((.*),\s*([^,]*)\)$", "", &t) {
            Some(g) => jsr::trim(g[if m == "dark" { 2 } else { 1 }].as_deref().unwrap_or("")).to_string(),
            None => t,
        };
        match jsr::exec(r"^var\(\s*(--[\w-]+)\s*\)$", "", &side) {
            Some(g) => of_mode(m).get(g[1].as_deref().unwrap_or("")).cloned(),
            None => Some(side),
        }
    };
    for t in &parts {
        let reads = ctx.c.part_reads(t, Some("background"));
        let types: Vec<String> = ctx.c.map.get(t).and_then(|p| p.get("attrs")).and_then(|a| a.get("type")).and_then(|x| x.as_array()).map(|a| a.iter().map(|x| super::jsv::string(Some(x))).collect()).unwrap_or_default();
        let mut all_types = vec![String::new()];
        all_types.extend(types);
        for ty in &all_types {
            for m in data.modes() {
                let cond = if ty.is_empty() { String::new() } else { format!("type={ty}") };
                let mut set = None;
                for y in fills.iter().rev() {
                    let ym = y.str("mode");
                    let yw = y.str("when");
                    if (ym.is_none() || ym == Some(m)) && (yw.is_none() || yw == Some(&format!("type:{ty}"))) && super::compile::parts_of(ctx, y)?.iter().any(|p| p == t) {
                        set = Some(*y);
                        break;
                    }
                }
                let read = reads.iter().find(|r| !cond.is_empty() && r.when.contains(&cond)).or_else(|| reads.iter().find(|r| r.when.iter().any(|w| w.is_empty())));
                let v = match set {
                    Some(y) => color_of(&super::jsv::string(y.fields.get("value")), m),
                    None => read.and_then(|r| of_mode(m).get(&r.token).cloned()),
                };
                let side = auto_media_side(v.as_deref(), of_mode(m), m, ty == "error");
                out.entry(t.clone()).or_default().entry(cond).or_default().insert(m.to_string(), side);
            }
        }
    }
    Ok(out)
}

/// `settleMediaSides(html, sides, mode)`.
pub fn settle_media_sides(html: &str, sides: &Sides, mode: &str) -> String {
    if sides.is_empty() {
        return html.to_string();
    }
    let names: Vec<&str> = sides.keys().map(|k| k.as_str()).collect();
    let re = format!(r#"class="(cs-light|cs-dark)"|(<[a-z]+\b[^>]*\bclass="astryx-(?:{})[ "][^>]*>)| data-astryx-media="(dark|light)""#, names.join("|"));
    let mut at = if mode == "system" { "light".to_string() } else { mode.to_string() };
    let mut part: Option<&IndexMap<String, IndexMap<String, &'static str>>> = None;
    let mut cond = String::new();
    jsr::replace_fn(&re, "g", html, |g| {
        let all = g[0].unwrap();
        if let Some(copy) = g[1] {
            at = if copy == "cs-dark" { "dark".into() } else { "light".into() };
            return all.to_string();
        }
        if let Some(tag) = g[2] {
            let name = jsr::exec(r#"class="astryx-([\w-]+)"#, "", tag).and_then(|m| m[1].clone()).unwrap_or_default();
            part = sides.get(&name);
            cond = jsr::exec(r#"\bdata-type="([\w-]+)""#, "", tag).and_then(|m| m[1].clone()).map(|t| format!("type={t}")).unwrap_or_default();
            return all.to_string();
        }
        let side = part.and_then(|p| p.get(&cond).or_else(|| p.get(""))).and_then(|x| x.get(&at)).copied();
        part = None;
        match side {
            Some("off") => String::new(),
            Some(s) => format!(r#" data-astryx-media="{s}""#),
            None => all.to_string(),
        }
    })
}

//! The button and badge styles' own pairs: `buttonStyleProblems` and
//! `badgeStyleProblems`.

use super::super::css_color::{alpha_of, parse_color, ratio, Rgb};
use super::super::jsr;
use super::super::types::{Resolved, Setting, ThemeData};
use super::*;

/// The worst ground for text over some grounds: the ground and the ratio.
fn worst_of(text0: &Rgb, text_alpha: f64, grounds: &[Rgb]) -> (Rgb, f64) {
    let mut v: Vec<(Rgb, f64)> = grounds.iter().map(|g| (*g, ratio(&over(text0, text_alpha, g), g))).collect();
    v.sort_by(|x, y| x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal));
    v[0]
}

pub fn button_style_problems(ctx: &Ctx, data: &ThemeData, res: &Resolved) -> Vec<ThemeProblem> {
    let mut at: Option<usize> = None;
    for (i, x) in data.settings.iter().enumerate() {
        if f(x, "source") == Some("dial") && f(x, "thing") == Some("buttons") && !has(x, "on") {
            at = Some(i);
        }
    }
    let Some(at) = at else { return vec![] };
    let style = &data.settings[at];
    let sv = value_of(style);
    if sv != "soft" && sv != "outline" {
        return vec![];
    }
    let modes = modes_of(data);
    let in_mode = |v: &str, m: &str| deep_in_mode(v, m, 4, false, |r| res_str(res, m, r));
    let (d_fill, d_color) = if super::super::jsv::string(style.fields.get("value")) == "soft" { ("var(--color-accent-muted)", "var(--color-text-accent)") } else { ("transparent", "var(--color-text-accent)") };
    let later = |thing: &str, m: &str| -> Option<&Setting> {
        let fits = |y: &Setting| f(y, "source") == Some("property") && jsr::test(thing, "", &super::super::jsv::string(y.fields.get("thing"))) && !has(y, "state") && (!has(y, "mode") || f(y, "mode") == Some(m)) && has(y, "on") && parts_of(ctx, y).iter().any(|q| q == "button");
        latest(data).find(|y| fits(y) && f(y, "when") == Some("variant:primary")).or_else(|| data.settings[at + 1..].iter().rev().find(|y| fits(y) && !has(y, "when")))
    };
    let mut out = vec![];
    for m in &modes {
        let m = m.as_str();
        let Some(page) = parse_color(&res_get(res, m, "--color-background-body").js()) else { continue };
        let fill_value = in_mode(&later("^background(-color)?$", m).map(value_of).unwrap_or_else(|| d_fill.into()), m);
        let text_value = in_mode(&later("^color$", m).map(value_of).unwrap_or_else(|| d_color.into()), m);
        if jsr::test(r"gradient\(|url\(", "", &format!("{fill_value}{text_value}")) {
            continue;
        }
        let surface = parse_color(res_get(res, m, "--color-background-surface").or_empty());
        let under: Vec<Rgb> = std::iter::once(page).chain(surface).collect();
        let f0 = parse_color(&fill_value);
        let a = if f0.is_some() { alpha_of(&fill_value) } else { 0.0 };
        let grounds: Vec<Rgb> = under.iter().map(|u| match f0 {
            Some(c) if a > 0.0 => over(&c, a, u),
            _ => *u,
        }).collect();
        let Some(fg0) = parse_color(&text_value) else { continue };
        let (wg, wr) = worst_of(&fg0, alpha_of(&text_value), &grounds);
        if wr >= 4.5 {
            continue;
        }
        let fg = over(&fg0, alpha_of(&text_value), &wg);
        out.push(ThemeProblem::new(
            format!("button-style|{sv}|{m}"),
            format!("text in button (variant primary, buttons {sv}) is {}:1 in {m} ({text_value} on {}); text needs 4.5:1", ratio_words(wr), if fill_value == "transparent" { "the page and surface".to_string() } else { fill_value.clone() }),
            Some(format!("{} set {} color '{}' --on button --when variant:primary{}", super::super::tables::P, data.name, nearest_reading(&fg, &grounds, 4.5), mode_flag(data, m))),
        ));
    }
    out
}

pub fn badge_style_problems(ctx: &Ctx, data: &ThemeData, res: &Resolved, base: &Value) -> Vec<ThemeProblem> {
    let Some(style) = latest(data).find(|x| f(x, "source") == Some("dial") && f(x, "thing") == Some("badges") && !has(x, "on")) else { return vec![] };
    if ctx.project.target("badge").is_none() {
        return vec![];
    }
    let modes = modes_of(data);
    let own = |thing: &str, variant: &str, m: &str| -> Option<&Setting> {
        let vw = format!("variant:{variant}");
        let rank = |x: &Setting| if has(x, "mode") { 2 } else if f(x, "when") == Some(vw.as_str()) { 1 } else { 0 };
        let mut best: Option<&Setting> = None;
        for x in latest(data) {
            let ok = f(x, "source") == Some("property") && jsr::test(thing, "", &super::super::names::kebab(&super::super::jsv::string(x.fields.get("thing")))) && !has(x, "state") && (!has(x, "mode") || f(x, "mode") == Some(m)) && has(x, "on") && parts_of(ctx, x).iter().any(|q| q == "badge");
            let when_ok = match x.fields.get("when") {
                None | Some(Value::Null) => true,
                Some(_) => f(x, "when") == Some(vw.as_str()),
            };
            if ok && when_ok && best.map(|b| rank(x) > rank(b)).unwrap_or(true) {
                best = Some(x);
            }
        }
        best
    };
    let in_mode = |v: &str, m: &str| -> String {
        let mut x = jsr::trim(v).to_string();
        for _ in 0..6 {
            if let Some(g) = jsr::exec(r"^light-dark\((.*)\)$", "is", &x) {
                let halves = super::super::css_color::split_top(g[1].as_deref().unwrap_or(""), ',');
                if halves.len() == 2 {
                    x = jsr::trim(&halves[if m == "light" { 0 } else { 1 }]).to_string();
                }
            }
            let Some(r) = jsr::exec(r"^var\(\s*(--[\w-]+)\s*(?:,\s*(.*))?\)$", "s", &x) else { break };
            let name = r[1].clone().unwrap();
            let fallback = r[2].clone();
            x = jsr::trim(&if name.starts_with("--_") { fallback.unwrap_or_default() } else { res_str(res, m, &name).or(fallback).unwrap_or_default() }).to_string();
        }
        x
    };
    let sv = value_of(style);
    let mut out = vec![];
    for (variant, look) in badge_looks(&sv, Some(base)) {
        for m in &modes {
            let m = m.as_str();
            let own_text = own("^color$", &variant, m);
            let Some(page) = parse_color(&in_mode("var(--color-background-body)", m)) else { continue };
            let surface = parse_color(&in_mode("var(--color-background-surface)", m));
            let fill_raw = own("^background(-color)?$", &variant, m).and_then(|x| match x.fields.get("value") {
                None | Some(Value::Null) => None,
                Some(v) => Some(super::super::jsv::string(Some(v))),
            });
            let fill_value = in_mode(&fill_raw.unwrap_or_else(|| look.get("backgroundColor").cloned().unwrap_or_else(|| "undefined".into())), m);
            let text_raw = own_text.and_then(|x| match x.fields.get("value") {
                None | Some(Value::Null) => None,
                Some(v) => Some(super::super::jsv::string(Some(v))),
            });
            let text_value = in_mode(&text_raw.unwrap_or_else(|| look.get("color").cloned().unwrap_or_else(|| "undefined".into())), m);
            if jsr::test(r"gradient\(|url\(", "", &format!("{fill_value}{text_value}")) {
                continue;
            }
            let fill = if fill_value.is_empty() { None } else { parse_color(&fill_value) };
            let a = if fill.is_some() { alpha_of(&fill_value) } else { 0.0 };
            let mut base_grounds = vec![page];
            if a < 1.0 {
                base_grounds.extend(surface);
            }
            let grounds: Vec<Rgb> = base_grounds.iter().map(|u| match fill {
                Some(c) if a > 0.0 => over(&c, a, u),
                _ => *u,
            }).collect();
            let Some(text0) = parse_color(&text_value) else { continue };
            let (wg, wr) = worst_of(&text0, alpha_of(&text_value), &grounds);
            if wr >= 4.5 {
                continue;
            }
            let text = over(&text0, alpha_of(&text_value), &wg);
            out.push(ThemeProblem::new(
                format!("badge-style|{sv}|{variant}|{m}"),
                format!("text in badge (variant {variant}, badges {sv}) is {}:1 in {m}; text needs 4.5:1", ratio_words(wr)),
                Some(format!("{} set {} color '{}' --on badge --when variant:{variant}{}", super::super::tables::P, data.name, nearest_reading(&text, &grounds, 4.5), mode_flag(data, m))),
            ));
        }
    }
    out
}

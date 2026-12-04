//! Fonts (`_settings.mjs`): the family and fallbacks a font value means
//! (`fontOf`), a family's name as CSS reads it, and the fallbacks an
//! installed Fontsource package's kind gives.

use super::js::*;
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::jsr;

/// A font value read (`{family, fallbacks, pkg}`).
#[derive(Clone, Debug)]
pub struct Font {
    pub family: String,
    pub fallbacks: String,
    pub pkg: Option<String>,
}

fn unquote(x: &str) -> String {
    jsr::replace(r#"^["']|["']$"#, "g", x, "")
}

/// `FONTS[value]`: family and fallbacks.
pub fn preset(value: &str) -> Option<(String, String)> {
    let f = table("fonts").get(value)?;
    Some((js_str(f.get(0)), js_str(f.get(1))))
}

/// `OPEN_FONTS[value]`.
pub fn open_font(value: &str) -> Option<Font> {
    let f = table("openFonts").get(value)?;
    Some(Font { family: js_str(f.get("family")), fallbacks: js_str(f.get("fallbacks")), pkg: f.get("pkg").and_then(|p| p.as_str()).map(String::from) })
}

/// `OPEN_FONTS`, in table order.
pub fn open_fonts() -> Vec<Font> {
    table("openFonts").as_object().unwrap().keys().filter_map(|k| open_font(k)).collect()
}

/// `fontOf(value)`.
pub fn font_of(value: &str) -> Font {
    if let Some((family, fallbacks)) = preset(value) {
        return Font { family, fallbacks, pkg: if value == "rounded" { open_font("nunito").and_then(|f| f.pkg) } else { None } };
    }
    if let Some(f) = open_font(value) {
        return f;
    }
    let v = jsr::trim(value);
    let pkg_of = |family: &str| -> Option<String> {
        open_fonts().into_iter().find(|f| f.family.replace('"', "").to_lowercase() == jsr::replace(r#"["']"#, "g", family, "").to_lowercase()).and_then(|f| f.pkg)
    };
    let without = |family: &str, list: &[String]| -> String { list.iter().filter(|x| unquote(x).to_lowercase() != family.to_lowercase()).map(|x| css_family(&unquote(x), true)).collect::<Vec<_>>().join(", ") };
    let parts: Vec<String> = v.split(',').map(|x| jsr::trim(x).to_string()).filter(|x| !x.is_empty()).collect();
    let family = jsr::trim(&family_spaces(&unquote(parts.first().map(|s| s.as_str()).unwrap_or(v)))).to_string();
    Font {
        family: css_family(&family, false),
        fallbacks: if parts.len() > 1 { without(&family, &parts[1..]) } else { without(&family, &alone_fallbacks(&family)) },
        pkg: pkg_of(&family),
    }
}

/// `aloneFallbacks(family)`.
pub fn alone_fallbacks(family: &str) -> Vec<String> {
    let mut first: Vec<String> = crate::commands::theme_build::fonts::system_font_successor(family).map(|s| vec![format!("\"{s}\"")]).unwrap_or_default();
    match family_kind(family) {
        "mono" => first.extend(["ui-monospace".to_string(), "monospace".to_string()]),
        "serif" => first.extend(["Georgia".to_string(), "serif".to_string()]),
        _ => first.extend(["system-ui".to_string(), "sans-serif".to_string()]),
    }
    first
}

/// `familyKind(family)`.
pub fn family_kind(family: &str) -> &'static str {
    if jsr::test(r"\b(mono|code)\b", "i", family) {
        return "mono";
    }
    if jsr::test("serif", "i", family) && !jsr::test("sans", "i", family) {
        return "serif";
    }
    "sans"
}

/// `unquoteFamily(family)`.
pub fn unquote_family(family: &str) -> String {
    unquote(family)
}

/// `fontsourcePackageOf(family)`.
pub fn fontsource_package_of(family: &str) -> Option<String> {
    let name = crate::commands::doctor::fonts::css_unescape(&jsr::replace(r#"["']"#, "g", family, ""));
    let name = jsr::trim(&name).to_string();
    if let Some(open) = open_fonts().into_iter().find(|f| jsr::trim(&jsr::replace(r#"["']"#, "g", &f.family, "")).to_lowercase() == name.to_lowercase()) {
        return open.pkg;
    }
    let slug = |n: &str| jsr::replace(r"^-+|-+$", "g", &jsr::replace(r"[^a-z0-9]+", "g", &n.to_lowercase(), "-"), "");
    let variable = jsr::exec(r"^(.+?)\s+variable$", "i", &name);
    let base = slug(match &variable {
        Some(m) => m[1].as_deref().unwrap(),
        None => &name,
    });
    if base.is_empty() {
        return None;
    }
    Some(if variable.is_some() { format!("@fontsource-variable/{base}") } else { format!("@fontsource/{base}") })
}

/// `installedKindFallbacks(ctx, family)`.
pub fn installed_kind_fallbacks(ctx: &Ctx, family: &str) -> Option<String> {
    let pkg = fontsource_package_of(family)?;
    let file = match crate::js::resolve::resolve(&pkg, &ctx.project.cwd.join("package.json"), crate::js::resolve::Mode::Cjs) {
        Ok(crate::js::resolve::Resolved::File(f)) => f,
        _ => return None,
    };
    let text = std::fs::read_to_string(file.parent()?.join("metadata.json")).ok()?;
    let meta: serde_json::Value = serde_json::from_str(&text).ok()?;
    match meta.get("category").and_then(|c| c.as_str()) {
        Some("serif") => Some("Georgia, serif".into()),
        Some("monospace") => Some("ui-monospace, monospace".into()),
        _ => None,
    }
}

/// `familySpaces(v)`.
pub fn family_spaces(v: &str) -> String {
    let v = jsr::replace(r"[\u200B-\u200D\u2060\uFEFF]", "g", v, "");
    jsr::replace(r"[\s\u00A0\u1680\u2000-\u200A\u202F\u205F\u3000]+", "g", &v, " ")
}

/// `cssFamily(name, spaced)`.
pub fn css_family(name: &str, spaced: bool) -> String {
    let name = family_spaces(name);
    let t = jsr::trim(&name).to_string();
    let words = jsr::split(r"\s+", "", &t);
    let ident = |w: &str| jsr::test(r"^-?(?:[A-Za-z_]|[\u0080-\uffff])(?:[\w-]|[\u0080-\uffff])*$", "", w) && !w.starts_with("--");
    if words.iter().all(|w| ident(w)) {
        return t;
    }
    if words.len() > 1 && !spaced && !jsr::test(r#"["\\]"#, "", &name) {
        return t;
    }
    format!("\"{}\"", jsr::replace(r#"["\\]"#, "g", &t, "\\$&"))
}

/// `fontKey(family)`.
pub fn font_key(family: &str) -> String {
    crate::commands::doctor::fonts::font_key(family)
}

//! `api/theme/build/font-warning.mjs`: fonts a theme names but does not load.

use crate::json::Value;

const GENERIC: [&str; 18] = [
    "serif", "sans-serif", "monospace", "cursive", "fantasy", "system-ui", "math", "emoji", "fangsong", "ui-serif",
    "ui-sans-serif", "ui-monospace", "ui-rounded", "inherit", "initial", "unset", "revert", "revert-layer",
];

/// `SYSTEM_FAMILIES`: every family a system ships (`SYSTEM_FONTS_BY_PLATFORM`)
/// and Apple's interface faces by each of their names, lower case, from the
/// editor tables `scripts/gen-editor-tables.mjs` generates from this module.
fn system_families() -> &'static [String] {
    static LIST: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        crate::commands::experimental::theme_editor::tables::data()["systemFamilies"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default()
    })
}

fn regex(p: &str) -> regress::Regex {
    regress::Regex::new(p).expect("regex")
}

fn split_families(value: &str) -> Vec<String> {
    let vars = regex(r"var\([^()]*(?:\([^()]*\)[^()]*)*\)");
    let mut without = String::new();
    let mut last = 0;
    for m in vars.find_iter(value) {
        without.push_str(&value[last..m.start()]);
        last = m.end();
    }
    without.push_str(&value[last..]);
    let seg = regex(r#""[^"]*"|'[^']*'|[^,"'\s][^,]*"#);
    let ws = regex(r"\s+");
    let mut out = Vec::new();
    for m in seg.find_iter(&without) {
        let mut name = without[m.range()].trim_matches(crate::cli::format::js_ws).to_string();
        if name.is_empty() {
            continue;
        }
        let quoted = name.len() >= 2
            && ((name.starts_with('"') && name.ends_with('"')) || (name.starts_with('\'') && name.ends_with('\'')));
        if quoted {
            let inner: Vec<char> = name.chars().collect();
            name = inner[1..inner.len() - 1].iter().collect();
        }
        // The name as CSS reads it (`Gill\ Sans` is Gill Sans).
        let trimmed = crate::commands::doctor::fonts::css_unescape(&name).trim_matches(crate::cli::format::js_ws).to_string();
        let mut collapsed = String::new();
        let mut last = 0;
        for m in ws.find_iter(&trimmed) {
            collapsed.push_str(&trimmed[last..m.start()]);
            collapsed.push(' ');
            last = m.end();
        }
        collapsed.push_str(&trimmed[last..]);
        if collapsed.is_empty() || (!quoted && (collapsed.contains('(') || collapsed.contains(')'))) {
            continue;
        }
        out.push(collapsed);
    }
    out
}

/// `text.split(/\s+/)`.
fn split_ws(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut last = 0;
    for m in regex(r"\s+").find_iter(text) {
        out.push(&text[last..m.start()]);
        last = m.end();
    }
    out.push(&text[last..]);
    out
}

/// `APPLE_FACE_GENERICS`: Apple's interface faces, by lowercase name, with
/// the generic family that reaches each.
const APPLE_FACE_GENERICS: [(&str, &str); 10] = [
    ("sf pro", "system-ui"),
    ("sf pro text", "system-ui"),
    ("sf pro display", "system-ui"),
    ("sf pro rounded", "ui-rounded"),
    ("sf compact", "system-ui"),
    ("sf compact text", "system-ui"),
    ("sf compact display", "system-ui"),
    ("sf compact rounded", "ui-rounded"),
    ("sf mono", "ui-monospace"),
    ("new york", "ui-serif"),
];

/// `APPLE_FACE_ALIASES`: other names of those faces.
const APPLE_FACE_ALIASES: [(&str, &str); 1] = [("sfmono-regular", "sf mono")];

/// `appleFaceGeneric(family)`: the generic family that reaches one of
/// Apple's interface faces, by any of its names.
pub fn apple_face_generic(family: &str) -> Option<&'static str> {
    let trimmed = family.trim_matches(crate::cli::format::js_ws);
    let mut name = String::new();
    let mut last = 0;
    for m in regex(r"\s+").find_iter(trimmed) {
        name.push_str(&trimmed[last..m.start()]);
        name.push(' ');
        last = m.end();
    }
    name.push_str(&trimmed[last..]);
    let name = name.to_lowercase();
    let key = APPLE_FACE_ALIASES.iter().find(|(a, _)| *a == name).map(|(_, k)| k.to_string()).unwrap_or(name);
    APPLE_FACE_GENERICS.iter().find(|(f, _)| *f == key).map(|(_, g)| *g)
}

/// `hasGenericFamily(value)`: whether a font-family value names a generic
/// family (or a CSS-wide keyword).
pub fn has_generic_family(value: &str) -> bool {
    split_families(value).iter().any(|f| GENERIC.contains(&f.to_lowercase().as_str()))
}

/// `namedFontFamilies(value)`: the families a CSS font-family value names,
/// without generics, CSS-wide keywords or `var()` references.
pub fn named_font_families(value: &str) -> Vec<String> {
    split_families(value).into_iter().filter(|f| !GENERIC.contains(&f.to_lowercase().as_str())).collect()
}

/// `fontShorthandFamilyList(value)`: the family list of a CSS `font`
/// shorthand, what follows its size (and line height); empty for a system
/// font keyword or a value with no size.
pub fn font_shorthand_family_list(value: &str) -> String {
    let size = regress::Regex::with_flags(
        r"(?<=^|\s)(?:[+-]?(?:\d+\.?\d*|\.\d+)(?:[a-z]+|%)|xx-small|x-small|small|medium|large|x-large|xx-large|xxx-large|larger|smaller|(?:calc|clamp|min|max|var)\([^)]*\))(?:\s*\/\s*\S+)?\s+(?=\S)",
        "i",
    )
    .expect("regex");
    match size.find(value) {
        Some(m) => value[m.end()..].to_string(),
        None => String::new(),
    }
}

/// `fontShorthandWeight(value)`: the weight a CSS `font` shorthand gives
/// before its size, or none.
pub fn font_shorthand_weight(value: &str) -> Option<String> {
    let family = font_shorthand_family_list(value);
    if family.is_empty() {
        return None;
    }
    let head = &value[..value.len() - family.len()];
    let number = regex(r"^\d+(\.\d+)?$");
    for word in split_ws(head) {
        let lower = word.to_lowercase();
        if ["normal", "bold", "bolder", "lighter"].contains(&lower.as_str()) {
            return Some(lower);
        }
        if number.find(word).is_some() {
            let n: f64 = word.parse().unwrap_or(f64::NAN);
            if (1.0..=1000.0).contains(&n) {
                return Some(word.to_string());
            }
        }
    }
    None
}

/// `fontShorthandStyle(value)`: italic or oblique, when a CSS `font`
/// shorthand gives it before its size.
pub fn font_shorthand_style(value: &str) -> Option<&'static str> {
    let family = font_shorthand_family_list(value);
    if family.is_empty() {
        return None;
    }
    let head = &value[..value.len() - family.len()];
    split_ws(head).into_iter().map(|w| w.to_lowercase()).find_map(|w| match w.as_str() {
        "italic" => Some("italic"),
        "oblique" => Some("oblique"),
        _ => None,
    })
}

/// `expandFontVars(value, lookup)`: the value with each `var(--x, ...)` it
/// reads replaced by each value `lookup` gives for `--x`; a var() with none
/// reads as nothing, its fallback included.
pub fn expand_font_vars(value: &str, lookup: &dyn Fn(&str) -> Vec<String>) -> Vec<String> {
    expand_font_vars_at(value, lookup, 0)
}

fn expand_font_vars_at(text: &str, lookup: &dyn Fn(&str) -> Vec<String>, depth: usize) -> Vec<String> {
    let Some(m) = regress::Regex::with_flags(r"var\(\s*--", "i").expect("regex").find(text) else { return vec![text.to_string()] };
    if depth > 8 {
        return vec![text.to_string()];
    }
    let at = m.start();
    let bytes = text.as_bytes();
    let mut level = 0i32;
    let mut end = None;
    for (i, b) in bytes.iter().enumerate().skip(at + 3) {
        if *b == b'(' {
            level += 1;
        } else if *b == b')' {
            level -= 1;
            if level == 0 {
                end = Some(i);
                break;
            }
        }
    }
    let Some(end) = end else { return vec![text.to_string()] };
    let inner = &text[at + 4..end];
    let name = match inner.find(',') {
        Some(c) => &inner[..c],
        None => inner,
    }
    .trim_matches(crate::cli::format::js_ws);
    let given = lookup(name);
    let choices = if given.is_empty() { vec![String::new()] } else { given };
    let mut out: Vec<String> = choices.iter().flat_map(|c| expand_font_vars_at(&format!("{}{c}{}", &text[..at], &text[end + 1..]), lookup, depth + 1)).collect();
    out.truncate(32);
    out
}

/// `collectUnloadedFonts(resolvedTheme)`.
pub fn collect_unloaded_fonts(theme: &Value) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut unloaded = Vec::new();
    let mut consider = |v: Option<&Value>| {
        let Some(Value::String(s)) = v else { return };
        for f in split_families(s) {
            let key = f.to_lowercase();
            if GENERIC.contains(&key.as_str()) || system_families().iter().any(|f| *f == key) {
                continue;
            }
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            unloaded.push(f);
        }
    };
    if let Some(Value::Object(tokens)) = theme.get("tokens") {
        for (k, v) in tokens {
            if k.starts_with("--font-family-") {
                consider(Some(v));
            }
        }
    }
    for part in ["body", "heading", "code"] {
        let t = theme.get("typography").and_then(|t| t.get(part));
        if let Some(t) = t {
            if super::build_impl::truthy(t.get("family")) {
                consider(t.get("family"));
                consider(t.get("fallbacks"));
            }
        }
    }
    fn walk(node: Option<&Value>, f: &mut dyn FnMut(Option<&Value>)) {
        match node {
            Some(Value::Object(m)) if !m.contains_key("__js") => {
                for (k, v) in m {
                    if k == "fontFamily" {
                        f(Some(v));
                    } else {
                        walk(Some(v), f);
                    }
                }
            }
            Some(Value::Array(a)) => {
                for (_, v) in a.iter().enumerate() {
                    walk(Some(v), f);
                }
            }
            _ => {}
        }
    }
    walk(theme.get("components"), &mut consider);
    unloaded
}

fn encode_uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn recipe(families: &[String], cwd: &str) -> String {
    let href = format!(
        "https://fonts.googleapis.com/css2?{}&display=swap",
        families.iter().map(|f| format!("family={}", encode_uri_component(f).replace("%20", "+"))).collect::<Vec<_>>().join("&")
    );
    let first = &families[0];
    let slug = first.to_lowercase().replace(' ', "-");
    let mut q = String::new();
    crate::json::quote(&mut q, first);
    format!(
        "  The built CSS only sets font-family; load these in your app, or every\n  browser quietly falls back.\n\n  Google Fonts (add :wght@... axes as your theme's weights require):\n\n    <link rel=\"preconnect\" href=\"https://fonts.googleapis.com\" />\n    <link rel=\"preconnect\" href=\"https://fonts.gstatic.com\" crossorigin />\n    <link rel=\"stylesheet\" href=\"{href}\" />\n\n  Self-hosted (repeat per family and weight):\n\n    @font-face {{\n      font-family: {q};\n      src: url('/fonts/{slug}.woff2') format('woff2');\n      font-display: swap;\n    }}\n\n  Recipe and fallback-stack guidance: {}\n",
        crate::cli::env::format_cli_command_at(std::path::Path::new(cwd), "docs typography")
    )
}

/// `formatFontLoadingHelp(themeName, families, recipe)`: `own_recipe` is the
/// caller's own way to load them, in place of the generic recipe.
pub fn font_loading_help(theme: &str, families: &[String], own_recipe: Option<&str>, cwd: &str) -> String {
    let named: Vec<String> = families.iter().map(|f| format!("\"{f}\"")).collect();
    let recipe = own_recipe.map(String::from).unwrap_or_else(|| recipe(families, cwd));
    format!("\n[note] Theme \"{theme}\" names fonts it does not load: {}\n{recipe}", named.join(", "))
}

/// `formatBatchFontLoadingHelp(entries, recipe)`.
pub fn batch_font_loading_help(entries: &[(String, Vec<String>)], own_recipe: Option<&str>, cwd: &str) -> String {
    let named: Vec<String> = entries.iter().map(|(f, t)| format!("  \"{f}\" ({})", t.join(", "))).collect();
    let fams: Vec<String> = entries.iter().map(|e| e.0.clone()).collect();
    let recipe = own_recipe.map(String::from).unwrap_or_else(|| recipe(&fams, cwd));
    format!("\n[note] The built themes name fonts they do not load:\n{}\n{recipe}", named.join("\n"))
}

/// `SYSTEM_FONT_ALIASES`: each system family that replaced an older name,
/// with those names (lower case).
pub const SYSTEM_FONT_ALIASES: [(&str, &[&str]); 1] = [("Microsoft Sans Serif", &["ms sans serif"])];

/// `systemFontSuccessor(family)`: the system family that replaced a
/// family's older name, as the system names it.
pub fn system_font_successor(family: &str) -> Option<&'static str> {
    let low = family.trim_matches(crate::discovery::paths::js_ws).to_lowercase();
    SYSTEM_FONT_ALIASES.iter().find(|(_, aliases)| aliases.contains(&low.as_str())).map(|(name, _)| *name)
}

//! Names and words as the editor reads them: theme names (`slugOk`,
//! `slugFor` and the readers of a name typed another way), the one typo
//! rule (`typoLimit`, `typoNear`, `typoOf`, `nearest`), the yes/no reader
//! and whether a word names a setting. Ports of `_settings.mjs` and
//! `_normal.mjs` helpers.

use super::jsr;
use super::tables;
use crate::text::levenshtein::levenshtein_within;

/// `windowsReserved(s)`.
pub fn windows_reserved(s: &str) -> bool {
    jsr::test(r"^(con|prn|aux|nul|com[0-9¹²³]|lpt[0-9¹²³])(\..*)?$", "i", s) || jsr::test(r"[<>:|?*\u0000-\u001f]", "", s) || s.contains('"') || jsr::test(r"[. ]$", "", s)
}

/// `slugOk(s)`.
pub fn slug_ok(s: &str) -> bool {
    jsr::len16(s) <= 64 && jsr::test(r"^[a-z][a-z0-9-]*$", "", s) && !windows_reserved(s)
}

/// `slugFor(name)`.
pub fn slug_for(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let t: String = jsr::trim(name).nfkd().collect();
    let t = jsr::replace(r"[\u0300-\u036f]", "g", &t, "");
    let t = t.to_lowercase();
    let t = jsr::replace(r"[^a-z0-9-]+", "g", &t, "-");
    let t = jsr::replace(r"^[^a-z]+", "", &t, "");
    let t = jsr::replace(r"-+$", "", &t, "");
    let t = jsr::slice16(&t, 0, 64);
    let t = if !t.is_empty() && windows_reserved(&t) { format!("{t}-theme") } else { t };
    if t.is_empty() {
        "my-theme".into()
    } else {
        t
    }
}

/// `kebab(s)`.
pub fn kebab(s: &str) -> String {
    jsr::replace(r"([a-z0-9])([A-Z])", "g", s, "$1-$2").to_lowercase()
}

/// `camel(s)`.
pub fn camel(s: &str) -> String {
    jsr::replace_fn(r"-+([a-z0-9])?", "g", s, |g| g[1].map(|c| c.to_uppercase()).unwrap_or_default())
}

/// `typoLimit(typed)`.
pub fn typo_limit(typed: &str) -> usize {
    let n = jsr::len16(jsr::trim(typed).trim_start_matches('-'));
    if n < 4 {
        0
    } else if n <= 5 {
        1
    } else {
        2
    }
}

/// `typoNear(typed, word)`.
pub fn typo_near(typed: &str, word: &str) -> bool {
    let t = jsr::trim(typed).to_lowercase();
    let limit = typo_limit(&t);
    levenshtein_within(&t, &jsr::trim(word).to_lowercase(), limit, true) <= limit
}

/// `typoOf(typed, word)`.
pub fn typo_of(typed: &str, word: &str) -> bool {
    let t = jsr::trim(typed).to_lowercase();
    let w = jsr::trim(word).to_lowercase();
    jsr::test(r"^[a-z][a-z-]{3,}$", "", &t) && jsr::test(r"^[a-z][a-z-]{3,}$", "", &w) && typo_near(&t, &w)
}

/// `booleanWord(word)` for a word typed (a string).
pub fn boolean_word(word: &str) -> Option<bool> {
    let w = jsr::trim(word).to_lowercase();
    const YES: [&str; 5] = ["true", "yes", "y", "on", "1"];
    const NO: [&str; 5] = ["false", "no", "n", "off", "0"];
    if YES.contains(&w.as_str()) {
        return Some(true);
    }
    if NO.contains(&w.as_str()) {
        return Some(false);
    }
    let mut read: Vec<bool> = Vec::new();
    for x in YES.iter().chain(NO.iter()) {
        if x.len() > 3 && typo_near(&w, x) {
            let yes = YES.contains(x);
            if !read.contains(&yes) {
                read.push(yes);
            }
        }
    }
    if read.len() == 1 {
        Some(read[0])
    } else {
        None
    }
}

/// `negates(x)`.
pub fn negates(x: &str) -> bool {
    jsr::test(r"(^|[\s-])(not|no|non|without|never|less)([\s-]|$)|anything but|^un(round|bold|rais|outlin|cap)|-none$", "i", jsr::trim(x))
}

/// `nearest(x, list, n)`.
pub fn nearest(x: &str, list: &[String], n: usize) -> Vec<String> {
    if negates(x) && !list.iter().any(|c| jsr::test(r"^(no|not)-", "", c) && typo_near(x, c)) {
        return vec![];
    }
    if jsr::len16(x) > 64 {
        return vec![];
    }
    let limit = typo_limit(x);
    let typed = x.to_lowercase();
    let mut scored: Vec<(String, usize)> = list.iter().filter(|c| jsr::len16(c) > 2).map(|c| (c.clone(), levenshtein_within(&typed, &c.to_lowercase(), limit, true))).filter(|(_, d)| *d <= limit).collect();
    scored.sort_by_key(|(_, d)| *d);
    scored.into_iter().take(n).map(|(c, _)| c).collect()
}

/// `closestOf(x, list)`.
pub fn closest_of(x: &str, list: &[String]) -> Vec<String> {
    let near = nearest(x, list, usize::MAX);
    if near.is_empty() {
        return near;
    }
    let typed = x.to_lowercase();
    let limit = typo_limit(x);
    let d = |c: &str| levenshtein_within(&typed, &c.to_lowercase(), limit, true);
    let best = d(&near[0]);
    near.iter().filter(|c| d(c) == best).cloned().collect()
}

/// `namesSetting(word)`.
pub fn names_setting(word: &str) -> bool {
    let w = jsr::trim(word).to_lowercase();
    tables::is_dial(&w) || w.starts_with("--") || tables::css_properties().contains(&w)
}

/// `needsPart(word)`.
pub fn needs_part(word: &str) -> bool {
    let w = jsr::trim(word).to_lowercase();
    !tables::is_dial(&w) && !w.starts_with("--") && tables::css_properties().contains(&w)
}

/// `namesSettingAsTyped(text)`.
pub fn names_setting_as_typed(text: &str) -> bool {
    let t = jsr::trim(text);
    if t.is_empty() {
        return false;
    }
    if names_setting(t) {
        return true;
    }
    if t.starts_with('{') {
        return match crate::js::jsonparse::parse(t) {
            Ok(serde_json::Value::Object(m)) => !m.is_empty() && m.keys().all(|k| names_setting(k)),
            Ok(v) => {
                // Object.keys of a non-object parse (a number, a string).
                match v {
                    serde_json::Value::String(s) => !s.is_empty() && (0..jsr::len16(&s)).all(|i| names_setting(&i.to_string())),
                    serde_json::Value::Array(a) => !a.is_empty() && (0..a.len()).all(|i| names_setting(&i.to_string())),
                    _ => false,
                }
            }
            Err(_) => false,
        };
    }
    let items: Vec<String> = jsr::split(r"\s*[,;|]\s*", "", t).into_iter().filter(|s| !s.is_empty()).collect();
    !items.is_empty() && items.iter().all(|item| names_setting(&jsr::split(r"[\s:=]+", "", item)[0]))
}

/// `propertySpelling(thing)`.
pub fn property_spelling(thing: &str) -> Option<String> {
    let spelled = kebab(jsr::trim(thing));
    let spelled = jsr::replace(r"[_\s]+", "g", &spelled, "-");
    let spelled = jsr::replace(r"-+", "g", &spelled, "-");
    if tables::css_properties().contains(&spelled) {
        Some(spelled)
    } else {
        None
    }
}

/// `unlabeledThemeName(s)`.
pub fn unlabeled_theme_name(s: &str) -> String {
    let t = jsr::trim(s);
    let t = jsr::replace(r"^(?:-+(?:theme|name|slug)(?:\s*[:=]\s*|\s+)|(?:theme|name|slug)\s*[:=]\s*)(?=\S)", "i", t, "");
    let t = jsr::replace(r#"^['"`]+|['"`]+$"#, "g", &t, "");
    jsr::trim(&t).to_string()
}

/// `typedThemeName(s)`.
pub fn typed_theme_name(s: &str) -> String {
    let t = unlabeled_theme_name(s).to_lowercase();
    let t = jsr::replace(r"^(\.[\\/])+", "", &t, "");
    let t = jsr::replace(r"^.*themes[\\/]", "", &t, "");
    let t = jsr::replace(r"[\\/].*$", "", &t, "");
    jsr::replace(r"\.(theme\.ts|settings\.(json|ts)|history\.json|css\.d\.ts|d\.ts|css|js|ts)$", "", &t, "")
}

/// `themeNameReadings(s)`.
pub fn theme_name_readings(s: &str) -> Vec<String> {
    let base = unlabeled_theme_name(s);
    let base = jsr::replace(r"[\\/]+", "g", &base, "/");
    let base = jsr::replace(r"^(\.\.?\/)+", "", &base, "");
    let base = jsr::replace(r"^.*themes\/", "i", &base, "");
    let base = jsr::replace(r"\/+$", "", &base, "");
    let base = jsr::replace(r"^.*\/", "", &base, "");
    let base = jsr::replace(r"\.(theme\.ts|settings\.(json|ts)|history\.json|css\.d\.ts|d\.ts|doc\.mjs|fonts\.css|css|mjs|js|tsx?)$", "i", &base, "");
    let base = jsr::trim(&base).to_string();
    let no_theme = jsr::replace(r"([a-z0-9])Theme$", "", &base, "$1");
    let mut read: Vec<String> = Vec::new();
    for x in [base.clone(), if no_theme == base { String::new() } else { no_theme }] {
        for y in [kebab(&x), x.to_lowercase()] {
            if jsr::test("[a-z]", "i", &y) {
                read.push(slug_for(&y));
            }
        }
    }
    let module_names: Vec<String> = read.iter().map(|n| jsr::replace(r"-?theme$", "", n, "")).filter(|n| !n.is_empty() && slug_ok(n)).collect();
    let mut out: Vec<String> = Vec::new();
    for x in read.into_iter().chain(module_names) {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

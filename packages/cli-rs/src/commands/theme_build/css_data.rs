//! The CSS data css-tree's lexer reads (css-tree's lib/data.js: mdn-data's
//! syntaxes and properties with css-tree's own patch), read from the CLI's
//! installed css-tree at run time, and the two answers theme build asks of
//! it (foundation/runtime/css-tree.mjs): whether a name is a CSS property's,
//! and whether a value with no function in it is no color.

use crate::json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

struct Data {
    properties: Map<String, Value>,
    types: Map<String, Value>,
}

fn read_json(p: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

fn resolve_from(spec: &str, from: &Path) -> Option<PathBuf> {
    match crate::js::resolve::resolve(spec, from, crate::js::resolve::Mode::Cjs).ok()? {
        crate::js::resolve::Resolved::File(p) => Some(p),
        _ => None,
    }
}

/// `patchDictionary(dict, patchDict)`.
fn patch_dictionary(dict: &Map<String, Value>, patch: Option<&Map<String, Value>>) -> Map<String, Value> {
    let mut result = Map::new();
    for (k, v) in dict {
        let truthy = !matches!(v, Value::Null | Value::Bool(false)) && v.as_str() != Some("");
        if truthy {
            result.insert(k.clone(), v.get("syntax").cloned().unwrap_or_else(|| v.clone()));
        }
    }
    let extends = |s: &str| s.trim_start().strip_prefix('|').map(|r| r.trim_start().to_string());
    for (k, p) in patch.into_iter().flatten() {
        let syntax = p.get("syntax").and_then(|s| s.as_str());
        if dict.contains_key(k) {
            match syntax {
                Some(s) => {
                    let v = if extends(s).is_some() {
                        format!("{} {}", crate::discovery::paths::js_string(result.get(k)), s.trim())
                    } else {
                        s.to_string()
                    };
                    result.insert(k.clone(), Value::String(v));
                }
                None => {
                    result.shift_remove(k);
                }
            }
        } else if let Some(s) = syntax {
            result.insert(k.clone(), Value::String(extends(s).unwrap_or_else(|| s.to_string())));
        }
    }
    result
}

fn data() -> Option<&'static Data> {
    static D: OnceLock<Option<Data>> = OnceLock::new();
    D.get_or_init(|| {
        let cli = crate::cli::env::cli_root();
        let pkg = resolve_from("css-tree/package.json", &cli.join("package.json"))?;
        let dir = pkg.parent()?.to_path_buf();
        let patch = read_json(&dir.join("data").join("patch.json"))?;
        let mdn = |name: &str| resolve_from(&format!("mdn-data/css/{name}.json"), &pkg).and_then(|p| read_json(&p));
        let properties = mdn("properties")?;
        let syntaxes = mdn("syntaxes")?;
        Some(Data {
            properties: patch_dictionary(properties.as_object()?, patch.get("properties").and_then(|p| p.as_object())),
            types: patch_dictionary(syntaxes.as_object()?, patch.get("types").and_then(|p| p.as_object())),
        })
    })
    .as_ref()
}

/// `name in cssTree().lexer.properties`.
pub fn is_property(name: &str) -> bool {
    data().map_or(false, |d| d.properties.contains_key(name))
}

/// The keywords `<color>` takes without a function, each keyword
/// alternative its syntax reaches through the types it names, and whether it
/// takes a hex color.
fn color_keywords() -> &'static (Vec<String>, bool) {
    static K: OnceLock<(Vec<String>, bool)> = OnceLock::new();
    K.get_or_init(|| {
        let mut keywords = Vec::new();
        let mut hex = false;
        let Some(d) = data() else { return (keywords, hex) };
        let mut seen: Vec<String> = Vec::new();
        let mut stack = vec!["color".to_string()];
        while let Some(t) = stack.pop() {
            if seen.contains(&t) {
                continue;
            }
            seen.push(t.clone());
            if t == "hex-color" {
                hex = true;
                continue;
            }
            let Some(syntax) = d.types.get(&t).and_then(|s| s.as_str()) else { continue };
            for alt in syntax.split('|') {
                let alt = alt.trim();
                if alt.is_empty() || alt.contains('(') || alt.contains(' ') {
                    continue;
                }
                match alt.strip_prefix('<').and_then(|a| a.strip_suffix('>')) {
                    Some(name) => stack.push(name.to_string()),
                    None => keywords.push(alt.to_ascii_lowercase()),
                }
            }
        }
        (keywords, hex)
    })
}

/// `isOtherThanColor(value)` for a value with no function in it: whether
/// `<color>` does not match it.
pub fn is_other_than_color(value: &str) -> bool {
    if data().is_none() {
        return false;
    }
    let v = value.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}'));
    let (keywords, hex) = color_keywords();
    if let Some(digits) = v.strip_prefix('#') {
        let ok = *hex && matches!(digits.len(), 3 | 4 | 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit());
        return !ok;
    }
    !keywords.iter().any(|k| *k == v.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// css-tree's `lexer.matchType('color', …)` answers, recorded from Node.
    #[test]
    fn colors_as_css_tree_reads_them() {
        if data().is_none() {
            return;
        }
        for (v, other) in [
            ("red", false),
            ("RED", false),
            ("currentcolor", false),
            ("#fff", false),
            ("#ffff", false),
            ("#12345", true),
            ("inherit", true),
            ("10px", true),
            ("red blue", true),
            ("Canvas", false),
            ("-webkit-link", false),
            ("transparent", false),
            ("  red  ", false),
            ("ActiveBorder", true),
            ("rebeccapurple", false),
            ("#FFF", false),
        ] {
            assert_eq!(is_other_than_color(v), other, "{v}");
        }
        assert!(is_property("color-scheme"));
        assert!(!is_property("colorPrimary"));
    }
}

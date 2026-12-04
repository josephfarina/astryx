//! The answers theme build asks of css-tree (foundation/runtime/
//! css-tree.mjs): whether a name is a CSS property's, whether a value with
//! no function in it is no color, and which properties a shorthand sets. The data is css-tree's lexer data
//! (lib/data.js: mdn-data's syntaxes and properties with css-tree's patch)
//! for the versions the CLI pins, compiled into css_data.json by
//! scripts/gen-css-data.mjs; a test fails when it is stale.

use crate::json::{Map, Value};
use std::sync::OnceLock;

struct Data {
    properties: Map<String, Value>,
    types: Map<String, Value>,
    computed: Map<String, Value>,
}

fn data() -> Option<&'static Data> {
    static D: OnceLock<Option<Data>> = OnceLock::new();
    D.get_or_init(|| {
        let v: Value = serde_json::from_str(include_str!("css_data.json")).ok()?;
        let properties = v.get("properties")?.as_array()?.iter().filter_map(|p| Some((p.as_str()?.to_string(), Value::Bool(true)))).collect();
        let types = v.get("types")?.as_object()?.clone();
        let computed = v.get("computed")?.as_object()?.clone();
        Some(Data { properties, types, computed })
    })
    .as_ref()
}

/// `name in cssTree().lexer.properties`.
pub fn is_property(name: &str) -> bool {
    data().map_or(false, |d| d.properties.contains_key(name))
}

/// `longhandsOf(prop)`: every longhand a shorthand sets, through the
/// shorthands inside it (border sets border-color, so border-top-color), as
/// mdn-data's `computed` lists name them; empty for no shorthand.
pub fn longhands_of(prop: &str) -> std::rc::Rc<Vec<String>> {
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<Vec<String>>>> = Default::default();
    }
    if let Some(hit) = CACHE.with(|c| c.borrow().get(prop).cloned()) {
        return hit;
    }
    let mut out: Vec<String> = Vec::new();
    let mut add = |out: &mut Vec<String>, p: &str| {
        if !out.iter().any(|x| x == p) {
            out.push(p.to_string());
        }
    };
    if let Some(list) = data().and_then(|d| d.computed.get(prop)).and_then(|v| v.as_array()) {
        for p in list {
            let Some(p) = p.as_str() else { continue };
            if p == prop {
                continue;
            }
            add(&mut out, p);
            for q in longhands_of(p).iter() {
                add(&mut out, q);
            }
        }
    }
    let out = std::rc::Rc::new(out);
    CACHE.with(|c| c.borrow_mut().insert(prop.to_string(), out.clone()));
    out
}

/// `coversProperty(a, b)`: setting `a` sets `b` too, as one of its
/// longhands or a shorthand whose every longhand `a` sets.
pub fn covers_property(a: &str, b: &str) -> bool {
    if a == b {
        return false;
    }
    let of = longhands_of(a);
    if of.iter().any(|x| x == b) {
        return true;
    }
    let sub = longhands_of(b);
    !sub.is_empty() && sub.iter().all(|x| of.iter().any(|y| y == x))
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
    use std::path::{Path, PathBuf};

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


    /// css_data.json is what css-tree's lib/data.js makes of the pinned
    /// css-tree and mdn-data, when they are installed beside the CLI.
    #[test]
    fn css_data_is_current() {
        let cli = crate::cli::env::cli_root();
        let Some(pkg) = resolve_from("css-tree/package.json", &cli.join("package.json")) else { return };
        let dir = pkg.parent().unwrap().to_path_buf();
        let patch = read_json(&dir.join("data").join("patch.json")).unwrap();
        let mdn = |name: &str| resolve_from(&format!("mdn-data/css/{name}.json"), &pkg).and_then(|p| read_json(&p)).unwrap();
        let properties = patch_dictionary(mdn("properties").as_object().unwrap(), patch.get("properties").and_then(|p| p.as_object()));
        let types = patch_dictionary(mdn("syntaxes").as_object().unwrap(), patch.get("types").and_then(|p| p.as_object()));
        let embedded: Value = serde_json::from_str(include_str!("css_data.json")).unwrap();
        let stale = "css_data.json is stale: run node scripts/gen-css-data.mjs";
        let names: Vec<String> = properties.keys().cloned().collect();
        let embedded_names: Vec<String> = embedded["properties"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
        assert_eq!(names, embedded_names, "{stale}");
        for (name, syntax) in embedded["types"].as_object().unwrap() {
            assert_eq!(types.get(name), Some(syntax), "{stale}");
        }
        let version = read_json(&pkg).unwrap()["version"].clone();
        assert_eq!(embedded["cssTree"], version, "{stale}");
        let computed: Map<String, Value> = mdn("properties")
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, r)| r.get("computed").map_or(false, |c| c.is_array()))
            .map(|(k, r)| (k.clone(), r["computed"].clone()))
            .collect();
        assert_eq!(embedded["computed"].as_object(), Some(&computed), "{stale}");
    }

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
        assert!(covers_property("border", "border-top-color"));
        assert!(covers_property("border", "border-top"));
        assert!(!covers_property("overflow", "overflow-wrap"));
        assert!(!covers_property("transform", "transform-origin"));
        assert!(longhands_of("color").is_empty());
        assert!(!is_property("colorPrimary"));
    }
}

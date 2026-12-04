//! Small JavaScript-shaped helpers the compileTheme port reads as the JS
//! does: an object's `??= {}`, a key deleted in place (`delete`), `String(v)`
//! of a JSON value, a setting's fields, and the editor tables it reads.

use crate::json::{Map, Value};
use std::sync::OnceLock;

pub type Obj = Map<String, Value>;

/// `o[k] ??= {}`, as an object (a value that is not one is replaced: the JS
/// writes into a fresh object it never reads back).
pub fn obj<'a>(o: &'a mut Obj, k: &str) -> &'a mut Obj {
    if !matches!(o.get(k), Some(Value::Object(_))) {
        if o.get(k).map_or(true, |v| v.is_null()) {
            o.insert(k.to_string(), Value::Object(Map::new()));
        } else {
            // A key that holds something else: JS writes go nowhere.
            o.insert(k.to_string(), Value::Object(Map::new()));
        }
    }
    o.get_mut(k).and_then(|v| v.as_object_mut()).unwrap()
}

/// `delete o[k]`, keeping the order of the other keys.
pub fn del(o: &mut Obj, k: &str) {
    o.shift_remove(k);
}

/// `String(v)` of a JSON value (undefined for none).
pub fn js_str(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) => "null".into(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => crate::json::js_number_to_string(n.as_f64().unwrap_or(0.0)),
        Some(Value::Array(a)) => a.iter().map(|x| if x.is_null() { String::new() } else { js_str(Some(x)) }).collect::<Vec<_>>().join(","),
        Some(Value::Object(_)) => "[object Object]".into(),
    }
}

/// A field as a string, when it is one (`typeof v === 'string'`).
pub fn sf<'a>(o: &'a Obj, k: &str) -> Option<&'a str> {
    o.get(k).and_then(|v| v.as_str())
}

/// A field as JS truthiness reads a string field: a non-empty string.
pub fn tf<'a>(o: &'a Obj, k: &str) -> Option<&'a str> {
    sf(o, k).filter(|s| !s.is_empty())
}

/// Whether a field is truthy, whatever its type.
pub fn truthy(o: &Obj, k: &str) -> bool {
    match o.get(k) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().map_or(false, |x| x != 0.0 && !x.is_nan()),
        _ => true,
    }
}

/// `v != null` of a field.
pub fn has(o: &Obj, k: &str) -> bool {
    !matches!(o.get(k), None | Some(Value::Null))
}

/// `x ?? ''` of a string field: the string, or '' for none.
pub fn or_empty<'a>(o: &'a Obj, k: &str) -> String {
    match o.get(k) {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    }
}

/// A JSON list of strings.
pub fn strs(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_array()).map(|a| a.iter().map(|x| js_str(Some(x))).collect()).unwrap_or_default()
}

/// An object's keys.
pub fn keys(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_object()).map(|m| m.keys().cloned().collect()).unwrap_or_default()
}

/// `Object.entries(v ?? {})`.
pub fn entries(v: Option<&Value>) -> Vec<(String, Value)> {
    v.and_then(|x| x.as_object()).map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default()
}

pub fn jstr(v: &str) -> Value {
    Value::String(v.to_string())
}

/// `[...new Set(list)]`.
pub fn uniq(list: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in list {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// The compile section of the editor's tables (gen-editor-tables.mjs).
pub fn table(key: &str) -> &'static Value {
    &super::super::tables::data()["compile"][key]
}

fn list(key: &str) -> &'static Vec<String> {
    static CACHE: OnceLock<std::sync::Mutex<std::collections::HashMap<String, &'static Vec<String>>>> = OnceLock::new();
    let m = CACHE.get_or_init(Default::default);
    let mut g = m.lock().unwrap();
    if let Some(v) = g.get(key) {
        return v;
    }
    let v: &'static Vec<String> = Box::leak(Box::new(strs(Some(table(key)))));
    g.insert(key.to_string(), v);
    v
}

pub fn group_roles() -> &'static Vec<String> {
    list("groupRoles")
}
pub fn card_like() -> &'static Vec<String> {
    list("cardLike")
}
pub fn surface_parts() -> &'static Vec<String> {
    list("surfaceParts")
}
pub fn floating_panels() -> &'static Vec<String> {
    list("floatingPanels")
}
pub fn color_prop_parts() -> &'static Vec<String> {
    list("colorPropParts")
}
pub fn auto_spread() -> &'static Vec<String> {
    list("autoSpread")
}
pub fn common_states() -> &'static Vec<String> {
    list("commonStates")
}

/// `FAMILIES`.
pub fn families() -> &'static indexmap::IndexMap<String, Vec<String>> {
    static F: OnceLock<indexmap::IndexMap<String, Vec<String>>> = OnceLock::new();
    F.get_or_init(super::super::tables::families)
}

/// `familyOf(target)`.
pub fn family_of(target: &str) -> Option<String> {
    families().iter().find(|(_, m)| m.iter().any(|x| x == target)).map(|(k, _)| k.clone())
}

/// `onlyMeans(on)`.
pub fn only_means(on: Option<&str>) -> &'static str {
    let Some(on) = on.filter(|x| !x.is_empty()) else { return "group" };
    if families().contains_key(on) || group_roles().iter().any(|g| g == on) {
        return "group";
    }
    match family_of(on) {
        Some(f) if auto_spread().contains(&f) => "member",
        _ => "own",
    }
}

/// `CORNERS`: each rung and its px.
pub fn corners() -> Vec<(String, f64)> {
    pairs("corners")
}

/// `SPACING`.
pub fn spacing() -> Vec<(String, f64)> {
    pairs("spacing")
}

/// `TEXT_SIZE`.
pub fn text_size() -> Vec<(String, f64)> {
    pairs("textSize")
}

fn pairs(key: &str) -> Vec<(String, f64)> {
    super::super::tables::data()[key].as_array().unwrap().iter().map(|p| (p[0].as_str().unwrap().to_string(), p[1].as_f64().unwrap())).collect()
}

/// A table of the editor's own (`typeStyles`, `headingWeights`, …).
pub fn top(key: &str) -> &'static Value {
    &super::super::tables::data()[key]
}

/// `JSON.stringify(v)` of a value, compact.
pub fn json(v: &Value) -> String {
    crate::json::stringify(v, 0)
}

/// `JSON.stringify(s)` of a string.
pub fn quote(s: &str) -> String {
    let mut out = String::new();
    crate::json::quote(&mut out, s);
    out
}

/// `parseFloat(s)`.
pub fn parse_float(s: &str) -> f64 {
    let t = crate::commands::experimental::theme_editor::jsr::trim(s);
    match crate::commands::experimental::theme_editor::jsr::exec(r"^[+-]?(?:Infinity|(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?)", "", t) {
        Some(m) => {
            let x = m[0].clone().unwrap();
            if x.ends_with("Infinity") {
                if x.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY }
            } else {
                x.parse().unwrap_or(f64::NAN)
            }
        }
        None => f64::NAN,
    }
}

/// `Number(s)` of a string.
pub fn number(s: &str) -> f64 {
    let t = crate::commands::experimental::theme_editor::jsr::trim(s);
    if t.is_empty() {
        return 0.0;
    }
    if let Some(m) = crate::commands::experimental::theme_editor::jsr::exec(r"^0[xX]([0-9a-fA-F]+)$", "", t) {
        return i64::from_str_radix(m[1].as_deref().unwrap(), 16).map(|n| n as f64).unwrap_or(f64::NAN);
    }
    if crate::commands::experimental::theme_editor::jsr::test(r"^[+-]?(?:Infinity|(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?)$", "", t) {
        return parse_float(t);
    }
    f64::NAN
}

/// A JS number as a string (`${n}`).
pub fn num(n: f64) -> String {
    crate::json::js_number_to_string(n)
}

/// `Math.round(x)`.
pub fn round(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() {
        return x;
    }
    (x + 0.5).floor()
}

/// `Math.max(a, b)`.
pub fn max(a: f64, b: f64) -> f64 {
    crate::commands::theme_build::palette::color::js_max(a, b)
}

/// `Math.min(a, b)`.
pub fn min(a: f64, b: f64) -> f64 {
    crate::commands::theme_build::palette::color::js_min(a, b)
}

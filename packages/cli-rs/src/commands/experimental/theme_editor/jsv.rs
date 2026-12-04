//! JS value reads over the values `crate::js` gives (`{"__js": "undefined"}`
//! for undefined, `{"__js": "function"}` for a function): what `??`,
//! `typeof` and `in` see.

use crate::json::Value;

/// `v === undefined` (a key holding undefined, or none).
pub fn is_undef(v: Option<&Value>) -> bool {
    match v {
        None => true,
        Some(Value::Object(m)) => m.get("__js").and_then(|k| k.as_str()) == Some("undefined"),
        _ => false,
    }
}

/// A marker value (`undefined`, a function, a symbol...).
pub fn is_marker(v: &Value) -> bool {
    v.as_object().map(|m| m.contains_key("__js")).unwrap_or(false)
}

/// `v ?? fallback` sees a value: not absent, null or undefined.
pub fn present(v: Option<&Value>) -> Option<&Value> {
    match v {
        None | Some(Value::Null) => None,
        Some(x) if is_undef(Some(x)) => None,
        Some(x) => Some(x),
    }
}

/// `typeof v === 'object' && v !== null` for a plain object (not an array,
/// not a marker).
pub fn as_obj(v: Option<&Value>) -> Option<&crate::json::Map<String, Value>> {
    match v {
        Some(Value::Object(m)) if !m.contains_key("__js") => Some(m),
        _ => None,
    }
}

/// `typeof v === 'function'`.
pub fn is_fn(v: Option<&Value>) -> bool {
    v.and_then(|x| x.as_object()).map(|m| m.get("__js").and_then(|k| k.as_str()) == Some("function")).unwrap_or(false)
}

/// `Boolean(v)`.
pub fn truthy(v: Option<&Value>) -> bool {
    match present(v) {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(false),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `String(v)` (undefined is "undefined").
pub fn string(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(x) if is_undef(Some(x)) => "undefined".into(),
        Some(x) => crate::cli::format::js_string(x),
    }
}

/// `JSON.stringify(v)`'s view: undefined and functions left out.
pub fn json_view(v: &Value) -> Value {
    crate::json::js_json_value(v).unwrap_or(Value::Null)
}

/// `${st.mtimeMs}`: a file's modification time in milliseconds, as Node
/// gives it and JS prints it.
pub fn mtime_ms_text(st: &std::fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    let ms = st.mtime() as f64 * 1e3 + st.mtime_nsec() as f64 / 1e6;
    crate::json::js_number_to_string(ms)
}

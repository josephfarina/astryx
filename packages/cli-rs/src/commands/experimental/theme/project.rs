//! The text projection of a result's data, with field names that match its
//! JSON keys: ports of `shownValue`, `flatRecord` and `project` in
//! clients/cli/commands/experimental/theme.mjs.

use crate::cli::format::{list, record, records, records_inline, section, Block, Field, Fields, InlineOpts};
use crate::json::Value;

fn is_empty_value(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

/// `String(v)`.
fn js_string(v: &Value) -> String {
    crate::cli::format::js_string(v)
}

/// `shownValue(v)`: an array comma-joined, an object as `key: value` pairs,
/// an empty value as `none`.
pub fn shown_value(v: &Value) -> String {
    if is_empty_value(v) {
        return "none".into();
    }
    match v {
        Value::Array(a) => {
            let s = a.iter().map(|x| if x.is_object() || x.is_array() { shown_value(x) } else { js_string(x) }).collect::<Vec<_>>().join(", ");
            if s.is_empty() {
                "none".into()
            } else {
                s
            }
        }
        Value::Object(m) => m.iter().map(|(k, x)| format!("{k}: {}", shown_value(x))).collect::<Vec<_>>().join("; "),
        other => js_string(other),
    }
}

/// `flatRecord(o)`: a nested object's own fields join the record.
pub fn flat_record(o: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut set = |out: &mut Vec<(String, String)>, k: &str, v: String| {
        if let Some(e) = out.iter_mut().find(|(x, _)| x == k) {
            e.1 = v;
        } else {
            out.push((k.to_string(), v));
        }
    };
    let Some(m) = o.as_object() else { return out };
    for (k, v) in m {
        if v.as_array().map_or(false, |a| a.is_empty()) {
            continue;
        }
        if let Value::Object(inner) = v {
            if inner.values().any(|x| x.is_object()) {
                for (name, x) in inner {
                    set(&mut out, name, shown_value(x));
                }
            } else {
                for (name, x) in flat_record(v) {
                    set(&mut out, &name, x);
                }
            }
        } else {
            set(&mut out, k, shown_value(v));
        }
    }
    out
}

fn fields(pairs: &[(String, String)]) -> Fields {
    pairs.iter().map(|(k, v)| (k.clone(), Field::Str(v.clone()))).collect()
}

/// `records(items, {layout: 'inline'})` with the columns of every row.
pub fn inline_records(items: &[Vec<(String, String)>]) -> Block {
    let mut keys: Vec<String> = Vec::new();
    for item in items {
        for (k, _) in item {
            if !keys.contains(k) {
                keys.push(k.clone());
            }
        }
    }
    let rows: Vec<Fields> = items
        .iter()
        .map(|item| keys.iter().map(|k| (k.clone(), item.iter().find(|(x, _)| x == k).map(|(_, v)| Field::Str(v.clone())).unwrap_or(Field::Empty))).collect())
        .collect();
    records_inline(&rows, &InlineOpts::default())
}

/// `records(items)` in block layout.
pub fn block_records(items: &[Vec<(String, String)>]) -> Block {
    records(&items.iter().map(|i| fields(i)).collect::<Vec<_>>())
}

/// `a.join(', ')`: null and undefined join as empty.
fn joined(a: &[Value]) -> String {
    a.iter().map(|x| if x.is_null() { String::new() } else { js_string(x) }).collect::<Vec<_>>().join(", ")
}

/// `typeof v === 'object'`: an object, an array or null.
fn js_object(v: &Value) -> bool {
    v.is_object() || v.is_array() || v.is_null()
}

fn is_plain(x: &Value) -> bool {
    x.is_null() || !(x.is_object() || x.is_array()) || x.as_array().map_or(false, |a| a.first().map_or(true, |f| !js_object(f)))
}

/// `project(data)`: plain fields in one record; a long list, a list of
/// objects, or an object as a section of its own.
pub fn project(data: &Value) -> Vec<Block> {
    let mut plain: Vec<(String, String)> = Vec::new();
    let mut parts: Vec<Block> = Vec::new();
    let empty = crate::json::Map::new();
    for (k, v) in data.as_object().unwrap_or(&empty) {
        if v.as_array().map_or(false, |a| a.is_empty()) {
            continue;
        }
        if is_empty_value(v) || !(v.is_object() || v.is_array()) {
            plain.push((k.clone(), shown_value(v)));
        } else if let Some(a) = v.as_array().filter(|a| !js_object(&a[0])) {
            let strs: Vec<String> = a.iter().map(js_string).collect();
            let joined = joined(a);
            if a.len() <= 3 && joined.encode_utf16().count() <= 80 {
                plain.push((k.clone(), joined));
            } else {
                parts.push(section(&format!("{k}:"), None));
                parts.push(list(&strs));
            }
        } else if let Some(a) = v.as_array() {
            let items: Vec<Vec<(String, String)>> = a.iter().map(flat_record).collect();
            let prose = items.iter().any(|o| o.iter().any(|(_, x)| x.encode_utf16().count() > 100));
            parts.push(section(&format!("{k}:"), None));
            parts.push(if prose { block_records(&items) } else { inline_records(&items) });
        } else {
            let entries = v.as_object().unwrap();
            if entries.values().all(is_plain) {
                parts.push(section(&format!("{k}:"), None));
                parts.push(record(&fields(&flat_record(v))));
            } else {
                let mut head: Vec<(String, String)> = Vec::new();
                let mut nested: Vec<Block> = Vec::new();
                for (name, x) in entries {
                    if x.as_array().map_or(false, |a| a.is_empty()) {
                        continue;
                    }
                    if x.is_null() || !(x.is_object() || x.is_array()) {
                        head.push((format!("{k} {name}"), shown_value(x)));
                    } else if let Some(a) = x.as_array().filter(|a| !js_object(&a[0])) {
                        let strs: Vec<String> = a.iter().map(js_string).collect();
                        let joined = joined(a);
                        if a.len() <= 3 && joined.encode_utf16().count() <= 80 {
                            head.push((format!("{k} {name}"), joined));
                        } else {
                            nested.push(section(&format!("{k} {name}:"), None));
                            nested.push(list(&strs));
                        }
                    } else {
                        let items: Vec<Value> = match x {
                            Value::Array(a) => a.clone(),
                            other => vec![other.clone()],
                        };
                        nested.push(section(&format!("{k} {name}:"), None));
                        nested.push(block_records(&items.iter().map(flat_record).collect::<Vec<_>>()));
                    }
                }
                if !head.is_empty() {
                    parts.push(record(&fields(&head)));
                }
                parts.extend(nested);
            }
        }
    }
    let mut out = vec![record(&fields(&plain))];
    out.extend(parts);
    out
}

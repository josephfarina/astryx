//! The text receipts of the editor commands: `project`, `flatRecord`,
//! `shownValue` and `lookupBlocks` from `clients/cli/commands/experimental/
//! theme.mjs`.

use super::jsr;
use crate::cli::format::{list, record, records, records_inline, section, Block, Field, InlineOpts};
use crate::json::{Map, Value};

/// A receipt block: text a line at a time or a formatter block.
pub enum Piece {
    Text(String),
    Block(Block),
}

impl Piece {
    pub fn render(&self) -> String {
        match self {
            Piece::Text(s) => s.clone(),
            Piece::Block(b) => b.0.clone(),
        }
    }
}

/// `String(v)` for one item of a joined list (`null` joins as empty).
fn join_item(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        other => crate::cli::format::js_string(other),
    }
}

/// `v.join(', ')`.
fn join(a: &[Value]) -> String {
    a.iter().map(join_item).collect::<Vec<_>>().join(", ")
}

/// `isEmptyValue(v)`.
fn is_empty_value(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

fn is_object(v: &Value) -> bool {
    matches!(v, Value::Object(_) | Value::Array(_) | Value::Null)
}

/// `shownValue(v)`.
pub fn shown_value(v: &Value) -> String {
    if is_empty_value(v) {
        return "none".into();
    }
    match v {
        Value::Array(a) => {
            let s = a.iter().map(|x| if matches!(x, Value::Object(_) | Value::Array(_)) { shown_value(x) } else { crate::cli::format::js_string(x) }).collect::<Vec<_>>().join(", ");
            if s.is_empty() {
                "none".into()
            } else {
                s
            }
        }
        Value::Object(m) => m.iter().map(|(k, x)| format!("{k}: {}", shown_value(x))).collect::<Vec<_>>().join("; "),
        other => crate::cli::format::js_string(other),
    }
}

/// `flatRecord(o)`.
pub fn flat_record(o: &Map<String, Value>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut put = |out: &mut Vec<(String, String)>, k: &str, v: String| {
        if let Some(e) = out.iter_mut().find(|(x, _)| x == k) {
            e.1 = v;
        } else {
            out.push((k.to_string(), v));
        }
    };
    for (k, v) in o {
        if matches!(v, Value::Array(a) if a.is_empty()) {
            continue;
        }
        if let Value::Object(inner) = v {
            if inner.values().any(|x| matches!(x, Value::Object(_))) {
                for (name, x) in inner {
                    put(&mut out, name, shown_value(x));
                }
            } else {
                for (kk, vv) in flat_record(inner) {
                    put(&mut out, &kk, vv);
                }
            }
        } else {
            put(&mut out, k, shown_value(v));
        }
    }
    out
}

fn fields(r: &[(String, String)]) -> Vec<(String, Field)> {
    r.iter().map(|(k, v)| (k.clone(), Field::Str(v.clone()))).collect()
}

fn inline(items: &[Vec<(String, String)>]) -> Block {
    let f: Vec<Vec<(String, Field)>> = items.iter().map(|i| fields(i)).collect();
    records_inline(&f, &InlineOpts::default())
}

fn blockwise(items: &[Vec<(String, String)>]) -> Block {
    let f: Vec<Vec<(String, Field)>> = items.iter().map(|i| fields(i)).collect();
    records(&f)
}

/// `project(data)`.
pub fn project(data: &Map<String, Value>) -> Vec<Piece> {
    let mut plain: Vec<(String, String)> = Vec::new();
    let mut parts: Vec<Piece> = Vec::new();
    for (k, v) in data {
        if matches!(v, Value::Array(a) if a.is_empty()) {
            continue;
        }
        if is_empty_value(v) || !is_object(v) {
            plain.push((k.clone(), shown_value(v)));
            continue;
        }
        match v {
            Value::Array(a) if !is_object(&a[0]) => {
                let joined = join(a);
                if a.len() <= 3 && jsr::len16(&joined) <= 80 {
                    plain.push((k.clone(), joined));
                } else {
                    parts.push(Piece::Block(section(&format!("{k}:"), None)));
                    parts.push(Piece::Block(list(&a.iter().map(crate::cli::format::js_string).collect::<Vec<_>>())));
                }
            }
            Value::Array(a) => {
                let items: Vec<Vec<(String, String)>> = a.iter().map(|x| x.as_object().map(flat_record).unwrap_or_default()).collect();
                let prose = items.iter().any(|o| o.iter().any(|(_, x)| jsr::len16(x) > 100));
                parts.push(Piece::Block(section(&format!("{k}:"), None)));
                parts.push(Piece::Block(if prose { blockwise(&items) } else { inline(&items) }));
            }
            Value::Object(m) => {
                let simple = m.values().all(|x| x.is_null() || !is_object(x) || matches!(x, Value::Array(a) if a.first().map(|f| !is_object(f)).unwrap_or(true)));
                if simple {
                    parts.push(Piece::Block(section(&format!("{k}:"), None)));
                    parts.push(Piece::Block(record(&fields(&flat_record(m)))));
                } else {
                    let mut head: Vec<(String, String)> = Vec::new();
                    let mut nested: Vec<Piece> = Vec::new();
                    for (name, x) in m {
                        if matches!(x, Value::Array(a) if a.is_empty()) {
                            continue;
                        }
                        if x.is_null() || !is_object(x) {
                            head.push((format!("{k} {name}"), shown_value(x)));
                        } else if let Value::Array(a) = x {
                            if !is_object(&a[0]) {
                                let joined = join(a);
                                if a.len() <= 3 && jsr::len16(&joined) <= 80 {
                                    head.push((format!("{k} {name}"), joined));
                                } else {
                                    nested.push(Piece::Block(section(&format!("{k} {name}:"), None)));
                                    nested.push(Piece::Block(list(&a.iter().map(crate::cli::format::js_string).collect::<Vec<_>>())));
                                }
                            } else {
                                let items: Vec<Vec<(String, String)>> = a.iter().map(|x| x.as_object().map(flat_record).unwrap_or_default()).collect();
                                nested.push(Piece::Block(section(&format!("{k} {name}:"), None)));
                                nested.push(Piece::Block(blockwise(&items)));
                            }
                        } else if let Value::Object(o) = x {
                            nested.push(Piece::Block(section(&format!("{k} {name}:"), None)));
                            nested.push(Piece::Block(blockwise(&[flat_record(o)])));
                        }
                    }
                    if !head.is_empty() {
                        parts.push(Piece::Block(record(&fields(&head))));
                    }
                    parts.extend(nested);
                }
            }
            _ => {}
        }
    }
    let mut out = vec![Piece::Block(record(&fields(&plain)))];
    out.extend(parts);
    out
}

/// `lookupBlocks(d)`: the text of a lookup answer.
pub fn lookup_blocks(d: &Map<String, Value>) -> Vec<Piece> {
    let safe = |v: &Value| -> Value {
        match v {
            Value::String(s) => Value::String(jsr::replace_fn(r"\p{Cc}", "gu", s, |g| format!("\\x{:02x}", g[0].unwrap().chars().next().unwrap() as u32))),
            other => other.clone(),
        }
    };
    let shown: Map<String, Value> = d.iter().map(|(k, v)| (k.clone(), safe(v))).collect();
    let take = |k: &str| shown.get(k).cloned();
    let hint = take("hint");
    let next = take("run");
    let results = take("results");
    let examples = take("examples");
    let refused = take("refused");
    let points = take("points");
    let items = take("items");
    let rest: Map<String, Value> = shown.iter().filter(|(k, _)| !["hint", "run", "results", "examples", "refused", "points", "items"].contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    let command_lines = |cmds: &[String], sequence: bool| -> Vec<String> {
        if sequence && cmds.len() > 1 {
            vec![cmds.join(" && "), "sequence: run as one line, in this order".into()]
        } else {
            cmds.to_vec()
        }
    };
    let strs = |v: Option<&Value>| -> Vec<String> { v.and_then(|x| x.as_array()).map(|a| a.iter().map(crate::cli::format::js_string).collect()).unwrap_or_default() };
    let refused_lines = |list: &[Value]| -> Vec<String> { list.iter().flat_map(|r| vec![format!("x {}", crate::cli::format::js_string(&r["command"])), format!("  not run: {}", crate::cli::format::js_string(&r["why"]))]).collect() };
    let mut blocks: Vec<Piece> = Vec::new();
    if let Some(h) = hint.filter(|h| !is_falsy(h)) {
        blocks.push(Piece::Text(crate::cli::format::js_string(&h)));
    }
    blocks.extend(project(&rest));
    if let Some(Value::Array(rs)) = &results {
        if !rs.is_empty() {
            blocks.push(Piece::Block(section("results:", None)));
            let items: Vec<String> = rs
                .iter()
                .map(|r| {
                    let mut lines = vec![crate::cli::format::js_string(&r["text"])];
                    lines.extend(command_lines(&strs(r.get("commands")), r.get("sequence").map(|s| !is_falsy(s)).unwrap_or(false)));
                    lines.extend(refused_lines(r.get("refused").and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[])));
                    lines.join("\n")
                })
                .collect();
            blocks.push(Piece::Block(list(&items)));
        }
    }
    if let Some(Value::Array(ex)) = &examples {
        if !ex.is_empty() {
            blocks.push(Piece::Block(section("examples:", None)));
            blocks.push(Piece::Block(list(&command_lines(&ex.iter().map(crate::cli::format::js_string).collect::<Vec<_>>(), false))));
        }
    }
    if let Some(Value::Array(rf)) = &refused {
        if !rf.is_empty() {
            blocks.push(Piece::Block(section("refused:", None)));
            blocks.push(Piece::Block(list(&rf.iter().map(|r| refused_lines(std::slice::from_ref(r)).join("\n")).collect::<Vec<_>>())));
        }
    }
    if let Some(Value::Array(ps)) = &points {
        if !ps.is_empty() {
            blocks.push(Piece::Block(section("points:", None)));
            let items: Vec<Vec<(String, String)>> = ps.iter().map(|x| ["at", "color", "alpha"].iter().map(|k| (k.to_string(), x.get(*k).map(field_text).unwrap_or_default())).collect()).collect();
            blocks.push(Piece::Block(blockwise(&items)));
        }
    }
    if let Some(Value::Array(it)) = &items {
        if !it.is_empty() {
            if it.iter().any(|x| matches!(x.get("examples"), Some(Value::Array(_)))) {
                blocks.push(Piece::Block(section("items:", None)));
                let lines: Vec<String> = it
                    .iter()
                    .map(|x| {
                        let mut l = vec![format!("{}  {}", crate::cli::format::js_string(&x["name"]), crate::cli::format::js_string(&x["values"])), format!("help: {}", crate::cli::format::js_string(&x["help"]))];
                        l.extend(command_lines(&strs(x.get("examples")), false));
                        l.join("\n")
                    })
                    .collect();
                blocks.push(Piece::Block(list(&lines)));
            } else {
                let mut m = Map::new();
                m.insert("items".into(), Value::Array(it.clone()));
                blocks.extend(project(&m).into_iter().skip(1));
            }
        }
    }
    if let Some(Value::Array(n)) = &next {
        if !n.is_empty() {
            blocks.push(Piece::Text(format!("Tip: {}", n.iter().map(crate::cli::format::js_string).collect::<Vec<_>>().join(", or "))));
        }
    }
    blocks
}

/// A record field's text as `record` prints a JS value (`String(v)`,
/// nothing for null and undefined).
fn field_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        other => crate::cli::format::js_string(other),
    }
}

fn is_falsy(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::String(s) => s.is_empty(),
        Value::Number(n) => n.as_f64().map(|f| f == 0.0 || f.is_nan()).unwrap_or(false),
        _ => false,
    }
}

//! The text receipts of the editor commands: `project`, `flatRecord`,
//! `shownValue` and `lookupBlocks` from `clients/cli/commands/experimental/
//! theme.mjs`.

use super::jsr;
use crate::cli::format::{list, section, Block};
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

use crate::commands::experimental::theme::project as shared;

/// `shownValue(v)`.
pub fn shown_value(v: &Value) -> String {
    shared::shown_value(v)
}

/// `flatRecord(o)`.
pub fn flat_record(o: &Map<String, Value>) -> Vec<(String, String)> {
    shared::flat_record(&Value::Object(o.clone()))
}


/// `project(data)`.
pub fn project(data: &Map<String, Value>) -> Vec<Piece> {
    shared::project(&Value::Object(data.clone())).into_iter().map(Piece::Block).collect()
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
            blocks.push(Piece::Block(shared::block_records(&items)));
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

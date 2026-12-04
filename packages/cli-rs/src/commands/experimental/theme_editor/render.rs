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

/// `missedLine(d)`: the parts a change's settings still do not reach.
fn missed_line(d: &Map<String, Value>) -> Vec<Piece> {
    let num = |k: &str| d.get(k).and_then(|v| v.as_f64());
    let missed = num("missed").unwrap_or(0.0);
    let parts = num("missedParts").unwrap_or(missed);
    let strs = |k: &str| d.get(k).and_then(|v| v.as_array()).map(|a| a.iter().map(|x| super::jsv::string(Some(x))).collect::<Vec<_>>()).unwrap_or_default();
    let where_ = strs("missedWhere");
    let named = if where_.is_empty() { strs("missedOn") } else { where_ };
    let new = num("missedNew");
    if missed == 0.0 || new == Some(0.0) {
        return vec![];
    }
    let n = |x: f64| crate::json::js_number_to_string(x);
    let text = format!(
        "{}{} miss{} on {} part{} the theme's changes did not reach{}: each still shows the base theme's own look there. Keep each one, or bring it in line with your changes: show lists the first misses with their lines, and show --json has every one",
        match new {
            Some(k) if k != 0.0 => format!("this change left {} new miss{}; ", n(k), if k > 1.0 { "es" } else { "" }),
            _ => String::new(),
        },
        n(missed),
        if missed > 1.0 { "es" } else { "" },
        n(parts),
        if parts > 1.0 { "s" } else { "" },
        if named.is_empty() {
            String::new()
        } else {
            format!(" ({}{})", named.iter().take(6).cloned().collect::<Vec<_>>().join(", "), if named.len() > 6 { format!(", and {} more", named.len() - 6) } else { String::new() })
        }
    );
    vec![Piece::Block(crate::cli::format::record(&[("missed".to_string(), crate::cli::format::Field::Str(text))]))]
}

/// `cappedList(items)`: the first problems, the rest counted.
fn capped_list(items: &[Value]) -> Vec<Piece> {
    const SHOWN: usize = 8;
    let texts: Vec<String> = items.iter().take(SHOWN).map(|x| super::jsv::string(Some(x))).collect();
    let mut out = vec![Piece::Block(list(&texts))];
    if items.len() > SHOWN {
        out.push(Piece::Text(format!("and {} more (--json lists every one)", items.len() - SHOWN)));
    }
    out
}

/// `changeFields(data)`: the plain fields, then the problems.
fn change_fields(data: &Map<String, Value>) -> Vec<Piece> {
    let rest: Map<String, Value> = data.iter().filter(|(k, _)| *k != "problems").map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut out = project(&rest);
    if let Some(p) = data.get("problems").and_then(|p| p.as_array()).filter(|a| !a.is_empty()) {
        out.push(Piece::Block(section("problems:", None)));
        out.extend(capped_list(p));
    }
    out
}

/// The text of `new`'s answer.
pub fn new_text(v: &Value) -> super::err::R<Vec<Piece>> {
    let empty = Map::new();
    let d = v.get("data").and_then(|d| d.as_object()).unwrap_or(&empty);
    if d.get("problems").and_then(|p| p.as_array()).map(|a| a.iter().any(|x| x.is_array())).unwrap_or(false) {
        return super::err::not_cloned("experimental theme editor: a problem shown with its fix");
    }
    let theme = super::jsv::string(d.get("theme"));
    let like = d.get("like").filter(|l| super::jsv::truthy(Some(l))).map(|l| format!(" on top of {}", super::jsv::string(Some(l)))).unwrap_or_default();
    let mut out = vec![Piece::Text(format!("[ok] made theme \"{theme}\"{like}"))];
    out.extend(missed_line(d));
    let rest: Map<String, Value> = d.iter().filter(|(k, _)| !["missed", "missedParts", "missedOn", "missedWhere"].contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    out.extend(change_fields(&rest));
    let ed = super::tables::P;
    out.push(Piece::Text(format!("Tip: {ed} set {theme} <thing> <value>, or {ed} how \"<what you want>\"")));
    out.push(Piece::Text(format!(
        "Look at it after each change (this changes nothing in your app): {ed} show {theme} --png writes themes/{theme}/preview.png (a sample page), sheet-overlays.png (each control at rest, hovered, focused and pressed at its top, then every menu, tooltip, popover and list, open) and a picture of each family of components the theme sets a part of (sheet-actions.png, the buttons, while it sets none) from real components, and --section <family> --png pictures any other family (actions, inputs, selection, navigation, feedback, data, containers); open the family pictures, preview.png and sheet-overlays.png and check them against the request"
    )));
    Ok(out)
}

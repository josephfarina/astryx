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

/// `valueText(v)`: a part value's final value as one short text.
fn value_text(v: &Value) -> String {
    match v {
        Value::Null => "no value".into(),
        Value::String(s) => s.clone(),
        Value::Object(m) => ["light", "dark"]
            .iter()
            .filter(|k| m.contains_key(**k))
            .map(|k| format!("{k} {}", m[*k].as_str().map(String::from).unwrap_or_else(|| "no value".into())))
            .collect::<Vec<_>>()
            .join(", "),
        other => super::jsv::string(Some(other)),
    }
}

/// `partValueBlocks(d)`: the text of `show --on`.
pub fn part_value_blocks(v: &Value) -> super::err::R<Vec<Piece>> {
    use crate::cli::format::{records_inline, Field, InlineOpts};
    const VARIANT_LINES: usize = 4;
    let d = &v["data"];
    let values: Vec<&Value> = d["values"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let drawn: Vec<&Value> = values.into_iter().filter(|x| !x["property"].as_str().unwrap_or("").starts_with("--")).collect();
    let rest: Vec<&Value> = drawn.iter().copied().filter(|x| x["when"].is_null() && x["state"].is_null()).collect();
    let rest_of = |p: &str| rest.iter().find(|x| x["property"].as_str() == Some(p)).map(|x| value_text(&x["value"]));
    let variants: Vec<&Value> = drawn.iter().copied().filter(|x| (!x["when"].is_null() || !x["state"].is_null()) && Some(value_text(&x["value"])) != rest_of(x["property"].as_str().unwrap_or(""))).collect();
    let id = |w: &str, x: &Value| format!("{w}|{}|{}|{}", super::jsv::string(Some(&x["state"])), super::jsv::string(Some(&x["property"])), value_text(&x["value"]));
    let alone: std::collections::HashSet<String> = variants.iter().map(|x| id(&super::jsv::string(Some(&x["when"])), x)).collect();
    let words_of = |x: &Value| -> Vec<String> {
        let when = x["when"].as_str().unwrap_or("").to_string();
        if super::jsv::truthy(x.get("notSettable")) {
            when.split(' ').map(|w| w.replacen('=', ":", 1)).collect()
        } else {
            when.split('+').map(String::from).collect()
        }
    };
    let shown: Vec<&Value> = variants.iter().copied().filter(|x| !words_of(x).iter().any(|w| Some(w.as_str()) != x["when"].as_str() && alone.contains(&id(w, x)))).collect();
    let row = |x: &Value| -> Vec<(String, Field)> {
        let mut r: Vec<(String, Field)> = vec![];
        if !x["when"].is_null() || !x["state"].is_null() {
            let parts: Vec<String> = [&x["when"], &x["state"]].iter().filter(|p| super::jsv::truthy(Some(p))).map(|p| super::jsv::string(Some(p))).collect();
            r.push(("when".into(), Field::Str(format!("{}{}", parts.join(" "), if super::jsv::truthy(x.get("notSettable")) { " (not settable)" } else { "" }))));
        }
        r.push(("property".into(), Field::Str(super::jsv::string(Some(&x["property"])))));
        r.push(("value".into(), Field::Str(value_text(&x["value"]))));
        let toks: Vec<String> = match &x["tokens"] {
            Value::Array(a) => a.iter().map(|t| super::jsv::string(Some(t))).collect(),
            Value::Object(m) => {
                let mut v: Vec<String> = vec![];
                for k in ["light", "dark"] {
                    for t in m.get(k).and_then(|a| a.as_array()).cloned().unwrap_or_default() {
                        let t = super::jsv::string(Some(&t));
                        if !v.contains(&t) {
                            v.push(t);
                        }
                    }
                }
                v
            }
            _ => vec![],
        };
        r.push(("tokens".into(), Field::Str(toks.join(" "))));
        r.push(("source".into(), Field::Str(super::jsv::string(Some(&x["source"])))));
        r
    };
    let mut out = vec![
        Piece::Block(section(
            &format!(
                "{} in {} ({} theme), at rest: {} value{}",
                super::jsv::string(Some(&d["part"])),
                super::jsv::string(Some(&d["theme"])),
                super::jsv::string(Some(&d["kind"])),
                rest.len(),
                if rest.len() == 1 { "" } else { "s" }
            ),
            None,
        )),
        Piece::Block(records_inline(&rest.iter().map(|x| row(x)).collect::<Vec<_>>(), &InlineOpts::default())),
    ];
    if !shown.is_empty() {
        out.push(Piece::Block(section(
            &format!(
                "in variants: {} value{} that differ{}",
                shown.len(),
                if shown.len() == 1 { "" } else { "s" },
                if shown.len() > VARIANT_LINES { format!(", the first {VARIANT_LINES} here (--json lists every value)") } else { String::new() }
            ),
            None,
        )));
        out.push(Piece::Block(records_inline(&shown.iter().take(VARIANT_LINES).map(|x| row(x)).collect::<Vec<_>>(), &InlineOpts::default())));
    }
    Ok(out)
}

/// `problemList(problems)`: what is wrong, then the command that fixes it.
pub(crate) fn problem_list(problems: &[Value]) -> Vec<Piece> {
    let items: Vec<Value> = problems
        .iter()
        .map(|p| {
            let problem = super::jsv::string(p.get("problem"));
            match p.get("fix").filter(|f| super::jsv::truthy(Some(f))) {
                Some(f) => Value::String(format!("{problem}\nfix: {}", super::jsv::string(Some(f)))),
                None => Value::String(problem),
            }
        })
        .collect();
    const SHOWN: usize = 8;
    let texts: Vec<String> = items.iter().take(SHOWN).map(|x| super::jsv::string(Some(x))).collect();
    let mut out = vec![Piece::Block(list(&texts))];
    if items.len() > SHOWN {
        out.push(Piece::Text(format!("and {} more (--json lists every one, each with its fix)", items.len() - SHOWN)));
    }
    out
}

/// The text of an undo's step back.
pub fn undo_step_text(v: &Value) -> super::err::R<Vec<Piece>> {
    let empty = Map::new();
    let d = v.get("data").and_then(|d| d.as_object()).unwrap_or(&empty);
    if d.get("action").and_then(|a| a.as_str()) != Some("step") {
        return change_text(v);
    }
    let new: Vec<Value> = d.get("newProblems").and_then(|p| p.as_array()).cloned().unwrap_or_default();
    let rest: Map<String, Value> = d.iter().filter(|(k, _)| *k != "newProblems").map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut out = vec![Piece::Text(format!(
        "[ok] {}: undid {}{}{}",
        super::jsv::string(d.get("theme")),
        d.get("undid").filter(|u| !u.is_null()).map(|u| super::jsv::string(Some(u))).unwrap_or_else(|| "the last change".into()),
        d.get("refusedBefore").filter(|r| super::jsv::truthy(Some(r))).map(|r| format!(" ({})", super::jsv::string(Some(r)))).unwrap_or_default(),
        if new.is_empty() { String::new() } else { format!(", but it made {} new problem{}:", new.len(), if new.len() > 1 { "s" } else { "" }) }
    ))];
    if !new.is_empty() {
        out.extend(problem_list(&new));
    }
    out.extend(change_fields(&rest));
    Ok(out)
}

/// `changeBlocks(r)`: the receipt of a set, a status line, then the change
/// data.
pub fn change_text(v: &Value) -> super::err::R<Vec<Piece>> {
    let empty = Map::new();
    let d = v.get("data").and_then(|d| d.as_object()).unwrap_or(&empty);
    let undo = d.get("action").and_then(|a| a.as_str()) == Some("undo");
    if !(undo || d.get("action").and_then(|a| a.as_str()) == Some("set")) {
        return super::err::not_cloned("experimental theme editor: the receipt of a change");
    }
    let notes: Vec<String> = d.get("notes").and_then(|n| n.as_array()).map(|a| a.iter().map(|x| super::jsv::string(Some(x))).collect()).unwrap_or_default();
    let unchanged = notes.iter().any(|n| n.starts_with("no change: "));
    let drawn_already = notes.iter().any(|n| n.starts_with("no change: ") && n.contains(" already draws "));
    let mut setting = d.get("setting").and_then(|x| x.as_object()).cloned().unwrap_or_default();
    // A dial on a part (`corners large --on card`) says what it drew there,
    // when that is a value or two.
    let step_on = if !undo && setting.get("source").and_then(|x| x.as_str()) == Some("dial") { setting.get("on").and_then(|x| x.as_str()).map(String::from) } else { None };
    let drawn_on: Vec<String> = match &step_on {
        Some(on) => d.get("styled").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).filter_map(|x| x.strip_prefix(&format!("{on}: ")).map(String::from)).collect()).unwrap_or_default(),
        None => vec![],
    };
    let drawn_as = if drawn_on.len() <= 2 { drawn_on } else { vec![] };
    if let Some(Value::String(val)) = setting.get("value").cloned() {
        let escaped = super::jsr::replace_with(r"[\u00A0\u00AB\u00BB\u2000-\u200B\u2018-\u201F\u2039\u203A\u202F\u3000\u300C-\u300F]", "g", &val, |m, _| {
            let c = m[0].unwrap_or("").chars().next().map(|c| c as u32).unwrap_or(0);
            format!("\\{:X} ", c)
        });
        setting.insert("value".into(), Value::String(escaped));
    }
    let theme = super::jsv::string(d.get("theme"));
    // A box shorthand written as its sides names the value typed and each
    // side written.
    let typed = d.get("asSides").and_then(|x| x.as_object()).map(|a| {
        let mut shown = setting.clone();
        shown.insert("thing".into(), a.get("thing").cloned().unwrap_or(Value::Null));
        shown.insert("value".into(), a.get("value").cloned().unwrap_or(Value::Null));
        let sides = a.get("sides").and_then(|x| x.as_array()).map(|l| l.iter().map(|x| format!("{} {}", super::jsv::string(x.get("thing")), super::jsv::string(x.get("value")))).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        format!("{} ({sides})", super::compile::saved::describe(&shown))
    });
    let done = if unchanged && !undo && drawn_already {
        format!("[no change] {theme}: {} already shows; nothing written", super::compile::saved::describe(&setting))
    } else if undo {
        let also: Vec<Value> = d.get("alsoRemoved").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let also_text = if also.is_empty() {
            String::new()
        } else {
            format!(
                " and {} (it was listed {})",
                also.iter().map(|x| crate::json::stringify(x.get("value").unwrap_or(&Value::Null), 0)).collect::<Vec<_>>().join(", "),
                if also.len() == 1 { "twice".to_string() } else { format!("{} times", also.len() + 1) }
            )
        };
        format!(
            "[ok] {theme}: removed {}{also_text}; now {} applies",
            super::compile::saved::describe(&setting),
            d.get("now").filter(|n| !n.is_null()).map(|n| super::jsv::string(Some(n))).unwrap_or_else(|| "the base theme's value".into())
        )
    } else if unchanged && !undo {
        format!("[ok] {theme}: {} was already set; nothing changed", typed.clone().unwrap_or_else(|| super::compile::saved::describe(&setting)))
    } else {
        match d.get("was").filter(|w| !w.is_null()) {
        Some(w) => format!("[ok] {theme}: {} {} -> {}", super::jsv::string(setting.get("thing")), super::jsv::string(Some(w)), super::jsv::string(setting.get("value"))),
        None => format!("[ok] {theme}: {}{}", typed.clone().unwrap_or_else(|| super::compile::saved::describe(&setting)), if drawn_as.is_empty() { String::new() } else { format!(" (drawn as {})", drawn_as.join(", ")) }),
    }
    };
    let arr = |k: &str| d.get(k).and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let new = arr("newProblems");
    let left = arr("leftProblems");
    let left_out = arr("leftOut");
    let fonts = arr("fontNotLoaded");
    let status = if new.is_empty() { done } else { format!("{done}, but it made {} new problem{}:", new.len(), if new.len() > 1 { "s" } else { "" }) };
    let mut out = vec![Piece::Text(status)];
    if !new.is_empty() {
        out.extend(problem_list(&new));
    }
    if !left.is_empty() {
        out.push(Piece::Text(format!("still failing after this change ({}):", left.len())));
        out.extend(problem_list(&left));
    }
    if !fonts.is_empty() {
        let items: Vec<String> = fonts
            .iter()
            .map(|x| {
                let mut lines = vec![format!("{} is not installed, so the pictures and the app draw the next font in the stack until it is", super::jsv::string(x.get("family")))];
                lines.extend(x.get("run").and_then(|r| r.as_array()).map(|a| a.iter().map(|y| super::jsv::string(Some(y))).collect::<Vec<_>>()).unwrap_or_default());
                lines.join("\n")
            })
            .collect();
        out.push(Piece::Block(list(&items)));
    }
    if !left_out.is_empty() {
        let items: Vec<String> = left_out
            .iter()
            .map(|x| {
                let mut lines = vec![super::jsv::string(x.get("note"))];
                lines.extend(x.get("run").and_then(|r| r.as_array()).map(|a| a.iter().map(|y| super::jsv::string(Some(y))).collect::<Vec<_>>()).unwrap_or_default());
                lines.join("\n")
            })
            .collect();
        out.push(Piece::Block(list(&items)));
    }
    out.extend(missed_line(d));
    let skip = ["newProblems", "leftProblems", "leftOut", "fontNotLoaded", "missed", "missedParts", "missedOn", "missedWhere", "missedNew"];
    let rest: Map<String, Value> = d.iter().filter(|(k, _)| !skip.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    out.extend(change_fields(&rest));
    Ok(out)
}

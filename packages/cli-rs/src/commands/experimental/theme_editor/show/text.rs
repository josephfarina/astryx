//! `showBlocks(d)` (clients/cli/commands/experimental/theme.mjs): the text
//! of `show`: the plain fields, each setting as named fields, the colors,
//! the misses (six with their lines, the rest counted), the color files,
//! and last the problems the theme has now, each with its fix.

use crate::cli::format::{list, record, record_json, section, Field};
use crate::commands::experimental::theme::project::{block_records, flat_record};
use crate::commands::experimental::theme_editor::err::R;
use crate::commands::experimental::theme_editor::jsv::string;
use crate::commands::experimental::theme_editor::render::{problem_list, project, Piece};
use crate::json::{Map, Value};
use indexmap::IndexSet;

fn arr(d: &Map<String, Value>, k: &str) -> Vec<Value> {
    d.get(k).and_then(|v| v.as_array()).cloned().unwrap_or_default()
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n > 1 { many.to_string() } else { one.to_string() }
}

/// The text of `show`'s answer.
pub fn show_text(v: &Value) -> R<Vec<Piece>> {
    let empty = Map::new();
    let d = v.get("data").and_then(|d| d.as_object()).unwrap_or(&empty);
    let skip = ["settings", "colors", "colorNotes", "colorFiles", "unreached", "missed", "problems", "openProblems", "look"];
    let rest: Map<String, Value> = d.iter().filter(|(k, _)| !skip.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut parts = project(&rest).into_iter();
    let head = parts.next();
    let others: Vec<Piece> = parts.collect();
    let look_line = || -> Vec<Piece> {
        match d.get("look").filter(|l| crate::commands::experimental::theme_editor::jsv::truthy(Some(l))) {
            Some(l) => vec![Piece::Block(record(&[("look".to_string(), Field::from_json(l))]))],
            None => vec![],
        }
    };
    let mut out: Vec<Piece> = look_line();
    out.extend(head);
    // Each setting as named fields: its whole scope, the parts it reaches,
    // and what a stronger setting hides of it.
    let settings = arr(d, "settings");
    if !settings.is_empty() {
        out.push(Piece::Block(section("settings:", None)));
        out.push(Piece::Block(block_records(&settings.iter().map(flat_record).collect::<Vec<_>>())));
    }
    out.extend(others);
    let colors = arr(d, "colors");
    if !colors.is_empty() {
        out.push(Piece::Block(section("colors:", None)));
        for c in &colors {
            let mut cs = Map::new();
            cs.insert("color".into(), c.get("color").cloned().unwrap_or(Value::Null));
            cs.insert("seed".into(), c.get("seed").cloned().unwrap_or(Value::Null));
            out.push(Piece::Block(record_json(&Value::Object(cs), None)));
            out.push(Piece::Block(record_json(c.get("tokens").unwrap_or(&Value::Null), None)));
        }
    }
    let color_notes: Vec<String> = arr(d, "colorNotes").iter().map(|x| string(Some(x))).collect();
    if !color_notes.is_empty() {
        out.push(Piece::Block(section("colorNotes:", None)));
        out.push(Piece::Block(list(&color_notes)));
    }
    // What the theme's own changes did not reach, counted, six with the
    // line that reaches each.
    let missed = arr(d, "missed");
    let part_of = |m: &Value| string(m.get("part"));
    if !missed.is_empty() {
        let on: IndexSet<String> = missed.iter().map(part_of).collect();
        out.push(Piece::Block(section(
            &format!(
                "missed ({} miss{} on {} part{} the theme's own changes did not reach; each line reaches one):",
                missed.len(),
                plural(missed.len(), "", "es"),
                on.len(),
                plural(on.len(), "", "s")
            ),
            None,
        )));
        out.push(Piece::Text(
            missed
                .iter()
                .take(6)
                .map(|m| {
                    format!(
                        "- {}{}: {}\n  line: {}",
                        part_of(m),
                        m.get("state").filter(|s| crate::commands::experimental::theme_editor::jsv::truthy(Some(s))).map(|s| format!(" ({})", string(Some(s)))).unwrap_or_default(),
                        string(m.get("why")),
                        string(m.get("line"))
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        ));
    }
    // The rest, each said for what it is: the misses beyond the six shown,
    // and the parts with no miss whose fill or text color is still the
    // base's.
    let hidden = missed.iter().skip(6).collect::<Vec<_>>();
    let missed_names: IndexSet<String> = missed.iter().map(part_of).collect();
    let still = arr(d, "unreached").iter().filter(|p| !missed_names.contains(&string(Some(p)))).count();
    let hidden_parts: IndexSet<String> = hidden.iter().map(|m| part_of(m)).collect();
    let mut said: Vec<String> = vec![];
    if !hidden.is_empty() {
        said.push(format!("{} more miss{} (on {} part{})", hidden.len(), plural(hidden.len(), "", "es"), hidden_parts.len(), plural(hidden_parts.len(), "", "s")));
    }
    if still > 0 {
        said.push(format!("{still} more part{} whose fill or text color is still the base's", plural(still, "", "s")));
    }
    if !said.is_empty() {
        out.push(Piece::Block(record(&[("unreached".to_string(), Field::Str(format!("{} (show --json lists each)", said.join(", and "))))])));
    }
    match d.get("colorFiles").filter(|c| crate::commands::experimental::theme_editor::jsv::truthy(Some(c))) {
        Some(c) => {
            out.push(Piece::Block(section("colorFiles:", None)));
            out.push(Piece::Block(record_json(c, None)));
        }
        None => out.push(Piece::Block(record(&[("colorFiles".to_string(), Field::Str("none".into()))]))),
    }
    // Last, so the end of the output names what the theme still gets wrong.
    let open = arr(d, "openProblems");
    if !open.is_empty() {
        let fixable = open.iter().filter(|p| crate::commands::experimental::theme_editor::jsv::truthy(p.get("fix"))).count();
        let tail = if fixable == open.len() {
            "; each fix line fixes one".to_string()
        } else if fixable > 0 {
            format!("; {fixable} with a fix line that fixes it, the rest with none (no one line fixes those alone)")
        } else {
            "; none has a fix line (no one line fixes these alone)".to_string()
        };
        out.push(Piece::Block(section(&format!("openProblems: {} the theme has now{tail}", open.len()), None)));
        out.extend(problem_list(&open));
    }
    out.extend(look_line());
    Ok(out)
}

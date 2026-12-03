//! `astryx experimental icon` and its subcommands: port of
//! `clients/cli/commands/experimental/icon.mjs` over `api.rs`.

pub mod add;
pub mod api;
pub mod authoring;
pub mod generated;
pub mod library;
pub mod looks;
pub mod meanings;
pub mod ranking;
pub mod refresh;
pub mod use_set;
pub mod writer;

use crate::cli::command::{BareAnswer, CmdResult, ErrorOpts, Invocation, OptSource, Out, Suggestion};
use crate::cli::env::{cli_invocation, format_cli_command_at};
use crate::cli::format::{json_fields, list, record, records, section, text, Block, Field, Fields};
use crate::json::{Map, Value};
use api::{ierr, refuse_ignored_pairs, IconError, IconOptions, IconResult};

/// The lowest search score of a whole-word match: an exact name or meaning
/// (80 or 90), or a definition the set maps to the icon (100).
const WHOLE_WORD: f64 = 80.0;

/// How many missing icons an `add --all` receipt names in text.
const MISSING_SHOWN: usize = 10;

/// The most related definitions a text answer names.
const RELATED_SHOWN: usize = 4;

fn fail(out: &mut Out, e: IconError) -> CmdResult {
    out.cli_error(&e.message, ErrorOpts::code(&e.code).suggestions(e.suggestions))
}

fn cwd_of(inv: &Invocation) -> String {
    inv.cwd.to_string_lossy().to_string()
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().map(crate::cli::format::js_string).collect()).unwrap_or_default()
}

fn st(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

/// The words, as Commander passes the variadic `[words...]`.
fn query_of(inv: &Invocation) -> Option<String> {
    match inv.args.first() {
        Some(crate::cli::command::Arg::Many(v)) => Some(v.join(" ")),
        Some(crate::cli::command::Arg::One(s)) => Some(s.clone()),
        _ => None,
    }
}

/// `relatedText(relatives)`: up to four related definitions, each with what
/// it means, as one short line.
fn related_text(relatives: &Value) -> String {
    let all = relatives.as_array().cloned().unwrap_or_default();
    let shown: Vec<String> = all
        .iter()
        .take(RELATED_SHOWN)
        .map(|each| {
            let d = st(each, "description");
            format!("{} ({})", st(each, "definition"), d.strip_suffix('.').unwrap_or(&d))
        })
        .collect();
    let more = all.len() - shown.len();
    format!("{}{}", shown.join("; "), if more > 0 { format!("; {more} more") } else { String::new() })
}

pub fn run(inv: &Invocation, out: &mut Out) -> CmdResult {
    let cwd = cwd_of(inv);
    // Number(), not parseInt(): the API refuses `1.5` and `5abc`.
    let o = IconOptions {
        list: inv.flag("list"),
        set: inv.opt_str("set").map(String::from),
        limit: inv.opt_str("limit").map(api::js_number),
        all_icons: inv.flag("allIcons"),
        definitions: inv.flag("definitions"),
    };
    let query = query_of(inv);
    match api::icon(query.as_deref(), &o, &cwd) {
        Ok(r) => {
            print_answer(&inv.cwd, inv.json(), r, out);
            Ok(())
        }
        Err(e) => fail(out, e),
    }
}

/// `printAnswer(result)`: the finder's answer, as JSON or as text.
fn print_answer(cwd: &std::path::Path, json: bool, result: IconResult, out: &mut Out) {
    if json {
        match result {
            IconResult::List(d) => out.json_out("icon.list", None, d, None),
            IconResult::Definitions(d) => out.json_out("icon.definitions", None, d, None),
            IconResult::SetIcons(d) => out.json_out("icon.setIcons", None, d, None),
            IconResult::Search(d) => out.json_out("icon.search", None, d, None),
            IconResult::Detail { package, data } => out.json_out("icon.detail", Some(Value::String(package)), data, None),
        }
        return;
    }
    let run = cli_invocation(cwd);
    match result {
        IconResult::Definitions(d) => {
            let defs = d["definitions"].as_array().cloned().unwrap_or_default();
            let set = d.get("set").and_then(|v| v.as_str()).map(String::from);
            let templates = |e: &Value| e.get("templates").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let unmapped_used = defs
                .iter()
                .filter(|e| e.get("mapped") == Some(&Value::Bool(false)) && e.get("fallback").is_none() && templates(e) > 0.0)
                .count();
            let built = defs.iter().filter(|e| e["builtIn"] == Value::Bool(true)).count();
            let items: Vec<String> = defs
                .iter()
                .map(|e| {
                    let mut marks = vec![if e["builtIn"] == Value::Bool(true) { "built-in".to_string() } else { "optional".to_string() }];
                    if let Some(g) = e.get("group").and_then(|v| v.as_str()) {
                        marks.push(format!("group {g}"));
                    }
                    let n = templates(e);
                    if n > 0.0 {
                        marks.push(format!("{} {}", crate::json::js_number_to_string(n), if n == 1.0 { "template" } else { "templates" }));
                    }
                    match e.get("mapped") {
                        Some(Value::Bool(true)) => marks.push("mapped".into()),
                        Some(Value::Bool(false)) => marks.push(match e.get("fallback").and_then(|v| v.as_str()) {
                            Some(f) => format!("drawn as {f}"),
                            None => "not mapped".into(),
                        }),
                        _ => {}
                    }
                    if let Some(r) = e.get("replaces").and_then(|v| v.as_str()) {
                        marks.push(format!("replaces {r}"));
                    }
                    format!("{} [{}]: {} Words: {}.", st(e, "name"), marks.join(", "), st(e, "description"), strs(&e["words"]).join(", "))
                })
                .collect();
            let mut blocks = vec![
                section(
                    &format!(
                        "Icon meanings ({}, {built} built-in){}",
                        defs.len(),
                        set.as_ref().map(|s| format!(", checked against {s}")).unwrap_or_default()
                    ),
                    None,
                ),
                list(&items),
            ];
            if let Some(s) = set.as_ref().filter(|_| unmapped_used > 0) {
                blocks.push(text(&format!(
                    "{s} does not map {unmapped_used} {} that templates use; a copied template shows a placeholder for each.",
                    if unmapped_used == 1 { "meaning" } else { "meanings" }
                )));
            }
            blocks.push(text(&format!(
                "Built-in meanings are the ones every set maps; \"N templates\" counts the bundled templates that use one. Map one: {run} experimental icon map <definition> <icon id> --set <set>"
            )));
            out.emit(&blocks);
        }
        IconResult::SetIcons(d) => {
            let set = st(&d, "set");
            let icons = d["icons"].as_array().cloned().unwrap_or_default();
            let items: Vec<String> = icons
                .iter()
                .map(|e| {
                    let defs = strs(&e["definitions"]);
                    format!(
                        "{}: {}{}",
                        st(e, "id"),
                        strs(&e["words"]).join(", "),
                        if defs.is_empty() { String::new() } else { format!(" = {}", defs.join(", ")) }
                    )
                })
                .collect();
            out.emit(&[
                section(&format!("Icons in {set} ({})", crate::cli::format::js_string(&d["iconCount"])), None),
                list(&items),
                text(&format!("Map one: {run} experimental icon map <definition> <id> --set {set}")),
            ]);
        }
        IconResult::Search(d) => print_search(cwd, &run, &d, out),
        IconResult::Detail { data, .. } => {
            let variants = data["variants"].as_array().cloned().unwrap_or_default();
            let mut blocks = vec![record(&json_fields(&data, Some(&["set", "id", "package", "module", "export", "import", "words", "definitions"])))];
            if !variants.is_empty() {
                blocks.push(section("Other variants", None));
                blocks.push(records(&variants.iter().map(|v| json_fields(v, Some(&["variant", "module", "export", "import"]))).collect::<Vec<_>>()));
            }
            let first = data["words"].as_array().and_then(|a| a.first()).map(crate::cli::format::js_string).unwrap_or_else(|| "undefined".into());
            blocks.push(text(&format!("More icons: {}", format_cli_command_at(cwd, &format!("astryx experimental icon {first}")))));
            out.emit(&blocks);
        }
        IconResult::List(d) => print_list(cwd, &run, &d, out),
    }
}

fn print_search(cwd: &std::path::Path, run: &str, d: &Value, out: &mut Out) {
    let q = st(d, "query");
    let matches = d["matches"].as_array().cloned().unwrap_or_default();
    if let Some(next) = d.get("next").and_then(|v| v.as_str()) {
        let definitions = d.get("definitions").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let built: Vec<&Value> = definitions.iter().filter(|e| e["builtIn"] == Value::Bool(true)).collect();
        let others: Vec<&Value> = definitions.iter().filter(|e| e["builtIn"] != Value::Bool(true)).collect();
        let line = |e: &&Value| format!("{}: {}", st(e, "name"), st(e, "description"));
        let mut blocks = vec![text(&format!("No icon set is installed, so no icon matches \"{q}\"."))];
        if !built.is_empty() {
            blocks.push(text("Core draws these names with no set; pass one to a component's icon prop:"));
            blocks.push(list(&built.iter().map(line).collect::<Vec<_>>()));
        }
        if !others.is_empty() {
            blocks.push(text("Icon meanings that match; an icon set draws them once one is installed:"));
            blocks.push(list(&others.iter().map(line).collect::<Vec<_>>()));
        }
        if let Some(first) = definitions.first() {
            if let Some(rel) = first.get("relatives") {
                blocks.push(text(&format!("Related to {}: {}", st(first, "name"), related_text(rel))));
            }
        }
        blocks.push(text(&format!("[next] {}", crate::discovery::package_manager::prefix_cli_commands(next, &cli_invocation(cwd), None))));
        out.emit(&blocks);
        return;
    }
    if matches.is_empty() {
        out.emit(&[text(&format!("No icons match \"{q}\".")), text(&format!("See the installed sets: {run} experimental icon --list"))]);
        return;
    }
    let count = d["matchCount"].as_u64().unwrap_or(0) as usize;
    let heading =
        if count > matches.len() { format!("Icons for \"{q}\" ({} of {count})", matches.len()) } else { format!("Icons for \"{q}\" ({})", matches.len()) };
    let rows: Vec<Fields> = matches
        .iter()
        .enumerate()
        .map(|(at, m)| {
            let mut obj = m.as_object().cloned().unwrap_or_default();
            let variants = obj.shift_remove("variants").and_then(|v| v.as_array().cloned()).unwrap_or_default();
            let look = obj.shift_remove("look");
            let relatives = obj.shift_remove("relatives");
            // Only the first match names its related definitions, so the
            // answer stays short.
            if let Some(rel) = relatives.filter(|_| at == 0) {
                obj.insert("relatives".into(), Value::String(related_text(&rel)));
            }
            if let Some(look) = look.filter(|l| l.is_object()) {
                let used = look.get("used").and_then(|v| v.as_str()).unwrap_or("its one look").to_string();
                obj.insert("look".into(), Value::String(format!("no {} look; draws {used}", st(&look, "asked"))));
            }
            if !variants.is_empty() {
                obj.insert(
                    "variant".into(),
                    Value::String(variants.iter().map(|v| format!("{} ({})", st(v, "variant"), st(v, "export"))).collect::<Vec<_>>().join(", ")),
                );
            }
            json_fields(
                &Value::Object(obj),
                Some(&["set", "id", "package", "import", "meaningImport", "look", "words", "definitions", "relatives", "variant", "reason"]),
            )
        })
        .collect();
    out.emit(&[section(&heading, None), records(&rows), text(&format!("Read one with its variants: {run} experimental icon <set>/<id>"))]);
}

fn print_list(cwd: &std::path::Path, run: &str, d: &Value, out: &mut Out) {
    let sets = d["sets"].as_array().cloned().unwrap_or_default();
    let order = strs(&d["order"]);
    let variant = d.get("variant").and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(String::from);
    let next = d.get("next").and_then(|v| v.as_str()).map(String::from);
    let mut head: Fields = vec![("status".into(), Field::from_json(&d["status"])), ("projectSet".into(), Field::from_json(&d["projectSet"]))];
    if order.len() > 1 {
        head.push(("order".into(), Field::Str(order.join(" > "))));
    }
    if let Some(v) = &variant {
        head.push(("variant".into(), Field::Str(v.clone())));
    }
    head.push(("reason".into(), Field::from_json(&d["reason"])));
    let mut blocks: Vec<Block> = vec![section("Icon sets", None), record(&head)];
    if let Some(n) = &next {
        blocks.push(text(&if sets.is_empty() {
            format!("[next] {}", crate::discovery::package_manager::prefix_cli_commands(n, &cli_invocation(cwd), None))
        } else {
            format!("[warn] {n}")
        }));
    }
    if !sets.is_empty() {
        let rows: Vec<Fields> = sets
            .iter()
            .map(|s| {
                let cov = &s["coverage"];
                let get = |k: &str| Field::from_json(&s[k]);
                let default = s["default"].get("variant").and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(String::from);
                let variants = if s["variants"].is_array() { strs(&s["variants"]).join("/") } else { String::new() };
                let mut f: Fields = vec![
                    ("name".into(), get("name")),
                    ("displayName".into(), get("displayName")),
                    ("package".into(), get("package")),
                    ("license".into(), get("license")),
                    ("iconCount".into(), get("iconCount")),
                    ("default".into(), Field::from(default)),
                    ("variants".into(), Field::Str(variants)),
                ];
                if variant.is_some() {
                    f.push(("look".into(), get("look")));
                }
                f.extend([
                    (
                        "builtIn".to_string(),
                        Field::Str(format!(
                            "{}/{}",
                            crate::cli::format::js_string(&cov["builtIn"]["mapped"]),
                            crate::cli::format::js_string(&cov["builtIn"]["total"])
                        )),
                    ),
                    (
                        "definitions".to_string(),
                        Field::Str(format!(
                            "{}/{}",
                            crate::cli::format::js_string(&cov["astryx"]["mapped"]),
                            crate::cli::format::js_string(&cov["astryx"]["total"])
                        )),
                    ),
                    ("own".to_string(), Field::from_json(&cov["own"])),
                    ("missing".to_string(), Field::from_json(&cov["builtIn"]["missing"])),
                    ("role".to_string(), get("role")),
                    ("project".to_string(), get("project")),
                    ("description".to_string(), get("description")),
                ]);
                f
            })
            .collect();
        blocks.push(records(&rows));
    }
    let withdrawn = d["withdrawn"].as_array().cloned().unwrap_or_default();
    if !withdrawn.is_empty() {
        blocks.push(section("Withdrawn", None));
        blocks.push(list(&withdrawn.iter().map(|w| format!("{}/{}: {}", st(w, "package"), st(w, "name"), st(w, "reason"))).collect::<Vec<_>>()));
    }
    // With no set installed, the finder has nothing to find: `next` says
    // what to do.
    if !(next.is_some() && sets.is_empty()) {
        blocks.push(text(&format!("Find one: {run} experimental icon <words>")));
    }
    out.emit(&blocks);
}

/// The group's answer for a subcommand called bare (`bareSubcommand`): an
/// icon ask for the subcommand's own name, answered only when an icon or,
/// with no set installed, a definition matches the whole name.
pub fn bare_subcommand(sub: &crate::cli::program::Node, cwd: &std::path::Path, json: bool, out: &mut Out) -> BareAnswer {
    let name = sub.name.clone();
    let cwd_s = cwd.to_string_lossy().to_string();
    let o = IconOptions { list: false, set: None, limit: None, all_icons: false, definitions: false };
    let result = api::icon(Some(&name), &o, &cwd_s).ok();
    let found = match &result {
        Some(IconResult::Search(d)) => {
            if d.get("next").is_some() {
                let docs: Vec<Value> =
                    crate::discovery::icon_definition_discovery::astryx_icon_definitions().definitions.iter().map(|d| d.doc.clone()).collect();
                api::definition_matches(&name, &docs, None, &Vec::new).iter().any(|(_, score)| *score >= WHOLE_WORD)
            } else {
                d["matches"].as_array().is_some_and(|a| a.iter().any(|m| m["score"].as_f64().unwrap_or(0.0) >= WHOLE_WORD))
            }
        }
        _ => false,
    };
    let Some(result) = result.filter(|_| found) else {
        return BareAnswer::Suggestion(Suggestion::new("astryx experimental icon <words>", "find an icon by meaning"));
    };
    print_answer(cwd, json, result, out);
    if !json {
        out.emit(&[text(&format!(
            "`{name}` is also a subcommand: {}",
            format_cli_command_at(cwd, &format!("astryx experimental icon {name} {}", sub.usage_str()))
        ))]);
    }
    BareAnswer::Result
}

/// `calledBare(cmd)`: no arguments, and no options given except the
/// program's own; a parent group's options count too.
fn called_bare(inv: &Invocation) -> bool {
    if !inv.all_args.is_empty() {
        return false;
    }
    let given = |m: &indexmap::IndexMap<String, OptSource>| m.values().any(|s| *s == OptSource::Cli);
    !given(&inv.opt_sources) && !inv.parent_sources.iter().any(|(n, m)| !n.is_empty() && given(m))
}

/// `run(cmd, call, print)`: one authoring call and its receipt, or its error.
/// A call made bare that fails gets the group's answer for it instead, when
/// it has one.
fn run_authoring(inv: &Invocation, out: &mut Out, call: Result<(String, Value), IconError>, print: &dyn Fn(&mut Out, &str, &Value)) -> CmdResult {
    match call {
        Ok((kind, data)) => {
            if inv.json() {
                out.json_out(&kind, None, data, None);
            } else {
                print(out, &kind, &data);
            }
            Ok(())
        }
        Err(e) => {
            let bare = answer_bare_subcommand(inv, out);
            if let Some(BareAnswer::Result) = bare {
                return Ok(());
            }
            let mut suggestions = e.suggestions.clone();
            if let Some(BareAnswer::Suggestion(s)) = bare {
                suggestions.push(s);
            }
            out.cli_error(&e.message, ErrorOpts::code(&e.code).suggestions(suggestions))
        }
    }
}

/// `answerBareSubcommand(cmd)`.
fn answer_bare_subcommand(inv: &Invocation, out: &mut Out) -> Option<BareAnswer> {
    if !called_bare(inv) {
        return None;
    }
    let node = crate::cli::program::root().at(&inv.name)?;
    let refuses = node.outside_project.as_ref().and_then(|v| v.as_str()) == Some("refuse")
        && crate::discovery::release::is_outside_project(&inv.cwd.to_string_lossy())
        && !inv.cwd.ancestors().any(|d| d.join("package.json").exists());
    if refuses {
        return None;
    }
    Some(bare_subcommand(node, &inv.cwd, inv.json(), out))
}

/// The set an authoring subcommand edits: its own `--set`, else the parent's.
fn set_of(inv: &Invocation) -> Option<String> {
    // `experimental icon` declares --set too, so a --set written after the
    // subcommand's name lands on the parent.
    inv.opt_str("set").map(String::from).or_else(|| match inv.parent_opt("experimental icon", "set") {
        Some(crate::cli::command::OptValue::Str(s)) => Some(s.clone()),
        _ => None,
    })
}

fn passed(v: Option<&str>) -> bool {
    v.is_some_and(|s| !s.is_empty())
}

/// The receipt line for a data file whose `module` the command rewrote after
/// a package rename.
fn module_update_lines(data: &Value) -> Vec<Block> {
    match data.get("moduleUpdate").filter(|v| v.is_object()) {
        Some(u) => vec![text(&format!(
            "{} module to \"{}\" (was \"{}\"), from the package name in package.json.",
            if data.get("dryRun") == Some(&Value::Bool(true)) { "[plan] Would update" } else { "[ok] Updated" },
            st(u, "module"),
            st(u, "previous")
        ))],
        None => vec![],
    }
}

/// The receipt lines for `map` keys a write renamed.
fn replaced_key_lines(data: &Value) -> Vec<Block> {
    data.get("replacedKeys")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .map(|each| {
            let d = st(each, "definition");
            text(&format!("[ok] Renamed map key \"{}\" to \"{d}\": \"{d}\" replaced that meaning.", st(each, "key")))
        })
        .collect()
}

/// The receipt's last line when the set leaves template meanings unmapped.
fn template_meanings_lines(cwd: &std::path::Path, data: &Value, set: &str) -> Vec<Block> {
    let Some(tm) = data.get("templateMeanings").filter(|v| v.is_object()) else { return vec![] };
    let unmapped: Vec<meanings::TemplateMeaning> = tm
        .get("unmapped")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .map(|e| meanings::TemplateMeaning {
            definition: st(e, "definition"),
            templates: e.get("templates").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
        })
        .collect();
    match meanings::template_meanings_line(&unmapped, set, &cli_invocation(cwd)) {
        Some(line) => vec![text(&format!("[next] {line}"))],
        None => vec![],
    }
}

pub fn use_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let cwd = cwd_of(inv);
    let selector = inv.arg(0).map(String::from);
    let backups = inv.opt_list("backup").unwrap_or_default();
    let variant = inv.opt_str("variant").map(String::from);
    let call = use_set::icon_use(selector.as_deref(), &cwd, &backups, variant.as_deref()).map(|d| ("icon.use".to_string(), d));
    let cwd_p = inv.cwd.clone();
    run_authoring(inv, out, call, &move |out, _, data| use_set::print_use(&cwd_p, out, data))
}

pub fn map_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let cwd = cwd_of(inv);
    let definition = inv.arg(0);
    let icon = inv.arg(1);
    let remove = inv.flag("remove");
    let pairs = inv.opt_list("pairs");
    let call = (|| -> Result<(String, Value), IconError> {
        api::refuse_outside_project(&cwd, "experimental icon map", "the icon-set package")?;
        // `--pairs` names every entry itself, and `--remove` names no icon.
        refuse_ignored_pairs(
            &[("a definition", passed(definition)), ("an icon", passed(icon)), ("--remove", remove), ("--pairs", pairs.is_some())],
            &[("--pairs", "a definition"), ("--pairs", "an icon"), ("--pairs", "--remove"), ("--remove", "an icon")],
        )?;
        if let Some(p) = &pairs {
            let d = writer::icon_map_many(&cwd, set_of(inv).as_deref(), p)?;
            return Ok(("icon.mapMany".into(), writer::with_template_meanings(d, &cwd)));
        }
        let d = writer::icon_map(&cwd, set_of(inv).as_deref(), definition, icon, remove)?;
        Ok(("icon.map".into(), writer::with_template_meanings(d, &cwd)))
    })();
    let cwd_p = inv.cwd.clone();
    run_authoring(inv, out, call, &move |out, kind, data| {
        let mut blocks: Vec<Block> = Vec::new();
        if kind == "icon.mapMany" {
            let entries = data["entries"].as_array().cloned().unwrap_or_default();
            let n = entries.iter().filter(|e| e["changed"] == Value::Bool(true)).count();
            let lines: Vec<String> = entries
                .iter()
                .map(|e| {
                    let icon = st(e, "icon");
                    let was = match e["previous"].as_str() {
                        Some(p) if p == icon => " (unchanged)".to_string(),
                        Some(p) if !p.is_empty() => format!(" (was \"{p}\")"),
                        _ => " (was not mapped)".to_string(),
                    };
                    format!("{} = \"{icon}\"{was}", st(e, "definition"))
                })
                .collect();
            blocks.push(text(&format!("[ok] {n} of {} map entries changed in {}.", entries.len(), st(data, "file"))));
            blocks.push(list(&lines));
        } else {
            // The entry line reads `previous` and `icon`: a write can come
            // from a package rename alone.
            let def = st(data, "definition");
            let file = st(data, "file");
            let prev = data.get("previous").and_then(|v| v.as_str()).map(String::from);
            let line = match data.get("icon").and_then(|v| v.as_str()) {
                None => match prev {
                    Some(p) => format!("[ok] Removed map.{def} (was \"{p}\") from {file}."),
                    None => format!("[ok] {file} has no map.{def}."),
                },
                Some(icon) => {
                    if prev.as_deref() != Some(icon) {
                        let was = prev.filter(|p| !p.is_empty()).map(|p| format!(" (was \"{p}\")")).unwrap_or_default();
                        format!("[ok] map.{def} = \"{icon}\" in {file}{was}.")
                    } else {
                        format!("[ok] map.{def} is already \"{icon}\".")
                    }
                }
            };
            blocks.push(text(&line));
        }
        blocks.extend(module_update_lines(data));
        blocks.extend(replaced_key_lines(data));
        blocks.extend(template_meanings_lines(&cwd_p, data, &st(data, "set")));
        out.emit(&blocks);
    })
}

/// `definitionNameFromInput`: a lower-kebab name becomes camelCase.
fn definition_name_from_input(name: &str) -> String {
    let parts: Vec<&str> = name.split('-').collect();
    let kebab = parts.len() >= 2
        && parts[0].chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
    if !kebab {
        return name.to_string();
    }
    let mut out = parts[0].to_string();
    for p in &parts[1..] {
        let mut cs = p.chars();
        if let Some(f) = cs.next() {
            out.extend(f.to_uppercase());
            out.push_str(cs.as_str());
        }
    }
    out
}

fn is_identifier(s: &str) -> bool {
    let mut cs = s.chars();
    match cs.next() {
        Some(c) if c == '$' || c == '_' || c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    cs.all(|c| c == '$' || c == '_' || c.is_ascii_alphanumeric())
}

pub fn add_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let cwd = cwd_of(inv);
    let selector = set_of(inv);
    let o = add::AddOptions {
        from: inv.opt_str("from"),
        selector: selector.as_deref(),
        definition: inv.opt_str("definition"),
        new_definition: inv.opt_str("newDefinition"),
        description: inv.opt_str("description"),
        words: inv.opt_str("words").map(|w| w.split(',').map(String::from).collect()),
        use_default: inv.flag("default"),
        variant: inv.opt_str("variant"),
        id: inv.opt_str("id"),
        all: inv.flag("all"),
    };
    match add::icon_add(&cwd, inv.arg(0), &o) {
        Err(e) => fail(out, e),
        Ok(result) => {
            let kind = result["type"].as_str().unwrap_or("").to_string();
            let data = result["data"].clone();
            if inv.json() {
                out.json_out(&kind, None, data, None);
                return Ok(());
            }
            let st = |k: &str| data.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let strs = |k: &str| -> Vec<String> {
                data.get(k).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
            };
            if kind == "icon.addVariants" {
                let n = |k: &str| data.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
                let missing = strs("missing");
                let mut blocks = vec![text(&format!(
                    "[ok] {}: {} icons gained it{}, read from {}.",
                    st("variant"),
                    n("added"),
                    if n("already") > 0 { format!(", {} already had it", n("already")) } else { String::new() },
                    st("from")
                ))];
                let files = strs("files");
                if !files.is_empty() {
                    blocks.push(list(&files));
                }
                if !missing.is_empty() {
                    blocks.push(text(&format!(
                        "{} icons have no {} export in {} and keep none: {}",
                        missing.len(),
                        st("variant"),
                        st("from"),
                        missing.join(", ")
                    )));
                }
                out.emit(&blocks);
                return Ok(());
            }
            if kind == "icon.definitionMatches" {
                let cli = cli_invocation(&inv.cwd);
                let matches = data["matches"].as_array().cloned().unwrap_or_default();
                let mut blocks = vec![section(&format!("Icon definitions for {} ({})", st("export"), matches.len()), None)];
                if matches.is_empty() {
                    blocks.push(text("No icon definition fits it."));
                } else {
                    let rows: Vec<Fields> = matches
                        .iter()
                        .map(|m| {
                            let mut f: Fields = vec![];
                            for k in ["name", "source", "score", "reason", "description", "command"] {
                                let v = &m[k];
                                let sv = match v {
                                    Value::String(x) if k == "command" => format_cli_command_at(&inv.cwd, x),
                                    Value::String(x) => x.clone(),
                                    Value::Null => continue,
                                    other => crate::json::stringify(other, 0),
                                };
                                f.push((k.to_string(), Field::Str(sv)));
                            }
                            f
                        })
                        .collect();
                    blocks.push(records(&rows));
                }
                if let Some(nd) = data.get("newDefinition").and_then(|v| v.as_str()) {
                    blocks.push(text(&format!("None fits well? Add your own: {}", format_cli_command_at(&inv.cwd, nd))));
                }
                if let Some(v) = data.get("variant").and_then(|v| v.as_str()) {
                    blocks.push(text(&format!("The set already has this glyph in another look. Add this one as its variant: {}", format_cli_command_at(&inv.cwd, v))));
                }
                blocks.push(text(&format!("All icon definitions: {cli} docs cli/experimental/icon-definitions")));
                out.emit(&blocks);
                return Ok(());
            }
            let icon = &data["icon"];
            let changed = data["changed"] == Value::Bool(true);
            let def = data.get("definition").and_then(|v| v.as_str());
            let id = icon["id"].as_str().unwrap_or("");
            let ex = icon["export"].as_str().unwrap_or("");
            let line = if changed {
                format!(
                    "[ok] Added {ex} as \"{id}\"{}{}.",
                    data.get("variant").and_then(|v| v.as_str()).map(|v| format!(" (variant {v})")).unwrap_or_default(),
                    def.map(|d| format!(", map.{d} = \"{id}\"")).unwrap_or_default()
                )
            } else {
                format!("[ok] {ex} is already \"{id}\"{}.", def.map(|d| format!(" and map.{d} names it")).unwrap_or_default())
            };
            let mut blocks = vec![text(&line)];
            let files = strs("files");
            if !files.is_empty() {
                blocks.push(list(&files));
            }
            if let Some(n) = data.get("note").and_then(|v| v.as_str()) {
                blocks.push(text(&format!("[next] {n}")));
            }
            out.emit(&blocks);
            Ok(())
        }
    }
}

fn kebab(name: &str) -> bool {
    let parts: Vec<&str> = name.split('-').collect();
    parts[0].chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
}

pub fn new_set_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let cwd = cwd_of(inv);
    let name = inv.arg(0).unwrap_or("");
    let from = inv.opt_str("from");
    let call = (|| -> Result<(String, Value), IconError> {
        api::refuse_outside_project(&cwd, "experimental icon new-set", "the integration package")?;
        // variantOptions
        let variants: Vec<String> = {
            let mut v: Vec<String> = Vec::new();
            for each in inv.opt_str("variants").map(|s| s.split(',').map(|x| x.trim().to_string()).collect::<Vec<_>>()).unwrap_or_default() {
                if !each.is_empty() && !v.contains(&each) {
                    v.push(each);
                }
            }
            v
        };
        let chosen = inv.opt_str("defaultVariant").map(|s| crate::commands::gap_report::api::js_trim(s).to_string());
        if variants.is_empty() {
            if let Some(c) = chosen.as_deref().filter(|c| !c.is_empty()) {
                return Err(ierr(
                    "--default-variant names one of the set's variants, so it needs --variants.",
                    vec![Suggestion::new(format!("--variants {c},<other>"), "declare the variants")],
                    "ERR_INVALID_OPTION",
                ));
            }
        } else {
            for v in &variants {
                if !kebab(v) {
                    return Err(ierr(
                        format!("Invalid variant name \"{v}\": use lower-kebab, such as outline or solid."),
                        vec![],
                        "ERR_INVALID_ARGUMENT",
                    ));
                }
            }
            if let Some(c) = chosen.as_deref().filter(|c| !c.is_empty()) {
                if !variants.iter().any(|v| v == c) {
                    return Err(ierr(
                        format!("--default-variant \"{c}\" is not one of --variants ({}).", variants.join(", ")),
                        variants.iter().map(|v| Suggestion::new(format!("--default-variant {v}"), "a declared variant")).collect(),
                        "ERR_INVALID_ARGUMENT",
                    ));
                }
            }
        }
        let exclude: Vec<String> = inv
            .opt_str("exclude")
            .map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
            .unwrap_or_default();
        if !exclude.is_empty() && from.is_none() {
            return Err(ierr("--exclude names library exports to leave out, so it needs --from.", vec![], "ERR_INVALID_OPTION"));
        }
        let adapter = authoring::adapter_option(inv.opt_str("adapter"))?;
        if !kebab(name) {
            return Err(ierr(
                format!("Invalid icon set name \"{name}\": use lowercase kebab-case starting with a letter."),
                vec![],
                "ERR_INVALID_ARGUMENT",
            ));
        }
        if let Err(e) = crate::commands::integration::add_helpers::sanitize_name(name, "icon set name") {
            return Err(ierr(e.message, vec![], "ERR_INVALID_ARGUMENT"));
        }
        let looks = if variants.is_empty() {
            None
        } else {
            let named = chosen.as_deref().is_some_and(|c| !c.is_empty());
            let default = if named { chosen.clone().unwrap() } else { variants[0].clone() };
            Some((variants.clone(), default, named))
        };
        let data = writer::all_or_nothing(|| authoring::add_icon_set(
            name,
            &authoring::NewSetOptions {
                dry_run: inv.flag("dryRun"),
                from: from.map(String::from),
                exclude,
                looks,
                display_name: inv.opt_str("displayName").map(String::from),
                description: inv.opt_str("description").map(String::from),
                adapter,
            },
            &cwd,
        ))?;
        // A dry run writes nothing, so the set's map is not yet what it says.
        let data = match (data.get("dryRun") == Some(&Value::Bool(true)), writer::template_meanings_of(&cwd, Some(name))) {
            (false, Some(tm)) => {
                let mut d = data;
                if let Value::Object(m) = &mut d {
                    m.insert("templateMeanings".into(), tm);
                }
                d
            }
            (_, _) => data,
        };
        Ok(("icon.newSet".to_string(), data))
    })();
    run_authoring(inv, out, call, &|out, _, data| print_new(out, "icon set", data))
}

/// `printNew(what)`: a new-set or new-definition receipt: what it wrote and
/// where.
fn print_new(out: &mut Out, what: &str, data: &Value) {
    let b = |k: &str| data.get(k).and_then(|v| v.as_bool()) == Some(true);
    let (dry, written, refreshed, updated) = (b("dryRun"), b("written"), b("refreshed"), b("updated"));
    let files: Vec<String> = data.get("files").and_then(|v| v.as_array()).map(|a| a.iter().map(crate::cli::format::js_string).collect()).unwrap_or_default();
    let state = if dry {
        "plan"
    } else if written {
        "ok"
    } else {
        "unchanged"
    };
    let up = {
        let mut c = what.chars();
        let f = c.next().map(|f| f.to_uppercase().collect::<String>()).unwrap_or_default();
        format!("{f}{}", c.as_str())
    };
    let heading = if refreshed {
        if dry {
            format!("Refresh {what} plan")
        } else {
            format!("{up} refreshed")
        }
    } else if updated {
        if dry {
            format!("{up} update plan")
        } else if written && !files.is_empty() {
            format!("{up} updated")
        } else {
            format!("{up} unchanged")
        }
    } else if what == "icon set" {
        if dry {
            format!("{up} plan: it would be created")
        } else if written {
            format!("{up} created")
        } else {
            format!("{up} unchanged")
        }
    } else if dry {
        format!("New {what} plan")
    } else if written {
        format!("New {what} added")
    } else {
        format!("New {what} unchanged")
    };
    let name = st(data, "name");
    let manifest = st(data, "manifest");
    // What the command did (or, in a dry run, would do): never a step left
    // for the author.
    let root_line = match data.get("root").filter(|r| r.is_object()) {
        Some(root) => {
            let path = st(root, "path");
            if root.get("created") == Some(&Value::Bool(true)) {
                format!("{} the experimental.iconSets root {path} in {manifest}.", if dry { "Would declare" } else { "Declared" })
            } else {
                format!("The experimental.iconSets root {path} in {manifest} is unchanged.")
            }
        }
        None => format!("{} {manifest}.", if dry { "Would update" } else { "Updated" }),
    };
    let mut blocks = vec![section(&heading, None), text(&format!("[{state}] {name}")), text(&root_line)];
    blocks.extend(module_update_lines(data));
    if !files.is_empty() {
        blocks.push(list(&files));
    }
    // What to do next comes before the long lists, so it never scrolls away.
    for n in data.get("notes").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
        blocks.push(text(&format!("[next] {}", crate::cli::format::js_string(&n))));
    }
    let mapped = data.get("mapped").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    if !mapped.is_empty() {
        blocks.push(section(&format!("Mapped by name ({}, check each)", mapped.len()), None));
        blocks.push(list(&mapped.iter().map(|m| format!("{} = {}", st(m, "definition"), st(m, "icon"))).collect::<Vec<_>>()));
    }
    let sugg = data.get("suggestions").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    if !sugg.is_empty() {
        let mut defs: Vec<String> = Vec::new();
        for s in &sugg {
            let d = st(s, "definition");
            if !defs.contains(&d) {
                defs.push(d);
            }
        }
        let cwd = out.cwd.clone();
        blocks.push(section(&format!("Suggestions ({} for {} meanings, not written)", sugg.len(), defs.len()), None));
        blocks.push(list(
            &sugg
                .iter()
                .map(|s| {
                    let (d, i, w) = (st(s, "definition"), st(s, "icon"), st(s, "word"));
                    format!("{d} -> {i} ({w}): {}", format_cli_command_at(&cwd, &format!("astryx experimental icon map {d} {i} --set {name}")))
                })
                .collect::<Vec<_>>(),
        ));
    }
    // Last, so the author sees which template meanings still show a
    // placeholder.
    let cwd = out.cwd.clone();
    blocks.extend(template_meanings_lines(&cwd, data, &name));
    out.emit(&blocks);
}

pub fn new_definition_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let cwd = cwd_of(inv);
    let words: Option<Vec<String>> = inv.opt_str("words").map(|w| w.split(',').map(String::from).collect());
    let call = (|| -> Result<(String, Value), IconError> {
        api::refuse_outside_project(&cwd, "experimental icon new-definition", "the icon-set package")?;
        let d = writer::add_icon_definition(
            &cwd,
            set_of(inv).as_deref(),
            inv.arg(0).unwrap_or(""),
            inv.opt_str("description"),
            words.as_deref(),
            inv.opt_str("icon"),
            inv.flag("dryRun"),
        )?;
        Ok(("icon.newDefinition".into(), d))
    })();
    run_authoring(inv, out, call, &|out, _, data| print_new(out, "icon meaning", data))
}

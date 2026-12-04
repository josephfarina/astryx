//! `astryx discover`: browse the integrations a project has and could add.
//! Port of `clients/cli/commands/discover.mjs` and `api/discover/`.

pub mod date;
pub mod api;
pub mod doc;
mod docs;
pub mod env;
pub mod model;
mod project;
pub mod scan;
pub mod search;
pub mod sources;
pub mod util;
mod zodish;

use crate::cli::command::{CmdResult, ErrorOpts, Invocation, Out, Suggestion};
use crate::cli::format::{code, list, section, text, Block, Field, Fields};
use crate::json::{Map, Value};
use env::Env;
use model::OFFICIAL_SOURCE_NAME;

const MAX_ITEMS_SHOWN: usize = 10;
const ITEM_FIELDS: [&str; 8] = ["components", "templates", "docs", "themes", "codemods", "agentDocs", "skills", "iconSets"];

fn kind_plural(kind: &str) -> String {
    match kind {
        "component" => "components",
        "template" => "templates",
        "doc" => "docs",
        "theme" => "themes",
        "codemod" => "codemods",
        "agent-doc" => "agent docs",
        "icon-set" => "icon sets",
        other => other,
    }
    .to_string()
}

/// JS `Number(s)` for a CLI string.
fn js_number(s: &str) -> f64 {
    let t = s.trim_matches(|c: char| crate::cli::format::js_ws(c));
    if t.is_empty() {
        return 0.0;
    }
    let lower = t.to_ascii_lowercase();
    for (p, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(r) = lower.strip_prefix(p) {
            if r.is_empty() || r.contains(['+', '-']) {
                return f64::NAN;
            }
            return u128::from_str_radix(r, radix).map(|n| n as f64).unwrap_or(f64::NAN);
        }
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    let ok = t.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-'));
    if !ok || lower.contains("inf") || lower.contains("nan") {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

/// `/^@[^/\s]+\/[^/\s]+$/`: a whole scoped package name.
fn is_scoped_name(word: &str) -> bool {
    let Some(rest) = word.strip_prefix('@') else { return false };
    let Some((scope, name)) = rest.split_once('/') else { return false };
    let part = |p: &str| !p.is_empty() && !p.chars().any(|c| c == '/' || crate::discovery::paths::js_ws(c));
    part(scope) && part(name)
}

/// What discover reads from the environment, through the discovery lane.
fn build_env(inv: &Invocation, out: &mut Out) -> Result<Env, String> {
    let cwd_s = inv.cwd.to_string_lossy().to_string();
    if let Ok(p) = &crate::discovery::project::Project::load(&cwd_s) {
        crate::discovery::integration_warnings::warn_on_integration_issues(p, inv.json(), out);
    }
    env_at(&inv.cwd, &inv.cli_root)
}

/// What discover reads from the environment in a folder.
pub fn env_at(cwd: &std::path::Path, cli_root: &std::path::Path) -> Result<Env, String> {
    use crate::discovery::{package_manager, release};
    let cwd = cwd.to_path_buf();
    let cwd_s = cwd.to_string_lossy().to_string();
    let add_verb = match package_manager::detect_package_manager(Some(&cwd_s)).as_str() {
        "pnpm" => "pnpm add",
        "yarn" => "yarn add",
        "bun" => "bun add",
        _ => "npm install",
    }
    .to_string();
    let outside = release::is_outside_project(&cwd_s);
    let project = project::from_project(crate::discovery::project::Project::load(&cwd_s)?);
    Ok(Env {
        cwd: cwd.clone(),
        cli_root: cli_root.to_path_buf(),
        run: package_manager::get_cli_invocation(Some(&cwd_s)),
        add_verb: add_verb.clone(),
        outside_project: outside,
        project: Some(project),
        // `projectAddCommand(cwd)`: none outside a project's own folder.
        project_add_verb: match crate::cli::nudge::install_folder(&cwd) {
            Some((_, false)) => Some(add_verb),
            _ => None,
        },
        cache_dir: std::path::PathBuf::from(release::user_cache_dir()),
    })
}


pub fn run(inv: &Invocation, out: &mut Out) -> CmdResult {
    // The query is variadic, as search's is: `astryx discover bar chart` is
    // one query. A scoped package name and one word after it name an item.
    let words = inv.arg_list(0);
    let joined = (!words.is_empty()).then(|| words.join(if words.len() == 2 && is_scoped_name(&words[0]) { "/" } else { " " }));
    let query = joined.as_deref();
    if query == Some("") {
        return out.cli_error(
            "Argument <query> is an empty string. An empty argument is not the same as an omitted one, and ignoring it would silently discard the rest of the command: pass a value, or leave <query> out of `astryx discover` entirely.",
            ErrorOpts::code("ERR_INVALID_ARGUMENT"),
        );
    }
    let env = build_env(inv, out);
    let queries = env.as_ref().map(api::answers_queries).unwrap_or(true);
    let options = api::Options {
        components: inv.flag("components"),
        type_: inv.opt_str("type").map(String::from),
        installed: inv.flag("installed"),
        available: inv.flag("available"),
        limit: inv.opt_str("limit").map(js_number),
        limit_raw: inv.opt_str("limit").map(String::from),
        lang: inv.globals.lang.clone(),
        zh: inv.globals.zh,
    };
    // discover() checks its options before it loads the project.
    if let Err(e) = api::check_options(&options, &api::kinds_for_check(env.as_ref().ok(), &options)) {
        let s = e.suggestions.into_iter().map(|(n, r)| Suggestion::new(n, r)).collect();
        return out.cli_error(&e.message, ErrorOpts::code(e.code).suggestions(s));
    }
    // Project.load failing is the API's own failure: it has no code.
    let env = match env {
        Ok(e) => e,
        Err(message) => return out.cli_error(&message, ErrorOpts::code("ERR_UNKNOWN")),
    };
    let answer = match api::discover(&env, query, &options) {
        Ok(r) => r,
        Err(e) => {
            let s = e.suggestions.into_iter().map(|(n, r)| Suggestion::new(n, r)).collect();
            return out.cli_error(&e.message, ErrorOpts::code(e.code).suggestions(s));
        }
    };
    let result = answer.response;
    if inv.json() {
        // A doc page carries the module's values: JSON.stringify drops
        // undefined and functions.
        let result = crate::js::to_json_data(&result).unwrap_or(result);
        out.json_out_response(&result);
        return Ok(());
    }
    let blocks = render(&env, &result, answer.coverage, query, &options, queries, &inv.globals.detail);
    out.emit(&blocks);
    Ok(())
}

fn str_of<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(|v| v.as_str())
}

/// JS `String(v)`.
fn js_str(v: &Value) -> String {
    crate::cli::format::js_string(v)
}

/// The formatters' `isEmpty`: null, undefined, "" and [].
fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

/// The formatters' `renderValue`: arrays comma-joined, the rest `String()`'d.
fn render_value(v: &Value) -> String {
    match v {
        Value::Array(a) => a.iter().map(js_str).collect::<Vec<_>>().join(", "),
        other => js_str(other),
    }
}

/// A record field's formatter: `format[k]` applied to a non-empty value.
type Format<'a> = &'a dyn Fn(&str, &Value) -> Option<String>;

/// `record(obj, {omit, format})`.
fn record_of(obj: &Map<String, Value>, omit: &[&str], format: Format) -> Block {
    let keys: Vec<(&String, &Value)> = obj.iter().filter(|(k, v)| !omit.contains(&k.as_str()) && !is_empty(v)).collect();
    let fields: Fields = keys
        .into_iter()
        .map(|(k, v)| (k.clone(), Field::Str(format(k, v).unwrap_or_else(|| render_value(v)))))
        .collect();
    crate::cli::format::record(&fields)
}

/// `records(items, options)`.
fn records_of(items: &[Value], omit: &[&str], format: Format) -> Block {
    let blocks: Vec<String> = items
        .iter()
        .filter_map(|v| v.as_object())
        .map(|o| record_of(o, omit, format).0)
        .filter(|s| !s.is_empty())
        .collect();
    Block(blocks.join("\n\n"))
}

fn names_of(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().map(js_str).collect()).unwrap_or_default()
}

/// `itemListOptions(full)`'s summary: the first names, then "+N more".
fn summary(names: &[String]) -> String {
    let shown = names.iter().take(MAX_ITEMS_SHOWN).cloned().collect::<Vec<_>>().join(", ");
    if names.len() > MAX_ITEMS_SHOWN {
        format!("{shown}, +{} more", names.len() - MAX_ITEMS_SHOWN)
    } else {
        shown
    }
}

/// `itemListOptions(full).format[field]`, when it has one.
fn item_list_format(full: bool, field: &str, v: &Value) -> Option<String> {
    (!full && ITEM_FIELDS.contains(&field)).then(|| summary(&names_of(v)))
}

/// `experimentalNames(names, shown)`: icon set names, marked experimental.
fn experimental_names(names: String) -> String {
    format!("{names} [experimental]")
}

/// `sectionReads(name, keys, run)`.
fn section_reads(name: &str, keys: &[String], run: &str) -> Vec<String> {
    keys.iter().map(|key| format!("{run} docs {name} {key}")).collect()
}

/// `withDocSections(entry, run)`: a doc that adds sections to another
/// package's topic prints, beside the doc, the read that opens each.
fn with_doc_sections(entry: &Map<String, Value>, run: &str) -> Map<String, Value> {
    let mut rest = entry.clone();
    let sections = rest.shift_remove("docSections");
    let (Some(Value::Object(sections)), Some(docs)) = (sections, rest.get("docs").cloned()) else { return rest };
    let Some(docs) = docs.as_array() else { return rest };
    let shown: Vec<Value> = docs
        .iter()
        .map(|d| {
            let name = js_str(d);
            match sections.get(&name) {
                Some(keys) if crate::discovery::paths::js_truthy(Some(keys)) => {
                    Value::String(format!("{name} (read: {})", section_reads(&name, &names_of(keys), run).join("; ")))
                }
                _ => Value::String(name),
            }
        })
        .collect();
    rest.insert("docs".into(), Value::Array(shown));
    rest
}

/// `withIconSetCoverage(data, coverage)`: the coverage, as `definitions`,
/// before `installed`; the definitions themselves stay in the JSON.
fn with_icon_set_coverage(data: Map<String, Value>, coverage: Option<(usize, usize)>) -> Map<String, Value> {
    let Some((mapped, total)) = coverage else { return data };
    let mut shown = Map::new();
    for (k, v) in data {
        if k == "definitions" {
            continue;
        }
        if k == "installed" {
            shown.insert("definitions".into(), Value::String(format!("{mapped}/{total}")));
        }
        shown.insert(k, v);
    }
    shown
}

/// `defaultVariantText(look)`.
fn default_variant_text(look: Option<&Value>) -> Option<String> {
    match look.and_then(|l| l.get("variant")) {
        Some(Value::String(v)) if !v.is_empty() => Some(v.clone()),
        _ => None,
    }
}

fn source_notes(sources: &[Value]) -> Vec<Block> {
    sources
        .iter()
        .filter_map(|s| s.as_object())
        .filter(|s| str_of(s, "status") != Some("fresh"))
        .map(|s| {
            let from = s.get("from").map(js_str).unwrap_or_else(|| "undefined".into());
            let error = s.get("error").map(js_str).unwrap_or_else(|| "undefined".into());
            if str_of(s, "status") == Some("saved") {
                let saved = s.get("savedAt").map(js_str).unwrap_or_else(|| "undefined".into());
                text(&format!("The discover source from {from} did not answer ({error}), so this uses the copy saved {saved}."))
            } else {
                text(&format!("The discover source from {from} is unavailable: {error}"))
            }
        })
        .collect()
}

fn source_subtitle(sources: &[Value]) -> Option<String> {
    let answered: Vec<&Map<String, Value>> =
        sources.iter().filter_map(|s| s.as_object()).filter(|s| str_of(s, "status") != Some("failed")).collect();
    if answered.is_empty() {
        return None;
    }
    Some(format!(
        "from {}",
        answered
            .iter()
            .map(|s| {
                let name = s.get("name").map(js_str).unwrap_or_else(|| "undefined".into());
                match str_of(s, "generatedAt").filter(|g| !g.is_empty()) {
                    Some(g) => format!("{name} ({})", util::slice16(g, 10)),
                    None => name,
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

fn version_lines(versions: &[Value], shown: Option<&str>, installed: Option<&str>, latest: Option<&str>) -> Vec<String> {
    versions
        .iter()
        .filter_map(|v| v.as_object())
        .filter(|v| v.get("prerelease") != Some(&Value::Bool(true)) || str_of(v, "version") == shown)
        .map(|v| {
            let ver = str_of(v, "version");
            let mut tags: Vec<String> = vec![];
            if ver == latest && latest.is_some() {
                tags.push("latest".into());
            }
            if ver == installed && installed.is_some() {
                tags.push("installed".into());
            }
            if shown.is_some() && ver == shown && ver != installed && ver != latest {
                tags.push("shown".into());
            }
            let status = v.get("status").map(js_str).unwrap_or_default();
            if status != "ok" && !status.is_empty() {
                tags.push(status);
            }
            let date = match str_of(v, "publishedAt") {
                Some(p) if !p.is_empty() => util::slice16(p, 10),
                _ => "date unknown".into(),
            };
            let tail = if tags.is_empty() { String::new() } else { format!("  {}", tags.join(", ")) };
            format!("{}  {date}{tail}", ver.unwrap_or(""))
        })
        .collect()
}

fn adds_more_than_themes(entry: &Map<String, Value>) -> bool {
    ITEM_FIELDS
        .iter()
        .any(|f| *f != "themes" && entry.get(*f).and_then(|v| v.as_array()).map(|a| !a.is_empty()).unwrap_or(false))
}

/// `pinNote(install, shown, source)`.
fn pin_note(install: &str, shown: Option<&str>, source: Option<&str>) -> Option<String> {
    if source != Some(OFFICIAL_SOURCE_NAME) {
        return None;
    }
    let pin = pin_of(install)?;
    if Some(pin.as_str()) == shown {
        return None;
    }
    Some(if util::is_valid_semver(&pin) {
        format!("This installs {pin}, the version that matches this project's Core.")
    } else {
        format!("This installs the newest release in {pin}, the Core range this project declares.")
    })
}

/// `/\S@([\d^~<>=*xXv][^"]*)"?$/u.exec(install)?.[1]`
fn pin_of(install: &str) -> Option<String> {
    let chars: Vec<char> = install.chars().collect();
    for i in 1..chars.len() {
        if chars[i] != '@' || chars[i - 1].is_whitespace() {
            continue;
        }
        let Some(&first) = chars.get(i + 1) else { continue };
        if !(first.is_ascii_digit() || "^~<>=*xXv".contains(first)) {
            continue;
        }
        let mut j = i + 2;
        while j < chars.len() && chars[j] != '"' {
            j += 1;
        }
        let rest: String = chars[j..].iter().collect();
        if rest.is_empty() || rest == "\"" {
            return Some(chars[i + 1..j].iter().collect());
        }
    }
    None
}

/// `addBlocks(install, themes, addsOther, run, note, iconSets)`.
fn add_blocks(install: &str, themes: &[String], adds_other: bool, run: &str, note: Option<String>, icon_sets: &[String]) -> Vec<Block> {
    let mut b = vec![section("Add it", None), code(install)];
    if let Some(n) = note {
        b.push(text(&n));
    }
    if !icon_sets.is_empty() {
        b.push(text("Then use its icon set:"));
        b.push(code(&icon_sets.iter().map(|s| format!("{run} experimental icon use {s}")).collect::<Vec<_>>().join("\n")));
    }
    if !themes.is_empty() {
        b.push(text(if themes.len() == 1 { "Then use its theme:" } else { "Then use one of its themes:" }));
        b.push(code(&themes.iter().map(|s| format!("{run} theme add {s}")).collect::<Vec<_>>().join("\n")));
    }
    if adds_other || themes.is_empty() {
        b.push(text("Astryx loads an integration on the next command once it is a dependency."));
    }
    b
}

fn render(
    env: &Env,
    result: &Value,
    coverage: Option<(usize, usize)>,
    query: Option<&str>,
    options: &api::Options,
    queries: bool,
    detail: &str,
) -> Vec<Block> {
    let run = env.run.as_str();
    let kind = result.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let empty = Map::new();
    let first_sentence = |v: &Value| crate::text::string_utils::first_sentence(&js_str(v));
    match kind {
        "discover.list" => {
            let data = result["data"].as_array().cloned().unwrap_or_default();
            let meta = result.get("meta").and_then(|m| m.as_object()).unwrap_or(&empty);
            // Discover always has a source, the official list, so the list
            // always has an Available side.
            let available = meta.get("available").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let sources = meta.get("sources").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let full = options.components;
            let kind_p = options.type_.as_deref().map(kind_plural);
            let mut blocks = vec![];
            if !options.available {
                blocks.push(section("Installed", None));
                blocks.push(if !data.is_empty() {
                    let shown: Vec<Value> = data
                        .iter()
                        .filter_map(|e| e.as_object())
                        .map(|e| Value::Object(with_doc_sections(e, run)))
                        .collect();
                    // A package's description shows its first sentence;
                    // `--json` carries it whole.
                    let format = |k: &str, v: &Value| {
                        if k == "description" {
                            Some(first_sentence(v))
                        } else {
                            item_list_format(full, k, v)
                        }
                    };
                    records_of(&shown, &[], &format)
                } else {
                    text(&match &kind_p {
                        Some(k) => format!("None of this project's integrations add {k}."),
                        None if meta.get("configured").is_some_and(|c| crate::discovery::paths::js_truthy(Some(c))) => {
                            "No external components found in configured integrations.".into()
                        }
                        None => "None yet.".into(),
                    })
                });
            }
            if !options.installed {
                let sub = source_subtitle(&sources);
                blocks.push(section("Available", sub.as_deref()));
                blocks.push(if !available.is_empty() {
                    let format = |k: &str, v: &Value| match k {
                        "description" => Some(first_sentence(v)),
                        "iconSets" => Some(experimental_names(
                            item_list_format(full, k, v).unwrap_or_else(|| names_of(v).join(", ")),
                        )),
                        _ => item_list_format(full, k, v),
                    };
                    records_of(&available, &["experimentalFields"], &format)
                } else {
                    let any = sources.iter().any(|s| s.get("status").and_then(|v| v.as_str()) != Some("failed"));
                    text(&if !any {
                        "No source answered, so there is nothing to list.".to_string()
                    } else if let Some(k) = &kind_p {
                        format!("No package you could add adds {k}.")
                    } else {
                        "Nothing new to add: this project has every integration its sources list.".to_string()
                    })
                });
                // `<package>/<set>`, so the command picks the set even when
                // two packages ship one of that name.
                let icon_sets: Vec<String> = available
                    .iter()
                    .filter_map(|e| {
                        let pkg = e.get("package").map(js_str).unwrap_or_else(|| "undefined".into());
                        e.get("iconSets").and_then(|s| s.as_array()).map(|a| (pkg, a.clone()))
                    })
                    .flat_map(|(pkg, sets)| sets.into_iter().map(move |s| format!("{pkg}/{}", js_str(&s))))
                    .collect();
                if let Some(first) = icon_sets.first() {
                    blocks.push(text(&format!(
                        "Then use an icon set it adds: {run} experimental icon use <set>, for example {run} experimental icon use {first}"
                    )));
                }
            }
            blocks.extend(source_notes(&sources));
            if !queries {
                // This project loads no integration and has no discover
                // source of its own, so every query returns this list.
                if let Some(q) = query.filter(|q| !q.trim_matches(crate::discovery::paths::js_ws).is_empty()) {
                    blocks.push(text(&format!(
                        "This project loads no integration and has no discover source of its own, so discover lists everything instead of answering \"{q}\"."
                    )));
                }
                let themes: Vec<String> = available
                    .iter()
                    .filter_map(|e| e.get("themes").and_then(|t| t.as_array()))
                    .flatten()
                    .map(js_str)
                    .collect();
                let mut lines = vec!["To add a package, run its install command.".to_string()];
                if let Some(t) = themes.first() {
                    lines.push(format!("Then use a theme it adds: {run} theme add <theme>, for example {run} theme add {t}"));
                }
                blocks.push(text(&lines.join("\n")));
            } else {
                blocks.push(text(
                    &[
                        "Usage:".to_string(),
                        format!("  {run} discover <package>            Browse a package and its versions"),
                        format!("  {run} discover <package>/<item>     View one item"),
                        format!("  {run} discover <search>             Search every item and package"),
                    ]
                    .join("\n"),
                ));
            }
            blocks
        }
        "discover.detail" => {
            let d = result["data"].as_object().unwrap_or(&empty);
            let format = |k: &str, v: &Value| match k {
                "description" => Some(first_sentence(v)),
                "iconSets" => Some(experimental_names(names_of(v).join(", "))),
                _ => None,
            };
            let mut blocks = vec![record_of(&with_doc_sections(d, run), &["versions", "install", "experimentalFields"], &format)];
            let versions = d.get("versions").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let name = d.get("name").map(js_str).unwrap_or_else(|| "undefined".into());
            if !versions.is_empty() {
                let shown = str_of(d, "version");
                let installed = if d.get("installed").is_some_and(|i| crate::discovery::paths::js_truthy(Some(i))) {
                    str_of(d, "installedVersion").or(shown)
                } else {
                    None
                };
                let lines = version_lines(&versions, shown, installed, str_of(d, "latest"));
                let pre = versions
                    .iter()
                    .filter(|v| v.get("prerelease") == Some(&Value::Bool(true)) && v.get("version").and_then(|x| x.as_str()) != shown)
                    .count();
                blocks.push(section("Versions", Some(&format!("{} known, newest first", versions.len()))));
                if !lines.is_empty() {
                    blocks.push(list(&lines));
                }
                if pre > 0 {
                    let lead = if pre == 1 { "1 prerelease is".to_string() } else { format!("{pre} prereleases are") };
                    blocks.push(text(&format!("{lead} not listed. See any version: {run} discover {name}@<version>")));
                }
            }
            if let Some(install) = str_of(d, "install").filter(|s| !s.is_empty()) {
                let themes = d.get("themes").map(names_of).unwrap_or_default();
                blocks.extend(add_blocks(
                    install,
                    &themes,
                    adds_more_than_themes(d),
                    run,
                    pin_note(install, str_of(d, "version"), str_of(d, "source")),
                    &[],
                ));
            } else if let Some(a) = str_of(d, "installedAs").filter(|s| !s.is_empty()) {
                blocks.push(text(&format!("This project already has this integration as {a}.")));
            }
            let has_components = d.get("components").and_then(|c| c.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
            blocks.push(text(&if d.get("installed").is_some_and(|i| crate::discovery::paths::js_truthy(Some(i))) && has_components {
                format!("Usage: {run} discover {name}/<ComponentName>")
            } else {
                format!("See one item: {run} discover {name}/<item>")
            }));
            blocks
        }
        "discover.detail.doc" => {
            use crate::commands::component::format::{format_brief, format_compact, format_full};
            let docs = &result["data"];
            let name = docs.get("name").map(js_str).unwrap_or_default();
            let md = match detail {
                "brief" => format_brief(docs, &name, Some(""), None),
                "compact" => format_compact(docs, &name, Some(""), run),
                _ => format_full(docs, None, None, run),
            };
            let pkg = result.get("package").map(js_str).unwrap_or_default();
            vec![crate::cli::format::record(&vec![("package".to_string(), Field::Str(pkg))]), code(&md)]
        }
        "discover.item" => {
            let d = result["data"].as_object().unwrap_or(&empty);
            let item_kind = str_of(d, "kind");
            let mut shown = d.clone();
            if item_kind == Some("icon-set") {
                match default_variant_text(d.get("default")) {
                    Some(v) => shown.insert("default".into(), Value::String(v)),
                    None => shown.insert("default".into(), Value::Null),
                };
            }
            let experimental = d.get("experimental").is_some_and(|e| crate::discovery::paths::js_truthy(Some(e)));
            // An icon set is experimental: its name carries the mark, as in
            // the list.
            let format = |k: &str, v: &Value| (experimental && k == "name").then(|| format!("{} [experimental]", js_str(v)));
            let mut blocks = vec![record_of(&with_icon_set_coverage(shown, coverage), &["install", "experimental"], &format)];
            let name = d.get("name").map(js_str).unwrap_or_else(|| "undefined".into());
            if item_kind == Some("doc") {
                if let Some(sections) = d.get("sections").filter(|s| crate::discovery::paths::js_truthy(Some(s))) {
                    let reads = section_reads(&name, &names_of(sections), run);
                    blocks.push(text(&reads.iter().map(|r| format!("Read: {r}")).collect::<Vec<_>>().join("\n")));
                }
            }
            let package = d.get("package").map(js_str).unwrap_or_else(|| "undefined".into());
            if let Some(install) = str_of(d, "install").filter(|s| !s.is_empty()) {
                let is_theme = item_kind == Some("theme");
                let themes = if is_theme { vec![name.clone()] } else { vec![] };
                let icon_sets = if item_kind == Some("icon-set") { vec![format!("{package}/{name}")] } else { vec![] };
                blocks.extend(add_blocks(
                    install,
                    &themes,
                    !is_theme,
                    run,
                    pin_note(install, str_of(d, "version"), str_of(d, "source")),
                    &icon_sets,
                ));
            }
            blocks.push(text(&format!("Its package: {run} discover {package}")));
            blocks
        }
        "discover.search" => {
            let d = result["data"].as_object().unwrap_or(&empty);
            let matches = d.get("matches").and_then(|m| m.as_array()).cloned().unwrap_or_default();
            let total = d.get("total").and_then(|t| t.as_f64());
            let count = total.map(|t| t as usize).unwrap_or(matches.len());
            let q = d.get("query").map(js_str).unwrap_or_default();
            let sub = total.map(|_| format!("showing the first {}", matches.len()));
            let lines: Vec<String> = matches
                .iter()
                .filter_map(|m| m.as_object())
                .map(|m| {
                    let k = str_of(m, "kind").unwrap_or("");
                    let pkg = m.get("package").map(js_str).unwrap_or_else(|| "undefined".into());
                    let target = if k == "package" {
                        pkg
                    } else {
                        format!("{pkg}/{}", m.get("component").map(js_str).unwrap_or_else(|| "undefined".into()))
                    };
                    let mut tags = vec![];
                    if !k.is_empty() && k != "component" {
                        tags.push(k.to_string());
                    }
                    if m.get("installed") == Some(&Value::Bool(false)) {
                        tags.push("not installed".into());
                    }
                    let tail = if tags.is_empty() { String::new() } else { format!("  ({})", tags.join(", ")) };
                    let mark = if m.get("experimental").is_some_and(|e| crate::discovery::paths::js_truthy(Some(e))) {
                        " [experimental]"
                    } else {
                        ""
                    };
                    format!("{run} discover {target}{tail}{mark}")
                })
                .collect();
            vec![
                section(&format!("Found {count} {} for \"{q}\"", if count == 1 { "match" } else { "matches" }), sub.as_deref()),
                list(&lines),
            ]
        }
        _ => vec![],
    }
}

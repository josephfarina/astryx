//! `astryx experimental export` and `astryx experimental import`: ports of
//! `clients/cli/commands/experimental/{export,import,render-output}.mjs`, and
//! the old name `experimental render` (`experimental/index.mjs`
//! `renamedAnswer`), which runs nothing and names the new command.

use super::render::{self, RenderOptions};
use crate::cli::command::{CmdResult, ErrorOpts, Invocation, Out, Suggestion};
use crate::cli::format::{list, record_json, section, text, Block};
use crate::discovery::nodepath as np;
use crate::json::{Map, Value};
use crate::text::shell_arg::shell_arg;

/// `registerExperimentalExport`'s action.
pub fn export_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let opts = RenderOptions {
        out: inv.opt_str("out").map(String::from),
        reverse: inv.flag("reverse"),
        title: inv.opt_str("title").map(String::from),
        overwrite: inv.flag("overwrite"),
        pictures: inv.flag("pictures"),
    };
    run(inv, out, &opts, true)
}

/// `registerExperimentalImport`'s action.
pub fn import_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let opts = RenderOptions {
        out: inv.opt_str("out").map(String::from),
        reverse: true,
        title: None,
        overwrite: inv.flag("overwrite"),
        pictures: false,
    };
    run(inv, out, &opts, false)
}

fn run(inv: &Invocation, out: &mut Out, opts: &RenderOptions, prints_rendered: bool) -> CmdResult {
    let file = inv.arg(0).unwrap_or("");
    let cwd = inv.cwd.to_string_lossy().to_string();
    match render::render(file, &cwd, opts) {
        Ok((kind, data)) => {
            if inv.json() {
                out.json_out(kind, None, data, None);
                return Ok(());
            }
            let run = crate::cli::env::cli_invocation(&inv.cwd);
            if kind == "render.page" {
                if prints_rendered {
                    out.emit(&print_rendered(&data, &run, &cwd));
                }
            } else {
                out.emit(&print_restored(&data, &run));
            }
            Ok(())
        }
        Err(e) => out.cli_error(&e.message, ErrorOpts::code(e.code).suggestions(e.suggestions)),
    }
}

/// Options of a renamed command's old name that are now a command of their
/// own, by old name: the option, and the command it is now.
const MOVED_BY_OPTION: &[(&str, &str, &str)] = &[("render", "--reverse", "import")];

/// Experimental commands that changed their name (`RENAMED_EXPERIMENTAL`).
const RENAMED_EXPERIMENTAL: &[(&str, &str)] = &[("render", "export")];

/// The action of `experimental render`, the old name of `experimental export`.
pub fn renamed_render_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let old = "render";
    let renamed = RENAMED_EXPERIMENTAL.iter().find(|(o, _)| *o == old).map(|(_, r)| *r).unwrap_or(old);
    renamed_answer(out, old, renamed, &inv.argv)
}

/// `renamedAnswer(old, renamed, words)`: the same line with the new name, the
/// options before it kept, each word quoted as the shell needs.
fn renamed_answer(out: &mut Out, old: &str, renamed: &str, words: &[String]) -> CmdResult {
    let at = words.iter().enumerate().position(|(i, w)| w == old && i > 0 && words[i - 1] == "experimental");
    let after_at = |i: usize| at.map_or(true, |a| i > a);
    let moved = MOVED_BY_OPTION.iter().filter(|(o, _, _)| *o == old).find(|(_, flag, _)| {
        words.iter().enumerate().any(|(i, w)| after_at(i) && (w == flag || w.starts_with(&format!("{flag}="))))
    });
    let target = moved.map_or(renamed, |(_, _, t)| t);
    let line: Vec<String> = match at {
        None => vec!["experimental".into(), target.into()],
        Some(a) => {
            let mut line: Vec<String> = words[..a].to_vec();
            line.push(target.into());
            line.extend(
                words[a + 1..]
                    .iter()
                    .filter(|w| moved.map_or(true, |(_, flag, _)| *w != flag && !w.starts_with(&format!("{flag}="))))
                    .cloned(),
            );
            line
        }
    };
    let message = match moved {
        Some((_, flag, _)) => format!("experimental {old} {flag} is now experimental {target}."),
        None => format!("experimental {old} is now experimental {renamed}."),
    };
    let name = std::iter::once("astryx".to_string())
        .chain(line.iter().map(|w| crate::discovery::package_manager::quote_command_argument(w)))
        .collect::<Vec<_>>()
        .join(" ");
    out.cli_error(
        &message,
        ErrorOpts::code("ERR_UNKNOWN_SUBCOMMAND")
            .suggestions(vec![Suggestion::new(name, format!("the command is experimental {target}"))]),
    )
}

/// `kb(n)`.
fn kb(n: f64) -> String {
    if n < 1024.0 {
        format!("{} B", crate::json::js_number_to_string(n))
    } else {
        format!("{} KB", render::page::to_fixed1(n / 1024.0))
    }
}

/// The text answer names this many files, or remote images, at most.
const LISTED_FILES: usize = 10;

fn strs(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect()).unwrap_or_default()
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

/// `fileList(files)`: the first files, then the rest counted, by the folder
/// they share when they share one.
fn file_list(files: &[String]) -> String {
    if files.len() <= LISTED_FILES {
        return files.join(", ");
    }
    let rest = &files[LISTED_FILES..];
    let folder = shared_folder(rest);
    format!(
        "{}, ... and {} more{}",
        files[..LISTED_FILES].join(", "),
        rest.len(),
        if folder.is_empty() { String::new() } else { format!(" in {folder}/") }
    )
}

/// `addressList(urls)`.
fn address_list(urls: &[String]) -> String {
    if urls.len() <= LISTED_FILES {
        return urls.join(", ");
    }
    format!("{}, ... and {} more", urls[..LISTED_FILES].join(", "), urls.len() - LISTED_FILES)
}

/// `sharedFolder(files)`: the deepest folder that holds every file.
fn shared_folder(files: &[String]) -> String {
    let mut shared: Option<Vec<String>> = None;
    for file in files {
        let norm = file.replace('\\', "/");
        let mut parts: Vec<String> = norm.split('/').map(String::from).collect();
        parts.pop();
        match &mut shared {
            None => shared = Some(parts),
            Some(s) => {
                let same = s.iter().zip(parts.iter()).take_while(|(a, b)| a == b).count();
                s.truncate(same);
            }
        }
    }
    shared.unwrap_or_default().join("/")
}

fn obj(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    Value::Object(m)
}

fn s(v: impl Into<String>) -> Value {
    Value::String(v.into())
}

/// `restoreHere(d)`: a file rendered outside the current folder comes back
/// into it, into the first free restore folder here.
fn restore_here(d: &Value, cwd: &str) -> String {
    let output = d["output"].as_str().unwrap_or("");
    if !np::is_absolute(output) {
        return String::new();
    }
    let folder = render::free_restore_folder(cwd, &np::basename(output));
    let files = strs(&d["files"]);
    let first = files.first().cloned().unwrap_or_default();
    format!(" --out {}", shell_arg(&format!("{}/{first}", np::relative(cwd, &folder))))
}

/// `shownAt(output, bytes)`.
fn shown_at(output: &str, bytes: f64, cwd: &str) -> String {
    if np::is_absolute(output) {
        format!("{output} ({})", kb(bytes))
    } else {
        format!("{output} ({}), at {}", kb(bytes), np::resolve(&[cwd, output]))
    }
}

/// `printRendered(d, run)`.
pub fn print_rendered(d: &Value, run: &str, cwd: &str) -> Vec<Block> {
    let bytes = num(&d["bytes"]);
    let script_bytes = num(&d["scriptBytes"]);
    let mut fields = vec![
        ("input", d["input"].clone()),
        ("output", d["output"].clone()),
        (
            "bytes",
            s(format!(
                "{}{}",
                kb(bytes),
                if script_bytes > bytes / 2.0 {
                    " (most is the script: the page as a live app, with React and the packages it imports)"
                } else {
                    ""
                }
            )),
        ),
        ("scriptBytes", s(kb(script_bytes))),
        ("cssBytes", s(kb(num(&d["cssBytes"])))),
        ("markupBytes", s(kb(num(&d["markupBytes"])))),
        ("sourceBytes", s(kb(num(&d["sourceBytes"])))),
        ("classes", d["classes"].clone()),
        ("images", d["images"].clone()),
        ("files", s(file_list(&strs(&d["files"])))),
    ];
    let not_carried = strs(&d["notCarried"]);
    if !not_carried.is_empty() {
        fields.push(("notCarried", s(file_list(&not_carried))));
    }
    let sheets = strs(&d["stylesheets"]).join(", ");
    fields.push(("stylesheets", s(if sheets.is_empty() { "none".to_string() } else { sheets })));
    fields.push(("scriptModules", d["scriptModules"].clone()));
    let mut blocks = vec![section(&format!("Rendered {}", d["input"].as_str().unwrap_or("")), None), record_json(&obj(fields), None)];
    if let Some(remote) = d.get("remoteImages").filter(|v| v.is_object()) {
        blocks.push(section("Remote images", None));
        let fetched = strs(&remote["fetched"]);
        if !fetched.is_empty() {
            blocks.push(record_json(&obj(vec![("fetched", s(address_list(&fetched)))]), None));
        }
        let failed = remote["failed"].as_array().cloned().unwrap_or_default();
        for f in failed.iter().take(LISTED_FILES) {
            blocks.push(record_json(&obj(vec![("url", f["url"].clone()), ("reason", f["reason"].clone())]), None));
        }
        if failed.len() > LISTED_FILES {
            blocks.push(record_json(&obj(vec![("failed", s(format!("... and {} more", failed.len() - LISTED_FILES)))]), None));
        }
    }
    let warnings: Vec<String> =
        d["warnings"].as_array().map(|a| a.iter().map(|w| w["message"].as_str().unwrap_or("").to_string()).collect()).unwrap_or_default();
    if !warnings.is_empty() {
        blocks.push(section("Warnings", None));
        blocks.push(list(&warnings));
    }
    blocks.push(section("Checks", None));
    let outside = strs(&d["checks"]["outside"]);
    if outside.is_empty() {
        blocks.push(text("The file's markup and stylesheets load nothing from outside the file."));
    } else {
        blocks.push(record_json(&obj(vec![("outside", s(file_list(&outside)))]), None));
    }
    let round = &d["checks"]["roundTrip"];
    let exact = if round["exact"].as_bool().unwrap_or(false) {
        let files = num(&round["files"]);
        format!(
            "yes: experimental import gives back {} byte for byte",
            if files == 1.0 { "its 1 carried file".to_string() } else { format!("all {} carried files", crate::json::js_number_to_string(files)) }
        )
    } else {
        let differs = strs(&round["differs"]);
        format!("no: {} differ{} from the files on disk", differs.join(", "), if differs.len() == 1 { "s" } else { "" })
    };
    blocks.push(record_json(&obj(vec![("exact", s(exact))]), None));
    let output = d["output"].as_str().unwrap_or("");
    blocks.push(text(&if outside.is_empty() {
        format!("Share this one file: {}. Nothing else needs to go with it.", shown_at(output, bytes, cwd))
    } else {
        format!(
            "{} loads {} reference{} from outside the file when it opens (outside, above), so it does not stand alone.",
            shown_at(output, bytes, cwd),
            outside.len(),
            if outside.len() == 1 { "" } else { "s" }
        )
    }));
    if let Some(pictures) = d.get("pictures").filter(|v| v.is_object()) {
        blocks.push(section("Pictures", None));
        if pictures.get("skipped").is_some() {
            blocks.push(record_json(&obj(vec![("skipped", pictures["skipped"].clone())]), None));
        } else {
            blocks.push(record_json(
                &obj(vec![
                    ("phone", pictures["phone"].clone()),
                    ("phoneDark", pictures["phoneDark"].clone()),
                    ("desktop", pictures["desktop"].clone()),
                ]),
                None,
            ));
            blocks.push(text("These pictures are to check how the file looks, not to send."));
        }
    }
    blocks.push(text(&format!("Give it back: {run} experimental import {}{}", shell_arg(output), restore_here(d, cwd))));
    blocks
}

/// `printRestored(d, run)`.
pub fn print_restored(d: &Value, run: &str) -> Vec<Block> {
    let mode = d["mode"].as_str().unwrap_or("");
    let output = d["output"].as_str().unwrap_or("");
    let edits = d["edits"].as_array().cloned().unwrap_or_default();
    let aliased = d.get("aliased").filter(|v| v.is_object());
    let aliased_imports = aliased.and_then(|a| a["imports"].as_array()).cloned().unwrap_or_default();
    let mut fields = vec![
        ("input", d["input"].clone()),
        ("mode", d["mode"].clone()),
        ("exact", d["exact"].clone()),
        ("output", d["output"].clone()),
        ("files", s(file_list(&strs(&d["files"])))),
    ];
    let missing = strs(&d["missing"]);
    if !missing.is_empty() {
        fields.push(("missing", s(missing.join(", "))));
    }
    if !aliased_imports.is_empty() {
        let shown: Vec<String> = aliased_imports
            .iter()
            .map(|a| format!("{} ({})", a["import"].as_str().unwrap_or(""), a["file"].as_str().unwrap_or("")))
            .collect();
        fields.push(("aliased", s(shown.join(", "))));
    }
    if mode == "rebuilt" {
        let comps = strs(&d["components"]).join(", ");
        fields.push(("components", s(if comps.is_empty() { "none".to_string() } else { comps })));
        fields.push(("elements", d.get("elements").cloned().filter(|v| !v.is_null()).unwrap_or(Value::from(0))));
        let omitted = strs(&d["omitted"]);
        if !omitted.is_empty() {
            fields.push(("omitted", s(omitted.join(", "))));
        }
        let unknown = strs(&d["unknown"]);
        if !unknown.is_empty() {
            fields.push(("unknown", s(unknown.join(", "))));
        }
    }
    let present = |k: &str| d.get(k).map_or(false, |v| !v.is_null());
    if present("format") {
        fields.push(("format", d["format"].clone()));
    }
    if d.get("renderedBy").map_or(false, truthy) {
        fields.push(("renderedBy", d["renderedBy"].clone()));
    }
    if present("packages") {
        let p = strs(&d["packages"]).join(", ");
        fields.push(("packages", s(if p.is_empty() { "none".to_string() } else { p })));
    }
    if present("title") {
        fields.push(("title", d["title"].clone()));
    }
    if present("edited") {
        fields.push(("edited", d["edited"].clone()));
    }
    if present("stylesEdited") {
        fields.push(("stylesEdited", d["stylesEdited"].clone()));
    }
    let mut blocks = vec![
        section(&if mode == "embedded" { format!("Restored {output}") } else { format!("Rebuilt {output}") }, None),
        record_json(&obj(fields), None),
    ];
    if mode == "rebuilt" {
        blocks.push(text(
            "The file had no embedded source, so the page was rebuilt from its Astryx markup: text and layout only. Review it before use.",
        ));
    }
    if let Some(a) = aliased {
        for x in a["sameAsProject"].as_array().cloned().unwrap_or_default() {
            blocks.push(text(&format!(
                "The page imports {} through this project's alias, which reaches {}: the same file the page carries, so the page uses it and it was not written again.",
                x["import"].as_str().unwrap_or(""),
                x["file"].as_str().unwrap_or("")
            )));
        }
        for x in a["differs"].as_array().cloned().unwrap_or_default() {
            let import = x["import"].as_str().unwrap_or("");
            let project = x["project"].as_str().unwrap_or("");
            let exists = x.get("exists").map_or(false, truthy);
            let state = if x.get("changed").map_or(false, truthy) {
                format!("is the same as the page's copy, but files it imports differ here ({})", strs(&x["changed"]).join(", "))
            } else if exists {
                "differs from the copy the page carries".to_string()
            } else {
                "is not there".to_string()
            };
            let instead = x["instead"].as_array().cloned().unwrap_or_default();
            let instead_text = if instead.is_empty() {
                String::new()
            } else {
                format!(
                    " To change only the restored page, import the copy by a relative path instead: {}.",
                    instead
                        .iter()
                        .map(|i| format!("in {}, import '{}'", i["file"].as_str().unwrap_or(""), i["import"].as_str().unwrap_or("")))
                        .collect::<Vec<_>>()
                        .join("; ")
                )
            };
            blocks.push(text(&format!(
                "{import} reaches {project} in this project, which {state}. The page's copy came back as {}. The \"paths\" below apply to the whole project: with them, every file that imports {import} gets the page's copy{}.{instead_text}",
                x["file"].as_str().unwrap_or(""),
                if exists { format!(" instead of {project}") } else { String::new() }
            )));
        }
        if !aliased_imports.is_empty() && a.get("paths").map_or(false, truthy) {
            let one = aliased_imports.len() == 1;
            let paths = a["paths"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .map(|(k, v)| format!("{}: {}", crate::json::stringify(&s(k.clone()), 0), crate::json::stringify(v, 0)))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            blocks.push(text(&format!(
                "The page imports {} through a path alias that does not reach {} in this project, so {} came back in the page's own layout. To build or render the page again, set the \"paths\" of {} (create it if it is not there) to: {paths}.",
                if one { "a file" } else { "files" },
                if one { "it" } else { "them" },
                if one { "it" } else { "they" },
                a["config"].as_str().unwrap_or("")
            )));
        }
    }
    if d.get("edited").map_or(false, truthy) {
        blocks.push(section("Changed after the render", None));
        if !edits.is_empty() {
            for edit in &edits {
                let mut f = vec![
                    ("was", edit.get("was").cloned().filter(|v| !v.is_null()).unwrap_or(s("(added after the render)"))),
                    ("now", edit.get("now").cloned().filter(|v| !v.is_null()).unwrap_or(s("(removed after the render)"))),
                ];
                if edit.get("file").map_or(false, truthy) {
                    f.push(("file", edit["file"].clone()));
                    f.push(("line", edit["line"].clone()));
                }
                blocks.push(record_json(&obj(f), None));
            }
        } else {
            blocks.push(text(if d.get("stylesEdited").map_or(false, truthy) {
                "Only the styles changed after the render; the text did not."
            } else {
                "The markup changed after the render, but its text did not: only attributes, elements or formatting."
            }));
        }
        if d.get("moreEdits").map_or(false, truthy) {
            blocks.push(record_json(&obj(vec![("moreEdits", d["moreEdits"].clone())]), None));
        }
        blocks.push(text(
            "The restored files are the page as rendered, without these changes: make them in the restored files, then render again.",
        ));
    }
    if mode == "embedded" {
        let title = if present("title") { format!(" --title {}", shell_arg(d["title"].as_str().unwrap_or(""))) } else { String::new() };
        blocks.push(text(&format!(
            "Export it again: {run} experimental export {} --out {}{title}",
            shell_arg(output),
            shell_arg(d["input"].as_str().unwrap_or(""))
        )));
    }
    blocks
}

/// JS truthiness of a JSON value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(_) => v.as_f64().map_or(false, |n| n != 0.0 && !n.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

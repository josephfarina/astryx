//! `experimental theme preview add|list|remove|app`: the API calls
//! (`themeEditPreview*` in api/theme-edit/_adapter.mjs and _preview-app.mjs)
//! and their receipts (clients/cli/commands/experimental/theme.mjs).

use super::context::{edited_themes, refuse, require_project, theme_files, Extra};
use super::options::{preview_flags_once, preview_options_read, Answer};
use super::preview::*;
use super::project::{flat_record, project};
use super::{cmd, refuse as refuse_out, PREFIX};
use crate::cli::command::{CmdResult, Invocation, Out};
use crate::cli::format::{records, section, text, Block};
use crate::commands::template::ApiError;
use crate::discovery::nodepath as np;
use crate::discovery::package_manager::quote_command_argument;
use crate::json::{Map, Value};

fn sv(s: &str) -> Value {
    Value::String(s.to_string())
}

/// `run`'s end: the JSON envelope, or the receipt's blocks with this
/// project's run prefix in every command.
fn print(inv: &Invocation, out: &mut Out, result: &Value, blocks: Vec<Block>) {
    if inv.json() {
        out.json_out_response(result);
        return;
    }
    let shown: Vec<Block> = blocks.iter().map(|b| text(&cmd(&inv.cwd, &b.0))).collect();
    out.emit(&shown);
}

fn fail(inv: &Invocation, out: &mut Out, e: ApiError) -> CmdResult {
    refuse_out(inv, out, &e.message, e.suggestions, &e.code)
}

fn answer(inv: &Invocation, out: &mut Out, a: Answer) -> CmdResult {
    refuse_out(inv, out, &a.message, a.suggestions, a.code)
}

fn node(inv: &Invocation) -> &'static crate::cli::program::Node {
    crate::cli::program::root().at(&inv.name).expect("command")
}

fn cwd_of(inv: &Invocation) -> String {
    crate::commands::template::fsutil::path_str(&inv.cwd)
}

/// `inProject(options, lock, fn)`: the command at the project root, holding
/// `lock` when one is named, with paths in the reply that work from where it
/// ran.
fn in_project(from: &str, path: Option<&str>, lock: Option<&str>, f: impl FnOnce(&str, Option<&str>, bool) -> Result<Value, ApiError>) -> Result<Value, ApiError> {
    let (root, path) = match at_root(from, path) {
        Ok(r) => r,
        Err(e) => return Err(from_caller(e, &np::resolve1(from), from)),
    };
    let r = match lock {
        Some(name) => super::lock::with_lock(&root, name, false, None, |locked| f(&root, path.as_deref(), locked)),
        None => f(&root, path.as_deref(), true),
    };
    match r {
        Ok(v) => Ok(absolute(v, &root, from)),
        Err(e) => Err(from_caller(e, &root, from)),
    }
}

/// `absolute(result, root, from)`: a result's project paths made absolute
/// when the command ran in a folder below the root.
fn absolute(result: Value, root: &str, from: &str) -> Value {
    if np::resolve1(from) == root {
        return result;
    }
    const PROSE: [&str; 4] = ["see", "pictureProblem", "previewStale", "wiring"];
    let in_root = |p: &str| {
        let bare = p.trim_end_matches('/');
        !bare.is_empty() && !bare.starts_with('/') && !bare.starts_with('.') && np::exists(&np::join2(root, bare))
    };
    let prose_re = regress::Regex::new(r"(^|[\s(,])((?:themes|src|app)/[^\s,;)]*)").expect("pattern");
    fn map(v: Value, key: Option<&str>, f: &dyn Fn(&str, Option<&str>) -> String) -> Value {
        match v {
            Value::String(s) => Value::String(f(&s, key)),
            Value::Array(a) => Value::Array(a.into_iter().map(|x| map(x, key, f)).collect()),
            Value::Object(m) => Value::Object(m.into_iter().map(|(k, x)| {
                let y = map(x, Some(&k), f);
                (k, y)
            }).collect()),
            other => other,
        }
    }
    let f = |s: &str, key: Option<&str>| -> String {
        let prose = key.map_or(false, |k| PROSE.contains(&k));
        let path_alone = s.starts_with("themes/") && !s.contains(char::is_whitespace);
        if path_alone && !prose {
            return np::join2(root, s);
        }
        if prose {
            let line = preview_commands_from(s, root, from);
            let mut out = String::new();
            let mut last = 0;
            for m in prose_re.find_iter(&line) {
                let before = &line[m.group(1).unwrap()];
                let file = &line[m.group(2).unwrap()];
                out.push_str(&line[last..m.start()]);
                if file.starts_with("themes/") || in_root(file) {
                    out.push_str(before);
                    out.push_str(&np::join2(root, file));
                } else {
                    out.push_str(&line[m.range()]);
                }
                last = m.end();
            }
            out.push_str(&line[last..]);
            return out;
        }
        preview_commands_from(s, root, from)
    };
    map(result, None, &f)
}

// ---------------------------------------------------------------- list

/// `themeEditPreviewList({cwd, path})` at the project root.
fn list_api(cwd: &str, path: Option<&str>) -> Result<Value, ApiError> {
    require_project(cwd)?;
    let pf = path.map(|p| format!(" --path {}", quote_command_argument(p))).unwrap_or_default();
    let retry = |p: Option<&str>| format!("{PREVIEW} list{}", p.map(|p| format!(" --path {}", quote_command_argument(p))).unwrap_or_default());
    let at = preview_dir(cwd, path, DirOpts { optional: true, retry: Some(&retry), ..Default::default() })?;
    let data = match &at {
        Some(at) => read_preview(cwd, &at.dir, &pf)?,
        None => None,
    };
    let mut notes: Vec<String> = Vec::new();
    let theme_missing = match (&data, &at) {
        (Some(d), Some(at)) => d.theme.as_ref().map_or(false, |t| !np::exists(&theme_files(cwd, t).dir) && theme_elsewhere(cwd, &at.dir, t).is_none()),
        (Some(d), None) => d.theme.as_ref().map_or(false, |t| !np::exists(&theme_files(cwd, t).dir)),
        _ => false,
    };
    if let Some(at) = &at {
        if np::exists(&np::join2(&at.dir, PENDING)) {
            notes.push(format!("a preview change was stopped part way, so this list may be out of date; {PREVIEW} add{pf} finishes it"));
        }
    }
    let missing: Vec<String> = match (&data, &at) {
        (Some(d), Some(at)) => d.pages.iter().filter(|(_, _, file)| !np::exists(&np::join2(&at.dir, &format!("{file}.tsx")))).map(|(id, _, _)| id.clone()).collect(),
        _ => Vec::new(),
    };
    if at.is_some() && !missing.is_empty() {
        let many = missing.len() > 1;
        notes.push(format!(
            "{} {} listed, but {} gone, so the route does not build; {PREVIEW} add{pf} writes {} again",
            missing.join(", "),
            if many { "are" } else { "is" },
            if many { "their files are" } else { "its file is" },
            if many { "them" } else { "it" }
        ));
    }
    let elsewhere: Vec<String> = if data.is_none() { previews_in(cwd).into_iter().filter(|d| at.as_ref().map_or(true, |a| *d != a.dir)).collect() } else { Vec::new() };
    if !elsewhere.is_empty() {
        let shown3: Vec<&String> = elsewhere.iter().take(3).collect();
        notes.push(format!(
            "no preview here; {} {}: {}",
            if elsewhere.len() > 1 { "the previews are in" } else { "the preview is in" },
            shown3.iter().map(|d| format!("{}/", shown_dir(cwd, d))).collect::<Vec<_>>().join(", "),
            shown3.iter().map(|d| format!("{PREVIEW} list --path {}", quote_command_argument(&shown_dir(cwd, d)))).collect::<Vec<_>>().join("; ")
        ));
    }
    if data.is_none() && elsewhere.is_empty() {
        let add_retry = |p: Option<&str>| format!("{PREVIEW} add{}", p.map(|p| format!(" --path {}", quote_command_argument(p))).unwrap_or_default());
        if let Err(e) = preview_dir(cwd, path, DirOpts { write: true, retry: Some(&add_retry), ..Default::default() }) {
            let message = e.message.strip_suffix(" Nothing was written.").or_else(|| e.message.strip_suffix(" Nothing was changed.")).unwrap_or(&e.message);
            let way = e.suggestions.first().map(|s| format!(" Instead: {}", s.name)).unwrap_or_default();
            notes.push(format!("{PREVIEW} add{pf} refuses this folder: {message}{way}"));
        }
    }
    if let Some(theme) = data.as_ref().and_then(|d| d.theme.clone()).filter(|_| theme_missing) {
        let themes = edited_themes(cwd)?;
        notes.push(format!(
            "the preview wears {theme}, which is gone, so its route does not build; {PREVIEW} add{pf} switches it to {}",
            if themes.len() == 1 { themes[0].clone() } else { "the app's own theme".into() }
        ));
    }
    let pages: Vec<Value> = data
        .as_ref()
        .map(|d| {
            d.pages
                .iter()
                .map(|(id, label, _)| {
                    let mut m = Map::new();
                    m.insert("id".into(), sv(id));
                    m.insert("label".into(), sv(label));
                    if let Some(url) = at.as_ref().and_then(|at| page_url(cwd, at, id)) {
                        m.insert("url".into(), sv(&url));
                    }
                    if missing.contains(id) {
                        m.insert("missing".into(), Value::Bool(true));
                    }
                    Value::Object(m)
                })
                .collect()
        })
        .unwrap_or_default();
    let mut d = Map::new();
    d.insert("folder".into(), match (&at, &data) {
        (Some(at), Some(_)) => sv(&shown_dir(cwd, &at.dir)),
        _ => Value::Null,
    });
    d.insert("theme".into(), data.as_ref().and_then(|x| x.theme.clone()).map(Value::String).unwrap_or(Value::Null));
    d.insert("themeMissing".into(), Value::Bool(theme_missing));
    d.insert("pages".into(), Value::Array(pages));
    d.insert("notes".into(), Value::Array(notes.into_iter().map(Value::String).collect()));
    let mut r = Map::new();
    r.insert("type".into(), sv("themeEdit.previewList"));
    r.insert("data".into(), Value::Object(d));
    Ok(Value::Object(r))
}

pub fn list_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    if let Some(a) = preview_flags_once(&inv.argv, &inv.cwd, "list", &["path"]) {
        return answer(inv, out, a);
    }
    let path = inv.opt_str("path");
    let r = match in_project(&cwd_of(inv), path, None, |root, p, _| list_api(root, p)) {
        Ok(r) => r,
        Err(e) => return fail(inv, out, e),
    };
    let data = &r["data"];
    let blocks = if !data["folder"].is_null() {
        let mut shown = data.clone();
        if let Some(pages) = shown.get_mut("pages").and_then(|p| p.as_array_mut()) {
            for p in pages.iter_mut() {
                if let Some(m) = p.as_object_mut() {
                    if m.shift_remove("missing").map_or(false, |v| v == Value::Bool(true)) {
                        m.insert("file".into(), sv("missing"));
                    }
                }
            }
        }
        project(&shown)
    } else {
        let mut b = project(data);
        let refused = data["notes"].as_array().map_or(false, |n| n.iter().any(|x| x.as_str().map_or(false, |s| s.contains(" refuses this folder") || s.starts_with("no preview here; "))));
        if !refused {
            b.push(text(&format!("Tip: {PREFIX} preview add{}", path.map(|p| format!(" --path {}", quote_command_argument(p))).unwrap_or_default())));
        }
        b
    };
    print(inv, out, &r, blocks);
    Ok(())
}

// ---------------------------------------------------------------- remove

/// `themeEditPreviewRemove(page, {cwd, path})` at the project root.
fn remove_api(cwd: &str, page: Option<&str>, path: Option<&str>) -> Result<Value, ApiError> {
    require_project(cwd)?;
    let pf = path.map(|p| format!(" --path {}", quote_command_argument(p))).unwrap_or_default();
    let page_arg = page.map(|p| format!(" {}", quote_command_argument(p))).unwrap_or_default();
    let retry = |p: Option<&str>| format!("{PREVIEW} remove{page_arg}{}", p.map(|p| format!(" --path {}", quote_command_argument(p))).unwrap_or_default());
    let at = preview_dir(cwd, path, DirOpts { retry: Some(&retry), ..Default::default() })?.expect("a folder");
    if np::exists(&at.dir) && !std::fs::metadata(&at.dir).map(|m| m.is_dir()).unwrap_or(false) {
        let parent = np::dirname(&at.dir);
        let own = np::exists(&np::join2(&parent, PREVIEW_DATA));
        let others = previews_in(cwd);
        let run = if own {
            vec![retry(Some(&shown_dir(cwd, &parent)))]
        } else if !others.is_empty() {
            others.iter().take(3).map(|d| retry(Some(&shown_dir(cwd, d)))).collect()
        } else {
            vec![format!("{PREVIEW} list")]
        };
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &format!(
                "{} is a file; a preview is a folder{}.",
                super::folders::shown(cwd, &at.dir),
                if own { format!(", and this file is in the preview {}/", shown_dir(cwd, &parent)) } else { String::new() }
            ),
            Extra::run(run),
        ));
    }
    recover_preview(cwd, &at.dir)?;
    let mut dropped = Vec::new();
    let data = read_preview_dropping(cwd, &at.dir, &pf, Some(&mut dropped))?;
    let Some(_data) = data else {
        let others: Vec<String> = previews_in(cwd).into_iter().filter(|d| *d != at.dir).collect();
        let usual = preview_dir(cwd, None, DirOpts { optional: true, retry: Some(&retry), ..Default::default() }).ok().flatten().map(|a| a.dir);
        let add_retry = |p: Option<&str>| format!("{PREVIEW} add{}", p.map(|p| format!(" --path {}", quote_command_argument(p))).unwrap_or_default());
        let (addable, add_ways) = match preview_dir(cwd, path, DirOpts { write: true, retry: Some(&add_retry), ..Default::default() }) {
            Ok(_) => (true, Vec::new()),
            Err(e) => (false, e.suggestions.into_iter().map(|s| s.name).filter(|n| !n.starts_with(&format!("{PREVIEW} add"))).collect()),
        };
        let mut run: Vec<String> = others
            .iter()
            .take(3)
            .map(|d| format!("{PREVIEW} remove{page_arg}{}", if Some(d) == usual.as_ref() { String::new() } else { format!(" --path {}", quote_command_argument(&shown_dir(cwd, d))) }))
            .collect();
        if others.is_empty() {
            if addable {
                run.push(if holds_app(cwd, &at.dir) { format!("{PREVIEW} add") } else { format!("{PREVIEW} add{pf}") });
            } else {
                run.extend(add_ways);
            }
        }
        let also = if others.is_empty() {
            String::new()
        } else {
            format!(
                " {} {}.",
                if others.len() > 1 { "The previews here are in" } else { "The preview here is in" },
                others.iter().map(|d| format!("{}/", shown_dir(cwd, d))).collect::<Vec<_>>().join(", ")
            )
        };
        return Err(refuse(
            "ERR_NOT_FOUND",
            &format!("There is no theme preview in {}/ (no {PREVIEW_DATA}).{also}", shown_dir(cwd, &at.dir)),
            Extra::run(run),
        ));
    };
    // TEMP: the rest of removePreview (deleting the pages it wrote) is not
    // ported yet.
    Err(ApiError::new("astryx-rs: not cloned yet: removing a theme preview's pages", "ERR_UNKNOWN"))
}

/// `recoverPreview(cwd, dir)`: with no step record, the temp files a
/// stopped command left go, once their process is gone.
fn recover_preview(_cwd: &str, dir: &str) -> Result<Option<String>, ApiError> {
    let pending = np::join2(dir, PENDING);
    if !np::exists(&pending) {
        sweep_temps(dir);
        return Ok(None);
    }
    // TEMP: finishing a stopped preview change is not ported yet.
    Err(ApiError::new("astryx-rs: not cloned yet: finishing a stopped preview change", "ERR_UNKNOWN"))
}

/// `sweepTemps(dir)`: temp files of gone processes (`.<file>.astryx-<pid>-<id>.tmp`).
fn sweep_temps(dir: &str) {
    for sub in ["", PAGES_DIR, LEGACY_PAGES_DIR] {
        let folder = if sub.is_empty() { dir.to_string() } else { np::join2(dir, sub) };
        let Some(names) = np::list_dir(&folder) else { continue };
        for name in names {
            let Some(rest) = name.strip_prefix('.').and_then(|r| r.strip_suffix(".tmp")) else { continue };
            let Some(i) = rest.rfind(".astryx-") else { continue };
            if i == 0 {
                continue;
            }
            let tail = &rest[i + ".astryx-".len()..];
            let Some((pid, id)) = tail.split_once('-') else { continue };
            if pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) || id.is_empty() || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
                continue;
            }
            let pid: i64 = pid.parse().unwrap_or(0);
            let alive = pid as u32 == std::process::id() || std::path::Path::new(&format!("/proc/{pid}")).exists();
            if !alive || pid as u32 == std::process::id() {
                let _ = std::fs::remove_file(np::join2(&folder, &name));
            }
        }
    }
}

pub fn remove_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    if let Some(a) = preview_flags_once(&inv.argv, &inv.cwd, "remove", &["path"]) {
        return answer(inv, out, a);
    }
    let page = inv.arg(0).map(String::from);
    let path = inv.opt_str("path");
    let r = in_project(&cwd_of(inv), path, Some("preview"), |root, p, _| {
        remove_api(root, page.as_deref(), p).map_err(|mut err| {
            let pf = p.map(|p| format!(" --path {}", quote_command_argument(p))).unwrap_or_default();
            let whole = format!("{PREVIEW} remove{pf}");
            if page.is_some() && ["ERR_THEME_INVALID", "ERR_UNKNOWN_THEME", "ERR_THEME_LOAD"].contains(&err.code.as_str()) && !err.suggestions.iter().any(|s| s.name == whole) {
                err.suggestions.insert(0, crate::cli::command::Suggestion::new(whole, "do this instead: removes the whole preview, which needs no theme"));
            }
            err
        })
    });
    let r = match r {
        Ok(r) => r,
        Err(e) => return fail(inv, out, e),
    };
    let d = &r["data"];
    let pages: Vec<String> = d["pages"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().map(String::from)).collect()).unwrap_or_default();
    let page_s = page.clone().unwrap_or_default();
    let head = if pages.iter().any(|p| p.to_lowercase() == page_s.to_lowercase()) {
        format!("[ok] nothing was removed: {page_s} stays in the theme preview")
    } else if !pages.is_empty() {
        format!("[ok] removed {page_s} from the theme preview")
    } else if d["removed"].as_array().map_or(false, |a| !a.is_empty()) {
        format!("[ok] removed the theme preview in {}", crate::cli::format::js_string(&d["folder"]))
    } else {
        format!("[ok] nothing was removed: the theme preview in {} stays", crate::cli::format::js_string(&d["folder"]))
    };
    let mut blocks = vec![text(&head)];
    blocks.extend(project(d));
    print(inv, out, &r, blocks);
    Ok(())
}

// ---------------------------------------------------------------- add

/// `MAX_WORDS`: the words of a description the ranking reads.
const MAX_WORDS: usize = 40;

/// `appRootOf(cwd, dir)`: the nearest folder over `dir` inside the
/// project with a package.json, else the project.
fn app_root_of(cwd: &str, dir: &str) -> String {
    let mut at = dir.to_string();
    while at.starts_with(&format!("{cwd}/")) {
        if np::exists(&np::join2(&at, "package.json")) {
            return at;
        }
        at = np::dirname(&at);
    }
    cwd.to_string()
}

const DEFAULT_PAGE_IDS: [&str; 3] = ["overview", "components", "colors"];

/// `wholeNumberOf(text)`: a whole number as typed, or a number word.
fn whole_number_of(text: &str) -> Option<f64> {
    let t = text.trim_matches(crate::cli::format::js_ws).to_lowercase();
    let re = regress::Regex::new(r"^[+-]?\d+(?:\.0+)?$").expect("pattern");
    if re.find(&t).is_some() {
        return t.parse::<f64>().ok();
    }
    const WORDS: [(&str, f64); 29] = [
        ("zero", 0.0), ("one", 1.0), ("two", 2.0), ("three", 3.0), ("four", 4.0), ("five", 5.0), ("six", 6.0), ("seven", 7.0), ("eight", 8.0), ("nine", 9.0),
        ("ten", 10.0), ("eleven", 11.0), ("twelve", 12.0), ("thirteen", 13.0), ("fourteen", 14.0), ("fifteen", 15.0), ("sixteen", 16.0), ("seventeen", 17.0),
        ("eighteen", 18.0), ("nineteen", 19.0), ("twenty", 20.0), ("thirty", 30.0), ("forty", 40.0), ("fifty", 50.0), ("sixty", 60.0), ("seventy", 70.0),
        ("eighty", 80.0), ("ninety", 90.0), ("hundred", 100.0),
    ];
    WORDS.iter().find(|(w, _)| *w == t).map(|(_, n)| *n)
}

/// `unlabeledThemeName(s)`: a theme name without a pasted label.
pub(crate) fn unlabeled_theme_name(s: &str) -> String {
    let t = s.trim_matches(crate::cli::format::js_ws);
    let re = regress::Regex::with_flags(r"^(?:-+(?:theme|name|slug)(?:\s*[:=]\s*|\s+)|(?:theme|name|slug)\s*[:=]\s*)(?=\S)", "i").expect("pattern");
    let t = match re.find(t) {
        Some(m) => &t[m.end()..],
        None => t,
    };
    t.trim_matches(|c| c == '\'' || c == '"' || c == '`').trim_matches(crate::cli::format::js_ws).to_string()
}

/// The options `preview add` is given.
struct AddOptions {
    theme: Option<String>,
    template: Option<String>,
    top: Option<String>,
    path: Option<String>,
}

/// `addPreview(description, options)` at the project root, up to where
/// the pages are picked.
fn add_api(inv: &Invocation, cwd: &str, description: Option<String>, o: AddOptions) -> Result<Value, ApiError> {
    let theme = o.theme.as_deref().map(unlabeled_theme_name);
    if crate::discovery::release::is_outside_project(cwd) {
        let mut d = np::resolve1(cwd);
        while !np::exists(&np::join2(&d, "package.json")) && np::dirname(&d) != d {
            d = np::dirname(&d);
        }
        if np::exists(&np::join2(&d, "package.json")) {
            require_project(cwd)?;
        } else {
            return Err(refuse(
                "ERR_PROJECT_REQUIRED",
                "No package.json here, so there is no app to put the preview in.",
                Extra { run: super::context::lines(vec![format!("{PREVIEW} app <dir>  # a new starter app with the preview in it")]), ..Default::default() },
            ));
        }
    }
    let pf = o.path.as_deref().map(|p| format!(" --path {}", quote_command_argument(p))).unwrap_or_default();
    let tf = theme.as_deref().map(|t| format!(" --theme {}", quote_command_argument(t))).unwrap_or_default();
    let is_default = |v: Option<&str>| v.map_or(false, |v| DEFAULT_PAGE_IDS.contains(&v.trim_matches(crate::cli::format::js_ws).to_lowercase().as_str()));
    let blank = |v: Option<&str>| v.map_or(true, |v| v.trim_matches(crate::cli::format::js_ws).is_empty());
    let asked_id = [description.as_deref(), o.template.as_deref()].into_iter().find(|v| is_default(*v)).flatten().map(|v| v.trim_matches(crate::cli::format::js_ws).to_lowercase());
    let again = asked_id.is_some() && (blank(description.as_deref()) || is_default(description.as_deref())) && (blank(o.template.as_deref()) || is_default(o.template.as_deref()));
    let without_top = format!(
        "{PREVIEW} add{}",
        match &asked_id {
            Some(id) if is_default(description.as_deref()) => format!(" {id}"),
            Some(id) => format!(" --template {id}"),
            None if !blank(o.template.as_deref()) => format!(" --template {}", quote_command_argument(o.template.as_deref().unwrap().trim_matches(crate::cli::format::js_ws))),
            None => String::new(),
        }
    );
    let (description, template) = if again { (None, None) } else { (description, o.template.clone()) };
    let said = description.as_deref().unwrap_or("").trim_matches(crate::cli::format::js_ws).to_string();
    let named = template.as_deref().map(|t| t.trim_matches(crate::cli::format::js_ws).to_string());
    let said_arg = if said.is_empty() { String::new() } else { format!(" {}", quote_command_argument(&said)) };
    if named.as_deref() == Some("") {
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &format!("--template needs a page template id; without it, preview add adds {}.", if said.is_empty() { "the default pages" } else { "the pages the description names" }),
            Extra {
                run: super::context::lines(vec![format!("{PREVIEW} add{said_arg}{tf}{pf}"), crate::cli::env::format_cli_command_at(std::path::Path::new(cwd), "template --list --type page")]),
                ..Default::default()
            },
        ));
    }
    if !said.is_empty() && named.is_some() {
        let named = named.as_deref().unwrap_or("");
        // The page --template names is offered only when this app can add
        // it now; the description alone only when it relates to a page.
        let addable = is_default(Some(named)) || !super::ranking::showable_pages(cwd, cwd, &[named.to_string()], 1).is_empty();
        let relates = super::ranking::ranked_pages(inv, &said, cwd, &mut Vec::new(), &format!("{tf}{pf}"), Some(cwd), None).map_or(false, |p| !p.is_empty());
        let mut run = Vec::new();
        if addable {
            run.push(format!("{PREVIEW} add --template {}{tf}{pf}", quote_command_argument(named)));
        }
        if relates {
            run.push(format!("{PREVIEW} add {}{tf}{pf}", quote_command_argument(&said)));
        }
        if !addable && !relates {
            run.push(format!("{PREVIEW} add{tf}{pf}"));
        }
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &format!(
                "--template names the page; a description asks the ranking to pick one, so drop one of them.{}{}",
                if addable { String::new() } else { format!(" The {named} page cannot be added here as it is (a package it needs is missing, or no page template has that id).") },
                if relates { String::new() } else { format!(" No page template relates to \"{said}\".") }
            ),
            Extra::run(run),
        ));
    }
    if let Some(top) = o.top.as_deref() {
        let ok = top.len() == 1 && matches!(top, "1" | "2" | "3");
        if !ok {
            let offer = whole_number_of(top).map_or(1.0, |n| n.max(1.0).min(3.0));
            let run = if !said.is_empty() {
                vec![format!("{PREVIEW} add{said_arg}{}{tf}{pf}", if offer == 1.0 { String::new() } else { format!(" --top {}", crate::json::js_number_to_string(offer)) })]
            } else {
                vec![format!("{without_top}{tf}{pf}")]
            };
            return Err(refuse("ERR_INVALID_ARGUMENT", &format!("--top takes 1, 2 or 3, not \"{top}\"."), Extra::run(run)));
        }
        if said.is_empty() {
            let message = if named.is_some() || asked_id.is_some() {
                format!("--top says how many ranked pages to add; {} names one page, so drop --top.", asked_id.clone().unwrap_or_else(|| "--template".into()))
            } else {
                "--top says how many pages to add for a description, and there is none; without one, preview add adds the default pages.".to_string()
            };
            return Err(refuse("ERR_INVALID_ARGUMENT", &message, Extra { run: super::context::lines(vec![format!("{without_top}{tf}{pf}")]), ..Default::default() }));
        }
    }
    let retry = |p: Option<&str>| {
        format!(
            "{PREVIEW} add{said_arg}{}{}{tf}{}",
            named.as_deref().map(|n| format!(" --template {}", quote_command_argument(n))).unwrap_or_default(),
            o.top.as_deref().map(|t| format!(" --top {}", quote_command_argument(t))).unwrap_or_default(),
            p.map(|p| format!(" --path {}", quote_command_argument(p))).unwrap_or_default()
        )
    };
    let mut notes: Vec<String> = Vec::new();
    let all_words: Vec<&str> = if said.is_empty() { vec![] } else { said.split(crate::cli::format::js_ws).filter(|w| !w.is_empty()).collect() };
    let mut words = said.clone();
    let mut cut: Option<super::ranking::Cut> = None;
    if all_words.len() > MAX_WORDS {
        let mut seen: Vec<String> = Vec::new();
        let kept: Vec<&str> = all_words
            .iter()
            .filter(|w| {
                let k = w.to_lowercase();
                if seen.contains(&k) {
                    return false;
                }
                seen.push(k);
                true
            })
            .take(MAX_WORDS)
            .copied()
            .collect();
        words = kept.join(" ");
        notes.push(format!("the description has {} words; the first {MAX_WORDS} different ones picked the page", all_words.len()));
        cut = Some(super::ranking::Cut {
            typed: said.clone(),
            why: format!("Only the first {MAX_WORDS} different words of a description are read, and this one has {}", all_words.len()),
        });
    }
    let at = preview_dir(cwd, o.path.as_deref(), DirOpts { write: true, retry: Some(&retry), theme: theme.as_deref(), ..Default::default() })?;
    let Some(at) = at else { return Err(ApiError::new("astryx-rs: not cloned yet: a preview folder that is not there", "ERR_UNKNOWN")) };
    if let Some(r) = recover_preview(cwd, &at.dir)? {
        notes.push(r);
    }
    let existing = read_preview(cwd, &at.dir, &pf)?;
    let wore: Option<String> = existing.as_ref().and_then(|d| d.theme.clone());
    let again_with = |t: Option<&str>| {
        format!(
            "{PREVIEW} add{said_arg}{}{}{pf}",
            named.as_deref().map(|n| format!(" --template {}", quote_command_argument(n))).unwrap_or_default(),
            t.map(|t| format!(" --theme {t}")).unwrap_or_default()
        )
    };
    let themes = super::context::edited_themes(cwd)?;
    let without = match wore.as_deref().filter(|t| np::exists(&super::context::theme_files(cwd, t).dir)) {
        Some(t) => format!("leave out --theme and the preview keeps wearing {t}"),
        None if themes.len() == 1 => format!("leave out --theme and the pages wear {}, the one theme under themes/", themes[0]),
        None => "leave out --theme and the pages wear the app's own theme".to_string(),
    };
    let worn: Option<String> = if let Some(t) = theme.as_deref() {
        super::preview_app::worn_theme(cwd, t, &again_with, &without)?;
        Some(t.to_string())
    } else if wore.as_deref().map_or(false, |t| !np::exists(&super::context::theme_files(cwd, t).dir)) {
        // TEMP: a preview whose theme is gone (refuseThemeAway) is not ported yet.
        return Err(ApiError::new("astryx-rs: not cloned yet: a preview whose theme is gone", "ERR_UNKNOWN"));
    } else if wore.is_none() {
        if themes.len() > 1 {
            notes.push(format!("{} themes under themes/ ({}): the pages wear the app's own theme; pass --theme {} to wear one", themes.len(), themes.join(", "), themes[0]));
        }
        if themes.len() == 1 { Some(themes[0].clone()) } else { None }
    } else {
        wore.clone()
    };
    if let Some(t) = worn.as_deref() {
        super::preview_app::worn_theme(cwd, t, &again_with, &without)?;
    }
    crate::commands::experimental::theme_editor::cache::open_project(std::path::Path::new(cwd)).map_err(super::preview_app::api)?;
    if !words.is_empty() && named.is_none() {
        let app_root = app_root_of(cwd, &at.dir);
        super::ranking::ranked_pages(inv, &words, cwd, &mut notes, &format!("{tf}{pf}"), Some(&app_root), cut.as_ref())?;
    }
    // TEMP: the rest of addPreview (checking and writing the pages, the
    // route and the record) is not ported yet.
    Err(ApiError::new("astryx-rs: not cloned yet: writing the theme preview's pages", "ERR_UNKNOWN"))
}

pub fn add_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    if let Some(a) = preview_flags_once(&inv.argv, &inv.cwd, "add", &["theme", "template", "top", "path"]) {
        return answer(inv, out, a);
    }
    if let Some(a) = preview_options_read(&inv.argv, &inv.cwd, "add", node(inv)) {
        return answer(inv, out, a);
    }
    let words = inv.arg_list(0).join(" ");
    let description = if words.is_empty() { None } else { Some(words) };
    let o = AddOptions {
        theme: inv.opt_str("theme").map(String::from),
        template: inv.opt_str("template").map(String::from),
        top: inv.opt_str("top").map(String::from),
        path: inv.opt_str("path").map(String::from),
    };
    let path = o.path.clone();
    let r = in_project(&cwd_of(inv), path.as_deref(), Some("preview"), |root, p, _| add_api(inv, root, description, AddOptions { path: p.map(String::from), ..o }));
    let r = match r {
        Ok(r) => r,
        Err(e) => return fail(inv, out, e),
    };
    let d = &r["data"];
    let strs = |k: &str| -> Vec<String> { d[k].as_array().map(|a| a.iter().map(crate::cli::format::js_string).collect()).unwrap_or_default() };
    let added = strs("added");
    let refreshed = strs("refreshed");
    let mut said: Vec<String> = Vec::new();
    if !added.is_empty() {
        said.push(format!("added {}", added.join(", ")));
    }
    if !refreshed.is_empty() {
        let many = refreshed.len() > 1;
        said.push(format!("{} {} there already and {} written again", refreshed.join(", "), if many { "were" } else { "was" }, if many { "are" } else { "is" }));
    }
    let said = if said.is_empty() { "pages refreshed".to_string() } else { said.join("; ") };
    let mut rest = d.clone();
    let matched = rest.as_object_mut().and_then(|m| m.shift_remove("matched")).unwrap_or(Value::Array(vec![]));
    let skipped = rest.as_object_mut().and_then(|m| m.shift_remove("skipped")).unwrap_or(Value::Array(vec![]));
    let mut blocks = vec![text(&format!("[ok] theme preview in {}: {said}", crate::cli::format::js_string(&d["folder"])))];
    blocks.extend(project(&rest));
    if let Some(m) = matched.as_array().filter(|a| !a.is_empty()) {
        blocks.push(section("matched:", None));
        blocks.push(records(&m.iter().map(|x| crate::cli::format::json_fields(x, None)).collect::<Vec<_>>()));
    }
    if let Some(s) = skipped.as_array().filter(|a| !a.is_empty()) {
        blocks.push(section("skipped:", None));
        blocks.push(super::project::block_records(&s.iter().map(flat_record).collect::<Vec<_>>()));
    }
    print(inv, out, &r, blocks);
    Ok(())
}

// ---------------------------------------------------------------- app

pub fn app_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    if let Some(a) = preview_flags_once(&inv.argv, &inv.cwd, "app", &["theme"]) {
        return answer(inv, out, a);
    }
    if let Some(a) = preview_options_read(&inv.argv, &inv.cwd, "app", node(inv)) {
        return answer(inv, out, a);
    }
    let from = cwd_of(inv);
    let dir = inv.arg(0).map(String::from);
    let theme = inv.opt_str("theme").map(String::from);
    let lock = theme.as_deref().map(|t| {
        let mut name = String::from("theme-");
        name.extend(t.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(80));
        name
    });
    let r = (|| {
        let (root, _) = at_root(&from, None).map_err(|e| from_caller(e, &np::resolve1(&from), &from))?;
        // The folder as given, kept pointing where it was given.
        let given = dir.as_deref().map(|d| {
            if !d.trim_matches(crate::cli::format::js_ws).is_empty() && d == d.trim_matches(crate::cli::format::js_ws) {
                let r = np::relative(&root, &np::resolve(&[&from, d]));
                if r.is_empty() { ".".to_string() } else { r }
            } else {
                d.to_string()
            }
        });
        let run = |_locked: bool| super::preview_app::preview_app(&root, given.as_deref(), theme.as_deref());
        let res = match &lock {
            Some(name) => super::lock::with_lock(&root, name, true, None, run),
            None => run(true),
        };
        res.map(|v| super::preview_app::from_here(absolute(v, &root, &from), &root, &from)).map_err(|e| from_caller(e, &root, &from))
    })();
    let r = match r {
        Ok(r) => r,
        Err(e) => return fail(inv, out, e),
    };
    let mut blocks = vec![text(&format!("[ok] new app in {} with the theme preview", crate::cli::format::js_string(&r["data"]["folder"])))];
    blocks.extend(project(&r["data"]));
    print(inv, out, &r, blocks);
    Ok(())
}

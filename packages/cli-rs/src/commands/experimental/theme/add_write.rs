//! How `preview add` writes a preview: ports of `checkWrite`,
//! `editedByHand`, `commitPreview`, `movedPages`, `tidyPageFolders`,
//! `recordPreview`, `openLine`, `pageUrls`, `typeScriptNotes`,
//! `typescriptInstallLine`, `appCompilerOptions`, `coreStylesheetMissing`
//! (with `layoutImportsSheet`, `importSpecifiers` and `tsconfigAliases`) and
//! `nextConfigNotes` in api/theme-edit/_preview-app.mjs.

use super::context::{install_line, refuse, theme_files, Extra};
use super::folders::shown;
use super::hashes::{content_hash, digest, old_content_hash, same_as_recorded};
use super::preview::*;
use super::preview_app::confined;
use crate::commands::template::ApiError;
use crate::discovery::nodepath as np;
use crate::json::{Map, Value};

/// A file's text when it is a regular file that can be read (`regularText`).
pub fn regular_text(file: &str) -> Option<String> {
    read_regular_file(file).ok()
}

/// The record's string list at `key`.
pub fn strs(data: &Map<String, Value>, key: &str) -> Vec<String> {
    data.get(key).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

pub fn set_strs(data: &mut Map<String, Value>, key: &str, list: &[String]) {
    data.insert(key.into(), Value::Array(list.iter().map(|s| Value::String(s.clone())).collect()));
}

/// The record's pages, as `{id, label, file}` objects.
pub fn pages(data: &Map<String, Value>) -> Vec<Map<String, Value>> {
    data.get("pages").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_object().cloned()).collect()).unwrap_or_default()
}

pub fn set_pages(data: &mut Map<String, Value>, list: Vec<Map<String, Value>>) {
    data.insert("pages".into(), Value::Array(list.into_iter().map(Value::Object).collect()));
}

pub fn page_field(p: &Map<String, Value>, k: &str) -> String {
    p.get(k).map(|v| crate::cli::format::js_string(v)).unwrap_or_default()
}

fn hash_of(data: &Map<String, Value>, rel: &str) -> Option<String> {
    data.get("hashes").and_then(|h| h.get(rel)).and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(String::from)
}

/// `editedByHand(dir, data, rel)`: a file the preview wrote, changed since.
pub fn edited_by_hand(dir: &str, data: &Map<String, Value>, rel: &str) -> Result<bool, ApiError> {
    let Some(was) = hash_of(data, rel) else { return Ok(false) };
    match read_regular_file(&np::join2(dir, rel)) {
        Ok(text) => {
            if was.starts_with("v2:") || was.starts_with("v3:") {
                return Ok(!same_as_recorded(&text, &was).map_err(not_read)?);
            }
            Ok(old_content_hash(&text) != was && digest(text.as_bytes()) != was)
        }
        Err(code) => Ok(code == "ENOTREG"),
    }
}

fn not_read(why: String) -> ApiError {
    ApiError::new(&format!("astryx-rs: not cloned yet: reading this syntax for a preview file's hash ({why})"), "ERR_UNKNOWN")
}

/// `contentHash(text)`, with syntax this port does not read named.
pub fn hash(text: &str) -> Result<String, ApiError> {
    content_hash(text).map_err(not_read)
}

/// `checkWrite(cwd, dir, data, w, elsewhere)`: a planned write checked
/// before anything is written.
pub fn check_write(cwd: &str, dir: &str, data: &Map<String, Value>, rel: &str, text: &str, elsewhere: &str) -> Result<(), ApiError> {
    let file = confined(&np::join2(dir, rel), dir, "a preview file", Some(cwd), "")?;
    let Ok(st) = std::fs::symlink_metadata(&file) else { return Ok(()) };
    let name = shown(cwd, &file);
    if !st.is_file() {
        return Err(refuse(
            "ERR_FILE_EXISTS",
            &format!("{name} is {}, where the preview writes a file; it is never replaced.", if st.is_dir() { "a folder" } else { "not a plain file" }),
            Extra::run([elsewhere.to_string()]),
        ));
    }
    if read_regular_file(&file).ok().as_deref() == Some(text) {
        return Ok(());
    }
    let page = regress::Regex::new(r"^_?pages\/([^/]+)\.tsx$").expect("pattern").find(rel).is_some();
    if !strs(data, "files").iter().any(|f| f == rel) {
        let extra = if page {
            Extra {
                fix: Some(format!("give {name} another name if you want to keep it, then run the command again; or add another page")),
                ..Extra::run([crate::cli::env::format_cli_command_at(std::path::Path::new(cwd), "template --list --type page")])
            }
        } else {
            Extra { fix: Some(format!("move {name} out of the folder, then run the command again; or put the preview in another folder")), ..Extra::run([elsewhere.to_string()]) }
        };
        return Err(refuse("ERR_FILE_EXISTS", &format!("{name} exists and the preview did not write it; it is never replaced."), extra));
    }
    // A file another command wrote while this one was stopped is not a hand
    // edit: say the lock was taken.
    crate::commands::experimental::theme_editor::files::refuse_if_lock_lost().map_err(super::preview_app::api)?;
    if edited_by_hand(dir, data, rel)? {
        return Err(refuse(
            "ERR_FILE_EXISTS",
            &format!("{name} was changed by hand after the preview wrote it, so it is not replaced."),
            Extra {
                fix: Some(format!(
                    "move {name} out of {}/ (copy what you changed somewhere else in the app, importing nothing from the preview folder), then run the command again",
                    shown_dir(cwd, dir)
                )),
                ..Default::default()
            },
        ));
    }
    Ok(())
}

/// One planned write: the file (relative to the preview folder), its text,
/// and whether a file moved as it is keeps its recorded hash.
#[derive(Clone)]
pub struct Write {
    pub rel: String,
    pub text: String,
    pub keep_hash: bool,
}

/// `tempFor(file)`: a temp file beside it.
fn temp_for(file: &str) -> String {
    const CHARS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) ^ (file.len() as u64).rotate_left(17);
    let tag: String = (0..8)
        .map(|_| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            CHARS[((seed >> 33) % CHARS.len() as u64) as usize] as char
        })
        .collect();
    np::join2(&np::dirname(file), &format!(".{}.astryx-{}-{tag}.tmp", np::basename(file), crate::host::process::id()))
}

/// `commitPreview(cwd, dir, data, writes, deletes, again)`: every write
/// staged, a step record left, all renamed into place, the deletes run and
/// the record written; on a failure everything is put back.
pub fn commit_preview(cwd: &str, dir: &str, data: &mut Map<String, Value>, writes: &[Write], deletes: &[String], again: &str) -> Result<(), ApiError> {
    let mut temps: Vec<(String, String)> = Vec::new();
    let mut staged: Vec<String> = Vec::new();
    let mut made: Vec<String> = Vec::new();
    let mut touched: Vec<(String, Option<Vec<u8>>)> = Vec::new();
    let before = |file: &str| -> Option<Vec<u8>> { std::fs::metadata(file).ok().filter(|m| m.is_file()).and_then(|_| std::fs::read(file).ok()) };
    let pending_file = np::join2(dir, PENDING);
    let old: Value = before(&np::join2(dir, PREVIEW_DATA)).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let mut current = dir.to_string();
    let mut step = "written";
    let result: Result<(), (Option<String>, Option<ApiError>)> = (|| {
        let io = |e: std::io::Error| (Some(super::lock::io_code(&e)), None);
        let mut hashes: Map<String, Value> = data.get("hashes").and_then(|h| h.as_object()).cloned().unwrap_or_default();
        for w in writes {
            if !w.keep_hash || !hashes.get(&w.rel).map_or(false, |h| h.as_str().map_or(false, |s| !s.is_empty())) {
                hashes.insert(w.rel.clone(), Value::String(hash(&w.text).map_err(|e| (None, Some(e)))?));
            }
        }
        for rel in deletes {
            hashes.shift_remove(rel);
        }
        let files = strs(data, "files");
        hashes.retain(|k, _| files.contains(k));
        data.insert("hashes".into(), Value::Object(hashes));
        if !files.iter().any(|f| f == PREVIEW_DATA) {
            let mut f = files.clone();
            f.push(PREVIEW_DATA.into());
            set_strs(data, "files", &f);
        }
        let tmp = |file: &str, temps: &mut Vec<(String, String)>| -> String {
            if let Some((_, t)) = temps.iter().find(|(f, _)| f == file) {
                return t.clone();
            }
            let t = temp_for(file);
            temps.push((file.to_string(), t.clone()));
            t
        };
        for w in writes {
            current = confined(&np::join2(dir, &w.rel), dir, "a preview file", Some(cwd), "").map_err(|e| (None, Some(e)))?;
            let folder = np::dirname(&current);
            let mut missing = Vec::new();
            let mut d = folder.clone();
            while !np::exists(&d) {
                missing.insert(0, d.clone());
                d = np::dirname(&d);
            }
            std::fs::create_dir_all(&folder).map_err(io)?;
            made.extend(missing);
            let t = tmp(&current, &mut temps);
            staged.push(t.clone());
            std::fs::write(&t, &w.text).map_err(io)?;
            if let Ok(m) = std::fs::metadata(&current) {
                let _ = std::fs::set_permissions(&t, m.permissions());
            }
        }
        current = pending_file.clone();
        let mut delete_hashes = Map::new();
        for rel in deletes {
            let f = confined(&np::join2(dir, rel), dir, "a preview file", Some(cwd), "").map_err(|e| (None, Some(e)))?;
            if let Some(text) = before(&f).filter(|t| !t.is_empty()) {
                delete_hashes.insert(rel.clone(), Value::String(hash(&String::from_utf8_lossy(&text)).map_err(|e| (None, Some(e)))?));
            }
        }
        let mut pending = Map::new();
        pending.insert("version".into(), Value::from(1));
        pending.insert("record".into(), Value::Object(data.clone()));
        pending.insert("old".into(), old.clone());
        pending.insert("temps".into(), Value::Array(temps.iter().map(|(_, t)| Value::String(np::relative(dir, t))).collect()));
        pending.insert("deletes".into(), Value::Array(deletes.iter().map(|d| Value::String(d.clone())).collect()));
        pending.insert("deleteHashes".into(), Value::Object(delete_hashes));
        crate::commands::experimental::theme_editor::files::write_whole(std::path::Path::new(&pending_file), format!("{}\n", crate::json::stringify(&Value::Object(pending), 2)))
            .map_err(|e| (None, Some(super::preview_app::api(e))))?;
        for w in writes {
            current = np::join2(dir, &w.rel);
            touched.push((current.clone(), before(&current)));
            let t = tmp(&current, &mut temps);
            std::fs::rename(&t, &current).map_err(io)?;
        }
        staged.clear();
        step = "removed";
        for rel in deletes {
            current = confined(&np::join2(dir, rel), dir, "a preview file", Some(cwd), "").map_err(|e| (None, Some(e)))?;
            let Some(was) = before(&current) else { continue };
            touched.push((current.clone(), Some(was)));
            std::fs::remove_file(&current).map_err(io)?;
        }
        step = "written";
        current = np::join2(dir, PREVIEW_DATA);
        touched.push((current.clone(), before(&current)));
        let t = tmp(&current, &mut temps);
        staged.push(t.clone());
        std::fs::write(&t, format!("{}\n", crate::json::stringify(&Value::Object(data.clone()), 2))).map_err(io)?;
        if let Ok(m) = std::fs::metadata(&current) {
            let _ = std::fs::set_permissions(&t, m.permissions());
        }
        std::fs::rename(&t, &current).map_err(io)?;
        let _ = std::fs::remove_file(&pending_file);
        Ok(())
    })();
    let Err((code, err)) = result else { return Ok(()) };
    let _ = std::fs::remove_file(&pending_file);
    for t in &staged {
        let _ = std::fs::remove_file(t);
    }
    for (file, was) in touched.iter().rev() {
        let _ = match was {
            None => std::fs::remove_file(file),
            Some(b) => std::fs::write(file, b),
        };
    }
    for d in made.iter().rev() {
        let _ = std::fs::remove_dir(d);
    }
    if let Some(e) = err {
        return Err(e);
    }
    Err(refuse(
        "ERR_WRITE_FAILED",
        &format!("{} could not be {step} ({}), so every file of the preview was put back as it was.", shown(cwd, &current), code.unwrap_or_default()),
        Extra::run([format!("{again}  # once the cause is fixed")]),
    ))
}

/// What `movedPages` plans.
pub struct Moved {
    pub writes: Vec<Write>,
    pub deletes: Vec<String>,
    pub moved: Vec<String>,
}

/// `movedPages(cwd, dir, data)`: pages an older release wrote in pages/,
/// moved to _pages/ with their hashes.
pub fn moved_pages(cwd: &str, dir: &str, data: &mut Map<String, Value>) -> Result<Moved, ApiError> {
    let mut out = Moved { writes: vec![], deletes: vec![], moved: vec![] };
    let mut list = pages(data);
    for p in list.iter_mut() {
        let file = page_field(p, "file");
        let id = page_field(p, "id");
        let from = format!("{file}.tsx");
        if !file.starts_with(&format!("{LEGACY_PAGES_DIR}/")) || !strs(data, "files").contains(&from) {
            continue;
        }
        let to = format!("{PAGES_DIR}/{id}.tsx");
        let target = confined(&np::join2(dir, &to), dir, "a preview file", Some(cwd), "")?;
        let text = read_regular_file(&confined(&np::join2(dir, &from), dir, "a preview file", Some(cwd), "")?).ok();
        if np::exists(&target) && (text.is_none() || regular_text(&target) != text) {
            return Err(refuse(
                "ERR_FILE_EXISTS",
                &format!("{} exists and the preview did not write it; the preview moves its pages there.", shown(cwd, &target)),
                Extra { fix: Some(format!("give {} another name if you want to keep it, then run the command again", shown(cwd, &target))), ..Default::default() },
            ));
        }
        p.insert("file".into(), Value::String(format!("{PAGES_DIR}/{id}")));
        let files: Vec<String> = strs(data, "files").into_iter().map(|f| if f == from { to.clone() } else { f }).collect();
        set_strs(data, "files", &files);
        if let Some(h) = hash_of(data, &from) {
            if let Some(Value::Object(hs)) = data.get_mut("hashes") {
                hs.insert(to.clone(), Value::String(h));
                hs.shift_remove(&from);
            }
        }
        let Some(text) = text else { continue };
        out.writes.push(Write { rel: to, text, keep_hash: true });
        out.deletes.push(from);
        out.moved.push(id);
    }
    set_pages(data, list);
    Ok(out)
}

/// `tidyPageFolders(dir)`: the page folders go when nothing is left in them.
pub fn tidy_page_folders(dir: &str) {
    for sub in [PAGES_DIR, LEGACY_PAGES_DIR] {
        let _ = std::fs::remove_dir(np::join2(dir, sub));
    }
}

/// `recordPreview(cwd, slug, dir, keep)`: a preview folder recorded for a
/// theme in themes/<theme>/previews.json, or with `keep` false forgotten.
pub fn record_preview(cwd: &str, slug: &str, dir: &str, keep: bool) -> Result<(), ApiError> {
    let tdir = theme_files(cwd, slug).dir;
    if !np::exists(&tdir) {
        return Ok(());
    }
    let file = np::join2(&tdir, "previews.json");
    let rel = np::relative(cwd, dir);
    let mut list: Vec<String> = read_regular_file(&file)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .map(|r| np::resolve(&[cwd, &crate::cli::format::js_string(r)]))
        .filter(|d| !np::relative(cwd, d).starts_with(".."))
        .map(|d| np::relative(cwd, &d))
        .filter(|x| *x != rel)
        .collect();
    if keep {
        list.push(rel);
    }
    if list.is_empty() {
        let _ = std::fs::remove_file(&file);
        return Ok(());
    }
    let text = format!("{}\n", crate::json::stringify(&Value::Array(list.into_iter().map(Value::String).collect()), 2));
    crate::commands::experimental::theme_editor::files::write_whole(std::path::Path::new(&file), text).map_err(super::preview_app::api)
}

/// `routesOf(cwd, at)`.
fn routes_of(cwd: &str, at: &At) -> Option<String> {
    at.app.clone().or_else(|| [np::join2(cwd, "app"), np::join(&[cwd, "src", "app"])].into_iter().find(|r| at.dir.starts_with(&format!("{r}/"))))
}

/// `encodeURIComponent(seg)`.
fn encode_uri_component(seg: &str) -> String {
    let mut out = String::new();
    for b in seg.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `openLine(cwd, at)`: how to open the preview, from where it is.
pub fn open_line(cwd: &str, at: &At) -> String {
    if let Some(app) = routes_of(cwd, at) {
        let segs = crate::discovery::next_routes::url_segments(std::path::Path::new(&app), std::path::Path::new(&at.dir));
        let param = |s: &str| s.len() > 2 && s.starts_with('[') && s.ends_with(']');
        let params: Vec<&String> = segs.iter().filter(|s| param(s)).collect();
        let url: Vec<String> = segs
            .iter()
            .map(|s| if param(s) { format!("<{}>", s.trim_start_matches('[').trim_start_matches('.').trim_end_matches(']')) } else { encode_uri_component(s) })
            .collect();
        let base = next_base_path(cwd);
        return format!(
            "open {}/{} in the running app{}{}",
            base.clone().unwrap_or_default(),
            url.join("/"),
            if params.is_empty() { String::new() } else { format!(", with a value for {}", params.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")) },
            if base.is_none() { ", after the basePath next.config sets from code (it goes in front)" } else { "" }
        );
    }
    let routes: Vec<&str> = ["app", "src/app"].into_iter().filter(|r| np::exists(&np::join2(cwd, r))).collect();
    if let Some(r) = routes.first() {
        return format!(
            "the preview is in {}/, outside the app's routes folder ({r}/), so the app does not serve it: put it there with --path {r}/theme-preview",
            shown_dir(cwd, &at.dir)
        );
    }
    format!(
        "no app routes folder (app/ or src/app/) was found, so the preview is in {}/; serve page.tsx from a route of your app, or make a starter app around a preview with {PREVIEW} app <dir>",
        shown_dir(cwd, &at.dir)
    )
}

/// `pageUrls(cwd, at, ids)`.
pub fn page_urls(cwd: &str, at: &At, ids: &[String]) -> Value {
    Value::Object(ids.iter().filter_map(|id| page_url(cwd, at, id).map(|u| (id.clone(), Value::String(u)))).collect())
}

/// `appCompilerOptions(cwd)`: the app's tsconfig.json compiler options
/// (comments and trailing commas allowed), or none when there is none.
fn app_compiler_options(cwd: &str) -> Option<Map<String, Value>> {
    let text = std::fs::read_to_string(np::join2(cwd, "tsconfig.json")).ok()?;
    let strip = regress::Regex::with_flags(r#"("(?:[^"\\]|\\.)*")|\/\*[\s\S]*?\*\/|\/\/.*$"#, "gm").expect("pattern");
    let mut out = String::new();
    let mut last = 0;
    for m in strip.find_iter(&text) {
        out.push_str(&text[last..m.start()]);
        if let Some(g) = m.group(1) {
            out.push_str(&text[g]);
        }
        last = m.end();
    }
    out.push_str(&text[last..]);
    let commas = regress::Regex::new(r",(\s*[}\]])").expect("pattern");
    let mut json = String::new();
    let mut last = 0;
    for m in commas.find_iter(&out) {
        json.push_str(&out[last..m.start()]);
        json.push_str(&out[m.group(1).expect("group")]);
        last = m.end();
    }
    json.push_str(&out[last..]);
    match crate::js::jsonparse::parse(&json) {
        Ok(v) => Some(v.get("compilerOptions").and_then(|o| o.as_object()).cloned().unwrap_or_default()),
        Err(_) => Some(Map::new()),
    }
}

/// `typescriptInstallLine(cwd)`.
fn typescript_install_line(cwd: &str) -> String {
    let packages: Vec<String> = ["typescript", "@types/react", "@types/node"].iter().map(|s| s.to_string()).collect();
    if let Some(g) = crate::discovery::package_manager::install_guidance_for(&packages, cwd) {
        return g;
    }
    let line = install_line(cwd, &packages);
    let re = regress::Regex::new(r" (add|install) ").expect("pattern");
    match re.find(&line) {
        Some(m) => format!("{} {} -D {}", &line[..m.start()], &line[m.group(1).expect("group")], &line[m.end()..]),
        None => line,
    }
}

/// `typeScriptNotes(cwd, dir, added)`.
pub fn type_script_notes(cwd: &str, dir: &str, added: &[String]) -> Vec<String> {
    let Some(options) = app_compiler_options(cwd) else {
        let has_ts = matches!(
            crate::js::resolve::resolve("typescript", std::path::Path::new(&np::join2(cwd, "package.json")), crate::js::resolve::Mode::Cjs),
            Ok(crate::js::resolve::Resolved::File(_)) | Ok(crate::js::resolve::Resolved::Builtin(_))
        );
        return if has_ts {
            vec![]
        } else {
            vec![format!("the app has no TypeScript, and the preview's files are .tsx, so the next build sets it up; to do it now: {}", typescript_install_line(cwd))]
        };
    };
    let templates: Vec<&String> = added.iter().filter(|id| !["overview", "components", "colors"].contains(&id.as_str())).collect();
    if options.get("noUncheckedIndexedAccess") != Some(&Value::Bool(true)) || templates.is_empty() {
        return vec![];
    }
    let files: Vec<String> = templates.iter().map(|id| shown(cwd, &np::join(&[dir, PAGES_DIR, &format!("{id}.tsx")]))).collect();
    vec![format!(
        "the app's tsconfig.json turns on noUncheckedIndexedAccess, and {} {} written as the page template ships, which may not pass it; if the build stops there, fix the reported lines or remove the page with {PREVIEW} remove {}",
        files.join(", "),
        if files.len() > 1 { "are" } else { "is" },
        templates[0]
    )]
}

/// `nextConfigNotes(cwd)`.
pub fn next_config_notes(cwd: &str) -> Vec<String> {
    let c = super::next_config::read_next_config(cwd);
    match c.page_extensions {
        super::next_config::Setting::Unknown => vec![format!(
            "{} sets pageExtensions in a way only running it tells; the preview's route is page.tsx, so \"tsx\" must be in it",
            c.file.unwrap_or_default()
        )],
        _ => vec![],
    }
}

/// `tsconfigAliases(cwd)`: the import aliases the app's tsconfig paths set.
fn tsconfig_aliases(cwd: &str) -> Vec<(String, Vec<String>)> {
    let o = app_compiler_options(cwd);
    let base_url = np::resolve(&[cwd, o.as_ref().and_then(|o| o.get("baseUrl")).and_then(|b| b.as_str()).unwrap_or(".")]);
    let mut out = Vec::new();
    for (key, targets) in o.as_ref().and_then(|o| o.get("paths")).and_then(|p| p.as_object()).into_iter().flatten() {
        let (Some(prefix), Some(list)) = (key.strip_suffix('*'), targets.as_array()) else { continue };
        if !key.ends_with("/*") {
            continue;
        }
        let to: Vec<String> = list.iter().filter_map(|t| t.as_str()).filter(|t| t.ends_with("/*")).map(|t| np::resolve(&[&base_url, &t[..t.len() - 2]])).collect();
        out.push((prefix.to_string(), to));
    }
    out
}

/// `referencedPaths(source)`: the files the leading reference comments name.
fn referenced_paths(source: &str) -> Vec<String> {
    let alloc = oxc_allocator::Allocator::default();
    let ret = oxc_parser::Parser::new(&alloc, source, oxc_span::SourceType::tsx().with_module(true)).parse();
    use oxc_span::GetSpan;
    let first = ret.program.body.first().map(|s| s.span().start).unwrap_or(u32::MAX);
    let re = regress::Regex::new(r#"^\/\s*<reference\s+path\s*=\s*(["'])(.+?)\1"#).expect("pattern");
    let mut out = Vec::new();
    for c in ret.program.comments.iter() {
        if !matches!(c.kind, oxc_ast::ast::CommentKind::Line) || c.span.start >= first {
            continue;
        }
        let value = &source[c.span.start as usize + 2..c.span.end as usize];
        if let Some(m) = re.find(value) {
            out.push(value[m.group(2).expect("group")].to_string());
        }
    }
    out
}

/// `importSpecifiers(file, text)`.
fn import_specifiers(file: &str, text: &str) -> Vec<String> {
    if file.ends_with(".css") || file.ends_with(".scss") {
        let no_comments = regress::Regex::new(r"\/\*[\s\S]*?\*\/").expect("pattern");
        let mut plain = String::new();
        let mut last = 0;
        for m in no_comments.find_iter(text) {
            plain.push_str(&text[last..m.start()]);
            last = m.end();
        }
        plain.push_str(&text[last..]);
        let re = regress::Regex::new(r#"@import\s+(?:url\()?\s*['"]([^'"]+)['"]"#).expect("pattern");
        return re.find_iter(&plain).map(|m| plain[m.group(1).expect("group")].to_string()).collect();
    }
    let mut out = crate::commands::template::needs::parsed_specifiers(text);
    out.extend(referenced_paths(text));
    out
}

/// `layoutImportsSheet(cwd, app, sheet, dir)`: whether a layout over the
/// preview imports Core's stylesheet, through the files it imports.
fn layout_imports_sheet(cwd: &str, app: &str, dir: &str) -> bool {
    let mut starts = Vec::new();
    let mut at = dir.to_string();
    loop {
        for x in ["tsx", "ts", "jsx", "js"] {
            let f = np::join2(&at, &format!("layout.{x}"));
            if np::exists(&f) {
                starts.push(f);
            }
        }
        if at == app || !at.starts_with(&format!("{app}/")) {
            break;
        }
        at = np::dirname(&at);
    }
    if starts.is_empty() {
        return false;
    }
    let aliases = tsconfig_aliases(cwd);
    let mut seen: Vec<String> = Vec::new();
    fn reads(file: &str, depth: usize, cwd: &str, aliases: &[(String, Vec<String>)], seen: &mut Vec<String>) -> bool {
        if seen.iter().any(|s| s == file) || depth > 4 {
            return false;
        }
        seen.push(file.to_string());
        let Ok(text) = std::fs::read_to_string(file) else { return false };
        let specs = import_specifiers(file, &text);
        if specs.iter().any(|s| s == "@astryxdesign/core/astryx.css") {
            return true;
        }
        for spec in &specs {
            let bases: Vec<String> = match aliases.iter().find(|(p, _)| spec.starts_with(p.as_str())) {
                Some((p, to)) => to.iter().map(|t| np::join2(t, &spec[p.len()..])).collect(),
                None if spec.starts_with("@/") => vec![np::join(&[cwd, "src", &spec[2..]]), np::join2(cwd, &spec[2..])],
                None if spec.starts_with('.') => vec![np::resolve(&[&np::dirname(file), spec])],
                None => vec![],
            };
            let hit = bases
                .iter()
                .flat_map(|b| ["", ".css", ".scss", ".ts", ".tsx", ".js", ".jsx"].iter().map(move |x| format!("{b}{x}")))
                .find(|f| std::fs::metadata(f).map(|m| m.is_file()).unwrap_or(false));
            if let Some(h) = hit {
                if reads(&h, depth + 1, cwd, aliases, seen) {
                    return true;
                }
            }
        }
        false
    }
    starts.iter().any(|s| reads(s, 0, cwd, &aliases, &mut seen))
}

/// `coreStylesheetMissing(cwd, at)`.
pub fn core_stylesheet_missing(cwd: &str, at: &At) -> Option<String> {
    let app = at.app.as_deref()?;
    if layout_imports_sheet(cwd, app, &at.dir) {
        return None;
    }
    let layout = ["tsx", "ts", "jsx", "js"].iter().map(|x| np::join2(app, &format!("layout.{x}"))).find(|f| np::exists(f));
    Some(format!(
        "the app does not import Core's stylesheet, so the preview's components render unstyled and some show nothing; add import '@astryxdesign/core/astryx.css'; to {}",
        layout.map(|l| shown(cwd, &l)).unwrap_or_else(|| "the app's root layout".into())
    ))
}


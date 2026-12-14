//! The app's copy of an editor theme (`writeAppCopy`, `writeAppCopyAt`,
//! `appCopyFiles`, `themeLocalModules`, `appCopyBlocker`, `appCopyStale`,
//! `appCopyBehind`, `appCopyBuiltCurrent`, `takeFirstAppCopy` in
//! `_preview.mjs`; the marks in `_marks.mjs`; `APP_COPY_BUILT` and
//! `appCopyNames` in `_settings.mjs`): a standard local theme in
//! src/themes/<theme>/ that `theme add` reads, written again after every
//! build.

use super::super::jsr;
use super::super::names::camel;
use super::super::settings::{folder_is_empty, theme_files};
use crate::json::Value;
use indexmap::IndexMap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The build outputs of a theme, by their ending after `<theme>`.
pub const APP_COPY_BUILT: [&str; 5] = [".css", ".css.d.ts", ".js", ".d.ts", ".variants.d.ts"];

/// `APP_COPY_MARK`: the words on every file of a theme's app copy.
pub const APP_COPY_MARK: &str = "Written by `astryx experimental theme editor";

/// `appCopyMark(slug)`.
pub fn app_copy_mark(slug: &str) -> String {
    format!("Written by `astryx experimental theme editor show {slug}`")
}

/// `appCopyHead(slug, open, close)`: the first line of an app copy file.
pub fn app_copy_head(slug: &str, open: &str, close: &str) -> String {
    format!("{open} {} after every build of themes/{slug}/; do not edit it here. Change the theme with the editor. {close}\n", app_copy_mark(slug))
}

/// `appCopyMarkedNames(exportName, slug)`: the copy's files the editor marks.
pub fn app_copy_marked_names(export_name: &str, slug: &str) -> [String; 3] {
    [format!("{export_name}.doc.mjs"), format!("{export_name}.ts"), format!("{slug}.fonts.css")]
}

/// `carriesAppCopyMark(text)`.
pub fn carries_app_copy_mark(text: &str) -> bool {
    text.contains(APP_COPY_MARK)
}

fn json_str(s: &str) -> String {
    crate::json::stringify(&Value::String(s.to_string()), 0)
}

/// `appCopyDescriptor(slug, words)`: an app copy's descriptor.
pub fn app_copy_descriptor(slug: &str, display_name: Option<&str>, description: Option<&str>) -> String {
    let fallback = format!("The {slug} theme, made with the theme editor (themes/{slug}/).");
    format!(
        "{}\n/** @type {{import('@astryxdesign/cli/authoring').ThemeDoc}} */\nexport default {{\n  type: 'theme',\n  name: {},\n  displayName: {},\n  description: {},\n  maintained: false,\n}};\n",
        app_copy_head(slug, "//", ""),
        json_str(slug),
        json_str(display_name.unwrap_or(slug)),
        json_str(description.unwrap_or(&fallback)),
    )
}

/// `appCopyNames(slug)`: the names of a theme's app copy files.
pub fn app_copy_names(slug: &str) -> Vec<String> {
    let name = format!("{}Theme", camel(slug));
    let mut out = vec![format!("{name}.doc.mjs"), format!("{name}.ts"), format!("{slug}.fonts.css")];
    out.extend(APP_COPY_BUILT.iter().map(|e| format!("{slug}{e}")));
    out
}

fn rel_slash(from: &Path, to: &Path) -> String {
    crate::discovery::nodepath::relative(&from.to_string_lossy(), &to.to_string_lossy()).replace('\\', "/")
}

/// What a module file of the theme folder may end with, as a bundler reads it.
const LOCAL_MODULE_ENDINGS: [&str; 7] = ["", ".ts", ".tsx", ".mts", ".js", ".mjs", ".jsx"];

/// The modules of the theme's own folder its built module imports.
pub struct LocalModules {
    /// (path in the folder, real file), in the order the walk finds them.
    pub files: Vec<(String, PathBuf)>,
    pub problem: Option<String>,
}

/// `themeFileImports(file)`: every module a file imports or re-exports, as
/// written; none for a file that does not parse.
fn file_imports(file: &Path) -> Vec<String> {
    crate::commands::theme::graph::module_specifiers(&file.to_string_lossy()).unwrap_or_default()
}

/// `themeLocalModules(cwd, slug)`.
pub fn theme_local_modules(cwd: &Path, slug: &str) -> LocalModules {
    let f = theme_files(cwd, slug);
    let Ok(root) = std::fs::canonicalize(&f.dir) else {
        return LocalModules { files: vec![], problem: None };
    };
    let own = app_copy_names(slug);
    let mut found: IndexMap<String, PathBuf> = IndexMap::new();
    let resolve_in = |from: &Path, spec: &str| -> Option<PathBuf> {
        let at = PathBuf::from(crate::discovery::nodepath::resolve(&[&from.parent().unwrap().to_string_lossy(), spec]));
        let mut cands: Vec<PathBuf> = LOCAL_MODULE_ENDINGS.iter().map(|e| PathBuf::from(format!("{}{e}", at.to_string_lossy()))).collect();
        cands.extend(LOCAL_MODULE_ENDINGS[1..].iter().map(|e| at.join(format!("index{e}"))));
        cands.into_iter().find(|c| std::fs::metadata(c).map(|m| m.is_file()).unwrap_or(false))
    };
    fn walk(
        from: &Path,
        f_dir: &Path,
        root: &Path,
        slug: &str,
        own: &[String],
        found: &mut IndexMap<String, PathBuf>,
        resolve_in: &dyn Fn(&Path, &str) -> Option<PathBuf>,
    ) -> Option<String> {
        for spec in file_imports(from).into_iter().filter(|s| s.starts_with('.')) {
            let shown_from = format!("themes/{slug}/{}", rel_slash(f_dir, from));
            let Some(file) = resolve_in(from, &spec) else {
                return Some(format!("{shown_from} imports {spec}, which is not there, so the copy cannot carry it"));
            };
            let real = std::fs::canonicalize(&file).unwrap_or(file);
            if real != root && !real.starts_with(root) {
                return Some(format!("{shown_from} imports {spec}, a file outside themes/{slug}/, which the copy cannot carry (a local theme imports only files of its own folder); move it into themes/{slug}/"));
            }
            let rel = rel_slash(root, &real);
            let js = format!("{slug}.js");
            if own.contains(&rel) && rel != js {
                return Some(format!("{shown_from} imports {spec}, a file the editor writes, which the copy cannot carry as a module of its own"));
            }
            if rel == js || found.contains_key(&rel) {
                continue;
            }
            found.insert(rel, real.clone());
            if let Some(deeper) = walk(&real, f_dir, root, slug, own, found, resolve_in) {
                return Some(deeper);
            }
        }
        None
    }
    if !f.js.exists() {
        return LocalModules { files: vec![], problem: None };
    }
    let problem = walk(&f.js, &f.dir, &root, slug, &own, &mut found, &resolve_in);
    LocalModules { files: found.into_iter().collect(), problem }
}

/// `copyWords(doc)`: the display name and description an app copy's
/// descriptor gives now, read without running it.
fn copy_words(doc: &Path) -> (Option<String>, Option<String>) {
    if !doc.exists() {
        return (None, None);
    }
    let label = doc.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    match crate::commands::theme::descriptor::read_static_descriptor_value(&doc.to_string_lossy(), &label, "ThemeDoc", false) {
        Ok(v) => (v.get("displayName").and_then(|x| x.as_str()).map(String::from), v.get("description").and_then(|x| x.as_str()).map(String::from)),
        Err(_) => (None, None),
    }
}

/// `appCopyFiles(cwd, slug, fontsCss)`: the files of a theme's app copy as
/// the editor would write them now, by name; none with no build to copy.
/// Font stylesheets as given, or none for the copy's own.
pub fn app_copy_files(cwd: &Path, slug: &str, fonts_css: Option<&[String]>) -> Option<IndexMap<String, String>> {
    let f = theme_files(cwd, slug);
    let dir = cwd.join("src").join("themes").join(slug);
    let name = format!("{}Theme", camel(slug));
    if !f.js.exists() || !f.css.exists() {
        return None;
    }
    let source = format!("src/themes/{slug}/{name}.ts");
    let kept_fonts = dir.join(format!("{slug}.fonts.css"));
    let fonts: Vec<String> = match fonts_css {
        Some(f) => f.to_vec(),
        None if kept_fonts.exists() => {
            let text = std::fs::read_to_string(&kept_fonts).unwrap_or_default();
            jsr::match_all(r#"@import "([^"]+)";"#, "g", &text).into_iter().filter_map(|g| g[1].clone()).collect()
        }
        None => vec![],
    };
    let as_built = |text: &str| {
        let t = jsr::replace_fn(r"^( \* Source: ).*$", "m", text, |g| format!("{}{source}", g[1].unwrap()));
        jsr::replace_fn(r"^( \* Command: ).*$", "m", &t, |g| format!("{}astryx theme build {source}", g[1].unwrap()))
    };
    let mut built: IndexMap<String, String> = IndexMap::new();
    for ext in APP_COPY_BUILT {
        let from = f.dir.join(format!("{slug}{ext}"));
        if from.exists() {
            built.insert(format!("{slug}{ext}"), as_built(&String::from_utf8_lossy(&std::fs::read(&from).unwrap_or_default())));
        }
    }
    let one_mode = matches!(crate::commands::theme::imports::declared_color_modes(Some(&f.js.to_string_lossy()), None), Some("light" | "dark"));
    let doc = dir.join(format!("{name}.doc.mjs"));
    let (display, description) = copy_words(&doc);
    let head = |open: &str, close: &str| app_copy_head(slug, open, close);
    let mut files: IndexMap<String, String> = IndexMap::new();
    files.insert(format!("{name}.doc.mjs"), app_copy_descriptor(slug, display.as_deref(), description.as_deref()));
    files.insert(format!("{name}.ts"), format!("{}export {{{name}{}}} from './{slug}';\n", head("//", ""), if one_mode { ", colorModes" } else { "" }));
    for (k, v) in built {
        files.insert(k, v);
    }
    for (rel, file) in theme_local_modules(cwd, slug).files {
        let text = String::from_utf8_lossy(&std::fs::read(&file).unwrap_or_default()).to_string();
        files.insert(rel, format!("{}{text}", head("//", "")));
    }
    let fonts_text = if fonts.is_empty() {
        format!("{}/* No font stylesheets: no installed package loads the theme's fonts. A font the system does not have shows only once its package is installed (experimental theme editor show {slug} names it). */\n", head("/*", "*/"))
    } else {
        format!("{}{}\n", head("/*", "*/"), fonts.iter().map(|c| format!("@import {};", json_str(c))).collect::<Vec<_>>().join("\n"))
    };
    files.insert(format!("{slug}.fonts.css"), fonts_text);
    Some(files)
}

fn lf(x: &str) -> String {
    x.replace("\r\n", "\n")
}

/// `appCopyBuiltCurrent(cwd, slug)`: the built files of the copy that hold
/// exactly what the editor writes there from the theme's build now.
pub fn app_copy_built_current(cwd: &Path, slug: &str) -> Vec<String> {
    let Some(files) = app_copy_files(cwd, slug, Some(&[])) else { return vec![] };
    let fonts = format!("{slug}.fonts.css");
    files
        .into_iter()
        .filter(|(name, _)| !name.ends_with(".doc.mjs") && *name != fonts)
        .filter(|(name, want)| std::fs::read_to_string(cwd.join("src").join("themes").join(slug).join(name)).map(|now| lf(&now) == lf(want)).unwrap_or(false))
        .map(|(name, _)| name)
        .collect()
}

/// `appCopyBehind(cwd, slug, fontsCss)`: why a theme's app copy is behind its
/// build, or none when it is current.
pub fn app_copy_behind(cwd: &Path, slug: &str, fonts_css: Option<&[String]>) -> Option<String> {
    if let Some(stale) = app_copy_stale(cwd, slug) {
        return Some(stale);
    }
    let files = app_copy_files(cwd, slug, fonts_css)?;
    let dir = cwd.join("src").join("themes").join(slug);
    if !dir.exists() {
        return Some(format!("the app copy in src/themes/{slug}/ is gone; the editor writes it again"));
    }
    for (n, text) in files {
        let Ok(now) = std::fs::read_to_string(dir.join(&n)) else {
            return Some(format!("src/themes/{slug}/{n} is missing from the app copy"));
        };
        if lf(&now) != lf(&text) {
            return Some(format!("src/themes/{slug}/{n} is not the current build of themes/{slug}/"));
        }
    }
    None
}

/// Why the last write of a copy failed, and the folder that was not
/// writable when that was why (`COPY_FAILED`).
struct CopyFailure {
    why: String,
    folder: Option<PathBuf>,
}

thread_local! {
    static COPY_FAILED: RefCell<HashMap<String, CopyFailure>> = RefCell::new(HashMap::new());
    static FIRST_COPIES: RefCell<HashMap<String, Vec<String>>> = RefCell::new(HashMap::new());
}

fn key_of(cwd: &Path, slug: &str) -> String {
    format!("{}\0{slug}", crate::discovery::nodepath::resolve(&[&cwd.to_string_lossy()]))
}

/// The Node error code of a failed file operation.
fn node_code(e: &std::io::Error) -> &'static str {
    use std::io::ErrorKind as K;
    match e.raw_os_error() {
        Some(libc::EACCES) => "EACCES",
        Some(libc::EPERM) => "EPERM",
        Some(libc::EROFS) => "EROFS",
        Some(libc::ENOSPC) => "ENOSPC",
        Some(libc::ENOENT) => "ENOENT",
        Some(libc::ENOTDIR) => "ENOTDIR",
        Some(libc::EISDIR) => "EISDIR",
        Some(libc::EEXIST) => "EEXIST",
        Some(libc::ENOTEMPTY) => "ENOTEMPTY",
        _ => match e.kind() {
            K::PermissionDenied => "EACCES",
            K::NotFound => "ENOENT",
            _ => "error",
        },
    }
}

/// A write of the copy that failed: its Node code and the path it names.
struct WriteFailure {
    code: String,
    path: Option<PathBuf>,
}

fn io_fail(e: std::io::Error, at: &Path) -> WriteFailure {
    WriteFailure { code: node_code(&e).to_string(), path: Some(at.to_path_buf()) }
}

/// `writeWhole(file, text)` for a file of the copy. A failed write names
/// its temp file beside the file (`e.path`), which is gone after: the
/// folder it is in is the one that failed. A refusal names no path.
fn write_copy_file(file: &Path, text: &str) -> Result<(), WriteFailure> {
    super::super::files::write_whole(file, text).map_err(|e| {
        let code = e.code().filter(|c| !c.is_empty()).unwrap_or("error").to_string();
        let path = (!code.starts_with("ERR_")).then(|| file.parent().unwrap().to_path_buf());
        WriteFailure { code, path }
    })
}

/// `writeAppCopy(ctx, slug, data)`: the copy, with the font stylesheets the
/// theme loads now. The folder, or none when it is not written.
pub fn write_app_copy(ctx: &super::super::context::Ctx, slug: &str, data: &super::super::types::ThemeData) -> super::super::err::R<Option<PathBuf>> {
    let cwd = ctx.project.cwd.clone();
    let fonts = super::fonts::copy_fonts_css(ctx, slug, data)?;
    Ok(write_app_copy_at(&cwd, slug, Some(&fonts)))
}

/// `writeAppCopyAt(cwd, slug, fontsCss)`: the copy with the font stylesheets
/// given, or none to keep the copy's own.
pub fn write_app_copy_at(cwd: &Path, slug: &str, fonts_css: Option<&[String]>) -> Option<PathBuf> {
    let f = theme_files(cwd, slug);
    let dir = cwd.join("src").join("themes").join(slug);
    let name = format!("{}Theme", camel(slug));
    let first = !dir.join(format!("{name}.doc.mjs")).exists();
    if !f.js.exists() || !f.css.exists() {
        return None;
    }
    if app_copy_blocker(cwd, slug).is_some() {
        return None;
    }
    let files = app_copy_files(cwd, slug, fonts_css)?;
    let key = key_of(cwd, slug);
    let written = (|| -> Result<(), WriteFailure> {
        std::fs::create_dir_all(&dir).map_err(|e| io_fail(e, &dir))?;
        for (n, text) in &files {
            let file = dir.join(n);
            if file.exists() && std::fs::read(&file).map(|b| String::from_utf8_lossy(&b) == text.as_str()).unwrap_or(false) {
                continue;
            }
            let parent = file.parent().unwrap().to_path_buf();
            std::fs::create_dir_all(&parent).map_err(|e| io_fail(e, &parent))?;
            write_copy_file(&file, text)?;
        }
        let own = app_copy_names(slug);
        let names: Vec<String> = std::fs::read_dir(&dir).map_err(|e| io_fail(e, &dir))?.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        for n in names {
            if own.contains(&n) && !files.contains_key(&n) {
                let p = dir.join(&n);
                if let Err(e) = std::fs::remove_file(&p) {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        return Err(io_fail(e, &p));
                    }
                }
            }
        }
        Ok(())
    })();
    if let Err(e) = written {
        let failed = e.path.clone().unwrap_or_else(|| dir.clone());
        let at = if failed.exists() { failed.clone() } else { failed.parent().map(Path::to_path_buf).unwrap_or(failed.clone()) };
        let rel = rel_slash(cwd, &at);
        let code = e.code.as_str();
        let unwritable = matches!(code, "EACCES" | "EPERM" | "EROFS");
        let why = if unwritable {
            format!("{rel} is not writable ({code})")
        } else if code == "ENOSPC" {
            format!("the disk is full ({code})")
        } else {
            format!("{rel} could not be written ({code})")
        };
        COPY_FAILED.with(|m| m.borrow_mut().insert(key, CopyFailure { why, folder: unwritable.then_some(at) }));
        return None;
    }
    COPY_FAILED.with(|m| m.borrow_mut().remove(&key));
    if first {
        let mut names: Vec<String> = files.keys().cloned().collect();
        names.sort();
        let list = names.iter().map(|n| rel_slash(cwd, &dir.join(n))).collect();
        FIRST_COPIES.with(|m| m.borrow_mut().insert(key, list));
    }
    Some(dir)
}

/// `appCopyStale(cwd, slug).appCopyStale`: the note for a copy a file of
/// yours (or a failed write) keeps from being written.
pub fn app_copy_stale(cwd: &Path, slug: &str) -> Option<String> {
    let blocker = app_copy_blocker(cwd, slug).or_else(|| copy_failure(cwd, slug))?;
    Some(format!("the app copy in src/themes/{slug}/ was not updated: {blocker}. The app keeps the theme as it was until that is out of the way; then any set or show writes it."))
}

/// `copyFailure(cwd, slug)`: why the last write of the copy failed, while
/// that still holds.
fn copy_failure(cwd: &Path, slug: &str) -> Option<String> {
    let key = key_of(cwd, slug);
    COPY_FAILED.with(|m| {
        let mut m = m.borrow_mut();
        let failed = m.get(&key)?;
        if let Some(folder) = &failed.folder {
            if writable(folder) {
                m.remove(&key);
                return None;
            }
        }
        Some(failed.why.clone())
    })
}

/// `fs.accessSync(folder, W_OK)`.
fn writable(p: &Path) -> bool {
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()) else { return false };
    extern "C" {
        fn access(path: *const std::os::raw::c_char, mode: std::os::raw::c_int) -> std::os::raw::c_int;
    }
    // SAFETY: a valid NUL-terminated path.
    unsafe { access(c.as_ptr(), 2) == 0 }
}

/// `takeFirstAppCopy(cwd, slug)`: the files of the copy when this command
/// wrote it for the first time (then forgotten), else none.
pub fn take_first_app_copy(cwd: &Path, slug: &str) -> Option<Vec<String>> {
    let key = key_of(cwd, slug);
    FIRST_COPIES.with(|m| m.borrow_mut().remove(&key))
}

fn kind_of_link_or_folder(st: &std::fs::Metadata) -> &'static str {
    if st.file_type().is_symlink() {
        "a link"
    } else {
        "a folder"
    }
}

fn read_link(p: &Path) -> String {
    std::fs::read_link(p).map(|t| t.to_string_lossy().to_string()).unwrap_or_default()
}

/// `appCopyBlocker(cwd, slug)`: why the editor will not write a theme's app
/// copy (the file in the way), or none when it will.
pub fn app_copy_blocker(cwd: &Path, slug: &str) -> Option<String> {
    let dir = cwd.join("src").join("themes").join(slug);
    let name = format!("{}Theme", camel(slug));
    let rel = rel_slash(cwd, &dir);
    let locals = theme_local_modules(cwd, slug);
    if let Some(p) = locals.problem {
        return Some(p);
    }
    for (r, _) in &locals.files {
        let at = dir.join(r);
        let Ok(st) = std::fs::symlink_metadata(&at) else { continue };
        if !st.is_file() {
            return Some(format!("{rel}/{r} is {}, at a name the copy carries themes/{slug}/{r} to, and the editor writes nothing there", kind_of_link_or_folder(&st)));
        }
        let text = std::fs::read(&at).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default();
        if !carries_app_copy_mark(&text) {
            return Some(format!("{rel}/{r} is a file the editor did not write, at a name the copy carries themes/{slug}/{r} to; move it, then any set or show writes the copy"));
        }
    }
    for part in ["src".to_string(), "src/themes".to_string(), rel.clone()] {
        let Ok(st) = std::fs::symlink_metadata(cwd.join(&part)) else { break };
        if st.file_type().is_symlink() {
            return Some(format!("{part} is a link (to {}), and the editor writes nothing through a link", read_link(&cwd.join(&part))));
        }
        if !st.is_dir() {
            return Some(if part == rel { format!("{rel} is a file, where the copy's folder goes") } else { format!("{part} is a file, where a folder on the way to the copy goes") });
        }
    }
    if let Ok(st) = std::fs::symlink_metadata(&dir) {
        if !st.is_dir() {
            return Some(format!("{rel} is a file, where the copy's folder goes"));
        }
    }
    if folder_is_empty(&dir) {
        return None;
    }
    let names: Vec<String> = match std::fs::read_dir(&dir) {
        Ok(rd) => rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect(),
        Err(e) => return Some(format!("{rel} cannot be read ({})", node_code(&e))),
    };
    let marked = |n: &str| std::fs::read(dir.join(n)).map(|b| carries_app_copy_mark(&String::from_utf8_lossy(&b))).unwrap_or(false);
    let own = app_copy_names(slug);
    let present: Vec<&String> = names.iter().filter(|n| own.contains(n)).collect();
    for n in &present {
        if let Ok(st) = std::fs::symlink_metadata(dir.join(n)) {
            if st.file_type().is_symlink() {
                return Some(format!("{rel}/{n} is a link (to {}), at a name the copy uses, and the editor writes nothing through a link", read_link(&dir.join(n))));
            }
            if st.is_dir() {
                return Some(format!("{rel}/{n} is a folder, at a name the copy uses for a file"));
            }
        }
    }
    let marked_names = app_copy_marked_names(&name, slug);
    let generated = |n: &str| {
        std::fs::read(dir.join(n))
            .map(|b| {
                let t = String::from_utf8_lossy(&b).to_string();
                jsr::test("@generated by `astryx theme build`", "", &jsr::slice16(&t, 0, 600))
            })
            .unwrap_or(false)
    };
    let ours = marked_names.iter().any(|n| present.iter().any(|p| *p == n) && marked(n)) || (!present.is_empty() && present.iter().all(|n| !marked_names.contains(n) && generated(n)));
    let foreign = if ours { present.iter().find(|n| marked_names.contains(n) && !marked(n)) } else { present.first() };
    foreign.map(|n| format!("{rel}/{n} is yours, at a name the copy uses, and the editor never writes over your files"))
}

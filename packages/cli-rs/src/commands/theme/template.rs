//! `astryx theme template [path]`: write the annotated theme template.
//! Port of api/theme/template/template.mjs and its printer in
//! clients/cli/commands/theme.mjs.

use crate::cli::command::{CmdResult, Invocation, Out, Suggestion};
use crate::cli::format::{code, text};
use crate::commands::template::fsutil;
use crate::commands::template::ApiError;
use crate::json::{Map, Value};
use std::path::Path;

pub const OUTSIDE_PROJECT_WARNING: &str = "Warning: no package.json is in this folder or above it, so the template is written here. Run it inside a project, or run `npm init -y` here first, to write it at a project root.";
const DEFAULT_PATH: &str = "theme.template.ts";
const TEMPLATE_MARKER: &str = "Astryx theme template";
const TEMPLATE_EXTENSIONS: &[&str] = &[".ts", ".tsx", ".mts", ".cts"];

fn fmt_at(cmd: &str, cwd: &str) -> String {
    crate::cli::env::format_cli_command_at(Path::new(cwd), cmd)
}

/// What `themeTemplate` answers.
pub struct TemplateResult {
    pub path: String,
    pub written: bool,
    pub overwritable: Option<bool>,
    pub alternative: Option<String>,
}

pub fn run(inv: &Invocation, out: &mut Out) -> CmdResult {
    let cwd = fsutil::path_str(&inv.cwd);
    let overwrite = inv.flag("overwrite");
    let words = super::words::words_of(inv);
    let res = match theme_template(&inv.cli_root, &cwd, inv.arg(0), overwrite, words.template_editor_files_only) {
        Ok(r) => r,
        Err(mut e) => {
            if e.suggestions.is_empty() {
                e.suggestions = vec![super::words::theme_command(inv, "template", &[], "write the template at the project root")];
            }
            return super::fail(inv, out, e);
        }
    };
    if res.written && crate::discovery::paths::find_package_root(&cwd).is_none() && !inv.json() {
        out.warn(OUTSIDE_PROJECT_WARNING);
    }
    if inv.json() {
        let mut d = Map::new();
        d.insert("path".into(), Value::String(res.path.clone()));
        d.insert("written".into(), Value::Bool(res.written));
        d.insert("reason".into(), if res.written { Value::Null } else { Value::String("exists".into()) });
        if let Some(o) = res.overwritable {
            d.insert("overwritable".into(), Value::Bool(o));
            d.insert("alternative".into(), res.alternative.clone().map_or(Value::Null, Value::String));
        }
        out.json_out("theme.template", None, Value::Object(d), None);
        return Ok(());
    }
    let invocation = crate::cli::env::cli_invocation(&inv.cwd);
    if !res.written {
        let mut blocks = vec![text(&format!("[skip] {} already exists — left as is.", res.path))];
        match (&res.overwritable, &res.alternative) {
            (Some(false), Some(alt)) => {
                blocks.push(text("It is not a theme template that --overwrite may replace. Write the template to a new file:"));
                blocks.push(code(&format!("{invocation} {} template {}", words.group, crate::discovery::package_manager::quote_command_argument(alt))));
            }
            _ => blocks.push(text("Pass --overwrite to replace it with a fresh copy.")),
        }
        out.emit(&blocks);
        return Ok(());
    }
    out.emit(&[
        text(&format!("[ok] Wrote {}", res.path)),
        text("It documents every defineTheme field, the token families, and the component override syntax. Copy what you need into your own theme file, then delete it."),
        code(&super::eject::build_step(&invocation, words, &cwd, &res.path)),
    ]);
    Ok(())
}

/// `themeTemplate({targetPath, overwrite, cwd})`: returns (relative path,
/// written). No path is the project root's `theme.template.ts`.
pub fn write(cli_root: &Path, cwd: &str, target: Option<&str>, overwrite: bool) -> Result<(String, bool), ApiError> {
    theme_template(cli_root, cwd, target, overwrite, false).map(|r| (r.path, r.written))
}

/// `isReplaceableThemeFile(file)`: a theme source by its name, or a file
/// whose head carries the template's marker.
fn is_replaceable(file: &str) -> bool {
    let name = fsutil::basename(file);
    let re = regress::Regex::new(r"(?:\.template|\.theme|Theme)\.(?:ts|tsx|mts|cts)$").unwrap();
    if re.find(&name).is_some() {
        return true;
    }
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(file) else { return false };
    let mut head = vec![0u8; 512];
    let mut n = 0;
    while n < head.len() {
        match f.read(&mut head[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(_) => return false,
        }
    }
    String::from_utf8_lossy(&head[..n]).contains(TEMPLATE_MARKER)
}

/// `freeTemplatePath(file, cwd)`.
fn free_template_path(file: &str, cwd: &str) -> String {
    let dir = fsutil::dirname(file);
    for n in 1..100 {
        let name = if n == 1 { DEFAULT_PATH.to_string() } else { format!("theme.template-{n}.ts") };
        let candidate = fsutil::join(&dir, &name);
        if !Path::new(&candidate).exists() {
            return fsutil::relative(cwd, &candidate);
        }
    }
    DEFAULT_PATH.to_string()
}

/// `path.posix.join` of two parts.
fn posix_join(a: &str, b: &str) -> String {
    crate::discovery::nodepath::join(&[a, b])
}

/// `writeThemeTemplate(options, editorFilesOnly = false)`.
pub fn theme_template(cli_root: &Path, cwd: &str, typed: Option<&str>, overwrite: bool, editor_files_only: bool) -> Result<TemplateResult, ApiError> {
    let target_path = typed.unwrap_or(DEFAULT_PATH).to_string();
    let trimmed = target_path.trim();
    let suggested = {
        let mut t = trimmed.to_string();
        while t.ends_with('/') || t.ends_with('\\') {
            t.pop();
        }
        posix_join(if t.is_empty() { "." } else { &t }, DEFAULT_PATH)
    };
    let at_root = || Suggestion::new(fmt_at("theme template", cwd), "write the template at the project root");
    if trimmed.is_empty() {
        return Err(ApiError::with(
            "The theme template path is blank. Give a file path, or leave it out for theme.template.ts at the project root.",
            vec![at_root()],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    // projectWritePath(cwd, typed, fallback)
    let project_dir = crate::discovery::paths::find_package_root(cwd).unwrap_or_else(|| fsutil::resolve("/", cwd));
    let given = typed.map(|t| t.replace('\\', "/"));
    let absolute = match &given {
        None => fsutil::join(&project_dir, DEFAULT_PATH),
        Some(g) => fsutil::resolve(cwd, g),
    };
    let from_root = match &given {
        Some(g) if g.starts_with('/') => g.clone(),
        _ => {
            let r = fsutil::relative(&project_dir, &absolute);
            if r.is_empty() { ".".into() } else { r }
        }
    };
    let resolved = fsutil::assert_within(&from_root, &project_dir, "theme template path").map_err(|e| {
        let message = e
            .message
            .replacen(&format!("\"{from_root}\""), &format!("\"{target_path}\""), 1)
            .replace("relative to the project root", "relative to the current folder, inside the project");
        ApiError::with(&message, vec![at_root()], "ERR_PATH_TRAVERSAL")
    })?;
    let relative = {
        let r = fsutil::relative(cwd, &resolved);
        if r.is_empty() { target_path.clone() } else { r }
    };
    let names_folder = target_path.ends_with('/') || target_path.ends_with('\\') || Path::new(&resolved).is_dir();
    if names_folder {
        return Err(ApiError::with(
            &format!("{} is a folder. The theme template is one file; give its path.", if relative.is_empty() { "." } else { &relative }),
            vec![Suggestion::new(fmt_at(&format!("theme template {suggested}"), cwd), "write the template into that folder")],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    let ext = fsutil::extname(&resolved).to_lowercase();
    if !TEMPLATE_EXTENSIONS.contains(&ext.as_str()) {
        let dir = crate::discovery::nodepath::dirname(&target_path).replace('\\', "/");
        return Err(ApiError::with(
            &format!("{relative} is not a TypeScript file. The theme template is TypeScript; give a .ts path."),
            vec![Suggestion::new(fmt_at(&format!("theme template {}", posix_join(&dir, DEFAULT_PATH)), cwd), "a .ts path in the same folder")],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    let exists = Path::new(&resolved).exists();
    let real_dir = if exists {
        std::fs::canonicalize(fsutil::dirname(&resolved)).map(|p| fsutil::path_str(&p)).unwrap_or_else(|_| fsutil::dirname(&resolved))
    } else {
        fsutil::dirname(&resolved)
    };
    let record = if exists { editor_theme_record(&real_dir) } else { None };
    // The editor's own files are `<folder>.*` beside its settings; with
    // `editor_files_only` any other file there (an earlier template) is the
    // person's. Names compare in any case, an existing file by what it is
    // on disk.
    let folder = fsutil::basename(&real_dir).to_lowercase();
    let same_file = |other: &str| {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(&resolved), std::fs::metadata(other)) {
            (Ok(a), Ok(b)) => a.ino() == b.ino() && a.dev() == b.dev(),
            _ => false,
        }
    };
    let editor_file = record.is_some()
        && (!editor_files_only
            || fsutil::basename(&resolved).to_lowercase().starts_with(&format!("{folder}."))
            || std::fs::read_dir(&real_dir)
                .map(|rd| {
                    rd.flatten().any(|e| {
                        let name = e.file_name().to_string_lossy().to_lowercase();
                        name.starts_with(&format!("{folder}.")) && same_file(&fsutil::join(&real_dir, &e.file_name().to_string_lossy()))
                    })
                })
                .unwrap_or(false));
    if overwrite && editor_file {
        return Err(ApiError::with(
            &format!(
                "{relative} belongs to a theme the theme editor made ({} is beside it). Replacing it would cut the theme off from its settings, so --overwrite does not replace it.",
                record.as_deref().unwrap_or("")
            ),
            vec![Suggestion::new(fmt_at(&format!("theme template {DEFAULT_PATH}"), cwd), "write the template to a new file")],
            "ERR_FILE_EXISTS",
        ));
    }
    if exists && overwrite && !is_replaceable(&resolved) {
        return Err(ApiError::with(
            &format!("{relative} is not a theme template or theme source, so --overwrite does not replace it."),
            vec![Suggestion::new(fmt_at(&format!("theme template {DEFAULT_PATH}"), cwd), "write the template to a new file")],
            "ERR_FILE_EXISTS",
        ));
    }
    if exists && !overwrite {
        let overwritable = !editor_file && is_replaceable(&resolved);
        return Ok(TemplateResult {
            path: relative,
            written: false,
            overwritable: Some(overwritable),
            alternative: if overwritable { None } else { Some(free_template_path(&resolved, cwd)) },
        });
    }
    let src = cli_root.join("assets").join("theme.template.ts");
    let contents = fsutil::strip_copyright_header(&std::fs::read_to_string(src).unwrap_or_default());
    let failed = |code: &str, message: &str| {
        let m = super::fs_error_message(code, &relative).unwrap_or_else(|| format!("Failed to write the theme template to {relative}: {message}"));
        ApiError::new(&m, "ERR_WRITE_FAILED")
    };
    crate::commands::template::mkdir_p(&fsutil::dirname(&resolved)).map_err(|(c, m)| failed(&c, &m))?;
    if let Err(e) = std::fs::write(&resolved, contents) {
        let m = crate::commands::template::node_err(&e, "open", &resolved);
        let code = m.split(':').next().unwrap_or("").to_string();
        return Err(failed(&code, &m));
    }
    Ok(TemplateResult { path: relative, written: true, overwritable: None, alternative: None })
}

/// `editorThemeRecord(dir)`.
pub fn editor_theme_record(dir: &str) -> Option<String> {
    let record = format!("{}.settings.json", fsutil::basename(&fsutil::resolve("/", dir)));
    Path::new(&fsutil::join(dir, &record)).is_file().then_some(record)
}

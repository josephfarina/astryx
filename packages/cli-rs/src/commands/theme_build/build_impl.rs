//! The compile step of `theme build` (`api/theme/build/build.mjs`
//! `themeBuildInternal`, `themeBuildForReport`, the trailers) and the CLI
//! action's report loop (`clients/cli/commands/theme.mjs`).
//!
//! The theme file and the installed Core run in the in-process JS engine, as
//! the JS CLI runs them: the theme's `defineTheme` is Core's own, and the CSS
//! comes from Core's `generateThemeRulesSplit`, `generateAdaptationCSS` and
//! `generateOnMediaCSS`. Everything around those calls is ported here.

use super::nodepath;
use crate::cli::command::{CmdResult, ErrorOpts, Invocation, Out};
use crate::cli::format::text;
use crate::js::live::{with_live, LiveSession};
use crate::json::{self, Map, Value};
use boa_engine::{JsObject, JsValue};
use std::path::Path;

pub struct ApiError {
    pub message: String,
    pub code: &'static str,
    pub suggestions: Vec<crate::cli::command::Suggestion>,
    /// The refusal of a theme that sets a private var (`isPrivateVarRefusal`),
    /// which doctor reports in its own check.
    pub private_var: bool,
    /// Two themes of one batch build the same files (`outputCollision`):
    /// nothing is written.
    pub output_collision: bool,
}

impl ApiError {
    /// The error with these suggestions (`new AstryxError(message, suggestions, code)`).
    pub fn with(mut self, suggestions: Vec<crate::cli::command::Suggestion>) -> ApiError {
        self.suggestions = suggestions;
        self
    }
}

pub fn err(message: impl Into<String>, code: &'static str) -> ApiError {
    ApiError { message: message.into(), code, suggestions: Vec::new(), private_var: false, output_collision: false }
}

/// The shared `logger`: silent in JSON mode.
pub struct Logger<'a> {
    pub out: &'a mut Out,
    pub silent: bool,
}

impl Logger<'_> {
    pub fn log(&mut self, s: &str) {
        if self.silent {
            return;
        }
        if DEFERRED_LINES.with(|d| d.borrow_mut().as_mut().map(|v| v.push((false, s.to_string())))).is_some() {
            return;
        }
        if HELD_LOGS.with(|d| d.borrow_mut().as_mut().map(|v| v.push(s.to_string()))).is_some() {
            return;
        }
        self.out.log(s)
    }
    pub fn warn(&mut self, s: &str) {
        if self.silent {
            return;
        }
        match DEFERRED_LINES.with(|d| d.borrow_mut().as_mut().map(|v| v.push((true, s.to_string())))) {
            Some(()) => {}
            None => self.out.warn(s),
        }
    }
}

thread_local! {
    /// A batch build's lines for the theme being built, held until its
    /// outputs are written (`lines` in the batch loop).
    static DEFERRED_LINES: std::cell::RefCell<Option<Vec<(bool, String)>>> = const { std::cell::RefCell::new(None) };
    /// A check's log lines (not its warnings), held until the group that
    /// may still fail it has looked (`held` in the build loop).
    static HELD_LOGS: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// Hold what the logger logs (its warnings go on) until `take_held_logs`.
fn hold_logs() {
    HELD_LOGS.with(|d| *d.borrow_mut() = Some(Vec::new()));
}

/// The held log lines; logging goes direct again.
fn take_held_logs() -> Vec<String> {
    HELD_LOGS.with(|d| d.borrow_mut().take()).unwrap_or_default()
}

/// Hold what the logger prints until `take_deferred_lines`.
pub fn defer_lines() {
    DEFERRED_LINES.with(|d| *d.borrow_mut() = Some(Vec::new()));
}

/// The held lines, (warn, text) in order; printing goes direct again.
pub fn take_deferred_lines() -> Vec<(bool, String)> {
    DEFERRED_LINES.with(|d| d.borrow_mut().take()).unwrap_or_default()
}

/// What a batch build shares between its themes: the outputs earlier themes
/// build (output key, source as shown), and with `deferred`, each theme's
/// writes, published after all of them are built.
#[derive(Default)]
pub struct Batch {
    pub claimed: std::cell::RefCell<Vec<(String, String)>>,
    pub deferred: Option<std::cell::RefCell<Vec<Vec<(String, String)>>>>,
}

#[derive(Clone, Default)]
pub struct BuildOptions {
    pub out: Option<String>,
    pub check: bool,
    pub icons_specifier: Option<String>,
    pub batch: Option<std::rc::Rc<Batch>>,
    /// The words of the group that runs the build, for the lines it prints
    /// (`commandWords`); none outside a CLI command.
    pub command_words: Option<&'static crate::commands::theme::words::ThemeWords>,
    /// The one color mode a calling command knows the theme has (the theme
    /// editor, from its settings), written into the built module
    /// (`colorModes`).
    pub color_modes: Option<String>,
    /// The caller made the output folder and owns every file there named
    /// like an output (the theme editor's theme folder): a damaged or
    /// half-written output is replaced, never refused (`ownsOutputs`).
    pub owns_outputs: bool,
    /// Takes each warning message of the build, in check mode too, where
    /// the receipt carries none (`warnings`).
    pub warnings: Option<std::rc::Rc<std::cell::RefCell<Vec<String>>>>,
}

/// `rebuildLine(command, words)`: a printed rebuild command in the words of
/// the group that runs the build.
pub fn rebuild_line(command: &str, words: Option<&crate::commands::theme::words::ThemeWords>) -> String {
    match words {
        Some(w) if w.group != "theme" => {
            let re = regress::Regex::new(r"\btheme build\b").expect("regex");
            match re.find(command) {
                Some(m) => format!("{}{} {}{}", &command[..m.start()], w.group, w.build, &command[m.end()..]),
                None => command.to_string(),
            }
        }
        _ => command.to_string(),
    }
}

#[derive(Clone, Debug)]
/// A family member's build plan (`__prepareFamily`).
pub struct Prepared {
    pub file_path: String,
    pub source_relative: String,
    pub theme: Value,
    pub source_theme: JsValue,
    pub source_parent: JsValue,
    pub icon_info: Option<(String, String)>,
    pub indicator_info: Option<(String, String)>,
    pub component_icon_info: Option<(String, String)>,
    pub variant_decl: Option<String>,
    pub css: super::family::CssPlan,
    pub cli_version: String,
    pub core_version: String,
    pub token_count: usize,
    pub component_count: usize,
    pub warnings: Vec<String>,
    pub setting_issues: Vec<Value>,
    /// The notes that stand in for a generated file's setting issues:
    /// (file as the reader sees it, text).
    pub setting_notices: Vec<(String, String)>,
    pub unloaded_fonts: Vec<String>,
}

/// The shared loader state of one family build: the wrapped Core module and
/// the `[input, result]` log of every `defineTheme` call.
pub struct FamilyLoad {
    pub virtual_id: u64,
    pub log: JsObject,
    pub prepared: Option<Prepared>,
}

impl FamilyLoad {
    /// `(observed, parentOf(theme), Object.hasOwn(theme, 'extends'))`.
    pub fn observe(&self, s: &mut LiveSession, theme: &JsValue) -> (bool, JsValue, bool) {
        let mut input: Option<JsValue> = None;
        let len = {
            let l = s.get(&self.log, "length");
            s.string(&l).parse::<usize>().unwrap_or(0)
        };
        for i in 0..len {
            let pair = s.get(&self.log, &i.to_string());
            let Some(p) = pair.as_object() else { continue };
            let result = s.get(&p, "1");
            if result.strict_equals(theme) {
                input = Some(s.get(&p, "0"));
            }
        }
        let theme_obj = theme.as_object();
        if input.is_none() {
            if let Some(o) = &theme_obj {
                let pair = s.get_symbol_for(o, "astryx.theme.lineage");
                if let Some(p) = pair.as_object() {
                    input = Some(s.get(&p, "0"));
                }
            }
        }
        let own_extends = theme_obj.as_ref().map(|o| s.has_own(o, "extends")).unwrap_or(false);
        let parent = match input.as_ref().and_then(|i| i.as_object()) {
            Some(io) if io.has_property(boa_engine::js_string!("extends"), s.ctx()).unwrap_or(false) => s.get(&io, "extends"),
            _ => match &theme_obj {
                Some(o) => s.get(o, "extends"),
                None => JsValue::undefined(),
            },
        };
        (input.is_some(), parent, own_extends)
    }
}

pub struct Trailer {
    pub theme_name: String,
    pub export_name: String,
    pub js_import: String,
    pub css_import: String,
    pub unloaded_fonts: Vec<String>,
    pub font_notices: Vec<String>,
    /// The recipe that loads the unloaded fonts, in place of the generic one:
    /// the next/font fix when the app's root layout imports next/font.
    pub font_recipe: Option<String>,
    /// Whether the app's root layout imports next/font.
    pub next_font: bool,
}

// ---------------------------------------------------------------------------
// Small JS-semantics helpers over converted values (markers for undefined
// and functions, see crate::js).

pub fn is_undef(v: Option<&Value>) -> bool {
    match v {
        None => true,
        Some(Value::Object(m)) => m.get("__js").and_then(|k| k.as_str()) == Some("undefined"),
        _ => false,
    }
}

pub fn is_fn(v: &Value) -> bool {
    matches!(v, Value::Object(m) if m.get("__js").and_then(|k| k.as_str()) == Some("function"))
}

/// A plain (non-marker) object.
pub fn as_obj(v: Option<&Value>) -> Option<&Map<String, Value>> {
    match v {
        Some(Value::Object(m)) if !m.contains_key("__js") => Some(m),
        _ => None,
    }
}

/// `value ?? {}` keys count.
fn key_count(v: Option<&Value>) -> usize {
    as_obj(v).map(|m| m.len()).unwrap_or(0)
}

/// JS truthiness of a converted value.
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(false),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Object(m)) => match m.get("__js").and_then(|k| k.as_str()) {
            Some("undefined") => false,
            Some("number") => m.get("value").and_then(|v| v.as_str()) != Some("NaN"),
            _ => true,
        },
        Some(Value::Array(_)) => true,
    }
}

/// `JSON.stringify(v, null, 2)` of a converted value.
pub fn stringify2(v: &Value) -> String {
    match crate::js::to_json_data(v) {
        Some(d) => json::stringify(&d, 2),
        None => "undefined".into(),
    }
}

fn indent_after_first(s: &str) -> String {
    s.split('\n').enumerate().map(|(i, l)| if i == 0 { l.to_string() } else { format!("  {l}") }).collect::<Vec<_>>().join("\n")
}

// ---------------------------------------------------------------------------
// Names.

/// `toIdentifier`.
pub fn to_identifier(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '-' || chars[i] == '.' {
            let mut j = i;
            while j < chars.len() && (chars[j] == '-' || chars[j] == '.') {
                j += 1;
            }
            if j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                out.extend(chars[j].to_uppercase());
                i = j + 1;
            } else {
                i = j;
            }
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{out}")
    } else if out.is_empty() {
        "_".into()
    } else {
        out
    }
}

/// `importSpecifier(relDir, base)`.
pub fn import_specifier(rel_dir: &str, base: &str) -> String {
    let normalized = if rel_dir == "." { ".".to_string() } else { rel_dir.replace('\\', "/") };
    // `path.posix.relative('src', dir)`: both read from one folder.
    let root = "/";
    let from_src = nodepath::relative(root, &nodepath::resolve(root, &["src"]), &nodepath::resolve(root, &[normalized.trim_end_matches('/')]));
    if from_src.is_empty() {
        return format!("./{base}");
    }
    if from_src == ".." || from_src.starts_with("../") {
        format!("{from_src}/{base}")
    } else {
        format!("./{from_src}/{base}")
    }
}

/// `sanitizeName(name, {label: 'theme name'})`.
fn sanitize_name(name: &str) -> Result<(), String> {
    let label = "theme name";
    if name.is_empty() {
        return Err(format!("Invalid {label}: must be a non-empty string"));
    }
    if name.contains('\0') {
        return Err(format!("Invalid {label}: contains a NUL byte"));
    }
    if name.contains('/') || name.contains('\\') {
        return Err(format!("Invalid {label} \"{name}\": must not contain path separators ('/' or '\\\\')."));
    }
    if name.starts_with('.') {
        return Err(format!("Invalid {label} \"{name}\": must not start with '.'."));
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return Err(format!("Invalid {label} \"{name}\": only letters, digits, '.', '_', and '-' are allowed."));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Core.

fn read_pkg_version(dir: Option<&str>) -> String {
    let Some(dir) = dir else { return "unknown".into() };
    std::fs::read_to_string(Path::new(dir).join("package.json"))
        .ok()
        .and_then(|t| crate::commands::theme_build::jsonparse::parse(&t).ok())
        .and_then(|v| v.get("version").and_then(|x| x.as_str()).map(String::from))
        .unwrap_or_else(|| "unknown".into())
}

/// `importTarget(dir, subpath)`: the file an import of `subpath` reaches
/// through the package's `exports` map.
fn import_target(dir: &str, subpath: &str) -> Option<String> {
    let text = std::fs::read_to_string(Path::new(dir).join("package.json")).ok()?;
    let pkg = crate::commands::theme_build::jsonparse::parse(&text).ok()?;
    let map = pkg.get("exports")?;
    let by_subpath = matches!(map, Value::Object(m) if m.keys().any(|k| k.starts_with('.')));
    let entry = if by_subpath { map.get(subpath) } else if subpath == "." { Some(map) } else { None };
    fn pick(v: &Value) -> Option<String> {
        match v {
            Value::String(s) => Some(s.clone()),
            Value::Object(m) => {
                for (cond, target) in m {
                    if cond != "node" && cond != "import" && cond != "default" {
                        continue;
                    }
                    if let Some(p) = pick(target) {
                        return Some(p);
                    }
                }
                None
            }
            _ => None,
        }
    }
    let target = pick(entry?)?;
    Some(nodepath::resolve(dir, &[&target]))
}

fn in_astryx_repository(cwd: &str) -> bool {
    let mut dir = cwd.to_string();
    for _ in 0..6 {
        if let Ok(t) = std::fs::read_to_string(Path::new(&dir).join("packages/core/package.json")) {
            if let Ok(v) = crate::commands::theme_build::jsonparse::parse(&t) {
                if v.get("name").and_then(|x| x.as_str()) == Some("@astryxdesign/core") {
                    return true;
                }
            }
        }
        let parent = nodepath::dirname(&dir);
        if parent == dir {
            break;
        }
        dir = parent;
    }
    false
}

fn format_cli_command(cwd: &str, cmd: &str) -> String {
    crate::cli::env::format_cli_command_at(Path::new(cwd), cmd)
}

/// `coreUnavailableMessage(cwd, importError)`.
pub fn core_unavailable_message(cwd: &str, import_error: Option<&str>) -> String {
    let why = format!(
        "`{}` generates CSS with @astryxdesign/core, the same code the runtime <Theme> uses",
        format_cli_command(cwd, "theme build")
    );
    let detail = import_error.map(|m| format!("\n  Import error: {m}")).unwrap_or_default();
    if in_astryx_repository(cwd) {
        return format!("Could not load @astryxdesign/core/theme: {why}. Build @astryxdesign/core first (e.g. `pnpm -F @astryxdesign/core build`).{detail}");
    }
    if let Some(installed) = crate::discovery::paths::find_installed_package(cwd, "@astryxdesign/core", crate::discovery::paths::INSTALLED_REACH) {
        let rel = nodepath::relative(cwd, cwd, &installed);
        return format!(
            "Could not load the @astryxdesign/core installed at {}: {why}. Reinstall it.{detail}",
            if rel.is_empty() { "." } else { &rel }
        );
    }
    format!("This project does not have @astryxdesign/core installed: {why}. Install it: `npm install @astryxdesign/core` (or yarn/pnpm/bun).{detail}")
}

/// The Core this build generates with: its theme namespace and directory.
pub struct Core {
    pub ns: JsObject,
    pub dir: Option<String>,
    /// The file Core's theme entry resolves to (`_coreThemeFile`).
    pub theme_file: Option<String>,
}

/// `selectCore` + the import: the project's installed Core, else the Core the
/// CLI carries.
fn select_core(s: &mut LiveSession, cwd: &str, cli_root: &str) -> Result<Core, ApiError> {
    let installed = crate::discovery::paths::find_installed_package(cwd, "@astryxdesign/core", crate::discovery::paths::INSTALLED_REACH);
    let carried = if installed.is_none() { crate::discovery::paths::find_carried_core_dir(cwd, false) } else { None };
    let dir = installed.clone().or(carried.clone());
    let theme_file = dir.as_deref().and_then(|d| import_target(d, "./theme"));
    if let (Some(dir), Some(file)) = (dir.clone(), theme_file.clone()) {
        let ns = s.import(Path::new(&file), &crate::js::ImportOptions::default()).map_err(|e| {
            let message = if installed.is_none() {
                format!("Could not load the @astryxdesign/core this CLI release carries, at {dir}.\n  Import error: {}", e.message)
            } else {
                core_unavailable_message(cwd, Some(&e.message))
            };
            err(message, "ERR_CORE_NOT_FOUND")
        })?;
        let missing: Vec<&str> = ["defineTheme", "generateThemeRulesSplit"]
            .into_iter()
            .filter(|n| !s.get(&ns, n).as_object().map(|o| o.is_callable()).unwrap_or(false))
            .collect();
        if !missing.is_empty() {
            let rel = nodepath::relative(cwd, cwd, &dir);
            return Err(err(
                format!(
                    "The @astryxdesign/core at {} does not export {} from its `./theme` entry, which `{}` calls. Update it.",
                    if rel.is_empty() { "." } else { &rel },
                    missing.join(" or "),
                    format_cli_command(cwd, "theme build")
                ),
                "ERR_CORE_INCOMPATIBLE",
            ));
        }
        return Ok(Core { ns, dir: Some(dir), theme_file });
    }
    // The CLI's own Core: the one its own package resolves.
    let own = crate::discovery::paths::find_installed_package(cli_root, "@astryxdesign/core", usize::MAX);
    let own_file = own.as_deref().and_then(|d| import_target(d, "./theme"));
    match own_file {
        Some(file) => {
            let ns = s
                .import(Path::new(&file), &crate::js::ImportOptions::default())
                .map_err(|e| err(core_unavailable_message(cwd, Some(&e.message)), "ERR_CORE_NOT_FOUND"))?;
            Ok(Core { ns, dir: own, theme_file: Some(file) })
        }
        None => {
            let from = nodepath::join(&[cli_root, "api/theme/build/build.mjs"]);
            let msg = format!("Cannot find package '@astryxdesign/core' imported from {from}");
            Err(err(core_unavailable_message(cwd, Some(&msg)), "ERR_CORE_NOT_FOUND"))
        }
    }
}

// ---------------------------------------------------------------------------
// Loading the theme module.

struct Loaded {
    theme: JsObject,
    export_name: String,
    /// The one color mode the module exports beside the theme.
    color_modes: Option<String>,
    /// The module's other theme exports, which this build leaves out.
    others: Vec<String>,
    /// The keys of a default export that holds themes, not a theme.
    default_holds: Vec<String>,
    /// The stylesheets the load met (`unbuiltStylesheets`, `importedStylesheets`).
    stylesheets: crate::js::bundler_files::BundlerFiles,
}

/// Why a theme module gave no theme (`ThemeShapeError`, `ThemeNameError`,
/// `ThemeDocError`, or the module's own failure).
pub enum LoadFailure {
    Shape(String),
    Name(String),
    Doc { message: String, source: Option<String> },
    Thrown(crate::js::JsError),
}

/// A theme load that failed, as the build refuses it: the file named from the
/// working folder (a link with the file it points to), with the command that
/// moves it forward (`themeLoadSuggestions`).
fn theme_load_error(file_path: &str, cwd: &str, message: String, doc_source: Option<String>, missing: Option<String>, mode: &super::source::BuildMode) -> ApiError {
    use crate::cli::command::Suggestion;
    let rel = nodepath::relative(cwd, cwd, file_path);
    let shown = if rel.is_empty() { file_path.to_string() } else { rel };
    let link = std::fs::symlink_metadata(file_path).map(|m| m.file_type().is_symlink()).unwrap_or(false)
        && regress::Regex::new(r"Cannot find (?:module|package) '\.\.?\/").expect("regex").find(&message).is_some();
    let link = if link { std::fs::canonicalize(file_path).ok().map(|p| p.to_string_lossy().into_owned()) } else { None };
    let stack = regress::Regex::new(r"\n+Require stack:(?:\n- [^\n]*)*").expect("regex");
    let stripped = match stack.find(&message) {
        Some(m) => format!("{}{}", &message[..m.start()], &message[m.end()..]),
        None => message.clone(),
    };
    let text = stripped.split(file_path).collect::<Vec<_>>().join(&shown);
    if let Some(link) = link {
        let lrel = nodepath::relative(cwd, cwd, &link);
        let lshown = if lrel.is_empty() { link.clone() } else { lrel.clone() };
        let outside = lrel.starts_with("..") || lrel.starts_with('/');
        let out = mode.out.clone().or_else(|| {
            outside.then(|| {
                let base = nodepath::basename(file_path);
                let stem = match base.rfind('.') {
                    Some(d) => &base[..d],
                    None => base.as_str(),
                };
                nodepath::relative(cwd, cwd, &nodepath::join(&[&nodepath::dirname(file_path), &format!("{stem}.css")]))
            })
        });
        let m2 = super::source::BuildMode { out, ..mode.clone() };
        return err(
            format!("{shown} is a link to {lshown}, and it could not be loaded (a relative import may be read from the link's folder or from the file's own, depending on the loader); build the file itself: {text}"),
            "ERR_THEME_LOAD",
        )
        .with(vec![Suggestion::new(super::source::build_one(&lshown, &m2, cwd), "build the file itself")]);
    }
    let suggestions = if let Some(src) = doc_source {
        let r = nodepath::relative(cwd, cwd, &src);
        vec![Suggestion::new(super::source::build_one(if r.is_empty() { &src } else { &r }, mode, cwd), "build the theme source the doc describes")]
    } else if let Some((cmd, package)) = missing.as_ref().and_then(|package| {
        let root = crate::discovery::paths::find_package_root(cwd).unwrap_or_else(|| cwd.to_string());
        let planned = crate::discovery::install_step::install_command_for(std::slice::from_ref(package), &root, &root);
        planned.guidance.or(planned.command).map(|cmd| (cmd, package.clone()))
    }) {
        vec![Suggestion::new(cmd, format!("install {package}, which the theme imports"))]
    } else if message.contains("changed while it was loading") {
        vec![Suggestion::new(super::source::build_one(&shown, mode, cwd), "build again once the file is saved")]
    } else {
        vec![Suggestion::new(
            crate::discovery::package_manager::format_cli_command("theme template theme.template.ts", Some(cwd)),
            "an annotated theme source that loads, to compare with",
        )]
    };
    err(text, "ERR_THEME_LOAD").with(suggestions)
}

/// `THEME_EXPORT_FIX`.
const THEME_EXPORT_FIX: &str = "Export the theme object: `export default defineTheme({name: 'my-theme', tokens: {...}})`, or a plain `export default {name: 'my-theme', tokens: {...}}`.";

fn doc_file_stem(file: &str) -> Option<String> {
    let base = nodepath::basename(file);
    let re = regress::Regex::new(r"\.doc\.[cm]?[jt]sx?$").expect("regex");
    let m = re.find(&base.to_lowercase())?;
    Some(base[..m.start()].to_string())
}

/// `themeDocError(filePath, by)`.
fn theme_doc_error(file: &str, by_name: bool) -> LoadFailure {
    let source = doc_file_stem(file).and_then(|stem| {
        super::source::THEME_SOURCE_EXTENSIONS.iter().find_map(|ext| {
            let f = nodepath::join(&[&nodepath::dirname(file), &format!("{stem}{ext}")]);
            std::fs::metadata(&f).map(|m| m.is_file()).unwrap_or(false).then_some(f)
        })
    });
    let what = if by_name {
        format!("{} is a doc module (a *.doc.* file describes a theme, a component or a command for the docs)", nodepath::basename(file))
    } else {
        "its default export is a doc (it has a type field, which no theme has, and no tokens)".to_string()
    };
    let named = source.as_ref().map(|s| format!(", {}", nodepath::basename(s))).unwrap_or_default();
    LoadFailure::Doc { message: format!("{what}, not a theme, so nothing is built from it. Build the theme source itself{named}."), source }
}

/// `packageNameOf(specifier)`.
pub fn package_name_of(specifier: &str) -> Option<String> {
    let re = regress::Regex::new(r"^((?:@[a-z0-9][a-z0-9._~-]*\/)?[a-z0-9][a-z0-9._~-]*)(?:\/|$)").expect("regex");
    let lower = specifier.to_ascii_lowercase();
    let m = re.find(&lower)?;
    m.group(1).map(|g| specifier[g].to_string())
}

fn cannot_find_specifier(message: &str) -> Option<String> {
    let re = regress::Regex::new(r"Cannot find (?:module|package) '([^']+)'").expect("regex");
    let m = re.find(message)?;
    m.group(1).map(|g| message[g].to_string())
}

/// `importerOf(message)`.
fn importer_of(message: &str) -> Option<String> {
    let a = regress::Regex::new(r"imported from (\S+)").expect("regex");
    let b = regress::Regex::new(r"Require stack:\s*\n- (.+)").expect("regex");
    let from = a
        .find(message)
        .and_then(|m| m.group(1).map(|g| message[g].to_string()))
        .or_else(|| b.find(message).and_then(|m| m.group(1).map(|g| message[g].to_string())))?;
    Some(match from.strip_prefix("file://") {
        Some(p) => p.to_string(),
        None => from.trim().to_string(),
    })
}

/// `projectMapsImport(specifier, from)`: the project's tsconfig maps the name.
fn project_maps_import(specifier: &str, from: Option<&str>) -> bool {
    let Some(from) = from else { return false };
    match crate::commands::experimental::render::ts_paths::read_paths_in(&nodepath::dirname(from)) {
        Some(patterns) => crate::commands::experimental::render::ts_paths::names_alias(&patterns, specifier),
        None => false,
    }
}

/// `missingThemePackage(error)`.
pub fn missing_theme_package(message: &str) -> Option<String> {
    let specifier = cannot_find_specifier(message)?;
    if project_maps_import(&specifier, importer_of(message).as_deref()) {
        return None;
    }
    package_name_of(&specifier)
}

/// `unresolvedAlias(error)`.
fn unresolved_alias(message: &str) -> Option<String> {
    let specifier = cannot_find_specifier(message)?;
    let relative = specifier.starts_with('/') || specifier.starts_with("./") || specifier.starts_with("../");
    (!relative && (package_name_of(&specifier).is_none() || project_maps_import(&specifier, importer_of(message).as_deref()))).then_some(specifier)
}

/// `themeLoadReason(error)`: why a theme module did not load, with the step
/// that fixes it.
fn theme_load_reason(f: &LoadFailure) -> String {
    match f {
        LoadFailure::Shape(m) => format!("{m}\n{THEME_EXPORT_FIX}"),
        LoadFailure::Name(m) => m.clone(),
        LoadFailure::Doc { message, .. } => message.clone(),
        LoadFailure::Thrown(e) => {
            // A module may throw anything: what it threw is told as it is.
            if e.name.is_empty() {
                return format!("it threw {}", crate::json::stringify(&Value::String(e.message.clone()), 0));
            }
            let message = &e.message;
            if let Some(missing) = missing_theme_package(message) {
                return format!("Cannot find module '{missing}'.\nThe theme imports {missing}, which is not installed. Install it, then build again.");
            }
            if let Some(alias) = unresolved_alias(message) {
                return format!("Cannot find module '{alias}'.\nThe theme imports {alias}, which names no package: a path alias (tsconfig paths, a bundler alias) or a # subpath import with no \"imports\" entry, which the theme loader does not map. Import it by a path relative to the theme file (such as '../lib/c'), then build again.");
            }
            let code = e.code.as_deref().unwrap_or("");
            let unresolved = code == "ERR_MODULE_NOT_FOUND"
                || code == "MODULE_NOT_FOUND"
                || regress::Regex::new(r"Cannot (?:find|resolve) (?:module|package)").expect("regex").find(message).is_some();
            if unresolved {
                format!("{message}\nMake sure all imports in the theme file are resolvable.")
            } else {
                message.clone()
            }
        }
    }
}

fn is_theme_object(s: &mut LiveSession, v: &JsValue) -> bool {
    is_theme_object_seen(s, v, &mut Vec::new())
}

/// `isThemeObject(value, seen)`: a named object with tokens of its own, or
/// over a base it extends.
fn is_theme_object_seen(s: &mut LiveSession, v: &JsValue, seen: &mut Vec<JsObject>) -> bool {
    let Some(o) = v.as_object().filter(|o| !o.is_callable()).map(|o| o.clone()) else { return false };
    if seen.iter().any(|x| JsObject::equals(x, &o)) {
        return false;
    }
    seen.push(o.clone());
    let name = s.get(&o, "name");
    if !name.is_string() {
        return false;
    }
    let tokens = s.get(&o, "tokens");
    if tokens.as_object().is_some() {
        return true;
    }
    let ext = s.get(&o, "extends");
    is_theme_object_seen(s, &ext, seen)
}

fn is_plain_object(s: &mut LiveSession, v: &JsValue) -> bool {
    let Some(o) = v.as_object().filter(|o| !o.is_callable()) else { return false };
    if o.is_array() {
        return false;
    }
    !is_module_namespace(s, &o)
}

fn is_module_namespace(s: &mut LiveSession, o: &JsObject) -> bool {
    let tag = o.get(boa_engine::JsSymbol::to_string_tag(), s.ctx()).unwrap_or_default();
    tag.as_string().map(|t| t.to_std_string_lossy() == "Module").unwrap_or(false)
}

fn own_keys(s: &mut LiveSession, o: &JsObject) -> Vec<String> {
    let object = s.global("Object");
    let keys_fn = object.as_object().map(|ob| s.get(&ob, "keys")).unwrap_or_default();
    match s.call(&keys_fn, &[o.clone().into()]) {
        Ok(v) => s.string_items(&v),
        Err(_) => vec![],
    }
}

/// `importThemeModule` + `extractThemeDefinition`: load the module and pick
/// its theme export. `raw_default`: the family loader's jiti
/// `interopDefault: false`.
fn load_theme(s: &mut LiveSession, file: &str, aliases: Vec<(String, std::path::PathBuf)>, virtual_id: Option<u64>, raw_default: bool) -> Result<Loaded, LoadFailure> {
    let virtuals = virtual_id.map(|id| vec![("@astryxdesign/core/theme".to_string(), id)]).unwrap_or_default();
    load_theme_picked(s, file, aliases, virtuals, virtual_id.is_none(), None, raw_default)
}

/// `importThemeModule(filePath, interception, loader, pick)`: the module
/// loaded with these synthetic modules, and the export `pick` names read
/// first when it is a theme.
fn load_theme_picked(
    s: &mut LiveSession,
    file: &str,
    aliases: Vec<(String, std::path::PathBuf)>,
    virtuals: Vec<(String, u64)>,
    fresh: bool,
    pick: Option<&str>,
    raw_default: bool,
) -> Result<Loaded, LoadFailure> {
    if doc_file_stem(file).is_some() {
        return Err(theme_doc_error(file, true));
    }
    let jiti = crate::js::JitiOptions {
        force: true,
        aliases,
        virtual_modules: virtuals,
        extensions: Some(THEME_MODULE_EXTENSIONS.iter().map(|e| e.to_string()).collect()),
        raw_default,
        ..Default::default()
    };
    let (ns, stylesheets) = crate::js::bundler_files::with_empty_stylesheets(true, || {
        s.import_jiti(Path::new(file), &crate::js::ImportOptions { jsx: true, fresh, ..Default::default() }, &jiti)
    });
    let ns = ns.map_err(LoadFailure::Thrown)?;
    let keys = own_keys(s, &ns);
    let color_modes = if s.has_own(&ns, "colorModes") {
        let v = s.get(&ns, "colorModes");
        match s.to_value(&v) {
            Ok(Value::Array(a)) if a.len() == 1 && (a[0] == "light" || a[0] == "dark") => a[0].as_str().map(String::from),
            _ => None,
        }
    } else {
        None
    };
    let has_default = s.has_own(&ns, "default");
    let default_export = if has_default { s.get(&ns, "default") } else { JsValue::undefined() };
    let found = |theme: JsValue, name: &str, cm: &Option<String>| Loaded {
        theme: theme.as_object().unwrap().clone(),
        export_name: name.to_string(),
        color_modes: cm.clone(),
        others: vec![],
        default_holds: vec![],
        stylesheets: stylesheets.clone(),
    };
    if let Some(pick) = pick.filter(|p| s.has_own(&ns, p)) {
        let v = s.get(&ns, pick);
        if is_theme_object(s, &v) {
            return Ok(found(v, pick, &color_modes));
        }
    }
    if is_theme_object(s, &default_export) {
        return Ok(found(default_export, "default", &color_modes));
    }
    // A default export that holds themes is no theme.
    let mut held: Vec<String> = Vec::new();
    if let Some(d) = default_export.as_object().map(|o| o.clone()) {
        if !s.get(&d, "name").is_string() {
            for k in own_keys(s, &d) {
                let v = s.get(&d, &k);
                if is_theme_object(s, &v) {
                    held.push(k);
                }
            }
        }
    }
    let mut themes: Vec<(String, JsValue)> = Vec::new();
    for k in &keys {
        if k == "default" || k == "module.exports" {
            continue;
        }
        let v = s.get(&ns, k);
        if is_theme_object(s, &v) {
            themes.push((k.clone(), v));
        }
    }
    if let Some((name, theme)) = themes.first().cloned() {
        let others = themes[1..].iter().filter(|(_, v)| !v.strict_equals(&theme)).map(|(n, _)| n.clone()).collect();
        let mut l = found(theme, &name, &color_modes);
        l.others = others;
        l.default_holds = held;
        return Ok(l);
    }
    if !held.is_empty() {
        return Err(LoadFailure::Shape(format!(
            "The default export is an object holding themes ({}), not a theme: export default the theme to build, or give each theme its own file.",
            held.join(", ")
        )));
    }
    if has_default && (default_export.is_null() || !default_export.is_object()) {
        let what = if default_export.is_null() { "null".to_string() } else { format!("a {}", default_export.type_of()) };
        return Err(LoadFailure::Shape(format!("The default export is {what}, not a theme object.")));
    }
    if let Some(d) = default_export.as_object().map(|o| o.clone()) {
        if s.get(&d, "then").as_object().map(|t| t.is_callable()).unwrap_or(false) {
            return Err(LoadFailure::Shape("The default export is a Promise, not a theme object: the build reads the export as it is and does not await it. Export the theme itself, such as export default await …, or the defineTheme() result.".into()));
        }
    }
    if is_plain_object(s, &default_export) {
        let d = default_export.as_object().unwrap().clone();
        if s.get(&d, "type").is_string() && s.get(&d, "tokens").is_undefined() {
            return Err(theme_doc_error(file, false));
        }
        return Ok(found(default_export, "default", &color_modes));
    }
    // A theme object whose name is missing or no text.
    let mut candidates: Vec<(String, JsValue)> = Vec::new();
    if has_default {
        candidates.push(("default".into(), default_export.clone()));
    }
    for k in &keys {
        if k != "default" && k != "module.exports" {
            candidates.push((k.clone(), s.get(&ns, k)));
        }
    }
    for (export_name, v) in candidates {
        let Some(o) = v.as_object().map(|o| o.clone()) else { continue };
        let tokens = s.get(&o, "tokens");
        let name = s.get(&o, "name");
        if tokens.as_object().is_some() && !name.is_string() {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            let line = super::keypath::key_path_line(&text, &["name".to_string()], file)
                .or_else(|| regress::Regex::new(r"\bdefineTheme\s*\(").expect("regex").find(&text).map(|m| text[..m.start()].split('\n').count()));
            let stem = regress::Regex::new(r"(?:\.theme)?\.[cm]?[jt]sx?$").expect("regex");
            let base = nodepath::basename(file);
            let stem = match stem.find(&base) {
                Some(m) => base[..m.start()].to_string(),
                None => base.clone(),
            };
            let which = if export_name == "default" { "The default export".to_string() } else { format!("The export {export_name}") };
            let why = if name.is_undefined() {
                String::new()
            } else if name.is_null() {
                " (its name is null, not text)".to_string()
            } else {
                format!(" (its name is a {}, not text)", name.type_of())
            };
            let at = line.map(|l| format!(" (line {l})")).unwrap_or_default();
            return Err(LoadFailure::Name(format!(
                "{which} is a theme with no name{why}{at}, and the build names the theme's files after it. Give defineTheme a name, such as name: '{stem}'."
            )));
        }
    }
    Err(LoadFailure::Shape(format!("Could not find a defineTheme() result in {file}.")))
}

// ---------------------------------------------------------------------------

const THEME_MODULE_EXTENSIONS: [&str; 10] = [".ts", ".tsx", ".mts", ".cts", ".mtsx", ".ctsx", ".mjs", ".cjs", ".js", ".json"];

/// `moduleAnswers(dir, specifier)`: whether a relative import resolves from
/// a module in `dir`, as jiti reads it with the build's module extensions.
fn module_answers(dir: &str, specifier: &str) -> bool {
    let profile = crate::js::resolve::Profile {
        extensions: Some([".ts", ".tsx", ".mts", ".cts", ".mtsx", ".ctsx", ".mjs", ".cjs", ".js", ".jsx", ".json"].iter().map(|e| e.to_string()).collect()),
        ..Default::default()
    };
    match crate::js::resolve::resolve_with(specifier, &Path::new(dir).join("index.js"), crate::js::resolve::Mode::Jiti, &profile) {
        Ok(crate::js::resolve::Resolved::File(p)) => p.is_file(),
        _ => false,
    }
}

/// `rebasedImport(specifier, fromDir, toDir)`: a relative import moved from
/// a module in `fromDir` to one in `toDir`.
fn rebased_import(specifier: &str, from_dir: &str, to_dir: &str, cwd: &str) -> String {
    if !specifier.starts_with("./") && !specifier.starts_with("../") {
        return specifier.to_string();
    }
    if nodepath::resolve(cwd, &[from_dir]) == nodepath::resolve(cwd, &[to_dir]) {
        return specifier.to_string();
    }
    let moved = nodepath::relative(cwd, to_dir, &nodepath::resolve(cwd, &[from_dir, specifier]));
    if moved.starts_with("./") || moved.starts_with("../") {
        moved
    } else {
        format!("./{moved}")
    }
}

/// `isDefinedTheme(theme)`: a theme object defineTheme() made carries the
/// surface data it adds (the `__onDark` key) or a built module's mark, with
/// its tokens. Any other object is raw input.
fn is_defined_theme(s: &mut LiveSession, theme: &JsObject) -> bool {
    if s.get(theme, "tokens").is_undefined() {
        return false;
    }
    if s.has_own(theme, "__onDark") {
        return true;
    }
    let built = s.get(theme, "__built");
    built.as_boolean() == Some(true)
}

/// `defineThemeInput(theme, seen)`: a plain-object theme as defineTheme()
/// input. A field given as undefined is a field not given, and a plain base
/// it extends is made with defineTheme() first, its own base before it.
fn define_theme_input(s: &mut LiveSession, theme: &JsObject, define: &JsValue, seen: &mut Vec<JsObject>) -> Result<JsValue, ApiError> {
    let input = boa_engine::object::ObjectInitializer::new(s.ctx()).build();
    for key in own_keys(s, theme) {
        let value = s.get(theme, &key);
        if value.is_undefined() {
            continue;
        }
        let _ = input.set(boa_engine::JsString::from(key.as_str()), value, true, s.ctx());
    }
    let base = s.get(&input, "extends");
    if let Some(base_obj) = base.as_object().map(|o| o.clone()) {
        if !is_defined_theme(s, &base_obj) {
            if seen.iter().any(|t| JsObject::equals(t, &base_obj)) {
                let mut chain = seen.clone();
                chain.push(base_obj.clone());
                let names: Vec<String> = chain
                    .iter()
                    .map(|t| {
                        let n = s.get(t, "name");
                        if n.is_string() { format!("\"{}\"", s.string(&n)) } else { "a theme with no name".to_string() }
                    })
                    .collect();
                return Err(err(
                    format!(
                        "The themes extend each other in a cycle ({}), so none has a base to build from. Give the cycle a theme that extends nothing.",
                        names.join(" extends ")
                    ),
                    "ERR_THEME_INVALID",
                ));
            }
            seen.push(base_obj.clone());
            let base_input = define_theme_input(s, &base_obj, define, seen)?;
            let made = s
                .call(define, &[base_input])
                .map_err(|e| err(s.error_message(&e).unwrap_or_else(|| "Theme normalization failed.".into()), "ERR_THEME_INVALID"))?;
            let _ = input.set(boa_engine::JsString::from("extends"), made, true, s.ctx());
        }
    }
    Ok(input.into())
}

const INPUT_ONLY_FIELDS: [&str; 9] = ["extends", "typography", "motion", "radius", "color", "syntax", "onDark", "onLight", "adaptations"];

pub fn generated_header_pub(source: &str, lang: &str, command: &str, cli: &str, core: &str) -> String {
    generated_header(source, lang, command, cli, core)
}

pub fn normalize_for_compare_pub(content: &str) -> String {
    normalize_for_compare(content)
}

pub fn confine_output_pub(dest: &str, root: &str, remedy: &str, shown: &str) -> Result<(), ApiError> {
    confine_output(dest, root, remedy, shown)
}

pub fn with_live_logger<R>(f: impl FnOnce(&mut LiveSession) -> R) -> R {
    with_live(f)
}

/// Select Core and set up the family loader: Core's theme namespace with
/// `defineTheme` wrapped in a recorder, as a virtual module.
pub fn family_load(cwd: &str, cli_root: &str) -> Result<FamilyLoad, ApiError> {
    with_live(|s| {
        let core = select_core(s, cwd, cli_root)?;
        let log: JsObject = match s.new_array().as_object() {
            Some(o) => o.clone(),
            None => return Err(err("Could not set up the family loader.", "ERR_THEME_INVALID")),
        };
        let real = s.get(&core.ns, "defineTheme").as_object().map(|o| o.clone());
        let Some(real) = real else { return Err(err("Could not set up the family loader.", "ERR_THEME_INVALID")) };
        let recorder = s.recorder(real, log.clone());
        let wrapper = s.spread_with(&core.ns, "defineTheme", recorder.into());
        let id = s.register_virtual(wrapper).map_err(|m| err(m, "ERR_THEME_INVALID"))?;
        Ok(FamilyLoad { virtual_id: id, log, prepared: None })
    })
}

fn generated_header(source: &str, lang: &str, command: &str, cli: &str, core: &str) -> String {
    let body = [
        "@generated by `astryx theme build` \u{2014} do not edit manually.".to_string(),
        format!("Source: {source}"),
        format!("Command: {command}"),
        format!("CLI: @astryxdesign/cli@{cli}"),
        format!("Core: @astryxdesign/core@{core}"),
    ];
    if lang == "css" {
        format!("/*\n * {}\n */\n\n", body.join("\n * "))
    } else {
        format!("/**\n * {}\n */\n\n", body.join("\n * "))
    }
}

fn normalize_for_compare(content: &str) -> String {
    content
        .split('\n')
        .filter(|line| {
            let t = line.trim_start_matches([' ', '\t']);
            let t = t.strip_prefix('*').unwrap_or(t);
            let t = t.strip_prefix(' ').unwrap_or(t);
            !t.starts_with("Command:")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

struct Write {
    dest: String,
    content: String,
    allow_missing_in_check: bool,
}

const OUT_REMEDY: &str = "Pass an --out path inside it.";
const SOURCE_REMEDY: &str = "Without --out the outputs go beside the theme file, so run the build from a directory that contains the theme file, or pass an --out path inside the working directory.";

fn real_or_self(p: &str) -> String {
    std::fs::canonicalize(p).map(|x| x.to_string_lossy().into_owned()).unwrap_or_else(|_| p.to_string())
}

pub fn real_location_pub(target: &str) -> String {
    real_location(target)
}

fn real_location(target: &str) -> String {
    let mut missing: Vec<String> = Vec::new();
    let mut existing = target.to_string();
    while !Path::new(&existing).exists() {
        let parent = nodepath::dirname(&existing);
        if parent == existing {
            break;
        }
        missing.insert(0, nodepath::basename(&existing));
        existing = parent;
    }
    let mut parts = vec![real_or_self(&existing)];
    parts.extend(missing);
    let refs: Vec<&str> = parts.iter().map(|s| s.as_str()).collect();
    nodepath::join(&refs)
}

fn confine_output(dest: &str, root: &str, remedy: &str, shown: &str) -> Result<(), ApiError> {
    let r = real_or_self(&nodepath::resolve(root, &[root]));
    match nodepath::assert_within(&real_location(dest), &r, "output path", true) {
        Ok(_) => Ok(()),
        Err(e) => Err(err(
            if e.code == "ERR_PATH_TRAVERSAL" {
                format!("Output path \"{shown}\" is outside the working directory ({root}). {remedy}")
            } else {
                e.message
            },
            "ERR_PATH_TRAVERSAL",
        )),
    }
}

/// `refusedOutput(dest, root)`: whether a build may not write `dest`.
pub fn refused_output(dest: &str, root: &str) -> bool {
    confine_output(dest, root, "", dest).is_err()
}

fn common_directory(dirs: &[String]) -> Option<String> {
    let mut common = dirs.first()?.clone();
    for dir in &dirs[1..] {
        loop {
            let rel = nodepath::relative("/", &common, dir);
            if !(rel.starts_with("..") || rel.starts_with('/')) {
                break;
            }
            let parent = nodepath::dirname(&common);
            if parent == common {
                return None;
            }
            common = parent;
        }
    }
    Some(common)
}

fn shell_word(v: &str) -> String {
    if !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || "@%+=:,./_-".contains(c)) {
        return v.to_string();
    }
    format!("'{}'", v.replace('\'', "'\\''"))
}

/// `outsideCheckRemedy`: `paths` are absolute files the args name (made
/// relative to the directory to run from); `extra` follows them verbatim.
pub fn outside_check_remedy(dests: &[String], sources: &[String], root: &str, paths: &[String], extra: &[String]) -> Option<Vec<String>> {
    if !dests.iter().any(|d| refused_output(d, root)) {
        return None;
    }
    let real = |f: &str| real_location(&nodepath::resolve(root, &[f]));
    let mut dirs: Vec<String> = sources.iter().map(|f| nodepath::dirname(&real(f))).collect();
    dirs.extend(dests.iter().map(|d| nodepath::dirname(&real(d))));
    let Some(dir) = common_directory(&dirs) else {
        return Some(vec!["These outputs are outside the working directory, so a build here refuses them. Build and check them from one directory that contains the theme files and the outputs.".into()]);
    };
    let command = |more: &[&str]| {
        let mut words: Vec<String> = vec!["theme".into(), "build".into()];
        for p in paths {
            if p.starts_with('/') {
                words.push(nodepath::relative(&dir, &dir, &real(p)));
            } else {
                words.push(p.clone());
            }
        }
        words.extend(extra.iter().cloned());
        words.extend(more.iter().map(|m| m.to_string()));
        let cmd = words.iter().map(|w| shell_word(w)).collect::<Vec<_>>().join(" ");
        format_cli_command(&dir, &cmd)
    };
    Some(vec![
        "These outputs are outside the working directory, so a build here refuses them, and each output records the directory it was built from. Build and check them from a directory that contains them:".into(),
        format!("  cd {}", shell_word(&dir)),
        format!("  {}", command(&[])),
        format!("  {}", command(&["--check"])),
    ])
}

fn write_outputs(writes: &[Write]) -> Result<(), ApiError> {
    for w in writes {
        if let Some(parent) = Path::new(&w.dest).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&w.dest, &w.content).map_err(|e| {
            err(
                format!("Failed to write theme outputs: {}", crate::commands::theme_build::palette::generate::node_error_message(&e, "open", &w.dest)),
                "ERR_WRITE_FAILED",
            )
        })?;
    }
    Ok(())
}

/// One theme, built (or checked). `Ok(None)`: the theme produced no CSS.
#[allow(clippy::too_many_arguments)]
pub fn theme_build_internal(
    file: &str,
    opts: &BuildOptions,
    cwd: &str,
    cli_root: &str,
    log: &mut Logger,
    compact: bool,
    trailers: Option<&mut Vec<Trailer>>,
    private_var_error: &mut bool,
    mut family: Option<&mut FamilyLoad>,
) -> Result<Option<Value>, ApiError> {
    if let Some(o) = &opts.out {
        if o.trim().is_empty() {
            let without = super::source::BuildMode { check: opts.check, out: None, icons_specifier: opts.icons_specifier.clone() };
            return Err(err(
                format!("--out is {}; name a file or folder, or leave out --out to write beside the source. Nothing was written.", if o.is_empty() { "empty" } else { "blank" }),
                "ERR_INVALID_ARGUMENT",
            )
            .with(vec![crate::cli::command::Suggestion::new(super::source::build_one(file, &without, cwd), "do this instead")]));
        }
    }
    let opts_owned;
    let opts = if opts.out.as_deref().is_some_and(|o| o.contains('\\')) {
        opts_owned = BuildOptions { out: opts.out.as_ref().map(|o| o.replace('\\', "/")), ..opts.clone() };
        &opts_owned
    } else {
        opts
    };
    let mode = super::source::BuildMode { check: opts.check, out: opts.out.clone(), icons_specifier: opts.icons_specifier.clone() };
    if let Some(problem) = super::source::build_input_problem(file, &mode, cwd) {
        return Err(problem);
    }
    let file_path = nodepath::resolve(cwd, &[file]);
    super::source::assert_theme_source_file(&file_path, cwd, &mode)?;
    let rel_source = nodepath::relative(cwd, cwd, &file_path);
    if !compact {
        log.log(&format!("\nBuilding theme from {rel_source}..."));
    }
    // A compact report has no per-theme heading, and a family's warnings are
    // read together, so each warning names its file.
    let source = if compact || family.is_some() { format!("{rel_source}: ") } else { String::new() };

    let mut color_modes: Option<String> = None;
    let mut left_out: (Vec<String>, Vec<String>) = (vec![], vec![]);
    let mut loaded_stylesheets = crate::js::bundler_files::BundlerFiles::default();
    // A load that fails is refused once the engine is free again: the
    // refusal's install step may itself import integration manifests.
    enum Refusal {
        Api(ApiError),
        Load { message: String, doc_source: Option<String>, missing: Option<String> },
    }
    impl From<ApiError> for Refusal {
        fn from(e: ApiError) -> Refusal {
            Refusal::Api(e)
        }
    }
    let loaded_theme = with_live(|s| -> Result<(Core, JsValue, Value, String, String, bool, Option<FamilyLoad>), Refusal> {
        let core = select_core(s, cwd, cli_root)?;

        // Load the theme.
        let before = match std::fs::read(&file_path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                let message = if Path::new(&file_path).is_dir() {
                    "EISDIR: illegal operation on a directory, read".to_string()
                } else {
                    crate::commands::theme_build::palette::generate::node_error_message(&e, "open", &file_path)
                };
                return Err(err(message, "ERR_THEME_LOAD").into());
            }
        };
        // A theme whose own folder cannot resolve Core is handed the Core this
    // build selected (jiti virtualModules in the JS CLI).
    let resolves_core = crate::discovery::paths::find_installed_package(&nodepath::dirname(&file_path), "@astryxdesign/core", usize::MAX).is_some();
    let mut aliases = Vec::new();
    if !resolves_core {
        if let Some(dir) = core.dir.as_deref() {
            if let Some(f) = import_target(dir, "./theme") {
                aliases.push(("@astryxdesign/core/theme".to_string(), std::path::PathBuf::from(f)));
            }
            if let Some(f) = import_target(dir, ".") {
                aliases.push(("@astryxdesign/core".to_string(), std::path::PathBuf::from(f)));
            }
        }
    }
    let has_adapt = s.get(&core.ns, "generateAdaptationCSS").as_object().map(|o| o.is_callable()).unwrap_or(false);
    // An old Core erases adaptations while resolving, and a theme folder that
    // cannot resolve Core is handed the selected one: both load through a
    // recorded `defineTheme`.
    let mut local: Option<FamilyLoad> = None;
    if family.is_none() && (!has_adapt || !resolves_core) {
        let log_arr = s.new_array();
        if let (Some(log_obj), Some(real)) = (log_arr.as_object().map(|o| o.clone()), s.get(&core.ns, "defineTheme").as_object().map(|o| o.clone())) {
            let recorder = s.recorder(real, log_obj.clone());
            let wrapper = s.spread_with(&core.ns, "defineTheme", recorder.into());
            if let Ok(id) = s.register_virtual(wrapper) {
                aliases.retain(|(k, _)| k != "@astryxdesign/core/theme");
                local = Some(FamilyLoad { virtual_id: id, log: log_obj, prepared: None });
            }
        }
    }
    let virtual_id = family.as_ref().map(|f| f.virtual_id).or(local.as_ref().map(|l| l.virtual_id));
    let failed = |message: String, doc_source: Option<String>, missing: Option<String>| Refusal::Load { message, doc_source, missing };
    let loaded = match load_theme(s, &file_path, aliases, virtual_id, family.is_some()) {
        Ok(l) => l,
        Err(f) => {
            let doc_source = match &f {
                LoadFailure::Doc { source, .. } => source.clone(),
                _ => None,
            };
            let missing = match &f {
                LoadFailure::Thrown(e) if !e.name.is_empty() => missing_theme_package(&e.message),
                _ => None,
            };
            return Err(failed(format!("Failed to load theme from {file_path}: {}", theme_load_reason(&f)), doc_source, missing));
        }
    };
        let after = std::fs::read_to_string(&file_path).unwrap_or_default();
        if before != after || before.is_empty() {
            return Err(failed(format!("{file_path} changed while it was loading. Build again once it is saved."), None, None));
        }
        color_modes = opts.color_modes.clone().or_else(|| loaded.color_modes.clone());
        left_out = (loaded.others.clone(), loaded.default_holds.clone());
        loaded_stylesheets = loaded.stylesheets.clone();
        let theme_js: JsValue = loaded.theme.clone().into();
        let theme = s.to_value(&theme_js).map_err(|m| err(m, "ERR_THEME_LOAD"))?;
        Ok((core, theme_js, theme, loaded.export_name, before, has_adapt, local))
    });
    let (core, theme_js, theme, export_name, before, has_adapt, local) = match loaded_theme {
        Ok(loaded) => loaded,
        Err(Refusal::Api(e)) => return Err(e),
        Err(Refusal::Load { message, doc_source, missing }) => return Err(theme_load_error(&file_path, cwd, message, doc_source, missing, &mode)),
    };
    let mut source_parent: Option<JsValue> = None;
    if let Some(f) = family.as_deref_mut() {
        let (observed, parent, own_extends) = with_live(|s| f.observe(s, &theme_js));
        if !observed && !own_extends {
            let shown = match theme.get("name") {
                Some(v) if !is_undef(Some(v)) && !v.is_null() => crate::cli::format::js_string(v),
                _ => nodepath::basename(&file_path),
            };
            let rel = nodepath::relative(cwd, cwd, &file_path);
            return Err(err(
                format!("Theme \"{shown}\" in {rel} is a plain object, so a family build cannot see which theme it extends. A family member is made with defineTheme(...) from @astryxdesign/core/theme; build a plain-object theme on its own."),
                "ERR_THEME_INVALID",
            )
            .with(vec![crate::cli::command::Suggestion::new(super::source::build_one(&rel, &mode, cwd), "build this theme on its own")]));
        }
        source_parent = Some(parent);
    }
    use super::interception as ic;
    let rec: Option<&FamilyLoad> = family.as_deref().or(local.as_ref());
    // `interception.inputOf(themeDef)`, `isDefinedTheme(themeDef)` and
    // whether the theme has a base (`themeDef.extends ?? parentOf`).
    let (rec_input_radius, rec_input_typography, theme_is_defined, has_parent, loaded_input) = with_live(|s| {
        let obj = theme_js.as_object().map(|o| o.clone());
        let defined = obj.as_ref().map(|o| is_defined_theme(s, o)).unwrap_or(false);
        let input = match (rec, &obj) {
            (Some(r), Some(o)) => super::interception::input_of_theme(s, r, o),
            _ => None,
        };
        let radius = input.as_ref().map(|i| s.get(i, "radius")).filter(|v| !v.is_undefined() && !v.is_null()).and_then(|v| s.to_value(&v).ok());
        let typography = input.as_ref().map(|i| s.get(i, "typography")).filter(|v| !v.is_undefined() && !v.is_null()).and_then(|v| s.to_value(&v).ok());
        let own_extends = obj.as_ref().map(|o| !s.get(o, "extends").is_undefined()).unwrap_or(false);
        let input_extends = input.as_ref().map(|i| s.has_own(i, "extends") && !s.get(i, "extends").is_undefined()).unwrap_or(false);
        let loaded_input = match &input {
            Some(i) => s.to_value(&i.clone().into()).ok(),
            None if !defined => Some(theme.clone()),
            None => None,
        };
        (radius, typography, defined, own_extends || input_extends, loaded_input)
    });
    let degradation = ic::Degradation {
        top_level_await: rec.is_some() && ic::has_top_level_await(&file_path),
        common_js: rec.is_some() && !ic::common_js_covered(&file_path),
    };
    let (lineage_values, unobserved_names, captured_axes) = match rec {
        Some(r) => with_live(|s| {
            let lineage = ic::lineage_of(s, r, &theme_js);
            let values: Vec<Value> = lineage.iter().map(|o| s.to_value(&o.clone().into()).unwrap_or(Value::Null)).collect();
            let unobserved: Vec<Option<String>> = if degradation.top_level_await || degradation.common_js {
                ic::unobserved_in(s, r, &theme_js)
                    .iter()
                    .map(|o| {
                        let n = s.get(o, "name");
                        n.is_string().then(|| s.string(&n))
                    })
                    .collect()
            } else {
                vec![]
            };
            let axes = ic::captured_axes_of(s, r, &theme_js);
            (values, unobserved, axes)
        }),
        None => (vec![], vec![], None),
    };
    let core_version_cap = read_pkg_version(crate::discovery::paths::find_core_dir(cwd).as_deref());
    let assert_cap = |t: &Value| -> Result<(), ApiError> {
        if has_adapt {
            return Ok(());
        }
        let candidates: Vec<Value> = if lineage_values.is_empty() { vec![t.clone()] } else { lineage_values.clone() };
        ic::assert_capability(&core_version_cap, &candidates, &unobserved_names, &degradation)
    };
    let name_v = theme.get("name");
    if !truthy(name_v) {
        return Err(err("Theme must have a name property.", "ERR_THEME_INVALID"));
    }
    let name = match name_v {
        Some(Value::String(n)) => n.clone(),
        Some(v) => crate::cli::format::js_string(v),
        None => String::new(),
    };
    sanitize_name(&name).map_err(|m| err(m, "ERR_PATH_TRAVERSAL"))?;

    use super::module::{has_function_entries, icon_entries, slot_values};
    let id = to_identifier(&name);
    let function_entries = has_function_entries(icon_entries(Some(&theme))) || has_function_entries(icon_entries(theme.get("extends")));
    let reserved = |nodes: bool| {
        let mut v = vec![format!("{id}Theme")];
        if nodes {
            v.push(format!("{id}ThemeIconNodes"));
            v.push(format!("{id}ThemeIconEntries"));
        }
        v
    };
    let component_icon_names = vec![format!("{id}ThemeComponentIconValues"), format!("{id}ThemeComponentIconView"), format!("{id}ThemeMergeComponentIcons")];
    let has_icons = key_count(theme.get("icons")) > 0 || key_count(theme.get("extends").and_then(|e| e.get("icons"))) > 0;
    let raw_input = theme.as_object().map(|m| m.contains_key("extends")).unwrap_or(false);
    let icon_opts = |has: bool, fe: bool, field: &'static str, merge: String, reserved_names: Vec<String>| super::icon_imports::Options {
        has_icons: has,
        function_entries: fe,
        field,
        merge_name: merge,
        reserved: reserved_names,
        raw_input,
        entry_source: before.clone(),
    };
    let mut icon_info = if family.is_none() {
        super::icon_imports::resolve_icon_imports(
            &file_path,
            Some(&export_name),
            &icon_opts(has_icons, function_entries, "icons", "mergeComponentIcons".into(), [reserved(function_entries), component_icon_names.clone()].concat()),
        )?
    } else {
        None
    };
    let mut warnings: Vec<String> = Vec::new();
    // The style keys that build a selector nothing matches: no setting of
    // theirs takes part in which shows.
    let mut dead_keys = std::collections::HashSet::new();
    for w in super::validate::component_override_warnings_with(&theme, cli_root, &mut dead_keys) {
        log.warn(&format!("  [warn] {source}{w}"));
        warnings.push(w);
    }
    let mut more: Vec<String> = Vec::new();
    if family.is_none() {
        if let Some(v) = opts.icons_specifier.as_deref().filter(|v| v.trim().is_empty()) {
            more.push(format!(
                "--icons-specifier is {}, so the built module imports its icon registry from {}, which nothing loads: name the registry module, or leave out --icons-specifier to keep the theme source's own import",
                if v.is_empty() { "empty" } else { "blank" },
                json::stringify(&Value::String(v.to_string()), 0)
            ));
        }
    }
    let (others, holds) = &left_out;
    if !others.is_empty() || !holds.is_empty() {
        let lead = if !holds.is_empty() {
            format!(
                "has a default export that holds themes ({}), not a theme, and exports {} {} by name",
                holds.join(", "),
                others.len() + 1,
                if others.is_empty() { "theme" } else { "themes" }
            )
        } else {
            format!("exports {} themes and no default", others.len() + 1)
        };
        let all: Vec<String> = std::iter::once(export_name.clone()).chain(others.iter().cloned()).collect();
        more.push(format!(
            "{lead} ({}), and this build builds {export_name} only: export default the theme to build, or give each theme its own file",
            all.join(", ")
        ));
    }
    // A value Core writes as it is but no browser reads (an object, a pair
    // with a missing half, a token that reads itself or a var() no token
    // sets): warned at its line, the output the same. A var() target is
    // judged only against the Core that names its tokens.
    {
        let bases = super::placement::extended_theme_sources(&file_path, &before);
        let family_member = family.is_some();
        let parent_live = source_parent.clone();
        let placed_values: Vec<(super::placement::Placed, bool)> = with_live(|s| {
            let parent = match &parent_live {
                Some(p) if !p.is_null_or_undefined() => p.clone(),
                _ => theme_js.as_object().map(|o| s.get(&o, "extends")).unwrap_or_default(),
            };
            let token_defaults = s.get(&core.ns, "tokenDefaults");
            let mut set_names: Vec<String> = Vec::new();
            let define = s.get(&core.ns, "defineTheme");
            let bare = {
                let mut arg = crate::json::Map::new();
                arg.insert("name".into(), Value::String("astryx-defaults".into()));
                let _ = arg;
                let obj = boa_engine::object::ObjectInitializer::new(s.ctx())
                    .property(boa_engine::js_string!("name"), boa_engine::js_string!("astryx-defaults"), boa_engine::property::Attribute::all())
                    .build();
                s.call(&define, &[obj.into()]).unwrap_or_default()
            };
            let surface_tokens = |s: &mut LiveSession, side: &str| {
                let surface = bare.as_object().map(|o| s.get(&o, side)).unwrap_or_default();
                surface.as_object().map(|o| s.get(&o, "tokens")).unwrap_or_default()
            };
            let on_dark_defaults = surface_tokens(s, "__onDark");
            let on_light_defaults = surface_tokens(s, "__onLight");
            let keys_of = |s: &mut LiveSession, v: &JsValue| v.as_object().filter(|o| !o.is_array()).map(|o| own_keys(s, &o)).unwrap_or_default();
            if token_defaults.is_object() {
                set_names.extend(keys_of(s, &token_defaults));
                let themed = theme_js.clone();
                let or = |a: JsValue, b: JsValue| if a.is_null_or_undefined() { b } else { a };
                let dark = or(themed.as_object().map(|o| s.get(&o, "onDark")).unwrap_or_default(), themed.as_object().map(|o| s.get(&o, "__onDark")).unwrap_or_default());
                let light = or(themed.as_object().map(|o| s.get(&o, "onLight")).unwrap_or_default(), themed.as_object().map(|o| s.get(&o, "__onLight")).unwrap_or_default());
                for surface in [themed, dark, light] {
                    for map in ["tokens", "localTokens"] {
                        let v = surface.as_object().map(|o| s.get(&o, map)).unwrap_or_default();
                        set_names.extend(keys_of(s, &v));
                    }
                }
            }
            let reads = |name: &str| set_names.iter().any(|n| n == name);
            let options = super::written_values::Options {
                reads: if token_defaults.is_object() { Some(&reads) } else { None },
                root_tokens: token_defaults.clone(),
                on_dark_defaults,
                on_light_defaults,
            };
            let problems = super::written_values::written_value_problems(&theme_js, &options, s.ctx());
            let mut out = Vec::new();
            for p in problems {
                // From the theme it extends only when that theme holds this
                // very value.
                let value_at = |s: &mut LiveSession, root: &JsValue| {
                    let mut v = root.clone();
                    for k in &p.path {
                        v = match v.as_object() {
                            Some(o) => s.get(&o, k),
                            None => JsValue::undefined(),
                        };
                    }
                    v
                };
                let theirs = value_at(s, &parent);
                let ours = value_at(s, &theme_js);
                let same = !parent.is_null_or_undefined() && !theirs.is_undefined() && JsValue::same_value(&theirs, &ours);
                if let Some(placed) = super::placement::place(p.path, p.why, &before, &file_path, &bases, cwd, same, family_member) {
                    out.push((placed, p.unbuildable));
                }
            }
            out
        });
        let cannot: Vec<&super::placement::Placed> = placed_values.iter().filter(|(_, u)| *u).map(|(p, _)| p).collect();
        if !cannot.is_empty() {
            let shown = {
                let r = nodepath::relative(cwd, cwd, &file_path);
                if r.is_empty() { file_path.clone() } else { r }
            };
            let first = cannot.iter().find(|p| p.line.is_some());
            return Err(err(
                format!(
                    "{shown} gives a value the build cannot write: {}. Nothing was written.",
                    cannot.iter().map(|p| super::placement::null_line(p, has_parent)).collect::<Vec<_>>().join("; ")
                ),
                "ERR_THEME_INVALID",
            )
            .with(match first {
                Some(f) => vec![crate::cli::command::Suggestion::new(
                    format!("sed -n {}p {}", f.line.unwrap(), crate::discovery::package_manager::quote_command_argument(&shown)),
                    "see the line that gives it",
                )],
                None => vec![],
            }));
        }
        for (p, _) in &placed_values {
            more.push(super::placement::null_line(p, has_parent));
        }
    }
    // A typography value Core builds into something no browser uses, or of a
    // type the field does not take, each at the line that writes it. A build
    // that loads the project's own Core captures no input: the values the
    // source writes are read from it, and the typography the theme resolved
    // to is judged too.
    let levels = core.theme_file.as_deref().and_then(super::input_fields::core_input_fields).map(|f| f.levels).unwrap_or_default();
    let typography_input = match rec_input_typography.as_ref().or(theme.get("typography").filter(|v| !is_undef(Some(v)))) {
        Some(v) => super::input_fields::Input::from_value(v),
        None => super::input_fields::source_input(&before, &file_path, "typography"),
    };
    let axes_typography = if rec.is_none() {
        theme.get("__axes").and_then(|a| a.get("typography")).and_then(super::input_fields::Input::from_value)
    } else {
        None
    };
    let mut typography_problems: Vec<super::typography::Problem> = Vec::new();
    for t in super::typography::typography_input_problems(typography_input.as_ref(), &levels)
        .into_iter()
        .chain(super::typography::typography_input_problems(axes_typography.as_ref(), &levels))
    {
        if !typography_problems.iter().any(|p| p.path == t.path) {
            typography_problems.push(t);
        }
    }
    {
        let keys = super::keypath::key_path_index(&before, &file_path);
        for t in &typography_problems {
            let mut line = None;
            for i in 0..t.path.len().saturating_sub(1) {
                line = keys.line(&t.path[i..]);
                if line.is_some() {
                    break;
                }
            }
            let line = line.or_else(|| {
                let value = t.value.to_json()?;
                super::keypath::key_value_line(&before, t.path.last()?, &value, &file_path)
            });
            let at = match line {
                Some(l) => format!(" (line {l})"),
                None => format!(
                    " (not written in this file as it is: computed in it, or from {}a module it imports)",
                    if has_parent { "" } else { "the theme it extends or " }
                ),
            };
            more.push(format!("{}{at}: {}", t.path.join("."), t.why));
        }
    }
    // A radius scale missing a field builds every scaled corner as NaNpx:
    // warned at its line, as the editor refuses it.
    let radius_input = match rec_input_radius {
        Some(v) => Some((v, false)),
        None => match (!theme_is_defined).then(|| theme.get("radius").cloned().filter(|v| !is_undef(Some(v)) && !v.is_null())).flatten() {
            Some(v) => Some((v, false)),
            None => match super::input_fields::source_input_field(&before, &file_path, "radius") {
                Some(super::input_fields::Plain::Value(v)) => Some((v, false)),
                Some(super::input_fields::Plain::Partial(m)) => Some((Value::Object(m), true)),
                None => None,
            },
        },
    };
    let keys = super::keypath::key_path_index(&before, &file_path);
    if let Some((r, partial)) = &radius_input {
        for (path, why) in super::validate::radius_input_problems(r, *partial) {
            let line = keys.line(&path).or_else(|| keys.line(&["radius".to_string()]));
            let at = match line {
                Some(l) => format!(" (line {l})"),
                None => format!(
                    " (not written in this file as it is: computed in it, or from {}a module it imports)",
                    if has_parent { "" } else { "the theme it extends or " }
                ),
            };
            more.push(format!("{}{at}: {why}", path.join(".")));
        }
    }
    // defineTheme() drops a field it does not take, so only the source shows
    // a misspelled one.
    if let Some(fields) = core.theme_file.as_deref().and_then(super::input_fields::core_input_fields) {
        let load = |from: &str, spec: &str| {
            let f = super::icon_imports::resolve_module(spec, from)?;
            let src = std::fs::read_to_string(&f).ok()?;
            Some((f, src))
        };
        let mut placed: Vec<String> = Vec::new();
        for f in super::input_fields::source_field_problems(&file_path, &before, &fields, &load) {
            placed.push(f.path.join("."));
            let at = if f.file == file_path {
                f.line.map(|l| format!(" (line {l})")).unwrap_or_default()
            } else {
                match f.line {
                    Some(l) => {
                        let r = nodepath::relative(cwd, cwd, &f.file);
                        format!(" (in {}, line {l})", if r.is_empty() { &f.file } else { &r })
                    }
                    None => String::new(),
                }
            };
            more.push(format!("{}{at}: {}", f.path.join("."), f.why));
        }
        if let Some(input) = &loaded_input {
            for (path, why) in super::input_fields::input_field_problems(input, &fields) {
                if !placed.contains(&path.join(".")) {
                    more.push(format!("{}: {why}", path.join(".")));
                }
            }
        }
    }
    for w in more {
        if warnings.contains(&w) {
            continue;
        }
        log.warn(&format!("  [warn] {source}{w}"));
        warnings.push(w);
    }
    // A theme that sets a private var directly is refused before anything
    // is written (a --check too).
    let private_errors = super::validate::private_vars(&theme);
    let _ = &private_var_error;
    if !private_errors.is_empty() {
        let mut refusal = err(
            format!("{}\n{} private var error(s). Use standard CSS properties instead.", private_errors.join("\n"), private_errors.len()),
            "ERR_THEME_INVALID",
        );
        refusal.private_var = true;
        return Err(refusal);
    }
    let mut heading_errors = super::validate::custom_heading_types_errors(&theme);
    heading_errors.extend(super::validate::heading_augmentation_support(&theme, cli_root));
    if !heading_errors.is_empty() {
        return Err(err(heading_errors.join("\n"), "ERR_THEME_INVALID"));
    }

    assert_cap(&theme)?;
    // Resolve through Core's defineTheme when the export is raw input.
    let (resolved_js, mut resolved) = with_live(|s| -> Result<(JsValue, Value), ApiError> {
        let theme_obj = theme_js.as_object().map(|o| o.clone());
        let resolved_already = theme_obj.as_ref().map(|o| is_defined_theme(s, o)).unwrap_or(false);
        let needs_resolution = !resolved_already
            || INPUT_ONLY_FIELDS.iter().any(|f| !is_undef(theme.get(*f)))
            || (theme.as_object().map(|m| m.contains_key("localTokens")).unwrap_or(false) && is_undef(theme.get("__localTokenLineage")));
        let resolved_js: JsValue = if let (true, Some(obj)) = (needs_resolution, theme_obj.as_ref()) {
            let define = s.get(&core.ns, "defineTheme");
            let input = define_theme_input(s, obj, &define, &mut vec![obj.clone()])?;
            s.call(&define, &[input]).map_err(|e| err(s.error_message(&e).unwrap_or_else(|| "Theme normalization failed.".into()), "ERR_THEME_INVALID"))?
        } else {
            theme_js.clone()
        };
        let resolved = s.to_value(&resolved_js).map_err(|m| err(m, "ERR_THEME_INVALID"))?;
        Ok((resolved_js, resolved))
    })?;
    if family.is_none() && icon_info.is_none() && key_count(resolved.get("icons")) > 0 {
        let rfe = has_function_entries(icon_entries(Some(&resolved)));
        icon_info = super::icon_imports::resolve_icon_imports(
            &file_path,
            Some(&export_name),
            &icon_opts(true, rfe, "icons", "mergeComponentIcons".into(), [reserved(rfe), component_icon_names.clone()].concat()),
        )?;
    }
    if icon_info.as_ref().map(|i| i.icons_specifier_local_name.is_none()).unwrap_or(false) && key_count(resolved.get("icons")) == 0 {
        icon_info = None;
    }
    if icon_info.as_ref().map(|i| i.icons_specifier_import_path.is_none()).unwrap_or(false) && opts.icons_specifier.is_some() {
        return Err(err(
            "The icon registry is inherited through a theme import. To use --icons-specifier, import the registry directly and set icons to that binding.",
            "ERR_THEME_INVALID",
        ));
    }
    let mut component_icon_info = None;
    if family.is_none() && has_function_entries(slot_values(Some(&resolved))) {
        let mut names = [reserved(true), component_icon_names.clone()].concat();
        if let Some(i) = &icon_info {
            names.extend(i.imports.iter().map(|b| b.2.clone()));
            names.push(i.export_name.clone());
        }
        component_icon_info = super::icon_imports::resolve_icon_imports(
            &file_path,
            Some(&export_name),
            &icon_opts(true, true, "componentIcons", format!("{id}ThemeMergeComponentIcons"), names),
        )?;
    }
    if is_undef(resolved.get("__axes")) {
        if let Some(axes) = captured_axes.as_ref().filter(|a| as_obj(Some(a)).map(|m| !m.is_empty()).unwrap_or(false)) {
            if let Value::Object(m) = &mut resolved {
                m.insert("__axes".into(), axes.clone());
            }
        }
    }
    assert_cap(&resolved)?;
    let enrollment = super::validate::adaptation_enrollment_errors(&resolved, cli_root);
    if !enrollment.is_empty() {
        return Err(err(enrollment.join("\n"), "ERR_THEME_INVALID"));
    }
    let (css_parts, component, on_media, dropped_list, plan) = with_live(|s| -> Result<(Vec<String>, Vec<String>, String, Vec<String>, super::family::CssPlan), ApiError> {

        let scope = format!("[data-astryx-theme=\"{name}\"]");
        let scope_to = "[data-astryx-theme]";
        let dropped = s.new_array();
        let gen = s.get(&core.ns, "generateThemeRulesSplit");
        let rules = s
            .call(&gen, &[resolved_js.clone(), dropped.clone()])
            .map_err(|e| err(s.error_message(&e).unwrap_or_else(|| "Theme normalization failed.".into()), "ERR_THEME_INVALID"))?;
        let rules_obj = rules.as_object();
        let (component, prose) = match &rules_obj {
            Some(o) => {
                let c = s.get(o, "component");
                let p = s.get(o, "prose");
                (s.string_items(&c), s.string_items(&p))
            }
            None => (vec![], vec![]),
        };
        let mut css_parts: Vec<String> = Vec::new();
        if !prose.is_empty() {
            css_parts.push(format!("@layer reset {{\n@scope ({scope}) to ({scope_to}) {{\n{}\n}}\n}}", prose.join("\n\n")));
        }
        let adapt = s.get(&core.ns, "generateAdaptationCSS");
        let (adapt_component, adapt_prose) = if adapt.as_object().map(|o| o.is_callable()).unwrap_or(false) {
            let r = s
                .call(&adapt, &[resolved_js.clone(), dropped.clone()])
                .map_err(|e| err(s.error_message(&e).unwrap_or_else(|| "Theme normalization failed.".into()), "ERR_THEME_INVALID"))?;
            match r.as_object() {
                Some(o) => {
                    let c = s.get(&o, "component");
                    let p = s.get(&o, "prose");
                    (s.string(&c), s.string(&p))
                }
                None => (String::new(), String::new()),
            }
        } else {
            (String::new(), String::new())
        };
        let component_scope = if component.is_empty() {
            String::new()
        } else {
            format!("@scope ({scope}) to ({scope_to}) {{\n{}\n}}", component.join("\n\n"))
        };
        let own_values = {
            let mut list = vec![
                resolved.get("tokens").cloned().filter(|v| !is_undef(Some(v))).unwrap_or(Value::Object(Map::new())),
                resolved.get("localTokens").cloned().filter(|v| !is_undef(Some(v))).unwrap_or(Value::Object(Map::new())),
                resolved.get("components").cloned().filter(|v| !is_undef(Some(v))).unwrap_or(Value::Object(Map::new())),
            ];
            if let Some(Value::Array(rules)) = resolved.get("__adaptationRules") {
                for r in rules {
                    for k in ["tokens", "localTokens", "components"] {
                        list.push(r.get(k).cloned().filter(|v| !is_undef(Some(v))).unwrap_or(Value::Object(Map::new())));
                    }
                }
            }
            crate::js::to_json_data(&Value::Array(list)).map(|v| json::stringify(&v, 0)).unwrap_or_default()
        };
        let color_scheme = if own_values.contains("light-dark(") || adapt_component.contains("light-dark(") {
            "  html[data-theme=\"light\"] { color-scheme: light; }\n  html[data-theme=\"dark\"] { color-scheme: dark; }\n\n"
        } else {
            ""
        };
        if !color_scheme.is_empty() || !component_scope.is_empty() {
            css_parts.push(format!("@layer astryx-theme {{\n{color_scheme}{component_scope}\n}}"));
        }
        if !adapt_prose.is_empty() {
            css_parts.push(format!("@layer reset {{\n{adapt_prose}\n}}"));
        }
        if !adapt_component.is_empty() {
            css_parts.push(format!("@layer astryx-theme {{\n{adapt_component}\n}}"));
        }
        let on_media_fn = s.get(&core.ns, "generateOnMediaCSS");
        let mut on_media = String::new();
        if on_media_fn.as_object().map(|o| o.is_callable()).unwrap_or(false) {
            let r = s.call(&on_media_fn, &[resolved_js.clone(), dropped.clone()]).unwrap_or_default();
            on_media = s.string(&r);
            if r.is_undefined() || r.is_null() {
                on_media.clear();
            }
            if !on_media.is_empty() {
                css_parts.push(format!("@layer astryx-theme {{\n{on_media}\n}}"));
            }
        }
        let dropped_list = s.string_items(&dropped);
        let plan = super::family::CssPlan {
            base: String::new(),
            prose: prose.clone(),
            component: component.clone(),
            adaptation: adapt_component.clone(),
            adaptation_prose: adapt_prose.clone(),
            on_media: on_media.clone(),
            color_scheme: color_scheme.trim_end().to_string(),
        };
        Ok((css_parts, component, on_media, dropped_list, plan))
    })?;
    // A setting the browser never shows as written: another rule of the
    // theme layer reaching the same element sets the same property and wins
    // there. Warned at its line, with the change that makes it show; a
    // generated file's settings get one note for the file.
    let settings = with_live(|s| super::setting_effects::theme_settings(s, &core.ns, &resolved_js, &component, &file_path, &before, &export_name, cwd, &dead_keys))
        .map_err(|m| err(m, "ERR_THEME_INVALID"))?;
    for &i in &settings.listed {
        let w = settings.issues[i].warning();
        log.warn(&format!("  [warn] {source}{w}"));
        warnings.push(w);
    }
    for (_, text) in &settings.notes {
        // A family prints the notes of all its members once, merged.
        if family.is_none() {
            log.log(&format!("  [note] {source}{text}"));
        }
    }
    let setting_issues: Vec<Value> = settings.issues.iter().map(|p| p.json()).collect();
    let setting_notices = settings.notes;
    let mut css_parts = css_parts;
    for m in dropped_list {
        let w = format!("Declaration {m}. The generated CSS omits it; fix the value in the theme source.");
        log.warn(&format!("  [warn] {source}{w}"));
        warnings.push(w);
    }
    let unemitted = super::validate::heading_types_without_rule(&super::validate::custom_heading_types(&theme), &format!("{}\n{}", component.join("\n"), on_media));
    if !unemitted.is_empty() {
        return Err(err(
            unemitted
                .iter()
                .map(|t| format!("Custom Heading type \"{t}\" has no declaration the theme compiler could emit: every declaration in its standalone \"type:{t}\" rule was dropped. Give that rule at least one valid declaration."))
                .collect::<Vec<_>>()
                .join("\n"),
            "ERR_THEME_INVALID",
        ));
    }
    if css_parts.is_empty() {
        log.log(&format!("{source}No overrides found; nothing to build."));
        return Ok(None);
    }
    css_parts.insert(0, "@layer reset, astryx-base, astryx-theme;".into());
    let css = css_parts.join("\n\n") + "\n";

    let cli_version = read_pkg_version(Some(cli_root));
    let core_version = read_pkg_version(crate::discovery::paths::find_core_dir(cwd).as_deref());

    let out_path = match &opts.out {
        Some(o) => {
            // A leading ~ reaches the build only when the shell did not
            // expand it: it names a folder called ~ in the project.
            if o == "~" || o.starts_with("~/") || o.starts_with("~\\") {
                let rest = o[1..].trim_start_matches(['/', '\\']);
                let home = std::env::var("HOME").unwrap_or_default();
                let w = format!(
                    "--out {o} starts with \"~\", which is not your home folder here: a shell expands ~ only when it is not quoted, so the build writes in a folder named ~ in the project ({}). To write in the home folder, give it in full ({}).",
                    nodepath::join(&[cwd, "~", rest]),
                    nodepath::join(&[&home, rest])
                );
                log.warn(&format!("Warning: {w}"));
                warnings.push(w);
            }
            let mut p = nodepath::resolve(cwd, &[o]);
            // A folder, or a path that ends in a separator, names where the
            // outputs go.
            if o.ends_with('/') || o.ends_with('\\') || std::fs::metadata(&p).map(|m| m.is_dir()).unwrap_or(false) {
                p = nodepath::join(&[&p, &format!("{name}.css")]);
            }
            let file = nodepath::basename(&p);
            let lower = file.to_lowercase();
            let decl = regress::Regex::new(r"\.d\.[cm]?ts$").expect("regex");
            let other: Option<(regress::Regex, &str)> = if decl.find(&lower).is_some() {
                Some((regress::Regex::new(r"(?:\.css)?\.d\.[cm]?ts$").expect("regex"), "a TypeScript declaration file, where a build writes types"))
            } else if lower.ends_with(".css.map") {
                Some((regress::Regex::new(r"\.css\.map$").expect("regex"), "a stylesheet's source map, which bundlers and devtools read as JSON"))
            } else {
                None
            };
            if let Some((suffix, what)) = other {
                let stem = match suffix.find(&lower) {
                    Some(m) => file[..m.start()].to_string(),
                    None => file.clone(),
                };
                let fixed = nodepath::join(&[&nodepath::dirname(o), &format!("{}.css", if stem.is_empty() { name.as_str() } else { &stem })]);
                let mode = super::source::BuildMode { check: false, out: Some(fixed.clone()), icons_specifier: opts.icons_specifier.clone() };
                return Err(err(
                    format!("--out {o} names {what}, not the stylesheet. --out names the .css file, such as {fixed}. Nothing was written."),
                    "ERR_INVALID_ARGUMENT",
                )
                .with(vec![crate::cli::command::Suggestion::new(
                    super::source::build_one(&nodepath::relative(cwd, cwd, &file_path), &mode, cwd),
                    "the same build, naming the stylesheet",
                )]));
            }
            let dot = file.rfind('.');
            let ext = dot.map(|d| file[d..].to_lowercase()).unwrap_or_default();
            let stem0 = match dot {
                Some(d) => &file[..d],
                None => file.as_str(),
            };
            let stem0 = stem0.strip_suffix(".d").unwrap_or(stem0);
            let stem = if stem0.to_lowercase().ends_with(".css") { &stem0[..stem0.len() - 4] } else { stem0 };
            if ext != ".css" || stem.is_empty() {
                let fixed = nodepath::join(&[&nodepath::dirname(o), &format!("{}.css", if stem.is_empty() { name.as_str() } else { stem })]);
                let w = if !stem.is_empty() {
                    format!("--out names the stylesheet, which is CSS; give it a .css name such as {fixed}.")
                } else {
                    format!("--out names a stylesheet with no name before .css, which writes hidden files; give it a name such as {fixed}.")
                };
                log.warn(&format!("Warning: {w}"));
                warnings.push(w);
            }
            if !opts.check || !o.starts_with('/') {
                confine_output(&p, cwd, OUT_REMEDY, o)?;
            }
            p
        }
        None => nodepath::join(&[&nodepath::dirname(&file_path), &format!("{name}.css")]),
    };
    // A stylesheet the source imports that is not there yet loads empty only
    // when it is the stylesheet this build writes; a family member's are
    // judged by the family build.
    if family.is_none() {
        super::stylesheets::refuse_missing_stylesheets(&file_path, &loaded_stylesheets.unbuilt, &out_path, cwd)?;
    }
    // A stylesheet the source imports for its side effect loads empty, and
    // the outputs do not carry it: said, so the app imports it beside the
    // theme's stylesheet.
    for shown in super::stylesheets::carried_stylesheets(&file_path, &before, &loaded_stylesheets.imported, &out_path, cwd) {
        let rel = |f: &str| {
            let r = nodepath::relative(cwd, cwd, f);
            if r.is_empty() { f.to_string() } else { r }
        };
        let w = format!(
            "{} imports {shown}, which the built outputs do not carry (a theme's module and stylesheet hold only the theme): import it in your app beside {}.",
            rel(&file_path),
            rel(&out_path)
        );
        log.warn(&format!("Warning: {w}"));
        warnings.push(w);
    }
    // The header names the source and command from the project root of the
    // outputs, so a build from any folder writes the same bytes.
    let header_base = crate::discovery::paths::find_package_root(&nodepath::dirname(&out_path)).unwrap_or_else(|| nodepath::resolve(cwd, &[]));
    let header_source = nodepath::relative(cwd, &header_base, &file_path);
    let build_command = format!(
        "astryx theme build {header_source}{}",
        if opts.out.is_some() { format!(" --out {}", nodepath::relative(cwd, &header_base, &out_path)) } else { String::new() }
    );
    let display = &resolved;
    let token_count = key_count(display.get("tokens")) + key_count(display.get("localTokens"));
    let component_count = key_count(display.get("components"));
    let size = super::fmt::to_fixed(css.len() as f64 / 1024.0, 1);

    let out_dir = nodepath::dirname(&out_path);
    let css_dts_path = format!("{out_path}.d.ts");
    let js_path = nodepath::join(&[&out_dir, &format!("{name}.js")]);
    let dts_path = nodepath::join(&[&out_dir, &format!("{name}.d.ts")]);

    let variant_decl = super::module::variant_declarations(&resolved, cli_root);
    let variants_file = variant_decl.as_ref().map(|_| format!("{name}.variants.d.ts"));
    let variant_path = variants_file.as_ref().map(|f| nodepath::join(&[&out_dir, f]));
    let header = |lang: &str| generated_header(&header_source, lang, &build_command, &cli_version, &core_version);
    let css_content = header("css") + &css;
    let css_dts_content = header("ts") + "export {};\n";
    // The theme's local modules the built module carries by import (an icon
    // registry, a slot value, their helpers) are compiled to JavaScript in
    // the build's own modules folder when they are TypeScript or JSX, and
    // every local import names its file: the module loads in any bundler and
    // in plain Node.
    let local = if family.is_some() {
        None
    } else {
        let module_header = |file: &str| generated_header(&nodepath::relative(cwd, &header_base, file), "js", &build_command, &cli_version, &core_version);
        let modules_dir = nodepath::join(&[&out_dir, &format!("{name}.modules")]);
        Some(
            super::self_contained::self_contained_infos(icon_info.as_ref(), component_icon_info.as_ref(), &file_path, &out_dir, &modules_dir, cwd, &module_header, opts.icons_specifier.as_deref())
                .map_err(|e| err(format!("astryx-rs: {e}"), "ERR_NOT_CLONED"))?,
        )
    };
    let (local_icons, local_slots) = match &local {
        Some(l) => (l.icons.clone(), l.slots.clone()),
        None => (icon_info.clone(), component_icon_info.clone()),
    };
    let js_content = if family.is_some() { String::new() } else { header("js") + &super::module::built_module(&resolved, &nodepath::basename(&out_path), local_icons.as_ref(), opts.icons_specifier.as_deref(), local_slots.as_ref())?
        + &color_modes.as_ref().map(|m| format!("export const colorModes = [\"{m}\"];\n")).unwrap_or_default() };
    // A relative registry or slot import is written as the theme source
    // spells it: an app can put the compiled module beside the outputs. With
    // the outputs in another folder (--out), one that nothing there answers to
    // is said, with the import that names the source's own file from there.
    if let Some(local) = local.as_ref().filter(|_| nodepath::resolve(cwd, &[&out_dir]) != nodepath::dirname(&file_path)) {
        let named = |b: &super::self_contained::Binding| {
            opts.icons_specifier.is_some()
                && icon_info.as_ref().is_some_and(|i| i.icons_specifier_import_path.as_deref() == Some(b.0.as_str()) && i.icons_specifier_local_name.as_deref() == Some(b.2.as_str()))
        };
        let mut specs: Vec<&str> = Vec::new();
        for b in local.icons.iter().chain(local.slots.iter()).flat_map(|i| i.imports.iter()) {
            if !named(b) && (b.0.starts_with("./") || b.0.starts_with("../")) && !specs.contains(&b.0.as_str()) {
                specs.push(&b.0);
            }
        }
        for spec in specs {
            // A compiled module this build writes answers to its import.
            let at = nodepath::resolve(cwd, &[&out_dir, spec]);
            if local.writes.iter().any(|w| nodepath::resolve(cwd, &[&w.dest]) == at) || module_answers(&out_dir, spec) {
                continue;
            }
            let there = rebased_import(spec, &nodepath::dirname(&file_path), &out_dir, cwd);
            let registry = icon_info.as_ref().and_then(|i| i.icons_specifier_import_path.as_deref()) == Some(spec);
            let dir = nodepath::relative(cwd, cwd, &out_dir);
            let w = format!(
                "{} imports '{spec}' as the theme source writes it, and nothing answers to it from {}/, so the built module does not load there: {}, or put the compiled module there",
                nodepath::relative(cwd, cwd, &js_path),
                if dir.is_empty() { "." } else { &dir },
                if registry { format!("give --icons-specifier '{there}' (the registry, from there)") } else { format!("the module is '{there}' from there") }
            );
            log.warn(&format!("  [warn] {source}{w}"));
            warnings.push(w);
        }
    }
    let dts_content = header("ts")
        + &super::module::built_types(&resolved, icon_info.as_ref(), variants_file.as_deref())
        + &color_modes.as_ref().map(|m| format!("export declare const colorModes: readonly [\"{m}\"];\n")).unwrap_or_default();

    let mut unloaded = super::fonts::collect_unloaded_fonts(&resolved);
    for v in super::validate::adaptation_rule_values(&resolved) {
        for f in super::fonts::collect_unloaded_fonts(&v) {
            if !unloaded.contains(&f) {
                unloaded.push(f);
            }
        }
    }

    if let Some(f) = family {
        f.prepared = Some(Prepared {
            file_path: file_path.clone(),
            source_relative: rel_source.clone(),
            theme: resolved.clone(),
            source_theme: theme_js.clone(),
            source_parent: source_parent.unwrap_or_default(),
            icon_info: super::familybuild::extract_registry_info(&file_path, "icons"),
            indicator_info: super::familybuild::extract_registry_info(&file_path, "indicators"),
            component_icon_info: super::familybuild::extract_registry_info(&file_path, "componentIcons"),
            variant_decl: variant_decl.clone(),
            css: plan,
            cli_version: cli_version.clone(),
            core_version: core_version.clone(),
            token_count,
            component_count,
            warnings: warnings.clone(),
            setting_issues: setting_issues.clone(),
            setting_notices: setting_notices.clone(),
            unloaded_fonts: unloaded.clone(),
        });
        return Ok(None);
    }
    let mut writes = vec![
        Write { dest: out_path.clone(), content: css_content, allow_missing_in_check: false },
        Write { dest: css_dts_path.clone(), content: css_dts_content, allow_missing_in_check: true },
        Write { dest: js_path.clone(), content: js_content, allow_missing_in_check: false },
        Write { dest: dts_path.clone(), content: dts_content, allow_missing_in_check: false },
    ];
    if let (Some(p), Some(d)) = (&variant_path, &variant_decl) {
        writes.push(Write { dest: p.clone(), content: header("ts") + d, allow_missing_in_check: false });
    }
    if let Some(l) = local {
        for w in l.writes {
            writes.push(Write { dest: w.dest, content: w.content, allow_missing_in_check: false });
        }
        for w in l.warnings {
            log.warn(&format!("Warning: {w}"));
            warnings.push(w);
        }
    }
    if !opts.check {
        let remedy = if opts.out.is_some() { OUT_REMEDY } else { SOURCE_REMEDY };
        for w in &writes {
            confine_output(&w.dest, cwd, remedy, &w.dest)?;
        }
        // Beside the source or at a path --out names, only build outputs are
        // replaced: a file of the user's own of the same name is kept.
        let rerun = |out: Option<&str>| {
            let mode = super::source::BuildMode { check: false, out: out.map(String::from), icons_specifier: opts.icons_specifier.clone() };
            super::source::build_one(&rel_source, &mode, cwd)
        };
        let dests: Vec<String> = writes.iter().map(|w| w.dest.clone()).collect();
        let claimed = opts.batch.as_ref().map(|b| b.claimed.borrow().clone());
        let checked = super::outputs::assert_outputs_replaceable(
            &dests,
            &file_path,
            cwd,
            &super::outputs::Replaceable {
                claimed: claimed.as_deref(),
                rerun: Some(&rerun),
                refuse_unmarked: !opts.owns_outputs,
                warn_unmarked: false,
                accept_legacy: opts.out.is_none(),
                elsewhere: "--out",
            },
            log,
        );
        match checked {
            Ok(w) => warnings.extend(w),
            Err(r) => {
                let mut e = r.error;
                e.output_collision = r.collision;
                return Err(e);
            }
        }
    }
    let rel = |p: &str| nodepath::relative(cwd, cwd, p);
    if opts.check {
        let mut stale: Vec<Value> = Vec::new();
        for w in &writes {
            let r = rel(&w.dest);
            if !Path::new(&w.dest).exists() {
                if !w.allow_missing_in_check {
                    stale.push(serde_json::json!({"path": r, "reason": "missing"}));
                }
                continue;
            }
            let on_disk = std::fs::read_to_string(&w.dest).unwrap_or_default();
            if normalize_for_compare(&on_disk) != normalize_for_compare(&w.content) {
                stale.push(serde_json::json!({"path": r, "reason": "outdated"}));
            }
        }
        let up_to_date = stale.is_empty();
        let checked: Vec<String> = writes.iter().map(|w| rel(&w.dest)).collect();
        let checked_line = format!("  checked: {}", checked.join(", "));
        if up_to_date {
            log.log(&format!("\n[ok] Theme outputs are up to date with {rel_source}."));
            log.log(&checked_line);
        } else {
            log.warn(&format!("\n[fail] {} theme output(s) are out of date with {rel_source}:", stale.len()));
            log.warn(&checked_line);
            for st in &stale {
                let reason = if st["reason"] == "missing" { "missing" } else { "stale" };
                log.warn(&format!("  {reason}: {}", st["path"].as_str().unwrap_or_default()));
            }
            let mut args = vec![file_path.clone()];
            if opts.out.is_some() {
                args.push("--out".into());
                args.push(out_path.clone());
            }
            let icons = opts.icons_specifier.clone().map(|i| vec!["--icons-specifier".to_string(), i]).unwrap_or_default();
            let dests: Vec<String> = writes.iter().map(|w| w.dest.clone()).collect();
            match outside_check_remedy(&dests, &[file_path.clone()], cwd, &args, &icons) {
                Some(lines) => log.warn(&format!("\n  {}", lines.join("\n  "))),
                None => {
                    let mut words = vec!["theme".to_string(), "build".to_string(), rel_source.clone()];
                    if let Some(o) = &opts.out {
                        words.push("--out".into());
                        words.push(nodepath::relative(cwd, cwd, &nodepath::resolve(cwd, &[o])));
                    }
                    let rebuild = crate::discovery::package_manager::format_cli_command(
                        &words.iter().map(|w| shell_word(w)).collect::<Vec<_>>().join(" "),
                        Some(cwd),
                    );
                    log.warn(&format!("\n  Rebuild with: {}", rebuild_line(&rebuild, opts.command_words)));
                }
            }
        }
        let missing: Vec<String> = writes.iter().filter(|w| w.allow_missing_in_check && !Path::new(&w.dest).exists()).map(|w| rel(&w.dest)).collect();
        if !missing.is_empty() {
            let one = missing.len() == 1;
            log.warn(&format!(
                "  Warning: stylesheet type declaration file{} not found: {}. The check does not fail on {}; a build writes {}.",
                if one { "" } else { "s" },
                missing.join(", "),
                if one { "it" } else { "them" },
                if one { "it" } else { "them" }
            ));
        }
        if let Some(w) = &opts.warnings {
            w.borrow_mut().extend(warnings.iter().cloned());
        }
        let mut data = Map::new();
        data.insert("name".into(), Value::String(name.clone()));
        data.insert("upToDate".into(), Value::Bool(up_to_date));
        data.insert("stale".into(), Value::Array(stale));
        data.insert("checked".into(), Value::Array(checked.into_iter().map(Value::String).collect()));
        if !up_to_date {
            data.insert("code".into(), Value::String("ERR_THEME_STALE".into()));
        }
        // A check reads the settings a build would warn about.
        if !setting_issues.is_empty() {
            data.insert("settingIssues".into(), Value::Array(setting_issues.clone()));
        }
        if !setting_notices.is_empty() {
            data.insert("notices".into(), Value::Array(setting_notices.iter().map(|n| Value::String(n.1.clone())).collect()));
        }
        return Ok(Some(serde_json::json!({"type": "theme.build.check", "data": Value::Object(data)})));
    }
    // A batch publishes every theme's outputs after all of them are built, so
    // two themes that build the same files are refused before either writes.
    match opts.batch.as_ref().and_then(|b| b.deferred.as_ref()) {
        Some(d) => d.borrow_mut().push(writes.iter().map(|w| (w.dest.clone(), w.content.clone())).collect()),
        None => write_outputs(&writes)?,
    }
    if let Some(b) = &opts.batch {
        for w in &writes {
            b.claimed.borrow_mut().push((super::outputs::output_key(&w.dest), rel_source.clone()));
        }
    }
    if !compact {
        log.log(&format!("\n[ok] {}", rel(&out_path)));
        log.log(&format!("[ok] {}", rel(&css_dts_path)));
        log.log(&format!("  {token_count} token overrides, {component_count} component overrides"));
        log.log(&format!("  {size} KB"));
        log.log(&format!("[ok] {}", rel(&js_path)));
        log.log(&format!("[ok] {}", rel(&dts_path)));
        if let (Some(p), Some(d)) = (&variant_path, &variant_decl) {
            log.log(&format!("[ok] {} ({} type augmentations)", rel(p), d.matches("': true;").count()));
        }
    }
    let rel_out_dir = {
        let r = nodepath::relative(cwd, &crate::discovery::paths::find_package_root(&out_dir).unwrap_or_else(|| nodepath::resolve(cwd, &[])), &out_dir);
        if r.is_empty() {
            ".".to_string()
        } else {
            r
        }
    };
    let export_name = format!("{}Theme", to_identifier(&name));
    // A next/font app loads each family under a name of its own, so its fix
    // is the font's CSS variable, not a <link> or @font-face. Its printed
    // notes name each family alone; the recipe printed after them carries
    // the fix once. The --json notices keep the fix in each one.
    let next_font = !unloaded.is_empty() && crate::commands::doctor::fonts::root_layout_imports_next_font(cwd);
    let recipe_topic = if next_font { "docs font-setup" } else { "docs typography" };
    let font_notice = |f: &str, recipe: &str| {
        if next_font {
            format!("Font \"{f}\" is named by this theme but not loaded. {}", crate::commands::doctor::fonts::next_font_fix(recipe))
        } else {
            format!("Font \"{f}\" is named by this theme but not loaded; add a <link> or @font-face in your app (recipe: {recipe})")
        }
    };
    // The result names the recipe bare; the printed note as this project
    // runs the CLI.
    let notice_messages: Vec<String> = setting_notices.iter().map(|n| n.1.clone()).chain(unloaded.iter().map(|f| font_notice(f, &format!("astryx {recipe_topic}")))).collect();
    let shown_recipe = crate::discovery::package_manager::format_cli_command(recipe_topic, Some(cwd));
    let font_notices: Vec<String> = unloaded
        .iter()
        .map(|f| if next_font { format!("Font \"{f}\" is named by this theme but not loaded.") } else { font_notice(f, &shown_recipe) })
        .collect();
    let font_recipe = next_font.then(|| format!("{}.", crate::commands::doctor::fonts::next_font_fix(&shown_recipe)));
    let trailer = Trailer {
        theme_name: name.clone(),
        export_name,
        js_import: import_specifier(&rel_out_dir, &name),
        css_import: import_specifier(&rel_out_dir, &nodepath::basename(&out_path)),
        unloaded_fonts: unloaded.clone(),
        font_notices: font_notices.clone(),
        font_recipe,
        next_font,
    };
    match trailers {
        Some(t) => t.push(trailer),
        None => print_build_trailer(log, &trailer, cwd),
    }
    let mut outputs = Map::new();
    outputs.insert("css".into(), Value::String(rel(&out_path)));
    outputs.insert("cssDts".into(), Value::String(rel(&css_dts_path)));
    outputs.insert("js".into(), Value::String(rel(&js_path)));
    outputs.insert("dts".into(), Value::String(rel(&dts_path)));
    if let Some(p) = &variant_path {
        outputs.insert("variantsDts".into(), Value::String(rel(p)));
    }
    let mut data = Map::new();
    data.insert("name".into(), Value::String(name));
    data.insert("tokenCount".into(), Value::from(token_count));
    data.insert("componentCount".into(), Value::from(component_count));
    data.insert("sizeKB".into(), json::num(size.parse::<f64>().unwrap_or(0.0)));
    data.insert("outputs".into(), Value::Object(outputs));
    data.insert("warnings".into(), Value::Array(warnings.into_iter().map(Value::String).collect()));
    data.insert("notices".into(), Value::Array(notice_messages.into_iter().map(Value::String).collect()));
    data.insert("settingIssues".into(), Value::Array(setting_issues));
    let mut r = Map::new();
    r.insert("type".into(), Value::String("theme.build".into()));
    r.insert("data".into(), Value::Object(data));
    Ok(Some(Value::Object(r)))
}

fn install_snippet(t: &Trailer) -> String {
    format!(
        "\nInstall in your app (paths are relative to a file in src/; adjust if yours lives elsewhere):\n\n  import {{ Theme }} from '@astryxdesign/core/theme';\n  import {{ {e} }} from '{j}';\n  import '{c}';\n\n  <Theme theme={{{e}}}>\n    <App />\n  </Theme>\n\nOr with a <link> tag:\n\n  import {{ Theme }} from '@astryxdesign/core/theme';\n  import {{ {e} }} from '{j}';\n\n  <link rel=\"stylesheet\" href=\"{c}\" />\n  <Theme theme={{{e}}}>\n    <App />\n  </Theme>\n",
        e = t.export_name,
        j = t.js_import,
        c = t.css_import
    )
}

fn print_build_trailer(log: &mut Logger, t: &Trailer, cwd: &str) {
    log.log(&install_snippet(t));
    for m in &t.font_notices {
        log.log(&format!("  note: {m}"));
    }
    if !t.unloaded_fonts.is_empty() {
        log.log(&super::fonts::font_loading_help(&t.theme_name, &t.unloaded_fonts, t.font_recipe.as_deref(), cwd));
    }
}

fn group_unloaded_fonts(trailers: &[Trailer]) -> Vec<(String, Vec<String>)> {
    let mut groups: Vec<(String, String, Vec<String>)> = Vec::new();
    for t in trailers {
        for f in &t.unloaded_fonts {
            let key = f.to_lowercase();
            match groups.iter_mut().find(|g| g.0 == key) {
                Some(g) => g.2.push(t.theme_name.clone()),
                None => groups.push((key, f.clone(), vec![t.theme_name.clone()])),
            }
        }
    }
    groups.into_iter().map(|(_, f, t)| (f, t)).collect()
}

pub fn print_batch_trailer(log: &mut Logger, trailers: &[Trailer], cwd: &str) {
    let Some(first) = trailers.first() else { return };
    log.log(&install_snippet(first));
    if trailers.len() > 1 {
        log.log("Each built theme imports the same way:");
        for t in trailers {
            log.log(&format!("  import {{ {} }} from '{}'; import '{}';", t.export_name, t.js_import, t.css_import));
        }
    }
    let fonts = group_unloaded_fonts(trailers);
    // One recipe serves the batch only when every theme that leaves a font
    // unloaded takes it.
    let font_trailers: Vec<&Trailer> = trailers.iter().filter(|t| !t.unloaded_fonts.is_empty()).collect();
    let recipe = if !font_trailers.is_empty() && font_trailers.iter().all(|t| t.font_recipe.is_some()) { font_trailers[0].font_recipe.as_deref() } else { None };
    if !fonts.is_empty() {
        log.log(&super::fonts::batch_font_loading_help(&fonts, recipe, cwd));
    }
}

pub fn print_compact_trailer(log: &mut Logger, trailers: &[Trailer], hint: bool, cwd: &str) {
    if trailers.is_empty() {
        return;
    }
    let fonts = group_unloaded_fonts(trailers);
    if !fonts.is_empty() {
        let named: Vec<String> = fonts
            .iter()
            .map(|(f, themes)| if trailers.len() > 1 { format!("\"{f}\" ({})", themes.join(", ")) } else { format!("\"{f}\"") })
            .collect();
        let next_font = trailers.iter().filter(|t| !t.unloaded_fonts.is_empty()).all(|t| t.next_font);
        if next_font {
            log.log(&format!(
                "[note] Fonts named but not loaded: {}. {}.",
                named.join(", "),
                crate::commands::doctor::fonts::next_font_fix(&format_cli_command(cwd, "docs font-setup"))
            ));
        } else {
            log.log(&format!(
                "[note] Fonts named but not loaded: {}. Load them in your app (recipe: {}).",
                named.join(", "),
                format_cli_command(cwd, "docs typography")
            ));
        }
    }
    if hint {
        log.log("Run with --detail full for the install example and font recipe.");
    }
}

/// Whether `--detail` was given on the command line.
pub fn detail_chosen(inv: &Invocation) -> bool {
    inv.global_opt_source("detail") != Some("default")
}

/// `mergeResultData(data, extra)`: a group's fields added to a build's
/// result; its warnings and notices join the build's own, and are printed
/// as the build's are.
fn merge_result_data(data: &mut Map<String, Value>, extra: Map<String, Value>, log: &mut Logger) {
    let mut lists: Vec<(String, Vec<Value>)> = Vec::new();
    for (key, value) in extra {
        match (key.as_str(), value) {
            ("warnings" | "notices", Value::Array(more)) => lists.push((key, more)),
            ("warnings" | "notices", _) => {}
            (_, v) => {
                data.insert(key, v);
            }
        }
    }
    for key in ["warnings", "notices"] {
        let Some((_, more)) = lists.iter().find(|(k, _)| k == key).filter(|(_, m)| !m.is_empty()) else { continue };
        let mut all = data.get(key).and_then(|v| v.as_array().cloned()).unwrap_or_default();
        all.extend(more.iter().cloned());
        data.insert(key.to_string(), Value::Array(all));
        for item in more {
            let text = item.as_str().map(String::from).unwrap_or_else(|| json::stringify(item, 0));
            if key == "warnings" {
                log.warn(&format!("Warning: {text}"));
            } else {
                log.log(&format!("[note] {text}"));
            }
        }
    }
}

/// The action's non-watch, non-family path: build each theme in order.
pub fn run(inv: &Invocation, out: &mut Out, files: &[String], fallback: Vec<super::Offer>) -> CmdResult {
    let json = inv.json();
    let cwd = inv.cwd.to_string_lossy().into_owned();
    let cli_root = inv.cli_root.to_string_lossy().into_owned();
    let chosen = detail_chosen(inv);
    let compact = !chosen || inv.globals.detail != "full";
    let check = inv.flag("check");
    // A batch builds every theme first and then writes them in order, so two
    // themes that build the same files are refused before either writes. Any
    // other failure writes the themes built before it, as a shell loop under
    // `set -e` would have, and stops.
    let deferred = !check && files.len() > 1;
    let batch = std::rc::Rc::new(Batch { claimed: Default::default(), deferred: deferred.then(Default::default) });
    let opts = BuildOptions {
        out: inv.opt_str("out").filter(|s| !s.is_empty()).map(String::from),
        check,
        icons_specifier: inv.opt_str("iconsSpecifier").map(String::from),
        batch: Some(batch.clone()),
        command_words: Some(crate::commands::theme::words::words_of(inv)),
        ..Default::default()
    };
    let report = !json && !check && (files.len() > 1 || compact);
    let mut trailers: Vec<Trailer> = Vec::new();
    let mut results: Vec<(String, Option<Value>)> = Vec::new();
    let mut stale = false;
    let mut private_var_error = false;
    let mut failure: Option<(String, ApiError)> = None;
    // Each built theme's printed lines, shown once its outputs are written.
    let mut built_lines: Vec<Vec<(bool, String)>> = Vec::new();
    let mut failed_lines: Vec<(bool, String)> = Vec::new();
    {
        for file in files {
            if deferred {
                defer_lines();
            }
            let words = crate::commands::theme::words::words_of(inv);
            let held = check && words.extra_data.is_some() && !deferred;
            if held {
                hold_logs();
            }
            let mut log = Logger { out: &mut *out, silent: json };
            let r = theme_build_internal(
                file,
                &opts,
                &cwd,
                &cli_root,
                &mut log,
                report && compact,
                if report { Some(&mut trailers) } else { None },
                &mut private_var_error,
                None,
            );
            let mut r = r;
            let held_lines = if held { Some(take_held_logs()) } else { None };
            let mut extra_up_to_date = None;
            if let (Ok(receipt), Some(extra_data)) = (&mut r, words.extra_data) {
                let options = crate::commands::theme::words::ExtraOptions {
                    check,
                    up_to_date: receipt.as_ref().and_then(|rc| rc["data"]["upToDate"].as_bool()),
                    out: inv.opt_str("out").map(String::from),
                    icons_specifier: inv.opt_str("iconsSpecifier").map(String::from),
                };
                match extra_data(file, &cwd, &options) {
                    Ok(Some(extra)) => {
                        extra_up_to_date = extra.get("upToDate").and_then(|v| v.as_bool()).map(|b| (b, extra.get("appCopyStale").and_then(|v| v.as_str()).map(String::from)));
                        if let Some(Value::Object(data)) = receipt.as_mut().and_then(|rc| rc.get_mut("data")) {
                            merge_result_data(data, extra, &mut log);
                        }
                    }
                    Ok(None) => {}
                    Err(thrown) => return Err(crate::commands::theme::words::uncaught(log.out, &thrown)),
                }
            }
            if let Some(lines) = held_lines {
                // A check the group failed says so where the check said ok.
                for line in lines {
                    match &extra_up_to_date {
                        Some((false, stale)) if r.is_ok() && line.trim_start().starts_with("[ok]") => {
                            log.log(&format!("[fail] {}", stale.as_deref().unwrap_or("not up to date")))
                        }
                        _ => log.log(&line),
                    }
                }
            }
            match r {
                Ok(receipt) => {
                    if report && compact {
                        if let Some(rc) = &receipt {
                            if rc["type"] == "theme.build" {
                                let d = &rc["data"];
                                log.log(&format!(
                                    "[ok] {} ({} KB, {} token overrides, {} component overrides)",
                                    d["outputs"]["css"].as_str().unwrap_or_default(),
                                    json::stringify(&d["sizeKB"], 0),
                                    d["tokenCount"],
                                    d["componentCount"]
                                ));
                            }
                        }
                    }
                    if check {
                        if let Some(rc) = &receipt {
                            if rc["type"] == "theme.build.check" && rc["data"]["upToDate"] == false {
                                stale = true;
                            }
                        }
                    }
                    results.push((file.clone(), receipt));
                    if deferred {
                        built_lines.push(take_deferred_lines());
                    }
                }
                Err(e) => {
                    if deferred {
                        failed_lines = take_deferred_lines();
                    }
                    failure = Some((file.clone(), e));
                    break;
                }
            }
        }
    }
    let replay = |out: &mut Out, lines: Vec<(bool, String)>| {
        for (warn, line) in lines {
            if json {
                continue;
            }
            if warn {
                out.warn(&line);
            } else {
                out.log(&line);
            }
        }
    };
    // Each built theme's outputs are written, then what it printed.
    let publish = |out: &mut Out, built_lines: &mut Vec<Vec<(bool, String)>>| -> Result<(), ApiError> {
        let writes = batch.deferred.as_ref().map(|d| std::mem::take(&mut *d.borrow_mut())).unwrap_or_default();
        for (theme, lines) in writes.into_iter().zip(built_lines.drain(..)) {
            let ws: Vec<Write> = theme.into_iter().map(|(dest, content)| Write { dest, content, allow_missing_in_check: false }).collect();
            write_outputs(&ws)?;
            replay(out, lines);
        }
        Ok(())
    };
    if let Some((_, e)) = &failure {
        if e.output_collision {
            // Nothing is written, so only this theme's warnings are shown.
            replay(out, std::mem::take(&mut failed_lines));
            let (_, e) = failure.take().unwrap();
            let first = vec![super::build_without(&cwd, &files[..1], &super::BuildFlags::from(inv), &[], "build the first theme on its own")];
            return super::refuse_theme(inv, out, e, first);
        }
        if deferred {
            if let Err(we) = publish(out, &mut built_lines) {
                return super::refuse_theme(inv, out, we, write_failed_fallback(inv, files));
            }
            replay(out, std::mem::take(&mut failed_lines));
        }
    } else if deferred {
        if let Err(we) = publish(out, &mut built_lines) {
            return super::refuse_theme(inv, out, we, write_failed_fallback(inv, files));
        }
    }
    let mut log = Logger { out: &mut *out, silent: json };
    if let Some((file, e)) = failure {
        if report && compact {
            print_compact_trailer(&mut log, &trailers, false, &cwd);
        } else if report {
            print_batch_trailer(&mut log, &trailers, &cwd);
        }
        let mut e = e;
        if files.len() > 1 {
            e.message = format!("{file}: {}", e.message);
        }
        // The themes built before this one are written (a check writes
        // nothing): the refusal says so.
        let written: Vec<String> = if check {
            vec![]
        } else {
            results
                .iter()
                .filter_map(|(_, r)| r.as_ref())
                .filter(|r| r["type"] == "theme.build")
                .flat_map(|r| match r["data"].get("outputs") {
                    Some(Value::Object(m)) => m.values().filter_map(|v| v.as_str().map(String::from)).collect::<Vec<_>>(),
                    _ => vec![],
                })
                .collect()
        };
        if !written.is_empty() {
            let re = regress::Regex::new(r"\s*Nothing was written\.?$").expect("regex");
            let m = match re.find(&e.message) {
                Some(m) => format!("{}{}", &e.message[..m.start()], format_args!(" Nothing was written for {file}.")),
                None => e.message.clone(),
            };
            e.message = format!("{m} The themes before it were built and written: {}.", written.join(", "));
        }
        // One theme's refusal names a build the group checks and repairs.
        if files.len() == 1 {
            if let Some(follow) = crate::commands::theme::words::words_of(inv).follow {
                e = match follow(e, &cwd) {
                    Ok(followed) => followed,
                    Err(thrown) => return Err(crate::commands::theme::words::uncaught(log.out, &thrown)),
                };
            }
        }
        return super::refuse_theme(inv, out, e, fallback);
    }
    if json {
        if files.len() == 1 {
            if let Some(Some(r)) = results.first().map(|r| r.1.clone()) {
                out.json_out_response(&r);
            }
        } else {
            let list: Vec<Value> = results
                .iter()
                .map(|(f, r)| serde_json::json!({"file": f, "receipt": r.clone().unwrap_or(Value::Null)}))
                .collect();
            let mut data = Map::new();
            data.insert("count".into(), Value::from(results.len()));
            data.insert("results".into(), Value::Array(list));
            out.json_out("theme.build.batch", None, Value::Object(data), None);
        }
    } else if report && compact {
        print_compact_trailer(&mut log, &trailers, !chosen, &cwd);
    } else if report {
        print_batch_trailer(&mut log, &trailers, &cwd);
    }
    if !json && files.len() > 1 {
        out.emit(&[text(&if check {
            format!("\n{} Checked {} themes.", if stale { "[fail]" } else { "[ok]" }, files.len())
        } else {
            format!("\n[ok] Built {} themes.", files.len())
        })]);
    }
    if private_var_error || (check && stale) {
        out.exit_code = 1;
    }
    Ok(())
}

/// `themeBuild(entry, {check: true}, {cwd, projectCore: true})`, silenced,
/// for doctor: whether the built outputs are up to date with the source.
pub fn check_up_to_date(entry: &str, cwd: &str, cli_root: &str) -> Result<bool, String> {
    if crate::discovery::paths::find_project_core_dir(cwd).is_none() {
        return Err("The project's Core isn't installed.".into());
    }
    let mut out = Out::new(true, std::path::PathBuf::from(cwd));
    let mut log = Logger { out: &mut out, silent: true };
    let opts = BuildOptions { check: true, ..Default::default() };
    let mut pve = false;
    match theme_build_internal(entry, &opts, cwd, cli_root, &mut log, false, None, &mut pve, None) {
        Ok(Some(r)) => Ok(r["data"]["upToDate"] == Value::Bool(true)),
        Ok(None) => Ok(false),
        Err(e) => Err(e.message),
    }
}

/// `validateThemePrivateInputs(entry, {cwd})`, for doctor: private-var
/// errors in every raw input of the theme's recorded `defineTheme` lineage.
pub fn validate_private_inputs(entry: &str, cwd: &str, cli_root: &str) -> Result<Vec<String>, String> {
    let file_path = nodepath::resolve(cwd, &[entry]);
    if !Path::new(&file_path).exists() {
        return Err(format!("File not found: {file_path}"));
    }
    with_live(|s| -> Result<Vec<String>, String> {
        // The CLI's own Core.
        let own = crate::discovery::paths::find_installed_package(cli_root, "@astryxdesign/core", usize::MAX)
            .or_else(|| crate::discovery::paths::find_carried_core_dir(cwd, false));
        let file = own.as_deref().and_then(|d| import_target(d, "./theme")).ok_or_else(|| {
            let from = nodepath::join(&[cli_root, "api/theme/build/build.mjs"]);
            format!("Cannot find package '@astryxdesign/core' imported from {from}")
        })?;
        let ns = s.import(Path::new(&file), &crate::js::ImportOptions::default()).map_err(|e| e.message)?;
        let log_arr = s.new_array();
        let log_obj = log_arr.as_object().map(|o| o.clone()).ok_or("loader setup failed")?;
        let real = s.get(&ns, "defineTheme").as_object().map(|o| o.clone()).ok_or("loader setup failed")?;
        let recorder = s.recorder(real, log_obj.clone());
        let wrapper = s.spread_with(&ns, "defineTheme", recorder.into());
        let id = s.register_virtual(wrapper)?;
        let rec = FamilyLoad { virtual_id: id, log: log_obj, prepared: None };
        let loaded = load_theme(s, &file_path, vec![], Some(id), false).map_err(|f| format!("Failed to load theme from {file_path}: {}", theme_load_reason(&f)))?;
        let theme_js: JsValue = loaded.theme.clone().into();
        let mut errors: Vec<String> = Vec::new();
        for input in super::interception::lineage_of(s, &rec, &theme_js) {
            let v = s.to_value(&input.into()).unwrap_or(Value::Null);
            for e in super::validate::private_vars(&v) {
                if !errors.contains(&e) {
                    errors.push(e);
                }
            }
        }
        Ok(errors)
    })
}

/// `buildWithout([], 'run the same build again once the files can be written')`.
fn write_failed_fallback(inv: &Invocation, files: &[String]) -> Vec<super::Offer> {
    let cwd = inv.cwd.to_string_lossy().into_owned();
    vec![super::build_without(&cwd, files, &super::BuildFlags::from(inv), &[], "run the same build again once the files can be written")]
}

/// `loadThemeInput(file, {cwd, name})`: the input the module gives
/// `defineTheme()` for the theme a build of it reads, with the theme Core
/// made of it and the inputs of the themes it extends (nearest first), each
/// as the engine's marked JSON. When Core refuses the input, the input the
/// module gave for the named theme (else its last) and Core's error. None
/// when the module does not load at all.
pub fn load_theme_input_full(s: &mut LiveSession, cwd: &str, cli_root: &str, file: &str, name: Option<&str>) -> Option<(JsValue, Option<JsObject>, Option<String>, Vec<JsValue>)> {
    let core = select_core(s, cwd, cli_root).ok()?;
    let log = s.new_array().as_object().map(|o| o.clone())?;
    let inputs = s.new_array().as_object().map(|o| o.clone())?;
    let real = s.get(&core.ns, "defineTheme").as_object().map(|o| o.clone())?;
    let recorder = s.recorder_with_inputs(real, log.clone(), inputs.clone());
    let wrapper = s.spread_with(&core.ns, "defineTheme", recorder.into());
    let id = s.register_virtual(wrapper).ok()?;
    let rec = FamilyLoad { virtual_id: id, log, prepared: None };
    let file = nodepath::resolve(cwd, &[file]);
    let chain_of = |s: &mut LiveSession, input: &JsValue| -> Vec<JsValue> {
        let mut out: Vec<JsValue> = vec![];
        let Some(input) = input.as_object().map(|o| o.clone()) else { return out };
        let mut seen = vec![input.clone()];
        let ext = s.get(&input, "extends");
        let mut parent = ext.as_object().and_then(|e| super::interception::input_of_theme(s, &rec, &e.clone()));
        while let Some(p) = parent {
            if seen.iter().any(|x| JsObject::equals(x, &p)) {
                break;
            }
            seen.push(p.clone());
            out.push(p.clone().into());
            let ext = s.get(&p, "extends");
            parent = ext.as_object().and_then(|e| super::interception::input_of_theme(s, &rec, &e.clone()));
        }
        out
    };
    match load_theme(s, &file, vec![], Some(id), false) {
        Ok(loaded) => {
            let input: JsValue = super::interception::input_of_theme(s, &rec, &loaded.theme).map(JsValue::from).unwrap_or(JsValue::null());
            let chain = chain_of(s, &input);
            Some((input, Some(loaded.theme), None, chain))
        }
        Err(f) => {
            let given: Vec<JsValue> = (0..s.get(&inputs, "length").as_number().unwrap_or(0.0) as usize).map(|i| s.get(&inputs, &i.to_string())).collect();
            let named = given.iter().rev().find(|x| x.as_object().map(|o| s.get(&o.clone(), "name").as_string().map(|n| Some(n.to_std_string_lossy()) == name.map(String::from)).unwrap_or(false)).unwrap_or(false)).cloned();
            let input = named.or_else(|| given.last().cloned())?;
            let message = format!("Failed to load theme from {file}: {}", theme_load_reason(&f));
            let chain = chain_of(s, &input);
            Some((input, None, Some(message), chain))
        }
    }
}

/// The selected Core's own `defineTheme`, as a standalone build selects it.
pub fn core_define_theme(s: &mut LiveSession, cwd: &str, cli_root: &str) -> Option<JsObject> {
    let core = select_core(s, cwd, cli_root).ok()?;
    s.get(&core.ns, "defineTheme").as_object().map(|o| o.clone())
}

/// The settings module `loadThemeExport`'s `base` names: its file, its
/// export, and the specifiers a theme module imports it by.
pub struct ExportBase<'a> {
    pub file: &'a str,
    pub export_name: &'a str,
    pub specifiers: &'a [String],
}

/// `loadThemeExport(file, {cwd, base})`: the theme a standalone build of
/// the module reads and its export's name, and with `base` whether the
/// theme extends that module's export, by identity, anywhere up its
/// `extends` chain. Each a load's reason when the module does not load.
pub fn load_theme_export(s: &mut LiveSession, cwd: &str, cli_root: &str, file: &str, base: Option<&ExportBase>) -> Result<(JsObject, String, Option<bool>), String> {
    let core = select_core(s, cwd, cli_root).map_err(|e| e.message)?;
    let fail = |path: &str, f: LoadFailure| format!("Failed to load theme from {path}: {}", theme_load_reason(&f));
    let file = nodepath::resolve(cwd, &[file]);
    let loaded = load_theme(s, &file, vec![], None, false).map_err(|f| fail(&file, f))?;
    let Some(base) = base else { return Ok((loaded.theme, loaded.export_name, None)) };
    let log = s.new_array().as_object().map(|o| o.clone()).ok_or("loader setup failed")?;
    let real = s.get(&core.ns, "defineTheme").as_object().map(|o| o.clone()).ok_or("loader setup failed")?;
    let recorder = s.recorder(real, log.clone());
    let wrapper = s.spread_with(&core.ns, "defineTheme", recorder.into());
    let id = s.register_virtual(wrapper)?;
    let rec = FamilyLoad { virtual_id: id, log, prepared: None };
    let core_virtual = vec![("@astryxdesign/core/theme".to_string(), id)];
    let base_file = nodepath::resolve(cwd, &[base.file]);
    let shared = load_theme_picked(s, &base_file, vec![], core_virtual.clone(), false, Some(base.export_name), false).map_err(|f| fail(&base_file, f))?.theme;
    let module = boa_engine::object::ObjectInitializer::new(s.ctx()).build();
    let _ = module.set(boa_engine::JsString::from(base.export_name), JsValue::from(shared.clone()), false, s.ctx());
    let base_id = s.register_virtual(module)?;
    let mut virtuals = core_virtual;
    virtuals.extend(base.specifiers.iter().map(|sp| (sp.clone(), base_id)));
    let again = load_theme_picked(s, &file, vec![], virtuals, false, Some(&loaded.export_name), false).map_err(|f| fail(&file, f))?;
    // `recorder.parentOf(theme)`: the `extends` of the input that made it,
    // else its own `extends`.
    let parent_of = |s: &mut LiveSession, t: &JsObject| -> Option<JsObject> {
        let input = super::interception::input_of_theme(s, &rec, t);
        let holder = match input {
            Some(i) if i.has_property(boa_engine::JsString::from("extends"), s.ctx()).unwrap_or(false) => i,
            _ => t.clone(),
        };
        s.get(&holder, "extends").as_object().map(|o| o.clone())
    };
    let mut extends_base = false;
    let mut at = parent_of(s, &again.theme);
    let mut depth = 0;
    while let Some(t) = at {
        if depth >= 64 {
            break;
        }
        if JsObject::equals(&t, &shared) {
            extends_base = true;
            break;
        }
        at = parent_of(s, &t);
        depth += 1;
    }
    Ok((loaded.theme, loaded.export_name, Some(extends_base)))
}

/// `loadThemeInput(file, {cwd})` as `show --on` reads it: the theme a
/// module defines (loaded with the project's Core, as `theme build` loads
/// it), the inputs of the themes it extends (nearest first, as
/// `interception.inputOf` follows `extends`), and Core's theme namespace.
/// The error is the load's reason when the module gives no theme.
pub fn load_theme_input(s: &mut LiveSession, cwd: &str, cli_root: &str, file: &str) -> Result<(JsObject, Vec<JsObject>, JsObject), String> {
    let core = select_core(s, cwd, cli_root).map_err(|e| e.message)?;
    let log = s.new_array().as_object().map(|o| o.clone()).ok_or("loader setup failed")?;
    let real = s.get(&core.ns, "defineTheme").as_object().map(|o| o.clone()).ok_or("loader setup failed")?;
    let recorder = s.recorder(real, log.clone());
    let wrapper = s.spread_with(&core.ns, "defineTheme", recorder.into());
    let id = s.register_virtual(wrapper)?;
    let rec = FamilyLoad { virtual_id: id, log, prepared: None };
    let loaded = load_theme(s, file, vec![], Some(id), false).map_err(|f| theme_load_reason(&f))?;
    let mut chain: Vec<JsObject> = Vec::new();
    if let Some(input) = super::interception::input_of_theme(s, &rec, &loaded.theme) {
        let mut seen = vec![input.clone()];
        let mut parent = s.get(&input, "extends").as_object().and_then(|e| super::interception::input_of_theme(s, &rec, &e.clone()));
        while let Some(p) = parent {
            if seen.iter().any(|x| x == &p) {
                break;
            }
            seen.push(p.clone());
            chain.push(p.clone());
            parent = s.get(&p, "extends").as_object().and_then(|e| super::interception::input_of_theme(s, &rec, &e.clone()));
        }
    }
    Ok((loaded.theme, chain, core.ns))
}

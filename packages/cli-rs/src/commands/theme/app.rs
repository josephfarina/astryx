//! `theme add | remove | use | eject | list`: the app's themes.
//! Port of api/theme/_adapter.mjs (app half), api/theme/_app-provider.mjs,
//! api/theme/{add,remove,use,eject,list} and their printers in
//! clients/cli/commands/theme.mjs.

use super::discovery::{self, AvailableState, Skipped, Theme};
use super::imports;
use super::state::{self, Entry, ThemeState};
use crate::cli::command::{CmdResult, Invocation, Out, Suggestion};
use crate::cli::format::{self, code, record, section, text, Block, Field};
use crate::commands::template::{fsutil, ApiError};
use crate::json::{Map, Value};
use std::path::Path;

fn sv(s: &str) -> Value {
    Value::String(s.to_string())
}

/// `asThemeError` for a `ThemeStateError`.
fn theme_err(e: state::StateError) -> ApiError {
    let code = if e.0.starts_with("Refusing to replace") { "ERR_FILE_EXISTS" } else { "ERR_THEME_INVALID" };
    ApiError::with(&e.0, e.1, code)
}

fn fmt_at(cmd: &str, dir: &str) -> String {
    crate::cli::env::format_cli_command_at(Path::new(dir), cmd)
}

fn quote_arg(v: &str) -> String {
    crate::discovery::package_manager::quote_command_argument(v)
}

/// `themeInPackage(theme, name)`.
fn in_package(t: &Theme, package: Option<&str>) -> bool {
    package.map_or(true, |p| t.package == p || t.import_package() == p)
}

fn origin_reason(t: &Theme) -> String {
    t.origin_reason()
}

/// `brokenLocalThemeError(broken)`.
fn broken_local_error(b: &Skipped) -> ApiError {
    ApiError::with(
        &format!("Local theme \"{}\" in {} is broken: {}", b.slug, b.path, b.reason),
        vec![Suggestion::new(crate::cli::env::format_cli_command("theme list"), "the themes that load, and the broken folders it skips")],
        "ERR_THEME_INVALID",
    )
}

fn state_of(inv: &Invocation, cwd: &str, include_local: bool) -> AvailableState {
    discovery::available_state(&inv.cli_root, cwd, include_local)
}

/// `findTheme(slug, {cwd, package, includeLocal, command})`.
fn find_theme(inv: &Invocation, cwd: &str, slug: &str, package: Option<&str>, include_local: bool, command: &str) -> Result<Option<Theme>, ApiError> {
    if slug.is_empty() {
        return Ok(None);
    }
    let st = state_of(inv, cwd, include_local);
    let needle = slug.to_lowercase();
    let matches: Vec<&Theme> = st.themes.iter().filter(|t| t.slug.to_lowercase() == needle && in_package(t, package)).collect();
    let broken = st.skipped.iter().find(|b| b.slug.to_lowercase() == needle);
    if matches.is_empty() {
        if let Some(b) = broken {
            if package.map_or(true, |p| p == discovery::LOCAL_THEME_ROOT) {
                return Err(broken_local_error(b));
            }
        }
        if let Some(p) = package {
            if let Some((_, message)) = st.issues.iter().find(|(pkg, _)| pkg == p) {
                return Err(ApiError::new(&format!("Theme package \"{p}\" is installed but unavailable: {message}"), "ERR_THEME_INVALID"));
            }
        }
    }
    if matches.len() > 1 && package.is_none() {
        if let Some(l) = matches.iter().find(|t| t.source == "local") {
            return Ok(Some((*l).clone()));
        }
    }
    if matches.len() > 1 {
        return Err(ApiError::with(
            &format!("Theme \"{slug}\" is provided by more than one package. Select one with --package."),
            matches
                .iter()
                .map(|t| Suggestion::new(fmt_at(&format!("{command} {} --package {}", t.slug, quote_arg(&t.package)), cwd), origin_reason(t)))
                .collect(),
            "ERR_AMBIGUOUS_THEME",
        ));
    }
    Ok(matches.first().map(|t| (*t).clone()))
}

/// `themeCommandsFor(command, slug, available, cwd)`: the five nearest
/// themes, each as a runnable command.
fn theme_commands_for<'a>(command: &str, slug: &str, available: &'a [Theme], cwd: &str) -> Vec<(&'a Theme, String)> {
    let needle = slug.to_lowercase();
    let dist = |t: &Theme| crate::text::levenshtein::levenshtein_distance(&needle, &t.slug.to_lowercase());
    let mut sorted: Vec<&Theme> = available.iter().collect();
    sorted.sort_by(|a, b| dist(a).cmp(&dist(b)).then_with(|| discovery::compare_text(&a.slug, &b.slug)));
    sorted
        .into_iter()
        .take(5)
        .map(|t| {
            let shared = available.iter().filter(|o| o.slug == t.slug).count() > 1;
            let pkg = if shared { format!(" --package {}", quote_arg(&t.package)) } else { String::new() };
            (t, fmt_at(&format!("{command} {}{pkg}", t.slug), cwd))
        })
        .collect()
}

/// `unknownThemeSuggestions(slug, available, cwd, pkg)`.
fn unknown_theme_suggestions(slug: &str, available: &[Theme], cwd: &str, package: Option<&str>) -> Vec<Suggestion> {
    let needle = slug.to_lowercase();
    let themes: Vec<(Suggestion, usize)> = theme_commands_for("theme add", slug, available, cwd)
        .into_iter()
        .map(|(t, name)| {
            (Suggestion::new(name, origin_reason(t)), crate::text::levenshtein::levenshtein_distance(&needle, &t.slug.to_lowercase()))
        })
        .collect();
    let near = (slug.encode_utf16().count() / 3).clamp(1, 3);
    let mut out: Vec<Suggestion> = themes.iter().filter(|(_, d)| *d <= near).map(|(s, _)| s.clone()).collect();
    if package.is_none() {
        out.push(Suggestion::new(
            fmt_at("docs author-a-theme creating-a-custom-theme", cwd),
            format!("how a theme you wrote lives in {}/ so theme add finds it", discovery::LOCAL_THEME_ROOT),
        ));
    }
    out.extend(themes.iter().filter(|(_, d)| *d > near).map(|(s, _)| s.clone()));
    out
}

/// `readAppThemeState(cwd)`.
fn read_state(cwd: &str) -> Result<ThemeState, ApiError> {
    state::read(cwd).map_err(theme_err)
}

/// `notAddedError(slug, state)`.
fn not_added_error(inv: &Invocation, slug: &str, st: &ThemeState) -> ApiError {
    let found = match find_theme(inv, &st.project_dir, slug, None, true, "theme add") {
        Ok(m) => m,
        Err(e) if e.code == "ERR_AMBIGUOUS_THEME" => {
            return ApiError::with(
                &format!("Theme \"{slug}\" is not added, and more than one package provides it. Add it from one of them with --package first."),
                e.suggestions,
                "ERR_UNKNOWN_THEME",
            )
        }
        Err(e) => return e,
    };
    let list = fmt_at("theme list", &st.project_dir);
    let Some(m) = found else {
        return ApiError::with(
            &format!("Theme \"{slug}\" is not added, and no theme by that name is available. Run `{list}` for the themes you can add."),
            vec![Suggestion::new(list.clone(), "the themes you can add")],
            "ERR_UNKNOWN_THEME",
        );
    };
    let add = fmt_at(&format!("theme add {}", m.slug), &st.project_dir);
    ApiError::with(&format!("Theme \"{slug}\" is not added. Run `{add}` first."), vec![Suggestion::new(add.clone(), "add it to the app")], "ERR_UNKNOWN_THEME")
}

/// `resolveRecordedThemes(state, available)`.
fn resolve_recorded(
    themes: &indexmap::IndexMap<String, String>,
    project_dir: &str,
    available: &AvailableState,
) -> Result<Vec<Entry>, ApiError> {
    let mut counts: std::collections::HashMap<String, usize> = Default::default();
    for t in &available.themes {
        *counts.entry(t.import_package().to_string()).or_default() += 1;
    }
    let mut out = Vec::new();
    for (slug, owner) in themes {
        let theme = available.themes.iter().find(|c| &c.slug == slug && c.import_package() == owner);
        let broken = if state::is_local_owner(owner) { available.skipped.iter().find(|b| &b.slug == slug) } else { None };
        let Some(theme) = theme else {
            if let Some(b) = broken {
                return Err(broken_local_error(b));
            }
            let remove = fmt_at(&format!("theme remove {slug}"), project_dir);
            return Err(ApiError::with(
                &format!("Added theme \"{slug}\" from {owner} is unavailable. Reinstall the package or restore the local theme, or drop it with `{remove}`."),
                vec![Suggestion::new(remove.clone(), "drop it from the app")],
                "ERR_UNKNOWN_THEME",
            ));
        };
        let entry = imports::resolve_imports(theme, project_dir, *counts.get(owner).unwrap_or(&1))
            .map_err(|e| ApiError::with(&e.0, e.1, "ERR_THEME_INVALID"))?;
        out.push(entry);
    }
    Ok(out)
}

/// The `theme.app` receipt.
pub struct AppResult {
    pub package: Option<String>,
    pub data: Map<String, Value>,
}

impl AppResult {
    fn change(&self) -> &Map<String, Value> {
        static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
        self.data.get("change").and_then(|c| c.as_object()).unwrap_or_else(|| EMPTY.get_or_init(Map::new))
    }
    fn change_flag(&self, key: &str) -> bool {
        self.change().get(key) == Some(&Value::Bool(true))
    }
    fn change_str(&self, key: &str) -> String {
        self.change().get(key).and_then(|v| v.as_str()).unwrap_or("").to_string()
    }
}

/// `applyWrites([plan])` for one file.
fn apply_write(path: &str, contents: &str, create_only: bool, expected: Option<&[u8]>) -> Result<(), ApiError> {
    if let Err((_, m)) = crate::commands::template::mkdir_p(&fsutil::dirname(path)) {
        return Err(ApiError::new(&format!("Failed to write the generated theme module: {m}"), "ERR_WRITE_FAILED"));
    }
    let exists = Path::new(path).exists();
    if create_only && exists {
        return Err(ApiError::new(&format!("Refusing to overwrite existing file {path}."), "ERR_FILE_EXISTS"));
    }
    let original = if exists { std::fs::read(path).ok() } else { None };
    if let Some(e) = expected {
        if original.as_deref() != Some(e) {
            return Err(ApiError::new(
                &format!("Failed to write the generated theme module: File changed while preparing: {path}"),
                "ERR_WRITE_FAILED",
            ));
        }
    }
    std::fs::write(path, contents).map_err(|e| {
        ApiError::new(
            &format!("Failed to write the generated theme module: {}", crate::commands::template::node_err(&e, "open", path)),
            "ERR_WRITE_FAILED",
        )
    })
}

/// `isRecordedThemeGone(slug, owner, projectDir)`: a local theme whose folder
/// is gone, or a package the app neither declares nor resolves.
fn is_recorded_theme_gone(slug: &str, owner: &str, project_dir: &str) -> bool {
    if state::is_local_owner(owner) {
        return !Path::new(&fsutil::join(&fsutil::resolve(project_dir, owner), slug)).exists();
    }
    let declared = std::fs::read_to_string(fsutil::join(project_dir, "package.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .map_or(false, |pkg| {
            ["dependencies", "devDependencies", "peerDependencies", "optionalDependencies"]
                .iter()
                .any(|f| pkg.get(*f).and_then(|d| d.as_object()).map_or(false, |d| d.contains_key(owner)))
        });
    if declared {
        return false;
    }
    // A package whose exports hide package.json is still installed.
    match crate::js::resolve::resolve(&format!("{owner}/package.json"), &Path::new(project_dir).join("package.json"), crate::js::resolve::Mode::Cjs) {
        Ok(_) => false,
        Err(e) => e.code != "ERR_PACKAGE_PATH_NOT_EXPORTED",
    }
}

fn entry_json(e: &Entry) -> Value {
    let mut m = Map::new();
    m.insert("slug".into(), sv(&e.slug));
    m.insert("owner".into(), sv(&e.owner));
    m.insert("module".into(), sv(&e.module));
    m.insert("stylesheet".into(), sv(&e.stylesheet));
    if let Some(f) = &e.font_stylesheet {
        m.insert("fontStylesheet".into(), sv(f));
    }
    m.insert("source".into(), sv(&e.source));
    if let Some(mode) = &e.mode {
        m.insert("mode".into(), sv(mode));
    }
    Value::Object(m)
}

/// `writeThemeApp(state, themes, defaultSlug, action, slug, changed, available, notes)`.
#[allow(clippy::too_many_arguments)]
fn write_app(
    st: &ThemeState,
    themes: indexmap::IndexMap<String, String>,
    default: String,
    action: &str,
    slug: String,
    changed: bool,
    available: &AvailableState,
    mut notes: Vec<String>,
) -> Result<AppResult, ApiError> {
    // A recorded theme whose folder or package is gone is left out, and the
    // receipt says so; one that is only broken stays, and its refusal says
    // how to fix it.
    let mut kept = themes.clone();
    for (recorded, owner) in &themes {
        let available_here = available.themes.iter().any(|t| &t.slug == recorded && t.import_package() == owner);
        if *recorded == default || available_here || !is_recorded_theme_gone(recorded, owner, &st.project_dir) {
            continue;
        }
        kept.shift_remove(recorded);
        notes.push(format!(
            "Removed \"{recorded}\" from the app themes: {owner} no longer provides it. Restore it, then run `{}` to add it again.",
            fmt_at(&format!("theme add {recorded}"), &st.project_dir)
        ));
    }
    let themes = kept;
    let resolved = resolve_recorded(&themes, &st.project_dir, available)?;
    let plan = state::plan_app_write(&st.project_dir, &themes, &default, resolved).map_err(theme_err)?;
    apply_write(&plan.module.file, &plan.contents, plan.module.expected_original.is_none(), plan.module.expected_original.as_deref())?;
    let added = if action == "add" { plan.entries.iter().find(|e| e.slug == slug) } else { None };
    let mut change = Map::new();
    change.insert("action".into(), sv(action));
    change.insert("slug".into(), sv(&slug));
    change.insert("changed".into(), Value::Bool(changed));
    change.insert("firstAdd".into(), Value::Bool(action == "add" && !st.configured));
    let before = String::from_utf8_lossy(plan.module.expected_original.as_deref().unwrap_or_default()).into_owned();
    if st.configured && state::exports_theme_modes(&plan.contents) && !state::exports_theme_modes(&before) {
        change.insert("wireModes".into(), Value::Bool(true));
    }
    let mut d = Map::new();
    d.insert("themes".into(), Value::Array(plan.entries.iter().map(entry_json).collect()));
    d.insert("default".into(), sv(&default));
    d.insert("modulePath".into(), sv(&plan.module.path));
    d.insert("change".into(), Value::Object(change));
    if !notes.is_empty() {
        d.insert("notes".into(), Value::Array(notes.iter().map(|n| sv(n)).collect()));
    }
    Ok(AppResult { package: added.filter(|a| a.source != "local").map(|a| a.owner.clone()), data: d })
}

pub fn add_api(inv: &Invocation, slug: &str, package: Option<&str>) -> Result<AppResult, ApiError> {
    let cwd = fsutil::path_str(&inv.cwd);
    let r = if super::shared::is_shared_theme_source(slug) {
        super::shared::add_shared(slug, &cwd, package)?
    } else {
        add_to_app(inv, &cwd, slug, package)?
    };
    Ok(with_app_provider(inv, r, &cwd))
}

/// `addThemeToAppLocked(slug, cwd, options)`.
fn add_to_app(inv: &Invocation, cwd: &str, slug: &str, package: Option<&str>) -> Result<AppResult, ApiError> {
    let Some(m) = find_theme(inv, cwd, slug, package, true, "theme add")? else {
        let available = state_of(inv, cwd, true);
        let pkg = package.filter(|p| !p.is_empty());
        return Err(ApiError::with(
            &format!(
                "Unknown theme \"{slug}\"{}.{}",
                pkg.map(|p| format!(" in package \"{p}\"")).unwrap_or_default(),
                if pkg.is_some() {
                    String::new()
                } else {
                    format!(" A theme you wrote is added by name from {}/<slug>/, where a theme source sits beside a same-stem .doc.mjs descriptor; a theme you built elsewhere needs no add: import its built module and stylesheet in your app, as theme build prints with --detail full.", discovery::LOCAL_THEME_ROOT)
                }
            ),
            unknown_theme_suggestions(slug, &available.themes, cwd, pkg),
            "ERR_UNKNOWN_THEME",
        ));
    };
    let st = read_state(cwd)?;
    let available = state_of(inv, &st.project_dir, true);
    let owner = m.import_package().to_string();
    let local_tag = if m.source == "local" { " (local theme)" } else { "" };
    let mut notes = Vec::new();
    let previous = st.themes.get(&m.slug).cloned();
    if let Some(p) = previous.as_ref().filter(|p| **p != owner) {
        notes.push(format!("\"{}\" now comes from {owner}{local_tag}, replacing {p}.", m.slug));
    }
    if package.is_none() {
        for other in available.themes.iter().filter(|t| t.slug == m.slug && t.import_package() != owner) {
            notes.push(format!(
                "Chose {owner}{local_tag} for \"{}\". To use the one from {} instead: `{}`.",
                m.slug,
                other.package,
                fmt_at(&format!("theme add {} --package {}", m.slug, other.package), &st.project_dir)
            ));
        }
    }
    let mut themes = st.themes.clone();
    themes.insert(m.slug.clone(), owner.clone());
    let changed = previous.as_deref() != Some(owner.as_str());
    let default = match (&st.default_slug, st.configured) {
        (Some(d), true) => d.clone(),
        _ => m.slug.clone(),
    };
    write_app(&st, themes, default, "add", m.slug.clone(), changed, &available, notes)
}

/// `recordedThemeSlug(state, slug)`.
fn recorded_slug(st: &ThemeState, slug: &str) -> Option<String> {
    let n = slug.to_lowercase();
    st.themes.keys().find(|k| k.to_lowercase() == n).cloned()
}

pub fn remove_api(inv: &Invocation, slug: &str) -> Result<AppResult, ApiError> {
    let cwd = fsutil::path_str(&inv.cwd);
    let r = remove_from_app(inv, &cwd, slug)?;
    Ok(with_app_provider(inv, r, &cwd))
}

/// `removeThemeFromAppLocked(slug, cwd)`.
fn remove_from_app(inv: &Invocation, cwd: &str, slug: &str) -> Result<AppResult, ApiError> {
    let st = read_state(cwd)?;
    let Some(rec) = recorded_slug(&st, slug).filter(|_| st.configured) else {
        return Err(not_added_error(inv, slug, &st));
    };
    if st.default_slug.as_deref() == Some(rec.as_str()) {
        let others: Vec<&String> = st.themes.keys().filter(|o| **o != rec).collect();
        if others.is_empty() {
            return remove_last_theme(inv, &st, &rec);
        }
        let uses: Vec<Suggestion> = others
            .iter()
            .take(3)
            .map(|o| Suggestion::new(fmt_at(&format!("theme use {o}"), &st.project_dir), format!("make {o} the default")))
            .collect();
        return Err(ApiError::with(
            &format!("Theme \"{rec}\" is the default. Run `{}` before removing it.", uses[0].name),
            uses,
            "ERR_THEME_INVALID",
        ));
    }
    let mut themes = st.themes.clone();
    themes.shift_remove(&rec);
    let Some(default) = st.default_slug.clone() else {
        let first = themes.keys().next().cloned().unwrap_or_else(|| rec.clone());
        let usecmd = fmt_at(&format!("theme use {first}"), &st.project_dir);
        return Err(ApiError::with(
            &format!("The generated theme module has no default theme. Run `{usecmd}` first."),
            vec![Suggestion::new(usecmd.clone(), "choose a default")],
            "ERR_THEME_INVALID",
        ));
    };
    let available = state_of(inv, &st.project_dir, true);
    write_app(&st, themes, default, "remove", rec, true, &available, Vec::new())
}

/// `isUneditedModule(state, source)`.
fn is_unedited_module(inv: &Invocation, st: &ThemeState, source: &str) -> bool {
    let available = state_of(inv, &st.project_dir, true);
    let Ok(resolved) = resolve_recorded(&st.themes, &st.project_dir, &available) else {
        return state::is_unedited_theme_module(source, st.module.typescript);
    };
    state::plan_app_write(&st.project_dir, &st.themes, st.default_slug.as_deref().unwrap_or(""), resolved).map_or(false, |p| p.contents == source)
}

/// `removeLastTheme(state, slug)`: deletes the generated module, the app's
/// whole theme record, unless it has changes the CLI did not write.
fn remove_last_theme(inv: &Invocation, st: &ThemeState, slug: &str) -> Result<AppResult, ApiError> {
    let module = state::resolve_module(&st.project_dir, true).map_err(theme_err)?;
    let original = module.expected_original.clone();
    let source = String::from_utf8_lossy(original.as_deref().unwrap_or_default()).into_owned();
    if original.is_none() || !is_unedited_module(inv, st, &source) {
        let usecmd = fmt_at(&format!("theme use {slug}"), &st.project_dir);
        let rewritable = original.is_some() && state::is_unedited_theme_module(&source, module.typescript);
        let message = if rewritable {
            format!("Theme \"{slug}\" is the only added theme, and {} differs from what the CLI writes for it now, as after a theme package upgrade, so the CLI leaves it. Run `{usecmd}` to rewrite it, then remove the theme again.", module.path)
        } else {
            format!("Theme \"{slug}\" is the only added theme, and {0} has changes the CLI did not write, so the CLI leaves it. To stop using app themes, delete {0} and remove its import and the Theme wrapper from the app root.", module.path)
        };
        let suggestions = if rewritable { vec![Suggestion::new(usecmd.clone(), "rewrite the module, then remove the theme")] } else { Vec::new() };
        return Err(ApiError::with(&message, suggestions, "ERR_THEME_INVALID"));
    }
    let delete = || -> Result<(), String> {
        let meta = std::fs::symlink_metadata(&module.file).map_err(|e| crate::commands::template::node_err(&e, "lstat", &module.file))?;
        if meta.file_type().is_symlink() {
            return Err(format!("{} is a symlink", module.path));
        }
        let now = std::fs::read(&module.file).map_err(|e| crate::commands::template::node_err(&e, "open", &module.file))?;
        if Some(&now) != original.as_ref() {
            return Err(format!("{} changed while the command ran", module.path));
        }
        std::fs::remove_file(&module.file).map_err(|e| crate::commands::template::node_err(&e, "unlink", &module.file))
    };
    if let Err(m) = delete() {
        return Err(ApiError::new(&format!("Failed to delete the generated theme module: {m}"), "ERR_WRITE_FAILED"));
    }
    let mut change = Map::new();
    change.insert("action".into(), sv("remove"));
    change.insert("slug".into(), sv(slug));
    change.insert("changed".into(), Value::Bool(true));
    change.insert("firstAdd".into(), Value::Bool(false));
    change.insert("moduleRemoved".into(), Value::Bool(true));
    if state::exports_theme_modes(&source) {
        change.insert("themeModes".into(), Value::Bool(true));
    }
    let mut d = Map::new();
    d.insert("themes".into(), Value::Array(Vec::new()));
    d.insert("default".into(), sv(""));
    d.insert("modulePath".into(), sv(&module.path));
    d.insert("change".into(), Value::Object(change));
    Ok(AppResult { package: None, data: d })
}

pub fn use_api(inv: &Invocation, slug: &str) -> Result<AppResult, ApiError> {
    let cwd = fsutil::path_str(&inv.cwd);
    let st = read_state(&cwd)?;
    let Some(rec) = recorded_slug(&st, slug).filter(|_| st.configured) else {
        return Err(not_added_error(inv, slug, &st));
    };
    let available = state_of(inv, &st.project_dir, true);
    let changed = st.default_slug.as_deref() != Some(rec.as_str());
    write_app(&st, st.themes.clone(), rec.clone(), "use", rec, changed, &available, Vec::new())
}

/// One provider a package wires its themes with (`AppProvider`).
#[derive(Clone)]
pub struct Provider {
    pub export: String,
    pub from: String,
    pub theme_prop: Option<String>,
    pub mode_prop: Option<String>,
    pub owner: String,
}

impl Provider {
    fn json(&self, with_mode: bool) -> Value {
        let mut m = Map::new();
        m.insert("export".into(), sv(&self.export));
        m.insert("from".into(), sv(&self.from));
        if let Some(t) = &self.theme_prop {
            m.insert("themeProp".into(), sv(t));
        }
        if with_mode {
            if let Some(p) = &self.mode_prop {
                m.insert("modeProp".into(), sv(p));
            }
        }
        Value::Object(m)
    }
}

/// `providersOf(themes)`: each distinct provider, and the one that takes the
/// theme when it is the only one.
pub fn providers_of(themes: &[Theme]) -> (Vec<Provider>, Option<Provider>) {
    let mut found: Vec<(String, Provider)> = Vec::new();
    for t in themes {
        let Some(p) = t.provider.as_ref().and_then(|p| p.as_object()) else { continue };
        let get = |k: &str| p.get(k).map(|v| crate::discovery::paths::js_string(Some(v)));
        let truthy = |k: &str| p.get(k).map_or(false, |v| !matches!(v, Value::Null | Value::Bool(false)) && v.as_str() != Some(""));
        let export = get("export").unwrap_or_default();
        let from = get("from").unwrap_or_default();
        let theme_prop = if truthy("themeProp") { get("themeProp") } else { None };
        let mode_prop = if theme_prop.is_some() && truthy("modeProp") { get("modeProp") } else { None };
        let provider = Provider { export: export.clone(), from: from.clone(), theme_prop, mode_prop, owner: t.package.clone() };
        let key = format!("{export}\0{from}");
        match found.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = provider,
            None => found.push((key, provider)),
        }
    }
    let found: Vec<Provider> = found.into_iter().map(|(_, p)| p).collect();
    let taking = if found.len() == 1 && found[0].theme_prop.is_some() { Some(found[0].clone()) } else { None };
    (found, taking)
}

/// `providerLine(provider, oneMode)`.
pub fn provider_line(p: &Provider, one_mode: bool) -> String {
    let mode = match (&p.mode_prop, one_mode) {
        (Some(m), true) => format!(" {m}={{themeModes[defaultThemeSlug]}}"),
        _ => String::new(),
    };
    format!("<{} {}={{themes[defaultThemeSlug]}}{mode}>", p.export, p.theme_prop.as_deref().unwrap_or("undefined"))
}

/// `withAppProvider(result, cwd)`: the wiring of a provider the app may
/// already get its theme from.
fn with_app_provider(inv: &Invocation, mut r: AppResult, cwd: &str) -> AppResult {
    let kind = if r.change_flag("moduleRemoved") {
        "removed"
    } else if r.change_flag("firstAdd") {
        "first"
    } else if r.change_flag("wireModes") {
        "modes"
    } else {
        return r;
    };
    let (found, taking) = providers_of(&state_of(inv, cwd, true).themes);
    if found.is_empty() || (kind != "first" && taking.is_none()) {
        return r;
    }
    let one_mode = match kind {
        "modes" => true,
        "removed" => r.change_flag("themeModes"),
        _ => r.data.get("themes").and_then(|t| t.as_array()).map_or(false, |a| a.iter().any(|t| t.get("mode").is_some())),
    };
    let mode_prop = if one_mode { taking.as_ref().and_then(|t| t.mode_prop.clone()) } else { None };
    let line = taking.as_ref().map(|t| provider_line(t, one_mode));
    let name = taking.as_ref().map(|t| t.export.clone()).unwrap_or_else(|| "undefined".into());
    let wire = match kind {
        "first" => {
            let named = found
                .iter()
                .map(|p| {
                    let mut props = Vec::new();
                    if let Some(t) = &p.theme_prop {
                        props.push(format!("the theme as {t}"));
                    }
                    if let Some(m) = &p.mode_prop {
                        props.push(format!("the mode as {m}"));
                    }
                    let takes = if props.is_empty() { String::new() } else { format!("; it takes {}", props.join(" and ")) };
                    format!("{} (from {}, declared by {}{takes})", p.export, p.from, p.owner)
                })
                .collect::<Vec<_>>()
                .join(" or ");
            let from = format!("This app may already get its theme from {named}.");
            if taking.is_some() {
                format!("{from} Pass this theme to it in the app root:")
            } else {
                let mut parts = vec![from];
                parts.extend(found.iter().map(|p| {
                    format!(
                        "Replacing {} applies this theme everywhere but also drops anything else it sets up; a Theme inside it themes only what it wraps.",
                        p.export
                    )
                }));
                parts.join(" ")
            }
        }
        "modes" => match &mode_prop {
            Some(_) => format!("The theme module now exports themeModes. Pass the selected theme's mode to {name} in the app root:"),
            None => {
                let t = taking.as_ref().unwrap();
                format!(
                    "The theme module now exports themeModes; {name} (from {}), which takes the theme as {}, takes no mode, so its wiring stays as it is.",
                    t.from,
                    t.theme_prop.as_deref().unwrap_or("undefined")
                )
            }
        },
        _ => format!(
            "Undo its wiring in the app root: delete the module's import and the props that pass its theme to {name}, and keep {name}, which may set up more than the theme:"
        ),
    };
    let mut ap = Map::new();
    ap.insert("wiredBy".into(), Value::Array(found.iter().map(|p| p.json(kind == "first" || mode_prop.is_some())).collect()));
    ap.insert("wire".into(), sv(&wire));
    if let (Some(t), Some(l)) = (&taking, &line) {
        if kind != "modes" || mode_prop.is_some() {
            ap.insert("themeProp".into(), sv(t.theme_prop.as_deref().unwrap_or("undefined")));
            ap.insert("line".into(), sv(l));
        }
    }
    r.data.insert("appProvider".into(), Value::Object(ap));
    r
}

fn f(s: &str) -> Field {
    Field::from(s)
}

fn field_of(v: Option<&Value>) -> Field {
    match v {
        None => Field::from(None::<String>),
        Some(Value::String(s)) => Field::from(s.as_str()),
        Some(Value::Bool(b)) => f(if *b { "true" } else { "false" }),
        Some(other) => f(&crate::discovery::paths::js_string(Some(other))),
    }
}

/// `printThemeApp(result)`.
fn print_app(out: &mut Out, r: &AppResult, cwd: &Path) {
    let d = &r.data;
    let slug = r.change_str("slug");
    if let Some(p) = &r.package {
        out.emit(&[record(&[("package".into(), f(p))])]);
    }
    if r.change_str("action") == "use" {
        out.emit(&[text(&if r.change_flag("changed") {
            format!("[ok] {slug} is now the app's default theme: themes[defaultThemeSlug] is {slug}.")
        } else {
            format!("[ok] {slug} was already the app's default theme; nothing changed.")
        })]);
    }
    let themes: Vec<&Map<String, Value>> = d.get("themes").and_then(|t| t.as_array()).map(|a| a.iter().filter_map(|t| t.as_object()).collect()).unwrap_or_default();
    let rows: Vec<format::Fields> = themes
        .iter()
        .map(|t| {
            ["slug", "owner", "module", "stylesheet", "fontStylesheet", "source", "mode"].iter().map(|k| (k.to_string(), field_of(t.get(*k)))).collect()
        })
        .collect();
    let change = r.change();
    let mut summary: format::Fields = vec![
        ("default".into(), field_of(d.get("default"))),
        ("modulePath".into(), field_of(d.get("modulePath"))),
        ("action".into(), field_of(change.get("action"))),
        ("slug".into(), field_of(change.get("slug"))),
        ("changed".into(), field_of(change.get("changed"))),
        ("firstAdd".into(), field_of(change.get("firstAdd"))),
    ];
    for k in ["wireModes", "moduleRemoved", "themeModes"] {
        summary.push((k.into(), if r.change_flag(k) { f("true") } else { Field::from(None::<String>) }));
    }
    out.emit(&[section("App themes", Some(&format!("{} added", themes.len()))), format::records(&rows), format::records(&[summary])]);
    for note in d.get("notes").and_then(|n| n.as_array()).into_iter().flatten() {
        out.emit(&[text(&format!("[note] {}", note.as_str().unwrap_or("")))]);
    }
    let module_path = d.get("modulePath").and_then(|v| v.as_str()).unwrap_or("");
    let base = fsutil::basename(module_path);
    let ext = fsutil::extname(&base);
    let stem = &base[..base.len() - ext.len()];
    let ap = d.get("appProvider").and_then(|a| a.as_object());
    let ap_str = |k: &str| ap.and_then(|a| a.get(k)).and_then(|v| v.as_str()).map(String::from);
    let wired_by: Vec<&Map<String, Value>> = ap.and_then(|a| a.get("wiredBy")).and_then(|w| w.as_array()).map(|a| a.iter().filter_map(|v| v.as_object()).collect()).unwrap_or_default();
    let provider = if ap_str("line").is_some() && wired_by.len() == 1 { Some(wired_by[0]) } else { None };
    let pstr = |k: &str| provider.and_then(|p| p.get(k)).and_then(|v| v.as_str()).unwrap_or("undefined").to_string();
    let provider_code = || {
        let line = ap_str("line").unwrap_or_else(|| "undefined".into());
        let modes = regress::Regex::new(r"\bthemeModes\[").unwrap().find(&line).is_some();
        code(&format!(
            "import {{{}}} from '{}';\nimport {{themes, defaultThemeSlug{}}} from './{stem}';\n\n{line}\n  <App />\n</{}>",
            pstr("export"),
            pstr("from"),
            if modes { ", themeModes" } else { "" },
            pstr("export")
        ))
    };
    let wire = ap_str("wire").unwrap_or_default();
    if r.change_flag("moduleRemoved") {
        if ap.is_some() && provider.is_some() {
            out.emit(&[text(&format!("Removed {slug}, the only added theme, and deleted {module_path}. {wire}")), provider_code()]);
            return;
        }
        let tm = r.change_flag("themeModes");
        out.emit(&[
            text(&format!("Removed {slug}, the only added theme, and deleted {module_path}. Undo its wiring in the app root: delete the module's import (and the Theme import when nothing else uses Theme), and keep only the children of the Theme wrapper:")),
            code(&format!(
                "import {{Theme}} from '@astryxdesign/core/theme';\nimport {{themes, defaultThemeSlug{}}} from './{stem}';\n\n<Theme theme={{themes[defaultThemeSlug]}}{}>\n  <App />\n</Theme>",
                if tm { ", themeModes" } else { "" },
                if tm { " mode={themeModes[defaultThemeSlug] ?? 'system'}" } else { "" }
            )),
        ]);
        return;
    }
    if !r.change_flag("firstAdd") {
        if r.change_flag("wireModes") {
            if ap.is_some() {
                let mut blocks = vec![text(&wire)];
                if provider.is_some() {
                    blocks.push(provider_code());
                }
                out.emit(&blocks);
                return;
            }
            out.emit(&[
                text("The theme module now exports themeModes. Pass the selected theme's mode to Theme in the app root:"),
                code(&format!(
                    "import {{Theme}} from '@astryxdesign/core/theme';\nimport {{themes, defaultThemeSlug, themeModes}} from './{stem}';\n\n<Theme theme={{themes[defaultThemeSlug]}} mode={{themeModes[defaultThemeSlug] ?? 'system'}}>\n  <App />\n</Theme>"
                )),
            ]);
        }
        return;
    }
    let modes = themes.iter().any(|t| t.get("mode").is_some());
    if ap.is_some() && provider.is_some() {
        out.emit(&[text(&wire), provider_code()]);
        return;
    }
    let mut blocks = Vec::new();
    if ap.is_some() {
        blocks.push(text(&wire));
    }
    blocks.push(text("Wire the generated module once in the app root:"));
    blocks.push(code(&format!(
        "import {{Theme}} from '@astryxdesign/core/theme';\nimport {{themes, defaultThemeSlug{}}} from './{stem}';\n\n<Theme theme={{themes[defaultThemeSlug]}}{}>\n  <App />\n</Theme>",
        if modes { ", themeModes" } else { "" },
        if modes { " mode={themeModes[defaultThemeSlug] ?? 'system'}" } else { "" }
    )));
    out.emit(&blocks);
    let _ = cwd;
}

fn fail(inv: &Invocation, out: &mut Out, e: ApiError) -> CmdResult {
    super::fail(inv, out, e)
}

/// `themeError(err, words, fallback)`: a refusal that names no command gets
/// the fallback.
fn fail_with(inv: &Invocation, out: &mut Out, mut e: ApiError, fallback: Vec<Suggestion>) -> CmdResult {
    if e.suggestions.is_empty() {
        e.suggestions = fallback;
    }
    super::fail(inv, out, e)
}

/// `themeCommand(words, sub, [], reason)`.
fn theme_command(inv: &Invocation, sub: &str, reason: &str) -> Suggestion {
    super::words::theme_command(inv, sub, &[], reason)
}

fn finish_app(inv: &Invocation, out: &mut Out, r: Result<AppResult, ApiError>, fallback_reason: &str) -> CmdResult {
    let r = match r {
        Ok(r) => r,
        Err(e) => return fail_with(inv, out, e, vec![theme_command(inv, "list", fallback_reason)]),
    };
    super::warn_theme_integration_issues(inv, out);
    // `inGroupNotes(result, words)`: the notes in the words of the group.
    let mut r = r;
    let words = super::words::words_of(inv);
    if let Some(Value::Array(notes)) = r.data.get_mut("notes") {
        for n in notes.iter_mut() {
            if let Value::String(t) = n {
                *t = super::words::in_group_words(t, words, &inv.argv);
            }
        }
    }
    if inv.json() {
        out.json_out("theme.app", r.package.as_deref().map(sv), Value::Object(r.data.clone()), None);
    } else {
        print_app(out, &r, &inv.cwd);
    }
    Ok(())
}

pub fn remove_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let slug = inv.arg(0).unwrap_or("").to_string();
    finish_app(inv, out, remove_api(inv, &slug), "the themes this app has added")
}

pub fn use_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let slug = inv.arg(0).unwrap_or("").to_string();
    finish_app(inv, out, use_api(inv, &slug), "the themes this app has added")
}

pub fn add_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let slug = inv.arg(0).map(String::from);
    let package = inv.opt_str("package").map(String::from);
    if inv.flag("list") || slug.as_deref().map_or(true, |s| s.is_empty()) {
        let cwd = fsutil::path_str(&inv.cwd);
        let themes: Vec<Theme> = discovery::available(&inv.cli_root, &cwd, false)
            .into_iter()
            .filter(|t| package.as_deref().map_or(true, |p| t.package == p || t.import_package() == p))
            .collect();
        super::warn_theme_integration_issues(inv, out);
        if inv.json() {
            let data: Vec<Value> = themes
                .iter()
                .map(|t| {
                    let mut m = Map::new();
                    m.insert("slug".into(), sv(&t.slug));
                    m.insert("displayName".into(), sv(&t.display_name));
                    m.insert("description".into(), sv(&t.description));
                    m.insert("maintained".into(), Value::Bool(t.maintained));
                    m.insert("package".into(), sv(&t.package));
                    Value::Object(m)
                })
                .collect();
            out.json_out("theme.list", None, Value::Array(data), None);
            return Ok(());
        }
        let run = crate::cli::env::cli_invocation(&inv.cwd);
        let more = text(&format!("More themes in packages you could add: {run} discover theme"));
        if themes.is_empty() {
            out.emit(&[text("No themes are available in this project."), more]);
            return Ok(());
        }
        let items: Vec<String> = themes
            .iter()
            .map(|t| {
                let head = format!("{} ({}, {})", t.slug, if t.maintained { "maintained" } else { "example" }, t.package);
                if t.description.is_empty() { head } else { format!("{head}\n{}", t.description) }
            })
            .collect();
        out.emit(&[section("Themes", None), list_block(&themes), text(&next_steps(inv, &run)), more]);
        let _ = items;
        return Ok(());
    }
    let slug = slug.unwrap_or_default();
    finish_app(inv, out, add_api(inv, &slug, package.as_deref()), "the themes you can add")
}


/// `list([...])` with `[head, description]` items, as printThemeAddList builds them.
fn list_block(themes: &[Theme]) -> Block {
    let items: Vec<Vec<String>> = themes
        .iter()
        .map(|t| {
            let head = format!("{} ({}, {})", t.slug, if t.maintained { "maintained" } else { "example" }, t.package);
            if t.description.is_empty() { vec![head] } else { vec![head, t.description.clone()] }
        })
        .collect();
    let hang = " ".repeat(crate::cli::format::BULLET.chars().count() + 1);
    let rendered: Vec<String> = items
        .iter()
        .map(|lines| {
            let mut v = vec![format!("{} {}", crate::cli::format::BULLET, lines[0])];
            v.extend(lines[1..].iter().map(|l| format!("{hang}{l}")));
            v.join("\n")
        })
        .collect();
    let multiline = rendered.iter().any(|r| r.contains('\n'));
    Block(crate::cli::format::to_ascii(&rendered.join(if multiline { "\n\n" } else { "\n" })))
}

fn next_steps(inv: &Invocation, run: &str) -> String {
    let group = super::words::words_of(inv).group;
    let fork = format!("Fork source: {run} {group} eject <slug> [target-path]");
    if crate::discovery::release::is_outside_project(&fsutil::path_str(&inv.cwd)) {
        fork
    } else {
        format!("Import one: {run} {group} add <slug> [--package <package>]\n{fork}")
    }
}

pub fn list_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let cwd = fsutil::path_str(&inv.cwd);
    let package = inv.opt_str("package").map(String::from);
    // readThemeListState
    let st = match state::find_theme_project(&cwd) {
        Err(_) => None,
        Ok(_) => match state::read(&cwd) {
            Ok(s) => Some(s),
            Err(e) => return fail(inv, out, theme_err(e)),
        },
    };
    let project_dir = st.as_ref().map(|s| s.project_dir.clone()).unwrap_or_else(|| fsutil::normalize(&cwd));
    let listed = discovery::available_state(&inv.cli_root, &cwd, true);
    let skipped = if package.is_none() { listed.skipped.clone() } else { Vec::new() };
    let rows: Vec<(Theme, bool, bool)> = listed
        .themes
        .into_iter()
        .filter(|t| package.as_deref().map_or(true, |p| t.package == p || t.import_package() == p))
        .map(|t| {
            let added = st.as_ref().map_or(false, |s| s.themes.get(&t.slug).map(|o| o.as_str()) == Some(t.import_package()));
            let default = added && st.as_ref().and_then(|s| s.default_slug.as_deref()) == Some(t.slug.as_str());
            (t, added, default)
        })
        .collect();
    let copies = if package.is_none() { discovery::unmigrated_copies(&project_dir) } else { vec![] };
    let upgrade = format!("{} upgrade --from 0.6.4 --path . --apply", crate::cli::env::cli_invocation(Path::new(&project_dir)));
    super::warn_theme_integration_issues(inv, out);
    if inv.json() {
        let data: Vec<Value> = rows
            .iter()
            .map(|(t, a, d)| {
                let mut m = Map::new();
                m.insert("slug".into(), sv(&t.slug));
                m.insert("displayName".into(), sv(&t.display_name));
                m.insert("description".into(), sv(&t.description));
                m.insert("maintained".into(), Value::Bool(t.maintained));
                m.insert("package".into(), sv(&t.package));
                m.insert("added".into(), Value::Bool(*a));
                m.insert("default".into(), Value::Bool(*d));
                m.insert("source".into(), sv(&t.source));
                if let Some(p) = t.provider.as_ref().and_then(|p| p.as_object()) {
                    let mut w = Map::new();
                    w.insert("export".into(), p.get("export").cloned().unwrap_or(Value::Null));
                    w.insert("from".into(), p.get("from").cloned().unwrap_or(Value::Null));
                    m.insert("wiredBy".into(), Value::Object(w));
                }
                m.insert("owner".into(), sv(t.import_package()));
                m.insert("installed".into(), Value::Bool(super::imports::theme_owner_installed(t, &project_dir)));
                Value::Object(m)
            })
            .collect();
        let meta = if copies.is_empty() && skipped.is_empty() {
            None
        } else {
            let mut mm = Map::new();
            mm.insert(
                "unmigratedCopies".into(),
                Value::Array(
                    copies
                        .iter()
                        .map(|(slug, p, src, desc)| {
                            let mut m = Map::new();
                            m.insert("slug".into(), sv(slug));
                            m.insert("path".into(), sv(p));
                            m.insert("source".into(), sv(src));
                            m.insert("descriptor".into(), sv(desc));
                            m.insert("upgradeCommand".into(), sv(&upgrade));
                            Value::Object(m)
                        })
                        .collect(),
                ),
            );
            if !skipped.is_empty() {
                mm.insert("skippedThemes".into(), Value::Array(skipped.iter().map(skipped_json).collect()));
            }
            Some(mm)
        };
        out.json_out("theme.list", None, Value::Array(data), meta);
        return Ok(());
    }
    let run = crate::cli::env::cli_invocation(&inv.cwd);
    let more = text(&format!("More themes in packages you could add: {run} discover theme"));
    if rows.is_empty() {
        out.emit(&[text("No themes are available in this project."), more]);
    } else {
        let yn = |b: bool| f(if b { "yes" } else { "no" });
        let recs: Vec<format::Fields> = rows
            .iter()
            .map(|(t, a, d)| {
                vec![
                    ("slug".into(), f(&t.slug)),
                    ("displayName".into(), f(&t.display_name)),
                    ("description".into(), f(&t.description)),
                    ("maintained".into(), yn(t.maintained)),
                    ("package".into(), f(&t.package)),
                    ("source".into(), f(&t.source)),
                    ("owner".into(), f(t.import_package())),
                    ("installed".into(), yn(super::imports::theme_owner_installed(t, &project_dir))),
                    ("wiredBy".into(), wired_by_line(t, &run)),
                    ("added".into(), yn(*a)),
                    ("default".into(), yn(*d)),
                ]
            })
            .collect();
        out.emit(&[
            section("Themes", Some(&format!("{} available", rows.len()))),
            format::records(&recs),
            text(&next_steps(inv, &run)),
            more,
        ]);
    }
    if !copies.is_empty() {
        let recs: Vec<format::Fields> = copies
            .iter()
            .map(|(slug, p, src, desc)| {
                vec![("slug".into(), f(slug)), ("path".into(), f(p)), ("source".into(), f(src)), ("descriptor".into(), f(desc))]
            })
            .collect();
        out.emit(&[
            section("Unmigrated theme copies", Some(&format!("{} not listed as themes", copies.len()))),
            format::records(&recs),
            text(&format!("Migrate them: {upgrade}")),
        ]);
    }
    if !skipped.is_empty() {
        let recs: Vec<format::Fields> =
            skipped.iter().map(|b| vec![("slug".into(), f(&b.slug)), ("path".into(), f(&b.path)), ("reason".into(), f(&b.reason))]).collect();
        out.emit(&[section("Skipped local themes", Some(&format!("{} broken, not listed", skipped.len()))), format::records(&recs)]);
    }
    Ok(())
}

fn skipped_json(b: &Skipped) -> Value {
    let mut m = Map::new();
    m.insert("slug".into(), sv(&b.slug));
    m.insert("path".into(), sv(&b.path));
    m.insert("reason".into(), sv(&b.reason));
    Value::Object(m)
}

/// `wiredByLine(theme)`: the provider a theme's package wires it with.
fn wired_by_line(t: &Theme, run: &str) -> Field {
    let Some(p) = t.provider.as_ref().and_then(|p| p.as_object()) else { return Field::from(None::<String>) };
    let get = |k: &str| crate::discovery::paths::js_string(p.get(k));
    f(&format!("wired by {} from {} when the app renders it; `{run} doctor` checks where", get("export"), get("from")))
}

/// `findTheme`, for the other theme commands.
pub(crate) fn find_theme_for(inv: &Invocation, cwd: &str, slug: &str, package: Option<&str>, include_local: bool, command: &str) -> Result<Option<Theme>, ApiError> {
    find_theme(inv, cwd, slug, package, include_local, command)
}

/// `themeCommandsFor`, for the other theme commands.
pub(crate) fn theme_commands<'a>(_inv: &Invocation, command: &str, slug: &str, available: &'a [Theme], cwd: &str) -> Vec<(&'a Theme, String)> {
    theme_commands_for(command, slug, available, cwd)
}

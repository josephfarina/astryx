//! Built imports for an added theme. Port of
//! foundation/discovery/theme-imports.mjs and the package-exports helper it reads.

use super::discovery::Theme;
use super::state::{self, Entry};
use crate::commands::template::fsutil;
use crate::cli::command::Suggestion;
use crate::json::Value;
use std::path::Path;

const MODULE_EXTENSIONS: &[&str] = &[".mjs", ".js", ".cjs", ".mts", ".ts", ".cts", ".tsx", ".jsx"];
const CONDITION_ORDER: &[&str] = &["import", "default", "browser", "node", "require"];

fn target_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => a.iter().find_map(target_string),
        Value::Object(m) => {
            let mut keys: Vec<&str> = CONDITION_ORDER.iter().copied().filter(|k| m.contains_key(*k)).collect();
            for k in m.keys() {
                if k != "types" && !CONDITION_ORDER.contains(&k.as_str()) {
                    keys.push(k);
                }
            }
            keys.iter().find_map(|k| target_string(&m[*k]))
        }
        _ => None,
    }
}

fn subpath_value(map: &crate::json::Map<String, Value>, subpath: &str) -> (bool, Value, String) {
    if let Some(v) = map.get(subpath) {
        return (!v.is_null(), v.clone(), String::new());
    }
    let mut patterns: Vec<&String> = map.keys().filter(|k| k.starts_with("./") && k.split('*').count() == 2).collect();
    patterns.sort_by(|a, b| b.len().cmp(&a.len()));
    for p in patterns {
        let star = p.find('*').unwrap();
        let (pre, suf) = (&p[..star], &p[star + 1..]);
        if subpath.len() >= pre.len() + suf.len() && subpath.starts_with(pre) && subpath.ends_with(suf) {
            let v = &map[p.as_str()];
            return (!v.is_null(), v.clone(), subpath[pre.len()..subpath.len() - suf.len()].to_string());
        }
    }
    (false, Value::Null, String::new())
}

/// (hasMap, exported, target)
fn export_value(exports: Option<&Value>, subpath: &str) -> (bool, bool, Option<String>) {
    let Some(ex) = exports else { return (false, true, None) };
    let Some(m) = ex.as_object() else {
        return (true, subpath == "." && !ex.is_null(), if subpath == "." { target_string(ex) } else { None });
    };
    if !m.keys().any(|k| k.starts_with('.')) {
        return (true, subpath == ".", if subpath == "." { target_string(ex) } else { None });
    }
    let (found, value, wild) = subpath_value(m, subpath);
    let target = if found { target_string(&value) } else { None };
    (true, found && target.is_some(), target.map(|t| t.replace('*', &wild)))
}

fn regular_file(p: &str) -> bool {
    std::fs::metadata(p).map(|m| m.is_file()).unwrap_or(false)
}

fn resolve_target(dir: &str, target: &str) -> Option<String> {
    if !target.starts_with("./") {
        return None;
    }
    let r = fsutil::resolve(dir, target);
    let root = fsutil::normalize(dir);
    if r != root && !r.starts_with(&format!("{root}/")) {
        return None;
    }
    regular_file(&r).then_some(r)
}

fn resolve_legacy(dir: &str, subpath: &str) -> Option<String> {
    if !subpath.starts_with("./") {
        return None;
    }
    let base = fsutil::resolve(dir, &subpath[2..]);
    let root = fsutil::normalize(dir);
    if base != root && !base.starts_with(&format!("{root}/")) {
        return None;
    }
    let mut c = vec![base.clone()];
    c.extend(MODULE_EXTENSIONS.iter().map(|e| format!("{base}{e}")));
    c.extend(MODULE_EXTENSIONS.iter().map(|e| fsutil::join(&base, &format!("index{e}"))));
    c.into_iter().find(|p| regular_file(p))
}

pub struct ExportInfo {
    pub specifier: String,
    pub exported: bool,
    pub target: Option<String>,
}

/// `inspectPackageExport`.
pub fn inspect_export(pkg: &Value, dir: &str, subpath: &str) -> ExportInfo {
    let name = pkg.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let (has_map, exported, t) = export_value(pkg.get("exports"), subpath);
    let target = if has_map { t.and_then(|t| resolve_target(dir, &t)) } else { resolve_legacy(dir, subpath) };
    let suffix = if subpath == "." { String::new() } else { format!("/{}", &subpath[2..]) };
    ExportInfo { specifier: format!("{name}{suffix}"), exported, target }
}

fn fmt_cmd_at(cmd: &str, cwd: &str) -> String {
    crate::cli::env::format_cli_command_at(Path::new(cwd), cmd)
}

fn module_exports(file: &str, name: &str) -> bool {
    crate::discovery::module_exports::module_exports_name(Path::new(file), name)
}

/// `themePackageDir`: the folder the app imports a package theme's built
/// output from, or None when the package that holds it is not installed.
pub fn theme_package_dir(theme: &Theme, cwd: &str) -> Option<String> {
    theme.package_dir.clone().or_else(|| crate::discovery::paths::find_installed_package(cwd, theme.import_package(), 6))
}

/// `themeOwnerInstalled`.
pub fn theme_owner_installed(theme: &Theme, project_dir: &str) -> bool {
    theme.source == "local" || theme_package_dir(theme, project_dir).is_some()
}

/// A `ThemeImportError`: its message and the commands that move past it.
#[derive(Debug, Clone)]
pub struct ImportError(pub String, pub Vec<Suggestion>);

impl From<String> for ImportError {
    fn from(m: String) -> Self {
        ImportError(m, Vec::new())
    }
}

/// `resolveThemeImports`. Err carries the ThemeImportError message.
pub fn resolve(theme: &Theme, cwd: &str, owner_count: usize) -> Result<Entry, String> {
    resolve_imports(theme, cwd, owner_count).map_err(|e| e.0)
}

/// `declaredColorModes(moduleFile, exportName)`: `light`, `dark`, `both`
/// or None, read without running the module.
pub fn declared_color_modes(module_file: Option<&str>, export_name: Option<&str>) -> Option<&'static str> {
    use crate::discovery::module_exports::module_export_source;
    let file = Path::new(module_file?);
    let declaring = module_export_source(file, "colorModes").or_else(|| {
        let theme = module_export_source(file, export_name?)?;
        if theme.as_path() != file { module_export_source(&theme, "colorModes") } else { None }
    })?;
    let text = std::fs::read_to_string(&declaring).ok()?;
    let re = regress::Regex::with_flags(r"^export const colorModes = \[([^\]]*)\];?\s*$", "m").unwrap();
    let m = re.find(&text)?;
    let list = &text[m.group(1)?];
    let items: Vec<&str> = list.split(',').map(|i| i.trim()).filter(|i| !i.is_empty()).collect();
    let mut modes: Vec<&'static str> = Vec::new();
    for item in items {
        let mode = match item {
            "\"light\"" | "'light'" => "light",
            "\"dark\"" | "'dark'" => "dark",
            _ => return None,
        };
        if modes.contains(&mode) {
            return None;
        }
        modes.push(mode);
    }
    match modes.len() {
        1 => Some(modes[0]),
        2 => Some("both"),
        _ => None,
    }
}

/// `builtColorMode(moduleFile, exportName)`.
pub fn built_color_mode(module_file: Option<&str>, export_name: &str) -> Option<String> {
    declared_color_modes(module_file, Some(export_name)).filter(|m| *m != "both").map(String::from)
}

/// `resolveThemeImports`, with the refusal's suggestions.
pub fn resolve_imports(theme: &Theme, cwd: &str, owner_count: usize) -> Result<Entry, ImportError> {
    if theme.source == "local" || state::is_local_owner(&theme.package) {
        return resolve_local(theme, cwd).map_err(ImportError::from);
    }
    let import_package = theme.import_package().to_string();
    let Some(dir) = theme_package_dir(theme, cwd) else {
        let add = fmt_cmd_at(&format!("theme add {}", theme.slug), cwd);
        // A package the app lists but has not installed, as in a fresh clone,
        // comes from installing the app's dependencies.
        if let Some(listed) = crate::cli::notices::listed_package_install(cwd, &import_package) {
            return Err(ImportError(
                format!("Theme package \"{import_package}\" is not installed, though this project lists it: install the project's dependencies with `{listed}`."),
                vec![
                    Suggestion::new(listed.clone(), format!("install the packages the project lists, {import_package} among them")),
                    Suggestion::new(add.clone(), "add the theme once it is installed"),
                ],
            ));
        }
        let install = crate::cli::notices::add_matching_core(cwd, &import_package);
        return Err(ImportError(
            format!("Theme package \"{import_package}\" is not installed. The app imports {} from it, so install it, then add the theme: `{install}`, then `{add}`.", theme.slug),
            vec![
                Suggestion::new(install.clone(), format!("install {import_package}, which the app imports")),
                Suggestion::new(add.clone(), "add the theme once it is installed"),
            ],
        ));
    };
    let pj = fsutil::join(&dir, "package.json");
    let pkg: Value = match std::fs::read_to_string(&pj).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
        Ok(v) => v,
        Err(e) => return Err(format!("Cannot read theme package metadata at {pj}: {e}").into()),
    };
    let triplet = |m: &str, s: &str, f: &str| (inspect_export(&pkg, &dir, m), inspect_export(&pkg, &dir, s), inspect_export(&pkg, &dir, f));
    let complete = |t: &(ExportInfo, ExportInfo, ExportInfo)| t.0.exported && t.0.target.is_some() && t.1.exported && t.1.target.is_some();
    let slug = &theme.slug;
    let per = triplet(&format!("./themes/{slug}"), &format!("./themes/{slug}.css"), &format!("./themes/{slug}.fonts.css"));
    let single = if owner_count == 1 { Some(triplet("./built", "./theme.css", "./fonts.css")) } else { None };
    let selected = if complete(&per) {
        &per
    } else if single.as_ref().map_or(false, |s| complete(s)) {
        single.as_ref().unwrap()
    } else {
        let name = pkg.get("name").and_then(|v| v.as_str()).unwrap_or("undefined");
        let mut missing = Vec::new();
        if !per.0.exported || per.0.target.is_none() {
            missing.push(format!("module export {name}/themes/{slug}"));
        }
        if !per.1.exported || per.1.target.is_none() {
            missing.push(format!("stylesheet export {name}/themes/{slug}.css"));
        }
        if owner_count == 1 {
            missing.push(format!("or the single-theme exports {name}/built and {name}/theme.css"));
        }
        return Err(ImportError::from(format!(
            "Theme \"{slug}\" from {import_package} has no resolvable built module and stylesheet. Missing {}. The package must build and export them before it can be added.",
            missing.join(", ")
        )));
    };
    if selected.2.exported && selected.2.target.is_none() {
        return Err(ImportError::from(format!(
            "Theme \"{slug}\" from {import_package} exports {}, but that font stylesheet does not resolve from the installed package.",
            selected.2.specifier
        )));
    }
    if !selected.0.target.as_deref().map_or(false, |t| module_exports(t, &theme.export_name)) {
        return Err(ImportError::from(format!(
            "Theme \"{slug}\" built module {} does not export \"{}\". Rebuild the package theme before adding it.",
            selected.0.specifier, theme.export_name
        )));
    }
    Ok(Entry {
        slug: slug.clone(),
        owner: import_package,
        export_name: theme.export_name.clone(),
        module: selected.0.specifier.clone(),
        stylesheet: selected.1.specifier.clone(),
        font_stylesheet: if selected.2.exported && selected.2.target.is_some() { Some(selected.2.specifier.clone()) } else { None },
        source: if theme.source == "bundled" || theme.bundled { "bundled".into() } else { "package".into() },
        module_file: selected.0.target.clone(),
        stylesheet_file: selected.1.target.clone(),
        font_stylesheet_file: selected.2.target.clone(),
        mode: built_color_mode(selected.0.target.as_deref(), &theme.export_name),
    })
}

fn resolve_local(theme: &Theme, cwd: &str) -> Result<Entry, String> {
    let module_file = fsutil::join(&theme.source_dir, &format!("{}.js", theme.slug));
    let stylesheet_file = fsutil::join(&theme.source_dir, &format!("{}.css", theme.slug));
    let font_file = fsutil::join(&theme.source_dir, &format!("{}.fonts.css", theme.slug));
    let missing: Vec<&String> = [&module_file, &stylesheet_file].into_iter().filter(|f| !regular_file(f)).collect();
    let source_rel = fsutil::relative(cwd, &fsutil::join(&theme.source_dir, &theme.entry));
    if !missing.is_empty() {
        return Err(format!(
            "Local theme \"{}\" is not built. Run `{}` and try again. Missing: {}.",
            theme.slug,
            fmt_cmd_at(&format!("theme build {source_rel}"), cwd),
            missing.iter().map(|f| fsutil::relative(cwd, f)).collect::<Vec<_>>().join(", ")
        ));
    }
    if !module_exports(&module_file, &theme.export_name) {
        return Err(format!(
            "Local theme \"{}\" built module {} does not export \"{}\". Rebuild it with `{}`.",
            theme.slug,
            fsutil::relative(cwd, &module_file),
            theme.export_name,
            fmt_cmd_at(&format!("theme build {source_rel}"), cwd)
        ));
    }
    Ok(Entry {
        slug: theme.slug.clone(),
        owner: theme.package.clone(),
        export_name: theme.export_name.clone(),
        module: String::new(),
        stylesheet: String::new(),
        font_stylesheet: None,
        source: "local".into(),
        mode: built_color_mode(Some(&module_file), &theme.export_name),
        module_file: Some(module_file),
        stylesheet_file: Some(stylesheet_file),
        font_stylesheet_file: Path::new(&font_file).exists().then_some(font_file),
    })
}

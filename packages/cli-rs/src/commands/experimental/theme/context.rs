//! The app a theme command works in, and the editor themes it has: ports of
//! api/theme-edit/_context.mjs `coreApp`, _adapter.mjs `projectRoot` and
//! `editorThemesAt`, and _settings.mjs `editedThemes`/`themeFiles`.

use crate::commands::template::ApiError;
use crate::discovery::nodepath as np;
use crate::discovery::package_manager::quote_command_argument;
use crate::json::Value;

/// `homeFolder()`: the home folder through its links, or none.
fn home_folder() -> Option<String> {
    let h = np::homedir();
    if h.is_empty() {
        None
    } else {
        Some(np::real_or_resolve(&h))
    }
}

/// `readJson(file)`: a JSON file (a leading BOM dropped), or none.
fn read_json(file: &str) -> Option<Value> {
    let text = np::read_text(file)?;
    np::parse_json(text.strip_prefix('\u{feff}').unwrap_or(&text))
}

/// `usesCore(json)`: whether a package.json lists @astryxdesign/core itself.
fn uses_core(json: Option<&Value>) -> bool {
    let Some(Value::Object(m)) = json else { return false };
    ["dependencies", "devDependencies", "peerDependencies"]
        .iter()
        .any(|k| matches!(m.get(*k), Some(Value::Object(deps)) if deps.contains_key("@astryxdesign/core")))
}

/// `coreApp(cwd)`: the nearest folder at or above `cwd` whose package.json
/// lists Core; an installed package is never the app, and the home folder
/// is the app only when the search did not come up out of another repository.
pub fn core_app(cwd: &str) -> Option<String> {
    let home = home_folder();
    let mut dir = np::resolve1(cwd);
    let parts: Vec<&str> = dir.split('/').collect();
    if let Some(nm) = parts.iter().position(|p| *p == "node_modules") {
        if nm > 0 {
            let up = parts[..nm].join("/");
            dir = if up.is_empty() { "/".to_string() } else { up };
        }
    }
    let mut crossed_repo = false;
    loop {
        let lists_core = uses_core(read_json(&np::join2(&dir, "package.json")).as_ref());
        if home.as_deref() == Some(dir.as_str()) {
            return (lists_core && !crossed_repo).then_some(dir);
        }
        if lists_core {
            return Some(dir);
        }
        if np::exists(&np::join2(&dir, ".git")) {
            crossed_repo = true;
        }
        let up = np::dirname(&dir);
        if up == dir {
            return None;
        }
        dir = up;
    }
}

/// `projectRoot(cwd)`: the app a theme command works in.
pub fn project_root(cwd: &str) -> Result<String, ApiError> {
    let start = np::resolve1(cwd);
    let project = core_app(&start);
    let pkg = crate::discovery::paths::find_package_root(&start);
    let in_reach = |dir: &str| project.as_deref().map_or(true, |p| !np::relative(p, dir).starts_with(".."));
    if let Some(pkg) = pkg.filter(|p| in_reach(p) && Some(p.as_str()) != project.as_deref()) {
        let file = np::join2(&pkg, "package.json");
        let text = np::read_text(&file).unwrap_or_default();
        let body = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let json = match crate::commands::doctor::jsonerr::json_parse_error(body) {
            None => np::parse_json(body).unwrap_or(Value::Null),
            Some(message) => {
                let rel = {
                    let r = np::relative(&start, &file);
                    if r.is_empty() { "package.json".to_string() } else { r }
                };
                let why = strip_unexpected_token(&message);
                return Err(ApiError::with(
                    &format!("{rel} is not valid JSON ({why}), so the app it belongs to is unknown. Fix it, then run the command again. Nothing was written."),
                    vec![crate::cli::command::Suggestion::new(format!("${{EDITOR:-vi}} {}", quote_command_argument(&rel)), "open the file and fix it")],
                    "ERR_PROJECT_REQUIRED",
                ));
            }
        };
        let field = |k: &str| json.get(k).map_or(false, |v| !v.is_null());
        let trivial = !field("name") && !["dependencies", "devDependencies", "peerDependencies"].iter().any(|k| field(k));
        if let Some(project) = project.as_deref().filter(|_| !trivial) {
            let rel_file = {
                let r = np::relative(&start, &file);
                if r.is_empty() { "package.json".to_string() } else { r }
            };
            let rel_project = {
                let r = np::relative(&start, project);
                if r.is_empty() { ".".to_string() } else { r }
            };
            return Err(ApiError::with(
                &format!("{rel_file} is a package that does not use Astryx; the app that does is {rel_project}. Run the command from there, so the theme lands in that app. Nothing was written."),
                vec![crate::cli::command::Suggestion::new(format!("cd {}", quote_command_argument(&np::relative(&start, project))), "do this first")],
                "ERR_PROJECT_REQUIRED",
            ));
        }
    }
    Ok(project.unwrap_or(start))
}

/// `String(e.message).replace(/^Unexpected token.*?, /, '')`.
fn strip_unexpected_token(message: &str) -> String {
    if message.starts_with("Unexpected token") {
        if let Some(i) = message.find(", ") {
            return message[i + 2..].to_string();
        }
    }
    message.to_string()
}

/// The files of one editor theme (`themeFiles(cwd, slug)`), those the
/// commands here read.
pub struct ThemeFiles {
    pub root: String,
    pub dir: String,
    pub settings: String,
}

pub fn theme_files(cwd: &str, slug: &str) -> ThemeFiles {
    let root = np::join2(cwd, "themes");
    let dir = np::join2(&root, slug);
    ThemeFiles { settings: np::join2(&dir, &format!("{slug}.settings.json")), root, dir }
}

/// `isFolderOrLinkToOne(path)`.
fn is_folder_or_link_to_one(path: &str) -> bool {
    std::fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false)
}

/// `editedThemes(cwd)` by name: the folders under themes/ with a settings
/// file. Errors as `refuseThemesNotFolder` does when themes is no folder.
pub fn edited_themes(cwd: &str) -> Result<Vec<String>, ApiError> {
    let root = np::join2(cwd, "themes");
    if !np::exists(&root) {
        return Ok(Vec::new());
    }
    if std::fs::symlink_metadata(&root).is_ok() && !is_folder_or_link_to_one(&root) {
        return Err(ApiError::new("themes in this app is not a folder", "ERR_FILE_EXISTS"));
    }
    let mut names: Vec<String> = np::list_dir(&root).unwrap_or_default().into_iter().filter(|d| np::exists(&theme_files(cwd, d).settings)).collect();
    names.sort();
    Ok(names)
}

/// `editorThemesAt(cwd)`: the editor themes of the app `cwd` is in; none
/// when the folder is in no app or its themes cannot be read.
pub fn editor_themes_at(cwd: &str) -> Vec<String> {
    project_root(cwd).and_then(|root| edited_themes(&root)).unwrap_or_default()
}

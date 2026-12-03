//! The app an editor command acts on: `projectRoot` and `editorThemesAt`
//! (`_adapter.mjs`), `coreApp`, `requireProject` and its refusals
//! (`_context.mjs`), and the install lines and base packages of
//! `_project.mjs`.

use super::err::{aerr, sugg, R};
use super::jsr;
use crate::discovery::package_manager::{detect_package_manager, install_guidance_for, quote_command_argument};
use crate::json::Value;
use std::path::{Path, PathBuf};

pub fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

/// `path.relative(from, to)`.
pub fn rel(from: &Path, to: &Path) -> String {
    crate::discovery::nodepath::relative(&s(from), &s(to))
}

fn read_json(file: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(file).ok()?;
    crate::js::jsonparse::parse(text.strip_prefix('\u{feff}').unwrap_or(&text)).ok()
}

/// Whether a package.json lists @astryxdesign/core itself.
fn uses_core(json: Option<&Value>) -> bool {
    let Some(Value::Object(m)) = json else { return false };
    ["dependencies", "devDependencies", "peerDependencies"].iter().any(|k| matches!(m.get(*k), Some(Value::Object(d)) if d.contains_key("@astryxdesign/core")))
}

/// `homeFolder()`.
fn home_folder() -> Option<PathBuf> {
    std::env::var("HOME").ok().filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// `coreApp(cwd)`: the nearest folder at or above it whose package.json
/// lists @astryxdesign/core, never the home folder outside its own repo.
pub fn core_app(cwd: &Path) -> Option<PathBuf> {
    let home = home_folder();
    let mut dir = crate::js::resolve::normalize(&std::env::current_dir().unwrap_or_default().join(cwd));
    let parts: Vec<String> = s(&dir).split('/').map(String::from).collect();
    if let Some(nm) = parts.iter().position(|p| p == "node_modules") {
        if nm > 0 {
            let j = parts[..nm].join("/");
            dir = PathBuf::from(if j.is_empty() { "/".to_string() } else { j });
        }
    }
    let mut crossed_repo = false;
    loop {
        let lists = uses_core(read_json(&dir.join("package.json")).as_ref());
        if home.as_deref() == Some(dir.as_path()) {
            return if lists && !crossed_repo { Some(dir) } else { None };
        }
        if lists {
            return Some(dir);
        }
        if dir.join(".git").exists() {
            crossed_repo = true;
        }
        let up = dir.parent().map(Path::to_path_buf);
        match up {
            Some(u) if u != dir => dir = u,
            _ => return None,
        }
    }
}

/// `projectRoot(cwd)`.
pub fn project_root(cwd: &Path) -> R<PathBuf> {
    let start = crate::js::resolve::normalize(&std::env::current_dir().unwrap_or_default().join(cwd));
    let project = core_app(&start);
    let pkg = crate::discovery::paths::find_package_root(&s(&start)).map(PathBuf::from);
    let in_reach = |dir: &Path| match &project {
        Some(p) => !rel(p, dir).starts_with(".."),
        None => true,
    };
    if let Some(pkg) = pkg.as_ref().filter(|p| in_reach(p) && Some(p.as_path()) != project.as_deref()) {
        let file = pkg.join("package.json");
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let json = match crate::js::jsonparse::parse(text.strip_prefix('\u{feff}').unwrap_or(&text)) {
            Ok(v) => v,
            Err(e) => {
                let r = rel(&start, &file);
                let r = if r.is_empty() { "package.json".to_string() } else { r };
                let why = jsr::replace(r"^Unexpected token.*?, ", "", &e, "");
                return Err(aerr(
                    format!("{r} is not valid JSON ({why}), so the app it belongs to is unknown. Fix it, then run the command again. Nothing was written."),
                    vec![sugg(format!("${{EDITOR:-vi}} {}", quote_command_argument(&r)), "open the file and fix it")],
                    "ERR_PROJECT_REQUIRED",
                ));
            }
        };
        let trivial = json.get("name").map(|v| v.is_null()).unwrap_or(true) && ["dependencies", "devDependencies", "peerDependencies"].iter().all(|k| json.get(*k).map(|v| v.is_null()).unwrap_or(true));
        if let Some(project) = &project {
            if !trivial {
                let r = rel(&start, &file);
                let pr = rel(&start, project);
                return Err(aerr(
                    format!(
                        "{} is a package that does not use Astryx; the app that does is {}. Run the command from there, so the theme lands in that app. Nothing was written.",
                        if r.is_empty() { "package.json" } else { &r },
                        if pr.is_empty() { "." } else { &pr }
                    ),
                    vec![sugg(format!("cd {}", quote_command_argument(&pr)), "do this first")],
                    "ERR_PROJECT_REQUIRED",
                ));
            }
        }
    }
    Ok(project.unwrap_or(start))
}

/// `installLine(cwd, packages)`.
pub fn install_line(cwd: &Path, packages: &[String]) -> String {
    install_guidance_for(packages, &s(cwd)).unwrap_or_else(|| package_manager_add_line(cwd, packages))
}

/// `packageManagerAddLine(cwd, packages)`.
pub fn package_manager_add_line(cwd: &Path, packages: &[String]) -> String {
    let pm = detect_package_manager(Some(&s(cwd)));
    format!("{} {}", if pm == "npm" || pm == "npx" { "npm install".to_string() } else { format!("{pm} add") }, packages.join(" "))
}

/// `installAll(dir)`.
fn install_all(dir: &Path) -> String {
    let pm = detect_package_manager(Some(&s(dir)));
    if pm == "npm" || pm == "npx" {
        "npm install".into()
    } else {
        format!("{pm} install")
    }
}

/// `findDeclaredWorkspaceRoot(startDir)`.
pub fn find_declared_workspace_root(start: &Path) -> Option<PathBuf> {
    use crate::discovery::paths::{folders_up_from, read_package_json};
    folders_up_from(&s(start)).into_iter().find(|dir| Path::new(dir).join("pnpm-workspace.yaml").exists() || read_package_json(dir).map(|p| p.get("workspaces").map(|w| !w.is_null()).unwrap_or(false)).unwrap_or(false)).map(PathBuf::from)
}

/// `plugAndPlayAbove(dir)`.
pub fn plug_and_play_above(dir: &Path) -> bool {
    let root = find_declared_workspace_root(dir);
    let mut d = crate::js::resolve::normalize(&std::env::current_dir().unwrap_or_default().join(dir));
    loop {
        if d.join(".pnp.cjs").exists() {
            return true;
        }
        if Some(&d) == root.as_ref() || (root.is_none() && d.join(".git").exists()) {
            return false;
        }
        match d.parent() {
            Some(u) if u != d => d = u.to_path_buf(),
            _ => return false,
        }
    }
}

/// `refusePlugAndPlay(dir)`.
pub fn refuse_plug_and_play(dir: &Path) -> R<()> {
    if !plug_and_play_above(dir) {
        return Ok(());
    }
    Err(aerr(
        "This app uses Yarn Plug'n'Play, which astryx experimental theme does not support: it reads the installed Core from node_modules. Set `nodeLinker: node-modules` in .yarnrc.yml and run yarn install. Nothing was written.",
        vec![sugg("yarn config set nodeLinker node-modules", "do this first, then yarn install")],
        "ERR_PROJECT_REQUIRED",
    ))
}

/// `requireProject(cwd)`.
pub fn require_project(cwd: &Path) -> R<()> {
    let Some(app) = core_app(cwd) else { return refuse_no_app(cwd) };
    refuse_plug_and_play(&app)?;
    if crate::discovery::paths::find_node_modules_package(&s(&app), "@astryxdesign/core").is_some() {
        return Ok(());
    }
    let start = crate::js::resolve::normalize(&std::env::current_dir().unwrap_or_default().join(cwd));
    let r = rel(&start, &app);
    Err(aerr(
        format!(
            "{}'s package.json lists @astryxdesign/core, but it is not installed. astryx experimental theme checks every change against the installed Core: install the app's packages, then run the command again. Nothing was written.",
            if r.is_empty() { "This app" } else { &r }
        ),
        vec![sugg(install_all(&app), "do this first, in the app")],
        "ERR_PROJECT_REQUIRED",
    ))
}

/// `refuseNoApp(cwd)`.
fn refuse_no_app(cwd: &Path) -> R<()> {
    let start = crate::js::resolve::normalize(&std::env::current_dir().unwrap_or_default().join(cwd));
    if let Some(home) = home_folder() {
        if !rel(&home, &start).starts_with("..") && uses_core(read_json(&home.join("package.json")).as_ref()) {
            let r = rel(&start, &home);
            let r = if r.is_empty() { ".".to_string() } else { r };
            return Err(aerr(
                format!("This folder is inside its own repository, below the app at {r} (your home folder): the theme editor does not reach out of a repository into an app around it. Run the command from the app. Nothing was written."),
                vec![sugg(format!("cd {}", quote_command_argument(&r)), "run the command from the app")],
                "ERR_PROJECT_REQUIRED",
            ));
        }
    }
    let resolved = crate::discovery::paths::find_node_modules_package(&s(&start), "@astryxdesign/core").map(|(p, _)| PathBuf::from(p));
    let root = find_declared_workspace_root(&start);
    let where_ = match &resolved {
        Some(r) => {
            let x = rel(&start, r);
            format!(" @astryxdesign/core resolves from {}, but the theme editor needs the app's package.json to list it.", if x.is_empty() { "." } else { &x })
        }
        None => String::new(),
    };
    if let Some(root) = root {
        let mut apps: Vec<String> = apps_below(&root)
            .iter()
            .map(|a| {
                let x = rel(&start, a);
                if x.is_empty() {
                    ".".into()
                } else {
                    x
                }
            })
            .collect();
        apps.sort();
        let rr = rel(&start, &root);
        return Err(aerr(
            format!(
                "{} is a workspace root{}, not an app: a theme belongs in an app whose package.json lists @astryxdesign/core.{where_}{} Run the command from the app that uses it. Nothing was written.",
                if rr.is_empty() { "This folder" } else { &rr },
                if root == start { String::new() } else { format!(" ({} is not an app that uses @astryxdesign/core)", rel(&root, &start)) },
                if apps.is_empty() { String::new() } else { format!(" The workspace's apps that use it: {}.", apps.join(", ")) }
            ),
            apps.iter().take(4).map(|a| sugg(format!("cd {}", quote_command_argument(&if a.starts_with('-') { format!("./{a}") } else { a.clone() })), "run the command from this app")).collect(),
            "ERR_PROJECT_REQUIRED",
        ));
    }
    let has_pkg = start.join("package.json").exists();
    if has_pkg || resolved.is_some() {
        return Err(aerr(
            format!(
                "{}{where_} astryx experimental theme checks every change against the installed Core: install it, or run the command from the package that uses it. Nothing was written.",
                if has_pkg { "@astryxdesign/core is not installed in this app (package.json here does not use it)." } else { "No package.json at or above this folder lists @astryxdesign/core." }
            ),
            vec![sugg(install_line(&start, &["@astryxdesign/core".to_string()]), "do this first")],
            "ERR_PROJECT_REQUIRED",
        ));
    }
    Err(aerr(
        "No package.json found. astryx experimental theme works inside an app project, which it writes the theme into and whose installed Core it checks every change against. Nothing was written.",
        vec![sugg("npm init -y", "make a package.json here, then install @astryxdesign/core")],
        "ERR_PROJECT_REQUIRED",
    ))
}

/// `appsBelow(root)`.
fn apps_below(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > 6 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if !is_dir || name == "node_modules" || name.starts_with('.') {
                continue;
            }
            let full = dir.join(&name);
            if uses_core(read_json(&full.join("package.json")).as_ref()) {
                out.push(full.clone());
            }
            walk(&full, depth + 1, out);
        }
    }
    walk(root, 1, &mut out);
    out
}

/// `baseModule(from, like)`: the built module of a base's theme package,
/// or None when it is not installed for the app.
pub fn base_module(from: &Path, like: &str) -> Option<PathBuf> {
    let name = format!("@astryxdesign/theme-{like}");
    let pkg = crate::discovery::paths::find_installed_package(&s(from), &name, usize::MAX)?;
    let pkg = PathBuf::from(pkg);
    let file = match crate::js::resolve::resolve(&format!("{name}/built"), &pkg.join("package.json"), crate::js::resolve::Mode::Cjs) {
        Ok(crate::js::resolve::Resolved::File(f)) => f,
        _ => return None,
    };
    let root = std::fs::canonicalize(&pkg).ok()?;
    let real = std::fs::canonicalize(&file).ok()?;
    if s(&real).starts_with(&format!("{}/", s(&root))) {
        Some(file)
    } else {
        None
    }
}

/// `baseInstalled(from, like)`.
pub fn base_installed(from: &Path, like: &str) -> bool {
    base_module(from, like).is_some()
}

/// `editorThemesAt(cwd)`.
pub fn editor_themes_at(cwd: &Path) -> Vec<String> {
    match project_root(cwd) {
        Ok(root) => super::settings::edited_themes(&root).unwrap_or_default(),
        Err(_) => vec![],
    }
}

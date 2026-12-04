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
    if let Ok(st) = std::fs::symlink_metadata(&root) {
        if !is_folder_or_link_to_one(&root) {
            let what = if st.file_type().is_symlink() { "a link that does not lead to a folder" } else { "a file, not a folder" };
            return Err(refuse(
                "ERR_FILE_EXISTS",
                &format!("themes in this app is {what}, so no editor theme can be read or made: every theme goes in themes/<name>/. Rename or move it, then run the command again."),
                Extra::run(["ls -la themes"]),
            ));
        }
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

/// `findDeclaredWorkspaceRoot(start)`: the nearest folder that declares a
/// workspace (pnpm-workspace.yaml, or `workspaces` in package.json).
pub fn find_declared_workspace_root(start: &str) -> Option<String> {
    crate::discovery::paths::folders_up_from(start).into_iter().find(|dir| {
        np::exists(&np::join2(dir, "pnpm-workspace.yaml"))
            || crate::discovery::paths::read_package_json(dir).map_or(false, |p| p.get("workspaces").map_or(false, |w| !w.is_null()))
    })
}

/// `plugAndPlayAbove(dir)`: a Yarn Plug'n'Play loader at `dir` or above it,
/// up to its workspace root (or the repository root).
pub fn plug_and_play_above(dir: &str) -> bool {
    let root = find_declared_workspace_root(dir);
    let mut d = np::resolve1(dir);
    loop {
        if np::exists(&np::join2(&d, ".pnp.cjs")) {
            return true;
        }
        if root.as_deref() == Some(d.as_str()) || (root.is_none() && np::exists(&np::join2(&d, ".git"))) {
            return false;
        }
        let up = np::dirname(&d);
        if up == d {
            return false;
        }
        d = up;
    }
}

/// `refusePlugAndPlay(dir)`.
pub fn refuse_plug_and_play(dir: &str) -> Result<(), ApiError> {
    if !plug_and_play_above(dir) {
        return Ok(());
    }
    Err(ApiError::with(
        "This app uses Yarn Plug'n'Play, which astryx experimental theme does not support: it reads the installed Core from node_modules. Set `nodeLinker: node-modules` in .yarnrc.yml and run yarn install. Nothing was written.",
        vec![crate::cli::command::Suggestion::new("yarn config set nodeLinker node-modules", "do this first, then yarn install")],
        "ERR_PROJECT_REQUIRED",
    ))
}

/// `nodeModulesRoot(dir)`: the nearest folder at or above `dir` with node_modules.
pub fn node_modules_root(dir: &str) -> Option<String> {
    let mut d = np::resolve1(dir);
    loop {
        if np::exists(&np::join2(&d, "node_modules")) {
            return Some(d);
        }
        let up = np::dirname(&d);
        if up == d {
            return None;
        }
        d = up;
    }
}

/// `themeCacheRoot(dir)`: the editor's cache folder, beside the Core it reads.
pub fn theme_cache_root(dir: &str) -> Option<String> {
    if plug_and_play_above(dir) {
        return None;
    }
    let core = crate::discovery::paths::find_project_core_dir(dir)?;
    let modules = np::dirname(&np::dirname(&core));
    if np::basename(&np::dirname(&core)) == "@astryxdesign" && np::basename(&modules) == "node_modules" {
        return Some(np::join(&[&modules, ".cache", "astryx-theme"]));
    }
    node_modules_root(dir).map(|own| np::join(&[&own, "node_modules", ".cache", "astryx-theme"]))
}

/// `packageManagerAddLine(cwd, packages)`.
pub fn package_manager_add_line(cwd: &str, packages: &[String]) -> String {
    let pm = crate::discovery::package_manager::detect_package_manager(Some(cwd));
    let add = if pm == "npm" || pm == "npx" { "npm install".to_string() } else { format!("{pm} add") };
    format!("{add} {}", packages.join(" "))
}

/// `installLine(cwd, packages)`: the integrations' install guidance, else
/// the package manager's add line.
pub fn install_line(cwd: &str, packages: &[String]) -> String {
    crate::discovery::package_manager::install_guidance_for(packages, cwd).unwrap_or_else(|| package_manager_add_line(cwd, packages))
}

/// `installAll(dir)`: the command that installs an app's packages.
fn install_all(dir: &str) -> String {
    let pm = crate::discovery::package_manager::detect_package_manager(Some(dir));
    if pm == "npm" || pm == "npx" {
        "npm install".into()
    } else {
        format!("{pm} install")
    }
}

/// `appsBelow(root)`: folders below a workspace root whose package.json
/// lists Core.
fn apps_below(root: &str) -> Vec<String> {
    fn walk(dir: &str, depth: usize, out: &mut Vec<String>) {
        if depth > 6 {
            return;
        }
        let Some(entries) = np::read_dir(dir) else { return };
        for e in entries {
            if !e.is_dir || e.name == "node_modules" || e.name.starts_with('.') {
                continue;
            }
            let sub = np::join2(dir, &e.name);
            if uses_core(read_json(&np::join2(&sub, "package.json")).as_ref()) {
                out.push(sub.clone());
            }
            walk(&sub, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(root, 1, &mut out);
    out
}

/// `refuseNoApp(cwd)`: no app above lists Core.
fn refuse_no_app(cwd: &str) -> ApiError {
    use crate::cli::command::Suggestion;
    let start = np::resolve1(cwd);
    if let Some(home) = home_folder() {
        if !np::relative(&home, &start).starts_with("..") && uses_core(read_json(&np::join2(&home, "package.json")).as_ref()) {
            let rel = {
                let r = np::relative(&start, &home);
                if r.is_empty() { ".".to_string() } else { r }
            };
            return ApiError::with(
                &format!("This folder is inside its own repository, below the app at {rel} (your home folder): the theme editor does not reach out of a repository into an app around it. Run the command from the app. Nothing was written."),
                vec![Suggestion::new(format!("cd {}", quote_command_argument(&rel)), "run the command from the app")],
                "ERR_PROJECT_REQUIRED",
            );
        }
    }
    let resolved = crate::discovery::paths::find_node_modules_package(&start, "@astryxdesign/core").map(|(dir, _)| dir);
    let root = find_declared_workspace_root(&start);
    let rel_or = |p: &str, dflt: &str| {
        let r = np::relative(&start, p);
        if r.is_empty() { dflt.to_string() } else { r }
    };
    let where_ = resolved
        .as_ref()
        .map(|r| format!(" @astryxdesign/core resolves from {}, but the theme editor needs the app's package.json to list it.", rel_or(r, ".")))
        .unwrap_or_default();
    if let Some(root) = root {
        let mut apps: Vec<String> = apps_below(&root).iter().map(|a| rel_or(a, ".")).collect();
        apps.sort();
        let head = rel_or(&root, "This folder");
        let not_app = if root == start { String::new() } else { format!(" ({} is not an app that uses @astryxdesign/core)", np::relative(&root, &start)) };
        let listed = if apps.is_empty() { String::new() } else { format!(" The workspace's apps that use it: {}.", apps.join(", ")) };
        return ApiError::with(
            &format!("{head} is a workspace root{not_app}, not an app: a theme belongs in an app whose package.json lists @astryxdesign/core.{where_}{listed} Run the command from the app that uses it. Nothing was written."),
            apps.iter()
                .take(4)
                .map(|a| Suggestion::new(format!("cd {}", quote_command_argument(&if a.starts_with('-') { format!("./{a}") } else { a.clone() })), "run the command from this app"))
                .collect(),
            "ERR_PROJECT_REQUIRED",
        );
    }
    let has_pkg = np::exists(&np::join2(&start, "package.json"));
    if has_pkg || resolved.is_some() {
        let lead = if has_pkg {
            "@astryxdesign/core is not installed in this app (package.json here does not use it)."
        } else {
            "No package.json at or above this folder lists @astryxdesign/core."
        };
        return ApiError::with(
            &format!("{lead}{where_} astryx experimental theme checks every change against the installed Core: install it, or run the command from the package that uses it. Nothing was written."),
            vec![Suggestion::new(install_line(&start, &["@astryxdesign/core".to_string()]), "do this first")],
            "ERR_PROJECT_REQUIRED",
        );
    }
    ApiError::with(
        "No package.json found. astryx experimental theme works inside an app project, which it writes the theme into and whose installed Core it checks every change against. Nothing was written.",
        vec![Suggestion::new("npm init -y", "make a package.json here, then install @astryxdesign/core")],
        "ERR_PROJECT_REQUIRED",
    )
}

/// `requireProject(cwd)`: an app that lists Core and has it installed.
pub fn require_project(cwd: &str) -> Result<(), ApiError> {
    let Some(app) = core_app(cwd) else { return Err(refuse_no_app(cwd)) };
    refuse_plug_and_play(&app)?;
    if crate::discovery::paths::find_node_modules_package(&app, "@astryxdesign/core").is_some() {
        return Ok(());
    }
    let rel = {
        let r = np::relative(&np::resolve1(cwd), &app);
        if r.is_empty() { "This app".to_string() } else { r }
    };
    Err(ApiError::with(
        &format!("{rel}'s package.json lists @astryxdesign/core, but it is not installed. astryx experimental theme checks every change against the installed Core: install the app's packages, then run the command again. Nothing was written."),
        vec![crate::cli::command::Suggestion::new(install_all(&app), "do this first, in the app")],
        "ERR_PROJECT_REQUIRED",
    ))
}

/// One `run` entry of a refusal: a line (with an optional `  # comment`),
/// or a suggestion kept as it is.
pub enum Run {
    Line(String),
    Sugg(crate::cli::command::Suggestion),
}

impl From<String> for Run {
    fn from(s: String) -> Run {
        Run::Line(s)
    }
}
impl From<&str> for Run {
    fn from(s: &str) -> Run {
        Run::Line(s.to_string())
    }
}
impl From<crate::cli::command::Suggestion> for Run {
    fn from(s: crate::cli::command::Suggestion) -> Run {
        Run::Sugg(s)
    }
}

/// What a refusal adds (`refuse(code, message, extra)` in _settings.mjs).
#[derive(Default)]
pub struct Extra {
    pub run: Vec<Run>,
    pub did_you_mean: Vec<String>,
    pub fix: Option<String>,
    pub also: Vec<String>,
}

/// Lines as a refusal's `run` entries.
pub fn lines(v: Vec<String>) -> Vec<Run> {
    v.into_iter().map(Run::Line).collect()
}

impl Extra {
    pub fn run<I: IntoIterator<Item = T>, T: Into<Run>>(items: I) -> Extra {
        Extra { run: items.into_iter().map(Into::into).collect(), ..Default::default() }
    }
}

/// `refuse(code, message, extra)`: the refusal, ending "Nothing was changed.",
/// its suggestions leading with the command that does what was wanted.
pub fn refuse(code: &str, message: &str, extra: Extra) -> ApiError {
    use crate::cli::command::Suggestion;
    let mut suggestions = Vec::new();
    for r in extra.run {
        match r {
            Run::Sugg(s) => suggestions.push(s),
            Run::Line(line) => {
                // `/\s{2,}#\s*/`: a comment after the command says what it is for.
                let (cmd, comment) = split_comment(&line);
                suggestions.push(Suggestion::new(
                    cmd.trim_matches(crate::cli::format::js_ws),
                    match comment.filter(|c| !c.is_empty()) {
                        Some(c) => format!("do this instead: {}", c.trim_matches(crate::cli::format::js_ws)),
                        None => "do this instead".to_string(),
                    },
                ));
            }
        }
    }
    for d in extra.did_you_mean {
        suggestions.push(Suggestion::new(d, "did you mean"));
    }
    let mut tail: Vec<String> = Vec::new();
    if let Some(f) = extra.fix.filter(|f| !f.is_empty()) {
        tail.push(format!("Fix: {f}."));
    }
    for a in &extra.also {
        tail.push(format!("{}.", a.strip_suffix('.').unwrap_or(a)));
    }
    tail.push("Nothing was changed.".into());
    ApiError::with(&format!("{message} {}", tail.join(" ")), suggestions, code)
}

/// `r.split(/\s{2,}#\s*/)`: the command and the comment after it.
fn split_comment(r: &str) -> (String, Option<String>) {
    let re = regress::Regex::new(r"\s{2,}#\s*").expect("pattern");
    match re.find(r) {
        Some(m) => {
            let rest = &r[m.end()..];
            // A second separator would split again; the comment stops there.
            let comment = match re.find(rest) {
                Some(m2) => &rest[..m2.start()],
                None => rest,
            };
            (r[..m.start()].to_string(), Some(comment.to_string()))
        }
        None => (r.to_string(), None),
    }
}

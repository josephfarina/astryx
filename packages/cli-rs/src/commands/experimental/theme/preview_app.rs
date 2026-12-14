//! `experimental theme preview app`: a new starter app with the theme
//! preview in it. Port of `themeEditPreviewApp` and its steps
//! (`previewApp`, `wornTheme`, `planStarterApp`, `writeStarterApp`,
//! `starterName`, `starterPackageJson`, `starterLayout`, `confined`) in
//! api/theme-edit/_preview-app.mjs.

use super::context::{edited_themes, install_line, refuse, require_project, theme_files, Extra};
use super::folders::{apps_over, free_app_folder, free_folder, reserved_folder, same_case_sibling, shown};
use super::pages::{components_page_source, overview_page_source, preview_route_source};
use super::preview::*;
use crate::commands::experimental::theme_editor::err::Fail;
use crate::commands::template::ApiError;
use crate::discovery::nodepath as np;
use crate::discovery::package_manager::quote_command_argument;
use crate::json::{Map, Value};

/// An editor refusal as the API error the commands print; a path of the
/// editor not cloned yet is named as one.
pub fn api(e: Fail) -> ApiError {
    match e {
        Fail::A(a) => a,
        Fail::NotCloned(what) => ApiError::new(&format!("astryx-rs: not cloned yet: {what}"), "ERR_UNKNOWN"),
    }
}

/// Files a fresh folder may hold and still count as empty.
const IGNORABLE: [&str; 3] = [".git", ".DS_Store", "Thumbs.db"];

/// The home page of a new starter app: it points to the preview.
const STARTER_HOME: &str = "'use client';

import {VStack} from '@astryxdesign/core/Layout';
import {Heading, Text} from '@astryxdesign/core/Text';
import {Link} from '@astryxdesign/core/Link';

export default function Home() {
  return (
    <main style={{display: 'flex', justifyContent: 'center', padding: '4rem 2rem'}}>
      <VStack gap={3}>
        <Heading level={1}>Theme preview app</Heading>
        <Text type=\"body\" color=\"secondary\">
          Made by astryx experimental theme preview app. The preview pages wear the theme.
        </Text>
        <Link href=\"/theme-preview\">Open the theme preview</Link>
      </VStack>
    </main>
  );
}
";

fn starter_dir() -> String {
    crate::commands::template::fsutil::path_str(&crate::cli::env::cli_root().join("assets").join("preview-app"))
}

/// `sha256(text).slice(0, 16)`.
pub fn digest(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>()[..16].to_string()
}

/// `confined(file, root, what)`: `file` when it is inside `root`, also
/// through links; else a refusal naming the link that leads out.
pub fn confined(file: &str, root: &str, what: &str, cwd: Option<&str>, pf: &str) -> Result<String, ApiError> {
    if let Ok(f) = crate::discovery::path_safety::assert_within(file, root, true, what) {
        return Ok(f);
    }
    let mut link: Option<(String, String)> = None;
    let mut at = file.to_string();
    while at.starts_with(&format!("{root}/")) && link.is_none() {
        if std::fs::symlink_metadata(&at).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
            link = Some((at.clone(), std::fs::read_link(&at).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()));
        }
        at = np::dirname(&at);
    }
    let shown_at = |f: &str| match cwd {
        Some(c) => {
            let r = shown(c, f);
            if r.is_empty() { ".".to_string() } else { r }
        }
        None => f.to_string(),
    };
    let message = match link {
        None => format!("{what} names {}, which is outside {}.", shown_at(file), shown_at(root)),
        Some((at, to)) => format!("{} is a link to {to}, outside {}; the preview never writes through a link.", shown_at(&at), shown_at(root)),
    };
    Err(refuse("ERR_PATH_TRAVERSAL", &message, Extra::run([format!("{PREVIEW} list{pf}")])))
}

/// `wornTheme(cwd, slug, again, without)`: the theme a new app or preview
/// wears, loaded, or a refusal naming the themes there are.
pub fn worn_theme(cwd: &str, slug: &str, again: &dyn Fn(Option<&str>) -> String, without: &str) -> Result<(), ApiError> {
    use crate::commands::experimental::theme_editor::settings::load_theme;
    let e = match load_theme(std::path::Path::new(cwd), slug) {
        Ok(_) => return Ok(()),
        Err(e) => e,
    };
    let mut e = match e {
        Fail::NotCloned(_) => return Err(api(e)),
        Fail::A(a) => a,
    };
    if e.code == "ERR_THEME_INVALID" || e.code == "ERR_THEME_LOAD" {
        return Err(e);
    }
    let mut name = slug.trim_matches(crate::cli::format::js_ws).to_lowercase();
    if let Some(r) = name.strip_prefix("@astryxdesign/theme-") {
        name = r.to_string();
    }
    for pre in ["./themes/", ".themes/", "/themes/", "themes/"] {
        if let Some(r) = name.strip_prefix(pre) {
            name = r.to_string();
            break;
        }
    }
    let name = name.trim_end_matches('/').to_string();
    let themes = edited_themes(cwd)?;
    if name.is_empty() {
        let mut run: Vec<String> = themes.iter().map(|t| again(Some(t))).collect();
        run.push(format!("{}  # {without}", again(None)));
        let message = e.message.trim_end().strip_suffix("Nothing was changed.").map(|m| m.trim_end().to_string()).unwrap_or(e.message.clone());
        return Err(refuse(if e.code.is_empty() { "ERR_INVALID_ARGUMENT" } else { &e.code }, &message, Extra::run(run)));
    }
    if !themes.contains(&name) && is_package_theme(cwd, &name) {
        let missing = name != "neutral" && !installed(cwd, &format!("@astryxdesign/theme-{name}"));
        let mut run = vec![again(None)];
        if missing {
            run.push(format!("{}  # then a theme of your own can start from it", install_line(cwd, &[format!("@astryxdesign/theme-{name}")])));
        }
        let free = crate::commands::experimental::theme_editor::settings::usable_new_name(std::path::Path::new(cwd), &format!("my-{name}"));
        run.push(format!("astryx experimental theme editor new {free} --like {name}  # a theme of your own that starts from it"));
        return Err(refuse("ERR_UNKNOWN_THEME", &format!("{slug} is a package theme, not a theme made by astryx experimental theme editor; {without}."), Extra::run(run)));
    }
    let owners: Vec<(String, String)> = next_apps_under(cwd).into_iter().filter(|(root, _)| np::exists(&theme_files(root, &name).settings)).collect();
    if !themes.contains(&name) && !owners.is_empty() {
        let holders: Vec<String> = owners.iter().map(|(root, _)| format!("{}/themes/{name}/", shown(cwd, root))).collect();
        return Err(refuse(
            "ERR_UNKNOWN_THEME",
            &format!("There is no theme \"{slug}\" under themes/ here; {} {} it, in the app that uses it.", holders.join(", "), if owners.len() > 1 { "hold" } else { "holds" }),
            Extra::run(owners.iter().map(|(root, _)| format!("{} && {}", cd_to(&shown(cwd, root)), again(Some(&name)))).collect::<Vec<_>>()),
        ));
    }
    let near = if themes.contains(&name) { vec![name.clone()] } else { crate::commands::experimental::theme_editor::names::nearest(&name, &themes, 3) };
    if !near.is_empty() {
        return Err(refuse("ERR_UNKNOWN_THEME", &format!("There is no theme \"{slug}\" under themes/."), Extra::run(near.iter().map(|n| again(Some(n))).collect::<Vec<_>>())));
    }
    let show = "astryx experimental theme editor show ";
    for s in e.suggestions.iter_mut() {
        if let Some(t) = s.name.strip_prefix(show).map(String::from) {
            if themes.contains(&t) {
                *s = crate::cli::command::Suggestion::new(again(Some(&t)), "do this instead");
            }
        }
    }
    Err(e)
}

/// `installed(cwd, pkg)`: a package's folder is in a node_modules of the
/// project or above it.
fn installed(cwd: &str, pkg: &str) -> bool {
    crate::discovery::paths::find_node_modules_package(cwd, pkg).is_some()
}

/// `isPackageTheme(cwd, name)`: the neutral base or a base theme this CLI
/// knows, or an installed `@astryxdesign/theme-<name>`.
fn is_package_theme(cwd: &str, name: &str) -> bool {
    let mut c = name.chars();
    if !(c.next().map_or(false, |f| f.is_ascii_lowercase()) && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '-')) {
        return false;
    }
    let base_dir = crate::commands::template::fsutil::path_str(&crate::cli::env::cli_root().join("assets").join("templates").join("themes"));
    let bases = if np::exists(&base_dir) { np::list_dir(&base_dir).unwrap_or_default() } else { vec!["neutral".to_string()] };
    bases.iter().any(|b| b == name) || installed(cwd, &format!("@astryxdesign/theme-{name}"))
}

/// A new starter app: its folder and every file it writes.
pub struct Plan {
    pub root: String,
    pub writes: Vec<(String, Vec<u8>)>,
}

/// `addTakes(cwd, null)`: whether `preview add` takes its usual folder.
fn add_takes(cwd: &str) -> bool {
    let retry = |_: Option<&str>| String::new();
    preview_dir(cwd, None, DirOpts { write: true, retry: Some(&retry), ..Default::default() }).is_ok()
}

/// `starterLayout(text)`: the starter's root layout with a title and a
/// description of its own.
fn starter_layout(text: &str) -> String {
    let title = regress::Regex::new(r"title: '[^']*'").expect("pattern");
    let desc = regress::Regex::new(r"description:\s*'[^']*'").expect("pattern");
    let replace_first = |t: &str, re: &regress::Regex, with: &str| match re.find(t) {
        Some(m) => format!("{}{with}{}", &t[..m.start()], &t[m.end()..]),
        None => t.to_string(),
    };
    let t = replace_first(text, &title, "title: 'Theme preview'");
    replace_first(&t, &desc, "description: 'An Astryx app made to preview a theme'")
}

/// `starterName(cwd, root)`: the new app's package name, from its folder's
/// path in the project.
fn starter_name(cwd: &str, root: &str) -> String {
    let rel = {
        let r = np::relative(cwd, root);
        if r.is_empty() { np::basename(root) } else { r }
    };
    let segs: Vec<String> = rel
        .split('/')
        .map(|seg| seg.chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' { c.to_string() } else { format!("_{:x}_", c as u32) }).collect())
        .collect();
    format!("astryx-theme-preview-{}", segs.join("."))
}

/// `starterPackageJson(text, dependencies, name)`.
fn starter_package_json(text: &str, dependencies: &[(String, String)], name: &str) -> String {
    let pinned = text.replace("{{astryxVersion}}", &crate::cli::env::cli_version());
    let mut pkg: Value = serde_json::from_str(&pinned).unwrap_or(Value::Null);
    if let Value::Object(m) = &mut pkg {
        m.insert("name".into(), Value::String(name.to_string()));
        let mut deps: Vec<(String, Value)> = m.get("dependencies").and_then(|d| d.as_object()).map(|d| d.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
        for (k, v) in dependencies {
            match deps.iter_mut().find(|(x, _)| x == k) {
                Some(e) => e.1 = Value::String(v.clone()),
                None => deps.push((k.clone(), Value::String(v.clone()))),
            }
        }
        deps.sort_by(|a, b| crate::text::compare_text::compare_text(&a.0, &b.0));
        m.insert("dependencies".into(), Value::Object(deps.into_iter().collect::<Map<String, Value>>()));
    }
    format!("{}\n", crate::json::stringify(&pkg, 2))
}

/// `planStarterApp(cwd, where, extra, dependencies, slug)`: the files a new
/// starter app writes into `where`, checked before anything is written.
pub fn plan_starter_app(cwd: &str, where_: &str, extra: &[(String, Vec<u8>)], dependencies: &[(String, String)], slug: Option<&str>) -> Result<Plan, ApiError> {
    let again = |p: Option<&str>| app_command(&p.map(String::from).unwrap_or_else(|| free_app_folder(cwd)), slug);
    let repaired = |p: Option<&str>| match p {
        None => again(None),
        Some(p) => {
            let at = np::resolve(&[cwd, p]);
            again(Some(&shown(cwd, &free_folder(cwd, &np::dirname(&at), &np::basename(&at)))))
        }
    };
    check_folder_name(where_, "The app folder", &repaired)?;
    let root = match crate::discovery::path_safety::assert_within(&np::resolve(&[cwd, where_]), cwd, true, "the app folder") {
        Ok(r) => r,
        Err(_) => return Err(refuse("ERR_PATH_TRAVERSAL", &format!("{where_} is outside the project; make the app inside the project folder."), Extra::run([again(None)]))),
    };
    let free_near = |dir: &str| {
        if dir == cwd {
            free_app_folder(cwd)
        } else {
            shown(cwd, &free_folder(cwd, &np::dirname(dir), &format!("{}-preview", np::basename(dir))))
        }
    };
    let name = shown_dir(cwd, &root);
    let routes: Vec<String> = apps_over(cwd, &root)
        .iter()
        .flat_map(|a| [np::join2(a, "app"), np::join(&[a, "src", "app"])])
        .filter(|r| std::fs::metadata(r).map(|m| m.is_dir()).unwrap_or(false))
        .collect();
    let in_routes = routes.iter().find(|r| root == **r || root.starts_with(&format!("{r}/")));
    let why = reserved_folder(cwd, &root)
        .or_else(|| in_routes.map(|r| format!("it is inside the routes folder {}/, where Next would serve the new app's files as pages of that app", shown_dir(cwd, r))))
        .or_else(|| same_case_sibling(&root).map(|t| format!("{}/ differs from it only in case, and on macOS and Windows they are one folder", shown_dir(cwd, &t))));
    if let Some(why) = why {
        let free = free_app_folder(cwd);
        let mut run = vec![again(Some(&free))];
        if add_takes(cwd) {
            run.push(format!("{PREVIEW} add  # the preview inside this app instead"));
        }
        return Err(refuse("ERR_INVALID_ARGUMENT", &format!("{name} is no place for a new app: {why}."), Extra::run(run)));
    }
    let st = std::fs::symlink_metadata(&root).ok();
    if st.as_ref().map_or(false, |m| m.file_type().is_symlink()) && !np::exists(&root) {
        let to = std::fs::read_link(&root).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        return Err(refuse("ERR_FILE_EXISTS", &format!("{name} is a link to {to}, which does not exist."), Extra::run([again(Some(&free_near(&root)))])));
    }
    if st.is_some() && np::exists(&root) && !std::fs::metadata(&root).map(|m| m.is_dir()).unwrap_or(false) {
        return Err(refuse("ERR_FILE_EXISTS", &format!("{name} is a file; the app goes in a folder."), Extra::run([again(Some(&free_near(&root)))])));
    }
    if np::exists(&root) && np::list_dir(&root).unwrap_or_default().iter().any(|e| !IGNORABLE.contains(&e.as_str())) {
        return Err(refuse(
            "ERR_FILE_EXISTS",
            &format!("{name} exists and is not empty; a starter app goes only into a new or empty folder. Choose another name, or empty the folder."),
            Extra::run([again(Some(&free_near(&root)))]),
        ));
    }
    let starter = starter_dir();
    let mut writes: Vec<(String, Vec<u8>)> = Vec::new();
    fn walk(from: &str, starter: &str, root: &str, cwd: &str, dependencies: &[(String, String)], writes: &mut Vec<(String, Vec<u8>)>) -> Result<(), ApiError> {
        for e in np::read_dir(from).unwrap_or_default() {
            let src = np::join2(from, &e.name);
            if e.is_dir {
                walk(&src, starter, root, cwd, dependencies, writes)?;
            } else if e.name != "README.md" {
                let rel = np::relative(starter, &src);
                let target = if rel == "gitignore" { ".gitignore".to_string() } else { rel.clone() };
                let file = confined(&np::join2(root, &target), root, "a starter app file", None, "")?;
                let text = std::fs::read_to_string(&src).unwrap_or_default();
                let text = match rel.as_str() {
                    "package.json" => starter_package_json(&text, dependencies, &starter_name(cwd, root)),
                    "src/app/page.tsx" => STARTER_HOME.to_string(),
                    "src/app/layout.tsx" => starter_layout(&text),
                    _ => text,
                };
                writes.push((file, text.into_bytes()));
            }
        }
        Ok(())
    }
    walk(&starter, &starter, &root, cwd, dependencies, &mut writes)?;
    for (rel, text) in extra {
        writes.push((confined(&np::join2(&root, rel), &root, "an app file", None, "")?, text.clone()));
    }
    Ok(Plan { root, writes })
}

/// `writeStarterApp(cwd, plan, again)`: the app written into a temp folder
/// beside it, then moved into place, so a failure leaves nothing behind.
pub fn write_starter_app(cwd: &str, plan: &Plan, again: &dyn Fn(&str) -> String) -> Result<Vec<String>, ApiError> {
    let root = &plan.root;
    let parent = np::dirname(root);
    let mut made: Vec<String> = Vec::new();
    let mut d = parent.clone();
    while !np::exists(&d) {
        made.push(d.clone());
        d = np::dirname(&d);
    }
    let mut tmp: Option<String> = None;
    let mut moved_in: Vec<String> = Vec::new();
    let result: std::io::Result<()> = (|| {
        std::fs::create_dir_all(&parent)?;
        let t = make_temp_dir(&parent)?;
        tmp = Some(t.clone());
        for (file, text) in &plan.writes {
            let at = np::join2(&t, &np::relative(root, file));
            std::fs::create_dir_all(np::dirname(&at))?;
            std::fs::write(&at, text)?;
        }
        if !np::exists(root) {
            std::fs::rename(&t, root)?;
            tmp = None;
        } else {
            for e in np::list_dir(&t).unwrap_or_default() {
                let to = np::join2(root, &e);
                if np::exists(&to) {
                    return Err(std::io::Error::from_raw_os_error(libc::EEXIST));
                }
                std::fs::rename(np::join2(&t, &e), &to)?;
                moved_in.push(to);
            }
            std::fs::remove_dir(&t)?;
            tmp = None;
        }
        Ok(())
    })();
    if let Err(e) = result {
        for m in &moved_in {
            let _ = std::fs::remove_dir_all(m).or_else(|_| std::fs::remove_file(m));
        }
        if let Some(t) = &tmp {
            let _ = std::fs::remove_dir_all(t);
        }
        for d in &made {
            let _ = std::fs::remove_dir(d);
        }
        let code = super::lock::io_code(&e);
        if code == "EEXIST" || e.raw_os_error() == Some(libc::ENOTEMPTY) {
            return Err(refuse(
                "ERR_FILE_EXISTS",
                &format!("{} was filled by something else while the app was written, so the app was not put there.", shown_dir(cwd, root)),
                Extra::run([again(&shown(cwd, &free_folder(cwd, &np::dirname(root), &np::basename(root))))]),
            ));
        }
        return Err(refuse(
            "ERR_WRITE_FAILED",
            &format!("The app could not be written ({code}); nothing of it was left in {}.", shown_dir(cwd, root)),
            Extra::run([format!("{}  # once the cause is fixed", again(&shown_dir(cwd, root)))]),
        ));
    }
    let mut files: Vec<String> = plan.writes.iter().map(|(f, _)| shown(cwd, f)).collect();
    files.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    Ok(files)
}

/// `fs.mkdtempSync(path.join(parent, '.astryx-app-'))`.
fn make_temp_dir(parent: &str) -> std::io::Result<String> {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) ^ ((crate::host::process::id() as u64) << 20);
    for _ in 0..100 {
        let tag: String = (0..6)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                CHARS[((seed >> 33) % CHARS.len() as u64) as usize] as char
            })
            .collect();
        let dir = np::join2(parent, &format!(".astryx-app-{tag}"));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::from_raw_os_error(libc::EEXIST))
}

/// `previewApp(dir, options)` at the project root: the app, its pages and
/// its route.
pub fn preview_app(cwd: &str, dir: Option<&str>, theme: Option<&str>) -> Result<Value, ApiError> {
    let Some(dir) = dir.filter(|d| !d.trim_matches(crate::cli::format::js_ws).is_empty()) else {
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            "Name the folder for the new app: a new or empty folder inside the current one.",
            Extra::run([app_command(&free_app_folder(cwd), None)]),
        ));
    };
    let slug = theme.map(super::preview_cmd::unlabeled_theme_name);
    if let Some(slug) = slug.as_deref() {
        require_project(cwd)?;
        worn_theme(cwd, slug, &|t| app_command(dir, t), "leave out --theme and the app wears the neutral theme")?;
    }
    use crate::commands::experimental::theme_editor::cache::open_project;
    let project = open_project(std::path::Path::new(cwd)).or_else(|_| open_project(&crate::cli::env::cli_root())).map_err(api)?;
    plan_starter_app(cwd, dir, &[], &[], slug.as_deref())?;
    if slug.is_some() {
        // TEMP: copying the theme into the new app (its folder, its fonts and
        // the packages its source imports) is not ported yet.
        return Err(ApiError::new("astryx-rs: not cloned yet: preview app --theme with a theme that loads", "ERR_UNKNOWN"));
    }
    let route_dir = "src/app/theme-preview";
    let pages: Vec<(String, String, String)> = vec![
        ("overview".into(), "Overview".into(), overview_page_source(&project, None, false)),
        ("components".into(), "Components".into(), components_page_source(&project, None, None).map_err(api)?),
    ];
    let mut preview: Vec<(String, String)> = pages.iter().map(|(id, _, src)| (format!("{PAGES_DIR}/{id}.tsx"), src.clone())).collect();
    let page_list: Vec<(String, String, String)> = pages.iter().map(|(id, label, _)| (id.clone(), label.clone(), format!("{PAGES_DIR}/{id}"))).collect();
    preview.push(("page.tsx".into(), preview_route_source(&page_list, None, &format!("{PREVIEW} app"))));
    let mut data = Map::new();
    data.insert("version".into(), Value::from(1));
    data.insert("theme".into(), Value::Null);
    data.insert(
        "pages".into(),
        Value::Array(
            page_list
                .iter()
                .map(|(id, label, file)| {
                    let mut m = Map::new();
                    m.insert("id".into(), Value::String(id.clone()));
                    m.insert("label".into(), Value::String(label.clone()));
                    m.insert("file".into(), Value::String(file.clone()));
                    Value::Object(m)
                })
                .collect(),
        ),
    );
    let mut files: Vec<Value> = preview.iter().map(|(rel, _)| Value::String(rel.clone())).collect();
    files.push(Value::String(PREVIEW_DATA.into()));
    data.insert("files".into(), Value::Array(files));
    data.insert("hashes".into(), Value::Object(preview.iter().map(|(rel, t)| (rel.clone(), Value::String(digest(t)))).collect()));
    let mut extra: Vec<(String, Vec<u8>)> = preview.iter().map(|(rel, t)| (format!("{route_dir}/{rel}"), t.clone().into_bytes())).collect();
    extra.push((format!("{route_dir}/{PREVIEW_DATA}"), format!("{}\n", crate::json::stringify(&Value::Object(data), 2)).into_bytes()));
    let plan = plan_starter_app(cwd, dir, &extra, &[], None)?;
    let files = write_starter_app(cwd, &plan, &|d| app_command(d, None))?;
    let folder = shown_dir(cwd, &plan.root);
    let mut notes: Vec<Value> = Vec::new();
    if plan.root != cwd && !crate::discovery::release::is_outside_project(cwd) && np::exists(&np::join2(cwd, "tsconfig.json")) {
        notes.push(Value::String(format!("add \"{folder}\" to \"exclude\" in this project's tsconfig.json, so its own type check leaves the new app out")));
    }
    let mut d = Map::new();
    d.insert("folder".into(), Value::String(folder.clone()));
    d.insert("theme".into(), Value::Null);
    d.insert("pages".into(), Value::Array(page_list.iter().map(|(id, _, _)| Value::String(id.clone())).collect()));
    d.insert("urls".into(), Value::Object(page_list.iter().map(|(id, _, _)| (id.clone(), Value::String(format!("/theme-preview?page={id}")))).collect()));
    d.insert("files".into(), Value::Array(files.into_iter().map(Value::String).collect()));
    d.insert("notes".into(), Value::Array(notes));
    d.insert("open".into(), Value::String(format!("{} && npm install && npm run dev, then open /theme-preview", cd_to(&folder))));
    let mut r = Map::new();
    r.insert("type".into(), Value::String("themeEdit.previewApp".into()));
    r.insert("data".into(), Value::Object(d));
    let _ = quote_command_argument;
    Ok(Value::Object(r))
}

/// `fromHere(r, from)`: a new app's folder and its open line as they work
/// from where the command ran.
pub fn from_here(mut r: Value, root: &str, from: &str) -> Value {
    if np::resolve1(from) == root {
        return r;
    }
    let Some(d) = r.get_mut("data").and_then(|d| d.as_object_mut()) else { return r };
    let Some(folder) = d.get("folder").and_then(|f| f.as_str()).map(String::from) else { return r };
    let here = {
        let x = np::relative(from, &np::join2(root, &folder));
        if x.is_empty() { ".".to_string() } else { x }
    };
    let cd_arg = quote_command_argument(&if here.starts_with('-') { format!("./{here}") } else { here.clone() });
    d.insert("folder".into(), Value::String(here));
    if let Some(open) = d.get("open").and_then(|o| o.as_str()).map(String::from) {
        let re = regress::Regex::new(r"^cd \S+ &&").expect("pattern");
        let replaced = match re.find(&open) {
            Some(m) => format!("cd {cd_arg} &&{}", &open[m.end()..]),
            None => open,
        };
        d.insert("open".into(), Value::String(replaced));
    }
    r
}

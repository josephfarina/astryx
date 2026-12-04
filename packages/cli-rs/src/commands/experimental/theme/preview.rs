//! The in-app theme preview: where it goes and what it holds. Ports of
//! api/theme-edit/_preview-app.mjs (`previewDir`, `checkFolderName`,
//! `checkPlacement`, `readPreview`, the folder finders) and the preview half
//! of _adapter.mjs (`atRoot`, `inProject`, `previewCommandsFrom`).

use super::context::{core_app, edited_themes, project_root, refuse, theme_files, Extra};
use super::folders::{free_app_folder, reserved_folder, same_case_sibling, shown};
use super::next_config::{read_next_config, Setting};
use crate::commands::template::ApiError;
use crate::discovery::nodepath as np;
use crate::discovery::next_routes::{nested_root_layouts, next_route_folders, same_url_page, url_segments};
use crate::discovery::package_manager::quote_command_argument;
use crate::json::Value;
use std::path::Path;

pub const PREVIEW: &str = "astryx experimental theme preview";
pub const PREVIEW_DATA: &str = "theme-preview.json";
pub const PAGES_DIR: &str = "_pages";
pub const LEGACY_PAGES_DIR: &str = "pages";
pub const PENDING: &str = ".theme-preview.pending.json";

/// A command again with another --path (`Retry`).
pub type Retry<'a> = &'a dyn Fn(Option<&str>) -> String;

/// `shownDir(cwd, dir)`.
pub fn shown_dir(cwd: &str, dir: &str) -> String {
    let s = shown(cwd, dir);
    if s.is_empty() {
        ".".into()
    } else {
        s
    }
}

fn is_dir(p: &str) -> bool {
    std::fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

fn under(dir: &str, root: &str) -> bool {
    dir.starts_with(&format!("{root}/"))
}

/// `readRegularFile(file, 'utf8')`: the text of a regular file; `ENOTREG`
/// for anything else.
pub fn read_regular_file(file: &str) -> Result<String, String> {
    let meta = std::fs::metadata(file).map_err(|e| super::lock::io_code(&e))?;
    if !meta.is_file() {
        return Err("ENOTREG".into());
    }
    let bytes = std::fs::read(file).map_err(|e| super::lock::io_code(&e))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// `appCommand(folder, theme)`: `preview app` for a folder, as a shell runs it.
pub fn app_command(folder: &str, theme: Option<&str>) -> String {
    let flags = theme.map(|t| format!(" --theme {}", quote_command_argument(t))).unwrap_or_default();
    if folder.starts_with('-') {
        format!("{PREVIEW} app{flags} -- {}", quote_command_argument(folder))
    } else {
        format!("{PREVIEW} app {}{flags}", quote_command_argument(folder))
    }
}

/// `cdTo(folder)`.
pub fn cd_to(folder: &str) -> String {
    format!("cd {}", quote_command_argument(&if folder.starts_with('-') { format!("./{folder}") } else { folder.to_string() }))
}

/// `appsOver(cwd, dir)[0]`: the nearest app that holds `dir`.
fn owner_app(cwd: &str, dir: &str) -> String {
    let root = format!("{}/", np::resolve1(cwd).trim_end_matches('/'));
    let mut at = np::dirname(&np::resolve1(dir));
    while at.starts_with(&root) {
        if crate::discovery::next_routes::next_app_at(Path::new(&at)) {
            return at;
        }
        at = np::dirname(&at);
    }
    cwd.to_string()
}

/// `holdsApp(cwd, dir)`.
pub fn holds_app(cwd: &str, dir: &str) -> bool {
    dir == cwd
        || dir == np::join2(cwd, "src")
        || dir == np::join2(cwd, "app")
        || dir == np::join(&[cwd, "src", "app"])
        || np::exists(&np::join2(dir, "package.json"))
}

/// `nextAppsUnder(cwd)`: the Next apps in folders below.
pub(crate) fn next_apps_under(cwd: &str) -> Vec<(String, String)> {
    fn walk(dir: &str, depth: usize, out: &mut Vec<(String, String)>) {
        if depth > 3 || out.len() >= 10 {
            return;
        }
        let Some(entries) = np::read_dir(dir) else { return };
        for e in entries {
            if !e.is_dir || e.name == "node_modules" || e.name.starts_with('.') {
                continue;
            }
            let sub = np::join2(dir, &e.name);
            match next_routes_of(&sub) {
                Some(routes) => out.push((sub, routes)),
                None => walk(&sub, depth + 1, out),
            }
        }
    }
    let mut out = Vec::new();
    walk(cwd, 1, &mut out);
    out.sort_by(|a, b| crate::cli::collate::compare_text(&a.0, &b.0));
    out
}

/// `nextRoutesOf(dir)`: a Next app's routes folder with a root layout.
pub fn next_routes_of(dir: &str) -> Option<String> {
    if !crate::discovery::next_routes::next_app_at(Path::new(dir)) {
        return None;
    }
    for r in ["app", "src/app"] {
        let routes = np::join2(dir, r);
        if !is_dir(&routes) {
            continue;
        }
        let has_layout = np::list_dir(&routes).unwrap_or_default().iter().any(|f| {
            f.strip_prefix("layout.").map_or(false, |ext| matches!(ext, "tsx" | "ts" | "jsx" | "js"))
        });
        if has_layout || !nested_root_layouts(Path::new(&routes)).is_empty() {
            return Some(routes);
        }
    }
    None
}

/// `checkFolderName(where, what, retry)`.
pub(crate) fn check_folder_name(where_: &str, what: &str, retry: Retry) -> Result<(), ApiError> {
    let drive = where_.len() >= 2 && where_.as_bytes()[0].is_ascii_alphabetic() && where_.as_bytes()[1] == b':';
    if where_.contains('\\') || drive {
        let fixed = where_.replace('\\', "/");
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &format!("{what} {where_} uses Windows path syntax; folders here are separated by \"/\"."),
            Extra { run: vec![retry(if drive { None } else { Some(&fixed) }).into()], ..Default::default() },
        ));
    }
    if where_.starts_with('~') {
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &format!("{what} {where_} starts with \"~\", which is not your home folder here; name the folder from the project."),
            Extra { run: vec![retry(None).into()], ..Default::default() },
        ));
    }
    let trimmed = where_.trim_matches(crate::cli::format::js_ws);
    if trimmed != where_ {
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &format!("{what} \"{where_}\" starts or ends with white space."),
            Extra { run: vec![retry(if trimmed.is_empty() { None } else { Some(trimmed) }).into()], ..Default::default() },
        ));
    }
    if where_.split(['\\', '/']).any(|seg| seg.len() > 255) {
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &format!("{what} has a folder name longer than 255 bytes, which the file system does not allow."),
            Extra { run: vec![retry(None).into()], ..Default::default() },
        ));
    }
    Ok(())
}

/// `INTERCEPT`: `(.)x`, `(..)x`, `(...)x`.
fn intercept(seg: &str) -> bool {
    let Some(rest) = seg.strip_prefix('(') else { return false };
    let dots = rest.chars().take_while(|c| *c == '.').count();
    (1..=3).contains(&dots) && rest[dots..].starts_with(')')
}

/// `unroutedSegment(app, dir)`.
fn unrouted_segment(app: &str, dir: &str) -> Option<String> {
    let rel = np::relative(app, dir);
    let seg = rel.split('/').find(|x| x.starts_with(['_', '@', '[']) || intercept(x))?;
    if intercept(seg) {
        return Some(format!(
            "Next reads the folder {seg} as an intercepting route ((.), (..) and (...) folders show another route's page), not a URL of its own, and a page there breaks the app"
        ));
    }
    Some(format!(
        "Next does not serve the folder {seg} at a URL of its own (_private folders are never routed, @slot and [param] folders are not plain URL segments)"
    ))
}

/// `twinBeside(dir)`.
fn twin_beside(dir: &str) -> bool {
    let name = np::basename(dir);
    np::list_dir(&np::dirname(dir)).unwrap_or_default().iter().any(|n| *n != name && n.to_lowercase() == name.to_lowercase())
}

/// `/^[A-Za-z0-9._~!$&'()+,;=@-]+$/`.
fn plain_segment(seg: &str) -> bool {
    !seg.is_empty() && seg.chars().all(|c| c.is_ascii_alphanumeric() || "._~!$&'()+,;=@-".contains(c))
}

/// A folder name a plain URL takes: accents dropped, other runs a dash.
fn url_slug(seg: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let stripped: String = seg.nfd().filter(|c| !('\u{0300}'..='\u{036f}').contains(c)).collect();
    let mut out = String::new();
    let mut dash = false;
    for c in stripped.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            out.push(c);
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    let s = out.trim_matches('-').to_lowercase();
    if s.is_empty() {
        "theme-preview".into()
    } else {
        s
    }
}

fn layout_file(f: &str) -> bool {
    f.strip_prefix("layout.").map_or(false, |ext| matches!(ext, "tsx" | "ts" | "jsx" | "js"))
}

/// `checkPlacement(cwd, dir, where, retry)`: refuse a folder where the
/// preview would not be served as reported, or would break the app.
fn check_placement(cwd: &str, dir: &str, where_: &str, retry: Retry) -> Result<(), ApiError> {
    let owner = owner_app(cwd, dir);
    if owner != cwd {
        let rebased = |p: Option<&str>| retry(p.map(|p| shown(cwd, &np::resolve(&[&owner, p]))).as_deref());
        return check_placement(&owner, dir, where_, &rebased);
    }
    let routes_folder = next_route_folders(Path::new(cwd)).app;
    let served = routes_folder.map(|r| np::join2(cwd, r));
    let fallback = retry(Some(&match &served {
        Some(s) => shown(cwd, &np::join2(s, "theme-preview")),
        None => "app/theme-preview".to_string(),
    }));
    let run = |v: Vec<String>| Extra { run: super::context::lines(v), ..Default::default() };
    if np::exists(dir) && !is_dir(dir) {
        return Err(refuse("ERR_INVALID_ARGUMENT", &format!("{where_} is a file; the preview goes in a folder of its own."), run(vec![retry(None)])));
    }
    if holds_app(cwd, dir) {
        let record = np::join2(dir, PREVIEW_DATA);
        let mut damaged = None;
        if np::exists(&record) && read_preview(cwd, dir, "").is_err() {
            damaged = Some(shown(cwd, &record));
        }
        let message = if damaged.is_some() {
            format!("{where_} holds the app itself, and an older, damaged {PREVIEW_DATA}.")
        } else if np::exists(&record) {
            format!("{where_} holds an older theme preview, in a folder that holds the app itself; move its files into a folder of their own, then add the preview there.")
        } else {
            format!("{where_} is no place for the preview: the folder holds the app itself (its root, src/, a routes folder or a package.json), and the app does not serve a preview there.")
        };
        let extra = match damaged {
            Some(d) => Extra { fix: Some(format!("give {d} another name (for example {PREVIEW_DATA}.broken), then run {PREVIEW} add")), ..Default::default() },
            None => run(if np::exists(&record) {
                vec![format!("{PREVIEW} remove --path {}", quote_command_argument(&shown_dir(cwd, dir)))]
            } else {
                vec![fallback.clone()]
            }),
        };
        return Err(refuse("ERR_INVALID_ARGUMENT", &message, extra));
    }
    let app = [np::join2(cwd, "app"), np::join(&[cwd, "src", "app"])].into_iter().find(|r| under(dir, r));
    let root_layouts: Vec<String> = served.as_ref().map(|s| nested_root_layouts(Path::new(s)).iter().map(|p| p.to_string_lossy().into_owned()).collect()).unwrap_or_default();
    let root_layout = root_layouts.iter().find(|r| under(dir, r)).cloned();
    let unrouted = app.as_ref().and_then(|app| {
        let target = match &root_layout {
            Some(rl) if under(dir, rl) => np::join2(app, &np::relative(rl, dir)),
            _ => dir.to_string(),
        };
        unrouted_segment(app, &target)
    });
    if let Some(why) = reserved_folder(cwd, dir).or(unrouted) {
        return Err(refuse("ERR_INVALID_ARGUMENT", &format!("{where_} is no place for the preview: {why}."), run(vec![fallback.clone()])));
    }
    if let Some(app) = &app {
        let rel = np::relative(app, dir);
        let segs: Vec<&str> = rel.split('/').collect();
        let group_or_param = |s: &str| (s.len() > 2 && s.starts_with('(') && s.ends_with(')')) || (s.len() > 2 && s.starts_with('[') && s.ends_with(']'));
        let odd: Vec<&str> = segs.iter().copied().filter(|s| !s.is_empty() && !group_or_param(s) && !plain_segment(s)).collect();
        if !odd.is_empty() && !np::exists(&np::join2(dir, PREVIEW_DATA)) {
            let fixed_segs: Vec<String> = segs.iter().map(|s| if odd.contains(s) { url_slug(s) } else { s.to_string() }).collect();
            let mut parts = vec![app.as_str()];
            parts.extend(fixed_segs.iter().map(|s| s.as_str()));
            let base = np::join(&parts);
            let mut fixed = base.clone();
            let mut n = 2;
            while np::exists(&fixed) || twin_beside(&fixed) || same_url_page(Path::new(cwd), Path::new(app), Path::new(&fixed)).is_some() {
                fixed = format!("{base}-{n}");
                n += 1;
            }
            return Err(refuse(
                "ERR_INVALID_ARGUMENT",
                &format!("{where_} is no place for the preview: Next does not serve the folder \"{}\" at the URL its name seems to give (a space, a letter outside A-Z, %, # or ? are no plain URL segment).", odd[0]),
                run(vec![retry(Some(&shown(cwd, &fixed)))]),
            ));
        }
    }
    if let Some(twin) = same_case_sibling(dir) {
        let base = np::dirname(&twin);
        let rel: Vec<String> = np::relative(&base, dir).split('/').map(String::from).collect();
        let both_there = rel.len() > 1 && np::exists(&np::join2(&base, &rel[0]));
        let mut free = {
            let mut parts = vec![twin.as_str()];
            parts.extend(rel[1..].iter().map(|s| s.as_str()));
            np::join(&parts)
        };
        if rel.len() == 1 || both_there {
            let start = if rel.len() == 1 { dir.to_string() } else { np::join2(&base, "theme-preview") };
            free = start.clone();
            let mut n = 2;
            while np::exists(&free) || twin_beside(&free) {
                free = format!("{start}-{n}");
                n += 1;
            }
        }
        let existing = np::exists(&np::join2(dir, PREVIEW_DATA));
        let mut lines = vec![retry(Some(&shown(cwd, &free)))];
        if existing {
            lines.push(format!("{PREVIEW} remove --path {}", quote_command_argument(&shown_dir(cwd, dir))));
        }
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &format!(
                "{where_} is no place for the preview: {}/ differs from it only in case, and on macOS and Windows they are one folder, so the project could not be checked out there.{}",
                shown_dir(cwd, &twin),
                if existing { " The preview already there can still be removed." } else { "" }
            ),
            run(lines),
        ));
    }
    let Some(app) = app else { return Ok(()) };
    if let Some(served) = served.as_ref().filter(|s| **s != app) {
        let message = if np::resolve1(&app) == np::join2(&np::resolve1(cwd), "app") {
            format!(
                "{where_} would make {}/ beside {}/, and Next serves the root app/ when both are there, so the whole app in {}/ would stop being served.",
                shown(cwd, &app),
                shown(cwd, served),
                shown(cwd, served)
            )
        } else {
            format!("{where_} is in {}/, and Next serves {}/ instead when both are there.", shown(cwd, &app), shown(cwd, served))
        };
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &message,
            run(if np::exists(&np::join2(dir, PREVIEW_DATA)) {
                vec![format!("{PREVIEW} remove --path {}", quote_command_argument(&shown_dir(cwd, dir)))]
            } else {
                vec![fallback.clone()]
            }),
        ));
    }
    if let Setting::Known(exts) = read_next_config(cwd).page_extensions {
        if !exts.iter().any(|e| e == "tsx") {
            let free = free_app_folder(cwd);
            return Err(refuse(
                "ERR_INVALID_ARGUMENT",
                &format!("next.config sets pageExtensions to {}, so Next does not serve page.tsx, the route file the preview writes.", exts.join(", ")),
                Extra {
                    fix: Some("add \"tsx\" to pageExtensions to use the preview in this app".into()),
                    run: super::context::lines(vec![
                        format!("{}  # once \"tsx\" is in pageExtensions", retry(Some(&shown(cwd, dir)))),
                        format!("{}  # or a new app of its own, with the preview", app_command(&free, None)),
                    ]),
                    ..Default::default()
                },
            ));
        }
    }
    let no_layout = served.is_none()
        || (root_layouts.is_empty() && !np::list_dir(served.as_deref().unwrap_or("")).unwrap_or_default().iter().any(|f| layout_file(f)));
    if no_layout {
        let free = free_app_folder(cwd);
        let folder = shown(cwd, served.as_deref().unwrap_or(&app));
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &format!(
                "{folder}/ has no root layout (no layout.tsx in it or in a route group){}, so Next cannot build a page in {where_}.",
                if served.is_some() { "" } else { " and is not there yet" }
            ),
            Extra {
                fix: Some(format!("add a root layout to {folder}/ to use the preview in this app")),
                run: super::context::lines(vec![format!("{}  # a new app with its own root layout and the preview", app_command(&free, None))]),
                ..Default::default()
            },
        ));
    }
    if !root_layouts.is_empty() && root_layout.is_none() {
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &format!(
                "{where_} has no root layout above it: the app's root {} in {}, so a page there would have no html, global CSS or providers.",
                if root_layouts.len() > 1 { "layouts are" } else { "layout is" },
                root_layouts.iter().map(|r| format!("{}/", shown(cwd, r))).collect::<Vec<_>>().join(", ")
            ),
            run(root_layouts.iter().map(|r| retry(Some(&shown(cwd, &np::join2(r, "theme-preview"))))).collect()),
        ));
    }
    if let Some(clash) = same_url_page(Path::new(cwd), Path::new(&app), Path::new(dir)) {
        let base = trim_number_suffix(dir);
        let mut free = format!("{base}-2");
        let mut n = 3;
        while np::exists(&free) || same_url_page(Path::new(cwd), Path::new(&app), Path::new(&free)).is_some() {
            free = format!("{base}-{n}");
            n += 1;
        }
        return Err(refuse(
            "ERR_FILE_EXISTS",
            &format!(
                "{} already serves /{} or the URLs under it, so a preview in {where_} would stop the app from building, or take that URL from it.",
                shown(cwd, &clash.to_string_lossy()),
                url_segments(Path::new(&app), Path::new(dir)).join("/")
            ),
            run(vec![retry(Some(&shown(cwd, &free)))]),
        ));
    }
    Ok(())
}

/// `dir.replace(/-\d+$/, '')`.
fn trim_number_suffix(dir: &str) -> String {
    let digits = dir.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && dir[..dir.len() - digits].ends_with('-') {
        dir[..dir.len() - digits - 1].to_string()
    } else {
        dir.to_string()
    }
}

/// A preview folder, and the routes folder it is in.
#[derive(Clone)]
pub struct At {
    pub dir: String,
    pub app: Option<String>,
}

/// How `previewDir` reads the folder.
#[derive(Default)]
pub struct DirOpts<'a> {
    pub optional: bool,
    pub write: bool,
    pub retry: Option<Retry<'a>>,
    pub theme: Option<&'a str>,
}

/// `previewDir(cwd, where, opts)`: where the preview route lives.
pub fn preview_dir(cwd: &str, where_: Option<&str>, opts: DirOpts) -> Result<Option<At>, ApiError> {
    let default_retry = |p: Option<&str>| format!("{PREVIEW} list{}", p.map(|p| format!(" --path {}", quote_command_argument(p))).unwrap_or_default());
    let retry: Retry = opts.retry.unwrap_or(&default_retry);
    let routes: Vec<String> = ["app", "src/app"].iter().map(|r| np::join2(cwd, r)).filter(|r| is_dir(r)).collect();
    let _ = &routes;
    let app_of = |dir: &str| -> Option<String> {
        let owner = owner_app(cwd, dir);
        [np::join2(&owner, "app"), np::join(&[&owner, "src", "app"])].into_iter().find(|r| under(dir, r))
    };
    let run = |v: Vec<String>| Extra { run: super::context::lines(v), ..Default::default() };
    if let Some(where_) = where_ {
        check_folder_name(where_, "--path", retry)?;
        let dir = match crate::discovery::path_safety::assert_within(&np::resolve(&[cwd, where_]), cwd, true, "--path") {
            Ok(d) => d,
            Err(_) => {
                return Err(refuse(
                    "ERR_PATH_TRAVERSAL",
                    &format!("--path {where_} is outside the project; put the preview inside the folder you run the command from."),
                    run(vec![retry(None)]),
                ))
            }
        };
        let mut blocker = None;
        let mut at = np::dirname(&dir);
        while under(&at, cwd) {
            if let Ok(m) = std::fs::metadata(&at) {
                if !m.is_dir() {
                    blocker = Some(at.clone());
                    break;
                }
            }
            at = np::dirname(&at);
        }
        if let Some(b) = blocker {
            return Err(refuse(
                "ERR_INVALID_ARGUMENT",
                &format!("--path {where_} goes through {}, which is a file, so no folder can be made there.", shown(cwd, &b)),
                run(vec![retry(Some(&shown(cwd, &np::join2(&np::dirname(&b), "theme-preview"))))]),
            ));
        }
        if np::relative(cwd, &dir).split('/').any(|seg| seg.len() > 255) {
            return Err(refuse(
                "ERR_INVALID_ARGUMENT",
                &format!("--path {where_} has a folder name longer than 255 bytes, the most a file system takes for one name."),
                run(vec![retry(None)]),
            ));
        }
        if dir.len() > 3500 {
            return Err(refuse("ERR_INVALID_ARGUMENT", &format!("--path {where_} is longer than 3,500 bytes, with the preview's files in it."), run(vec![retry(None)])));
        }
        if opts.write {
            check_placement(cwd, &dir, &format!("--path {where_}"), retry)?;
        }
        let app = app_of(&dir);
        return Ok(Some(At { dir, app }));
    }
    let candidates: Vec<String> = routes.iter().map(|r| np::join2(r, "theme-preview")).collect();
    let known = candidates.into_iter().find(|d| np::exists(&np::join2(d, PREVIEW_DATA)));
    if known.is_none() && opts.retry.is_some() {
        let recorded = all_previews(cwd);
        if recorded.len() == 1 {
            in_project_or_refuse(cwd, &recorded[0], retry)?;
            if opts.write {
                check_placement(cwd, &recorded[0], &shown_dir(cwd, &recorded[0]), retry)?;
            }
            return Ok(Some(At { dir: recorded[0].clone(), app: app_of(&recorded[0]) }));
        }
        if recorded.len() > 1 {
            return Err(refuse(
                "ERR_INVALID_ARGUMENT",
                &format!(
                    "There are {} theme previews here ({}) and none in the default place; name one with --path.",
                    recorded.len(),
                    recorded.iter().map(|d| format!("{}/", shown_dir(cwd, d))).collect::<Vec<_>>().join(", ")
                ),
                run(recorded.iter().map(|d| retry(Some(&shown_dir(cwd, d)))).collect()),
            ));
        }
        let older = [cwd.to_string(), np::join2(cwd, "src")].into_iter().find(|d| np::exists(&np::join2(d, PREVIEW_DATA)));
        if let Some(older) = older {
            if opts.write {
                check_placement(cwd, &older, &shown_dir(cwd, &older), retry)?;
            }
            return Ok(Some(At { dir: older, app: None }));
        }
    }
    let served = next_route_folders(Path::new(cwd)).app.map(|f| np::join2(cwd, f));
    let nested = match (&served, &known) {
        (Some(s), None) => nested_root_layouts(Path::new(s)).first().map(|p| p.to_string_lossy().into_owned()),
        _ => None,
    };
    let dir = known.or_else(|| served.as_ref().map(|s| np::join2(nested.as_deref().unwrap_or(s), "theme-preview")));
    let Some(dir) = dir else {
        if opts.optional {
            return Ok(None);
        }
        let apps = next_apps_under(cwd);
        let root_is_project = core_app(cwd).as_deref() == Some(np::resolve1(cwd).as_str());
        let themes_here = edited_themes(cwd).unwrap_or_default();
        let starter_theme: Option<String> = match opts.theme {
            Some(t) => themes_here.iter().find(|x| *x == t).cloned(),
            None => (themes_here.len() == 1).then(|| themes_here[0].clone()),
        };
        let theme_owner = match opts.theme {
            Some(t) if starter_theme.is_none() => apps.iter().find(|(root, _)| np::exists(&theme_files(root, t).settings)).cloned(),
            _ => None,
        };
        let message = if apps.is_empty() {
            "No app routes folder here (app/ or src/app/), so there is no app to put the preview in.".to_string()
        } else {
            format!(
                "No app routes folder here (app/ or src/app/); the Next {} below {} {}.",
                if apps.len() > 1 { "apps" } else { "app" },
                if apps.len() > 1 { "are" } else { "is" },
                apps.iter().map(|(root, _)| format!("{}/", shown(cwd, root))).collect::<Vec<_>>().join(", ")
            )
        };
        let mut lines: Vec<String> = apps
            .iter()
            .take(3)
            .map(|(root, routes)| {
                if root_is_project {
                    retry(Some(&shown(cwd, &np::join2(routes, "theme-preview"))))
                } else {
                    format!("{} && {}", cd_to(&shown(cwd, root)), retry(None))
                }
            })
            .collect();
        lines.push(match &theme_owner {
            Some((root, _)) => format!(
                "{} && {}  # a new starter app with the preview in it",
                cd_to(&shown(cwd, root)),
                app_command(&free_app_folder(root), opts.theme)
            ),
            None => format!("{}  # a new starter app with the preview in it", app_command(&free_app_folder(cwd), starter_theme.as_deref())),
        });
        return Err(refuse("ERR_NOT_FOUND", &message, run(lines)));
    };
    in_project_or_refuse(cwd, &dir, retry)?;
    if opts.write {
        check_placement(cwd, &dir, &format!("{}/", shown_dir(cwd, &dir)), retry)?;
    }
    let app = app_of(&dir);
    Ok(Some(At { dir, app }))
}

/// `inProjectOrRefuse(cwd, dir, retry)`: a preview folder that leads out
/// of the project through a link is refused.
fn in_project_or_refuse(cwd: &str, dir: &str, retry: Retry) -> Result<(), ApiError> {
    let within = |d: &str| crate::discovery::path_safety::assert_within(d, cwd, true, "the preview folder").is_ok();
    if within(dir) {
        return Ok(());
    }
    let mut free = format!("{dir}-2");
    let mut n = 3;
    while np::exists(&free) {
        free = format!("{dir}-{n}");
        n += 1;
    }
    let line = if within(&np::dirname(dir)) {
        retry(Some(&shown(cwd, &free)))
    } else {
        format!("{}  # a new app of its own, inside this folder", app_command(&free_app_folder(cwd), None))
    };
    Err(refuse(
        "ERR_PATH_TRAVERSAL",
        &format!("{}/ leads outside the project through a link; the preview stays inside the folder you run the command from.", shown_dir(cwd, dir)),
        Extra { run: super::context::lines(vec![line]), ..Default::default() },
    ))
}

/// The preview's record (`PreviewData`), as read.
pub struct PreviewData {
    pub raw: Value,
    pub theme: Option<String>,
    /// `{id, label, file}` for each page.
    pub pages: Vec<(String, String, String)>,
    pub files: Vec<String>,
}

/// `previewProblem(d)`: what is wrong with a record's shape, or none.
pub fn preview_problem(d: &Value) -> Option<String> {
    let q = |v: &Value| crate::json::stringify(v, 0);
    let undefined_or = |v: Option<&Value>| v.map(q).unwrap_or_else(|| "undefined".into());
    let Some(m) = d.as_object() else { return Some("it is not a JSON object".into()) };
    if m.get("version").and_then(|v| v.as_f64()) != Some(1.0) {
        return Some(format!("\"version\" is {}, not 1", undefined_or(m.get("version"))));
    }
    if m.get("theme").map_or(false, |t| !t.is_null() && !t.is_string()) {
        return Some("\"theme\" is not a theme name or null".into());
    }
    let Some(pages) = m.get("pages").and_then(|p| p.as_array()) else { return Some("\"pages\" is not a list".into()) };
    let Some(files) = m.get("files").and_then(|p| p.as_array()) else { return Some("\"files\" is not a list".into()) };
    if let Some(p) = m.get("parents") {
        let ok = p.as_f64().map_or(false, |n| n.fract() == 0.0 && (0.0..=20.0).contains(&n));
        if !ok {
            return Some("\"parents\" is not a small whole number".into());
        }
    }
    let mut ids: Vec<String> = Vec::new();
    for p in pages {
        let Some(o) = p.as_object() else { return Some("\"pages\" holds an entry that is not an object".into()) };
        let id = o.get("id");
        let id_ok = id.and_then(|v| v.as_str()).map_or(false, |s| {
            let mut c = s.chars();
            c.next().map_or(false, |f| f.is_ascii_lowercase() || f.is_ascii_digit()) && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '-')
        });
        if !id_ok {
            return Some(format!("the page id {} is not lowercase letters, digits and dashes", undefined_or(id)));
        }
        let id = id.and_then(|v| v.as_str()).unwrap_or("");
        if !o.get("label").map_or(false, |l| l.is_string()) {
            return Some(format!("the page {id} has no text label"));
        }
        let file = o.get("file").and_then(|v| v.as_str());
        if file != Some(&format!("{PAGES_DIR}/{id}")) && file != Some(&format!("{LEGACY_PAGES_DIR}/{id}")) {
            return Some(format!("the page {id} names the file {}, not {PAGES_DIR}/{id}", undefined_or(o.get("file"))));
        }
        if ids.iter().any(|x| x == id) {
            return Some(format!("the page {id} is listed twice"));
        }
        ids.push(id.to_string());
    }
    for f in files {
        let bad = match f.as_str() {
            None => true,
            Some(s) => {
                s.is_empty()
                    || s.contains('\\')
                    || s.starts_with('/')
                    || (s.len() >= 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1] == b':')
                    || s.split('/').any(|x| x.is_empty() || x == ".")
            }
        };
        if bad {
            return Some(format!("\"files\" holds {}, which is not a file path relative to the folder", q(f)));
        }
        if f.as_str().map_or(false, |s| s.split('/').any(|x| x == "..")) {
            return Some(format!(
                "\"files\" holds {}, which leads outside the folder ({PREVIEW} remove drops it and deletes nothing outside)",
                q(f)
            ));
        }
    }
    if let Some(h) = m.get("hashes").filter(|h| !h.is_null()) {
        let ok = h.as_object().map_or(false, |o| o.values().all(|v| v.is_string()));
        if !ok {
            return Some("\"hashes\" is not a map of file to hash".into());
        }
    }
    None
}

/// `damagedPreview(cwd, dir, why, pf)`.
fn damaged_preview(cwd: &str, dir: &str, why: &str, pf: &str) -> ApiError {
    let folder = shown_dir(cwd, dir);
    let record = format!("{folder}/{PREVIEW_DATA}");
    let fix = if holds_app(cwd, dir) {
        format!("fix {record} by hand, or give it another name (for example {PREVIEW_DATA}.broken): the folder holds your app, so keep the folder as it is; then add the preview in its own folder with {PREVIEW} add")
    } else {
        format!("fix {record} by hand; or give the folder a new name that starts with _ (Next does not serve such a folder, and nothing in it is lost), then run {PREVIEW} add{pf} again")
    };
    refuse(
        "ERR_THEME_INVALID",
        &format!("{record} is damaged: {why}. It lists the preview's pages and the files it wrote, so the preview commands leave the folder alone until it is fixed."),
        Extra { fix: Some(fix), ..Default::default() },
    )
}

/// `readPreview(cwd, dir, pf, {dropped})`: the record, none when the folder
/// has none, a refusal when it is unreadable or of the wrong shape.
pub fn read_preview_dropping(cwd: &str, dir: &str, pf: &str, mut dropped: Option<&mut Vec<String>>) -> Result<Option<PreviewData>, ApiError> {
    let text = match read_regular_file(&np::join2(dir, PREVIEW_DATA)) {
        Ok(t) => t,
        Err(code) if code == "ENOENT" || code == "ENOTDIR" => return Ok(None),
        Err(code) => {
            let why = if code == "ENOTREG" {
                "it is not a regular file (a pipe, a device or a folder), so it is never read".to_string()
            } else {
                format!("it cannot be read ({code})")
            };
            return Err(damaged_preview(cwd, dir, &why, pf));
        }
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut data = match crate::commands::doctor::jsonerr::json_parse_error(text) {
        Some(m) => return Err(damaged_preview(cwd, dir, &format!("it is not valid JSON ({m})"), pf)),
        None => serde_json::from_str::<Value>(text).unwrap_or(Value::Null),
    };
    if let (Some(dropped), Some(files)) = (dropped.as_deref_mut(), data.get_mut("files").and_then(|f| f.as_array_mut())) {
        let outside = |f: &Value| f.as_str().map_or(false, |s| s.split('/').any(|x| x == ".."));
        for f in files.iter().filter(|f| outside(f)) {
            dropped.push(f.as_str().unwrap_or("").to_string());
        }
        files.retain(|f| !outside(f));
    }
    if let Some(p) = preview_problem(&data) {
        return Err(damaged_preview(cwd, dir, &p, pf));
    }
    let mut files: Vec<String> = Vec::new();
    for f in data["files"].as_array().unwrap() {
        let s = f.as_str().unwrap_or("").to_string();
        if !files.contains(&s) {
            files.push(s);
        }
    }
    let pages = data["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["id"].as_str().unwrap_or("").to_string(), p["label"].as_str().unwrap_or("").to_string(), p["file"].as_str().unwrap_or("").to_string()))
        .collect();
    Ok(Some(PreviewData { theme: data.get("theme").and_then(|t| t.as_str()).map(String::from), pages, files, raw: data }))
}

pub fn read_preview(cwd: &str, dir: &str, pf: &str) -> Result<Option<PreviewData>, ApiError> {
    read_preview_dropping(cwd, dir, pf, None)
}

/// `previewsIn(cwd)`: every folder under the routes folders holding a record.
pub fn previews_in(cwd: &str) -> Vec<String> {
    fn walk(dir: &str, depth: usize, out: &mut Vec<String>) {
        if depth > 6 || out.len() >= 20 {
            return;
        }
        if np::exists(&np::join2(dir, PREVIEW_DATA)) {
            out.push(dir.to_string());
        }
        let Some(entries) = np::read_dir(dir) else { return };
        for e in entries {
            if e.is_dir && e.name != "node_modules" && !e.name.starts_with('.') {
                walk(&np::join2(dir, &e.name), depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for r in [np::join2(cwd, "app"), np::join(&[cwd, "src", "app"])] {
        if np::exists(&r) {
            walk(&r, 0, &mut out);
        }
    }
    out.sort();
    out
}

/// `recordedPreviews(cwd, slug)`.
fn recorded_previews(cwd: &str, slug: &str) -> Vec<String> {
    let file = np::join2(&theme_files(cwd, slug).dir, "previews.json");
    let Ok(text) = read_regular_file(&file) else { return Vec::new() };
    let Ok(list) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    list.as_array()
        .map(|a| {
            a.iter()
                .map(|rel| np::resolve(&[cwd, &match rel {
                    Value::String(s) => s.clone(),
                    other => js_string(other),
                }]))
                .filter(|dir| !np::relative(cwd, dir).starts_with(".."))
                .collect()
        })
        .unwrap_or_default()
}

/// `themePreviews(cwd, slug)`.
pub fn theme_previews(cwd: &str, slug: &str) -> Vec<String> {
    let mut out = recorded_previews(cwd, slug);
    for d in previews_in(cwd) {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// `allPreviews(cwd)`: every preview in the app, of any editor theme.
pub fn all_previews(cwd: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in edited_themes(cwd).unwrap_or_default() {
        for d in theme_previews(cwd, &t) {
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    for d in previews_in(cwd) {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out.into_iter().filter(|d| np::exists(&np::join2(d, PREVIEW_DATA))).collect()
}

/// `themeElsewhere(cwd, dir, slug)`: the theme folder the preview's route
/// reaches outside this project folder, or none.
pub fn theme_elsewhere(cwd: &str, dir: &str, slug: &str) -> Option<String> {
    if np::exists(&theme_files(cwd, slug).dir) {
        return None;
    }
    let route = read_regular_file(&np::join2(dir, "page.tsx")).ok()?;
    let esc: String = slug.chars().map(|c| if ".*+?^${}()|[]\\".contains(c) { format!("\\{c}") } else { c.to_string() }).collect();
    let re = regress::Regex::new(&format!("['\"]([^'\"]*themes/{esc})/{esc}[^'\"]*['\"]")).ok()?;
    let m = re.find(&route)?;
    let found_rel = &route[m.group(1)?];
    if !found_rel.starts_with('.') {
        return None;
    }
    let found = np::resolve(&[dir, found_rel]);
    np::exists(&np::join2(&found, &format!("{slug}.settings.json"))).then_some(found)
}

/// `routesOf(cwd, at)`.
fn routes_of(cwd: &str, at: &At) -> Option<String> {
    at.app.clone().or_else(|| [np::join2(cwd, "app"), np::join(&[cwd, "src", "app"])].into_iter().find(|r| under(&at.dir, r)))
}

/// `nextBasePath(cwd)`: '' when none is set, none when only running tells.
pub fn next_base_path(cwd: &str) -> Option<String> {
    match read_next_config(cwd).base_path {
        Setting::Unset => Some(String::new()),
        Setting::Known(v) => Some(v),
        Setting::Unknown => None,
    }
}

/// `unservedWhy(cwd, dir)`.
pub fn unserved_why(cwd: &str, dir: &str) -> Option<String> {
    let app = routes_of(cwd, &At { dir: dir.to_string(), app: None })?;
    let served = [np::join2(cwd, "app"), np::join(&[cwd, "src", "app"])].into_iter().find(|r| is_dir(r));
    if let Some(s) = served.filter(|s| np::resolve1(&app) != np::resolve1(s)) {
        return Some(format!("Next serves {}/ instead of {}/ when both are there", shown(cwd, &s), shown(cwd, &app)));
    }
    if let Setting::Known(exts) = read_next_config(cwd).page_extensions {
        if !exts.iter().any(|e| e == "tsx") {
            return Some(format!("next.config sets pageExtensions to {}, so Next does not serve page.tsx", exts.join(", ")));
        }
    }
    let rel = np::relative(&app, dir);
    if !rel.split('/').any(|x| x.starts_with(['_', '@']) || intercept(x)) {
        return None;
    }
    unrouted_segment(&app, dir)
}

/// `encodeURIComponent(decodeURIComponent(seg))`.
fn encode_segment(seg: &str) -> String {
    let decoded = percent_decode(seg).unwrap_or_else(|| seg.to_string());
    let mut out = String::new();
    for b in decoded.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `decodeURIComponent(seg)`, or none when it throws.
fn percent_decode(seg: &str) -> Option<String> {
    let bytes = seg.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = seg.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `previewPath(cwd, at)`: the URL path the app serves a preview at.
fn preview_path(cwd: &str, at: &At) -> Option<String> {
    let app = routes_of(cwd, at)?;
    if unserved_why(cwd, &at.dir).is_some() {
        return None;
    }
    let segs = url_segments(Path::new(&app), Path::new(&at.dir));
    if segs.iter().any(|s| s.len() > 2 && s.starts_with('[') && s.ends_with(']')) {
        return None;
    }
    let base = next_base_path(cwd)?;
    Some(format!("{base}/{}", segs.iter().map(|s| encode_segment(s)).collect::<Vec<_>>().join("/")))
}

/// `pageUrls(cwd, at, ids)`: each page's own URL in the running app.
pub fn page_url(cwd: &str, at: &At, id: &str) -> Option<String> {
    preview_path(cwd, at).map(|base| format!("{base}?page={id}"))
}

/// `atRoot(options)`: the project root, and a --path given from a subfolder
/// kept pointing where it was given.
pub fn at_root(from: &str, path: Option<&str>) -> Result<(String, Option<String>), ApiError> {
    let cwd = project_root(from)?;
    let path = path.map(|p| {
        if p.is_empty() {
            p.to_string()
        } else {
            let r = np::relative(&cwd, &np::resolve(&[from, p]));
            if r.is_empty() { ".".into() } else { r }
        }
    });
    Ok((cwd, path))
}

/// `previewCommandsFrom(line, root, from)`: each `--path` and `preview app`
/// folder in a line rebased from the project root onto the folder the
/// command ran in.
pub fn preview_commands_from(line: &str, root: &str, from: &str) -> String {
    if np::resolve1(from) == root {
        return line.to_string();
    }
    const ARG: &str = r#"('(?:[^']|'\\'')*'|"[^"]*"|[^\s'"]+)"#;
    let unquote = |v: &str| -> String {
        if v.starts_with('\'') {
            v[1..v.len() - 1].replace("'\\''", "'")
        } else if v.starts_with('"') {
            v[1..v.len() - 1].to_string()
        } else {
            v.to_string()
        }
    };
    let rel = |v: &str| -> String {
        if v.starts_with('<') && v.ends_with('>') {
            return v.to_string();
        }
        let r = np::relative(&np::resolve1(from), &np::resolve(&[root, &unquote(v)]));
        if r.is_empty() { ".".into() } else { r }
    };
    let cmd = "astryx experimental theme preview ";
    let parts: Vec<&str> = line.split(cmd).collect();
    let path_re = regress::Regex::new(&format!("(--path ){ARG}")).expect("pattern");
    let app_re = regress::Regex::new(&format!("^app ((?:--theme {ARG} )?)(-- )?{ARG}")).expect("pattern");
    let after_cd = regress::Regex::new(r"\bcd [^&]*&& (?:npx \S+ )?$").expect("pattern");
    let mut out: Vec<String> = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        if i == 0 || after_cd.find(parts[i - 1]).is_some() {
            out.push(part.to_string());
            continue;
        }
        let mut s = String::new();
        let mut last = 0;
        for m in path_re.find_iter(part) {
            s.push_str(&part[last..m.start()]);
            s.push_str(&part[m.group(1).unwrap()]);
            s.push_str(&quote_command_argument(&rel(&part[m.group(2).unwrap()])));
            last = m.end();
        }
        s.push_str(&part[last..]);
        if let Some(m) = app_re.find(&s) {
            let flags = &s[m.group(1).unwrap()];
            let dash = m.group(3).is_some();
            let v = &s[m.group(4).unwrap()];
            let replaced = if !dash && v.starts_with('-') {
                s[m.range()].to_string()
            } else {
                let r = rel(v);
                format!("app {flags}{}{}", if r.starts_with('-') { "-- " } else { "" }, quote_command_argument(&r))
            };
            s = format!("{replaced}{}", &s[m.end()..]);
        }
        out.push(s);
    }
    out.join(cmd)
}

/// `fromCaller(e, root, from)`: a refusal's preview commands rebased onto
/// the caller's folder.
pub fn from_caller(mut e: ApiError, root: &str, from: &str) -> ApiError {
    if np::resolve1(from) == root {
        return e;
    }
    for s in &mut e.suggestions {
        s.name = preview_commands_from(&s.name, root, from);
    }
    e
}

/// `String(v)` for a JSON value.
fn js_string(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => crate::json::js_number_to_string(n.as_f64().unwrap_or(0.0)),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(|x| if x.is_null() { String::new() } else { js_string(x) }).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

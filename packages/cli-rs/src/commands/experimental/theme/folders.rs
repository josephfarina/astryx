//! Where `preview app` may put a new app: ports of the folder rules in
//! api/theme-edit/_preview-app.mjs (`freeAppFolder`, `freeFolder`,
//! `sameCaseSibling`, `reservedFolder`, `appsOver`, `reservedIn`) and
//! `windowsReserved` and `shown` from _settings.mjs.

use super::next_config::{read_next_config, Setting};
use crate::discovery::nodepath as np;
use std::path::Path;

/// `shown(cwd, f)`: a path as the person sees it, relative to cwd.
pub fn shown(cwd: &str, f: &str) -> String {
    np::relative(cwd, f)
}

/// `windowsReserved(s)`: a name Windows does not allow for a file.
pub fn windows_reserved(s: &str) -> bool {
    let lower = s.to_lowercase();
    let stem = lower.split('.').next().unwrap_or("");
    let device = matches!(stem, "con" | "prn" | "aux" | "nul")
        || ((stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.chars().count() == 4
            && stem.chars().nth(3).map_or(false, |c| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³')));
    device || s.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || (c as u32) < 0x20) || s.ends_with(['.', ' '])
}

/// `sameCaseSibling(dir)`: a folder beside `dir`, or beside one of its
/// parents up to the nearest package, whose name differs only in case.
pub fn same_case_sibling(dir: &str) -> Option<String> {
    let mut at = dir.to_string();
    while np::dirname(&at) != at {
        let parent = np::dirname(&at);
        let name = np::basename(&at);
        if let Some(names) = np::list_dir(&parent) {
            if let Some(twin) = names.iter().find(|n| **n != name && n.to_lowercase() == name.to_lowercase()) {
                return Some(np::join2(&parent, twin));
            }
            if np::exists(&np::join2(&parent, "package.json")) {
                break;
            }
        }
        at = parent;
    }
    None
}

/// `appsOver(cwd, dir)`: the Next apps that hold `dir` below the project,
/// nearest first, then the project root.
pub(crate) fn apps_over(cwd: &str, dir: &str) -> Vec<String> {
    let mut out = Vec::new();
    let root = format!("{}/", np::resolve1(cwd).trim_end_matches('/'));
    let mut at = np::dirname(&np::resolve1(dir));
    while at.starts_with(&root) {
        if crate::discovery::next_routes::next_app_at(Path::new(&at)) {
            out.push(at.clone());
        }
        at = np::dirname(&at);
    }
    out.push(cwd.to_string());
    out
}

/// `reservedIn(cwd, dir)` for one app folder.
fn reserved_in(cwd: &str, dir: &str) -> Option<String> {
    let rel = shown(cwd, dir);
    let segs: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
    if segs.first() == Some(&"themes") {
        return Some("themes/ holds the themes, and everything in a theme folder is copied with the theme".into());
    }
    if segs.contains(&"node_modules") {
        return Some("node_modules/ belongs to the package manager, which replaces it".into());
    }
    if segs.first() == Some(&"public") {
        return Some("Next serves every file in public/ as it is, at the site root, so anyone could download it".into());
    }
    let mut built: Vec<String> = vec![".next".into(), "out".into()];
    if let Setting::Known(d) = read_next_config(cwd).dist_dir {
        if !built.contains(&d) {
            built.push(d);
        }
    }
    let hit = built.iter().find(|d| {
        if d.trim_matches(crate::cli::format::js_ws).is_empty() {
            return false;
        }
        let at = np::resolve(&[cwd, d]);
        at != cwd && (dir == at || dir.starts_with(&format!("{at}/")))
    });
    if let Some(b) = hit {
        return Some(format!("{b}/ is where Next writes its build, and the next build empties it"));
    }
    if let Some(odd) = segs.iter().find(|s| windows_reserved(s) || s.chars().all(|c| c == '.')) {
        return Some(format!("{odd} is a name Windows does not allow for a folder, so the project could not be checked out there"));
    }
    if segs.first() == Some(&"pages") || (segs.first() == Some(&"src") && segs.get(1) == Some(&"pages")) {
        return Some("Next serves every file under the Pages Router folder (pages/ or src/pages/) as a public page; this preview needs the App Router (app/ or src/app/)".into());
    }
    None
}

/// `reservedFolder(cwd, dir)`: why no app goes in `dir`, by the rules of
/// every app the folder is in.
pub fn reserved_folder(cwd: &str, dir: &str) -> Option<String> {
    apps_over(cwd, dir).iter().find_map(|owner| reserved_in(owner, dir))
}

/// `freeFolder(cwd, parent, base)`: `base`, else `base-2`, `base-3`…
pub(crate) fn free_folder(cwd: &str, parent: &str, base: &str) -> String {
    let taken = |f: &str| std::fs::symlink_metadata(f).is_ok() || same_case_sibling(f).is_some() || reserved_folder(cwd, f).is_some();
    let mut free = np::join2(parent, base);
    let mut n = 2;
    while taken(&free) {
        free = np::join2(parent, &format!("{base}-{n}"));
        n += 1;
    }
    free
}

/// `freeAppFolder(cwd)`: a folder name for a new starter app, free here.
pub fn free_app_folder(cwd: &str) -> String {
    shown(cwd, &free_folder(cwd, cwd, "theme-app"))
}

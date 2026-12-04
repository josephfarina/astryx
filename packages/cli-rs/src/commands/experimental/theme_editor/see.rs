//! Port of the lines a change's result ends with (`_preview-app.mjs`):
//! `seeLine` (how to see the theme) and `appWiring` (how the app uses it).

use super::context::Ctx;
use super::err::R;
use super::jsr;
use super::settings::{shown, theme_files};
use super::tables::P;
use super::types::ThemeData;
use crate::commands::experimental::theme::folders::free_app_folder;
use crate::commands::experimental::theme::preview::{
    app_command, next_routes_of, page_url, preview_dir, read_regular_file, shown_dir, theme_previews, unserved_why, At, DirOpts, PREVIEW, PREVIEW_DATA,
};
use crate::discovery::package_manager::quote_command_argument;
use crate::json::Value;
use std::path::Path;

/// `addTakes(cwd, where)`: whether `preview add` takes this app.
fn add_takes(cwd: &str) -> bool {
    let retry = |_: Option<&str>| String::new();
    preview_dir(cwd, None, DirOpts { optional: false, write: true, retry: Some(&retry), theme: None }).is_ok()
}

/// `editorThemeCount(cwd)`.
fn editor_theme_count(cwd: &Path) -> usize {
    let root = theme_files(cwd, "x").root;
    std::fs::read_dir(&root).map(|rd| rd.flatten().filter(|d| theme_files(cwd, &d.file_name().to_string_lossy()).settings.exists()).count()).unwrap_or(0)
}

/// `lookAtPictures(files)`: the pictures a run took, to open; None for none.
fn look_at_pictures(files: &[String]) -> Option<String> {
    if files.is_empty() {
        return None;
    }
    // The pictures a --png takes are not cloned yet: a run never has any.
    None
}

/// `seeLine(cwd, slug, focus, notChecked, {pictureProblem, pictures, stale})`.
pub fn see_line(cwd: &Path, slug: &str, focus: &str, not_checked: Option<&Value>, picture_problem: Option<&str>, pictures: &[String], stale: &[String]) -> String {
    let c = cwd.to_string_lossy().to_string();
    let mut urls: Vec<String> = vec![];
    let mut unplain: Vec<String> = vec![];
    let mut unserved: Vec<String> = vec![];
    let mut unserved_dirs: Vec<String> = vec![];
    let mut hand_edited: Vec<String> = vec![];
    let mut damaged: Vec<String> = vec![];
    for dir in theme_previews(&c, slug) {
        let record = Path::new(&dir).join(PREVIEW_DATA);
        let data = match read_regular_file(&record.to_string_lossy()).ok().and_then(|t| crate::js::jsonparse::parse(&t).ok()) {
            Some(d) => d,
            None => {
                // A record there whose text does not parse is damaged; one
                // that cannot be read is skipped.
                if record.exists() && read_regular_file(&record.to_string_lossy()).is_ok() {
                    damaged.push(shown_dir(&c, &dir));
                }
                continue;
            }
        };
        if data.get("theme").and_then(|t| t.as_str()) != Some(slug) {
            continue;
        }
        if let Some(why) = unserved_why(&c, &dir) {
            unserved.push(format!("{}/ ({why})", shown_dir(&c, &dir)));
            unserved_dirs.push(shown_dir(&c, &dir));
            continue;
        }
        if stale.iter().any(|f| f.starts_with(&format!("{}/", shown_dir(&c, &dir))) && jsr::test("changed by hand|could not be written", "", f)) {
            hand_edited.push(shown_dir(&c, &dir));
            continue;
        }
        let ids: Vec<String> = data.get("pages").and_then(|p| p.as_array()).map(|a| a.iter().map(|x| super::jsv::string(x.get("id"))).collect()).unwrap_or_default();
        let id = if ids.iter().any(|i| i == focus) { Some(focus.to_string()) } else { ids.first().cloned() };
        let url = id.as_ref().and_then(|i| page_url(&c, &At { dir: dir.clone(), app: None }, i));
        match url {
            Some(u) => urls.push(u),
            None => unplain.push(format!("{}/{}", shown_dir(&c, &dir), id.map(|i| format!(" (its {i} page: add ?page={i} to its URL)")).unwrap_or_default())),
        }
    }
    let f = theme_files(cwd, slug);
    let png_note = match picture_problem {
        Some(p) => format!("--png took no pictures: {p}"),
        None => format!("{P} show {slug} --png takes pictures in {}/ with no dev server (it needs a Playwright or a Chrome)", shown_dir(&c, &f.dir.to_string_lossy())),
    };
    let look = look_at_pictures(pictures);
    let own = if let Some(nc) = not_checked.filter(|v| !v.is_null()) {
        let cause = super::jsv::string(nc.get("cause"));
        if jsr::test("could not be written", "", &cause) {
            format!("the change is saved, but {cause}; --png takes no pictures until that is fixed")
        } else {
            format!("the change is saved, but the components could not be rendered here ({cause}), so {} still shows the theme as it was and --png takes no pictures until that is fixed", shown(cwd, &f.preview))
        }
    } else if let Some(l) = look {
        format!("look without changing your app: {l}")
    } else {
        format!(
            "look without changing your app: {}; or open {} (one self-contained page, current after this change)",
            if picture_problem.is_some() {
                png_note
            } else {
                format!(
                    "{P} show {slug} --png writes {} (the sample page, with a tooltip, a menu and a list drawn open below it) and {} (each control at rest, hovered, focused and pressed at its top, then every menu, tooltip, popover and list, drawn open) to open, with no dev server (it needs a Playwright or a Chrome)",
                    shown(cwd, &f.preview_png),
                    shown(cwd, &f.dir.join("sheet-overlays.png"))
                )
            },
            shown(cwd, &f.preview)
        )
    };
    let edited = if hand_edited.is_empty() {
        String::new()
    } else {
        let written = stale.iter().any(|f| jsr::test("could not be written", "", f)) && !stale.iter().any(|f| jsr::test("changed by hand", "", f));
        format!(
            "; the in-app preview in {}/ {}, so it does not follow this change (previewStale says what to move out, then {PREVIEW} add writes it again)",
            hand_edited.iter().take(2).cloned().collect::<Vec<_>>().join(", "),
            if written { "could not be written" } else { "was changed by hand" }
        )
    };
    let two = |v: &[String], sep: &str| v.iter().take(2).cloned().collect::<Vec<_>>().join(sep);
    if !urls.is_empty() {
        return format!("{own}; in the running app: open {}{edited}", two(&urls, " or "));
    }
    if !unplain.is_empty() {
        return format!("{own}; the in-app preview is in {}, at a URL that depends on the app's routing{edited}", two(&unplain, ", "));
    }
    if !unserved.is_empty() {
        let why = unserved.join(" ");
        let fix = if jsr::test("Next serves .* when both are there", "", &why) {
            format!("{PREVIEW} remove --path {}, then {PREVIEW} add --theme {slug} puts it in the folder Next serves", quote_command_argument(&unserved_dirs[0]))
        } else if why.contains("pageExtensions") {
            "add \"tsx\" to pageExtensions in next.config so Next serves the preview's page.tsx".to_string()
        } else {
            format!("move it back into a folder Next routes, or make one there with {PREVIEW} add --theme {slug} --path <a routed folder>")
        };
        return format!("{own}; the in-app preview is in {}, which the app does not serve: {fix}{edited}", two(&unserved, ", "));
    }
    if !edited.is_empty() {
        return format!("{own}{edited}");
    }
    let many = editor_theme_count(cwd) > 1;
    if !damaged.is_empty() {
        return format!(
            "{own}; the in-app preview in {}/ has a damaged {PREVIEW_DATA}, so it does not follow this change: fix it by hand, or give the folder a new name that starts with _ and run {PREVIEW} add{}",
            two(&damaged, ", "),
            if many { format!(" --theme {slug}") } else { String::new() }
        );
    }
    if add_takes(&c) {
        format!("{own}; to see it inside your app, {PREVIEW} add{} puts the preview pages there, each at its own URL", if many { format!(" --theme {slug}") } else { String::new() })
    } else {
        format!("{own}; this app has no routes folder for the preview pages, so {} makes a new app with them", app_command(&free_app_folder(&c), Some(slug)))
    }
}

/// `compileFromHere(cwd, slug)`.
fn compile_from_here(cwd: &Path, slug: &str) -> String {
    let line = format!("{} compile {}", P.trim_end_matches(" editor"), shown(cwd, &theme_files(cwd, slug).ts));
    let here = std::env::current_dir().unwrap_or_default();
    let up = crate::commands::swizzle::jspath::relative(&here.to_string_lossy(), &cwd.to_string_lossy());
    if !up.is_empty() && crate::js::resolve::normalize(&here) != crate::js::resolve::normalize(cwd) {
        format!("cd {} && {line}", quote_command_argument(&up))
    } else {
        line
    }
}

/// `addWiring(cwd, slug, mode)`.
pub fn add_wiring(cwd: &Path, slug: &str, mode: &str) -> Vec<String> {
    let fmt = |c: &str| crate::cli::env::format_cli_command_at(cwd, c);
    let mut out = vec![format!(
        "{}: adds the theme's app copy (src/themes/{slug}/, written again after every build) to the app's theme module, and prints the one-time wiring of that module in the app root; {} makes it the default",
        fmt(&format!("theme add {slug}")),
        fmt(&format!("theme use {slug}"))
    )];
    if mode != "system" {
        out.push(format!(
            "{slug} is {mode}-only: give the <Theme> that theme add's wiring puts in the app root mode=\"{mode}\" (<Theme theme={{…}} mode=\"{mode}\">); the theme keeps both halves of its colors, so a toast or a lightbox Core draws in the other mode stays readable"
        ));
    }
    out.push(format!(
        "every set and undo builds the theme and its app copy again, so the app takes each change; after editing {} by hand, {} builds both again",
        shown(cwd, &theme_files(cwd, slug).ts),
        compile_from_here(cwd, slug)
    ));
    out
}

/// `appWiring(ctx, slug, data)`.
pub fn app_wiring(ctx: &Ctx, slug: &str, data: &ThemeData) -> R<Vec<String>> {
    let cwd = &ctx.project.cwd;
    let c = cwd.to_string_lossy().to_string();
    let routes = next_routes_of(&c);
    let layout = routes.as_ref().and_then(|r| {
        let mut names: Vec<String> = std::fs::read_dir(r).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
        names.sort();
        names.into_iter().find(|f| jsr::test(r"^layout\.(tsx|ts|jsx|js)$", "", f))
    });
    let file = match (&routes, &layout) {
        (Some(r), Some(l)) => Some(Path::new(r).join(l)),
        _ => None,
    };
    let from = file.as_ref().and_then(|f| f.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| cwd.clone());
    let ti = super::writer::theme_imports(ctx, slug, data, &from)?;
    let name = format!("{}Theme", super::names::camel(slug));
    let where_ = match &file {
        Some(f) => format!("{} (the app's root layout)", shown(cwd, f)),
        None => "the file that renders your app's root (paths below are from the app folder)".to_string(),
    };
    let app_module = ["src/astryx-themes.ts", "astryx-themes.ts"].into_iter().find(|m| cwd.join(m).exists());
    let blocker = super::writer::app_copy_blocker(cwd, slug)?;
    if blocker.is_none() && cwd.join("src").join("themes").join(slug).exists() {
        return Ok(add_wiring(cwd, slug, &ti.mode));
    }
    let f = theme_files(cwd, slug);
    let mut out = vec![];
    if let Some(b) = &blocker {
        out.push(format!("the app copy in src/themes/{slug}/ was not updated: {b}; the steps by hand:"));
    }
    out.push(format!(
        "in {where_}, import the theme and its stylesheets: import {{Theme}} from '@astryxdesign/core/theme'; import {{{name}}} from '{}'; {}",
        jsr::replace(r"\.js$", "", &ti.module, ""),
        ti.css.iter().map(|c| format!("import '{c}';")).collect::<Vec<_>>().join(" ")
    ));
    out.push(format!("wrap the app in it: <Theme theme={{{name}}}{}>{{children}}</Theme>", if ti.mode == "system" { String::new() } else { format!(" mode=\"{}\"", ti.mode) }));
    if let Some(m) = app_module {
        out.push(format!(
            "{m} (written by theme add and use) stays as it is: to keep its themes too, merge them in your own file ({{...themes, {}: {name}}}), never in {m}, which add, use and remove write again",
            crate::json::stringify(&Value::String(slug.to_string()), 0)
        ));
    }
    out.push(format!(
        "every set and undo builds {} and {} again, so the app takes each change; after editing {} by hand, {} builds it again",
        shown(cwd, &f.js),
        shown(cwd, &f.css),
        shown(cwd, &f.ts),
        compile_from_here(cwd, slug)
    ));
    Ok(out)
}

/// `keepPreviewRoute(ctx, slug)`: the in-app previews of the theme brought
/// up to date (`refreshPreviewRoute`); what does not follow the change.
pub fn keep_preview_route(ctx: &Ctx, slug: &str) -> R<Vec<String>> {
    let c = ctx.project.cwd.to_string_lossy().to_string();
    let at = match preview_dir(&c, None, DirOpts { optional: true, write: false, retry: None, theme: None }) {
        Ok(a) => a,
        Err(_) => return Ok(vec![]),
    };
    let mut dirs: Vec<String> = at.map(|a| vec![a.dir]).unwrap_or_default();
    for d in theme_previews(&c, slug) {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    for dir in &dirs {
        let Ok(Some(data)) = crate::commands::experimental::theme::preview::read_preview(&c, dir, "") else { continue };
        if data.theme.as_deref() != Some(slug) || !data.files.iter().any(|f| f == "page.tsx") {
            continue;
        }
        return super::err::not_cloned("experimental theme editor: an in-app preview brought up to date after a change");
    }
    Ok(vec![])
}

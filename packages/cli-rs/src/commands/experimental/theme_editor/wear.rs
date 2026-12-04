//! What a preview needs from the editor theme it wears (`_preview-app.mjs`):
//! the theme the route imports (`routeTheme`), its build when it is not
//! current (`buildWorn`), and the fonts it names that the app lacks.

use super::err::R;
use super::settings::{load_theme, shown, theme_files};
use std::path::Path;

/// `routeTheme(cwd, dir, data, {build: false})`: the module and stylesheets
/// the route imports for the theme, its mode, and whether its build is not
/// current.
pub fn route_theme(cwd: &Path, dir: &Path, slug: &str) -> R<(super::catalog::PageTheme, bool)> {
    let t = load_theme(cwd, slug)?;
    let ctx = super::context::context(cwd)?;
    let unbuilt = super::stale::stale_build(cwd, slug, &t)?.is_some();
    let ti = super::writer::theme_imports(&ctx, slug, &t, dir)?;
    Ok((ti, unbuilt))
}

/// `buildWorn(cwd, theme, options, notes)`: the theme a preview wears built
/// when its build is not current (under the theme's lock, which the caller
/// holds), with a note.
pub fn build_worn(cwd: &Path, slug: &str, notes: &mut Vec<String>) -> R<()> {
    let mut t = load_theme(cwd, slug)?;
    let Some(why) = super::stale::stale_build(cwd, slug, &t)? else { return Ok(()) };
    let ctx = super::context::context(cwd)?;
    let built = super::commit::build_theme(&ctx, slug, &mut t)?;
    notes.push(format!("built {}/ first: its build was not current ({why})", shown(cwd, &theme_files(cwd, slug).dir)));
    notes.extend(built.notes);
    Ok(())
}

/// The fonts the worn theme names whose packages the app lacks: each shows
/// as the next font in the stack.
pub fn font_install_notes(cwd: &Path, slug: &str) -> Vec<String> {
    if !theme_files(cwd, slug).dir.exists() {
        return vec![];
    }
    let Ok(ctx) = super::context::context(cwd) else { return vec![] };
    let Ok(t) = load_theme(cwd, slug) else { return vec![] };
    let Ok(packages) = super::writer::fonts::font_packages(&ctx, &t, false) else { return vec![] };
    packages
        .into_iter()
        .filter(|f| !f.installed)
        .map(|f| format!("{} is not installed, so the preview shows the next font in the stack in its place; install it: {}", f.family, super::project::install_line(cwd, &[f.pkg.clone()])))
        .collect()
}

use crate::commands::experimental::theme as th;
use crate::discovery::nodepath as np;

/// An error of the preview commands as the editor's: one they name as not
/// cloned yet stays that.
fn lift(e: super::err::AErr) -> super::err::Fail {
    match e.message.strip_prefix("astryx-rs: not cloned yet: ") {
        Some(what) => super::err::Fail::NotCloned(what.to_string()),
        None => super::err::Fail::A(e),
    }
}

/// `PALETTE_STAND_IN`.
const PALETTE_STAND_IN: &str = "// A stand-in for a preview page that imports this file: the theme has no generated colors.";

/// `dirFlag(cwd, dir)`: the --path a preview command needs for a folder.
fn dir_flag(cwd: &str, dir: &str) -> String {
    let fallback = th::preview::preview_dir(cwd, None, th::preview::DirOpts { optional: true, write: false, retry: None, theme: None }).ok().flatten().map(|a| a.dir);
    if fallback.as_deref() == Some(dir) {
        String::new()
    } else {
        format!(" --path {}", crate::discovery::package_manager::quote_command_argument(&th::preview::shown_dir(cwd, dir)))
    }
}

/// `paletteStandIn(cwd, slug)`: an empty palette module where a kept Colors
/// page imports one that is gone; the module as shown, or None when there.
fn palette_stand_in(cwd: &Path, slug: &str) -> R<Option<String>> {
    let file = cwd.join(super::palette::palette_files(slug).palette);
    if file.exists() {
        return Ok(None);
    }
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).map_err(|e| super::files::io_fail(&e, d))?;
    }
    super::files::write_whole(&file, format!("{PALETTE_STAND_IN}\nexport const palette = {{}} as const;\n"))?;
    Ok(Some(shown(cwd, &file)))
}

/// `refreshPreviewRoute(cwd, slug)`: the in-app preview routes of a theme
/// and their Colors pages written again as the theme is now; whether one
/// was, and the preview files that keep showing the theme as it was.
pub fn refresh_preview_route(cwd: &Path, slug: &str) -> R<(bool, Vec<String>)> {
    let c = cwd.to_string_lossy().to_string();
    let at = th::preview::preview_dir(&c, None, th::preview::DirOpts { optional: true, write: false, retry: None, theme: None }).map_err(lift)?;
    let mut dirs: Vec<String> = at.map(|a| vec![a.dir]).unwrap_or_default();
    for d in th::preview::theme_previews(&c, slug) {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    let mut changed = false;
    let mut stale: Vec<String> = vec![];
    for dir in &dirs {
        let Ok(Some(rec)) = th::preview::read_preview(&c, dir, "") else { continue };
        if rec.theme.as_deref() != Some(slug) || !rec.files.iter().any(|f| f == "page.tsx") {
            continue;
        }
        let mut data = rec.raw.as_object().cloned().unwrap_or_default();
        if np::exists(&np::join2(dir, th::preview::PENDING)) {
            stale.push(format!(
                "{}/ (a preview change was stopped part way; {} add finishes it and brings the preview up to date)",
                th::preview::shown_dir(&c, dir),
                th::preview::PREVIEW
            ));
            continue;
        }
        let dir_path = Path::new(dir);
        let (ti, _) = route_theme(cwd, dir_path, slug)?;
        let theme = th::pages::RouteTheme { name: slug.to_string(), module: ti.module, css: ti.css, mode: Some(ti.mode) };
        // routeWrites: the Colors page, then the route.
        let mut candidates: Vec<(String, String)> = vec![];
        if let Some((_, _, file)) = rec.pages.iter().find(|p| p.0 == "colors") {
            let rel = format!("{file}.tsx");
            if rec.files.contains(&rel) {
                candidates.push((rel, super::colors_page::colors_page(cwd, dir_path, slug)?.0));
            }
        }
        candidates.push(("page.tsx".into(), th::pages::preview_route_source(&rec.pages, Some(&theme), &format!("{} show {slug}", super::tables::P))));
        let mut writes: Vec<th::add_write::Write> = vec![];
        for (rel, text) in candidates {
            let file = th::preview_app::confined(&np::join2(dir, &rel), dir, "a preview file", None, "").map_err(lift)?;
            if !rec.files.contains(&rel) || th::add_write::regular_text(&file).as_deref() == Some(text.as_str()) {
                continue;
            }
            if th::add_write::edited_by_hand(dir, &data, &rel).map_err(lift)? {
                let stand_in = if rel == "_pages/colors.tsx" && th::add_write::regular_text(&file).map(|t| t.contains(&format!("{slug}.palette"))).unwrap_or(false) { palette_stand_in(cwd, slug)? } else { None };
                stale.push(match stand_in {
                    Some(m) => format!(
                        "{} (changed by hand, so it is kept; the theme has no generated colors now, so {m}, which the page imports, holds an empty stand-in that keeps the app building. Give the page another name if you want to keep your changes, then run {} add)",
                        th::folders::shown(&c, &file),
                        th::preview::PREVIEW
                    ),
                    None => format!(
                        "{} (changed by hand, so it does not follow this change: move it out of {}/, keeping your copy elsewhere in the app and importing nothing from the preview folder, then run {} add{} to write it again)",
                        th::folders::shown(&c, &file),
                        th::preview::shown_dir(&c, dir),
                        th::preview::PREVIEW,
                        dir_flag(&c, dir)
                    ),
                });
                continue;
            }
            writes.push(th::add_write::Write { rel, text, keep_hash: false });
        }
        if !rec.pages.iter().any(|p| p.0 == "colors") && super::colors_page::colors_page(cwd, dir_path, slug)?.1 {
            stale.push(format!("{}/ ({slug} has generated colors now; {} add{} adds its Colors page)", th::preview::shown_dir(&c, dir), th::preview::PREVIEW, dir_flag(&c, dir)));
        }
        if writes.is_empty() {
            continue;
        }
        if let Err(e) = th::add_write::commit_preview(&c, dir, &mut data, &writes, &[], &format!("{} show {slug}", super::tables::P)) {
            let code = crate::commands::experimental::theme_editor::jsr::exec(r"\b(E[A-Z]{2,})\b", "", &format!("{} {}", e.code, e.message)).and_then(|m| m[1].clone()).unwrap_or_else(|| "it could not be written".into());
            stale.push(format!(
                "{}/ (could not be written: {code}, so the in-app preview does not follow this change; fix its permissions, then {} add{} writes it again)",
                th::preview::shown_dir(&c, dir),
                th::preview::PREVIEW,
                dir_flag(&c, dir)
            ));
            continue;
        }
        changed = true;
    }
    Ok((changed, stale))
}

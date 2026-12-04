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

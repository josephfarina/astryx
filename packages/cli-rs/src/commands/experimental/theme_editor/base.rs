//! The theme a new or loaded theme builds on: `baseThemeFile` and
//! `baseResolved` (`_project.mjs`), and the start of `howTheme`
//! (`_how-commands.mjs`).

use super::cache::ThemeProject;
use super::context::Ctx;
use super::err::{aerr, not_cloned, sugg, R};
use super::project::{base_module, install_line};
use std::path::{Path, PathBuf};

/// `baseThemeFile(project, like)`: the built module of a base, or the
/// refusal naming its install line.
pub fn base_theme_file(project: &ThemeProject, like: &str) -> R<PathBuf> {
    let pkg = format!("@astryxdesign/theme-{like}");
    if let Some(file) = base_module(&project.cwd, like) {
        return Ok(file);
    }
    Err(aerr(
        format!("The {like} theme is not installed, so a theme cannot build on it. Install {pkg}, or build on no theme. Nothing was changed."),
        vec![sugg(install_line(&project.cwd, &[pkg]), "install it")],
        "ERR_UNKNOWN_THEME",
    ))
}

/// A module of the app loaded as Node's `import()` loads it; its error as
/// the plain error Node throws.
fn import(file: &Path) -> R<boa_engine::JsObject> {
    crate::js::live::with_live(|s| s.import(file, &crate::js::ImportOptions::default())).map_err(|e| super::err::plain(e.message.clone()))
}

/// The loads `baseResolved(project, like)` makes, which are where it can
/// fail: Core's theme module and the base's built module.
pub fn base_check(project: &ThemeProject, like: Option<&str>) -> R<()> {
    import(&project.theme_file)?;
    if let Some(like) = like {
        let file = base_theme_file(project, like)?;
        import(&file)?;
    }
    Ok(())
}

/// `baseResolved(project, like)`: the base theme's tokens in both modes.
pub fn base_resolved(project: &ThemeProject, like: Option<&str>) -> R<()> {
    base_check(project, like)?;
    not_cloned("experimental theme editor: the base theme's resolved tokens")
}

/// `EXAMPLE_THEME`.
pub const EXAMPLE_THEME: &str = "my-theme";

/// `howTheme(ctx, cwd, name)`: the theme an answer's commands are for.
pub fn how_theme(ctx: &Ctx, cwd: &Path, name: Option<&str>) -> R<()> {
    let themes = super::settings::edited_themes_changed(cwd)?;
    if name == Some("") {
        return Err(aerr("--theme was given no name.", vec![sugg(format!("{} how --list kinds", super::tables::P), "or leave --theme out")], "ERR_INVALID_ARGUMENT"));
    }
    if name.is_some() || !themes.is_empty() {
        return not_cloned("experimental theme editor: how for a theme the app has");
    }
    let like = super::tables::like();
    let app_default = crate::commands::theme::state::read(&super::project::s(cwd)).ok().and_then(|s| s.default_slug).filter(|d| like.iter().any(|l| l == d));
    let start_like = app_default.clone().unwrap_or_else(|| like[0].clone());
    base_resolved(&ctx.project, Some(&start_like))?;
    not_cloned("experimental theme editor: the rest of howTheme")
}

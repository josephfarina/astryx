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
pub fn import(file: &Path) -> R<boa_engine::JsObject> {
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

/// `baseResolved(project, like)` as the JS reads it, run on Core's own
/// functions: the base theme's tokens in both modes, its own part styles
/// and the tokens its dark media rule replaces.
const BASE_RESOLVED: &str = r#"(core, m, like) => {
  let theme = core.defineTheme({name: 'astryx-defaults'});
  if (like) {
    theme =
      m[`${like}Theme`] ??
      Object.values(m).find(v => v && typeof v === 'object' && typeof v.name === 'string');
  }
  return {
    light: core.resolveThemeTokens(theme, {mode: 'light'}),
    dark: core.resolveThemeTokens(theme, {mode: 'dark'}),
    components: theme.components ?? {},
    onDark: Object.fromEntries(
      Object.entries(theme.__onDark?.tokens ?? {}).filter(([k, v]) => k.startsWith('--') && typeof v === 'string'),
    ),
  };
}"#;

/// `baseResolved(project, like)`: the base theme's tokens in both modes.
pub fn base_resolved(project: &ThemeProject, like: Option<&str>) -> R<crate::json::Value> {
    let core = import(&project.theme_file)?;
    let m = match like {
        Some(l) => Some(import(&base_theme_file(project, l)?)?),
        None => None,
    };
    crate::js::live::with_live(|s| {
        let f = s.ctx().eval(boa_engine::Source::from_bytes(BASE_RESOLVED)).map_err(|e| super::err::plain(e.to_string()))?;
        let args = [
            boa_engine::JsValue::from(core.clone()),
            m.clone().map(boa_engine::JsValue::from).unwrap_or_default(),
            like.map(|l| boa_engine::JsValue::from(boa_engine::JsString::from(l))).unwrap_or_default(),
        ];
        let out = s.call(&f, &args).map_err(|e| super::err::plain(s.error_message(&e).unwrap_or_else(|| s.string(&e))))?;
        s.to_value(&out).map_err(super::err::plain)
    })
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
    base_check(&ctx.project, Some(&start_like))?;
    base_resolved(&ctx.project, Some(&start_like))?;
    not_cloned("experimental theme editor: the rest of howTheme")
}

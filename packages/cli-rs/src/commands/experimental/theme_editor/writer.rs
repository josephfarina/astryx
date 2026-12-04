//! Port of the theme's own files (`settingsSource`, `themeModuleSource`),
//! the build (`runBuild`), the app copy (`afterBuild`) and items.json, in
//! `_settings.mjs`. Lane rust.30.

use super::context::Ctx;
use super::err::{not_cloned, R};
use super::types::ThemeData;
use crate::json::Value;
use std::path::Path;

/// `settingsSource(slug, data, theme, pal, cwd, baseParts)`: the settings
/// module's text.
pub fn settings_source(_slug: &str, _data: &ThemeData, _theme: &Value, _pal: &Value, _cwd: &Path, _base_parts: Option<&Value>) -> R<String> {
    not_cloned("experimental theme editor: settingsSource")
}

/// `themeModuleSource(slug)`: the theme module the editor writes once.
pub fn theme_module_source(_slug: &str) -> String {
    String::new()
}

/// `runBuild(ctx, slug, data)`: the build of the theme's stylesheet and
/// module; its receipt.
pub fn run_build(_ctx: &Ctx, _slug: &str, _data: &ThemeData) -> R<Value> {
    not_cloned("experimental theme editor: runBuild")
}

/// `afterBuild(ctx, slug, data)`: the app copy under src/themes.
pub fn after_build(_ctx: &Ctx, _slug: &str, _data: &ThemeData) -> R<()> {
    not_cloned("experimental theme editor: the app copy")
}

/// `themeImports(ctx, slug, data, fromDir)`: the theme's module and
/// stylesheets as imports from `from_dir`, and its mode.
pub fn theme_imports(_ctx: &Ctx, _slug: &str, _data: &ThemeData, _from_dir: &Path) -> R<super::catalog::PageTheme> {
    not_cloned("experimental theme editor: themeImports")
}

/// `appCopyBlocker(cwd, slug)`: why the theme's app copy cannot be written
/// (a file of yours in src/themes/<slug>/), or None.
pub fn app_copy_blocker(_cwd: &Path, _slug: &str) -> R<Option<String>> {
    not_cloned("experimental theme editor: appCopyBlocker")
}

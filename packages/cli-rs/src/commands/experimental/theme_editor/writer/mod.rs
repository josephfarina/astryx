//! Port of the theme's own files (`settingsSource`, `themeModuleSource`),
//! the build (`runBuild`) and the app copy (`writeAppCopy`), in
//! `_settings.mjs` and `_preview.mjs`. Lane rust.30.

pub mod app_copy;
pub mod build;
pub mod fonts;
pub mod source;

use super::context::Ctx;
use super::err::R;
use super::types::ThemeData;
use std::path::Path;

pub use build::{outputs_drift, run_build};
pub use fonts::{copy_fonts_css, theme_imports};
pub use source::{settings_source, theme_module_source};


/// `afterBuild(ctx, slug, data)`: the hook the adapter sets
/// (`writeAppCopy`), the app copy under src/themes written again.
pub fn after_build(ctx: &Ctx, slug: &str, data: &ThemeData) -> R<()> {
    app_copy::write_app_copy(ctx, slug, data).map(|_| ())
}

/// `appCopyBlocker(cwd, slug)`: why the theme's app copy cannot be written
/// (a file of yours in src/themes/<slug>/), or None.
pub fn app_copy_blocker(cwd: &Path, slug: &str) -> R<Option<String>> {
    Ok(app_copy::app_copy_blocker(cwd, slug))
}

/// `takeFirstAppCopy(cwd, slug)`: the app copy's files, the first time
/// this process wrote it.
pub fn take_first_app_copy(_cwd: &Path, _slug: &str) -> R<Option<Vec<String>>> {
    not_cloned("experimental theme editor: takeFirstAppCopy")
}

/// `appCopyStale(cwd, slug)`: `{appCopyStale}` when a file of yours kept
/// the app copy from being written, else nothing.
pub fn app_copy_stale(_cwd: &Path, _slug: &str) -> R<crate::json::Map<String, Value>> {
    not_cloned("experimental theme editor: appCopyStale")
}

/// `savedForm(data)`: the settings file's object.
pub fn saved_form(_data: &ThemeData) -> R<Value> {
    not_cloned("experimental theme editor: savedForm")
}

#[cfg(test)]
mod tests;

//! Port of the theme's own files (`settingsSource`, `themeModuleSource`),
//! the build (`runBuild`) and the app copy (`writeAppCopy`), in
//! `_settings.mjs` and `_preview.mjs`. Lane rust.30.

pub mod app_copy;
pub mod build;
pub mod font_notes;
pub mod fonts;
pub mod source;

use super::context::Ctx;
use super::err::R;
use super::types::ThemeData;
use crate::json::{Map, Value};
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
pub fn take_first_app_copy(cwd: &Path, slug: &str) -> R<Option<Vec<String>>> {
    Ok(app_copy::take_first_app_copy(cwd, slug))
}

/// `appCopyStale(cwd, slug)`: `{appCopyStale}` when a file of yours kept
/// the app copy from being written, else nothing.
pub fn app_copy_stale(cwd: &Path, slug: &str) -> R<Map<String, Value>> {
    let mut m = Map::new();
    if let Some(stale) = app_copy::app_copy_stale(cwd, slug) {
        m.insert("appCopyStale".into(), Value::String(stale));
    }
    Ok(m)
}

/// `savedForm(data)`: the settings file's object, each setting less its
/// notes, its fields in the order the data object holds them.
pub fn saved_form(data: &ThemeData) -> R<Value> {
    let mut known = Map::new();
    known.insert("name".into(), Value::String(data.name.clone()));
    if let Some(like) = &data.like {
        known.insert("like".into(), Value::String(like.clone()));
    }
    known.insert("mode".into(), Value::String(data.mode.clone()));
    known.insert("settings".into(), Value::Array(super::compile::saved::saved_form(data).settings.into_iter().map(|s| Value::Object(s.fields)).collect()));
    if let Some(lifted) = &data.lifted {
        known.insert("lifted".into(), Value::Array(lifted.iter().cloned().map(Value::String).collect()));
    }
    if let Some(palette) = &data.palette {
        known.insert("palette".into(), Value::String(palette.clone()));
    }
    // In the order the data object holds its keys.
    let mut m = Map::new();
    for k in &data.order {
        if let Some(v) = known.get(k).or_else(|| data.extra.get(k)) {
            m.insert(k.clone(), v.clone());
        }
    }
    for (k, v) in known.iter().chain(data.extra.iter()) {
        if !m.contains_key(k) {
            m.insert(k.clone(), v.clone());
        }
    }
    Ok(Value::Object(m))
}

#[cfg(test)]
mod tests;

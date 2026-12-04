//! The theme's build (`runBuild`, `outputsDrift`, `buildColorModes` in
//! `_settings.mjs`): the stable `theme build` of the theme source, with the
//! hand-off the editor gives it.

use super::super::context::Ctx;
use super::super::err::{Fail, R};
use super::super::settings::{shown, theme_files};
use super::super::types::ThemeData;
use crate::commands::theme_build::build_impl::{theme_build_internal, ApiError, BuildOptions, Logger};
use crate::json::Value;
use std::path::Path;

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Fail {
        Fail::A(super::super::err::AErr { message: e.message, suggestions: e.suggestions, code: e.code.to_string() })
    }
}

/// `oneColorMode(modesOf(data))`: the one color mode of a light-only or
/// dark-only theme, else none.
pub fn one_color_mode(mode: &str) -> Option<String> {
    match mode {
        "light-only" => Some("light".into()),
        "dark-only" => Some("dark".into()),
        _ => None,
    }
}

/// `buildColorModes(cwd, slug)`: the one color mode the theme's settings
/// file gives, else none.
pub fn build_color_modes(cwd: &Path, slug: &str) -> Option<String> {
    let text = std::fs::read_to_string(theme_files(cwd, slug).settings).ok()?;
    let data: Value = serde_json::from_str(text.strip_prefix('\u{FEFF}').unwrap_or(&text)).ok()?;
    match &data {
        // (`modesOf` reads `.mode` of any value but null.)
        Value::Object(m) => one_color_mode(m.get("mode").and_then(|v| v.as_str()).unwrap_or("")),
        _ => None,
    }
}

/// The stable build of a theme's source, as the editor runs it: no --out
/// (the theme's name is its slug, so the build writes <slug>.css beside the
/// source), compact and silent, owning the theme folder's outputs.
pub fn build_theme_source(cwd: &Path, slug: &str, color_modes: Option<String>) -> R<Value> {
    let f = theme_files(cwd, slug);
    let cwd_s = cwd.to_string_lossy().to_string();
    let cli_root = crate::cli::env::cli_root().to_string_lossy().to_string();
    let mut out = crate::cli::command::Out::new(true, cwd.to_path_buf());
    let mut log = Logger { out: &mut out, silent: true };
    let opts = BuildOptions { owns_outputs: true, color_modes, ..Default::default() };
    let mut trailers = vec![];
    let mut pve = false;
    let receipt = theme_build_internal(&shown(cwd, &f.ts), &opts, &cwd_s, &cli_root, &mut log, true, Some(&mut trailers), &mut pve, None)?;
    Ok(receipt.unwrap_or(Value::Null))
}

/// `runBuild(ctx, slug, data)`: the build of the theme's stylesheet and
/// module; its receipt.
pub fn run_build(ctx: &Ctx, slug: &str, data: &ThemeData) -> R<Value> {
    build_theme_source(&ctx.project.cwd, slug, one_color_mode(&data.mode))
}

/// `outputsDrift(ctx, slug, warnings)`: why the built outputs differ from
/// what the theme builds now (one missing or changed by hand), or none.
/// `warnings` takes that build's warnings.
pub fn outputs_drift(ctx: &Ctx, slug: &str, warnings: Option<&mut Vec<String>>) -> Option<String> {
    outputs_drift_at(&ctx.project.cwd, slug, warnings)
}

/// [`outputs_drift`] for a project folder.
pub fn outputs_drift_at(cwd: &Path, slug: &str, warnings: Option<&mut Vec<String>>) -> Option<String> {
    let f = theme_files(cwd, slug);
    let cwd_s = cwd.to_string_lossy().to_string();
    let cli_root = crate::cli::env::cli_root().to_string_lossy().to_string();
    let mut out = crate::cli::command::Out::new(true, cwd.to_path_buf());
    let mut log = Logger { out: &mut out, silent: true };
    let taken = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let opts = BuildOptions { check: true, color_modes: build_color_modes(cwd, slug), warnings: Some(taken.clone()), ..Default::default() };
    let mut trailers = vec![];
    let mut pve = false;
    let result = theme_build_internal(&shown(cwd, &f.ts), &opts, &cwd_s, &cli_root, &mut log, true, Some(&mut trailers), &mut pve, None);
    if let Some(w) = warnings {
        w.extend(taken.borrow().iter().cloned());
    }
    match result {
        Ok(receipt) => {
            let first = receipt.as_ref().and_then(|r| r["data"]["stale"].get(0)).filter(|v| super::super::jsv::truthy(Some(v)))?.clone();
            let p = crate::cli::format::js_string(&first["path"]);
            let name = Path::new(&p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            Some(if first["reason"] == "missing" {
                format!("{name} was missing")
            } else {
                format!("{name} differs from what the settings build, after an edit by hand or by another tool")
            })
        }
        Err(e) => {
            let line = e.message.split('\n').next().unwrap_or("");
            Some(format!("the outputs could not be checked ({})", super::super::jsr::slice16(line, 0, 160)))
        }
    }
}

//! Port of `context(cwd)` (`_context.mjs`): the project, its part data and
//! the compiler every editor operation shares.

use super::cache::{open_project, ThemeProject};
use super::err::{not_cloned, R};
use super::project::require_project;
use super::settings::refuse_themes_not_folder;
use std::path::Path;
use std::rc::Rc;

pub struct Ctx {
    pub project: Rc<ThemeProject>,
    pub parts: crate::json::Value,
    /// Why the components could not be rendered, when they could not: the
    /// checks that need the part data are then skipped, and say so.
    pub unchecked: Option<String>,
    pub unchecked_code: Option<String>,
    /// `C`: the compiler over the part data.
    pub c: super::compiler::Compiler,
    /// The fields a build sets on the JS `ctx` as it runs.
    pub run: std::cell::RefCell<CtxRun>,
}

/// The JS `ctx` fields a command sets while it runs (`Ctx` typedef):
/// `wrote`, `base`, `keepStops`, `keepRadii`, `themeSettings`,
/// `sizeNotes`, `compileNotes`, `derived`, `takesPictures`.
#[derive(Debug, Default)]
pub struct CtxRun {
    pub wrote: Option<super::types::Wrote>,
    pub base: Option<super::types::Base>,
    pub keep_stops: Option<crate::json::Value>,
    pub keep_radii: Option<crate::json::Value>,
    pub theme_settings: Option<Vec<super::types::Setting>>,
    pub size_notes: Vec<String>,
    pub compile_notes: Vec<String>,
    pub derived: Option<crate::json::Value>,
    /// `{sheet}` when a --png takes the pictures again after the build.
    pub takes_pictures: Option<Option<String>>,
    /// `ctx.unchecked` as a change sets it once it is saved (`??=`).
    pub unchecked: Option<String>,
    /// `groupsOf(ctx)`, kept for the context as the JS keeps it for `C`.
    pub groups: Option<std::rc::Rc<indexmap::IndexMap<String, Vec<String>>>>,
}

impl Ctx {
    /// `ctx.unchecked`: why the change is not checked, if it is not.
    pub fn unchecked_now(&self) -> Option<String> {
        self.unchecked.clone().or_else(|| self.run.borrow().unchecked.clone())
    }
}

/// `isRenderFailure(e)`.
pub fn is_render_failure(e: &super::err::Fail) -> bool {
    matches!(e.code(), Some("ERR_RENDER_FAILED" | "ERR_RENDER_MISSING_DEPENDENCY" | "ERR_RENDER_ASSET_TOO_LARGE"))
}

/// `reactCopies(project)`: the app's React and the one Core resolves, when
/// they differ.
pub(crate) fn react_copies(project: &ThemeProject) -> Option<(String, String)> {
    use crate::commands::experimental::render::page::resolve_served;
    let react_of = |from: &str| resolve_served("react/package.json", from, None).and_then(|f| std::fs::canonicalize(std::path::Path::new(&f).parent()?).ok()).map(|p| p.to_string_lossy().to_string());
    let app = react_of(&super::project::s(&project.cwd.join("package.json")))?;
    let core = react_of(&super::project::s(&project.core_dir.join("package.json")))?;
    (app != core).then_some((app, core))
}

/// `renderCause(project, message)`.
pub fn render_cause(project: &ThemeProject, message: &str) -> String {
    match react_copies(project) {
        Some((app, core)) => format!("{message} The likely cause: two copies of React, the app's ({app}) and the one Core resolves ({core}). Make Core resolve the app's React."),
        None => message.to_string(),
    }
}

/// `context(cwd)`.
pub fn context(cwd: &Path) -> R<Ctx> {
    require_project(cwd)?;
    refuse_themes_not_folder(cwd)?;
    let project = open_project(cwd)?;
    let (parts, unchecked, unchecked_code) = match super::parts::part_data(&project) {
        Ok(p) => {
            super::parts::add_census_states(&project, &p);
            (p, None, None)
        }
        Err(e) if is_render_failure(&e) => {
            let a = e.astryx().unwrap();
            let mut empty = crate::json::Map::new();
            empty.insert("censusKey".into(), crate::json::Value::String(String::new()));
            empty.insert("coreKey".into(), crate::json::Value::String(project.core_key.clone()));
            empty.insert("map".into(), crate::json::Value::Object(crate::json::Map::new()));
            empty.insert("pairs".into(), crate::json::Value::Array(vec![]));
            empty.insert("rendered".into(), crate::json::Value::from(0));
            empty.insert("items".into(), crate::json::Value::from(0));
            (crate::json::Value::Object(empty), Some(render_cause(&project, &a.message)), Some(a.code.clone()))
        }
        Err(e) => return Err(e),
    };
    let c = super::compiler::Compiler::new(&project, &parts);
    // The palette reads the theme's own source tokens through the settings
    // module's reader, as the JS registers it when that module loads.
    super::palette::set_own_token_reader(|cwd, slug| super::compile::own_source_token_values(cwd, slug));
    Ok(Ctx { project, parts, unchecked, unchecked_code, c, run: Default::default() })
}

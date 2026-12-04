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
}

/// `context(cwd)`.
pub fn context(cwd: &Path) -> R<Ctx> {
    require_project(cwd)?;
    refuse_themes_not_folder(cwd)?;
    let project = open_project(cwd)?;
    if std::env::var("EDPROBE_CAT").is_ok() {
        let (items, imports) = super::catalog::catalog_items(&project);
        let mut all = items;
        all.push(super::catalog::Item { name: "sample-page".into(), label: String::new(), tree: super::catalog::sample_page() });
        std::fs::write("/tmp/edrs/catalog.mjs", super::catalog::page_source(&all, &imports, "catalog", "", "")).unwrap();
    }
    not_cloned("experimental theme editor: the part data of the installed Core")
}

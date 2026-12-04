//! The app an editor command acts on: `projectRoot` and `editorThemesAt`
//! (`_adapter.mjs`), `coreApp`, `requireProject` and its refusals
//! (`_context.mjs`), and the install lines and base packages of
//! `_project.mjs`.

use super::err::R;
use std::path::{Path, PathBuf};

pub fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

/// `path.relative(from, to)`.
pub fn rel(from: &Path, to: &Path) -> String {
    crate::discovery::nodepath::relative(&s(from), &s(to))
}

use crate::commands::experimental::theme::context as shared;

fn p(s: String) -> PathBuf {
    PathBuf::from(s)
}

/// `coreApp(cwd)`.
pub fn core_app(cwd: &Path) -> Option<PathBuf> {
    shared::core_app(&s(cwd)).map(p)
}

/// `projectRoot(cwd)`.
pub fn project_root(cwd: &Path) -> R<PathBuf> {
    Ok(p(shared::project_root(&s(cwd))?))
}

/// `installLine(cwd, packages)`.
pub fn install_line(cwd: &Path, packages: &[String]) -> String {
    shared::install_line(&s(cwd), packages)
}

/// `packageManagerAddLine(cwd, packages)`.
pub fn package_manager_add_line(cwd: &Path, packages: &[String]) -> String {
    shared::package_manager_add_line(&s(cwd), packages)
}

/// `findDeclaredWorkspaceRoot(start)`.
pub fn find_declared_workspace_root(start: &Path) -> Option<PathBuf> {
    shared::find_declared_workspace_root(&s(start)).map(p)
}

/// `plugAndPlayAbove(dir)`.
pub fn plug_and_play_above(dir: &Path) -> bool {
    shared::plug_and_play_above(&s(dir))
}

/// `refusePlugAndPlay(dir)`.
pub fn refuse_plug_and_play(dir: &Path) -> R<()> {
    Ok(shared::refuse_plug_and_play(&s(dir))?)
}

/// `requireProject(cwd)`.
pub fn require_project(cwd: &Path) -> R<()> {
    Ok(shared::require_project(&s(cwd))?)
}

/// `baseModule(from, like)`: the built module of a base's theme package,
/// or None when it is not installed for the app.
pub fn base_module(from: &Path, like: &str) -> Option<PathBuf> {
    let name = format!("@astryxdesign/theme-{like}");
    let pkg = crate::discovery::paths::find_installed_package(&s(from), &name, usize::MAX)?;
    let pkg = PathBuf::from(pkg);
    let file = match crate::js::resolve::resolve(&format!("{name}/built"), &pkg.join("package.json"), crate::js::resolve::Mode::Cjs) {
        Ok(crate::js::resolve::Resolved::File(f)) => f,
        _ => return None,
    };
    let root = std::fs::canonicalize(&pkg).ok()?;
    let real = std::fs::canonicalize(&file).ok()?;
    if s(&real).starts_with(&format!("{}/", s(&root))) {
        Some(file)
    } else {
        None
    }
}

/// `baseInstalled(from, like)`.
pub fn base_installed(from: &Path, like: &str) -> bool {
    base_module(from, like).is_some()
}

/// `editorThemesAt(cwd)`.
pub fn editor_themes_at(cwd: &Path) -> Vec<String> {
    shared::editor_themes_at(&s(cwd))
}

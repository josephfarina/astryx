//! Port of the editor adapter's run frame (`_adapter.mjs`): each command
//! runs at the project root, holding the theme's lock, with paths in its
//! reply that work from where it ran; and `themeCacheRoot`
//! (`_project.mjs`), where the locks and caches live.

use super::err::{Fail, R};
use super::jsr;
use super::project::{project_root, s};
use std::path::{Path, PathBuf};

/// `nodeModulesRoot(dir)`.
pub fn node_modules_root(dir: &Path) -> Option<PathBuf> {
    crate::commands::experimental::theme::context::node_modules_root(&s(dir)).map(PathBuf::from)
}

/// `themeCacheRoot(dir)`.
pub fn theme_cache_root(dir: &Path) -> Option<PathBuf> {
    crate::commands::experimental::theme::context::theme_cache_root(&s(dir)).map(PathBuf::from)
}

/// `lockName(name)`.
pub fn lock_name(name: &str) -> String {
    let cleaned = jsr::replace("[^a-z0-9-]", "gi", name, "_");
    format!("theme-{}", jsr::slice16(&cleaned, 0, 80))
}

/// `withLock(root, name, fn, bestEffort, again)`: `fn` gets whether the
/// lock is held; `again` is the command's own words after the CLI name.
pub fn with_lock<T>(root: &Path, name: &str, best_effort: bool, again: Option<&str>, f: impl FnOnce(bool) -> R<T>) -> R<T> {
    // A path not cloned yet passes through the shared lock as a value.
    crate::commands::experimental::theme::lock::with_lock(&s(root), name, best_effort, again, |held| Ok(f(held)))?
}

/// `inProject(options, lock, fn, bestEffort, again)`: run at the project
/// root, holding `lock` when named (`fn` gets the root and whether it runs
/// read-only), with refusals' preview commands rebased onto the folder it
/// ran in.
pub fn in_project<T>(from: &Path, lock: Option<&str>, best_effort: bool, again: Option<&str>, f: impl FnOnce(&Path, bool) -> R<T>) -> R<T> {
    let root = project_root(from)?;
    let r = match lock {
        Some(name) => with_lock(&root, name, best_effort, again, |locked| f(&root, !locked)),
        None => f(&root, false),
    };
    r.map_err(|e| from_caller(e, &root, from))
}

/// Whether the command ran below the project root (`path.resolve(from) !==
/// root`).
pub fn ran_below_root(root: &Path, from: &Path) -> bool {
    crate::js::resolve::normalize(&std::env::current_dir().unwrap_or_default().join(from)) != root
}

/// `fromCaller(e, root, from)`.
fn from_caller(e: Fail, root: &Path, from: &Path) -> Fail {
    match e {
        Fail::A(a) if ran_below_root(root, from) && a.suggestions.iter().any(|s| s.name.contains("astryx experimental theme preview ")) => Fail::NotCloned("experimental theme editor: preview commands rebased onto a subfolder".into()),
        e => e,
    }
}

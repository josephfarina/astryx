//! Where a scaffolded template goes when the caller names no place
//! (`foundation/discovery/template-destination.mjs`): the path a printed
//! `astryx template <name> <path>` command uses.

use super::module_exports::resolve_local_module_bundler;
use super::next_routes::{nested_root_layouts, next_app_at, next_route_folders, pages_router_page, same_url_page, RouteFolders};
use std::path::{Path, PathBuf};

/// `templateDestination(projectDir, type, id)`: a project-relative POSIX
/// path that does not exist yet.
pub fn template_destination(project_dir: &Path, kind: &str, id: &str) -> String {
    let routes = if next_app_at(project_dir) { next_route_folders(project_dir) } else { RouteFolders::default() };
    if kind == "block" {
        let parent = if routes.app == Some("app") {
            "app/components"
        } else if routes.pages == Some("pages") && routes.app.is_none() {
            "components"
        } else {
            "src/components"
        };
        return first_free(project_dir, id, |n| format!("{parent}/{n}.tsx"), |rel| module_at(project_dir, rel).is_some());
    }
    if let Some(app_rel) = routes.app {
        let app = project_dir.join(app_rel);
        let parent = match nested_root_layouts(&app).first() {
            Some(root) => super::nodepath::relative(&project_dir.to_string_lossy(), &root.to_string_lossy()),
            None => app_rel.to_string(),
        };
        return first_free(
            project_dir,
            id,
            |n| format!("{parent}/{n}"),
            |folder| same_url_page(project_dir, &app, &project_dir.join(folder)).is_some(),
        );
    }
    if let Some(pages) = routes.pages {
        return first_free(
            project_dir,
            id,
            |n| format!("{pages}/{n}.tsx"),
            |file| pages_router_page(project_dir, &file[pages.len() + 1..file.len() - 4]).is_some(),
        );
    }
    first_free(project_dir, id, |n| format!("src/pages/{n}.tsx"), |rel| module_at(project_dir, rel).is_some())
}

/// `moduleAt(projectDir, rel)`: the module a bare import of `rel` without its
/// extension already resolves to.
fn module_at(project_dir: &Path, rel: &str) -> Option<PathBuf> {
    let stem = &rel[..rel.len() - ".tsx".len()];
    resolve_local_module_bundler(&format!("./{stem}"), &project_dir.join("index.js"))
}

/// `firstFree`: the first of `id`, `id-2`, `id-3` ... whose path does not
/// exist and whose URL no other page serves.
fn first_free(project_dir: &Path, id: &str, at: impl Fn(&str) -> String, served_by: impl Fn(&str) -> bool) -> String {
    let mut rel = at(id);
    let mut n = 2;
    while project_dir.join(&rel).exists() || served_by(&rel) {
        rel = at(&format!("{id}-{n}"));
        n += 1;
    }
    rel
}

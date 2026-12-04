//! Port of `foundation/integrations/may-have-integrations.mjs`: whether an
//! integration can load for a run in a folder, read from file names alone, so
//! a run where none can skips the project load.

use super::integrations::{find_manifest_paths, read_declared_dependencies, MANIFEST_BASENAMES};
use super::nodepath as np;

/// `mayHaveIntegrations(cwd)`: a config, a manifest of the package's own, an
/// installed dependency that ships one, or a folder outside any project.
pub fn may_have_integrations(cwd: &str) -> bool {
    let root = super::paths::find_package_root(cwd).unwrap_or_else(|| cwd.to_string());
    let present = |dir: &str, names: &[&str]| names.iter().any(|n| np::exists(&np::join2(dir, n)));
    if present(&root, &super::project::CONFIG_BASENAMES) || present(&root, &MANIFEST_BASENAMES) {
        return true;
    }
    for (name, _) in read_declared_dependencies(&root) {
        if let Some((dir, _)) = super::paths::find_node_modules_package(&root, &name) {
            if !find_manifest_paths(&dir).is_empty() {
                return true;
            }
        }
    }
    super::release::is_outside_project(cwd)
}

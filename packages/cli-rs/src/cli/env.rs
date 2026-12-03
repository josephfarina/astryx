//! What the run reads from its surroundings: the CLI root and version, the
//! run prefix and `answeredBy` (ported in `crate::discovery`).

use crate::json::Value;
use std::path::{Path, PathBuf};

/// The CLI package root (`packages/cli`).
pub fn cli_root() -> PathBuf {
    PathBuf::from(crate::discovery::paths::cli_root())
}

/// The CLI version (`packages/cli/package.json` `version`).
pub fn cli_version() -> String {
    crate::discovery::release::cli_version()
}

/// `getCliInvocation(cwd)`: how to run the CLI here.
pub fn cli_invocation(cwd: &Path) -> String {
    crate::cli::release::cli_invocation(cwd)
}

/// `formatCliCommand(cmd, dir)`: a leading `astryx` is dropped and the
/// rest trimmed, as in JS.
pub fn format_cli_command_at(cwd: &Path, cmd: &str) -> String {
    crate::discovery::package_manager::format_cli_command(cmd, Some(&cwd.to_string_lossy()))
}

/// `formatCliCommand(cmd)` in the current folder.
pub fn format_cli_command(cmd: &str) -> String {
    crate::discovery::package_manager::format_cli_command(cmd, None)
}

/// `answeredBy(cwd)`: `{cli, core, copy}`.
pub fn answered_by(cwd: &Path) -> Value {
    crate::cli::release::answered_by(cwd)
}

const CONFIG_BASENAMES: [&str; 3] = ["astryx.config.ts", "astryx.config.mjs", "astryx.config.js"];
const MANIFEST_BASENAMES: [&str; 3] = ["astryx.integration.ts", "astryx.integration.mjs", "astryx.integration.js"];

/// `mayHaveIntegrations(cwd)`: whether an integration can load here: a
/// config, a manifest of the package's own, an installed dependency that
/// ships one, or a folder outside any project.
// TEMP: replace with the discovery lane's mayHaveIntegrations when it lands.
pub fn may_have_integrations(cwd: &Path) -> bool {
    use crate::discovery::nodepath as np;
    let c = cwd.to_string_lossy();
    let root = crate::discovery::paths::find_package_root(&c).unwrap_or_else(|| c.to_string());
    let present = |dir: &str, names: &[&str]| names.iter().any(|n| np::exists(&np::join2(dir, n)));
    if present(&root, &CONFIG_BASENAMES) || present(&root, &MANIFEST_BASENAMES) {
        return true;
    }
    if let Some(pkg) = np::read_json(&np::join2(&root, "package.json")) {
        let mut seen: Vec<&String> = Vec::new();
        for field in ["dependencies", "devDependencies", "optionalDependencies"] {
            let Some(entry) = pkg.get(field).and_then(|v| v.as_object()) else { continue };
            for name in entry.keys() {
                let bare = !name.is_empty() && !name.starts_with('/') && !name.starts_with("@/") && !name.split('/').any(|s| s == "." || s == "..");
                if seen.contains(&name) || !bare {
                    continue;
                }
                seen.push(name);
                if let Some((dir, _)) = crate::discovery::paths::find_node_modules_package(&root, name) {
                    if present(&dir, &MANIFEST_BASENAMES) {
                        return true;
                    }
                }
            }
        }
    }
    crate::discovery::release::is_outside_project(&c)
}

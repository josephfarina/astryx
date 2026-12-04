//! `astryx theme` subcommands other than `build` and `palette`:
//! `add`, `eject`, `list`, `remove`, `targets`, `template`, `use`.
//! Mirrors clients/cli/commands/theme.mjs and api/theme/.

pub mod app;
pub mod descriptor;
pub mod discovery;
pub mod eject;
pub mod graph;
pub mod imports;
pub mod recorded;
pub mod shared;
pub mod state;
pub mod targets;
pub mod template;
pub mod words;

use crate::cli::command::{CmdResult, Invocation, Out};
use crate::commands::template::ApiError;

/// Print an API error through `cliError`, as every theme action's catch
/// does (`themeError`): in the words of the group that ran the command.
pub(crate) fn fail(inv: &Invocation, out: &mut Out, e: ApiError) -> CmdResult {
    words::theme_error(inv, out, e, Vec::new())
}

/// `warnOnThemeIntegrationIssues(json)`: the integration issues of the
/// project, after its themes are discovered (`project.themes()`), which adds
/// each integration whose themes fail to load.
pub(crate) fn warn_theme_integration_issues(inv: &Invocation, out: &mut Out) {
    if inv.json() {
        return;
    }
    crate::commands::template::integration::register();
    let cwd = crate::commands::template::fsutil::path_str(&inv.cwd);
    let Ok(project) = crate::discovery::project::Project::load(&cwd) else { return };
    // A local theme folder that does not read stops the nudge, as its throw does.
    let project_dir = crate::discovery::paths::find_package_root(&cwd).unwrap_or_else(|| cwd.clone());
    if discovery::local(&project_dir).is_err() {
        return;
    }
    for r in &project.loaded_integrations {
        project.collect_issues(r);
        if crate::discovery::integrations::s(r, "themes").is_none() {
            continue;
        }
        if let Err(e) = discovery::discover_integration_themes(r) {
            project.push_issue(&crate::discovery::project::Project::package_label(r), "invalid_theme", "error", &e);
        }
    }
    crate::discovery::integration_warnings::warn_on_integration_issues(&project, false, out);
}

pub fn template_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    template::run(inv, out)
}
pub fn add(inv: &Invocation, out: &mut Out) -> CmdResult {
    app::add_cmd(inv, out)
}
pub fn eject(inv: &Invocation, out: &mut Out) -> CmdResult {
    eject::eject_cmd(inv, out)
}
pub fn list(inv: &Invocation, out: &mut Out) -> CmdResult {
    app::list_cmd(inv, out)
}
pub fn remove(inv: &Invocation, out: &mut Out) -> CmdResult {
    app::remove_cmd(inv, out)
}
pub fn targets_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    targets::run(inv, out)
}
pub fn use_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    app::use_cmd(inv, out)
}

/// `fsErrorMessage(err, relative)` for an error's code.
pub(crate) fn fs_error_message(code: &str, relative: &str) -> Option<String> {
    Some(match code {
        "EISDIR" => format!("{relative} is a folder; give a file path."),
        "ENOTDIR" => format!("A part of {relative} is a file, not a folder; give another path."),
        "EEXIST" => format!("A file is in the way at {relative}, where a folder is needed; give another path."),
        "ENAMETOOLONG" => "The path is too long for this file system; give a shorter name.".into(),
        "EACCES" | "EPERM" | "EROFS" => format!("No permission to write {relative}."),
        _ => return None,
    })
}

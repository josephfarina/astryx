//! `astryx theme` subcommands other than `build` and `palette`:
//! `add`, `eject`, `list`, `remove`, `targets`, `template`, `use`.
//! Mirrors clients/cli/commands/theme.mjs and api/theme/.

pub mod app;
pub mod descriptor;
pub mod discovery;
pub mod eject;
pub mod graph;
pub mod imports;
pub mod notices;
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

/// `warnOnThemeIntegrationIssues(json)`.
pub(crate) fn warn_theme_integration_issues(inv: &Invocation, out: &mut Out) {
    crate::commands::template::integration::warn_on_integration_issues(inv, out);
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

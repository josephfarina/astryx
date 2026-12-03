//! Where `template.copy` writes (api/template/copy/copy.mjs): a path inside
//! the project, a scratch copy in the system temp folder, or a refusal that
//! names a place inside the project.

use super::discovery::{Template, CORE_PACKAGE};
use super::ApiError;
use crate::cli::command::Suggestion;
use crate::discovery::nodepath as np;
use crate::discovery::package_manager::{command_in_folder, quote_command_argument};
use crate::discovery::path_safety::{assert_within, temp_folder_of, temp_folders};

/// The file a copy writes, and whether it is a scratch copy outside the
/// project.
pub struct Destination {
    pub file: String,
    pub scratch: bool,
}

/// What the refusal of a path outside the project needs besides the path.
pub struct Ask<'a> {
    /// The command that selects this template, without a path.
    pub command: &'a str,
    pub overwrite: bool,
    /// Whether an integration in the project replaces this template's id.
    pub replaced: bool,
}

/// The file a copy of `m` to `given` writes, from `cwd`.
pub fn resolve(m: &Template, given: &str, cwd: &str, ask: &Ask) -> Result<Destination, ApiError> {
    let target = crate::discovery::path_safety::home_relative_path(given).unwrap_or_else(|| given.to_string());
    let file_target = if crate::discovery::path_safety::is_file_path_arg(&target) {
        target.clone()
    } else {
        np::join2(&target, &if m.kind == "block" { np::basename(&m.file_path) } else { "page.tsx".into() })
    };
    let err = match assert_within(&file_target, cwd, true, "template target path") {
        Ok(file) => return Ok(Destination { file, scratch: false }),
        Err(e) => e,
    };
    // A path that leaves the project, absolute or through `..`; a link that
    // carries it out is refused as before.
    let outside_project = err.code == "ERR_PATH_TRAVERSAL" && !err.via_symlink;
    if !outside_project {
        return Err(ApiError::new(&err.message, "ERR_PATH_TRAVERSAL"));
    }
    // Only a path named absolutely in the temp folder is a scratch copy.
    if np::is_absolute(&target) {
        if let Some(temp) = temp_folder_of(&target) {
            return in_temp_folder(&file_target, given, &temp).map(|file| Destination { file, scratch: true });
        }
    }
    Err(outside_refusal(m, given, &target, &file_target, cwd, ask))
}

/// The file a scratch copy writes, checked as a write inside the temp folder.
fn in_temp_folder(file: &str, given: &str, temp: &str) -> Result<String, ApiError> {
    assert_within(file, temp, true, "template target path").map_err(|_| {
        ApiError::new(
            &format!("Invalid template target path \"{given}\": a link carries it out of the temp folder ({temp})."),
            "ERR_PATH_TRAVERSAL",
        )
    })
}

/// Outside the project and the temp folder there is nothing to write, so the
/// refusal names a place inside the project, the same path run from its own
/// folder, and the print that writes nothing.
fn outside_refusal(m: &Template, given: &str, target: &str, file_target: &str, cwd: &str, ask: &Ask) -> ApiError {
    let folder = crate::discovery::template_destination::template_destination(std::path::Path::new(cwd), &m.kind, &m.dir_name);
    let scratch_folder = temp_folders().into_iter().next();
    // A `..` path that lands in the temp folder: its absolute path takes the
    // scratch copy it is not.
    let scratch_path = if np::is_absolute(target) {
        None
    } else {
        let trailing = if target.ends_with('/') || target.ends_with('\\') { "/" } else { "" };
        let absolute = format!("{}{trailing}", np::resolve(&[cwd, target]));
        temp_folder_of(&absolute).map(|_| absolute)
    };
    // Only a Core template no integration replaces is found when the command
    // runs from another folder.
    let there = if scratch_path.is_some() || ask.replaced || m.pkg() != CORE_PACKAGE {
        None
    } else {
        from_nearest_folder(&np::resolve(&[cwd, file_target]))
    };
    let same_write = |destination: &str| {
        format!("{} {}{}", ask.command, quote_command_argument(destination), if ask.overwrite { " --overwrite" } else { "" })
    };
    let explain = if let Some(sp) = &scratch_path {
        format!("A scratch copy in the system temp folder takes its absolute path, {sp}.")
    } else if there.is_some() {
        format!(
            "The template is written only inside the folder the command runs in{}. Give a path inside the project, run the command from the destination's folder, or print the source.",
            scratch_folder.as_ref().map(|f| format!(", or as a scratch copy in the system temp folder ({f})")).unwrap_or_default()
        )
    } else if let Some(f) = &scratch_folder {
        format!("The template is written only inside the project, or as a scratch copy in the system temp folder ({f}). Give a path inside one, or print the source.")
    } else {
        "The template is written only inside the project. Give a path inside it, or print the source.".to_string()
    };
    let mut suggestions = vec![Suggestion::new(
        format!("{} {}", ask.command, quote_command_argument(&folder)),
        format!("write the {} inside the project", m.kind),
    )];
    if let Some(sp) = &scratch_path {
        suggestions.push(Suggestion::new(same_write(sp), "take a scratch copy in the system temp folder"));
    }
    if let Some((dir, path)) = &there {
        suggestions.push(Suggestion::new(
            command_in_folder(dir, &same_write(path)),
            format!("write the {} where you named it, from its folder", m.kind),
        ));
    }
    suggestions.push(Suggestion::new(ask.command.to_string(), "print the source and write nothing"));
    ApiError::with(
        &format!("Invalid template target path \"{given}\": it is outside the project root ({}). {explain}", np::resolve1(cwd)),
        suggestions,
        "ERR_PATH_TRAVERSAL",
    )
}

/// `fromNearestFolder(target)`: the nearest folder of the file that exists,
/// and the path from there; None when only the disk's root exists.
fn from_nearest_folder(target: &str) -> Option<(String, String)> {
    let dir = nearest_folder(&np::dirname(target));
    if np::dirname(&dir) == dir {
        return None;
    }
    Some((dir.clone(), format!("./{}", np::relative(&dir, target))))
}

/// `nearestFolder(dir)`: the nearest folder that exists at or above `dir`.
pub fn nearest_folder(dir: &str) -> String {
    let mut at = dir.to_string();
    while !np::is_dir(&at) && np::dirname(&at) != at {
        at = np::dirname(&at);
    }
    at
}

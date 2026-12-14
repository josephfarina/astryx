//! Port of `foundation/fs/path-safety.mjs`.

use super::nodepath as np;

/// `PathSafetyError` (`name: 'PathSafetyError'`, `code`).
#[derive(Debug, Clone, PartialEq)]
pub struct PathSafetyError {
    pub message: String,
    /// `PATH_INVALID`, `PATH_ABSOLUTE`, `ERR_PATH_TRAVERSAL`, `NAME_INVALID`,
    /// `NAME_HAS_SEPARATOR`, `NAME_TRAVERSAL`, `NAME_BAD_CHARS`.
    pub code: &'static str,
    /// True when the path is inside the root but a symlink in it leads out.
    pub via_symlink: bool,
}

impl std::fmt::Display for PathSafetyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

fn err(message: String, code: &'static str) -> PathSafetyError {
    PathSafetyError { message, code, via_symlink: false }
}

/// `assertWithin(targetPath, rootDir, {allowAbsolute, label})`.
pub fn assert_within(target: &str, root: &str, allow_absolute: bool, label: &str) -> Result<String, PathSafetyError> {
    if target.is_empty() {
        return Err(err(format!("Invalid {label}: must be a non-empty string"), "PATH_INVALID"));
    }
    if target.contains('\0') {
        return Err(err(format!("Invalid {label}: contains a NUL byte"), "PATH_INVALID"));
    }
    let abs_root = np::resolve1(root);
    let mut relative_target = target.to_string();
    if np::is_absolute(target) {
        if !allow_absolute {
            return Err(err(
                format!("Invalid {label} \"{target}\": absolute paths are not allowed. Use a path relative to the project root."),
                "PATH_ABSOLUTE",
            ));
        }
        // Outside the root, the lexical check below refuses the absolute path.
        if let Some(inside) = relative_inside_root(&np::resolve1(target), &abs_root) {
            relative_target = inside;
        }
    }
    let resolved = np::resolve(&[&abs_root, &relative_target]);
    let with_sep = if abs_root.ends_with('/') { abs_root.clone() } else { format!("{abs_root}/") };
    if resolved != abs_root && !resolved.starts_with(&with_sep) {
        return Err(err(
            format!("Invalid {label} \"{target}\": resolves outside the project root ({abs_root}). Path traversal is not allowed."),
            "ERR_PATH_TRAVERSAL",
        ));
    }
    if let (Some(rr), Some(rt)) = (canonical_path(&abs_root, 0), canonical_path(&resolved, 0)) {
        let rs = if rr.ends_with('/') { rr.clone() } else { format!("{rr}/") };
        if rt != rr && !rt.starts_with(&rs) {
            return Err(PathSafetyError {
                message: format!(
                    "Invalid {label} \"{target}\": resolves outside the project root ({abs_root}) via a symlink. Path traversal is not allowed."
                ),
                code: "ERR_PATH_TRAVERSAL",
                via_symlink: true,
            });
        }
    }
    Ok(resolved)
}

/// `homeRelativePath(value)`: `~/…` names the home folder, as a shell reads
/// it; None for any other path.
pub fn home_relative_path(value: &str) -> Option<String> {
    let home = np::homedir();
    if value == "~" {
        return Some(home);
    }
    if value.starts_with("~/") || value.starts_with("~\\") {
        return Some(np::join2(&home, &value[2..]));
    }
    None
}

/// `tempFolders()`: the system temp folders a scratch copy may go to, each
/// once by its real location, as first written. A folder that is a disk's
/// root, or inside the home folder, is none.
pub fn temp_folders() -> Vec<String> {
    let spellings = |at: &str| -> Option<[String; 2]> {
        let written = np::resolve1(at);
        let real = canonical_path(&written, 0)?;
        Some([written, real])
    };
    let home = np::homedir();
    let homes: Vec<String> = match spellings(&home) {
        Some(forms) => forms.to_vec(),
        None => vec![np::resolve1(&home)],
    };
    let mut kept: indexmap::IndexMap<String, String> = indexmap::IndexMap::new();
    for folder in [np::tmpdir(), "/tmp".to_string()] {
        let Some(forms) = spellings(&folder) else { continue };
        if forms.iter().any(|form| form == "/" || homes.iter().any(|h| relative_inside(form, h).is_some())) {
            continue;
        }
        let [written, real] = forms;
        kept.entry(real).or_insert(written);
    }
    kept.into_values().collect()
}

/// `tempFolderOf(target)`: the temp folder a path is inside, if any.
pub fn temp_folder_of(target: &str) -> Option<String> {
    let resolved = np::resolve1(target);
    temp_folders().into_iter().find(|folder| relative_inside_root(&resolved, folder).is_some())
}

/// `relativeInsideRoot(target, root)`: the path of `target` from `root` when
/// it is inside, lexically or through the links on the way.
fn relative_inside_root(target: &str, root: &str) -> Option<String> {
    if let Some(lexical) = relative_inside(root, target) {
        return Some(lexical);
    }
    let real_root = canonical_path(root, 0)?;
    let mut rest: Vec<String> = Vec::new();
    let mut at = target.to_string();
    loop {
        if let Some(inside) = canonical_path(&at, 0).and_then(|real| relative_inside(&real_root, &real)) {
            let mut parts: Vec<&str> = vec![inside.as_str()];
            parts.extend(rest.iter().map(|s| s.as_str()));
            return Some(np::join(&parts));
        }
        let up = np::dirname(&at);
        if up == at {
            return None;
        }
        rest.insert(0, np::basename(&at));
        at = up;
    }
}

/// `relativeInside(root, target)`: the relative path when it does not escape.
fn relative_inside(root: &str, target: &str) -> Option<String> {
    let relative = np::relative(root, target);
    let escapes = relative == ".." || relative.starts_with("../") || np::is_absolute(&relative);
    (!escapes).then_some(relative)
}

/// Every symlink resolved, dangling ones included; None where the JS throws
/// (a loop, an unreadable entry), which falls back to the lexical result.
pub fn canonical_path(target: &str, hops: usize) -> Option<String> {
    if hops > 40 {
        return None;
    }
    let stat = match std::fs::symlink_metadata(target) {
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound && e.raw_os_error() != Some(libc::ENOTDIR) {
                return None;
            }
            let parent = np::dirname(target);
            if parent == target {
                return Some(target.to_string());
            }
            return Some(np::join2(&canonical_path(&parent, hops)?, &np::basename(target)));
        }
        Ok(m) => m,
    };
    if let Some(r) = np::realpath(target) {
        return Some(r);
    }
    if !stat.file_type().is_symlink() {
        return None;
    }
    let link = std::fs::read_link(target).ok()?.to_string_lossy().into_owned();
    let dir = np::realpath(&np::dirname(target))?;
    canonical_path(&np::resolve(&[&dir, &link]), hops + 1)
}

/// `sanitizeName(name, {label})`.
pub fn sanitize_name(name: &str, label: &str) -> Result<String, PathSafetyError> {
    if name.is_empty() {
        return Err(err(format!("Invalid {label}: must be a non-empty string"), "NAME_INVALID"));
    }
    if name.contains('\0') {
        return Err(err(format!("Invalid {label}: contains a NUL byte"), "NAME_INVALID"));
    }
    if name.contains('/') || name.contains('\\') {
        return Err(err(
            format!("Invalid {label} \"{name}\": must not contain path separators ('/' or '\\\\')."),
            "NAME_HAS_SEPARATOR",
        ));
    }
    if name.starts_with('.') {
        return Err(err(format!("Invalid {label} \"{name}\": must not start with '.'."), "NAME_TRAVERSAL"));
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return Err(err(
            format!("Invalid {label} \"{name}\": only letters, digits, '.', '_', and '-' are allowed."),
            "NAME_BAD_CHARS",
        ));
    }
    Ok(name.to_string())
}

/// `isFilePathArg(pathArg)`.
pub fn is_file_path_arg(p: &str) -> bool {
    if p.is_empty() || p.ends_with('/') || p.ends_with('\\') {
        return false;
    }
    let ext = np::extname(&np::basename(p)).to_lowercase();
    [".tsx", ".ts", ".jsx", ".js", ".mjs", ".cjs", ".css", ".scss", ".json", ".md", ".html"].contains(&ext.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_paths() {
        assert!(sanitize_name("../x", "name").is_err());
        assert_eq!(sanitize_name(".x", "name").unwrap_err().code, "NAME_TRAVERSAL");
        assert!(is_file_path_arg("src/a.tsx"));
        assert!(!is_file_path_arg("src/a/"));
        assert_eq!(assert_within("../x", "/tmp/a", false, "path").unwrap_err().code, "ERR_PATH_TRAVERSAL");
        assert_eq!(assert_within("b/c", "/tmp/a", false, "path").unwrap(), "/tmp/a/b/c");
    }
}

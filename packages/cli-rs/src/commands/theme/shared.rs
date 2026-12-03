//! `theme add <folder | .tgz | https URL>`: a shared theme.
//! Port of the refusals of api/theme/_shared-source.mjs (`isSharedThemeSource`,
//! `stageSharedTheme`) and `addSharedThemeToApp` in api/theme/_adapter.mjs.
//! The copy itself (staging, archive extraction, download, package installs)
//! is not ported yet.

use crate::commands::template::{fsutil, ApiError};

/// `isSharedThemeSource(arg)`: a URL, an archive, or a path.
pub fn is_shared_theme_source(arg: &str) -> bool {
    let lower = arg.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.ends_with(".tgz")
        || lower.ends_with(".tar.gz")
        || arg.contains('/')
        || arg.contains('\\')
        || arg.starts_with('.')
}

/// `addSharedThemeToApp(source, {cwd, package})`.
pub fn add_shared(source: &str, cwd: &str, package: Option<&str>) -> Result<super::app::AppResult, ApiError> {
    if package.is_some() {
        return Err(ApiError::new(
            "--package selects a theme by its slug; a shared theme comes from the folder, archive, or URL given.",
            "ERR_INVALID_ARGUMENT",
        ));
    }
    if crate::discovery::paths::find_package_root(cwd).is_none() {
        return Err(ApiError::new("No package.json found. Run this command inside an app project.", "ERR_THEME_INVALID"));
    }
    let lower = source.to_ascii_lowercase();
    let remote = lower.starts_with("http://") || lower.starts_with("https://");
    if !remote && !std::path::Path::new(&fsutil::resolve(cwd, source)).exists() {
        return Err(ApiError::new(
            &format!("{source} does not exist. Give a theme folder, a .tgz archive of one, or an https URL to a .tgz."),
            "ERR_NO_SOURCE",
        ));
    }
    Err(ApiError::new("astryx-rs: not cloned yet: theme add of a shared theme", "ERR_UNKNOWN"))
}

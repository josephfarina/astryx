//! How the project wires its theme (`appThemeWiring` in api/build/_adapter.mjs),
//! read the way `theme add` reads it, for the playbook's theme rule and step.

use crate::commands::theme::{discovery, imports, state};
use std::path::Path;

/// The provider the app passes its theme to instead of `<Theme>`.
#[derive(Debug, Clone)]
pub struct ThemeProvider {
    pub export: String,
    pub from: String,
    pub line: String,
}

#[derive(Debug, Clone)]
pub enum WiringState {
    Wired { module_path: String, has_modes: bool },
    Installed { slug: String, has_modes: bool },
    None { slug: String, package: String },
}

#[derive(Debug, Clone)]
pub struct AppThemeWiring {
    pub state: WiringState,
    pub provider: Option<ThemeProvider>,
}

/// `STARTER_THEME` (foundation/discovery/theme-discovery.mjs).
const STARTER_SLUG: &str = "neutral";
const STARTER_PACKAGE: &str = "@astryxdesign/theme-neutral";

/// `appThemeWiring(cwd)`.
pub fn app_theme_wiring(cli_root: &Path, cwd: &str) -> AppThemeWiring {
    let themes = discovery::available(cli_root, cwd, true);
    let (_, taking) = crate::commands::theme::app::providers_of(&themes);
    // The provider the app passes its theme to, when exactly one installed
    // package names one that takes a theme object.
    let provide = |one_mode: bool| -> Option<ThemeProvider> {
        let p = taking.as_ref().filter(|p| p.theme_prop.is_some())?;
        Some(ThemeProvider { export: p.export.clone(), from: p.from.clone(), line: crate::commands::theme::app::provider_line(p, one_mode) })
    };
    let starter_provider = provide(false);
    if let Ok(st) = state::read(cwd) {
        if let (true, Some(source)) = (st.configured, st.module.expected_original.as_ref()) {
            let text = String::from_utf8_lossy(source);
            let has_modes = regress::Regex::new(r"\bexport const themeModes\b")
                .map(|re| re.find(&text).is_some())
                .unwrap_or(false);
            return AppThemeWiring {
                state: WiringState::Wired { module_path: st.module.path.clone(), has_modes },
                provider: provide(has_modes),
            };
        }
        if let Some(installed) = themes.iter().find(|t| owner_installed(t, &st.project_dir)) {
            let has_modes = one_color_mode_of(installed, cwd);
            return AppThemeWiring {
                state: WiringState::Installed { slug: installed.slug.clone(), has_modes },
                provider: provide(has_modes),
            };
        }
    }
    AppThemeWiring {
        state: WiringState::None { slug: STARTER_SLUG.into(), package: STARTER_PACKAGE.into() },
        provider: starter_provider,
    }
}

/// `themeOwnerInstalled(theme, projectDir)`.
fn owner_installed(theme: &discovery::Theme, project_dir: &str) -> bool {
    theme.source == "local"
        || theme.package_dir.is_some()
        || crate::discovery::paths::find_installed_package(project_dir, theme.import_package(), 6).is_some()
}

/// Whether `theme add` records one color mode for a theme: its built module
/// exports one (`builtColorMode`).
fn one_color_mode_of(theme: &discovery::Theme, cwd: &str) -> bool {
    match imports::resolve(theme, cwd, 1) {
        Ok(entry) => entry
            .module_file
            .as_deref()
            .and_then(|f| declared_color_modes(Path::new(f), &entry.export_name))
            .map(|m| m == "light" || m == "dark")
            .unwrap_or(false),
        Err(_) => false,
    }
}

/// `declaredColorModes(moduleFile, exportName)`: `light`, `dark` or `both`
/// from a built module's `export const colorModes = [...]`, read without
/// running it.
pub fn declared_color_modes(module_file: &Path, export_name: &str) -> Option<&'static str> {
    use crate::discovery::module_exports::module_export_source;
    let declaring = module_export_source(module_file, "colorModes").or_else(|| {
        if export_name.is_empty() {
            return None;
        }
        let theme = module_export_source(module_file, export_name)?;
        if theme != module_file {
            module_export_source(&theme, "colorModes")
        } else {
            None
        }
    })?;
    let text = std::fs::read_to_string(&declaring).ok()?;
    let re = regress::Regex::with_flags(r"^export const colorModes = \[([^\]]*)\];?\s*$", "m").ok()?;
    let m = re.find(&text)?;
    let list = &text[m.group(1)?];
    let items: Vec<String> = list.split(',').map(crate::commands::build::words::js_trim).filter(|s| !s.is_empty()).collect();
    let mut modes: Vec<&'static str> = Vec::new();
    for item in &items {
        let item = item.as_str();
        let b = item.as_bytes();
        let quoted = b.len() >= 2 && (b[0] == b'"' || b[0] == b'\'') && (b[b.len() - 1] == b'"' || b[b.len() - 1] == b'\'');
        let mode = if quoted {
            match &item[1..item.len() - 1] {
                "light" => "light",
                "dark" => "dark",
                _ => return None,
            }
        } else {
            return None;
        };
        if modes.contains(&mode) {
            return None;
        }
        modes.push(mode);
    }
    match modes.len() {
        1 => Some(modes[0]),
        2 => Some("both"),
        _ => None,
    }
}

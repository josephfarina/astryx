//! `staleBuild(cwd, slug, data)` (`_settings.mjs`): why a theme's build does
//! not match its settings, in words, or none; with `moduleUnedited` and
//! `moduleKeptAsSaved`, the readers it shares with the build.

use super::err::R;
use super::jsr;
use super::load::built_files;
use super::settings::{exists, theme_files};
use super::types::ThemeData;
use std::path::Path;

const STAMP: &str = r"\/\/ Built from settings ([0-9a-f]{16}) \(CLI ([^)]+)\)\.";
const SEAL: &str = r"^\/\/ Module ([0-9a-f]{16})\.\n";

fn cli_version() -> String {
    crate::cli::env::cli_version()
}

/// `moduleUnedited(text)`: whether a generated module is as written, or
/// None when it carries no seal.
pub fn module_unedited(text: &str) -> Option<bool> {
    let text = text.replace("\r\n", "\n");
    let seal = jsr::exec(SEAL, "m", &text)?;
    let without = jsr::replace(SEAL, "m", &text, "");
    let hash: String = { use sha2::Digest; sha2::Sha256::digest(without.as_bytes()).iter().map(|x| format!("{x:02x}")).collect() };
    Some(hash[..16] == *seal[1].as_deref().unwrap_or(""))
}

/// The base version the module says it was built on, and the one now.
fn base_moved(cwd: &Path, data: &ThemeData, ts: &str) -> Option<(String, String)> {
    let like = data.like.as_deref()?;
    let built = jsr::exec(&format!(r"// Built on @astryxdesign/theme-{} ([^.\s]+(?:\.[^.\s]+)*)\.", jsr::escape(like)), "", ts).and_then(|m| m[1].clone())?;
    let now = super::writer::source::base_version_of(cwd, like)?;
    if built != now {
        Some((built, now))
    } else {
        None
    }
}

/// `moduleKeptAsSaved(cwd, slug, data)`.
pub fn module_kept_as_saved(cwd: &Path, slug: &str, data: &ThemeData) -> bool {
    let f = theme_files(cwd, slug);
    if !exists(&f.settings_ts) || !super::palette::palette_recipe_unknown(cwd, slug) {
        return false;
    }
    let ts = std::fs::read_to_string(&f.settings_ts).unwrap_or_default();
    let Some(stamp) = jsr::exec(STAMP, "", &ts) else { return false };
    let hash = super::writer::source::settings_stamp(data).split(' ').next().unwrap_or("").to_string();
    if stamp[1].as_deref() != Some(hash.as_str()) {
        return false;
    }
    if crate::commands::discover::util::semver_compare(stamp[2].as_deref().unwrap_or(""), &cli_version()) < 0.0 {
        return false;
    }
    if module_unedited(&ts) == Some(false) {
        return false;
    }
    base_moved(cwd, data, &ts).is_none()
}

/// `staleBuild(cwd, slug, data)`.
pub fn stale_build(cwd: &Path, slug: &str, data: &ThemeData) -> R<Option<String>> {
    let f = theme_files(cwd, slug);
    let files = built_files(cwd, slug, &data.settings);
    let mut all = files.clone();
    all.push(f.dir.join(format!("{slug}.variants.d.ts")));
    super::load::refuse_unreadable_pub(cwd, &all)?;
    if let Some(missing) = files.iter().find(|p| !exists(p)) {
        let rel = missing.strip_prefix(&f.dir).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| missing.to_string_lossy().to_string());
        return Ok(Some(format!("{rel} was missing")));
    }
    let ts = std::fs::read_to_string(&f.settings_ts).unwrap_or_default();
    let stamp = jsr::exec(STAMP, "", &ts);
    let hash = super::writer::source::settings_stamp(data).split(' ').next().unwrap_or("").to_string();
    let kept = module_kept_as_saved(cwd, slug, data);
    let version = cli_version();
    if let Some(st) = &stamp {
        if st[1].as_deref() == Some(hash.as_str()) && st[2].as_deref() != Some(version.as_str()) && !kept {
            return Ok(Some(format!("it was built by CLI {}, and this is {version}", st[2].as_deref().unwrap_or(""))));
        }
    }
    if stamp.as_ref().map(|s| s[1].as_deref() != Some(hash.as_str())).unwrap_or(true) {
        return Ok(Some(format!("{slug}.settings.json does not match the build (a command stopped part way, a hand edit, or another tool)")));
    }
    let stamp = stamp.unwrap();
    if let Some((built, now)) = base_moved(cwd, data, &ts) {
        return Ok(Some(format!("@astryxdesign/theme-{} is {now} now, and the build was made on {built}", data.like.as_deref().unwrap_or(""))));
    }
    if module_unedited(&ts) == Some(false) {
        return Ok(Some(format!("{slug}.settings.ts was edited by hand, though it is generated from {slug}.settings.json and says not to edit it")));
    }
    if let Some(source) = jsr::exec(r"\/\/ Built with \S+\.theme\.ts ([0-9a-f]{16})\.", "", &ts) {
        if exists(&f.ts) && source[1].as_deref() != Some(super::compile::own_source::theme_source_hash(cwd, slug).as_str()) {
            return Ok(Some(format!("{slug}.theme.ts or a module it imports changed since the last build")));
        }
    }
    let head = |file: &Path| -> String {
        let t = std::fs::read_to_string(file).unwrap_or_default();
        jsr::slice16(&t, 0, 600)
    };
    let built_by = |file: &Path| jsr::exec(r"^ \* CLI: @astryxdesign\/cli@(\S+)$", "m", &head(file)).and_then(|m| m[1].clone());
    let by_stamp = stamp[2].clone().unwrap_or_default();
    if !ts.trim_end_matches(crate::cli::format::js_ws).ends_with("});")
        || [&f.css, &f.js].iter().any(|file| match built_by(file) {
            Some(by) => by != by_stamp && !(kept && by == version),
            None => false,
        })
    {
        return Ok(Some("the last build did not finish (a command stopped while building)".into()));
    }
    let ts_name = f.ts.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    for file in [&f.css, &f.js] {
        if let Some(from) = jsr::exec(r"^ \* Source: (.+)$", "m", &head(file)).and_then(|m| m[1].clone()).map(|s| jsr::trim(&s).to_string()) {
            let base = Path::new(&from).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if base != ts_name {
                let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                return Ok(Some(format!("{name} was built from {from}, not {slug}.theme.ts")));
            }
        }
    }
    let css = std::fs::read_to_string(&f.css).unwrap_or_default();
    if crate::commands::upgrade::css::postcss::parse(&css, None).is_err() {
        return Ok(Some(format!("{slug}.css is not valid CSS (cut short or damaged)")));
    }
    Ok(None)
}

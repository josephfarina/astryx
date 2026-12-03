//! The install commands a theme refusal names: `addMatchingCore` and
//! `listedPackageInstall` (foundation/release/notices.mjs).
// TEMP: replace with the shell lane's port of foundation/release/notices.

use crate::commands::template::fsutil;
use crate::discovery::nodepath as np;
use crate::discovery::release::{self, ReleaseFacts};
use crate::json::Value;
use std::path::Path;

const CORE_PACKAGE: &str = "@astryxdesign/core";
const CLI_PACKAGE: &str = "@astryxdesign/cli";
const INSTALLED_FIELDS: &[&str] = &["dependencies", "devDependencies", "optionalDependencies"];

fn read_json(file: &str) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// `officialPackages()`: `(package, releasedWithCore)` from the official
/// list this CLI carries or its checkout derives; empty when it does not read.
fn official_packages() -> Vec<(String, bool)> {
    let cli_root = fsutil::path_str(&crate::cli::env::cli_root());
    let Ok(list) = crate::discovery::official_list::read_official_list(&cli_root) else { return Vec::new() };
    list.get("packages")
        .and_then(|p| p.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let name = p.get("package")?.as_str()?.to_string();
                    Some((name, p.get("releasedWithCore") == Some(&Value::Bool(true))))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn released_with_core_packages() -> Vec<String> {
    official_packages().into_iter().filter(|(_, w)| *w).map(|(n, _)| n).collect()
}

/// `movesWithCore(name)`.
fn moves_with_core(name: &str) -> bool {
    if name == CORE_PACKAGE || name == CLI_PACKAGE {
        return true;
    }
    let placeholder = regress::Regex::new(r"<[\w-]+>").unwrap();
    if placeholder.find(name).is_none() {
        return released_with_core_packages().iter().any(|n| n == name);
    }
    let mut pattern = String::from("^");
    let mut last = 0;
    for m in placeholder.find_iter(name) {
        pattern.push_str(&regex_escape(&name[last..m.start()]));
        pattern.push_str("[a-z0-9][a-z0-9.-]*");
        last = m.end();
    }
    pattern.push_str(&regex_escape(&name[last..]));
    pattern.push('$');
    let Ok(filled) = regress::Regex::with_flags(&pattern, "u") else { return false };
    let fills: Vec<(String, bool)> = official_packages().into_iter().filter(|(n, _)| filled.find(n).is_some()).collect();
    !fills.is_empty() && fills.iter().all(|(_, w)| *w)
}

fn regex_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if ".*+?^${}()|[]\\".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

use crate::discovery::release::pinned_version;

/// `isVersionRange(spec)`.
fn is_version_range(spec: &str) -> bool {
    if spec.trim().is_empty() || spec.encode_utf16().count() > 256 {
        return false;
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || ".-+^~<>=|*".contains(c) || is_js_space(c);
    if !spec.chars().all(allowed) {
        return false;
    }
    // A single `|` (not `||`) is refused.
    let chars: Vec<char> = spec.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c != '|' {
            continue;
        }
        let before = i > 0 && chars[i - 1] == '|';
        let after = i + 1 < chars.len() && chars[i + 1] == '|';
        if !before && !after {
            return false;
        }
    }
    true
}

/// JS `\s`.
fn is_js_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// `releaseSpec(name, release)`.
fn release_spec(name: &str, release: &str) -> String {
    if pinned_version(Some(release)).is_some() {
        format!("{name}@{release}")
    } else {
        format!("\"{name}@{release}\"")
    }
}

/// `projectFacts(cwd)`.
fn project_facts(cwd: &str) -> (String, ReleaseFacts) {
    let here = release::read_release_facts(cwd);
    let root = release::project_root_of(&here).unwrap_or_else(|| cwd.to_string());
    let facts = if np::resolve1(&root) == np::resolve1(cwd) { here } else { release::read_release_facts(&root) };
    (root, facts)
}

/// `projectCoreRelease(facts)`.
fn project_core_release(facts: &ReleaseFacts) -> Option<String> {
    release::core_version_of(facts).or_else(|| facts.declared_core_range.clone().filter(|d| is_version_range(d)))
}

fn names_one_release(version: Option<&str>) -> bool {
    version == Some("latest") || pinned_version(version).is_some()
}

/// `addVerb(root, facts, version)`.
fn add_verb(root: &str, facts: Option<&ReleaseFacts>, version: Option<&str>) -> String {
    let pm = crate::discovery::package_manager::detect_package_manager(Some(root));
    let add = match pm.as_str() {
        "pnpm" => "pnpm add",
        "yarn" => "yarn add",
        "bun" => "bun add",
        _ => "npm install",
    };
    let exactly = facts.map_or(false, |f| {
        names_one_release(version) && pinned_version(f.declared_core_range.as_deref().or(f.declared_cli_range.as_deref())).is_some()
    });
    if exactly {
        format!("{add} {}", if pm == "bun" { "--exact" } else { "-E" })
    } else {
        add.to_string()
    }
}

/// `addMatchingCore(cwd, name)`.
pub fn add_matching_core(cwd: &str, name: &str) -> String {
    let (root, facts) = project_facts(cwd);
    let release = if moves_with_core(name) { Some(project_core_release(&facts).unwrap_or_else(release::cli_version)) } else { None };
    let spec = match &release {
        Some(r) => release_spec(name, r),
        None => name.to_string(),
    };
    if let Some(g) = crate::discovery::package_manager::install_guidance_for(&[spec.clone()], cwd) {
        return g;
    }
    let verb = add_verb(&root, release.as_ref().map(|_| &facts), release.as_deref());
    format!("{verb} {spec}")
}

/// `installsPackage(dir, name)`.
fn installs_package(dir: &str, name: &str) -> bool {
    let Some(pkg) = read_json(&fsutil::join(dir, "package.json")) else { return false };
    INSTALLED_FIELDS.iter().any(|f| pkg.get(*f).and_then(|d| d.get(name)).map_or(false, |v| v.is_string()))
}

/// `listedPackageInstall(cwd, name)`.
pub fn listed_package_install(cwd: &str, name: &str) -> Option<String> {
    let (_, moved) = crate::cli::nudge::install_folder(Path::new(cwd))?;
    if moved {
        return None;
    }
    let root = release::project_root_of(&release::read_release_facts(cwd)).unwrap_or_else(|| cwd.to_string());
    if !installs_package(&root, name) {
        return None;
    }
    let pm = crate::discovery::package_manager::detect_package_manager(Some(&root));
    Some(
        match pm.as_str() {
            "pnpm" => "pnpm install",
            "yarn" => "yarn install",
            "bun" => "bun install",
            _ => "npm install",
        }
        .to_string(),
    )
}

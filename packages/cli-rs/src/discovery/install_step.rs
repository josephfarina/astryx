//! Port of `installStepFor` and the install plan it reads in
//! `foundation/discovery/template-needs.mjs`: how the project at a folder
//! installs some packages, in its package manager and at the versions it
//! names.

use super::nodepath as np;

// TEMP: an integration's `installGuidance` replaces the command once the
// declared CLI settings record it (`installGuidanceFor`).

/// `resolveInstallVerb(target)`: the add verb and package manager, or the
/// folder whose lockfiles disagree.
enum Verb {
    Add { verb: &'static str, pm: String },
    Undecided { dir: String },
}

fn add_verb(pm: &str) -> Option<&'static str> {
    Some(match pm {
        "pnpm" => "pnpm add",
        "yarn" => "yarn add",
        "bun" => "bun add",
        "npm" => "npm install",
        _ => return None,
    })
}

fn resolve_install_verb(target: &str) -> Verb {
    let root = super::paths::find_workspace_root(target);
    let mut dir = np::resolve1(target);
    loop {
        if let Some(d) = super::package_manager::decide_package_manager_in(&dir) {
            if d.ambiguous {
                return Verb::Undecided { dir };
            }
            let pm = if add_verb(&d.pm).is_some() { d.pm.clone() } else { "npm".into() };
            return Verb::Add { verb: add_verb(&pm).unwrap(), pm };
        }
        let parent = np::dirname(&dir);
        if dir == root || parent == dir {
            break;
        }
        dir = parent;
    }
    Verb::Add { verb: "npm install", pm: "npm".into() }
}

/// `cliPackageRanges()`: the CLI package's own devDependencies.
fn cli_package_ranges() -> crate::json::Value {
    np::read_json(&np::join2(&crate::cli::env::cli_root().to_string_lossy(), "package.json"))
        .and_then(|p| p.get("devDependencies").cloned())
        .unwrap_or(crate::json::Value::Null)
}

/// `installSpecs(packages, cwd)`: (specs, exact).
fn install_specs(packages: &[String], cwd: &str) -> (Vec<String>, bool) {
    use super::doc_compiler::links::{core_matched_add_with, release_spec};
    let ranges = cli_package_ranges();
    let matched: Vec<Option<(String, bool)>> = packages.iter().map(|p| core_matched_add_with(cwd, p, false)).collect();
    let specs = packages
        .iter()
        .zip(&matched)
        .map(|(p, m)| match m {
            Some((release, _)) => release_spec(p, release),
            None => match ranges.get(p.as_str()).and_then(|v| v.as_str()) {
                Some(r) if !r.is_empty() && r != "*" => format!("{p}@\"{r}\""),
                _ => p.clone(),
            },
        })
        .collect();
    let exact = !matched.is_empty() && matched.iter().all(|m| matches!(m, Some((_, true))));
    (specs, exact)
}

/// `exactAddFlag(pm)`.
pub fn exact_add_flag(pm: &str) -> &'static str {
    if pm == "bun" {
        "--exact"
    } else {
        "-E"
    }
}

/// `installStepFor(packages, cwd)`: the line to print, and a note when the
/// project's lockfiles disagree.
pub fn install_step_for(packages: &[String], cwd: &str) -> (String, Option<String>) {
    let resolved = resolve_install_verb(cwd);
    let (specs, exact) = install_specs(packages, cwd);
    match resolved {
        Verb::Add { verb, pm } if !specs.is_empty() => {
            let verb = if exact { format!("{verb} {}", exact_add_flag(&pm)) } else { verb.to_string() };
            (format!("{verb} {}", specs.join(" ")), None)
        }
        resolved => {
            let where_ = match &resolved {
                Verb::Undecided { dir, .. } => {
                    let r = np::relative(cwd, dir);
                    if r.is_empty() { ".".to_string() } else { r }
                }
                _ => ".".into(),
            };
            (
                format!("npm install {}{}", if exact { format!("{} ", exact_add_flag("npm")) } else { String::new() }, specs.join(" ")),
                Some(format!(
                    "the lockfiles in {} disagree; use the package manager this project uses",
                    if where_ == "." { "this folder".to_string() } else { where_ }
                )),
            )
        }
    }
}

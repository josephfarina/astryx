//! Port of the install plan in `foundation/discovery/template-needs.mjs`
//! (`installCommandFor`, `installStepFor`): how the project at a folder
//! installs some packages, in its package manager and at the versions it
//! names, or the line its integrations give for adding packages.

use super::nodepath as np;
use super::package_manager as pm;
use crate::cli::notices::{core_matched_add, exact_add_flag, release_spec};

/// The add verb of each package manager (`ADD_VERB`).
fn add_verb(pm_name: &str) -> Option<&'static str> {
    Some(match pm_name {
        "pnpm" => "pnpm add",
        "yarn" => "yarn add",
        "bun" => "bun add",
        "npm" => "npm install",
        _ => return None,
    })
}

/// `resolveInstallVerb(target)`: the add verb and package manager, or the
/// folder whose lockfiles disagree, with those lockfiles.
enum Resolved {
    Add { verb: &'static str, pm: String },
    Undecided { dir: String, lockfiles: Vec<String> },
}

fn resolve_install_verb(target: &str) -> Resolved {
    let root = super::paths::find_workspace_root(target);
    let mut dir = np::resolve1(target);
    loop {
        if let Some(decision) = pm::decide_package_manager_in(&dir) {
            if decision.ambiguous {
                return Resolved::Undecided { dir, lockfiles: decision.lockfiles.iter().map(|l| l.file.to_string()).collect() };
            }
            let pm_name = if add_verb(&decision.pm).is_some() { decision.pm.clone() } else { "npm".into() };
            return Resolved::Add { verb: add_verb(&pm_name).unwrap_or("npm install"), pm: pm_name };
        }
        let parent = np::dirname(&dir);
        if dir == root || parent == dir {
            break;
        }
        dir = parent;
    }
    Resolved::Add { verb: "npm install", pm: "npm".into() }
}

/// `cliPackageRanges()`: the CLI package's own devDependencies.
fn cli_package_ranges() -> Vec<(String, String)> {
    let pkg = np::read_json(&np::join2(super::paths::cli_root(), "package.json"));
    pkg.as_ref()
        .and_then(|p| p.get("devDependencies"))
        .and_then(|d| d.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), crate::cli::format::js_string(v))).collect())
        .unwrap_or_default()
}

/// `installPlan(packages, cwd)`: the package manager, each package as the
/// command names it, as guidance names it, and whether it saves them exactly.
struct Plan {
    resolved: Resolved,
    specs: Vec<String>,
    guided: Vec<String>,
    exact: bool,
}

fn install_plan(packages: &[String], cwd: &str) -> Plan {
    let ranges = cli_package_ranges();
    let matched: Vec<Option<(String, bool)>> = packages.iter().map(|p| core_matched_add(cwd, p, false)).collect();
    let specs = packages
        .iter()
        .zip(&matched)
        .map(|(p, m)| {
            if let Some((release, _)) = m {
                return release_spec(p, release);
            }
            match ranges.iter().find(|(k, _)| k == p) {
                Some((_, r)) if !r.is_empty() && r != "*" => format!("{p}@\"{r}\""),
                _ => p.clone(),
            }
        })
        .collect();
    // Guidance names the bare packages, so the integration's own rule picks
    // versions; a package released with Core is named at its release.
    let guided = packages
        .iter()
        .zip(&matched)
        .map(|(p, m)| match m {
            Some((release, _)) => release_spec(p, release),
            None => p.clone(),
        })
        .collect();
    let exact = !matched.is_empty() && matched.iter().all(|m| matches!(m, Some((_, true))));
    Plan { resolved: resolve_install_verb(cwd), specs, guided, exact }
}

/// `installCommandFor(packages, cwd, shownFrom)`: the install command, or why
/// there is none, and the guidance the project's integrations give, which
/// printers show instead of the command.
#[derive(Debug, Clone, Default)]
pub struct InstallCommand {
    pub command: Option<String>,
    pub no_command_reason: Option<String>,
    pub guidance: Option<String>,
}

fn plan_command(plan: &Plan, cwd: &str, shown_from: &str) -> InstallCommand {
    if plan.specs.is_empty() {
        return InstallCommand::default();
    }
    let guidance = pm::install_guidance_for(&plan.guided, cwd);
    match &plan.resolved {
        Resolved::Add { verb, pm } => {
            let verb = if plan.exact { format!("{verb} {}", exact_add_flag(pm)) } else { verb.to_string() };
            InstallCommand { command: Some(format!("{verb} {}", plan.specs.join(" "))), no_command_reason: None, guidance }
        }
        Resolved::Undecided { dir, lockfiles } => {
            let r = np::relative(shown_from, dir);
            let where_ = if r.is_empty() { ".".to_string() } else { r };
            InstallCommand {
                command: None,
                no_command_reason: Some(format!(
                    "Install missing dependencies: {}. No install command: {where_} has {}, and nothing there says which package manager to use.",
                    plan.specs.join(" "),
                    lockfiles.join(" and ")
                )),
                guidance,
            }
        }
    }
}

/// `installCommandFor(packages, cwd, shownFrom)`; `shown_from` is the folder
/// the reason names other folders from.
pub fn install_command_for(packages: &[String], cwd: &str, shown_from: &str) -> InstallCommand {
    if packages.is_empty() {
        return InstallCommand::default();
    }
    plan_command(&install_plan(packages, cwd), cwd, shown_from)
}

/// `installStepFor(packages, cwd)`: the line to print (the integrations'
/// guidance, else the command), and a note when the project's lockfiles
/// disagree.
pub fn install_step_for(packages: &[String], cwd: &str) -> (String, Option<String>) {
    let plan = install_plan(packages, cwd);
    let cmd = plan_command(&plan, cwd, cwd);
    if let Some(g) = cmd.guidance {
        return (g, None);
    }
    if let Some(c) = cmd.command {
        return (c, None);
    }
    let where_ = match &plan.resolved {
        Resolved::Undecided { dir, .. } => {
            let r = np::relative(cwd, dir);
            if r.is_empty() {
                ".".to_string()
            } else {
                r
            }
        }
        Resolved::Add { .. } => ".".to_string(),
    };
    let flag = if plan.exact { format!("{} ", exact_add_flag("npm")) } else { String::new() };
    (
        format!("npm install {flag}{}", plan.specs.join(" ")),
        Some(format!(
            "the lockfiles in {} disagree; use the package manager this project uses",
            if where_ == "." { "this folder".to_string() } else { where_ }
        )),
    )
}

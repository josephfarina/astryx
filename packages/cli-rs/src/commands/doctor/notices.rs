//! The install and upgrade commands doctor prints: the parts of
//! `foundation/release/notices.mjs` and `foundation/discovery/template-needs.mjs`
//! its checks read.
// TEMP: replace with the shell lane's port of foundation/release/notices.mjs.

use crate::discovery::package_manager as pm;
use crate::discovery::release::{self, ReleaseFacts};
use crate::discovery::{nodepath as np, paths, semver};
use crate::json::Value;

pub const CLI_PACKAGE: &str = "@astryxdesign/cli";
pub const CORE_PACKAGE: &str = "@astryxdesign/core";

pub const RUN_FROM_PROJECT: &str = "Run this from the Astryx project's folder, or declare an Astryx package in this folder's package.json to make it a project of its own.";

/// The install verb of each package manager (`ADD`).
fn add_word(pm_name: &str) -> &'static str {
    match pm_name {
        "pnpm" => "pnpm add",
        "yarn" => "yarn add",
        "bun" => "bun add",
        _ => "npm install",
    }
}

/// `pinnedVersion(spec)`: the one version a spec pins, or None.
pub fn pinned_version(spec: Option<&str>) -> Option<String> {
    let s = spec.unwrap_or("");
    let t = s.trim_matches(paths::js_ws);
    let t = t.strip_prefix('=').unwrap_or(t);
    let t = t.strip_prefix('v').unwrap_or(t);
    if release::is_release_version(Some(t)) {
        Some(t.to_string())
    } else {
        None
    }
}

/// `isVersionRange(spec)`.
pub fn is_version_range(spec: &str) -> bool {
    if spec.trim_matches(paths::js_ws).is_empty() || spec.encode_utf16().count() > 256 {
        return false;
    }
    if crate::doctor_re!(r"[^0-9A-Za-z.\-+^~<>=|*\s]", "u").find(spec).is_some() {
        return false;
    }
    crate::doctor_re!(r"(?:^|[^|])\|(?:[^|]|$)", "u").find(spec).is_none()
}

/// `exactAddFlag(pm)`.
pub fn exact_add_flag(pm_name: &str) -> &'static str {
    if pm_name == "bun" {
        "--exact"
    } else {
        "-E"
    }
}

fn names_one_release(version: Option<&str>) -> bool {
    version == Some("latest") || pinned_version(version).is_some()
}

fn saves_exactly(facts: &ReleaseFacts, version: Option<&str>) -> bool {
    names_one_release(version) && pinned_version(facts.declared_core_range.as_deref().or(facts.declared_cli_range.as_deref())).is_some()
}

fn add_verb(root: &str, facts: Option<&ReleaseFacts>, version: Option<&str>) -> String {
    let p = pm::detect_package_manager(Some(root));
    let add = add_word(&p);
    match facts {
        Some(f) if saves_exactly(f, version) => format!("{add} {}", exact_add_flag(&p)),
        _ => add.to_string(),
    }
}

/// `addVerbFor(root, version)`.
pub fn add_verb_for(root: &str, version: Option<&str>) -> String {
    let facts = if names_one_release(version) { Some(release::read_release_facts(root)) } else { None };
    add_verb(root, facts.as_ref(), version)
}

/// The official packages and whether each is released with Core.
fn official_packages() -> Vec<(String, bool)> {
    let Ok(list) = crate::discovery::official_list::read_official_list() else { return vec![] };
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

/// The names of the official packages this CLI lists.
pub fn official_package_names() -> Vec<String> {
    official_packages().into_iter().map(|(n, _)| n).collect()
}

fn released_with_core_packages() -> Vec<String> {
    official_packages().into_iter().filter(|(_, w)| *w).map(|(n, _)| n).collect()
}

fn released_with_core_in(root: &str) -> Vec<String> {
    let with_core = released_with_core_packages();
    crate::discovery::integrations::read_declared_dependencies(root)
        .into_iter()
        .map(|(n, _)| n)
        .filter(|n| with_core.contains(n))
        .collect()
}

fn same_path(a: &str, b: &str) -> bool {
    np::resolve1(a) == np::resolve1(b)
}

/// `projectFacts(cwd)`: the project root and its release facts.
fn project_facts(cwd: &str) -> (String, ReleaseFacts) {
    let here = release::read_release_facts(cwd);
    let root = release::project_root_of(&here).unwrap_or_else(|| cwd.to_string());
    if same_path(&root, cwd) {
        (root, here)
    } else {
        let f = release::read_release_facts(&root);
        (root, f)
    }
}

fn project_core_release(facts: &ReleaseFacts) -> Option<String> {
    release::core_version_of(facts).or_else(|| facts.declared_core_range.clone().filter(|d| is_version_range(d)))
}

fn core_release(facts: &ReleaseFacts) -> String {
    project_core_release(facts).unwrap_or_else(release::cli_version)
}

/// `movesWithCore(name)`.
fn moves_with_core(name: &str) -> bool {
    if name == CORE_PACKAGE || name == CLI_PACKAGE {
        return true;
    }
    let placeholder = crate::doctor_re!(r"<[\w-]+>", "u");
    if placeholder.find(name).is_none() {
        return released_with_core_packages().iter().any(|n| n == name);
    }
    let mut pattern = String::from("^");
    let mut last = 0;
    let escape = |s: &str| {
        let mut o = String::new();
        for c in s.chars() {
            if ".*+?^${}()|[]\\".contains(c) {
                o.push('\\');
            }
            o.push(c);
        }
        o
    };
    for m in placeholder.find_iter(name) {
        pattern.push_str(&escape(&name[last..m.start()]));
        pattern.push_str("[a-z0-9][a-z0-9.-]*");
        last = m.end();
    }
    pattern.push_str(&escape(&name[last..]));
    pattern.push('$');
    let Ok(filled) = regress::Regex::with_flags(&pattern, "u") else { return false };
    let fills: Vec<(String, bool)> = official_packages().into_iter().filter(|(n, _)| filled.find(n).is_some()).collect();
    !fills.is_empty() && fills.iter().all(|(_, w)| *w)
}

/// `coreMatchedAdd(cwd, name)`: `(release, exact)`.
pub fn core_matched_add(cwd: &str, name: &str, project_only: bool) -> Option<(String, bool)> {
    if !moves_with_core(name) {
        return None;
    }
    let (_, facts) = project_facts(cwd);
    let release = if project_only { project_core_release(&facts)? } else { core_release(&facts) };
    let exact = saves_exactly(&facts, Some(&release));
    Some((release, exact))
}

/// `releaseSpec(name, release)`.
pub fn release_spec(name: &str, release: &str) -> String {
    if pinned_version(Some(release)).is_some() {
        format!("{name}@{release}")
    } else {
        format!("\"{name}@{release}\"")
    }
}

/// `addMatchingCore(cwd, name)`.
pub fn add_matching_core(cwd: &str, name: &str) -> String {
    let (root, facts) = project_facts(cwd);
    let release = if moves_with_core(name) { Some(core_release(&facts)) } else { None };
    let spec = match &release {
        Some(r) => release_spec(name, r),
        None => name.to_string(),
    };
    if let Some(g) = pm::install_guidance_for(std::slice::from_ref(&spec), cwd) {
        return g;
    }
    let verb = add_verb(&root, release.as_ref().map(|_| &facts), release.as_deref());
    format!("{verb} {spec}")
}

fn with_core_at(root: &str, version: &str, cli: bool) -> String {
    let mut names = vec![CORE_PACKAGE.to_string()];
    if cli {
        names.push(CLI_PACKAGE.to_string());
    }
    names.extend(released_with_core_in(root));
    names.iter().map(|n| format!("{n}@{version}")).collect::<Vec<_>>().join(" ")
}

pub struct InstallFolder {
    pub dir: String,
    pub moved: bool,
}

/// `installFolder(cwd)`.
pub fn install_folder(cwd: &str) -> Option<InstallFolder> {
    let project = paths::find_astryx_project(cwd)?;
    match paths::find_package_root(cwd) {
        Some(n) if n != project => Some(InstallFolder { dir: project, moved: true }),
        _ => Some(InstallFolder { dir: cwd.to_string(), moved: false }),
    }
}

fn project_root(cwd: &str) -> String {
    release::project_root_of(&release::read_release_facts(cwd)).unwrap_or_else(|| cwd.to_string())
}

/// `projectAddCommand(cwd)`: the command that adds `name`, or None.
pub fn project_add_command(cwd: &str, name: &str) -> Option<String> {
    let target = install_folder(cwd)?;
    if target.moved {
        return None;
    }
    let add = add_word(&pm::detect_package_manager(Some(cwd)));
    Some(pm::install_guidance_for(&[name.to_string()], cwd).unwrap_or_else(|| format!("{add} {name}")))
}

/// `alignCliAndCore({cwd, cli, core})`.
pub fn align_cli_and_core(cwd: &str, cli: &str, core: &str) -> Option<String> {
    let target = install_folder(cwd)?;
    if target.moved {
        return None;
    }
    let root = project_root(cwd);
    let newer = semver::semver_compare(cli, core) > 0.0;
    let add = add_verb_for(&root, Some(if newer { cli } else { core }));
    if newer {
        let opts = pm::InvocationOptions { installed: true, ..Default::default() };
        Some(format!(
            "{add} {}, then {} upgrade --from {core} --apply",
            with_core_at(&root, cli, false),
            pm::get_cli_invocation_with(Some(&root), &opts)
        ))
    } else {
        Some(format!("{add} {CLI_PACKAGE}@{core}"))
    }
}

/// `installsPackage(dir, name)`: the package.json lists `name` among what its
/// install gets (a peer dependency does not count).
fn installs_package(dir: &str, name: &str) -> bool {
    let Some(pkg) = np::read_json(&np::join2(dir, "package.json")) else { return false };
    ["dependencies", "devDependencies", "optionalDependencies"]
        .iter()
        .any(|f| matches!(pkg.get(*f).and_then(|m| m.get(name)), Some(Value::String(_))))
}

/// `installDependenciesCommand(targetDir)`.
fn install_dependencies_command(dir: &str) -> &'static str {
    match pm::detect_package_manager(Some(dir)).as_str() {
        "pnpm" => "pnpm install",
        "yarn" => "yarn install",
        "bun" => "bun install",
        _ => "npm install",
    }
}

/// `listedPackageInstall(cwd, name)`.
pub fn listed_package_install(cwd: &str, name: &str) -> Option<String> {
    let target = install_folder(cwd)?;
    if target.moved {
        return None;
    }
    let root = project_root(cwd);
    if installs_package(&root, name) {
        Some(install_dependencies_command(&root).to_string())
    } else {
        None
    }
}

/// `addCliCommandFor(cwd, version)` (via `cliInstallAdvice`): the command and
/// whether it installs the CLI the project declares.
pub fn add_cli_command_for(cwd: &str, version: &str) -> Option<(String, bool)> {
    let target = install_folder(cwd)?;
    if target.moved {
        return None;
    }
    let root = project_root(cwd);
    if let Some(install) = listed_package_install(cwd, CLI_PACKAGE) {
        return Some((install, true));
    }
    Some((format!("{} {CLI_PACKAGE}@{version}", add_verb_for(&root, Some(version))), false))
}

/// `projectInstall(target, root, version)`.
pub fn project_install(target: &InstallFolder, root: &str, version: &str) -> String {
    let add = format!("{} {}", add_verb_for(root, Some(version)), with_core_at(root, version, true));
    if target.moved {
        pm::command_in_folder(root, &add)
    } else {
        add
    }
}

/// `ADD_VERB` and the package manager of an install command
/// (`resolveInstallVerb`): Err with the folder and its lockfiles when they
/// disagree.
fn resolve_install_verb(target: &str) -> Result<(&'static str, String), (String, Vec<String>)> {
    let root = paths::find_workspace_root(target);
    let mut dir = np::resolve1(target);
    loop {
        if let Some(decision) = pm::decide_package_manager_in(&dir) {
            if decision.ambiguous {
                return Err((dir, decision.lockfiles.iter().map(|l| l.file.to_string()).collect()));
            }
            let p = match decision.pm.as_str() {
                "pnpm" | "yarn" | "bun" | "npm" => decision.pm.clone(),
                _ => "npm".to_string(),
            };
            return Ok((add_word(&p), p));
        }
        let parent = np::dirname(&dir);
        if dir == root || parent == dir {
            break;
        }
        dir = parent;
    }
    Ok(("npm install", "npm".into()))
}

fn cli_package_ranges() -> Vec<(String, String)> {
    let pkg = np::read_json(&np::join2(paths::cli_root(), "package.json"));
    pkg.as_ref()
        .and_then(|p| p.get("devDependencies"))
        .and_then(|d| d.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), crate::cli::format::js_string(v))).collect())
        .unwrap_or_default()
}

struct Plan {
    resolved: Result<(&'static str, String), (String, Vec<String>)>,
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
            if let Some((r, _)) = m {
                return release_spec(p, r);
            }
            match ranges.iter().find(|(k, _)| k == p) {
                Some((_, r)) if !r.is_empty() && r != "*" => format!("{p}@\"{r}\""),
                _ => p.clone(),
            }
        })
        .collect();
    let guided = packages
        .iter()
        .zip(&matched)
        .map(|(p, m)| match m {
            Some((r, _)) => release_spec(p, r),
            None => p.clone(),
        })
        .collect();
    let exact = !matched.is_empty() && matched.iter().all(|m| matches!(m, Some((_, true))));
    Plan { resolved: resolve_install_verb(cwd), specs, guided, exact }
}

/// `installCommandFor(packages, cwd).installGuidance`, and the command when the
/// package manager is decided.
pub struct InstallCommand {
    pub command: Option<String>,
    pub guidance: Option<String>,
}

fn plan_command(plan: &Plan, cwd: &str) -> InstallCommand {
    if plan.specs.is_empty() {
        return InstallCommand { command: None, guidance: None };
    }
    let guidance = pm::install_guidance_for(&plan.guided, cwd);
    match &plan.resolved {
        Ok((verb, p)) => {
            let verb = if plan.exact { format!("{verb} {}", exact_add_flag(p)) } else { verb.to_string() };
            InstallCommand { command: Some(format!("{verb} {}", plan.specs.join(" "))), guidance }
        }
        Err(_) => InstallCommand { command: None, guidance },
    }
}

/// `installCommandFor(packages, cwd)`.
pub fn install_command_for(packages: &[String], cwd: &str) -> InstallCommand {
    if packages.is_empty() {
        return InstallCommand { command: None, guidance: None };
    }
    plan_command(&install_plan(packages, cwd), cwd)
}

/// `installStepFor(packages, cwd)`: `(line, note)`.
pub fn install_step_for(packages: &[String], cwd: &str) -> (String, Option<String>) {
    let plan = install_plan(packages, cwd);
    let cmd = plan_command(&plan, cwd);
    if let Some(g) = cmd.guidance {
        return (g, None);
    }
    if let Some(c) = cmd.command {
        return (c, None);
    }
    let place = match &plan.resolved {
        Err((dir, _)) => {
            let r = np::relative(cwd, dir);
            if r.is_empty() {
                ".".to_string()
            } else {
                r
            }
        }
        Ok(_) => ".".to_string(),
    };
    let flag = if plan.exact { format!("{} ", exact_add_flag("npm")) } else { String::new() };
    (
        format!("npm install {flag}{}", plan.specs.join(" ")),
        Some(format!(
            "the lockfiles in {} disagree; use the package manager this project uses",
            if place == "." { "this folder".to_string() } else { place }
        )),
    )
}

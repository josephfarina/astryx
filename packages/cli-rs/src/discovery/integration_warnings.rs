//! Port of `foundation/integrations/integration-warnings.mjs`: the stderr
//! warnings everyday commands print when a loaded integration has issues.
//! Owner: the `doctor` lane.

use super::project::{Project, ProjectIssue};
use crate::cli::command::Out;

/// `pointsToDoctor(issue, {doctorReadsCore})`: whether doctor shows the
/// issue. A duplicate provider is said on its own line; an issue that
/// compares a component with Core components needs a Core doctor reads.
pub fn points_to_doctor(issue: &ProjectIssue, doctor_reads_core: bool) -> bool {
    if issue.code == "duplicate_provider" {
        return false;
    }
    doctor_reads_core || !issue.needs_core
}

/// `doctorChecksOutside(integration)`: outside a project doctor names the
/// issues only of an integration installed for the computer that loads.
pub fn doctor_checks_outside(r: &super::integrations::Record) -> bool {
    r.get("__computer").and_then(|v| v.as_bool()) == Some(true) && super::docmod::is_nullish(r.get("__loadError"))
}

/// `validateCommand(pkg, unnamedLocal)`.
fn validate_command(pkg: &str, unnamed_local: &[String]) -> String {
    if unnamed_local.iter().any(|l| l == pkg) {
        "doctor integration validate".into()
    } else {
        format!("doctor integration validate {}", crate::text::shell_arg::shell_arg(pkg))
    }
}

/// `unnamedLocalLabels(records)`: the labels of local integrations whose
/// package.json has no name.
fn unnamed_local_labels(records: &[super::integrations::Record]) -> Vec<String> {
    records
        .iter()
        .filter(|r| r.get("__local").and_then(|v| v.as_bool()) == Some(true))
        .filter_map(|r| r.get("name").and_then(|v| v.as_str()))
        .filter(|name| !super::integrations::is_package_name(name))
        .map(String::from)
        .collect()
}

/// `warnOnIntegrationIssues(project, {json})` for a loaded project: one
/// `Warning:` line per package with issues, naming the check that shows
/// them, and a line of its own for each issue that check cannot show.
pub fn warn_on_integration_issues(project: &Project, json: bool, out: &mut Out) {
    if json {
        return;
    }
    super::validate_contributions::register();
    let cwd = project.cwd.clone();
    // Doctor reads only the project's installed Core, never the one the
    // answering CLI carries. Asked only for an issue that needs a Core.
    let mut project_core: Option<bool> = None;
    // Outside a project doctor checks the computer: of the integrations the
    // folder loads, it names the issues of those installed for the computer
    // that load.
    let mut doctor_names: Option<Option<Vec<String>>> = None;
    let mut counts: Vec<(String, usize)> = Vec::new();
    let mut checked_alone: Vec<String> = Vec::new();
    let print_own_line = |out: &mut Out, issue: &ProjectIssue| {
        // Name the package unless the message already does.
        let named = issue.message.contains(&issue.package);
        out.eprintln(&format!("Warning: {}{}", if named { String::new() } else { format!("{}: ", issue.package) }, issue.message));
    };
    for issue in project.issues() {
        if issue.code == "duplicate_provider" {
            out.eprintln(&format!("Warning: {}", issue.message));
            continue;
        }
        if issue.needs_core {
            let reads_core = *project_core.get_or_insert_with(|| super::paths::find_project_core_dir(&cwd).is_some());
            if !points_to_doctor(&issue, reads_core) {
                print_own_line(out, &issue);
                continue;
            }
        }
        let names = doctor_names.get_or_insert_with(|| {
            super::release::is_outside_project(&cwd).then(|| {
                project.loaded_integrations.iter().filter(|i| doctor_checks_outside(i)).filter_map(|i| i.get("name").and_then(|v| v.as_str()).map(String::from)).collect()
            })
        });
        let covered = names.as_ref().map_or(true, |n| n.contains(&issue.package));
        if !covered {
            // `doctor integration validate` does not resolve replacements, so
            // it cannot show a replacement finding.
            if issue.needs_catalog {
                print_own_line(out, &issue);
                continue;
            }
            if !checked_alone.contains(&issue.package) {
                checked_alone.push(issue.package.clone());
            }
        }
        match counts.iter_mut().find(|(p, _)| *p == issue.package) {
            Some(e) => e.1 += 1,
            None => counts.push((issue.package.clone(), 1)),
        }
    }
    let unnamed_local = unnamed_local_labels(&project.loaded_integrations);
    for (pkg, n) in counts {
        let command = if checked_alone.contains(&pkg) {
            super::package_manager::format_cli_command(&validate_command(&pkg, &unnamed_local), None)
        } else {
            super::package_manager::format_cli_command("doctor", None)
        };
        out.eprintln(&format!("Warning: {pkg} has {n} integration issue(s). Run: {command}"));
    }
}

/// `warnOnIntegrationIssues(integrations, {json})` for a list of loaded
/// integration records (no project).
pub fn warn_on_integrations(integrations: &[super::integrations::Record], json: bool, out: &mut Out) {
    if json {
        return;
    }
    let mut counts: Vec<(String, usize)> = Vec::new();
    for r in integrations {
        if let Some(c) = r.get("__providerConflict").filter(|v| v.is_object() && v.get("__js").is_none()) {
            out.eprintln(&format!("Warning: {}", super::paths::js_string(c.get("message"))));
            continue;
        }
        let issues = super::validate_contributions::validate_loaded(r);
        if issues.is_empty() {
            continue;
        }
        let pkg = r.get("name").and_then(|v| v.as_str()).or(r.get("__spec").and_then(|v| v.as_str())).unwrap_or("(integration)").to_string();
        match counts.iter_mut().find(|(p, _)| *p == pkg) {
            Some(e) => e.1 = issues.len(),
            None => counts.push((pkg, issues.len())),
        }
    }
    let unnamed_local = unnamed_local_labels(integrations);
    for (pkg, n) in counts {
        let command = super::package_manager::format_cli_command(&validate_command(&pkg, &unnamed_local), None);
        out.eprintln(&format!("Warning: {pkg} has {n} integration issue(s). Run: {command}"));
    }
}

//! The run's base on the shell side (clients/cli/lib/base-gate.mjs): which
//! commands and options help lists, and the one requirement check that runs
//! before any command body. The resolution itself is `crate::bases`.

use crate::bases::requirements::{self, check_requirements, refusal_line, Part, Requirement};
use crate::bases::{BaseResolution, CORE_BASE_NAME};
use crate::cli::command::{ErrorOpts, Out, Suggestion};
use crate::cli::program::{Node, OptSpec};

pub use crate::bases::steps::BASE_STEPS;
pub use crate::bases::{core_base, ActiveBase};

/// `helpBase()`: the base help and the manifest read, or None when the run's
/// base does not resolve (the run then fails before any work, and help lists
/// everything).
pub fn help_base() -> Option<ActiveBase> {
    match crate::bases::run_base(None) {
        BaseResolution::Found(b) => Some(b),
        BaseResolution::Failed { .. } => None,
    }
}

/// `isAvailable(base, requires, subcommands)`.
pub fn is_available(base: &ActiveBase, requires: Option<&[String]>, subcommands: &[bool]) -> bool {
    requirements::is_available(base, requires, subcommands)
}

/// `commandAvailable(cmd, base)`.
pub fn command_available(cmd: &Node, base: Option<&ActiveBase>) -> bool {
    let Some(base) = base else { return true };
    if base.core {
        return true;
    }
    let subs: Vec<bool> = cmd.commands.iter().filter(|c| c.name != "help").map(|c| command_available(c, Some(base))).collect();
    is_available(base, cmd.requires.as_deref(), &subs)
}

/// `optionAvailable(cmd, option, base)`.
pub fn option_available(_cmd: &Node, option: &OptSpec, base: Option<&ActiveBase>) -> bool {
    let Some(base) = base else { return true };
    if base.core {
        return true;
    }
    is_available(base, option.requires.as_deref(), &[])
}

/// `servedSubcommands(cmd)`: the subcommands help lists, `help` aside.
pub fn served_subcommands(cmd: &Node) -> Vec<&Node> {
    let base = help_base();
    cmd.commands.iter().filter(|c| !c.hidden && c.name != "help" && command_available(c, base.as_ref())).collect()
}

/// `scanRootArgs(argv, options, {unknown: 'skip'})` with only the options
/// that take a value known by `takes_value`: each `--base` value given, the
/// last one winning, and the operand.
struct RootScan {
    operand: Option<String>,
    base: Option<Option<String>>,
}

fn scan_root(argv: &[String], root: Option<&Node>, unknown_skip: bool, past_operand: bool) -> RootScan {
    let mut out = RootScan { operand: None, base: None };
    let mut i = 0;
    while i < argv.len() {
        let arg = &argv[i];
        if arg.chars().count() < 2 || !arg.starts_with('-') {
            if out.operand.is_none() {
                out.operand = Some(arg.clone());
            }
            if !past_operand {
                break;
            }
            i += 1;
            continue;
        }
        if arg == "--" && unknown_skip {
            if out.operand.is_none() && i + 1 < argv.len() {
                out.operand = Some(argv[i + 1].clone());
            }
            break;
        }
        let equals = if arg.starts_with("--") { arg.find('=') } else { None };
        let flag = equals.map_or(arg.as_str(), |e| &arg[..e]);
        // Without the program only `--base` is known, as a flag that takes a value.
        let (known, required, optional, long) = match root {
            Some(r) => match r.options.iter().find(|o| o.long.as_deref() == Some(flag) || o.short.as_deref() == Some(flag)) {
                Some(o) => (true, o.required, o.optional, o.long.clone()),
                None => (false, false, false, None),
            },
            None if flag == "--base" => (true, true, false, Some("--base".to_string())),
            None => (false, false, false, None),
        };
        if !known || (equals.is_some() && !required && !optional) {
            if !unknown_skip {
                break;
            }
            i += 1;
            continue;
        }
        let next = argv.get(i + 1);
        let mut value: Option<String> = None;
        if let Some(e) = equals {
            value = Some(arg[e + 1..].to_string());
        } else if required && next.is_some() {
            i += 1;
            value = Some(argv[i].clone());
        } else if optional && next.is_some_and(|n| !(n.chars().count() > 1 && n.starts_with('-'))) {
            i += 1;
            value = Some(argv[i].clone());
        }
        if long.as_deref() == Some("--base") {
            out.base = Some(value);
        }
        i += 1;
    }
    out
}

/// The package `--base` names in these arguments, read as the bin reads it
/// before Commander parses (root options after the command's words too).
pub fn requested_in(argv: &[String]) -> Option<String> {
    scan_root(argv, None, true, true).base.flatten()
}

/// `firstOperand(argv, program)`.
fn first_operand(argv: &[String]) -> Option<String> {
    scan_root(argv, Some(crate::cli::program::root()), true, false).operand
}

/// `readsCore()`'s project load: where an integration can load, or `--base`
/// names a package other than Core, the project loads to learn which base
/// the run reads.
pub fn load_project_for_base(cwd: &std::path::Path) {
    let named = crate::bases::requested_base();
    if !crate::cli::env::may_have_integrations(cwd) && named.as_deref().is_none_or(|n| n == CORE_BASE_NAME) {
        return;
    }
    let c = cwd.to_string_lossy();
    if !crate::discovery::package_manager::has_recorded_project(Some(&c)) {
        let _ = crate::discovery::project::Project::load(&c);
    }
}

/// `refuseHelpWithoutBase(argv)`: a help run whose base does not resolve
/// fails as every other run does. Returns the exit code when it refused.
pub fn refuse_help_without_base(argv: &[String], out: &mut Out) -> Option<i32> {
    let help = argv.iter().any(|a| a == "--help" || a == "-h") || first_operand(argv).as_deref() == Some("help");
    if !help {
        return None;
    }
    let BaseResolution::Failed { code, message } = crate::bases::run_base(None) else { return None };
    if argv.iter().any(|a| a == "--json") {
        out.json_mode = true;
    }
    Some(match out.cli_error(&message, ErrorOpts::code(code)) {
        Err(e) => e.0,
        Ok(()) => out.exit_code,
    })
}

/// The run as meant when `--base` names no installed package and the command
/// has an option whose value names an item (`baseAsOption`): the same words,
/// with the `--base` value given to that option.
fn base_as_option(cmd: &Node, argv: &[String]) -> Vec<Suggestion> {
    let (Some(value), Some(option)) = (crate::bases::requested_base(), cmd.named_option.as_ref()) else { return Vec::new() };
    let Some(at) = argv.iter().position(|w| w == "--base" || w.starts_with("--base=")) else { return Vec::new() };
    let width = if argv[at] == "--base" { 2 } else { 1 };
    let rest: Vec<String> = argv[..at].iter().chain(argv.iter().skip(at + width)).cloned().collect();
    // The option goes where --base was, unless that is before the command's
    // own words: the command reads its options after them.
    let path: Vec<&str> = cmd.full_name.split(' ').collect();
    let (mut matched, mut command_end) = (0, 0);
    for (i, w) in rest.iter().enumerate() {
        if matched >= path.len() {
            break;
        }
        if w == path[matched] {
            matched += 1;
            command_end = i + 1;
        }
    }
    let after = at.max(command_end).min(rest.len());
    let mut meant: Vec<String> = rest[..after].to_vec();
    meant.push(option.long.clone());
    meant.push(value.clone());
    meant.extend(rest[after..].iter().cloned());
    meant.retain(|w| w != "--json");
    let quoted: Vec<String> = meant.iter().map(|w| crate::discovery::package_manager::quote_command_argument(w)).collect();
    let name = crate::cli::env::format_cli_command(&format!("astryx {}", quoted.join(" ")));
    vec![Suggestion::new(name, format!("if {value} is a {}, {} takes it", option.names, option.long))]
}

/// Every step the commands below a group declare (`stepsBelow`).
fn steps_below(group: &Node) -> Vec<String> {
    group
        .commands
        .iter()
        .filter(|c| c.name != "help")
        .flat_map(|c| c.requires.clone().unwrap_or_default().into_iter().chain(steps_below(c)))
        .collect()
}

/// `refuseRequirement(requirement)`: one line in text, the error envelope
/// with `requirement` in JSON, exit 1, nothing written.
fn refuse_requirement(r: &Requirement, out: &mut Out) -> i32 {
    let line = refusal_line(r);
    if out.json_mode {
        out.json_handled = true;
        let mut env = crate::cli::command::error_envelope(&line, &[], "ERR_BASE_CAPABILITY", None);
        if let crate::json::Value::Object(m) = &mut env {
            m.insert("requirement".into(), r.to_json());
        }
        out.print_json(&env);
        return 1;
    }
    out.eprintln(&format!("Error: {line}"));
    1
}

/// What the check needs from the parsed run.
pub struct Given<'a> {
    /// The long flags the run gave the command on its command line.
    pub options: Vec<String>,
    /// Its positional values, in declared order.
    pub args: Vec<Option<String>>,
    pub argv: &'a [String],
    pub cwd: &'a std::path::Path,
}

/// `checkRun(program, actionCommand)` as a preAction hook: resolve the run's
/// base, then check the command, each given option and each given argument
/// value against it. Returns the exit code when the run is refused.
pub fn check_run(cmd: &Node, given: Given, out: &mut Out) -> Option<i32> {
    let refuse = |out: &mut Out, code: &str, message: &str, suggestions: Vec<Suggestion>| -> i32 {
        match out.cli_error(message, ErrorOpts::code(code).suggestions(suggestions)) {
            Err(e) => e.0,
            Ok(()) => out.exit_code,
        }
    };
    if cmd.full_name.is_empty() {
        // A bare run declares no step, but it answers from the run's base.
        if let BaseResolution::Failed { code, message } = crate::bases::run_base(None) {
            return Some(refuse(out, code, &message, Vec::new()));
        }
        return None;
    }
    let refuses_outside = cmd.outside_project.as_ref().and_then(|v| v.as_str()) == Some("refuse");
    if refuses_outside && crate::discovery::release::is_outside_project(&given.cwd.to_string_lossy()) {
        return None;
    }
    let base = match crate::bases::run_base(None) {
        BaseResolution::Found(b) => b,
        BaseResolution::Failed { code, message } => {
            let suggestions = if code == "ERR_BASE_NOT_FOUND" { base_as_option(cmd, given.argv) } else { Vec::new() };
            return Some(refuse(out, code, &message, suggestions));
        }
    };
    if base.core {
        return None;
    }
    let declared = cmd.requires.clone().unwrap_or_default();
    // A group none of whose commands the base serves is a hidden name too.
    if !command_available(cmd, Some(&base)) && declared.is_empty() {
        let mut steps: Vec<String> = Vec::new();
        for s in steps_below(cmd) {
            if !base.steps.contains(&s) && !steps.contains(&s) {
                steps.push(s);
            }
        }
        let r = Requirement {
            command: cmd.full_name.clone(),
            option: None,
            argument: None,
            requires: steps.clone(),
            missing: steps,
            base_name: base.name.clone(),
            base_version: base.version.clone(),
        };
        return Some(refuse_requirement(&r, out));
    }
    let mut parts: Vec<Part> = Vec::new();
    if !declared.is_empty() {
        parts.push(Part { option: None, argument: None, requires: declared });
    }
    for o in &cmd.options {
        let Some(req) = o.requires.as_ref().filter(|r| !r.is_empty()) else { continue };
        if let Some(long) = o.long.as_ref().filter(|l| given.options.contains(l)) {
            parts.push(Part { option: Some(long.clone()), argument: None, requires: req.clone() });
        }
    }
    for (i, a) in cmd.args.iter().enumerate() {
        let Some(value) = given.args.get(i).cloned().flatten() else { continue };
        let steps: Vec<String> = a
            .requires
            .as_ref()
            .and_then(|r| r.get(value.as_str()))
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect())
            .unwrap_or_default();
        if !steps.is_empty() {
            parts.push(Part { option: None, argument: Some((a.name.clone(), value)), requires: steps });
        }
    }
    match check_requirements(&cmd.full_name, parts, &base) {
        Ok(()) => None,
        Err(r) => Some(refuse_requirement(&r, out)),
    }
}

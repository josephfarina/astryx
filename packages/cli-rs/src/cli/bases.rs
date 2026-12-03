//! The run's base on the shell side (foundation/bases core, steps and
//! requirements; clients/cli/lib/base-gate.mjs): which commands and options
//! the base serves, as help, the manifest and the parse answers read it.
//!
//! The clone runs every command on Core: it reads no `--base` and no base an
//! integration declares. Core serves every step, so every command and option
//! is available.

use crate::cli::program::{Node, OptSpec};

/// Every step, as `<capability>.<step>` (`BASE_STEPS`).
pub const BASE_STEPS: [&str; 12] = [
    "themes.targets",
    "themes.compile",
    "themes.appModule",
    "themes.template",
    "themes.scaffold",
    "themes.checks",
    "templates.skeleton",
    "templates.standalonePage",
    "render.page",
    "render.reverse",
    "icons.appModule",
    "setup.guide",
];

/// The package name of Core, the default base.
pub const CORE_BASE_NAME: &str = "@astryxdesign/core";

/// The one base a run reads.
#[derive(Debug, Clone)]
pub struct ActiveBase {
    pub name: String,
    pub core: bool,
    pub version: Option<String>,
    pub steps: Vec<String>,
}

/// `coreBase()`.
pub fn core_base() -> ActiveBase {
    ActiveBase { name: CORE_BASE_NAME.into(), core: true, version: None, steps: BASE_STEPS.iter().map(|s| s.to_string()).collect() }
}

/// `helpBase()`: the base help and the manifest read.
pub fn help_base() -> Option<ActiveBase> {
    Some(core_base())
}

/// `missingSteps(base, steps)`.
pub fn missing_steps<'a>(base: &ActiveBase, steps: Option<&'a [String]>) -> Vec<&'a String> {
    steps.unwrap_or(&[]).iter().filter(|s| !base.steps.contains(s)).collect()
}

/// `isAvailable(base, requires, subcommands)`.
pub fn is_available(base: &ActiveBase, requires: Option<&[String]>, subcommands: &[bool]) -> bool {
    if !subcommands.is_empty() && requires.map(|r| r.is_empty()).unwrap_or(true) {
        return subcommands.iter().any(|b| *b);
    }
    missing_steps(base, requires).is_empty()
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

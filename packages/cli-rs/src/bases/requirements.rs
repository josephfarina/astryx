//! The one requirement check (foundation/bases/requirements.mjs): does the
//! run's base serve every step the command, and each option or argument
//! value given to it, declares?

use super::ActiveBase;

/// `missingSteps(base, steps)`: the steps a base does not serve.
pub fn missing_steps(base: &ActiveBase, steps: Option<&[String]>) -> Vec<String> {
    steps.unwrap_or(&[]).iter().filter(|s| !base.steps.contains(s)).cloned().collect()
}

/// `isAvailable(base, requires, subcommands)`.
pub fn is_available(base: &ActiveBase, requires: Option<&[String]>, subcommands: &[bool]) -> bool {
    if !subcommands.is_empty() && requires.map_or(true, |r| r.is_empty()) {
        return subcommands.iter().any(|b| *b);
    }
    missing_steps(base, requires).is_empty()
}

/// `longFlag(flag)`: the long form of a Commander flag spec.
pub fn long_flag(flag: &str) -> Option<String> {
    let re = regress::Regex::with_flags(r"--[a-z0-9-]+", "i").ok()?;
    re.find(flag).map(|m| flag[m.range()].to_string())
}

/// What a refused run needs (`Requirement`).
#[derive(Debug, Clone)]
pub struct Requirement {
    /// The command as a user types it after `astryx`.
    pub command: String,
    pub option: Option<String>,
    /// The argument's name and value, when an argument value declares the step.
    pub argument: Option<(String, String)>,
    pub requires: Vec<String>,
    pub missing: Vec<String>,
    pub base_name: String,
    pub base_version: Option<String>,
}

impl Requirement {
    /// The requirement as the error envelope publishes it. A base other than
    /// Core serves no step, so a refusal never loads an adapter and its
    /// reason is always `not-declared`.
    pub fn to_json(&self) -> crate::json::Value {
        serde_json::json!({
            "command": self.command,
            "option": self.option,
            "argument": self.argument.as_ref().map(|(name, value)| serde_json::json!({"name": name, "value": value})),
            "requires": self.requires,
            "missing": self.missing,
            "reason": "not-declared",
            "base": {"name": self.base_name, "version": self.base_version},
        })
    }
}

/// One part of a run that declares steps (`declaredParts` entry).
pub struct Part {
    pub option: Option<String>,
    pub argument: Option<(String, String)>,
    pub requires: Vec<String>,
}

/// `checkRequirements(...)` for a base that serves no step: the first part
/// whose steps the base does not serve. Core passes every step.
pub fn check_requirements(command: &str, parts: Vec<Part>, base: &ActiveBase) -> Result<(), Requirement> {
    if base.core {
        return Ok(());
    }
    for part in parts {
        let missing = missing_steps(base, Some(&part.requires));
        if !missing.is_empty() {
            return Err(Requirement {
                command: command.to_string(),
                option: part.option,
                argument: part.argument,
                requires: part.requires,
                missing,
                base_name: base.name.clone(),
                base_version: base.version.clone(),
            });
        }
    }
    Ok(())
}

/// `refusalLine(requirement)`: the one line a refused run prints.
pub fn refusal_line(r: &Requirement) -> String {
    let part = match (&r.option, &r.argument) {
        (Some(o), _) => format!("astryx {} {o}", r.command),
        (None, Some((_, value))) => format!("astryx {} {value}", r.command),
        _ => format!("astryx {}", r.command),
    };
    let steps = r.missing.join(", ");
    let noun = if r.missing.len() == 1 { "step" } else { "steps" };
    let them = if r.missing.len() == 1 { "it" } else { "them" };
    format!("{part} needs the {steps} {noun}; the active base {} does not provide {them}.", r.base_name)
}

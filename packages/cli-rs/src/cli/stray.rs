//! The answer to an option a command does not take (clients/cli/lib/
//! stray-option.mjs): the options the command takes, and the command as
//! meant when the option points at one of them.

use crate::cli::bases::{help_base, option_available, served_subcommands};
use crate::cli::command::Suggestion;
use crate::cli::program::{self, Node, OptSpec};
use crate::discovery::package_manager::quote_command_argument;
use std::path::Path;
use std::sync::OnceLock;

/// Commander's help option, which it keeps apart from the others.
pub fn help_option() -> &'static OptSpec {
    static HELP: OnceLock<OptSpec> = OnceLock::new();
    HELP.get_or_init(|| OptSpec {
        flags: "-h, --help".into(),
        long: Some("--help".into()),
        short: Some("-h".into()),
        attribute_name: "help".into(),
        description: program::Text::Plain("display help for command".into()),
        required: false,
        optional: false,
        variadic: false,
        negate: false,
        mandatory: false,
        hidden: false,
        default_value: None,
        default_value_description: None,
        choices: None,
        collect: false,
        requires: None,
        off_core_description: None,
    })
}

/// The command above `cmd`, or None for the program.
pub fn parent_of(cmd: &Node) -> Option<&'static Node> {
    if cmd.full_name.is_empty() {
        return None;
    }
    let parent = cmd.full_name.rsplit_once(' ').map(|(p, _)| p).unwrap_or("");
    program::root().at(parent)
}

/// The words that name a command below the program: `["theme", "build"]`.
pub fn path_of(cmd: &Node) -> Vec<String> {
    cmd.full_name.split(' ').filter(|w| !w.is_empty()).map(String::from).collect()
}

/// `optionsInReach(cmd, keep)`: the options a run of the command reads that
/// `keep` accepts: its own and those of the groups above it.
pub fn options_in_reach(cmd: &Node, keep: impl Fn(&OptSpec) -> bool) -> Vec<&'static OptSpec> {
    let base = help_base();
    let mut out = Vec::new();
    let mut node: Option<&'static Node> = program::root().at(&cmd.full_name);
    while let Some(n) = node {
        for o in n.options.iter().chain(std::iter::once(help_option())) {
            if keep(o) && option_available(n, o, base.as_ref()) {
                out.push(o);
            }
        }
        node = parent_of(n);
    }
    out
}

fn any_option(o: &OptSpec) -> bool {
    o.long.is_some() || o.short.is_some()
}

fn takes_value(o: &OptSpec) -> bool {
    o.required || o.optional
}

fn is_flag(o: &OptSpec, flag: &str) -> bool {
    o.long.as_deref() == Some(flag) || o.short.as_deref() == Some(flag)
}

/// The part of a word before its first `=`.
fn flag_part(word: &str) -> &str {
    word.split('=').next().unwrap_or(word)
}

/// A list in prose: `a`, `a and b`, `a, b and c`.
fn prose(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        n => format!("{} and {}", items[..n - 1].join(", "), items[n - 1]),
    }
}

/// What the stray option meant.
enum Meant<'a> {
    Words { words: Vec<String>, uses_value: bool },
    Subcommand(&'a Node),
}

/// `meant(given, options, subcommands, similar)`.
fn meant<'a>(name: &str, value: Option<&str>, attached: bool, options: &[&OptSpec], subcommands: &[&'a Node], similar: Option<&str>) -> Option<Meant<'a>> {
    if let Some(v) = value {
        let want = format!("--{}", v.to_lowercase());
        let named: Vec<&&OptSpec> = options.iter().filter(|o| !takes_value(o) && o.long.as_deref() == Some(want.as_str())).collect();
        if named.len() == 1 {
            return Some(Meant::Words { words: vec![named[0].long.clone().unwrap_or_default()], uses_value: true });
        }
    }
    let choosing: Vec<&&OptSpec> = options.iter().filter(|o| o.choices.as_ref().map(|c| c.iter().any(|x| x == name)).unwrap_or(false)).collect();
    if choosing.len() == 1 && !attached {
        return Some(Meant::Words { words: vec![choosing[0].long.clone().unwrap_or_default(), name.to_string()], uses_value: false });
    }
    let instead = |option: &OptSpec| -> Option<Meant<'a>> {
        let long = option.long.clone().unwrap_or_default();
        if let Some(choices) = option.choices.as_ref().filter(|c| !c.is_empty()) {
            if value.map(|v| !choices.iter().any(|c| c == v)).unwrap_or(true) {
                return None;
            }
        }
        if !attached {
            return if option.required && value.is_none() { None } else { Some(Meant::Words { words: vec![long], uses_value: false }) };
        }
        if takes_value(option) {
            Some(Meant::Words { words: vec![format!("{long}={}", value.unwrap_or(""))], uses_value: true })
        } else {
            None
        }
    };
    if let Some(similar) = similar {
        if let Some(near) = options.iter().find(|o| o.long.as_deref() == Some(similar)) {
            return instead(near);
        }
    }
    let dashed = format!("--{name}");
    let longer: Vec<&&OptSpec> = options.iter().filter(|o| o.long.as_ref().map(|l| dashed.starts_with(&format!("{l}-"))).unwrap_or(false)).collect();
    if longer.len() == 1 {
        return instead(longer[0]);
    }
    let sub = subcommands.iter().find(|c| c.name == name)?;
    if attached {
        None
    } else {
        Some(Meant::Subcommand(sub))
    }
}

/// `firstStray(words, options)`: the first option word no option is.
fn first_stray(words: &[String], options: &[&OptSpec]) -> Option<String> {
    let mut i = 0;
    while i < words.len() {
        let word = &words[i];
        if word == "--" {
            return None;
        }
        if !word.starts_with('-') || word == "-" {
            i += 1;
            continue;
        }
        let flag = flag_part(word);
        let Some(option) = options.iter().find(|o| is_flag(o, flag)) else { return Some(word.clone()) };
        let next = words.get(i + 1);
        if takes_value(option) && !word.contains('=') && (option.required || next.map(|n| !n.starts_with('-')).unwrap_or(false)) {
            i += 1;
        }
        i += 1;
    }
    None
}

/// `startsWithCommand(words, program)`.
fn starts_with_command(words: &[String], program: &Node) -> bool {
    let mut i = 0;
    while i < words.len() {
        let word = &words[i];
        if word == "--" {
            return false;
        }
        if word.starts_with('-') {
            let option = program.options.iter().find(|o| o.long.as_deref() == Some(flag_part(word)) || o.short.as_deref() == Some(word.as_str()));
            if option.map(|o| o.required).unwrap_or(false) && !word.contains('=') {
                i += 1;
            }
            i += 1;
            continue;
        }
        return program.commands.iter().any(|c| &c.name == word);
    }
    true
}

/// `withSubcommand(words, path, subcommand)`.
fn with_subcommand(words: &[String], path: &[String], subcommand: &str) -> Option<Vec<String>> {
    let mut from = 0;
    for part in path {
        let at = words[from..].iter().position(|w| w == part)? + from;
        from = at + 1;
    }
    let mut out = words[..from].to_vec();
    out.push(subcommand.to_string());
    out.extend_from_slice(&words[from..]);
    Some(out)
}

/// `/\(Did you mean (--[\w-]+)\?\)/`: Commander's one near name.
fn did_you_mean(message: &str) -> Option<String> {
    let start = message.find("(Did you mean --")? + "(Did you mean ".len();
    let rest = &message[start..];
    let end = 2 + rest[2..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')).unwrap_or(rest.len() - 2);
    if end > 2 && rest[end..].starts_with("?)") {
        Some(rest[..end].to_string())
    } else {
        // A later match may still fit.
        did_you_mean(&message[start..])
    }
}

/// The stray option's value: the `=value` part, else the next word when it
/// is not an option.
fn stray_value(words: &[String], at: usize, stray: &str) -> (bool, Option<String>) {
    let attached = stray.starts_with("--") && stray.contains('=');
    let value = if attached {
        Some(stray[stray.find('=').unwrap() + 1..].to_string())
    } else {
        words.get(at + 1).filter(|n| !n.starts_with('-')).cloned()
    };
    (attached, value)
}

/// `runAsMeant(cmd, path, stray, message, words, offered)`.
fn run_as_meant(cmd: &Node, path: &[String], stray: &str, message: &str, words: &[String], offered: &[&OptSpec]) -> Option<Vec<String>> {
    let at = words.iter().position(|w| w == stray)?;
    if let Some(end) = words.iter().position(|w| w == "--") {
        if at > end {
            return None;
        }
    }
    let (attached, value) = stray_value(words, at, stray);
    let trimmed = stray.strip_prefix("--").or_else(|| stray.strip_prefix('-')).unwrap_or(stray);
    let name = flag_part(trimmed).to_lowercase();
    let similar = did_you_mean(message);
    let subcommands = served_subcommands(cmd);
    let found = meant(&name, value.as_deref(), attached, offered, &subcommands, similar.as_deref())?;
    match found {
        Meant::Subcommand(sub) => {
            let mut rest = words[..at].to_vec();
            rest.extend_from_slice(&words[at + 1..]);
            let words2 = with_subcommand(&rest, path, &sub.name)?;
            if first_stray(&words2, &options_in_reach(sub, any_option)).is_none() {
                Some(words2)
            } else {
                None
            }
        }
        Meant::Words { words: found, uses_value } => {
            let span = if uses_value && !attached { 2 } else { 1 };
            let tail = &words[(at + span).min(words.len())..];
            let mut rest = words[..at].to_vec();
            rest.extend_from_slice(tail);
            if path.is_empty() && !starts_with_command(&rest, cmd) {
                return None;
            }
            let head = flag_part(&found[0]).to_string();
            let given = rest.iter().any(|w| w == &found[0] || w.starts_with(&format!("{head}=")));
            let mut words2 = words[..at].to_vec();
            if !given {
                words2.extend(found);
            }
            words2.extend_from_slice(tail);
            if first_stray(&words2, &options_in_reach(cmd, any_option)).is_none() {
                Some(words2)
            } else {
                None
            }
        }
    }
}

/// Options a command no longer takes, which older docs and agents still
/// pass: each answers what to do instead.
const REMOVED_OPTIONS: &[(&str, &str, &str)] = &[
    ("experimental export", "--static", "--static is no longer an option: every render carries the page's script now. Drop the flag and run the command again."),
    ("experimental export", "--interactive", "--interactive is no longer an option: every render carries the page's script now. Drop the flag and run the command again."),
];

/// Options that answer a question in other tools. No Astryx command asks
/// one, so the run without the option is the run as meant.
const CONFIRM_OPTIONS: &[&str] = &["--yes", "-y", "--assume-yes", "--non-interactive", "--no-interactive", "--no-input"];

/// The option that lets a command write, on a command that only previews
/// without it.
const APPROVAL_OPTIONS: &[(&str, &str)] = &[("upgrade", "--apply")];

/// A message and the suggestions a parse error prints.
#[derive(Debug, Clone)]
pub struct Answer {
    pub message: String,
    pub suggestions: Vec<Suggestion>,
}

fn line(cwd: &Path, words: &[String]) -> String {
    let joined: Vec<String> = words.iter().map(|w| quote_command_argument(w)).collect();
    crate::cli::env::format_cli_command_at(cwd, &joined.join(" "))
}

/// `strayOptionAnswer(cmd, message, words, {jsonSupported})`.
pub fn stray_option_answer(cmd: &Node, message: &str, words: &[String], cwd: &Path) -> Option<Answer> {
    let stray = unknown_option_word(message)?;
    let path = path_of(cmd);
    let stray_flag = flag_part(&stray).to_string();
    let joined = path.join(" ");
    if let Some((_, _, removed)) = REMOVED_OPTIONS.iter().find(|(p, f, _)| *p == joined && *f == stray_flag) {
        let run: Vec<String> = words.iter().filter(|w| flag_part(w) != stray_flag).cloned().collect();
        return Some(Answer { message: removed.to_string(), suggestions: vec![Suggestion::new(line(cwd, &run), "the same command without the flag")] });
    }
    let root = program::root();
    if CONFIRM_OPTIONS.contains(&stray_flag.as_str()) {
        let flag = stray_flag.clone();
        let run: Vec<String> = words.iter().filter(|w| flag_part(w) != flag).cloned().collect();
        let approval = APPROVAL_OPTIONS.iter().find(|(p, _)| *p == joined).map(|(_, a)| *a);
        let approved = approval.filter(|a| !run.iter().any(|w| w == a) && !run.iter().any(|w| w == "--list")).map(|a| {
            let mut v = run.clone();
            v.push(a.to_string());
            v
        });
        if let (Some(approved), Some(approval)) = (approved.as_ref(), approval) {
            if run_parses(root, approved) && run_parses(root, &run) {
                return Some(Answer {
                    message: format!("{flag} is not needed: Astryx commands never ask questions. {joined} writes only with {approval}."),
                    suggestions: vec![
                        Suggestion::new(line(cwd, approved), "do this instead: write the changes"),
                        Suggestion::new(line(cwd, &run), format!("without {approval}: see what it would change first")),
                    ],
                });
            }
        }
        if run_parses(root, &run) {
            return Some(Answer {
                message: format!("{flag} is not needed: Astryx commands never ask questions. Drop it and run the command again."),
                suggestions: vec![Suggestion::new(line(cwd, &run), "do this instead")],
            });
        }
    }
    let json = path.is_empty() || cmd.json;
    let offered = options_in_reach(cmd, |o| !o.hidden && o.long.is_some() && o.long.as_deref() != Some("--help") && (o.long.as_deref() != Some("--json") || json));
    let base = help_base();
    let mut own: Vec<String> = cmd
        .options
        .iter()
        .filter(|o| !o.hidden && o.long.is_some() && o.long.as_deref() != Some("--help") && option_available(cmd, o, base.as_ref()))
        .map(|o| o.long.clone().unwrap_or_default())
        .collect();
    if json && !own.iter().any(|o| o == "--json") && offered.iter().any(|o| o.long.as_deref() == Some("--json")) {
        own.push("--json".into());
    }
    let subcommands: Vec<String> = if path.is_empty() { Vec::new() } else { served_subcommands(cmd).iter().map(|c| c.name.clone()).collect() };
    let label = if path.is_empty() { "astryx".to_string() } else { joined.clone() };
    let mut takes: Vec<String> = Vec::new();
    if !own.is_empty() {
        takes.push(prose(&own));
    }
    if !subcommands.is_empty() {
        takes.push(format!("a subcommand: {}", subcommands.join(", ")));
    }
    let sentence = if takes.is_empty() { format!("{label} takes no options") } else { format!("{label} takes {}", takes.join(", or ")) };

    let mut suggestions = Vec::new();
    let run = run_as_meant(cmd, &path, &stray, message, words, &offered).filter(|r| run_parses(root, r));
    if let Some(run) = &run {
        suggestions.push(Suggestion::new(line(cwd, run), "do this instead"));
    }
    let mut help = path.clone();
    help.push("--help".into());
    suggestions.push(Suggestion::new(crate::cli::env::format_cli_command_at(cwd, &help.join(" ")), "every option it takes"));
    let near = match (&run, did_you_mean(message)) {
        (None, Some(similar)) => format!(" Did you mean {similar}?"),
        _ => String::new(),
    };
    Some(Answer { message: format!("unknown option '{stray}': {sentence}.{near}"), suggestions })
}

/// The option an `unknown option '<x>'` message names.
pub fn unknown_option_word(message: &str) -> Option<String> {
    let start = message.find("unknown option '")? + "unknown option '".len();
    let rest = &message[start..];
    let end = rest.find('\'')?;
    if end == 0 {
        return None;
    }
    Some(rest[..end].to_string())
}

/// `runParses(program, words)`: whether a run's words parse.
pub fn run_parses(program: &'static Node, words: &[String]) -> bool {
    let mut cmd: &'static Node = program;
    let mut args: Vec<String> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let word = &words[i];
        if word == "--" {
            args.extend_from_slice(&words[i + 1..]);
            break;
        }
        if word.starts_with('-') && word != "-" {
            let flag = flag_part(word);
            let reach = options_in_reach(cmd, any_option);
            let Some(option) = reach.iter().find(|o| is_flag(o, flag)) else { return false };
            let next = words.get(i + 1);
            if option.required && !word.contains('=') && next.map(|n| n.starts_with('-') && n != "-").unwrap_or(true) {
                return false;
            }
            if takes_value(option) && !word.contains('=') && (option.required || next.map(|n| !n.starts_with('-')).unwrap_or(false)) {
                i += 1;
            }
            i += 1;
            continue;
        }
        let sub = if args.is_empty() { cmd.commands.iter().find(|c| !c.hidden && &c.name == word) } else { None };
        match sub {
            Some(s) => cmd = s,
            None => args.push(word.clone()),
        }
        i += 1;
    }
    if std::ptr::eq(cmd, program) {
        return args.is_empty();
    }
    if words.iter().any(|w| w == "--help" || w == "-h") {
        return true;
    }
    let declared = &cmd.args;
    let group_only = cmd.commands.iter().any(|c| !c.hidden) && declared.is_empty();
    if group_only {
        return false;
    }
    let required = declared.iter().filter(|a| a.required).count();
    let given = |o: &OptSpec| {
        words.iter().any(|w| Some(w.as_str()) == o.long.as_deref() || Some(w.as_str()) == o.short.as_deref() || o.long.as_ref().map(|l| w.starts_with(&format!("{l}="))).unwrap_or(false))
    };
    let mandatory_given = cmd.options.iter().filter(|o| o.mandatory && o.default_value.is_none()).all(given);
    if args.len() < required || !mandatory_given {
        return false;
    }
    declared.iter().any(|a| a.variadic) || args.len() <= declared.len()
}

/// `withoutStray(words, stray, options)`: the run's words with a stray
/// option taken out, or replaced by the option its value names.
pub fn without_stray(words: &[String], stray: &str, options: &[OptSpec]) -> Vec<String> {
    let Some(at) = words.iter().position(|w| w == stray) else { return words.to_vec() };
    let (attached, value) = stray_value(words, at, stray);
    let named = value.as_ref().and_then(|v| {
        let want = format!("--{}", v.to_lowercase());
        options.iter().find(|o| !takes_value(o) && o.long.as_deref() == Some(want.as_str()))
    });
    if let Some(named) = named {
        let long = named.long.clone().unwrap_or_default();
        let mut out = words[..at].to_vec();
        if !words.contains(&long) {
            out.push(long);
        }
        out.extend_from_slice(&words[(at + if attached { 1 } else { 2 }).min(words.len())..]);
        return out;
    }
    let mut out = words[..at].to_vec();
    out.extend_from_slice(&words[at + 1..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<String> {
        s.split(' ').filter(|x| !x.is_empty()).map(String::from).collect()
    }

    #[test]
    fn near_name_from_commanders_message() {
        assert_eq!(did_you_mean("error: unknown option '--jso'\n(Did you mean --json?)").as_deref(), Some("--json"));
        assert_eq!(did_you_mean("error: unknown option '--x'"), None);
    }

    #[test]
    fn runs_parse_as_commander_reads_them() {
        let root = program::root();
        assert!(run_parses(root, &w("blog --json")));
        assert!(!run_parses(root, &w("blog --bogus")));
        assert!(run_parses(root, &w("--help")));
        assert!(!run_parses(root, &w("theme")));
    }

    #[test]
    fn prose_lists() {
        assert_eq!(prose(&w("a b c")), "a, b and c");
        assert_eq!(prose(&w("a")), "a");
    }
}

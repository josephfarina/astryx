//! The answer to a word the CLI has no command for (clients/cli/lib/
//! unknown-command.mjs and other-cli-words.mjs): the command the run meant
//! when the words point at one, else the commands a typo of the word could
//! be, else the help. It only suggests: it runs nothing.

use crate::cli::bases::{help_base, option_available, served_subcommands};
use crate::cli::program::{self, Node, OptSpec};
use crate::cli::stray::{help_option, options_in_reach, run_parses};
use crate::discovery::package_manager::{command_in_folder, detect_package_manager, quote_command_argument};
use crate::json::Value;
use std::path::Path;

/// Words other command lines use (other-cli-words.mjs).
const LIST_WORDS: &[&str] = &["list"];
const READ_WORDS: &[&str] = &["info", "view", "show", "describe"];
const ADD_WORDS: &[&str] = &["add"];
const SOURCE_WORDS: &[&str] = &["eject"];
const PROPS_WORDS: &[&str] = &["props"];
const PATH_OPTIONS: &[&str] = &["--path", "--out"];

/// A word other command lines use for a job one command here does.
struct JobWord {
    word: &'static str,
    run: &'static [&'static str],
    not_needed_with: &'static [&'static str],
    reason: &'static str,
}

const JOB_WORDS: &[JobWord] = &[
    JobWord { word: "migrate", run: &["upgrade", "--from", "<old-version>"], not_needed_with: &["--list", "--registry"], reason: "upgrade runs the codemods for a new version" },
    JobWord { word: "update", run: &["upgrade", "--from", "<old-version>"], not_needed_with: &["--list", "--registry"], reason: "upgrade runs the codemods for a new version" },
    JobWord { word: "browse", run: &["discover"], not_needed_with: &[], reason: "discover lists the integrations you can add" },
];

/// Words after an icon word that only ask to look.
fn is_look_word(w: &str) -> bool {
    w == "search" || w == "find" || READ_WORDS.contains(&w)
}

fn is_run_word(w: &str) -> bool {
    READ_WORDS.contains(&w) || ADD_WORDS.contains(&w)
}

/// An experimental command a stable answer may name, with the words that
/// mean it.
struct NamedExperimental {
    words: &'static [&'static str],
    asks: &'static [&'static str],
    reason: &'static str,
}

const NAMED_EXPERIMENTAL: &[NamedExperimental] = &[
    NamedExperimental {
        words: &["experimental", "export"],
        asks: &["export", "render", "share", "bundle", "snapshot", "standalone"],
        reason: "the command is experimental export (experimental): one self-contained HTML file from a page built with Astryx components",
    },
    NamedExperimental {
        words: &["experimental", "import"],
        asks: &["import", "back", "restore", "unrender", "reverse"],
        reason: "the command is experimental import (experimental): a file experimental export wrote, back into its page",
    },
];

/// A name another command reads: the command and the entry's name.
#[derive(Debug, Clone)]
pub struct Entry {
    pub command: String,
    pub name: String,
}

/// What the answer reads from the run's surroundings.
pub struct Context<'a> {
    pub cwd: &'a Path,
    /// Which lookup command reads a name (`findEntry`).
    pub find_entry: &'a dyn Fn(&str) -> Option<Entry>,
    /// Whether icon features are on (`iconFeaturesOn`).
    pub icon_features: &'a dyn Fn() -> bool,
    /// The run of the project's own script a word names (`projectScript`).
    pub project_script: &'a dyn Fn(&str) -> Option<String>,
}

/// One suggested run.
#[derive(Debug, Clone)]
struct Run {
    words: Vec<String>,
    reason: String,
}

/// The first word of a run that is no option or program option value.
#[derive(Debug, Clone)]
pub struct FirstWord {
    pub word: String,
    pub before: Vec<String>,
    pub after: Vec<String>,
    pub operands: bool,
}

/// The answer to the word.
#[derive(Debug, Clone)]
pub struct Answer {
    pub word: String,
    pub message: String,
    pub suggestions: Vec<(String, String)>,
    pub help: (String, String),
    pub near: Option<Vec<String>>,
    pub fallback: bool,
}

fn visible(cmd: &Node) -> Vec<&Node> {
    served_subcommands(cmd)
}

fn served(program: &Node, words: &[&str]) -> bool {
    let mut node = program;
    for w in words {
        match visible(node).into_iter().find(|c| c.name == *w) {
            Some(n) => node = n,
            None => return false,
        }
    }
    true
}

fn offers(cmd: &Node, long: &str) -> bool {
    let base = help_base();
    cmd.options.iter().any(|o| o.long.as_deref() == Some(long) && !o.hidden && option_available(cmd, o, base.as_ref()))
}

fn every_command(program: &Node) -> Vec<(Vec<String>, &Node)> {
    fn walk<'a>(node: &'a Node, words: &[String], all: &mut Vec<(Vec<String>, &'a Node)>) {
        for child in visible(node) {
            if words.is_empty() && child.name == "experimental" {
                continue;
            }
            let mut path = words.to_vec();
            path.push(child.name.clone());
            all.push((path.clone(), child));
            walk(child, &path, all);
        }
    }
    let mut all = Vec::new();
    walk(program, &[], &mut all);
    all
}

/// `firstWord(words, program)`.
pub fn first_word(words: &[String], program: &Node) -> Option<FirstWord> {
    let mut i = 0;
    while i < words.len() {
        let word = &words[i];
        if word == "--" {
            return if i + 1 < words.len() {
                Some(FirstWord { word: words[i + 1].clone(), before: words[..i].to_vec(), after: words[i + 2..].to_vec(), operands: true })
            } else {
                None
            };
        }
        if word.starts_with('-') {
            let flag = word.split('=').next().unwrap_or(word);
            let option = program.options.iter().find(|o| o.long.as_deref() == Some(flag) || o.short.as_deref() == Some(word.as_str()));
            if option.map(|o| o.required).unwrap_or(false) && !word.contains('=') {
                i += 1;
            }
            i += 1;
            continue;
        }
        return Some(FirstWord { word: word.clone(), before: words[..i].to_vec(), after: words[i + 1..].to_vec(), operands: false });
    }
    None
}

fn option_words(first: &FirstWord, words: &[String]) -> Vec<String> {
    if first.operands {
        return Vec::new();
    }
    match words.iter().position(|w| w == "--") {
        Some(end) => words[..end].to_vec(),
        None => words.to_vec(),
    }
}

/// `programOptions(program)`: the options the program's help lists.
fn program_options(program: &Node) -> Vec<&OptSpec> {
    program.options.iter().filter(|o| !o.hidden).chain(std::iter::once(help_option())).collect()
}

/// The word and its singular, lower case.
fn spellings(word: &str) -> Vec<String> {
    let lower = word.to_lowercase();
    if lower.encode_utf16().count() > 3 && lower.ends_with('s') {
        let single = lower[..lower.len() - 1].to_string();
        vec![lower, single]
    } else {
        vec![lower]
    }
}

fn spelled(word: &str, name: &str) -> bool {
    spellings(word).iter().any(|s| s == name)
}

fn takes_words(cmd: &Node, words: &[String]) -> bool {
    let given: Vec<&String> = words.iter().filter(|w| !w.starts_with('-')).collect();
    if cmd.args.iter().any(|a| a.variadic) {
        return true;
    }
    if given.len() <= cmd.args.len() {
        return true;
    }
    visible(cmd).iter().any(|c| &c.name == given[0])
}

/// `nearNames(word, names)`: the names a typo of the word could be.
fn near_names(word: &str, names: &[String]) -> Vec<String> {
    let typed = word.to_lowercase();
    let allowed = if typed.encode_utf16().count() <= 4 { 1 } else { 2 };
    let mut scored: Vec<(String, usize)> =
        names.iter().map(|n| (n.clone(), crate::text::levenshtein::levenshtein_within(&typed, &n.to_lowercase(), allowed, true))).filter(|(_, d)| *d <= allowed).collect();
    scored.sort_by_key(|(_, d)| *d);
    scored.into_iter().take(3).map(|(n, _)| n).collect()
}

fn is_placeholder(word: &str) -> bool {
    word.len() > 2 && word.starts_with('<') && word.ends_with('>') && !word[1..word.len() - 1].chars().any(|c| c == '<' || c == '>' || c.is_whitespace())
}

/// `/=(.*)/s` split: the flag and its inline value.
fn split_inline(word: &str) -> (&str, Option<&str>) {
    match word.find('=') {
        Some(i) => (&word[..i], Some(&word[i + 1..])),
        None => (word, None),
    }
}

/// `fitWords(cmd, words)`: the words a command takes from another run.
fn fit_words(cmd: &Node, words: &[String]) -> Vec<String> {
    let mut options = Vec::new();
    let mut args = Vec::new();
    let mut paths = Vec::new();
    let takes_path = cmd.args.iter().any(|a| a.name == "path");
    let reach = options_in_reach(cmd, |o| !o.hidden);
    let mut i = 0;
    while i < words.len() {
        let word = &words[i];
        if !word.starts_with('-') {
            args.push(word.clone());
            i += 1;
            continue;
        }
        let (flag, inline) = split_inline(word);
        let next = words.get(i + 1);
        let next_is_value = inline.is_none() && next.map(|n| !n.starts_with('-')).unwrap_or(false);
        if let Some(option) = reach.iter().find(|o| o.long.as_deref() == Some(flag) || o.short.as_deref() == Some(flag)) {
            options.push(word.clone());
            if (option.required || option.optional) && next_is_value {
                options.push(next.unwrap().clone());
                i += 1;
            }
            i += 1;
            continue;
        }
        if PATH_OPTIONS.contains(&flag) && takes_path {
            let value = inline.map(String::from).or_else(|| if next_is_value { next.cloned() } else { None });
            if let Some(v) = value {
                paths.push(v);
            }
        }
        if next_is_value {
            i += 1;
        }
        i += 1;
    }
    let mut given = args;
    given.extend(paths);
    let mut kept = if cmd.args.iter().any(|a| a.variadic) { given } else { given.into_iter().take(cmd.args.len()).collect() };
    kept.extend(options);
    kept
}

/// `filled(template, words)`: a job's run with its inputs filled.
fn filled(template: &[&str], words: &[String]) -> Vec<String> {
    let mut left = words.to_vec();
    let mut out = Vec::new();
    let mut i = 0;
    while i < template.len() {
        let part = template[i];
        let value = template.get(i + 1);
        if part.starts_with('-') && value.map(|v| is_placeholder(v)).unwrap_or(false) {
            let at = left.iter().position(|w| w == part || w.starts_with(&format!("{part}=")));
            match at {
                None => {
                    out.push(part.to_string());
                    out.push(value.unwrap().to_string());
                }
                Some(at) if left[at].contains('=') => out.push(left.remove(at)),
                Some(at) => {
                    let end = (at + 2).min(left.len());
                    out.extend(left.drain(at..end));
                }
            }
            i += 2;
            continue;
        }
        if is_placeholder(part) {
            match left.iter().position(|w| !w.starts_with('-')) {
                None => out.push(part.to_string()),
                Some(at) => out.push(left.remove(at)),
            }
            i += 1;
            continue;
        }
        out.push(part.to_string());
        i += 1;
    }
    out.extend(left);
    out
}

fn template_kind(word: &str) -> Option<&'static str> {
    match word {
        "pages" => Some("page"),
        "blocks" => Some("block"),
        _ => None,
    }
}

fn mk(before: &[String], parts: Vec<String>, reason: impl Into<String>) -> Run {
    let mut words = before.to_vec();
    words.extend(parts);
    Run { words, reason: reason.into() }
}

fn strs(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

/// `otherCliWords(run, program, findEntry)`.
fn other_cli_words(word: &str, before: &[String], rest: &[String], program: &Node, ctx: &Context) -> Vec<Run> {
    let top: Vec<&Node> = visible(program).into_iter().filter(|c| c.name != "experimental").collect();
    let command = |name: &str| top.iter().copied().find(|c| c.name == name);
    let verb = word.to_lowercase();
    let object = rest.first();
    let after: &[String] = if rest.is_empty() { &[] } else { &rest[1..] };
    let object_word = object.filter(|o| !o.starts_with('-'));

    if let Some(ow) = object_word {
        let group = top.iter().copied().find(|c| spelled(ow, &c.name));
        let sub = group.and_then(|g| visible(g).into_iter().find(|c| spelled(&verb, &c.name)));
        if let (Some(group), Some(sub)) = (group, sub) {
            let mut parts = vec![group.name.clone(), sub.name.clone()];
            parts.extend(fit_words(sub, after));
            return vec![mk(before, parts, format!("the command is {} {}", group.name, sub.name))];
        }
        let kind = template_kind(&ow.to_lowercase());
        let template = command("template");
        if let (true, Some(kind), Some(template)) = (LIST_WORDS.contains(&verb.as_str()), kind, template) {
            if offers(template, "--list") {
                let mut parts = strs(&["template", "--list", "--type", kind]);
                parts.extend(fit_words(template, after));
                return vec![mk(before, parts, format!("template --list lists the {}", ow.to_lowercase()))];
            }
        }
        let named = top.iter().copied().find(|c| spelled(ow, &c.name) && takes_words(c, &fit_words(c, after)));
        if let (true, Some(named)) = (is_run_word(&verb), named) {
            let mut parts = vec![named.name.clone()];
            parts.extend(fit_words(named, after));
            return vec![mk(before, parts, format!("the command is {}", named.name))];
        }
    }

    let v = verb.as_str();
    if let Some(ow) = object_word {
        if SOURCE_WORDS.contains(&v) || ADD_WORDS.contains(&v) || PROPS_WORDS.contains(&v) {
            let entry = (ctx.find_entry)(ow);
            let swizzle = command("swizzle");
            let component = command("component");
            if let (Some(entry), Some(component)) = (entry.as_ref().filter(|e| e.command == "component"), component) {
                if PROPS_WORDS.contains(&v) {
                    let mut parts = vec!["component".to_string(), entry.name.clone(), "--props".into()];
                    parts.extend(fit_words(component, after));
                    return vec![mk(before, parts, format!("the props of {}", entry.name))];
                }
                let mut runs = Vec::new();
                if let Some(swizzle) = swizzle {
                    let mut parts = vec!["swizzle".to_string(), entry.name.clone()];
                    parts.extend(fit_words(swizzle, after));
                    runs.push(mk(before, parts, "swizzle copies a component's source into the project"));
                }
                if ADD_WORDS.contains(&v) {
                    let mut parts = vec!["component".to_string(), entry.name.clone()];
                    parts.extend(fit_words(component, after));
                    runs.push(mk(before, parts, format!("{} ships in the package: import it", entry.name)));
                }
                if !runs.is_empty() {
                    return runs;
                }
            }
            if let Some(entry) = entry.as_ref() {
                if let (true, Some(reader)) = (ADD_WORDS.contains(&v), command(&entry.command)) {
                    let mut parts = vec![entry.command.clone(), entry.name.clone()];
                    parts.extend(fit_words(reader, after));
                    return vec![mk(before, parts, format!("{} is read by {}", entry.name, entry.command))];
                }
            }
        }
    }

    let Some(job) = JOB_WORDS.iter().find(|j| j.word == verb) else { return Vec::new() };
    let Some(target) = command(job.run[0]) else { return Vec::new() };
    let inputs: Vec<String> = rest.iter().filter(|w| !LIST_WORDS.contains(&w.to_lowercase().as_str()) && !top.iter().any(|c| spelled(w, &c.name))).cloned().collect();
    let fitted = fit_words(target, &inputs);
    let unneeded = fitted.iter().any(|w| job.not_needed_with.contains(&w.split('=').next().unwrap_or(w)));
    let template: Vec<&str> = if unneeded {
        job.run.iter().enumerate().filter(|(i, part)| !is_placeholder(part) && !is_placeholder(job.run.get(i + 1).copied().unwrap_or(""))).map(|(_, p)| *p).collect()
    } else {
        job.run.to_vec()
    };
    vec![mk(before, filled(&template, &fitted), job.reason)]
}

/// Where the words that are neither options of `cmd` nor their values stand.
fn plain_at(cmd: &Node, words: &[String]) -> Vec<usize> {
    let options = options_in_reach(cmd, |o| !o.hidden);
    let mut plain = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let word = &words[i];
        if !word.starts_with('-') {
            plain.push(i);
            i += 1;
            continue;
        }
        let (flag, inline) = split_inline(word);
        let option = options.iter().find(|o| o.long.as_deref() == Some(flag) || o.short.as_deref() == Some(flag));
        let next = words.get(i + 1);
        if option.map(|o| o.required || o.optional).unwrap_or(false) && inline.is_none() && next.map(|n| !n.starts_with('-')).unwrap_or(false) {
            i += 1;
        }
        i += 1;
    }
    plain
}

fn plain_words(cmd: &Node, words: &[String]) -> Vec<String> {
    plain_at(cmd, words).into_iter().map(|i| words[i].clone()).collect()
}

/// `iconRuns(first, program, iconFeatures)`.
fn icon_runs(first: &FirstWord, program: &Node, ctx: &Context) -> Vec<Run> {
    let before = &first.before;
    let rest = &first.after;
    let mut guide_parts = strs(&["docs", "icons"]);
    guide_parts.extend(fit_words(program, rest));
    let guide = mk(before, guide_parts, "the guide to icons in Astryx");
    let finder = ["experimental", "icon"];
    if !served(program, &finder) || !(ctx.icon_features)() {
        return vec![guide];
    }
    let experimental = visible(program).into_iter().find(|c| c.name == finder[0]).expect("served");
    let finder_cmd = visible(experimental).into_iter().find(|c| c.name == finder[1]).expect("served");
    let at = plain_at(finder_cmd, rest).first().copied();
    let lower = at.map(|a| rest[a].to_lowercase()).unwrap_or_default();
    let list_word = LIST_WORDS.contains(&lower.as_str());
    let words: Vec<String> = match at {
        Some(a) if list_word || is_look_word(&lower) => rest[..a].iter().chain(rest[a + 1..].iter()).cloned().collect(),
        _ => rest.clone(),
    };
    let look_for = plain_words(finder_cmd, &words).first().map(|w| w.to_lowercase());
    if let Some(sub) = look_for.as_ref().and_then(|l| visible(finder_cmd).into_iter().find(|c| &c.name == l)) {
        let mut parts = strs(&finder);
        parts.push(sub.name.clone());
        parts.push("--help".into());
        parts.extend(fit_words(program, &option_words(first, rest)));
        return vec![mk(before, parts, format!("the command is experimental icon {} (experimental); its help says what it takes", sub.name)), guide];
    }
    let reason = "the command is experimental icon (experimental): it finds the icon for what you mean in your icon sets";
    if !plain_words(finder_cmd, &words).is_empty() {
        let mut parts = strs(&finder);
        parts.extend(words.iter().filter(|w| *w != "--list").cloned());
        return vec![mk(before, parts, reason), guide];
    }
    if list_word || words.iter().any(|w| w == "--list") {
        let mut parts = strs(&finder);
        parts.push("--list".into());
        parts.extend(fit_words(program, &words));
        return vec![mk(before, parts, reason), guide];
    }
    let mut parts = strs(&finder);
    parts.push("--help".into());
    parts.extend(fit_words(program, &option_words(first, rest)));
    vec![guide, mk(before, parts, reason)]
}

/// `pointed(first, program, findEntry, iconFeatures)`: the runs the words
/// point at, best first.
fn pointed(first: &FirstWord, program: &'static Node, ctx: &Context) -> Vec<Run> {
    let word = first.word.as_str();
    let before = &first.before;
    let rest = &first.after;
    let top = visible(program);
    let top_names: Vec<String> = top.iter().map(|c| c.name.clone()).collect();
    let help = |command: &[String], given: &[String]| -> Vec<String> {
        let mut v = command.to_vec();
        v.push("--help".into());
        v.extend(fit_words(program, &option_words(first, given)));
        v
    };
    if word.starts_with('-') && program_options(program).iter().any(|o| o.long.as_deref() == Some(word) || o.short.as_deref() == Some(word)) {
        let mut parts = vec![word.to_string()];
        parts.extend(rest.iter().cloned());
        return vec![mk(before, parts, format!("{word} is an option of the program"))];
    }
    let parts: Vec<String> = word.split(crate::cli::format::js_ws).filter(|p| !p.is_empty()).map(String::from).collect();
    if parts.len() > 1 && top_names.contains(&parts[0]) {
        let mut p = parts.clone();
        p.extend(rest.iter().cloned());
        return vec![mk(before, p, "the words of one command, passed as one word")];
    }
    if spelled(word, "icon") {
        return icon_runs(first, program, ctx);
    }
    let borrowed: Vec<Run> = other_cli_words(word, before, rest, program, ctx).into_iter().filter(|r| run_parses(program, &r.words)).collect();
    if !borrowed.is_empty() {
        return borrowed;
    }
    let named = top.iter().copied().find(|c| spelled(word, &c.name));
    let next = rest.first();
    let more: &[String] = if rest.is_empty() { &[] } else { &rest[1..] };
    let next_is_sub = match (named, next) {
        (Some(n), Some(next)) => visible(n).iter().any(|c| &c.name == next),
        _ => false,
    };
    if let (Some(named), Some(next)) = (named, next) {
        if !next_is_sub && LIST_WORDS.contains(&next.to_lowercase().as_str()) {
            if offers(named, "--list") {
                let mut p = vec![named.name.clone(), "--list".into()];
                p.extend(more.iter().cloned());
                return vec![mk(before, p, format!("{} --list lists them", named.name))];
            }
            if !visible(named).is_empty() {
                return vec![mk(before, help(&[named.name.clone()], rest), format!("the commands of {}", named.name))];
            }
        }
    }
    if let Some(named) = named.filter(|n| takes_words(n, rest)) {
        if let Some(next) = next {
            if !next_is_sub && READ_WORDS.contains(&next.to_lowercase().as_str()) && more.iter().any(|w| !w.starts_with('-')) {
                let mut p = vec![named.name.clone()];
                p.extend(more.iter().cloned());
                return vec![mk(before, p, format!("the command is {}", named.name))];
            }
        }
        let listing = visible(named).into_iter().find(|c| c.name == "list");
        if !visible(named).is_empty() && rest.is_empty() {
            return vec![if listing.is_some() {
                mk(before, vec![named.name.clone(), "list".into()], format!("the command is {} list", named.name))
            } else {
                mk(before, vec![named.name.clone(), "--help".into()], format!("the commands of {}", named.name))
            }];
        }
        let mut p = vec![named.name.clone()];
        p.extend(rest.iter().cloned());
        return vec![mk(before, p, format!("the command is {}", named.name))];
    }

    let option = format!("--{}", word.to_lowercase());
    let taking: Vec<&Node> = top.iter().copied().filter(|c| offers(c, &option)).collect();
    if !taking.is_empty() {
        let object = rest.first();
        let after: &[String] = if rest.is_empty() { &[] } else { &rest[1..] };
        let meant = object.filter(|o| !o.starts_with('-')).and_then(|o| taking.iter().copied().find(|c| spelled(o, &c.name)));
        if let Some(meant) = meant {
            let mut p = vec![meant.name.clone(), option.clone()];
            p.extend(after.iter().cloned());
            return vec![mk(before, p, format!("{option} is an option of {}", meant.name))];
        }
        if rest.is_empty() {
            return taking.iter().take(3).map(|c| mk(before, vec![c.name.clone(), option.clone()], format!("{option} is an option of {}", c.name))).collect();
        }
    }

    let all: Vec<(Vec<String>, &Node)> = every_command(program).into_iter().filter(|(_, c)| takes_words(c, rest)).collect();
    let lower = word.to_lowercase();
    let pieces: Vec<&str> = lower.split(|c| c == '-' || c == '_').filter(|p| !p.is_empty()).collect();
    let mut nested: Vec<&(Vec<String>, &Node)> = all.iter().filter(|(w, c)| w.len() > 1 && spelled(word, &c.name)).collect();
    if pieces.len() > 1 {
        nested.extend(all.iter().filter(|(w, _)| pieces.iter().all(|p| w.iter().any(|x| x == p))));
        nested.extend(all.iter().filter(|(_, c)| pieces.iter().any(|p| spelled(p, &c.name))));
    }
    let mut unique: Vec<&(Vec<String>, &Node)> = Vec::new();
    for c in nested {
        if !unique.iter().any(|o| std::ptr::eq(o.1, c.1)) {
            unique.push(c);
        }
    }
    let plural = rest.is_empty() && spellings(word).len() > 1;
    if !unique.is_empty() {
        return unique
            .iter()
            .take(3)
            .map(|(cwords, c)| {
                let mut words = cwords.clone();
                if plural && offers(c, "--list") {
                    words.push("--list".into());
                }
                words.extend(rest.iter().cloned());
                let mut full = before.clone();
                full.extend(words.iter().cloned());
                let parts = if run_parses(program, &full) { words } else { help(cwords, rest) };
                mk(before, parts, format!("the command is {}", cwords.join(" ")))
            })
            .collect();
    }

    let asked = NAMED_EXPERIMENTAL.iter().find(|e| spellings(word).iter().any(|w| e.asks.contains(&w.as_str())));
    if let Some(asked) = asked {
        let read_name = rest.first().filter(|r| !r.starts_with('-')).and_then(|r| (ctx.find_entry)(r));
        let asked_words = strs(asked.words);
        let mut with_before = before.clone();
        with_before.extend(asked_words.iter().cloned());
        if !read_name.map(|e| top_names.contains(&e.command)).unwrap_or(false) && served(program, asked.words) && run_parses(program, &with_before) {
            let carried: Vec<String> = if rest.first().map(|r| r == asked.words[0]).unwrap_or(false) { rest[1..].to_vec() } else { rest.clone() };
            let mut full = with_before.clone();
            full.extend(carried.iter().cloned());
            let parts = if run_parses(program, &full) {
                let mut p = asked_words.clone();
                p.extend(carried.iter().cloned());
                p
            } else {
                help(&asked_words, &carried)
            };
            return vec![mk(before, parts, asked.reason)];
        }
    }

    match rest.first() {
        Some(object) if !object.starts_with('-') => {
            if let Some(entry) = (ctx.find_entry)(object).filter(|e| top_names.contains(&e.command)) {
                let mut p = vec![entry.command.clone(), entry.name.clone()];
                p.extend(rest[1..].iter().cloned());
                return vec![mk(before, p, format!("{} is read by {}", entry.name, entry.command))];
            }
        }
        _ => {
            if let Some(entry) = (ctx.find_entry)(word).filter(|e| top_names.contains(&e.command)) {
                let mut p = vec![entry.command.clone(), entry.name.clone()];
                p.extend(rest.iter().cloned());
                return vec![mk(before, p, format!("{} is read by {}", entry.name, entry.command))];
            }
        }
    }
    Vec::new()
}

/// `unknownCommandAnswer(program, words, context)`.
pub fn unknown_command_answer(program: &'static Node, words: &[String], ctx: &Context) -> Option<Answer> {
    let first = first_word(words, program)?;
    let word = first.word.clone();
    let message = format!("unknown command '{word}'");
    let runs: Vec<(String, String)> = pointed(&first, program, ctx)
        .into_iter()
        .filter(|r| run_parses(program, &r.words))
        .map(|r| {
            let mut name = vec!["astryx".to_string()];
            name.extend(r.words.iter().map(|w| if is_placeholder(w) { w.clone() } else { quote_command_argument(w) }));
            (name.join(" "), r.reason)
        })
        .collect();
    let mut help_words = fit_words(program, &first.before);
    help_words.push("help".into());
    help_words.extend(fit_words(program, &option_words(&first, &first.after)));
    let mut help_name = vec!["astryx".to_string()];
    help_name.extend(help_words.iter().map(|w| quote_command_argument(w)));
    let help = (help_name.join(" "), "every command, with what it does".to_string());
    let mut answer = without_script(&word, &message, runs, program, &help);
    let Some(script) = (ctx.project_script)(&word) else { return Some(answer) };
    answer.fallback = false;
    answer.suggestions.insert(0, (script, format!("the project's own {word} script")));
    Some(answer)
}

fn without_script(word: &str, message: &str, runs: Vec<(String, String)>, program: &Node, help: &(String, String)) -> Answer {
    let base = Answer { word: word.into(), message: message.into(), suggestions: Vec::new(), help: help.clone(), near: None, fallback: false };
    if !runs.is_empty() {
        return Answer { suggestions: runs, ..base };
    }
    let names: Vec<String> = visible(program).iter().map(|c| c.name.clone()).collect();
    let near = near_names(word, &names);
    if !near.is_empty() {
        return Answer { suggestions: near.iter().map(|n| (n.clone(), "did you mean this?".to_string())).collect(), near: Some(near), ..base };
    }
    Answer { suggestions: vec![help.clone()], fallback: true, ..base }
}

/// `projectScript(word)`: the run of the project's own package.json script.
pub fn project_script(cwd: &Path, word: &str) -> Option<String> {
    let project = crate::discovery::release::find_declaring_package(&cwd.to_string_lossy())?;
    let text = std::fs::read_to_string(Path::new(&project.dir).join("package.json")).ok()?;
    let pkg: Value = serde_json::from_str(&text).ok()?;
    let scripts = pkg.get("scripts")?.as_object()?;
    scripts.get(word)?.as_str()?;
    let pm = detect_package_manager(Some(&project.dir));
    let pm = if pm == "npx" { "npm".to_string() } else { pm };
    let run = format!("{pm} run {}", quote_command_argument(word));
    let resolve = |p: &str| crate::discovery::nodepath::resolve1(p);
    if resolve(&project.dir) == resolve(&cwd.to_string_lossy()) {
        Some(run)
    } else {
        Some(command_in_folder(&project.dir, &run))
    }
}

/// `iconFeaturesOn()`: whether icon features are on where the run is.
// TEMP: replace with the discovery lane's iconFeatureGate when it lands.
pub fn icon_features_on(cwd: &Path) -> bool {
    let Ok(project) = crate::discovery::project::Project::load(&cwd.to_string_lossy()) else { return false };
    let truthy = |v: Option<&Value>| match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Object(m)) => m.get("__js").and_then(|k| k.as_str()) != Some("undefined"),
        Some(_) => true,
    };
    if truthy(project.config.get("experimental").and_then(|e| e.get("iconSet"))) {
        return true;
    }
    project.loaded_integrations.iter().any(|r| truthy(r.get("iconSets")) && !truthy(r.get("__local")) && !truthy(r.get("__loadError")) && !truthy(r.get("__providerConflict")))
}

/// `findEntry(name)`: which lookup command reads `name` in the project the
/// run is in, from the lookups' shared other-command hint. The hint's own
/// options (`--json`) are left out: the run keeps the options the reader
/// gave.
pub fn find_entry(cwd: &Path, name: &str) -> Option<Entry> {
    let ctx = crate::suggest::HintContext { from: None, cwd, core_dir: None, integrations: None, docs_routes: None, tail: Vec::new() };
    let found = crate::suggest::find_other_command(name, &ctx)?;
    let words: Vec<&str> = found.hint.name.split(' ').filter(|w| !w.starts_with('-')).collect();
    if words.len() >= 3 {
        Some(Entry { command: words[1].to_string(), name: words[2..].join(" ") })
    } else {
        None
    }
}

/// The answer with the run's real surroundings.
pub fn answer_here(words: &[String], cwd: &Path) -> Option<Answer> {
    let find = |name: &str| find_entry(cwd, name);
    let icons = || icon_features_on(cwd);
    let script = |word: &str| project_script(cwd, word);
    let ctx = Context { cwd, find_entry: &find, icon_features: &icons, project_script: &script };
    unknown_command_answer(program::root(), words, &ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<String> {
        s.split(' ').filter(|x| !x.is_empty()).map(String::from).collect()
    }

    fn answer(words: &str) -> Answer {
        let no_entry = |_: &str| None;
        let no_script = |_: &str| None;
        let off = || false;
        let ctx = Context { cwd: Path::new("/"), find_entry: &no_entry, icon_features: &off, project_script: &no_script };
        unknown_command_answer(program::root(), &w(words), &ctx).expect("a word")
    }

    #[test]
    fn a_verb_before_its_group() {
        let a = answer("add theme matcha");
        assert_eq!(a.suggestions[0].0, "astryx theme add matcha");
    }

    #[test]
    fn nothing_fits_names_the_help() {
        let a = answer("nosuchcommand --json");
        assert!(a.fallback);
        assert_eq!(a.suggestions[0].0, "astryx help --json");
    }

    #[test]
    fn a_typo_names_the_command() {
        let a = answer("serch");
        assert_eq!(a.near, Some(vec!["search".to_string()]));
    }
}

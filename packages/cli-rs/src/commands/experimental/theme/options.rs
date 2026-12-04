//! How the experimental theme commands read the options they are given:
//! the one option reader every editor and preview command uses
//! (`optionsAsWritten`), the one stray reader (`strayAnswer`), and the
//! answer the parse-error shim asks for (`unknownThemeOption`). Port of the
//! option readers in clients/cli/commands/experimental/theme.mjs.

use super::normal::{boolean_word, typo_near};
use super::{cmd, PREFIX};
use crate::cli::command::Suggestion;
use crate::cli::program::Node;
use crate::discovery::package_manager::quote_command_argument;
use std::path::Path;

/// Options whose absence widens what a command acts on, or changes it.
const NARROWING_OPTIONS: [&str; 7] = ["on", "when", "state", "mode", "path", "like", "theme"];

/// `argv.indexOf(word, from)`, as JS reads `process.argv` (the program's
/// own two words come first there, so a search from 0 never finds them).
pub fn index_of(argv: &[String], word: &str, from: usize) -> Option<usize> {
    argv.iter().skip(from).position(|w| w == word).map(|i| i + from)
}

/// `argv.indexOf(word, argv.indexOf(group) + 1)`.
pub fn index_after(argv: &[String], word: &str, group: &str) -> Option<usize> {
    let from = index_of(argv, group, 0).map_or(0, |g| g + 1);
    index_of(argv, word, from)
}

/// `flagValues(name)`: every value one flag was given, in order.
pub fn flag_values(argv: &[String], name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let long = format!("--{name}");
    let eq = format!("--{name}=");
    let mut i = 0;
    while i < argv.len() {
        if argv[i] == "--" {
            break;
        }
        if argv[i] == long && i + 1 < argv.len() {
            i += 1;
            out.push(argv[i].clone());
        } else if let Some(v) = argv[i].strip_prefix(&eq) {
            out.push(v.to_string());
        }
        i += 1;
    }
    out
}

/// `String(o.flag).split(/[\s,]+/)` words that start with `--`.
fn long_words(flags: &str) -> Vec<String> {
    flags.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| w.starts_with("--")).map(String::from).collect()
}

/// The long option names a command takes, those with a value (`<` or `[`
/// in the flags) or not.
fn names(node: &Node, keep: impl Fn(&str) -> bool) -> Vec<String> {
    node.options.iter().filter(|o| keep(&o.flags)).flat_map(|o| long_words(&o.flags)).collect()
}

/// What the one option reader found: the reason, and the command as meant.
pub struct Read {
    pub why: String,
    pub line: Option<String>,
}

/// A dash-like character as `optionShape` reads one.
fn dash_like(c: char) -> bool {
    matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{fe58}' | '\u{fe63}' | '\u{ff0d}')
}

/// `/^([-‐-―−﹘﹣－]{1,3})([A-Za-z][A-Za-z-]*)(?:=(.*))?$/`: the dashes, the
/// name, and the value after `=`.
fn option_shape(word: &str) -> Option<(String, String, Option<String>)> {
    let dashes: String = word.chars().take_while(|c| dash_like(*c)).collect();
    let n = dashes.chars().count();
    if n == 0 || n > 3 {
        return None;
    }
    let rest = &word[dashes.len()..];
    let mut chars = rest.chars();
    if !chars.next().map_or(false, |c| c.is_ascii_alphabetic()) {
        return None;
    }
    let name_len = rest.find(|c: char| !(c.is_ascii_alphabetic() || c == '-')).unwrap_or(rest.len());
    let name = &rest[..name_len];
    let tail = &rest[name_len..];
    if tail.is_empty() {
        return Some((dashes, name.to_string(), None));
    }
    // `(.*)` stops at a line break.
    let value = tail.strip_prefix('=')?;
    if value.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    Some((dashes, name.to_string(), Some(value.to_string())))
}

/// `/^--[a-z]/`.
fn long_lower(w: &str) -> bool {
    w.strip_prefix("--").and_then(|r| r.chars().next()).map_or(false, |c| c.is_ascii_lowercase())
}

/// `optionsAsWritten(command, doc, where)`: none when every option is
/// written as the command takes it; else the reason, and the command as
/// meant (no command when a yes/no option's value reads as neither).
pub fn options_as_written(argv: &[String], command: &str, node: &Node, group: &str, head: &str) -> Option<Read> {
    let mut booleans = vec!["--json".to_string()];
    booleans.extend(names(node, |f| !f.contains(['<', '['])));
    let mut all = booleans.clone();
    all.extend(names(node, |f| f.contains(['<', '['])));
    let valued = names(node, |f| f.contains('<'));
    let meant = |word: &str| -> Option<String> {
        let w = word.to_lowercase();
        let exact = format!("--{w}");
        if all.contains(&exact) {
            return Some(exact);
        }
        let near: Vec<&String> = all.iter().filter(|o| typo_near(&w, &o[2..])).collect();
        if near.len() == 1 {
            Some(near[0].clone())
        } else {
            None
        }
    };
    let at = index_after(argv, command, group)?;
    let mut words: Vec<String> = Vec::new();
    let mut why: Option<String> = None;
    let mut unread = false;
    let mut i = at + 1;
    while i < argv.len() {
        let a = &argv[i];
        if a == "--" {
            words.extend(argv[i..].iter().cloned());
            break;
        }
        let m = option_shape(a);
        let flag = m.as_ref().and_then(|(_, name, _)| meant(name));
        let (Some((dashes, name, value)), Some(flag)) = (m, flag) else {
            if a != "--json" {
                words.push(a.clone());
            }
            i += 1;
            continue;
        };
        let written = if value.is_none() { format!("{dashes}{name}") } else { a.split('=').next().unwrap_or("").to_string() };
        if written != flag && why.is_none() {
            why = Some(format!("unknown option '{written}' (did you mean {flag}?)"));
        }
        let next = argv.get(i + 1);
        if booleans.contains(&flag) {
            let value_word = value.clone().or_else(|| next.filter(|n| boolean_word(Some(n)).is_some()).cloned());
            if let Some(v) = value_word {
                if value.is_none() {
                    i += 1;
                }
                let read = boolean_word(Some(&v));
                let shown = if value.is_none() { format!("{a} {v}") } else { a.clone() };
                if read.is_none() {
                    unread = true;
                }
                if why.is_none() {
                    why = Some(match read {
                        None => format!("{flag} takes no value (\"{shown}\"), and \"{v}\" reads as neither yes nor no: give {flag} alone for yes, or leave it out"),
                        Some(_) => format!("{flag} takes no value (\"{shown}\"): give it alone for yes, or leave it out"),
                    });
                }
                if read == Some(true) && flag != "--json" && !words.contains(&flag) {
                    words.push(flag.clone());
                }
                i += 1;
                continue;
            }
            if flag != "--json" && !words.contains(&flag) {
                words.push(flag.clone());
            }
            if written != flag {
                if let Some(n) = next.filter(|n| !n.starts_with('-')) {
                    i += 1;
                    why = Some(format!("{}; \"{n}\" after it is no value of {flag}, so the line leaves it out", why.clone().unwrap_or_default()));
                }
            }
            i += 1;
            continue;
        }
        let next_is_option = match next {
            None => false,
            Some(n) => n == "--" || n.strip_prefix("--").and_then(|r| r.chars().next()).map_or(false, |c| c.is_ascii_alphabetic()) || option_shape(n).map_or(false, |(_, nm, _)| meant(&nm).is_some()),
        };
        if value.is_none() && (next.is_none() || next_is_option) {
            if valued.contains(&flag) {
                if why.is_none() {
                    why = Some(format!("{flag} was given no value"));
                }
                if NARROWING_OPTIONS.contains(&&flag[2..]) {
                    unread = true;
                }
            }
            i += 1;
            continue;
        }
        words.push(flag.clone());
        if let Some(v) = value {
            words.push(v);
        } else if let Some(n) = next.filter(|n| n.starts_with('-')) {
            words.push(n.clone());
            i += 1;
        }
        i += 1;
    }
    let why = why?;
    let line = if unread {
        None
    } else {
        let shown: Vec<String> = words.iter().map(|w| if long_lower(w) && all.contains(w) { w.clone() } else { quote_command_argument(w) }).collect();
        Some(format!("{head} {}", shown.join(" ")).trim_matches(crate::cli::format::js_ws).to_string())
    };
    Some(Read { why, line })
}

/// A stray option, or words past what a command takes.
pub enum Stray<'a> {
    Option(&'a str, Option<&'a str>),
    Extra(&'a [String], Option<&'a str>),
}

/// The answer the one stray reader gives: message, suggestions, code.
pub struct Answer {
    pub message: String,
    pub suggestions: Vec<Suggestion>,
    pub code: &'static str,
}

/// `strayAnswer(command, doc, head, stray, safeLine)`.
pub fn stray_answer(cwd: &Path, command: &str, node: &Node, head: &str, stray: Stray, safe_line: Option<&str>) -> Answer {
    let mut takes: Vec<String> = Vec::new();
    for w in node.options.iter().flat_map(|o| long_words(&o.flags)).chain(std::iter::once("--json".to_string())) {
        if !takes.contains(&w) {
            takes.push(w);
        }
    }
    let list = if takes.len() > 1 { format!("{} and {}", takes[..takes.len() - 1].join(", "), takes[takes.len() - 1]) } else { takes.join("") };
    let is_option = matches!(stray, Stray::Option(..));
    let message = match stray {
        Stray::Option(option, note) => format!("unknown option '{option}': {command} takes {list}{}.", note.map(|n| format!("; {n}")).unwrap_or_default()),
        Stray::Extra(extra, note) => format!("{command} does not take \"{}\"{}.", extra.join(" "), note.map(|n| format!("; {n}")).unwrap_or_default()),
    };
    let mut suggestions = Vec::new();
    if let Some(safe) = safe_line {
        suggestions.push(Suggestion::new(cmd(cwd, safe), "do this instead"));
    }
    suggestions.push(Suggestion::new(cmd(cwd, &format!("{head} --help")), if is_option { "every option it takes" } else { "what it takes" }));
    Answer { message, suggestions, code: if is_option { "ERR_INVALID_OPTION" } else { "ERR_INVALID_ARGUMENT" } }
}

/// `previewExtraWords(sub, doc, head)`: words past what a preview command
/// takes, with the same command without them when that is safe to run.
fn preview_extra_words(argv: &[String], cwd: &Path, sub: &str, node: &Node, head: &str) -> Answer {
    let valued: Vec<String> = node
        .options
        .iter()
        .filter(|o| o.flags.contains('<'))
        .flat_map(|o| o.flags.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| w.starts_with('-')).map(String::from).collect::<Vec<_>>())
        .collect();
    let from = index_after(argv, sub, "preview");
    let mut words: Vec<String> = Vec::new();
    let mut options: Vec<String> = Vec::new();
    if let Some(from) = from {
        let mut i = from + 1;
        while i < argv.len() {
            let w = &argv[i];
            if w == "--" {
                words.extend(argv[i + 1..].iter().cloned());
                break;
            }
            if w.starts_with('-') {
                if w != "--json" {
                    options.push(w.clone());
                    let flag = w.split('=').next().unwrap_or("");
                    if valued.iter().any(|v| v == flag) && !w.contains('=') && i + 1 < argv.len() {
                        i += 1;
                        options.push(quote_command_argument(&argv[i]));
                    }
                }
                i += 1;
                continue;
            }
            words.push(w.clone());
            i += 1;
        }
    }
    let takes = if sub == "list" { 0 } else { 1 };
    let extra: Vec<String> = words.iter().skip(takes).cloned().collect();
    let flags = if options.is_empty() { String::new() } else { format!(" {}", options.join(" ")) };
    let safe = if sub == "list" {
        Some(format!("{head}{flags}"))
    } else if sub == "app" && !words.is_empty() {
        Some(format!("{head} {}{flags}", quote_command_argument(&words.join(" "))))
    } else {
        None
    };
    let note = match sub {
        "list" => "it takes no words",
        "app" => "it takes one folder: a folder name with a space goes in quotes",
        _ => "it takes one page; remove pages one at a time",
    };
    stray_answer(cwd, &format!("preview {sub}"), node, head, Stray::Extra(&extra, Some(note)), safe.as_deref())
}

/// `unknownThemeOption(c, code)` for a preview command: the option meant,
/// or the command without the empty option, else what the command takes
/// and its help. None for any other command.
pub fn preview_option_answer(node: &Node, code: &str, argv: &[String], cwd: &Path) -> Option<(String, Vec<Suggestion>)> {
    let sub = node.name.as_str();
    let head = format!("{PREFIX} preview {sub}");
    let help = Suggestion::new(cmd(cwd, &format!("{head} --help")), "every option it takes");
    let read = options_as_written(argv, sub, node, "preview", &head);
    let valued: Vec<String> = names(node, |f| f.contains('<')).into_iter().map(|w| w[2..].to_string()).collect();
    let at = index_after(argv, sub, "preview").map_or(0, |a| a + 1);
    let rest = &argv[at.min(argv.len())..];
    let emptied: Vec<&str> = rest
        .iter()
        .enumerate()
        .filter(|(i, w)| {
            let bare = w.strip_prefix("--").filter(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_lowercase() || c == '-'));
            bare.map_or(false, |b| valued.iter().any(|v| v == b)) && rest.get(i + 1).map_or(true, |n| n.starts_with('-'))
        })
        .map(|(_, w)| &w[2..])
        .collect();
    let widens = code == "commander.optionMissingArgument" && (emptied.iter().any(|o| NARROWING_OPTIONS.contains(o)) || sub == "remove");
    if let Some(read) = read {
        let mut suggestions = Vec::new();
        if let Some(line) = read.line.filter(|_| !widens) {
            suggestions.push(Suggestion::new(cmd(cwd, &line), "do this instead"));
        }
        suggestions.push(help);
        return Some((format!("{}.", read.why), suggestions));
    }
    if code == "commander.excessArguments" {
        let a = preview_extra_words(argv, cwd, sub, node, &head);
        return Some((a.message, a.suggestions));
    }
    if code != "commander.unknownOption" {
        return None;
    }
    let takes: Vec<String> = node.options.iter().flat_map(|o| long_words(&o.flags)).collect();
    let from = index_after(argv, sub, "preview").map_or(0, |f| f + 1);
    let after = &argv[from.min(argv.len())..];
    let stray = after.iter().enumerate().find(|(i, w)| {
        let flag = w.split('=').next().unwrap_or("");
        w.starts_with('-') && !after[..*i].iter().any(|x| x == "--") && !takes.iter().any(|t| t == flag) && !["--json", "--help", "-h"].contains(&flag)
    });
    let stray = stray.map(|(_, w)| w.as_str());
    let folder = sub == "app" && stray.map_or(false, |s| s.starts_with('-') && !s[1..].starts_with('-') && s.encode_utf16().count() > 2);
    let safe = if folder { Some(format!("{head} -- {}", stray.unwrap_or(""))) } else { None };
    let note = if folder { Some("a folder name that starts with \"-\" goes after --") } else { None };
    let a = stray_answer(cwd, &format!("preview {sub}"), node, &head, Stray::Option(stray.unwrap_or(""), note), safe.as_deref());
    Some((a.message, a.suggestions))
}

/// `previewOptionsRead(command, doc)`: a preview option written another way
/// than the command takes it, refused with the command as meant.
pub fn preview_options_read(argv: &[String], cwd: &Path, command: &str, node: &Node) -> Option<Answer> {
    let head = format!("{PREFIX} preview {command}");
    let read = options_as_written(argv, command, node, "preview", &head)?;
    let mut suggestions = Vec::new();
    if let Some(line) = &read.line {
        suggestions.push(Suggestion::new(cmd(cwd, line), "do this instead"));
    }
    suggestions.push(Suggestion::new(cmd(cwd, &format!("{head} --help")), "every option it takes"));
    Some(Answer { message: format!("{}.", read.why), suggestions, code: "ERR_INVALID_OPTION" })
}

/// `previewFlagsOnce(command, flags)`: a preview flag given twice with
/// different values, refused.
pub fn preview_flags_once(argv: &[String], cwd: &Path, command: &str, flags: &[&str]) -> Option<Answer> {
    for flag in flags {
        let all = flag_values(argv, flag);
        let mut distinct: Vec<&String> = Vec::new();
        for v in &all {
            if !distinct.contains(&v) {
                distinct.push(v);
            }
        }
        if distinct.len() > 1 {
            return Some(Answer {
                message: format!("--{flag} was given twice ({}); give it once. Nothing was changed.", all.join(", ")),
                suggestions: vec![Suggestion::new(cmd(cwd, &format!("{PREFIX} preview {command} --help")), "every option it takes")],
                code: "ERR_INVALID_ARGUMENT",
            });
        }
    }
    None
}

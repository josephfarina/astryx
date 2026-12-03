//! How the json shim reads the words typed after an experimental theme group
//! (clients/cli/lib/json-shim.mjs): a word that is none of its subcommands,
//! options with no subcommand, and options typed before the subcommand.

use crate::cli::bases::served_subcommands;
use crate::cli::program::{self, Node, OptSpec};
use crate::cli::stray::path_of;
use crate::discovery::package_manager::quote_command_argument;

/// A command a list of commands names by a word (its name or an alias).
fn named<'a>(list: &[&'a Node], w: &str) -> Option<&'a Node> {
    list.iter().copied().find(|c| c.name == w || c.aliases.iter().any(|a| a == w))
}

fn program_option(flag: &str) -> Option<&'static OptSpec> {
    program::root().options.iter().find(|o| o.long.as_deref() == Some(flag) || o.short.as_deref() == Some(flag))
}

/// `token.split(/=(.*)/su)`: the flag and the value after its first `=`.
fn split_inline(token: &str) -> (&str, Option<&str>) {
    match token.find('=') {
        Some(i) => (&token[..i], Some(&token[i + 1..])),
        None => (token, None),
    }
}

/// The words after the group's own words, in order; None when they are not
/// all typed.
fn after_chain<'a>(argv: &'a [String], chain: &[String]) -> Option<&'a [String]> {
    let mut at = 0;
    for word in chain {
        while at < argv.len() && &argv[at] != word {
            at += 1;
        }
        if at == argv.len() {
            return None;
        }
        at += 1;
    }
    Some(&argv[at..])
}

/// `unknownGroupWord(group)`: the word typed after a group's own words that
/// is none of its subcommands.
pub fn unknown_group_word(group: &Node, argv: &[String]) -> Option<String> {
    let chain = path_of(group);
    let names: Vec<&String> = group.commands.iter().flat_map(|c| std::iter::once(&c.name).chain(c.aliases.iter())).collect();
    let mut words: Vec<&String> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        let w = &argv[i];
        if !w.starts_with('-') {
            words.push(w);
            i += 1;
            continue;
        }
        let next = argv.get(i + 1);
        if words.len() >= chain.len() && !w.contains('=') && next.map(|n| !n.starts_with('-') && !names.contains(&n)).unwrap_or(false) {
            i += 1;
        }
        i += 1;
    }
    for (k, c) in chain.iter().enumerate() {
        if words.get(k).copied() != Some(c) {
            return None;
        }
    }
    let next = words.get(chain.len())?;
    if names.contains(next) {
        None
    } else {
        Some((*next).clone())
    }
}

/// Options typed after a group with no subcommand at all.
pub struct WithoutSubcommand {
    pub group: String,
    pub typed: Vec<String>,
    pub takers: Vec<&'static Node>,
}

/// `optionsWithoutSubcommand(group)`.
pub fn options_without_subcommand(group: &'static Node, argv: &[String]) -> Option<WithoutSubcommand> {
    let chain = path_of(group);
    let rest = after_chain(argv, &chain)?;
    if rest.is_empty() || !rest[0].starts_with('-') {
        return None;
    }
    let subs = served_subcommands(group);
    let mut flags: Vec<String> = Vec::new();
    let mut typed: Vec<String> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let token = &rest[i];
        if !token.starts_with('-') {
            return None;
        }
        let (flag, inline) = split_inline(token);
        let program = program_option(flag);
        let next = rest.get(i + 1);
        let value = match inline {
            Some(v) => Some(v.to_string()),
            None => {
                let takes = next.map(|n| !n.starts_with('-')).unwrap_or(false)
                    && !program.map(|p| !(p.required || p.optional)).unwrap_or(false)
                    && !subs.iter().any(|c| Some(&c.name) == next || c.aliases.iter().any(|a| Some(a) == next));
                if takes {
                    i += 1;
                    Some(rest[i].clone())
                } else {
                    None
                }
            }
        };
        i += 1;
        if program.is_some() {
            continue;
        }
        flags.push(flag.to_string());
        typed.push(match value {
            None => flag.to_string(),
            Some(v) => format!("{flag} {}", quote_command_argument(&v)),
        });
    }
    if typed.is_empty() {
        return None;
    }
    let takers = subs.into_iter().filter(|c| flags.iter().all(|f| c.options.iter().any(|o| o.long.as_deref() == Some(f.as_str()) || o.short.as_deref() == Some(f.as_str())))).collect();
    Some(WithoutSubcommand { group: chain.join(" "), typed, takers })
}

/// Options typed before a group's real subcommand.
pub struct BeforeSubcommand {
    pub sub: String,
    pub line: String,
    pub moved: Vec<String>,
    pub dropped: Vec<String>,
}

fn takes_value_flag(cmd: &Node, flag: &str) -> bool {
    cmd.options.iter().any(|o| (o.long.as_deref() == Some(flag) || o.short.as_deref() == Some(flag)) && (o.required || o.optional))
}

/// `optionsBeforeSubcommand(group)`.
pub fn options_before_subcommand(group: &'static Node, argv: &[String], invocation: &str) -> Option<BeforeSubcommand> {
    let chain = path_of(group);
    let rest = after_chain(argv, &chain)?;
    if rest.is_empty() || !rest[0].starts_with('-') {
        return None;
    }
    let subs = served_subcommands(group);
    let resolve = |i: usize| -> Option<(&'static Node, Vec<String>, usize)> {
        let w = rest.get(i)?;
        if w.starts_with('-') {
            return None;
        }
        let first = named(&subs, w)?;
        let mut target = first;
        let mut words = vec![first.name.clone()];
        let mut j = i + 1;
        while let Some(next) = rest.get(j).and_then(|w| named(&served_subcommands(target), w)) {
            target = next;
            words.push(target.name.clone());
            j += 1;
        }
        Some((target, words, j))
    };
    let mut found: Option<(&'static Node, usize, Vec<String>, usize)> = None;
    for i in 1..rest.len() {
        let Some((target, words, end)) = resolve(i) else { continue };
        let prev = &rest[i - 1];
        if prev.starts_with('-') && !prev.contains('=') {
            let mut valued = takes_value_flag(target, prev);
            let mut k = i + 1;
            while !valued && k < rest.len() {
                if let Some((later, _, _)) = resolve(k) {
                    if takes_value_flag(later, prev) {
                        valued = true;
                    }
                }
                k += 1;
            }
            if valued {
                continue;
            }
        }
        found = Some((target, i, words, end));
        break;
    }
    let (sub, index, sub_words, end) = found?;
    let mut moved = Vec::new();
    let mut dropped = Vec::new();
    let before = &rest[..index];
    let mut i = 0;
    while i < before.len() {
        let token = &before[i];
        if !token.starts_with('-') {
            i += 1;
            continue;
        }
        let (flag, inline) = split_inline(token);
        if let Some(p) = program_option(flag) {
            if (p.required || p.optional) && inline.is_none() {
                i += 1;
            }
            i += 1;
            continue;
        }
        let opt = sub.options.iter().find(|o| o.long.as_deref() == Some(flag) || o.short.as_deref() == Some(flag));
        let next = before.get(i + 1);
        let takes = match opt {
            Some(o) => o.required || o.optional,
            None => next.map(|n| !n.starts_with('-')).unwrap_or(false),
        };
        let value = match inline {
            Some(v) => Some(v.to_string()),
            None if takes && next.map(|n| !n.starts_with('-')).unwrap_or(false) => {
                i += 1;
                Some(before[i].clone())
            }
            None => None,
        };
        let typed = match value {
            None => flag.to_string(),
            Some(v) => format!("{flag} {}", quote_command_argument(&v)),
        };
        if opt.is_some() {
            moved.push(typed);
        } else {
            dropped.push(typed);
        }
        i += 1;
    }
    let mut after = Vec::new();
    let tail = &rest[end.min(rest.len())..];
    let mut i = 0;
    while i < tail.len() {
        if let Some(p) = program_option(tail[i].split('=').next().unwrap_or("")) {
            if (p.required || p.optional) && !tail[i].contains('=') {
                i += 1;
            }
            i += 1;
            continue;
        }
        after.push(quote_command_argument(&tail[i]));
        i += 1;
    }
    let mut parts = vec![invocation.to_string()];
    parts.extend(chain.iter().cloned());
    parts.extend(sub_words.iter().cloned());
    parts.extend(after);
    parts.extend(moved.iter().cloned());
    let mut sub_path = chain.clone();
    sub_path.extend(sub_words);
    Some(BeforeSubcommand { sub: sub_path.join(" "), line: parts.join(" "), moved, dropped })
}

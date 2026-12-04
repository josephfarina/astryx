//! `astryx experimental theme editor`: port of the editor part of
//! `clients/cli/commands/experimental/theme.mjs` (the commands, their option
//! readers and receipts) over the theme-edit API in `api/theme-edit/`.

pub mod adapter;
pub mod after;
pub mod base;
pub mod built;
pub mod cache;
pub mod catalog;
pub mod check;
pub mod check_part;
pub mod check_token_on;
pub mod check_words;
#[cfg(test)]
mod check_part_tests;
#[cfg(test)]
mod own_source_tests;
#[cfg(test)]
mod check_dial_tests;
pub mod part_refusals;
pub mod part_scope;
pub mod part_value;
pub mod prop_problem;
pub mod check_token;
pub mod checkone;
pub mod labels;
pub mod dial_scope;
pub mod stored;
pub mod typed_value;
pub mod part_words;
pub mod commit;
pub mod compile;
pub mod compiler;
pub mod parts;
pub mod partvalues;
pub mod load;
pub mod damaged;
pub mod kept;
pub mod undo;
pub mod set;
pub mod own_block;
pub mod own_check;
pub mod own_judge;
pub mod own_typography;
pub mod own_tokens;
pub mod own_values;
pub mod style_keys;
pub mod set_height;
pub mod set_part;
pub mod stale;
pub mod colors_page;
pub mod wear;
pub mod overrides;
pub mod preview;
pub mod context;
pub mod css;
pub mod contrast;
pub mod css_color;
pub mod dials;
pub mod edit;
pub mod how;
pub mod err;
pub mod files;
pub mod follow;
pub mod font;
pub mod gate;
pub mod jsr;
pub mod jsv;
pub mod made;
pub mod media;
pub mod missed;
pub mod names;
pub mod new;
pub mod normal;
pub mod palette;
#[cfg(test)]
mod palette_tests;
pub mod project;
pub mod render;
pub mod resolved;
pub mod saved_repair;
pub mod see;
pub mod settings;
pub mod show;
pub mod tables;
pub mod types;
pub mod words;
pub mod writer;

use crate::cli::command::{CmdResult, ErrorOpts, Exit, Invocation, OptValue, Out, Suggestion};
use crate::cli::program::{self, Node};
use crate::discovery::package_manager::quote_command_argument;
use err::{sugg, Fail, R};
use names::*;
use std::path::Path;
use tables::{doc, Doc, P};

const PREFIX: &str = "astryx experimental theme";
const EDITOR: &str = "astryx experimental theme editor";
const HOW: &str = "astryx experimental theme editor how";

/// What the editor registers with the parse-error shim.

/// `cmd(line)`: the commands in a line, with the run prefix this project uses.
pub fn cmd(cwd: &Path, line: &str) -> String {
    let stem = format!("{} experimental theme", crate::cli::env::cli_invocation(cwd));
    line.split(stem.as_str()).map(|part| part.split(PREFIX).collect::<Vec<_>>().join(&stem)).collect::<Vec<_>>().join(&stem)
}

/// `escapeControls(text)`.
fn escape_controls(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let n = c as u32;
        if (n <= 0x08) || (0x0b..=0x1f).contains(&n) || n == 0x7f {
            out.push_str(&format!("\\u{n:04x}"));
        } else {
            out.push(c);
        }
    }
    out
}

/// A refusal the command prints (`cliError(message, {suggestions, code})`).
pub struct Refusal {
    pub message: String,
    pub suggestions: Vec<Suggestion>,
    pub code: String,
}

fn refusal(message: impl Into<String>, suggestions: Vec<Suggestion>, code: &str) -> Refusal {
    Refusal { message: message.into(), suggestions, code: code.to_string() }
}

fn print_refusal(out: &mut Out, r: Refusal) -> CmdResult {
    out.cli_error(&r.message, ErrorOpts::code(&r.code).suggestions(r.suggestions))
}

/// `print(blocks)`: each block with this project's run prefix in every
/// command, a blank line between them.
fn print(inv: &Invocation, out: &mut Out, blocks: &[String]) {
    let b: Vec<crate::cli::format::Block> = blocks.iter().map(|x| crate::cli::format::text(&cmd(&inv.cwd, x))).collect();
    out.emit(&b);
}

fn not_cloned_exit(out: &mut Out, what: &str) -> CmdResult {
    out.eprintln(&format!("astryx-rs: not cloned yet: {what}"));
    Err(Exit(crate::cli::NOT_CLONED))
}

/// `run(program, call, render)` for a change, whose receipt is not cloned
/// yet.
fn run(inv: &Invocation, out: &mut Out, result: R<crate::json::Value>) -> CmdResult {
    run_with(inv, out, result, |_| Err(Fail::NotCloned("experimental theme editor: the receipt of a change".into())))
}

/// `run(program, call, render)`: errors become the CLI error envelope,
/// results go to JSON or to `render`.
fn run_with(inv: &Invocation, out: &mut Out, result: R<crate::json::Value>, render: impl Fn(&crate::json::Value) -> R<Vec<render::Piece>>) -> CmdResult {
    match result {
        Ok(v) => {
            if inv.globals.json {
                out.json_out_response(&v);
                return Ok(());
            }
            let change = matches!(v.get("type").and_then(|t| t.as_str()), Some("themeEdit.set" | "themeEdit.undo" | "themeEdit.new"));
            let short = change && (inv.globals.detail == "compact" || inv.globals.detail == "brief" || inv.globals.dense || inv.globals.lang.as_deref() == Some("dense"));
            let not_checked: Vec<String> = match v.get("data").and_then(|d| d.get("notChecked")).filter(|n| !n.is_null()) {
                Some(n) => vec![format!("[warn] saved, not checked ({}): {}", crate::cli::format::js_string(&n["code"]), crate::cli::format::js_string(&n["cause"]))],
                None => vec![],
            };
            let pieces = match render(&v) {
                Ok(p) => p,
                Err(Fail::NotCloned(w)) => return not_cloned_exit(out, &w),
                Err(Fail::A(e)) => return run(inv, out, Err(Fail::A(e))),
            };
            let mut lines: Vec<String> = not_checked.clone();
            lines.extend(pieces.iter().map(|p| p.render()));
            let lines = if short { lines[..(not_checked.len() + 1).min(lines.len())].to_vec() } else { lines };
            print(inv, out, &lines);
            Ok(())
        }
        Err(Fail::NotCloned(what)) => not_cloned_exit(out, &what),
        Err(Fail::A(e)) => {
            let suggestions = e.suggestions.into_iter().map(|s| Suggestion { name: escape_controls(&cmd(&inv.cwd, &s.name)), reason: s.reason }).collect();
            out.cli_error(&escape_controls(&e.message), ErrorOpts::code(&e.code).suggestions(suggestions))
        }
    }
}

/// Every value one flag was given on the command line, in order.
fn flag_values(argv: &[String], name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        if argv[i] == "--" {
            break;
        }
        if argv[i] == format!("--{name}") && i + 1 < argv.len() {
            i += 1;
            out.push(argv[i].clone());
        } else if let Some(v) = argv[i].strip_prefix(&format!("--{name}=")) {
            out.push(v.to_string());
        }
        i += 1;
    }
    out
}

fn unique_len(v: &[String]) -> usize {
    let mut seen: Vec<&String> = Vec::new();
    for x in v {
        if !seen.contains(&x) {
            seen.push(x);
        }
    }
    seen.len()
}

/// `argv.indexOf(word, from)`.
fn index_of(argv: &[String], word: &str, from: usize) -> Option<usize> {
    argv.iter().enumerate().skip(from).find(|(_, w)| *w == word).map(|(i, _)| i)
}

/// The long options a doc's flags name.
fn long_flags(flags: &[String]) -> Vec<String> {
    flags.iter().flat_map(|f| jsr::split(r"[\s,]+", "", f).into_iter().filter(|w| w.starts_with("--"))).collect()
}

/// `strayAnswer(command, doc, head, stray, safeLine)`.
fn stray_answer(cwd: &Path, command: &str, d: &Doc, head: &str, option: Option<&str>, extra: &[String], note: Option<&str>, safe_line: Option<String>) -> Refusal {
    let mut takes = long_flags(&d.flags());
    takes.push("--json".into());
    let mut uniq: Vec<String> = Vec::new();
    for t in takes {
        if !uniq.contains(&t) {
            uniq.push(t);
        }
    }
    let list = if uniq.len() > 1 { format!("{} and {}", uniq[..uniq.len() - 1].join(", "), uniq[uniq.len() - 1]) } else { uniq.join("") };
    let note_text = note.map(|n| format!("; {n}")).unwrap_or_default();
    let message = match option {
        Some(o) => format!("unknown option '{o}': {command} takes {list}{note_text}."),
        None => format!("{command} does not take \"{}\"{note_text}.", extra.join(" ")),
    };
    let mut suggestions = Vec::new();
    if let Some(l) = safe_line {
        suggestions.push(sugg(cmd(cwd, &l), "do this instead"));
    }
    suggestions.push(sugg(cmd(cwd, &format!("{head} --help")), if option.is_some() { "every option it takes" } else { "what it takes" }));
    refusal(message, suggestions, if option.is_some() { "ERR_INVALID_OPTION" } else { "ERR_INVALID_ARGUMENT" })
}

/// `strayOption(command, doc, rest)`.
fn stray_option(inv: &Invocation, command: &str, d: &Doc, rest: &[String]) -> Option<Refusal> {
    let argv = &inv.argv;
    for flag in ["on", "when", "state", "mode"] {
        let all = flag_values(argv, flag);
        if flag == "when" {
            let props: Vec<String> = all.iter().map(|w| jsr::trim(w.split(':').next().unwrap_or("")).to_lowercase()).collect();
            if unique_len(&props) == all.len() {
                continue;
            }
        }
        if unique_len(&all) > 1 {
            return Some(refusal(
                format!("--{flag} was given twice ({}); give it once.", all.join(", ")),
                vec![sugg(cmd(&inv.cwd, &format!("{EDITOR} {command} --help")), "every option it takes")],
                "ERR_INVALID_ARGUMENT",
            ));
        }
    }
    let word = rest.iter().find(|w| w.starts_with("--") && !jsr::test(r"^--[a-z0-9-]+\s*:\s*\S", "i", w))?;
    let start = index_of(argv, command, 0).map(|i| i + 1).unwrap_or(0);
    let dashes = index_of(argv, "--", start);
    let takes = long_flags(&d.flags());
    if let Some(dashes) = dashes {
        if takes.contains(word) && index_of(argv, word, 0).map(|i| i > dashes).unwrap_or(false) {
            let at = index_of(argv, command, 0).unwrap_or(0);
            let words: Vec<String> = argv.iter().skip(at + 1).enumerate().filter(|(i, _)| *i + at + 1 != dashes).map(|(_, w)| w.clone()).collect();
            let line = format!("{EDITOR} {command} {}", words.iter().map(|w| if jsr::test("^--[a-z]", "", w) && takes.contains(w) { w.clone() } else { quote_command_argument(w) }).collect::<Vec<_>>().join(" "));
            return Some(refusal(
                format!("every word after \"--\" is a value, so {word} after it is not read as the option {command} takes; write the line without the \"--\" (a value that starts with a dash, such as -0.5px, needs none). Nothing was changed."),
                vec![sugg(cmd(&inv.cwd, &line), "do this instead")],
                "ERR_INVALID_ARGUMENT",
            ));
        }
    }
    Some(stray_answer(&inv.cwd, command, d, &format!("{EDITOR} {command}"), Some(word), &[], Some("a design token (such as --color-accent) is the thing a change names, before its value"), None))
}

/// What `optionsAsWritten` read.
struct Read {
    why: String,
    line: Option<String>,
}

const NARROWING_OPTIONS: [&str; 7] = ["on", "when", "state", "mode", "path", "like", "theme"];

/// `optionsAsWritten(command, doc, where)`.
fn options_as_written(argv: &[String], command: &str, d: &Doc, group: &str, head: &str) -> Option<Read> {
    let flags = d.flags();
    let names = |keep: &dyn Fn(&str) -> bool| -> Vec<String> { long_flags(&flags.iter().filter(|f| keep(f)).cloned().collect::<Vec<_>>()) };
    let mut booleans = vec!["--json".to_string()];
    booleans.extend(names(&|f| !jsr::test(r"[<\[]", "", f)));
    let mut all = booleans.clone();
    all.extend(names(&|f| jsr::test(r"[<\[]", "", f)));
    let valued = names(&|f| f.contains('<'));
    let meant = |word: &str| -> Option<String> {
        let w = word.to_lowercase();
        if all.contains(&format!("--{w}")) {
            return Some(format!("--{w}"));
        }
        let near: Vec<&String> = all.iter().filter(|o| typo_near(&w, &o[2..])).collect();
        if near.len() == 1 {
            Some(near[0].clone())
        } else {
            None
        }
    };
    let shape = r"^([-\u2010-\u2015\u2212\ufe58\ufe63\uff0d]{1,3})([A-Za-z][A-Za-z-]*)(?:=([\s\S]*))?$";
    let g = index_of(argv, group, 0).map(|i| i + 1).unwrap_or(0);
    let at = index_of(argv, command, g)?;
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
        let m = jsr::exec(shape, "", a);
        let flag = m.as_ref().and_then(|m| meant(m[2].as_deref().unwrap_or("")));
        let (Some(m), Some(flag)) = (m, flag) else {
            if a != "--json" {
                words.push(a.clone());
            }
            i += 1;
            continue;
        };
        let m1 = m[1].clone().unwrap_or_default();
        let m2 = m[2].clone().unwrap_or_default();
        let m3 = m[3].clone();
        let written = if m3.is_none() { format!("{m1}{m2}") } else { a.split('=').next().unwrap_or("").to_string() };
        if written != flag && why.is_none() {
            why = Some(format!("unknown option '{written}' (did you mean {flag}?)"));
        }
        let next = argv.get(i + 1).cloned();
        if booleans.contains(&flag) {
            let value = m3.clone().or_else(|| next.clone().filter(|n| boolean_word(n).is_some()));
            if let Some(value) = value {
                if m3.is_none() {
                    i += 1;
                }
                let read = boolean_word(&value);
                let shown = if m3.is_none() { format!("{a} {value}") } else { a.clone() };
                if read.is_none() {
                    unread = true;
                }
                if why.is_none() {
                    why = Some(if read.is_none() {
                        format!("{flag} takes no value (\"{shown}\"), and \"{value}\" reads as neither yes nor no: give {flag} alone for yes, or leave it out")
                    } else {
                        format!("{flag} takes no value (\"{shown}\"): give it alone for yes, or leave it out")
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
                if let Some(n) = next.as_ref().filter(|n| !n.starts_with('-')) {
                    i += 1;
                    why = Some(format!("{}; \"{n}\" after it is no value of {flag}, so the line leaves it out", why.clone().unwrap_or_default()));
                }
            }
            i += 1;
            continue;
        }
        let opt = next.as_deref().and_then(|n| jsr::exec(shape, "", n));
        let next_is_option = next.as_deref() == Some("--") || jsr::test("^--[A-Za-z]", "", next.as_deref().unwrap_or("")) || opt.map(|o| meant(o[2].as_deref().unwrap_or("")).is_some()).unwrap_or(false);
        if m3.is_none() && (next.is_none() || next_is_option) {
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
        if let Some(v) = m3 {
            words.push(v);
        } else if next.as_deref().map(|n| n.starts_with('-')).unwrap_or(false) {
            words.push(next.unwrap());
            i += 1;
        }
        i += 1;
    }
    let why = why?;
    let line = if unread {
        None
    } else {
        let w: Vec<String> = words.iter().map(|w| if jsr::test("^--[a-z]", "", w) && all.contains(w) { w.clone() } else { quote_command_argument(w) }).collect();
        Some(jsr::trim(&format!("{head} {}", w.join(" "))).to_string())
    };
    Some(Read { why, line })
}

/// `checkedOptionLines(group, sub, line)`.
fn checked_option_lines(cwd: &Path, group: &str, sub: &str, line: &str) -> R<Vec<Suggestion>> {
    if group == "editor" && (sub == "set" || sub == "undo") {
        let root = cwd;
        return Ok(edit::checked_change_line(sub, line, root)?.map(|l| vec![sugg(cmd(cwd, &l), "do this instead")]).unwrap_or_default());
    }
    if group == "editor" && sub == "new" {
        // `checkedNewLines(line, name, {like, settings, png})`.
        let words = edit::split_command(line.get(format!("{EDITOR} new ").len()..).unwrap_or("")).unwrap_or_default();
        let name = words.first().cloned().unwrap_or_default();
        let rest = words.get(1..).unwrap_or(&[]);
        let mut like: Option<String> = None;
        let mut png = false;
        let mut settings: new::Settings = vec![];
        let mut i = 0;
        while i < rest.len() {
            if let Some(m) = jsr::group("^--([a-z-]+)$", "", &rest[i], 1) {
                if m == "png" {
                    png = true;
                } else if i + 1 < rest.len() {
                    i += 1;
                    if m == "like" {
                        like = Some(rest[i].clone());
                    } else {
                        match settings.iter_mut().find(|(x, _)| *x == m) {
                            Some(e) => e.1.push(rest[i].clone()),
                            None => settings.push((m, vec![rest[i].clone()])),
                        }
                    }
                }
            }
            i += 1;
        }
        let lines = match new::new_theme(cwd, &name, like.as_deref(), &settings, png, true, false) {
            Ok(_) => vec![sugg(line.to_string(), "do this instead")],
            Err(e) => match new::vet_new_lines(e, cwd, &settings, like.as_deref())? {
                Fail::A(a) => a.suggestions,
                other => return Err(other),
            },
        };
        return Ok(lines.into_iter().map(|x| Suggestion { name: cmd(cwd, &x.name), reason: Some(x.reason.unwrap_or_else(|| "do this instead".into())) }).collect());
    }
    if group == "editor" && sub == "show" {
        return Ok(edit::checked_show_lines(line).into_iter().map(|x| Suggestion { name: cmd(cwd, &x.name), reason: Some(x.reason.unwrap_or_else(|| "do this instead".into())) }).collect());
    }
    Ok(vec![sugg(cmd(cwd, line), "do this instead")])
}

/// `optionsRefusal(command, read)`.
fn options_refusal(cwd: &Path, command: &str, why: &str, lines: Vec<Suggestion>) -> Refusal {
    let mut s = lines;
    s.push(sugg(cmd(cwd, &format!("{EDITOR} {command} --help")), "every option it takes"));
    refusal(format!("{why}."), s, "ERR_INVALID_OPTION")
}

/// `readOptions(command, doc)`.
fn read_options(inv: &Invocation, command: &str, d: &Doc) -> Option<Refusal> {
    let read = options_as_written(&inv.argv, command, d, "editor", &format!("{EDITOR} {command}"))?;
    let lines = read.line.map(|l| vec![sugg(cmd(&inv.cwd, &l), "do this instead")]).unwrap_or_default();
    Some(options_refusal(&inv.cwd, command, &read.why, lines))
}

/// `readOptionsChecked(command, doc)`.
fn read_options_checked(inv: &Invocation, command: &str, d: &Doc) -> R<Option<Refusal>> {
    let Some(read) = options_as_written(&inv.argv, command, d, "editor", &format!("{EDITOR} {command}")) else { return Ok(None) };
    let lines = match &read.line {
        Some(l) => checked_option_lines(&inv.cwd, "editor", command, l)?,
        None => vec![],
    };
    Ok(Some(options_refusal(&inv.cwd, command, &read.why, lines)))
}

/// `unknownThemeOption(c, code)`, the reader the json shim asks.
pub fn unknown_option_reader(node: &Node, code: &str, argv: &[String], cwd: &Path) -> Option<(String, Vec<Suggestion>)> {
    let group = crate::cli::stray::parent_of(node).map(|p| p.name.clone()).unwrap_or_default();
    let sub = node.name.as_str();
    if group != "editor" || !["new", "set", "show", "undo", "how"].contains(&sub) {
        // The preview commands' reader is not cloned yet.
        return None;
    }
    let d = doc(sub);
    let head = format!("{EDITOR} {sub}");
    let help = sugg(cmd(cwd, &format!("{head} --help")), "every option it takes");
    let read = options_as_written(argv, sub, &d, &group, &head);
    let valued: Vec<String> = d.flags().iter().filter(|f| f.contains('<')).flat_map(|f| jsr::split(r"[\s,]+", "", f).into_iter().filter(|w| w.starts_with("--")).map(|w| w[2..].to_string())).collect();
    let g = index_of(argv, &group, 0).map(|i| i + 1).unwrap_or(0);
    let at = index_of(argv, sub, g);
    let rest: Vec<String> = match at {
        Some(a) => argv[a + 1..].to_vec(),
        None => argv.to_vec(),
    };
    let emptied: Vec<String> = rest.iter().enumerate().filter(|(i, w)| jsr::test("^--[a-z-]+$", "", w) && valued.contains(&w[2..].to_string()) && rest.get(i + 1).map(|n| n.starts_with('-')).unwrap_or(true)).map(|(_, w)| w[2..].to_string()).collect();
    let widens = code == "commander.optionMissingArgument" && emptied.iter().any(|o| NARROWING_OPTIONS.contains(&o.as_str()));
    let read = read?;
    let lines = match (&read.line, widens) {
        (Some(l), false) => match checked_option_lines(cwd, &group, sub, l) {
            Ok(l) => l,
            // A line whose check is not cloned yet is not offered; the
            // refusal is then not the JS one, so the reader steps aside.
            Err(_) => return None,
        },
        _ => vec![],
    };
    let mut s = lines;
    s.push(help);
    Some((format!("{}.", read.why), s))
}

/// The word a theme command missing its one argument is offered.
pub fn free_argument(cwd: &Path, words: &str) -> Option<(String, String)> {
    if words == "experimental theme editor new" {
        return Some((settings::usable_new_name(cwd, "my-theme"), "a name for the new theme".into()));
    }
    None
}

fn node(name: &str) -> &'static Node {
    program::root().at(name).expect("editor command")
}

/// `defineGroup` for `experimental theme editor`.
pub fn group(inv: &Invocation, out: &mut Out) -> CmdResult {
    let n = node(&inv.name);
    let here = format!("{} {}", crate::cli::env::cli_invocation(&inv.cwd), inv.name);
    let base = crate::cli::bases::help_base();
    let served: Vec<&Node> = n.commands.iter().filter(|c| crate::cli::bases::command_available(c, base.as_ref())).collect();
    if let Some(first) = inv.all_args.first() {
        let word = first.to_lowercase();
        let mut ranked: Vec<String> = served.iter().map(|c| c.name.clone()).collect();
        ranked.sort_by_key(|a| crate::text::levenshtein::levenshtein_distance(&word, a));
        let typo = ranked.first().filter(|r| typo_of(&word, r)).cloned();
        let moved = match word.as_str() {
            "explain" => Some("how"),
            "reset" => Some("undo"),
            "help" => Some("--help"),
            "palette" => Some("set"),
            _ => None,
        };
        let _ = typo;
        let mut suggestions = Vec::new();
        if let Some(m) = moved {
            suggestions.push(sugg(format!("{here} {m}"), "do this instead"));
        }
        suggestions.extend(ranked.iter().map(|r| sugg(format!("{here} {r}"), "available subcommand")));
        return out.cli_error(
            &format!("unknown subcommand '{} {first}'{}", "experimental theme editor", moved.map(|m| format!("; it is {here} {m}")).unwrap_or_default()),
            ErrorOpts::code("ERR_UNKNOWN_SUBCOMMAND").suggestions(suggestions),
        );
    }
    if inv.globals.json {
        let commands: Vec<crate::json::Value> = served
            .iter()
            .map(|c| {
                let mut m = crate::json::Map::new();
                m.insert("name".into(), crate::json::Value::String(c.name.clone()));
                let summary = if c.summary.is_empty() { c.description.get("npm").to_string() } else { c.summary.clone() };
                m.insert("summary".into(), crate::json::Value::String(summary));
                crate::json::Value::Object(m)
            })
            .collect();
        let mut data = crate::json::Map::new();
        data.insert("command".into(), crate::json::Value::String(inv.name.clone()));
        data.insert("commands".into(), crate::json::Value::Array(commands));
        out.json_out("help", None, crate::json::Value::Object(data), None);
        return Ok(());
    }
    crate::cli::parse::help_for(&inv.name, out, &inv.argv, &inv.cwd)
}

fn opt_s(inv: &Invocation, k: &str) -> Option<String> {
    match inv.opts.get(k) {
        Some(OptValue::Str(s)) => Some(s.clone()),
        Some(OptValue::List(v)) => v.last().cloned(),
        _ => None,
    }
}

/// `changeOptions(o)`.
fn change_options(inv: &Invocation) -> edit::ChangeOptions {
    let whens = flag_values(&inv.argv, "when");
    edit::ChangeOptions {
        scope: edit::Scope {
            on: opt_s(inv, "on"),
            when: if whens.len() > 1 { Some(whens.join("+")) } else { opt_s(inv, "when") },
            state: opt_s(inv, "state"),
            mode: opt_s(inv, "mode"),
            only: inv.flag("only"),
        },
        png: inv.flag("png"),
    }
}

/// `missingSetValue(cmd)`.
fn missing_set_value(inv: &Invocation, out: &mut Out) -> CmdResult {
    let n = node(&inv.name);
    let given = &inv.all_args;
    let shown = ["<theme>", "<thing>", "<value>"];
    let message = format!(
        "{} takes {}, and {}: <value> is missing.",
        n.name,
        shown.join(" "),
        if given.is_empty() { "was given none".to_string() } else { format!("was given {} ({}), read as {}", given.len(), given.join(" "), shown[..given.len().min(3)].join(" ")) }
    );
    let typed = crate::cli::parse::typed_options_of(n, Some(&inv.opts), Some(&inv.opt_sources));
    let suggestions = crate::cli::parse::editor_missing_suggestions(&inv.cwd, n, given, &typed);
    out.cli_error(&message, ErrorOpts::code("ERR_MISSING_ARGUMENT").suggestions(suggestions))
}

/// `experimental theme editor set <theme> <thing> [value...]`.
pub fn set(inv: &Invocation, out: &mut Out) -> CmdResult {
    let name = inv.arg(0).unwrap_or("").to_string();
    let mut thing = inv.arg(1).unwrap_or("").to_string();
    let mut value = inv.arg_list(2);
    if value.is_empty() && jsr::test(r"^\s*\{", "", &thing) {
        value = vec![String::new()];
    }
    if value.is_empty() {
        let lines: Vec<String> = jsr::split(r"\r?\n", "", &thing).into_iter().filter(|l| !jsr::trim(l).is_empty()).collect();
        if lines.len() > 1 && lines.iter().all(|l| jsr::test(r"[:=]|->|\u2192", "", l)) {
            value = vec![String::new()];
        }
    }
    if value.is_empty() {
        if jsr::test(r"^(\S+?)\s*[:=]\s*(.+?);?\s*$", "", &thing) {
            value = vec![String::new()];
        } else {
            match jsr::exec(r"^\s*(\S+)\s+(.+?)\s*$", "", &thing) {
                None => return missing_set_value(inv, out),
                Some(p) => {
                    thing = p[1].clone().unwrap_or_default();
                    value = vec![p[2].clone().unwrap_or_default()];
                }
            }
        }
    }
    let d = doc("set");
    match read_options_checked(inv, "set", &d) {
        Err(Fail::NotCloned(w)) => return not_cloned_exit(out, &w),
        Err(Fail::A(e)) => return run(inv, out, Err(Fail::A(e))),
        Ok(Some(r)) => return print_refusal(out, r),
        Ok(None) => {}
    }
    let token_after = value.len() == 1 && jsr::test(r"^--[a-z0-9-]+$", "i", &value[0]) && !thing.starts_with('-');
    if !token_after {
        if let Some(r) = stray_option(inv, "set", &d, &value) {
            return print_refusal(out, r);
        }
    }
    let o = change_options(inv);
    let joined = value.join(" ");
    let again = own_words(&edit::set_line(&name, &thing, &joined, &o.scope, false), o.png);
    let result = adapter::in_project(&inv.cwd, Some(&adapter::lock_name(&name)), false, Some(&again), |root, _ro| edit::theme_edit_set(root, &name, &thing, &joined, &o));
    run_with(inv, out, result, render::change_text)
}

/// `experimental theme editor show <theme>`.
pub fn show(inv: &Invocation, out: &mut Out) -> CmdResult {
    let name = inv.arg(0).unwrap_or("").to_string();
    let d = doc("show");
    match read_options_checked(inv, "show", &d) {
        Err(Fail::NotCloned(w)) => return not_cloned_exit(out, &w),
        Err(Fail::A(e)) => return run(inv, out, Err(Fail::A(e))),
        Ok(Some(r)) => return print_refusal(out, r),
        Ok(None) => {}
    }
    let rest: Vec<String> = inv.all_args.iter().skip(1).cloned().collect();
    let png = inv.flag("png");
    let section = opt_s(inv, "section");
    let on = opt_s(inv, "on");
    if let Some(r) = show_stray(&inv.cwd, &name, &rest, png, section.as_deref(), on.as_deref()) {
        return print_refusal(out, r);
    }
    if !rest.is_empty() {
        return print_refusal(out, stray_answer(&inv.cwd, "show", &d, &format!("{EDITOR} show"), None, &rest, None, None));
    }
    let sections = flag_values(&inv.argv, "section");
    if unique_len(&sections) > 1 {
        let groups = tables::showcase_groups();
        let suggestions = if on.is_some() {
            vec![]
        } else {
            let sec = sections.iter().find(|v| groups.contains(v)).map(|s| format!(" --section {s}")).unwrap_or_default();
            vec![sugg(cmd(&inv.cwd, &format!("{EDITOR} show {name}{sec}")), "do this instead")]
        };
        return out.cli_error(
            &format!("--section limits the sheet to one section, and was given {} ({}); give one, or none for the whole sheet.", sections.len(), sections.join(", ")),
            ErrorOpts::code("ERR_INVALID_ARGUMENT").suggestions(suggestions),
        );
    }
    let ons = flag_values(&inv.argv, "on");
    if unique_len(&ons) > 1 {
        return out.cli_error(
            &format!("--on looks up one part, and was given {} ({}); give one.", ons.len(), ons.join(", ")),
            ErrorOpts::code("ERR_INVALID_ARGUMENT").suggestions(vec![sugg(cmd(&inv.cwd, &format!("{EDITOR} show {name} --on {}", ons[0])), "do this instead")]),
        );
    }
    let result = match &on {
        Some(on) => adapter::in_project(&inv.cwd, None, true, None, |root, _ro| edit::theme_edit_show_on(root, &name, on, png, section.as_deref())),
        None => {
            let again = own_words(&format!("{P} show {name}{}", section.as_ref().map(|s| format!(" --section {}", quote_command_argument(s))).unwrap_or_default()), png);
            adapter::in_project(&inv.cwd, Some(&adapter::lock_name(&name)), true, Some(&again), |root, ro| edit::theme_edit_show(root, &name, png, section.as_deref(), ro))
        }
    };
    run_with(inv, out, result, |v| match v.get("type").and_then(|t| t.as_str()) {
        Some("themeEdit.showPart") => render::part_value_blocks(v),
        Some("themeEdit.show") => show::text::show_text(v),
        _ => Err(Fail::NotCloned("experimental theme editor: the receipt of a change".into())),
    })
}

/// `words(line, o)`: a command's own words after the CLI name, as the
/// editor writes one, with --png where given.
fn own_words(line: &str, png: bool) -> String {
    format!("{}{}", jsr::replace("^astryx ", "", line, "").trim_end_matches(crate::cli::format::js_ws), if png { " --png" } else { "" })
}

/// `showStray(name, rest, o)`.
fn show_stray(cwd: &Path, name: &str, rest: &[String], png: bool, section: Option<&str>, on: Option<&str>) -> Option<Refusal> {
    let d = doc("show");
    let offer = |line: String| if on.is_some() { None } else { Some(line) };
    let tail = format!("{}{}", section.map(|s| format!(" --section {s}")).unwrap_or_default(), if png { " --png" } else { "" });
    if jsr::test(r"^--?(?:theme|name)$", "i", name) && !rest.is_empty() {
        return Some(stray_answer(cwd, "show", &d, &format!("{EDITOR} show"), Some(name), &[], Some("the theme is show's first word"), offer(format!("{EDITOR} show {}{tail}", quote_command_argument(&rest[0])))));
    }
    let stray = rest.iter().find(|w| w.starts_with('-'))?;
    Some(stray_answer(cwd, "show", &d, &format!("{EDITOR} show"), Some(stray), &[], None, offer(format!("{EDITOR} show {name}{tail}"))))
}

/// `experimental theme editor undo <theme> [thing] [which...]`.
pub fn undo(inv: &Invocation, out: &mut Out) -> CmdResult {
    let name = inv.arg(0).unwrap_or("").to_string();
    let thing = inv.arg(1).map(String::from);
    let which = inv.arg(2).map(String::from);
    let extra: Vec<String> = inv.all_args.iter().skip(3).cloned().collect();
    let mut words: Vec<String> = Vec::new();
    words.extend(thing.clone());
    words.extend(which.clone());
    words.extend(extra.clone());
    let items: Vec<String> = jsr::split(r"\s*,\s*|\s+and\s+", "", &words.join(" ")).into_iter().filter(|s| !s.is_empty()).collect();
    let listed = words.len() > 1
        && ((words.iter().enumerate().any(|(i, w)| jsr::test(",$", "", w) || (i > 0 && w == "and")) && items.len() > 1 && items.iter().all(|it| names_setting(&jsr::split(r"\s+", "", it)[0]))) || (words.len() > 2 && words.iter().all(|w| names_setting(w))))
        && !words.iter().any(|w| w.starts_with('-'));
    let list = if listed { Some(words.join(" ")) } else { None };
    let value = which.as_ref().map(|w| {
        let mut v = vec![w.clone()];
        v.extend(extra.clone());
        v.join(" ")
    });
    let d = doc("undo");
    match read_options_checked(inv, "undo", &d) {
        Err(Fail::NotCloned(w)) => return not_cloned_exit(out, &w),
        Err(Fail::A(e)) => return run(inv, out, Err(Fail::A(e))),
        Ok(Some(r)) => return print_refusal(out, r),
        Ok(None) => {}
    }
    if list.is_none() {
        let mut rest: Vec<String> = Vec::new();
        rest.extend(which.clone());
        rest.extend(extra.clone());
        if let Some(r) = stray_option(inv, "undo", &d, &rest) {
            return print_refusal(out, r);
        }
    }
    let o = edit::UndoOptions {
        change: change_options(inv),
        thing: list.clone().or(thing.clone()),
        value: if list.is_some() { None } else { value },
    };
    let line = match &o.thing {
        Some(t) => edit::set_line(&name, t, o.value.as_deref().unwrap_or(""), &o.change.scope, true),
        None => format!("{} undo {name}", tables::P),
    };
    let again = own_words(&line, o.change.png);
    let result = adapter::in_project(&inv.cwd, Some(&adapter::lock_name(&name)), false, Some(&again), |root, _ro| edit::theme_edit_undo(root, &name, &o));
    run_with(inv, out, result, render::undo_step_text)
}

/// The dial flags `new` takes, as (flag, Commander key), in its doc's order.
fn new_dial_flags(d: &Doc) -> Vec<(String, String)> {
    d.options
        .iter()
        .filter(|(_, p)| p.as_deref() == Some("options.settings"))
        .map(|(f, _)| {
            let flag = f.split(' ').next().unwrap_or("")[2..].to_string();
            let key = jsr::replace_fn("-([a-z])", "g", &flag, |g| g[1].unwrap().to_uppercase());
            (flag, key)
        })
        .collect()
}

/// `newFlagList(like, settings, png)`.
pub fn new_flag_list(like: Option<&str>, settings: &[(String, Vec<String>)], png: bool) -> Vec<String> {
    let mut v = Vec::new();
    if let Some(l) = like.filter(|l| !l.is_empty()) {
        v.push(format!("--like {}", quote_command_argument(l)));
    }
    for (k, vals) in settings {
        for x in vals {
            v.push(format!("--{k} {}", quote_command_argument(x)));
        }
    }
    if png {
        v.push("--png".into());
    }
    v
}

/// `newFlagLine(o)` with one dial's value replaced (`{...o, [key]: fits}`).
fn new_flag_line(inv: &Invocation, d: &Doc, like: Option<&str>, replace: Option<(&str, Option<String>)>) -> String {
    let mut settings: Vec<(String, Vec<String>)> = Vec::new();
    for (flag, key) in new_dial_flags(d) {
        let value = match replace {
            Some((k, ref v)) if k == key => v.clone(),
            _ => opt_s(inv, &key),
        };
        if let Some(v) = value {
            settings.push((flag, vec![v]));
        }
    }
    let parts = new_flag_list(like, &settings, inv.flag("png"));
    if parts.is_empty() {
        String::new()
    } else {
        format!(" {}", parts.join(" "))
    }
}

/// `newSettings(o, themeName)`.
fn new_settings(inv: &Invocation, d: &Doc, theme: &str) -> R<Vec<(String, Vec<String>)>> {
    let likes = flag_values(&inv.argv, "like");
    if unique_len(&likes) > 1 {
        let like = likes.iter().map(|l| l.to_lowercase()).find(|l| tables::like().contains(l));
        let line = cmd(&inv.cwd, &format!("{EDITOR} new {theme}{}", new_flag_line(inv, d, like.as_deref(), None)));
        return Err(err::aerr(
            format!("--like was given twice ({}); give it once. Nothing was changed.", likes.join(", ")),
            vec![sugg(line, if like.is_some() { "do this instead: the first built-in theme given" } else { "do this instead: none of them is a built-in theme" })],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    let mut out = Vec::new();
    for (flag, key) in new_dial_flags(d) {
        let Some(value) = opt_s(inv, &key) else { continue };
        let all = flag_values(&inv.argv, &flag);
        if flag == "headings" && all.len() > 1 {
            out.push((flag, all));
        } else if unique_len(&all) > 1 {
            let read: Vec<Option<String>> = all.iter().map(|v| if dials::dial_value_fits(&flag, v) { Some(v.clone()) } else if flag == "mode" { dials::mode_dial_value(v) } else { None }).collect();
            let both = flag == "mode" && read.iter().any(|r| r.as_deref() == Some("light-only")) && read.iter().any(|r| r.as_deref() == Some("dark-only"));
            let fits = if both { None } else { read.iter().flatten().next().cloned() };
            let line = cmd(&inv.cwd, &format!("{EDITOR} new {theme}{}", new_flag_line(inv, d, opt_s(inv, "like").as_deref(), Some((&key, fits.clone())))));
            let reason = if both {
                "do this instead: a light and a dark mode together are both modes, the default".to_string()
            } else if fits.is_some() {
                "do this instead: the first value it takes".to_string()
            } else {
                format!("do this instead: none of them is a value --{flag} takes")
            };
            return Err(err::aerr(format!("--{flag} was given twice ({}); give it once. Nothing was changed.", all.join(", ")), vec![sugg(line, reason)], "ERR_INVALID_ARGUMENT"));
        } else {
            out.push((flag, vec![value]));
        }
    }
    Ok(out)
}

/// `experimental theme editor new <theme>`.
pub fn new_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let d = doc("new");
    match read_options_checked(inv, "new", &d) {
        Err(Fail::NotCloned(w)) => return not_cloned_exit(out, &w),
        Err(Fail::A(e)) => return run(inv, out, Err(Fail::A(e))),
        Ok(Some(r)) => return print_refusal(out, r),
        Ok(None) => {}
    }
    let name = inv.arg(0).unwrap_or("").to_string();
    let result = (|| -> R<crate::json::Value> {
        let takes: Vec<String> = d.flags().iter().flat_map(|f| jsr::split(r"[\s,]+", "", f).into_iter().filter(|w| w.starts_with('-')).map(|w| jsr::replace(r"[<\[].*$", "", &w, ""))).collect();
        let args: Vec<String> = inv.all_args.iter().skip(1).cloned().collect();
        if let Some(stray) = args.iter().find(|w| w.starts_with('-') && !takes.contains(&w.split('=').next().unwrap_or("").to_string())) {
            return Err(err::aerr(format!("unknown option '{stray}'."), vec![sugg(format!("{EDITOR} new --help"), "every option it takes")], "ERR_INVALID_OPTION"));
        }
        let extra = args;
        let o = words::Given {
            like: opt_s(inv, "like"),
            png: inv.flag("png"),
            dials: new_dial_flags(&d).into_iter().filter_map(|(_, key)| opt_s(inv, &key).map(|v| (key, vec![v]))).collect(),
        };
        if extra.is_empty() {
            words::name_in_value(inv, &d, &name, &o)?;
        } else {
            words::words_after_name(inv, &d, &name, &o, &extra)?;
        }
        let settings = new_settings(inv, &d, &name)?;
        let like = opt_s(inv, "like");
        let png = inv.flag("png");
        let again = own_words(&format!("{} new {} {}", tables::P, quote_command_argument(&name), new_flag_list(like.as_deref(), &settings, png).join(" ")), false);
        adapter::in_project(&inv.cwd, Some(&adapter::lock_name(&name)), false, Some(&again), |root, _ro| edit::theme_edit_new(root, &name, like.as_deref(), &settings, png))
    })();
    run_with(inv, out, result, render::new_text)
}

/// `experimental theme editor how [words...]`.
pub fn how(inv: &Invocation, out: &mut Out) -> CmdResult {
    let words = inv.arg_list(0);
    let list_flag = inv.flag("list");
    let at = inv.opt_list("at").unwrap_or_default();
    if words.is_empty() && !list_flag && at.is_empty() {
        if inv.globals.json {
            crate::cli::parse::output_help_for(&inv.name, out, &inv.argv, &inv.cwd);
            return Ok(());
        }
        let d = doc("how");
        let mut lines = vec![format!("Usage: {HOW} [<part|setting|\"question\"|picture.png>] [--theme <name>] [--at x,y] [--list dials|tokens|parts|groups|properties [filter]]"), String::new(), "Examples:".to_string()];
        for (label, cli) in &d.examples {
            lines.push(format!("  # {label}"));
            lines.push(format!("  {cli}"));
        }
        print(inv, out, &lines);
        return Ok(());
    }
    let raw = &inv.argv;
    let list_flags = raw.iter().filter(|w| *w == "--list" || w.starts_with("--list=")).count();
    let theme_flags = raw.iter().filter(|w| *w == "--theme" || w.starts_with("--theme=")).count();
    if theme_flags > 1 {
        return out.cli_error("--theme is given twice; give it once.", ErrorOpts::code("ERR_INVALID_ARGUMENT").suggestions(vec![sugg(cmd(&inv.cwd, &format!("{HOW} --help")), "give --theme once")]));
    }
    if list_flags > 1 {
        return out.cli_error("--list is given twice; give it once.", ErrorOpts::code("ERR_INVALID_ARGUMENT").suggestions(vec![sugg(cmd(&inv.cwd, &format!("{HOW} --list tokens accent")), "one list, then the filter")]));
    }
    let mut list = list_flag;
    let mut rest = words.clone();
    if let Some(eq) = rest.iter().find(|w| w.starts_with("--list=")).cloned() {
        list = true;
        let mut r = vec![eq["--list=".len()..].to_string()];
        r.extend(rest.iter().filter(|w| **w != eq).cloned());
        rest = r;
    }
    let theme = opt_s(inv, "theme");
    let render = |v: &crate::json::Value| -> R<Vec<render::Piece>> { Ok(render::lookup_blocks(v["data"].as_object().unwrap())) };
    if list {
        let kinds = r"^(dials?|tokens?|parts?|groups?|propert(y|ies)|kinds?)$";
        let at_k = rest.iter().position(|w| jsr::test(kinds, "i", w));
        let kind = match at_k {
            Some(i) => rest[i].clone(),
            None => rest.first().cloned().unwrap_or_default(),
        };
        let filter_words: Vec<String> = match at_k {
            Some(i) => rest.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, w)| w.clone()).collect(),
            None => rest.iter().skip(1).cloned().collect(),
        };
        let filter = filter_words.into_iter().filter(|w| w != "--").collect::<Vec<_>>().join(" ");
        let o = how::HowOptions { list: Some(kind), at: at.clone(), theme: theme.clone(), ..Default::default() };
        return run_with(inv, out, how::theme_edit_how(&inv.cwd, &filter, &o), render);
    }
    let picture = jsr::test(r"\.png$", "i", rest.first().map(|s| s.as_str()).unwrap_or(""));
    if !picture {
        let d = doc("how");
        if let Some(r) = read_options(inv, "how", &d) {
            return print_refusal(out, r);
        }
        let tail: Vec<String> = rest.iter().skip(1).cloned().collect();
        if let Some(r) = stray_option(inv, "how", &d, &tail) {
            return print_refusal(out, r);
        }
    }
    let o = how::HowOptions { at: at.clone(), words: Some(rest.clone()), theme: theme.clone(), ..Default::default() };
    run_with(inv, out, how::theme_edit_how(&inv.cwd, &rest.join(" "), &o), render)
}


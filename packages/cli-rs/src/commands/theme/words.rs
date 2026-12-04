//! The words a theme command is run with (`ThemeCommandWords`): `theme
//! build` under `theme`, and the copies under `experimental theme`, where
//! `build` is called `compile`. The actions and API calls are the same; only
//! these words, the docs and the group's hooks differ. Port of
//! clients/cli/commands/theme.mjs `THEME_WORDS`, `inGroupWords`,
//! `inGroupNotes`, `themeError` and `themeCommand`.

use crate::cli::command::{CmdResult, ErrorOpts, Invocation, Out, Suggestion};
use crate::commands::template::ApiError;
use crate::discovery::package_manager::quote_command_argument;

/// A group's words and hooks.
pub struct ThemeWords {
    /// The group's command path: `theme` or `experimental theme`.
    pub group: &'static str,
    /// The build subcommand's name: `build` or `compile`.
    pub build: &'static str,
    /// A clearer refusal for this group, or none (`explain`).
    pub explain: Option<fn(err: &ApiError, inv: &Invocation) -> Option<ApiError>>,
    /// In a folder the theme editor made, the template write protects only
    /// the editor's own files (the experimental group's `template`).
    pub template_editor_files_only: bool,
    /// For a source file that is not there, this group's way to write it
    /// again (`missingSource`).
    pub missing_source: Option<fn(file: &str, cwd: &str) -> Option<Suggestion>>,
}

/// `THEME_WORDS`.
pub const THEME_WORDS: ThemeWords = ThemeWords { group: "theme", build: "build", explain: None, template_editor_files_only: false, missing_source: None };

/// The words of the group that ran a command: the experimental copies
/// register under `experimental theme`.
pub fn words_of(inv: &Invocation) -> &'static ThemeWords {
    if inv.name.starts_with("experimental theme ") {
        &crate::commands::experimental::theme::WORDS
    } else {
        &THEME_WORDS
    }
}

/// `/[.*+?^${}()|[\]\\]/g` escaped.
fn escape_regex(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if ".*+?^${}()|[]\\".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Every match of `re` in `text` replaced by `f` (String#replace with /g).
fn replace_all(text: &str, re: &regress::Regex, mut f: impl FnMut(&regress::Match, &str) -> String) -> String {
    let mut out = String::new();
    let mut last = 0;
    for m in re.find_iter(text) {
        out.push_str(&text[last..m.start()]);
        out.push_str(&f(&m, text));
        last = m.end();
    }
    out.push_str(&text[last..]);
    out
}

/// `inGroupWords(text, words)`: text as the group that ran the command words
/// it. Only a command the CLI wrote is reworded (one after the CLI's name,
/// or in backticks); an argument the person typed stays as typed.
pub fn in_group_words(text: &str, words: &ThemeWords, argv: &[String]) -> String {
    if words.group == THEME_WORDS.group {
        return text.to_string();
    }
    let mut typed: Vec<&String> = Vec::new();
    for a in argv {
        if (a.contains(char::is_whitespace) || a.contains('`')) && !typed.contains(&a) {
            typed.push(a);
        }
    }
    typed.sort_by(|a, b| b.encode_utf16().count().cmp(&a.encode_utf16().count()));
    let mut kept: Vec<String> = Vec::new();
    let mut masked = text.to_string();
    for arg in typed {
        let pattern = format!("(?<=\"|\\b(?:add|use|remove|eject|targets|template|build|compile) ){}(?=\"|`|\\s|$)", escape_regex(arg));
        let Ok(re) = regress::Regex::with_flags(&pattern, "u") else { continue };
        masked = replace_all(&masked, &re, |_, _| {
            kept.push(arg.clone());
            format!("\u{E000}{}\u{E001}", kept.len() - 1)
        });
    }
    let re = regress::Regex::with_flags(r"((?:\bastryx|@astryxdesign\/cli@[\w.-]+) |`)theme (add|use|remove|list|build|eject|template|targets)\b", "u").expect("pattern");
    let reworded = replace_all(&masked, &re, |m, t| {
        let lead = &t[m.group(1).unwrap()];
        let sub = &t[m.group(2).unwrap()];
        format!("{lead}{} {}", words.group, if sub == "build" { words.build } else { sub })
    });
    let back = regress::Regex::new("\u{E000}(\\d+)\u{E001}").expect("pattern");
    replace_all(&reworded, &back, |m, t| {
        let i: usize = t[m.group(1).unwrap()].parse().unwrap_or(0);
        kept.get(i).cloned().unwrap_or_default()
    })
}

/// `themeError(err, words, fallback)`: an API refusal as the group that ran
/// it words it, with `fallback` when it names no command.
pub fn theme_error(inv: &Invocation, out: &mut Out, err: ApiError, fallback: Vec<Suggestion>) -> CmdResult {
    let words = words_of(inv);
    let err = words.explain.and_then(|explain| explain(&err, inv)).unwrap_or(err);
    let local = |t: &str| in_group_words(t, words, &inv.argv);
    let given = if err.suggestions.is_empty() { fallback } else { err.suggestions };
    let suggestions = given
        .into_iter()
        .map(|s| Suggestion { name: local(&s.name), reason: s.reason.as_deref().map(|r| if r.is_empty() { r.to_string() } else { local(r) }) })
        .collect();
    let opts = if err.code.is_empty() { ErrorOpts::default() } else { ErrorOpts::code(&err.code) };
    out.cli_error(&local(&err.message), opts.suggestions(suggestions))
}

/// `themeCommand(words, sub, args, reason)`: a command of this CLI as this
/// project runs it, each argument quoted for the shell.
pub fn theme_command(inv: &Invocation, sub: &str, args: &[&str], reason: &str) -> Suggestion {
    let words = words_of(inv);
    let mut parts = vec![crate::cli::env::cli_invocation(&inv.cwd), words.group.to_string(), sub.to_string()];
    parts.extend(args.iter().map(|a| quote_command_argument(a)));
    Suggestion::new(parts.join(" "), reason)
}

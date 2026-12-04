//! `astryx experimental theme`: the experimental theme group, its `preview`
//! group, and the experimental copies of the theme commands. Port of
//! clients/cli/commands/experimental/theme.mjs (all but the `editor` group,
//! whose commands live beside these).

pub mod add_write;
pub mod compile;
pub mod context;
pub mod folders;
pub mod hashes;
pub mod lock;
pub mod next_config;
pub mod normal;
pub mod options;
pub mod pages;
pub mod preview;
pub mod preview_app;
pub mod preview_cmd;
pub mod project;
pub mod ranking;

use crate::cli::bases::{command_available, help_base};
use crate::cli::command::{CmdResult, ErrorOpts, Invocation, Out, Suggestion};
use crate::cli::program::{self, Node};
use crate::json::{Map, Value};
use crate::text::levenshtein::levenshtein_distance;

/// The words the experimental copies of the theme commands run with.
pub static WORDS: crate::commands::theme::words::ThemeWords = crate::commands::theme::words::ThemeWords {
    group: "experimental theme",
    build: "compile",
    explain: Some(compile::theme_refusal),
    template_editor_files_only: true,
    missing_source: Some(compile::missing_source),
    preflight: Some(compile::compile_problem),
    follow: Some(compile::follow_compile),
    hold: Some(compile::hold),
    extra_data: Some(compile::build_extra),
};

/// The group's command line start (`PREFIX`).
pub const PREFIX: &str = "astryx experimental theme";

/// `MOVED[group]?.[word]`: old and sibling names, and where each now is, by
/// group word. MOVED is a plain object, so a word such as `constructor`
/// finds the member it inherits from `Object.prototype`, shown as JS prints it.
fn moved(group: &str, word: &str) -> Option<String> {
    let table: &[(&str, &str)] = match group {
        "theme" => &[
            ("build", "compile"),
            ("set", "editor set"),
            ("undo", "editor undo"),
            ("show", "editor show"),
            ("new", "editor new"),
            ("how", "editor how"),
            ("explain", "editor how"),
            ("reset", "editor undo"),
            ("palette", "editor set"),
            ("help", "--help"),
        ],
        "editor" => &[("explain", "how"), ("reset", "undo"), ("help", "--help"), ("palette", "set")],
        "preview" => &[("help", "--help")],
        _ => return None,
    };
    crate::commands::upgrade::transforms::jsproto::lookup(table, word).map(|hit| hit.string())
}

/// The subcommands of a group its help base serves, in registration order.
fn available(node: &Node) -> Vec<&Node> {
    let base = help_base();
    node.commands.iter().filter(|c| command_available(c, base.as_ref())).collect()
}

/// `defineGroup(parent, doc)`'s action: bare, the group's help (its JSON
/// envelope under --json); with a word, the unknown-subcommand error, led by
/// where a moved name now is, then the nearest subcommands.
pub fn group(inv: &Invocation, out: &mut Out) -> CmdResult {
    let node = program::root().at(&inv.name).expect("group");
    let here = format!("{} {}", crate::cli::env::cli_invocation(&inv.cwd), inv.name);
    if let Some(first) = inv.all_args.first() {
        let word = first.to_lowercase();
        let group = node.name.as_str();
        let mut ranked: Vec<String> = available(node).iter().map(|c| c.name.clone()).collect();
        // A stable sort by distance alone keeps ties in registration order.
        ranked.sort_by_key(|name| levenshtein_distance(&word, name));
        let typo = ranked.first().filter(|top| normal::typo_of(&word, top)).cloned();
        let theme_here = || context::editor_themes_at(&crate::commands::template::fsutil::path_str(&inv.cwd)).contains(&word);
        let moved_to: Option<String> = moved(group, &word).or_else(|| {
            if typo.is_none() && group == "preview" && theme_here() {
                Some(format!("add --theme {word}"))
            } else {
                None
            }
        });
        let message = match &moved_to {
            Some(m) => format!("unknown subcommand '{} {first}'; it is {here} {m}", inv.name),
            None => format!("unknown subcommand '{} {first}'", inv.name),
        };
        let mut suggestions: Vec<Suggestion> = Vec::new();
        if let Some(m) = &moved_to {
            suggestions.push(Suggestion::new(format!("{here} {m}"), "do this instead"));
        }
        suggestions.extend(ranked.iter().map(|name| Suggestion::new(format!("{here} {name}"), "available subcommand")));
        return out.cli_error(&message, ErrorOpts::code("ERR_UNKNOWN_SUBCOMMAND").suggestions(suggestions));
    }
    if inv.json() {
        let commands: Vec<Value> = available(node)
            .iter()
            .map(|c| {
                let mut m = Map::new();
                m.insert("name".into(), Value::String(c.name.clone()));
                let summary = if c.summary.is_empty() { c.description.get(&program::doc_pm(&inv.cwd)).to_string() } else { c.summary.clone() };
                m.insert("summary".into(), Value::String(summary));
                Value::Object(m)
            })
            .collect();
        let mut data = Map::new();
        data.insert("command".into(), Value::String(inv.name.clone()));
        data.insert("commands".into(), Value::Array(commands));
        out.json_out("help", None, Value::Object(data), None);
        return Ok(());
    }
    crate::cli::parse::help_for(&inv.name, out, &inv.argv, &inv.cwd)
}

/// `cmd(line)`: the commands in a line, with the run prefix this project
/// uses; a line that already starts its commands so keeps them.
pub fn cmd(cwd: &std::path::Path, line: &str) -> String {
    let stem = format!("{} experimental theme", crate::cli::env::cli_invocation(cwd));
    line.split(stem.as_str()).map(|part| part.split(PREFIX).collect::<Vec<_>>().join(&stem)).collect::<Vec<_>>().join(&stem)
}

/// `escapeControls(text)`: C0 controls and DEL shown as `\u001b` escapes.
pub fn escape_controls(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let u = c as u32;
        if (u <= 0x08) || (0x0b..=0x1f).contains(&u) || u == 0x7f {
            out.push_str(&format!("\\u{u:04x}"));
        } else {
            out.push(c);
        }
    }
    out
}

/// `run`'s refusal: the CLI error envelope, echoed text escaped, every
/// suggested command started the way this project runs the CLI.
pub fn refuse(inv: &Invocation, out: &mut Out, message: &str, suggestions: Vec<Suggestion>, code: &str) -> CmdResult {
    let suggestions = suggestions.into_iter().map(|s| Suggestion { name: escape_controls(&cmd(&inv.cwd, &s.name)), reason: s.reason }).collect();
    let code = if code.is_empty() { "ERR_UNKNOWN" } else { code };
    out.cli_error(&escape_controls(message), ErrorOpts::code(code).suggestions(suggestions))
}

/// What the theme commands register with the parse-error shim.
pub mod hooks {
    use crate::cli::command::Suggestion;
    use crate::cli::program::Node;
    use std::path::Path;

    /// `setEditorThemeList(editorThemesAt)`.
    pub fn themes_here(cwd: &Path) -> Vec<String> {
        super::context::editor_themes_at(&cwd.to_string_lossy())
    }

    /// `setFreeArgument`: the word a command missing its one argument is
    /// offered, with why.
    pub fn free_argument(cwd: &Path, words: &str) -> Option<(String, String)> {
        match words {
            "experimental theme preview app" => Some((
                crate::discovery::package_manager::quote_command_argument(&super::folders::free_app_folder(&cwd.to_string_lossy())),
                "a folder for the new app, free here".to_string(),
            )),
            _ => crate::commands::experimental::theme_editor::free_argument(cwd, words),
        }
    }

    /// `setUnknownOptionReader(unknownThemeOption)`.
    pub fn unknown_option_reader(node: &Node, code: &str, argv: &[String], cwd: &Path) -> Option<(String, Vec<Suggestion>)> {
        let group = node.full_name.rsplit(' ').nth(1)?;
        if node.full_name.starts_with("experimental theme preview ") && group == "preview" {
            return super::options::preview_option_answer(node, code, argv, cwd);
        }
        crate::commands::experimental::theme_editor::unknown_option_reader(node, code, argv, cwd)
    }
}

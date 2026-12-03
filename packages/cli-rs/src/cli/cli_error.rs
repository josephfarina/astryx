//! Error answers the shell shares (clients/cli/lib/cli-error.mjs): the
//! unknown-subcommand suggestions and the theme groups' pointers into the
//! experimental theme commands.

use crate::cli::command::Suggestion;
use crate::cli::program::{self, Node};
use std::path::Path;

/// `unknownSubcommandSuggestions(here, word, names, elsewhere)`: the
/// group's subcommands as runs, closest to the word first.
pub fn unknown_subcommand_suggestions(here: &str, word: &str, names: &[String], elsewhere: Vec<Suggestion>) -> Vec<Suggestion> {
    let typed = word.to_lowercase();
    let mut ranked = names.to_vec();
    ranked.sort_by(|a, b| {
        let da = crate::text::levenshtein::levenshtein_distance(&typed, a);
        let db = crate::text::levenshtein::levenshtein_distance(&typed, b);
        da.cmp(&db).then_with(|| crate::cli::collate::compare_text(a, b))
    });
    let mut out = elsewhere;
    out.extend(ranked.into_iter().map(|name| Suggestion::new(format!("{here} {name}"), "available subcommand")));
    out
}

/// The experimental theme groups `theme <word>` may mean (the editor and
/// preview docs' names).
const EXPERIMENTAL_THEME_GROUPS: [&str; 2] = ["experimental theme editor", "experimental theme preview"];

/// `experimentalThemePointer(invocation, word)`.
pub fn experimental_theme_pointer(invocation: &str, word: &str) -> Vec<Suggestion> {
    EXPERIMENTAL_THEME_GROUPS
        .iter()
        .find(|name| name.rsplit(' ').next() == Some(word))
        .map(|command| vec![Suggestion::new(format!("{invocation} {command}"), format!("{word} is in the experimental theme commands"))])
        .unwrap_or_default()
}

/// `experimentalSubcommandPointer(invocation, word, experimental)`.
pub fn experimental_subcommand_pointer(invocation: &str, word: &str, experimental: Option<&Node>) -> Vec<Suggestion> {
    let theme = experimental.and_then(|e| e.commands.iter().find(|c| c.name == "theme"));
    if theme.map(|t| t.commands.iter().any(|c| c.name == word)).unwrap_or(false) {
        vec![Suggestion::new(format!("{invocation} experimental theme {word}"), format!("{word} is a theme subcommand"))]
    } else {
        Vec::new()
    }
}

/// `themeGroupUnknownSubcommand(group, word, names, loaded)`: the message
/// and suggestions for a theme group given a word it does not have.
pub fn theme_group_unknown_subcommand(cwd: &Path, group: &str, word: &str, names: &[String]) -> (String, Vec<Suggestion>) {
    let invocation = crate::cli::env::cli_invocation(cwd);
    let moved = if group == "theme" {
        experimental_theme_pointer(&invocation, word)
    } else {
        experimental_subcommand_pointer(&invocation, word, program::root().at(group))
    };
    let message = match moved.first() {
        Some(m) => format!("unknown subcommand '{group} {word}'; it is {}", m.name),
        None => format!("unknown subcommand '{group} {word}'"),
    };
    (message, unknown_subcommand_suggestions(&format!("{invocation} {group}"), word, names, moved))
}

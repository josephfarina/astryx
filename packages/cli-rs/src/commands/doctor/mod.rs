//! `astryx doctor`: project and computer health checks, `--built`, and the
//! `doctor integration` leaves. Port of `clients/cli/commands/doctor.mjs` and
//! `api/doctor/`.

pub mod built;
pub mod button_actions;
pub mod button_scan;
pub mod ts_paths;
pub mod core_props;
pub mod core_augmentation;
pub mod core_styles;
pub mod fonts;
pub mod icons;
pub mod source_files;
pub mod checks;
pub mod skill_places;
pub mod docs_checks;
pub mod env;
pub mod integration;
pub mod project;
pub mod themes;
pub mod themes_app;
pub mod css;
pub mod ts;
pub mod support;
pub mod jsonerr;
pub mod util;

use crate::cli::format::{records_inline, section, text, Block, Field, Fields, InlineOpts};
use crate::json::{Map, Value};

/// One diagnostic result. Field order is the JSON key order.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub id: String,
    pub label: String,
    pub status: Status,
    /// A short form text prints in place of the message; JSON keeps both.
    pub brief: Option<String>,
    pub message: String,
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pass,
    Warn,
    Fail,
    Info,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Pass => "pass",
            Status::Warn => "warn",
            Status::Fail => "fail",
            Status::Info => "info",
        }
    }
}

impl Check {
    pub fn new(id: &str, label: &str, status: Status, message: impl Into<String>) -> Check {
        Check { id: id.into(), label: label.into(), status, brief: None, message: message.into(), fix: None }
    }
    pub fn fix(mut self, fix: impl Into<String>) -> Check {
        self.fix = Some(fix.into());
        self
    }
    pub fn fix_opt(mut self, fix: Option<String>) -> Check {
        self.fix = fix;
        self
    }
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), Value::String(self.id.clone()));
        m.insert("label".into(), Value::String(self.label.clone()));
        m.insert("status".into(), Value::String(self.status.as_str().into()));
        if let Some(b) = &self.brief {
            m.insert("brief".into(), Value::String(b.clone()));
        }
        m.insert("message".into(), Value::String(self.message.clone()));
        if let Some(f) = &self.fix {
            m.insert("fix".into(), Value::String(f.clone()));
        }
        Value::Object(m)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub pass: usize,
    pub warn: usize,
    pub fail: usize,
    pub info: usize,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub checks: Vec<Check>,
    pub summary: Summary,
}

impl Report {
    pub fn from_checks(checks: Vec<Check>) -> Report {
        let mut summary = Summary::default();
        for c in &checks {
            match c.status {
                Status::Pass => summary.pass += 1,
                Status::Warn => summary.warn += 1,
                Status::Fail => summary.fail += 1,
                Status::Info => summary.info += 1,
            }
        }
        Report { checks, summary }
    }

    /// `data` of the `doctor` JSON envelope.
    pub fn to_json(&self) -> Value {
        let mut s = Map::new();
        s.insert("pass".into(), Value::from(self.summary.pass as u64));
        s.insert("warn".into(), Value::from(self.summary.warn as u64));
        s.insert("fail".into(), Value::from(self.summary.fail as u64));
        s.insert("info".into(), Value::from(self.summary.info as u64));
        let mut m = Map::new();
        m.insert("checks".into(), Value::Array(self.checks.iter().map(Check::to_json).collect()));
        m.insert("summary".into(), Value::Object(s));
        Value::Object(m)
    }

    /// The blocks `printHuman` emits: one check per line, status first, the
    /// legend naming each field by its JSON key.
    pub fn to_blocks(&self) -> Vec<Block> {
        let Summary { pass, warn, fail, info } = self.summary;
        let closing = if fail > 0 {
            "Some checks failed. Address the items marked [fail] above."
        } else if warn > 0 {
            "No failures \u{2014} but review the [warn] warnings above when you can."
        } else {
            "All checks passed. Your Astryx setup looks healthy."
        };
        let briefed = self.checks.iter().any(|c| c.brief.is_some());
        let legend = format!(
            "Each check: status, id, label, {}, fix",
            if briefed { "message (or brief)" } else { "message" }
        );
        let recs: Vec<Fields> = self
            .checks
            .iter()
            .map(|c| {
                vec![
                    ("status".to_string(), Field::from(status_token(c.status.as_str()).to_string())),
                    ("id".to_string(), Field::from(c.id.clone())),
                    ("label".to_string(), Field::from(c.label.clone())),
                    ("message".to_string(), Field::from(c.brief.clone().unwrap_or_else(|| c.message.clone()))),
                    ("fix".to_string(), Field::from(c.fix.as_ref().map(|f| format!("fix: {f}")))),
                ]
            })
            .collect();
        vec![
            section("astryx doctor", Some(&legend)),
            records_inline(&recs, &InlineOpts::default()),
            section("summary", Some(&format!("pass: {pass}, warn: {warn}, fail: {fail}, info: {info}"))),
            text(closing),
        ]
    }
}

/// `[ok]`, `[warn]`, `[fail]`, `[info]`, else the status itself.
pub fn status_token(status: &str) -> &str {
    match status {
        "pass" => "[ok]",
        "warn" | "warning" => "[warn]",
        "fail" | "error" => "[fail]",
        "info" => "[info]",
        other => other,
    }
}

use crate::cli::command::{CmdResult, ErrorOpts, Invocation, Out, Suggestion};

fn unknown_word(inv: &Invocation) -> Option<String> {
    temp_operands(inv).0.into_iter().next()
}

/// The operands after `doctor`, and `--built`.
fn temp_operands(inv: &Invocation) -> (Vec<String>, Option<String>) {
    let ops = inv.extra_args.iter().filter(|a| !a.starts_with('-')).cloned().collect();
    (ops, inv.opt_str("built").map(String::from))
}

fn unknown_subcommand(out: &mut Out, label: &str, word: &str, children: &[&str]) -> CmdResult {
    out.cli_error(
        &format!("unknown subcommand '{label} {word}'"),
        ErrorOpts::code("ERR_UNKNOWN_SUBCOMMAND")
            .suggestions(children.iter().map(|c| Suggestion::new(*c, "available subcommand")).collect()),
    )
}

/// `builtTargetOf(cwd, paths)`: the path `doctor --built` checks for paths
/// given as words, or None when they are not paths it can check.
fn built_target_of(cwd: &str, paths: &[String]) -> Option<String> {
    use crate::discovery::nodepath as np;
    let resolved: Vec<String> = paths.iter().map(|p| np::resolve(&[cwd, p])).collect();
    if resolved.is_empty() || !resolved.iter().all(|p| np::exists(p)) {
        return None;
    }
    if paths.len() == 1 {
        return Some(paths[0].clone());
    }
    let root = np::resolve1(cwd);
    let inside = |folder: &str, p: &str| p == folder || p.starts_with(&if folder.ends_with('/') { folder.to_string() } else { format!("{folder}/") });
    let folders: Vec<String> = resolved.iter().map(|p| if np::is_dir(p) { p.clone() } else { np::dirname(p) }).collect();
    if !folders.iter().all(|f| inside(&root, f)) {
        return None;
    }
    let mut shared = folders[0].clone();
    while shared != root && !folders.iter().all(|f| inside(&shared, f)) {
        shared = np::dirname(&shared);
    }
    let rel = np::relative(&root, &shared);
    Some(if rel.is_empty() { ".".into() } else { rel })
}

/// `pathWords(built, paths, target)`: paths are checked with `--built`.
fn path_words(out: &mut Out, built: Option<&str>, paths: &[String], target: &str) -> CmdResult {
    let run = format!("astryx doctor --built {}", crate::discovery::package_manager::quote_command_argument(target));
    if built.is_none() && paths.len() == 1 {
        return out.cli_error(
            &format!("doctor takes no path: {} is checked with --built", paths[0]),
            ErrorOpts::code("ERR_UNKNOWN_SUBCOMMAND").suggestions(vec![Suggestion::new(&run, "check that path")]),
        );
    }
    out.cli_error(
        &format!("--built takes one path, and doctor was given {}: {}", paths.len(), paths.join(", ")),
        ErrorOpts::code("ERR_UNKNOWN_SUBCOMMAND").suggestions(vec![Suggestion::new(&run, "the folder that holds them all")]),
    )
}

/// `astryx doctor`.
pub fn run(inv: &Invocation, out: &mut Out) -> CmdResult {
    if let Some(word) = unknown_word(inv) {
        // Paths, not a subcommand: `doctor .` or `doctor --built a b`.
        let (words, built) = temp_operands(inv);
        let paths: Vec<String> = built.iter().cloned().chain(words).collect();
        if let Some(target) = built_target_of(&inv.cwd.to_string_lossy(), &paths) {
            return path_words(out, built.as_deref(), &paths, &target);
        }
        return unknown_subcommand(out, "doctor", &word, &["integration"]);
    }
    let built = temp_operands(inv).1;
    let report = checks::run_checks(&inv.cwd, built.as_deref());
    if inv.json() {
        out.json_out("doctor", None, report.to_json(), None);
    } else {
        out.emit(&report.to_blocks());
    }
    if report.summary.fail > 0 {
        out.exit_code = 1;
    }
    Ok(())
}

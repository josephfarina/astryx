//! `astryx init`: port of clients/cli/commands/init.mjs and api/init (the
//! dispatcher, init.mjs; the leaves are run.rs, remove.rs and user.rs).

pub mod agent_docs;
pub mod places;
pub mod remove;
pub mod run;
pub mod shared;
pub mod user;

use crate::cli::command::{CmdResult, ErrorOpts, Invocation, OptValue, Out};
use crate::json::{Map, Value};
use places::Place;

pub struct ApiErr {
    pub message: String,
    pub code: &'static str,
}

pub fn api_err(message: String, code: &'static str) -> ApiErr {
    ApiErr { message, code }
}

/// The shared `logger`: silent under --json; log -> stdout, warn/error -> stderr.
pub struct Logger<'o> {
    out: &'o mut Out,
    silent: bool,
}

impl Logger<'_> {
    pub fn log(&mut self, s: &str) {
        if !self.silent {
            self.out.println(s);
        }
    }
    pub fn warn(&mut self, s: &str) {
        if !self.silent {
            self.out.eprintln(s);
        }
    }
    /// Lines a helper printed through `humanLog`/`humanWarn`.
    pub fn flush(&mut self, lines: agent_docs::Log) {
        for (err, l) in lines {
            if err {
                self.out.warn(&l);
            } else {
                self.out.log(&l);
            }
        }
    }
}

/// `InitOptions`.
pub struct Opts {
    pub features: Option<String>,
    pub all: bool,
    pub remove: bool,
    pub remove_agents: bool,
    pub once: bool,
    pub user: bool,
    pub to: Option<Vec<String>>,
    pub agent: Option<String>,
    pub agent_docs_path: Option<Vec<String>>,
}

pub fn truthy(s: &Option<String>) -> bool {
    s.as_deref().map(|x| !x.is_empty()).unwrap_or(false)
}

pub fn run(inv: &Invocation, out: &mut Out) -> CmdResult {
    let list = |key: &str| match inv.opt(key) {
        Some(OptValue::List(v)) => Some(v.clone()),
        Some(OptValue::Str(s)) => Some(vec![s.clone()]),
        _ => None,
    };
    let opts = Opts {
        features: inv.opt_str("features").map(String::from),
        all: inv.flag("all"),
        remove: inv.flag("remove"),
        remove_agents: inv.flag("removeAgents"),
        once: inv.flag("once"),
        user: inv.flag("user"),
        to: list("to"),
        agent: inv.opt_str("agent").map(String::from),
        agent_docs_path: list("agentDocsPath"),
    };
    let json = inv.json();
    let cwd = inv.cwd.to_string_lossy().into_owned();
    let cli_root = inv.cli_root.to_string_lossy().into_owned();
    let res = {
        let mut lg = Logger { out: &mut *out, silent: json };
        init(&opts, &cwd, &cli_root, &mut lg)
    };
    let receipt = match res {
        Ok(r) => r,
        Err(e) => return out.cli_error(&e.message, ErrorOpts::code(e.code)),
    };
    if json {
        out.json_out_response(&receipt);
    }
    let soft = receipt.get("type").and_then(|t| t.as_str()) == Some("init.run")
        && receipt["data"]["docsError"].get("kind").and_then(|k| k.as_str()) == Some("path-safety");
    if soft {
        out.exit_code = 1;
    }
    Ok(())
}

pub fn envelope(kind: &str, data: Value) -> Value {
    let mut m = Map::new();
    m.insert("type".into(), Value::String(kind.into()));
    m.insert("data".into(), data);
    Value::Object(m)
}

/// The `init.user` receipt, its lines logged.
pub fn user_leaf(remove: bool, lg: &mut Logger) -> Value {
    let (log, data) = user::user(remove);
    for (err, l) in log {
        if err {
            lg.warn(&l);
        } else {
            lg.log(&l);
        }
    }
    data
}

fn named(list: &[(bool, &'static str)]) -> Vec<&'static str> {
    list.iter().filter(|(on, _)| *on).map(|(_, n)| *n).collect()
}

/// `init(options, {cwd})`.
fn init(o: &Opts, cwd: &str, cli_root: &str, lg: &mut Logger) -> Result<Value, ApiErr> {
    if o.to.is_some() {
        return init_to(o, cwd, cli_root, lg);
    }
    if o.user {
        let refused = named(&[(truthy(&o.features), "--features"), (o.all, "--all"), (o.agent_docs_path.is_some(), "--agent-docs-path"), (truthy(&o.agent), "--agent")]);
        if !refused.is_empty() {
            return Err(api_err(
                format!("`--user` cannot be combined with {}: it writes one skill file for every agent on the computer, linked into the folders agents read, with no features, agents, or path to choose.", refused.join(", ")),
                "ERR_INVALID_ARGUMENT",
            ));
        }
        if o.once {
            return Err(api_err(
                "`--once` cannot be combined with `--user`: the computer-level skill is kept current by the CLI installed for the computer, so it is never a one-off copy.".into(),
                "ERR_INVALID_ARGUMENT",
            ));
        }
        let data = user_leaf(o.remove_agents || o.remove, lg);
        return Ok(envelope("init.user", data));
    }
    if o.remove_agents || o.remove {
        let flag = if o.remove { "--remove" } else { "--remove-agents" };
        let ignored = named(&[(truthy(&o.features), "--features"), (o.all, "--all"), (truthy(&o.agent), "--agent"), (o.agent_docs_path.is_some(), "--agent-docs-path"), (o.once, "--once")]);
        if !ignored.is_empty() {
            return Err(api_err(
                format!("`{flag}` cannot be combined with {}: it removes the Astryx skill and the managed block from the saved places, and takes no install options.", ignored.join(", ")),
                "ERR_INVALID_ARGUMENT",
            ));
        }
        return remove::remove(cwd, None, None, lg);
    }
    if o.once {
        return Err(api_err(
            "`--once` needs `--to`: it writes a copy to the places `--to` names and saves none of them.".into(),
            "ERR_INVALID_ARGUMENT",
        ));
    }
    run::run(o, cwd, cli_root, None, lg)
}

/// `initTo(options, cwd)`.
fn init_to(o: &Opts, cwd: &str, cli_root: &str, lg: &mut Logger) -> Result<Value, ApiErr> {
    if o.user {
        return Err(api_err("`--to` cannot be combined with `--user`: `--to user` is the computer-level skill.".into(), "ERR_INVALID_ARGUMENT"));
    }
    let removing = o.remove || o.remove_agents;
    let project_root = agent_docs::resolve_agent_docs_root(cwd);
    let places = places::parse_places(&places::place_names(o.to.as_deref().unwrap_or(&[])), cwd, project_root.as_deref(), &user::homedir())
        .map_err(|m| api_err(m, "ERR_INVALID_ARGUMENT"))?;
    if removing {
        return remove_from(o, places, cwd, project_root, lg);
    }
    if o.once && places.iter().any(|p| p.is_user()) {
        return Err(api_err(
            "`--once` cannot be combined with `--to user`: the computer-level skill is kept current by the CLI installed for the computer, so it is never a one-off copy.".into(),
            "ERR_INVALID_ARGUMENT",
        ));
    }
    if places.len() == 1 && places[0].is_user() {
        let refused = named(&[(truthy(&o.features), "--features"), (o.all, "--all"), (o.agent_docs_path.is_some(), "--agent-docs-path"), (truthy(&o.agent), "--agent")]);
        if !refused.is_empty() {
            return Err(api_err(
                format!("`--to user` cannot be combined with {}: it writes one skill file for every agent on the computer, linked into the folders agents read, with no features, agents, or path to choose.", refused.join(", ")),
                "ERR_INVALID_ARGUMENT",
            ));
        }
        let data = user_leaf(false, lg);
        return Ok(envelope("init.user", data));
    }
    let features = run::parse_features(o)?.unwrap_or_else(|| vec!["agents".into()]);
    if !features.iter().any(|f| f == "agents") {
        return Err(api_err(
            "`--to` says where the agent docs go, and `--features` leaves out agents: add agents to `--features`, or leave `--to` out.".into(),
            "ERR_INVALID_ARGUMENT",
        ));
    }
    if o.once {
        let mut saved: Vec<String> = match &project_root {
            Some(r) => places::read_project_places(r).iter().map(places::saved_name).collect(),
            None => vec![],
        };
        saved.extend(crate::discovery::env_misc::computer_skill_folders(None));
        let kept: Vec<String> = places.iter().filter(|p| p.is_agents_md() || saved.contains(&places::saved_name(p))).map(places::saved_name).collect();
        if !kept.is_empty() {
            return Err(api_err(
                format!(
                    "`--once` writes a copy nothing keeps current, and {} {} kept current (the AGENTS.md block, or a saved place): name another folder, or leave `--once` out.",
                    kept.join(", "),
                    if kept.len() == 1 { "is" } else { "are" }
                ),
                "ERR_INVALID_ARGUMENT",
            ));
        }
    }
    let previous = match &project_root {
        Some(r) if !o.once => Some(places::read_project_places(r)),
        _ => None,
    };
    let given = run::InitPlaces { places, project_root, previous, once: o.once, named: true, home_refusal: None };
    run::run(o, cwd, cli_root, Some(given), lg)
}

/// `removeFrom(options, places, cwd, projectRoot)`.
fn remove_from(o: &Opts, places: Vec<Place>, cwd: &str, project_root: Option<String>, lg: &mut Logger) -> Result<Value, ApiErr> {
    let flag = if o.remove { "--remove" } else { "--remove-agents" };
    let ignored = named(&[(truthy(&o.features), "--features"), (o.all, "--all"), (truthy(&o.agent), "--agent"), (o.agent_docs_path.is_some(), "--agent-docs-path"), (o.once, "--once")]);
    if !ignored.is_empty() {
        return Err(api_err(
            format!("`{flag}` cannot be combined with {}: it removes the skill from the places `--to` names and ignores install options.", ignored.join(", ")),
            "ERR_INVALID_ARGUMENT",
        ));
    }
    if places.len() == 1 && places[0].is_user() {
        let data = user_leaf(true, lg);
        return Ok(envelope("init.user", data));
    }
    remove::remove(cwd, Some(places), Some(project_root), lg)
}

/// `skillReceiptRow(place, row, shown, editedHint, cwd)`: the receipt entry
/// and its line, or None for a file that was not there.
pub fn skill_receipt_row(place: &Place, row: &places::FileRow, shown: &dyn Fn(&str) -> String, edited_hint: &str, cwd: &str) -> Option<(Value, String)> {
    if row.action == "absent" {
        return None;
    }
    let path = shown(&row.file);
    let mut m = Map::new();
    m.insert("path".into(), Value::String(path.clone()));
    m.insert("place".into(), Value::String(places::saved_name(place)));
    m.insert("action".into(), Value::String(row.action.into()));
    if let Some(s) = &row.skill {
        m.insert("skill".into(), Value::String(s.clone()));
    }
    if let Some(r) = row.reason {
        m.insert("reason".into(), Value::String(r.into()));
    }
    let line = match row.action {
        "kept" => format!("[skip] Astryx skill: {path} {}", places::kept_text(row.reason, edited_hint, cwd)),
        "unchanged" => format!("[ok] Astryx skill: {path} already current, nothing changed"),
        a => format!("[ok] Astryx skill: {path} {a}"),
    };
    Some((Value::Object(m), line))
}

/// An error a skill-file write or removal threw, as the CLI reports it.
pub fn write_err(e: places::WriteError) -> ApiErr {
    api_err(e.message, "ERR_UNKNOWN")
}

//! init.run leaf (api/init/run/run.mjs): the default, `--features` and
//! `--all` install path. It writes the Astryx skill to each place (the
//! AGENTS.md block, the project skills folders, folders, the computer-level
//! skill), points at the theme and page-building workflows, and prints the
//! getting-started steps.

use super::agent_docs::{self, DocsError};
use super::places::{self, FileRow, Place, Scope};
use super::{api_err, envelope, skill_receipt_row, truthy, write_err, ApiErr, Logger, Opts};
use crate::commands::swizzle::jspath as p;
use crate::json::{Map, Value};

pub const VALID_FEATURES: &[&str] = &["agents", "theme", "template"];
const VALID_AGENTS: &[&str] = &["claude", "cursor", "codex", "hermes", "muse", "all"];

/// `STARTER_THEME` (foundation/discovery/theme-discovery.mjs).
const STARTER_THEME_SLUG: &str = "neutral";
const STARTER_THEME_PACKAGE: &str = "@astryxdesign/theme-neutral";

/// The places one run writes (`InitPlaces`).
#[derive(Clone)]
pub struct InitPlaces {
    pub places: Vec<Place>,
    pub project_root: Option<String>,
    pub previous: Option<Vec<Place>>,
    pub once: bool,
    pub named: bool,
    pub home_refusal: Option<String>,
}

/// `InitRunData`.
struct RunData {
    mode: &'static str,
    features: Vec<String>,
    docs_written: Vec<String>,
    docs_changes: Vec<(String, &'static str, Option<String>, Option<String>)>,
    agent_docs_status: Option<&'static str>,
    docs_error: Option<(String, Option<String>)>,
    theme: bool,
    theme_template: Option<&'static str>,
    theme_template_path: Option<String>,
    template: Option<&'static str>,
    next_steps: bool,
    to: Vec<String>,
    once: bool,
    skills: Vec<Value>,
    user: Value,
}

fn opt_str(v: &Option<String>) -> Value {
    v.clone().map(Value::String).unwrap_or(Value::Null)
}

impl RunData {
    fn new(mode: &'static str, features: Vec<String>, next_steps: bool) -> RunData {
        RunData {
            mode,
            features,
            docs_written: vec![],
            docs_changes: vec![],
            agent_docs_status: None,
            docs_error: None,
            theme: false,
            theme_template: None,
            theme_template_path: None,
            template: None,
            next_steps,
            to: vec![],
            once: false,
            skills: vec![],
            user: Value::Null,
        }
    }

    fn to_json(&self) -> Value {
        let strs = |v: &[String]| Value::Array(v.iter().cloned().map(Value::String).collect());
        let st = |v: Option<&'static str>| v.map(|x| Value::String(x.into())).unwrap_or(Value::Null);
        let mut m = Map::new();
        m.insert("mode".into(), Value::String(self.mode.into()));
        m.insert("features".into(), strs(&self.features));
        m.insert("docsWritten".into(), strs(&self.docs_written));
        m.insert(
            "docsChanges".into(),
            Value::Array(
                self.docs_changes
                    .iter()
                    .map(|(path, change, from, to)| {
                        let mut c = Map::new();
                        c.insert("path".into(), Value::String(path.clone()));
                        c.insert("change".into(), Value::String((*change).into()));
                        c.insert("from".into(), opt_str(from));
                        c.insert("to".into(), opt_str(to));
                        Value::Object(c)
                    })
                    .collect(),
            ),
        );
        m.insert("agentDocsStatus".into(), st(self.agent_docs_status));
        m.insert(
            "docsError".into(),
            match &self.docs_error {
                None => Value::Null,
                Some((kind, msg)) => {
                    let mut e = Map::new();
                    e.insert("kind".into(), Value::String(kind.clone()));
                    if let Some(msg) = msg {
                        e.insert("message".into(), Value::String(msg.clone()));
                    }
                    Value::Object(e)
                }
            },
        );
        m.insert("theme".into(), Value::Bool(self.theme));
        m.insert("themeTemplate".into(), st(self.theme_template));
        m.insert("themeTemplatePath".into(), opt_str(&self.theme_template_path));
        m.insert("template".into(), st(self.template));
        m.insert("templatePath".into(), Value::Null);
        m.insert("nextSteps".into(), Value::Bool(self.next_steps));
        m.insert("to".into(), strs(&self.to));
        m.insert("once".into(), Value::Bool(self.once));
        m.insert("skills".into(), Value::Array(self.skills.clone()));
        m.insert("user".into(), self.user.clone());
        Value::Object(m)
    }
}

/// `getNextSteps(invocation, cwd)`.
pub fn get_next_steps(inv: &str, cwd: &str) -> Vec<String> {
    let (line, note) = crate::discovery::install_step::install_step_for(&[STARTER_THEME_PACKAGE.to_string()], cwd);
    let mut v = vec![
        String::new(),
        "  Next steps:".into(),
        "    1. Ensure the @stylexjs/stylex peer dependency is met".into(),
        format!("       (run `{inv} doctor` to verify)"),
        "    2. Import base styles: import '@astryxdesign/core/reset.css'".into(),
        "       and import '@astryxdesign/core/astryx.css'".into(),
        "    3. Import components: import { Button } from '@astryxdesign/core/Button'".into(),
        "    4. Add and wire a theme:".into(),
        format!("       {line}"),
    ];
    if let Some(n) = note {
        v.push(format!("       ({n})"));
    }
    v.extend([
        format!("       {inv} theme add {STARTER_THEME_SLUG}"),
        "       import { Theme } from '@astryxdesign/core/theme'".into(),
        "       import { themes, defaultThemeSlug } from './astryx-themes'".into(),
        "       <Theme theme={themes[defaultThemeSlug]}>...</Theme>".into(),
        format!("       Extend an imported theme to customize it. Run `{inv} theme eject <slug>` only to fork source."),
        format!("       To make or change a theme: the experimental theme editor, `{inv} experimental theme editor new <name> --like neutral` (then editor set / editor how)."),
        format!("    5. {inv} --help for all commands"),
        String::new(),
    ]);
    v
}

/// `getWorkflowSteps(invocation)`.
pub fn get_workflow_steps(inv: &str) -> Vec<String> {
    vec![
        String::new(),
        "  Astryx is already set up here. To build UI:".into(),
        format!("    {inv} build \"<what you're building>\"   the template to start a page from"),
        format!("    {inv} search <query>                    find components, docs, and templates"),
        format!("  Setting up a new app instead: {inv} docs getting-started"),
        String::new(),
    ]
}

fn same_folder(a: &str, b: &str) -> bool {
    let real = |x: &str| p::realpath(x).unwrap_or_else(|| p::resolve1(x));
    real(a) == real(b)
}

/// `changeLine(change)`.
fn change_line(shown: &str, change: &str, from: &Option<String>, to: &Option<String>) -> String {
    let version = to.as_ref().map(|t| format!(" (Astryx {t})")).unwrap_or_default();
    match change {
        "removed" => format!("{shown}: Astryx block removed, another agent file holds it"),
        "created" => format!("{shown} created{version}"),
        "unchanged" => format!("{shown} already current{version}, nothing changed"),
        _ => match (from, to) {
            (Some(f), Some(t)) if f != t => format!("{shown} updated (Astryx {f} -> {t})"),
            _ => format!("{shown} updated{version}"),
        },
    }
}

fn to_strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// `applyAgents(cwd, options, invocation, data)`.
fn apply_agents(cwd: &str, cli_root: &str, o: &Opts, invocation: &str, data: &mut RunData, lg: &mut Logger) {
    let paths = o.agent_docs_path.clone();
    let root = agent_docs::agent_docs_target_dir(cwd);
    let target = if paths.is_some() { cwd.to_string() } else { root.clone() };
    let mut skipped = Vec::new();
    let result = (|| -> Result<Vec<String>, DocsError> {
        if paths.is_none() {
            agent_docs::assert_agent_docs_target(&target)?;
        }
        let block = agent_docs::render_agent_docs_block(&root, cli_root).map_err(DocsError::Other)?;
        let before = agent_docs::read_agent_doc_texts(&target, paths.as_deref().unwrap_or(&to_strings(agent_docs::AGENT_DOC_PATHS)));
        let preset = match (&paths, o.agent.as_deref().filter(|a| !a.is_empty())) {
            (None, Some(a)) => {
                let (inject, create) = agent_docs::resolve_agent_paths(&root, a);
                Some([inject, create].concat())
            }
            _ => None,
        };
        let version = agent_docs::get_xds_version(crate::commands::init::shared::find_core_dir(if paths.is_some() { &target } else { &root }).as_deref(), cli_root).map_err(DocsError::Other)?;
        data.agent_docs_status = Some(
            agent_docs::inspect_agent_docs_in(if paths.is_some() { &target } else { &root }, &version, Some(&block), paths.as_deref().or(preset.as_deref())).status,
        );
        let files = agent_docs::install_agent_docs(
            &target,
            &agent_docs::InstallOptions {
                agent: o.agent.as_deref(),
                paths: paths.clone(),
                only_replace: false,
                rendered_block: block,
                refuse_escapes: same_folder(&target, cwd),
            },
            &mut skipped,
        )?;
        let written: Vec<String> = if p::resolve1(&target) == p::resolve1(cwd) {
            files.clone()
        } else {
            files.iter().map(|r| p::relative(cwd, &p::join2(&target, r))).collect()
        };
        data.docs_written = written.clone();
        let after = agent_docs::read_agent_doc_texts(&target, &files);
        let text_of = |list: &[(String, Option<String>)], rel: &str| list.iter().find(|(r, _)| r == rel).and_then(|(_, t)| t.clone());
        for (i, rel) in files.iter().enumerate() {
            let b = text_of(&before, rel);
            let a = text_of(&after, rel);
            let (change, from, to) = agent_docs::agent_doc_change(b.as_deref(), a.as_deref());
            data.docs_changes.push((p::relative(&root, &p::join2(&target, rel)), change, from.clone(), to.clone()));
            lg.log(&format!("[ok] AI agent docs: {}", change_line(&written[i], change, &from, &to)));
        }
        Ok(files)
    })();
    match result {
        Ok(_) => {
            if !skipped.is_empty() {
                let list: Vec<String> = skipped.iter().map(|(r, why)| format!("{r} ({why})")).collect();
                let message = format!(
                    "Left as {}: {}. To have init write the Astryx block there, make it a regular file inside the project, or copy the block from AGENTS.md by hand.",
                    if skipped.len() == 1 { "it is" } else { "they are" },
                    list.join("; ")
                );
                lg.warn(&format!("Note: {message}"));
                data.docs_error = Some(("install-failed".into(), Some(message)));
            }
        }
        Err(e) => {
            data.agent_docs_status = None;
            match e {
                DocsError::PathSafety(e) => {
                    lg.warn(&format!("Error: {}", e.message));
                    data.docs_error = Some(("path-safety".into(), Some(e.message)));
                }
                DocsError::Home(m) => {
                    lg.warn(&format!("Note: {m}"));
                    data.docs_error = Some(("install-failed".into(), Some(m)));
                }
                DocsError::Other(_) => {
                    lg.warn(&format!("Could not install agent docs. Try again with `{invocation} init --features agents`."));
                    data.docs_error = Some(("install-failed".into(), None));
                }
            }
        }
    }
}

/// `placesFor(cwd, given)`.
fn places_for(cwd: &str, given: Option<InitPlaces>) -> InitPlaces {
    if let Some(g) = given {
        return g;
    }
    let project_root = agent_docs::resolve_agent_docs_root(cwd);
    let places = match &project_root {
        Some(r) => places::read_project_places(r),
        None => vec![Place::agents_md()],
    };
    InitPlaces { places, project_root, previous: None, once: false, named: false, home_refusal: None }
}

/// `assertPlaceWithin(place, projectRoot)`.
pub fn assert_place_within(place: &Place, project_root: &str) -> Result<(), ApiErr> {
    match places::skill_place_escape(place, project_root) {
        Some(m) => Err(api_err(m, "ERR_PATH_TRAVERSAL")),
        None => Ok(()),
    }
}

/// `saveProjectPlaces(projectRoot, places, {check})`.
pub fn save_project_places(project_root: &str, places: &[Place], check: bool) -> Result<(), ApiErr> {
    let value = places::project_places_value(places);
    let written = crate::discovery::config_writer::set_config_values(project_root, &[("skills.to".to_string(), value)], check).map_err(|e| {
        let code = match e.code.as_deref() {
            Some("ERR_CODEMOD_PROTECTED") => "ERR_CODEMOD_PROTECTED",
            Some("ERR_CODEMOD_PROTECTION_SOURCE") => "ERR_CODEMOD_PROTECTION_SOURCE",
            _ => "ERR_WRITE_FAILED",
        };
        api_err(e.message, code)
    })?;
    if !check && written.changed {
        let left = p::read_to_string(&written.file).unwrap_or_default();
        let empty = regress::Regex::with_flags(r"^export default \{\};?\s*$", "u").unwrap();
        if empty.find(&left).is_some() {
            let _ = std::fs::remove_file(&written.file);
        }
    }
    Ok(())
}

type Record<'a> = dyn FnMut(&Place, Vec<FileRow>, &mut RunData, &mut Logger) + 'a;

/// `applyPlaces(cwd, options, invocation, data, given)`.
fn apply_places(cwd: &str, cli_root: &str, o: &Opts, invocation: &str, data: &mut RunData, given: &InitPlaces, lg: &mut Logger) -> Result<(), ApiErr> {
    let places = &given.places;
    let project_root = given.project_root.clone();
    let previous = &given.previous;
    data.to = places.iter().map(places::saved_name).collect();
    data.once = given.once;
    let root_for_shown = project_root.clone();
    let shown = move |file: &str| -> String {
        match &root_for_shown {
            Some(r) if !p::relative(r, file).starts_with("..") => p::relative(r, file),
            _ => file.to_string(),
        }
    };
    let cwd_owned = cwd.to_string();
    let mut record = |place: &Place, rows: Vec<FileRow>, data: &mut RunData, lg: &mut Logger| {
        for row in rows {
            if let Some((entry, line)) = skill_receipt_row(place, &row, &shown, "delete it to get the current text", &cwd_owned) {
                data.skills.push(entry);
                lg.log(&line);
            }
        }
    };
    let project_places: Vec<Place> = places.iter().filter(|p| p.scope == Scope::Project).cloned().collect();
    let skill_places: Vec<Place> = project_places.iter().filter(|p| !p.is_agents_md()).cloned().collect();
    let kept: Vec<String> = project_places.iter().map(places::saved_name).collect();
    let moving = previous.is_some() && project_root.is_some() && !project_places.is_empty();
    let leaving: Vec<Place> = if moving {
        previous.as_ref().unwrap().iter().filter(|p| !kept.contains(&places::saved_name(p))).cloned().collect()
    } else {
        vec![]
    };
    if let Some(refusal) = &given.home_refusal {
        lg.warn(&format!("Note: {refusal}"));
        data.docs_error = Some(("install-failed".into(), Some(refusal.clone())));
        return apply_computer_places(places, given, data, lg, &mut record);
    }
    let text = match (&project_root, skill_places.is_empty()) {
        (Some(r), false) => {
            let block = agent_docs::render_agent_docs_block(r, cli_root).map_err(|m| api_err(m, "ERR_UNKNOWN"))?;
            Some(places::render_project_skill(&block).map_err(|m| api_err(m, "ERR_UNKNOWN"))?)
        }
        _ => None,
    };
    let declared = match (&text, &project_root) {
        (Some(_), Some(r)) => Some(crate::commands::docs::skills::integration_skill_files(r)),
        _ => None,
    };
    if moving {
        save_project_places(project_root.as_deref().unwrap(), &project_places, true)?;
    }
    let block_stays = project_places.iter().any(|p| p.is_agents_md());
    if block_stays {
        apply_agents(cwd, cli_root, o, invocation, data, lg);
        if declared.is_none() {
            if let Some(r) = &project_root {
                for (pkg, message) in crate::commands::docs::skills::project_integration_skills(r).1 {
                    lg.warn(&format!("Note: {pkg}: {message}"));
                }
            }
        }
    }
    let mut landed = false;
    if let (Some(text), Some(root)) = (&text, &project_root) {
        let mut actions: Vec<&'static str> = Vec::new();
        for place in &skill_places {
            let rows = places::write_skill_place(place, Some(root), text, None).map_err(write_err)?;
            if rows.iter().any(|r| r.action != "kept") {
                landed = true;
            }
            actions.extend(rows.iter().map(|r| r.action));
            record(place, rows, data, lg);
            if let Some((files, _, keep, complete)) = &declared {
                for each in files {
                    let rows = places::write_skill_place(place, Some(root), &each.text, Some(&each.name)).map_err(write_err)?;
                    record(place, rows, data, lg);
                }
                if *complete {
                    let leftovers = places::leftover_integration_skills(place, Some(root), keep);
                    let rows = places::remove_integration_skill_files(&leftovers).map_err(write_err)?;
                    record(place, rows, data, lg);
                }
            }
        }
        if let Some((_, problems, _, _)) = &declared {
            for problem in problems {
                lg.warn(&format!("Note: {}: {}", problem.package, problem.message));
            }
        }
        if !block_stays {
            data.agent_docs_status = Some(if actions.iter().all(|a| *a == "unchanged") {
                "current"
            } else if actions.iter().all(|a| *a == "created") {
                "missing"
            } else {
                "stale"
            });
        }
    }
    let block_landed = block_stays && !data.docs_written.is_empty() && data.docs_error.as_ref().map(|e| e.0.as_str()) != Some("path-safety");
    let moved = block_landed || landed;
    if moving && !moved {
        let why = if block_stays && !block_landed {
            format!(
                "the Astryx block could not be written{}",
                data.docs_error.as_ref().map(|(_, m)| format!(" ({})", m.clone().unwrap_or_else(|| "undefined".into()))).unwrap_or_default()
            )
        } else {
            "every new place holds a file Astryx did not write or one you edited".into()
        };
        lg.warn(&format!(
            "Note: Kept the Astryx guidance where it was ({}), and saved no new place: {why}, so no new place holds it yet.",
            previous.as_ref().unwrap().iter().map(places::saved_name).collect::<Vec<_>>().join(", ")
        ));
    }
    if moving && moved {
        save_project_places(project_root.as_deref().unwrap(), &project_places, false)?;
    }
    if moved {
        for place in &leaving {
            let root = project_root.as_deref().unwrap();
            if !place.is_agents_md() {
                let rows = places::remove_skill_place(place, Some(root)).map_err(write_err)?;
                record(place, rows, data, lg);
                continue;
            }
            let before = agent_docs::read_agent_doc_texts(root, &to_strings(agent_docs::AGENT_DOC_PATHS));
            let mut skipped = Vec::new();
            let mut log = Vec::new();
            let removed = agent_docs::remove_project_agent_docs(cwd, &mut skipped, &mut log);
            lg.flush(log);
            let removed = match removed {
                Ok(r) => r,
                Err(DocsError::PathSafety(e)) => return Err(api_err(e.message, "ERR_PATH_TRAVERSAL")),
                Err(DocsError::Home(m)) | Err(DocsError::Other(m)) => return Err(api_err(m, "ERR_UNKNOWN")),
            };
            for rel in removed {
                let from_root = p::relative(root, &p::join2(cwd, &rel));
                let text = before.iter().find(|(r, _)| *r == from_root).and_then(|(_, t)| t.clone());
                data.docs_changes.push((from_root, "removed", text.as_deref().and_then(agent_docs::managed_block_version), None));
            }
        }
    }
    apply_computer_places(places, given, data, lg, &mut record)
}

/// `checkPlaces(given)`.
fn check_places(given: InitPlaces) -> Result<InitPlaces, ApiErr> {
    let project_places: Vec<&Place> = given.places.iter().filter(|p| p.scope == Scope::Project).collect();
    let Some(root) = given.project_root.clone() else { return Ok(given) };
    if project_places.iter().all(|p| p.is_agents_md()) {
        return Ok(given);
    }
    match agent_docs::assert_agent_docs_target(&root) {
        Ok(()) => {}
        Err(DocsError::Home(m)) => return Ok(InitPlaces { home_refusal: Some(m), ..given }),
        Err(DocsError::PathSafety(e)) => return Err(api_err(e.message, "ERR_PATH_TRAVERSAL")),
        Err(DocsError::Other(m)) => return Err(api_err(m, "ERR_UNKNOWN")),
    }
    let kept: Vec<String> = project_places.iter().map(|p| places::saved_name(p)).collect();
    let leaving: Vec<&Place> = given.previous.as_ref().map(|prev| prev.iter().filter(|p| !kept.contains(&places::saved_name(p))).collect()).unwrap_or_default();
    for place in project_places.iter().chain(leaving.iter()) {
        if !place.is_agents_md() {
            assert_place_within(place, &root)?;
        }
    }
    Ok(given)
}

/// `checkBlockOptions(options, given)`.
fn check_block_options(o: &Opts, given: &InitPlaces) -> Result<(), ApiErr> {
    if let Some(a) = o.agent.as_deref().filter(|a| !a.is_empty()) {
        if !VALID_AGENTS.contains(&a) {
            return Err(api_err(format!("Unknown agent \"{a}\". Valid agents: {}", VALID_AGENTS.join(", ")), "ERR_UNKNOWN_AGENT"));
        }
    }
    let mut block_options = Vec::new();
    if truthy(&o.agent) {
        block_options.push("--agent");
    }
    if o.agent_docs_path.is_some() {
        block_options.push("--agent-docs-path");
    }
    if block_options.is_empty() || given.places.iter().any(|p| p.is_agents_md()) {
        return Ok(());
    }
    let opts = block_options.join(" and ");
    let message = if given.once {
        format!("{opts} choose the agent files of the AGENTS.md block, which `--once` never writes: leave them out.")
    } else if !given.named {
        format!(
            "{opts} choose the agent files of the AGENTS.md block, and this project saves its Astryx guidance in {} (astryx.config skills.to): add `--to agents-md` to write the block, or leave them out.",
            given.places.iter().map(places::saved_name).collect::<Vec<_>>().join(", ")
        )
    } else {
        format!("{opts} choose the agent files of the AGENTS.md block: add agents-md to `--to`, or leave them out.")
    };
    Err(api_err(message, "ERR_INVALID_ARGUMENT"))
}

/// `applyComputerPlaces(places, given, data, record)`.
fn apply_computer_places(places: &[Place], given: &InitPlaces, data: &mut RunData, lg: &mut Logger, record: &mut Record) -> Result<(), ApiErr> {
    let folders: Vec<&Place> = places.iter().filter(|p| p.scope == Scope::Computer && p.is_folder()).collect();
    if !folders.is_empty() {
        let text = super::user::computer_skill_text(&super::user::computer_agent_command());
        let mut landed = Vec::new();
        for place in folders {
            let rows = places::write_skill_place(place, None, &text, None).map_err(write_err)?;
            let took = rows.iter().any(|r| r.action != "kept");
            record(place, rows, data, lg);
            if took {
                landed.push(places::saved_name(place));
            }
        }
        if !given.once && !landed.is_empty() {
            let mut saved = crate::discovery::env_misc::computer_skill_folders(None);
            for f in landed {
                if !saved.contains(&f) {
                    saved.push(f);
                }
            }
            crate::discovery::env_misc::record_computer_skill_folders(&saved, None);
        }
    }
    if places.iter().any(|p| p.is_user()) {
        data.user = super::user_leaf(false, lg);
    }
    Ok(())
}

/// `themeTemplate({cwd})`: (relative path, written).
fn theme_template(cwd: &str, cli_root: &str) -> Result<(String, bool), ()> {
    crate::commands::theme::template::write(std::path::Path::new(cli_root), cwd, None, false).map_err(|_| ())
}

/// `applyTheme(cwd, invocation, data)`.
fn apply_theme(cwd: &str, cli_root: &str, inv: &str, data: &mut RunData, lg: &mut Logger) {
    data.theme = true;
    match theme_template(cwd, cli_root) {
        Ok((written, did)) => {
            data.theme_template = Some(if did { "created" } else { "skipped" });
            data.theme_template_path = if did { Some(written.clone()) } else { None };
            lg.log(&if did { format!("[ok] Theme template written -> {written}") } else { format!("- {written} already exists - left as is.") });
        }
        Err(()) => {
            data.theme_template = Some("failed");
            lg.warn("Could not write the theme template.");
        }
    }
    if super::shared::is_outside_project(cwd) {
        lg.log(&format!("  Edit the blank template for a new theme, or run `{inv} theme eject <slug>` to start from the source of a built theme (`{inv} theme list` to browse)."));
    } else {
        lg.log(&format!("  Edit the blank template for a new theme, or run `{inv} theme add <slug>` to import an installed built theme (`{inv} theme list` to browse). Extend an imported theme for ordinary customization; use `{inv} theme eject <slug>` only to fork source."));
    }
}

/// `applyTemplate(cwd, {}, invocation, data)`: the CLI never names a template.
fn apply_template(cli_root: &str, inv: &str, data: &mut RunData, lg: &mut Logger) {
    let pages = p::join(&[cli_root, "assets", "templates", "pages"]);
    let any = p::readdir(&pages).unwrap_or_default().iter().any(|e| p::is_dir(&p::join2(&pages, e)));
    if !any {
        data.template = Some("skipped");
        return;
    }
    lg.log("[ok] To build UI, use these commands:");
    lg.log("");
    lg.log(&format!("    {inv} build \"<what you're building>\"   build a page - kit: closest template + blocks + components"));
    lg.log(&format!("    {inv} build                            the how-to-build workflow (read this first)"));
    lg.log(&format!("    {inv} search <query>                   find anything - components, docs, templates, blocks"));
    lg.log("");
    data.template = Some("workflow");
}

/// `parseFeatures(options)`.
pub fn parse_features(o: &Opts) -> Result<Option<Vec<String>>, ApiErr> {
    if o.all && truthy(&o.features) {
        return Err(api_err(
            "`--all` and `--features` cannot be used together: `--all` installs every feature, so a feature list is redundant.".into(),
            "ERR_INVALID_ARGUMENT",
        ));
    }
    if !truthy(&o.features) && !o.all {
        return Ok(None);
    }
    let features: Vec<String> = if o.all {
        to_strings(VALID_FEATURES)
    } else {
        o.features.as_deref().unwrap().split(',').map(|f| agent_docs::js_trim(f).to_lowercase()).collect()
    };
    let invalid: Vec<&str> = features.iter().filter(|f| !VALID_FEATURES.contains(&f.as_str())).map(|s| s.as_str()).collect();
    if !invalid.is_empty() {
        return Err(api_err(format!("Unknown features: {}. Valid features: {}", invalid.join(", "), VALID_FEATURES.join(", ")), "ERR_UNKNOWN_FEATURE"));
    }
    Ok(Some(features))
}

/// `run(options, {cwd, places})`.
pub fn run(o: &Opts, cwd: &str, cli_root: &str, given: Option<InitPlaces>, lg: &mut Logger) -> Result<Value, ApiErr> {
    let invocation = crate::discovery::package_manager::get_cli_invocation(Some(cwd));
    let set_up_before = given.is_some() && agent_docs::is_astryx_initialized(&agent_docs::agent_docs_target_dir(cwd));
    let features = parse_features(o)?;
    let checked = match &features {
        Some(f) if !f.iter().any(|x| x == "agents") => None,
        _ => Some(check_places(places_for(cwd, given))?),
    };
    if let Some(c) = &checked {
        check_block_options(o, c)?;
    }
    if let Some(features) = features {
        let mut data = RunData::new("features", features.clone(), false);
        for f in &features {
            match f.as_str() {
                "agents" => apply_places(cwd, cli_root, o, &invocation, &mut data, checked.as_ref().unwrap(), lg)?,
                "theme" => apply_theme(cwd, cli_root, &invocation, &mut data, lg),
                "template" => apply_template(cli_root, &invocation, &mut data, lg),
                _ => {}
            }
        }
        return Ok(envelope("init.run", data.to_json()));
    }
    let outside = super::shared::is_outside_project(cwd);
    let mut data = RunData::new("default", vec!["agents".into()], !outside);
    apply_places(cwd, cli_root, o, &invocation, &mut data, checked.as_ref().unwrap(), lg)?;
    let set_up = !outside && (data.agent_docs_status == Some("current") || set_up_before);
    data.next_steps = !outside && !set_up;
    lg.log("");
    lg.log(&format!("  Tip: `{invocation} init --all` also points you to the theme and page-building workflows."));
    if outside {
        lg.log("");
        return Ok(envelope("init.run", data.to_json()));
    }
    let steps = if set_up { get_workflow_steps(&invocation) } else { get_next_steps(&invocation, cwd) };
    for l in steps {
        lg.log(&l);
    }
    Ok(envelope("init.run", data.to_json()))
}

//! `astryx docs skills` and `astryx docs skills/<name>` (api/docs/skills):
//! the project skill in a project, the computer-level skill, and each skill
//! an integration declares on one of its docs.

use super::api::DocsError;
use crate::discovery::integrations::{self as integ, Record};
use crate::discovery::nodepath as np;
use crate::json::{Map, Value};
use std::collections::HashMap;

/// The route `astryx docs` reads skills under.
pub const SKILLS_ROUTE: &str = "skills";

/// The package that ships the project and computer skills.
const CLI_PACKAGE: &str = "@astryxdesign/cli";

use crate::commands::init::places::{COMPUTER_SKILL_NAME, PROJECT_SKILL_DESCRIPTION, PROJECT_SKILL_NAME};

const MAX_SKILL_NAME: usize = 64;
const MAX_SKILL_DESCRIPTION: usize = 1024;
const RESERVED_SKILL_NAMES: &[&str] = &["astryx", "astryx-project"];

/// `isSkillsRoute(topic)`.
pub fn is_skills_route(topic: &str) -> bool {
    topic == SKILLS_ROUTE || topic.starts_with(&format!("{SKILLS_ROUTE}/"))
}

/// One skill this folder has.
pub struct Skill {
    pub name: String,
    pub description: String,
    pub package: String,
    pub route: Option<String>,
}

/// One integration skill a doc declares.
struct Declared {
    name: String,
    description: String,
    package: String,
    file: String,
    doc: String,
}

/// `skillProblem(skill)`: what is wrong with a declared skill, or nothing.
fn skill_problem(skill: &Value) -> Option<String> {
    let Value::Object(m) = skill else { return Some("skill must be an object with a name and a description".into()) };
    let Some(name) = m.get("name").and_then(|n| n.as_str()) else { return Some("skill needs a name, a string".into()) };
    let well_formed = !name.is_empty() && name.split('-').all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
    if !well_formed {
        return Some(format!("skill name \"{name}\" must be lowercase letters and digits, in words joined by single hyphens (such as \"acme-entities\")"));
    }
    if name.len() > MAX_SKILL_NAME {
        return Some(format!("skill name \"{name}\" is longer than {MAX_SKILL_NAME} characters"));
    }
    if RESERVED_SKILL_NAMES.contains(&name) {
        return Some(format!("skill name \"{name}\" is the name of an Astryx skill; choose a name of your own, such as your package name"));
    }
    let description = match m.get("description").and_then(|d| d.as_str()) {
        Some(d) if !d.trim_matches(crate::cli::format::js_ws).is_empty() => d,
        _ => return Some(format!("skill \"{name}\" needs a description that says when to use it")),
    };
    integ::invalid_agent_doc_line_max(description, MAX_SKILL_DESCRIPTION).map(|line| format!("skill \"{name}\" description {line}"))
}

/// `discoverIntegrationSkills(integrations)`: each skill the loaded
/// integrations declare on their docs, the problems with the ones left out,
/// and the packages whose skills could not be read.
fn discover_integration_skills(integrations: &[Record]) -> (Vec<Declared>, Vec<SkillProblem>, Vec<String>) {
    let mut skills: Vec<Declared> = Vec::new();
    let mut problems: Vec<SkillProblem> = Vec::new();
    let mut unread: Vec<String> = Vec::new();
    let mut owners: HashMap<String, String> = HashMap::new();
    for integration in integrations {
        let load_error = integ::has(integration, "__loadError");
        if !integ::has(integration, "docs") && !load_error {
            continue;
        }
        let pkg = integ::s(integration, "name").or_else(|| integ::s(integration, "__spec")).unwrap_or("").to_string();
        if load_error {
            unread.push(pkg.clone());
            problems.push(SkillProblem::unread(&pkg, "it did not load; its skills are left out, and the copies already written stay until it loads."));
            continue;
        }
        let docs_dir = integ::s(integration, "docs").unwrap_or("").to_string();
        let files = crate::discovery::docs_discovery::docs_root_files(&docs_dir);
        for file in files {
            let base = np::basename(&file);
            let doc = crate::discovery::docs_discovery::load_topic_module(&file).and_then(|d| crate::discovery::doctypes::parse_readable_doc(&d, &base));
            let doc = match doc {
                Ok(d) => d,
                Err(_) => {
                    if !unread.contains(&pkg) {
                        unread.push(pkg.clone());
                        problems.push(SkillProblem::unread(&pkg, &format!("{base} did not load; the copies of this package's skills already written stay until it loads.")));
                    }
                    continue;
                }
            };
            let Some(skill) = doc.get("skill").filter(|s| !s.is_null()) else { continue };
            let shown = np::relative(&docs_dir, &file);
            if let Some(problem) = skill_problem(skill) {
                problems.push(SkillProblem::new(&pkg, &format!("{shown}: {problem}; the skill is left out, and the doc still loads.")));
                continue;
            }
            let name = skill["name"].as_str().unwrap_or("").to_string();
            if let Some(owner) = owners.get(&name) {
                let whose = if *owner == pkg { "used by another doc of this package".to_string() } else { format!("the name of a skill of {owner}") };
                problems.push(SkillProblem::new(&pkg, &format!("{shown}: skill name \"{name}\" is already {whose}; the skill is left out, and the doc still loads.")));
                continue;
            }
            owners.insert(name.clone(), pkg.clone());
            skills.push(Declared {
                name,
                description: skill["description"].as_str().unwrap_or("").trim_matches(crate::cli::format::js_ws).to_string(),
                package: pkg.clone(),
                file: file.clone(),
                doc: doc.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string(),
            });
        }
    }
    (skills, problems, unread)
}

/// `projectIntegrationSkills(cwd)`: the integration skills the docs tree
/// keeps, each with the route of its doc, and why each left out was.
pub fn project_integration_skills(cwd: &str) -> (Vec<Skill>, Vec<(String, String)>) {
    let (kept, problems, _) = project_integration_skills_read(cwd);
    (kept, problems.into_iter().map(|p| (p.package, p.message)).collect())
}

/// Why a skill an integration declares was left out. `unread`: its
/// package's skills could not be read at all (a manifest or doc that did not
/// load), which the integration checks report.
#[derive(Clone, Debug)]
pub struct SkillProblem {
    pub package: String,
    pub message: String,
    pub unread: bool,
}

impl SkillProblem {
    fn new(package: &str, message: &str) -> Self {
        SkillProblem { package: package.to_string(), message: message.to_string(), unread: false }
    }
    fn unread(package: &str, message: &str) -> Self {
        SkillProblem { package: package.to_string(), message: message.to_string(), unread: true }
    }
}

/// `projectIntegrationSkills(cwd)` with `complete`: false when a package's
/// skills could not be read.
fn project_integration_skills_read(cwd: &str) -> (Vec<Skill>, Vec<SkillProblem>, bool) {
    let Ok(project) = crate::discovery::project::Project::load(cwd) else { return (vec![], vec![], true) };
    let (declared, mut problems, unread) = discover_integration_skills(&project.loaded_integrations);
    if declared.is_empty() {
        let complete = unread.is_empty();
        return (vec![], problems, complete);
    }
    let (withdrawn, routes) = super::runtime::skill_doc_routes(cwd);
    let mut noted: Vec<String> = unread.clone();
    let mut kept = Vec::new();
    for each in declared {
        if withdrawn.contains(&each.package) {
            if !noted.contains(&each.package) {
                noted.push(each.package.clone());
                problems.push(SkillProblem::unread(&each.package, "a doc did not load, so its docs are withdrawn; its skills are left out, and the copies already written stay until it loads."));
            }
            continue;
        }
        match routes.get(&np::resolve1(&each.file)) {
            None => problems.push(SkillProblem::new(
                &each.package,
                &format!(
                    "{}: skill \"{}\" is left out because its doc \"{}\" is not in the docs tree (another doc holds that name; use `replaces` to take its place).",
                    np::basename(&each.file),
                    each.name,
                    each.doc
                ),
            )),
            Some(route) => kept.push(Skill { name: each.name, description: each.description, package: each.package, route: Some(route.clone()) }),
        }
    }
    let complete = noted.is_empty();
    (kept, problems, complete)
}

/// One integration skill's SKILL.md.
pub struct SkillFile {
    pub name: String,
    pub package: String,
    pub text: String,
}

/// `integrationSkillFiles(projectRoot)`: each integration skill's SKILL.md,
/// why each left out was, the names to keep, and whether every package's
/// skills could be read.
pub fn integration_skill_files(project_root: &str) -> (Vec<SkillFile>, Vec<SkillProblem>, Vec<String>, bool) {
    let (declared, mut problems, complete) = project_integration_skills_read(project_root);
    let mut files = Vec::new();
    let pm = crate::discovery::package_manager::doc_package_manager(Some(project_root));
    let docs = super::api::Docs::load_project(&pm, project_root);
    let fmt = |c: &str| crate::discovery::package_manager::format_cli_command(c, Some(project_root));
    for each in &declared {
        let body = (|| -> Result<String, String> {
            let route = each.route.as_deref().unwrap_or("");
            let read = docs.docs(Some(route), None, &super::api::DocsOptions::default(), &fmt).map_err(|e| e.message)?;
            let ctx = super::text::Ctx { run: crate::cli::env::cli_invocation(std::path::Path::new(project_root)) };
            Ok(super::text::format_reference_full(&ctx, &read["data"], None, "full"))
        })();
        match body.and_then(|b| crate::commands::init::places::render_integration_skill(&each.name, &each.description, &b)) {
            Ok(text) => files.push(SkillFile { name: each.name.clone(), package: each.package.clone(), text }),
            Err(m) => problems.push(SkillProblem::new(&each.package, &format!("skill \"{}\" could not be read: {m}", each.name))),
        }
    }
    let keep = declared.iter().map(|d| d.name.clone()).collect();
    (files, problems, keep, complete)
}

/// `allSkills(cwd)`.
fn all_skills(cwd: &str) -> (Vec<Skill>, Vec<(String, String)>) {
    let root = crate::commands::init::agent_docs::resolve_agent_docs_root(cwd);
    let (declared, problems) = project_integration_skills(cwd);
    let mut list = Vec::new();
    if root.is_some() {
        list.push(Skill { name: PROJECT_SKILL_NAME.into(), description: PROJECT_SKILL_DESCRIPTION.into(), package: CLI_PACKAGE.into(), route: None });
    }
    list.push(Skill { name: COMPUTER_SKILL_NAME.into(), description: crate::commands::init::user::SKILL_DESCRIPTION.into(), package: CLI_PACKAGE.into(), route: None });
    list.extend(declared);
    (list, problems)
}

fn row(pairs: &[(&str, &str)]) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert((*k).into(), Value::from(*v));
    }
    Value::Object(m)
}

/// `skills({cwd})`: the `docs.skills` response.
pub fn skills(cwd: &str) -> Value {
    let (list, problems) = all_skills(cwd);
    let mut r = Map::new();
    r.insert("type".into(), Value::from("docs.skills"));
    r.insert("data".into(), Value::Array(list.iter().map(|s| row(&[("name", &s.name), ("description", &s.description), ("package", &s.package)])).collect()));
    if !problems.is_empty() {
        let notes: Vec<Value> = problems.iter().map(|(p, m)| row(&[("package", p), ("message", m)])).collect();
        let mut meta = Map::new();
        meta.insert("notes".into(), Value::Array(notes));
        r.insert("meta".into(), Value::Object(meta));
    }
    Value::Object(r)
}

/// `skill(name, {cwd})`: the `docs.skill` response for one skill's text.
pub fn skill(name: &str, cwd: &str, docs: &super::api::Docs, format_cmd: &dyn Fn(&str) -> String) -> Result<Value, DocsError> {
    let (list, problems) = all_skills(cwd);
    let Some(found) = list.iter().find(|s| s.name == name) else {
        let why: String = problems.iter().map(|(p, m)| format!(" Note: {p}: {m}")).collect();
        return Err(DocsError {
            message: format!("No skill named \"{name}\" here. List the skills with `{}`.{why}", format_cmd(&format!("docs {SKILLS_ROUTE}"))),
            suggestions: list.iter().map(|s| (format!("{SKILLS_ROUTE}/{}", s.name), s.description.clone())).collect(),
            code: "ERR_UNKNOWN_TOPIC",
        });
    };
    let root = crate::commands::init::agent_docs::resolve_agent_docs_root(cwd);
    let text = match (&found.route, &root) {
        _ if found.name == PROJECT_SKILL_NAME && root.is_some() => {
            let cli_root = crate::cli::env::cli_root();
            crate::commands::init::agent_docs::render_agent_docs_block(root.as_deref().unwrap_or(""), &cli_root.to_string_lossy()).map_err(|e| DocsError { message: e, suggestions: vec![], code: "ERR_UNKNOWN" })?
        }
        _ if found.name == COMPUTER_SKILL_NAME => crate::commands::init::user::render_computer_skill_body(),
        (Some(route), _) => {
            let read = docs.docs(Some(route), None, &super::api::DocsOptions::default(), format_cmd)?;
            let ctx = super::text::Ctx { run: crate::cli::env::cli_invocation(std::path::Path::new(cwd)) };
            super::text::format_reference_full(&ctx, &read["data"], None, "full")
        }
        (None, _) => String::new(),
    };
    let mut data = Map::new();
    data.insert("name".into(), Value::from(found.name.as_str()));
    data.insert("description".into(), Value::from(found.description.as_str()));
    data.insert("text".into(), Value::from(text));
    let mut r = Map::new();
    r.insert("type".into(), Value::from("docs.skill"));
    r.insert("package".into(), Value::from(found.package.as_str()));
    r.insert("data".into(), Value::Object(data));
    Ok(Value::Object(r))
}

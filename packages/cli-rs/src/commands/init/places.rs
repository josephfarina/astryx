//! Port of foundation/agent-docs skill-places.mjs, folder-scope.mjs,
//! managed-skill-file.mjs and skill-place-files.mjs: the places
//! `astryx init --to` puts the Astryx skill, how a project and the computer
//! save them, and the skill files each place holds.

use super::agent_docs::{MARKER_END, MARKER_START};
use super::user;
use crate::commands::swizzle::jspath as p;
use crate::json::Value;
use std::os::unix::fs::OpenOptionsExt;

/// The project place keywords astryx.config `skills.to` accepts.
pub const PROJECT_PLACE_KEYWORDS: &[&str] = &["agents-md", "skills"];
/// The project place that holds the block; the default.
pub const AGENTS_MD_PLACE: &str = "agents-md";
/// The project skills folders, relative to the project root.
pub const PROJECT_SKILL_FOLDERS: &[&str] = &[".agents/skills", ".claude/skills"];
pub const PROJECT_SKILL_NAME: &str = "astryx-project";
pub const COMPUTER_SKILL_NAME: &str = "astryx";
pub const PROJECT_SKILL_DESCRIPTION: &str = "This project builds its UI with Astryx, a design system and UI library, through the astryx command; use it whenever you build or change a page or any UI here (components, layout, styling, theming, a doctor finding), even when the request never says Astryx.";
pub const VALID_PLACES_HINT: &str = "Valid places: agents-md (the AGENTS.md block, the default), skills (the project skills folders), user (this computer), or a folder written as a path, such as ./team-skills or ~/team-skills.";

/// `SkillPlaceError`: the message with the valid places after it.
pub fn place_error(message: &str) -> String {
    format!("{message} {VALID_PLACES_HINT}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Project,
    Computer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    AgentsMd,
    Skills,
    User,
    Folder { dir: String, saved: String },
}

/// One parsed place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub scope: Scope,
    pub kind: Kind,
}

impl Place {
    pub fn agents_md() -> Place {
        Place { scope: Scope::Project, kind: Kind::AgentsMd }
    }
    pub fn is_agents_md(&self) -> bool {
        self.kind == Kind::AgentsMd
    }
    pub fn is_user(&self) -> bool {
        self.kind == Kind::User
    }
    pub fn is_folder(&self) -> bool {
        matches!(self.kind, Kind::Folder { .. })
    }
    /// A `skills` or folder place: one that holds skill files.
    pub fn holds_skills(&self) -> bool {
        matches!(self.kind, Kind::Skills | Kind::Folder { .. })
    }
}

/// `savedName(place)`.
pub fn saved_name(place: &Place) -> String {
    match &place.kind {
        Kind::AgentsMd => "agents-md".into(),
        Kind::Skills => "skills".into(),
        Kind::User => "user".into(),
        Kind::Folder { saved, .. } => saved.clone(),
    }
}

fn place_key(place: &Place) -> String {
    match &place.kind {
        Kind::Folder { dir, .. } => format!("folder:{dir}"),
        _ => saved_name(place),
    }
}

// ---- folder-scope ----

/// `writtenAsPath(value)`.
pub fn written_as_path(value: &str) -> bool {
    value.starts_with('.') || value.starts_with('~') || value.contains('/') || value.contains('\\') || p::is_absolute(value)
}

/// `homeRelativePath(value, home)`.
pub fn home_relative_path(value: &str, home: &str) -> Option<String> {
    if value == "~" {
        return Some(home.to_string());
    }
    if value.starts_with("~/") || value.starts_with("~\\") {
        return Some(p::join2(home, &value[2..]));
    }
    None
}

/// `absoluteFolder(value, cwd, home)`.
pub fn absolute_folder(value: &str, cwd: &str, home: &str) -> String {
    home_relative_path(value, home).unwrap_or_else(|| p::resolve(&[cwd, value]))
}

/// `inside(dir, root)`.
pub fn inside(dir: &str, root: &str) -> bool {
    let rel = p::relative(root, dir);
    rel.is_empty() || (!rel.starts_with("..") && !p::is_absolute(&rel))
}

/// `folderScope(name, {cwd, projectRoot, home})`.
pub fn folder_scope(name: &str, cwd: &str, project_root: Option<&str>, home: &str) -> Option<(String, Scope)> {
    if !written_as_path(name) {
        return None;
    }
    let dir = absolute_folder(name, cwd, home);
    let scope = match project_root {
        Some(r) if inside(&dir, r) => Scope::Project,
        _ => Scope::Computer,
    };
    Some((dir, scope))
}

// ---- skill-places ----

fn home_path(dir: &str, home: &str) -> String {
    if inside(dir, home) && dir != home {
        format!("~/{}", p::relative(home, dir))
    } else {
        dir.to_string()
    }
}

/// `savedComputerFolderSkillFile(saved, home)`.
pub fn saved_computer_folder_skill_file(saved: &str, home: &str) -> String {
    p::join(&[&absolute_folder(saved, home, home), COMPUTER_SKILL_NAME, "SKILL.md"])
}

/// `placeNames(value)`: a comma list, or several.
pub fn place_names(values: &[String]) -> Vec<String> {
    values
        .iter()
        .flat_map(|v| v.split(',').map(|s| super::agent_docs::js_trim(s).to_string()).collect::<Vec<_>>())
        .filter(|s| !s.is_empty())
        .collect()
}

/// `parsePlaces(names, {cwd, projectRoot, home})`.
pub fn parse_places(names: &[String], cwd: &str, project_root: Option<&str>, home: &str) -> Result<Vec<Place>, String> {
    if names.is_empty() {
        return Err(place_error("`--to` needs a place."));
    }
    let mut places = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for name in names {
        let place = if name == "user" {
            Place { scope: Scope::Computer, kind: Kind::User }
        } else if PROJECT_PLACE_KEYWORDS.contains(&name.as_str()) {
            if project_root.is_none() && name == "skills" {
                return Err(place_error("`--to skills` writes the project skills folders, and this folder is not in a project."));
            }
            Place { scope: Scope::Project, kind: if name == "skills" { Kind::Skills } else { Kind::AgentsMd } }
        } else if let Some((dir, scope)) = folder_scope(name, cwd, project_root, home) {
            match (scope, project_root) {
                (Scope::Project, Some(root)) => {
                    let rel = p::relative(root, &dir);
                    let saved = if rel.is_empty() { ".".to_string() } else { format!("./{rel}") };
                    Place { scope: Scope::Project, kind: Kind::Folder { dir, saved } }
                }
                _ => {
                    let saved = home_path(&dir, home);
                    Place { scope: Scope::Computer, kind: Kind::Folder { dir, saved } }
                }
            }
        } else {
            return Err(place_error(&format!("Unknown place \"{name}\".")));
        };
        if seen.insert(place_key(&place)) {
            places.push(place);
        }
    }
    Ok(places)
}

/// `savedProjectPlaces(config, projectRoot)`.
pub fn saved_project_places(config: Option<&Value>, project_root: &str) -> Vec<Place> {
    let to = config.and_then(|c| c.get("skills")).and_then(|s| s.get("to"));
    let names: Vec<String> = match to {
        None | Some(Value::Null) => return vec![Place::agents_md()],
        Some(Value::Array(a)) => a.iter().map(crate::cli::format::js_string).collect(),
        Some(v) => vec![crate::cli::format::js_string(v)],
    };
    let mut places = Vec::new();
    for name in place_names(&names) {
        if let Ok(parsed) = parse_places(&[name], project_root, Some(project_root), &user::homedir()) {
            places.extend(parsed.into_iter().filter(|p| p.scope == Scope::Project));
        }
    }
    places
}

/// `projectPlacesValue(projectPlaces)`: None for the default alone.
pub fn project_places_value(places: &[Place]) -> Option<Value> {
    let names: Vec<String> = places.iter().map(saved_name).collect();
    if names.len() == 1 && names[0] == AGENTS_MD_PLACE {
        return None;
    }
    if names.len() == 1 {
        return Some(Value::String(names[0].clone()));
    }
    Some(Value::Array(names.into_iter().map(Value::String).collect()))
}

/// `placeFolders(place, projectRoot)`.
pub fn place_folders(place: &Place, project_root: Option<&str>) -> Vec<String> {
    match (&place.kind, project_root) {
        (Kind::Skills, Some(root)) => PROJECT_SKILL_FOLDERS.iter().map(|f| p::join2(root, f)).collect(),
        (Kind::Folder { dir, .. }, _) => vec![dir.clone()],
        _ => vec![],
    }
}

/// `placeSkillFiles(place, projectRoot, skill)`.
pub fn place_skill_files(place: &Place, project_root: Option<&str>, skill: Option<&str>) -> Vec<String> {
    let name = skill.unwrap_or(if place.scope == Scope::Computer { COMPUTER_SKILL_NAME } else { PROJECT_SKILL_NAME });
    place_folders(place, project_root).iter().map(|f| p::join(&[f, name, "SKILL.md"])).collect()
}

/// `renderProjectSkill(block)`.
pub fn render_project_skill(block: &str) -> Result<String, String> {
    render_skill_file(PROJECT_SKILL_NAME, PROJECT_SKILL_DESCRIPTION, block)
}

/// `renderIntegrationSkill({name, description, body})`.
pub fn render_integration_skill(name: &str, description: &str, body: &str) -> Result<String, String> {
    let block = [MARKER_START, super::agent_docs::js_trim_end_pub(body), MARKER_END].join("\n");
    render_skill_file(name, description, &block)
}

// ---- managed-skill-file ----

fn sha256(s: &str) -> String {
    use sha2::Digest;
    let d = sha2::Sha256::digest(s.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// `withHash(text)`.
pub fn with_hash(text: &str) -> String {
    let Some(at) = text.find(MARKER_START) else { return text.to_string() };
    let cut = text[at..].find('\n').map(|i| at + i + 1).unwrap_or(text.len());
    format!("{}<!-- astryx-managed sha256:{} -->\n{}", &text[..cut], sha256(text), &text[cut..])
}

/// `renderSkillFile({name, description, block})`.
pub fn render_skill_file(name: &str, description: &str, block: &str) -> Result<String, String> {
    if !block.starts_with(MARKER_START) || !super::agent_docs::js_trim_end_pub(block).ends_with(MARKER_END) {
        return Err("A managed skill file needs the managed block, inside the Astryx markers.".into());
    }
    let lines = [
        "---".to_string(),
        format!("name: {name}"),
        format!("description: {}", crate::json::stringify(&Value::String(description.into()), 0)),
        "---".into(),
        String::new(),
        block.to_string(),
        String::new(),
    ];
    Ok(with_hash(&lines.join("\n")))
}

fn hash_line_re() -> regress::Regex {
    regress::Regex::with_flags(r"^<!-- astryx-managed sha256:([0-9a-f]{64}) -->\n", "mu").unwrap()
}

/// `isUnedited(content)`.
pub fn is_unedited(content: &str) -> bool {
    let re = hash_line_re();
    let Some(m) = re.find(content) else { return false };
    let without = format!("{}{}", &content[..m.start()], &content[m.end()..]);
    sha256(&without) == content[m.group(1).unwrap()]
}

/// `hasMarkers(content)`.
pub fn has_markers(c: &str) -> bool {
    match c.find(MARKER_START) {
        Some(s) => c[s..].contains(MARKER_END),
        None => false,
    }
}

/// `managedFileState(file, expected)`.
pub fn managed_file_state(file: &str, expected: &str) -> &'static str {
    let Ok(meta) = std::fs::symlink_metadata(file) else { return "absent" };
    if !meta.is_file() {
        return "foreign";
    }
    let Ok(bytes) = std::fs::read(file) else { return "foreign" };
    let content = String::from_utf8_lossy(&bytes);
    if !has_markers(&content) {
        return "foreign";
    }
    if content == expected {
        return "current";
    }
    if is_unedited(&content) {
        "differs"
    } else {
        "edited"
    }
}

/// `writeNoFollow(file, content)`.
pub fn write_no_follow(file: &str, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    const O_NOFOLLOW: i32 = 0o400000;
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o644).custom_flags(O_NOFOLLOW).open(file)?;
    f.write_all(content.as_bytes())
}

/// `keptReason(state)`.
pub fn kept_reason(state: &str) -> &'static str {
    if state == "edited" {
        "edited"
    } else {
        "not-astryx"
    }
}

/// `removeManagedFile(file)`.
pub fn remove_managed_file(file: &str) -> std::io::Result<()> {
    std::fs::remove_file(file)?;
    let _ = std::fs::remove_dir(p::dirname(file));
    Ok(())
}

/// One row of a skill-file write or removal.
#[derive(Clone, Debug)]
pub struct FileRow {
    pub file: String,
    pub skill: Option<String>,
    pub action: &'static str,
    pub reason: Option<&'static str>,
}

fn file_row(file: &str, skill: Option<&str>, action: &'static str, reason: Option<&'static str>) -> FileRow {
    FileRow { file: file.to_string(), skill: skill.map(String::from), action, reason }
}

/// `writeManagedFile(file, expected)`: (action, reason).
pub fn write_managed_file(file: &str, expected: &str) -> std::io::Result<(&'static str, Option<&'static str>)> {
    let state = managed_file_state(file, expected);
    if state == "current" {
        return Ok(("unchanged", None));
    }
    if state == "edited" || state == "foreign" {
        return Ok(("kept", Some(kept_reason(state))));
    }
    std::fs::create_dir_all(p::dirname(file))?;
    write_no_follow(file, expected)?;
    Ok((if state == "absent" { "created" } else { "updated" }, None))
}

/// `removeManagedFileIfOwned(file)`.
pub fn remove_managed_file_if_owned(file: &str) -> std::io::Result<(&'static str, Option<&'static str>)> {
    let state = managed_file_state(file, "");
    if state == "absent" {
        return Ok(("absent", None));
    }
    if state == "edited" || state == "foreign" {
        return Ok(("kept", Some(kept_reason(state))));
    }
    remove_managed_file(file)?;
    Ok(("removed", None))
}

// ---- skill-place-files ----

/// `readProjectPlaces(projectRoot)`: the places the project's config saves.
pub fn read_project_places(project_root: &str) -> Vec<Place> {
    let config = (|| -> Result<Option<Value>, String> {
        let Some(path) = crate::discovery::project::find_config_path(project_root)? else { return Ok(None) };
        let ns = crate::discovery::docmod::with_fresh_imports(|| crate::discovery::integrations::import_user_module(&path))?;
        let raw = crate::js::default_export(&ns, std::path::Path::new(&path)).unwrap_or_else(crate::discovery::zod::undefined);
        crate::discovery::project::parse_config(&raw, "astryx.config").map(Some)
    })();
    match config {
        Ok(c) => saved_project_places(c.as_ref(), project_root),
        Err(_) => saved_project_places(None, project_root),
    }
}

fn real_of(x: &str) -> Option<String> {
    p::realpath(x)
}

/// `otherPlacesFile(file, place, projectRoot)`.
fn other_places_file(file: &str, place: &Place, project_root: Option<&str>) -> Option<&'static str> {
    let at = real_of(&p::dirname(file))?;
    let home = user::homedir();
    let skill_file = user::computer_skill_file(&home);
    let skill_real = if p::exists(&skill_file) { real_of(&p::dirname(&skill_file)) } else { None };
    if skill_real.as_deref() == Some(at.as_str()) {
        return Some("computer-skill");
    }
    if skill_real.is_some() && crate::discovery::env_misc::computer_agent_text_settings(None).0 {
        for (link, _, _) in user::computer_skill_links(&home) {
            if real_of(&link).as_deref() == Some(at.as_str()) && user::copy_state_of(&link, "") == "differs" {
                return Some("computer-skill");
            }
        }
    }
    if place.scope != Scope::Computer {
        let root = project_root.and_then(real_of);
        let within = root.as_ref().map(|r| at == *r || at.starts_with(&format!("{r}/"))).unwrap_or(false);
        return if root.is_none() || within { None } else { Some("not-astryx") };
    }
    None
}

fn place_file_state(file: &str, place: &Place, project_root: Option<&str>, text: &str) -> &'static str {
    if other_places_file(file, place, project_root).is_some() {
        "foreign"
    } else {
        managed_file_state(file, text)
    }
}

/// One file of `planSkillPlace`.
pub struct Planned {
    pub file: String,
    pub state: &'static str,
    pub plan: &'static str,
    pub reason: Option<&'static str>,
}

/// `planSkillPlace(place, projectRoot, text, skill)`.
pub fn plan_skill_place(place: &Place, project_root: Option<&str>, text: &str, skill: Option<&str>) -> Vec<Planned> {
    let files = place_skill_files(place, project_root, skill);
    let states: Vec<(String, &'static str)> = files.iter().map(|f| (f.clone(), place_file_state(f, place, project_root, text))).collect();
    let owned = |s: &str| s == "edited" || s == "foreign";
    let pair_kept = files.len() > 1 && states.iter().any(|(_, s)| owned(s));
    states
        .into_iter()
        .map(|(file, state)| {
            if owned(state) {
                let reason = other_places_file(&file, place, project_root).unwrap_or(kept_reason(state));
                return Planned { file, state, plan: "kept", reason: Some(reason) };
            }
            if pair_kept {
                return Planned { file, state, plan: "kept", reason: Some("pair-kept") };
            }
            let plan = match state {
                "current" => "current",
                "absent" => "create",
                _ => "update",
            };
            Planned { file, state, plan, reason: None }
        })
        .collect()
}

/// The error a write leaves: the file, and its errno text.
#[derive(Debug, Clone)]
pub struct WriteError {
    pub message: String,
}

impl From<std::io::Error> for WriteError {
    fn from(e: std::io::Error) -> Self {
        WriteError { message: e.to_string() }
    }
}

/// `writeSkillPlace(place, projectRoot, text, skill)`.
pub fn write_skill_place(place: &Place, project_root: Option<&str>, text: &str, skill: Option<&str>) -> Result<Vec<FileRow>, WriteError> {
    let plan = plan_skill_place(place, project_root, text, skill);
    if plan.iter().any(|e| e.reason == Some("pair-kept")) {
        return Ok(plan.iter().map(|e| file_row(&e.file, skill, "kept", e.reason)).collect());
    }
    for each in &plan {
        if each.plan == "create" || each.plan == "update" {
            assert_writable(&each.file)?;
        }
    }
    let mut rows = Vec::new();
    for each in &plan {
        if each.plan == "kept" {
            rows.push(file_row(&each.file, skill, "kept", each.reason));
        } else {
            let (action, reason) = write_managed_file(&each.file, text)?;
            rows.push(file_row(&each.file, skill, action, reason));
        }
    }
    Ok(rows)
}

/// `assertWritable(file)`: the file, or the nearest folder above it that
/// exists, takes writes.
fn assert_writable(file: &str) -> std::io::Result<()> {
    let mut at = file.to_string();
    while !p::exists(&at) {
        let parent = p::dirname(&at);
        if parent == at {
            break;
        }
        at = parent;
    }
    let c = std::ffi::CString::new(at.as_str()).map_err(std::io::Error::other)?;
    // SAFETY: a valid C string; access(2) reads nothing else.
    if unsafe { access(c.as_ptr(), 2) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

extern "C" {
    fn access(path: *const std::os::raw::c_char, mode: i32) -> i32;
}

/// `removeSkillPlace(place, projectRoot)`.
pub fn remove_skill_place(place: &Place, project_root: Option<&str>) -> Result<Vec<FileRow>, WriteError> {
    let stop = match &place.kind {
        Kind::Folder { dir, .. } => Some(dir.clone()),
        _ => project_root.map(String::from),
    };
    let own = place_skill_files(place, project_root, None);
    let mut files = own.clone();
    files.extend(leftover_integration_skills(place, project_root, &[]));
    let mut rows = Vec::new();
    for file in files {
        let named = if own.contains(&file) { None } else { Some(p::basename(&p::dirname(&file))) };
        if let Some(other) = other_places_file(&file, place, project_root) {
            rows.push(file_row(&file, named.as_deref(), "kept", Some(other)));
            continue;
        }
        let (action, reason) = remove_managed_file_if_owned(&file)?;
        if action == "removed" {
            if let Some(stop) = &stop {
                remove_empty_folders(&p::dirname(&file), stop);
            }
        }
        rows.push(file_row(&file, named.as_deref(), action, reason));
    }
    Ok(rows)
}

fn remove_empty_folders(dir: &str, stop: &str) {
    let mut at = dir.to_string();
    while at != stop && !p::relative(stop, &at).starts_with("..") {
        if let Err(e) = std::fs::remove_dir(&at) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return;
            }
        }
        at = p::dirname(&at);
    }
}

/// `inspectSkillPlace(place, projectRoot, text, skill)`: each file of the
/// place with its state against `text`.
pub fn inspect_skill_place(place: &Place, project_root: Option<&str>, text: &str, skill: Option<&str>) -> Vec<(String, &'static str)> {
    place_skill_files(place, project_root, skill).into_iter().map(|f| {
        let state = place_file_state(&f, place, project_root, text);
        (f, state)
    }).collect()
}

/// `resolvesInside(file, projectRoot)`: the file stays inside the project
/// once links are followed.
pub fn resolves_inside(file: &str, project_root: &str) -> bool {
    crate::commands::swizzle::path_safety::assert_within(&p::relative(project_root, file), project_root, false, "skill file").is_ok()
}

/// `skillPlaceEscape(place, projectRoot)`.
pub fn skill_place_escape(place: &Place, project_root: &str) -> Option<String> {
    for file in place_skill_files(place, Some(project_root), None) {
        if let Err(e) = crate::commands::swizzle::path_safety::assert_within(&p::relative(project_root, &file), project_root, false, "skill file") {
            return Some(format!(
                "{} Astryx writes the project skill only inside the project; make that folder a real folder in the project, or choose another place with `--to`.",
                e.message
            ));
        }
    }
    None
}

/// `keptText(reason, editedHint, cwd)`.
pub fn kept_text(reason: Option<&str>, edited_hint: &str, cwd: &str) -> String {
    match reason {
        Some("edited") => format!("kept, edited since Astryx wrote it; {edited_hint}"),
        Some("computer-skill") => format!(
            "kept: it is the computer-level skill; `{}` removes it",
            crate::discovery::package_manager::format_cli_command("init --remove --to user", Some(cwd))
        ),
        Some("pair-kept") => "kept: the other copy of this place is not Astryx's, so neither copy is written".into(),
        Some("not-written") => "not written: a copy of this place could not be written, so neither was".into(),
        _ => "kept, not created by Astryx".into(),
    }
}

/// `leftoverIntegrationSkills(place, projectRoot, keep)`.
pub fn leftover_integration_skills(place: &Place, project_root: Option<&str>, keep: &[String]) -> Vec<String> {
    let mut files = Vec::new();
    if place.scope != Scope::Project {
        return files;
    }
    for folder in place_folders(place, project_root) {
        let Some(mut names) = p::readdir(&folder) else { continue };
        names.sort();
        for name in names {
            if name == PROJECT_SKILL_NAME || name == COMPUTER_SKILL_NAME || keep.contains(&name) {
                continue;
            }
            let file = p::join(&[&folder, &name, "SKILL.md"]);
            let Ok(meta) = std::fs::symlink_metadata(p::dirname(&file)) else { continue };
            if !meta.file_type().is_symlink() && place_file_state(&file, place, project_root, "") == "differs" {
                files.push(file);
            }
        }
    }
    files
}

/// `removeIntegrationSkillFiles(files)`.
pub fn remove_integration_skill_files(files: &[String]) -> Result<Vec<FileRow>, WriteError> {
    let mut rows = Vec::new();
    for file in files {
        let skill = p::basename(&p::dirname(file));
        let (action, reason) = remove_managed_file_if_owned(file)?;
        rows.push(file_row(file, Some(&skill), action, reason));
    }
    Ok(rows)
}

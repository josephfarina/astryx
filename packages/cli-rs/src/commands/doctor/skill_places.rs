//! The project's skill places (astryx.config `skills.to`) for doctor:
//! `readSkillPlaces` and `checkSkillPlaces`.

use super::env::{self, fmt};
use super::util::first_line;
use super::{Check, Status};
use crate::commands::init::places as pl;
use crate::discovery::nodepath as np;

/// One file of a saved `skills` or folder place.
pub struct PlaceFile {
    pub path: String,
    pub place: String,
    pub skill: Option<String>,
    pub state: &'static str,
}

/// `SkillPlacesReport`: what doctor reads about the project's skill places.
pub struct SkillPlacesReport {
    /// The saved places, as astryx.config saves them; `agents-md` when nothing is saved.
    pub places: Vec<String>,
    pub files: Vec<PlaceFile>,
    pub skill_problems: Vec<(String, String)>,
    pub leftovers: Vec<String>,
    pub linked_out: Vec<String>,
    pub skills_folder_files: Vec<String>,
    pub render_error: Option<String>,
    pub block_files: Vec<String>,
    pub skill_files: Vec<String>,
    pub plain_named: Vec<String>,
    pub computer_skill: bool,
}

/// `readSkillPlaces(cwd)`.
pub fn read_skill_places(cwd: &str) -> SkillPlacesReport {
    let root = env::resolve_agent_docs_root(cwd).unwrap_or_else(|| cwd.to_string());
    let shown = |file: &str| {
        let r = np::relative(cwd, file);
        if r.is_empty() {
            ".".to_string()
        } else {
            r
        }
    };
    let read = |file: &str| std::fs::read(file).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    // In the home folder or a settings folder, the skill folders are the
    // computer's, not a project's: nothing there is scanned as a project place.
    let at_home = crate::commands::init::agent_docs::assert_agent_docs_target(&root).is_err();
    let places = if at_home { Vec::new() } else { pl::read_project_places(&root) };
    let skill_places: Vec<&pl::Place> = places.iter().filter(|p| matches!(p.kind, pl::Kind::Skills | pl::Kind::Folder { .. })).collect();
    let mut files = Vec::new();
    // A place linked out of the project is not the project's: init and
    // upgrade refuse it, so its files are not judged.
    let mut linked_out = Vec::new();
    let inside: Vec<&pl::Place> = skill_places
        .iter()
        .copied()
        .filter(|place| match pl::skill_place_escape(place, &root) {
            Some(escape) => {
                linked_out.push(escape);
                false
            }
            None => true,
        })
        .collect();
    let mut skill_problems = Vec::new();
    let mut leftovers = Vec::new();
    let mut render_error = None;
    if !inside.is_empty() {
        let cli_root = crate::cli::env::cli_root();
        match crate::commands::init::agent_docs::render_agent_docs_block(&root, &cli_root.to_string_lossy()).and_then(|b| pl::render_project_skill(&b)) {
            Err(e) => render_error = Some(e),
            Ok(text) => {
                let (declared, problems, keep, complete) = crate::commands::docs::skills::integration_skill_files(&root);
                // A package that did not load is the integration checks' to report.
                skill_problems.extend(problems.into_iter().filter(|p| !p.unread).map(|p| (p.package, p.message)));
                for place in &inside {
                    for (file, state) in pl::inspect_skill_place(place, Some(&root), &text, None) {
                        files.push(PlaceFile { path: shown(&file), place: pl::saved_name(place), skill: None, state });
                    }
                    for each in &declared {
                        for (file, state) in pl::inspect_skill_place(place, Some(&root), &each.text, Some(&each.name)) {
                            files.push(PlaceFile { path: shown(&file), place: pl::saved_name(place), skill: Some(each.name.clone()), state });
                        }
                    }
                    if complete {
                        for file in pl::leftover_integration_skills(place, Some(&root), &keep) {
                            leftovers.push(shown(&file));
                        }
                    }
                }
            }
        }
    }
    // A project that keeps only the block still loses a left-out skill's
    // pointer line, so its problems are read either way.
    if skill_places.is_empty() {
        let (_, problems, _, _) = crate::commands::docs::skills::integration_skill_files(&root);
        skill_problems.extend(problems.into_iter().filter(|p| !p.unread).map(|p| (p.package, p.message)));
    }
    let block_files: Vec<String> = env::AGENT_DOC_PATHS
        .iter()
        .map(|rel| np::join2(&root, rel))
        .filter(|file| env::holds_astryx_block(&read(file).unwrap_or_default()))
        .map(|f| shown(&f))
        .collect();
    // The project skills folders, where agents read project skills; one
    // linked out of the project holds the computer's skills, not the
    // project's, so it is not read.
    let project_folders: Vec<&str> = if at_home { Vec::new() } else { pl::PROJECT_SKILL_FOLDERS.to_vec() }
        .into_iter()
        .filter(|folder| pl::resolves_inside(&np::join(&[&root, folder, pl::PROJECT_SKILL_NAME, "SKILL.md"]), &root))
        .collect();
    let project_copy = |folder: &str| np::join(&[&root, folder, pl::PROJECT_SKILL_NAME, "SKILL.md"]);
    let skills_folder_files: Vec<String> =
        project_folders.iter().map(|f| project_copy(f)).filter(|f| read(f).is_some()).map(|f| shown(&f)).collect();
    let mut every: Vec<String> = project_folders.iter().map(|f| project_copy(f)).collect();
    for place in inside.iter().filter(|p| matches!(p.kind, pl::Kind::Folder { .. })) {
        for f in pl::place_skill_files(place, Some(&root), None) {
            if !every.contains(&f) {
                every.push(f);
            }
        }
    }
    let skill_files: Vec<String> = every.into_iter().filter(|f| read(f).is_some()).map(|f| shown(&f)).collect();
    let plain_named: Vec<String> = project_folders
        .iter()
        .map(|folder| np::join(&[&root, folder, pl::COMPUTER_SKILL_NAME]))
        .filter(|dir| np::exists(&np::join2(dir, "SKILL.md")))
        .map(|d| shown(&d))
        .collect();
    SkillPlacesReport {
        places: if at_home { vec!["agents-md".to_string()] } else { places.iter().map(pl::saved_name).collect() },
        files,
        render_error,
        linked_out,
        skill_problems,
        leftovers,
        block_files,
        skill_files,
        skills_folder_files,
        plain_named,
        computer_skill: np::exists(&crate::commands::init::user::computer_skill_file(&crate::commands::init::user::homedir())),
    }
}

/// `checkSkillPlaces(ctx)`: each file of a saved `skills` or folder place
/// against this release's project skill, a project that holds both the
/// block and the skill, and a project skill named `astryx`. Left out of a
/// project that keeps only the AGENTS.md block and has no project skill.
pub fn check_skill_places(report: Option<&SkillPlacesReport>, cwd: &str) -> Option<Check> {
    let report = report?;
    let block_only = report.places.len() == 1 && report.places[0] == "agents-md";
    if block_only && report.skill_files.is_empty() && report.plain_named.is_empty() && report.skill_problems.is_empty() {
        return None;
    }
    let (id, label) = ("skill-places", "Astryx skill places");
    let init = |args: &str| format!("`{}`", fmt(format!("astryx init {args}").trim(), cwd));
    let saved = report.places.join(",");
    if let Some(e) = &report.render_error {
        return Some(
            Check::new(id, label, Status::Warn, format!("The Astryx skill could not be rendered, so its files were not checked: {}", first_line(e, 300)))
                .fix(format!("Fix what the message names, then run {}.", init(""))),
        );
    }
    if !report.plain_named.is_empty() {
        let one = report.plain_named.len() == 1;
        return Some(
            Check::new(
                id,
                label,
                Status::Warn,
                format!(
                    "{} {} named `astryx`, the name of the computer-level skill, so an agent that has both shows only one, and Claude Code shows the computer one.",
                    report.plain_named.join(", "),
                    if one { "is a project skill" } else { "are project skills" }
                ),
            )
            .fix(format!("Delete {}; {} writes the project skill as `astryx-project`.", if one { "it" } else { "them" }, init("--to skills"))),
        );
    }
    let left_out_note = if report.skill_problems.is_empty() {
        String::new()
    } else {
        format!(" Skills left out: {}", report.skill_problems.iter().map(|(p, m)| format!("{p}: {m}")).collect::<Vec<_>>().join(" "))
    };
    let saves_block = report.places.iter().any(|p| p == "agents-md");
    let saves_skill = report.places.iter().any(|p| p != "agents-md");
    let doubled = !report.block_files.is_empty() && !report.skill_files.is_empty() && !(saves_block && saves_skill);
    if doubled {
        let fix = if saves_skill {
            format!(
                "The project saves {saved}: remove the Astryx block from {} by hand, or run {} to keep only the block (it removes the skill copies).",
                report.block_files.join(", "),
                init("--to agents-md")
            )
        } else {
            format!("The project saves agents-md: delete {}, or run {} to keep only the skill (it removes the block).", report.skill_files.join(", "), init("--to skills"))
        };
        return Some(
            Check::new(
                id,
                label,
                Status::Warn,
                format!(
                    "The Astryx guidance is here twice: as the block in {} and as the skill in {}, so agents read it twice.",
                    report.block_files.join(", "),
                    report.skill_files.join(", ")
                ),
            )
            .fix(fix),
        );
    }
    // The two copies of a place are one skill: one a person's own and the
    // other Astryx's means agents read two different texts. Grouped by place
    // and skill.
    let copies_of = |f: &PlaceFile| format!("{}\u{0}{}", f.place, f.skill.as_deref().unwrap_or(""));
    let mut keys: Vec<String> = Vec::new();
    for f in &report.files {
        let k = copies_of(f);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    let split_keys: Vec<String> = keys
        .into_iter()
        .filter(|key| {
            let states: Vec<&str> = report.files.iter().filter(|f| copies_of(f) == *key).map(|f| f.state).collect();
            states.iter().any(|s| *s == "edited" || *s == "foreign") && states.iter().any(|s| matches!(*s, "current" | "differs" | "absent"))
        })
        .collect();
    if !split_keys.is_empty() {
        let files: Vec<&PlaceFile> = report.files.iter().filter(|f| split_keys.contains(&copies_of(f))).collect();
        let names: Vec<String> = split_keys
            .iter()
            .map(|key| {
                let (place, skill) = key.split_once('\u{0}').unwrap_or((key, ""));
                if skill.is_empty() {
                    place.to_string()
                } else {
                    format!("{skill} in {place}")
                }
            })
            .collect();
        let described: Vec<String> = files
            .iter()
            .map(|f| {
                let what = match f.state {
                    "edited" => "edited",
                    "foreign" => "not written by Astryx",
                    "absent" => "missing",
                    _ => "Astryx's",
                };
                format!("{} ({what})", f.path)
            })
            .collect();
        return Some(
            Check::new(id, label, Status::Warn, format!("The copies of {} differ: {}, so agents read different texts.", names.join(", "), described.join(", ")))
                .fix(format!("Make the copies the same: copy your file over the other, or delete both and run {}.", init(""))),
        );
    }
    if !report.linked_out.is_empty() {
        return Some(
            Check::new(id, label, Status::Warn, format!("Not checked: {}", report.linked_out.join(" ")))
                .fix(format!("Make each folder a real folder inside the project, or choose another place with {}.", init("--to <places>"))),
        );
    }
    let paths = |list: &[&PlaceFile]| list.iter().map(|f| f.path.clone()).collect::<Vec<_>>().join(", ");
    let missing: Vec<&PlaceFile> = report.files.iter().filter(|f| f.state == "absent").collect();
    let stale: Vec<&PlaceFile> = report.files.iter().filter(|f| f.state == "differs").collect();
    let kept: Vec<&PlaceFile> = report.files.iter().filter(|f| f.state == "edited" || f.state == "foreign").collect();
    let upgrade = fmt("upgrade --from <old version> --apply", cwd);
    let leftover_note = if report.leftovers.is_empty() {
        String::new()
    } else {
        format!(
            " Skills Astryx wrote for an integration this project no longer has: {}; `{upgrade}` or {} removes them.",
            report.leftovers.join(", "),
            init("")
        )
    };
    let kept_note = if kept.is_empty() { String::new() } else { format!(" Kept as they are (edited, or not written by Astryx): {}.", paths(&kept)) };
    let both_note = if !report.block_files.is_empty() && !report.skill_files.is_empty() {
        format!(" The project saves both the block and the skill ({saved}), so agents that read both get it twice.")
    } else {
        String::new()
    };
    let codex_note = if report.computer_skill && !report.skills_folder_files.is_empty() {
        " This computer also has the computer-level `astryx` skill, so Codex lists both skills.".to_string()
    } else {
        String::new()
    };
    if !missing.is_empty() || !stale.is_empty() || !report.leftovers.is_empty() {
        let missing_note = if missing.is_empty() { String::new() } else { format!(" An Astryx skill is missing from {}.", paths(&missing)) };
        let stale_note = if stale.is_empty() { String::new() } else { format!(" The Astryx skill is from another release in {}.", paths(&stale)) };
        let head = format!("{missing_note}{stale_note}");
        return Some(
            Check::new(
                id,
                label,
                Status::Warn,
                format!("{}{kept_note}{leftover_note}{codex_note}{left_out_note}", head.trim_matches(crate::cli::format::js_ws)),
            )
            .fix(format!(
                "Run {}: it writes every saved place again, and is the refresh after an integration changes (`{upgrade}` also refreshes them after an Astryx update).{}",
                init(""),
                if left_out_note.is_empty() { "" } else { " For a skill left out, its package fixes the `skill` its note names." }
            )),
        );
    }
    let current: Vec<&PlaceFile> = report.files.iter().filter(|f| f.state == "current").collect();
    if !left_out_note.is_empty() {
        return Some(
            Check::new(id, label, Status::Warn, format!("{}{kept_note}{codex_note}", left_out_note.trim_matches(crate::cli::format::js_ws)))
                .fix("Its package fixes the `skill` each note names; until then agents get no line or skill for it.".to_string()),
        );
    }
    let status = if !kept.is_empty() && current.is_empty() { Status::Info } else { Status::Pass };
    let message = if !current.is_empty() {
        format!("The Astryx skill matches this release in {}.{kept_note}{leftover_note}{both_note}{codex_note}", paths(&current))
    } else {
        format!("Saved places: {}.{kept_note}{both_note}{codex_note}", report.places.join(", "))
    };
    Some(Check::new(id, label, status, message))
}

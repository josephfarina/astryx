//! init.remove leaf (api/init/remove): `--remove` (`--remove-agents` is the
//! same option) takes the Astryx skill out of every saved place, or, with
//! `--to`, the places it names, and drops them from what is saved.

use super::agent_docs::{self, DocsError};
use super::places::{self, Place, Scope};
use super::{api_err, envelope, skill_receipt_row, write_err, ApiErr, Logger};
use crate::commands::swizzle::jspath as p;
use crate::json::{Map, Value};

/// `remove({cwd, places, projectRoot})`. `given_root`: Some when `--to`
/// already resolved the project root.
pub fn remove(cwd: &str, named: Option<Vec<Place>>, given_root: Option<Option<String>>, lg: &mut Logger) -> Result<Value, ApiErr> {
    let root = match given_root {
        Some(r) => r,
        None => agent_docs::resolve_agent_docs_root(cwd),
    };
    let saved: Vec<Place> = match &root {
        Some(r) => places::read_project_places(r),
        None => vec![Place::agents_md()],
    };
    let targets: Vec<Place> = named.clone().unwrap_or_else(|| saved.clone());
    let names: Vec<String> = targets.iter().map(places::saved_name).collect();

    if let Some(r) = &root {
        for place in &targets {
            if place.scope == Scope::Project && !place.is_agents_md() {
                super::run::assert_place_within(place, r)?;
            }
        }
    }
    let left: Vec<Place> = saved.iter().filter(|p| !names.contains(&places::saved_name(p))).cloned().collect();
    let saved_something = !(saved.len() == 1 && saved[0].is_agents_md());
    if let Some(r) = &root {
        if saved_something && left.len() != saved.len() {
            let keep = if left.is_empty() { vec![Place::agents_md()] } else { left.clone() };
            super::run::save_project_places(r, &keep, false)?;
        }
    }

    let mut removed = false;
    let mut skills: Vec<Value> = Vec::new();
    let mut user = Value::Null;

    if named.is_none() || targets.iter().any(|p| p.is_agents_md()) {
        let mut skipped = Vec::new();
        let mut log = Vec::new();
        let res = agent_docs::remove_project_agent_docs(cwd, &mut skipped, &mut log);
        lg.flush(log);
        let removed_from = match res {
            Ok(r) => r,
            Err(DocsError::PathSafety(e)) => return Err(api_err(e.message, "ERR_PATH_TRAVERSAL")),
            Err(DocsError::Home(m)) | Err(DocsError::Other(m)) => return Err(api_err(m, "ERR_UNKNOWN")),
        };
        if !skipped.is_empty() {
            let list: Vec<String> = skipped.iter().map(|(r, why)| format!("{r} ({why})")).collect();
            lg.warn(&format!(
                "Note: Left as {}: {}. To remove the Astryx block there, delete it by hand.",
                if skipped.len() == 1 { "it is" } else { "they are" },
                list.join("; ")
            ));
        }
        removed = !removed_from.is_empty();
        let saves_skill = targets.iter().any(|p| p.holds_skills());
        if removed {
            lg.log("[ok] AI agent docs removed.");
        } else if !saves_skill {
            lg.log("[ok] Nothing to remove: no Astryx agent-docs block was found.");
        }
    }

    let shown = |file: &str| -> String {
        let rel = match &root {
            Some(r) => p::relative(r, file),
            None => "..".into(),
        };
        if rel.starts_with("..") || p::is_absolute(&rel) {
            file.to_string()
        } else {
            rel
        }
    };
    let skill_places: Vec<&Place> = targets.iter().filter(|p| p.holds_skills()).collect();
    for place in &skill_places {
        for row in places::remove_skill_place(place, root.as_deref()).map_err(write_err)? {
            if let Some((entry, line)) = skill_receipt_row(place, &row, &shown, "delete it by hand", cwd) {
                skills.push(entry);
                lg.log(&line);
            }
        }
    }
    if !skill_places.is_empty() && skills.is_empty() {
        let mut saved_here: Vec<String> = saved.iter().map(places::saved_name).collect();
        saved_here.extend(crate::discovery::env_misc::computer_skill_folders(None));
        let all: Vec<String> = skill_places.iter().map(|p| places::saved_name(p)).collect();
        let was: Vec<&String> = all.iter().filter(|n| saved_here.contains(n)).collect();
        let never: Vec<&String> = all.iter().filter(|n| !saved_here.contains(n)).collect();
        let join = |v: &[&String]| v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ");
        let mut parts = Vec::new();
        if !was.is_empty() {
            parts.push(format!("{} {} no longer saved", join(&was), if was.len() == 1 { "is" } else { "are" }));
        }
        if !never.is_empty() {
            parts.push(format!("{} {} not saved", join(&never), if never.len() == 1 { "was" } else { "were" }));
        }
        lg.log(&format!("[ok] Nothing to remove: no Astryx skill file in {}; {}.", all.join(", "), parts.join("; ")));
    }
    let drop: Vec<String> = targets.iter().filter(|p| p.scope == Scope::Computer && p.is_folder()).map(places::saved_name).collect();
    drop_computer_skill_folders(&drop);
    if named.is_none() {
        let folders = crate::discovery::env_misc::computer_skill_folders(None);
        if !folders.is_empty() {
            let cmds: Vec<String> = folders
                .iter()
                .map(|f| format!("`{}`", crate::discovery::package_manager::format_cli_command(&format!("init --remove --to {f}"), Some(cwd))))
                .collect();
            lg.warn(&format!(
                "Note: Kept the Astryx skill in {}, saved for this computer, not the project. To remove {}: {}.",
                folders.join(", "),
                if folders.len() == 1 { "it" } else { "them" },
                cmds.join(", ")
            ));
        }
    }
    if targets.iter().any(|p| p.is_user()) {
        user = super::user_leaf(true, lg);
    }
    let user_removed = user["files"].as_array().map(|a| a.iter().any(|f| f["action"] == "removed")).unwrap_or(false);
    removed = removed || skills.iter().any(|r| r["action"] == "removed") || user_removed;
    let mut data = Map::new();
    data.insert("removed".into(), Value::Bool(removed));
    data.insert("from".into(), Value::Array(names.into_iter().map(Value::String).collect()));
    data.insert("skills".into(), Value::Array(skills));
    data.insert("user".into(), user);
    Ok(envelope("init.remove", Value::Object(data)))
}

/// `dropComputerSkillFolders(folders)`.
pub fn drop_computer_skill_folders(folders: &[String]) {
    let saved = crate::discovery::env_misc::computer_skill_folders(None);
    if saved.iter().any(|s| folders.contains(s)) {
        let keep: Vec<String> = saved.into_iter().filter(|s| !folders.contains(s)).collect();
        crate::discovery::env_misc::record_computer_skill_folders(&keep, None);
    }
}

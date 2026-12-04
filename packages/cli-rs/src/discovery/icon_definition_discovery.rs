//! Port of `foundation/discovery/icon-definition-discovery.mjs`: Astryx's
//! icon definitions (the CLI's own `assets/icons/definitions`) and a set's own
//! `definitions` folder, each file read statically.

use super::nodepath as np;
use crate::json::Value;

/// One discovered definition: the parsed doc, its file, its package.
#[derive(Debug, Clone)]
pub struct DiscoveredIconDefinition {
    pub doc: Value,
    pub file: String,
    pub package: String,
}

impl DiscoveredIconDefinition {
    pub fn name(&self) -> &str {
        self.doc.get("name").and_then(|v| v.as_str()).unwrap_or("")
    }
    pub fn words(&self) -> Vec<String> {
        self.doc
            .get("words")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default()
    }
    pub fn built_in(&self) -> bool {
        self.doc.get("builtIn").and_then(|v| v.as_bool()) == Some(true)
    }
    pub fn description(&self) -> &str {
        self.doc.get("description").and_then(|v| v.as_str()).unwrap_or("")
    }
}

#[derive(Debug, Clone, Default)]
pub struct DefinitionsRead {
    pub definitions: Vec<DiscoveredIconDefinition>,
    /// (file, message)
    pub errors: Vec<(String, String)>,
}

pub const ASTRYX_DEFINITIONS_PACKAGE: &str = "@astryxdesign/cli";

/// `readDefinitionsDir(dir, owner)`.
pub fn read_definitions_dir(dir: &str, owner: &str) -> DefinitionsRead {
    let mut out = DefinitionsRead::default();
    let Some(mut entries) = np::list_dir_entries(dir) else { return out };
    entries.sort_by(|a, b| crate::text::compare_text::compare_text(&a.name, &b.name));
    for e in entries {
        if !e.name.ends_with(".doc.mjs") {
            continue;
        }
        let file = np::join2(dir, &e.name);
        let label = format!("Icon meaning {} in {owner}", e.name);
        let read = (|| -> Result<Value, String> {
            if !e.is_file {
                return Err(format!("{label} must be a regular file."));
            }
            let raw = read_definition_value(&file, &label)?;
            let doc = super::doctypes::parse_icon_definition(&raw, &label)?;
            let stem = &e.name[..e.name.len() - ".doc.mjs".len()];
            let name = doc.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if name != stem {
                return Err(format!(
                    "{label} names \"{name}\"; an icon meaning's file is named after the meaning ({name}.doc.mjs)."
                ));
            }
            Ok(doc)
        })();
        match read {
            Ok(doc) => out.definitions.push(DiscoveredIconDefinition { doc, file, package: owner.to_string() }),
            Err(m) => out.errors.push((file, m)),
        }
    }
    out
}

/// The static value of one definition file. The CLI's own definitions come
/// from the embedded modules; anything else is read from its source.
fn read_definition_value(file: &str, label: &str) -> Result<Value, String> {
    if super::docmod::cli_relative(file).is_some() {
        if let Some(Ok(ns)) = super::docmod::embedded(file) {
            if let Some(d) = ns.get("default") {
                return Ok(d.clone());
            }
        }
    }
    crate::commands::theme::descriptor::read_static_descriptor_value(file, label, "IconDefinitionDoc", true)
}

/// One folder's definitions after `replaces`: the current ones, the ones a
/// later definition replaced, and the old names that now answer with a
/// current definition.
#[derive(Debug, Clone, Default)]
pub struct IconDefinitionFolder {
    pub definitions: Vec<DiscoveredIconDefinition>,
    pub replaced: Vec<DiscoveredIconDefinition>,
    pub aliases: super::replacement_aliases::ReplacementAliases,
    /// (file, message)
    pub errors: Vec<(String, String)>,
}

/// `withReplacements(read, others)`: apply each definition's `replaces` to
/// one folder's definitions. `others` names another folder's definitions
/// that this folder never replaces.
pub fn with_replacements(read: &DefinitionsRead, others: &std::collections::HashSet<String>) -> IconDefinitionFolder {
    let mut problems = read.errors.clone();
    let by_name = |name: &str| read.definitions.iter().find(|d| d.name() == name);
    let mut successors: indexmap::IndexMap<String, String> = indexmap::IndexMap::new();
    for d in &read.definitions {
        let Some(old) = d.doc.get("replaces").and_then(|v| v.as_str()) else { continue };
        let name = d.name();
        if let Some(earlier) = successors.get(old) {
            problems.push((
                d.file.clone(),
                format!("Icon meaning \"{name}\" replaces \"{old}\", which \"{earlier}\" already replaces. A name has one successor."),
            ));
        } else if others.contains(old) {
            problems.push((
                d.file.clone(),
                format!("Icon meaning \"{name}\" replaces \"{old}\", an Astryx icon meaning. A set's own meaning replaces only another of the set's own."),
            ));
        } else if by_name(old).is_some_and(|o| o.built_in()) {
            problems.push((
                d.file.clone(),
                format!("Icon meaning \"{name}\" replaces the built-in meaning \"{old}\". A built-in meaning is a name Core renders, so nothing replaces it."),
            ));
        } else {
            successors.insert(old.to_string(), name.to_string());
        }
    }
    let mut aliases = super::replacement_aliases::ReplacementAliases::default();
    for (old, next) in &successors {
        aliases.record(old, next);
    }
    let current: Vec<DiscoveredIconDefinition> =
        read.definitions.iter().filter(|d| !successors.contains_key(d.name())).cloned().collect();
    let current_names: std::collections::HashSet<&str> = current.iter().map(|d| d.name()).collect();
    for (old, next) in &successors {
        if aliases.resolve(old, |n| current_names.contains(n)).is_none() {
            problems.push((
                by_name(next).map(|d| d.file.clone()).unwrap_or_default(),
                format!("Icon meaning \"{next}\" replaces \"{old}\", but the chain of replacements from \"{old}\" never reaches a current meaning."),
            ));
        }
    }
    IconDefinitionFolder {
        replaced: read.definitions.iter().filter(|d| successors.contains_key(d.name())).cloned().collect(),
        definitions: current,
        aliases,
        errors: problems,
    }
}

thread_local! {
    static ASTRYX_FOLDER: std::cell::OnceCell<IconDefinitionFolder> = const { std::cell::OnceCell::new() };
}

/// `astryxIconDefinitions()`: Astryx's own definitions after `replaces`,
/// read once per process.
pub fn astryx_icon_definitions() -> IconDefinitionFolder {
    ASTRYX_FOLDER.with(|c| {
        c.get_or_init(|| {
            let dir = crate::cli::env::cli_root().join("assets/icons/definitions");
            with_replacements(&read_definitions_dir(&dir.to_string_lossy(), ASTRYX_DEFINITIONS_PACKAGE), &Default::default())
        })
        .clone()
    })
}

/// Astryx's own definitions after `replaces`.
pub fn astryx_definition_folder() -> IconDefinitionFolder {
    astryx_icon_definitions()
}

/// `currentDefinitionName(name, set)`: the name itself when it is a current
/// definition, else the definition that replaced it, following the chain. A
/// set's own definitions answer first, then Astryx's.
pub fn current_definition_name_in(
    name: &str,
    own: &[DiscoveredIconDefinition],
    own_aliases: Option<&super::replacement_aliases::ReplacementAliases>,
) -> Option<String> {
    if own.iter().any(|d| d.name() == name) {
        return Some(name.to_string());
    }
    if let Some(found) = own_aliases.and_then(|a| a.resolve(name, |n| own.iter().any(|d| d.name() == n))) {
        return Some(found);
    }
    let folder = astryx_icon_definitions();
    let names: std::collections::HashSet<&str> = folder.definitions.iter().map(|d| d.name()).collect();
    folder.aliases.resolve(name, |n| names.contains(n))
}

/// `currentDefinitionName(name)` over Astryx's definitions alone.
pub fn current_definition_name(name: &str) -> Option<String> {
    current_definition_name_in(name, &[], None)
}

/// `replacedNamesOf(name, set)`: the old names that answer with a
/// definition, the set's own first, then Astryx's.
pub fn replaced_names_of(name: &str, own_aliases: Option<&super::replacement_aliases::ReplacementAliases>) -> Vec<String> {
    let mut out = own_aliases.map(|a| a.aliases_of(name)).unwrap_or_default();
    out.extend(astryx_icon_definitions().aliases.aliases_of(name));
    out
}

/// `astryxDefinitionNames()`: every name Astryx's definitions answer to, the
/// current ones and the ones they replaced.
pub fn astryx_definition_names() -> std::collections::HashSet<String> {
    let folder = astryx_icon_definitions();
    let mut out = std::collections::HashSet::new();
    for d in &folder.definitions {
        out.insert(d.name().to_string());
        out.extend(folder.aliases.aliases_of(d.name()));
    }
    out
}

/// `astryxDefinitionCoverage(mapped)`: how many of Astryx's own definitions a
/// set's `map` covers, of how many.
pub fn astryx_definition_coverage(mapped: &[String]) -> (usize, usize) {
    let defs = astryx_icon_definitions().definitions;
    (defs.iter().filter(|d| mapped.iter().any(|m| m == d.name())).count(), defs.len())
}

/// `definitionRelatives(names, docs)`: every doc that shares a `group` with
/// one of `names` and is not one of them, in `docs` order; the first doc of
/// a name wins. (definition, description) pairs.
pub fn definition_relatives(names: &[String], docs: &[Value]) -> Vec<(String, String)> {
    let gs = |d: &Value, k: &str| d.get(k).and_then(|v| v.as_str()).map(String::from);
    let mut by_name: indexmap::IndexMap<String, &Value> = indexmap::IndexMap::new();
    for d in docs {
        let n = gs(d, "name").unwrap_or_default();
        by_name.entry(n).or_insert(d);
    }
    let mut groups: Vec<String> = Vec::new();
    for n in names {
        if let Some(g) = by_name.get(n).and_then(|d| gs(d, "group")).filter(|g| !g.is_empty()) {
            if !groups.contains(&g) {
                groups.push(g);
            }
        }
    }
    if groups.is_empty() {
        return Vec::new();
    }
    by_name
        .values()
        .filter(|d| gs(d, "group").is_some_and(|g| groups.contains(&g)) && !names.iter().any(|n| Some(n.as_str()) == d.get("name").and_then(|v| v.as_str())))
        .map(|d| (gs(d, "name").unwrap_or_default(), gs(d, "description").unwrap_or_default()))
        .collect()
}

/// `astryxDefinitionsByName()`: (name, doc) in file order.
pub fn astryx_definitions_by_name() -> Vec<(String, Value)> {
    astryx_icon_definitions().definitions.into_iter().map(|d| (d.name().to_string(), d.doc)).collect()
}

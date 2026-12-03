//! The project as discover reads it: discovery's `Project::load`, each
//! integration's items from `collect_identities`, and its icon sets.

use super::env::{Integration, Project};
use crate::json::Value;
use std::path::{Path, PathBuf};

/// The project through discovery's `Project::load`.
pub fn from_project(p: crate::discovery::project::Project) -> Project {
    let config_discover = handle(p.config.get("discover"), "the discover source from astryx.config");
    let icon_sets = icon_feature_gate(&p);
    let docs = super::docs::project_docs(&p);
    let integrations = p
        .loaded_integrations
        .iter()
        .map(|r| {
            let mut it = integration_of(r, icon_sets.then_some(p.project_dir.as_str()));
            // Each doc by the name `astryx docs` opens it by, not the name on
            // its file, with the sections it adds to docs others own.
            if it.load_error.is_none() {
                if let Some(docs) = &docs {
                    it.docs = super::docs::package_doc_names(docs, &it.name);
                    it.doc_sections = super::docs::package_doc_sections(docs, &it.name);
                }
            }
            it
        })
        .collect();
    let root = match &p.config_path {
        Some(config) => PathBuf::from(crate::discovery::nodepath::dirname(config)),
        None => PathBuf::from(&p.project_dir),
    };
    Project { cwd: PathBuf::from(&p.project_dir), root, config_discover, icon_sets, integrations }
}

// TEMP: replace with the shared port of `iconFeatureGate` (foundation/integrations/icon-features).
/// `iconFeatureGate(project).on`: the project opts in, or loads an icon pack
/// it installed.
fn icon_feature_gate(p: &crate::discovery::project::Project) -> bool {
    // A record keeps a JS `undefined` as a marker object, which is falsy.
    let js_truthy = |v: Option<&Value>| {
        crate::discovery::paths::js_truthy(v.filter(|x| x.get("__js").and_then(|k| k.as_str()) != Some("undefined")))
    };
    if js_truthy(p.config.get("experimental").and_then(|e| e.get("iconSet"))) {
        return true;
    }
    p.loaded_integrations.iter().any(|i| {
        js_truthy(i.get("iconSets"))
            && !js_truthy(i.get("__local"))
            && !js_truthy(i.get("__loadError"))
            && !js_truthy(i.get("__providerConflict"))
    })
}

fn handle(v: Option<&Value>, label: &str) -> Option<Box<dyn super::env::Source>> {
    let m = v?.as_object()?;
    if m.get("__js").and_then(|x| x.as_str()) != Some("function") {
        return None;
    }
    let module = m.get("module")?.as_str()?;
    let mut export_path = vec![m.get("export")?.as_str()?.to_string()];
    if let Some(Value::Array(a)) = m.get("path") {
        export_path.extend(a.iter().filter_map(|x| x.as_str().map(String::from)));
    }
    Some(Box::new(super::env::JsSource { file: PathBuf::from(module), export_path, label: label.into() }))
}

fn integration_of(r: &crate::json::Map<String, Value>, icon_project: Option<&str>) -> Integration {
    let st = |k: &str| r.get(k).and_then(|v| v.as_str()).map(String::from);
    let name = st("name").unwrap_or_default();
    let dir = |k: &str| st(k).map(PathBuf::from);
    let mut it = Integration {
        version: st("version"),
        version_raw: r.get("version").filter(|v| v.get("__js").is_none()).cloned(),
        components_dir: dir("components"),
        load_error: st("__loadError"),
        discover: handle(r.get("__discover"), &format!("the discover source from {name}")),
        discover_error: st("__discoverError"),
        templates: vec![],
        docs: vec![],
        themes: vec![],
        codemods: vec![],
        icon_sets: vec![],
        withdrawn_icon_sets: vec![],
        package_dir: st("__packageDir"),
        doc_sections: vec![],
        name,
    };
    if it.load_error.is_some() {
        return it;
    }
    // Icon sets are experimental: listed only in a project that opts in.
    if let Some(project_dir) = icon_project {
        let (sets, withdrawn) = crate::discovery::icon_set_discovery::discover_integration_icon_sets(r, project_dir);
        it.icon_sets = sets
            .iter()
            .map(|set| {
                let mut defs: Vec<String> =
                    set.data.get("map").and_then(|m| m.as_object()).map(|m| m.keys().cloned().collect()).unwrap_or_default();
                defs.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
                super::model::IconSetSummary {
                    name: set.name.clone(),
                    display_name: set.display_name.clone(),
                    description: set.description.clone(),
                    license: set.license.clone(),
                    icon_count: set.data.get("icons").and_then(|i| i.as_array()).map(|a| a.len()).unwrap_or(0) as f64,
                    default: set.data.get("default").filter(|d| crate::discovery::paths::js_truthy(Some(d))).cloned(),
                    definitions: defs,
                }
            })
            .collect();
        it.withdrawn_icon_sets = withdrawn.into_iter().map(|w| (w.name, w.reason)).collect();
    }
    // `collectIdentities({...integration, components: undefined, iconSets: undefined})`.
    let mut bare = r.clone();
    bare.shift_remove("components");
    bare.shift_remove("iconSets");
    let (ids, _) = crate::discovery::contribution_inventory::collect_identities(&bare);
    let field = |v: &Vec<Value>, k: &str| -> Vec<String> {
        v.iter().filter_map(|x| x.get(k).and_then(|s| s.as_str()).map(String::from)).collect()
    };
    it.templates = field(&ids.templates, "id");
    it.themes = field(&ids.themes, "slug");
    it.codemods = ids
        .codemods
        .iter()
        .map(|c| format!("{}/{}", crate::cli::format::js_string(&c["version"]), crate::cli::format::js_string(&c["id"])))
        .collect();

    it
}

//! Port of `foundation/discovery/official-list.mjs` (`readOfficialList`) and
//! of the list builder in `scripts/generate-official-packages.mjs`
//! (`buildOfficialList`), which the reader runs in a checkout.
//!
//! A published CLI reads the list file it was packed with. A checkout has no
//! such file, so the JS reader runs the generator, which derives the list from
//! the repository through the CLI's own readers. The clone derives it the same
//! way, in process, once per run.

use super::contribution_inventory::collect_identities;
use super::integrations::{self as integ};
use super::jsort;
use super::nodepath as np;
use crate::json::{Map, Value};
use std::collections::HashMap;
use std::sync::Mutex;

/// The list `prepack` writes into the published CLI.
pub fn official_list_file(cli_root: &str) -> String {
    np::join(&[cli_root, "assets", "discover", "official-packages.json"])
}

/// The generator. A checkout has it; a published CLI does not.
fn generator(cli_root: &str) -> String {
    np::join(&[cli_root, "scripts", "generate-official-packages.mjs"])
}

static DERIVED: Mutex<Option<HashMap<String, Result<Value, String>>>> = Mutex::new(None);

/// `readOfficialList()` for the CLI's own list: the packed file, or in a
/// checkout the list derived from the repository. `Err` is the thrown message.
pub fn read_official_list(cli_root: &str) -> Result<Value, String> {
    let file = official_list_file(cli_root);
    if !np::exists(&generator(cli_root)) {
        let text = std::fs::read_to_string(&file)
            .map_err(|_| format!("ENOENT: no such file or directory, open '{file}'"))?;
        return np::parse_json(&text).ok_or_else(|| format!("Unexpected token in JSON at {file}"));
    }
    let mut guard = DERIVED.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    cache
        .entry(cli_root.to_string())
        .or_insert_with(|| {
            let repo_root = np::resolve(&[cli_root, "..", ".."]);
            build_official_list(&repo_root).map_err(|why| {
                format!("the official list could not be derived from the repository: generate-official-packages: {why}")
            })
        })
        .clone()
}

/// `slug.replace(/-([a-z])/g, c => c.toUpperCase())`
fn to_identifier(slug: &str) -> String {
    let chars: Vec<char> = slug.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '-' && i + 1 < chars.len() && chars[i + 1].is_ascii_lowercase() {
            out.push(chars[i + 1].to_ascii_uppercase());
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

#[derive(PartialEq)]
enum Channel {
    Latest,
    Canary,
}

/// `releaseChannel(pkg)`.
fn release_channel(pkg: &Value) -> Option<Channel> {
    let name = pkg.get("name").and_then(|v| v.as_str())?;
    if !name.starts_with("@astryxdesign/") {
        return None;
    }
    let canary_only = pkg.get("astryx").and_then(|a| a.get("canaryOnly")).map(truthy).unwrap_or(false);
    let private = pkg.get("private").map(truthy).unwrap_or(false);
    if !private && !canary_only {
        return Some(Channel::Latest);
    }
    canary_only.then_some(Channel::Canary)
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn read_json(file: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(file).map_err(|_| format!("ENOENT: no such file or directory, open '{file}'"))?;
    np::parse_json(&text).ok_or_else(|| format!("{file}: Unexpected token in JSON"))
}

/// `packagesReleasedWithCore(repoRoot)`: the changeset fixed group holding Core.
fn packages_released_with_core(repo_root: &str) -> Result<Vec<String>, String> {
    let file = np::join(&[repo_root, ".changeset", "config.json"]);
    if !np::exists(&file) {
        return Ok(vec![]);
    }
    let config = read_json(&file)?;
    let groups = config.get("fixed").and_then(|f| f.as_array()).cloned().unwrap_or_default();
    let group = groups
        .iter()
        .filter_map(|g| g.as_array())
        .find(|names| names.iter().any(|n| n.as_str() == Some("@astryxdesign/core")));
    Ok(group
        .map(|names| names.iter().filter_map(|n| n.as_str().map(String::from)).collect())
        .unwrap_or_default())
}

fn item(kind: &str, name: String) -> (String, Value) {
    let mut m = Map::new();
    m.insert("kind".into(), Value::String(kind.into()));
    m.insert("name".into(), Value::String(name.clone()));
    (name, Value::Object(m))
}

/// `byName(items)`: sorted by `localeCompare(…, 'en')`.
fn by_name(mut items: Vec<(String, Value)>) -> Vec<Value> {
    items.sort_by(|a, b| jsort::locale_compare(&a.0, &b.0));
    items.into_iter().map(|(_, v)| v).collect()
}

fn str_field(v: &Value, k: &str) -> String {
    super::paths::js_string(v.get(k))
}

/// `integrationContributions(integration, name)`.
fn integration_contributions(integration: &integ::Record, name: &str) -> Result<Vec<Value>, String> {
    if let Some(err) = integration.get("__loadError") {
        return Err(format!(
            "{name}: its integration manifest does not load: {}",
            super::paths::js_string(Some(err))
        ));
    }
    let (ids, errors) = collect_identities(integration);
    if !errors.is_empty() {
        let joined: Vec<String> = errors.iter().map(|e| format!("{}: {}", e.kind, e.message)).collect();
        return Err(format!("{name}: {}", joined.join("; ")));
    }
    let mut out = Vec::new();
    out.extend(by_name(ids.components.iter().map(|n| item("component", n.clone())).collect()));
    out.extend(by_name(ids.templates.iter().map(|t| item("template", str_field(t, "id"))).collect()));
    out.extend(by_name(ids.docs.iter().map(|n| item("doc", n.clone())).collect()));
    out.extend(by_name(ids.themes.iter().map(|t| item("theme", str_field(t, "slug"))).collect()));
    out.extend(by_name(
        ids.codemods
            .iter()
            .map(|c| item("codemod", format!("{}/{}", str_field(c, "version"), str_field(c, "id"))))
            .collect(),
    ));
    Ok(out)
}

/// `themeContributions(dir, name)`: `src/<name>Theme.ts` and its descriptor.
fn theme_contributions(dir: &str, name: &str) -> Result<Vec<Value>, String> {
    let stem = format!("{}Theme", to_identifier(&np::basename(dir)));
    let source = np::join(&[dir, "src", &format!("{stem}.ts")]);
    let descriptor = np::join(&[dir, "src", &format!("{stem}.doc.mjs")]);
    if !np::exists(&source) || !np::exists(&descriptor) {
        return Ok(vec![]);
    }
    let label = format!("Theme package {name} descriptor src/{stem}.doc.mjs");
    let value = crate::commands::theme::descriptor::read_static_descriptor_value(&descriptor, &label, "ThemeDoc", false)?;
    let theme = super::doctypes::parse_theme(&value, &label)?;
    let mut m = Map::new();
    m.insert("kind".into(), Value::String("theme".into()));
    m.insert("name".into(), theme.get("name").cloned().unwrap_or(Value::Null));
    m.insert("title".into(), theme.get("displayName").cloned().unwrap_or(Value::Null));
    if let Some(Value::String(d)) = theme.get("description") {
        if !d.is_empty() {
            m.insert("summary".into(), Value::String(d.clone()));
        }
    }
    Ok(vec![Value::Object(m)])
}

/// `buildOfficialList(repoRoot)`. `Err` is the thrown message.
pub fn build_official_list(repo_root: &str) -> Result<Value, String> {
    let with_core = packages_released_with_core(repo_root)?;
    let themes_folder = np::join(&["packages", "themes"]);
    let mut packages: Vec<(String, Value)> = Vec::new();
    for folder in ["packages".to_string(), themes_folder.clone()] {
        let root = np::join(&[repo_root, &folder]);
        if !np::exists(&root) {
            continue;
        }
        let entries = std::fs::read_dir(&root).map_err(|e| e.to_string())?;
        let mut dirs: Vec<String> = entries
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .map(|e| np::join2(&root, &e.file_name().to_string_lossy()))
            .filter(|dir| np::exists(&np::join2(dir, "package.json")))
            .collect();
        jsort::sort_strings(&mut dirs);
        for dir in dirs {
            let pkg = read_json(&np::join2(&dir, "package.json"))?;
            let Some(channel) = release_channel(&pkg) else { continue };
            let name = str_field(&pkg, "name");
            let contributions = match integ::load_local_integration(&dir)? {
                Some(integration) => integration_contributions(&integration, &name)?,
                None => theme_contributions(&dir, &name)?,
            };
            if contributions.is_empty() {
                if folder == themes_folder {
                    let stem = format!("{}Theme", to_identifier(&np::basename(&dir)));
                    return Err(format!(
                        "{name} ({}) is published but has no src/{stem}.ts with a same-stem src/{stem}.doc.mjs descriptor, so the official list cannot read its theme.",
                        np::relative(repo_root, &dir)
                    ));
                }
                continue;
            }
            let mut m = Map::new();
            m.insert("package".into(), Value::String(name.clone()));
            if let Some(Value::String(d)) = pkg.get("description") {
                if !d.is_empty() {
                    m.insert("description".into(), Value::String(d.clone()));
                }
            }
            if channel == Channel::Canary {
                m.insert("canaryOnly".into(), Value::Bool(true));
            }
            if with_core.contains(&name) {
                m.insert("releasedWithCore".into(), Value::Bool(true));
            }
            m.insert("contributions".into(), Value::Array(contributions));
            packages.push((name, Value::Object(m)));
        }
    }
    packages.sort_by(|a, b| jsort::locale_compare(&a.0, &b.0));
    let mut out = Map::new();
    out.insert("packages".into(), Value::Array(packages.into_iter().map(|(_, v)| v).collect()));
    Ok(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers() {
        assert_eq!(to_identifier("theme-y2k"), "themeY2k");
        assert_eq!(to_identifier("a-b-c"), "aBC");
        assert_eq!(to_identifier("a-1"), "a-1");
    }
}

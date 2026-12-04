//! The docs a run on Core reads and a run on another base leaves out
//! (foundation/bases/core-docs.mjs, and tree.mjs `onlyCliRoots`).

use crate::json::Value;

fn parent_of(placement: Option<&Value>) -> Option<String> {
    let parent = placement?.get("parent")?.as_str()?;
    parent.strip_prefix("namespace:").map(String::from)
}

/// `onlyCliRoots(namespaces, docs)` over tree inputs as `{namespaces, docs}`
/// (each namespace `{doc}`, each doc `{placement}`): the inputs under a root
/// namespace that describes the CLI itself. Every other root describes Core,
/// so it shows only in a run on Core. A doc that names no parent stays.
pub fn only_cli_roots(inputs: &Value) -> Value {
    let empty = Vec::new();
    let namespaces = inputs["namespaces"].as_array().unwrap_or(&empty);
    let docs = inputs["docs"].as_array().unwrap_or(&empty);
    let by_name = |name: &str| namespaces.iter().map(|n| &n["doc"]).find(|d| d["name"].as_str() == Some(name));
    let describes_cli = |name: &str| -> bool {
        let mut seen: Vec<String> = Vec::new();
        let mut current = by_name(name);
        while let Some(doc) = current {
            let n = doc["name"].as_str().unwrap_or("").to_string();
            if seen.contains(&n) {
                break;
            }
            seen.push(n);
            match parent_of(doc.get("placement")) {
                None => return doc["describes"].as_str() == Some("cli"),
                Some(p) => current = by_name(&p),
            }
        }
        false
    };
    let kept_ns: Vec<Value> = namespaces.iter().filter(|n| describes_cli(n["doc"]["name"].as_str().unwrap_or(""))).cloned().collect();
    let kept_docs: Vec<Value> = docs
        .iter()
        .filter(|d| match parent_of(d.get("placement")) {
            None => true,
            Some(p) => describes_cli(&p),
        })
        .cloned()
        .collect();
    let mut out = inputs.clone();
    out["namespaces"] = Value::Array(kept_ns);
    out["docs"] = Value::Array(kept_docs);
    out
}

/// The CLI's tree inputs without its self-docs (`loadTreeInputs({selfDocs:
/// false, allRoots: true})`): the docs read from tree files.
fn tree_file_inputs() -> Value {
    let mut inputs = crate::commands::docs::model::cli_tree_inputs();
    let docs: Vec<Value> = inputs["docs"].as_array().map(|a| a.iter().filter(|d| d["topicFile"].is_string()).cloned().collect()).unwrap_or_default();
    inputs["docs"] = Value::Array(docs);
    inputs
}

fn names_of(inputs: &Value) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for ns in inputs["namespaces"].as_array().into_iter().flatten() {
        names.extend(ns["doc"]["name"].as_str().map(String::from));
    }
    for doc in inputs["docs"].as_array().into_iter().flatten() {
        names.extend(doc["name"].as_str().map(String::from));
    }
    names
}

/// `coreOnlyDocNames()`: the names of the docs a run on Core reads and this
/// run leaves out: every built-in topic, the levels that hold them, and
/// every tree doc outside the CLI's own roots. Empty in a run on Core.
pub fn core_only_doc_names() -> Vec<String> {
    if super::state::on_core() {
        return Vec::new();
    }
    let all = tree_file_inputs();
    let kept = names_of(&only_cli_roots(&all));
    let mut names: Vec<String> = crate::discovery::docs_discovery::builtin_topics_for_core().into_iter().map(|(name, _)| name).collect();
    names.extend(crate::discovery::doc_compiler::tree::topic_level_routes().into_iter().map(String::from));
    names.extend(names_of(&all));
    names.retain(|n| !kept.contains(n));
    names
}

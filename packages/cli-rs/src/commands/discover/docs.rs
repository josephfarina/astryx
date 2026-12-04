//! The names `astryx docs` opens an installed integration's docs by, and the
//! sections it adds to docs another package owns (`packageDocNames`,
//! `packageDocSections` and `projectDocs` in api/docs and api/discover), so
//! each doc discover lists opens as printed.

use crate::discovery::doc_compiler::compile::{lower_topic, TopicSource};
use crate::discovery::doc_compiler::tree::{DocsTree, TreeNode};
use crate::discovery::docs_discovery::{DocsCatalog, TopicEntry};
use crate::discovery::project::Project;
use crate::json::Value;

/// The project's docs catalog and tree, as a docs read builds them.
pub struct ProjectDocs {
    catalog: DocsCatalog,
    tree: DocsTree,
}

/// `projectDocs(project)`: None when no integration ships docs, so there is
/// nothing to name, or when the tree cannot be built.
pub fn project_docs(project: &Project) -> Option<ProjectDocs> {
    let has_docs = project.loaded_integrations.iter().any(|i| {
        !crate::discovery::integrations::has(i, "__loadError") && crate::discovery::paths::js_truthy(i.get("docs").filter(|d| !is_undefined(d)))
    });
    if !has_docs {
        return None;
    }
    let catalog = project.docs();
    let pm = crate::discovery::package_manager::detect_package_manager(Some(&project.project_dir));
    let variant = crate::commands::docs::model::Variant::get(&pm);
    let built = crate::commands::docs::runtime::build(&variant, catalog.clone(), &project.project_dir);
    if built.tree.error.is_some() {
        return None;
    }
    Some(ProjectDocs { catalog, tree: built.tree })
}

fn is_undefined(v: &Value) -> bool {
    v.get("__js").and_then(|k| k.as_str()) == Some("undefined")
}

fn owns_topic(entry: &TopicEntry, owner: &str) -> bool {
    entry.package == owner || entry.extensions.iter().any(|x| x.package == owner)
}

fn package_of(v: &Value) -> Option<&str> {
    v.get("package").and_then(|p| p.as_str())
}

fn owns_node(node: &TreeNode, owner: &str) -> bool {
    node.provider == owner
        || node.guide_overlay.as_ref().is_some_and(|o| {
            o.replacement.as_ref().and_then(package_of) == Some(owner) || o.extensions.iter().any(|x| package_of(x) == Some(owner))
        })
}

/// What a name opens as (`nameOwner`), as far as the names need it.
enum Owner<'a> {
    Topic(&'a TopicEntry),
    Node(&'a TreeNode),
}

fn name_owner<'a>(docs: &'a ProjectDocs, name: &str) -> Option<Owner<'a>> {
    if let Some(node) = docs.tree.get(name).or_else(|| docs.tree.get_folded(name)) {
        return match &node.flat_topic {
            None => Some(Owner::Node(node)),
            Some(flat) => docs.catalog.resolve(flat).map(Owner::Topic),
        };
    }
    // A topic no node holds is its own owner: a node that took its route
    // would have been found above.
    docs.catalog.resolve(name).map(Owner::Topic)
}

/// `holdsOwnName(tree, catalog, entry)`.
fn holds_own_name(docs: &ProjectDocs, entry: &TopicEntry) -> bool {
    matches!(name_owner(docs, &entry.name), Some(Owner::Topic(o)) if o.name == entry.name && o.package == entry.package)
}

/// `packageDocNames(catalog, tree, owner)`.
pub fn package_doc_names(docs: &ProjectDocs, owner: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut add = |n: &str| {
        if !names.iter().any(|x| x == n) {
            names.push(n.to_string());
        }
    };
    for entry in docs.catalog.entries() {
        if owns_topic(entry, owner) && holds_own_name(docs, entry) {
            add(&entry.name);
        }
    }
    for node in &docs.tree.nodes {
        // What a docs root ships to the tree: a namespace doc, or a guide
        // the tree places. A generated level has no doc of its own.
        if node.generated || (node.kind != "namespace" && node.topic_file.is_none()) {
            continue;
        }
        if owns_node(node, owner) {
            add(&node.route);
        }
    }
    crate::discovery::jsort::sort_strings(&mut names);
    names
}

/// A topic's files, as the catalog or a guide's overlay names them.
struct TopicFiles {
    name: String,
    package: String,
    provider_id: String,
    path: String,
    /// (package, provider id, path)
    extensions: Vec<(String, String, String)>,
}

fn entry_files(e: &TopicEntry) -> TopicFiles {
    TopicFiles {
        name: e.name.clone(),
        package: e.package.clone(),
        provider_id: e.provider_id.clone().unwrap_or_else(|| e.package.clone()),
        path: e.path.clone(),
        extensions: e
            .extensions
            .iter()
            .map(|x| (x.package.clone(), x.provider_id.clone().unwrap_or_else(|| x.package.clone()), x.path.clone()))
            .collect(),
    }
}

/// A guide's file. The CLI's own tree inputs name a guide of its own by its
/// file in the CLI's docs tree folder, as the docs runtime reads them.
fn cli_guide_path(node: &TreeNode, file: &str) -> String {
    use crate::discovery::doc_compiler::tree::CLI_PROVIDER;
    if node.provider == CLI_PROVIDER && !file.contains('/') {
        crate::cli::env::cli_root().join("assets").join("docs").join("tree").join(file).to_string_lossy().to_string()
    } else {
        file.to_string()
    }
}

/// `guideEntry(node)`: a guide the tree places, read like a topic.
fn guide_files(node: &TreeNode) -> Option<TopicFiles> {
    let s = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_str()).map(String::from);
    let mut files = TopicFiles {
        name: node.route.clone(),
        package: node.provider.clone(),
        provider_id: node.provider_id.clone(),
        path: cli_guide_path(node, node.topic_file.as_deref()?),
        extensions: vec![],
    };
    if let Some(overlay) = &node.guide_overlay {
        if let Some(r) = &overlay.replacement {
            files.package = s(r, "package").unwrap_or_default();
            files.provider_id = s(r, "providerId").unwrap_or_else(|| files.package.clone());
            files.path = s(r, "path").unwrap_or_default();
        }
        files.extensions = overlay
            .extensions
            .iter()
            .map(|x| {
                let package = s(x, "package").unwrap_or_default();
                (package.clone(), s(x, "providerId").unwrap_or(package), s(x, "path").unwrap_or_default())
            })
            .collect();
    }
    Some(files)
}

fn load_doc(path: &str) -> Option<Value> {
    let file = crate::discovery::doc_read::load_topic_file(path, None);
    file.doc.and_then(|d| crate::commands::docs::runtime::json_plain(&d))
}

/// `packageDocSections(catalog, tree, owner)`: for each name the package's
/// docs open by whose topic or guide another package owns, the keys of the
/// sections this package adds to it, in reading order.
pub fn package_doc_sections(docs: &ProjectDocs, owner: &str) -> Vec<(String, Vec<String>)> {
    use crate::discovery::doc_compiler::tree::normalize_provider_id;
    let mut out = Vec::new();
    for name in package_doc_names(docs, owner) {
        let files = match name_owner(docs, &name) {
            Some(Owner::Topic(e)) => Some(entry_files(e)),
            Some(Owner::Node(n)) if n.kind == "generic" => guide_files(n),
            _ => None,
        };
        let Some(files) = files.filter(|f| f.package != owner) else { continue };
        // A topic that cannot be read opens no section, so it lists none.
        let Some(base) = load_doc(&files.path) else { continue };
        let base = TopicSource { provider_id: files.provider_id.clone(), doc: base, overlay: None };
        let mut extensions = Vec::new();
        let mut unreadable = false;
        for (_, provider_id, path) in &files.extensions {
            match load_doc(path) {
                Some(doc) => extensions.push(TopicSource { provider_id: provider_id.clone(), doc, overlay: None }),
                None => unreadable = true,
            }
        }
        if unreadable {
            continue;
        }
        let Ok(lowered) = lower_topic(&files.name, &base, &extensions) else { continue };
        // `sectionPackageOf(entry, node)`.
        let mut by_provider: Vec<(String, String)> =
            vec![(normalize_provider_id(&files.provider_id).unwrap_or_default(), files.package.clone())];
        for (package, provider_id, _) in &files.extensions {
            let key = normalize_provider_id(provider_id).unwrap_or_default();
            match by_provider.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = package.clone(),
                None => by_provider.push((key, package.clone())),
            }
        }
        let section_package = |id: &str| -> String {
            lowered
                .section_providers
                .get(id)
                .and_then(|p| p.as_str())
                .and_then(normalize_provider_id)
                .and_then(|p| by_provider.iter().find(|(k, _)| *k == p).map(|(_, v)| v.clone()))
                .unwrap_or_else(|| files.package.clone())
        };
        let keys: Vec<String> = lowered.doc["sections"]
            .as_array()
            .map(|a| a.iter().map(crate::discovery::docs_section_key::section_key).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .filter(|id: &String| section_package(id) == owner)
            .collect();
        if !keys.is_empty() {
            out.push((name, keys));
        }
    }
    out
}

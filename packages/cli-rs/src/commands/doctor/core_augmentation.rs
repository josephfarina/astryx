//! The files that augment Core's modules for a project's pages (port of
//! `projectAugmentations` in `foundation/discovery/core-augmentation-points.mjs`,
//! which files augment Core, the keys each interface gains, and whether the
//! read saw every place TypeScript reads).

use super::ts_paths::program_roots_for;
use crate::discovery::nodepath as np;
use crate::json::Value;

const CORE_PACKAGE: &str = "@astryxdesign/core";

/// Files that may augment Core a project read parses before it gives up as
/// incomplete.
const CANDIDATE_LIMIT: usize = 2_000;

/// A project's own TypeScript file, declarations included.
fn is_source_file(name: &str) -> bool {
    crate::doctor_re!(r"\.[cm]?tsx?$").find(name).is_some()
}

/// A declaration file, the only TypeScript an installed package publishes.
fn is_declaration_file(name: &str) -> bool {
    crate::doctor_re!(r"\.d\.[cm]?ts$").find(name).is_some()
}

/// What `projectAugmentations(projectDir, file)` reads.
pub struct Augmentations {
    pub complete: bool,
    pub files: Vec<String>,
    /// The keys each augmented Core interface gains, by interface name.
    pub keys: indexmap::IndexMap<String, Vec<String>>,
}

struct State {
    candidates: usize,
    complete: bool,
    files: Vec<String>,
    keys: indexmap::IndexMap<String, Vec<String>>,
}

#[derive(PartialEq)]
enum Place {
    Outside,
    Skipped,
    Walked,
}

/// `placeInWalk(projectDir, target)`.
fn place_in_walk(project_dir: &str, target: &str) -> Place {
    let relative = np::relative(project_dir, target);
    if relative.is_empty() {
        return Place::Walked;
    }
    if relative.starts_with("..") || np::is_absolute(&relative) {
        return Place::Outside;
    }
    if relative.split('/').any(|part| part == "node_modules" || part.starts_with('.')) {
        Place::Skipped
    } else {
        Place::Walked
    }
}

/// `projectAugmentations(projectDir, file)`: the files that augment Core for
/// the page `file`, and whether every place was read.
pub fn project_augmentations(project_dir: &str, file: &str) -> Augmentations {
    let mut state = State { candidates: 0, complete: true, files: vec![], keys: indexmap::IndexMap::new() };
    let roots = program_roots_for(file).unwrap_or_default();
    if roots.iter().any(|root| place_in_walk(project_dir, root) == Place::Outside) {
        state.complete = false;
    }
    // A root the walk skips (a framework's generated types) is read on its own.
    for root in &roots {
        if !state.complete {
            break;
        }
        if place_in_walk(project_dir, root) != Place::Skipped {
            continue;
        }
        match std::fs::metadata(root) {
            Ok(m) if m.is_dir() => read_tree(root, is_source_file, &mut state),
            Ok(m) if m.is_file() && is_source_file(root) => match read_augmentations(root, &mut state.keys) {
                Read::Failed => state.complete = false,
                Read::Read => state.files.push(root.clone()),
                Read::None => {}
            },
            _ => {}
        }
    }
    if state.complete {
        read_tree(project_dir, is_source_file, &mut state);
    }
    for dir in astryx_dependency_dirs(project_dir) {
        if !state.complete {
            break;
        }
        read_tree(&dir, is_declaration_file, &mut state);
    }
    Augmentations { complete: state.complete, files: state.files, keys: state.keys }
}

/// `astryxDependencyDirs(projectDir)`: the declared packages that depend on
/// Core (or peer on it) or carry an integration manifest.
fn astryx_dependency_dirs(project_dir: &str) -> Vec<String> {
    let mut dirs = Vec::new();
    for (name, _) in crate::discovery::integrations::read_declared_dependencies(project_dir) {
        if name == CORE_PACKAGE || !crate::discovery::integrations::is_bare_package_name(&name) {
            continue;
        }
        let Some((dir, _)) = crate::discovery::paths::find_node_modules_package(project_dir, &name) else { continue };
        let Some(text) = np::read_text(&np::join2(&dir, "package.json")) else { continue };
        let Ok(pkg) = serde_json::from_str::<Value>(&text) else { continue };
        let on = |field: &str| pkg.get(field).and_then(|d| d.get(CORE_PACKAGE)).filter(|v| !v.is_null());
        let on_core = on("dependencies").or_else(|| on("peerDependencies")).is_some_and(js_truthy);
        if on_core || !crate::discovery::integrations::find_manifest_paths(&dir).is_empty() {
            dirs.push(dir);
        }
    }
    dirs
}

fn js_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// `readTree(root, pattern, keys, state)`: never enters `node_modules`,
/// hidden folders, or linked folders.
fn read_tree(root: &str, pattern: fn(&str) -> bool, state: &mut State) {
    let mut folders = vec![root.to_string()];
    while state.complete {
        let Some(folder) = folders.pop() else { break };
        let Some(entries) = np::list_dir_entries(&folder) else {
            state.complete = false;
            return;
        };
        for entry in entries {
            if entry.name == "node_modules" || entry.name.starts_with('.') {
                continue;
            }
            let file = np::join2(&folder, &entry.name);
            // A linked folder can hold files from anywhere: TypeScript follows
            // it and the walk does not, so what it adds is unknown.
            let linked = if entry.is_symlink { std::fs::metadata(&file).ok() } else { None };
            if entry.is_symlink && linked.as_ref().is_none_or(|m| m.is_dir()) {
                state.complete = false;
                return;
            }
            if entry.is_dir {
                folders.push(file);
            } else if pattern(&entry.name) && (entry.is_file || linked.as_ref().is_some_and(|m| m.is_file())) {
                match read_augmentations(&file, &mut state.keys) {
                    Read::None => continue,
                    Read::Failed => {
                        state.complete = false;
                        return;
                    }
                    Read::Read => {
                        state.candidates += 1;
                        if state.candidates > CANDIDATE_LIMIT {
                            state.complete = false;
                            return;
                        }
                        state.files.push(file);
                    }
                }
            }
        }
    }
}

enum Read {
    None,
    Read,
    Failed,
}

/// `readAugmentations(file, keys)`: whether a file can augment Core (its text
/// names Core in a `declare module`) and parses, adding the keys each Core
/// interface it augments gains.
fn read_augmentations(file: &str, keys: &mut indexmap::IndexMap<String, Vec<String>>) -> Read {
    let Ok(bytes) = std::fs::read(file) else { return Read::Failed };
    let text = String::from_utf8_lossy(&bytes);
    if !text.contains(CORE_PACKAGE) || crate::doctor_re!(r"\bdeclare\s+module\b").find(&text).is_none() {
        return Read::None;
    }
    let alloc = oxc::allocator::Allocator::default();
    let base = if is_declaration_file(file) { oxc::span::SourceType::d_ts() } else { oxc::span::SourceType::ts() };
    let source_type = if file.ends_with('x') { base.with_jsx(true) } else { base };
    let ret = oxc::parser::Parser::new(&alloc, &text, source_type).parse();
    if ret.fatal_error {
        return Read::Failed;
    }
    use oxc::ast::ast::{Declaration, PropertyKey, Statement, TSSignature};
    for statement in &ret.program.body {
        let Statement::TSExternalModuleDeclaration(module) = statement else { continue };
        let target = module.id.value.as_str().unwrap_or("");
        if target != CORE_PACKAGE && !target.starts_with("@astryxdesign/core/") {
            continue;
        }
        let Some(block) = &module.body else { continue };
        for member in &block.body {
            let declaration = match member {
                Statement::ExportDeclaration(e) => match &e.declaration {
                    Declaration::TSInterfaceDeclaration(i) => i,
                    _ => continue,
                },
                Statement::TSInterfaceDeclaration(i) => i,
                _ => continue,
            };
            let added = keys.entry(declaration.id.name.to_string()).or_default();
            for property in &declaration.body.body {
                let TSSignature::TSPropertySignature(p) = property else { continue };
                if p.computed {
                    continue;
                }
                let key = match &p.key {
                    PropertyKey::StringLiteral(s) => s.value.as_str().map(String::from),
                    PropertyKey::StaticIdentifier(i) => Some(i.name.to_string()),
                    PropertyKey::NumericLiteral(n) => Some(crate::json::js_number_to_string(n.value)),
                    _ => None,
                };
                if let Some(key) = key {
                    if !added.contains(&key) {
                        added.push(key);
                    }
                }
            }
        }
    }
    Read::Read
}

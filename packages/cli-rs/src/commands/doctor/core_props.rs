//! The props the project's own source gives Core components that they do not
//! take (`findUnknownCoreProps` in `api/doctor/_adapter.mjs` and
//! `checkCoreProps` in `api/doctor/doctor.mjs`).

use super::source_files::{list_project_source_files, ListOptions, SOURCE_FILE_LIMIT};
use super::util::compare_text;
use super::{Check, Status};
use crate::discovery::nodepath as np;
use crate::json::{Map, Value};
use crate::text::suggest_order::{name_words, order_by_affinity};
use indexmap::{IndexMap, IndexSet};
use std::cell::RefCell;
use std::collections::HashMap;

/// One prop a Core component does not take.
#[derive(Debug, Clone)]
pub struct UnknownCoreProp {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub component: String,
    pub prop: String,
    pub suggestion: Option<String>,
}

/// The scan's result: what it found, how many props it read, or why it
/// checked none.
#[derive(Debug, Clone)]
pub struct CorePropsScan {
    pub found: Vec<UnknownCoreProp>,
    pub uses: usize,
    pub skipped: Option<String>,
}

fn not_checked(reason: &str) -> CorePropsScan {
    CorePropsScan { found: vec![], uses: 0, skipped: Some(format!("{reason}, so the props were not checked.")) }
}

const CORE_PACKAGE: &str = "@astryxdesign/core";

/// What to do when Core's types cannot be read without Core installed.
const CORE_FIX: &str = "Install `@astryxdesign/core` in the project that holds the pages.";

// ── The props a module gives Core components (core-props.mjs) ─────────────

/// One prop a page gives a Core component (`CorePropUse`, with the page).
#[derive(Debug, Clone)]
pub struct PropUse {
    pub component: String,
    pub source: String,
    pub prop: String,
    pub line: usize,
    pub column: usize,
    /// The page as doctor shows it.
    pub file: String,
    /// The page's absolute path.
    pub path: String,
}

/// Props every component takes or that only styling and React read.
const NOT_COMPONENT_PROPS: &[&str] = &["key", "ref", "children", "xstyle", "className", "style"];

fn is_core_module(specifier: &str) -> bool {
    specifier == CORE_PACKAGE || specifier.starts_with("@astryxdesign/core/")
}

/// `OTHER_JSX_RUNTIME` (core-elements.mjs): a pragma that compiles the
/// module's JSX with a runtime other than React's.
fn other_jsx_runtime_pragma(text: &str) -> bool {
    crate::doctor_re!(r"@jsxImportSource\s+(?!react(?:\s|\*|$))\S|@jsx\s+(?!React\.createElement\b)[A-Za-z_$]", "m").find(text).is_some()
}

/// `scanCoreProps(source)`: `(component, source, prop, line, column)` for
/// each prop a module's elements give a Core component by name; None when
/// the module does not parse.
fn scan_core_props(source: &str) -> Option<Vec<(String, String, String, usize, usize)>> {
    scan_core_prop_uses(source).map(|uses| uses.into_iter().map(|(component, from, prop, line, column, _)| (component, from, prop, line, column)).collect())
}

/// `corePropUsesOf` for every opening element of a module, with where each
/// element opens: `(component, source, prop, line, column, (line, column))`.
pub fn scan_core_prop_uses(source: &str) -> Option<Vec<(String, String, String, usize, usize, (usize, usize))>> {
    use oxc::ast::ast::*;
    use oxc::ast::AstKind;
    let alloc = oxc::allocator::Allocator::default();
    let ret = oxc::parser::Parser::new(&alloc, source, oxc::span::SourceType::tsx()).parse();
    if ret.fatal_error || !ret.diagnostics.is_empty() {
        return None;
    }
    let program = alloc.alloc(ret.program);
    let semantic = oxc::semantic::SemanticBuilder::new().with_build_nodes(true).build(program).semantic;
    let nodes = semantic.nodes();
    let scoping = semantic.scoping();
    // `coreImportOf(name, scope)`: the Core component an element names, and
    // the module path it is imported from.
    let core_import_of = |scope: oxc::semantic::ScopeId, local: &str, member: Option<&str>| -> Option<(String, String)> {
        let symbol = scoping.find_binding(scope, oxc::str::Ident::from(local))?;
        let declared = scoping.symbol_declaration(symbol);
        if declared.index() >= nodes.len() {
            return None;
        }
        let parent = nodes.ancestor_ids(declared).next()?;
        let AstKind::ImportDeclaration(declaration) = nodes.kind(parent) else { return None };
        let from = declaration.source.value.display().to_string();
        if !is_core_module(&from) || declaration.import_kind.is_type() {
            return None;
        }
        match (nodes.kind(declared), member) {
            (AstKind::ImportNamespaceSpecifier(_), Some(property)) => Some((property.to_string(), from)),
            (_, Some(_)) => None,
            (AstKind::ImportSpecifier(specifier), None) => {
                if specifier.import_kind.is_type() {
                    return None;
                }
                let imported = super::button_scan::module_export_name(&specifier.imported);
                if imported == "default" {
                    None
                } else {
                    Some((imported, from))
                }
            }
            _ => None,
        }
    };
    let mut uses = Vec::new();
    for node in nodes.iter() {
        let AstKind::JSXOpeningElement(element) = node.kind() else { continue };
        let scope = node.scope_id();
        let core = match &element.name {
            JSXElementName::Identifier(i) => core_import_of(scope, &i.name, None),
            JSXElementName::IdentifierReference(r) => core_import_of(scope, &r.name, None),
            JSXElementName::MemberExpression(m) => match &m.object {
                JSXMemberExpressionObject::IdentifierReference(o) => core_import_of(scope, &o.name, Some(&m.property.name)),
                _ => None,
            },
            _ => None,
        };
        let Some((component, from)) = core else { continue };
        if !component.starts_with(|c: char| c.is_ascii_uppercase()) {
            continue;
        }
        let (element_line, element_column) = super::button_scan::line_column(source, element.span.start as usize);
        for attribute in &element.attributes {
            let JSXAttributeItem::Attribute(attribute) = attribute else { continue };
            let JSXAttributeName::Identifier(name) = &attribute.name else { continue };
            let prop = name.name.to_string();
            // JSX never checks a name with a hyphen against a props type.
            if NOT_COMPONENT_PROPS.contains(&prop.as_str()) || prop.contains('-') {
                continue;
            }
            let (line, column) = super::button_scan::line_column(source, attribute.span.start as usize);
            uses.push((component.clone(), from.clone(), prop, line, column + 1, (element_line, element_column)));
        }
    }
    Some(uses)
}

// ── Doctor's read of the project (findUnknownCoreProps) ───────────────────

/// Test, story and fixture files, and the folders that usually hold them.
fn not_page_code(file: &str) -> bool {
    crate::doctor_re!(r"(^|\/)(__tests__|__mocks__|__fixtures__|__stories__)\/|\.(test|spec|cy|fixture|stories|story)\.(?:[cm]?[jt]sx?|mdx)$").find(file).is_some()
        || crate::doctor_re!(r"(^|\/)(tests?|stories|fixtures|e2e)\/").find(file).is_some()
}

/// `widensJsx(file, text)`: a TypeScript module that may widen what JSX gives
/// every component (augments React or the global scope, or loads a library's
/// `css` prop types).
fn widens_jsx(file: &str, text: &str) -> bool {
    crate::doctor_re!(r"\.[cm]?tsx?$").find(file).is_some()
        && crate::doctor_re!(r#"\bdeclare\s+(?:module\s+['"]react(?:\/jsx-runtime)?['"]|global\b)|\bnamespace\s+JSX\b|styled-components\/cssprop|@emotion\/react\/types\/css-prop"#)
            .find(text)
            .is_some()
}

/// `findUnknownCoreProps(projectDir)`: None when the scan could not run.
pub fn find_unknown_core_props(project_dir: &str) -> Option<CorePropsScan> {
    let files = list_project_source_files(project_dir, "", ListOptions::default());
    // A declaration beyond the files doctor reads could add a prop to every
    // component.
    if files.len() >= SOURCE_FILE_LIMIT {
        return Some(not_checked("the project has more source files than doctor reads"));
    }
    match super::ts::find_typescript(&[project_dir]) {
        None => {
            return Some(CorePropsScan {
                found: vec![],
                uses: 0,
                skipped: Some(format!("TypeScript is not installed in this project, so the props were not checked. {}", super::ts::TYPESCRIPT_FIX)),
            })
        }
        Some(super::ts::Found::Unusable(version)) => {
            return Some(CorePropsScan { found: vec![], uses: 0, skipped: Some(super::ts::unusable_reason(&version, "the props were not checked")) })
        }
        Some(super::ts::Found::Module { .. }) => {}
    }
    let mut uses: Vec<PropUse> = Vec::new();
    let mut jsx_declarations: Vec<String> = Vec::new();
    let mut core_pages: Vec<String> = Vec::new();
    for file in &files {
        let Ok(bytes) = std::fs::read(file) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        if widens_jsx(file, &text) {
            jsx_declarations.push(file.clone());
        }
        let shown = np::relative(project_dir, file);
        if not_page_code(&shown) || !text.contains(CORE_PACKAGE) {
            continue;
        }
        core_pages.push(file.clone());
        if other_jsx_runtime_pragma(&text) {
            continue;
        }
        for (component, source, prop, line, column) in scan_core_props(&text).unwrap_or_default() {
            uses.push(PropUse { component, source, prop, line, column, file: shown.clone(), path: file.clone() });
        }
    }
    let judged = judge_core_props(project_dir, &uses, &core_pages, Some(&jsx_declarations), true)?;
    let count = if judged.skipped.is_some() { 0 } else { uses.len() };
    Some(CorePropsScan { found: judged.found, uses: count, skipped: judged.skipped })
}

// ── The judge (unknown-core-props.mjs) ────────────────────────────────────

/// `judgeCoreProps` as a render calls it (`runtimeFirst` false): only props
/// Core's docs leave out are judged, so a page whose props are all
/// documented needs no TypeScript.
pub fn judge_core_props_for_render(project_dir: &str, uses: &[PropUse], pages: &[String]) -> Option<Judged> {
    judge_core_props(project_dir, uses, pages, None, false)
}

pub struct Judged {
    pub found: Vec<UnknownCoreProp>,
    pub skipped: Option<String>,
    /// The reason without the fix, for a caller outside a project.
    pub reason: Option<String>,
}

fn judged_not_checked(reason: &str, fix: &str) -> Judged {
    let fix = if fix.is_empty() { String::new() } else { format!(" {fix}") };
    Judged { found: vec![], skipped: Some(format!("{reason}, so the props were not checked.{fix}")), reason: Some(format!("{reason}, so the props were not checked.")) }
}

/// `otherJsxRuntime(options)`: the JSX runtime other than React's that
/// compiler options name.
fn other_jsx_runtime(options: &Map<String, Value>) -> Option<String> {
    if let Some(Value::String(source)) = options.get("jsxImportSource") {
        if source != "react" {
            return Some(source.clone());
        }
    }
    if let Some(Value::String(factory)) = options.get("jsxFactory") {
        if factory != "React.createElement" {
            return Some(factory.clone());
        }
    }
    None
}

/// `BUILD_CONFIG`: a build config, by file name, that can set how JSX compiles.
fn is_build_config(name: &str) -> bool {
    crate::doctor_re!(r"^(?:\.babelrc(?:\.[cm]?js|\.json)?|babel\.config\.(?:[cm]?[jt]s|json)|\.swcrc|(?:vite|vitest|webpack|rspack|rsbuild|next|esbuild|tsup)\.config\.[cm]?[jt]s)$")
        .find(name)
        .is_some()
}

/// `BUILD_JSX_RUNTIME`: a build setting that compiles JSX other than as React does.
fn sets_build_jsx_runtime(text: &str) -> bool {
    crate::doctor_re!(r#"\b(?:jsxImportSource|importSource)['"]?\s*[:=]\s*['"](?!react['"])[^'"\s]+['"]|\b(?:jsxFactory|pragma)['"]?\s*[:=]\s*['"](?!React\.createElement['"])[A-Za-z_$][\w$]*(?:\.[A-Za-z_$][\w$]*)*['"]|\bstyledComponents['"]?\s*:(?!\s*false\b)"#)
        .find(text)
        .is_some()
}

/// `CSS_PROP_TRANSFORMS`: the packages that compile a `css` prop at build time.
const CSS_PROP_TRANSFORMS: &[&str] = &[
    "@emotion/babel-preset-css-prop",
    "gatsby-plugin-emotion",
    "babel-plugin-styled-components",
    "@swc/plugin-styled-components",
    "@compiled/babel-plugin",
    "@compiled/webpack-loader",
    "@compiled/vite-plugin",
    "@compiled/parcel-config",
    "@compiled/parcel-transformer",
];

const DEPENDENCY_FIELDS: &[&str] = &["dependencies", "devDependencies", "peerDependencies", "optionalDependencies"];

#[derive(Clone)]
struct BuildRuntime {
    file: String,
    transform: Option<String>,
    installed: bool,
}

/// What one folder holds that compiles JSX other than as React does.
fn build_runtime_in(dir: &str) -> Option<BuildRuntime> {
    let names = np::list_dir(dir)?;
    for name in names {
        let file = np::join2(dir, &name);
        let text: Option<String> = if is_build_config(&name) {
            match std::fs::read(&file) {
                Ok(b) => Some(String::from_utf8_lossy(&b).into_owned()),
                Err(_) => continue,
            }
        } else if name == "package.json" {
            let Ok(b) = std::fs::read(&file) else { continue };
            let Ok(manifest) = serde_json::from_str::<Value>(&String::from_utf8_lossy(&b)) else { continue };
            for field in DEPENDENCY_FIELDS {
                if let Some(Value::Object(deps)) = manifest.get(*field) {
                    if let Some(transform) = deps.keys().find(|d| CSS_PROP_TRANSFORMS.contains(&d.as_str())) {
                        return Some(BuildRuntime { file, transform: Some(transform.clone()), installed: false });
                    }
                }
            }
            match manifest.get("babel") {
                None | Some(Value::Null) => None,
                Some(babel) => Some(crate::json::stringify(babel, 0)),
            }
        } else {
            None
        };
        if text.as_deref().is_some_and(sets_build_jsx_runtime) {
            return Some(BuildRuntime { file, transform: None, installed: false });
        }
    }
    None
}

/// `buildJsxRuntime(pages, projectDir)`.
fn build_jsx_runtime(pages: &[String], project_dir: &str) -> Option<BuildRuntime> {
    let top = crate::discovery::paths::find_workspace_root(project_dir);
    let mut config_in: HashMap<String, Option<BuildRuntime>> = HashMap::new();
    for page in pages {
        let mut dir = np::dirname(page);
        loop {
            let found = config_in.entry(dir.clone()).or_insert_with(|| build_runtime_in(&dir)).clone();
            if found.is_some() {
                return found;
            }
            let parent = np::dirname(&dir);
            if dir == top || np::relative(&top, &dir).starts_with("..") || dir == parent {
                break;
            }
            dir = parent;
        }
    }
    // A transform installed where a page finds packages.
    let mut page_dirs: IndexSet<String> = IndexSet::new();
    page_dirs.insert(project_dir.to_string());
    page_dirs.extend(pages.iter().map(|p| np::dirname(p)));
    let mut transforms: Vec<&str> = CSS_PROP_TRANSFORMS.to_vec();
    transforms.sort();
    for transform in transforms {
        for dir in &page_dirs {
            if let Some(installed) = crate::discovery::paths::find_installed_package(dir, transform, usize::MAX) {
                return Some(BuildRuntime { file: installed, transform: Some(transform.to_string()), installed: true });
            }
        }
    }
    None
}

/// `readConfigs(pages)`: the configs TypeScript reads for the pages, and each
/// page's config.
struct Configs {
    configs: IndexMap<String, Map<String, Value>>,
    config_of: HashMap<String, String>,
}

fn read_configs(pages: &[String]) -> Configs {
    let mut configs = IndexMap::new();
    let mut config_of = HashMap::new();
    for file in pages {
        let (config_file, options) = super::ts_paths::compiler_options_for(file).unwrap_or_default();
        configs.insert(config_file.clone(), options);
        config_of.insert(file.clone(), config_file);
    }
    Configs { configs, config_of }
}

/// `jsxRuntimeCheck(pages, projectDir)`: the pages' configs, or why their
/// props are not judged.
fn jsx_runtime_check(pages: &[String], project_dir: &str) -> Result<Configs, String> {
    let read = read_configs(pages);
    for options in read.configs.values() {
        if let Some(runtime) = other_jsx_runtime(options) {
            return Err(format!("the project compiles JSX with `{runtime}`, which can give every component props of its own"));
        }
    }
    match build_jsx_runtime(pages, project_dir) {
        Some(BuildRuntime { transform: Some(transform), installed, .. }) => Err(format!(
            "{}, which compiles a `css` prop that every component can take",
            if installed { format!("`{transform}` is installed") } else { format!("the project depends on `{transform}`") }
        )),
        Some(build) => Err(format!(
            "the build config `{}` sets another JSX runtime or compiles a `css` prop, which can give every component props of its own",
            np::relative(project_dir, &build.file)
        )),
        None => Ok(read),
    }
}

/// `readCoreDocs(component, names, cwd, COMPONENT_BATCH_SELECTOR_LIMIT)`: each
/// component's documented prop names (`propNamesOf`), read in batches from
/// the Core of `cwd`. None when a read fails.
pub fn read_core_docs(names: &[String], cwd: &str) -> Option<HashMap<String, Vec<String>>> {
    use crate::commands::component::api;
    let mut documented = HashMap::new();
    for batch in names.chunks(api::COMPONENT_BATCH_SELECTOR_LIMIT) {
        let options = api::Options {
            cwd: std::path::PathBuf::from(cwd),
            cli_root: crate::cli::env::cli_root(),
            package: Some(CORE_PACKAGE.to_string()),
            props: true,
            ..Default::default()
        };
        let read = api::component(&api::Name::Many(batch.to_vec()), &options).ok()?.to_json();
        let results = read.get("data").and_then(|d| d.get("results")).and_then(|r| r.as_array()).cloned().unwrap_or_default();
        for each in results {
            if each.get("status").and_then(|s| s.as_str()) != Some("found") {
                continue;
            }
            let Some(Value::Array(props)) = each.get("result").and_then(|r| r.get("data")) else { continue };
            let Some(selector) = each.get("selector").and_then(|s| s.as_str()) else { continue };
            let names: Vec<String> = props.iter().filter_map(|p| p.get("name").and_then(|n| n.as_str())).filter(|n| !n.is_empty()).map(String::from).collect();
            documented.insert(selector.to_string(), names);
        }
    }
    Some(documented)
}

/// `judgeCoreProps({..., runtimeFirst: true})`, as doctor calls it. None when
/// the read fails.
fn judge_core_props(project_dir: &str, uses: &[PropUse], pages: &[String], jsx_declarations: Option<&[String]>, runtime_first: bool) -> Option<Judged> {
    // Each page is read as TypeScript reads it, with Core found from the
    // page's own folder.
    let core_from: RefCell<HashMap<String, Option<String>>> = RefCell::new(HashMap::new());
    let core_dir_from = |dir: &str| -> Option<String> {
        if let Some(kept) = core_from.borrow().get(dir) {
            return kept.clone();
        }
        let found = crate::discovery::paths::find_installed_package(dir, CORE_PACKAGE, usize::MAX);
        let real = found.as_ref().map(|f| np::realpath(f).unwrap_or_else(|| f.clone()));
        core_from.borrow_mut().insert(dir.to_string(), real.clone());
        real
    };
    let no_core = || judged_not_checked("Core is not installed where the pages that import it can find it", CORE_FIX);
    // Doctor says pages that find no installed Core, and a project on another
    // JSX runtime, are not checked whatever the pages hold.
    if runtime_first && !pages.is_empty() && pages.iter().all(|page| core_dir_from(&np::dirname(page)).is_none()) {
        return Some(no_core());
    }
    let early = if runtime_first {
        match jsx_runtime_check(pages, project_dir) {
            Ok(config) => Some(config),
            Err(reason) => return Some(judged_not_checked(&reason, "")),
        }
    } else {
        None
    };
    // A component Core's docs do not describe is not judged.
    let mut by_core: IndexMap<String, (String, Vec<&PropUse>)> = IndexMap::new();
    for prop_use in uses {
        let from = np::dirname(&prop_use.path);
        // A page without installed Core reads the docs of the Core it
        // renders with, found from its folder.
        let core_dir = match core_dir_from(&from) {
            Some(d) => d,
            None if runtime_first => continue,
            None => String::new(),
        };
        by_core.entry(core_dir).or_insert_with(|| (from, vec![])).1.push(prop_use);
    }
    let mut documented_by: HashMap<String, HashMap<String, Vec<String>>> = HashMap::new();
    let mut candidates: Vec<&PropUse> = Vec::new();
    for (core_dir, (from, group)) in &by_core {
        let mut names: IndexSet<String> = IndexSet::new();
        names.extend(group.iter().map(|u| u.component.clone()));
        let names: Vec<String> = names.into_iter().collect();
        let documented = read_core_docs(&names, from)?;
        for prop_use in group {
            if let Some(props) = documented.get(&prop_use.component) {
                if !props.contains(&prop_use.prop) {
                    candidates.push(prop_use);
                }
            }
        }
        documented_by.insert(core_dir.clone(), documented);
    }
    // A page whose config maps a Core module path elsewhere reads another
    // module, so it is not judged.
    let judged: Vec<&PropUse> = candidates.into_iter().filter(|u| !super::ts_paths::project_maps_import(&u.source, &u.path)).collect();
    if judged.is_empty() {
        return Some(Judged { found: vec![], skipped: None, reason: None });
    }
    let judged: Vec<&PropUse> = judged.into_iter().filter(|u| core_dir_from(&np::dirname(&u.path)).is_some()).collect();
    if judged.is_empty() {
        return Some(if pages.iter().any(|page| core_dir_from(&np::dirname(page)).is_some()) { Judged { found: vec![], skipped: None, reason: None } } else { no_core() });
    }
    let config = match early {
        Some(config) => config,
        None => match jsx_runtime_check(pages, project_dir) {
            Ok(config) => config,
            Err(reason) => return Some(judged_not_checked(&reason, "")),
        },
    };
    if !runtime_first {
        match super::ts::find_typescript(&[project_dir]) {
            None => {
                return Some(Judged {
                    found: vec![],
                    skipped: Some(format!("TypeScript is not installed in this project, so the props were not checked. {}", super::ts::TYPESCRIPT_FIX)),
                    reason: Some("TypeScript is not installed here, so the props were not checked.".into()),
                })
            }
            Some(super::ts::Found::Unusable(version)) => {
                return Some(Judged { found: vec![], skipped: Some(super::ts::unusable_reason(&version, "the props were not checked")), reason: None })
            }
            Some(super::ts::Found::Module { .. }) => {}
        }
    }
    // Without the project's declarations, they are read here.
    let listed;
    let jsx_declarations: &[String] = match jsx_declarations {
        Some(d) => d,
        None => {
            let files = list_project_source_files(project_dir, "", ListOptions::default());
            if files.len() >= SOURCE_FILE_LIMIT {
                return Some(judged_not_checked("the project has more source files than are read", ""));
            }
            listed = files.into_iter().filter(|f| std::fs::read_to_string(f).map_or(false, |t| widens_jsx(f, &t))).collect::<Vec<_>>();
            &listed
        }
    };
    struct Group<'u> {
        config_file: String,
        core_dir: String,
        from: String,
        uses: Vec<&'u PropUse>,
    }
    let mut groups: IndexMap<String, Group> = IndexMap::new();
    for prop_use in judged {
        let from = np::dirname(&prop_use.path);
        let core_dir = core_dir_from(&from).unwrap_or_default();
        let config_file = config.config_of.get(&prop_use.path).cloned().unwrap_or_default();
        groups
            .entry(format!("{config_file}\0{core_dir}"))
            .or_insert_with(|| Group { config_file, core_dir, from, uses: vec![] })
            .uses
            .push(prop_use);
    }
    let read = super::ts::with_typescript(&[project_dir], |t, _version| -> Judged {
        let mut found: Vec<UnknownCoreProp> = Vec::new();
        for group in groups.values() {
            let empty = HashMap::new();
            let documented = documented_by.get(&group.core_dir).unwrap_or(&empty);
            // What augments Core for a page: the project's files and installed
            // packages, and those of the page's own package.
            let member_dir = crate::discovery::paths::find_package_root(&group.from).unwrap_or_else(|| project_dir.to_string());
            let first = &group.uses[0].path;
            let mut reads = vec![super::core_augmentation::project_augmentations(project_dir, first)];
            if member_dir != project_dir {
                reads.push(super::core_augmentation::project_augmentations(&member_dir, first));
            }
            if reads.iter().any(|r| !r.complete) {
                return judged_not_checked("the files that may add to Core's types could not all be read", "");
            }
            let mut augmentations: IndexSet<String> = IndexSet::new();
            augmentations.extend(reads.into_iter().flat_map(|r| r.files));
            let mut asked: IndexMap<String, IndexSet<String>> = IndexMap::new();
            let mut sources: IndexMap<String, String> = IndexMap::new();
            for prop_use in &group.uses {
                asked.entry(prop_use.component.clone()).or_default().insert(prop_use.prop.clone());
                sources.entry(prop_use.component.clone()).or_insert_with(|| prop_use.source.clone());
            }
            let roots: Vec<String> = augmentations.into_iter().chain(jsx_declarations.iter().cloned()).collect();
            let no_options = Map::new();
            let config_dir = if group.config_file.is_empty() { group.from.clone() } else { np::dirname(&group.config_file) };
            let types = super::ts::core_prop_types::read_core_prop_types(
                t,
                &super::ts::core_prop_types::Input {
                    project_dir: &group.from,
                    config_dir: &config_dir,
                    options: config.configs.get(&group.config_file).unwrap_or(&no_options),
                    augmentations: &roots,
                    props: &asked,
                    sources: &sources,
                    config_file: Some(group.config_file.as_str()).filter(|f| !f.is_empty()),
                },
            );
            if let Some(unread) = &types.unread {
                return judged_not_checked(unread, types.unread_fix.as_deref().unwrap_or(""));
            }
            for prop_use in &group.uses {
                if types.attributes.contains(&prop_use.prop) || types.takes.get(&prop_use.component).and_then(|v| v.get(&prop_use.prop)) != Some(&false) {
                    continue;
                }
                found.push(UnknownCoreProp {
                    file: prop_use.file.clone(),
                    line: prop_use.line,
                    column: prop_use.column,
                    component: prop_use.component.clone(),
                    prop: prop_use.prop.clone(),
                    suggestion: closest_prop(&prop_use.prop, documented.get(&prop_use.component).map(Vec::as_slice).unwrap_or(&[])),
                });
            }
        }
        found.sort_by(|a, b| compare_text(&a.file, &b.file).then(a.line.cmp(&b.line)).then(a.column.cmp(&b.column)));
        Judged { found, skipped: None, reason: None }
    });
    match read {
        Ok(judged) => Some(judged),
        Err(Some(version)) => Some(Judged { found: vec![], skipped: Some(super::ts::unusable_reason(&version, "the props were not checked")), reason: None }),
        Err(None) if !runtime_first => Some(Judged {
            found: vec![],
            skipped: Some(format!("TypeScript is not installed in this project, so the props were not checked. {}", super::ts::TYPESCRIPT_FIX)),
            reason: Some("TypeScript is not installed here, so the props were not checked.".into()),
        }),
        Err(None) => None,
    }
}

/// `closestProp(name, props)`: the documented prop with the same words (in
/// another order or case, with a plural `s`, or with the `is` or `has` Core
/// puts in front of a yes-or-no prop). None when no prop has them.
fn closest_prop(name: &str, props: &[String]) -> Option<String> {
    let key = |text: &str| -> String {
        let mut words: Vec<String> = name_words(text)
            .into_iter()
            .filter(|w| w != "is" && w != "has")
            .map(|w| if w.len() > 3 { w.strip_suffix('s').map(String::from).unwrap_or(w) } else { w })
            .collect();
        words.sort();
        words.join(" ")
    };
    let wanted = key(name);
    order_by_affinity(name, props, &|p: &String| vec![p.clone()], false, false).into_iter().find(|p| p != name && key(p) == wanted)
}

/// How many props the warning names before it counts the rest.
const PROPS_NAMED: usize = 8;

/// `checkCoreProps(ctx)`.
pub fn check_core_props(scan: &CorePropsScan) -> Check {
    let id = "core-props";
    let label = "Core props";
    if let Some(skipped) = &scan.skipped {
        return Check::new(id, label, Status::Info, format!("Not checked: {skipped}"));
    }
    let count = scan.found.len();
    if count == 0 {
        return Check::new(
            id,
            label,
            Status::Pass,
            format!("No prop was found that a Core component does not take ({} prop{} read).", scan.uses, if scan.uses == 1 { "" } else { "s" }),
        );
    }
    let named: Vec<String> = scan
        .found
        .iter()
        .take(PROPS_NAMED)
        .map(|u| {
            format!(
                "{}:{} {} has no `{}`{}",
                u.file,
                u.line,
                u.component,
                u.prop,
                u.suggestion.as_ref().map(|s| format!(" (did you mean `{s}`?)")).unwrap_or_default()
            )
        })
        .collect();
    let rest = count - named.len();
    Check::new(
        id,
        label,
        Status::Warn,
        format!(
            "{count} prop{} a Core component does not take: {}{}.",
            if count == 1 { "" } else { "s" },
            named.join(", "),
            if rest > 0 { format!(", and {rest} more") } else { String::new() }
        ),
    )
    .fix("Give each component a prop it takes: `astryx component <Name>` lists them. A prop the component does not take does nothing.")
}

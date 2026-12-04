//! The components a template names for one `astryx component` read:
//! `loadComponentLookup` (api/template/_adapter.mjs) and
//! `answeredComponentsInSource` (foundation/discovery/template-adapter.mjs).

use crate::commands::component::api::{self as component_api, ExternalPackage, Options};
use crate::commands::component::deps::{self, LoadedIntegration};
use crate::discovery::component_discovery::CORE_PACKAGE;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// How `astryx component` reads the project's components.
pub struct ComponentLookup {
    /// Read from the list `astryx component --list` keeps (no integration),
    /// else every name is looked up whole.
    listed: bool,
    /// In a project with an integration each name reads as `<package>/<Name>`.
    pub qualified: bool,
    /// False for a project whose components cannot be read: it answers no name.
    readable: bool,
    /// The Core whose components the run reads; None off Core.
    core_dir: Option<PathBuf>,
    cwd: PathBuf,
    integrations: Vec<LoadedIntegration>,
    owners: RefCell<HashMap<String, Vec<String>>>,
    looked: RefCell<HashMap<String, Vec<String>>>,
    listed_by: HashMap<String, HashSet<String>>,
    externals: RefCell<Option<Vec<ExternalPackage>>>,
}

impl ComponentLookup {
    /// A project whose components cannot be read answers no name.
    pub fn none() -> Self {
        ComponentLookup {
            listed: true,
            qualified: false,
            readable: false,
            core_dir: None,
            cwd: PathBuf::new(),
            integrations: Vec::new(),
            owners: RefCell::new(HashMap::new()),
            looked: RefCell::new(HashMap::new()),
            listed_by: HashMap::new(),
            externals: RefCell::new(None),
        }
    }

    fn externals(&self) -> Vec<ExternalPackage> {
        self.externals.borrow_mut().get_or_insert_with(|| component_api::discover_external_packages(&self.cwd)).clone()
    }

    /// `ownersOf(name)`: the packages whose doc `astryx component <name>`
    /// reads for a name.
    pub fn owners_of(&self, name: &str) -> Vec<String> {
        let memo = if self.listed { &self.owners } else { &self.looked };
        if let Some(known) = memo.borrow().get(name) {
            return known.clone();
        }
        if !self.readable {
            return Vec::new();
        }
        let mut found: Vec<String> =
            component_api::resolve_owners(self.core_dir.as_deref(), name, &self.integrations).into_iter().map(|o| o.package).collect();
        if found.is_empty() {
            found = self
                .externals()
                .into_iter()
                .filter(|ext| component_api::resolve_legacy_external_doc(ext, name).is_some())
                .map(|ext| ext.name)
                .collect();
        }
        memo.borrow_mut().insert(name.to_string(), found.clone());
        found
    }

    /// `documents(pkg, name)`: whether a package documents a name, as
    /// `ownersOf` answers it.
    pub fn documents(&self, pkg: &str, name: &str) -> bool {
        if !self.readable {
            return false;
        }
        let owner = pkg == CORE_PACKAGE || self.integrations.iter().any(|i| i.name == pkg);
        if owner && self.listed_by.get(pkg).is_some_and(|names| names.contains(name)) {
            return true;
        }
        // Only Core, the integrations and the packages with older component
        // docs can own a name, so any other package documents none.
        if !owner && !self.externals().iter().any(|ext| ext.name == pkg) {
            return false;
        }
        self.owners_of(name).iter().any(|p| p == pkg)
    }
}

/// `loadComponentLookup(cwd)`.
pub fn load_component_lookup(cwd: &Path, cli_root: &Path) -> ComponentLookup {
    let Ok(core_dir) = deps::core_content_dir(cwd) else { return ComponentLookup::none() };
    let opts = Options {
        cwd: cwd.to_path_buf(),
        cli_root: cli_root.to_path_buf(),
        detail: Some("brief".into()),
        ..Default::default()
    };
    let Ok(list) = component_api_list(core_dir.as_deref(), &opts) else { return ComponentLookup::none() };
    let integrations = deps::load_integrations_safely(cwd);
    let mut owners: HashMap<String, Vec<String>> = HashMap::new();
    let mut listed_by: HashMap<String, HashSet<String>> = HashMap::new();
    if let Some(groups) = list.data.get("components").and_then(|c| c.as_object()) {
        for entries in groups.values() {
            for entry in entries.as_array().into_iter().flatten() {
                let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let package = entry.get("package").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let known = owners.entry(name.clone()).or_default();
                if !known.contains(&package) {
                    known.push(package.clone());
                }
                listed_by.entry(package).or_default().insert(name);
            }
        }
    }
    let listed = integrations.is_empty();
    ComponentLookup {
        listed,
        qualified: !listed,
        readable: true,
        core_dir,
        cwd: cwd.to_path_buf(),
        integrations,
        owners: RefCell::new(owners),
        looked: RefCell::new(HashMap::new()),
        listed_by,
        externals: RefCell::new(None),
    }
}

fn component_api_list(core_dir: Option<&Path>, opts: &Options) -> Result<component_api::Response, component_api::ApiError> {
    crate::commands::component::list::component_list(core_dir, opts)
}

/// What a template source names components from: its named imports as
/// (local, module, imported) in source order, and the names of the tags it
/// renders, in the order they open. None for a source that does not parse.
fn template_syntax(src: &str) -> Option<(Vec<(String, String, String)>, Vec<String>)> {
    use oxc::allocator::Allocator;
    use oxc::ast::ast::{ImportDeclarationSpecifier, JSXElementName, JSXOpeningElement, Statement};
    use oxc::parser::Parser;
    use oxc::span::SourceType;
    use oxc_ast_visit::{walk, Visit};

    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, src, SourceType::tsx()).parse();
    if ret.fatal_error {
        return None;
    }
    let mut imports = Vec::new();
    for stmt in &ret.program.body {
        let Statement::ImportDeclaration(imp) = stmt else { continue };
        for sp in imp.specifiers.iter().flatten() {
            if let ImportDeclarationSpecifier::ImportSpecifier(s) = sp {
                imports.push((s.local.name.to_string(), imp.source.value.as_str().unwrap_or("").to_string(), s.imported.name().to_string()));
            }
        }
    }
    struct Tags(Vec<(u32, String)>);
    impl<'a> Visit<'a> for Tags {
        fn visit_jsx_opening_element(&mut self, el: &JSXOpeningElement<'a>) {
            let name = match &el.name {
                JSXElementName::Identifier(i) => Some(i.name.to_string()),
                JSXElementName::IdentifierReference(i) => Some(i.name.to_string()),
                JSXElementName::ThisExpression(_) => Some("this".to_string()),
                _ => None,
            };
            if let Some(n) = name {
                self.0.push((el.span.start, n));
            }
            walk::walk_jsx_opening_element(self, el);
        }
    }
    let mut tags = Tags(Vec::new());
    tags.visit_program(&ret.program);
    tags.0.sort_by_key(|t| t.0);
    Some((imports, tags.0.into_iter().map(|t| t.1).collect()))
}

/// `answeredName`: how `astryx component` reads an imported tag, or None
/// when the package its import names documents no such component.
fn answered_name(module: &str, imported: &str, lookup: &ComponentLookup) -> Option<String> {
    let pkg = crate::commands::experimental::render::page::package_of(module);
    let root = module.rsplit('/').next().unwrap_or("");
    for name in [imported, root] {
        if !imported.starts_with(name) || !lookup.documents(&pkg, name) {
            continue;
        }
        return Some(if lookup.qualified { format!("{pkg}/{name}") } else { name.to_string() });
    }
    None
}

/// `answeredComponentsInSource(src, lookup)`: the components a source renders
/// that `astryx component` answers in the project, in first-use order, each
/// once, in the form that command reads them by.
pub fn answered_components_in_source(src: &str, lookup: &ComponentLookup) -> Vec<String> {
    let Some((imports, tags)) = template_syntax(src) else { return Vec::new() };
    let mut bound: HashMap<String, (String, String)> = HashMap::new();
    for (local, module, imported) in imports {
        bound.insert(local, (module, imported));
    }
    let mut found: Vec<String> = Vec::new();
    for tag in tags {
        let Some((module, imported)) = bound.get(&tag) else { continue };
        if let Some(name) = answered_name(module, imported, lookup) {
            if !found.contains(&name) {
                found.push(name);
            }
        }
    }
    found
}

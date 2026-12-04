//! The imports of the page's own modules, read before the page loads: port
//! of embedded-imports.mjs `moduleImports`, value-uses.mjs `droppedImports`
//! and page-worker.mjs `missingPackages` / `packageResolves`.

use super::page::Served;
use crate::discovery::nodepath as np;
use oxc::allocator::Allocator;
use oxc::ast::ast::{Argument, Expression, ImportDeclarationSpecifier, ImportOrExportKind, Statement};
use oxc::ast_visit::{walk, Visit};
use oxc::parser::{ParseOptions, Parser};
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;
use std::collections::HashSet;

/// One import a module makes.
pub struct ImportRecord {
    pub specifier: String,
    pub type_only: bool,
    pub declaration: bool,
}

fn source_type(file: &str) -> SourceType {
    let lower = file.to_lowercase();
    let st = if lower.ends_with(".ts") || lower.ends_with(".mts") || lower.ends_with(".cts") {
        SourceType::ts()
    } else if lower.ends_with(".tsx") {
        SourceType::tsx()
    } else {
        SourceType::jsx()
    };
    st.with_module(true)
}

struct Records {
    out: Vec<ImportRecord>,
}

impl<'a> Visit<'a> for Records {
    fn visit_import_declaration(&mut self, d: &oxc::ast::ast::ImportDeclaration<'a>) {
        let specs = d.specifiers.as_ref();
        let type_only = d.import_kind == ImportOrExportKind::Type
            || specs.map_or(false, |s| {
                !s.is_empty() && s.iter().all(|x| matches!(x, ImportDeclarationSpecifier::ImportSpecifier(i) if i.import_kind == ImportOrExportKind::Type))
            });
        self.out.push(ImportRecord { specifier: d.source.value.as_str().unwrap_or("").to_string(), type_only, declaration: true });
        walk::walk_import_declaration(self, d);
    }
    fn visit_export_from_declaration(&mut self, d: &oxc::ast::ast::ExportFromDeclaration<'a>) {
        let type_only = d.export_kind == ImportOrExportKind::Type
            || (!d.specifiers.is_empty() && d.specifiers.iter().all(|s| s.export_kind == ImportOrExportKind::Type));
        self.out.push(ImportRecord { specifier: d.source.value.as_str().unwrap_or("").to_string(), type_only, declaration: false });
        walk::walk_export_from_declaration(self, d);
    }
    fn visit_export_all_declaration(&mut self, d: &oxc::ast::ast::ExportAllDeclaration<'a>) {
        let type_only = d.export_kind == ImportOrExportKind::Type;
        self.out.push(ImportRecord { specifier: d.source.value.as_str().unwrap_or("").to_string(), type_only, declaration: false });
        walk::walk_export_all_declaration(self, d);
    }
    fn visit_import_expression(&mut self, e: &oxc::ast::ast::ImportExpression<'a>) {
        if let Some(s) = written(&e.source) {
            self.out.push(ImportRecord { specifier: s, type_only: false, declaration: false });
        }
        walk::walk_import_expression(self, e);
    }
    fn visit_call_expression(&mut self, c: &oxc::ast::ast::CallExpression<'a>) {
        if let Expression::Identifier(id) = &c.callee {
            if id.name == "require" {
                if let Some(arg) = c.arguments.first() {
                    let s = match arg {
                        Argument::StringLiteral(s) => Some(s.value.as_str().unwrap_or("").to_string()),
                        Argument::TemplateLiteral(t) if t.expressions.is_empty() => {
                            t.quasis.first().and_then(|q| q.value.cooked.as_ref()).map(|c| c.as_str().unwrap_or("").to_string())
                        }
                        _ => None,
                    };
                    if let Some(s) = s {
                        self.out.push(ImportRecord { specifier: s, type_only: false, declaration: false });
                    }
                }
            }
        }
        walk::walk_call_expression(self, c);
    }
}

/// `writtenString(node)`: a string literal's value, or a template's with no
/// expressions.
fn written(e: &Expression) -> Option<String> {
    match e {
        Expression::StringLiteral(s) => Some(s.value.as_str().unwrap_or("").to_string()),
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => {
            t.quasis.first().and_then(|q| q.value.cooked.as_ref()).map(|c| c.as_str().unwrap_or("").to_string())
        }
        _ => None,
    }
}

/// `moduleImports(source, file)` with `droppedImports` for a TypeScript
/// file: each import, and the static imports TypeScript drops (used only as
/// types, or not at all).
pub fn module_imports(source: &str, file: &str) -> (Vec<ImportRecord>, HashSet<String>) {
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, source, source_type(file)).with_options(ParseOptions { allow_return_outside_function: true, ..Default::default() }).parse();
    let mut r = Records { out: vec![] };
    r.visit_program(&ret.program);
    let mut dropped = HashSet::new();
    let lower = file.to_lowercase();
    let typed = [".ts", ".tsx", ".mts", ".cts", ".mtsx", ".ctsx"].iter().any(|e| lower.ends_with(e));
    if typed && ret.diagnostics.is_empty() {
        let semantic = SemanticBuilder::new().build(&ret.program).semantic;
        let scoping = semantic.scoping();
        let mut kept = HashSet::new();
        for s in &ret.program.body {
            let Statement::ImportDeclaration(d) = s else { continue };
            let specs: Vec<&ImportDeclarationSpecifier> = d.specifiers.iter().flatten().collect();
            let elided = d.import_kind == ImportOrExportKind::Type
                || (!specs.is_empty()
                    && specs.iter().all(|sp| {
                        let (local, kind) = match sp {
                            ImportDeclarationSpecifier::ImportSpecifier(i) => (&i.local, i.import_kind),
                            ImportDeclarationSpecifier::ImportDefaultSpecifier(i) => (&i.local, ImportOrExportKind::Value),
                            ImportDeclarationSpecifier::ImportNamespaceSpecifier(i) => (&i.local, ImportOrExportKind::Value),
                        };
                        kind == ImportOrExportKind::Type
                            || local.symbol_id.get().map_or(true, |id| !scoping.get_resolved_references(id).any(|r| r.is_value()))
                    }));
            let src = d.source.value.as_str().unwrap_or("").to_string();
            if elided {
                dropped.insert(src);
            } else {
                kept.insert(src);
            }
        }
        for k in kept {
            dropped.remove(&k);
        }
    }
    (r.out, dropped)
}

/// `packageResolves(spec, file)`: whether a package import resolves for the
/// module that makes it.
fn package_resolves(spec: &str, file: &str, served: Option<&Served>, single_copy: &[String]) -> bool {
    let pkg = super::page::package_of(spec);
    if crate::discovery::paths::find_node_modules_package(&np::dirname(file), &pkg).is_some() {
        return true;
    }
    if let Some(s) = served {
        if single_copy.contains(&pkg) {
            return true;
        }
        if super::page::is_served_package(&pkg, &s.integrations) && super::page::resolve_served(spec, file, served).is_some() {
            return true;
        }
    }
    for request in [spec.to_string(), format!("{pkg}/package.json")] {
        if crate::js::resolve::resolve(&request, std::path::Path::new(file), crate::js::resolve::Mode::Cjs).is_ok() {
            return true;
        }
    }
    false
}

/// `missingPackages()`: every package the page's own modules import that
/// does not resolve, sorted.
pub fn missing_packages(
    entry: &str,
    is_local: &dyn Fn(&str) -> bool,
    paths: &[super::ts_paths::PathPattern],
    served: Option<&Served>,
    single_copy: &[String],
) -> Vec<String> {
    let mut missing: Vec<String> = vec![];
    let mut seen: HashSet<String> = HashSet::from([entry.to_string()]);
    let mut queue = std::collections::VecDeque::from([entry.to_string()]);
    let module = regress::Regex::new(r"\.[cm]?[jt]sx?$").unwrap();
    while let Some(file) = queue.pop_front() {
        if module.find(&file).is_none() {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&file) else { continue };
        let (records, dropped) = module_imports(&source, &file);
        for r in records {
            if r.type_only || (r.declaration && dropped.contains(&r.specifier)) {
                continue;
            }
            let raw = r.specifier.split('?').next().unwrap_or("").to_string();
            let target = if raw.starts_with('.') {
                super::ts_paths::existing_file_with(&np::resolve(&[&np::dirname(&file), &raw]), &super::ts_paths::LOAD_EXTENSIONS)
            } else {
                super::ts_paths::resolve_path(paths, &raw)
            };
            if let Some(t) = target.filter(|t| np::is_absolute(t)) {
                if is_local(&t) && seen.insert(t.clone()) {
                    queue.push_back(t);
                }
                continue;
            }
            if raw.starts_with('.') || np::is_absolute(&raw) || super::ts_paths::names_alias(paths, &raw) {
                continue;
            }
            if regress::Regex::new(r"^[@~#]\/|^#").unwrap().find(&raw).is_some() {
                continue;
            }
            let first = raw.split('/').next().unwrap_or("");
            if raw.starts_with("node:") || super::script::BUILTIN_MODULES.contains(&first) {
                continue;
            }
            if regress::Regex::with_flags(r"\.(css|scss|sass|less|styl)$", "i").unwrap().find(&raw).is_some() {
                continue;
            }
            if !package_resolves(&raw, &file, served, single_copy) {
                let pkg = super::page::package_of(&raw);
                if !missing.contains(&pkg) {
                    missing.push(pkg);
                }
            }
        }
    }
    missing.sort_by(|a, b| crate::text::code_unit_cmp(a, b));
    missing
}

/// The calls a module makes to ask a media query in JavaScript, as the
/// screen-query warning names them (page-worker.mjs `screenQuery`): Core's
/// `useMediaQuery`, or `matchMedia` (bare and unbound, or on an object),
/// with its query, in the order the module makes them.
pub fn screen_queries(source: &str, file: &str) -> Vec<String> {
    use oxc::ast::ast::{CallExpression, ChainElement};
    use oxc::span::GetSpan;
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, source, source_type(file)).parse();
    if !ret.diagnostics.is_empty() {
        return vec![];
    }
    let semantic = SemanticBuilder::new().build(&ret.program).semantic;
    let scoping = semantic.scoping();
    const SOURCES: [&str; 2] = ["@astryxdesign/core", "@astryxdesign/core/hooks"];
    // Each local name bound to Core's hook, and each namespace of Core.
    let mut hook_symbols = vec![];
    let mut namespace_symbols = vec![];
    for s in &ret.program.body {
        let Statement::ImportDeclaration(d) = s else { continue };
        if !SOURCES.contains(&d.source.value.as_str().unwrap_or("")) {
            continue;
        }
        for sp in d.specifiers.iter().flatten() {
            match sp {
                ImportDeclarationSpecifier::ImportSpecifier(i) if i.imported.name() == "useMediaQuery" => {
                    if let Some(id) = i.local.symbol_id.get() {
                        hook_symbols.push(id);
                    }
                }
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(n) => {
                    if let Some(id) = n.local.symbol_id.get() {
                        namespace_symbols.push(id);
                    }
                }
                _ => {}
            }
        }
    }
    struct V<'s, 'a> {
        source: &'s str,
        scoping: &'s oxc::semantic::Scoping,
        hooks: &'s [oxc::semantic::SymbolId],
        namespaces: &'s [oxc::semantic::SymbolId],
        out: Vec<String>,
        _a: std::marker::PhantomData<&'a ()>,
    }
    impl<'s, 'a> V<'s, 'a> {
        fn symbol_of(&self, id: &oxc::ast::ast::IdentifierReference) -> Option<oxc::semantic::SymbolId> {
            id.reference_id.get().and_then(|r| self.scoping.get_reference(r).symbol_id())
        }
        fn check(&mut self, callee: &Expression, args: &oxc::allocator::Vec<Argument>) {
            let mut name = None;
            match callee {
                Expression::Identifier(id) => {
                    let sym = self.symbol_of(id);
                    if sym.is_none() && id.name == "matchMedia" {
                        name = Some("matchMedia");
                    } else if sym.map_or(false, |s| self.hooks.contains(&s)) {
                        name = Some("useMediaQuery");
                    }
                }
                Expression::StaticMemberExpression(m) => {
                    if m.property.name == "matchMedia" {
                        name = Some("matchMedia");
                    } else if m.property.name == "useMediaQuery" {
                        if let Expression::Identifier(o) = &m.object {
                            if self.symbol_of(o).map_or(false, |s| self.namespaces.contains(&s)) {
                                name = Some("useMediaQuery");
                            }
                        }
                    }
                }
                Expression::ChainExpression(c) => {
                    if let ChainElement::StaticMemberExpression(m) = &c.expression {
                        if m.property.name == "matchMedia" {
                            name = Some("matchMedia");
                        }
                    }
                }
                _ => {}
            }
            let Some(name) = name else { return };
            let query = match args.first() {
                None => String::new(),
                Some(Argument::StringLiteral(s)) => {
                    let json = crate::json::stringify(&crate::json::Value::String(s.value.as_str().unwrap_or("").to_string()), 0);
                    format!("'{}'", &json[1..json.len() - 1])
                }
                Some(Argument::TemplateLiteral(t)) if t.expressions.is_empty() => {
                    format!("'{}'", t.quasis.first().and_then(|q| q.value.cooked.as_ref()).map(|c| c.as_str().unwrap_or("").to_string()).unwrap_or_default())
                }
                Some(a) => {
                    let sp = a.span();
                    self.source[sp.start as usize..sp.end as usize].to_string()
                }
            };
            self.out.push(format!("{name}({query})"));
        }
    }
    impl<'s, 'a> Visit<'a> for V<'s, 'a> {
        fn visit_call_expression(&mut self, c: &CallExpression<'a>) {
            self.check(&c.callee, &c.arguments);
            walk::walk_call_expression(self, c);
        }
    }
    let mut v = V { source, scoping, hooks: &hook_symbols, namespaces: &namespace_symbols, out: vec![], _a: std::marker::PhantomData };
    v.visit_program(&ret.program);
    v.out
}

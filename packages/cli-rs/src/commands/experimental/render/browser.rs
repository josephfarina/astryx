//! The page's own modules as the page's script loads them: port of
//! page-worker.mjs `compilePageModule(source, filename, true)` (its alias
//! plugin, its page plugin in browser mode, and StyleX), `browserSource`,
//! `browserPackageDir` and `describeFile`.

use super::page::{asset_data_uri, is_asset_path, sha256_hex, RenderError, Served};
use super::script::{Compiled, CARRIED_MODULE};
use super::ts_paths::{existing_file_with as existing_file, resolve_path, PathPattern, LOAD_EXTENSIONS};
use crate::discovery::nodepath as np;
use oxc::allocator::Allocator;
use oxc::ast::ast::{Argument, Expression, ImportDeclarationSpecifier, Statement};
use oxc::ast_visit::{walk, Visit};
use oxc::parser::Parser;
use oxc::span::{GetSpan, SourceType};

const NODE_MODULES: &str = "/node_modules/";

/// What the browser half of the worker knows of the page.
pub struct PageScope {
    pub entry: String,
    /// The folder the page's own modules live under (`scope`).
    pub scope: String,
    pub root: String,
    pub paths: Vec<PathPattern>,
}

impl PageScope {
    /// `isLocal(file)`.
    pub fn is_local(&self, file: &str) -> bool {
        let prefix = if self.scope.ends_with('/') { self.scope.clone() } else { format!("{}/", self.scope) };
        !file.contains(NODE_MODULES) && (file == self.entry || file.starts_with(&prefix))
    }

    /// The files `compilePageModule` compiles: the page's own, and, when
    /// the project has path aliases, every module outside node_modules.
    pub fn is_page_file(&self, file: &str) -> bool {
        self.is_local(file) || (!self.paths.is_empty() && !file.contains(NODE_MODULES) && script_ext(file))
    }

    /// `describeFile(file)`: a file named for a message.
    pub fn describe(&self, file: &str) -> String {
        match file.rfind(NODE_MODULES) {
            None => np::relative(&np::dirname(&self.entry), file),
            Some(at) => {
                let parts: Vec<&str> = file[at + NODE_MODULES.len()..].split('/').collect();
                if parts[0].starts_with('@') && parts.len() > 1 {
                    format!("{}/{}", parts[0], parts[1])
                } else {
                    parts[0].to_string()
                }
            }
        }
    }

    /// The `resolveFile` of the bundle: a relative import with the
    /// extensions the server tries.
    pub fn resolve_file(name: &str, dir: &str) -> Option<String> {
        existing_file(&np::resolve(&[dir, name]), &LOAD_EXTENSIONS)
    }
}

fn script_ext(file: &str) -> bool {
    [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts"].iter().any(|e| file.ends_with(e))
}

/// The esbuild loader a compiled module takes.
fn loader_of(file: &str) -> &'static str {
    let tsx = [".tsx", ".ctsx", ".mtsx"].iter().any(|e| file.ends_with(e));
    let ts = [".ts", ".cts", ".mts"].iter().any(|e| file.ends_with(e));
    if tsx {
        "tsx"
    } else if ts {
        "ts"
    } else {
        "jsx"
    }
}

/// `browserPackageDir(name, importerDir)`.
pub fn browser_package_dir(name: &str, importer_dir: &str, served: Option<&Served>, single_copy: &[String]) -> Option<String> {
    let served = served?;
    let pkg = super::page::package_of(name);
    if single_copy.contains(&pkg) {
        return Some(served.dir.clone());
    }
    if crate::discovery::paths::find_node_modules_package(importer_dir, &pkg).is_none() && super::page::is_served_package(&pkg, &served.integrations) {
        return Some(served.dir.clone());
    }
    None
}

/// An edit to a module's text: the span replaced and its new text.
struct Edit {
    start: u32,
    end: u32,
    text: String,
}

fn quote(s: &str) -> String {
    crate::json::stringify(&crate::json::Value::String(s.to_string()), 0)
}

/// The alias plugin's `point`: the file an alias places, or the TypeScript
/// source a relative `.js`-family name stands for.
fn point(value: &str, from: &str, paths: &[PathPattern]) -> Option<String> {
    if let Some(file) = resolve_path(paths, value) {
        return Some(file);
    }
    typescript_source_of(value, from)
}

/// `typeScriptSourceOf(spec, from)`.
fn typescript_source_of(spec: &str, from: &str) -> Option<String> {
    if !spec.starts_with('.') || spec.contains('?') {
        return None;
    }
    let written = np::resolve(&[&np::dirname(from), spec]);
    let file = existing_file(&written, &[])?;
    (file != written).then_some(file)
}

/// The import sources a module's alias plugin points elsewhere: export
/// sources, `import()` and `require()` arguments.
struct Sources<'p> {
    edits: Vec<Edit>,
    from: &'p str,
    paths: &'p [PathPattern],
}

impl<'a> Visit<'a> for Sources<'_> {
    fn visit_export_from_declaration(&mut self, d: &oxc::ast::ast::ExportFromDeclaration<'a>) {
        if let Some(f) = point(d.source.value.as_str().unwrap_or(""), self.from, self.paths) {
            self.edits.push(Edit { start: d.source.span.start, end: d.source.span.end, text: quote(&f) });
        }
        walk::walk_export_from_declaration(self, d);
    }
    fn visit_export_all_declaration(&mut self, d: &oxc::ast::ast::ExportAllDeclaration<'a>) {
        if let Some(f) = point(d.source.value.as_str().unwrap_or(""), self.from, self.paths) {
            self.edits.push(Edit { start: d.source.span.start, end: d.source.span.end, text: quote(&f) });
        }
        walk::walk_export_all_declaration(self, d);
    }
    fn visit_import_expression(&mut self, e: &oxc::ast::ast::ImportExpression<'a>) {
        if let Expression::StringLiteral(s) = &e.source {
            if let Some(f) = point(s.value.as_str().unwrap_or(""), self.from, self.paths) {
                self.edits.push(Edit { start: s.span.start, end: s.span.end, text: quote(&f) });
            }
        }
        walk::walk_import_expression(self, e);
    }
    fn visit_call_expression(&mut self, c: &oxc::ast::ast::CallExpression<'a>) {
        if let Expression::Identifier(id) = &c.callee {
            if id.name == "require" {
                if let Some(Argument::StringLiteral(s)) = c.arguments.first() {
                    if let Some(f) = point(s.value.as_str().unwrap_or(""), self.from, self.paths) {
                        self.edits.push(Edit { start: s.span.start, end: s.span.end, text: quote(&f) });
                    }
                }
            }
        }
        walk::walk_call_expression(self, c);
    }
}

fn apply(text: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|e| (e.start, e.end));
    let mut out = String::with_capacity(text.len());
    let mut at = 0usize;
    for e in edits {
        let (s, t) = (e.start as usize, e.end as usize);
        if s < at {
            continue;
        }
        out.push_str(&text[at..s]);
        out.push_str(&e.text);
        at = t;
    }
    out.push_str(&text[at..]);
    out
}

fn compile_error(file: &str, source: &str, root: &str) -> RenderError {
    let ts = [".ts", ".tsx", ".mts", ".cts"].iter().any(|e| file.ends_with(e));
    match crate::js::syntax::babel_error(source, ts, true) {
        Some((msg, line, col)) => super::page::rerr(
            "ERR_RENDER_COMPILE",
            format!("The page does not compile ({}, line {line}): {msg} ({line}:{col})", super::worker::site_file(file, root)),
        ),
        None => super::page::rerr("ERR_RENDER_COMPILE", "The page does not compile".to_string()),
    }
}

/// `browserSource(file)`: one of the page's files for the script, compiled
/// as the server compiled it, or `None` for a file esbuild loads itself.
pub fn browser_source(file: &str, page: &PageScope) -> Result<Option<Compiled>, RenderError> {
    let Ok(source) = std::fs::read_to_string(file) else { return Ok(None) };
    if page.is_local(file) && script_ext(file) {
        let compiled = match super::stylex::compile::compile_module(&source, file, &page.root) {
            Ok(Some(c)) => c.source,
            Ok(None) => source.clone(),
            Err(e) => {
                return Err(match e.0.strip_prefix("compile:") {
                    Some(_) => compile_error(file, &source, &page.root),
                    None => super::page::rerr("ERR_RENDER_FAILED", format!("The page threw while rendering: {}", e.0)),
                })
            }
        };
        let text = page_module_for_browser(&compiled, file, page).map_err(|_| compile_error(file, &source, &page.root))?;
        return Ok(Some(Compiled { contents: text, loader: loader_of(file) }));
    }
    if !script_ext(file) {
        return Ok(None);
    }
    if !page.paths.is_empty() && !file.contains(NODE_MODULES) {
        let text = aliased_module(&source, file, page).unwrap_or(source);
        return Ok(Some(Compiled { contents: text, loader: loader_of(file) }));
    }
    Ok(None)
}

fn parse_kind(file: &str) -> SourceType {
    SourceType::from_path(file).unwrap_or_else(|_| SourceType::tsx()).with_jsx(true).with_module(true)
}

/// A module outside the page's own files that a path alias may reach: only
/// its alias plugin runs.
fn aliased_module(source: &str, file: &str, page: &PageScope) -> Option<String> {
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, source, parse_kind(file)).parse();
    if !ret.diagnostics.is_empty() {
        return None;
    }
    let mut v = Sources { edits: vec![], from: file, paths: &page.paths };
    for s in &ret.program.body {
        if let Statement::ImportDeclaration(d) = s {
            if let Some(f) = point(d.source.value.as_str().unwrap_or(""), file, &page.paths) {
                v.edits.push(Edit { start: d.source.span.start, end: d.source.span.end, text: quote(&f) });
            }
        }
    }
    v.visit_program(&ret.program);
    Some(apply(source, v.edits))
}

/// The page plugin in browser mode, with the alias plugin before it: each
/// stylesheet import goes (its rules are in the page), an image import reads
/// the carried file, and `?raw` gives the file's text.
fn page_module_for_browser(text: &str, file: &str, page: &PageScope) -> Result<String, ()> {
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, text, parse_kind(file)).parse();
    if !ret.diagnostics.is_empty() {
        return Err(());
    }
    let program = &ret.program;
    let dir = np::dirname(file);
    let mut v = Sources { edits: vec![], from: file, paths: &page.paths };
    let mut needs_carried = false;
    let has_carried_binding = text.contains("__astryxCarried");
    for s in &program.body {
        let Statement::ImportDeclaration(d) = s else { continue };
        let spec = d.source.value.as_str().unwrap_or("");
        let raw = spec.split('?').next().unwrap_or("").to_string();
        let aliased = resolve_path(&page.paths, &raw);
        let lower_raw = raw.to_lowercase();
        let content = [".css", ".scss", ".sass", ".less", ".json"].iter().any(|e| lower_raw.ends_with(e)) || is_asset_path(&raw);
        let bare = match &aliased {
            Some(f) if content => f.clone(),
            _ => raw.clone(),
        };
        let query = spec.find('?').map(|i| &spec[i + 1..]).unwrap_or("");
        let target = aliased.clone().unwrap_or_else(|| raw.clone());
        let span = d.span;
        let relative = |p: &str| p.starts_with('.') || np::is_absolute(p);
        if !query.is_empty() && relative(&target) {
            let f = np::resolve(&[&dir, &target]);
            if query == "raw" || (query == "inline" && target.to_lowercase().ends_with(".css")) {
                let content = std::fs::read_to_string(&f).unwrap_or_default();
                let lit = quote(&content);
                let declarators: Vec<String> = d
                    .specifiers
                    .iter()
                    .flatten()
                    .map(|sp| match sp {
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(n) => format!("{} = {{ default: {lit} }}", n.local.name),
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(n) => format!("{} = {lit}", n.local.name),
                        ImportDeclarationSpecifier::ImportSpecifier(n) => {
                            if n.imported.name() == "default" {
                                format!("{} = {lit}", n.local.name)
                            } else {
                                format!("{} = undefined", n.local.name)
                            }
                        }
                    })
                    .collect();
                let replacement = if declarators.is_empty() { String::new() } else { format!("const {};", declarators.join(", ")) };
                v.edits.push(Edit { start: span.start, end: span.end, text: replacement });
                continue;
            }
        }
        let lower = bare.to_lowercase();
        if [".css", ".scss", ".sass", ".less"].iter().any(|e| lower.ends_with(e)) {
            v.edits.push(Edit { start: span.start, end: span.end, text: String::new() });
            continue;
        }
        if is_asset_path(&bare) && relative(&bare) {
            let f = np::resolve(&[&dir, &bare]);
            let default = d.specifiers.iter().flatten().find_map(|sp| match sp {
                ImportDeclarationSpecifier::ImportDefaultSpecifier(n) => Some(n.local.name.to_string()),
                _ => None,
            });
            let Some(local) = default else {
                v.edits.push(Edit { start: span.start, end: span.end, text: String::new() });
                continue;
            };
            let uri = asset_data_uri(&f).map_err(|_| ())?;
            let base64 = regress::Regex::new(r"^(data:[^,]*;base64),").unwrap().find(&uri).map(|m| uri[m.group(1).unwrap()].to_string());
            let value = match base64 {
                Some(prefix) => {
                    needs_carried = true;
                    let bytes = std::fs::read(&f).unwrap_or_default();
                    format!("__astryxCarried({}, {})", quote(&sha256_hex(&bytes)), quote(&prefix))
                }
                None => quote(&uri),
            };
            v.edits.push(Edit { start: span.start, end: span.end, text: format!("const {local} = {value};") });
            continue;
        }
        if let Some(f) = point(spec, file, &page.paths) {
            v.edits.push(Edit { start: d.source.span.start, end: d.source.span.end, text: quote(&f) });
        }
    }
    v.visit_program(program);
    if needs_carried && !has_carried_binding {
        let at = program.body.first().map_or(text.len() as u32, |s| s.span().start);
        v.edits.push(Edit { start: at, end: at, text: format!("import {{ carried as __astryxCarried }} from {};\n", quote(CARRIED_MODULE)) });
    }
    Ok(apply(text, v.edits))
}

//! `exampleCodeCheck` and `exampleScopeFor`
//! (`foundation/integrations/example-code.mjs`), with the rule a live preview
//! uses to judge one example (`authoring/example/preview.mjs`
//! `previewableExample`): the code compiles as a TSX module, renders
//! something, imports only what a browser can load from the package, and
//! uses only names it defines, imports, or takes from its scope or the
//! JavaScript and browser globals.
//!
//! The reference parser is babel; oxc parses here, and babel's wording for a
//! parse error comes from `crate::js::syntax`.

use crate::discovery::component_discovery as cd;
use crate::discovery::nodepath as np;
use crate::json::{Map, Value};
use oxc::allocator::Allocator;
use oxc::ast::ast::*;
use oxc::parser::{ParseOptions, Parser};
use oxc::semantic::{Scoping, SemanticBuilder};
use oxc::span::{GetSpan, SourceType};
use oxc::syntax::scope::ScopeFlags;
use oxc::syntax::symbol::SymbolFlags;
use oxc_ast_visit::{walk, Visit};
use std::collections::{HashMap, HashSet};

/* ── the scope an example is read against ── */

/// `ExampleScope`.
#[derive(Debug, Clone, Default)]
pub struct ExampleScope {
    pub package_name: String,
    /// (name, import), the package's own documented components.
    pub package_names: Vec<(String, String)>,
    pub core_names: Vec<(String, String)>,
    pub react_names: Vec<String>,
    pub dependencies: Vec<String>,
    pub server_only_modules: Vec<String>,
    pub server_components: Vec<String>,
}

/// The package.json fields whose packages an app installs with a package.
const INSTALLED_WITH: &[&str] = &["dependencies", "peerDependencies", "optionalDependencies"];

/// Packages whose names a scope provides, so an example may import them.
const ALWAYS_IMPORTABLE: &[&str] = &["react", "@astryxdesign/core"];

/// The specifier the `React` namespace binds from.
const REACT: &str = "react";

const CORE_PACKAGE: &str = "@astryxdesign/core";

/// How many files a wildcard `exports` target may be matched against.
const WILDCARD_FILE_LIMIT: usize = 5_000;

/// `packagesInstalledWith(manifest)`.
pub fn packages_installed_with(manifest: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    for field in INSTALLED_WITH {
        if let Some(Value::Object(m)) = manifest.and_then(|m| m.get(*field)) {
            out.extend(m.keys().cloned());
        }
    }
    out
}

fn rel(from: &str, to: &str) -> String {
    np::relative(from, to)
}

/// React's named exports, as the package resolves React: the keys of the
/// `module.exports` `require('react')` returns.
fn react_exports(package_dir: &str) -> Option<Vec<String>> {
    use crate::js::resolve::{resolve, Mode, Resolved};
    let from = std::path::PathBuf::from(np::join2(package_dir, "package.json"));
    let Ok(Resolved::File(file)) = resolve(REACT, &from, Mode::Cjs) else { return None };
    let ns = crate::js::import_module(&file, &crate::js::ImportOptions::default()).ok()?;
    match ns.get("default") {
        Some(Value::Object(m)) if !m.contains_key("__js") => Some(m.keys().cloned().collect()),
        _ => None,
    }
}

/// Each component and hook Core documents, from the Core installed beside
/// the package. None when no Core is installed.
fn core_names(package_dir: &str) -> Option<Vec<(String, String)>> {
    let core = crate::discovery::paths::find_project_core_dir(package_dir)?;
    let core = std::path::Path::new(&core);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let components = cd::discover_components(core);
    let hooks = crate::discovery::hook_discovery::discover_hooks(core);
    for name in components.values().flatten().chain(hooks.values().flatten()) {
        if seen.insert(name.clone()) {
            out.push((name.clone(), CORE_PACKAGE.to_string()));
        }
    }
    Some(out)
}

/// Whether a module imports `server-only`. A file that cannot be read
/// imports nothing.
fn imports_server_only(file: &str) -> bool {
    let Some(text) = np::read_text(file) else { return false };
    text.contains("server-only") && super::public_imports::read_imports(&text).iter().any(|s| s.source == "server-only" && !s.type_only)
}

/// The files under a folder, `node_modules` aside, up to a limit.
fn files_under(dir: &str, out: &mut Vec<String>) {
    let Some(entries) = np::read_dir(dir) else { return };
    for e in entries {
        if out.len() >= WILDCARD_FILE_LIMIT {
            break;
        }
        if e.name == "node_modules" {
            continue;
        }
        let full = np::join2(dir, &e.name);
        if e.is_dir {
            files_under(&full, out);
        } else if e.is_file {
            out.push(full);
        }
    }
}

/// `serverOnlyModules(packageDir, packageName, exportsField)`.
fn server_only_modules(package_dir: &str, package_name: &str, exports: Option<&Value>) -> Vec<String> {
    use super::public_imports::{all_targets, declared_files, subpath_declaration, subpath_in};
    let Some(exports) = exports.filter(|v| !v.is_null()) else { return Vec::new() };
    let mut found: Vec<String> = Vec::new();
    let add = |found: &mut Vec<String>, subpath: &str| {
        let s = if subpath == "." { package_name.to_string() } else { format!("{package_name}{}", &subpath[1..]) };
        if !found.contains(&s) {
            found.push(s);
        }
    };
    let targets = |exports: &Value, subpath: &str| declared_files(package_dir, &subpath_declaration(Some(exports), subpath));
    let keys: Vec<String> = exports.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    if keys.is_empty() || !keys.iter().all(|k| k.starts_with('.')) {
        if targets(exports, ".").iter().any(|f| imports_server_only(f)) {
            add(&mut found, ".");
        }
        return found;
    }
    let map = exports.as_object().unwrap();
    let root = np::resolve1(package_dir);
    for key in &keys {
        if !key.contains('*') {
            if targets(exports, key).iter().any(|f| imports_server_only(f)) {
                add(&mut found, key);
            }
            continue;
        }
        let mut ts = Vec::new();
        all_targets(&map[key.as_str()], &mut ts);
        for target in ts {
            let Some(star) = target.find('*') else { continue };
            if !target.starts_with("./") {
                continue;
            }
            let slash = target[..star].rfind('/').map(|i| i + 1).unwrap_or(0);
            let folder = np::resolve(&[&root, &target[..slash]]);
            if folder != root && !folder.starts_with(&format!("{root}/")) {
                continue;
            }
            let mut files = Vec::new();
            files_under(&folder, &mut files);
            for file in files {
                if !imports_server_only(&file) {
                    continue;
                }
                let mut one = Map::new();
                one.insert(key.clone(), map[key.as_str()].clone());
                let one = Value::Object(one);
                if let Some(subpath) = subpath_in(Some(&one), package_dir, &file) {
                    if targets(exports, &subpath).contains(&file) {
                        add(&mut found, &subpath);
                    }
                }
            }
        }
    }
    found.sort();
    found
}

/// The top-level async functions a module declares, exported or not.
fn async_function_names(file: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    let Some(text) = np::read_text(file) else { return names };
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, &text, SourceType::tsx()).parse();
    if !ret.diagnostics.is_empty() {
        return names;
    }
    for stmt in &ret.program.body {
        let decl: Option<&Declaration> = match stmt {
            Statement::ExportDeclaration(e) => Some(&e.declaration),
            Statement::ExportDefaultDeclaration(e) => {
                if let ExportDefaultDeclarationKind::FunctionDeclaration(f) = &e.declaration {
                    if f.r#async {
                        if let Some(id) = &f.id {
                            names.insert(id.name.to_string());
                        }
                    }
                }
                None
            }
            other => other.as_declaration(),
        };
        match decl {
            Some(Declaration::FunctionDeclaration(f)) if f.r#async => {
                if let Some(id) = &f.id {
                    names.insert(id.name.to_string());
                }
            }
            Some(Declaration::VariableDeclaration(v)) => {
                for d in &v.declarations {
                    let BindingPattern::BindingIdentifier(id) = &d.id else { continue };
                    let is_async = match &d.init {
                        Some(Expression::ArrowFunctionExpression(a)) => a.r#async,
                        Some(Expression::FunctionExpression(f)) => f.r#async,
                        _ => false,
                    };
                    if is_async {
                        names.insert(id.name.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    names
}

/// What `exampleScopeFor` reads.
pub struct ScopeRead {
    pub scope: Option<ExampleScope>,
    pub incomplete: Option<String>,
    /// Each component doc that loaded, by path, in discovery order.
    pub docs: Vec<(String, Value)>,
}

/// `exampleScopeFor(integration)`.
pub fn example_scope_for(integration: &Map<String, Value>) -> ScopeRead {
    let mut docs: Vec<(String, Value)> = Vec::new();
    let package_dir = integration.get("__packageDir").and_then(|v| v.as_str()).map(String::from);
    let manifest = package_dir.as_deref().and_then(|d| np::read_json(&np::join2(d, "package.json"))).filter(|m| m.is_object());
    let package_name = manifest.as_ref().and_then(|m| m.get("name")).and_then(|v| v.as_str()).map(String::from);
    let (Some(package_dir), Some(manifest), Some(package_name)) = (package_dir, manifest, package_name) else {
        return ScopeRead { scope: None, incomplete: None, docs };
    };
    let li = crate::discovery::validate_contributions::loaded_integration(integration);
    let records = cd::discover_integration_components(&li, true);
    for r in &records {
        let key = r.doc_path.to_string_lossy().into_owned();
        if docs.iter().any(|(k, _)| *k == key) {
            continue;
        }
        if let Ok(doc) = cd::load_component_doc_strict(&r.doc_path) {
            if doc.is_object() && !doc.as_object().is_some_and(|m| m.contains_key("__js")) {
                docs.push((key, doc));
            }
        }
    }
    let exports_field = manifest.get("exports").cloned().unwrap_or(Value::Null);
    let react = react_exports(&package_dir);
    let core = core_names(&package_dir);
    let mut sources: HashMap<String, HashSet<String>> = HashMap::new();
    let mut server_components = Vec::new();
    for r in &records {
        let Some(src) = &r.source_path else { continue };
        let src = src.to_string_lossy().into_owned();
        let names = sources.entry(src.clone()).or_insert_with(|| async_function_names(&src));
        if names.contains(&r.name) {
            server_components.push(r.name.clone());
        }
    }
    let package_names = records
        .iter()
        .map(|r| {
            let key = r.doc_path.to_string_lossy();
            let authored = docs.iter().find(|(k, _)| *k == key).and_then(|(_, d)| d.get("import")).and_then(|v| v.as_str());
            let owner = cd::ImportOwner {
                exports_map: Some(exports_field.clone()),
                package_dir: Some(std::path::PathBuf::from(&package_dir)),
                doc_path: Some(r.doc_path.clone()),
                package_name: package_name.clone(),
            };
            (r.name.clone(), cd::resolve_integration_import_path(&owner, &r.name, authored))
        })
        .collect();
    let incomplete = if core.is_none() {
        Some("Core's docs cannot be read beside the package".to_string())
    } else if react.is_none() {
        Some("React cannot be loaded from the package".to_string())
    } else {
        None
    };
    let scope = ExampleScope {
        server_only_modules: server_only_modules(&package_dir, &package_name, Some(&exports_field)),
        package_name,
        package_names,
        core_names: core.unwrap_or_default(),
        react_names: react.unwrap_or_default(),
        dependencies: packages_installed_with(Some(&manifest)),
        server_components,
    };
    ScopeRead { scope: Some(scope), incomplete, docs }
}

/* ── parsing, as babel reads an example ── */

struct ParseError {
    message: String,
    /// Byte offset of the error in the parsed text.
    pos: Option<usize>,
    adjacent: bool,
}

fn parse_options() -> ParseOptions {
    ParseOptions { preserve_parens: false, ..Default::default() }
}

fn parses_clean(text: &str) -> bool {
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, text, SourceType::tsx()).with_options(parse_options()).parse();
    ret.diagnostics.is_empty() && SemanticBuilder::new().with_check_syntax_error(true).build(&ret.program).diagnostics.is_empty()
}

/// The byte offset of a 1-based line and a UTF-16 column.
fn offset_of(text: &str, line: usize, column: usize) -> usize {
    let mut at = 0;
    for _ in 1..line {
        match text[at..].find('\n') {
            Some(i) => at += i + 1,
            None => return text.len(),
        }
    }
    let mut units = 0;
    for (i, c) in text[at..].char_indices() {
        if units >= column {
            return at + i;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// `tryParse(code)`: the text babel's parse reads the same way oxc does, or
/// babel's error.
fn try_parse(code: &str) -> Result<String, ParseError> {
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, code, SourceType::tsx()).with_options(parse_options()).parse();
    if let Some(first) = ret.diagnostics.first() {
        if first.message.starts_with("Adjacent JSX elements") {
            let pos = first.labels.first().map(|l| l.offset() as usize);
            let message = crate::js::syntax::babel_error(code, true, true).map(|(m, _, _)| m).unwrap_or_else(|| first.message.to_string());
            return Err(ParseError { message, pos, adjacent: true });
        }
        if let Some(n) = crate::js::syntax::babel_normalize(code, true, true) {
            if parses_clean(&n) {
                return Ok(n);
            }
        }
    } else if SemanticBuilder::new().with_check_syntax_error(true).build(&ret.program).diagnostics.is_empty() {
        return Ok(code.to_string());
    }
    match crate::js::syntax::babel_error(code, true, true) {
        Some((message, line, column)) => Err(ParseError { message, pos: Some(offset_of(code, line, column)), adjacent: false }),
        None => Ok(code.to_string()),
    }
}

/* ── the module an example stands for ── */

#[derive(Clone)]
enum Piece {
    Added(String),
    Code { text: String, from: usize },
}

struct ExampleModule {
    module: String,
    renders: bool,
    wrapped: bool,
    /// (at in module, from in code, length).
    spans: Vec<(usize, usize, usize)>,
}

impl ExampleModule {
    fn same(module: String, renders: bool) -> ExampleModule {
        ExampleModule { module, renders, wrapped: false, spans: Vec::new() }
    }

    fn to_example(&self, position: usize) -> Option<usize> {
        if !self.wrapped {
            return Some(position);
        }
        self.spans.iter().find(|(at, _, len)| position >= *at && position <= at + len).map(|(at, from, _)| from + position - at)
    }
}

fn is_jsx_statement(s: &Statement) -> bool {
    matches!(s, Statement::ExpressionStatement(e) if matches!(e.expression, Expression::JSXElement(_) | Expression::JSXFragment(_)))
}

fn is_comment_block(s: &Statement) -> bool {
    matches!(s, Statement::BlockStatement(b) if b.body.is_empty())
}

fn is_expression_block(s: &Statement) -> bool {
    matches!(s, Statement::BlockStatement(b) if b.body.len() == 1 && matches!(b.body[0], Statement::ExpressionStatement(_)))
}

fn is_markup_statement(s: &Statement) -> bool {
    is_jsx_statement(s) || is_comment_block(s) || is_expression_block(s)
}

fn trailing_markup_start(body: &[Statement]) -> usize {
    let mut start = body.len();
    while start > 0 && is_markup_statement(&body[start - 1]) {
        start -= 1;
    }
    while start < body.len() && !is_jsx_statement(&body[start]) {
        start += 1;
    }
    start
}

fn markup_piece(code: &str, s: &Statement, offset: usize) -> Piece {
    let span = match s {
        Statement::ExpressionStatement(e) if is_jsx_statement(s) => e.expression.span(),
        other => other.span(),
    };
    Piece::Code { text: code[span.start as usize..span.end as usize].to_string(), from: offset + span.start as usize }
}

fn piece(code: &str, span: oxc::span::Span) -> Piece {
    Piece::Code { text: code[span.start as usize..span.end as usize].to_string(), from: span.start as usize }
}

fn is_default_export(s: &Statement) -> bool {
    match s {
        Statement::ExportDefaultDeclaration(_) => true,
        Statement::ExportNamedDeclaration(e) => e.specifiers.iter().any(|sp| sp.exported.name() == "default"),
        Statement::ExportFromDeclaration(e) => e.specifiers.iter().any(|sp| sp.exported.name() == "default"),
        _ => false,
    }
}

fn is_component_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase()) && chars.any(|c| c.is_ascii_lowercase())
}

const COMPONENT_WRAPPERS: &[&str] = &["memo", "forwardRef", "lazy"];

fn is_component_wrapper(callee: &Expression) -> bool {
    match callee {
        Expression::Identifier(i) => COMPONENT_WRAPPERS.contains(&i.name.as_str()),
        Expression::StaticMemberExpression(m) => {
            matches!(&m.object, Expression::Identifier(o) if o.name == "React") && COMPONENT_WRAPPERS.contains(&m.property.name.as_str())
        }
        _ => false,
    }
}

fn is_component_value(e: Option<&Expression>) -> bool {
    let mut value = e;
    while let Some(v) = value {
        value = match v {
            Expression::TSAsExpression(x) => Some(&x.expression),
            Expression::TSSatisfiesExpression(x) => Some(&x.expression),
            Expression::TSNonNullExpression(x) => Some(&x.expression),
            Expression::ParenthesizedExpression(x) => Some(&x.expression),
            _ => break,
        };
    }
    match value {
        Some(Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_) | Expression::ClassExpression(_)) => true,
        Some(Expression::CallExpression(c)) => {
            is_component_wrapper(&c.callee) && is_component_value(c.arguments.first().and_then(|a| a.as_expression()))
        }
        _ => false,
    }
}

fn declared_component(s: &Statement) -> Option<String> {
    let decl: Option<&Declaration> = match s {
        Statement::ExportDeclaration(e) => Some(&e.declaration),
        other => other.as_declaration(),
    };
    match decl? {
        Declaration::FunctionDeclaration(f) => f.id.as_ref().map(|i| i.name.to_string()).filter(|n| is_component_name(n)),
        Declaration::ClassDeclaration(c) => c.id.as_ref().map(|i| i.name.to_string()).filter(|n| is_component_name(n)),
        Declaration::VariableDeclaration(v) => {
            let first = v.declarations.first()?;
            let BindingPattern::BindingIdentifier(id) = &first.id else { return None };
            (v.declarations.len() == 1 && is_component_name(&id.name) && is_component_value(first.init.as_ref())).then(|| id.name.to_string())
        }
        _ => None,
    }
}

fn fragment(elements: Vec<Piece>) -> Vec<Piece> {
    let mut out = vec![Piece::Added("<>\n".into())];
    out.extend(joined(elements, "\n"));
    out.push(Piece::Added("\n</>".into()));
    out
}

fn joined(pieces: Vec<Piece>, separator: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    for (i, p) in pieces.into_iter().enumerate() {
        if i > 0 {
            out.push(Piece::Added(separator.into()));
        }
        out.push(p);
    }
    out
}

/// What `composed` needs from one statement.
struct StatementPiece {
    /// Stays at module scope: an import or a re-export.
    module_scope: bool,
    /// The text that runs inside the component; None drops it.
    inside: Option<Piece>,
    whole: Piece,
}

fn statement_piece(code: &str, s: &Statement, offset: usize) -> StatementPiece {
    let shift = |p: Piece| match p {
        Piece::Code { text, from } => Piece::Code { text, from: from + offset },
        a => a,
    };
    let whole = shift(piece(code, s.span()));
    match s {
        Statement::ImportDeclaration(_) | Statement::TSImportEqualsDeclaration(_) | Statement::ExportAllDeclaration(_) => {
            StatementPiece { module_scope: true, inside: None, whole }
        }
        Statement::ExportFromDeclaration(_) => StatementPiece { module_scope: true, inside: None, whole },
        Statement::ExportNamedDeclaration(_) => StatementPiece { module_scope: false, inside: None, whole },
        Statement::ExportDeclaration(e) => {
            StatementPiece { module_scope: false, inside: Some(shift(piece(code, e.declaration.span()))), whole }
        }
        _ => StatementPiece { module_scope: false, inside: Some(whole.clone()), whole },
    }
}

fn composed(code: &str, directives: Vec<Piece>, statements: Vec<StatementPiece>, element: Vec<Piece>) -> ExampleModule {
    let used: HashSet<String> =
        crate::doctor_re!(r"\bExample\d*\b", "gu").find_iter(code).map(|m| code[m.range()].to_string()).collect();
    let mut name = "Example".to_string();
    let mut count = 2;
    while used.contains(&name) {
        name = format!("Example{count}");
        count += 1;
    }
    let mut prelude = directives;
    let mut inside = Vec::new();
    for s in statements {
        if s.module_scope {
            prelude.push(s.whole);
        } else if let Some(p) = s.inside {
            inside.push(p);
        }
    }
    let mut pieces = Vec::new();
    let has_prelude = !prelude.is_empty();
    pieces.extend(joined(prelude, "\n"));
    pieces.push(Piece::Added(if has_prelude { "\n\n".into() } else { String::new() }));
    pieces.push(Piece::Added(format!("export default function {name}() {{\n")));
    let has_inside = !inside.is_empty();
    pieces.extend(joined(inside, "\n"));
    pieces.push(Piece::Added(if has_inside { "\n".into() } else { String::new() }));
    pieces.push(Piece::Added("return (\n".into()));
    pieces.extend(element);
    pieces.push(Piece::Added("\n);\n}\n".into()));
    let mut module = String::new();
    let mut spans = Vec::new();
    for p in pieces {
        match p {
            Piece::Added(s) => module.push_str(&s),
            Piece::Code { text, from } => {
                spans.push((module.len(), from, text.len()));
                module.push_str(&text);
            }
        }
    }
    ExampleModule { module, renders: true, wrapped: true, spans }
}

/// The directives and statements of a parsed text, as pieces.
fn read_body<R>(text: &str, f: impl FnOnce(&Program) -> R) -> R {
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, text, SourceType::tsx()).with_options(parse_options()).parse();
    f(&ret.program)
}

/// `moduleFor(code)`.
fn module_for(code: &str) -> Result<ExampleModule, ParseError> {
    match try_parse(code) {
        Ok(text) => Ok(read_body(&text, |program| {
            let body = &program.body;
            if body.iter().any(is_default_export) {
                return ExampleModule::same(text.clone(), true);
            }
            let markup_from = trailing_markup_start(body);
            if markup_from < body.len() {
                let markup: Vec<Piece> = body[markup_from..].iter().map(|s| markup_piece(&text, s, 0)).collect();
                let directives = program.directives.iter().map(|d| piece(&text, d.span)).collect();
                let statements = body[..markup_from].iter().map(|s| statement_piece(&text, s, 0)).collect();
                let element = if markup.len() == 1 { markup } else { fragment(markup) };
                return composed(&text, directives, statements, element);
            }
            if let Some(component) = body.iter().filter_map(declared_component).last() {
                return ExampleModule::same(format!("{text}\n\nexport default {component};\n"), true);
            }
            ExampleModule::same(text.clone(), false)
        })),
        Err(error) => match trailing_siblings(code) {
            Some((directives, statements, elements)) => Ok(composed(code, directives, statements, fragment(elements))),
            None => Err(error),
        },
    }
}

/// `trailingSiblings(code)`.
fn trailing_siblings(code: &str) -> Option<(Vec<Piece>, Vec<StatementPiece>, Vec<Piece>)> {
    let mut directives = Vec::new();
    let mut statements = Vec::new();
    let mut elements = Vec::new();
    let mut offset = 0;
    loop {
        let rest = &code[offset..];
        match try_parse(rest) {
            Ok(text) => {
                if offset == 0 {
                    return None;
                }
                let ok = read_body(&text, |program| {
                    if !program.body.iter().all(is_markup_statement) {
                        return false;
                    }
                    for s in &program.body {
                        elements.push(markup_piece(&text, s, offset));
                    }
                    true
                });
                return ok.then_some((directives, statements, elements));
            }
            Err(error) => {
                let pos = match (error.adjacent, error.pos) {
                    (true, Some(p)) if p > 0 => p,
                    _ => return None,
                };
                let segment = &rest[..pos];
                let Ok(seg_text) = try_parse(segment) else { return None };
                let ok = read_body(&seg_text, |program| {
                    let body = &program.body;
                    if !body.last().is_some_and(is_jsx_statement) {
                        return false;
                    }
                    let markup_from = if offset == 0 { trailing_markup_start(body) } else { 0 };
                    if offset == 0 {
                        directives = program.directives.iter().map(|d| piece(&seg_text, d.span)).collect();
                        statements = body[..markup_from].iter().map(|s| statement_piece(&seg_text, s, 0)).collect();
                    } else if !body.iter().all(is_markup_statement) {
                        return false;
                    }
                    for s in &body[markup_from..] {
                        elements.push(markup_piece(&seg_text, s, offset));
                    }
                    true
                });
                if !ok {
                    return None;
                }
                offset += pos;
            }
        }
    }
}

/* ── problems ── */

#[derive(Debug, Clone)]
pub struct Problem {
    pub code: &'static str,
    pub message: String,
    pub fix: String,
    pub names: Vec<String>,
}

fn problem(code: &'static str, message: String, fix: &str) -> Problem {
    Problem { code, message, fix: fix.to_string(), names: Vec::new() }
}

fn line_of(text: &str, position: usize) -> usize {
    text[..position.min(text.len())].split('\n').count()
}

/// `compileProblem(error, code, read)`.
fn compile_problem(error: &ParseError, code: &str, read: Option<&ExampleModule>) -> Problem {
    let message = {
        let first = error.message.split('\n').next().unwrap_or("");
        let first = crate::doctor_re!(r"^.*?example\.tsx: ", "u").replace(first, "");
        let first = crate::doctor_re!(r"\s*\(\d+:\d+\)$", "u").replace(&first, "");
        first.strip_suffix('.').map(String::from).unwrap_or(first)
    };
    let position = match (error.pos, read) {
        (None, _) => None,
        (Some(p), Some(r)) => r.to_example(p),
        (Some(p), None) => Some(p),
    };
    let where_ = position.map(|p| format!(" (line {})", line_of(code, p))).unwrap_or_default();
    if read.is_some() {
        return problem(
            "example_does_not_compile",
            format!("does not compile once its code runs inside the component that renders its JSX: {message}{where_}"),
            "Declare the component yourself and default-export it, with that code where it can run, or set `kind: 'setup'` if it is not meant to run on its own.",
        );
    }
    let trimmed = code.trim_end().len();
    let at_end = position.is_some_and(|p| p + 1 >= trimmed);
    let illegal_return = error.message.starts_with("'return' outside of function");
    let fix = if illegal_return {
        "End the example with the JSX it renders instead of a `return`, or put the code in a component. If it is part of a function in an app, set `kind: 'setup'`."
    } else if at_end {
        "Show the whole statement, or set `kind: 'setup'` if the code is an excerpt of a larger file."
    } else {
        "Make it a complete TSX module, or set `kind: 'setup'` if it is not meant to run on its own."
    };
    let message = if at_end {
        format!("does not compile: the code stops before its last statement ends{where_}")
    } else {
        format!("does not compile: {message}{where_}")
    };
    problem("example_does_not_compile", message, fix)
}

/// `valueImports(ast)`: in the order they appear.
fn value_imports(program: &Program) -> Vec<String> {
    struct V(Vec<String>);
    impl<'a> Visit<'a> for V {
        fn visit_import_declaration(&mut self, it: &ImportDeclaration<'a>) {
            let specs = it.specifiers.as_ref();
            let type_only = it.import_kind.is_type()
                || specs.is_some_and(|s| {
                    !s.is_empty() && s.iter().all(|x| matches!(x, ImportDeclarationSpecifier::ImportSpecifier(i) if i.import_kind.is_type()))
                });
            if !type_only {
                self.0.push(it.source.value.display().to_string());
            }
            walk::walk_import_declaration(self, it);
        }
        fn visit_export_from_declaration(&mut self, it: &ExportFromDeclaration<'a>) {
            if !it.export_kind.is_type() {
                self.0.push(it.source.value.display().to_string());
            }
            walk::walk_export_from_declaration(self, it);
        }
        fn visit_export_all_declaration(&mut self, it: &ExportAllDeclaration<'a>) {
            if !it.export_kind.is_type() {
                self.0.push(it.source.value.display().to_string());
            }
            walk::walk_export_all_declaration(self, it);
        }
        fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
            if matches!(&it.callee, Expression::Identifier(i) if i.name == "require") {
                if let Some(Argument::StringLiteral(s)) = it.arguments.first() {
                    self.0.push(s.value.display().to_string());
                }
            }
            walk::walk_call_expression(self, it);
        }
        fn visit_import_expression(&mut self, it: &ImportExpression<'a>) {
            if let Expression::StringLiteral(s) = &it.source {
                self.0.push(s.value.display().to_string());
            }
            walk::walk_import_expression(self, it);
        }
    }
    let mut v = V(Vec::new());
    v.visit_program(program);
    v.0
}

/// `unboundNames(module)`: the names a module uses but never binds once its
/// types are stripped, in order of first use; which of them name an element;
/// the imported names it uses; and whether it reads `process.env` past
/// `NODE_ENV`.
#[derive(Default)]
struct Unbound {
    free: Vec<String>,
    elements: HashSet<String>,
    imported: Vec<(String, String)>,
    reads_environment: bool,
}

fn is_process_env(e: &Expression) -> bool {
    matches!(e, Expression::StaticMemberExpression(m) if is_process_env_member(m))
}

fn is_process_env_member(m: &StaticMemberExpression) -> bool {
    matches!(&m.object, Expression::Identifier(o) if o.name == "process") && m.property.name == "env"
}

struct NameVisitor<'s> {
    scoping: &'s Scoping,
    /// import symbol → (source, imported name)
    imports: HashMap<oxc::syntax::symbol::SymbolId, (String, String)>,
    out: Unbound,
    functions: usize,
    jsx_name: bool,
}

impl<'s> NameVisitor<'s> {
    fn reference(&mut self, it: &IdentifierReference) {
        let name = it.name.to_string();
        if name == "arguments" && self.functions > 0 {
            return;
        }
        let symbol = it.reference_id.get().and_then(|r| self.scoping.get_reference(r).symbol_id());
        if let Some(sym) = symbol {
            let flags = self.scoping.symbol_flags(sym);
            if flags.contains(SymbolFlags::Import) {
                if let Some((source, imported)) = self.imports.get(&sym) {
                    if !self.out.imported.iter().any(|(s, n)| s == source && n == imported) {
                        self.out.imported.push((source.clone(), imported.clone()));
                    }
                }
                return;
            }
            // Types and `declare`d names are stripped before the names are read.
            if flags.intersects(SymbolFlags::Value | SymbolFlags::CatchVariable) && !flags.contains(SymbolFlags::Ambient) {
                return;
            }
        }
        if !self.out.free.contains(&name) {
            self.out.free.push(name.clone());
        }
        if self.jsx_name {
            self.out.elements.insert(name);
        }
    }
}

impl<'a> Visit<'a> for NameVisitor<'_> {
    fn visit_ts_type(&mut self, _: &TSType<'a>) {}
    fn visit_ts_type_parameter_declaration(&mut self, _: &TSTypeParameterDeclaration<'a>) {}
    fn visit_ts_type_parameter_instantiation(&mut self, _: &TSTypeParameterInstantiation<'a>) {}
    fn visit_ts_type_alias_declaration(&mut self, _: &TSTypeAliasDeclaration<'a>) {}
    fn visit_ts_interface_declaration(&mut self, _: &TSInterfaceDeclaration<'a>) {}
    fn visit_ts_class_implements(&mut self, _: &TSClassImplements<'a>) {}

    fn visit_import_declaration(&mut self, it: &ImportDeclaration<'a>) {
        if it.import_kind.is_type() {
            return;
        }
        for sp in it.specifiers.iter().flatten() {
            let (local, imported) = match sp {
                ImportDeclarationSpecifier::ImportSpecifier(s) if s.import_kind.is_type() => continue,
                ImportDeclarationSpecifier::ImportSpecifier(s) => (&s.local, s.imported.name().to_string()),
                ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => (&s.local, "default".to_string()),
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => (&s.local, "*".to_string()),
            };
            if let Some(sym) = local.symbol_id.get() {
                self.imports.insert(sym, (it.source.value.display().to_string(), imported));
            }
        }
    }

    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        self.reference(it);
    }

    fn visit_jsx_element_name(&mut self, it: &JSXElementName<'a>) {
        let was = std::mem::replace(&mut self.jsx_name, true);
        walk::walk_jsx_element_name(self, it);
        self.jsx_name = was;
    }

    fn visit_jsx_member_expression_object(&mut self, it: &JSXMemberExpressionObject<'a>) {
        let was = std::mem::replace(&mut self.jsx_name, true);
        walk::walk_jsx_member_expression_object(self, it);
        self.jsx_name = was;
    }

    fn visit_jsx_attribute_value(&mut self, it: &JSXAttributeValue<'a>) {
        let was = std::mem::replace(&mut self.jsx_name, false);
        walk::walk_jsx_attribute_value(self, it);
        self.jsx_name = was;
    }

    fn visit_unary_expression(&mut self, it: &UnaryExpression<'a>) {
        if it.operator == UnaryOperator::Typeof && matches!(it.argument, Expression::Identifier(_)) {
            return;
        }
        walk::walk_unary_expression(self, it);
    }

    fn visit_static_member_expression(&mut self, it: &StaticMemberExpression<'a>) {
        if is_process_env(&it.object) && it.property.name == "NODE_ENV" {
            return;
        }
        if is_process_env_member(it) {
            if !it.optional {
                self.out.reads_environment = true;
            }
            return;
        }
        walk::walk_static_member_expression(self, it);
    }

    fn visit_function(&mut self, it: &Function<'a>, flags: ScopeFlags) {
        self.functions += 1;
        walk::walk_function(self, it, flags);
        self.functions -= 1;
    }

    fn visit_arrow_function_expression(&mut self, it: &ArrowFunctionExpression<'a>) {
        self.functions += 1;
        walk::walk_arrow_function_expression(self, it);
        self.functions -= 1;
    }

    fn visit_static_block(&mut self, it: &StaticBlock<'a>) {
        self.functions += 1;
        walk::walk_static_block(self, it);
        self.functions -= 1;
    }
}

fn unbound_names(program: &Program) -> Unbound {
    let semantic = SemanticBuilder::new().build(program).semantic;
    let mut v = NameVisitor { scoping: semantic.scoping(), imports: HashMap::new(), out: Unbound::default(), functions: 0, jsx_name: false };
    for s in &program.body {
        if let Statement::ImportDeclaration(d) = s {
            v.visit_import_declaration(d);
        }
    }
    v.visit_program(program);
    v.out
}

/// The JavaScript and browser globals an example may use: the `globals`
/// package's `builtin` and `browser` sets at the version the CLI pins,
/// compiled ahead of time by `scripts/gen-example-globals.mjs`.
const EXAMPLE_GLOBALS: &str = include_str!("example-globals.json");

fn global_names() -> &'static HashSet<String> {
    static G: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
    G.get_or_init(|| {
        let data: Value = serde_json::from_str(EXAMPLE_GLOBALS).expect("example-globals.json parses");
        data.get("names").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|n| n.as_str().map(String::from)).collect()).unwrap_or_default()
    })
}

fn package_of(specifier: &str) -> String {
    let parts: Vec<&str> = specifier.split('/').collect();
    if specifier.starts_with('@') {
        parts[..parts.len().min(2)].join("/")
    } else {
        parts[0].to_string()
    }
}

fn is_bare(specifier: &str) -> bool {
    crate::doctor_re!(r"^(?:\.{0,2}\/|[a-z][a-z0-9+.-]*:)", "iu").find(specifier).is_none()
}

fn is_server_only_import(specifier: &str, dependencies: &[String]) -> bool {
    if crate::doctor_re!(r"^(?:server-only|next\/headers|next\/server|next\/cache|node:.+)$", "u").find(specifier).is_some() {
        return true;
    }
    super::examples::NODE_BUILTINS.contains(&specifier) && !dependencies.iter().any(|d| d == specifier)
}

/// `previewableExample({code, kind}, scope)`: the problems that keep the
/// example from previewing (none when it previews or is a setup example).
pub fn example_problems(code: &str, kind: Option<&Value>, scope: &ExampleScope) -> Vec<Problem> {
    if kind.and_then(|k| k.as_str()) == Some("setup") {
        return Vec::new();
    }
    let read = match module_for(code) {
        Ok(r) => r,
        Err(e) => return vec![compile_problem(&e, code, None)],
    };
    let wrapper = read.wrapped.then_some(&read);
    let module_text = match try_parse(&read.module) {
        Ok(t) => t,
        Err(e) => return vec![compile_problem(&e, code, wrapper)],
    };
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, &module_text, SourceType::tsx()).with_options(parse_options()).parse();
    let unbound = unbound_names(&ret.program);
    let imports = value_imports(&ret.program);

    let mut names: HashMap<String, String> = HashMap::new();
    for (name, import) in scope.package_names.iter().chain(scope.core_names.iter()) {
        names.entry(name.clone()).or_insert_with(|| import.clone());
    }
    for name in &scope.react_names {
        if name != "default" {
            names.entry(name.clone()).or_insert_with(|| REACT.to_string());
        }
    }
    if !scope.react_names.is_empty() {
        names.entry("React".into()).or_insert_with(|| REACT.to_string());
    }
    let mut importable: HashSet<String> = scope.dependencies.iter().cloned().collect();
    importable.insert(scope.package_name.clone());
    importable.extend(ALWAYS_IMPORTABLE.iter().map(|s| s.to_string()));

    let mut problems = Vec::new();
    if !read.renders {
        problems.push(problem(
            "example_renders_nothing",
            "renders nothing: it has no default export, declares no component, and does not end with JSX".into(),
            "End it with the JSX it renders, or set `kind: 'setup'` if it is code for an app to copy.",
        ));
    }
    let mut seen = HashSet::new();
    for specifier in imports {
        if !seen.insert(specifier.clone()) {
            continue;
        }
        if is_server_only_import(&specifier, &scope.dependencies) || scope.server_only_modules.contains(&specifier) {
            problems.push(problem(
                "example_server_only",
                format!("imports '{specifier}', which runs only on a server, so a live preview in a browser cannot load it"),
                "Set `kind: 'setup'` to show it as code only, or move the server code into the app and pass its values in as props.",
            ));
        } else if !is_bare(&specifier) {
            problems.push(problem(
                "example_import_unresolvable",
                format!("imports '{specifier}', a file next to the code in an app, which a live preview does not have"),
                "Drop the import, or set `kind: 'setup'` if the code is a file in an app.",
            ));
        } else if !importable.contains(&package_of(&specifier)) {
            problems.push(problem(
                "example_import_unresolvable",
                format!(
                    "imports '{specifier}', but {} does not declare '{}' in dependencies, peerDependencies or optionalDependencies, so an app that installs it may not have it",
                    scope.package_name,
                    package_of(&specifier)
                ),
                "Declare the package, import from one the package declares, or set `kind: 'setup'`.",
            ));
        }
    }
    if unbound.reads_environment {
        problems.push(problem(
            "example_server_only",
            "reads process.env, which only a server has, so a live preview in a browser cannot run it".into(),
            "Pass the value in as a prop or a constant, or set `kind: 'setup'` to show it as code only.",
        ));
    }
    let server: HashSet<&String> = scope.server_components.iter().collect();
    let mut rendered: Vec<String> = Vec::new();
    for name in &unbound.free {
        if server.contains(name) && package_of(names.get(name).map(String::as_str).unwrap_or("")) == scope.package_name {
            rendered.push(name.clone());
        }
    }
    for (source, name) in &unbound.imported {
        if is_bare(source) && package_of(source) == scope.package_name && server.contains(name) {
            rendered.push(name.clone());
        }
    }
    let mut once = HashSet::new();
    for name in rendered {
        if !once.insert(name.clone()) {
            continue;
        }
        let mut p = problem(
            "example_server_only",
            format!("renders `{name}`, an async component that only a server can render, so a live preview in a browser cannot show it"),
            "Set `kind: 'setup'` to show it as code only, or show a component that renders in a browser instead.",
        );
        p.names = vec![name];
        problems.push(p);
    }
    let globals = global_names();
    let undefined: Vec<String> = unbound
        .free
        .iter()
        .filter(|n| !names.contains_key(*n) && (unbound.elements.contains(*n) || !globals.contains(*n)))
        .cloned()
        .collect();
    if !undefined.is_empty() {
        let shown = undefined.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
        let not_components: Vec<&String> = undefined.iter().filter(|n| globals.contains(*n)).collect();
        let pronoun = if undefined.len() == 1 { "it" } else { "them" };
        let message = if not_components.is_empty() {
            format!("uses {shown} but never defines or imports {pronoun}, so a live preview throws a ReferenceError when that code runs")
        } else {
            format!(
                "uses {shown} but never defines or imports {pronoun}, so a live preview throws when that code runs (the browser's {} {} not a component)",
                not_components.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", "),
                if not_components.len() == 1 { "is" } else { "are" }
            )
        };
        let mut p = problem(
            "example_undefined_name",
            message,
            "Define each one in the example (a sample value is enough) or import it; only the package's documented components, Core's documented components and hooks, React's exports and browser globals need no import. If the code needs values from an app, set `kind: 'setup'` to show it as code only.",
        );
        p.names = undefined;
        problems.push(p);
    }
    problems
}

/* ── the check ── */

pub struct ExampleCodeReport {
    pub notes: Vec<Value>,
    pub unchecked: Vec<Value>,
}

fn obj(pairs: &[(&str, String)]) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert((*k).into(), Value::String(v.clone()));
    }
    Value::Object(m)
}

/// `exampleCodeCheck(integration)`.
pub fn example_code_check(integration: &Map<String, Value>) -> ExampleCodeReport {
    let mut notes = Vec::new();
    let mut unchecked = Vec::new();
    let read = example_scope_for(integration);
    let Some(scope) = read.scope else { return ExampleCodeReport { notes, unchecked } };
    let package_dir = integration.get("__packageDir").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let is_record = |v: &Value| v.as_object().is_some_and(|m| !m.contains_key("__js"));
    for (doc_path, doc) in &read.docs {
        let shown_doc = rel(&package_dir, doc_path);
        let mut entries: Vec<(&Value, bool)> = vec![(doc, true)];
        if let Some(Value::Array(c)) = doc.get("components") {
            entries.extend(c.iter().filter(|v| is_record(v)).map(|v| (v, false)));
        }
        for (entry, is_doc) in entries {
            let Some(Value::Array(examples)) = entry.get("examples") else { continue };
            for (index, example) in examples.iter().enumerate() {
                if !is_record(example) {
                    continue;
                }
                let Some(code) = example.get("code").and_then(|v| v.as_str()) else { continue };
                let label = match example.get("label").and_then(|v| v.as_str()) {
                    Some(l) => format!("\"{l}\""),
                    None => format!("#{}", index + 1),
                };
                let shown = match entry.get("name").and_then(|v| v.as_str()) {
                    Some(name) if !is_doc => format!("{name} example {label}"),
                    _ => format!("example {label}"),
                };
                for p in example_problems(code, example.get("kind"), &scope) {
                    if p.code == "example_undefined_name" {
                        if let Some(missing) = &read.incomplete {
                            unchecked.push(obj(&[
                                ("file", shown_doc.clone()),
                                ("example", label.clone()),
                                ("reason", format!("{missing}, so its names {} cannot be judged", p.names.join(", "))),
                            ]));
                            continue;
                        }
                    }
                    notes.push(obj(&[
                        ("code", p.code.to_string()),
                        ("message", format!("Component doc \"{shown_doc}\" {shown} {}. Fix: {}", p.message, p.fix)),
                    ]));
                }
            }
        }
    }
    ExampleCodeReport { notes, unchecked }
}

#[cfg(test)]
mod globals_tests {
    use super::*;

    /// The embedded names come from the `globals` version the CLI pins.
    #[test]
    fn globals_match_the_pinned_version() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let pkg: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("../cli/package.json")).unwrap()).unwrap();
        let data: Value = serde_json::from_str(EXAMPLE_GLOBALS).unwrap();
        assert_eq!(
            data["version"], pkg["dependencies"]["globals"],
            "example-globals.json is stale: run node scripts/gen-example-globals.mjs"
        );
        assert!(global_names().contains("Date") && global_names().contains("window"));
    }

    /// The embedded names match what the generator reads from the installed
    /// package today.
    #[test]
    fn globals_are_current() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let Ok(status) = std::process::Command::new("node").arg(dir.join("scripts/gen-example-globals.mjs")).arg("--check").status() else {
            eprintln!("node is not installed: skipping the example globals check");
            return;
        };
        if status.code() == Some(2) {
            eprintln!("the CLI's dependencies are not installed: skipping the example globals check");
            return;
        }
        assert!(status.success(), "example-globals.json is stale: run node scripts/gen-example-globals.mjs");
    }
}

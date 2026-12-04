//! The theme's own source, as compileTheme reads it (`_settings.mjs`): the
//! file that holds its `defineTheme()` (`themeSourceFile`), the tokens it
//! sets page-wide as written (`ownPageTokens`) and as its build shows them
//! (`builtOwnTokens`), what it sets on a part's rule (`ownPartTokens`), the
//! files it reaches and their hash (`ownSourceFiles`, `themeSourceHash`),
//! and the blocks of a built theme module (`blockOf`).

use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::names::camel;
use crate::commands::experimental::theme_editor::settings::theme_files;
use crate::js::babel_print::ast::{Ast, Id, V};
use indexmap::IndexMap;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A node in one of the parsed files.
pub type N = (usize, Id);

/// How a scope reads a name: as the theme file's own bindings
/// (ownPageTokens) or as a file beside it (exportedValue, with members).
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Page,
    Exported,
}

struct Scope {
    kind: Kind,
    map: HashMap<String, Option<N>>,
}

/// The files parsed for one read, and the bindings of each scope.
#[derive(Default)]
struct Forest {
    asts: Vec<Ast>,
    scopes: Vec<Scope>,
}

/// `parseModule(code, {sourceType: 'module', plugins: ['typescript']})`.
fn parse(code: &str, ts: bool) -> Option<(Ast, Id)> {
    let p = crate::js::babel_print::convert::parse(code, if ts { "x.ts" } else { "x.js" }, ts, false).ok()?;
    Some((p.ast, p.program))
}

impl Forest {
    fn add(&mut self, ast: Ast) -> usize {
        self.asts.push(ast);
        self.asts.len() - 1
    }
    fn ty(&self, n: N) -> &str {
        self.asts[n.0].ty(n.1)
    }
    fn is(&self, n: Option<N>, ty: &str) -> bool {
        n.map_or(false, |n| self.ty(n) == ty)
    }
    fn get(&self, n: N, k: &str) -> Option<N> {
        self.asts[n.0].get(n.1, k).map(|i| (n.0, i))
    }
    fn nodes(&self, n: N, k: &str) -> Vec<N> {
        self.asts[n.0].nodes(n.1, k).into_iter().map(|i| (n.0, i)).collect()
    }
    fn list(&self, n: N, k: &str) -> Vec<Option<N>> {
        self.asts[n.0].list(n.1, k).into_iter().map(|o| o.map(|i| (n.0, i))).collect()
    }
    fn str(&self, n: N, k: &str) -> Option<String> {
        self.asts[n.0].str(n.1, k).map(String::from)
    }
    fn flag(&self, n: N, k: &str) -> bool {
        self.asts[n.0].flag(n.1, k)
    }
    fn num(&self, n: N, k: &str) -> Option<f64> {
        self.asts[n.0].num(n.1, k)
    }
    /// The node's fields in order, each child node or list.
    fn children(&self, n: N) -> Vec<(&'static str, Vec<N>)> {
        self.asts[n.0].nodes[n.1]
            .fields
            .iter()
            .filter_map(|(k, v)| match v {
                V::N(c) => Some((*k, vec![(n.0, *c)])),
                V::L(l) => Some((*k, l.iter().flatten().map(|c| (n.0, *c)).collect())),
                _ => None,
            })
            .collect()
    }
    /// `p.key?.name ?? p.key?.value` as text.
    fn key_name(&self, p: N) -> Option<String> {
        let k = self.get(p, "key")?;
        self.str(k, "name").or_else(|| self.str(k, "value")).or_else(|| self.num(k, "value").map(crate::json::js_number_to_string))
    }
    /// `p.key?.value ?? p.key?.name`.
    fn key_value(&self, p: N) -> Option<String> {
        let k = self.get(p, "key")?;
        match self.ty(k) {
            "StringLiteral" => self.str(k, "value"),
            "NumericLiteral" => self.num(k, "value").map(crate::json::js_number_to_string),
            _ => self.str(k, "name"),
        }
    }
    /// ownPageTokens' `keyOf(node)`.
    fn key_of(&self, n: Option<N>) -> Option<String> {
        let n = n?;
        match self.ty(n) {
            "StringLiteral" => self.str(n, "value"),
            "Identifier" => self.str(n, "name"),
            "NumericLiteral" => self.num(n, "value").map(crate::json::js_number_to_string),
            _ => None,
        }
    }
    /// ownPageTokens' `textOf(node)`.
    fn text_of(&self, n: Option<N>) -> Option<String> {
        let n = n?;
        match self.ty(n) {
            "StringLiteral" => self.str(n, "value"),
            "TemplateLiteral" if self.nodes(n, "expressions").is_empty() => Some(self.nodes(n, "quasis").iter().map(|q| self.str(*q, "cooked").unwrap_or_default()).collect()),
            _ => None,
        }
    }
    /// A scope's `unwrap(node)`.
    fn unwrap(&self, scope: usize, n: Option<N>, depth: usize) -> Option<N> {
        let n = n?;
        if depth > 20 {
            return None;
        }
        let sc = &self.scopes[scope];
        let wrappers: &[&str] = if sc.kind == Kind::Page {
            &["TSAsExpression", "TSSatisfiesExpression", "TSNonNullExpression", "TSTypeAssertion", "ParenthesizedExpression"]
        } else {
            &["TSAsExpression", "TSSatisfiesExpression", "TSNonNullExpression", "ParenthesizedExpression"]
        };
        if wrappers.contains(&self.ty(n)) {
            return self.unwrap(scope, self.get(n, "expression"), depth + 1);
        }
        if self.ty(n) == "Identifier" {
            if let Some(b) = sc.map.get(&self.str(n, "name").unwrap_or_default()) {
                return self.unwrap(scope, *b, depth + 1);
            }
        }
        if sc.kind == Kind::Exported && matches!(self.ty(n), "MemberExpression" | "OptionalMemberExpression") {
            let prop = self.get(n, "property");
            let key = if self.flag(n, "computed") {
                match prop {
                    Some(p) if self.ty(p) == "NumericLiteral" => self.num(p, "value").map(crate::json::js_number_to_string),
                    Some(p) if self.ty(p) == "StringLiteral" => self.str(p, "value"),
                    _ => None,
                }
            } else {
                prop.and_then(|p| self.str(p, "name").or_else(|| self.str(p, "value")))
            };
            let base = self.unwrap(scope, self.get(n, "object"), depth + 1);
            let value = match (&key, base) {
                (Some(key), Some(b)) if self.ty(b) == "ObjectExpression" => self
                    .nodes(b, "properties")
                    .into_iter()
                    .rev()
                    .find(|p| self.ty(*p) == "ObjectProperty" && !self.flag(*p, "computed") && self.key_name(*p).as_deref() == Some(key.as_str()))
                    .and_then(|p| self.get(p, "value")),
                (Some(key), Some(b)) if self.ty(b) == "ArrayExpression" && jsr::test(r"^\d+$", "", key) => self.list(b, "elements").get(key.parse::<usize>().unwrap_or(usize::MAX)).copied().flatten(),
                _ => None,
            };
            if value.is_some() {
                return self.unwrap(scope, value, depth + 1);
            }
        }
        Some(n)
    }

    /// `addDestructuredReads(declarator, into)`.
    fn add_destructured_reads(&mut self, declarator: N, into: &mut HashMap<String, Option<N>>) {
        let Some(init) = self.get(declarator, "init") else { return };
        let Some(id) = self.get(declarator, "id") else { return };
        if self.ty(id) == "Identifier" {
            return;
        }
        self.bind(id, init, into);
    }

    fn bind(&mut self, pattern: N, value: N, into: &mut HashMap<String, Option<N>>) {
        let pattern = if self.ty(pattern) == "AssignmentPattern" {
            match self.get(pattern, "left") {
                Some(l) => l,
                None => return,
            }
        } else {
            pattern
        };
        match self.ty(pattern) {
            "Identifier" => {
                into.insert(self.str(pattern, "name").unwrap_or_default(), Some(value));
            }
            "ObjectPattern" => {
                for p in self.nodes(pattern, "properties") {
                    if self.ty(p) != "ObjectProperty" || self.flag(p, "computed") {
                        continue;
                    }
                    let key = match self.get(p, "key") {
                        Some(k) if self.ty(k) == "Identifier" => self.str(k, "name"),
                        Some(k) if self.ty(k) == "StringLiteral" => self.str(k, "value"),
                        _ => None,
                    };
                    let (Some(key), Some(v)) = (key, self.get(p, "value")) else { continue };
                    let a = &mut self.asts[pattern.0];
                    let prop = a.add("Identifier", vec![("name", V::S(key))]);
                    let m = a.add("MemberExpression", vec![("object", V::N(value.1)), ("property", V::N(prop)), ("computed", V::B(false))]);
                    self.bind(v, (pattern.0, m), into);
                }
            }
            "ArrayPattern" => {
                for (i, e) in self.list(pattern, "elements").into_iter().enumerate() {
                    let Some(e) = e else { continue };
                    if self.ty(e) == "RestElement" {
                        continue;
                    }
                    let a = &mut self.asts[pattern.0];
                    let prop = a.add("NumericLiteral", vec![("value", V::F(i as f64))]);
                    let m = a.add("MemberExpression", vec![("object", V::N(value.1)), ("property", V::N(prop)), ("computed", V::B(true))]);
                    self.bind(e, (pattern.0, m), into);
                }
            }
            _ => {}
        }
    }

    fn calls_define_theme(&self, n: N) -> bool {
        if self.ty(n) == "CallExpression" && self.get(n, "callee").map_or(false, |c| self.ty(c) == "Identifier" && self.str(c, "name").as_deref() == Some("defineTheme")) {
            return true;
        }
        self.children(n).into_iter().any(|(_, cs)| cs.into_iter().any(|c| self.calls_define_theme(c)))
    }
}

/// The value exportedValue finds: the node, its file and the scope that
/// reads its names.
#[derive(Clone)]
struct Found {
    obj: Option<N>,
    scope: usize,
    member: bool,
    /// The file it is in, and that file's code.
    file: PathBuf,
    code: std::rc::Rc<String>,
    /// What a function's parameters are given, by name (`args`).
    args: Vec<(String, N)>,
}

/// The extensions a theme's local module may have.
const MODULE_EXTENSIONS: [&str; 8] = [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"];

/// `path.resolve(dir, spec)`, without the file system.
fn resolve(dir: &Path, spec: &str) -> PathBuf {
    let joined = if Path::new(spec).is_absolute() { PathBuf::from(spec) } else { dir.join(spec) };
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn is_file(p: &Path) -> bool {
    std::fs::metadata(p).map(|m| m.is_file()).unwrap_or(false)
}

/// `localModuleFile(dir, spec)`.
pub fn local_module_file(dir: &Path, spec: &str) -> Option<PathBuf> {
    let base = resolve(dir, spec);
    let b = base.to_string_lossy().to_string();
    let ext = jsr::group(r"(\.[^./\\]*)$", "", base.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default().trim_start_matches('.'), 1).unwrap_or_default();
    let ext = if base.file_name().map_or(false, |f| f.to_string_lossy().starts_with('.') && !f.to_string_lossy()[1..].contains('.')) { String::new() } else { ext };
    let stem = &b[..b.len() - ext.len()];
    let sources: &[&str] = match ext.as_str() {
        ".js" => &[".ts", ".tsx"],
        ".jsx" => &[".tsx", ".ts"],
        ".mjs" => &[".mts"],
        ".cjs" => &[".cts"],
        _ => &[],
    };
    let mut cands: Vec<PathBuf> = sources.iter().map(|x| PathBuf::from(format!("{stem}{x}"))).collect();
    cands.push(base.clone());
    cands.extend(MODULE_EXTENSIONS.iter().map(|x| PathBuf::from(format!("{b}{x}"))));
    cands.extend(MODULE_EXTENSIONS.iter().map(|x| base.join(format!("index{x}"))));
    cands.into_iter().find(|p| is_file(p))
}

/// `exportedValue(file, name, hops)`.
fn exported_value(f: &mut Forest, file: &Path, name: &str, hops: usize) -> Option<Found> {
    if hops > 4 {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    let source = if file.to_string_lossy().ends_with(".json") { format!("export default {text}") } else { text };
    let (ast, program) = parse(&source, true)?;
    let a = f.add(ast);
    let program = (a, program);
    let code = std::rc::Rc::new(source.clone());
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut local: HashMap<String, Option<N>> = HashMap::new();
    let mut imports: HashMap<String, (String, String)> = HashMap::new();
    for top in f.nodes(program, "body") {
        if f.ty(top) == "ImportDeclaration" {
            let from = f.get(top, "source").and_then(|s| f.str(s, "value")).unwrap_or_default();
            for x in f.nodes(top, "specifiers") {
                if f.ty(x) != "ImportNamespaceSpecifier" && from.starts_with('.') {
                    let local_name = f.get(x, "local").and_then(|l| f.str(l, "name")).unwrap_or_default();
                    let imported = if f.ty(x) == "ImportDefaultSpecifier" { "default".to_string() } else { f.get(x, "imported").and_then(|i| f.str(i, "name").or_else(|| f.str(i, "value"))).unwrap_or_default() };
                    imports.insert(local_name, (from.clone(), imported));
                }
            }
        }
        let d = if f.ty(top) == "ExportNamedDeclaration" { f.get(top, "declaration") } else { Some(top) };
        let Some(d) = d else { continue };
        if f.ty(d) == "FunctionDeclaration" {
            if let Some(id) = f.get(d, "id") {
                local.insert(f.str(id, "name").unwrap_or_default(), Some(d));
            }
        }
        for v in f.nodes(d, "declarations") {
            match f.get(v, "id") {
                Some(id) if f.ty(id) == "Identifier" => {
                    let init = f.get(v, "init");
                    local.insert(f.str(id, "name").unwrap_or_default(), init);
                }
                _ => f.add_destructured_reads(v, &mut local),
            }
        }
    }
    f.scopes.push(Scope { kind: Kind::Exported, map: local.clone() });
    let scope = f.scopes.len() - 1;
    let found = |f: &Forest, node: Option<N>| Found { obj: f.unwrap(scope, node, 0), scope, member: false, file: file.to_path_buf(), code: code.clone(), args: vec![] };
    let bound = |f: &mut Forest, binding: &str| -> Option<Found> {
        if let Some(n) = local.get(binding) {
            return Some(found(f, *n));
        }
        let (from, nm) = imports.get(binding)?;
        let next = local_module_file(&dir, from)?;
        exported_value(f, &next, nm, hops + 1)
    };
    let mut starred: Vec<PathBuf> = vec![];
    for top in f.nodes(program, "body") {
        let t = f.ty(top).to_string();
        if t == "ExportDefaultDeclaration" && name == "default" {
            let d = f.get(top, "declaration");
            return match d {
                Some(d) if f.ty(d) == "Identifier" => {
                    let nm = f.str(d, "name").unwrap_or_default();
                    bound(f, &nm)
                }
                _ => Some(found(f, d)),
            };
        }
        if t == "ExportAllDeclaration" {
            if let Some(next) = reexport_target(f, top, &dir) {
                starred.push(next);
            }
            continue;
        }
        if t != "ExportNamedDeclaration" {
            continue;
        }
        if let Some(d) = f.get(top, "declaration") {
            if f.ty(d) == "FunctionDeclaration" && f.get(d, "id").and_then(|i| f.str(i, "name")).as_deref() == Some(name) {
                return Some(found(f, Some(d)));
            }
            for v in f.nodes(d, "declarations") {
                if let Some(id) = f.get(v, "id") {
                    if f.ty(id) == "Identifier" && f.str(id, "name").as_deref() == Some(name) {
                        let init = f.get(v, "init");
                        return Some(found(f, init));
                    }
                }
            }
        }
        for x in f.nodes(top, "specifiers") {
            let exported = f.get(x, "exported").and_then(|e| f.str(e, "name").or_else(|| f.str(e, "value")));
            if exported.as_deref() != Some(name) {
                continue;
            }
            let orig = f.get(x, "local").and_then(|e| f.str(e, "name").or_else(|| f.str(e, "value"))).unwrap_or_default();
            if f.get(top, "source").is_none() {
                return bound(f, &orig);
            }
            let next = reexport_target(f, top, &dir)?;
            return exported_value(f, &next, &orig, hops + 1);
        }
    }
    for next in starred {
        if let Some(v) = exported_value(f, &next, name, hops + 1) {
            return Some(v);
        }
    }
    None
}

/// `reexportTarget(st, dir)`.
fn reexport_target(f: &Forest, st: N, dir: &Path) -> Option<PathBuf> {
    if !matches!(f.ty(st), "ExportAllDeclaration" | "ExportNamedDeclaration") {
        return None;
    }
    let src = f.get(st, "source").and_then(|s| f.str(s, "value"))?;
    if !src.starts_with('.') {
        return None;
    }
    local_module_file(dir, &src)
}

/// `themeSourceFile(cwd, slug)`: the file with the `defineTheme()` call,
/// and its code.
pub fn theme_source_file(cwd: &Path, slug: &str) -> Option<(PathBuf, String)> {
    let mut file = theme_files(cwd, slug).ts;
    for _ in 0..4 {
        let code = std::fs::read_to_string(&file).ok()?;
        let Some((ast, program)) = parse(&code, true) else { return Some((file, code)) };
        let mut f = Forest::default();
        let a = f.add(ast);
        let program = (a, program);
        if f.calls_define_theme(program) {
            return Some((file, code));
        }
        let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
        let next = f.nodes(program, "body").into_iter().find_map(|st| reexport_target(&f, st, &dir));
        match next {
            None => return Some((file, code)),
            Some(n) => file = n,
        }
    }
    None
}

/// `ownPageTokens(cwd, slug)`: the page-wide tokens the theme's own source
/// sets, as written, each with its value when that is plain text.
pub fn own_page_tokens(cwd: &Path, slug: &str) -> IndexMap<String, Option<String>> {
    own_page_tokens_with(cwd, slug, None)
}

/// One `typography` entry of `ownTokenEntries`: a typography field's dotted
/// key, and whether it holds fields (`block`).
#[derive(Debug, Clone, PartialEq)]
pub struct TypographyEntry {
    pub key: String,
    pub block: bool,
}

/// The `typography` entries of `ownTokenEntries(cwd, slug)`: each field of
/// the theme's own `typography`, as written, in source order.
pub fn own_typography_entries(cwd: &Path, slug: &str) -> Vec<TypographyEntry> {
    own_token_entries(cwd, slug).into_iter().filter(|e| e.kind == "typography").map(|e| TypographyEntry { key: e.key, block: e.block }).collect()
}

/// `OwnTokenEntry`: one entry of what a theme's own source writes, as
/// `ownPageTokens` reads it, with the line (and the file, when not the
/// theme's own source file) that writes it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OwnTokenEntry {
    pub token: Option<String>,
    pub key: String,
    pub line: Option<u32>,
    pub kind: &'static str,
    pub scope: Option<String>,
    pub theme: Option<String>,
    /// The value as written; None when it is `undefined`.
    pub value: Option<crate::json::Value>,
    /// A pair's halves, each None when `undefined`.
    pub halves: Option<Vec<Option<crate::json::Value>>>,
    pub lines: Option<Vec<Option<u32>>>,
    pub file: Option<PathBuf>,
    pub overridden: bool,
    pub expression: Option<bool>,
    pub not_token: bool,
    pub block: bool,
}

/// `ownTokenEntries(cwd, slug)`.
pub fn own_token_entries(cwd: &Path, slug: &str) -> Vec<OwnTokenEntry> {
    let mut detail: Vec<OwnTokenEntry> = vec![];
    own_page_tokens_with(cwd, slug, Some(&mut detail));
    if let Some((file, _)) = theme_source_file(cwd, slug) {
        if file != theme_files(cwd, slug).ts {
            for e in &mut detail {
                if e.file.is_none() {
                    e.file = Some(file.clone());
                }
            }
        }
    }
    detail
}

/// Where a node of a file is read from: the scope that reads its names,
/// the file (None for the theme's own source) and its code, and what a
/// function's parameters are given there.
#[derive(Clone)]
struct At {
    scope: usize,
    file: Option<PathBuf>,
    code: std::rc::Rc<String>,
    args: Vec<(String, N)>,
}

impl At {
    fn of(x: &Found) -> At {
        At { scope: x.scope, file: Some(x.file.clone()), code: x.code.clone(), args: x.args.clone() }
    }
}

impl Forest {
    fn line(&self, n: Option<N>) -> Option<u32> {
        let n = n?;
        self.asts[n.0].nodes[n.1].loc.map(|l| l.start.line)
    }
    fn span(&self, n: N) -> Option<(usize, usize)> {
        let node = &self.asts[n.0].nodes[n.1];
        Some((node.start? as usize, node.end? as usize))
    }
}

/// `importedValue(node)`: the value a node of the theme file reads from a
/// file beside it, read in the file that holds it.
fn imported_value(f: &mut Forest, page: usize, node: Option<N>, depth: usize, dir: &Path, imported: &dyn Fn(&mut Forest, &str, Option<&str>) -> Option<Found>) -> Option<Found> {
    if depth > 12 {
        return None;
    }
    let n = f.unwrap(page, node, 0)?;
    let ty = f.ty(n).to_string();
    if ty == "Identifier" {
        let nm = f.str(n, "name").unwrap_or_default();
        return imported(f, &nm, None);
    }
    if ty == "MemberExpression" || ty == "OptionalMemberExpression" {
        let computed = f.flag(n, "computed");
        let property = if computed { f.unwrap(page, f.get(n, "property"), 0) } else { f.get(n, "property") };
        let key = if computed {
            match property {
                Some(p) if f.ty(p) == "NumericLiteral" => f.num(p, "value").map(crate::json::js_number_to_string),
                p => f.text_of(p),
            }
        } else {
            f.key_of(property)
        };
        let key = key?;
        if let Some(o) = f.get(n, "object") {
            if f.ty(o) == "Identifier" {
                let nm = f.str(o, "name").unwrap_or_default();
                if let Some(ns) = imported(f, &nm, Some(&key)) {
                    if ns.member {
                        return Some(ns);
                    }
                }
            }
        }
        let loaded = f.unwrap(page, f.get(n, "object"), 0);
        let dynamic = loaded.and_then(|l| {
            if f.ty(l) != "AwaitExpression" {
                return None;
            }
            let arg = f.get(l, "argument")?;
            if f.ty(arg) != "CallExpression" || !f.is(f.get(arg, "callee"), "Import") {
                return None;
            }
            f.text_of(f.list(arg, "arguments").first().copied().flatten())
        });
        if let Some(d) = dynamic {
            let file = local_module_file(dir, &d)?;
            return exported_value(f, &file, &key, 0);
        }
        let obj_node = f.get(n, "object");
        let base = imported_value(f, page, obj_node, depth + 1, dir, imported);
        let obj = base.as_ref().and_then(|b| b.obj);
        let value = match obj {
            Some(o) if f.ty(o) == "ObjectExpression" => f.nodes(o, "properties").into_iter().rev().find(|p| f.ty(*p) == "ObjectProperty" && !f.flag(*p, "computed") && f.key_of(f.get(*p, "key")).as_deref() == Some(key.as_str())).and_then(|p| f.get(p, "value")),
            Some(o) if f.ty(o) == "ArrayExpression" && jsr::test(r"^\d+$", "", &key) => f.list(o, "elements").get(key.parse::<usize>().unwrap_or(usize::MAX)).copied().flatten(),
            _ => None,
        };
        return match (base, value) {
            (Some(b), Some(v)) => Some(Found { obj: f.unwrap(b.scope, Some(v), 0), ..b }),
            _ => None,
        };
    }
    let through = |f: &mut Forest, parts: Vec<Option<N>>| -> Option<Found> {
        for p in parts {
            if let Some(x) = imported_value(f, page, p, depth + 1, dir, imported) {
                return Some(x);
            }
        }
        None
    };
    match ty.as_str() {
        "TemplateLiteral" => {
            let e = f.list(n, "expressions");
            through(f, e)
        }
        "ConditionalExpression" => {
            let p = vec![f.get(n, "consequent"), f.get(n, "alternate")];
            through(f, p)
        }
        "LogicalExpression" => {
            let p = vec![f.get(n, "left"), f.get(n, "right")];
            through(f, p)
        }
        "CallExpression" => {
            let callee = f.get(n, "callee");
            let Some(func) = imported_value(f, page, callee, depth + 1, dir, imported) else {
                let a = f.list(n, "arguments");
                return through(f, a);
            };
            let fobj = func.obj.filter(|o| matches!(f.ty(*o), "ArrowFunctionExpression" | "FunctionExpression" | "FunctionDeclaration"));
            let body = fobj.and_then(|o| f.get(o, "body"));
            let returned = match body {
                Some(b) if f.ty(b) == "BlockStatement" => f.nodes(b, "body").into_iter().rev().find(|st| f.ty(*st) == "ReturnStatement").and_then(|st| f.get(st, "argument")),
                b => b,
            };
            let returned = returned?;
            // A parameter the returned value holds is the argument the
            // theme file passes.
            let call_args = f.list(n, "arguments");
            let mut args: Vec<(String, N)> = vec![];
            if let Some(o) = fobj {
                for (i, p) in f.list(o, "params").into_iter().enumerate() {
                    let (Some(p), Some(Some(a))) = (p, call_args.get(i).copied()) else { continue };
                    if f.ty(p) == "Identifier" {
                        let nm = f.str(p, "name").unwrap_or_default();
                        args.retain(|(k, _)| *k != nm);
                        args.push((nm, a));
                    }
                }
            }
            Some(Found { obj: f.unwrap(func.scope, Some(returned), 0), args, ..func })
        }
        _ => None,
    }
}

/// `ownPageTokens(cwd, slug, detail)`.
fn own_page_tokens_with(cwd: &Path, slug: &str, mut detail: Option<&mut Vec<OwnTokenEntry>>) -> IndexMap<String, Option<String>> {
    use crate::json::Value;
    let mut out = IndexMap::new();
    let Some((source_file, code)) = theme_source_file(cwd, slug) else { return out };
    let Some((ast, program)) = parse(&code, true) else { return out };
    let code = std::rc::Rc::new(code);
    let mut f = Forest::default();
    let a = f.add(ast);
    let program = (a, program);
    let mut consts: HashMap<String, Option<N>> = HashMap::new();
    let mut calls: Vec<(N, Option<String>)> = vec![];
    fn visit(f: &mut Forest, node: N, owner: Option<String>, consts: &mut HashMap<String, Option<N>>, calls: &mut Vec<(N, Option<String>)>) {
        let ty = f.ty(node).to_string();
        if ty == "VariableDeclarator" {
            match f.get(node, "id") {
                Some(id) if f.ty(id) == "Identifier" => {
                    let init = f.get(node, "init");
                    consts.insert(f.str(id, "name").unwrap_or_default(), init);
                }
                _ => f.add_destructured_reads(node, consts),
            }
        }
        if ty == "CallExpression" && f.get(node, "callee").map_or(false, |c| f.ty(c) == "Identifier" && f.str(c, "name").as_deref() == Some("defineTheme")) && f.list(node, "arguments").first().copied().flatten().is_some() {
            calls.push((node, owner.clone()));
        }
        for (k, cs) in f.children(node) {
            let next = if ty == "VariableDeclarator" && k == "init" {
                f.get(node, "id").and_then(|i| f.str(i, "name")).or_else(|| owner.clone())
            } else if ty == "ExportDefaultDeclaration" {
                Some("default".to_string())
            } else {
                owner.clone()
            };
            for c in cs {
                visit(f, c, next.clone(), consts, calls);
            }
        }
    }
    visit(&mut f, program, None, &mut consts, &mut calls);
    f.scopes.push(Scope { kind: Kind::Page, map: consts });
    let page = f.scopes.len() - 1;
    let arg0 = |f: &Forest, call: N| f.list(call, "arguments").first().copied().flatten();
    let named = calls.iter().find(|(call, _)| {
        let obj = f.unwrap(page, arg0(&f, *call), 0);
        obj.map_or(false, |o| {
            f.ty(o) == "ObjectExpression" && f.nodes(o, "properties").into_iter().any(|p| f.ty(p) == "ObjectProperty" && f.key_of(f.get(p, "key")).as_deref() == Some("name") && f.text_of(f.unwrap(page, f.get(p, "value"), 0)).as_deref() == Some(slug))
        })
    });
    let theme_name = format!("{}Theme", camel(slug));
    let chosen = named.or_else(|| calls.iter().find(|(_, o)| o.as_deref() == Some(theme_name.as_str()) || o.as_deref() == Some("default"))).or_else(|| if calls.len() == 1 { calls.first() } else { None }).cloned();
    let Some((call, _)) = chosen else { return out };
    // A property of a literal object, by its key.
    let prop_of = |f: &Forest, obj: N, key: &str| f.nodes(obj, "properties").into_iter().find(|p| f.ty(*p) == "ObjectProperty" && !f.flag(*p, "computed") && f.key_of(f.get(*p, "key")).as_deref() == Some(key));
    // Every other theme the file defines, by its name: the line of its
    // call and of each token its literal tokens map sets.
    if let Some(detail) = detail.as_deref_mut() {
        for (c, _) in &calls {
            if *c == call {
                continue;
            }
            let Some(other) = f.unwrap(page, arg0(&f, *c), 0).filter(|o| f.ty(*o) == "ObjectExpression") else { continue };
            let Some(theme) = f.text_of(f.unwrap(page, prop_of(&f, other, "name").and_then(|p| f.get(p, "value")), 0)) else { continue };
            detail.push(OwnTokenEntry { key: theme.clone(), kind: "chain", theme: Some(theme.clone()), line: f.line(Some(*c)), ..Default::default() });
            let map = f.unwrap(page, prop_of(&f, other, "tokens").and_then(|p| f.get(p, "value")), 0);
            for p in map.filter(|m| f.ty(*m) == "ObjectExpression").map(|m| f.nodes(m, "properties")).unwrap_or_default() {
                let k = if f.ty(p) != "ObjectProperty" {
                    None
                } else if f.flag(p, "computed") {
                    f.text_of(f.unwrap(page, f.get(p, "key"), 0))
                } else {
                    f.key_of(f.get(p, "key"))
                };
                if let Some(k) = k.filter(|k| k.starts_with("--")) {
                    detail.push(OwnTokenEntry { token: Some(k.clone()), key: k, kind: "chain", theme: Some(theme.clone()), line: f.line(Some(p)), ..Default::default() });
                }
            }
        }
    }
    let dir = source_file.parent().map(Path::to_path_buf).unwrap_or_default();
    let program_body: Vec<N> = f.nodes(program, "body");
    // `imported(name, member)`.
    let imported = |f: &mut Forest, name: &str, member: Option<&str>| -> Option<Found> {
        for st in &program_body {
            if f.ty(*st) != "ImportDeclaration" {
                continue;
            }
            let spec = f.nodes(*st, "specifiers").into_iter().find(|x| f.get(*x, "local").and_then(|l| f.str(l, "name")).as_deref() == Some(name));
            let from = f.get(*st, "source").and_then(|s| f.str(s, "value")).unwrap_or_default();
            let Some(spec) = spec else { continue };
            if !from.starts_with('.') {
                continue;
            }
            let file = local_module_file(&dir, &from)?;
            if f.ty(spec) == "ImportNamespaceSpecifier" {
                let member = member?;
                return exported_value(f, &file, member, 0).map(|v| Found { member: true, ..v });
            }
            let nm = if f.ty(spec) == "ImportDefaultSpecifier" { "default".to_string() } else { f.get(spec, "imported").and_then(|i| f.str(i, "name").or_else(|| f.str(i, "value"))).unwrap_or_default() };
            return exported_value(f, &file, &nm, 0);
        }
        None
    };
    let source_at = At { scope: page, file: None, code: code.clone(), args: vec![] };
    // `importedValueAt(node, file)`: the file and line of a value read from
    // a file beside the theme.
    let imported_value_at = |f: &mut Forest, node: Option<N>, file: &Option<PathBuf>| -> (Option<PathBuf>, Option<u32>) {
        if file.is_some() {
            return (None, None);
        }
        match imported_value(f, page, node, 0, &dir, &imported) {
            Some(from) => match f.line(from.obj) {
                Some(line) => (Some(from.file.clone()), Some(line)),
                None => (None, None),
            },
            None => (None, None),
        }
    };
    // `placeOf(p, at)`: the line (and file) a property's value is written at.
    let place_of = |f: &mut Forest, p: N, at: &At| -> (Option<u32>, Option<PathBuf>) {
        let value = f.get(p, "value");
        let arg = value.filter(|v| f.ty(*v) == "Identifier").and_then(|v| {
            let nm = f.str(v, "name").unwrap_or_default();
            at.args.iter().find(|(k, _)| *k == nm).map(|(_, a)| *a)
        });
        if let Some(arg) = arg {
            let (file, line) = imported_value_at(f, Some(arg), &None);
            return match line {
                Some(l) => (Some(l), file),
                None => (f.line(Some(arg)), None),
            };
        }
        let (file, line) = imported_value_at(f, value, &at.file);
        match line {
            Some(l) => (Some(l), file),
            None => (f.line(Some(p)), at.file.clone()),
        }
    };
    // A theme the exported one extends that a file beside it defines: its
    // call and each token its literal tokens map sets, with that file.
    if let Some(detail) = detail.as_deref_mut() {
        let mut here: Vec<String> = detail.iter().filter(|e| e.kind == "chain").filter_map(|e| e.theme.clone()).collect();
        let imports_of = |f: &Forest, program: N, from_dir: &Path| -> Vec<PathBuf> {
            f.nodes(program, "body")
                .into_iter()
                .filter(|st| f.ty(*st) == "ImportDeclaration")
                .map(|st| f.get(st, "source").and_then(|s| f.str(s, "value")).unwrap_or_default())
                .filter(|from| from.starts_with('.'))
                .filter_map(|from| local_module_file(from_dir, &from))
                .filter(|file| !file.to_string_lossy().ends_with(".json"))
                .collect()
        };
        let mut queue: std::collections::VecDeque<PathBuf> = imports_of(&f, program, &dir).into();
        let mut read: Vec<PathBuf> = vec![source_file.clone()];
        while let Some(file) = queue.pop_front() {
            if read.contains(&file) || read.len() > 50 {
                continue;
            }
            read.push(file.clone());
            let Ok(text) = std::fs::read_to_string(&file) else { continue };
            let Some((ast, prog)) = parse(&text, true) else { continue };
            let i = f.add(ast);
            let prog = (i, prog);
            let fdir = file.parent().map(Path::to_path_buf).unwrap_or_default();
            queue.extend(imports_of(&f, prog, &fdir));
            fn each(f: &Forest, node: N, file: &Path, here: &mut Vec<String>, detail: &mut Vec<OwnTokenEntry>) {
                if f.ty(node) == "CallExpression" && f.get(node, "callee").map_or(false, |c| f.ty(c) == "Identifier" && f.str(c, "name").as_deref() == Some("defineTheme")) {
                    if let Some(obj) = f.list(node, "arguments").first().copied().flatten().filter(|o| f.ty(*o) == "ObjectExpression") {
                        let prop = |key: &str| f.nodes(obj, "properties").into_iter().find(|p| f.ty(*p) == "ObjectProperty" && !f.flag(*p, "computed") && f.key_of(f.get(*p, "key")).as_deref() == Some(key));
                        if let Some(theme) = f.text_of(prop("name").and_then(|p| f.get(p, "value"))).filter(|t| !t.is_empty() && !here.contains(t)) {
                            here.push(theme.clone());
                            detail.push(OwnTokenEntry { key: theme.clone(), kind: "chain", theme: Some(theme.clone()), file: Some(file.to_path_buf()), line: f.line(Some(node)), ..Default::default() });
                            let map = prop("tokens").and_then(|p| f.get(p, "value"));
                            for p in map.filter(|m| f.ty(*m) == "ObjectExpression").map(|m| f.nodes(m, "properties")).unwrap_or_default() {
                                let k = if f.ty(p) == "ObjectProperty" { f.key_of(f.get(p, "key")) } else { None };
                                if let Some(k) = k.filter(|k| k.starts_with("--")) {
                                    detail.push(OwnTokenEntry { token: Some(k.clone()), key: k, kind: "chain", theme: Some(theme.clone()), file: Some(file.to_path_buf()), line: f.line(Some(p)), ..Default::default() });
                                }
                            }
                        }
                    }
                }
                for (_, cs) in f.children(node) {
                    for c in cs {
                        each(f, c, file, here, detail);
                    }
                }
            }
            each(&f, prog, &file, &mut here, detail);
        }
    }
    let Some(def) = f.unwrap(page, arg0(&f, call), 0) else { return out };
    if f.ty(def) != "ObjectExpression" {
        return out;
    }
    if let Some(detail) = detail.as_deref_mut() {
        for p in f.nodes(def, "properties") {
            let k = if f.ty(p) == "ObjectProperty" && !f.flag(p, "computed") { f.key_of(f.get(p, "key")) } else { None };
            if let Some(k) = k {
                detail.push(OwnTokenEntry { key: k, kind: "field", scope: Some(String::new()), line: f.line(Some(p)), ..Default::default() });
            }
        }
    }
    let tokens_props: Vec<N> = f.nodes(def, "properties").into_iter().filter(|p| f.ty(*p) == "ObjectProperty" && !f.flag(*p, "computed") && f.key_of(f.get(*p, "key")).as_deref() == Some("tokens")).collect();
    if let Some(detail) = detail.as_deref_mut() {
        if tokens_props.len() > 1 {
            detail.push(OwnTokenEntry { key: "tokens".into(), kind: "duplicate", line: f.line(Some(tokens_props[0])), lines: Some(tokens_props.iter().map(|p| f.line(Some(*p))).collect()), ..Default::default() });
        }
    }
    // `blockOf(node, src)`: a value as a block, one read from a file beside
    // the theme read in that file.
    let block_of = |f: &mut Forest, node: Option<N>, src: &At| -> (Option<N>, At) {
        let from = if src.file.is_none() { imported_value(f, page, node, 0, &dir, &imported) } else { None };
        if let Some(from) = from {
            return (from.obj, At::of(&from));
        }
        let mut obj = f.unwrap(src.scope, node, 0);
        if let Some(o) = obj.filter(|o| f.ty(*o) == "MemberExpression" && !f.flag(*o, "computed")) {
            let read_key = f.get(o, "property").and_then(|p| f.str(p, "name"));
            let base = f.unwrap(src.scope, f.get(o, "object"), 0);
            let prop = base.filter(|b| f.ty(*b) == "ObjectExpression").and_then(|b| f.nodes(b, "properties").into_iter().find(|p| f.ty(*p) == "ObjectProperty" && f.key_of(f.get(*p, "key")) == read_key));
            obj = prop.and_then(|p| f.unwrap(src.scope, f.get(p, "value"), 0));
        }
        (obj, src.clone())
    };
    // Tokens a scope sets, each with its scope path and line.
    if let Some(detail) = detail.as_deref_mut() {
        for p in f.nodes(def, "properties") {
            let scope = if f.ty(p) == "ObjectProperty" && !f.flag(p, "computed") { f.key_of(f.get(p, "key")) } else { None };
            let Some(scope) = scope.filter(|s| ["components", "onDark", "onLight", "adaptations", "localTokens"].contains(&s.as_str())) else { continue };
            detail.push(OwnTokenEntry { key: scope.clone(), kind: "scope", line: f.line(Some(p)), ..Default::default() });
            #[allow(clippy::too_many_arguments)]
            fn walk(f: &mut Forest, node: Option<N>, at: Vec<String>, depth: usize, from: &At, block_of: &dyn Fn(&mut Forest, Option<N>, &At) -> (Option<N>, At), place_of: &dyn Fn(&mut Forest, N, &At) -> (Option<u32>, Option<PathBuf>), detail: &mut Vec<OwnTokenEntry>) {
                if depth > 12 {
                    return;
                }
                let (obj, src) = block_of(f, node, from);
                let Some(obj) = obj else { return };
                if f.ty(obj) == "ArrayExpression" {
                    for (i, el) in f.list(obj, "elements").into_iter().enumerate() {
                        let mut next = at.clone();
                        next.push(i.to_string());
                        walk(f, el, next, depth + 1, &src, block_of, place_of, detail);
                    }
                    return;
                }
                if f.ty(obj) != "ObjectExpression" {
                    return;
                }
                for q in f.nodes(obj, "properties") {
                    if f.ty(q) != "ObjectProperty" {
                        continue;
                    }
                    let k = if f.flag(q, "computed") { f.text_of(f.unwrap(src.scope, f.get(q, "key"), 0)) } else { f.key_of(f.get(q, "key")) };
                    let Some(k) = k.filter(|k| !k.is_empty()) else { continue };
                    let value = f.get(q, "value");
                    let leaf = block_of(f, value, &src).0;
                    let blockish = leaf.map_or(false, |l| matches!(f.ty(l), "ObjectExpression" | "ArrayExpression"));
                    if k.starts_with("--") || !blockish {
                        let (line, file) = place_of(f, q, &src);
                        detail.push(OwnTokenEntry { token: Some(k.clone()), key: k, kind: "scoped", scope: Some(at.join(".")), line, file, ..Default::default() });
                    } else {
                        detail.push(OwnTokenEntry { key: k.clone(), kind: "key", scope: Some(at.join(".")), line: f.line(Some(q)), file: src.file.clone(), ..Default::default() });
                        let mut next = at.clone();
                        next.push(k);
                        walk(f, value, next, depth + 1, &src, block_of, place_of, detail);
                    }
                }
            }
            let value = f.get(p, "value");
            walk(&mut f, value, vec![scope], 0, &source_at, &block_of, &place_of, detail);
        }
    }
    // The typography fields, as written.
    if let Some(detail) = detail.as_deref_mut() {
        let typo = prop_of(&f, def, "typography");
        #[allow(clippy::too_many_arguments)]
        fn walk(f: &mut Forest, node: Option<N>, at: &[String], in_file: &At, page: usize, dir: &Path, imported: &dyn Fn(&mut Forest, &str, Option<&str>) -> Option<Found>, imported_value_at: &dyn Fn(&mut Forest, Option<N>, &Option<PathBuf>) -> (Option<PathBuf>, Option<u32>), detail: &mut Vec<OwnTokenEntry>) {
            let from = if in_file.file.is_none() { imported_value(f, page, node, 0, dir, imported) } else { None };
            let (obj, src) = match &from {
                Some(x) => (x.obj, At::of(x)),
                None => (f.unwrap(in_file.scope, node, 0), in_file.clone()),
            };
            let Some(obj) = obj.filter(|o| f.ty(*o) == "ObjectExpression") else { return };
            for p in f.nodes(obj, "properties") {
                if f.ty(p) != "ObjectProperty" || f.flag(p, "computed") {
                    continue;
                }
                let Some(k) = f.key_of(f.get(p, "key")).filter(|k| !k.is_empty()) else { continue };
                let value = f.get(p, "value");
                let inner = if src.file.is_none() { imported_value(f, page, value, 0, dir, imported) } else { None };
                let v = match inner {
                    Some(x) => x.obj,
                    None => f.unwrap(src.scope, value, 0),
                };
                let mut key = at.to_vec();
                key.push(k);
                if v.is_some_and(|v| f.ty(v) == "ObjectExpression") {
                    detail.push(OwnTokenEntry { key: key.join("."), kind: "typography", line: f.line(Some(p)), file: src.file.clone(), block: true, ..Default::default() });
                    walk(f, value, &key, &src, page, dir, imported, imported_value_at, detail);
                } else {
                    let (ifile, iline) = imported_value_at(f, value, &src.file);
                    let (line, file) = match iline {
                        Some(l) => (Some(l), ifile),
                        None => (f.line(Some(p)), src.file.clone()),
                    };
                    let text = f.text_of(v);
                    let numeric = v.is_some_and(|v| f.ty(v) == "NumericLiteral");
                    let negative = v.filter(|v| f.ty(*v) == "UnaryExpression").and_then(|u| {
                        let arg = f.get(u, "argument").filter(|a| f.ty(*a) == "NumericLiteral")?;
                        Some((f.str(u, "operator").unwrap_or_default(), f.num(arg, "value").unwrap_or(0.0)))
                    });
                    let value = match (&text, numeric, &negative) {
                        (Some(t), _, _) => Some(Value::String(t.clone())),
                        (None, true, _) => v.and_then(|v| f.num(v, "value")).map(crate::json::num),
                        (None, false, Some((op, n))) if op == "-" => Some(crate::json::num(-n)),
                        _ => None,
                    };
                    detail.push(OwnTokenEntry { key: key.join("."), kind: "typography", line, file, expression: Some(text.is_none() && !numeric && negative.is_none()), value, ..Default::default() });
                }
            }
        }
        if let Some(t) = typo {
            let value = f.get(t, "value");
            walk(&mut f, value, &[], &source_at, page, &dir, &imported, &imported_value_at, detail);
        }
    }
    let Some(tokens_prop) = tokens_props.last().copied() else { return out };
    // `builtText(node)`: halves read by the theme file's own names.
    let built_text = |f: &Forest, node: Option<N>| -> Option<String> {
        if let Some(n) = node {
            if f.ty(n) == "ArrayExpression" {
                let els = f.list(n, "elements");
                if els.len() == 2 {
                    let halves: Vec<Option<String>> = els.iter().map(|e| f.text_of(f.unwrap(page, *e, 0))).collect();
                    if halves.iter().all(|h| h.is_some()) {
                        return Some(format!("light-dark({})", halves.into_iter().flatten().collect::<Vec<_>>().join(", ")));
                    }
                }
            }
        }
        f.text_of(node)
    };
    // `valueShape(node, unwrapIn)`: what a token's value is, as written.
    let value_shape = |f: &Forest, node: Option<N>, scope: usize, e: &mut OwnTokenEntry| {
        if let Some(t) = f.text_of(node) {
            e.kind = "text";
            e.value = Some(Value::String(t));
            return;
        }
        match node.map(|n| (n, f.ty(n))) {
            Some((n, "NumericLiteral")) => {
                e.kind = "number";
                e.value = f.num(n, "value").map(crate::json::num);
            }
            Some((n, "ArrayExpression")) => {
                e.kind = "pair";
                e.halves = Some(
                    f.list(n, "elements")
                        .into_iter()
                        .map(|el| {
                            let h = f.unwrap(scope, el, 0);
                            f.text_of(h).map(Value::String).or_else(|| h.filter(|h| f.ty(*h) == "NumericLiteral").and_then(|h| f.num(h, "value")).map(crate::json::num))
                        })
                        .collect(),
                );
            }
            Some((n, "ObjectExpression")) => {
                e.kind = "object";
                let mut m = crate::json::Map::new();
                for p in f.nodes(n, "properties").into_iter().filter(|p| f.ty(*p) == "ObjectProperty") {
                    let k = f.key_of(f.get(p, "key")).unwrap_or_else(|| "?".into());
                    let v = f.text_of(f.unwrap(page, f.get(p, "value"), 0)).map(Value::String).unwrap_or(Value::Null);
                    m.insert(k, v);
                }
                e.value = Some(Value::Object(m));
            }
            _ => e.kind = "other",
        }
    };
    struct Run<'a> {
        out: &'a mut IndexMap<String, Option<String>>,
        detail: Option<&'a mut Vec<OwnTokenEntry>>,
        unresolved: bool,
    }
    #[allow(clippy::too_many_arguments)]
    fn collect(f: &mut Forest, node: Option<N>, depth: usize, at: &At, run: &mut Run, page: usize, dir: &Path, imported: &dyn Fn(&mut Forest, &str, Option<&str>) -> Option<Found>, built_text: &dyn Fn(&Forest, Option<N>) -> Option<String>, place_of: &dyn Fn(&mut Forest, N, &At) -> (Option<u32>, Option<PathBuf>), value_shape: &dyn Fn(&Forest, Option<N>, usize, &mut OwnTokenEntry)) {
        let obj = f.unwrap(at.scope, node, 0);
        let from = if at.file.is_none() { imported_value(f, page, obj, 0, dir, imported) } else { None };
        if let Some(from) = from {
            run.unresolved = true;
            collect(f, from.obj, depth + 1, &At::of(&from), run, page, dir, imported, built_text, place_of, value_shape);
            return;
        }
        let Some(obj) = obj.filter(|o| f.ty(*o) == "ObjectExpression" && depth <= 20) else {
            run.unresolved = true;
            return;
        };
        for p in f.nodes(obj, "properties") {
            match f.ty(p) {
                "SpreadElement" => {
                    let a = f.get(p, "argument");
                    collect(f, a, depth + 1, at, run, page, dir, imported, built_text, place_of, value_shape);
                }
                "ObjectProperty" => {
                    let computed = f.flag(p, "computed");
                    let k = if computed { f.text_of(f.unwrap(at.scope, f.get(p, "key"), 0)) } else { f.key_of(f.get(p, "key")) };
                    let v = f.unwrap(at.scope, f.get(p, "value"), 0);
                    match &k {
                        Some(k) if k.starts_with("--") => {
                            run.out.insert(k.clone(), built_text(f, v));
                        }
                        _ if computed => run.unresolved = true,
                        _ => {}
                    }
                    if run.detail.is_some() && (k.is_some() || computed) {
                        let key = f.get(p, "key").and_then(|kn| f.span(kn)).map(|(s, e)| at.code.get(s..e).unwrap_or("").to_string()).unwrap_or_default();
                        let (line, file) = place_of(f, p, at);
                        let mut e = OwnTokenEntry { token: k.clone().filter(|k| k.starts_with("--")), key, line, file, not_token: k.as_ref().map_or(false, |k| !k.starts_with("--")), ..Default::default() };
                        value_shape(f, v, at.scope, &mut e);
                        run.detail.as_deref_mut().unwrap().push(e);
                    }
                }
                _ => run.unresolved = true,
            }
        }
    }
    let tv = f.get(tokens_prop, "value");
    let tokens_line = f.line(Some(tokens_prop));
    let mut run = Run { out: &mut out, detail: detail.as_deref_mut(), unresolved: false };
    collect(&mut f, tv, 0, &source_at, &mut run, page, &dir, &imported, &built_text, &place_of, &value_shape);
    let unresolved = run.unresolved;
    if let Some(detail) = detail.as_deref_mut() {
        // Only the last entry for a token is what the build writes.
        let page_entry = |e: &OwnTokenEntry| e.token.is_some() && e.kind != "scoped" && e.kind != "chain";
        let mut last: HashMap<String, usize> = HashMap::new();
        for (i, e) in detail.iter().enumerate() {
            if page_entry(e) {
                last.insert(e.token.clone().unwrap(), i);
            }
        }
        for i in 0..detail.len() {
            if page_entry(&detail[i]) && last.get(detail[i].token.as_deref().unwrap()) != Some(&i) {
                detail[i].overridden = true;
            }
        }
        if unresolved {
            detail.push(OwnTokenEntry { key: "tokens".into(), kind: "unresolved", line: tokens_line, ..Default::default() });
        }
    }
    out
}

/// `themeFileImports(file, {withRequire: true})`: every module a file
/// imports, re-exports or requires, as written.
pub fn theme_file_imports(file: &Path) -> Result<Vec<String>, ()> {
    use oxc_ast::ast::*;
    use oxc_ast_visit::{walk, Visit};
    let name = file.to_string_lossy();
    let ts = jsr::test(r"\.(?:ts|tsx|mts|cts)$", "", &name);
    let text = std::fs::read_to_string(file).map_err(|_| ())?;
    let alloc = oxc_allocator::Allocator::default();
    let st = if ts { oxc_span::SourceType::tsx() } else { oxc_span::SourceType::mjs().with_jsx(true) };
    let ret = oxc_parser::Parser::new(&alloc, &text, st).parse();
    if ret.diagnostics.has_errors() || ret.fatal_error {
        return Err(());
    }
    #[derive(Default)]
    struct C {
        imports: Vec<String>,
        named: Vec<String>,
        all: Vec<String>,
        dynamic: Vec<String>,
        required: Vec<String>,
        equals: Vec<String>,
    }
    impl<'a> Visit<'a> for C {
        fn visit_import_declaration(&mut self, it: &ImportDeclaration<'a>) {
            self.imports.push(it.source.value.display().to_string());
        }
        fn visit_export_from_declaration(&mut self, it: &ExportFromDeclaration<'a>) {
            self.named.push(it.source.value.display().to_string());
        }
        fn visit_export_all_declaration(&mut self, it: &ExportAllDeclaration<'a>) {
            if it.exported.is_some() {
                self.named.push(it.source.value.display().to_string());
            } else {
                self.all.push(it.source.value.display().to_string());
            }
        }
        fn visit_import_expression(&mut self, it: &ImportExpression<'a>) {
            if let Expression::StringLiteral(s) = &it.source {
                self.dynamic.push(s.value.display().to_string());
            }
            walk::walk_import_expression(self, it);
        }
        fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
            if let Expression::Identifier(id) = &it.callee {
                if id.name == "require" {
                    if let Some(Argument::StringLiteral(s)) = it.arguments.first() {
                        self.required.push(s.value.display().to_string());
                    }
                }
            }
            walk::walk_call_expression(self, it);
        }
        fn visit_ts_import_equals_declaration(&mut self, it: &TSImportEqualsDeclaration<'a>) {
            if let TSModuleReference::ExternalModuleReference(r) = &it.module_reference {
                self.equals.push(r.expression.value.display().to_string());
            }
            walk::walk_ts_import_equals_declaration(self, it);
        }
    }
    let mut c = C::default();
    c.visit_program(&ret.program);
    let mut out = c.imports;
    out.extend(c.named);
    out.extend(c.all);
    out.extend(c.dynamic);
    out.extend(c.required);
    out.extend(c.equals);
    Ok(out)
}

fn is_generated_palette_file(dir: &Path, slug: &str, file: &Path) -> bool {
    let tokens = dir.join("tokens");
    match file.strip_prefix(&tokens) {
        Ok(rel) => {
            let r = rel.to_string_lossy();
            !r.is_empty() && !r.contains('/') && r.starts_with(&format!("{slug}.palette"))
        }
        Err(_) => false,
    }
}

/// `ownSourceFiles(cwd, slug)`.
pub fn own_source_files(cwd: &Path, slug: &str) -> Vec<PathBuf> {
    let f = theme_files(cwd, slug);
    if std::fs::metadata(&f.ts).is_err() {
        return vec![];
    }
    let mut seen: Vec<PathBuf> = vec![];
    let mut files = vec![];
    let mut queue: std::collections::VecDeque<PathBuf> = [f.ts.clone()].into();
    while let Some(file) = queue.pop_front() {
        if seen.contains(&file) {
            continue;
        }
        seen.push(file.clone());
        files.push(file.clone());
        let specs = theme_file_imports(&file).unwrap_or_default();
        for spec in specs {
            if !spec.starts_with('.') {
                continue;
            }
            if let Some(target) = local_module_file(file.parent().unwrap_or(Path::new("")), &spec) {
                if target != f.settings_ts && !is_generated_palette_file(&f.dir, slug, &target) {
                    queue.push_back(target);
                }
            }
        }
    }
    files
}

/// `themeSourceHash(cwd, slug)`.
pub fn theme_source_hash(cwd: &Path, slug: &str) -> String {
    use sha2::{Digest, Sha256};
    let f = theme_files(cwd, slug);
    let mut h = Sha256::new();
    if std::fs::metadata(&f.ts).is_err() {
        h.update(format!("{}\0", f.ts.file_name().unwrap().to_string_lossy()).as_bytes());
        h.update(crate::commands::experimental::theme_editor::writer::theme_module_source(slug).as_bytes());
        return hex_of(&h.finalize())[..16].to_string();
    }
    for file in own_source_files(cwd, slug) {
        let rel = crate::commands::experimental::theme_editor::project::rel(&f.dir, &file);
        h.update(format!("{rel}\0").as_bytes());
        h.update(std::fs::read(&file).unwrap_or_default());
    }
    hex_of(&h.finalize())[..16].to_string()
}

/// `blockOf(file, keys)`: one block of a built theme module, every key with
/// its text value (a [light, dark] pair as its light-dark()), else none.
pub fn block_of(file: &Path, keys: &[&str]) -> IndexMap<String, Option<String>> {
    let mut out = IndexMap::new();
    let Ok(text) = std::fs::read_to_string(file) else { return out };
    let Some((ast, program)) = parse(&text, true) else { return out };
    let mut f = Forest::default();
    let a = f.add(ast);
    for st in f.nodes((a, program), "body") {
        let decl = f.get(st, "declaration").and_then(|d| f.nodes(d, "declarations").first().copied());
        let mut obj = decl.and_then(|d| f.get(d, "init"));
        if let Some(o) = obj {
            if f.ty(o) == "CallExpression" {
                obj = f.list(o, "arguments").first().copied().flatten();
            }
        }
        for key in keys {
            obj = match obj {
                Some(o) if f.ty(o) == "ObjectExpression" => f.nodes(o, "properties").into_iter().find(|p| f.key_name(*p).as_deref() == Some(*key)).and_then(|p| f.get(p, "value")),
                _ => None,
            };
        }
        let Some(obj) = obj.filter(|o| f.ty(*o) == "ObjectExpression") else { continue };
        for p in f.nodes(obj, "properties") {
            let Some(k) = f.key_value(p) else { continue };
            let v = f.get(p, "value");
            let val = match v {
                Some(v) if f.ty(v) == "StringLiteral" => f.str(v, "value"),
                Some(v) if f.ty(v) == "ArrayExpression" => {
                    let els = f.list(v, "elements");
                    if els.len() == 2 && els.iter().all(|e| f.is(*e, "StringLiteral")) {
                        Some(format!("light-dark({})", els.iter().map(|e| f.str(e.unwrap(), "value").unwrap_or_default()).collect::<Vec<_>>().join(", ")))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            out.insert(k, val);
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

/// `topTokensOf(file)`.
pub fn top_tokens_of(file: &Path) -> IndexMap<String, Option<String>> {
    block_of(file, &["tokens"]).into_iter().filter(|(k, _)| k.starts_with("--")).collect()
}

/// `namedInOwnSource(cwd, slug)`.
fn named_in_own_source(cwd: &Path, slug: &str) -> impl Fn(&str) -> bool {
    let text: String = own_source_files(cwd, slug).iter().map(|f| std::fs::read_to_string(f).unwrap_or_default()).collect::<Vec<_>>().join("\n");
    let typography = jsr::test(r"\btypography\b", "", &text);
    move |name: &str| {
        if text.contains(name) {
            return true;
        }
        if typography {
            if let Some(role) = jsr::group(r"^--font-family-([a-z]+)$", "", name, 1) {
                if !role.is_empty() && text.contains(&role) {
                    return true;
                }
            }
            if jsr::test(r"^--text-([a-z]+)-\d*-?weight$", "", name) {
                let role = jsr::group(r"^--text-([a-z]+)", "", name, 1).unwrap_or_default();
                if text.contains(&role) && text.contains("weight") {
                    return true;
                }
            }
        }
        !name.starts_with("--") && text.contains(&jsr::replace_fn("-([a-z])", "g", name, |m| m[1].unwrap_or("").to_uppercase()))
    }
}

/// The base module a built settings module names (`// Built on …`).
fn built_on(cwd: &Path, module: &str) -> Option<PathBuf> {
    let like = jsr::group(r"\/\/ Built on @astryxdesign\/theme-([a-z0-9-]+) ", "", module, 1)?;
    crate::commands::experimental::theme_editor::project::base_module(cwd, &like)
}

/// `builtOwnTokens(cwd, slug)`.
fn built_own_tokens(cwd: &Path, slug: &str) -> Option<IndexMap<String, Option<String>>> {
    let f = theme_files(cwd, slug);
    let module = std::fs::read_to_string(&f.settings_ts).ok()?;
    let built = jsr::group(r"\/\/ Built with \S+\.theme\.ts ([0-9a-f]{16})\.", "", &module, 1)?;
    if std::fs::metadata(&f.js).is_err() || built != theme_source_hash(cwd, slug) {
        return None;
    }
    #[derive(PartialEq)]
    enum Given {
        Text(String),
        Pair,
        Other,
    }
    let mut settings: HashMap<String, Given> = HashMap::new();
    let (ast, program) = parse(&module, true)?;
    let mut forest = Forest::default();
    let a = forest.add(ast);
    fn visit(f: &Forest, n: N, settings: &mut HashMap<String, Given>) {
        if f.ty(n) == "CallExpression" && f.get(n, "callee").and_then(|c| f.str(c, "name")).as_deref() == Some("defineTheme") {
            if let Some(arg) = f.list(n, "arguments").first().copied().flatten().filter(|a| f.ty(*a) == "ObjectExpression") {
                let tokens = f.nodes(arg, "properties").into_iter().find(|p| f.key_value(*p).as_deref() == Some("tokens") && f.is(f.get(*p, "value"), "ObjectExpression"));
                if let Some(t) = tokens {
                    for p in f.nodes(f.get(t, "value").unwrap(), "properties") {
                        let Some(k) = f.key_value(p) else { continue };
                        let v = f.get(p, "value");
                        let g = match v {
                            Some(v) if f.ty(v) == "StringLiteral" => Given::Text(f.str(v, "value").unwrap_or_default()),
                            Some(v) if f.ty(v) == "ArrayExpression" => Given::Pair,
                            _ => Given::Other,
                        };
                        settings.insert(k, g);
                    }
                }
                return;
            }
        }
        for (_, cs) in f.children(n) {
            for c in cs {
                visit(f, c, settings);
            }
        }
    }
    visit(&forest, (a, program), &mut settings);
    let base = built_on(cwd, &module).map(|b| top_tokens_of(&b)).unwrap_or_default();
    let named = named_in_own_source(cwd, slug);
    let mut out = IndexMap::new();
    for (k, v) in top_tokens_of(&f.js) {
        let own = match settings.get(&k) {
            None => !base.contains_key(&k) || base.get(&k) != Some(&v),
            Some(Given::Pair) => !jsr::test(r"^light-dark\(", "", v.as_deref().unwrap_or("")),
            Some(Given::Other) => false,
            Some(Given::Text(g)) => Some(g.as_str()) != v.as_deref(),
        };
        if own && named(&k) {
            out.insert(k, v);
        }
    }
    Some(out)
}

thread_local! {
    static OWN_TOKENS: std::cell::RefCell<Vec<(String, IndexMap<String, Option<String>>)>> = Default::default();
}

/// `ownTokens(cwd, slug)`: the page-wide tokens the own source sets, as
/// written and as its build shows them.
pub fn own_tokens(cwd: &Path, slug: &str) -> IndexMap<String, Option<String>> {
    use sha2::{Digest, Sha256};
    let f = theme_files(cwd, slug);
    let text = |p: &Path| std::fs::read_to_string(p).ok();
    let mut parts: Vec<serde_json::Value> = vec![serde_json::json!(cwd.to_string_lossy()), serde_json::json!(slug), serde_json::json!(text(&f.settings_ts)), serde_json::json!(text(&f.js))];
    for file in own_source_files(cwd, slug) {
        parts.push(serde_json::json!([file.to_string_lossy(), text(&file)]));
    }
    let key = hex_of(&Sha256::digest(serde_json::to_string(&parts).unwrap().as_bytes()));
    if let Some(kept) = OWN_TOKENS.with(|c| c.borrow().iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone())) {
        return kept;
    }
    let mut out = own_page_tokens(cwd, slug);
    if let Some(from_build) = built_own_tokens(cwd, slug) {
        for (k, v) in from_build {
            out.insert(k, v);
        }
    }
    OWN_TOKENS.with(|c| {
        let mut c = c.borrow_mut();
        c.push((key, out.clone()));
        if c.len() > 8 {
            c.remove(0);
        }
    });
    out
}

/// `ownSourceTokenValues(cwd, slug)`: the values the own source gives
/// page-wide tokens as plain text, by token.
pub fn own_source_token_values(cwd: &Path, slug: &str) -> crate::json::Map<String, crate::json::Value> {
    let mut out = crate::json::Map::new();
    for (k, v) in own_tokens(cwd, slug) {
        if let Some(v) = v {
            out.insert(k, crate::json::Value::String(v));
        }
    }
    out
}

/// `ownPartTokens(cwd, slug, part, scope, state)`.
pub fn own_part_tokens(cwd: &Path, slug: &str, part: &str, scope: &str, state: Option<&str>) -> IndexMap<String, Option<String>> {
    let mut at: Vec<&str> = vec!["components", part, scope];
    if let Some(s) = state {
        at.push(s);
    }
    let mut out = IndexMap::new();
    let f = theme_files(cwd, slug);
    let Ok(module) = std::fs::read_to_string(&f.settings_ts) else { return out };
    let stamp = jsr::group(r"\/\/ Built with \S+\.theme\.ts ([0-9a-f]{16})\.", "", &module, 1);
    let css = |k: &str| if k.starts_with("--") { k.to_string() } else { jsr::replace_fn("[A-Z]", "g", k, |m| format!("-{}", m[0].unwrap_or("").to_lowercase())) };
    if stamp.is_none() || stamp.as_deref() != Some(theme_source_hash(cwd, slug).as_str()) {
        for (k, v) in block_of(&f.ts, &at) {
            out.insert(css(&k), v);
        }
        return out;
    }
    let base = built_on(cwd, &module).map(|b| block_of(&b, &at)).unwrap_or_default();
    let settings = block_of(&f.settings_ts, &at);
    let named = named_in_own_source(cwd, slug);
    for (k, v) in block_of(&f.js, &at) {
        let given = if settings.contains_key(&k) { settings.get(&k).cloned() } else { base.get(&k).cloned() };
        if given != Some(v.clone()) && named(&k) {
            out.insert(css(&k), v);
        }
    }
    out
}

/// `baseComponentReads(cwd, like, target)`: the tokens a base theme's own
/// component rules for a part read through var().
pub fn base_component_reads(cwd: &Path, like: Option<&str>, target: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let Some(like) = like.filter(|l| !l.is_empty()) else { return out };
    let Some(file) = crate::commands::experimental::theme_editor::project::base_module(cwd, like) else { return out };
    let Ok(text) = std::fs::read_to_string(&file) else { return out };
    let Ok(p) = crate::js::babel_print::convert::parse(&text, "x.js", false, false) else { return out };
    let mut ast = p.ast;
    crate::js::babel_print::attach::attach(&mut ast, p.program, &text, &p.paren_spans);
    let mut f = Forest::default();
    let a = f.add(ast);
    fn strings(f: &Forest, n: N, acc: &mut String) {
        let node = &f.asts[n.0].nodes[n.1];
        for (_, v) in &node.fields {
            if let V::S(s) = v {
                acc.push_str(s);
                acc.push('\u{1}');
            }
        }
        if let Some(r) = &node.extra.raw {
            acc.push_str(r);
            acc.push('\u{1}');
        }
        for c in node.leading.iter().chain(node.trailing.iter()).chain(node.inner.iter()).flatten() {
            acc.push_str(&c.value);
            acc.push('\u{1}');
        }
        for (_, cs) in f.children(n) {
            for c in cs {
                strings(f, c, acc);
            }
        }
    }
    fn visit(f: &Forest, n: N, target: &str, out: &mut Vec<String>) -> bool {
        if f.ty(n) == "ObjectProperty" && f.key_name(n).as_deref() == Some("components") && f.is(f.get(n, "value"), "ObjectExpression") {
            let obj = f.get(n, "value").unwrap();
            if let Some(part) = f.nodes(obj, "properties").into_iter().find(|p| f.key_value(*p).as_deref() == Some(target)) {
                if let Some(v) = f.get(part, "value") {
                    let mut acc = String::new();
                    strings(f, v, &mut acc);
                    for m in jsr::match_all(r"var\(\s*(--[a-z0-9-]+)", "gi", &acc) {
                        let t = m[1].clone().unwrap();
                        if !out.contains(&t) {
                            out.push(t);
                        }
                    }
                }
            }
            return true;
        }
        for (_, cs) in f.children(n) {
            for c in cs {
                visit(f, c, target, out);
            }
        }
        false
    }
    visit(&f, (a, p.program), target, &mut out);
    out
}

/// Bytes as lower-case hex.
pub fn hex_of(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

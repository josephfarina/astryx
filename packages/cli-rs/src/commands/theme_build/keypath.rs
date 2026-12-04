//! `keyPathIndex` and `keyPathLine` (`api/theme/build/null-values.mjs`): the
//! line a theme source writes a key path at, read from the source's syntax
//! tree. The JS CLI reads a Babel tree; this reads oxc's, walked in the same
//! order with the same rules.

use oxc::allocator::Allocator;
use oxc::ast::ast::*;
use oxc::ast_visit::{walk, Visit};
use oxc::parser::Parser;
use oxc::span::SourceType;
use std::collections::{HashMap, HashSet};

/// One literal property: its keys from the outermost object, its line, and
/// the root object it sits in.
struct Entry {
    stack: Vec<String>,
    line: usize,
    root: usize,
}

/// The key paths a source writes, by their last key.
#[derive(Default)]
pub struct KeyIndex {
    by_key: HashMap<String, Vec<Entry>>,
    /// The roots of the themes the built export extends in its own file.
    bases: HashSet<usize>,
}

impl KeyIndex {
    /// The index's answer with `{fromRoot: true, bases}`: the key path
    /// matched from the outermost object, in the built theme's own objects
    /// (or, with `bases`, only in the base objects the same file defines).
    pub fn line_from_root(&self, key_path: &[String], bases: bool) -> Option<usize> {
        let last = key_path.last()?;
        for e in self.by_key.get(last)? {
            if self.bases.contains(&e.root) == bases && e.stack.len() == key_path.len() && e.stack == key_path {
                return Some(e.line);
            }
        }
        None
    }

    /// The line of the first property whose keys end in `key_path`.
    pub fn line(&self, key_path: &[String]) -> Option<usize> {
        let last = key_path.last()?;
        for e in self.by_key.get(last)? {
            if e.stack.len() >= key_path.len() && key_path.iter().enumerate().all(|(i, k)| &e.stack[e.stack.len() - key_path.len() + i] == k) {
                return Some(e.line);
            }
        }
        None
    }
}

/// `keyPathLine(source, keyPath, file)`.
pub fn key_path_line(source: &str, key_path: &[String], file: &str) -> Option<usize> {
    key_path_index(source, file).line(key_path)
}

/// `sourcePlugins(file)`: `.ts`, `.mts` and `.cts` read without JSX.
fn source_type(file: &str) -> SourceType {
    let lower = file.to_ascii_lowercase();
    let ts_only = lower.ends_with(".ts") || lower.ends_with(".mts") || lower.ends_with(".cts");
    if ts_only { SourceType::ts() } else { SourceType::tsx() }.with_module(true)
}

/// `keyPathIndex(source, file)`: every literal property of the source, read
/// once. A value given through a call's argument, a const of the module or
/// a spread keeps the key it sits under.
pub fn key_path_index(source: &str, file: &str) -> KeyIndex {
    key_path_index_for(source, file, None)
}

/// `keyPathIndex(source, file, {exportName})`: with the export built
/// (`default` when None), whose same-file bases `line_from_root` tells apart.
pub fn key_path_index_for(source: &str, file: &str, export_name: Option<&str>) -> KeyIndex {
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, source, source_type(file)).parse();
    if !ret.diagnostics.is_empty() {
        return KeyIndex::default();
    }
    let program = ret.program;
    let mut consts: HashMap<String, &Expression> = HashMap::new();
    for stmt in &program.body {
        let decl = match stmt {
            Statement::VariableDeclaration(d) => Some(&**d),
            Statement::ExportDeclaration(e) => match &e.declaration {
                Declaration::VariableDeclaration(d) => Some(&**d),
                _ => None,
            },
            _ => None,
        };
        if let Some(d) = decl {
            for v in &d.declarations {
                if let (BindingPattern::BindingIdentifier(id), Some(init)) = (&v.id, &v.init) {
                    consts.insert(id.name.to_string(), init);
                }
            }
        }
    }
    let mut lines = vec![0usize];
    for (i, b) in source.bytes().enumerate() {
        if b == b'\n' {
            lines.push(i + 1);
        }
    }
    let mut w = Walker { source, line_starts: lines, consts, following: HashSet::new(), roots: 0, node_roots: HashMap::new(), index: KeyIndex::default() };
    w.visit_program(&program);
    let mut index = w.index;
    for start in same_file_bases(&program, export_name) {
        if let Some(root) = w.node_roots.get(&start) {
            index.bases.insert(*root);
        }
    }
    index
}

fn unwrap_expression<'r, 'a>(mut e: &'r Expression<'a>) -> &'r Expression<'a> {
    while let Some(inner) = is_wrapper(e) {
        e = inner;
    }
    e
}

/// `themeObjectOf(node, consts)`: the object literal an expression stands
/// for, through consts and a call's first argument; by its start offset.
fn theme_object_of<'r, 'a>(e: &'r Expression<'a>, consts: &HashMap<String, &'r Expression<'a>>, depth: usize) -> Option<&'r ObjectExpression<'a>> {
    if depth > 8 {
        return None;
    }
    match unwrap_expression(e) {
        Expression::Identifier(id) => consts.get(id.name.as_str()).and_then(|init| theme_object_of(init, consts, depth + 1)),
        Expression::CallExpression(c) => c.arguments.first().and_then(|a| a.as_expression()).and_then(|a| theme_object_of(a, consts, depth + 1)),
        Expression::ObjectExpression(o) => Some(o),
        _ => None,
    }
}

/// `extendsOf(object)`: the `extends` value an object literal writes.
fn extends_of<'r, 'a>(o: &'r ObjectExpression<'a>) -> Option<&'r Expression<'a>> {
    o.properties.iter().find_map(|p| match p {
        ObjectPropertyKind::ObjectProperty(p) if !p.computed && p.kind == PropertyKind::Init && !p.method => {
            let key = match &p.key {
                PropertyKey::StaticIdentifier(id) => Some(id.name.as_str()),
                PropertyKey::StringLiteral(s) => s.value.as_str(),
                _ => None,
            };
            (key == Some("extends")).then(|| unwrap_expression(&p.value))
        }
        _ => None,
    })
}

/// `sameFileBases(ast, exportName)` (theme-object.mjs): the theme objects
/// the built export extends inside its own file, nearest first, by start.
fn same_file_bases(program: &Program, export_name: Option<&str>) -> Vec<u32> {
    /// What an export gives: a binding of the module, or the default's value.
    enum Given<'r, 'a> {
        Local(String),
        Value(Option<&'r Expression<'a>>),
    }
    let mut consts: HashMap<String, &Expression> = HashMap::new();
    let mut exported: HashMap<String, Given> = HashMap::new();
    for stmt in &program.body {
        match stmt {
            Statement::VariableDeclaration(d) => {
                for v in &d.declarations {
                    if let (BindingPattern::BindingIdentifier(id), Some(init)) = (&v.id, &v.init) {
                        consts.insert(id.name.to_string(), init);
                    }
                }
            }
            Statement::ExportDeclaration(e) => {
                if let Declaration::VariableDeclaration(d) = &e.declaration {
                    for v in &d.declarations {
                        if let BindingPattern::BindingIdentifier(id) = &v.id {
                            if let Some(init) = &v.init {
                                consts.insert(id.name.to_string(), init);
                            }
                            exported.insert(id.name.to_string(), Given::Local(id.name.to_string()));
                        }
                    }
                }
            }
            Statement::ExportNamedDeclaration(e) => {
                for spec in &e.specifiers {
                    exported.insert(spec.exported.name().to_string(), Given::Local(spec.local.name().to_string()));
                }
            }
            Statement::ExportDefaultDeclaration(e) => {
                exported.insert("default".into(), Given::Value(e.declaration.as_expression()));
            }
            _ => {}
        }
    }
    let of_local = |name: &str| consts.get(name).and_then(|init| theme_object_of(init, &consts, 1));
    let built = match exported.get(export_name.unwrap_or("default")) {
        Some(Given::Local(name)) => of_local(name),
        Some(Given::Value(Some(e))) => theme_object_of(e, &consts, 0),
        _ => None,
    };
    let mut bases: Vec<&ObjectExpression> = Vec::new();
    let Some(built) = built else { return Vec::new() };
    let mut object = built;
    for _ in 0..8 {
        let next = match extends_of(object) {
            Some(Expression::Identifier(id)) if consts.contains_key(id.name.as_str()) => of_local(id.name.as_str()),
            _ => None,
        };
        let Some(next) = next else { break };
        if std::ptr::eq(next, built) || bases.iter().any(|b| std::ptr::eq(*b, next)) {
            break;
        }
        bases.push(next);
        object = next;
    }
    bases.iter().map(|b| b.span.start).collect()
}

struct Walker<'s, 'r, 'a> {
    source: &'s str,
    line_starts: Vec<usize>,
    consts: HashMap<String, &'r Expression<'a>>,
    following: HashSet<String>,
    roots: usize,
    /// Each root object, by its start offset.
    node_roots: HashMap<u32, usize>,
    index: KeyIndex,
}

fn is_wrapper<'r, 'a>(e: &'r Expression<'a>) -> Option<&'r Expression<'a>> {
    match e {
        Expression::ParenthesizedExpression(p) => Some(&p.expression),
        Expression::TSAsExpression(p) => Some(&p.expression),
        Expression::TSSatisfiesExpression(p) => Some(&p.expression),
        Expression::TSNonNullExpression(p) => Some(&p.expression),
        Expression::TSTypeAssertion(p) => Some(&p.expression),
        _ => None,
    }
}

impl<'s, 'r, 'a> Walker<'s, 'r, 'a> {
    fn line_of(&self, offset: u32) -> usize {
        let _ = self.source;
        match self.line_starts.binary_search(&(offset as usize)) {
            Ok(i) => i + 1,
            Err(i) => i,
        }
    }

    fn key_of(key: &PropertyKey) -> Option<String> {
        match key {
            PropertyKey::StaticIdentifier(id) => Some(id.name.to_string()),
            PropertyKey::StringLiteral(s) => Some(s.value.as_str().unwrap_or("").to_string()),
            PropertyKey::NumericLiteral(n) => Some(crate::json::js_number_to_string(n.value)),
            _ => None,
        }
    }

    /// `value(node, stack, root)`.
    fn value(&mut self, e: &Expression<'a>, stack: &[String], root: usize) {
        if let Some(inner) = is_wrapper(e) {
            return self.value(inner, stack, root);
        }
        match e {
            Expression::Identifier(id) => {
                let name = id.name.to_string();
                if let Some(init) = self.consts.get(&name).copied() {
                    if !self.following.contains(&name) {
                        self.following.insert(name.clone());
                        self.value(init, stack, root);
                        self.following.remove(&name);
                    }
                }
            }
            Expression::CallExpression(c) => {
                self.node(&c.callee, &[], root);
                for a in &c.arguments {
                    match a {
                        // A spread argument is no object: its children start again.
                        Argument::SpreadElement(s) => self.visit_expression_children_of_spread(s),
                        other => self.value(other.to_expression(), stack, root),
                    }
                }
            }
            _ => self.node(e, stack, root),
        }
    }

    fn visit_expression_children_of_spread(&mut self, s: &SpreadElement<'a>) {
        self.visit_expression(&s.argument);
    }

    /// `visit(node, stack, root)` for an expression.
    fn node(&mut self, e: &Expression<'a>, stack: &[String], root: usize) {
        match e {
            Expression::ObjectExpression(o) => {
                let own = if stack.is_empty() && root == 0 {
                    self.roots += 1;
                    self.roots
                } else {
                    root
                };
                if own != root {
                    self.node_roots.insert(o.span.start, own);
                }
                for p in &o.properties {
                    match p {
                        ObjectPropertyKind::SpreadProperty(s) => self.value(&s.argument, stack, own),
                        ObjectPropertyKind::ObjectProperty(p) => {
                            if p.method || p.kind != PropertyKind::Init {
                                // Babel's ObjectMethod: no property to place.
                                continue;
                            }
                            let k = if p.computed { None } else { Self::key_of(&p.key) };
                            let Some(k) = k else { continue };
                            let mut next = stack.to_vec();
                            next.push(k.clone());
                            let line = self.line_of(p.span.start);
                            self.index.by_key.entry(k).or_default().push(Entry { stack: next.clone(), line, root: own });
                            self.value(&p.value, &next, own);
                        }
                    }
                }
            }
            Expression::ArrayExpression(a) => {
                for (i, el) in a.elements.iter().enumerate() {
                    let mut next = stack.to_vec();
                    next.push(i.to_string());
                    match el {
                        ArrayExpressionElement::SpreadElement(s) => self.visit_expression(&s.argument),
                        ArrayExpressionElement::Elision(_) => {}
                        other => self.node(other.to_expression(), &next, root),
                    }
                }
            }
            _ => {
                if let Some(inner) = is_wrapper(e) {
                    return self.node(inner, stack, root);
                }
                walk::walk_expression(self, e);
            }
        }
    }
}

impl<'s, 'r, 'a> Visit<'a> for Walker<'s, 'r, 'a> {
    fn visit_expression(&mut self, e: &Expression<'a>) {
        self.node(e, &[], 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn lines() {
        let src = "const r = {multiplier: 2};\nexport default defineTheme({\n  name: 'x',\n  radius: {base: 4},\n  tokens: {...r},\n});\n";
        let idx = key_path_index(src, "t.mjs");
        assert_eq!(idx.line(&p(&["name"])), Some(3));
        assert_eq!(idx.line(&p(&["radius"])), Some(4));
        assert_eq!(idx.line(&p(&["radius", "base"])), Some(4));
        assert_eq!(idx.line(&p(&["tokens", "multiplier"])), Some(1));
        assert_eq!(idx.line(&p(&["nope"])), None);
    }
}

/// `keyValueLine(source, key, value, file)` (null-values.mjs): the line of the
/// first property named `key` whose value is that string or number as
/// written; None for any other value.
pub fn key_value_line(source: &str, key: &str, value: &crate::json::Value, file: &str) -> Option<usize> {
    use crate::json::Value;
    if !matches!(value, Value::String(_) | Value::Number(_)) {
        return None;
    }
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, source, source_type(file)).parse();
    if !ret.diagnostics.is_empty() {
        return None;
    }
    struct Find<'v> {
        key: &'v str,
        value: &'v Value,
        found: Option<u32>,
    }
    fn unwrapped<'b, 'a>(mut e: &'b Expression<'a>) -> &'b Expression<'a> {
        loop {
            e = match e {
                Expression::TSAsExpression(p) => &p.expression,
                Expression::TSSatisfiesExpression(p) => &p.expression,
                Expression::TSNonNullExpression(p) => &p.expression,
                Expression::TSTypeAssertion(p) => &p.expression,
                Expression::ParenthesizedExpression(p) => &p.expression,
                _ => return e,
            };
        }
    }
    impl<'a> Visit<'a> for Find<'_> {
        fn visit_object_property(&mut self, p: &ObjectProperty<'a>) {
            if self.found.is_some() {
                return;
            }
            if !p.computed && p.kind == PropertyKind::Init {
                let k = match &p.key {
                    PropertyKey::StaticIdentifier(id) => Some(id.name.to_string()),
                    PropertyKey::StringLiteral(s) => Some(s.value.display().to_string()),
                    PropertyKey::NumericLiteral(n) => Some(crate::json::js_number_to_string(n.value)),
                    _ => None,
                };
                let same = match (unwrapped(&p.value), self.value) {
                    (Expression::StringLiteral(s), Value::String(v)) => s.value.display().to_string() == *v,
                    (Expression::NumericLiteral(n), Value::Number(v)) => v.as_f64() == Some(n.value),
                    _ => false,
                };
                if k.as_deref() == Some(self.key) && same {
                    self.found = Some(p.span.start);
                    return;
                }
            }
            walk::walk_object_property(self, p);
        }
    }
    let mut f = Find { key, value, found: None };
    f.visit_program(&ret.program);
    let offset = f.found? as usize;
    Some(source[..offset.min(source.len())].matches('\n').count() + 1)
}

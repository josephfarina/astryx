//! `api/theme/build/input-fields.mjs`: the fields Core's theme input takes,
//! read from Core's own declarations, and each field a theme's sources (or
//! its loaded input) write that it does not take.
//!
//! The JS CLI reads Babel trees; this reads oxc's, converted into a small
//! owned tree holding what the field check follows.

use super::nodepath;
use crate::json::Value;
use indexmap::IndexMap;
use oxc::allocator::Allocator;
use oxc::ast::ast::*;
use oxc::ast_visit::{walk, Visit};
use oxc::parser::Parser;
use oxc::span::SourceType;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The declaration files beside Core's built theme module that declare its input.
pub const INPUT_DECLARATION_FILES: [&str; 3] = ["defineTheme.d.ts", "onMediaTokens.d.ts", "types.d.ts"];

/// `InputFields`: the fields each part of Core's theme input takes.
#[derive(Clone, Debug, Default)]
pub struct InputFields {
    pub theme: Vec<String>,
    pub surface: Vec<String>,
    pub typography: Vec<String>,
    pub role: Vec<String>,
    pub scale: Vec<String>,
    pub levels: Vec<String>,
}

fn js(s: oxc::str::JSStr) -> String {
    s.as_str().unwrap_or("").to_string()
}

fn property_key_name(key: &PropertyKey) -> Option<String> {
    match key {
        PropertyKey::StaticIdentifier(id) => Some(id.name.to_string()),
        PropertyKey::StringLiteral(s) => Some(js(s.value)),
        _ => None,
    }
}

/// `inputFieldsFrom(declarations)`: null when a file is missing or names no
/// field.
pub fn input_fields_from(declarations: &[Option<String>]) -> Option<InputFields> {
    if declarations.len() != INPUT_DECLARATION_FILES.len() {
        return None;
    }
    // Interface members, by interface: (name, scale member names, numeric levels).
    struct Member {
        name: Option<String>,
        is_property: bool,
        type_literal_names: Option<Vec<String>>,
        numbers: Vec<String>,
    }
    let mut interfaces: HashMap<String, Vec<Member>> = HashMap::new();
    struct Numbers(Vec<String>);
    impl<'a> Visit<'a> for Numbers {
        fn visit_ts_literal_type(&mut self, it: &TSLiteralType<'a>) {
            if let TSLiteral::NumericLiteral(n) = &it.literal {
                self.0.push(crate::json::js_number_to_string(n.value));
            }
            walk::walk_ts_literal_type(self, it);
        }
    }
    for text in declarations {
        let text = text.as_ref()?;
        let allocator = Allocator::default();
        let ret = Parser::new(&allocator, text, SourceType::d_ts()).parse();
        if !ret.diagnostics.is_empty() {
            return None;
        }
        for stmt in &ret.program.body {
            let decl = match stmt {
                Statement::ExportDeclaration(e) => match &e.declaration {
                    Declaration::TSInterfaceDeclaration(i) => Some(&**i),
                    _ => None,
                },
                Statement::TSInterfaceDeclaration(i) => Some(&**i),
                _ => None,
            };
            let Some(i) = decl else { continue };
            let members = i
                .body
                .body
                .iter()
                .map(|m| match m {
                    TSSignature::TSPropertySignature(p) => {
                        let ann = p.type_annotation.as_ref().map(|a| &a.type_annotation);
                        let type_literal_names = match ann {
                            Some(TSType::TSTypeLiteral(l)) => Some(
                                l.members
                                    .iter()
                                    .filter_map(|m| match m {
                                        TSSignature::TSPropertySignature(p) => property_key_name(&p.key),
                                        _ => None,
                                    })
                                    .collect(),
                            ),
                            _ => None,
                        };
                        let mut nums = Numbers(vec![]);
                        if let Some(t) = ann {
                            nums.visit_ts_type(t);
                        }
                        Member { name: property_key_name(&p.key), is_property: true, type_literal_names, numbers: nums.0 }
                    }
                    _ => Member { name: None, is_property: false, type_literal_names: None, numbers: vec![] },
                })
                .collect();
            interfaces.insert(i.id.name.to_string(), members);
        }
    }
    let names = |iface: &str| -> Vec<String> {
        interfaces
            .get(iface)
            .map(|ms| ms.iter().filter(|m| m.is_property).filter_map(|m| m.name.clone()).collect())
            .unwrap_or_default()
    };
    let member = |iface: &str, name: &str| interfaces.get(iface).and_then(|ms| ms.iter().find(|m| m.name.as_deref() == Some(name)));
    let theme = names("DefineThemeInput");
    let surface = names("OnMediaOverrides");
    let typography = names("TypographyConfig");
    let role = names("TypographyRole");
    if theme.is_empty() || surface.is_empty() || typography.is_empty() || role.is_empty() {
        return None;
    }
    let mut all = theme.clone();
    for n in names("DefinedTheme") {
        if !all.contains(&n) {
            all.push(n);
        }
    }
    Some(InputFields {
        theme: all,
        surface,
        typography,
        role,
        scale: member("TypographyConfig", "scale").and_then(|m| m.type_literal_names.clone()).unwrap_or_default(),
        levels: member("TypographyRole", "weights").map(|m| m.numbers.clone()).unwrap_or_default(),
    })
}

/// `nearField(name, fields)`.
fn near_field(name: &str, fields: &[String]) -> Option<String> {
    let typed = name.to_lowercase();
    let limit = if crate::text::js_len(&typed) > 5 { 2 } else { 1 };
    let mut best: Option<String> = None;
    let mut best_distance = usize::MAX;
    for field in fields {
        if field.starts_with("__") {
            continue;
        }
        let d = crate::text::levenshtein_within(&typed, &field.to_lowercase(), limit, true);
        if d <= limit && d < best_distance {
            best = Some(field.clone());
            best_distance = d;
        }
    }
    best
}

// ---------------------------------------------------------------------------
// The owned tree.

#[derive(Debug)]
pub enum N {
    Object(Vec<Prop>),
    Array(Vec<Option<Rc<N>>>),
    Spread(Rc<N>),
    Cond(Rc<N>, Rc<N>),
    Logical(Rc<N>, Rc<N>),
    ObjectAssign(Vec<Rc<N>>),
    DynImport(Option<String>),
    Await(Rc<N>),
    Member { object: Rc<N>, key: Option<String> },
    Ident(String),
    Str(String),
    Num(f64),
    Template(String),
    Signed(f64),
    New(Option<String>),
    BigInt(String),
    Other,
}

#[derive(Debug)]
pub struct Prop {
    /// `keyOf(p)`: None for a spread, a computed key, or another key kind.
    key: Option<String>,
    /// A property (Babel's ObjectProperty), not a method.
    is_property: bool,
    spread: Option<Rc<N>>,
    value: Rc<N>,
    line: usize,
}

struct Conv<'s> {
    line_starts: &'s [usize],
}

impl Conv<'_> {
    fn line(&self, offset: u32) -> usize {
        match self.line_starts.binary_search(&(offset as usize)) {
            Ok(i) => i + 1,
            Err(i) => i,
        }
    }

    fn expr(&self, e: &Expression) -> Rc<N> {
        Rc::new(match e {
            Expression::ParenthesizedExpression(p) => return self.expr(&p.expression),
            Expression::TSAsExpression(p) => return self.expr(&p.expression),
            Expression::TSSatisfiesExpression(p) => return self.expr(&p.expression),
            Expression::TSNonNullExpression(p) => return self.expr(&p.expression),
            Expression::TSTypeAssertion(p) => return self.expr(&p.expression),
            Expression::ObjectExpression(o) => N::Object(
                o.properties
                    .iter()
                    .map(|p| match p {
                        ObjectPropertyKind::SpreadProperty(s) => {
                            let v = self.expr(&s.argument);
                            Prop { key: None, is_property: false, spread: Some(v.clone()), value: v, line: self.line(s.span.start) }
                        }
                        ObjectPropertyKind::ObjectProperty(p) => {
                            let key = if p.computed {
                                None
                            } else {
                                match &p.key {
                                    PropertyKey::StaticIdentifier(id) => Some(id.name.to_string()),
                                    PropertyKey::StringLiteral(s) => Some(js(s.value)),
                                    PropertyKey::NumericLiteral(n) => Some(crate::json::js_number_to_string(n.value)),
                                    _ => None,
                                }
                            };
                            let is_property = !p.method && p.kind == PropertyKind::Init;
                            Prop { key, is_property, spread: None, value: self.expr(&p.value), line: self.line(p.span.start) }
                        }
                    })
                    .collect(),
            ),
            Expression::ArrayExpression(a) => N::Array(
                a.elements
                    .iter()
                    .map(|el| match el {
                        ArrayExpressionElement::SpreadElement(s) => Some(Rc::new(N::Spread(self.expr(&s.argument)))),
                        ArrayExpressionElement::Elision(_) => None,
                        other => Some(self.expr(other.to_expression())),
                    })
                    .collect(),
            ),
            Expression::ConditionalExpression(c) => N::Cond(self.expr(&c.consequent), self.expr(&c.alternate)),
            Expression::LogicalExpression(l) => N::Logical(self.expr(&l.left), self.expr(&l.right)),
            Expression::CallExpression(c) => {
                let is_assign = match &c.callee {
                    Expression::StaticMemberExpression(m) => {
                        matches!(&m.object, Expression::Identifier(o) if o.name == "Object") && m.property.name == "assign"
                    }
                    _ => false,
                };
                if is_assign {
                    N::ObjectAssign(
                        c.arguments
                            .iter()
                            .map(|a| match a {
                                Argument::SpreadElement(s) => Rc::new(N::Spread(self.expr(&s.argument))),
                                other => self.expr(other.to_expression()),
                            })
                            .collect(),
                    )
                } else {
                    N::Other
                }
            }
            Expression::ImportExpression(i) => N::DynImport(match &i.source {
                Expression::StringLiteral(s) => Some(js(s.value)),
                _ => None,
            }),
            Expression::AwaitExpression(a) => N::Await(self.expr(&a.argument)),
            Expression::StaticMemberExpression(m) => N::Member { object: self.expr(&m.object), key: Some(m.property.name.to_string()) },
            Expression::ComputedMemberExpression(m) => N::Member {
                object: self.expr(&m.object),
                key: match &m.expression {
                    Expression::StringLiteral(s) => Some(js(s.value)),
                    Expression::NumericLiteral(n) => Some(crate::json::js_number_to_string(n.value)),
                    _ => None,
                },
            },
            Expression::Identifier(i) => N::Ident(i.name.to_string()),
            Expression::StringLiteral(s) => N::Str(js(s.value)),
            Expression::NumericLiteral(n) => N::Num(n.value),
            Expression::TemplateLiteral(t) if t.expressions.is_empty() => {
                N::Template(t.quasis.iter().map(|q| q.value.cooked.map(js).unwrap_or_default()).collect())
            }
            Expression::UnaryExpression(u) if matches!(u.operator, UnaryOperator::UnaryNegation | UnaryOperator::UnaryPlus) => {
                let mut arg = &u.argument;
                loop {
                    match arg {
                        Expression::ParenthesizedExpression(p) => arg = &p.expression,
                        Expression::TSAsExpression(p) => arg = &p.expression,
                        Expression::TSSatisfiesExpression(p) => arg = &p.expression,
                        Expression::TSNonNullExpression(p) => arg = &p.expression,
                        Expression::TSTypeAssertion(p) => arg = &p.expression,
                        _ => break,
                    }
                }
                match arg {
                    Expression::NumericLiteral(n) => N::Signed(if u.operator == UnaryOperator::UnaryNegation { -n.value } else { n.value }),
                    _ => N::Other,
                }
            }
            Expression::NewExpression(n) => N::New(match &n.callee {
                Expression::Identifier(i) => Some(i.name.to_string()),
                _ => None,
            }),
            Expression::BigIntLiteral(b) => N::BigInt(b.raw.as_ref().map(|r| r.trim_end_matches('n').replace('_', "")).unwrap_or_default()),
            _ => N::Other,
        })
    }
}

/// A call or default export `find` meets, in the order it meets them.
enum Event {
    Call { ident: Option<String>, member_name: Option<String>, arg: Option<Rc<N>> },
    ExportDefault(Rc<N>),
}

struct Module {
    file: String,
    consts: HashMap<String, Rc<N>>,
    imports: HashMap<String, (String, String)>,
    exported: IndexMap<String, Rc<N>>,
    re_exports: Vec<(String, Option<HashMap<String, String>>)>,
    define_names: HashSet<String>,
    events: Vec<Event>,
}

struct Finder<'c, 's> {
    conv: &'c Conv<'s>,
    events: Vec<Event>,
}

impl<'a> Visit<'a> for Finder<'_, '_> {
    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        let (ident, member_name) = match &it.callee {
            Expression::Identifier(i) => (Some(i.name.to_string()), None),
            Expression::StaticMemberExpression(m) => (None, Some(m.property.name.to_string())),
            _ => (None, None),
        };
        if ident.is_some() || member_name.is_some() {
            let arg = it.arguments.first().map(|a| match a {
                Argument::SpreadElement(s) => Rc::new(N::Spread(self.conv.expr(&s.argument))),
                other => self.conv.expr(other.to_expression()),
            });
            self.events.push(Event::Call { ident, member_name, arg });
        }
        walk::walk_call_expression(self, it);
    }
    fn visit_export_default_declaration(&mut self, it: &ExportDefaultDeclaration<'a>) {
        let n = match &it.declaration {
            ExportDefaultDeclarationKind::FunctionDeclaration(_) | ExportDefaultDeclarationKind::ClassDeclaration(_) => Rc::new(N::Other),
            ExportDefaultDeclarationKind::TSInterfaceDeclaration(_) => Rc::new(N::Other),
            other => self.conv.expr(other.to_expression()),
        };
        self.events.push(Event::ExportDefault(n));
        walk::walk_export_default_declaration(self, it);
    }
}

fn source_type(file: &str) -> SourceType {
    let lower = file.to_ascii_lowercase();
    let ts_only = lower.ends_with(".ts") || lower.ends_with(".mts") || lower.ends_with(".cts");
    if ts_only { SourceType::ts() } else { SourceType::tsx() }.with_module(true)
}

fn mep(n: &ModuleExportName) -> String {
    match n {
        ModuleExportName::IdentifierName(i) => i.name.to_string(),
        ModuleExportName::IdentifierReference(i) => i.name.to_string(),
        ModuleExportName::StringLiteral(s) => js(s.value),
    }
}

/// `readModule({file, source})`.
fn read_module(file: &str, source: &str) -> Option<Module> {
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, source, source_type(file)).parse();
    if !ret.diagnostics.is_empty() {
        return None;
    }
    let mut starts = vec![0usize];
    for (i, b) in source.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    let conv = Conv { line_starts: &starts };
    let mut m = Module {
        file: file.to_string(),
        consts: HashMap::new(),
        imports: HashMap::new(),
        exported: IndexMap::new(),
        re_exports: vec![],
        define_names: ["defineTheme".to_string()].into_iter().collect(),
        events: vec![],
    };
    let core_theme = |s: &str| s == "@astryxdesign/core" || s == "@astryxdesign/core/theme";
    for st in &ret.program.body {
        let (decl, exported) = match st {
            Statement::ExportDeclaration(e) => match &e.declaration {
                Declaration::VariableDeclaration(v) => (Some(&**v), true),
                _ => (None, true),
            },
            Statement::VariableDeclaration(v) => (Some(&**v), false),
            _ => (None, false),
        };
        if let Some(d) = decl {
            for v in &d.declarations {
                if let (BindingPattern::BindingIdentifier(id), Some(init)) = (&v.id, &v.init) {
                    let n = conv.expr(init);
                    m.consts.insert(id.name.to_string(), n.clone());
                    if exported {
                        m.exported.insert(id.name.to_string(), n);
                    }
                }
            }
        }
        if let Statement::ExpressionStatement(es) = st {
            if let Expression::AssignmentExpression(a) = &es.expression {
                if a.operator == AssignmentOperator::Assign {
                    if let AssignmentTarget::AssignmentTargetIdentifier(id) = &a.left {
                        m.consts.insert(id.name.to_string(), conv.expr(&a.right));
                    }
                }
            }
        }
        match st {
            Statement::ImportDeclaration(d) if !d.import_kind.is_type() => {
                let specifier = js(d.source.value);
                for x in d.specifiers.iter().flatten() {
                    let (local, imported) = match x {
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(i) => (i.local.name.to_string(), "default".to_string()),
                        ImportDeclarationSpecifier::ImportSpecifier(i) => (i.local.name.to_string(), mep(&i.imported)),
                        _ => continue,
                    };
                    if core_theme(&specifier) && imported == "defineTheme" {
                        m.define_names.insert(local.clone());
                    }
                    m.imports.insert(local, (specifier.clone(), imported));
                }
            }
            Statement::ExportDefaultDeclaration(e) => {
                let n = match &e.declaration {
                    ExportDefaultDeclarationKind::FunctionDeclaration(_)
                    | ExportDefaultDeclarationKind::ClassDeclaration(_)
                    | ExportDefaultDeclarationKind::TSInterfaceDeclaration(_) => Rc::new(N::Other),
                    other => conv.expr(other.to_expression()),
                };
                m.exported.insert("default".into(), n);
            }
            Statement::ExportFromDeclaration(e) => {
                let names = e.specifiers.iter().map(|x| (mep(&x.exported), mep(&x.local))).collect();
                m.re_exports.push((js(e.source.value), Some(names)));
            }
            Statement::ExportNamedDeclaration(e) if !e.export_kind.is_type() => {
                for x in &e.specifiers {
                    m.exported.insert(mep(&x.exported), Rc::new(N::Ident(mep(&x.local))));
                }
            }
            Statement::ExportAllDeclaration(e) => m.re_exports.push((js(e.source.value), None)),
            _ => {}
        }
    }
    let mut finder = Finder { conv: &conv, events: vec![] };
    finder.visit_program(&ret.program);
    m.events = finder.events;
    Some(m)
}

/// The source of the module a relative import names, or None.
pub type LoadSource<'l> = &'l dyn Fn(&str, &str) -> Option<(String, String)>;

/// An object literal with the module that writes it.
#[derive(Clone)]
struct Obj {
    node: Rc<N>,
    module: usize,
}

struct Inputs<'l> {
    modules: Vec<Option<Module>>,
    by_file: HashMap<String, usize>,
    load: LoadSource<'l>,
}

impl<'l> Inputs<'l> {
    fn module_of(&mut self, file: &str, source: &str) -> Option<usize> {
        if let Some(i) = self.by_file.get(file) {
            return self.modules[*i].as_ref().map(|_| *i);
        }
        let m = read_module(file, source);
        let ok = m.is_some();
        self.modules.push(m);
        let i = self.modules.len() - 1;
        self.by_file.insert(file.to_string(), i);
        ok.then_some(i)
    }

    fn m(&self, i: usize) -> &Module {
        self.modules[i].as_ref().expect("module")
    }

    fn imported(&mut self, module: usize, specifier: &str) -> Option<usize> {
        if !specifier.starts_with('.') {
            return None;
        }
        let file = self.m(module).file.clone();
        let (f, src) = (self.load)(&file, specifier)?;
        self.module_of(&f, &src)
    }

    fn object_of(&mut self, node: &Rc<N>, module: usize, depth: usize) -> Option<Obj> {
        self.objects_of(node, module, depth).into_iter().next()
    }

    fn objects_of(&mut self, node: &Rc<N>, module: usize, depth: usize) -> Vec<Obj> {
        if depth > 8 {
            return vec![];
        }
        match &**node {
            N::Object(_) => vec![Obj { node: node.clone(), module }],
            N::Cond(a, b) | N::Logical(a, b) => {
                let mut v = self.objects_of(a, module, depth + 1);
                v.extend(self.objects_of(b, module, depth + 1));
                v
            }
            N::ObjectAssign(args) => args.iter().flat_map(|a| self.objects_of(a, module, depth + 1)).collect(),
            N::Member { object, key } => {
                let Some(key) = key else { return vec![] };
                if let Some(ns) = self.namespace_of(object, module, depth + 1) {
                    return self.export_of(ns, key, depth + 1).into_iter().collect();
                }
                if let Some((list, lm)) = self.array_of(object, module, depth + 1) {
                    if !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()) {
                        if let N::Array(els) = &*list {
                            return match key.parse::<usize>().ok().and_then(|i| els.get(i).cloned().flatten()) {
                                Some(el) => self.objects_of(&el, lm, depth + 1),
                                None => vec![],
                            };
                        }
                    }
                }
                let holders = self.objects_of(object, module, depth + 1);
                let mut out = vec![];
                for h in holders {
                    if let N::Object(props) = &*h.node {
                        if let Some(p) = props.iter().find(|p| p.is_property && p.key.as_deref() == Some(key)) {
                            let v = p.value.clone();
                            out.extend(self.objects_of(&v, h.module, depth + 1));
                        }
                    }
                }
                out
            }
            N::Ident(name) => {
                if let Some(c) = self.m(module).consts.get(name).cloned() {
                    return self.objects_of(&c, module, depth + 1);
                }
                let Some((spec, imp)) = self.m(module).imports.get(name).cloned() else { return vec![] };
                let other = self.imported(module, &spec);
                other.and_then(|o| self.export_of(o, &imp, depth + 1)).into_iter().collect()
            }
            _ => vec![],
        }
    }

    fn namespace_of(&mut self, node: &Rc<N>, module: usize, depth: usize) -> Option<usize> {
        let value = match &**node {
            N::Await(inner) => inner.clone(),
            _ => node.clone(),
        };
        if depth > 8 {
            return None;
        }
        match &*value {
            N::DynImport(Some(s)) => self.imported(module, s),
            N::Ident(name) => {
                let c = self.m(module).consts.get(name).cloned()?;
                self.namespace_of(&c, module, depth + 1)
            }
            _ => None,
        }
    }

    fn array_of(&mut self, node: &Rc<N>, module: usize, depth: usize) -> Option<(Rc<N>, usize)> {
        if depth > 8 {
            return None;
        }
        match &**node {
            N::Array(_) => Some((node.clone(), module)),
            N::Ident(name) => {
                let c = self.m(module).consts.get(name).cloned()?;
                self.array_of(&c, module, depth + 1)
            }
            _ => None,
        }
    }

    fn export_of(&mut self, module: usize, name: &str, depth: usize) -> Option<Obj> {
        if depth > 8 {
            return None;
        }
        if let Some(v) = self.m(module).exported.get(name).cloned() {
            return self.object_of(&v, module, depth);
        }
        for (spec, names) in self.m(module).re_exports.clone() {
            let local = match &names {
                Some(map) => match map.get(name) {
                    Some(l) => l.clone(),
                    None => continue,
                },
                None => name.to_string(),
            };
            let other = self.imported(module, &spec);
            if let Some(found) = other.and_then(|o| self.export_of(o, &local, depth + 1)) {
                return Some(found);
            }
        }
        None
    }

    fn imported_by(&mut self, node: &Rc<N>, module: usize, depth: usize) -> Option<usize> {
        let N::Ident(name) = &**node else { return None };
        if depth > 8 {
            return None;
        }
        if let Some(c) = self.m(module).consts.get(name).cloned() {
            return self.imported_by(&c, module, depth + 1);
        }
        let (spec, _) = self.m(module).imports.get(name).cloned()?;
        self.imported(module, &spec)
    }

    fn literal_of(&self, node: &Rc<N>, module: usize, depth: usize) -> Rc<N> {
        match &**node {
            N::Ident(name) if depth <= 8 => match self.m(module).consts.get(name) {
                Some(c) => self.literal_of(&c.clone(), module, depth + 1),
                None => node.clone(),
            },
            _ => node.clone(),
        }
    }

    /// `themeInputs(entry, load)`: every object given to Core's
    /// `defineTheme()` or exported as the default with a name.
    fn theme_inputs(&mut self, file: &str, source: &str) -> Vec<Obj> {
        let mut inputs: Vec<Obj> = vec![];
        let mut seen: Vec<*const N> = vec![];
        let mut scanned: HashSet<String> = HashSet::new();
        let entry = self.module_of(file, source);
        self.scan(entry, 0, &mut inputs, &mut seen, &mut scanned);
        inputs
    }

    fn scan(&mut self, module: Option<usize>, depth: usize, inputs: &mut Vec<Obj>, seen: &mut Vec<*const N>, scanned: &mut HashSet<String>) {
        let Some(module) = module else { return };
        let file = self.m(module).file.clone();
        if scanned.contains(&file) || depth > 4 {
            return;
        }
        scanned.insert(file);
        let mut add = |o: Obj, inputs: &mut Vec<Obj>| {
            let p = Rc::as_ptr(&o.node);
            if !seen.contains(&p) {
                seen.push(p);
                inputs.push(o);
            }
        };
        let n_events = self.m(module).events.len();
        for i in 0..n_events {
            let (is_define, arg, default) = {
                let m = self.m(module);
                match &m.events[i] {
                    Event::Call { ident, member_name, arg } => {
                        let name = match (ident, member_name) {
                            (Some(id), _) => m.define_names.contains(id).then_some("defineTheme"),
                            (None, Some(n)) => (n == "defineTheme").then_some("defineTheme"),
                            _ => None,
                        };
                        (name.is_some(), arg.clone(), None)
                    }
                    Event::ExportDefault(n) => (false, None, Some(n.clone())),
                }
            };
            if is_define {
                if let Some(a) = arg {
                    for v in self.objects_of(&a, module, 0) {
                        add(v, inputs);
                    }
                }
            }
            if let Some(d) = default {
                let values = self.objects_of(&d, module, 0);
                let named = values.iter().any(|v| matches!(&*v.node, N::Object(props) if props.iter().any(|p| p.key.as_deref() == Some("name"))));
                if named {
                    for v in values {
                        add(v, inputs);
                    }
                }
            }
        }
        for (spec, _) in self.m(module).re_exports.clone() {
            let other = self.imported(module, &spec);
            self.scan(other, depth + 1, inputs, seen, scanned);
        }
        let values: Vec<Rc<N>> = self.m(module).exported.values().cloned().collect();
        for v in values {
            let other = self.imported_by(&v, module, 0);
            self.scan(other, depth + 1, inputs, seen, scanned);
        }
    }
}

/// One field a theme's sources write that Core's input does not take.
pub struct FieldProblem {
    pub path: Vec<String>,
    pub file: String,
    pub line: Option<usize>,
    pub why: String,
}

fn did(near: Option<String>) -> String {
    near.map(|n| format!("; did you mean {n}?")).unwrap_or_default()
}

/// `sourceFieldProblems(entry, fields, load)`.
pub fn source_field_problems(file: &str, source: &str, fields: &InputFields, load: LoadSource) -> Vec<FieldProblem> {
    let mut ins = Inputs { modules: vec![], by_file: HashMap::new(), load };
    let inputs = ins.theme_inputs(file, source);
    let mut out: Vec<FieldProblem> = vec![];
    let mut checking: Vec<*const N> = vec![];
    #[allow(clippy::too_many_arguments)]
    fn check(
        ins: &mut Inputs,
        object: &Obj,
        at: &[String],
        takes: &[String],
        why: &dyn Fn(&str, Option<String>) -> String,
        values_: bool,
        out: &mut Vec<FieldProblem>,
        checking: &mut Vec<*const N>,
    ) -> IndexMap<String, Obj> {
        let mut values: IndexMap<String, Obj> = IndexMap::new();
        let ptr = Rc::as_ptr(&object.node);
        if checking.contains(&ptr) {
            return values;
        }
        checking.push(ptr);
        let N::Object(props) = &*object.node else { return values };
        let file = ins.m(object.module).file.clone();
        for p in props {
            if let Some(sp) = &p.spread {
                if let Some(spread) = ins.object_of(sp, object.module, 0) {
                    for (k, v) in check(ins, &spread, at, takes, why, values_, out, checking) {
                        values.insert(k, v);
                    }
                }
                continue;
            }
            let Some(k) = &p.key else { continue };
            let literal = if p.is_property { Some(ins.literal_of(&p.value, object.module, 0)) } else { None };
            let takes_k = takes.contains(k);
            let mut path = at.to_vec();
            path.push(k.clone());
            if takes_k {
                if let Some(N::New(Some(callee))) = literal.as_deref() {
                    if ["Map", "Set", "WeakMap", "WeakSet"].contains(&callee.as_str()) {
                        out.push(FieldProblem {
                            path,
                            file: file.clone(),
                            line: Some(p.line),
                            why: format!("{k} holds a {callee}, whose entries the build does not read (it reads an object's own keys), so it builds nothing from it: give it an object, such as {{'--color-accent': 'red'}}"),
                        });
                        continue;
                    }
                }
                if values_ {
                    if let Some(N::BigInt(v)) = literal.as_deref() {
                        out.push(FieldProblem {
                            path,
                            file: file.clone(),
                            line: Some(p.line),
                            why: format!("{k} holds {v}n, a BigInt, which is no CSS value: give it a CSS value in quotes, such as '{v}'"),
                        });
                        continue;
                    }
                }
                if let Some(v) = ins.object_of(&p.value, object.module, 0) {
                    values.insert(k.clone(), v);
                }
                continue;
            }
            out.push(FieldProblem { path, file: file.clone(), line: Some(p.line), why: why(k, near_field(k, takes)) });
        }
        checking.retain(|x| *x != ptr);
        values
    }
    for input in &inputs {
        let top = check(
            &mut ins,
            input,
            &[],
            &fields.theme,
            &|k, near| format!("{k} is no field defineTheme takes, so the build reads nothing from it{}", did(near)),
            false,
            &mut out,
            &mut checking,
        );
        for surface in ["onDark", "onLight"] {
            if let Some(block) = top.get(surface) {
                check(
                    &mut ins,
                    block,
                    &[surface.to_string()],
                    &fields.surface,
                    &|k, near| format!("{k} is no field {surface} takes, so the build reads nothing from it{}", did(near)),
                    false,
                    &mut out,
                    &mut checking,
                );
            }
        }
        let Some(typography) = top.get("typography") else { continue };
        let all = fields.typography.join(", ");
        let roles = check(
            &mut ins,
            typography,
            &["typography".to_string()],
            &fields.typography,
            &|k, near| format!("{k} is no field typography takes ({all}), so Core builds nothing from it{}", did(near)),
            false,
            &mut out,
            &mut checking,
        );
        for (role, block) in roles {
            let takes = if role == "scale" { &fields.scale } else { &fields.role };
            if takes.is_empty() {
                continue;
            }
            let list = takes.join(", ");
            check(
                &mut ins,
                &block,
                &["typography".to_string(), role.clone()],
                takes,
                &|k, near| format!("{k} is no field typography.{role} takes ({list}), so Core builds nothing from it{}", did(near)),
                true,
                &mut out,
                &mut checking,
            );
        }
    }
    out
}

/// `inputFieldProblems(input, fields)`: the loaded input's fields Core does
/// not take.
pub fn input_field_problems(input: &Value, fields: &InputFields) -> Vec<(Vec<String>, String)> {
    let mut out = vec![];
    let block = |v: Option<&Value>| match v {
        Some(Value::Object(m)) if !m.contains_key("__js") => Some(m.clone()),
        _ => None,
    };
    let check = |object: &crate::json::Map<String, Value>, at: &[String], takes: &[String], why: &dyn Fn(&str, Option<String>) -> String, out: &mut Vec<(Vec<String>, String)>| {
        for k in object.keys() {
            if k.starts_with("__") || takes.contains(k) {
                continue;
            }
            let mut p = at.to_vec();
            p.push(k.clone());
            out.push((p, why(k, near_field(k, takes))));
        }
    };
    let Some(top) = block(Some(input)) else { return out };
    check(&top, &[], &fields.theme, &|k, near| format!("{k} is no field defineTheme takes, so the build reads nothing from it{}", did(near)), &mut out);
    for surface in ["onDark", "onLight"] {
        if let Some(v) = block(top.get(surface)) {
            check(&v, &[surface.to_string()], &fields.surface, &|k, near| format!("{k} is no field {surface} takes, so the build reads nothing from it{}", did(near)), &mut out);
        }
    }
    let Some(typography) = block(top.get("typography")) else { return out };
    let all = fields.typography.join(", ");
    check(&typography, &["typography".to_string()], &fields.typography, &|k, near| format!("{k} is no field typography takes ({all}), so Core builds nothing from it{}", did(near)), &mut out);
    for role in typography.keys() {
        if !fields.typography.contains(role) {
            continue;
        }
        let takes = if role == "scale" { &fields.scale } else { &fields.role };
        let Some(v) = block(typography.get(role)) else { continue };
        if takes.is_empty() {
            continue;
        }
        let list = takes.join(", ");
        check(&v, &["typography".to_string(), role.clone()], takes, &|k, near| format!("{k} is no field typography.{role} takes ({list}), so Core builds nothing from it{}", did(near)), &mut out);
    }
    out
}

/// A field's value as the source writes it, for `sourceInputField`: `None`
/// is UNREAD.
pub enum Plain {
    Value(Value),
    /// An object the reader could not read whole (a spread of one).
    Partial(crate::json::Map<String, Value>),
}

/// `sourceInputField(source, file, field)`: one field of a theme source's
/// input as the plain values it writes; `Ok(None)` when the source writes
/// none, `Err(())` when the value cannot be read (UNREAD).
pub fn source_input_field(source: &str, file: &str, field: &str) -> Option<Plain> {
    let no_load = |_: &str, _: &str| None;
    let mut ins = Inputs { modules: vec![], by_file: HashMap::new(), load: &no_load };
    let inputs = ins.theme_inputs(file, source);
    // UNREAD as None; a block with an unread part keeps its fields and is marked.
    fn plain(ins: &mut Inputs, node: &Rc<N>, module: usize) -> Option<(Value, bool)> {
        match &**node {
            N::Str(s) | N::Template(s) => Some((Value::String(s.clone()), false)),
            N::Num(n) | N::Signed(n) => Some((crate::json::num(*n), false)),
            N::Array(els) => Some((
                Value::Array(
                    els.iter()
                        .map(|e| match e {
                            Some(e) if !matches!(&**e, N::Spread(_)) => plain(ins, e, module).map(|x| x.0).unwrap_or(Value::Null),
                            _ => Value::Null,
                        })
                        .collect(),
                ),
                false,
            )),
            _ => {
                let object = ins.object_of(node, module, 0)?;
                let N::Object(props) = &*object.node else { return None };
                let mut out = crate::json::Map::new();
                let mut partial = false;
                for p in props {
                    if let Some(sp) = &p.spread {
                        match plain(ins, sp, object.module) {
                            Some((Value::Object(m), part)) => {
                                partial |= part;
                                for (k, v) in m {
                                    out.insert(k, v);
                                }
                            }
                            _ => partial = true,
                        }
                        continue;
                    }
                    match (&p.key, p.is_property) {
                        (Some(k), true) => match plain(ins, &p.value, object.module) {
                            Some((v, _)) => {
                                out.insert(k.clone(), v);
                            }
                            None => {
                                out.insert(k.clone(), unread_marker());
                            }
                        },
                        _ => partial = true,
                    }
                }
                Some((Value::Object(out), partial))
            }
        }
    }
    for input in &inputs {
        let N::Object(props) = &*input.node else { continue };
        let Some(p) = props.iter().find(|x| x.is_property && x.key.as_deref() == Some(field)) else { continue };
        let v = p.value.clone();
        if let Some((value, partial)) = plain(&mut ins, &v, input.module) {
            return Some(match (value, partial) {
                (Value::Object(m), true) => Plain::Partial(m),
                (v, _) => Plain::Value(v),
            });
        }
    }
    None
}

/// The value a field holds that the source reader could not read (UNREAD).
pub fn unread_marker() -> Value {
    let mut m = crate::json::Map::new();
    m.insert("__unread".into(), Value::Bool(true));
    Value::Object(m)
}

/// Whether a value is the UNREAD marker.
pub fn is_unread(v: &Value) -> bool {
    matches!(v, Value::Object(m) if m.len() == 1 && m.get("__unread") == Some(&Value::Bool(true)))
}

/// `coreInputFields()`: the fields the selected Core's theme input takes,
/// read from the declarations beside its theme module.
pub fn core_input_fields(theme_file: &str) -> Option<InputFields> {
    let dir = nodepath::dirname(theme_file);
    let texts: Vec<Option<String>> = INPUT_DECLARATION_FILES.iter().map(|f| std::fs::read_to_string(nodepath::join(&[&dir, f])).ok()).collect();
    input_fields_from(&texts)
}

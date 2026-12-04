//! The kinds of value a Core component's prop takes, read from Core's own
//! TypeScript source, and the interfaces whose augmentation widens it
//! (`declaredPropTypes`, `propValueKinds`, `propWideningInterfaces` and
//! what they use, in `foundation/discovery/core-augmentation-points.mjs`).

use crate::discovery::nodepath as np;
use oxc::allocator::Allocator;
use oxc::ast::ast::{
    Declaration, ExportDefaultDeclarationKind, ImportDeclarationSpecifier, ModuleExportName, Program, PropertyKey, Statement, TSInterfaceDeclaration, TSLiteral, TSSignature,
    TSType, TSTypeAliasDeclaration, TSTypeName, TSTypeOperatorOperator, TSTypeParameterInstantiation,
};
use oxc::parser::Parser;
use oxc::span::SourceType;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

const CORE_PACKAGE: &str = "@astryxdesign/core";

thread_local! {
    /// Each parsed file, kept for the process: a render reads few of them.
    static SOURCES: RefCell<HashMap<String, Option<&'static Program<'static>>>> = RefCell::new(HashMap::new());
}

/// `parsedSource(file)`: the parsed TypeScript of a file; None when it
/// cannot be read or parsed.
fn parsed_source(file: &str) -> Option<&'static Program<'static>> {
    if let Some(kept) = SOURCES.with(|s| s.borrow().get(file).copied()) {
        return kept;
    }
    let parsed = (|| {
        if !std::path::Path::new(file).is_file() {
            return None;
        }
        let text: &'static str = Box::leak(std::fs::read_to_string(file).ok()?.into_boxed_str());
        let alloc: &'static Allocator = Box::leak(Box::new(Allocator::default()));
        let dts = regress::Regex::new(r"\.d\.[cm]?ts$").unwrap().find(file).is_some();
        let base = if dts { SourceType::d_ts() } else { SourceType::ts() };
        let st = if file.ends_with('x') { base.with_jsx(true) } else { base };
        let ret = Parser::new(alloc, text, st).parse();
        if ret.fatal_error {
            return None;
        }
        let program: &'static Program<'static> = alloc.alloc(ret.program);
        Some(program)
    })();
    SOURCES.with(|s| s.borrow_mut().insert(file.to_string(), parsed));
    parsed
}

fn is_file(f: &str) -> bool {
    std::path::Path::new(f).is_file()
}

/// `coreModuleFile(coreRoot, fromFile, specifier)`.
fn core_module_file(core_root: &str, from_file: &str, specifier: &str) -> Option<String> {
    let base = if specifier.starts_with('.') {
        let stripped = regress::Regex::new(r"\.[cm]?jsx?$").unwrap().find(specifier).map(|m| specifier[..m.start()].to_string()).unwrap_or(specifier.to_string());
        np::resolve(&[&np::dirname(from_file), &stripped])
    } else if specifier == CORE_PACKAGE || specifier.starts_with("@astryxdesign/core/") {
        let sub = specifier.get(CORE_PACKAGE.len() + 1..).unwrap_or("");
        np::join(&[core_root, "src", if sub.is_empty() { "index" } else { sub }])
    } else {
        return None;
    };
    if regress::Regex::new(r"\.tsx?$").unwrap().find(&base).is_some() && is_file(&base) {
        return Some(base);
    }
    [".ts", ".tsx", ".d.ts", "/index.ts", "/index.tsx", "/index.d.ts"].iter().map(|s| format!("{base}{s}")).find(|f| is_file(f))
}

/// A top-level declaration this reader follows.
#[derive(Clone, Copy)]
enum Node {
    Interface(&'static TSInterfaceDeclaration<'static>),
    Alias(&'static TSTypeAliasDeclaration<'static>),
    Other,
}

#[derive(Clone, Copy)]
struct Decl {
    node: Node,
    file: &'static str,
}

fn leak(s: &str) -> &'static str {
    thread_local! {
        static NAMES: RefCell<HashMap<String, &'static str>> = RefCell::new(HashMap::new());
    }
    NAMES.with(|n| {
        if let Some(k) = n.borrow().get(s) {
            return *k;
        }
        let k: &'static str = Box::leak(s.to_string().into_boxed_str());
        n.borrow_mut().insert(s.to_string(), k);
        k
    })
}

/// `declaredName(node)` with the node, for a declaration.
fn declared(decl: &'static Declaration<'static>) -> (Option<String>, Node) {
    match decl {
        Declaration::VariableDeclaration(v) => (if v.declarations.len() == 1 { v.declarations[0].id.get_binding_identifier().map(|b| b.name.to_string()) } else { None }, Node::Other),
        Declaration::FunctionDeclaration(f) => (f.id.as_ref().map(|i| i.name.to_string()), Node::Other),
        Declaration::ClassDeclaration(c) => (c.id.as_ref().map(|i| i.name.to_string()), Node::Other),
        Declaration::TSTypeAliasDeclaration(a) => (Some(a.id.name.to_string()), Node::Alias(a)),
        Declaration::TSInterfaceDeclaration(i) => (Some(i.id.name.to_string()), Node::Interface(i)),
        Declaration::TSEnumDeclaration(e) => (Some(e.id.name.to_string()), Node::Other),
        Declaration::TSNamespaceDeclaration(n) => (Some(n.id.name.to_string()), Node::Other),
        _ => (None, Node::Other),
    }
}

fn statement_declared(statement: &'static Statement<'static>) -> (Option<String>, Node) {
    match statement {
        Statement::ExportDeclaration(e) => declared(&e.declaration),
        Statement::ExportDefaultDeclaration(e) => match &e.declaration {
            ExportDefaultDeclarationKind::FunctionDeclaration(f) => (f.id.as_ref().map(|i| i.name.to_string()), Node::Other),
            ExportDefaultDeclarationKind::ClassDeclaration(c) => (c.id.as_ref().map(|i| i.name.to_string()), Node::Other),
            ExportDefaultDeclarationKind::TSInterfaceDeclaration(i) => (Some(i.id.name.to_string()), Node::Interface(i)),
            _ => (None, Node::Other),
        },
        other => match other.as_declaration() {
            Some(d) => declared(d),
            None => (None, Node::Other),
        },
    }
}

fn export_name(n: &ModuleExportName) -> String {
    match n {
        ModuleExportName::IdentifierName(i) => i.name.to_string(),
        ModuleExportName::IdentifierReference(i) => i.name.to_string(),
        ModuleExportName::StringLiteral(s) => s.value.as_str().unwrap_or("").to_string(),
    }
}

/// `declarationsOf(coreRoot, file, name)`: every declaration of a name a file
/// holds or reaches through its imports and re-exports in Core's source.
/// None when the name leads where this reader does not follow.
fn declarations_of(core_root: &str, file: &str, name: &str, seen: &mut Vec<String>) -> Option<Vec<Decl>> {
    let key = format!("{file}#{name}");
    if seen.contains(&key) {
        return Some(vec![]);
    }
    seen.push(key);
    let program = parsed_source(file)?;
    let file_s = leak(file);
    let mut local = vec![];
    for statement in &program.body {
        let (declared_name, node) = statement_declared(statement);
        if declared_name.as_deref() == Some(name) {
            local.push(Decl { node, file: file_s });
        }
    }
    if !local.is_empty() {
        return Some(local);
    }
    let mut follow = |specifier: &str, imported: &str, seen: &mut Vec<String>| -> Option<Vec<Decl>> {
        let target = core_module_file(core_root, file, specifier)?;
        declarations_of(core_root, &target, imported, seen)
    };
    for statement in &program.body {
        match statement {
            Statement::ImportDeclaration(d) => {
                let Some(specs) = &d.specifiers else { continue };
                let Some(spec) = specs.iter().find(|s| s.local().name == name) else { continue };
                return match spec {
                    ImportDeclarationSpecifier::ImportSpecifier(s) => follow(d.source.value.as_str().unwrap_or(""), &export_name(&s.imported), seen),
                    _ => None,
                };
            }
            Statement::ExportFromDeclaration(d) => {
                let Some(spec) = d.specifiers.iter().find(|s| export_name(&s.exported) == name) else { continue };
                return follow(d.source.value.as_str().unwrap_or(""), &export_name(&spec.local), seen);
            }
            Statement::ExportAllDeclaration(d) if d.exported.as_ref().is_some_and(|e| export_name(e) == name) => return None,
            _ => {}
        }
    }
    for statement in &program.body {
        let Statement::ExportAllDeclaration(d) = statement else { continue };
        if d.exported.is_some() {
            continue;
        }
        let found = follow(d.source.value.as_str().unwrap_or(""), name, seen);
        match &found {
            None => return None,
            Some(f) if !f.is_empty() => return found,
            _ => {}
        }
    }
    Some(vec![])
}

fn decls(core_root: &str, file: &str, name: &str) -> Option<Vec<Decl>> {
    declarations_of(core_root, file, name, &mut vec![])
}

/// Utility types whose first argument holds the properties or values they keep.
const PASS_THROUGH_TYPES: [&str; 8] = ["Omit", "Pick", "Partial", "Required", "Readonly", "NonNullable", "Exclude", "Extract"];

/// Utility types that keep their argument's keys.
const KEY_KEEPING_TYPES: [&str; 4] = ["Partial", "Required", "Readonly", "NonNullable"];

type Found = Vec<(&'static TSType<'static>, &'static str)>;

fn reference_name<'a>(name: &'a TSTypeName<'a>) -> Option<&'a str> {
    match name {
        TSTypeName::IdentifierReference(i) => Some(i.name.as_str()),
        _ => None,
    }
}

fn first_arg(args: &'static Option<oxc::allocator::Box<'static, TSTypeParameterInstantiation<'static>>>) -> Option<&'static TSType<'static>> {
    args.as_ref().and_then(|a| a.params.first())
}

/// `propertyOfType(coreRoot, type, file, prop, depth)`.
fn property_of_type(core_root: &str, ty: Option<&'static TSType<'static>>, file: &'static str, prop: &str, depth: usize) -> Option<Found> {
    let ty = ty?;
    if depth > 24 {
        return None;
    }
    match ty {
        TSType::TSParenthesizedType(p) => property_of_type(core_root, Some(&p.type_annotation), file, prop, depth + 1),
        TSType::TSTypeLiteral(l) => property_of_members(&l.members, file, prop),
        TSType::TSUnionType(u) => all_or_none(u.types.iter().map(|t| property_of_type(core_root, Some(t), file, prop, depth + 1)).collect()),
        TSType::TSIntersectionType(u) => any_found(u.types.iter().map(|t| property_of_type(core_root, Some(t), file, prop, depth + 1)).collect()),
        TSType::TSTypeReference(r) => property_of_reference(core_root, reference_name(&r.type_name)?, &r.type_arguments, file, prop, depth),
        _ => None,
    }
}

fn property_of_reference(core_root: &str, name: &str, args: &'static Option<oxc::allocator::Box<'static, TSTypeParameterInstantiation<'static>>>, file: &'static str, prop: &str, depth: usize) -> Option<Found> {
    if PASS_THROUGH_TYPES.contains(&name) {
        return property_of_type(core_root, first_arg(args), file, prop, depth + 1);
    }
    property_of_declarations(core_root, decls(core_root, file, name), prop, depth + 1)
}

fn all_or_none(parts: Vec<Option<Found>>) -> Option<Found> {
    if parts.iter().any(|p| p.is_none()) {
        return None;
    }
    Some(parts.into_iter().flatten().flatten().collect())
}

fn any_found(parts: Vec<Option<Found>>) -> Option<Found> {
    let has_none = parts.iter().any(|p| p.is_none());
    let found: Found = parts.into_iter().flatten().flatten().collect();
    if !found.is_empty() || !has_none { Some(found) } else { None }
}

fn key_name(key: &PropertyKey) -> Option<String> {
    match key {
        PropertyKey::StaticIdentifier(i) => Some(i.name.to_string()),
        PropertyKey::StringLiteral(s) => s.value.as_str().map(String::from),
        _ => None,
    }
}

/// `propertyOfMembers(members, file, prop)`.
fn property_of_members(members: &'static [TSSignature<'static>], file: &'static str, prop: &str) -> Option<Found> {
    for member in members {
        let TSSignature::TSPropertySignature(p) = member else { continue };
        if p.computed || key_name(&p.key).as_deref() != Some(prop) {
            continue;
        }
        return p.type_annotation.as_ref().map(|a| vec![(&a.type_annotation, file)]);
    }
    Some(vec![])
}

/// `propertyOfDeclarations(coreRoot, declarations, prop, depth)`.
fn property_of_declarations(core_root: &str, declarations: Option<Vec<Decl>>, prop: &str, depth: usize) -> Option<Found> {
    let declarations = declarations?;
    if declarations.is_empty() || depth > 24 {
        return None;
    }
    all_or_none(
        declarations
            .iter()
            .map(|d| match d.node {
                Node::Alias(a) => property_of_type(core_root, Some(&a.type_annotation), d.file, prop, depth + 1),
                Node::Interface(i) => {
                    let own = property_of_members(&i.body.body, d.file, prop);
                    match &own {
                        None => None,
                        Some(o) if !o.is_empty() => own,
                        _ => any_found(
                            i.extends
                                .iter()
                                .map(|h| match reference_name(&h.type_name) {
                                    Some(name) => property_of_reference(core_root, name, &h.type_arguments, d.file, prop, depth + 1),
                                    None => None,
                                })
                                .collect(),
                        ),
                    }
                }
                Node::Other => None,
            })
            .collect(),
    )
}

/// `declaredPropTypes(coreRoot, pascalName, prop)`.
fn declared_prop_types(core_root: &str, pascal: &str, prop: &str) -> Option<Found> {
    let from = np::join(&[core_root, "src", "index.ts"]);
    for specifier in [format!("{CORE_PACKAGE}/{pascal}"), CORE_PACKAGE.to_string()] {
        let Some(entry) = core_module_file(core_root, &from, &specifier) else { continue };
        let declarations = decls(core_root, &entry, &format!("{pascal}Props"));
        match &declarations {
            Some(d) if !d.is_empty() => return property_of_declarations(core_root, declarations, prop, 0),
            _ => continue,
        }
    }
    None
}

fn is_closed(ty: &TSType) -> bool {
    matches!(
        ty,
        TSType::TSLiteralType(_)
            | TSType::TSTemplateLiteralType(_)
            | TSType::TSStringKeyword(_)
            | TSType::TSNumberKeyword(_)
            | TSType::TSBooleanKeyword(_)
            | TSType::TSUndefinedKeyword(_)
            | TSType::TSNullKeyword(_)
            | TSType::TSNeverKeyword(_)
            | TSType::TSTypeLiteral(_)
            | TSType::TSFunctionType(_)
    )
}

fn literal_string(ty: &TSType) -> Option<String> {
    match ty {
        TSType::TSLiteralType(l) => match &l.literal {
            TSLiteral::StringLiteral(s) => s.value.as_str().map(String::from),
            _ => None,
        },
        _ => None,
    }
}

/// `keyInterfaces(coreRoot, type, file, depth)`.
fn key_interfaces(core_root: &str, ty: Option<&'static TSType<'static>>, file: &'static str, depth: usize) -> Option<BTreeSet<String>> {
    let ty = ty?;
    if depth > 24 {
        return None;
    }
    if is_closed(ty) {
        return Some(BTreeSet::new());
    }
    match ty {
        TSType::TSParenthesizedType(p) => key_interfaces(core_root, Some(&p.type_annotation), file, depth + 1),
        TSType::TSUnionType(u) => union_keys(core_root, &u.types, file, depth),
        TSType::TSIntersectionType(u) => union_keys(core_root, &u.types, file, depth),
        TSType::TSTypeOperatorType(o) => {
            if o.operator != TSTypeOperatorOperator::Keyof {
                return None;
            }
            match &o.type_annotation {
                TSType::TSTypeQuery(_) => Some(BTreeSet::new()),
                TSType::TSTypeReference(r) => {
                    let name = reference_name(&r.type_name)?;
                    let found = decls(core_root, file, name)?;
                    if found.is_empty() {
                        return None;
                    }
                    if found.iter().all(|d| matches!(d.node, Node::Interface(_))) { Some([name.to_string()].into_iter().collect()) } else { None }
                }
                _ => None,
            }
        }
        TSType::TSTypeReference(r) => {
            let name = reference_name(&r.type_name)?;
            if PASS_THROUGH_TYPES.contains(&name) {
                return key_interfaces(core_root, first_arg(&r.type_arguments), file, depth + 1);
            }
            let found = decls(core_root, file, name)?;
            if found.is_empty() {
                return None;
            }
            let mut names = BTreeSet::new();
            for d in found {
                let Node::Alias(a) = d.node else { return None };
                names.extend(key_interfaces(core_root, Some(&a.type_annotation), d.file, depth + 1)?);
            }
            Some(names)
        }
        TSType::TSIndexedAccessType(ix) => {
            let index = literal_string(&ix.index_type)?;
            key_interfaces_of_all(core_root, property_of_type(core_root, Some(&ix.object_type), file, &index, depth + 1), depth + 1)
        }
        _ => None,
    }
}

fn union_keys(core_root: &str, types: &'static [TSType<'static>], file: &'static str, depth: usize) -> Option<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for part in types {
        names.extend(key_interfaces(core_root, Some(part), file, depth + 1)?);
    }
    Some(names)
}

fn key_interfaces_of_all(core_root: &str, found: Option<Found>, depth: usize) -> Option<BTreeSet<String>> {
    let found = found?;
    if found.is_empty() {
        return None;
    }
    let mut names = BTreeSet::new();
    for (ty, file) in found {
        names.extend(key_interfaces(core_root, Some(ty), file, depth)?);
    }
    Some(names)
}

/// `propWideningInterfaces(coreRoot, pascalName, prop)`: every interface
/// whose augmentation widens the prop. Empty for a prop no augmentation
/// widens; None for a prop whose type this reader cannot follow.
pub fn prop_widening_interfaces(core_root: Option<&str>, pascal: &str, prop: &str) -> Option<Vec<String>> {
    let mut names: Vec<String> = vec![];
    let token: String = pascal.chars().enumerate().flat_map(|(i, c)| if c.is_ascii_uppercase() { if i > 0 { vec!['-', c.to_ascii_lowercase()] } else { vec![c.to_ascii_lowercase()] } } else { vec![c] }).collect();
    let target = crate::commands::theme_build::coredocs::augmentation_target_at(core_root.map(std::path::Path::new), &token, prop);
    if let Some((_, iface)) = &target {
        names.push(iface.clone());
    }
    let typed = core_root.and_then(|root| key_interfaces_of_all(root, declared_prop_types(root, pascal, prop), 0));
    let Some(typed) = typed else { return if target.is_some() { Some(names) } else { None } };
    for name in typed {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Some(names)
}

/// The kinds of value a prop's declared type takes (`PropKinds`).
#[derive(Default, Clone, Debug)]
pub struct PropKinds {
    /// In the order the type names them.
    pub kinds: Vec<&'static str>,
    /// `undefined` (None), null (Some(None)), or the fields of the one shape.
    pub fields: Option<Option<Vec<String>>>,
    pub numbers: Vec<f64>,
    pub any_number: bool,
}

impl PropKinds {
    fn add(&mut self, kind: &'static str) {
        if !self.kinds.contains(&kind) {
            self.kinds.push(kind);
        }
    }
    fn add_number(&mut self, n: f64) {
        if !self.numbers.iter().any(|x| *x == n || (x.is_nan() && n.is_nan())) {
            self.numbers.push(n);
        }
    }
    /// `addShape(out, fields)`.
    fn add_shape(&mut self, fields: Option<Vec<String>>) {
        match &self.fields {
            None => self.fields = Some(fields),
            Some(Some(have)) => {
                if fields.as_ref().map_or(true, |f| f.join(",") != have.join(",")) {
                    self.fields = Some(None);
                }
            }
            Some(None) => {}
        }
    }
}

/// `propValueKinds(coreRoot, pascalName, prop)`.
pub fn prop_value_kinds(core_root: Option<&str>, pascal: &str, prop: &str) -> Option<PropKinds> {
    let root = core_root?;
    let found = declared_prop_types(root, pascal, prop)?;
    if found.is_empty() {
        return None;
    }
    let mut out = PropKinds::default();
    for (ty, file) in found {
        if !kinds_of(root, Some(ty), file, &mut out, 0) {
            return None;
        }
    }
    if !matches!(&out.fields, Some(Some(f)) if !f.is_empty()) {
        out.fields = Some(None);
    }
    if out.kinds.is_empty() { None } else { Some(out) }
}

impl PropKinds {
    /// The field names of the one object shape the type takes, if any.
    pub fn named_fields(&self) -> Option<&Vec<String>> {
        match &self.fields {
            Some(Some(f)) if !f.is_empty() => Some(f),
            _ => None,
        }
    }
}

/// `unacceptedKind(written, declared)`.
pub fn unaccepted_kind(written: &[&'static str], declared: &PropKinds) -> Option<&'static str> {
    let object_like = ["array", "Date", "function"];
    written.iter().copied().find(|kind| !declared.kinds.contains(kind) && !(object_like.contains(kind) && declared.kinds.contains(&"object")))
}

fn global_kind(name: &str) -> Option<&'static str> {
    Some(match name {
        "Date" => "Date",
        "Array" | "ReadonlyArray" => "array",
        "Record" => "object",
        "Function" => "function",
        _ => return None,
    })
}

fn number_value(lit: &TSLiteral) -> Option<Option<f64>> {
    match lit {
        TSLiteral::NumericLiteral(n) => Some(Some(n.value)),
        TSLiteral::UnaryExpression(u) => match &u.argument {
            oxc::ast::ast::Expression::NumericLiteral(n) => Some(Some(-n.value)),
            _ => Some(None),
        },
        _ => None,
    }
}

/// `kindsOf(coreRoot, type, file, out, depth)`.
fn kinds_of(core_root: &str, ty: Option<&'static TSType<'static>>, file: &'static str, out: &mut PropKinds, depth: usize) -> bool {
    let Some(ty) = ty else { return false };
    if depth > 24 {
        return false;
    }
    match ty {
        TSType::TSStringKeyword(_) | TSType::TSTemplateLiteralType(_) => {
            out.add("string");
            true
        }
        TSType::TSNumberKeyword(_) => {
            out.add("number");
            out.any_number = true;
            true
        }
        TSType::TSBooleanKeyword(_) => {
            out.add("boolean");
            true
        }
        TSType::TSUndefinedKeyword(_) | TSType::TSNullKeyword(_) | TSType::TSVoidKeyword(_) | TSType::TSNeverKeyword(_) => true,
        TSType::TSLiteralType(l) => {
            let kind = match &l.literal {
                TSLiteral::StringLiteral(_) | TSLiteral::TemplateLiteral(_) => "string",
                TSLiteral::NumericLiteral(_) | TSLiteral::UnaryExpression(_) => "number",
                TSLiteral::BooleanLiteral(_) => "boolean",
                _ => return false,
            };
            out.add(kind);
            if kind == "number" {
                match number_value(&l.literal) {
                    Some(Some(n)) => out.add_number(n),
                    _ => out.any_number = true,
                }
            }
            true
        }
        TSType::TSTypeLiteral(l) => add_object(out, &l.members),
        TSType::TSFunctionType(_) | TSType::TSConstructorType(_) => {
            out.add("function");
            true
        }
        TSType::TSArrayType(_) | TSType::TSTupleType(_) => {
            out.add("array");
            true
        }
        TSType::TSParenthesizedType(p) => kinds_of(core_root, Some(&p.type_annotation), file, out, depth + 1),
        TSType::TSTypeOperatorType(o) => match o.operator {
            TSTypeOperatorOperator::Keyof => key_kinds(core_root, &o.type_annotation, file, out),
            TSTypeOperatorOperator::Readonly => kinds_of(core_root, Some(&o.type_annotation), file, out, depth + 1),
            _ => false,
        },
        TSType::TSUnionType(u) => u.types.iter().all(|part| kinds_of(core_root, Some(part), file, out, depth + 1)),
        TSType::TSIntersectionType(u) => intersection_kinds(core_root, &u.types, file, out, depth),
        TSType::TSIndexedAccessType(ix) => {
            let Some(index) = literal_string(&ix.index_type) else { return false };
            let Some(found) = property_of_type(core_root, Some(&ix.object_type), file, &index, depth + 1) else { return false };
            if found.is_empty() {
                return false;
            }
            found.iter().all(|(t, f)| kinds_of(core_root, Some(t), f, out, depth + 1))
        }
        TSType::TSTypeReference(r) => {
            let Some(name) = reference_name(&r.type_name) else { return false };
            if PASS_THROUGH_TYPES.contains(&name) {
                let mut inner = PropKinds::default();
                if !kinds_of(core_root, first_arg(&r.type_arguments), file, &mut inner, depth + 1) {
                    return false;
                }
                for k in &inner.kinds {
                    out.add(k);
                }
                for n in &inner.numbers {
                    out.add_number(*n);
                }
                out.any_number |= inner.any_number;
                if let Some(fields) = inner.fields {
                    out.add_shape(if KEY_KEEPING_TYPES.contains(&name) { fields } else { None });
                }
                return true;
            }
            let found = decls(core_root, file, name);
            if let Some(found) = &found {
                if !found.is_empty() && found.iter().all(|d| matches!(d.node, Node::Interface(_))) {
                    out.add("object");
                    out.add_shape(interface_fields(core_root, found, depth + 1));
                    return true;
                }
                if !found.is_empty() {
                    return found.iter().all(|d| match d.node {
                        Node::Alias(a) => kinds_of(core_root, Some(&a.type_annotation), d.file, out, depth + 1),
                        Node::Interface(_) => {
                            out.add("object");
                            out.add_shape(interface_fields(core_root, &[*d], depth + 1));
                            true
                        }
                        Node::Other => false,
                    });
                }
            }
            if found.is_some() {
                if let Some(kind) = global_kind(name) {
                    out.add(kind);
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

/// `keyKinds(coreRoot, target, file, out)`.
fn key_kinds(core_root: &str, target: &'static TSType<'static>, file: &'static str, out: &mut PropKinds) -> bool {
    let TSType::TSTypeReference(r) = target else { return false };
    let Some(name) = reference_name(&r.type_name) else { return false };
    let Some(found) = decls(core_root, file, name) else { return false };
    if found.is_empty() || !found.iter().all(|d| matches!(d.node, Node::Interface(_))) {
        return false;
    }
    for d in found {
        let Node::Interface(i) = d.node else { continue };
        for member in &i.body.body {
            let TSSignature::TSPropertySignature(p) = member else { return false };
            if p.computed {
                return false;
            }
            if let PropertyKey::NumericLiteral(n) = &p.key {
                out.add("number");
                out.add_number(n.value);
            } else {
                out.add("string");
            }
        }
    }
    true
}

/// `intersectionKinds(coreRoot, parts, file, out, depth)`.
fn intersection_kinds(core_root: &str, parts: &'static [TSType<'static>], file: &'static str, out: &mut PropKinds, depth: usize) -> bool {
    let mut common: Option<Vec<&'static str>> = None;
    let mut shapes: Vec<Option<Vec<String>>> = vec![];
    for part in parts {
        if let TSType::TSTypeLiteral(l) = part {
            if l.members.is_empty() {
                continue;
            }
        }
        let mut each = PropKinds::default();
        if !kinds_of(core_root, Some(part), file, &mut each, depth + 1) {
            return false;
        }
        common = Some(match common {
            None => each.kinds.clone(),
            Some(c) => c.into_iter().filter(|k| each.kinds.contains(k)).collect(),
        });
        if let Some(f) = each.fields {
            shapes.push(f);
        }
    }
    for k in common.clone().unwrap_or_default() {
        out.add(k);
    }
    if !shapes.is_empty() {
        out.add_shape(if shapes.len() == 1 { shapes.pop().unwrap() } else { None });
    }
    if common.is_some_and(|c| c.contains(&"number")) {
        out.any_number = true;
    }
    true
}

/// `plainFields(members)`.
fn plain_fields(members: &[TSSignature]) -> Vec<String> {
    let name_re = regress::Regex::new(r"^[A-Za-z_$][\w$]*$").unwrap();
    members
        .iter()
        .filter_map(|m| {
            let TSSignature::TSPropertySignature(p) = m else { return None };
            if p.computed {
                return None;
            }
            if matches!(p.type_annotation.as_ref().map(|a| &a.type_annotation), Some(TSType::TSNeverKeyword(_))) {
                return None;
            }
            let name = key_name(&p.key)?;
            name_re.find(&name).is_some().then_some(name)
        })
        .collect()
}

/// `interfaceFields(coreRoot, declarations, depth)`.
fn interface_fields(core_root: &str, declarations: &[Decl], depth: usize) -> Option<Vec<String>> {
    if depth > 16 {
        return None;
    }
    let mut fields: Vec<String> = vec![];
    for d in declarations {
        let Node::Interface(i) = d.node else { continue };
        fields.extend(plain_fields(&i.body.body));
        for base in &i.extends {
            let name = reference_name(&base.type_name)?;
            if base.type_arguments.is_some() {
                return None;
            }
            let found = decls(core_root, d.file, name)?;
            if found.is_empty() {
                return None;
            }
            if found.iter().all(|f| matches!(f.node, Node::Interface(_))) {
                fields.extend(interface_fields(core_root, &found, depth + 1)?);
            } else if found.len() == 1 {
                match found[0].node {
                    Node::Alias(a) => match &a.type_annotation {
                        TSType::TSTypeLiteral(l) => fields.extend(plain_fields(&l.members)),
                        _ => return None,
                    },
                    _ => return None,
                }
            } else {
                return None;
            }
        }
    }
    let mut unique: Vec<String> = vec![];
    for f in fields {
        if !unique.contains(&f) {
            unique.push(f);
        }
    }
    Some(unique)
}

/// `addObject(out, members)`.
fn add_object(out: &mut PropKinds, members: &[TSSignature]) -> bool {
    let callable = !members.is_empty() && members.iter().all(|m| matches!(m, TSSignature::TSCallSignatureDeclaration(_)));
    out.add(if callable { "function" } else { "object" });
    if !callable {
        out.add_shape(Some(plain_fields(members)));
    }
    true
}

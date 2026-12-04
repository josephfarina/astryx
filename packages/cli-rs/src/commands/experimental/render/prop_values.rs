//! The values a page certainly gives a Core component's JSX props, read
//! from the attributes as written (`writtenValue` of
//! `foundation/discovery/written-prop-values.mjs`, as the page worker reads
//! it for each Core element).

use oxc::allocator::Allocator;
use oxc::ast::ast::{Expression, JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXElementName, JSXMemberExpressionObject, ModuleExportName, TSType};
use oxc::ast::AstKind;
use oxc::parser::Parser;
use oxc::semantic::{ScopeId, Semantic, SemanticBuilder, SymbolId};
use oxc::span::SourceType;

/// One prop value a page writes for a Core component.
#[derive(Clone, Debug)]
pub struct PropValue {
    pub component: String,
    pub prop: String,
    pub kinds: Vec<&'static str>,
    pub strings: Option<Vec<String>>,
    pub file: String,
    pub line: usize,
}

#[derive(Clone)]
struct Leaf {
    kind: &'static str,
    text: Option<String>,
}

fn leaf(kind: &'static str) -> Option<Vec<Leaf>> {
    Some(vec![Leaf { kind, text: None }])
}

fn is_core_module(s: &str) -> bool {
    s == "@astryxdesign/core" || s.starts_with("@astryxdesign/core/")
}

fn export_name(n: &ModuleExportName) -> String {
    match n {
        ModuleExportName::IdentifierName(i) => i.name.to_string(),
        ModuleExportName::IdentifierReference(i) => i.name.to_string(),
        ModuleExportName::StringLiteral(s) => s.value.as_str().unwrap_or("").to_string(),
    }
}

struct Reader<'s, 'a> {
    semantic: &'s Semantic<'a>,
}

impl<'s, 'a> Reader<'s, 'a> {
    /// The import declaration and specifier a name is bound to in a scope.
    fn import_of(&self, scope: ScopeId, name: &str) -> Option<(&'a oxc::ast::ast::ImportDeclaration<'a>, AstKind<'a>)> {
        let scoping = self.semantic.scoping();
        let nodes = self.semantic.nodes();
        let symbol = scoping.find_binding(scope, oxc::str::Ident::from(name))?;
        let declared = scoping.symbol_declaration(symbol);
        let parent = nodes.ancestor_ids(declared).next()?;
        let AstKind::ImportDeclaration(d) = nodes.kind(parent) else { return None };
        Some((d, nodes.kind(declared)))
    }

    /// `coreComponentOf(name, scope)`.
    fn core_component_of(&self, name: &JSXElementName, scope: ScopeId) -> Option<String> {
        let (local, member) = match name {
            JSXElementName::Identifier(i) => (i.name.as_str(), None),
            JSXElementName::IdentifierReference(r) => (r.name.as_str(), None),
            JSXElementName::MemberExpression(m) => match &m.object {
                JSXMemberExpressionObject::IdentifierReference(o) => (o.name.as_str(), Some(m.property.name.as_str())),
                _ => return None,
            },
            _ => return None,
        };
        let (declaration, specifier) = self.import_of(scope, local)?;
        let source = declaration.source.value.as_str().unwrap_or("");
        if !is_core_module(source) || declaration.import_kind.is_type() {
            return None;
        }
        let component = match (specifier, member) {
            (AstKind::ImportNamespaceSpecifier(_), Some(p)) => p.to_string(),
            (_, Some(_)) => return None,
            (AstKind::ImportSpecifier(s), None) => {
                if s.import_kind.is_type() {
                    return None;
                }
                let imported = export_name(&s.imported);
                if imported == "default" {
                    return None;
                }
                imported
            }
            _ => return None,
        };
        Some(component)
    }

    /// `isReactUseState(callee, scope)`.
    fn is_react_use_state(&self, callee: &Expression, scope: ScopeId) -> bool {
        match callee {
            Expression::Identifier(id) => match self.import_of(scope, id.name.as_str()) {
                Some((d, AstKind::ImportSpecifier(s))) => d.source.value.as_str() == Some("react") && export_name(&s.imported) == "useState",
                _ => false,
            },
            Expression::StaticMemberExpression(m) => {
                let Expression::Identifier(o) = &m.object else { return false };
                match self.import_of(scope, o.name.as_str()) {
                    Some((d, kind)) => d.source.value.as_str() == Some("react") && !matches!(kind, AstKind::ImportSpecifier(_)) && m.property.name == "useState",
                    None => false,
                }
            }
            _ => false,
        }
    }

    /// `boundValue(binding)`: the expression a binding certainly holds on
    /// first paint.
    fn bound_value(&self, symbol: SymbolId, name: &str) -> Option<&'a Expression<'a>> {
        let scoping = self.semantic.scoping();
        let nodes = self.semantic.nodes();
        if scoping.get_resolved_references(symbol).any(|r| r.is_write()) {
            return None;
        }
        let declared = scoping.symbol_declaration(symbol);
        let chain: Vec<oxc::semantic::NodeId> = std::iter::once(declared).chain(nodes.ancestor_ids(declared)).collect();
        let at = chain.iter().position(|id| matches!(nodes.kind(*id), AstKind::VariableDeclarator(_)))?;
        let AstKind::VariableDeclarator(declarator) = nodes.kind(chain[at]) else { return None };
        let AstKind::VariableDeclaration(declaration) = nodes.kind(*chain.get(at + 1)?) else { return None };
        if declaration.kind != oxc::ast::ast::VariableDeclarationKind::Const {
            return None;
        }
        let init = declarator.init.as_ref()?;
        if let Some(id) = declarator.id.get_binding_identifier() {
            return (id.name == name).then_some(init);
        }
        let oxc::ast::ast::BindingPattern::ArrayPattern(pattern) = &declarator.id else { return None };
        let first = pattern.elements.first()?.as_ref()?.get_binding_identifier()?;
        if first.name != name {
            return None;
        }
        let Expression::CallExpression(call) = init else { return None };
        if !self.is_react_use_state(&call.callee, scoping.symbol_scope_id(symbol)) {
            return None;
        }
        if call.arguments.len() != 1 {
            return None;
        }
        let initial = call.arguments[0].as_expression()?;
        if matches!(initial, Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_)) {
            return None;
        }
        Some(initial)
    }

    /// `branches(node, scope, depth, seen)`.
    fn branches(&self, node: &'a Expression<'a>, scope: ScopeId, depth: usize, seen: &[SymbolId]) -> Option<Vec<Leaf>> {
        if depth > 16 {
            return None;
        }
        let deeper = |next: &'a Expression<'a>| self.branches(next, scope, depth + 1, seen);
        match node {
            Expression::StringLiteral(s) => Some(vec![Leaf { kind: "string", text: s.value.as_str().map(String::from) }]),
            Expression::TemplateLiteral(t) if t.expressions.is_empty() => match t.quasis.first().and_then(|q| q.value.cooked.as_ref()).and_then(|c| c.as_str()) {
                Some(text) => Some(vec![Leaf { kind: "string", text: Some(text.to_string()) }]),
                None => leaf("string"),
            },
            Expression::TemplateLiteral(_) => leaf("string"),
            Expression::NumericLiteral(_) => leaf("number"),
            Expression::UnaryExpression(u) => {
                if u.operator.as_str() == "-" && matches!(u.argument, Expression::NumericLiteral(_)) {
                    leaf("number")
                } else {
                    None
                }
            }
            Expression::BooleanLiteral(_) => leaf("boolean"),
            Expression::ObjectExpression(_) => leaf("object"),
            Expression::ArrayExpression(_) => leaf("array"),
            Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_) => leaf("function"),
            Expression::NewExpression(n) => match &n.callee {
                Expression::Identifier(id) if id.name == "Date" && self.semantic.scoping().find_binding(scope, oxc::str::Ident::from("Date")).is_none() => leaf("Date"),
                _ => None,
            },
            Expression::NullLiteral(_) => leaf("nullish"),
            Expression::TSAsExpression(a) => {
                if matches!(a.type_annotation, TSType::TSNeverKeyword(_) | TSType::TSAnyKeyword(_) | TSType::TSUnknownKeyword(_)) {
                    None
                } else {
                    deeper(&a.expression)
                }
            }
            Expression::ParenthesizedExpression(p) => deeper(&p.expression),
            Expression::TSSatisfiesExpression(p) => deeper(&p.expression),
            Expression::TSNonNullExpression(p) => deeper(&p.expression),
            Expression::ConditionalExpression(c) => both(deeper(&c.consequent), deeper(&c.alternate)),
            Expression::LogicalExpression(l) => logical(l.operator.as_str(), deeper(&l.left), || deeper(&l.right)),
            Expression::Identifier(id) => {
                let scoping = self.semantic.scoping();
                let binding = scoping.find_binding(scope, oxc::str::Ident::from(id.name.as_str()));
                if id.name == "undefined" && binding.is_none() {
                    return leaf("nullish");
                }
                let symbol = binding?;
                if seen.contains(&symbol) {
                    return None;
                }
                let init = self.bound_value(symbol, id.name.as_str())?;
                let mut next_seen = seen.to_vec();
                next_seen.push(symbol);
                self.branches(init, scoping.symbol_scope_id(symbol), depth + 1, &next_seen)
            }
            _ => None,
        }
    }
}

fn both(a: Option<Vec<Leaf>>, b: Option<Vec<Leaf>>) -> Option<Vec<Leaf>> {
    let mut a = a?;
    a.extend(b?);
    Some(a)
}

/// `logical(operator, left, right)`.
fn logical(operator: &str, left: Option<Vec<Leaf>>, right: impl FnOnce() -> Option<Vec<Leaf>>) -> Option<Vec<Leaf>> {
    let left = left?;
    let truthy = |l: &Leaf| -> Option<bool> {
        if l.kind == "nullish" {
            Some(false)
        } else if l.kind == "string" {
            l.text.as_ref().map(|t| !t.is_empty())
        } else {
            None
        }
    };
    if operator == "??" {
        let kept: Vec<Leaf> = left.iter().filter(|l| l.kind != "nullish").cloned().collect();
        return if kept.len() == left.len() { Some(kept) } else { both(Some(kept), right()) };
    }
    let known: Vec<Option<bool>> = left.iter().map(truthy).collect();
    if known.iter().any(|k| k.is_none()) {
        return None;
    }
    let stays: Vec<Leaf> = left.iter().zip(&known).filter(|(_, k)| if operator == "||" { k.unwrap() } else { !k.unwrap() }).map(|(l, _)| l.clone()).collect();
    let gives_way = if operator == "||" { known.contains(&Some(false)) } else { known.contains(&Some(true)) };
    if gives_way { both(Some(stays), right()) } else { Some(stays) }
}

fn line_of(source: &str, offset: u32) -> usize {
    source[..offset as usize].matches('\n').count() + 1
}

/// The prop values each Core element of a module writes, after its last
/// spread: `propValues` of the page worker.
pub fn written_prop_values(source: &str, file: &str) -> Vec<PropValue> {
    let alloc = Allocator::default();
    let st = SourceType::from_path(file).unwrap_or_else(|_| SourceType::tsx()).with_jsx(true);
    let ret = Parser::new(&alloc, source, st).parse();
    if ret.fatal_error || !ret.diagnostics.is_empty() {
        return vec![];
    }
    let program = alloc.alloc(ret.program);
    let semantic = SemanticBuilder::new().with_build_nodes(true).build(program).semantic;
    let reader = Reader { semantic: &semantic };
    let mut out = vec![];
    for node in semantic.nodes().iter() {
        let AstKind::JSXOpeningElement(element) = node.kind() else { continue };
        let scope = node.scope_id();
        let Some(component) = reader.core_component_of(&element.name, scope) else { continue };
        let last_spread = element.attributes.iter().rposition(|a| matches!(a, JSXAttributeItem::SpreadAttribute(_)));
        for attr in element.attributes.iter().skip(last_spread.map_or(0, |i| i + 1)) {
            let JSXAttributeItem::Attribute(attr) = attr else { continue };
            let JSXAttributeName::Identifier(name) = &attr.name else { continue };
            let leaves = match &attr.value {
                None => leaf("boolean"),
                Some(JSXAttributeValue::ExpressionContainer(c)) => c.expression.as_expression().and_then(|e| reader.branches(e, scope, 0, &[])),
                Some(JSXAttributeValue::StringLiteral(s)) => Some(vec![Leaf { kind: "string", text: s.value.as_str().map(String::from) }]),
                _ => None,
            };
            let Some(values) = leaves.map(|l| l.into_iter().filter(|x| x.kind != "nullish").collect::<Vec<_>>()) else { continue };
            if values.is_empty() {
                continue;
            }
            let mut kinds: Vec<&'static str> = vec![];
            for v in &values {
                if !kinds.contains(&v.kind) {
                    kinds.push(v.kind);
                }
            }
            let strings: Vec<&Leaf> = values.iter().filter(|v| v.kind == "string").collect();
            let strings = if strings.iter().all(|s| s.text.is_some()) { Some(strings.iter().map(|s| s.text.clone().unwrap()).collect()) } else { None };
            out.push(PropValue { component: component.clone(), prop: name.name.to_string(), kinds, strings, file: file.to_string(), line: line_of(source, attr.span.start) });
        }
    }
    out
}

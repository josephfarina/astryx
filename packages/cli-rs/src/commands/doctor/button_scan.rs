//! Port of `foundation/discovery/button-actions.mjs`: the Core buttons in an
//! app's own source that do nothing when pressed. Each module is read only as
//! a syntax tree (oxc, with its scopes standing for Babel's).

use crate::json::Map;
use oxc::allocator::Allocator;
use oxc::ast::ast::*;
use oxc::ast::AstKind;
use oxc::parser::{ParseOptions, Parser};
use oxc::semantic::{NodeId, Semantic, SemanticBuilder, SymbolId};
use oxc::span::{GetSpan, SourceType, Span};

const CORE: &str = "@astryxdesign/core";

fn is_core(source: &str) -> bool {
    source == CORE || source.starts_with("@astryxdesign/core/")
}

const BUTTONS: &[&str] = &["Button", "IconButton"];

/// Core components that render their children in place and act on no press.
pub const LAYOUT_COMPONENTS: &[&str] = &[
    "AspectRatio", "Blockquote", "ButtonGroup", "Card", "Center", "EmptyState", "FormLayout", "Grid", "GridSpan", "HStack",
    "Heading", "InputGroup", "Layout", "LayoutContent", "LayoutFooter", "LayoutHeader", "LayoutPanel", "MediaTheme",
    "ScrollableArea", "Section", "Stack", "StackItem", "Text", "Theme", "Toolbar", "VStack",
];

const REACT_WRAPPERS: &[&str] = &["Fragment", "StrictMode", "Suspense", "Profiler"];

const ACTING_ELEMENTS: &[&str] = &[
    "a", "area", "audio", "button", "datalist", "details", "dialog", "embed", "iframe", "input", "label", "map", "object",
    "optgroup", "option", "select", "summary", "template", "textarea", "video",
];

const FORM_EVENTS: &[&str] = &["onChange", "onInput", "onInvalid", "onReset", "onSubmit"];

const BUTTON_LOOK_PROPS: &[&str] = &[
    "aria-describedby", "aria-label", "aria-labelledby", "aria-pressed", "children", "className", "data-testid", "dir",
    "elevation", "endContent", "icon", "isIconOnly", "isInterruptible", "key", "label", "lang", "name", "rel", "size", "style",
    "tabIndex", "target", "value", "variant", "width", "xstyle",
];

const ACTION_PROPS: &[&str] = &["onClick", "clickAction"];

const STRUCTURE_ROLES: &[&str] = &[
    "article", "banner", "complementary", "contentinfo", "document", "form", "group", "list", "listitem", "main",
    "navigation", "none", "note", "presentation", "region", "search",
];

const KEEPING_METHODS: &[&str] = &["concat", "filter", "flat", "reverse", "slice", "sort", "toReversed", "toSorted"];
const ROUTERS: &[&str] = &["react-router", "react-router-dom"];
const ROUTER_WRAPPERS: &[&str] = &["BrowserRouter", "HashRouter", "MemoryRouter", "Router", "StaticRouter", "Routes"];
const ROUTE_MATCH_PROPS: &[&str] = &["path", "index", "caseSensitive", "id", "key"];
const HASH_ROUTERS: &[&str] = &["HashRouter", "createHashRouter", "createHashHistory", "useHashLocation"];
const ELEMENT_PROPS: &[&str] = &["children", "endContent", "icon"];

/// `ICON_EXPORT_NAME_RE`: a package export named like `PencilIcon`.
fn is_icon_export_name(name: &str) -> bool {
    let b = name.as_bytes();
    name.len() > 4
        && b[0].is_ascii_uppercase()
        && name.ends_with("Icon")
        && name.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Where an element is rendered.
#[derive(Debug, Clone, PartialEq)]
pub enum Placement {
    Blocked,
    Root,
    Component(String),
}

#[derive(Debug, Clone)]
pub struct ButtonUse {
    pub line: usize,
    pub column: usize,
    pub component: String,
    pub label: Option<String>,
    pub note: Option<String>,
    pub placement: Placement,
}

#[derive(Debug, Clone)]
pub struct ComponentUse {
    pub local: Option<String>,
    pub names: Vec<String>,
    pub module: Option<String>,
    pub placement: Placement,
}

#[derive(Debug, Clone)]
pub struct ModuleScan {
    pub buttons: Vec<ButtonUse>,
    pub uses: Vec<ComponentUse>,
    pub exports: indexmap::IndexMap<String, Vec<String>>,
    pub stem: Option<String>,
    pub reexports: Vec<String>,
    pub loads: Vec<String>,
}

pub struct ScanOptions<'f> {
    pub is_own_code: &'f dyn Fn(&str) -> bool,
    pub stem: Option<String>,
    pub hash_routing: bool,
    pub known_package: &'f dyn Fn(&str) -> bool,
    pub jsx: bool,
    pub stem_of: &'f dyn Fn(&str) -> Option<String>,
}

/// `specifierStem(specifier)`.
pub fn specifier_stem(specifier: &str) -> Option<String> {
    let mut parts: Vec<&str> = specifier.split('/').filter(|p| !p.is_empty() && *p != "." && *p != "..").collect();
    let mut last = parts.pop().unwrap_or("").to_string();
    for ext in [".tsx", ".ts", ".jsx", ".js", ".mts", ".mjs", ".cts", ".cjs"] {
        if let Some(s) = last.strip_suffix(ext) {
            last = s.to_string();
            break;
        }
    }
    if last == "index" {
        last = parts.pop().unwrap_or("").to_string();
    }
    if last.is_empty() {
        None
    } else {
        Some(last)
    }
}

/// `loadFolder(prefix)`.
pub fn load_folder(prefix: &str) -> String {
    if prefix.is_empty() {
        return "./".into();
    }
    if !(prefix.starts_with('/') || prefix.starts_with("./") || prefix.starts_with("../")) {
        return "*".into();
    }
    prefix[..prefix.rfind('/').map(|i| i + 1).unwrap_or(0)].to_string()
}

/// `writtenString(node)` for an expression.
fn written<'a>(e: Option<&Expression<'a>>) -> Option<String> {
    match e? {
        Expression::StringLiteral(s) => Some(s.value.display().to_string()),
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => {
            t.quasis.first().and_then(|q| q.value.cooked).map(|c| c.display().to_string())
        }
        _ => None,
    }
}

/// `staticText(value)` for a JSX attribute value.
fn attr_text(v: Option<&JSXAttributeValue>) -> Option<String> {
    match v? {
        JSXAttributeValue::StringLiteral(s) => Some(s.value.display().to_string()),
        JSXAttributeValue::ExpressionContainer(c) => written(c.expression.as_expression()),
        _ => None,
    }
}

fn attribute_name(a: &JSXAttribute) -> Option<String> {
    match &a.name {
        JSXAttributeName::Identifier(i) => Some(i.name.to_string()),
        _ => None,
    }
}

fn is_false(v: Option<&JSXAttributeValue>) -> bool {
    matches!(v, Some(JSXAttributeValue::ExpressionContainer(c)) if matches!(c.expression.as_expression(), Some(Expression::BooleanLiteral(b)) if !b.value))
}

/// `actsOnPress(attribute, tag)`.
fn acts_on_press(item: &JSXAttributeItem, tag: &str) -> bool {
    let JSXAttributeItem::Attribute(a) = item else { return true };
    let Some(name) = attribute_name(a) else { return true };
    let b = name.as_bytes();
    if name.starts_with("on") && b.len() > 2 && b[2].is_ascii_uppercase() {
        return !(tag == "form" && FORM_EVENTS.contains(&name.as_str()));
    }
    if name.starts_with("data-") {
        return name != "data-testid";
    }
    if name == "role" {
        return !STRUCTURE_ROLES.contains(&attr_text(a.value.as_ref()).unwrap_or_default().as_str());
    }
    if name == "isDisabled" || name == "disabled" || name == "inert" {
        return !is_false(a.value.as_ref());
    }
    ["as", "contentEditable", "draggable", "href", "popover", "ref", "tabIndex"].contains(&name.as_str())
}

pub(crate) fn module_export_name(n: &ModuleExportName) -> String {
    match n {
        ModuleExportName::IdentifierName(i) => i.name.to_string(),
        ModuleExportName::IdentifierReference(i) => i.name.to_string(),
        ModuleExportName::StringLiteral(s) => s.value.display().to_string(),
    }
}

/// JS `/\s+/g` collapse and `trim()`.
fn collapse(text: &str) -> String {
    let re = crate::doctor_re!(r"\s+");
    let t = super::util::replace_all(re, text, " ");
    t.trim_matches(crate::discovery::paths::js_ws).to_string()
}

#[derive(Debug, Clone)]
struct Import {
    source: String,
    imported: String,
    type_only: bool,
}

#[derive(Debug, Clone)]
enum Referent {
    Intrinsic(String),
    Package { source: String, name: String },
    Local(String),
    Own(Vec<String>),
    Other(Vec<String>),
}

/// A constant a button's prop names (`constantValue`).
enum Constant<'a> {
    Expr(&'a Expression<'a>),
    Func(&'a Function<'a>),
}

fn unwrap_ts<'a>(mut e: &'a Expression<'a>) -> &'a Expression<'a> {
    loop {
        e = match e {
            Expression::TSAsExpression(x) => &x.expression,
            Expression::TSSatisfiesExpression(x) => &x.expression,
            Expression::TSTypeAssertion(x) => &x.expression,
            Expression::ParenthesizedExpression(x) => &x.expression,
            _ => return e,
        }
    }
}

struct Scan<'s, 'a> {
    sem: &'s Semantic<'a>,
    source: &'a str,
    opts: &'s ScanOptions<'s>,
}

impl<'s, 'a> Scan<'s, 'a> {
    fn kind(&self, id: NodeId) -> AstKind<'a> {
        self.sem.nodes().kind(id)
    }
    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.sem.nodes().ancestor_ids(id).next()
    }
    fn binding(&self, at: NodeId, name: &str) -> Option<SymbolId> {
        let scope = self.sem.nodes().get_node(at).scope_id();
        self.sem.scoping().find_binding(scope, oxc::str::Ident::from(name))
    }
    /// The node that declares a symbol; None for one with no node.
    fn decl(&self, sym: SymbolId) -> Option<NodeId> {
        let d = self.sem.scoping().symbol_declaration(sym);
        if d.index() < self.sem.nodes().len() {
            Some(d)
        } else {
            None
        }
    }

    /// `importOf(binding)`.
    fn import_of(&self, sym: Option<SymbolId>) -> Option<Import> {
        let d = self.decl(sym?)?;
        let parent = self.parent(d)?;
        let AstKind::ImportDeclaration(decl) = self.kind(parent) else { return None };
        let (imported, spec_type) = match self.kind(d) {
            AstKind::ImportSpecifier(s) => (module_export_name(&s.imported), s.import_kind.is_type()),
            AstKind::ImportDefaultSpecifier(_) => ("default".to_string(), false),
            AstKind::ImportNamespaceSpecifier(_) => ("*".to_string(), false),
            _ => return None,
        };
        Some(Import { source: decl.source.value.display().to_string(), imported, type_only: decl.import_kind.is_type() || spec_type })
    }

    fn own_module(&self, specifier: &str) -> bool {
        specifier == "." || specifier == ".." || specifier.starts_with("./") || specifier.starts_with("../") || specifier.starts_with('#') || (self.opts.is_own_code)(specifier)
    }

    /// `isComponentDeclaration(binding)`.
    fn is_component_declaration(&self, sym: SymbolId) -> bool {
        let Some(d) = self.decl(sym) else { return false };
        match self.kind(d) {
            AstKind::Function(f) => f.r#type == FunctionType::FunctionDeclaration,
            AstKind::VariableDeclarator(v) => wrapped_function(v.init.as_ref()).is_some(),
            _ => false,
        }
    }

    /// `referent(path)` for a JSXElement.
    fn referent(&self, el: &'a JSXElement<'a>) -> Referent {
        let at = el.node_id.get();
        match &el.opening_element.name {
            JSXElementName::Identifier(i) => {
                let n = i.name.to_string();
                if n.starts_with(|c: char| c.is_ascii_lowercase()) || n.contains('-') {
                    Referent::Intrinsic(n)
                } else {
                    self.binding_referent(at, &n, None)
                }
            }
            JSXElementName::IdentifierReference(r) => {
                let n = r.name.to_string();
                if n.starts_with(|c: char| c.is_ascii_lowercase()) || n.contains('-') {
                    Referent::Intrinsic(n)
                } else {
                    self.binding_referent(at, &n, None)
                }
            }
            JSXElementName::MemberExpression(m) => match &m.object {
                JSXMemberExpressionObject::IdentifierReference(o) => self.binding_referent(at, &o.name, Some(m.property.name.to_string())),
                _ => Referent::Other(vec![]),
            },
            _ => Referent::Other(vec![]),
        }
    }

    fn binding_referent(&self, at: NodeId, local: &str, member: Option<String>) -> Referent {
        let sym = self.binding(at, local);
        if let Some(imported) = self.import_of(sym).filter(|i| !i.type_only) {
            let own = self.own_module(&imported.source);
            if let Some(member) = &member {
                if own && member == "default" {
                    let stem = (self.opts.stem_of)(&imported.source);
                    return Referent::Own(vec![stem.unwrap_or_else(|| member.clone())]);
                }
                if own {
                    return Referent::Own(vec![member.clone()]);
                }
                let whole = imported.imported == "*" || imported.imported == "default";
                return Referent::Package {
                    source: imported.source,
                    name: if whole { member.clone() } else { format!("{}.{member}", imported.imported) },
                };
            }
            if !own {
                return Referent::Package { source: imported.source, name: imported.imported };
            }
            let stem = (self.opts.stem_of)(&imported.source);
            return Referent::Own(if imported.imported == "default" {
                std::iter::once(local.to_string()).chain(stem).collect()
            } else {
                vec![imported.imported]
            });
        }
        if member.is_none() {
            if let Some(s) = sym {
                if self.is_component_declaration(s) {
                    return Referent::Local(local.to_string());
                }
            }
        }
        Referent::Other(vec![member.unwrap_or_else(|| local.to_string())])
    }

    /// `constantValue(expression, path)`.
    fn constant_value(&self, e: &'a Expression<'a>, at: NodeId) -> Constant<'a> {
        let Expression::Identifier(id) = e else { return Constant::Expr(e) };
        let Some(sym) = self.binding(at, &id.name) else { return Constant::Expr(e) };
        let Some(d) = self.decl(sym) else { return Constant::Expr(e) };
        match self.kind(d) {
            AstKind::Function(f) if f.r#type == FunctionType::FunctionDeclaration => Constant::Func(f),
            AstKind::VariableDeclarator(v) => {
                let is_const = matches!(self.parent(d).map(|p| self.kind(p)), Some(AstKind::VariableDeclaration(vd)) if vd.kind == VariableDeclarationKind::Const);
                let Some(init) = v.init.as_ref().filter(|_| is_const) else { return Constant::Expr(e) };
                let init = unwrap_ts(init);
                let is_value = match init {
                    Expression::StringLiteral(_) | Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_) => true,
                    Expression::TemplateLiteral(t) => t.expressions.is_empty(),
                    _ => false,
                };
                if is_value {
                    Constant::Expr(init)
                } else {
                    Constant::Expr(e)
                }
            }
            _ => Constant::Expr(e),
        }
    }

    /// `isEmptyHandler(value, path)`.
    fn is_empty_handler(&self, v: Option<&'a JSXAttributeValue<'a>>, at: NodeId) -> bool {
        let Some(JSXAttributeValue::ExpressionContainer(c)) = v else { return false };
        let Some(e) = c.expression.as_expression() else { return false };
        let nothing = |n: Option<&Expression>| match n {
            None => true,
            Some(Expression::NullLiteral(_)) => true,
            Some(Expression::Identifier(i)) => i.name == "undefined",
            Some(Expression::UnaryExpression(u)) => u.operator == UnaryOperator::Void && matches!(u.argument, Expression::NumericLiteral(_)),
            _ => false,
        };
        let block_nothing = |b: &FunctionBody| {
            b.statements.is_empty()
                || (b.statements.len() == 1 && matches!(&b.statements[0], Statement::ReturnStatement(r) if nothing(r.argument.as_ref())))
        };
        match self.constant_value(e, at) {
            Constant::Func(f) => f.body.as_ref().map(|b| block_nothing(b)).unwrap_or(false),
            Constant::Expr(Expression::FunctionExpression(f)) => f.body.as_ref().map(|b| block_nothing(b)).unwrap_or(false),
            Constant::Expr(Expression::ArrowFunctionExpression(a)) => match &a.body {
                ArrowFunctionBody::FunctionBody(b) => block_nothing(b),
                other => nothing(other.as_expression()),
            },
            _ => false,
        }
    }

    /// `linkOf(value, path)`: `(href, name)`.
    fn link_of(&self, v: Option<&'a JSXAttributeValue<'a>>, at: NodeId) -> Option<(String, Option<String>)> {
        let expr = match v {
            Some(JSXAttributeValue::ExpressionContainer(c)) => c.expression.as_expression(),
            _ => None,
        };
        let href = match expr {
            Some(e @ Expression::Identifier(_)) => match self.constant_value(e, at) {
                Constant::Expr(x) => written(Some(x)),
                Constant::Func(_) => None,
            },
            _ => attr_text(v),
        }?;
        let name = match expr {
            Some(Expression::Identifier(i)) => Some(i.name.to_string()),
            _ => None,
        };
        Some((href.trim_matches(crate::discovery::paths::js_ws).to_string(), name))
    }

    fn goes_nowhere(&self, href: &str) -> bool {
        href.is_empty() || (href == "#" && !self.opts.hash_routing) || href.to_ascii_lowercase().starts_with("javascript:")
    }

    /// `labelOf(element)`.
    fn label_of(&self, el: &'a JSXElement<'a>) -> Option<String> {
        for key in ["label", "aria-label"] {
            for item in &el.opening_element.attributes {
                if let JSXAttributeItem::Attribute(a) = item {
                    if attribute_name(a).as_deref() == Some(key) {
                        if let Some(text) = attr_text(a.value.as_ref()) {
                            if !text.trim_matches(crate::discovery::paths::js_ws).is_empty() {
                                return Some(collapse(&text));
                            }
                        }
                    }
                }
            }
        }
        let mut words: Vec<String> = Vec::new();
        for child in &el.children {
            match child {
                JSXChild::Text(t) => words.push(t.value.to_string()),
                JSXChild::ExpressionContainer(c) => {
                    if let Some(t) = written(c.expression.as_expression()) {
                        words.push(t);
                    }
                }
                _ => {}
            }
        }
        let text = collapse(&words.join(" "));
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }

    fn scripted_element(&self, el: &JSXElement, tag: &str) -> bool {
        tag.contains('-') || el.opening_element.attributes.iter().any(|a| matches!(a, JSXAttributeItem::Attribute(x) if attribute_name(x).as_deref() == Some("is")))
    }

    fn routes_in_place(&self, el: &JSXElement, source: &str, name: &str) -> bool {
        if !ROUTERS.contains(&source) {
            return false;
        }
        if ROUTER_WRAPPERS.contains(&name) {
            return true;
        }
        name == "Route"
            && el.opening_element.attributes.iter().all(|a| match a {
                JSXAttributeItem::Attribute(x) => attribute_name(x).map(|n| ROUTE_MATCH_PROPS.contains(&n.as_str())).unwrap_or(false),
                _ => false,
            })
    }

    fn is_layout_component(&self, el: &'a JSXElement<'a>) -> bool {
        match self.referent(el) {
            Referent::Package { source, name } => {
                (is_core(&source) && LAYOUT_COMPONENTS.contains(&name.as_str())) || (source == "react" && REACT_WRAPPERS.contains(&name.as_str()))
            }
            _ => false,
        }
    }

    /// `rendersInPlace(path)`.
    fn renders_in_place(&self, el: &'a JSXElement<'a>) -> bool {
        let mut tag = String::new();
        match self.referent(el) {
            Referent::Intrinsic(t) => {
                if ACTING_ELEMENTS.contains(&t.as_str()) || self.scripted_element(el, &t) {
                    return false;
                }
                tag = t;
            }
            Referent::Package { source, name } => {
                let layout = (is_core(&source) && LAYOUT_COMPONENTS.contains(&name.as_str()))
                    || (source == "react" && REACT_WRAPPERS.contains(&name.as_str()))
                    || (name.ends_with("Provider") && (self.opts.known_package)(&source))
                    || self.routes_in_place(el, &source, &name);
                if !layout {
                    return false;
                }
            }
            _ => {
                let JSXElementName::MemberExpression(m) = &el.opening_element.name else { return false };
                if m.property.name != "Provider" {
                    return false;
                }
                let JSXMemberExpressionObject::IdentifierReference(o) = &m.object else { return false };
                if let Some(imported) = self.import_of(self.binding(el.node_id.get(), &o.name)) {
                    if (imported.imported == "*" || imported.imported == "default")
                        && (self.own_module(&imported.source) || !(self.opts.known_package)(&imported.source))
                    {
                        return false;
                    }
                }
            }
        }
        !el.opening_element.attributes.iter().any(|a| acts_on_press(a, &tag))
    }

    /// `routePage(attributePath)`: the attribute's element when it is a
    /// router `Route`'s `element`.
    fn route_page(&self, attr_id: NodeId) -> Option<NodeId> {
        let AstKind::JSXAttribute(a) = self.kind(attr_id) else { return None };
        if attribute_name(a).as_deref() != Some("element") {
            return None;
        }
        let opening = self.parent(attr_id)?;
        let el_id = self.parent(opening)?;
        let AstKind::JSXElement(el) = self.kind(el_id) else { return None };
        match self.referent(el) {
            Referent::Package { source, name } if ROUTERS.contains(&source.as_str()) && name == "Route" => Some(el_id),
            _ => None,
        }
    }

    /// The nearest enclosing function (`getFunctionParent`).
    fn function_parent(&self, id: NodeId) -> Option<NodeId> {
        let mut cur = self.parent(id)?;
        loop {
            match self.kind(cur) {
                AstKind::Function(_) | AstKind::ArrowFunctionExpression(_) => return Some(cur),
                _ => {}
            }
            cur = self.parent(cur)?;
        }
    }

    fn is_map_callback(&self, fn_id: NodeId) -> bool {
        let span = self.kind(fn_id).span();
        let Some(p) = self.parent(fn_id) else { return false };
        let AstKind::CallExpression(call) = self.kind(p) else { return false };
        call.arguments.first().map(|a| a.span() == span).unwrap_or(false)
            && matches!(&call.callee, Expression::StaticMemberExpression(m) if m.property.name == "map" || m.property.name == "flatMap")
    }

    /// `componentOf(fn)`: the component's name.
    fn component_of(&self, fn_id: NodeId) -> Option<String> {
        if let AstKind::Function(f) = self.kind(fn_id) {
            if f.r#type == FunctionType::FunctionDeclaration {
                let name = f.id.as_ref().map(|i| i.name.to_string());
                let is_default = matches!(self.parent(fn_id).map(|p| self.kind(p)), Some(AstKind::ExportDefaultDeclaration(_)));
                if let Some(n) = &name {
                    if n.starts_with(|c: char| c.is_ascii_uppercase()) {
                        return Some(n.clone());
                    }
                }
                return if is_default { Some(name.unwrap_or_else(|| "default".into())) } else { None };
            }
        }
        let mut cur = fn_id;
        loop {
            let Some(p) = self.parent(cur) else { return None };
            if let AstKind::CallExpression(call) = self.kind(p) {
                let span = self.kind(cur).span();
                if is_component_wrapper(&call.callee) && call.arguments.first().map(|a| a.span() == span).unwrap_or(false) {
                    cur = p;
                    continue;
                }
            }
            break;
        }
        match self.parent(cur).map(|p| self.kind(p)) {
            Some(AstKind::VariableDeclarator(v)) => match &v.id {
                BindingPattern::BindingIdentifier(i) if i.name.starts_with(|c: char| c.is_ascii_uppercase()) => Some(i.name.to_string()),
                _ => None,
            },
            Some(AstKind::ExportDefaultDeclaration(_)) => Some("default".into()),
            _ => None,
        }
    }

    /// `placementOf(elementPath)`.
    fn placement_of(&self, start: NodeId) -> Placement {
        let mut path = start;
        loop {
            let Some(parent) = self.parent(path) else { return Placement::Blocked };
            let path_span = self.kind(path).span();
            match self.kind(parent) {
                AstKind::JSXElement(el) => {
                    if !self.renders_in_place(el) {
                        return Placement::Blocked;
                    }
                    path = parent;
                }
                AstKind::JSXFragment(_) => path = parent,
                AstKind::JSXExpressionContainer(_) => {
                    let gp = self.parent(parent);
                    if let Some(attr) = gp.filter(|g| matches!(self.kind(*g), AstKind::JSXAttribute(_))) {
                        if let Some(route) = self.route_page(attr) {
                            path = route;
                            continue;
                        }
                        let element = self.parent(attr).and_then(|o| self.parent(o));
                        if let Some(el_id) = element {
                            if let AstKind::JSXElement(el) = self.kind(el_id) {
                                if self.is_layout_component(el) && self.renders_in_place(el) {
                                    path = el_id;
                                    continue;
                                }
                            }
                        }
                        return Placement::Blocked;
                    }
                    path = parent;
                }
                AstKind::ConditionalExpression(c) => {
                    if c.test.span() == path_span {
                        return Placement::Blocked;
                    }
                    path = parent;
                }
                AstKind::LogicalExpression(_)
                | AstKind::ParenthesizedExpression(_)
                | AstKind::TSAsExpression(_)
                | AstKind::TSSatisfiesExpression(_)
                | AstKind::TSNonNullExpression(_)
                | AstKind::ArrayExpression(_) => path = parent,
                AstKind::StaticMemberExpression(m) => {
                    let call = self.parent(parent);
                    let ok = m.object.span() == path_span
                        && matches!(self.kind(path), AstKind::CallExpression(_))
                        && KEEPING_METHODS.contains(&m.property.name.as_str())
                        && matches!(call.map(|c| self.kind(c)), Some(AstKind::CallExpression(ce)) if ce.callee.span() == m.span);
                    if !ok {
                        return Placement::Blocked;
                    }
                    path = call.unwrap();
                }
                AstKind::CallExpression(call) => {
                    let in_arguments = call.arguments.iter().any(|a| a.span() == path_span);
                    if in_arguments && is_root_render(call) {
                        return Placement::Root;
                    }
                    return Placement::Blocked;
                }
                AstKind::ReturnStatement(_) => {
                    let Some(f) = self.function_parent(parent) else { return Placement::Blocked };
                    if self.is_map_callback(f) {
                        path = self.parent(f).unwrap();
                        continue;
                    }
                    return self.component_of(f).map(Placement::Component).unwrap_or(Placement::Blocked);
                }
                AstKind::ArrowFunctionExpression(a) => {
                    let is_body = match &a.body {
                        ArrowFunctionBody::FunctionBody(b) => b.span == path_span,
                        other => other.as_expression().map(|e| e.span() == path_span).unwrap_or(false),
                    };
                    if !is_body {
                        return Placement::Blocked;
                    }
                    if self.is_map_callback(parent) {
                        path = self.parent(parent).unwrap();
                        continue;
                    }
                    return self.component_of(parent).map(Placement::Component).unwrap_or(Placement::Blocked);
                }
                _ => return Placement::Blocked,
            }
        }
    }

    /// `missingAction(path)`: `Some(note)` when the button shows no action.
    fn missing_action(&self, el: &'a JSXElement<'a>) -> Option<Option<String>> {
        let at = el.node_id.get();
        let mut note: Option<String> = None;
        for item in &el.opening_element.attributes {
            let JSXAttributeItem::Attribute(a) = item else { return None };
            let name = attribute_name(a)?;
            if ACTION_PROPS.contains(&name.as_str()) {
                if !self.is_empty_handler(a.value.as_ref(), at) {
                    return None;
                }
                note = Some(format!("empty {name}"));
                continue;
            }
            if name == "href" {
                let (href, link_name) = self.link_of(a.value.as_ref(), at)?;
                if !self.goes_nowhere(&href) {
                    return None;
                }
                if note.is_none() {
                    note = Some(placeholder_note(&href, link_name.as_deref()));
                }
                continue;
            }
            if name == "type" {
                if attr_text(a.value.as_ref()).as_deref() != Some("button") {
                    return None;
                }
                continue;
            }
            if name == "isDisabled" || name == "isLoading" {
                if !is_false(a.value.as_ref()) {
                    return None;
                }
                continue;
            }
            if !BUTTON_LOOK_PROPS.contains(&name.as_str()) {
                return None;
            }
        }
        if self.holds_acting_content(el) {
            None
        } else {
            Some(note)
        }
    }

    /// `plainContent(expression, path)`.
    fn plain_content(&self, e: Option<&'a Expression<'a>>, at: NodeId) -> bool {
        let Some(e) = e else { return true };
        match e {
            Expression::StringLiteral(_)
            | Expression::NumericLiteral(_)
            | Expression::BooleanLiteral(_)
            | Expression::NullLiteral(_)
            | Expression::TemplateLiteral(_)
            | Expression::JSXElement(_)
            | Expression::JSXFragment(_) => true,
            Expression::Identifier(i) => {
                if i.name == "undefined" {
                    return true;
                }
                match self.import_of(self.binding(at, &i.name)) {
                    Some(imp) => !self.own_module(&imp.source) && is_icon_export_name(&imp.imported),
                    None => false,
                }
            }
            Expression::ConditionalExpression(c) => self.plain_content(Some(&c.consequent), at) && self.plain_content(Some(&c.alternate), at),
            Expression::LogicalExpression(l) => {
                (l.operator == LogicalOperator::And || self.plain_content(Some(&l.left), at)) && self.plain_content(Some(&l.right), at)
            }
            _ => false,
        }
    }

    fn container_plain(&self, c: &'a JSXExpressionContainer<'a>, at: NodeId) -> bool {
        match &c.expression {
            JSXExpression::EmptyExpression(_) => true,
            other => self.plain_content(other.as_expression(), at),
        }
    }

    fn glyph_prop(&self, el_id: NodeId, prop: &str) -> bool {
        let AstKind::JSXElement(el) = self.kind(el_id) else { return false };
        match self.referent(el) {
            Referent::Package { source, name } => is_core(&source) && name.rsplit('.').next() == Some("Icon") && prop == "icon",
            _ => false,
        }
    }

    /// `holdsActingContent(path)`.
    fn holds_acting_content(&self, el: &'a JSXElement<'a>) -> bool {
        let at = el.node_id.get();
        for item in &el.opening_element.attributes {
            let JSXAttributeItem::Attribute(a) = item else { continue };
            if !attribute_name(a).map(|n| ELEMENT_PROPS.contains(&n.as_str())).unwrap_or(false) {
                continue;
            }
            if let Some(JSXAttributeValue::ExpressionContainer(c)) = &a.value {
                if !self.container_plain(c, at) {
                    return true;
                }
            }
        }
        for child in &el.children {
            match child {
                JSXChild::Spread(_) => return true,
                JSXChild::ExpressionContainer(c) if !self.container_plain(c, at) => return true,
                _ => {}
            }
        }
        let span = el.span;
        for node in self.sem.nodes().iter() {
            let id = node.id();
            if id == at {
                continue;
            }
            let k = node.kind();
            let s = k.span();
            if s.start < span.start || s.end > span.end {
                continue;
            }
            match k {
                AstKind::JSXExpressionContainer(c) => {
                    let Some(p) = self.parent(id) else { continue };
                    let in_content = match self.kind(p) {
                        AstKind::JSXElement(_) | AstKind::JSXFragment(_) => true,
                        AstKind::JSXAttribute(a) => {
                            let prop = attribute_name(a);
                            let owner = self.parent(p).and_then(|o| self.parent(o));
                            prop.as_ref().map(|n| ELEMENT_PROPS.contains(&n.as_str())).unwrap_or(false)
                                && owner != Some(at)
                                && !owner.map(|o| self.glyph_prop(o, prop.as_deref().unwrap_or(""))).unwrap_or(false)
                        }
                        _ => false,
                    };
                    if in_content && !self.container_plain(c, at) {
                        return true;
                    }
                }
                AstKind::JSXSpreadChild(_) => return true,
                AstKind::JSXElement(inner) => {
                    match self.referent(inner) {
                        Referent::Intrinsic(t) => {
                            if ACTING_ELEMENTS.contains(&t.as_str()) || self.scripted_element(inner, &t) {
                                return true;
                            }
                        }
                        Referent::Own(_) | Referent::Local(_) | Referent::Other(_) => return true,
                        Referent::Package { source, name } => {
                            if !is_core(&source) && !is_icon_export_name(name.rsplit('.').next().unwrap_or("")) {
                                return true;
                            }
                        }
                    }
                    if inner.opening_element.attributes.iter().any(|a| acts_on_press(a, "")) {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// `isElementName(ref)`.
    fn is_element_name(&self, r: NodeId) -> bool {
        let mut top = r;
        while let Some(p) = self.parent(top) {
            if matches!(self.kind(p), AstKind::JSXMemberExpression(_)) {
                top = p;
            } else {
                break;
            }
        }
        matches!(self.parent(top).map(|p| self.kind(p)), Some(AstKind::JSXOpeningElement(_)) | Some(AstKind::JSXClosingElement(_)))
    }

    /// `rendersNothing(ref)`.
    fn renders_nothing(&self, r: NodeId) -> bool {
        let parent = self.parent(r).map(|p| self.kind(p));
        if matches!(parent, Some(AstKind::ExportSpecifier(_)) | Some(AstKind::ExportDefaultDeclaration(_))) {
            return true;
        }
        let mut cur = self.parent(r);
        while let Some(p) = cur {
            let name = self.kind(p).debug_name();
            let ty: &str = name.as_ref();
            if ty.starts_with("TS")
                && !matches!(ty, "TSAsExpression" | "TSSatisfiesExpression" | "TSNonNullExpression" | "TSInstantiationExpression" | "TSTypeAssertion")
            {
                return true;
            }
            cur = self.parent(p);
        }
        false
    }

    /// `referredToElsewhere(binding)`.
    fn referred_to_elsewhere(&self, sym: Option<SymbolId>) -> bool {
        let Some(sym) = sym else { return false };
        self.sem.scoping().get_resolved_references(sym).any(|r| {
            let id = r.node_id();
            !self.is_element_name(id) && !self.renders_nothing(id)
        })
    }
}

fn placeholder_note(href: &str, name: Option<&str>) -> String {
    if href == "#" {
        return match name {
            None => "placeholder link: replace `#` with a real href".into(),
            Some(n) => format!("placeholder link: replace `#` in {n} with a real href"),
        };
    }
    match name {
        None => "placeholder link: give it a real href".into(),
        Some(n) => format!("placeholder link: give {n} a real href"),
    }
}

fn is_component_wrapper(callee: &Expression) -> bool {
    let name = match callee {
        Expression::Identifier(i) => Some(i.name.as_str()),
        Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
        _ => None,
    };
    matches!(name, Some("memo") | Some("forwardRef"))
}

fn wrapped_function<'a>(node: Option<&'a Expression<'a>>) -> Option<&'a Expression<'a>> {
    let node = node?;
    match node {
        Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_) => Some(node),
        Expression::CallExpression(c) if is_component_wrapper(&c.callee) => wrapped_function(c.arguments.first().and_then(|a| a.as_expression())),
        Expression::TSAsExpression(x) => wrapped_function(Some(&x.expression)),
        Expression::TSSatisfiesExpression(x) => wrapped_function(Some(&x.expression)),
        _ => None,
    }
}

fn is_root_render(call: &CallExpression) -> bool {
    match &call.callee {
        Expression::StaticMemberExpression(m) => m.property.name == "render" || m.property.name == "hydrate",
        Expression::Identifier(i) => i.name == "hydrateRoot",
        _ => false,
    }
}

fn is_import_meta_glob(callee: &Expression) -> bool {
    let Expression::StaticMemberExpression(m) = callee else { return false };
    matches!(&m.object, Expression::ImportMeta(_)) && (m.property.name == "glob" || m.property.name == "globEager")
}

fn parse<'a>(alloc: &'a Allocator, source: &'a str, jsx: bool) -> oxc::parser::ParserReturn<'a> {
    let st = if jsx { SourceType::tsx() } else { SourceType::ts() };
    Parser::new(alloc, source, st).with_options(ParseOptions { preserve_parens: false, ..ParseOptions::default() }).parse()
}

/// Babel's `loc.start`: the 1-based line and the 0-based UTF-16 column.
pub(crate) fn line_column(source: &str, offset: usize) -> (usize, usize) {
    let mut line = 1;
    let mut line_start = 0;
    let mut chars = source[..offset].char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '\r' => {
                if let Some((_, '\n')) = chars.peek() {
                    let (j, _) = chars.next().unwrap();
                    line_start = j + 1;
                } else {
                    line_start = i + 1;
                }
                line += 1;
            }
            '\n' | '\u{2028}' | '\u{2029}' => {
                line += 1;
                line_start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    (line, source[line_start..offset].encode_utf16().count())
}

/// `routesByHash(source, {jsx})`.
pub fn routes_by_hash(source: &str, jsx: bool) -> bool {
    let quick = crate::doctor_re!(r"\b(?:HashRouter|createHashRouter|createHashHistory|useHashLocation)\b|hashchange");
    if quick.find(source).is_none() {
        return false;
    }
    let alloc = Allocator::default();
    let ret = parse(&alloc, source, jsx);
    if ret.fatal_error {
        return true;
    }
    let mut namespaces: Vec<String> = Vec::new();
    for stmt in &ret.program.body {
        let Statement::ImportDeclaration(d) = stmt else { continue };
        for s in d.specifiers.iter().flatten() {
            match s {
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(n) => namespaces.push(n.local.name.to_string()),
                ImportDeclarationSpecifier::ImportSpecifier(n) => {
                    if HASH_ROUTERS.contains(&module_export_name(&n.imported).as_str()) {
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    use oxc_ast_visit::{walk, Visit};
    struct V<'n> {
        namespaces: &'n [String],
        found: bool,
    }
    impl<'a, 'n> Visit<'a> for V<'n> {
        fn visit_static_member_expression(&mut self, it: &StaticMemberExpression<'a>) {
            if let Expression::Identifier(o) = &it.object {
                if self.namespaces.iter().any(|n| n == o.name.as_str()) && HASH_ROUTERS.contains(&it.property.name.as_str()) {
                    self.found = true;
                }
            }
            walk::walk_static_member_expression(self, it);
        }
        fn visit_jsx_member_expression(&mut self, it: &JSXMemberExpression<'a>) {
            if let JSXMemberExpressionObject::IdentifierReference(o) = &it.object {
                if self.namespaces.iter().any(|n| n == o.name.as_str()) && HASH_ROUTERS.contains(&it.property.name.as_str()) {
                    self.found = true;
                }
            }
            walk::walk_jsx_member_expression(self, it);
        }
        fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
            let name = match &it.callee {
                Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
                Expression::Identifier(i) => Some(i.name.as_str()),
                _ => None,
            };
            if name == Some("addEventListener") && written(it.arguments.first().and_then(|a| a.as_expression())).as_deref() == Some("hashchange") {
                self.found = true;
            }
            walk::walk_call_expression(self, it);
        }
        fn visit_assignment_expression(&mut self, it: &AssignmentExpression<'a>) {
            match &it.left {
                AssignmentTarget::StaticMemberExpression(m) if m.property.name == "onhashchange" => self.found = true,
                AssignmentTarget::AssignmentTargetIdentifier(i) if i.name == "onhashchange" => self.found = true,
                _ => {}
            }
            walk::walk_assignment_expression(self, it);
        }
    }
    let mut v = V { namespaces: &namespaces, found: false };
    v.visit_program(&ret.program);
    v.found
}

/// A glob pattern for files that hold no component.
fn not_a_module(text: &str) -> bool {
    crate::doctor_re!(r"\.(?:json|css|scss|sass|less|svg|png|jpe?g|gif|webp|avif|txt|ya?ml|md)$").find(text).is_some()
}

fn relative_load_prefix(prefix: &str) -> bool {
    prefix.is_empty() || prefix.starts_with('/') || prefix.starts_with("./") || prefix.starts_with("../")
}

/// `scanButtonActions(source, options)`: None when the module does not parse.
pub fn scan_button_actions(source: &str, opts: &ScanOptions) -> Option<ModuleScan> {
    let alloc = Allocator::default();
    let ret = parse(&alloc, source, opts.jsx);
    if ret.fatal_error || !ret.diagnostics.is_empty() {
        return None;
    }
    let program = alloc.alloc(ret.program);
    let semantic = SemanticBuilder::new().with_build_nodes(true).build(program).semantic;
    let scan = Scan { sem: &semantic, source, opts };
    let may_be_own = |s: &str| scan.own_module(s) || !(opts.known_package)(s);
    let mut buttons: Vec<ButtonUse> = Vec::new();
    let mut uses: Vec<ComponentUse> = Vec::new();
    let mut exports: indexmap::IndexMap<String, Vec<String>> = indexmap::IndexMap::new();
    let mut reexports: Vec<String> = Vec::new();
    let mut loads: Vec<String> = Vec::new();
    let add_load = |loads: &mut Vec<String>, f: String| {
        if !loads.contains(&f) {
            loads.push(f);
        }
    };
    let blocked = |names: Vec<String>, module: Option<String>| ComponentUse { local: None, names, module, placement: Placement::Blocked };

    let load_from = |e: Option<&Expression>, uses: &mut Vec<ComponentUse>, loads: &mut Vec<String>| {
        if let Some(w) = written(e) {
            if may_be_own(&w) {
                uses.push(ComponentUse { local: None, names: vec![], module: (opts.stem_of)(&w), placement: Placement::Blocked });
            }
            return;
        }
        let Some(src) = e else { return };
        let mut start = src;
        while let Expression::BinaryExpression(b) = start {
            if b.operator != BinaryOperator::Addition {
                break;
            }
            start = &b.left;
        }
        if !std::ptr::eq(start, src) {
            if let Some(prefix) = written(Some(start)) {
                if prefix.is_empty() || relative_load_prefix(&prefix) {
                    add_load(loads, load_folder(&prefix));
                } else if may_be_own(&prefix) {
                    add_load(loads, "*".into());
                }
                return;
            }
        }
        if let Expression::TemplateLiteral(t) = src {
            let prefix = t.quasis.first().and_then(|q| q.value.cooked).map(|c| c.display().to_string()).unwrap_or_default();
            if relative_load_prefix(&prefix) {
                add_load(loads, load_folder(&prefix));
            } else if may_be_own(&prefix) {
                add_load(loads, "*".into());
            }
            return;
        }
        add_load(loads, "./".into());
    };

    let pass_on = |at: NodeId, local: &str, exported: &str, uses: &mut Vec<ComponentUse>, reexports: &mut Vec<String>| {
        let Some(imported) = scan.import_of(scan.binding(at, local)) else { return };
        if imported.type_only || !may_be_own(&imported.source) {
            return;
        }
        let from_stem = (opts.stem_of)(&imported.source);
        if imported.imported == "*" || imported.imported == "default" {
            uses.push(ComponentUse { local: None, names: from_stem.clone().into_iter().collect(), module: from_stem, placement: Placement::Blocked });
        } else if exported == imported.imported {
            if let Some(s) = from_stem {
                if !reexports.contains(&s) {
                    reexports.push(s);
                }
            }
        } else {
            uses.push(blocked(vec![imported.imported], None));
        }
    };
    let export_as = |exports: &mut indexmap::IndexMap<String, Vec<String>>, local: &str, name: &str| {
        let names = exports.entry(local.to_string()).or_default();
        if !names.iter().any(|n| n == name) {
            names.push(name.to_string());
        }
    };

    for node in semantic.nodes().iter() {
        let at = node.id();
        match node.kind() {
            AstKind::JSXElement(el) => {
                let target = scan.referent(el);
                if let Referent::Package { source: src, name } = &target {
                    if is_core(src) && BUTTONS.contains(&name.as_str()) {
                        let Some(note) = scan.missing_action(el) else { continue };
                        let (line, column) = line_column(source, el.span.start as usize);
                        buttons.push(ButtonUse {
                            line,
                            column: column + 1,
                            component: name.clone(),
                            label: scan.label_of(el),
                            note,
                            placement: scan.placement_of(at),
                        });
                        continue;
                    }
                }
                match target {
                    Referent::Local(name) => uses.push(ComponentUse {
                        local: Some(name.clone()),
                        names: vec![name],
                        module: None,
                        placement: scan.placement_of(at),
                    }),
                    Referent::Own(names) => uses.push(ComponentUse { local: None, names, module: None, placement: scan.placement_of(at) }),
                    Referent::Other(names) if names.first().map(|n| n.starts_with(|c: char| c.is_ascii_uppercase())).unwrap_or(false) => {
                        uses.push(ComponentUse { local: None, names, module: None, placement: scan.placement_of(at) })
                    }
                    _ => {}
                }
            }
            AstKind::ImportDeclaration(d) => {
                let from = d.source.value.display().to_string();
                if d.import_kind.is_type() {
                    continue;
                }
                let own = scan.own_module(&from);
                let unresolved = !own && !(opts.known_package)(&from);
                if !unresolved && !own {
                    continue;
                }
                for s in d.specifiers.iter().flatten() {
                    let (local, type_only) = match s {
                        ImportDeclarationSpecifier::ImportSpecifier(x) => (x.local.name.to_string(), x.import_kind.is_type()),
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(x) => (x.local.name.to_string(), false),
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(x) => (x.local.name.to_string(), false),
                    };
                    if type_only {
                        continue;
                    }
                    let sym = scan.binding(at, &local);
                    if !unresolved && !scan.referred_to_elsewhere(sym) {
                        continue;
                    }
                    let imported = scan.import_of(sym).map(|i| i.imported).unwrap_or_else(|| "*".into());
                    let from_stem = (opts.stem_of)(&from);
                    uses.push(if imported == "*" {
                        blocked(vec![], from_stem)
                    } else if imported == "default" {
                        blocked(std::iter::once(local).chain(from_stem).collect(), None)
                    } else {
                        blocked(vec![imported], None)
                    });
                }
            }
            AstKind::CallExpression(call) => {
                let first = call.arguments.first().and_then(|a| a.as_expression());
                match &call.callee {
                    Expression::Identifier(i) if i.name == "require" && scan.binding(at, "require").is_none() => {
                        load_from(first, &mut uses, &mut loads);
                    }
                    callee if is_import_meta_glob(callee) => {
                        let patterns: Vec<Option<&Expression>> = match first {
                            Some(Expression::ArrayExpression(arr)) => arr.elements.iter().map(|e| e.as_expression()).collect(),
                            other => vec![other],
                        };
                        for p in patterns {
                            match written(p) {
                                None => add_load(&mut loads, "./".into()),
                                Some(text) => {
                                    if !text.starts_with('!') && !not_a_module(&text) {
                                        let cut = text.find(['*', '?', '{', '[']).unwrap_or(text.len());
                                        add_load(&mut loads, load_folder(&text[..cut]));
                                    }
                                }
                            }
                        }
                    }
                    Expression::StaticMemberExpression(m)
                        if matches!(&m.object, Expression::Identifier(o) if o.name == "require") && m.property.name == "context" =>
                    {
                        match written(first) {
                            None => add_load(&mut loads, "./".into()),
                            Some(folder) => add_load(&mut loads, load_folder(&if folder.ends_with('/') { folder } else { format!("{folder}/") })),
                        }
                    }
                    _ => {}
                }
            }
            AstKind::ImportExpression(imp) => load_from(Some(&imp.source), &mut uses, &mut loads),
            AstKind::TSImportEqualsDeclaration(d) => {
                if let TSModuleReference::ExternalModuleReference(r) = &d.module_reference {
                    let w = r.expression.value.display().to_string();
                    if may_be_own(&w) {
                        uses.push(blocked(vec![], (opts.stem_of)(&w)));
                    }
                }
            }
            AstKind::ExportAllDeclaration(d) => {
                let from = d.source.value.display().to_string();
                if !may_be_own(&from) {
                    continue;
                }
                let from_stem = (opts.stem_of)(&from);
                if d.exported.is_some() {
                    uses.push(blocked(vec![], from_stem));
                } else if let Some(s) = from_stem {
                    if !reexports.contains(&s) {
                        reexports.push(s);
                    }
                }
            }
            AstKind::ExportDefaultDeclaration(d) => {
                let mut aliases = vec!["default".to_string()];
                aliases.extend(opts.stem.clone());
                let local = match &d.declaration {
                    ExportDefaultDeclarationKind::FunctionDeclaration(f) => Some(f.id.as_ref().map(|i| i.name.to_string()).unwrap_or_else(|| "default".into())),
                    ExportDefaultDeclarationKind::Identifier(i) => {
                        pass_on(at, &i.name, "default", &mut uses, &mut reexports);
                        Some(i.name.to_string())
                    }
                    other => other.as_expression().and_then(|e| wrapped_function(Some(e))).map(|_| "default".to_string()),
                };
                let Some(local) = local else { continue };
                export_as(&mut exports, &local, &local);
                for a in &aliases {
                    export_as(&mut exports, &local, a);
                }
            }
            AstKind::ExportFromDeclaration(d) => {
                let from = d.source.value.display().to_string();
                if !may_be_own(&from) {
                    continue;
                }
                let from_stem = (opts.stem_of)(&from);
                if let Some(s) = &from_stem {
                    if !reexports.contains(s) {
                        reexports.push(s.clone());
                    }
                }
                for s in &d.specifiers {
                    let local = module_export_name(&s.local);
                    let exported = module_export_name(&s.exported);
                    if local == "default" {
                        uses.push(blocked(from_stem.clone().into_iter().collect(), from_stem.clone()));
                    } else if exported != local {
                        uses.push(blocked(vec![local], None));
                    }
                }
            }
            AstKind::ExportDeclaration(d) => match &d.declaration {
                Declaration::FunctionDeclaration(f) => {
                    if let Some(id) = &f.id {
                        export_as(&mut exports, &id.name, &id.name);
                    }
                }
                Declaration::VariableDeclaration(v) => {
                    for each in &v.declarations {
                        if let BindingPattern::BindingIdentifier(id) = &each.id {
                            export_as(&mut exports, &id.name, &id.name);
                        }
                    }
                }
                _ => {}
            },
            AstKind::ExportNamedDeclaration(d) => {
                for s in &d.specifiers {
                    let ModuleExportName::IdentifierReference(local) = &s.local else { continue };
                    let exported = module_export_name(&s.exported);
                    pass_on(at, &local.name, &exported, &mut uses, &mut reexports);
                    export_as(&mut exports, &local.name, &exported);
                    if exported == "default" {
                        if let Some(stem) = &opts.stem {
                            export_as(&mut exports, &local.name, stem);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // A component in any scope that the module refers to other than by
    // rendering it may be rendered anywhere.
    for sym in semantic.scoping().symbol_ids() {
        if scan.is_component_declaration(sym) && scan.referred_to_elsewhere(Some(sym)) {
            let name = semantic.scoping().symbol_name(sym).to_string();
            uses.push(ComponentUse { local: Some(name.clone()), names: vec![name], module: None, placement: Placement::Blocked });
        }
    }
    let _ = Map::new();
    let _: Option<Span> = None;
    Some(ModuleScan { buttons, uses, exports, stem: opts.stem.clone(), reexports, loads })
}

/// One button that does nothing when pressed.
#[derive(Debug, Clone)]
pub struct Finding {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub component: String,
    pub label: Option<String>,
    pub note: Option<String>,
}

/// `buttonsWithoutAction({files, scan, modulesNaming, complete, loaded})`.
pub fn buttons_without_action(
    files: &[String],
    scan: &dyn Fn(&str) -> Option<std::rc::Rc<ModuleScan>>,
    modules_naming: &dyn Fn(&[String]) -> Vec<String>,
    complete: bool,
    loaded: &dyn Fn(&str) -> bool,
) -> Vec<Finding> {
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    struct St<'f> {
        known: RefCell<HashMap<String, bool>>,
        visiting: RefCell<HashSet<String>>,
        scan: &'f dyn Fn(&str) -> Option<std::rc::Rc<ModuleScan>>,
        modules_naming: &'f dyn Fn(&[String]) -> Vec<String>,
        complete: bool,
        loaded: &'f dyn Fn(&str) -> bool,
    }
    impl<'f> St<'f> {
        fn passed_on_by(&self, stem: &str) -> (Vec<String>, Vec<String>) {
            let mut found = vec![stem.to_string()];
            let mut barrels = Vec::new();
            let mut queue = std::collections::VecDeque::from([stem.to_string()]);
            while let Some(next) = queue.pop_front() {
                for other in (self.modules_naming)(&[next.clone()]) {
                    if let Some(b) = (self.scan)(&other) {
                        if let Some(bs) = &b.stem {
                            if b.reexports.contains(&next) && !found.contains(bs) {
                                found.push(bs.clone());
                                barrels.push(other.clone());
                                queue.push_back(bs.clone());
                            }
                        }
                    }
                }
            }
            (found, barrels)
        }
        fn clear(&self, file: &str, component: &str) -> bool {
            let key = format!("{file}\0{component}");
            if let Some(m) = self.known.borrow().get(&key) {
                return *m;
            }
            if self.visiting.borrow().contains(&key) {
                return false;
            }
            self.visiting.borrow_mut().insert(key.clone());
            let own = (self.scan)(file);
            let names: Vec<String> = own.as_ref().and_then(|o| o.exports.get(component).cloned()).unwrap_or_default();
            let shared: Vec<String> = names.iter().filter(|n| *n != "default").cloned().collect();
            let (module_names, barrels) = match own.as_ref().and_then(|o| o.stem.clone()) {
                Some(stem) if !names.is_empty() => self.passed_on_by(&stem),
                _ => (vec![], vec![]),
            };
            let mut places: Vec<(String, Placement)> = Vec::new();
            if (self.loaded)(file) || barrels.iter().any(|b| (self.loaded)(b)) {
                places.push((file.to_string(), Placement::Blocked));
            }
            for u in own.as_ref().map(|o| o.uses.as_slice()).unwrap_or(&[]) {
                let here = u.local.as_deref() == Some(component)
                    || (u.local.is_none() && u.names.iter().any(|n| n == component || names.contains(n)));
                let same = matches!(&u.placement, Placement::Component(c) if c == component);
                if here && !same {
                    places.push((file.to_string(), u.placement.clone()));
                }
            }
            let mut look_for: Vec<String> = Vec::new();
            for n in shared.iter().chain(module_names.iter()) {
                if !look_for.contains(n) {
                    look_for.push(n.clone());
                }
            }
            if !look_for.is_empty() {
                for other in (self.modules_naming)(&look_for) {
                    if other == file {
                        continue;
                    }
                    let Some(read) = (self.scan)(&other) else {
                        places.push((other.clone(), Placement::Blocked));
                        continue;
                    };
                    for u in &read.uses {
                        let by_name = u.local.is_none() && u.names.iter().any(|n| shared.contains(n));
                        let by_module = u.module.as_ref().map(|m| module_names.contains(m)).unwrap_or(false);
                        if by_name || by_module {
                            places.push((other.clone(), u.placement.clone()));
                        }
                    }
                }
            }
            let result = if places.is_empty() {
                self.complete && !names.is_empty()
            } else {
                places.iter().all(|(f, p)| self.placement_clear(f, p))
            };
            self.visiting.borrow_mut().remove(&key);
            self.known.borrow_mut().insert(key, result);
            result
        }
        fn placement_clear(&self, file: &str, p: &Placement) -> bool {
            match p {
                Placement::Root => true,
                Placement::Component(c) => self.clear(file, c),
                Placement::Blocked => false,
            }
        }
    }
    let st = St { known: RefCell::new(HashMap::new()), visiting: RefCell::new(HashSet::new()), scan, modules_naming, complete, loaded };
    let mut found = Vec::new();
    for file in files {
        let Some(s) = scan(file) else { continue };
        for b in &s.buttons {
            if st.placement_clear(file, &b.placement) {
                found.push(Finding {
                    file: file.clone(),
                    line: b.line,
                    column: b.column,
                    component: b.component.clone(),
                    label: b.label.clone(),
                    note: b.note.clone(),
                });
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_button_with_no_action() {
        let src = "import {Button} from '@astryxdesign/core';\n\nexport default function App() {\n  return <Button label=\"Hi\" />;\n}\n";
        let own = |s: &str| s.starts_with('.');
        let known = |_: &str| true;
        let stem_of = |s: &str| specifier_stem(s);
        let opts = ScanOptions { is_own_code: &own, stem: Some("App".into()), hash_routing: false, known_package: &known, jsx: true, stem_of: &stem_of };
        let scan = scan_button_actions(src, &opts).expect("parses");
        assert_eq!(scan.buttons.len(), 1, "{scan:?}");
        assert_eq!(scan.buttons[0].line, 4);
        assert_eq!(scan.buttons[0].placement, Placement::Component("App".into()));
        assert_eq!(scan.exports.get("App").cloned(), Some(vec!["App".to_string(), "default".to_string()]));
    }
}

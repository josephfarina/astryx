//! The part of StyleX's Babel plugin that runs when a module's styles are
//! compiled (`Program.exit`): each `stylex.props()` call whose styles are
//! known at build time becomes the props object it gives (in a JSX spread,
//! the attributes themselves), and the namespaces of a module's style
//! variables that nothing reads any more are removed
//! (`transformStylexProps`, `styleVarsToKeep`).

use oxc::ast::ast::{Argument, ArrayExpressionElement, Expression, JSXAttributeItem, Program, Statement};
use oxc::ast_visit::{walk, Visit};
use oxc::span::GetSpan;
use std::collections::HashMap;

/// A compiled namespace as the plugin remembers it (`styleMap`): each key
/// and its classes (`None` for a null value).
pub type Namespace = Vec<(String, Option<String>)>;

/// A style variable: its compiled namespaces, by name.
pub struct StyleVar {
    pub namespaces: Vec<(String, Namespace)>,
}

/// Which of a variable's namespaces something reads: one by name, or every
/// one; and which null keys stay (`true`: every one).
#[derive(Clone, Debug)]
pub struct Keep {
    pub var: String,
    pub namespace: Option<String>,
    pub nulls: Option<Vec<String>>,
}

/// What the pass decided.
pub struct PropsResult {
    pub edits: Vec<(u32, u32, String)>,
    pub keep: Vec<Keep>,
}

enum Resolved {
    Null,
    Style(Namespace),
}

enum Arg {
    One(Option<Namespace>),
    Cond { test: String, primary: Option<Namespace>, fallback: Option<Namespace> },
}

struct Pass<'s> {
    skip: &'s [(u32, u32)],
    /// Constant style objects by name (a `createTheme` result).
    objects: &'s HashMap<String, Namespace>,
    marker_names: &'s [String],
    /// The `sx` attributes compiled as props calls, whose values are read there.
    sx_done: Vec<u32>,
    source: &'s str,
    ns: &'s [String],
    props_names: &'s [String],
    vars: &'s HashMap<String, StyleVar>,
    edits: Vec<(u32, u32, String)>,
    keep: Vec<Keep>,
}

fn quote(s: &str) -> String {
    crate::json::stringify(&crate::json::Value::String(s.to_string()), 0)
}

/// `styleq` over namespaces, in order: the class name the runtime gives.
fn class_name(values: &[Option<Namespace>]) -> String {
    let mut defined: Vec<String> = vec![];
    let mut class_name = String::new();
    for style in values.iter().rev() {
        let Some(style) = style else { continue };
        let mut chunk = String::new();
        for (prop, value) in style {
            if !defined.contains(prop) {
                defined.push(prop.clone());
                if let Some(v) = value {
                    if chunk.is_empty() {
                        chunk = v.clone();
                    } else {
                        chunk = format!("{chunk} {v}");
                    }
                }
            }
        }
        if !chunk.is_empty() {
            class_name = if class_name.is_empty() { chunk } else { format!("{chunk} {class_name}") };
        }
    }
    class_name
}

/// `convertObjectToAST(props(values))` as source text.
fn props_object(values: &[Option<Namespace>]) -> (String, Option<String>) {
    let class = class_name(values);
    if class.is_empty() {
        ("{}".into(), None)
    } else {
        (format!("{{ className: {} }}", quote(&class)), Some(class))
    }
}

impl<'s> Pass<'s> {
    fn text(&self, e: &impl GetSpan) -> String {
        let sp = e.span();
        self.source[sp.start as usize..sp.end as usize].to_string()
    }

    fn is_props_call(&self, c: &oxc::ast::ast::CallExpression) -> bool {
        match &c.callee {
            Expression::Identifier(id) => self.props_names.iter().any(|n| n == id.name.as_str()),
            Expression::StaticMemberExpression(m) => {
                m.property.name == "props" && matches!(&m.object, Expression::Identifier(o) if self.ns.iter().any(|n| n == o.name.as_str()))
            }
            _ => false,
        }
    }

    /// A member that names a namespace of a style variable: the variable
    /// and the namespace (`None`: not a name known at build time).
    fn style_member<'e>(&self, e: &'e Expression) -> Option<(String, Option<String>)> {
        match e {
            Expression::StaticMemberExpression(m) => match &m.object {
                Expression::Identifier(o) if self.vars.contains_key(o.name.as_str()) => Some((o.name.to_string(), Some(m.property.name.to_string()))),
                _ => None,
            },
            Expression::ComputedMemberExpression(m) => match &m.object {
                Expression::Identifier(o) if self.vars.contains_key(o.name.as_str()) => {
                    let key = match &m.expression {
                        Expression::StringLiteral(s) => Some(s.value.as_str().unwrap_or("").to_string()),
                        Expression::NumericLiteral(n) => Some(crate::json::js_number_to_string(n.value)),
                        _ => None,
                    };
                    Some((o.name.to_string(), key))
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn namespace(&self, var: &str, name: &str) -> Option<&Namespace> {
        self.vars.get(var)?.namespaces.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    fn is_marker_call(&self, c: &oxc::ast::ast::CallExpression) -> bool {
        c.arguments.is_empty()
            && match &c.callee {
                Expression::Identifier(id) => self.marker_names.iter().any(|n| n == id.name.as_str()),
                Expression::StaticMemberExpression(m) => m.property.name == "defaultMarker" && matches!(&m.object, Expression::Identifier(o) if self.ns.iter().any(|n| n == o.name.as_str())),
                _ => false,
            }
    }

    /// `parseNullableStyle`.
    fn parse_nullable(&self, e: &Expression) -> Option<Resolved> {
        match e {
            Expression::NullLiteral(_) => return Some(Resolved::Null),
            Expression::Identifier(id) if id.name == "undefined" => return Some(Resolved::Null),
            // `defaultMarker()` compiles to its marker object before props.
            Expression::CallExpression(c) if self.is_marker_call(c) => {
                let marker = format!("{}-default-marker", super::CLASS_NAME_PREFIX);
                return Some(Resolved::Style(vec![(marker.clone(), Some(marker))]));
            }
            Expression::CallExpression(_) => return None,
            Expression::Identifier(id) => {
                return self.objects.get(id.name.as_str()).map(|ns| Resolved::Style(ns.clone()));
            }
            Expression::ObjectExpression(o) => return static_style_object(o).map(Resolved::Style),
            _ => {}
        }
        if let Some((var, Some(name))) = self.style_member(e) {
            if let Some(ns) = self.namespace(&var, &name) {
                return Some(Resolved::Style(ns.clone()));
            }
        }
        None
    }

    fn resolve_args(&self, args: Vec<&Expression>) -> Option<Vec<Arg>> {
        let mut out = vec![];
        let mut conditional = 0;
        for a in args {
            let a = strip_parens(a);
            match a {
                Expression::ObjectExpression(_)
                | Expression::Identifier(_)
                | Expression::StaticMemberExpression(_)
                | Expression::ComputedMemberExpression(_)
                | Expression::PrivateFieldExpression(_)
                | Expression::CallExpression(_)
                | Expression::NullLiteral(_) => match self.parse_nullable(a) {
                    Some(Resolved::Null) => out.push(Arg::One(None)),
                    Some(Resolved::Style(ns)) => out.push(Arg::One(Some(ns))),
                    None => return None,
                },
                Expression::ConditionalExpression(c) => {
                    let p = self.parse_nullable(strip_parens(&c.consequent))?;
                    let f = self.parse_nullable(strip_parens(&c.alternate))?;
                    let one = |r: Resolved| match r {
                        Resolved::Null => None,
                        Resolved::Style(ns) => Some(ns),
                    };
                    out.push(Arg::Cond { test: self.text(&c.test), primary: one(p), fallback: one(f) });
                    conditional += 1;
                }
                Expression::LogicalExpression(l) => {
                    if l.operator.as_str() != "&&" {
                        return None;
                    }
                    if self.parse_nullable(strip_parens(&l.left)).is_some() {
                        return None;
                    }
                    let r = self.parse_nullable(strip_parens(&l.right))?;
                    let primary = match r {
                        Resolved::Null => None,
                        Resolved::Style(ns) => Some(ns),
                    };
                    out.push(Arg::Cond { test: self.text(&l.left), primary, fallback: None });
                    conditional += 1;
                }
                _ => return None,
            }
            if conditional > 4 {
                return None;
            }
        }
        Some(out)
    }

    /// `makeStringExpression(values, props)` as source text, and the class
    /// name when it is a plain object.
    fn string_expression(args: &[Arg]) -> (String, Option<Option<String>>) {
        let conditions: Vec<&String> = args.iter().filter_map(|a| if let Arg::Cond { test, .. } = a { Some(test) } else { None }).collect();
        if conditions.is_empty() {
            let values: Vec<Option<Namespace>> = args.iter().map(|a| if let Arg::One(v) = a { v.clone() } else { None }).collect();
            let (text, class) = props_object(&values);
            return (text, Some(class));
        }
        let n = conditions.len();
        let mut entries = vec![];
        for i in 0..(1usize << n) {
            let permutation: Vec<bool> = (0..n).map(|j| i & (1 << j) != 0).collect();
            let mut k = 0;
            let values: Vec<Option<Namespace>> = args
                .iter()
                .map(|a| match a {
                    Arg::One(v) => v.clone(),
                    Arg::Cond { primary, fallback, .. } => {
                        let pick = if permutation[k] { primary.clone() } else { fallback.clone() };
                        k += 1;
                        pick
                    }
                })
                .collect();
            let key = permutation.iter().fold(0usize, |acc, b| (acc << 1) | usize::from(*b));
            entries.push(format!("{key}: {}", props_object(&values).0));
        }
        let index = conditions
            .iter()
            .enumerate()
            .map(|(i, c)| format!("!!({c}) << {}", n - i - 1))
            .collect::<Vec<_>>()
            .join(" | ");
        (format!("{{ {} }}[{index}]", entries.join(", ")), None)
    }

    /// The namespaces a call that stays reads, as the plugin keeps them.
    fn keep_members(&mut self, args: &[&Expression], bail_at: Option<usize>) {
        let mut non_null: Option<Vec<String>> = Some(vec![]);
        for (index, a) in args.iter().enumerate() {
            let mut members: Vec<&Expression> = vec![];
            collect_members(a, &mut members);
            for m in members {
                let style = self.style_member(m);
                let style_non_null: Option<Vec<String>>;
                if bail_at.map_or(false, |b| index > b) {
                    non_null = None;
                }
                if non_null.is_none() {
                    style_non_null = None;
                } else {
                    let value = style.as_ref().and_then(|(v, n)| n.as_ref().and_then(|n| self.namespace(v, n)));
                    match value {
                        None => {
                            non_null = None;
                            style_non_null = None;
                        }
                        Some(ns) => {
                            style_non_null = non_null.clone();
                            if let Some(list) = &mut non_null {
                                list.extend(ns.iter().filter(|(_, v)| v.is_some()).map(|(k, _)| k.clone()));
                            }
                        }
                    }
                }
                if let Some((var, name)) = style {
                    self.keep.push(Keep { var, namespace: name, nulls: style_non_null });
                }
            }
        }
    }

    fn props_call(&mut self, c: &oxc::ast::ast::CallExpression, spread: Option<oxc::span::Span>) {
        let mut args: Vec<&Expression> = vec![];
        let mut whole: Vec<&Expression> = vec![];
        for a in &c.arguments {
            let Some(e) = a.as_expression() else { return self.keep_spread(c) };
            whole.push(e);
            if let Expression::ArrayExpression(arr) = e {
                for el in &arr.elements {
                    match el {
                        ArrayExpressionElement::SpreadElement(_) | ArrayExpressionElement::Elision(_) => return self.keep_spread(c),
                        _ => {
                            if let Some(x) = el.as_expression() {
                                args.push(x);
                            }
                        }
                    }
                }
            } else {
                args.push(e);
            }
        }
        match self.resolve_args(args.clone()) {
            Some(resolved) => {
                let (text, class) = Self::string_expression(&resolved);
                if let (Some(span), Some(Some(class))) = (spread, &class) {
                    self.edits.push((span.start, span.end, format!("className={}", quote(class))));
                    return;
                }
                let sp = c.span;
                self.edits.push((sp.start, sp.end, text));
            }
            None => {
                let bail_at = self.first_bail(&args);
                self.keep_members(&whole, bail_at);
            }
        }
    }

    /// Where the arguments first stop being known (`bailOutIndex`).
    fn first_bail(&self, args: &[&Expression]) -> Option<usize> {
        for (i, a) in args.iter().enumerate() {
            if self.resolve_args(vec![a]).is_none() {
                return Some(i);
            }
        }
        None
    }

    fn keep_spread(&mut self, c: &oxc::ast::ast::CallExpression) {
        let whole: Vec<&Expression> = c.arguments.iter().filter_map(|a| a.as_expression()).collect();
        self.keep_members(&whole, Some(0));
    }
}

/// A style object written as a literal of static values, as `evaluate`
/// reads it: string or null values, and `$$css`.
fn static_style_object(o: &oxc::ast::ast::ObjectExpression) -> Option<Namespace> {
    use oxc::ast::ast::{ObjectPropertyKind, PropertyKey};
    let mut out: Namespace = vec![];
    for p in &o.properties {
        let ObjectPropertyKind::ObjectProperty(p) = p else { return None };
        if p.computed {
            return None;
        }
        let key = match &p.key {
            PropertyKey::StaticIdentifier(i) => i.name.to_string(),
            PropertyKey::StringLiteral(s) => s.value.as_str()?.to_string(),
            _ => return None,
        };
        if key == "$$css" {
            continue;
        }
        match &p.value {
            Expression::StringLiteral(s) => out.push((key, Some(s.value.as_str()?.to_string()))),
            Expression::NullLiteral(_) => out.push((key, None)),
            _ => return None,
        }
    }
    Some(out)
}

fn strip_parens<'a, 'b>(e: &'b Expression<'a>) -> &'b Expression<'a> {
    let mut e = e;
    while let Expression::ParenthesizedExpression(p) = e {
        e = &p.expression;
    }
    e
}

/// Every member expression in an argument, in traversal order (the argument
/// itself first when it is one).
fn collect_members<'a, 'b>(e: &'b Expression<'a>, out: &mut Vec<&'b Expression<'a>>) {
    struct V<'a, 'b> {
        out: Vec<*const Expression<'a>>,
        _b: std::marker::PhantomData<&'b ()>,
    }
    impl<'a, 'b> Visit<'a> for V<'a, 'b> {
        fn visit_expression(&mut self, e: &Expression<'a>) {
            if matches!(e, Expression::StaticMemberExpression(_) | Expression::ComputedMemberExpression(_)) {
                self.out.push(e as *const Expression<'a>);
            }
            walk::walk_expression(self, e);
        }
    }
    let mut v = V { out: vec![], _b: std::marker::PhantomData };
    v.visit_expression(e);
    // SAFETY: each pointer is to a node inside `e`, which outlives `out`.
    out.extend(v.out.into_iter().map(|p| unsafe { &*p }));
}

impl<'a, 's> Visit<'a> for Pass<'s> {
    fn visit_jsx_opening_element(&mut self, el: &oxc::ast::ast::JSXOpeningElement<'a>) {
        // `sx={...}` on an HTML element is `{...stylex.props(...)}`
        // (`sxPropName`), compiled as that call.
        let lower = match &el.name {
            oxc::ast::ast::JSXElementName::Identifier(i) => i.name.starts_with(|c: char| c.is_ascii_lowercase()),
            _ => false,
        };
        if lower {
            for attr in &el.attributes {
                let JSXAttributeItem::Attribute(a) = attr else { continue };
                let oxc::ast::ast::JSXAttributeName::Identifier(n) = &a.name else { continue };
                if n.name != "sx" {
                    continue;
                }
                let Some(oxc::ast::ast::JSXAttributeValue::ExpressionContainer(c)) = &a.value else { continue };
                let Some(value) = c.expression.as_expression() else { continue };
                let Some(ns) = self.ns.first() else { break };
                self.sx_done.push(a.span.start);
                let args: Vec<&Expression> = match strip_parens(value) {
                    Expression::ArrayExpression(arr) => arr.elements.iter().filter_map(|e| e.as_expression()).collect(),
                    other => vec![other],
                };
                match self.resolve_args(args.clone()) {
                    Some(resolved) => {
                        let (text, class) = Self::string_expression(&resolved);
                        match class {
                            Some(Some(class)) => self.edits.push((a.span.start, a.span.end, format!("className={}", quote(&class)))),
                            _ => self.edits.push((a.span.start, a.span.end, format!("{{...{text}}}"))),
                        }
                    }
                    None => {
                        self.edits.push((a.span.start, a.span.end, format!("{{...{ns}.props({})}}", self.text(value))));
                        let bail_at = self.first_bail(&args);
                        self.keep_members(&[value], bail_at);
                    }
                }
                break;
            }
        }
        walk::walk_jsx_opening_element(self, el);
    }
    fn visit_jsx_attribute_item(&mut self, item: &JSXAttributeItem<'a>) {
        if let JSXAttributeItem::Attribute(a) = item {
            if self.sx_done.contains(&a.span.start) {
                return;
            }
        }
        if let JSXAttributeItem::SpreadAttribute(s) = item {
            if let Expression::CallExpression(c) = strip_parens(&s.argument) {
                if self.is_props_call(c) {
                    self.props_call(c, Some(s.span));
                    return;
                }
            }
        }
        walk::walk_jsx_attribute_item(self, item);
    }
    fn visit_call_expression(&mut self, c: &oxc::ast::ast::CallExpression<'a>) {
        if self.is_props_call(c) {
            self.props_call(c, None);
            return;
        }
        walk::walk_call_expression(self, c);
    }
    fn visit_expression(&mut self, e: &Expression<'a>) {
        let sp = e.span();
        if self.skip.iter().any(|(a, b)| *a == sp.start && *b == sp.end) {
            return;
        }
        if let Some((var, name)) = self.style_member(e) {
            self.keep.push(Keep { var, namespace: name, nulls: None });
            // The member's own object is the variable; its key may still
            // read other values.
            if let Expression::ComputedMemberExpression(m) = e {
                self.visit_expression(&m.expression);
            }
            return;
        }
        if let Expression::Identifier(id) = e {
            if self.vars.contains_key(id.name.as_str()) {
                self.keep.push(Keep { var: id.name.to_string(), namespace: None, nulls: None });
            }
        }
        walk::walk_expression(self, e);
    }
}

/// Run the pass over a module whose `create` calls `skip` names (their
/// spans: what they hold is compiled, so nothing in them is read).
#[allow(clippy::too_many_arguments)]
pub fn run(program: &Program, source: &str, ns: &[String], props_names: &[String], vars: &HashMap<String, StyleVar>, skip: &[(u32, u32)], objects: &HashMap<String, Namespace>, marker_names: &[String]) -> PropsResult {
    let mut pass = Pass { skip, objects, marker_names, sx_done: vec![], source, ns, props_names, vars, edits: vec![], keep: vec![] };
    pass.visit_program(program);
    let _ = Argument::NullLiteral;
    PropsResult { edits: pass.edits, keep: pass.keep }
}

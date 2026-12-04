//! The source, parsed by oxc, as the tree @babel/parser makes of it: oxc's
//! ESTree (TS-ESTree) view, turned into Babel's node types, fields and
//! spans, with the parentheses Babel records and the comments it collects.

use super::ast::{Ast, CommentData, Extra, Id, Loc, Pos, V};
use serde_json::Value;
use std::rc::Rc;

/// Line starts of the source, for Babel's lines and UTF-16 columns.
pub struct Lines<'s> {
    src: &'s str,
    starts: Vec<usize>,
}

impl<'s> Lines<'s> {
    pub fn new(src: &'s str) -> Self {
        let mut starts = vec![0];
        let b = src.as_bytes();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'\r' => {
                    if b.get(i + 1) == Some(&b'\n') {
                        i += 1;
                    }
                    starts.push(i + 1);
                }
                b'\n' => starts.push(i + 1),
                0xE2 if b.get(i + 1) == Some(&0x80) && matches!(b.get(i + 2), Some(0xA8) | Some(0xA9)) => {
                    i += 2;
                    starts.push(i + 1);
                }
                _ => {}
            }
            i += 1;
        }
        Lines { src, starts }
    }

    pub fn pos(&self, offset: usize) -> Pos {
        let line = match self.starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let start = self.starts[line];
        let column = self.src.get(start..offset.min(self.src.len())).map_or(0, |s| s.encode_utf16().count());
        Pos { line: line as u32 + 1, column: column as u32 }
    }
}

pub struct Converter<'s> {
    pub ast: Ast,
    lines: Lines<'s>,
    src: &'s str,
    /// The spans of parenthesized expressions: (inner start, inner end).
    parens: Vec<(u32, u32, u32, u32)>,
    /// Paren spans of nodes: id → (open, close end).
    pub paren_spans: std::collections::HashMap<Id, (u32, u32)>,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(String::from)
}

fn b(v: &Value, k: &str) -> bool {
    v.get(k).and_then(|x| x.as_bool()).unwrap_or(false)
}

fn is_null(v: Option<&Value>) -> bool {
    v.map_or(true, |x| x.is_null())
}

/// The parse of one source: its Babel-shaped tree, the program node and the
/// source's comments.
pub struct Parsed {
    pub ast: Ast,
    pub program: Id,
    pub paren_spans: std::collections::HashMap<Id, (u32, u32)>,
    /// Each import specifier's local (by start offset): whether value code
    /// reads it (a reference outside a type).
    pub value_used: std::collections::HashMap<u32, bool>,
}

/// Parse `src` as `file` (its extension says TypeScript and JSX).
pub fn parse(src: &str, file: &str, ts: bool, jsx: bool) -> Result<Parsed, String> {
    use oxc_ast_visit::Visit;
    let alloc = oxc_allocator::Allocator::default();
    let st = if ts { oxc_span::SourceType::ts() } else { oxc_span::SourceType::mjs() }.with_jsx(jsx).with_module(true);
    let ret = oxc_parser::Parser::new(&alloc, src, st).parse();
    if let Some(d) = ret.diagnostics.first() {
        return Err(format!("{file}: {}", d.message));
    }
    struct Parens(Vec<(u32, u32, u32, u32)>);
    impl<'a> Visit<'a> for Parens {
        fn visit_parenthesized_expression(&mut self, p: &oxc_ast::ast::ParenthesizedExpression<'a>) {
            use oxc_span::GetSpan;
            let inner = p.expression.span();
            self.0.push((inner.start, inner.end, p.span.start, p.span.end));
            oxc_ast_visit::walk::walk_parenthesized_expression(self, p);
        }
    }
    let mut parens = Parens(Vec::new());
    parens.visit_program(&ret.program);
    let semantic = oxc::semantic::SemanticBuilder::new().build(&ret.program).semantic;
    let scoping = semantic.scoping();
    let mut value_used = std::collections::HashMap::new();
    for st in &ret.program.body {
        let oxc_ast::ast::Statement::ImportDeclaration(d) = st else { continue };
        for sp in d.specifiers.iter().flatten() {
            use oxc_ast::ast::ImportDeclarationSpecifier as S;
            let local = match sp {
                S::ImportSpecifier(x) => &x.local,
                S::ImportDefaultSpecifier(x) => &x.local,
                S::ImportNamespaceSpecifier(x) => &x.local,
            };
            let Some(sym) = local.symbol_id.get() else { continue };
            let used = scoping.get_resolved_references(sym).any(|r| r.flags().is_value() && !r.flags().is_value_as_type());
            value_used.insert(local.span.start, used);
        }
    }
    let json: Value = serde_json::from_str(&ret.program.to_estree_json(true, false)).map_err(|e| e.to_string())?;
    let mut c = Converter { ast: Ast::default(), lines: Lines::new(src), src, parens: parens.0, paren_spans: Default::default() };
    for (i, cm) in ret.program.comments.iter().enumerate() {
        let (start, end) = (cm.span.start as usize, cm.span.end as usize);
        let block = !matches!(cm.kind, oxc_ast::ast::CommentKind::Line);
        let text = &src[start..end];
        let value = if block { &text[2..text.len() - 2] } else { &text[2..] };
        c.ast.comments.push(Rc::new(CommentData {
            id: i,
            start: start as u32,
            end: end as u32,
            block,
            value: value.to_string(),
            loc: Some(Loc { start: c.lines.pos(start), end: c.lines.pos(end) }),
        }));
    }
    let program = c.program(&json);
    Ok(Parsed { ast: c.ast, program, paren_spans: c.paren_spans, value_used })
}

impl Converter<'_> {
    fn span_of(&self, v: &Value) -> (u32, u32) {
        (v.get("start").and_then(|x| x.as_u64()).unwrap_or(0) as u32, v.get("end").and_then(|x| x.as_u64()).unwrap_or(0) as u32)
    }

    fn at(&mut self, id: Id, start: u32, end: u32) -> Id {
        let loc = Loc { start: self.lines.pos(start as usize), end: self.lines.pos(end as usize) };
        let n = &mut self.ast.nodes[id];
        n.start = Some(start);
        n.end = Some(end);
        n.loc = Some(loc);
        // Babel marks the expression a parenthesis holds.
        if let Some(p) = self.parens.iter().filter(|p| p.0 == start && p.1 == end).map(|p| (p.2, p.3)).min_by_key(|p| p.0) {
            self.ast.nodes[id].extra.parenthesized = true;
            self.paren_spans.insert(id, p);
        }
        id
    }

    fn mk(&mut self, ty: &'static str, v: &Value, fields: Vec<(&'static str, V)>) -> Id {
        let (start, end) = self.span_of(v);
        let id = self.ast.add(ty, fields);
        self.at(id, start, end)
    }

    fn n(&mut self, v: Option<&Value>) -> V {
        match v {
            Some(x) if !x.is_null() => match self.node(x) {
                Some(id) => V::N(id),
                None => V::Null,
            },
            _ => V::Null,
        }
    }

    fn l(&mut self, v: Option<&Value>) -> V {
        let items = v.and_then(|x| x.as_array()).cloned().unwrap_or_default();
        V::L(items.iter().map(|x| if x.is_null() { None } else { self.node(x) }).collect())
    }

    fn opaque(&mut self, v: &Value) -> Id {
        let ty: &'static str = Box::leak(s(v, "type").unwrap_or_default().into_boxed_str());
        self.mk(ty, v, vec![])
    }

    fn program(&mut self, v: &Value) -> Id {
        let body = v.get("body").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let (directives, rest) = split_directives(&body);
        let dirs: Vec<Option<Id>> = directives.iter().map(|d| Some(self.directive(d))).collect();
        let stmts: Vec<Option<Id>> = rest.iter().map(|x| self.node(x)).collect();
        let id = self.ast.add("Program", vec![("directives", V::L(dirs)), ("body", V::L(stmts)), ("sourceType", V::S("module".into()))]);
        self.at(id, 0, self.src.len() as u32)
    }

    fn directive(&mut self, v: &Value) -> Id {
        let lit = v.get("expression").cloned().unwrap_or_default();
        let raw = s(&lit, "raw").unwrap_or_default();
        let value = raw.get(1..raw.len().saturating_sub(1)).unwrap_or("").to_string();
        let dl = self.mk("DirectiveLiteral", &lit, vec![("value", V::S(value))]);
        self.ast.nodes[dl].extra.raw = Some(raw);
        self.mk("Directive", v, vec![("value", V::N(dl))])
    }

    fn block(&mut self, v: &Value) -> Id {
        let body = v.get("body").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let (directives, rest) = split_directives(&body);
        let dirs: Vec<Option<Id>> = directives.iter().map(|d| Some(self.directive(d))).collect();
        let stmts: Vec<Option<Id>> = rest.iter().map(|x| self.node(x)).collect();
        self.mk("BlockStatement", v, vec![("directives", V::L(dirs)), ("body", V::L(stmts))])
    }

    /// A function's own fields, Babel's way.
    fn function_fields(&mut self, f: &Value) -> Vec<(&'static str, V)> {
        let body = match f.get("body") {
            Some(bd) if !bd.is_null() => {
                if s(bd, "type").as_deref() == Some("BlockStatement") {
                    V::N(self.block(bd))
                } else {
                    self.n(Some(bd))
                }
            }
            _ => V::Null,
        };
        vec![
            ("typeParameters", self.n(f.get("typeParameters"))),
            ("params", self.l(f.get("params"))),
            ("returnType", self.n(f.get("returnType"))),
            ("body", body),
            ("generator", V::B(b(f, "generator"))),
            ("async", V::B(b(f, "async"))),
        ]
    }

    fn template_element(&mut self, v: &Value) -> Id {
        let (start, end) = self.span_of(v);
        let tail = b(v, "tail");
        let value = v.get("value").cloned().unwrap_or_default();
        let id = self.ast.add(
            "TemplateElement",
            vec![("raw", V::S(s(&value, "raw").unwrap_or_default())), ("cooked", match value.get("cooked").and_then(|c| c.as_str()) { Some(c) => V::S(c.to_string()), None => V::Null }), ("tail", V::B(tail))],
        );
        self.at(id, start + 1, end - if tail { 1 } else { 2 })
    }

    fn literal(&mut self, v: &Value) -> Id {
        let raw = s(v, "raw");
        let value = v.get("value");
        let id = if let Some(re) = v.get("regex").filter(|r| !r.is_null()) {
            self.mk("RegExpLiteral", v, vec![("pattern", V::S(s(re, "pattern").unwrap_or_default())), ("flags", V::S(s(re, "flags").unwrap_or_default()))])
        } else if let Some(bi) = v.get("bigint").filter(|r| !r.is_null()) {
            self.mk("BigIntLiteral", v, vec![("value", V::S(bi.as_str().unwrap_or_default().to_string()))])
        } else {
            match value {
                Some(Value::String(st)) => self.mk("StringLiteral", v, vec![("value", V::S(st.clone()))]),
                Some(Value::Bool(bv)) => self.mk("BooleanLiteral", v, vec![("value", V::B(*bv))]),
                Some(Value::Number(nm)) => self.mk("NumericLiteral", v, vec![("value", V::F(nm.as_f64().unwrap_or(0.0)))]),
                _ => {
                    if raw.as_deref() == Some("null") {
                        self.mk("NullLiteral", v, vec![])
                    } else {
                        // A number JSON cannot hold (Infinity): its raw text.
                        let f = raw.as_deref().and_then(|r| r.replace('_', "").parse::<f64>().ok()).unwrap_or(f64::INFINITY);
                        self.mk("NumericLiteral", v, vec![("value", V::F(f))])
                    }
                }
            }
        };
        if !matches!(self.ast.ty(id), "NullLiteral" | "BooleanLiteral" | "RegExpLiteral") {
            self.ast.nodes[id].extra = Extra { raw, parenthesized: self.ast.nodes[id].extra.parenthesized };
        }
        id
    }

    /// Babel's Optional* types for the members and calls of an optional chain.
    fn chain(&mut self, v: &Value) -> Option<Id> {
        fn optional_below(v: &Value) -> bool {
            if b(v, "optional") {
                return true;
            }
            match s(v, "type").as_deref() {
                Some("MemberExpression") => v.get("object").map_or(false, optional_below),
                Some("CallExpression") => v.get("callee").map_or(false, optional_below),
                Some("TSNonNullExpression") => v.get("expression").map_or(false, optional_below),
                _ => false,
            }
        }
        match s(v, "type").as_deref() {
            Some("MemberExpression") if optional_below(v) => {
                let object = self.chain(v.get("object")?).map(V::N).unwrap_or(V::Null);
                let property = self.n(v.get("property"));
                Some(self.mk("OptionalMemberExpression", v, vec![("object", object), ("property", property), ("computed", V::B(b(v, "computed"))), ("optional", V::B(b(v, "optional")))]))
            }
            Some("CallExpression") if optional_below(v) => {
                let callee = self.chain(v.get("callee")?).map(V::N).unwrap_or(V::Null);
                let arguments = self.l(v.get("arguments"));
                let ta = self.n(v.get("typeArguments"));
                Some(self.mk("OptionalCallExpression", v, vec![("callee", callee), ("arguments", arguments), ("typeArguments", ta), ("optional", V::B(b(v, "optional")))]))
            }
            Some("TSNonNullExpression") => {
                let e = self.chain(v.get("expression")?).map(V::N).unwrap_or(V::Null);
                Some(self.mk("TSNonNullExpression", v, vec![("expression", e)]))
            }
            _ => self.node(v),
        }
    }

    fn property(&mut self, v: &Value, pattern: bool) -> Id {
        let kind = s(v, "kind").unwrap_or_else(|| "init".into());
        let key = self.n(v.get("key"));
        let computed = b(v, "computed");
        if !pattern && (b(v, "method") || kind == "get" || kind == "set") {
            let f = v.get("value").cloned().unwrap_or_default();
            let mut fields = vec![("key", key)];
            fields.extend(self.function_fields(&f));
            fields.push(("kind", V::S(if kind == "init" { "method".into() } else { kind })));
            fields.push(("computed", V::B(computed)));
            fields.push(("method", V::B(true)));
            return self.mk("ObjectMethod", v, fields);
        }
        let value = self.n(v.get("value"));
        self.mk("ObjectProperty", v, vec![("key", key), ("value", value), ("computed", V::B(computed)), ("shorthand", V::B(b(v, "shorthand")))])
    }

    fn class(&mut self, v: &Value, ty: &'static str) -> Id {
        let id = self.n(v.get("id"));
        let tp = self.n(v.get("typeParameters"));
        let sup = self.n(v.get("superClass"));
        let stp = self.n(v.get("superTypeArguments"));
        let imp = self.l(v.get("implements"));
        let bodyv = v.get("body").cloned().unwrap_or_default();
        let members = bodyv.get("body").and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let mut items = Vec::new();
        for m in &members {
            items.push(Some(self.class_member(m)));
        }
        let body = self.mk("ClassBody", &bodyv, vec![("body", V::L(items))]);
        let decorators = self.l(v.get("decorators"));
        self.mk(
            ty,
            v,
            vec![
                ("decorators", decorators),
                ("id", id),
                ("typeParameters", tp),
                ("superClass", sup),
                ("superTypeParameters", stp),
                ("implements", imp),
                ("body", V::N(body)),
                ("abstract", V::B(b(v, "abstract"))),
                ("declare", V::B(b(v, "declare"))),
            ],
        )
    }

    fn class_member(&mut self, m: &Value) -> Id {
        let ty = s(m, "type").unwrap_or_default();
        let private = m.get("key").and_then(|k| k.get("type")).and_then(|t| t.as_str()) == Some("PrivateIdentifier");
        let common = |c: &mut Self| {
            vec![
                ("static", V::B(b(m, "static"))),
                ("computed", V::B(b(m, "computed"))),
                ("accessibility", match s(m, "accessibility") { Some(a) => V::S(a), None => V::Null }),
                ("abstract", V::B(ty.starts_with("TSAbstract"))),
                ("override", V::B(b(m, "override"))),
                ("optional", V::B(b(m, "optional"))),
                ("decorators", c.l(m.get("decorators"))),
            ]
        };
        match ty.as_str() {
            "MethodDefinition" | "TSAbstractMethodDefinition" => {
                let key = self.n(m.get("key"));
                let f = m.get("value").cloned().unwrap_or_default();
                let mut fields = vec![("key", key)];
                fields.extend(self.function_fields(&f));
                fields.push(("kind", V::S(s(m, "kind").unwrap_or_else(|| "method".into()))));
                fields.extend(common(self));
                let declare = is_null(f.get("body"));
                let t = if declare { "TSDeclareMethod" } else if private { "ClassPrivateMethod" } else { "ClassMethod" };
                self.mk(t, m, fields)
            }
            "PropertyDefinition" | "TSAbstractPropertyDefinition" | "AccessorProperty" | "TSAbstractAccessorProperty" => {
                let key = self.n(m.get("key"));
                let ta = self.n(m.get("typeAnnotation"));
                let value = self.n(m.get("value"));
                let mut fields = vec![("key", key), ("typeAnnotation", ta), ("value", value)];
                fields.extend(common(self));
                fields.push(("declare", V::B(b(m, "declare"))));
                fields.push(("definite", V::B(b(m, "definite"))));
                fields.push(("readonly", V::B(b(m, "readonly"))));
                let t = if ty.contains("Accessor") { "ClassAccessorProperty" } else if private { "ClassPrivateProperty" } else { "ClassProperty" };
                self.mk(t, m, fields)
            }
            "StaticBlock" => {
                let body = self.l(m.get("body"));
                self.mk("StaticBlock", m, vec![("body", body)])
            }
            _ => self.opaque(m),
        }
    }

    pub fn node(&mut self, v: &Value) -> Option<Id> {
        let ty = s(v, "type")?;
        let id = match ty.as_str() {
            "Identifier" => {
                let ta = self.n(v.get("typeAnnotation"));
                self.mk("Identifier", v, vec![("name", V::S(s(v, "name").unwrap_or_default())), ("typeAnnotation", ta), ("optional", V::B(b(v, "optional")))])
            }
            "PrivateIdentifier" => {
                let (start, end) = self.span_of(v);
                let inner = self.ast.add("Identifier", vec![("name", V::S(s(v, "name").unwrap_or_default()))]);
                self.at(inner, start + 1, end);
                self.mk("PrivateName", v, vec![("id", V::N(inner))])
            }
            "Literal" => self.literal(v),
            "ThisExpression" => self.mk("ThisExpression", v, vec![]),
            "Super" => self.mk("Super", v, vec![]),
            "TemplateLiteral" => {
                let quasis: Vec<Option<Id>> = v.get("quasis").and_then(|x| x.as_array()).cloned().unwrap_or_default().iter().map(|q| Some(self.template_element(q))).collect();
                let exprs = self.l(v.get("expressions"));
                self.mk("TemplateLiteral", v, vec![("quasis", V::L(quasis)), ("expressions", exprs)])
            }
            "TaggedTemplateExpression" => {
                let tag = self.n(v.get("tag"));
                let tp = self.n(v.get("typeArguments"));
                let quasi = self.n(v.get("quasi"));
                self.mk("TaggedTemplateExpression", v, vec![("tag", tag), ("typeParameters", tp), ("quasi", quasi)])
            }
            "ArrayExpression" => {
                let el = self.l(v.get("elements"));
                self.mk("ArrayExpression", v, vec![("elements", el)])
            }
            "ObjectExpression" => {
                let props: Vec<Option<Id>> = v.get("properties").and_then(|x| x.as_array()).cloned().unwrap_or_default().iter().map(|p| if s(p, "type").as_deref() == Some("Property") { Some(self.property(p, false)) } else { self.node(p) }).collect();
                self.mk("ObjectExpression", v, vec![("properties", V::L(props))])
            }
            "ObjectPattern" => {
                let props: Vec<Option<Id>> = v.get("properties").and_then(|x| x.as_array()).cloned().unwrap_or_default().iter().map(|p| if s(p, "type").as_deref() == Some("Property") { Some(self.property(p, true)) } else { self.node(p) }).collect();
                let ta = self.n(v.get("typeAnnotation"));
                self.mk("ObjectPattern", v, vec![("properties", V::L(props)), ("typeAnnotation", ta)])
            }
            "ArrayPattern" => {
                let el = self.l(v.get("elements"));
                let ta = self.n(v.get("typeAnnotation"));
                self.mk("ArrayPattern", v, vec![("elements", el), ("typeAnnotation", ta)])
            }
            "AssignmentPattern" => {
                let left = self.n(v.get("left"));
                let right = self.n(v.get("right"));
                self.mk("AssignmentPattern", v, vec![("left", left), ("right", right)])
            }
            "RestElement" => {
                let arg = self.n(v.get("argument"));
                let ta = self.n(v.get("typeAnnotation"));
                self.mk("RestElement", v, vec![("argument", arg), ("typeAnnotation", ta)])
            }
            "SpreadElement" => {
                let arg = self.n(v.get("argument"));
                self.mk("SpreadElement", v, vec![("argument", arg)])
            }
            "FunctionDeclaration" | "FunctionExpression" | "TSDeclareFunction" => {
                let idv = self.n(v.get("id"));
                let mut fields = vec![("id", idv)];
                fields.extend(self.function_fields(v));
                fields.push(("declare", V::B(b(v, "declare"))));
                let t = match ty.as_str() {
                    "FunctionExpression" => "FunctionExpression",
                    _ if is_null(v.get("body")) => "TSDeclareFunction",
                    _ => "FunctionDeclaration",
                };
                self.mk(t, v, fields)
            }
            "ArrowFunctionExpression" => {
                let mut fields = self.function_fields(v);
                fields.push(("expression", V::B(b(v, "expression"))));
                self.mk("ArrowFunctionExpression", v, fields)
            }
            "ClassDeclaration" => self.class(v, "ClassDeclaration"),
            "ClassExpression" => self.class(v, "ClassExpression"),
            "UnaryExpression" | "UpdateExpression" => {
                let t = if ty == "UnaryExpression" { "UnaryExpression" } else { "UpdateExpression" };
                let arg = self.n(v.get("argument"));
                self.mk(t, v, vec![("argument", arg), ("operator", V::S(s(v, "operator").unwrap_or_default())), ("prefix", V::B(b(v, "prefix")))])
            }
            "BinaryExpression" | "LogicalExpression" | "AssignmentExpression" => {
                let t = match ty.as_str() {
                    "BinaryExpression" => "BinaryExpression",
                    "LogicalExpression" => "LogicalExpression",
                    _ => "AssignmentExpression",
                };
                let left = self.n(v.get("left"));
                let right = self.n(v.get("right"));
                self.mk(t, v, vec![("left", left), ("right", right), ("operator", V::S(s(v, "operator").unwrap_or_default()))])
            }
            "ConditionalExpression" => {
                let t = self.n(v.get("test"));
                let c = self.n(v.get("consequent"));
                let a = self.n(v.get("alternate"));
                self.mk("ConditionalExpression", v, vec![("test", t), ("consequent", c), ("alternate", a)])
            }
            "CallExpression" | "NewExpression" => {
                let t = if ty == "CallExpression" { "CallExpression" } else { "NewExpression" };
                let callee = self.n(v.get("callee"));
                let ta = self.n(v.get("typeArguments"));
                let args = self.l(v.get("arguments"));
                self.mk(t, v, vec![("callee", callee), ("typeParameters", ta), ("arguments", args)])
            }
            "ImportExpression" => {
                let (start, _) = self.span_of(v);
                let imp = self.ast.add("Import", vec![]);
                self.at(imp, start, start + 6);
                let mut args = vec![];
                if let V::N(n) = self.n(v.get("source")) {
                    args.push(Some(n));
                }
                if let V::N(n) = self.n(v.get("options")) {
                    args.push(Some(n));
                }
                self.mk("CallExpression", v, vec![("callee", V::N(imp)), ("typeParameters", V::Null), ("arguments", V::L(args))])
            }
            "MemberExpression" => {
                let object = self.n(v.get("object"));
                let property = self.n(v.get("property"));
                self.mk("MemberExpression", v, vec![("object", object), ("property", property), ("computed", V::B(b(v, "computed")))])
            }
            "ParenthesizedExpression" => {
                let inner = v.get("expression")?;
                let id = self.node(inner)?;
                let (start, end) = self.span_of(v);
                self.ast.nodes[id].extra.parenthesized = true;
                self.paren_spans.entry(id).or_insert((start, end));
                return Some(id);
            }
            "ChainExpression" => {
                let inner = v.get("expression")?;
                let id = self.chain(inner)?;
                return Some(id);
            }
            "SequenceExpression" => {
                let e = self.l(v.get("expressions"));
                self.mk("SequenceExpression", v, vec![("expressions", e)])
            }
            "AwaitExpression" => {
                let a = self.n(v.get("argument"));
                self.mk("AwaitExpression", v, vec![("argument", a)])
            }
            "YieldExpression" => {
                let a = self.n(v.get("argument"));
                self.mk("YieldExpression", v, vec![("argument", a), ("delegate", V::B(b(v, "delegate")))])
            }
            "MetaProperty" => {
                let m = self.n(v.get("meta"));
                let p = self.n(v.get("property"));
                self.mk("MetaProperty", v, vec![("meta", m), ("property", p)])
            }
            // Statements.
            "ExpressionStatement" => {
                let e = self.n(v.get("expression"));
                self.mk("ExpressionStatement", v, vec![("expression", e)])
            }
            "BlockStatement" => self.block(v),
            "EmptyStatement" => self.mk("EmptyStatement", v, vec![]),
            "DebuggerStatement" => self.mk("DebuggerStatement", v, vec![]),
            "ReturnStatement" | "ThrowStatement" => {
                let t = if ty == "ReturnStatement" { "ReturnStatement" } else { "ThrowStatement" };
                let a = self.n(v.get("argument"));
                self.mk(t, v, vec![("argument", a)])
            }
            "BreakStatement" | "ContinueStatement" => {
                let t = if ty == "BreakStatement" { "BreakStatement" } else { "ContinueStatement" };
                let l = self.n(v.get("label"));
                self.mk(t, v, vec![("label", l)])
            }
            "IfStatement" => {
                let t = self.n(v.get("test"));
                let c = self.n(v.get("consequent"));
                let a = self.n(v.get("alternate"));
                self.mk("IfStatement", v, vec![("test", t), ("consequent", c), ("alternate", a)])
            }
            "ForStatement" => {
                let i = self.n(v.get("init"));
                let t = self.n(v.get("test"));
                let u = self.n(v.get("update"));
                let bd = self.n(v.get("body"));
                self.mk("ForStatement", v, vec![("init", i), ("test", t), ("update", u), ("body", bd)])
            }
            "ForInStatement" | "ForOfStatement" => {
                let t = if ty == "ForInStatement" { "ForInStatement" } else { "ForOfStatement" };
                let l = self.n(v.get("left"));
                let r = self.n(v.get("right"));
                let bd = self.n(v.get("body"));
                self.mk(t, v, vec![("left", l), ("right", r), ("body", bd), ("await", V::B(b(v, "await")))])
            }
            "WhileStatement" => {
                let t = self.n(v.get("test"));
                let bd = self.n(v.get("body"));
                self.mk("WhileStatement", v, vec![("test", t), ("body", bd)])
            }
            "DoWhileStatement" => {
                let bd = self.n(v.get("body"));
                let t = self.n(v.get("test"));
                self.mk("DoWhileStatement", v, vec![("body", bd), ("test", t)])
            }
            "WithStatement" => {
                let o = self.n(v.get("object"));
                let bd = self.n(v.get("body"));
                self.mk("WithStatement", v, vec![("object", o), ("body", bd)])
            }
            "LabeledStatement" => {
                let l = self.n(v.get("label"));
                let bd = self.n(v.get("body"));
                self.mk("LabeledStatement", v, vec![("label", l), ("body", bd)])
            }
            "SwitchStatement" => {
                let d = self.n(v.get("discriminant"));
                let c = self.l(v.get("cases"));
                self.mk("SwitchStatement", v, vec![("discriminant", d), ("cases", c)])
            }
            "SwitchCase" => {
                let t = self.n(v.get("test"));
                let c = self.l(v.get("consequent"));
                self.mk("SwitchCase", v, vec![("test", t), ("consequent", c)])
            }
            "TryStatement" => {
                let bl = self.n(v.get("block"));
                let h = self.n(v.get("handler"));
                let f = self.n(v.get("finalizer"));
                self.mk("TryStatement", v, vec![("block", bl), ("handler", h), ("finalizer", f)])
            }
            "CatchClause" => {
                let p = self.n(v.get("param"));
                let bd = self.n(v.get("body"));
                self.mk("CatchClause", v, vec![("param", p), ("body", bd)])
            }
            "VariableDeclaration" => {
                let d = self.l(v.get("declarations"));
                self.mk("VariableDeclaration", v, vec![("declarations", d), ("kind", V::S(s(v, "kind").unwrap_or_default())), ("declare", V::B(b(v, "declare")))])
            }
            "VariableDeclarator" => {
                let i = self.n(v.get("id"));
                let init = self.n(v.get("init"));
                self.mk("VariableDeclarator", v, vec![("id", i), ("init", init), ("definite", V::B(b(v, "definite")))])
            }
            // Modules.
            "ImportDeclaration" => {
                let sp = self.l(v.get("specifiers"));
                let src = self.n(v.get("source"));
                let at = self.l(v.get("attributes"));
                let phase = match s(v, "phase") { Some(p) => V::S(p), None => V::Null };
                self.mk("ImportDeclaration", v, vec![("specifiers", sp), ("source", src), ("attributes", at), ("importKind", V::S(s(v, "importKind").unwrap_or_else(|| "value".into()))), ("phase", phase)])
            }
            "ImportSpecifier" => {
                let i = self.n(v.get("imported"));
                let l = self.n(v.get("local"));
                self.mk("ImportSpecifier", v, vec![("imported", i), ("local", l), ("importKind", V::S(s(v, "importKind").unwrap_or_else(|| "value".into())))])
            }
            "ImportDefaultSpecifier" | "ImportNamespaceSpecifier" => {
                let t = if ty == "ImportDefaultSpecifier" { "ImportDefaultSpecifier" } else { "ImportNamespaceSpecifier" };
                let l = self.n(v.get("local"));
                self.mk(t, v, vec![("local", l)])
            }
            "ImportAttribute" => {
                let k = self.n(v.get("key"));
                let val = self.n(v.get("value"));
                self.mk("ImportAttribute", v, vec![("key", k), ("value", val)])
            }
            "ExportNamedDeclaration" => {
                let d = self.n(v.get("declaration"));
                let sp = self.l(v.get("specifiers"));
                let src = self.n(v.get("source"));
                let at = self.l(v.get("attributes"));
                self.mk("ExportNamedDeclaration", v, vec![("declaration", d), ("specifiers", sp), ("source", src), ("attributes", at), ("exportKind", V::S(s(v, "exportKind").unwrap_or_else(|| "value".into())))])
            }
            "ExportSpecifier" => {
                let l = self.n(v.get("local"));
                let e = self.n(v.get("exported"));
                self.mk("ExportSpecifier", v, vec![("local", l), ("exported", e), ("exportKind", V::S(s(v, "exportKind").unwrap_or_else(|| "value".into())))])
            }
            "ExportDefaultDeclaration" => {
                let d = self.n(v.get("declaration"));
                self.mk("ExportDefaultDeclaration", v, vec![("declaration", d)])
            }
            "ExportAllDeclaration" => {
                let src = self.n(v.get("source"));
                let at = self.l(v.get("attributes"));
                let kind = V::S(s(v, "exportKind").unwrap_or_else(|| "value".into()));
                if let Some(ex) = v.get("exported").filter(|e| !e.is_null()) {
                    // `export * as ns from`: Babel's namespace specifier.
                    let (start, _) = self.span_of(v);
                    let exported = self.node(ex).map(V::N).unwrap_or(V::Null);
                    let (_, ex_end) = self.span_of(ex);
                    let spec = self.ast.add("ExportNamespaceSpecifier", vec![("exported", exported)]);
                    let star = self.src[start as usize..].find('*').map_or(start, |i| start + i as u32);
                    self.at(spec, star, ex_end);
                    self.mk("ExportNamedDeclaration", v, vec![("declaration", V::Null), ("specifiers", V::L(vec![Some(spec)])), ("source", src), ("attributes", at), ("exportKind", kind)])
                } else {
                    self.mk("ExportAllDeclaration", v, vec![("source", src), ("attributes", at), ("exportKind", kind)])
                }
            }
            // JSX.
            "JSXElement" => {
                let o = self.n(v.get("openingElement"));
                let c = self.l(v.get("children"));
                let cl = self.n(v.get("closingElement"));
                self.mk("JSXElement", v, vec![("openingElement", o), ("children", c), ("closingElement", cl)])
            }
            "JSXOpeningElement" => {
                let n = self.n(v.get("name"));
                let ta = self.n(v.get("typeArguments"));
                let at = self.l(v.get("attributes"));
                self.mk("JSXOpeningElement", v, vec![("name", n), ("typeParameters", ta), ("attributes", at), ("selfClosing", V::B(b(v, "selfClosing")))])
            }
            "JSXClosingElement" => {
                let n = self.n(v.get("name"));
                self.mk("JSXClosingElement", v, vec![("name", n)])
            }
            "JSXFragment" => {
                let o = self.n(v.get("openingFragment"));
                let c = self.l(v.get("children"));
                let cl = self.n(v.get("closingFragment"));
                self.mk("JSXFragment", v, vec![("openingFragment", o), ("children", c), ("closingFragment", cl)])
            }
            "JSXOpeningFragment" => self.mk("JSXOpeningFragment", v, vec![]),
            "JSXClosingFragment" => self.mk("JSXClosingFragment", v, vec![]),
            "JSXAttribute" => {
                let n = self.n(v.get("name"));
                let val = match v.get("value") {
                    Some(x) if s(x, "type").as_deref() == Some("Literal") => {
                        let raw = s(x, "raw").unwrap_or_default();
                        let inner = raw.get(1..raw.len().saturating_sub(1)).unwrap_or("");
                        let lit = self.mk("StringLiteral", x, vec![("value", V::S(super::jsx_entities::decode_attr(inner)))]);
                        self.ast.nodes[lit].extra.raw = Some(raw);
                        V::N(lit)
                    }
                    other => self.n(other),
                };
                self.mk("JSXAttribute", v, vec![("name", n), ("value", val)])
            }
            "JSXSpreadAttribute" => {
                let a = self.n(v.get("argument"));
                self.mk("JSXSpreadAttribute", v, vec![("argument", a)])
            }
            "JSXExpressionContainer" => {
                let e = self.n(v.get("expression"));
                self.mk("JSXExpressionContainer", v, vec![("expression", e)])
            }
            "JSXSpreadChild" => {
                let e = self.n(v.get("expression"));
                self.mk("JSXSpreadChild", v, vec![("expression", e)])
            }
            "JSXEmptyExpression" => self.mk("JSXEmptyExpression", v, vec![]),
            "JSXText" => {
                let raw = s(v, "raw").unwrap_or_default();
                let id = self.mk("JSXText", v, vec![("value", V::S(super::jsx_entities::decode(&raw)))]);
                self.ast.nodes[id].extra.raw = Some(raw);
                id
            }
            "JSXIdentifier" => self.mk("JSXIdentifier", v, vec![("name", V::S(s(v, "name").unwrap_or_default()))]),
            "JSXMemberExpression" => {
                let o = self.n(v.get("object"));
                let p = self.n(v.get("property"));
                self.mk("JSXMemberExpression", v, vec![("object", o), ("property", p)])
            }
            "JSXNamespacedName" => {
                let ns = self.n(v.get("namespace"));
                let n = self.n(v.get("name"));
                self.mk("JSXNamespacedName", v, vec![("namespace", ns), ("name", n)])
            }
            // TypeScript that holds JavaScript.
            "TSAsExpression" | "TSSatisfiesExpression" => {
                let t = if ty == "TSAsExpression" { "TSAsExpression" } else { "TSSatisfiesExpression" };
                let e = self.n(v.get("expression"));
                let ta = self.n(v.get("typeAnnotation"));
                self.mk(t, v, vec![("expression", e), ("typeAnnotation", ta)])
            }
            "TSTypeAssertion" => {
                let ta = self.n(v.get("typeAnnotation"));
                let e = self.n(v.get("expression"));
                self.mk("TSTypeAssertion", v, vec![("typeAnnotation", ta), ("expression", e)])
            }
            "TSNonNullExpression" => {
                let e = self.n(v.get("expression"));
                self.mk("TSNonNullExpression", v, vec![("expression", e)])
            }
            "TSInstantiationExpression" => {
                let e = self.n(v.get("expression"));
                let ta = self.n(v.get("typeArguments"));
                self.mk("TSInstantiationExpression", v, vec![("expression", e), ("typeParameters", ta)])
            }
            "TSParameterProperty" => {
                let p = self.n(v.get("parameter"));
                self.mk("TSParameterProperty", v, vec![("parameter", p), ("accessibility", match s(v, "accessibility") { Some(a) => V::S(a), None => V::Null }), ("readonly", V::B(b(v, "readonly")))])
            }
            "TSEnumDeclaration" => {
                let idv = self.n(v.get("id"));
                let members = v.get("body").and_then(|bd| bd.get("members")).cloned();
                let m = self.l(members.as_ref());
                self.mk("TSEnumDeclaration", v, vec![("id", idv), ("members", m), ("const", V::B(b(v, "const"))), ("declare", V::B(b(v, "declare")))])
            }
            "TSEnumMember" => {
                let idv = self.n(v.get("id"));
                let init = self.n(v.get("initializer"));
                self.mk("TSEnumMember", v, vec![("id", idv), ("initializer", init)])
            }
            "TSInterfaceDeclaration" | "TSTypeAliasDeclaration" => {
                let t = if ty == "TSInterfaceDeclaration" { "TSInterfaceDeclaration" } else { "TSTypeAliasDeclaration" };
                let idv = self.n(v.get("id"));
                self.mk(t, v, vec![("id", idv), ("declare", V::B(b(v, "declare")))])
            }
            "TSModuleDeclaration" => {
                let string_id = v.get("id").and_then(|i| i.get("type")).and_then(|t| t.as_str()) == Some("Literal");
                self.mk("TSModuleDeclaration", v, vec![("declare", V::B(b(v, "declare"))), ("stringId", V::B(string_id)), ("global", V::B(b(v, "global")))])
            }
            // Types and declarations that hold none: kept as their span.
            _ => self.opaque(v),
        };
        Some(id)
    }
}

/// The leading `"use strict"`-like statements, Babel's directives.
fn split_directives(body: &[Value]) -> (Vec<Value>, Vec<Value>) {
    let n = body.iter().take_while(|st| st.get("directive").map_or(false, |d| d.is_string())).count();
    (body[..n].to_vec(), body[n..].to_vec())
}

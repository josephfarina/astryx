//! The transform @babel/core runs here, in one traversal as Babel merges
//! plugin visitors: @babel/plugin-transform-typescript (types, type-only
//! imports and exports, class and function TypeScript parts),
//! @babel/plugin-transform-react-jsx with the automatic runtime, and theme
//! build's import rewrite; with @babel/traverse's removal (comments shared
//! with siblings, removal hooks) and replacement (comments inherited).

use super::ast::{Ast, CommentData, Id, V};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Where a node sits: its parent's field and, in a list, its index.
#[derive(Clone, Copy, Debug)]
struct Slot {
    parent: Id,
    key: &'static str,
    index: Option<usize>,
}

pub struct Transform<'r> {
    pub ast: Ast,
    /// Import specifier locals (by start offset) some value code reads.
    pub value_used: HashMap<u32, bool>,
    pub rewrite: &'r [(String, String)],
    program: Id,
    global_types: HashSet<String>,
    needs_explicit_esm: Option<bool>,
    jsx_imports: HashMap<&'static str, Id>,
    uids: HashSet<String>,
    names: HashSet<String>,
    import_source: String,
    /// Each enum's member values (`ENUMS`), by its name.
    enums: HashMap<String, Vec<(String, Option<EnumVal>)>>,
    /// The enum names each container has seen (`parentPath.getData(name)`).
    enum_seen: HashSet<(Id, String)>,
    pub error: Option<String>,
}

/// A constant enum member value.
#[derive(Clone, Debug)]
enum EnumVal {
    Num(f64),
    Str(String),
}

impl EnumVal {
    fn num(&self) -> f64 {
        match self {
            EnumVal::Num(n) => *n,
            EnumVal::Str(s) => {
                let t = s.trim();
                if t.is_empty() {
                    0.0
                } else {
                    t.parse::<f64>().unwrap_or(f64::NAN)
                }
            }
        }
    }
    fn text(&self) -> String {
        match self {
            EnumVal::Num(n) => crate::json::js_number_to_string(*n),
            EnumVal::Str(s) => s.clone(),
        }
    }
}

fn to_int32(n: f64) -> i32 {
    if !n.is_finite() {
        return 0;
    }
    let m = n.trunc().rem_euclid(4294967296.0);
    (if m >= 2147483648.0 { m - 4294967296.0 } else { m }) as i32
}

const JSX_PRAGMA: &str = "React";

fn is_valid_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else { return false };
    let reserved = matches!(
        name,
        "break" | "case" | "catch" | "continue" | "debugger" | "default" | "do" | "else" | "finally" | "for" | "function" | "if" | "return" | "switch"
            | "throw" | "try" | "var" | "const" | "while" | "with" | "new" | "this" | "super" | "class" | "extends" | "export" | "import" | "null"
            | "true" | "false" | "in" | "instanceof" | "typeof" | "void" | "delete"
    );
    !reserved && (first.is_alphabetic() || first == '_' || first == '$') && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

impl<'r> Transform<'r> {
    pub fn new(ast: Ast, program: Id, value_used: HashMap<u32, bool>, rewrite: &'r [(String, String)]) -> Self {
        let mut names = HashSet::new();
        for n in &ast.nodes {
            if n.ty == "Identifier" {
                if let Some((_, V::S(name))) = n.fields.iter().find(|(k, _)| *k == "name") {
                    names.insert(name.clone());
                }
            }
        }
        Transform {
            ast,
            value_used,
            rewrite,
            program,
            global_types: HashSet::new(),
            needs_explicit_esm: None,
            jsx_imports: HashMap::new(),
            uids: HashSet::new(),
            names,
            import_source: "react".into(),
            enums: HashMap::new(),
            enum_seen: HashSet::new(),
            error: None,
        }
    }

    fn fail(&mut self, what: &str) {
        if self.error.is_none() {
            self.error = Some(format!("not cloned yet: compiling {what}"));
        }
    }

    // --- Paths (@babel/traverse) ---

    fn at(&self, slot: Slot) -> Option<Id> {
        match slot.index {
            Some(i) => self.ast.list(slot.parent, slot.key).get(i).copied().flatten(),
            None => self.ast.get(slot.parent, slot.key),
        }
    }

    fn put(&mut self, slot: Slot, node: Option<Id>) {
        match slot.index {
            Some(i) => {
                let mut l = self.ast.list(slot.parent, slot.key);
                l[i] = node;
                self.ast.set(slot.parent, slot.key, V::L(l));
            }
            None => self.ast.set(slot.parent, slot.key, node.map_or(V::Null, V::N)),
        }
    }

    /// `path.replaceWith(replacement)`.
    fn replace(&mut self, slot: Slot, replacement: Id) {
        if let Some(old) = self.at(slot) {
            if old == replacement {
                return;
            }
            self.ast.inherits_comments(replacement, old);
            self.ast.remove_comments(old);
        }
        self.put(slot, Some(replacement));
    }

    /// `path.remove()`, with the removal hooks and the comments shared with
    /// siblings. `stack` holds the slots of the node's ancestors.
    fn remove(&mut self, slot: Slot, stack: &[Slot]) {
        let pty = self.ast.ty(slot.parent);
        let parent_slot = stack.last().copied();
        let remove_parent = (slot.key == "test" && matches!(pty, "WhileStatement" | "DoWhileStatement" | "SwitchCase"))
            || (slot.key == "declaration" && matches!(pty, "ExportNamedDeclaration" | "ExportDefaultDeclaration" | "ExportAllDeclaration"))
            || (slot.key == "body" && pty == "LabeledStatement")
            || (slot.key == "declarations" && pty == "VariableDeclaration" && self.ast.list(slot.parent, "declarations").len() == 1)
            || (slot.key == "expression" && pty == "ExpressionStatement");
        if remove_parent {
            if let Some(ps) = parent_slot {
                self.remove(ps, &stack[..stack.len() - 1]);
                return;
            }
        }
        let Some(node) = self.at(slot) else { return };
        if let Some(i) = slot.index {
            // shareCommentsWithSiblings
            let list = self.ast.list(slot.parent, slot.key);
            let prev = if i > 0 { list[i - 1] } else { None };
            let next = list.get(i + 1).copied().flatten();
            let leading = self.ast.nodes[node].leading.clone();
            let trailing = self.ast.nodes[node].trailing.clone();
            if leading.is_some() || trailing.is_some() {
                let without = |list: &Option<Vec<super::ast::Comment>>, remove: &Option<Vec<super::ast::Comment>>| -> Vec<super::ast::Comment> {
                    let list = list.clone().unwrap_or_default();
                    match remove {
                        Some(r) if !r.is_empty() => list.into_iter().filter(|c| !r.iter().any(|x| Rc::ptr_eq(x, c))).collect(),
                        _ => list,
                    }
                };
                if let Some(p) = prev {
                    if leading.is_some() {
                        let add = without(&leading, &self.ast.nodes[p].trailing);
                        self.ast.add_comments(p, false, add);
                    }
                    if let (Some(t), None) = (&trailing, next) {
                        self.ast.add_comments(p, false, t.clone());
                    }
                }
                if let Some(nx) = next {
                    if trailing.is_some() {
                        let add = without(&trailing, &self.ast.nodes[nx].leading);
                        self.ast.add_comments(nx, true, add);
                    }
                    if let (Some(l), None) = (&leading, prev) {
                        self.ast.add_comments(nx, true, l.clone());
                    }
                }
            }
            let mut l = self.ast.list(slot.parent, slot.key);
            l.remove(i);
            self.ast.set(slot.parent, slot.key, V::L(l));
        } else {
            self.put(slot, None);
        }
    }

    // --- Traversal ---

    pub fn run(&mut self) {
        let program = self.program;
        self.program_enter();
        let mut stack = Vec::new();
        for key in ["directives", "body"] {
            self.visit_list(program, key, &mut stack);
        }
        if self.needs_explicit_esm == Some(true) {
            let e = self.ast.add("ExportNamedDeclaration", vec![("declaration", V::Null), ("specifiers", V::L(vec![])), ("source", V::Null)]);
            let mut body = self.ast.list(program, "body");
            body.push(Some(e));
            self.ast.set(program, "body", V::L(body));
        }
    }

    fn visit_list(&mut self, parent: Id, key: &'static str, stack: &mut Vec<Slot>) {
        let snapshot: Vec<Id> = self.ast.nodes(parent, key);
        for id in snapshot {
            let Some(i) = self.ast.list(parent, key).iter().position(|x| *x == Some(id)) else { continue };
            self.visit(Slot { parent, key, index: Some(i) }, stack);
        }
    }

    fn visit(&mut self, slot: Slot, stack: &mut Vec<Slot>) {
        let mut entered: Vec<Id> = Vec::new();
        loop {
            let Some(node) = self.at(slot) else { return };
            if entered.contains(&node) {
                break;
            }
            entered.push(node);
            self.enter(slot, node, stack);
            match self.at(slot) {
                Some(now) if now == node => break,
                Some(_) => continue,
                None => return,
            }
        }
        let Some(node) = self.at(slot) else { return };
        // A list slot may have moved when an earlier sibling went.
        stack.push(slot);
        let keys: Vec<(&'static str, bool)> = self.ast.nodes[node].fields.iter().filter_map(|(k, v)| match v {
            V::N(_) => Some((*k, false)),
            V::L(_) => Some((*k, true)),
            _ => None,
        }).collect();
        for (key, is_list) in keys {
            if is_list {
                self.visit_list(node, key, stack);
            } else if self.ast.get(node, key).is_some() {
                self.visit(Slot { parent: node, key, index: None }, stack);
            }
        }
        stack.pop();
        let slot = self.find_slot(slot, node);
        if let Some(slot) = slot {
            self.exit(slot, node, stack);
            if let Some(now) = self.at(slot) {
                if now != node {
                    self.visit(slot, stack);
                }
            }
        }
    }

    fn find_slot(&self, slot: Slot, node: Id) -> Option<Slot> {
        if self.at(slot) == Some(node) {
            return Some(slot);
        }
        let i = self.ast.list(slot.parent, slot.key).iter().position(|x| *x == Some(node))?;
        Some(Slot { index: Some(i), ..slot })
    }

    fn null(&mut self, node: Id, key: &'static str) {
        if self.ast.field(node, key).is_some() {
            self.ast.set(node, key, V::Null);
        }
    }

    // --- Enter visitors (typescript, then react-jsx, then the rewrite) ---

    fn enter(&mut self, slot: Slot, node: Id, stack: &mut Vec<Slot>) {
        let ty = self.ast.ty(node);
        match ty {
            "Identifier" => {
                self.null(node, "typeAnnotation");
                self.ast.set(node, "optional", V::B(false));
            }
            "ObjectPattern" | "ArrayPattern" | "AssignmentPattern" | "RestElement" => self.null(node, "typeAnnotation"),
            "ExportNamedDeclaration" => {
                if self.needs_explicit_esm.is_none() {
                    self.needs_explicit_esm = Some(true);
                }
                let specs = self.ast.nodes(node, "specifiers");
                let type_spec = |t: &Self, s: Id| t.ast.ty(s) == "ExportSpecifier" && t.ast.str(s, "exportKind") == Some("type");
                if self.ast.str(node, "exportKind") == Some("type") {
                    return self.remove(slot, stack);
                }
                let has_source = self.ast.get(node, "source").is_some();
                if has_source && !specs.is_empty() && specs.iter().all(|s| type_spec(self, *s)) {
                    return self.remove(slot, stack);
                }
                if !has_source && !specs.is_empty() && specs.iter().all(|s| self.ast.ty(*s) == "ExportSpecifier" && self.local_is_global_type(*s)) {
                    return self.remove(slot, stack);
                }
                if let Some(d) = self.ast.get(node, "declaration").filter(|d| self.ast.ty(*d) == "TSModuleDeclaration") {
                    if !self.ast.flag(d, "stringId") && !self.ast.flag(d, "declare") {
                        self.fail("a TypeScript namespace");
                    }
                }
                self.needs_explicit_esm = Some(false);
            }
            "ExportAllDeclaration" => {
                if self.ast.str(node, "exportKind") == Some("type") {
                    self.remove(slot, stack);
                }
            }
            "ExportSpecifier" => {
                let parent_source = self.ast.get(slot.parent, "source").is_some();
                if (!parent_source && self.local_is_global_type(node)) || self.ast.str(node, "exportKind") == Some("type") {
                    self.remove(slot, stack);
                }
            }
            "ExportDefaultDeclaration" => {
                if self.needs_explicit_esm.is_none() {
                    self.needs_explicit_esm = Some(true);
                }
                if let Some(d) = self.ast.get(node, "declaration") {
                    if self.ast.ty(d) == "Identifier" && self.is_global_type(self.ast.str(d, "name").unwrap_or("")) {
                        return self.remove(slot, stack);
                    }
                }
                self.needs_explicit_esm = Some(false);
            }
            "TSDeclareFunction" | "TSDeclareMethod" | "TSIndexSignature" | "TSInterfaceDeclaration" | "TSTypeAliasDeclaration" => self.remove(slot, stack),
            "VariableDeclaration" => {
                if self.ast.flag(node, "declare") {
                    self.remove(slot, stack);
                }
            }
            "VariableDeclarator" => self.ast.set(node, "definite", V::B(false)),
            "ClassDeclaration" | "ClassExpression" => {
                if ty == "ClassDeclaration" && self.ast.flag(node, "declare") {
                    return self.remove(slot, stack);
                }
                for k in ["typeParameters", "superTypeParameters"] {
                    self.null(node, k);
                }
                self.ast.set(node, "implements", V::Null);
                self.ast.set(node, "abstract", V::B(false));
                self.class_members(node, stack, slot);
            }
            "TSModuleDeclaration" => {
                // transpileNamespace: a declaration only (`declare`, a
                // module named by a string, `declare global`) goes.
                if self.ast.flag(node, "declare") || self.ast.flag(node, "stringId") || self.ast.flag(node, "global") {
                    self.remove(slot, stack);
                } else {
                    self.fail("a TypeScript namespace");
                }
            }
            "TSEnumDeclaration" => self.transpile_enum(slot, node, stack),
            "TSImportEqualsDeclaration" => self.fail("an import = declaration"),
            "TSExportAssignment" => self.fail("an export = assignment"),
            "TSTypeAssertion" | "TSNonNullExpression" | "TSInstantiationExpression" => {
                if let Some(e) = self.ast.get(node, "expression") {
                    self.replace(slot, e);
                }
            }
            "TSAsExpression" | "TSSatisfiesExpression" => {
                let mut e = node;
                loop {
                    e = match self.ast.get(e, "expression") {
                        Some(x) => x,
                        None => return,
                    };
                    if !matches!(self.ast.ty(e), "TSAsExpression" | "TSSatisfiesExpression") {
                        break;
                    }
                }
                self.replace(slot, e);
            }
            "CallExpression" | "OptionalCallExpression" | "NewExpression" | "JSXOpeningElement" | "TaggedTemplateExpression" => self.null(node, "typeParameters"),
            "JSXAttribute" => {
                if let Some(v) = self.ast.get(node, "value") {
                    if self.ast.ty(v) == "JSXElement" {
                        let c = self.ast.add("JSXExpressionContainer", vec![("expression", V::N(v))]);
                        self.ast.set(node, "value", V::N(c));
                    }
                }
            }
            "JSXNamespacedName" => self.fail("a JSX namespaced name"),
            "JSXSpreadChild" => self.fail("a JSX spread child"),
            "StringLiteral" => self.rewrite_import(slot, node),
            _ => {}
        }
        if super::generator::is_function(self.ast.ty(node)) {
            self.null(node, "typeParameters");
            self.null(node, "returnType");
            let params = self.ast.list(node, "params");
            if let Some(Some(first)) = params.first() {
                if self.ast.ty(*first) == "Identifier" && self.ast.str(*first, "name") == Some("this") {
                    let mut p = params.clone();
                    p.remove(0);
                    self.ast.set(node, "params", V::L(p));
                }
            }

        }
    }

    fn class_members(&mut self, class: Id, stack: &mut Vec<Slot>, class_slot: Slot) {
        let Some(body) = self.ast.get(class, "body") else { return };
        let members = self.ast.nodes(body, "body");
        stack.push(class_slot);
        stack.push(Slot { parent: class, key: "body", index: None });
        for m in members {
            let ty = self.ast.ty(m);
            if matches!(ty, "ClassMethod" | "ClassPrivateMethod") {
                for k in ["accessibility", "abstract", "optional", "override"] {
                    self.ast.set(m, k, if k == "accessibility" { V::Null } else { V::B(false) });
                }
                if self.ast.str(m, "kind") == Some("constructor") {
                    self.parameter_properties(class, m);
                }
            } else if matches!(ty, "ClassProperty" | "ClassPrivateProperty" | "ClassAccessorProperty") {
                let has_value = self.ast.get(m, "value").is_some();
                let has_decorators = !self.ast.list(m, "decorators").is_empty();
                let private = ty == "ClassPrivateProperty";
                if self.ast.flag(m, "declare") {
                    // Babel refuses it without allowDeclareFields.
                    self.fail("a declare class field");
                }
                let remove = if self.ast.flag(m, "declare") {
                    !has_decorators
                } else if self.ast.flag(m, "definite") {
                    !has_decorators && !private
                } else if self.ast.flag(m, "abstract") {
                    true
                } else {
                    !has_value && !has_decorators && !private
                };
                if remove {
                    if let Some(i) = self.ast.list(body, "body").iter().position(|x| *x == Some(m)) {
                        self.remove(Slot { parent: body, key: "body", index: Some(i) }, stack);
                    }
                }
                for k in ["abstract", "readonly", "optional", "definite", "declare", "override"] {
                    self.ast.set(m, k, V::B(false));
                }
                self.ast.set(m, "accessibility", V::Null);
                self.null(m, "typeAnnotation");
            }
        }
        stack.pop();
        stack.pop();
    }

    /// `classMemberVisitors.constructor`: each parameter property becomes
    /// its parameter, and `this.<name> = <name>` opens the constructor (after
    /// each `super()` of a derived class).
    fn parameter_properties(&mut self, class: Id, ctor: Id) {
        let params = self.ast.list(ctor, "params");
        let mut assigns = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let Some(p) = *p else { continue };
            if self.ast.ty(p) != "TSParameterProperty" {
                continue;
            }
            let Some(parameter) = self.ast.get(p, "parameter") else { continue };
            let id = match self.ast.ty(parameter) {
                "Identifier" => parameter,
                "AssignmentPattern" if self.ast.is(self.ast.get(parameter, "left"), "Identifier") => self.ast.get(parameter, "left").unwrap(),
                _ => {
                    self.fail("a destructuring parameter property");
                    return;
                }
            };
            let this = self.ast.add("ThisExpression", vec![]);
            let prop = self.ast.clone_node(id);
            let member = self.ast.add("MemberExpression", vec![("object", V::N(this)), ("property", V::N(prop)), ("computed", V::B(false))]);
            let value = self.ast.clone_node(id);
            let assign = self.ast.add("AssignmentExpression", vec![("left", V::N(member)), ("right", V::N(value)), ("operator", V::S("=".into()))]);
            assigns.push(self.ast.add("ExpressionStatement", vec![("expression", V::N(assign))]));
            self.replace(Slot { parent: ctor, key: "params", index: Some(i) }, parameter);
        }
        if assigns.is_empty() {
            return;
        }
        let Some(body) = self.ast.get(ctor, "body") else { return };
        if self.ast.get(class, "superClass").is_none() {
            let mut b = self.ast.list(body, "body");
            for (k, a) in assigns.iter().enumerate() {
                b.insert(k, Some(*a));
            }
            self.ast.set(body, "body", V::L(b));
            return;
        }
        // findBareSupers: the `super()` calls outside nested functions.
        fn supers(a: &Ast, n: Id, out: &mut Vec<Id>, parent_stmt: Option<Id>) {
            match a.ty(n) {
                "FunctionExpression" | "FunctionDeclaration" | "ObjectMethod" | "ClassMethod" | "ClassPrivateMethod" | "ClassDeclaration" | "ClassExpression" => return,
                "CallExpression" if a.is(a.get(n, "callee"), "Super") => out.push(parent_stmt.filter(|s| a.get(*s, "expression") == Some(n)).unwrap_or(usize::MAX)),
                _ => {}
            }
            let stmt = if a.ty(n) == "ExpressionStatement" { Some(n) } else { None };
            for c in a.children(n) {
                supers(a, c, out, stmt);
            }
        }
        let mut found = Vec::new();
        for c in self.ast.children(body) {
            supers(&self.ast, c, &mut found, None);
        }
        let mut first = true;
        for stmt in found {
            if stmt == usize::MAX {
                self.fail("a super() call inside an expression with parameter properties");
                return;
            }
            let nodes: Vec<Id> = if first { assigns.clone() } else { assigns.iter().map(|a| self.ast.clone_node(*a)).collect() };
            first = false;
            // insertAfter: after the statement, in whatever list holds it.
            let holder = (0..self.ast.nodes.len()).find(|&h| self.ast.nodes[h].fields.iter().any(|(_, v)| matches!(v, V::L(l) if l.contains(&Some(stmt)))));
            let Some(h) = holder else { continue };
            let key = self.ast.nodes[h].fields.iter().find(|(_, v)| matches!(v, V::L(l) if l.contains(&Some(stmt)))).map(|(k, _)| *k).unwrap();
            let mut l = self.ast.list(h, key);
            let at = l.iter().position(|x| *x == Some(stmt)).unwrap() + 1;
            for (k, n) in nodes.iter().enumerate() {
                l.insert(at + k, Some(*n));
            }
            self.ast.set(h, key, V::L(l));
        }
    }

    /// `computeConstantValue`.
    fn enum_constant(&self, expr: Id, prev: &[(String, Option<EnumVal>)], seen: &mut Vec<Id>) -> Option<EnumVal> {
        let a = &self.ast;
        match a.ty(expr) {
            "StringLiteral" => a.str(expr, "value").map(|v| EnumVal::Str(v.to_string())),
            "NumericLiteral" => a.num(expr, "value").map(EnumVal::Num),
            "MemberExpression" | "Identifier" => self.enum_ref(expr, prev, seen),
            "UnaryExpression" => {
                let v = self.enum_constant(a.get(expr, "argument")?, prev, seen)?;
                match a.str(expr, "operator")? {
                    "+" => Some(v),
                    "-" => Some(EnumVal::Num(-v.num())),
                    "~" => Some(EnumVal::Num(!to_int32(v.num()) as f64)),
                    _ => None,
                }
            }
            "BinaryExpression" => {
                let l = self.enum_constant(a.get(expr, "left")?, prev, seen)?;
                let r = self.enum_constant(a.get(expr, "right")?, prev, seen)?;
                let (x, y) = (l.num(), r.num());
                Some(match a.str(expr, "operator")? {
                    "|" => EnumVal::Num((to_int32(x) | to_int32(y)) as f64),
                    "&" => EnumVal::Num((to_int32(x) & to_int32(y)) as f64),
                    "^" => EnumVal::Num((to_int32(x) ^ to_int32(y)) as f64),
                    ">>" => EnumVal::Num((to_int32(x) >> (to_int32(y) as u32 & 31)) as f64),
                    ">>>" => EnumVal::Num(((to_int32(x) as u32) >> (to_int32(y) as u32 & 31)) as f64),
                    "<<" => EnumVal::Num((to_int32(x).wrapping_shl(to_int32(y) as u32 & 31)) as f64),
                    "*" => EnumVal::Num(x * y),
                    "/" => EnumVal::Num(x / y),
                    "-" => EnumVal::Num(x - y),
                    "%" => EnumVal::Num(x % y),
                    "**" => EnumVal::Num(crate::js::jsmath::pow(x, y)),
                    "+" => match (&l, &r) {
                        (EnumVal::Num(_), EnumVal::Num(_)) => EnumVal::Num(x + y),
                        _ => EnumVal::Str(l.text() + &r.text()),
                    },
                    _ => return None,
                })
            }
            "TemplateLiteral" => {
                let quasis = a.nodes(expr, "quasis");
                let exprs = a.nodes(expr, "expressions");
                let mut out = String::new();
                for (i, q) in quasis.iter().enumerate() {
                    out.push_str(a.str(*q, "cooked")?);
                    if i + 1 < quasis.len() {
                        out.push_str(&self.enum_ref(*exprs.get(i)?, prev, seen)?.text());
                    }
                }
                Some(EnumVal::Str(out))
            }
            _ => None,
        }
    }

    /// `evaluateRef`.
    fn enum_ref(&self, expr: Id, prev: &[(String, Option<EnumVal>)], seen: &mut Vec<Id>) -> Option<EnumVal> {
        let a = &self.ast;
        if a.ty(expr) == "MemberExpression" {
            let obj = a.get(expr, "object")?;
            let prop = a.get(expr, "property")?;
            if a.ty(obj) != "Identifier" || a.flag(expr, "computed") || a.ty(prop) != "Identifier" {
                return None;
            }
            let data = self.enums.get(a.str(obj, "name")?)?;
            return data.iter().find(|(n, _)| Some(n.as_str()) == a.str(prop, "name")).and_then(|(_, v)| v.clone());
        }
        if a.ty(expr) != "Identifier" {
            return None;
        }
        let name = a.str(expr, "name")?;
        if name == "Infinity" {
            return Some(EnumVal::Num(f64::INFINITY));
        }
        if name == "NaN" {
            return Some(EnumVal::Num(f64::NAN));
        }
        if let Some((_, v)) = prev.iter().find(|(n, _)| n == name) {
            return v.clone();
        }
        if seen.contains(&expr) {
            return None;
        }
        seen.push(expr);
        // `path.resolve()`: a constant binding's value.
        for st in a.nodes(self.program, "body") {
            let st = if a.ty(st) == "ExportNamedDeclaration" { a.get(st, "declaration")? } else { st };
            if a.ty(st) != "VariableDeclaration" || a.str(st, "kind") != Some("const") {
                continue;
            }
            for d in a.nodes(st, "declarations") {
                if a.get(d, "id").and_then(|i| a.str(i, "name")) == Some(name) {
                    return self.enum_constant(a.get(d, "init")?, prev, seen);
                }
            }
        }
        None
    }

    /// `transpileEnum` (plugin-transform-typescript enum.js) for an enum
    /// whose members are constants.
    fn transpile_enum(&mut self, slot: Slot, node: Id, stack: &mut Vec<Slot>) {
        if self.ast.flag(node, "declare") {
            return self.remove(slot, stack);
        }
        let Some(id) = self.ast.get(node, "id") else { return };
        let name = self.ast.str(id, "name").unwrap_or("").to_string();
        let pty = self.ast.ty(slot.parent);
        let container = if pty == "ExportNamedDeclaration" { stack.last().map(|s| s.parent) } else { Some(slot.parent) };
        if !matches!(pty, "BlockStatement" | "ExportNamedDeclaration" | "Program") {
            return self.fail("an enum in this place");
        }
        let mut data: Vec<(String, Option<EnumVal>)> = self.enums.get(&name).cloned().unwrap_or_default();
        let mut const_value: Option<EnumVal> = Some(EnumVal::Num(-1.0));
        let mut assignments = Vec::new();
        for member in self.ast.nodes(node, "members") {
            let mid = self.ast.get(member, "id").unwrap();
            let mname = self.ast.str(mid, "name").or(self.ast.str(mid, "value")).unwrap_or("").to_string();
            let value = match self.ast.get(member, "initializer") {
                Some(init) => {
                    const_value = self.enum_constant(init, &data, &mut Vec::new());
                    let Some(v) = const_value.clone() else {
                        return self.fail("an enum member that is no constant");
                    };
                    data.retain(|(n, _)| *n != mname);
                    data.push((mname.clone(), Some(v.clone())));
                    v
                }
                None => match &const_value {
                    Some(EnumVal::Num(n)) => {
                        let v = EnumVal::Num(n + 1.0);
                        const_value = Some(v.clone());
                        data.retain(|(n, _)| *n != mname);
                        data.push((mname.clone(), Some(v.clone())));
                        v
                    }
                    _ => return self.fail("an enum member with no initializer after a string"),
                },
            };
            let value_node = match &value {
                EnumVal::Str(s) => self.ast.string_lit(s),
                EnumVal::Num(n) if n.is_nan() || *n == f64::INFINITY => self.ast.ident(&crate::json::js_number_to_string(*n)),
                EnumVal::Num(n) => {
                    let lit = self.ast.add("NumericLiteral", vec![("value", V::F(n.abs()))]);
                    if *n < 0.0 || (*n == 0.0 && n.is_sign_negative()) {
                        self.ast.add("UnaryExpression", vec![("argument", V::N(lit)), ("operator", V::S("-".into())), ("prefix", V::B(true))])
                    } else {
                        lit
                    }
                }
            };
            let target = self.ast.clone_node(id);
            let key = self.ast.string_lit(&mname);
            let inner = self.ast.add("MemberExpression", vec![("object", V::N(target)), ("property", V::N(key)), ("computed", V::B(true))]);
            let stmt_expr = if matches!(value, EnumVal::Str(_)) {
                self.ast.add("AssignmentExpression", vec![("left", V::N(inner)), ("right", V::N(value_node)), ("operator", V::S("=".into()))])
            } else {
                let set = self.ast.add("AssignmentExpression", vec![("left", V::N(inner)), ("right", V::N(value_node)), ("operator", V::S("=".into()))]);
                let outer_target = self.ast.clone_node(id);
                let outer = self.ast.add("MemberExpression", vec![("object", V::N(outer_target)), ("property", V::N(set)), ("computed", V::B(true))]);
                let back = self.ast.string_lit(&mname);
                self.ast.add("AssignmentExpression", vec![("left", V::N(outer)), ("right", V::N(back)), ("operator", V::S("=".into()))])
            };
            let stmt = self.ast.add("ExpressionStatement", vec![("expression", V::N(stmt_expr))]);
            self.ast.inherits_comments(stmt, member);
            assignments.push(Some(stmt));
        }
        let is_global = pty == "Program";
        let is_seen = container.map_or(false, |c| !self.enum_seen.insert((c, name.clone())));
        let empty = self.ast.add("ObjectExpression", vec![("properties", V::L(vec![]))]);
        let init = if is_seen || is_global {
            let left = self.ast.clone_node(id);
            self.ast.add("LogicalExpression", vec![("left", V::N(left)), ("right", V::N(empty)), ("operator", V::S("||".into()))])
        } else {
            empty
        };
        let param = self.ast.clone_node(id);
        let ret_arg = self.ast.clone_node(id);
        let ret = self.ast.add("ReturnStatement", vec![("argument", V::N(ret_arg))]);
        assignments.push(Some(ret));
        let body = self.ast.add("BlockStatement", vec![("directives", V::L(vec![])), ("body", V::L(assignments))]);
        let func = self.ast.add("FunctionExpression", vec![("id", V::Null), ("params", V::L(vec![Some(param)])), ("body", V::N(body)), ("generator", V::B(false)), ("async", V::B(false))]);
        let iife = self.ast.add("CallExpression", vec![("callee", V::N(func)), ("arguments", V::L(vec![Some(init)]))]);
        let pure = Rc::new(CommentData { id: usize::MAX, start: 0, end: 0, block: true, value: "#__PURE__".into(), loc: None });
        self.ast.add_comments(iife, true, vec![pure]);
        self.enums.insert(name, data);
        if is_seen {
            let target = self.ast.clone_node(id);
            let assign = self.ast.add("AssignmentExpression", vec![("left", V::N(target)), ("right", V::N(iife)), ("operator", V::S("=".into()))]);
            let stmt = self.ast.add("ExpressionStatement", vec![("expression", V::N(assign))]);
            match (pty == "ExportNamedDeclaration", stack.last().copied()) {
                (true, Some(ps)) => self.replace(ps, stmt),
                _ => self.replace(slot, stmt),
            }
        } else {
            let decl = self.ast.add("VariableDeclarator", vec![("id", V::N(id)), ("init", V::N(iife))]);
            let var = self.ast.add("VariableDeclaration", vec![("declarations", V::L(vec![Some(decl)])), ("kind", V::S(if is_global { "var" } else { "let" }.into()))]);
            self.replace(slot, var);
        }
    }

    fn rewrite_import(&mut self, slot: Slot, node: Id) {
        let Some(value) = self.ast.str(node, "value").map(String::from) else { return };
        let Some((_, to)) = self.rewrite.iter().find(|(from, _)| *from == value) else { return };
        let pty = self.ast.ty(slot.parent);
        let is_source = (matches!(pty, "ImportDeclaration" | "ExportNamedDeclaration" | "ExportAllDeclaration") && slot.key == "source")
            || pty == "ImportExpression"
            || (pty == "CallExpression" && self.ast.is(self.ast.get(slot.parent, "callee"), "Import"));
        if is_source {
            let to = to.clone();
            self.ast.set(node, "value", V::S(to));
            self.ast.nodes[node].extra.raw = None;
        }
    }

    fn is_global_type(&self, name: &str) -> bool {
        self.global_types.contains(name) && !self.has_value_binding(name)
    }

    fn local_is_global_type(&self, spec: Id) -> bool {
        let local = self.ast.get(spec, "local");
        local.and_then(|l| self.ast.str(l, "name")).map_or(false, |n| self.is_global_type(n))
    }

    /// A value binding of the program of this name.
    fn has_value_binding(&self, name: &str) -> bool {
        let a = &self.ast;
        for st in a.nodes(self.program, "body") {
            let st = match a.ty(st) {
                "ExportNamedDeclaration" | "ExportDefaultDeclaration" => match a.get(st, "declaration") {
                    Some(d) => d,
                    None => continue,
                },
                _ => st,
            };
            match a.ty(st) {
                "ImportDeclaration" => {
                    if a.nodes(st, "specifiers").iter().any(|s| a.get(*s, "local").and_then(|l| a.str(l, "name")) == Some(name)) {
                        return true;
                    }
                }
                "FunctionDeclaration" | "ClassDeclaration" => {
                    if a.get(st, "id").and_then(|i| a.str(i, "name")) == Some(name) {
                        return true;
                    }
                }
                "VariableDeclaration" => {
                    for d in a.nodes(st, "declarations") {
                        let mut names = Vec::new();
                        if let Some(id) = a.get(d, "id") {
                            binding_names(a, id, &mut names);
                        }
                        if names.iter().any(|n| n == name) {
                            return true;
                        }
                    }
                }
                _ => {}
            }
        }
        false
    }

    // --- Program enter (typescript: type-only imports; react-jsx: runtime) ---

    fn program_enter(&mut self) {
        let program = self.program;
        for c in &self.ast.comments {
            let re = regress::Regex::new(r"^\s*(?:\*\s*)?@jsxImportSource\s+(\S+)\s*$").unwrap();
            for line in c.value.split('\n') {
                if let Some(m) = re.find(line) {
                    self.import_source = line[m.group(1).unwrap()].to_string();
                }
            }
        }
        let has_jsx = self.ast.nodes.iter().any(|n| matches!(n.ty, "JSXElement" | "JSXFragment"));
        let stack: Vec<Slot> = Vec::new();
        let snapshot = self.ast.nodes(program, "body");
        for st in snapshot {
            let Some(i) = self.ast.list(program, "body").iter().position(|x| *x == Some(st)) else { continue };
            let slot = Slot { parent: program, key: "body", index: Some(i) };
            let a = &self.ast;
            match a.ty(st) {
                "ImportDeclaration" => {
                    if self.needs_explicit_esm.is_none() {
                        self.needs_explicit_esm = Some(true);
                    }
                    let specs = a.nodes(st, "specifiers");
                    if a.str(st, "importKind") == Some("type") {
                        for s in &specs {
                            if let Some(n) = a.get(*s, "local").and_then(|l| a.str(l, "name")) {
                                self.global_types.insert(n.to_string());
                            }
                        }
                        self.remove(slot, &stack);
                        continue;
                    }
                    let mut to_remove: Vec<Id> = Vec::new();
                    for s in &specs {
                        if a.ty(*s) == "ImportSpecifier" && a.str(*s, "importKind") == Some("type") {
                            if let Some(n) = a.get(*s, "local").and_then(|l| a.str(l, "name")) {
                                self.global_types.insert(n.to_string());
                            }
                            to_remove.push(*s);
                        }
                    }
                    if specs.is_empty() {
                        self.needs_explicit_esm = Some(false);
                        continue;
                    }
                    for s in &specs {
                        if to_remove.contains(s) {
                            continue;
                        }
                        let local = a.get(*s, "local");
                        let start = local.and_then(|l| a.nodes[l].start).unwrap_or(0);
                        let name = local.and_then(|l| a.str(l, "name")).unwrap_or("");
                        let value = self.value_used.get(&start).copied().unwrap_or(false);
                        let type_only = !value && (name != JSX_PRAGMA || !has_jsx);
                        if type_only {
                            to_remove.push(*s);
                        } else {
                            self.needs_explicit_esm = Some(false);
                        }
                    }
                    if !specs.is_empty() && specs.len() == to_remove.len() {
                        self.remove(slot, &stack);
                    } else {
                        for s in to_remove {
                            if let Some(j) = self.ast.list(st, "specifiers").iter().position(|x| *x == Some(s)) {
                                let mut stack2 = stack.clone();
                                stack2.push(slot);
                                self.remove(Slot { parent: st, key: "specifiers", index: Some(j) }, &stack2);
                            }
                        }
                    }
                    continue;
                }
                _ => {}
            }
            let decl = match a.ty(st) {
                "ExportNamedDeclaration" | "ExportDefaultDeclaration" => a.get(st, "declaration"),
                _ => Some(st),
            };
            let Some(d) = decl else { continue };
            let declared = match a.ty(d) {
                "VariableDeclaration" if a.flag(d, "declare") => {
                    let mut names = Vec::new();
                    for dd in a.nodes(d, "declarations") {
                        if let Some(id) = a.get(dd, "id") {
                            binding_names(a, id, &mut names);
                        }
                    }
                    names
                }
                "TSTypeAliasDeclaration" | "TSInterfaceDeclaration" | "TSDeclareFunction" => a.get(d, "id").and_then(|i| a.str(i, "name")).map(|n| vec![n.to_string()]).unwrap_or_default(),
                "ClassDeclaration" | "TSEnumDeclaration" if a.flag(d, "declare") => a.get(d, "id").and_then(|i| a.str(i, "name")).map(|n| vec![n.to_string()]).unwrap_or_default(),
                _ => vec![],
            };
            self.global_types.extend(declared);
        }
    }

    // --- Exit visitors (react-jsx) ---

    fn exit(&mut self, slot: Slot, node: Id, stack: &mut Vec<Slot>) {
        let _ = stack;
        match self.ast.ty(node) {
            "JSXElement" => {
                let call = if self.should_use_create_element(node) { self.build_create_element_call(node) } else { self.build_jsx_element_call(node) };
                self.ast.inherits(call, node);
                self.replace(slot, call);
            }
            "JSXFragment" => {
                let call = self.build_jsx_fragment_call(node);
                self.ast.inherits(call, node);
                self.replace(slot, call);
            }
            _ => {}
        }
    }

    fn should_use_create_element(&self, node: Id) -> bool {
        let Some(opening) = self.ast.get(node, "openingElement") else { return false };
        let mut seen_spread = false;
        for attr in self.ast.nodes(opening, "attributes") {
            if seen_spread && self.ast.ty(attr) == "JSXAttribute" && self.ast.get(attr, "name").and_then(|n| self.ast.str(n, "name")) == Some("key") {
                return true;
            } else if self.ast.ty(attr) == "JSXSpreadAttribute" {
                seen_spread = true;
            }
        }
        false
    }

    /// `scope.generateUid(name)`.
    fn generate_uid(&mut self, name: &str) -> String {
        let base = name.trim_start_matches('_').trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
        let mut i = 0;
        loop {
            let uid = format!("_{base}{}", if i > 1 { i.to_string() } else { String::new() });
            i += 1;
            if !self.names.contains(&uid) && !self.uids.contains(&uid) {
                self.uids.insert(uid.clone());
                return uid;
            }
        }
    }

    /// `createImportLazily`: the identifier of a runtime import, added after
    /// the last import the first time it is used.
    fn runtime_id(&mut self, import_name: &'static str) -> Id {
        if let Some(r) = self.jsx_imports.get(import_name).copied() {
            return self.ast.clone_node(r);
        }
        let source = match import_name {
            "createElement" => self.import_source.clone(),
            _ => format!("{}/jsx-runtime", self.import_source),
        };
        let uid = self.generate_uid(import_name);
        let local = self.ast.ident(&uid);
        let imported = self.ast.ident(import_name);
        let spec = self.ast.add("ImportSpecifier", vec![("imported", V::N(imported)), ("local", V::N(local)), ("importKind", V::Null)]);
        let src = self.ast.string_lit(&source);
        let decl = self.ast.add("ImportDeclaration", vec![("specifiers", V::L(vec![Some(spec)])), ("source", V::N(src)), ("attributes", V::Null), ("importKind", V::Null)]);
        let reference = self.ast.clone_node(local);
        self.insert_import_after(decl);
        self.jsx_imports.insert(import_name, reference);
        reference
    }

    /// `_insertStatementsAfter`: merged into an import of the same source,
    /// else after the last import.
    fn insert_import_after(&mut self, decl: Id) {
        let program = self.program;
        let source = self.ast.get(decl, "source").and_then(|s| self.ast.str(s, "value")).unwrap_or("").to_string();
        let body = self.ast.list(program, "body");
        let mut last_import: Option<usize> = None;
        for (i, st) in body.iter().enumerate() {
            let Some(st) = *st else { continue };
            if self.ast.ty(st) != "ImportDeclaration" || matches!(self.ast.str(st, "importKind"), Some("type") | Some("typeof")) {
                continue;
            }
            last_import = Some(i);
            let s = self.ast.get(st, "source").and_then(|s| self.ast.str(s, "value")).unwrap_or("");
            if s == source && self.append_import_specifiers(st, decl) {
                return;
            }
        }
        let mut body = body;
        match last_import {
            Some(i) => body.insert(i + 1, Some(decl)),
            None => body.insert(0, Some(decl)),
        }
        self.ast.set(program, "body", V::L(body));
    }

    /// `maybeAppendImportSpecifiers(target, source)`.
    fn append_import_specifiers(&mut self, target: Id, source: Id) -> bool {
        let mut t = self.ast.list(target, "specifiers");
        let mut s = self.ast.list(source, "specifiers");
        if t.is_empty() {
            self.ast.set(target, "specifiers", V::L(s));
            return true;
        }
        if s.is_empty() {
            return true;
        }
        let ns = |a: &Ast, l: &[Option<Id>]| l.len() == 1 && a.is(l[0], "ImportNamespaceSpecifier") || l.len() == 2 && a.is(l[1], "ImportNamespaceSpecifier");
        if ns(&self.ast, &t) || ns(&self.ast, &s) {
            return false;
        }
        let has_default = |a: &Ast, l: &[Option<Id>]| !l.is_empty() && a.is(l[0], "ImportDefaultSpecifier");
        if has_default(&self.ast, &s) {
            if has_default(&self.ast, &t) {
                let local = self.ast.get(s[0].unwrap(), "local").unwrap();
                let def = self.ast.ident("default");
                s[0] = Some(self.ast.add("ImportSpecifier", vec![("imported", V::N(def)), ("local", V::N(local))]));
            } else {
                t.insert(0, s.remove(0));
            }
        }
        t.extend(s);
        self.ast.set(target, "specifiers", V::L(t));
        true
    }

    fn call(&mut self, name: &'static str, args: Vec<Id>) -> Id {
        let callee = self.runtime_id(name);
        let call = self.ast.add("CallExpression", vec![("callee", V::N(callee)), ("arguments", V::L(args.into_iter().map(Some).collect()))]);
        if self.import_source == "react" {
            let pure = Rc::new(CommentData { id: usize::MAX, start: 0, end: 0, block: true, value: "#__PURE__".into(), loc: None });
            self.ast.add_comments(call, true, vec![pure]);
        }
        call
    }

    /// `convertJSXIdentifier(node, parent)`.
    fn convert_jsx_identifier(&mut self, node: Id) -> Id {
        match self.ast.ty(node) {
            "JSXIdentifier" => {
                let name = self.ast.str(node, "name").unwrap_or("").to_string();
                if name == "this" {
                    self.ast.add("ThisExpression", vec![])
                } else if is_valid_identifier(&name) {
                    self.ast.nodes[node].ty = "Identifier";
                    node
                } else {
                    self.ast.string_lit(&name)
                }
            }
            "JSXMemberExpression" => {
                let o = self.ast.get(node, "object").unwrap();
                let p = self.ast.get(node, "property").unwrap();
                let object = self.convert_jsx_identifier(o);
                let property = self.convert_jsx_identifier(p);
                self.ast.add("MemberExpression", vec![("object", V::N(object)), ("property", V::N(property)), ("computed", V::B(false))])
            }
            _ => node,
        }
    }

    fn get_tag(&mut self, opening: Id) -> Id {
        let name = self.ast.get(opening, "name").unwrap();
        let tag = self.convert_jsx_identifier(name);
        let tag_name = match self.ast.ty(tag) {
            "Identifier" => self.ast.str(tag, "name").map(String::from),
            "StringLiteral" => self.ast.str(tag, "value").map(String::from),
            _ => None,
        };
        match tag_name {
            // `isCompatTag`: a lowercase name is an intrinsic element's.
            Some(n) if n.chars().next().map_or(false, |c| c.is_ascii_lowercase()) => self.ast.string_lit(&n),
            _ => tag,
        }
    }

    fn convert_attribute_value(&self, node: Option<Id>) -> Option<Id> {
        let n = node?;
        if self.ast.ty(n) == "JSXExpressionContainer" {
            self.ast.get(n, "expression")
        } else {
            Some(n)
        }
    }

    fn accumulate_attribute(&mut self, array: &mut Vec<Id>, attribute: Id) {
        if self.ast.ty(attribute) == "JSXSpreadAttribute" {
            let arg = self.ast.get(attribute, "argument").unwrap();
            let has_proto = |a: &Ast, o: Id| {
                a.nodes(o, "properties").iter().any(|p| {
                    a.ty(*p) == "ObjectProperty" && !a.flag(*p, "computed") && !a.flag(*p, "shorthand") && {
                        let k = a.get(*p, "key");
                        (a.is(k, "Identifier") && a.str(k.unwrap(), "name") == Some("__proto__")) || (a.is(k, "StringLiteral") && a.str(k.unwrap(), "value") == Some("__proto__"))
                    }
                })
            };
            if self.ast.ty(arg) == "ObjectExpression" && !has_proto(&self.ast, arg) {
                array.extend(self.ast.nodes(arg, "properties"));
            } else {
                array.push(self.ast.add("SpreadElement", vec![("argument", V::N(arg))]));
            }
            return;
        }
        let name_node = self.ast.get(attribute, "name").unwrap();
        let is_key = self.ast.str(name_node, "name") == Some("key");
        let raw_value = self.ast.get(attribute, "value");
        let value_in = if !is_key {
            match raw_value {
                Some(v) => Some(v),
                None => Some(self.ast.add("BooleanLiteral", vec![("value", V::B(true))])),
            }
        } else {
            raw_value
        };
        let value = self.convert_attribute_value(value_in).unwrap();
        if self.ast.ty(value) == "StringLiteral" && !self.ast.is(raw_value, "JSXExpressionContainer") {
            let v = self.ast.str(value, "value").unwrap_or("").to_string();
            let re = regress::Regex::new(r"\n\s+").unwrap();
            let mut out = String::new();
            let mut last = 0;
            for m in re.find_iter(&v) {
                out.push_str(&v[last..m.start()]);
                out.push(' ');
                last = m.end();
            }
            out.push_str(&v[last..]);
            self.ast.set(value, "value", V::S(out));
            self.ast.nodes[value].extra.raw = None;
        }
        let key = if self.ast.ty(name_node) == "JSXNamespacedName" {
            self.fail("a JSX namespaced attribute");
            name_node
        } else {
            let n = self.ast.str(name_node, "name").unwrap_or("").to_string();
            if is_valid_identifier(&n) {
                self.ast.nodes[name_node].ty = "Identifier";
                name_node
            } else {
                self.ast.string_lit(&n)
            }
        };
        let prop = self.ast.add("ObjectProperty", vec![("key", V::N(key)), ("value", V::N(value)), ("computed", V::B(false)), ("shorthand", V::B(false))]);
        self.ast.inherits(prop, attribute);
        array.push(prop);
    }

    /// `t.react.buildChildren(node)`.
    fn build_children(&mut self, node: Id) -> Vec<Id> {
        let mut elements = Vec::new();
        for child in self.ast.nodes(node, "children") {
            match self.ast.ty(child) {
                "JSXText" => {
                    let value = self.ast.str(child, "value").unwrap_or("").to_string();
                    if let Some(s) = clean_jsx_text(&value) {
                        let lit = self.ast.string_lit(&s);
                        self.ast.inherits(lit, child);
                        elements.push(lit);
                    }
                }
                "JSXExpressionContainer" => {
                    let e = self.ast.get(child, "expression");
                    match e {
                        Some(e) if self.ast.ty(e) != "JSXEmptyExpression" => elements.push(e),
                        _ => {}
                    }
                }
                _ => elements.push(child),
            }
        }
        elements
    }

    fn children_property(&mut self, children: Vec<Id>) -> Option<Id> {
        let value = match children.len() {
            0 => return None,
            1 => children[0],
            _ => self.ast.add("ArrayExpression", vec![("elements", V::L(children.into_iter().map(Some).collect()))]),
        };
        let key = self.ast.ident("children");
        Some(self.ast.add("ObjectProperty", vec![("key", V::N(key)), ("value", V::N(value)), ("computed", V::B(false)), ("shorthand", V::B(false))]))
    }

    /// `processComments(attribs)`: the comments of a leading spread's argument.
    fn comments_node(&mut self, attribs: &[Id]) -> Option<Id> {
        let first = *attribs.first()?;
        if self.ast.ty(first) != "JSXSpreadAttribute" {
            return None;
        }
        let arg = self.ast.get(first, "argument")?;
        let n = &self.ast.nodes[arg];
        if n.leading.is_some() || n.trailing.is_some() {
            Some(self.ast.clone_node(arg))
        } else {
            None
        }
    }

    fn build_jsx_element_call(&mut self, node: Id) -> Id {
        let opening = self.ast.get(node, "openingElement").unwrap();
        let tag = self.get_tag(opening);
        let mut args = vec![tag];
        let mut attribs = Vec::new();
        let mut key: Option<Option<Id>> = None;
        for attr in self.ast.nodes(opening, "attributes") {
            let name = self.ast.get(attr, "name");
            if self.ast.ty(attr) == "JSXAttribute" && self.ast.is(name, "JSXIdentifier") {
                let n = self.ast.str(name.unwrap(), "name").unwrap_or("");
                if matches!(n, "key" | "__source" | "__self") {
                    let v = self.convert_attribute_value(self.ast.get(attr, "value"));
                    if n == "key" {
                        key = Some(v);
                    }
                    continue;
                }
            }
            attribs.push(attr);
        }
        let children = self.build_children(node);
        let many = children.len() > 1;
        let props = if !attribs.is_empty() || !children.is_empty() {
            let comments = self.comments_node(&attribs);
            let mut props = Vec::new();
            for a in &attribs {
                self.accumulate_attribute(&mut props, *a);
            }
            if let Some(c) = self.children_property(children) {
                props.push(c);
            }
            let o = self.ast.add("ObjectExpression", vec![("properties", V::L(props.into_iter().map(Some).collect()))]);
            if let Some(c) = comments {
                self.ast.inherits_comments(o, c);
            }
            o
        } else {
            self.ast.add("ObjectExpression", vec![("properties", V::L(vec![]))])
        };
        args.push(props);
        if let Some(Some(k)) = key {
            args.push(k);
        }
        self.call(if many { "jsxs" } else { "jsx" }, args)
    }

    fn build_jsx_fragment_call(&mut self, node: Id) -> Id {
        let fragment = self.runtime_id("Fragment");
        let children = self.build_children(node);
        let many = children.len() > 1;
        let props: Vec<Option<Id>> = self.children_property(children).into_iter().map(Some).collect();
        let o = self.ast.add("ObjectExpression", vec![("properties", V::L(props))]);
        self.call(if many { "jsxs" } else { "jsx" }, vec![fragment, o])
    }

    fn build_create_element_call(&mut self, node: Id) -> Id {
        let opening = self.ast.get(node, "openingElement").unwrap();
        let tag = self.get_tag(opening);
        let attribs = self.ast.nodes(opening, "attributes");
        let comments = self.comments_node(&attribs);
        let mut props = Vec::new();
        for a in &attribs {
            self.accumulate_attribute(&mut props, *a);
        }
        let ret = if props.len() == 1 && self.ast.ty(props[0]) == "SpreadElement" && !self.ast.is(self.ast.get(props[0], "argument"), "ObjectExpression") {
            self.ast.get(props[0], "argument").unwrap()
        } else if !props.is_empty() {
            self.ast.add("ObjectExpression", vec![("properties", V::L(props.into_iter().map(Some).collect()))])
        } else {
            self.ast.add("NullLiteral", vec![])
        };
        if let Some(c) = comments {
            self.ast.inherits_comments(ret, c);
        }
        let mut args = vec![tag, ret];
        args.extend(self.build_children(node));
        self.call("createElement", args)
    }
}

/// `cleanJSXElementLiteralChild`: the text a JSX text child gives, or none.
fn clean_jsx_text(value: &str) -> Option<String> {
    let re = regress::Regex::new(r"\r\n|\n|\r").unwrap();
    let mut lines = Vec::new();
    let mut last = 0;
    for m in re.find_iter(value) {
        lines.push(&value[last..m.start()]);
        last = m.end();
    }
    lines.push(&value[last..]);
    let last_non_empty = lines.iter().rposition(|l| l.chars().any(|c| c != ' ' && c != '\t')).map_or(0, |i| i);
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        let is_first = i == 0;
        let is_last = i == lines.len() - 1;
        let mut t = line.replace('\t', " ");
        if !is_first {
            t = t.trim_start_matches(' ').to_string();
        }
        if !is_last {
            t = t.trim_end_matches(' ').to_string();
        }
        if !t.is_empty() {
            if i != last_non_empty {
                t.push(' ');
            }
            out.push_str(&t);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The names a binding pattern declares.
fn binding_names(a: &Ast, id: Id, out: &mut Vec<String>) {
    match a.ty(id) {
        "Identifier" => out.extend(a.str(id, "name").map(String::from)),
        "ObjectPattern" => {
            for p in a.nodes(id, "properties") {
                match a.ty(p) {
                    "ObjectProperty" => {
                        if let Some(v) = a.get(p, "value") {
                            binding_names(a, v, out);
                        }
                    }
                    _ => {
                        if let Some(v) = a.get(p, "argument") {
                            binding_names(a, v, out);
                        }
                    }
                }
            }
        }
        "ArrayPattern" => {
            for e in a.nodes(id, "elements") {
                binding_names(a, e, out);
            }
        }
        "AssignmentPattern" => {
            if let Some(l) = a.get(id, "left") {
                binding_names(a, l, out);
            }
        }
        "RestElement" => {
            if let Some(l) = a.get(id, "argument") {
                binding_names(a, l, out);
            }
        }
        _ => {}
    }
}

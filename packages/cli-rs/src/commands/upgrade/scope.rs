//! ast-types `Scope`: which node declares a name, and the paths of its
//! bindings, scanned the way `lib/scope.js` scans them.

use super::jsc::{NPath, J};
use super::recast::ast::{NodeId, V};

/// `namedTypes.Expression.check` for ast-types' own definitions.
pub fn is_ast_expression(ty: &str) -> bool {
    matches!(
        ty,
        "Identifier"
            | "FunctionExpression"
            | "ThisExpression"
            | "ArrayExpression"
            | "ObjectExpression"
            | "Literal"
            | "SequenceExpression"
            | "UnaryExpression"
            | "BinaryExpression"
            | "AssignmentExpression"
            | "MemberExpression"
            | "UpdateExpression"
            | "LogicalExpression"
            | "ConditionalExpression"
            | "NewExpression"
            | "CallExpression"
            | "ArrowFunctionExpression"
            | "YieldExpression"
            | "GeneratorExpression"
            | "ComprehensionExpression"
            | "ClassExpression"
            | "Super"
            | "TaggedTemplateExpression"
            | "TemplateLiteral"
            | "MetaProperty"
            | "AwaitExpression"
            | "ImportExpression"
            | "ChainExpression"
            | "OptionalCallExpression"
            | "OptionalMemberExpression"
            | "PrivateName"
            | "RecordExpression"
            | "TupleExpression"
            | "JSXIdentifier"
            | "JSXExpressionContainer"
            | "JSXElement"
            | "JSXFragment"
            | "JSXMemberExpression"
            | "JSXText"
            | "TypeCastExpression"
            | "DoExpression"
            | "BindExpression"
            | "ParenthesizedExpression"
            | "DirectiveLiteral"
            | "StringLiteral"
            | "NumericLiteral"
            | "BigIntLiteral"
            | "DecimalLiteral"
            | "NullLiteral"
            | "BooleanLiteral"
            | "RegExpLiteral"
            | "Import"
            | "V8IntrinsicIdentifier"
            | "TopicReference"
            | "TSAsExpression"
            | "TSTypeCastExpression"
            | "TSSatisfiesExpression"
            | "TSNonNullExpression"
            | "TSTypeParameter"
            | "TSTypeAssertion"
            | "TSInstantiationExpression"
    )
}

/// `namedTypes.Function.check`.
pub fn is_ast_function(ty: &str) -> bool {
    matches!(ty, "FunctionDeclaration" | "FunctionExpression" | "ArrowFunctionExpression" | "ObjectMethod" | "ClassMethod" | "ClassPrivateMethod")
}

/// `namedTypes.Pattern.check`.
fn is_ast_pattern(ty: &str) -> bool {
    matches!(
        ty,
        "Identifier"
            | "RestElement"
            | "SpreadElementPattern"
            | "PropertyPattern"
            | "ObjectPattern"
            | "ArrayPattern"
            | "AssignmentPattern"
            | "SpreadPropertyPattern"
            | "PrivateName"
            | "JSXIdentifier"
            | "TSAsExpression"
            | "TSSatisfiesExpression"
            | "TSNonNullExpression"
            | "TSTypeParameter"
            | "TSTypeAssertion"
            | "TSParameterProperty"
    )
}

/// A node that establishes a value scope (`ScopeType`).
pub fn is_scope_node(ty: &str) -> bool {
    matches!(ty, "Program" | "CatchClause") || is_ast_function(ty)
}

/// Bindings in scan order: (name, paths of the binding identifiers).
pub type Bindings = Vec<(String, Vec<NPath>)>;

fn add(b: &mut Bindings, name: &str, p: NPath) {
    if let Some(e) = b.iter_mut().find(|e| e.0 == name) {
        e.1.push(p);
    } else {
        b.push((name.to_string(), vec![p]));
    }
}

impl J {
    /// `path.scope.path`: the nearest scope node at or above `p`.
    pub fn scope_of(&self, p: &NPath) -> Option<NPath> {
        let mut cur = Some(p.clone());
        while let Some(c) = cur {
            if is_scope_node(self.ast.ty(c.node)) {
                return Some(c);
            }
            cur = c.parent_path();
        }
        None
    }

    /// The scope that encloses `scope` (`scope.parent`).
    pub fn parent_scope(&self, scope: &NPath) -> Option<NPath> {
        scope.parent_path().and_then(|p| self.scope_of(&p))
    }

    /// `path.scope.lookup(name)`: the path of the scope that declares it.
    pub fn lookup(&self, p: &NPath, name: &str) -> Option<NPath> {
        let mut scope = self.scope_of(p);
        while let Some(s) = scope {
            if self.bindings(&s).iter().any(|e| e.0 == name) {
                return Some(s);
            }
            scope = self.parent_scope(&s);
        }
        None
    }

    /// `scope.getBindings()[name] ?? []`.
    pub fn bindings_of(&self, scope: &NPath, name: &str) -> Vec<NPath> {
        self.bindings(scope).into_iter().find(|e| e.0 == name).map(|e| e.1).unwrap_or_default()
    }

    /// `scope.getBindings()`.
    pub fn bindings(&self, scope: &NPath) -> Bindings {
        let mut b = Bindings::new();
        if self.ast.is(scope.node, "CatchClause") {
            if let Some(param) = self.ast.child(scope.node, "param") {
                self.add_pattern(&scope.child("param", param, false), &mut b);
            }
        } else {
            self.scan_scope_node(scope, &mut b);
        }
        b
    }

    fn fe_id(&self, parent: NodeId, b: &mut Bindings, parent_path: &NPath) {
        if self.ast.is(parent, "FunctionExpression") {
            if let Some(id) = self.ast.child(parent, "id") {
                self.add_pattern(&parent_path.child("id", id, false), b);
            }
        }
    }

    /// `recursiveScanScope` for a node path.
    fn scan_scope_node(&self, p: &NPath, b: &mut Bindings) {
        if let Some(pp) = p.parent_path() {
            self.fe_id(pp.node, b, &pp);
        }
        let n = p.node;
        let ty = self.ast.ty(n);
        if is_ast_function(ty) {
            for (i, param) in self.ast.list(n, "params").into_iter().enumerate() {
                let _ = i;
                self.add_pattern(&p.child("params", param, true), b);
            }
            match self.ast.child(n, "body") {
                Some(body) => self.scan_child(&p.child("body", body, false), b),
                None => {}
            }
            // `recursiveScanScope(path.get("typeParameters"))` sees the
            // function as its parent, so a named function expression binds
            // its name a second time.
            self.fe_id(n, b, p);
        } else if matches!(ty, "TypeAlias" | "InterfaceDeclaration" | "TSTypeAliasDeclaration" | "TSInterfaceDeclaration") {
        } else if ty == "VariableDeclarator" {
            if let Some(id) = self.ast.child(n, "id") {
                self.add_pattern(&p.child("id", id, false), b);
            }
            if let Some(init) = self.ast.child(n, "init") {
                self.scan_child(&p.child("init", init, false), b);
            }
        } else if matches!(ty, "ImportSpecifier" | "ImportNamespaceSpecifier" | "ImportDefaultSpecifier") {
            if let Some(l) = self.ast.child(n, "local") {
                self.add_pattern(&p.child("local", l, false), b);
            }
        } else if !is_ast_expression(ty) && !super::recast::types::is_comment(ty) {
            let fields: Vec<(&'static str, V)> = self.ast.node(n).fields.clone();
            for (k, v) in fields {
                if k == "comments" || k == "extra" {
                    continue;
                }
                match v {
                    V::Node(c) => self.scan_child(&p.child(k, c, false), b),
                    V::Arr(a) => {
                        for x in a {
                            if let V::Node(c) = x {
                                self.scan_child(&p.child(k, c, true), b);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// `recursiveScanChild`.
    fn scan_child(&self, p: &NPath, b: &mut Bindings) {
        let n = p.node;
        let ty = self.ast.ty(n);
        if is_ast_expression(ty) {
            return;
        }
        if ty == "FunctionDeclaration" && self.ast.child(n, "id").is_some() {
            let id = self.ast.child(n, "id").unwrap();
            self.add_pattern(&p.child("id", id, false), b);
        } else if ty == "ClassDeclaration" && self.ast.child(n, "id").is_some() {
            let id = self.ast.child(n, "id").unwrap();
            self.add_pattern(&p.child("id", id, false), b);
        } else if matches!(ty, "InterfaceDeclaration" | "TSInterfaceDeclaration") {
        } else if is_scope_node(ty) {
            if ty == "CatchClause" {
                let param = self.ast.child(n, "param");
                if let Some(param) = param.filter(|&x| matches!(self.ast.ty(x), "Identifier" | "JSXIdentifier")) {
                    let name = self.ast.name(param).unwrap_or("").to_string();
                    let had = b.iter().any(|e| e.0 == name);
                    if let Some(body) = self.ast.child(n, "body") {
                        self.scan_scope_node(&p.child("body", body, false), b);
                    }
                    if !had {
                        b.retain(|e| e.0 != name);
                    }
                }
            }
        } else {
            self.scan_scope_node(p, b);
        }
    }

    /// `addPattern`.
    fn add_pattern(&self, p: &NPath, b: &mut Bindings) {
        let n = p.node;
        match self.ast.ty(n) {
            "Identifier" | "JSXIdentifier" => {
                let name = self.ast.name(n).unwrap_or("").to_string();
                add(b, &name, p.clone());
            }
            "AssignmentPattern" => {
                if let Some(l) = self.ast.child(n, "left") {
                    self.add_pattern(&p.child("left", l, false), b);
                }
            }
            "ObjectPattern" => {
                for prop in self.ast.list(n, "properties") {
                    let pp = p.child("properties", prop, true);
                    let pty = self.ast.ty(prop);
                    if is_ast_pattern(pty) {
                        self.add_pattern(&pp, b);
                    } else if matches!(pty, "Property" | "ObjectProperty") {
                        if let Some(v) = self.ast.child(prop, "value") {
                            self.add_pattern(&pp.child("value", v, false), b);
                        }
                    } else if pty == "SpreadProperty" {
                        if let Some(v) = self.ast.child(prop, "argument") {
                            self.add_pattern(&pp.child("argument", v, false), b);
                        }
                    }
                }
            }
            "ArrayPattern" => {
                for el in self.ast.list(n, "elements") {
                    let ep = p.child("elements", el, true);
                    let ety = self.ast.ty(el);
                    if is_ast_pattern(ety) {
                        self.add_pattern(&ep, b);
                    } else if ety == "SpreadElement" {
                        if let Some(v) = self.ast.child(el, "argument") {
                            self.add_pattern(&ep.child("argument", v, false), b);
                        }
                    }
                }
            }
            "PropertyPattern" => {
                if let Some(v) = self.ast.child(n, "pattern") {
                    self.add_pattern(&p.child("pattern", v, false), b);
                }
            }
            "SpreadElementPattern" | "RestElement" | "SpreadPropertyPattern" => {
                if let Some(v) = self.ast.child(n, "argument") {
                    self.add_pattern(&p.child("argument", v, false), b);
                }
            }
            _ => {}
        }
    }
}

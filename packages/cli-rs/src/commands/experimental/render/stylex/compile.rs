//! Find StyleX calls in a module (`create`, `keyframes`, `defineVars`),
//! evaluate their static arguments, and replace each with what the compiled
//! module holds.

use super::jseval::{first_line, module_bindings, Evaluator, JV};
use super::{Rule, StylexError};
use crate::json::{Map, Value};
use oxc::allocator::Allocator;
use oxc::ast::ast::{Argument, Declaration, Expression, ImportDeclarationSpecifier, ObjectExpression, ObjectPropertyKind, Statement, VariableDeclarationKind};
use oxc::ast_visit::{walk, Visit};
use oxc::parser::Parser;
use oxc::span::{GetSpan, SourceType};
use std::cell::RefCell;

/// A dynamic style value: `--x-<name>` set inline from an expression.
pub struct Inline {
    var_name: String,
    path: String,
    expr: String,
    unit: &'static str,
    /// `isSafeToSkipNullCheck(expr)`: the value is never null.
    safe: bool,
    /// `hasExplicitNullishFallback(expr)`.
    nullish_fallback: bool,
}

/// `isSafeToSkipNullCheck(expr)`.
fn safe_to_skip_null_check(e: &Expression) -> bool {
    match e {
        Expression::ParenthesizedExpression(p) => safe_to_skip_null_check(&p.expression),
        Expression::TemplateLiteral(_) | Expression::StringLiteral(_) | Expression::NumericLiteral(_) | Expression::BooleanLiteral(_) => true,
        Expression::BinaryExpression(b) => ["+", "-", "*", "/", "%", "**"].contains(&b.operator.as_str()),
        Expression::UnaryExpression(u) => ["-", "+"].contains(&u.operator.as_str()),
        Expression::ConditionalExpression(c) => safe_to_skip_null_check(&c.consequent) && safe_to_skip_null_check(&c.alternate),
        Expression::LogicalExpression(l) => match l.operator.as_str() {
            "??" | "||" => safe_to_skip_null_check(&l.left) || safe_to_skip_null_check(&l.right),
            "&&" => safe_to_skip_null_check(&l.left) && safe_to_skip_null_check(&l.right),
            _ => false,
        },
        _ => false,
    }
}

/// `hasExplicitNullishFallback(expr)`.
fn explicit_nullish_fallback(e: &Expression) -> bool {
    match e {
        Expression::ParenthesizedExpression(p) => explicit_nullish_fallback(&p.expression),
        Expression::NullLiteral(_) => true,
        Expression::Identifier(id) => id.name == "undefined",
        Expression::UnaryExpression(u) => u.operator.as_str() == "void",
        Expression::ConditionalExpression(c) => explicit_nullish_fallback(&c.consequent) || explicit_nullish_fallback(&c.alternate),
        Expression::LogicalExpression(l) => explicit_nullish_fallback(&l.left) || explicit_nullish_fallback(&l.right),
        _ => false,
    }
}

/// One dynamic namespace: its parameter text and inline values.
pub struct DynFn {
    params: String,
    inline: Vec<Inline>,
}

fn partial_obj<'a>(o: &'a ObjectExpression<'a>, ev: &Evaluator<'a, '_>, src: &str, key_path: &[String], inline: &mut Vec<Inline>) -> Result<Value, String> {
    let mut m = Map::new();
    for p in &o.properties {
        let p = match p {
            ObjectPropertyKind::ObjectProperty(p) if !p.method => p,
            ObjectPropertyKind::ObjectProperty(_) => return Err(super::jseval::OBJECT_METHOD.into()),
            ObjectPropertyKind::SpreadProperty(sp) => {
                if let Value::Object(more) = ev.eval(&sp.argument)?.to_value() {
                    for (k, v) in more {
                        m.insert(k, v);
                    }
                }
                continue;
            }
        };
        let mut key = ev.key(&p.key, p.computed)?;
        if key.starts_with("var(") && key.ends_with(')') && key_path.is_empty() {
            key = key[4..key.len() - 1].to_string();
        }
        if let Expression::ObjectExpression(inner) = &p.value {
            let mut kp = key_path.to_vec();
            kp.push(key.clone());
            let v = partial_obj(inner, ev, src, &kp, inline)?;
            m.insert(key, v);
            continue;
        }
        match ev.eval(&p.value) {
            Ok(v) => {
                m.insert(key, v.to_value());
            }
            Err(_) => {
                let mut full = key_path.to_vec();
                full.push(key.clone());
                let var_name = format!("--x-{}", if key_path.is_empty() { key.clone() } else { super::hash(&full.join("_")) });
                m.insert(key.clone(), Value::String(format!("var({var_name})")));
                let prop = full.iter().find(|k| !k.starts_with(':') && !k.starts_with('@') && *k != "default").cloned().unwrap_or(key.clone());
                let timed = ["animationDelay", "animationDuration", "transitionDelay", "transitionDuration"].contains(&prop.as_str());
                let unit = if timed || super::priorities_data::LENGTH_UNITS.contains(&prop.as_str()) { super::number_suffix_pub(&prop) } else { "" };
                let sp = p.value.span();
                inline.push(Inline {
                    var_name,
                    path: full.join("_"),
                    expr: src[sp.start as usize..sp.end as usize].to_string(),
                    unit,
                    safe: safe_to_skip_null_check(&p.value),
                    nullish_fallback: explicit_nullish_fallback(&p.value),
                });
            }
        }
    }
    Ok(Value::Object(m))
}

type CreateArg = (Map<String, Value>, Vec<(String, DynFn)>);

/// `evaluateStyleXCreateArg`: the namespaces, and the dynamic ones.
fn eval_create_arg<'a>(o: &'a ObjectExpression<'a>, ev: &Evaluator<'a, '_>, src: &str) -> Result<CreateArg, String> {
    let mut m = Map::new();
    let mut fns = vec![];
    for p in &o.properties {
        let ObjectPropertyKind::ObjectProperty(p) = p else {
            return Err("Object spreads are not allowed in create() calls.".into());
        };
        let key = ev.key(&p.key, p.computed)?;
        let dyn_body = match &p.value {
            Expression::ArrowFunctionExpression(f) => f.body.as_expression().map(|b| (f, b)),
            _ => None,
        };
        let Some((f, body)) = dyn_body else {
            m.insert(key, ev.eval(&p.value)?.to_value());
            continue;
        };
        let mut body = body;
        while let Expression::ParenthesizedExpression(pe) = body {
            body = &pe.expression;
        }
        let Expression::ObjectExpression(obj) = body else {
            m.insert(key, ev.eval(&p.value)?.to_value());
            continue;
        };
        // Parameters evaluate as unknown values inside the body.
        let mut inline = vec![];
        let saved = std::mem::take(&mut *ev.env.borrow_mut());
        let v = partial_obj(obj, ev, src, &[], &mut inline);
        *ev.env.borrow_mut() = saved;
        m.insert(key.clone(), v?);
        let ps = f.params.span;
        let mut params = src[ps.start as usize..ps.end as usize].to_string();
        if !params.starts_with('(') {
            params = format!("({params})");
        }
        fns.push((key, DynFn { params, inline }));
    }
    Ok((m, fns))
}

pub struct Compiled {
    pub source: String,
    pub rules: Vec<Rule>,
    /// Each constant `defineConsts` declares: its key and value.
    pub consts: Vec<(String, String)>,
}

fn q(s: &str) -> String {
    let mut o = String::new();
    crate::json::quote(&mut o, s);
    o
}

/// Compile every StyleX call of `source` (a module of the page). `None`
/// when the module has none.
pub fn compile_module(source: &str, file: &str, root: &str) -> Result<Option<Compiled>, StylexError> {
    if !source.contains("stylex") {
        return Ok(None);
    }
    let alloc = Allocator::default();
    let st = SourceType::from_path(file).unwrap_or_else(|_| SourceType::tsx()).with_jsx(true);
    let ret = Parser::new(&alloc, source, st).parse();
    if !ret.diagnostics.is_empty() {
        return Ok(None);
    }
    let program = &ret.program;
    let bindings = module_bindings(program);
    let canonical = super::vars::canonical_file_path(file, root);
    let mut ns: Vec<String> = vec![];
    let mut named: Vec<(String, String)> = vec![];
    let mut themes: Vec<(String, String, String)> = vec![];
    let mut create_names: Vec<String> = vec![];
    let mut replacements: Vec<(u32, u32, String)> = vec![];
    let mut theme_imports: Vec<(String, u32, String)> = vec![];
    for s in &program.body {
        let Statement::ImportDeclaration(d) = s else { continue };
        let src = d.source.value.as_str().unwrap_or("");
        if src == "@stylexjs/stylex" || src == "stylex" {
            for sp in d.specifiers.iter().flatten() {
                match sp {
                    ImportDeclarationSpecifier::ImportNamespaceSpecifier(n) => ns.push(n.local.name.to_string()),
                    ImportDeclarationSpecifier::ImportDefaultSpecifier(n) => ns.push(n.local.name.to_string()),
                    ImportDeclarationSpecifier::ImportSpecifier(n) => {
                        let imported = n.imported.name().to_string();
                        if imported == "create" {
                            create_names.push(n.local.name.to_string());
                        }
                        named.push((n.local.name.to_string(), imported));
                    }
                }
            }
        } else if let Some(theme_file) = theme_file(src, file) {
            let canon = super::vars::canonical_file_path(&theme_file, root);
            for sp in d.specifiers.iter().flatten() {
                if let ImportDeclarationSpecifier::ImportSpecifier(n) = sp {
                    themes.push((n.local.name.to_string(), canon.clone(), n.imported.name().to_string()));
                    theme_imports.push((n.local.name.to_string(), d.span.start, src.to_string()));
                }
            }
        }
    }
    if ns.is_empty() && named.is_empty() {
        return Ok(None);
    }
    let rules_cell: RefCell<Vec<Rule>> = RefCell::new(vec![]);
    let consts_cell: RefCell<Vec<(String, String)>> = RefCell::new(vec![]);
    let ev = Evaluator { bindings: &bindings, stylex_ns: &ns, stylex_named: &named, themes: &themes, rules: &rules_cell, env: RefCell::new(vec![]), resolving: RefCell::new(vec![]), used_themes: RefCell::new(vec![]) };
    let callee_is = |c: &Expression, name: &str| -> bool {
        match c {
            Expression::Identifier(id) => named.iter().any(|(l, i)| l == id.name.as_str() && i == name),
            Expression::StaticMemberExpression(m) => m.property.name == name && matches!(&m.object, Expression::Identifier(o) if ns.iter().any(|n| n == o.name.as_str())),
            _ => false,
        }
    };
    let compile_err = |r: String| StylexError(format!("compile:{}", first_line(&r)));
    // The theme objects `createTheme` declarations make, by name.
    let mut themes_made: Vec<(String, (String, String))> = vec![];
    // Top-level `keyframes`, `defineVars` and `createTheme` declarations.
    for s in &program.body {
        let v = match s {
            Statement::VariableDeclaration(v) => &**v,
            Statement::ExportDeclaration(e) => match &e.declaration {
                Declaration::VariableDeclaration(v) => &**v,
                _ => continue,
            },
            _ => continue,
        };
        if v.kind != VariableDeclarationKind::Const {
            continue;
        }
        for d in &v.declarations {
            let (Some(id), Some(Expression::CallExpression(c))) = (d.id.get_binding_identifier(), &d.init) else { continue };
            if callee_is(&c.callee, "defineVars") {
                let arg = c.arguments.first().and_then(|a| a.as_expression()).ok_or_else(|| compile_err("defineVars() should have 1 argument.".into()))?;
                let vars = ev.eval(arg).map_err(compile_err)?;
                let Value::Object(vars) = vars.to_value() else { return Err(compile_err("defineVars() can only accept an object.".into())) };
                let (text, rules) = super::vars::define_vars(&vars, &canonical, id.name.as_str()).map_err(|e| compile_err(e.0))?;
                rules_cell.borrow_mut().extend(rules);
                replacements.push((c.span.start, c.span.end, text));
            } else if callee_is(&c.callee, "defineMarker") {
                let marker = format!("{}{}", super::CLASS_NAME_PREFIX, super::hash(&format!("{canonical}//{}", id.name)));
                replacements.push((c.span.start, c.span.end, format!("{{{}: {}, $$css: true}}", q(&marker), q(&marker))));
            } else if callee_is(&c.callee, "defineConsts") {
                let arg = c.arguments.first().and_then(|a| a.as_expression()).ok_or_else(|| compile_err("defineConsts() should have 1 argument.".into()))?;
                let Value::Object(values) = ev.eval(arg).map_err(compile_err)?.to_value() else { return Err(compile_err("defineConsts() can only accept an object.".into())) };
                let export_id = format!("{canonical}//{}", id.name);
                let mut parts: Vec<String> = vec![];
                for (key, value) in &values {
                    let const_key = match key.strip_prefix("--") {
                        Some(k) => k.to_string(),
                        None => format!("{}{}", super::CLASS_NAME_PREFIX, super::hash(&format!("{export_id}.{key}"))),
                    };
                    let text = match value {
                        Value::String(v) => v.clone(),
                        Value::Number(n) => crate::json::js_number_to_string(n.as_f64().unwrap_or(0.0)),
                        other => crate::json::stringify(other, 0),
                    };
                    consts_cell.borrow_mut().push((const_key, text));
                    parts.push(format!("{}: {}", q(key), crate::json::stringify(value, 0)));
                }
                replacements.push((c.span.start, c.span.end, format!("{{{}}}", parts.join(", "))));
            } else if callee_is(&c.callee, "createTheme") {
                let vars_arg = c.arguments.first().and_then(|a| a.as_expression()).ok_or_else(|| compile_err("createTheme() should have 2 arguments.".into()))?;
                let over_arg = c.arguments.get(1).and_then(|a| a.as_expression()).ok_or_else(|| compile_err("createTheme() should have 2 arguments.".into()))?;
                let JV::Theme(theme_file, export) = ev.eval(vars_arg).map_err(compile_err)? else {
                    return Err(compile_err("Can only override variables theme created with defineVars().".into()));
                };
                let Value::Object(over) = ev.eval(over_arg).map_err(compile_err)?.to_value() else { return Err(compile_err("createTheme() can only accept an object.".into())) };
                let (text, class_map, rules) = super::vars::create_theme(&over, &theme_file, &export).map_err(|e| compile_err(e.0))?;
                rules_cell.borrow_mut().extend(rules);
                replacements.push((c.span.start, c.span.end, text));
                themes_made.push((id.name.to_string(), class_map));
            } else if callee_is(&c.callee, "positionTry") {
                let init = d.init.as_ref().unwrap();
                match ev.eval(init).map_err(compile_err)? {
                    JV::Str(name) => replacements.push((c.span.start, c.span.end, q(&name))),
                    _ => return Err(compile_err("positionTry() can only accept an object.".into())),
                }
            } else if callee_is(&c.callee, "keyframes") {
                let init = d.init.as_ref().unwrap();
                match ev.eval(init).map_err(compile_err)? {
                    JV::Str(name) => replacements.push((c.span.start, c.span.end, q(&name))),
                    _ => return Err(compile_err("keyframes() can only accept an object.".into())),
                }
            }
        }
    }
    struct Finder<'s> {
        is_create: &'s dyn Fn(&Expression) -> bool,
        calls: Vec<(u32, u32, *const ObjectExpression<'static>)>,
        /// The calls a statement inside another, or a function, holds:
        /// StyleX hoists their result to the module (`isProgramLevel`).
        nested: Vec<u32>,
        statements: usize,
        functions: usize,
        bad: Option<u32>,
    }
    impl<'a, 's> Visit<'a> for Finder<'s> {
        fn visit_statement(&mut self, st: &oxc::ast::ast::Statement<'a>) {
            self.statements += 1;
            walk::walk_statement(self, st);
            self.statements -= 1;
        }
        fn visit_function(&mut self, f: &oxc::ast::ast::Function<'a>, flags: oxc::semantic::ScopeFlags) {
            self.functions += 1;
            walk::walk_function(self, f, flags);
            self.functions -= 1;
        }
        fn visit_arrow_function_expression(&mut self, f: &oxc::ast::ast::ArrowFunctionExpression<'a>) {
            self.functions += 1;
            walk::walk_arrow_function_expression(self, f);
            self.functions -= 1;
        }
        fn visit_call_expression(&mut self, c: &oxc::ast::ast::CallExpression<'a>) {
            if (self.is_create)(&c.callee) {
                match c.arguments.first() {
                    Some(Argument::ObjectExpression(o)) if c.arguments.len() == 1 => {
                        if self.functions > 0 || self.statements > 1 {
                            self.nested.push(c.span.start);
                        }
                        self.calls.push((c.span.start, c.span.end, (&**o) as *const ObjectExpression<'a> as *const ObjectExpression<'static>));
                    }
                    _ => self.bad = Some(c.span.start),
                }
                return;
            }
            walk::walk_call_expression(self, c);
        }
    }
    let is_create = |c: &Expression| callee_is(c, "create") || matches!(c, Expression::Identifier(id) if create_names.iter().any(|n| n == id.name.as_str()));
    let mut f = Finder { is_create: &is_create, calls: vec![], nested: vec![], statements: 0, functions: 0, bad: None };
    f.visit_program(program);
    if f.bad.is_some() {
        return Err(compile_err("create() can only accept an object.".into()));
    }
    if f.calls.is_empty() && replacements.is_empty() {
        return Ok(None);
    }
    let mut rules: Vec<Rule> = vec![];
    let mut used_uids: Vec<String> = vec![];
    struct CreateData {
        start: u32,
        end: u32,
        namespaces: super::Namespaces,
        paths: Vec<Vec<(String, String)>>,
        fns: Vec<(String, DynFn)>,
        injected: Vec<Rule>,
        /// The top-level variable it is assigned to, and the declaration
        /// statement (with its declarator count) and whether it is exported.
        var: Option<(String, u32, u32, usize, bool)>,
    }
    let mut creates: Vec<CreateData> = vec![];
    for (start, end, ptr) in &f.calls {
        // SAFETY: the node lives in `alloc`, which outlives this loop.
        let obj: &ObjectExpression = unsafe { &*(*ptr as *const ObjectExpression) };
        let (namespaces_obj, fns) = eval_create_arg(obj, &ev, source).map_err(compile_err)?;
        let (namespaces, injected, paths) = super::create_set_with_paths(&namespaces_obj).map_err(|e| compile_err(e.0))?;
        for r in injected.iter().cloned() {
            if !rules.iter().any(|x| x.class == r.class) {
                rules.push(r);
            }
        }
        // Dynamic values declare their variables last.
        for (_, f) in &fns {
            for i in &f.inline {
                let pseudo_el = i.path.split('_').any(|p| p.starts_with("::"));
                let r = Rule { class: i.var_name.clone(), ltr: format!("@property {} {{ syntax: \"*\"; inherits: {};}}", i.var_name, if pseudo_el { "true" } else { "false" }), rtl: None, priority: 0.0 };
                if !rules.iter().any(|x| x.class == r.class) {
                    rules.push(r);
                }
            }
        }
        let mut var = None;
        for st in &program.body {
            let (v, exported) = match st {
                Statement::VariableDeclaration(v) => (&**v, false),
                Statement::ExportDeclaration(e) => match &e.declaration {
                    Declaration::VariableDeclaration(v) => (&**v, true),
                    _ => continue,
                },
                _ => continue,
            };
            for d in &v.declarations {
                if let (Some(id), Some(init)) = (d.id.get_binding_identifier(), &d.init) {
                    let sp = init.span();
                    if sp.start == *start && sp.end == *end {
                        let ssp = st.span();
                        var = Some((id.name.to_string(), ssp.start, ssp.end, v.declarations.len(), exported));
                    }
                }
            }
        }
        creates.push(CreateData { start: *start, end: *end, namespaces, paths, fns, injected, var });
    }
    // `stylex.props` calls known at build time, and the namespaces still read.
    let mut style_vars: std::collections::HashMap<String, super::props::StyleVar> = std::collections::HashMap::new();
    for c in &creates {
        if let Some((name, ..)) = &c.var {
            style_vars.insert(name.clone(), super::props::StyleVar { namespaces: c.namespaces.clone() });
        }
    }
    let props_names: Vec<String> = named.iter().filter(|(_, i)| i == "props").map(|(l, _)| l.clone()).collect();
    let skip: Vec<(u32, u32)> = creates.iter().map(|c| (c.start, c.end)).collect();
    let objects: std::collections::HashMap<String, super::props::Namespace> = themes_made.iter().map(|(n, (g, c))| (n.clone(), vec![(g.clone(), Some(c.clone()))])).collect();
    let marker_names: Vec<String> = named.iter().filter(|(_, i)| i == "defaultMarker").map(|(l, _)| l.clone()).collect();
    let pass = super::props::run(program, source, &ns, &props_names, &style_vars, &skip, &objects, &marker_names);
    replacements.extend(pass.edits.iter().cloned());
    // Each `defaultMarker()` becomes its marker object, where no props call
    // that holds it compiled whole.
    struct Markers<'n> {
        is_marker: &'n dyn Fn(&oxc::ast::ast::CallExpression) -> bool,
        found: Vec<(u32, u32)>,
    }
    impl<'a, 'n> Visit<'a> for Markers<'n> {
        fn visit_call_expression(&mut self, c: &oxc::ast::ast::CallExpression<'a>) {
            if (self.is_marker)(c) {
                self.found.push((c.span.start, c.span.end));
            }
            walk::walk_call_expression(self, c);
        }
    }
    let is_marker = |c: &oxc::ast::ast::CallExpression| c.arguments.is_empty() && callee_is(&c.callee, "defaultMarker");
    let mut markers = Markers { is_marker: &is_marker, found: vec![] };
    markers.visit_program(program);
    let marker = format!("{}-default-marker", super::CLASS_NAME_PREFIX);
    for (start, end) in markers.found {
        if replacements.iter().any(|(a, b, _)| *a <= start && end <= *b && a != b) || skip.iter().any(|(a, b)| *a <= start && end <= *b) {
            continue;
        }
        replacements.push((start, end, format!("{{{}: {}, $$css: true}}", q(&marker), q(&marker))));
    }
    for c in creates {
        let mut namespaces = c.namespaces.clone();
        let mut paths = c.paths.clone();
        if let Some((name, stmt_start, stmt_end, declarators, exported)) = &c.var {
            let keeps: Vec<&super::props::Keep> = pass.keep.iter().filter(|k| k.var == *name).collect();
            if !*exported && !keeps.iter().any(|k| k.namespace.is_none()) {
                if keeps.is_empty() {
                    if *declarators == 1 {
                        replacements.push((*stmt_start, *stmt_end, String::new()));
                    }
                    continue;
                }
                let mut kept_ns = vec![];
                let mut kept_paths = vec![];
                for ((ns_name, keys), p) in namespaces.into_iter().zip(paths.into_iter()) {
                    let ks: Vec<&&super::props::Keep> = keeps.iter().filter(|k| k.namespace.as_deref() == Some(ns_name.as_str())).collect();
                    if ks.is_empty() {
                        continue;
                    }
                    let keys = if ks.iter().any(|k| k.nulls.is_none()) {
                        keys
                    } else {
                        let nulls: Vec<&String> = ks.iter().flat_map(|k| k.nulls.iter().flatten()).collect();
                        keys.into_iter().filter(|(k, v)| v.is_some() || nulls.contains(&k)).collect()
                    };
                    kept_ns.push((ns_name, keys));
                    kept_paths.push(p);
                }
                namespaces = kept_ns;
                paths = kept_paths;
            }
        }
        let mut hoisted: Vec<String> = vec![];
        let text = compiled_with_fns(&namespaces, &paths, &c.fns, &c.injected, &mut |obj: String| {
            let name = uid("temp", source, &mut used_uids);
            hoisted.push(format!("const {name} = {obj};"));
            name
        });
        // A create inside a function or a nested statement is hoisted to
        // the module, as StyleX's `pathReplaceHoisted` does.
        let text = if f.nested.contains(&c.start) {
            let name = uid("styles", source, &mut used_uids);
            hoisted.push(format!("const {name} = {text};"));
            name
        } else {
            text
        };
        if !hoisted.is_empty() {
            let at = program.body.iter().map(|s| s.span()).find(|sp| sp.start <= c.start && c.end <= sp.end).map_or(c.start, |sp| sp.start);
            replacements.push((at, at, hoisted.join("\n") + "\n"));
        }
        replacements.push((c.start, c.end, text));
    }
    let mut all_rules = rules_cell.borrow().clone();
    for r in rules {
        if !all_rules.iter().any(|x| x.class == r.class) {
            all_rules.push(r);
        }
    }
    // An evaluated variable group keeps its module loaded once its names
    // are inlined (one bare import per source, before its declaration).
    let mut added: Vec<String> = vec![];
    for local in ev.used_themes.borrow().iter() {
        if let Some((_, at, src)) = theme_imports.iter().find(|(l, _, _)| l == local) {
            if !added.contains(src) {
                added.push(src.clone());
                replacements.push((*at, *at, format!("import {};", q(src))));
            }
        }
    }
    let mut out = source.to_string();
    replacements.sort_by(|a, b| b.0.cmp(&a.0));
    for (start, end, text) in replacements {
        out.replace_range(start as usize..end as usize, &text);
    }
    Ok(Some(Compiled { source: out, rules: all_rules, consts: consts_cell.into_inner() }))
}

/// The compiled namespaces, with each dynamic one as a function that
/// returns its static classes, its value-dependent classes, and the
/// inline variables.
fn compiled_with_fns(namespaces: &super::Namespaces, paths: &[Vec<(String, String)>], fns: &[(String, DynFn)], injected: &[Rule], hoist: &mut dyn FnMut(String) -> String) -> String {
    let parts: Vec<String> = namespaces
        .iter()
        .zip(paths)
        .map(|((name, keys), paths)| {
            let Some((_, f)) = fns.iter().find(|(n, _)| n == name) else {
                let mut inner: Vec<String> = keys.iter().map(|(k, v)| format!("{}: {}", q(k), v.as_ref().map(|c| q(c)).unwrap_or_else(|| "null".into()))).collect();
                inner.push("$$css: true".into());
                return format!("{}: {{{}}}", q(name), inner.join(", "));
            };
            let mut statics = vec![];
            let mut dynamics = vec![];
            for (k, v) in keys {
                let classes: Vec<&str> = v.as_deref().map(|c| c.split(' ').collect()).unwrap_or_default();
                let mut is_static = true;
                let mut exprs = vec![];
                for (i, cls) in classes.iter().enumerate() {
                    let with_space = if i == classes.len() - 1 { cls.to_string() } else { format!("{cls} ") };
                    let path = paths.iter().find(|(c, _)| c == cls).map(|(_, p)| p.as_str());
                    let mut found = f.inline.iter().find(|d| Some(d.path.as_str()) == path);
                    if found.is_none() && f.inline.iter().any(|d| d.nullish_fallback) {
                        // A class whose rule reads a variable an explicitly
                        // nullable value sets.
                        if let Some(rule) = injected.iter().find(|r| r.class == **cls) {
                            let re = regress::Regex::new(r"var\((--x-[^,)]+)[^)]*\)").unwrap();
                            for m in re.find_iter(&rule.ltr) {
                                let var = &rule.ltr[m.group(1).unwrap()];
                                if let Some(d) = f.inline.iter().find(|d| d.nullish_fallback && d.var_name == var) {
                                    found = Some(d);
                                    break;
                                }
                            }
                        }
                    }
                    match found {
                        Some(d) if !d.safe => {
                            is_static = false;
                            exprs.push(format!("(({e}) != null ? {c} : ({e}))", e = d.expr, c = q(&with_space)));
                        }
                        _ => exprs.push(q(&with_space)),
                    }
                }
                let joined = if exprs.is_empty() { "\"\"".to_string() } else { exprs.join(" + ") };
                if is_static {
                    statics.push(format!("{}: {joined}", q(k)));
                } else {
                    dynamics.push(format!("{}: {joined}", q(k)));
                }
            }
            let inline: Vec<String> = f
                .inline
                .iter()
                .map(|d| {
                    let e = if d.unit.is_empty() {
                        format!("(({e}) != null ? ({e}) : undefined)", e = d.expr)
                    } else {
                        format!("((val) => typeof val === \"number\" ? val + {u} : val != null ? val : undefined)({e})", u = q(d.unit), e = d.expr)
                    };
                    format!("{}: {e}", q(&d.var_name))
                })
                .collect();
            let mut arr = vec![];
            if !statics.is_empty() {
                statics.push("\"$$css\": true".into());
                arr.push(hoist(format!("{{{}}}", statics.join(", "))));
            }
            if !dynamics.is_empty() {
                dynamics.push("$$css: true".into());
                arr.push(format!("{{{}}}", dynamics.join(", ")));
            }
            let inline_obj = format!("{{{}}}", inline.join(", "));
            let body = if arr.is_empty() {
                format!("({inline_obj})")
            } else {
                arr.push(inline_obj);
                format!("[{}]", arr.join(", "))
            };
            format!("{}: {} => {body}", q(name), f.params)
        })
        .collect();
    format!("{{{}}}", parts.join(", "))
}

/// The variable-group file an import names (`*.stylex`, `*.stylex.ts`, ...),
/// resolved from the importing file.
fn theme_file(spec: &str, from: &str) -> Option<String> {
    const EXT: [&str; 6] = [".js", ".ts", ".tsx", ".jsx", ".mjs", ".cjs"];
    let matches = ["", ".js", ".ts", ".tsx", ".jsx", ".mjs", ".cjs"].iter().any(|e| spec.ends_with(&format!(".stylex{e}")));
    if !matches {
        return None;
    }
    if !spec.starts_with('.') {
        let ext = crate::discovery::nodepath::extname(spec);
        let base = if EXT.contains(&ext.as_str()) { &spec[..spec.len() - ext.len()] } else { spec };
        let mut cands = vec![spec.to_string()];
        cands.extend(EXT.iter().map(|e| format!("{base}{e}")));
        return cands.into_iter().find_map(|c| match crate::js::resolve::resolve(&c, std::path::Path::new(from), crate::js::resolve::Mode::Esm) {
            Ok(crate::js::resolve::Resolved::File(f)) => Some(f.to_string_lossy().to_string()),
            _ => None,
        });
    }
    let ext = crate::discovery::nodepath::extname(spec);
    let base = if EXT.contains(&ext.as_str()) { &spec[..spec.len() - ext.len()] } else { spec };
    let dir = crate::discovery::nodepath::dirname(from);
    let mut cands = vec![spec.to_string()];
    cands.extend(EXT.iter().map(|e| format!("{base}{e}")));
    cands.into_iter().map(|c| crate::discovery::nodepath::resolve(&[&dir, &c])).find(|p| crate::discovery::nodepath::is_file(p))
}

/// Babel's `scope.generateUidIdentifier(base)`: `_temp`, `_temp2`, ... a name
/// the module does not use yet.
fn uid(base: &str, source: &str, used: &mut Vec<String>) -> String {
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("_{base}") } else { format!("_{base}{n}") };
        n += 1;
        let taken = used.contains(&name) || regress::Regex::new(&format!(r"(?<![\w$]){name}(?![\w$])")).unwrap().find(source).is_some();
        if !taken {
            used.push(name.clone());
            return name;
        }
    }
}

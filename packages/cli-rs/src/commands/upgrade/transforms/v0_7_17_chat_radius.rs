//! v0.7.17 `preserve-chat-radius`: keep a theme's chat corners after
//! `--radius-chat` follows the container radius.

use super::lhelp::*;
use crate::commands::upgrade::jsc::*;
use crate::commands::upgrade::jsre;
use crate::commands::upgrade::transforms::common::{imported_components, resolve_imported_component, ImportedComponents, PropOptions};
use crate::json::js_number_to_string;
use serde_json::Value;

const ASTRYX_MODULE: &str = "^@(astryxdesign|xds)\\/";
const ASTRYX_THEME_MODULE: &str = "^@(astryxdesign|xds)\\/theme-";
const PROJECT_MODULE: &str = "^(\\.{1,2}\\/|\\/|@\\/|~\\/|#)";
const TOKEN: &str = "--radius-chat";
const PREVIOUS_CHAT_RADIUS: f64 = 28.0;

const TODO_COMMENT: &str = " TODO(astryx upgrade): --radius-chat now follows the container radius, and a radius scale no longer sets it. To keep the previous chat corners, add \"--radius-chat\" to this theme's tokens: 28px, or the page step of its radius scale (base × 7 × multiplier, in px). Add the page step of each adaptation rule's radius scale to that rule's tokens too. ";

const BASE_RULES_SENTENCE: &str = "If the base has an adaptation rule with a radius scale, add a rule with the same condition here whose tokens set \"--radius-chat\" to that rule's page step (base × 7 × multiplier, in px, completed from the theme's radius scale). ";

fn todo_extends_comment() -> String {
    format!(" TODO(astryx upgrade): --radius-chat now follows the container radius, and this theme extends a theme this upgrade does not migrate. To keep its previous chat corners, add \"--radius-chat\" to its tokens: the base theme's own --radius-chat, else 28px, or the page step of the base's radius scale (base × 7 × multiplier, in px). {}", BASE_RULES_SENTENCE)
}

fn todo_extends_rules_comment() -> String {
    format!(" TODO(astryx upgrade): --radius-chat now follows the container radius, and this theme extends a theme this upgrade does not migrate, whose radius scale no longer sets it. {}", BASE_RULES_SENTENCE)
}

const TODO_BASE_RULES_COMMENT: &str = " TODO(astryx upgrade): --radius-chat now follows the container radius, and this theme's radius scale also completes its base theme's adaptation rules. If the base has a rule with a radius scale, add a rule with the same condition here whose tokens set \"--radius-chat\" to that rule's page step, completed from this theme's scale (base × 7 × multiplier, in px). ";

const DEFINE_TODO_STEP: &str = "add '--radius-chat' to its tokens (28px, or the page step of its radius scale) and the page step of each adaptation rule's radius scale to that rule's tokens";

fn key_name_of(j: &J, node: usize) -> Option<String> {
    if j.ast.flag(node, "computed") {
        return None;
    }
    let key = j.ast.child(node, "key")?;
    match j.ast.ty(key) {
        "Identifier" => j.ast.name(key).map(|s| s.to_string()),
        "StringLiteral" | "Literal" => j.ast.get(key, "value").as_str().map(|s| s.to_string()),
        _ => None,
    }
}

fn is_spread(j: &J, p: usize) -> bool {
    matches!(j.ast.ty(p), "SpreadElement" | "SpreadProperty" | "RestElement")
}

fn find_property(j: &J, object: usize, name: &str) -> Option<usize> {
    j.ast.list(object, "properties").into_iter().find(|&p| matches!(j.ast.ty(p), "ObjectProperty" | "Property") && key_name_of(j, p).as_deref() == Some(name))
}

fn has_spread(j: &J, object: usize) -> bool {
    j.ast.list(object, "properties").into_iter().any(|p| is_spread(j, p))
}

fn unwrap(j: &J, node: Option<usize>) -> Option<usize> {
    let mut cur = node;
    while let Some(c) = cur {
        if matches!(j.ast.ty(c), "TSAsExpression" | "TSSatisfiesExpression" | "TSNonNullExpression" | "ParenthesizedExpression") {
            cur = j.ast.child(c, "expression");
        } else {
            break;
        }
    }
    cur
}

fn is_object(j: &J, node: Option<usize>) -> bool {
    unwrap(j, node).map(|n| j.ast.is(n, "ObjectExpression")).unwrap_or(false)
}

fn value_of(j: &J, property: usize) -> Option<usize> {
    j.ast.child(property, "value")
}

fn numeric_literal(j: &J, node: Option<usize>) -> Option<f64> {
    let v = unwrap(j, node)?;
    match j.ast.ty(v) {
        "NumericLiteral" | "Literal" => j.ast.get(v, "value").as_num(),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Scale {
    base: f64,
    multiplier: f64,
}

#[derive(Clone, Copy, Default)]
struct Fallback {
    base: Option<f64>,
    multiplier: Option<f64>,
}

/// A radius scale's `base` and `multiplier`, completed from `fallback`.
fn read_scale(j: &J, node: Option<usize>, fallback: Fallback) -> Option<Scale> {
    let scale = unwrap(j, node)?;
    if !j.ast.is(scale, "ObjectExpression") || has_spread(j, scale) {
        return None;
    }
    let field = |name: &str, fb: Option<f64>| match find_property(j, scale, name) {
        Some(p) => numeric_literal(j, value_of(j, p)),
        None => fb,
    };
    let base = field("base", fallback.base)?;
    let multiplier = field("multiplier", fallback.multiplier)?;
    Some(Scale { base, multiplier })
}

/// `Math.round`.
fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

fn page_step(s: Scale) -> f64 {
    js_round(s.base * 7.0 * s.multiplier)
}

fn px(n: f64) -> String {
    format!("{}px", js_number_to_string(n))
}

enum Rules {
    None,
    Unreadable,
    Values(Vec<usize>),
}

/// The adaptation rules of a config.
fn read_rules(j: &J, config: usize) -> Rules {
    let adaptations = match find_property(j, config, "adaptations") {
        Some(a) => a,
        None => return Rules::None,
    };
    let value = match unwrap(j, value_of(j, adaptations)) {
        Some(v) if j.ast.is(v, "ObjectExpression") && !has_spread(j, v) => v,
        _ => return Rules::Unreadable,
    };
    let rules = match find_property(j, value, "rules") {
        Some(r) => r,
        None => return Rules::None,
    };
    let list = match unwrap(j, value_of(j, rules)) {
        Some(l) if j.ast.is(l, "ArrayExpression") => l,
        _ => return Rules::Unreadable,
    };
    let mut values = vec![];
    for rule in j.ast.list_opt(list, "elements") {
        let rule_object = match unwrap(j, rule) {
            Some(r) if j.ast.is(r, "ObjectExpression") && !has_spread(j, r) => r,
            _ => return Rules::Unreadable,
        };
        let rule_value = match find_property(j, rule_object, "value") {
            Some(v) => v,
            None => continue,
        };
        let value_object = match unwrap(j, value_of(j, rule_value)) {
            Some(v) if j.ast.is(v, "ObjectExpression") && !has_spread(j, v) => v,
            _ => return Rules::Unreadable,
        };
        if let Some(t) = find_property(j, value_object, "tokens") {
            if !is_object(j, value_of(j, t)) {
                return Rules::Unreadable;
            }
        }
        values.push(value_object);
    }
    Rules::Values(values)
}

/// Put `'--radius-chat': value` first in the object's tokens, or give the
/// object tokens.
fn add_token(j: &mut J, object: usize, value: &str) {
    let k = j.string_literal(TOKEN);
    let v = j.string_literal(value);
    let entry = obj_prop(j, k, v);
    if let Some(tp) = find_property(j, object, "tokens") {
        let tokens = unwrap(j, value_of(j, tp)).unwrap();
        let mut ps = j.ast.list(tokens, "properties");
        ps.insert(0, entry);
        j.ast.set_list(tokens, "properties", ps);
    } else {
        let id = j.identifier("tokens");
        let o = obj_expr(j, vec![entry]);
        let p = obj_prop(j, id, o);
        let mut ps = j.ast.list(object, "properties");
        ps.push(p);
        j.ast.set_list(object, "properties", ps);
    }
}

/// Attach a TODO to the enclosing statement, or to the export that holds it.
fn add_todo(j: &mut J, from: &NPath, text: &str) {
    let mut path = Some(from.clone());
    while let Some(p) = &path {
        if type_matches(j.ast.ty(p.node), "Statement") {
            break;
        }
        path = p.parent_path();
    }
    let mut path = match path {
        Some(p) => p,
        None => return,
    };
    if let Some(pp) = path.parent_path() {
        if matches!(j.ast.ty(pp.node), "ExportNamedDeclaration" | "ExportDefaultDeclaration") {
            path = pp;
        }
    }
    let host = path.node;
    let mut cs = comments_of(j, host).unwrap_or_default();
    if cs.iter().any(|&c| j.ast.str_of(c, "value") == Some(text)) {
        set_comments(j, host, cs);
        return;
    }
    let c = comment(j, true, text, true, false);
    cs.push(c);
    set_comments(j, host, cs);
}

#[derive(PartialEq, Clone, Copy)]
enum Base {
    Astryx,
    Project,
    Other,
}

struct Ctx<'a> {
    imports: &'a ImportedComponents,
    opts: &'a PropOptions<'a>,
}

impl Ctx<'_> {
    fn is_define_theme(&self, j: &J, callee: Option<usize>, path: &NPath) -> bool {
        callee.map(|c| resolve_imported_component(j, c, path, self.imports, self.opts).is_some()).unwrap_or(false)
    }

    /// Classify the theme an `extends` value names.
    fn classify_base(&self, j: &J, node: Option<usize>, scope_path: &NPath, depth: usize) -> Base {
        let value = match unwrap(j, node) {
            Some(v) if depth <= 4 => v,
            _ => return Base::Other,
        };
        if j.ast.is(value, "CallExpression") {
            return if self.is_define_theme(j, j.ast.child(value, "callee"), scope_path) { Base::Project } else { Base::Other };
        }
        let name = match j.ast.ty(value) {
            "Identifier" => j.ast.name(value).map(|s| s.to_string()),
            "MemberExpression" if !j.ast.flag(value, "computed") => j.ast.child(value, "object").filter(|&o| j.ast.is(o, "Identifier")).and_then(|o| j.ast.name(o).map(|s| s.to_string())),
            _ => None,
        };
        let name = match name {
            Some(n) => n,
            None => return Base::Other,
        };
        let scope = match j.lookup(scope_path, &name) {
            Some(s) => s,
            None => return Base::Other,
        };
        let binding = match j.bindings_of(&scope, &name).into_iter().next() {
            Some(b) => b,
            None => return Base::Other,
        };
        let declaration = match binding.parent_path() {
            Some(d) => d,
            None => return Base::Other,
        };
        let dty = j.ast.ty(declaration.node);
        if matches!(dty, "ImportSpecifier" | "ImportDefaultSpecifier" | "ImportNamespaceSpecifier") {
            let source = declaration.parent_path().and_then(|d| source_value(j, d.node));
            let source = match source {
                Some(s) => s,
                None => return Base::Other,
            };
            if jsre::test(ASTRYX_THEME_MODULE, "u", &source) {
                return Base::Astryx;
            }
            return if jsre::test(PROJECT_MODULE, "u", &source) { Base::Project } else { Base::Other };
        }
        if dty == "VariableDeclarator" && j.ast.is(value, "Identifier") && j.ast.child(declaration.node, "id") == Some(binding.node) {
            return self.classify_base(j, j.ast.child(declaration.node, "init"), &declaration, depth + 1);
        }
        Base::Other
    }
}

/// What `migrateConfig` does with what it finds.
trait Edits {
    fn token(&mut self, j: &mut J, object: usize, value: &str);
    fn todo(&mut self, j: &mut J, text: &str);
    fn base(&mut self, j: &J, node: Option<usize>) -> Base;
}

/// Migrate one theme config. Returns whether it needs a change.
fn migrate_config(j: &mut J, config: usize, edits: &mut dyn Edits) -> bool {
    if has_spread(j, config) {
        edits.todo(j, TODO_COMMENT);
        return true;
    }
    let tokens_property = find_property(j, config, "tokens");
    if let Some(tp) = tokens_property {
        if !is_object(j, value_of(j, tp)) {
            edits.todo(j, TODO_COMMENT);
            return true;
        }
    }
    let tokens = tokens_property.and_then(|tp| unwrap(j, value_of(j, tp)));
    let radius = find_property(j, config, "radius");
    let extends_property = find_property(j, config, "extends");
    let extends_theme = extends_property.is_some();
    let base = extends_property.map(|e| {
        let v = unwrap(j, value_of(j, e));
        edits.base(j, v)
    });
    // `null` without a radius; `undefined` when unreadable.
    let scale = radius.map(|r| read_scale(j, value_of(j, r), Fallback::default()));
    let rules = read_rules(j, config);
    let sets_token = tokens.map(|t| find_property(j, t, TOKEN).is_some()).unwrap_or(false);
    let mut changed = false;

    if radius.is_some() && matches!(scale, Some(None)) {
        edits.todo(j, TODO_COMMENT);
        changed = true;
    } else if !sets_token && (radius.is_some() || !extends_theme) {
        let step = match scale {
            Some(Some(s)) => page_step(s),
            _ => PREVIOUS_CHAT_RADIUS,
        };
        edits.token(j, config, &px(step));
        changed = true;
    } else if radius.is_none() && base == Some(Base::Other) {
        let text = if sets_token { todo_extends_rules_comment() } else { todo_extends_comment() };
        edits.todo(j, &text);
        changed = true;
    }
    if radius.is_some() && extends_theme && base != Some(Base::Astryx) {
        edits.todo(j, TODO_BASE_RULES_COMMENT);
        changed = true;
    }

    match rules {
        Rules::Unreadable => {
            edits.todo(j, TODO_COMMENT);
            changed = true;
        }
        Rules::None => {}
        Rules::Values(values) => {
            for value in values {
                let rule_radius = match find_property(j, value, "radius") {
                    Some(r) => r,
                    None => continue,
                };
                let rule_tokens = find_property(j, value, "tokens").and_then(|t| unwrap(j, value_of(j, t)));
                if let Some(rt) = rule_tokens {
                    if find_property(j, rt, TOKEN).is_some() {
                        continue;
                    }
                }
                let own = match scale {
                    Some(Some(s)) => Some(s),
                    _ => None,
                };
                let fallback = if extends_theme && own.is_none() {
                    Fallback::default()
                } else {
                    own.map(|s| Fallback { base: Some(s.base), multiplier: Some(s.multiplier) }).unwrap_or_default()
                };
                match read_scale(j, value_of(j, rule_radius), fallback) {
                    Some(rs) => {
                        edits.token(j, value, &px(page_step(rs)));
                        changed = true;
                    }
                    None => {
                        edits.todo(j, TODO_COMMENT);
                        changed = true;
                    }
                }
            }
        }
    }
    changed
}

/// A default-exported object the theme build reads as a theme.
fn is_theme_object(j: &J, node: Option<usize>) -> bool {
    let object = match unwrap(j, node) {
        Some(o) if j.ast.is(o, "ObjectExpression") => o,
        _ => return false,
    };
    let name = find_property(j, object, "name").and_then(|n| unwrap(j, value_of(j, n)));
    let has_name = name.map(|v| j.ast.is(v, "StringLiteral") || (j.ast.is(v, "Literal") && j.ast.get(v, "value").as_str().is_some())).unwrap_or(false);
    let tokens = find_property(j, object, "tokens");
    has_name && (tokens.map(|t| is_object(j, value_of(j, t))).unwrap_or(false) || find_property(j, object, "extends").is_some())
}

fn line_of(j: &J, n: usize) -> Option<usize> {
    j.ast.node(n).loc.as_ref().map(|l| l.start.line)
}

struct DefineEdits<'a, 'b> {
    ctx: &'a Ctx<'b>,
    call_path: NPath,
    config: usize,
    at: String,
    steps: &'a mut Vec<String>,
}

impl Edits for DefineEdits<'_, '_> {
    fn token(&mut self, j: &mut J, object: usize, value: &str) {
        add_token(j, object, value);
        self.steps.push(if object == self.config {
            format!("add '--radius-chat': '{}' to the tokens of {}", value, self.at)
        } else {
            format!("add '--radius-chat': '{}' to the tokens of the adaptation rule with that radius scale in {}", value, self.at)
        });
    }
    fn todo(&mut self, j: &mut J, text: &str) {
        add_todo(j, &self.call_path, text);
        self.steps.push(format!("in {}, {}", self.at, DEFINE_TODO_STEP));
    }
    fn base(&mut self, j: &J, node: Option<usize>) -> Base {
        self.ctx.classify_base(j, node, &self.call_path, 0)
    }
}

struct ExportEdits<'a, 'b> {
    ctx: &'a Ctx<'b>,
    export_path: NPath,
    config: usize,
    steps: &'a mut Vec<String>,
}

impl Edits for ExportEdits<'_, '_> {
    fn token(&mut self, _j: &mut J, object: usize, value: &str) {
        self.steps.push(if object == self.config {
            format!("add '--radius-chat': '{}' to its tokens", value)
        } else {
            format!("add '--radius-chat': '{}' to the tokens of the adaptation rule with that radius scale", value)
        });
    }
    fn todo(&mut self, _j: &mut J, _text: &str) {
        self.steps.push(DEFINE_TODO_STEP.to_string());
    }
    fn base(&mut self, j: &J, node: Option<usize>) -> Base {
        self.ctx.classify_base(j, node, &self.export_path, 0)
    }
}

pub fn preserve_chat_radius(source: &str, path: &str, _o: &Value) -> TResult {
    if !jsre::test("defineTheme|export\\s+default", "u", source) {
        return Ok(None);
    }
    let mut j = parse_file(source, path)?;
    let mi = |s: &str| jsre::test(ASTRYX_MODULE, "u", s);
    let norm = |s: &str| s.to_string();
    let comps: &[(&str, &[&str])] = &[("defineTheme", &[])];
    let opts = PropOptions { matches_import: &mi, components: comps, normalize: &norm };
    let imports = imported_components(&j, &opts);
    let ctx = Ctx { imports: &imports, opts: &opts };
    let mut changed = false;
    let mut define_steps: Vec<String> = vec![];

    for call_path in j.find("CallExpression") {
        let callee = j.ast.child(call_path.node, "callee");
        if !ctx.is_define_theme(&j, callee, &call_path) {
            continue;
        }
        let line = line_of(&j, call_path.node).map(|l| l.to_string()).unwrap_or_else(|| "undefined".into());
        let first = j.ast.list_opt(call_path.node, "arguments").into_iter().next().flatten();
        let config = match unwrap(&j, first) {
            Some(c) if j.ast.is(c, "ObjectExpression") => c,
            _ => {
                add_todo(&mut j, &call_path, TODO_COMMENT);
                define_steps.push(format!("set --radius-chat in the theme passed to the defineTheme() call on line {}", line));
                changed = true;
                continue;
            }
        };
        let at = format!("the defineTheme() call on line {}", line);
        let mut edits = DefineEdits { ctx: &ctx, call_path: call_path.clone(), config, at, steps: &mut define_steps };
        changed = migrate_config(&mut j, config, &mut edits) || changed;
    }

    let mut steps: Vec<String> = vec![];
    let mut line: Option<usize> = None;
    for export_path in j.find("ExportDefaultDeclaration") {
        let config = unwrap(&j, j.ast.child(export_path.node, "declaration"));
        if !is_theme_object(&j, config) {
            continue;
        }
        let config = config.unwrap();
        let mut edits = ExportEdits { ctx: &ctx, export_path: export_path.clone(), config, steps: &mut steps };
        if migrate_config(&mut j, config, &mut edits) {
            line = line.or_else(|| line_of(&j, export_path.node));
        }
    }
    if !steps.is_empty() {
        let mut unique: Vec<String> = vec![];
        for s in steps {
            if !unique.contains(&s) {
                unique.push(s);
            }
        }
        let mut message = format!("--radius-chat now follows the container radius. The default export looks like a theme, but nothing proves it is an Astryx theme, so it is unchanged. If it is a theme, keep its chat corners: {}.", unique.join("; "));
        if !define_steps.is_empty() {
            message.push_str(&format!(" This file's defineTheme() themes were not edited either, so {}; or run the upgrade again once the default export is migrated.", define_steps.join("; ")));
        }
        return Err(CodemodError::manual(message, line));
    }
    done(&j, changed)
}

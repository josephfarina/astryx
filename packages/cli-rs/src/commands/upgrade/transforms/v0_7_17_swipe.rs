//! v0.7.17 `migrate-item-swipe-actions-to-swipe`: `swipeActions={X}` and
//! `swipeBehavior` on Item and ListItem become `swipe={NAME}`, with
//! `const NAME = createSwipe(X)` defined once at module scope or in
//! `useMemo`.

use super::lhelp::*;
use crate::commands::upgrade::jsc::*;
use crate::commands::upgrade::jsre;
use crate::commands::upgrade::recast::V;
use crate::commands::upgrade::transforms::common::{imported_components, resolve_imported_component, PropOptions};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const CORE_IMPORT_RE: &str = "^@(astryxdesign|xds)\\/core(?:\\/|$)";
const SWIPE_SOURCE: &str = "@astryxdesign/core/Swipe";
const VALUE_COMMENT: &str = " TODO(astryx upgrade): swipeActions and swipeBehavior are deprecated (DEP-0017). Pass swipe={createSwipe({leading, trailing, swipeBehavior})} instead, with an id on each action; this swipeActions value does not show every entry as an object literal, so it was left unchanged. ";
const SPREAD_COMMENT: &str = " TODO(astryx upgrade): swipeActions and swipeBehavior are deprecated (DEP-0017), and this row spreads props that may carry them, so it was left unchanged. Pass swipe={createSwipe({leading, trailing, swipeBehavior})} by hand. ";
const NAME_COMMENT: &str = " TODO(astryx upgrade): give each action here an id of its own instead of its side and place, such as 'trailing-0': a row keys its swipe on the ids (AST-057 DEC-10). ";
const BRANCH_NAME_COMMENT: &str = " TODO(astryx upgrade): give each action here an id of its own instead of its side and place, such as 'leading-0'. Give it the same id at the same side and place in both branches of the condition. A row keys its swipe on the ids, and an open row closes when they change (AST-057 DEC-10). ";
const BRANCH_KEY_COMMENT: &str = " TODO(astryx upgrade): swipeActions and swipeBehavior are deprecated (DEP-0017). A row keys its actions by their ids, and an open row closes when the key changes. This codemod migrates a condition only when it can read every id in both branches. The two keys must then stay equal, or apart, as they are now. It could not prove that here, so it left this unchanged: migrate it by hand (AST-057 DEC-10). ";
const PLACE_COMMENT: &str = " TODO(astryx upgrade): define this swipe once, at module scope or in useMemo, and read the row from the itemKey that onActivate receives (AST-057 DEC-10). Its actions read values this codemod cannot move. ";
const ITEM_PLACE_COMMENT: &str = " TODO(astryx upgrade): define this swipe once, at module scope or in useMemo (AST-057 DEC-10). Its actions read values this codemod cannot move, and an Item passes no itemKey to onActivate. So define it where those values live: move the row into a component of its own, or use a ListItem with an itemKey. ";
const SWIPE_PROPS: &[&str] = &["swipe", "swipeActions", "swipeBehavior"];
const SKIPPED_KEYS: &[&str] = &["loc", "start", "end", "range", "extra", "tokens", "comments", "leadingComments", "trailingComments", "original"];
const RUNS_CODE: &[&str] = &[
    "CallExpression",
    "OptionalCallExpression",
    "NewExpression",
    "TaggedTemplateExpression",
    "AwaitExpression",
    "YieldExpression",
    "AssignmentExpression",
    "UpdateExpression",
    "ImportExpression",
    "MemberExpression",
    "OptionalMemberExpression",
];
const FIXED_GLOBALS: &[&str] = &["undefined", "NaN", "Infinity"];
const DEPENDENCY_ARGUMENT: &[(&str, usize)] = &[("useCallback", 1), ("useEffect", 1), ("useImperativeHandle", 2), ("useInsertionEffect", 1), ("useLayoutEffect", 1), ("useMemo", 1)];

fn is_fn_type(ty: &str) -> bool {
    matches!(ty, "FunctionDeclaration" | "FunctionExpression" | "ArrowFunctionExpression")
}

fn is_type_wrapper(ty: &str) -> bool {
    matches!(ty, "TSAsExpression" | "TSSatisfiesExpression" | "TSTypeAssertion" | "TSNonNullExpression" | "TypeCastExpression" | "ParenthesizedExpression")
}

fn unwrap(j: &J, n: Option<usize>) -> Option<usize> {
    let mut cur = n;
    while let Some(c) = cur {
        if is_type_wrapper(j.ast.ty(c)) {
            cur = j.ast.child(c, "expression");
        } else {
            break;
        }
    }
    cur
}

fn ty_of(j: &J, n: Option<usize>) -> &'static str {
    n.map(|n| j.ast.ty(n)).unwrap_or("")
}

fn attribute_value(j: &J, a: usize) -> Option<usize> {
    match j.ast.child(a, "value") {
        Some(v) if j.ast.is(v, "JSXExpressionContainer") => j.ast.child(v, "expression"),
        v => v,
    }
}

fn static_string(j: &J, n: Option<usize>) -> Option<String> {
    let v = unwrap(j, n)?;
    match j.ast.ty(v) {
        "StringLiteral" | "Literal" => j.ast.get(v, "value").as_str().map(|s| s.to_string()),
        "TemplateLiteral" if j.ast.list(v, "expressions").is_empty() && j.ast.list(v, "quasis").len() == 1 => {
            let q = j.ast.list(v, "quasis")[0];
            j.ast.get(q, "value").obj_get("cooked").as_str().map(|s| s.to_string())
        }
        _ => None,
    }
}

fn add_comment(j: &mut J, node: usize, text: &str) -> bool {
    let mut cs = comments_of(j, node).unwrap_or_default();
    if cs.iter().any(|&c| j.ast.str_of(c, "value") == Some(text)) {
        set_comments(j, node, cs);
        return false;
    }
    let c = comment(j, true, text, true, false);
    cs.push(c);
    set_comments(j, node, cs);
    true
}

fn free_name(j: &J, preferred: &str) -> String {
    let used: HashSet<String> = j.find("Identifier").into_iter().filter_map(|p| j.ast.name(p.node).map(|s| s.to_string())).collect();
    if !used.contains(preferred) {
        return preferred.to_string();
    }
    let mut n = 2;
    while used.contains(&format!("{}{}", preferred, n)) {
        n += 1;
    }
    format!("{}{}", preferred, n)
}

fn insert_import(j: &mut J, declaration: usize) {
    let imports = j.find("ImportDeclaration");
    if let Some(last) = imports.last() {
        j.insert_after(last, vec![declaration]);
    } else {
        let prog = j.program();
        let mut body = j.ast.list(prog, "body");
        body.insert(0, declaration);
        j.ast.set_list(prog, "body", body);
    }
}

/// The value import of `@astryxdesign/core/Swipe` a named specifier can
/// join, adding one after the last import when there is none.
fn swipe_import(j: &mut J) -> usize {
    let existing = j.find("ImportDeclaration").into_iter().find(|p| {
        source_value(j, p.node).as_deref() == Some(SWIPE_SOURCE) && j.ast.str_of(p.node, "importKind") != Some("type") && !j.ast.list(p.node, "specifiers").iter().any(|&s| j.ast.is(s, "ImportNamespaceSpecifier"))
    });
    if let Some(e) = existing {
        return e.node;
    }
    let src = j.string_literal(SWIPE_SOURCE);
    let declaration = j.b("ImportDeclaration", vec![("specifiers", V::Arr(vec![])), ("source", V::Node(src))]);
    insert_import(j, declaration);
    declaration
}

fn import_specifier(j: &mut J, imported: &str, local: &str) -> usize {
    let i = j.identifier(imported);
    let l = if local == imported { V::Null } else { V::Node(j.identifier(local)) };
    j.b("ImportSpecifier", vec![("imported", V::Node(i)), ("local", l)])
}

fn push_specifier(j: &mut J, decl: usize, spec: usize) {
    let mut specs = j.ast.list(decl, "specifiers");
    specs.push(spec);
    j.ast.set_list(decl, "specifiers", specs);
}

/// The local name `createSwipe` is imported under, adding the import.
fn ensure_create_import(j: &mut J) -> String {
    let mut local = None;
    for p in j.find("ImportDeclaration") {
        let ok = source_value(j, p.node).map(|s| jsre::test(CORE_IMPORT_RE, "", &s)).unwrap_or(false) && j.ast.str_of(p.node, "importKind") != Some("type");
        if !ok {
            continue;
        }
        for s in j.ast.list(p.node, "specifiers") {
            if j.ast.is(s, "ImportSpecifier") && j.ast.str_of(s, "importKind") != Some("type") && imported_name(j, s).as_deref() == Some("createSwipe") {
                local = Some(local_name(j, s).unwrap_or_else(|| "createSwipe".into()));
            }
        }
    }
    if let Some(l) = local {
        return l;
    }
    let name = free_name(j, "createSwipe");
    let decl = swipe_import(j);
    let spec = import_specifier(j, "createSwipe", &name);
    push_specifier(j, decl, spec);
    name
}

/// A property's own name, or None for a computed key or a spread.
fn key_of(j: &J, property: usize) -> Option<String> {
    if !matches!(j.ast.ty(property), "ObjectProperty" | "Property") || j.ast.flag(property, "computed") {
        return None;
    }
    let key = j.ast.child(property, "key")?;
    if let Some(n) = j.ast.str_of(key, "name") {
        return Some(n.to_string());
    }
    match j.ast.get(key, "value") {
        V::Str(s) => Some(s.to_string()),
        V::Num(n) => Some(crate::json::js_number_to_string(*n)),
        V::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Merge `swipeBehavior` into the options object.
fn options_of(j: &mut J, value: usize, behavior: usize) {
    let k = j.identifier("swipeBehavior");
    let property = obj_prop(j, k, behavior);
    let object = unwrap(j, Some(value)).unwrap();
    let mut props: Vec<usize> = j
        .ast
        .list(object, "properties")
        .into_iter()
        .filter(|&p| {
            let named = matches!(j.ast.ty(p), "ObjectProperty" | "Property") && !j.ast.flag(p, "computed") && {
                let key = j.ast.child(p, "key");
                let n = key.and_then(|k| j.ast.str_of(k, "name").map(|s| s.to_string())).or_else(|| key.and_then(|k| j.ast.get(k, "value").as_str().map(|s| s.to_string())));
                n.as_deref() == Some("swipeBehavior")
            };
            !named
        })
        .collect();
    props.push(property);
    j.ast.set_list(object, "properties", props);
}

type Sides = Vec<(String, Vec<usize>)>;

/// The entries of an inline swipeActions object, by side.
fn visible_entries(j: &J, object: usize) -> Option<Sides> {
    let mut sides = vec![];
    for property in j.ast.list(object, "properties") {
        let key = key_of(j, property)?;
        if key != "leading" && key != "trailing" {
            continue;
        }
        let array = unwrap(j, j.ast.child(property, "value"));
        let array = match array {
            Some(a) if j.ast.is(a, "ArrayExpression") => a,
            _ => return None,
        };
        let elements = j.ast.list_opt(array, "elements");
        let mut entries = vec![];
        for e in elements {
            match unwrap(j, e) {
                Some(o) if j.ast.is(o, "ObjectExpression") => entries.push(o),
                _ => return None,
            }
        }
        sides.push((key, entries));
    }
    Some(sides)
}

fn is_nullish(j: &J, node: Option<usize>) -> bool {
    let v = match unwrap(j, node) {
        Some(v) => v,
        None => return false,
    };
    match j.ast.ty(v) {
        "Identifier" => j.ast.name(v) == Some("undefined"),
        "NullLiteral" => true,
        "Literal" => matches!(j.ast.get(v, "value"), V::Null),
        _ => false,
    }
}

struct SwipeObject {
    object: usize,
    sides: Sides,
    /// The conditional and branch the object sits in.
    replace: Option<(usize, &'static str)>,
}

fn swipe_objects(j: &J, value: Option<usize>) -> Option<Vec<SwipeObject>> {
    let node = unwrap(j, value)?;
    if j.ast.is(node, "ObjectExpression") {
        let sides = visible_entries(j, node)?;
        return Some(vec![SwipeObject { object: node, sides, replace: None }]);
    }
    if !j.ast.is(node, "ConditionalExpression") {
        return None;
    }
    let mut objects = vec![];
    for branch in ["consequent", "alternate"] {
        let branch_node = unwrap(j, j.ast.child(node, branch));
        if is_nullish(j, branch_node) {
            continue;
        }
        let bn = match branch_node {
            Some(b) if j.ast.is(b, "ObjectExpression") => b,
            _ => return None,
        };
        let sides = visible_entries(j, bn)?;
        objects.push(SwipeObject { object: bn, sides, replace: Some((node, branch)) });
    }
    if objects.is_empty() {
        None
    } else {
        Some(objects)
    }
}

/// A kebab-case id from text, or None when none fits.
fn slug(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let dashed = jsre::replace("[^a-z0-9]+", "g", &lower, "-");
    let id = jsre::replace("^-+|-+$", "g", &dashed, "");
    if id.starts_with(|c: char| c.is_ascii_lowercase()) {
        Some(id)
    } else {
        None
    }
}

/// An id from a handler: its name, or the name of the one function it calls.
fn handler_id(j: &J, node: Option<usize>) -> Option<String> {
    let mut callee = unwrap(j, node);
    if matches!(ty_of(j, callee), "ArrowFunctionExpression" | "FunctionExpression") {
        let mut body = j.ast.child(callee.unwrap(), "body");
        if ty_of(j, body) == "BlockStatement" {
            let stmts = j.ast.list(body.unwrap(), "body");
            if stmts.len() != 1 || !j.ast.is(stmts[0], "ExpressionStatement") {
                return None;
            }
            body = j.ast.child(stmts[0], "expression");
        }
        body = unwrap(j, body);
        if ty_of(j, body) != "CallExpression" {
            return None;
        }
        callee = unwrap(j, j.ast.child(body.unwrap(), "callee"));
    }
    let c = callee?;
    let name = match j.ast.ty(c) {
        "Identifier" => j.ast.name(c).map(|s| s.to_string()),
        "MemberExpression" | "OptionalMemberExpression" if !j.ast.flag(c, "computed") => j.ast.child(c, "property").filter(|&p| j.ast.is(p, "Identifier")).and_then(|p| j.ast.name(p).map(|s| s.to_string())),
        _ => None,
    }?;
    let verb = jsre::replace("^(?:handle|on)(?=[A-Z])", "", &name, "");
    slug(&jsre::replace("([a-z0-9])([A-Z])", "g", &verb, "$1 $2"))
}

fn property_named(j: &J, entry: usize, name: &str) -> Option<usize> {
    j.ast.list(entry, "properties").into_iter().find(|&p| key_of(j, p).as_deref() == Some(name))
}

fn derived_id(j: &J, entry: usize, from: &str) -> Option<String> {
    let value = property_named(j, entry, from).and_then(|p| j.ast.child(p, "value"));
    if from == "onActivate" {
        return handler_id(j, value);
    }
    static_string(j, value).and_then(|l| slug(&l))
}

fn side_entries(sides: &Sides, name: &str) -> Vec<usize> {
    let mut entries = vec![];
    for (key, list) in sides {
        if key == name {
            entries = list.clone();
        }
    }
    entries
}

/// The id an entry gives when the codemod can read it, or '' with no `id`.
fn readable_id(j: &J, entry: usize) -> Option<String> {
    let mut id = String::new();
    let mut ids = 0;
    for property in j.ast.list(entry, "properties") {
        let key = key_of(j, property);
        let kind = j.ast.str_of(property, "kind");
        if key.is_none() || kind == Some("get") || kind == Some("set") {
            return None;
        }
        if key.as_deref() == Some("id") {
            ids += 1;
            id = static_string(j, j.ast.child(property, "value")).unwrap_or_default();
            if ids > 1 || id.is_empty() {
                return None;
            }
        }
    }
    Some(id)
}

/// The key a row compares when its swipe changes (`idsKeyOf`).
fn branch_key(j: &J, sides: &Sides, assigned: &HashMap<usize, String>) -> Option<String> {
    let mut parts = vec![];
    for side in ["leading", "trailing"] {
        let mut ids = vec![];
        for entry in side_entries(sides, side) {
            let id = match assigned.get(&entry) {
                Some(a) => a.clone(),
                None => readable_id(j, entry)?,
            };
            ids.push(id);
        }
        parts.push(ids.join("\u{0}"));
    }
    Some(parts.join("\u{1}"))
}

fn literal_ids(j: &J, objects: &[SwipeObject]) -> HashSet<String> {
    let mut ids = HashSet::new();
    for o in objects {
        for (_, entries) in &o.sides {
            for &entry in entries {
                if let Some(id) = readable_id(j, entry) {
                    if !id.is_empty() {
                        ids.insert(id);
                    }
                }
            }
        }
    }
    ids
}

type Shared = HashMap<usize, (String, bool)>;

fn unique_id(taken: &HashSet<String>, id: &str) -> String {
    let mut unique = id.to_string();
    let mut n = 2;
    while taken.contains(&unique) {
        unique = format!("{}-{}", id, n);
        n += 1;
    }
    unique
}

/// The ids a conditional's two branches share at each place with no id.
fn shared_ids(j: &J, objects: &[SwipeObject], reserved: &HashSet<String>) -> Shared {
    let mut shared = Shared::new();
    let (first, second) = (&objects[0], &objects[1]);
    let mut taken = reserved.clone();
    for side in ["leading", "trailing"] {
        let entries = side_entries(&first.sides, side);
        let others = side_entries(&second.sides, side);
        if entries.len() != others.len() {
            continue;
        }
        for (index, &entry) in entries.iter().enumerate() {
            let other = others[index];
            if property_named(j, entry, "id").is_some() || property_named(j, other, "id").is_some() {
                continue;
            }
            let same = |from: &str| {
                let id = derived_id(j, entry, from);
                if id.is_some() && id == derived_id(j, other, from) {
                    id
                } else {
                    None
                }
            };
            let common = same("label").or_else(|| same("onActivate"));
            let id = common.clone().unwrap_or_else(|| format!("{}-{}", side, index));
            let unique = unique_id(&taken, &id);
            taken.insert(unique.clone());
            let assigned = (unique, common.is_none());
            shared.insert(entry, assigned.clone());
            shared.insert(other, assigned);
        }
    }
    shared
}

#[derive(Clone, Default)]
struct IdPlan {
    ids: Vec<Option<String>>,
    positional: bool,
    branch_positional: bool,
    assigned: Vec<(usize, String)>,
}

/// The id each entry with no `id` takes.
fn plan_ids(j: &J, sides: &Sides, shared: &Shared, reserved: &HashSet<String>) -> IdPlan {
    let mut taken = reserved.clone();
    for (_, entries) in sides {
        for &entry in entries {
            if let Some(id) = property_named(j, entry, "id") {
                if let Some(s) = static_string(j, j.ast.child(id, "value")) {
                    taken.insert(s);
                }
            }
            if let Some(preset) = shared.get(&entry) {
                taken.insert(preset.0.clone());
            }
        }
    }
    let mut plan = IdPlan::default();
    for (side, entries) in sides {
        for (index, &entry) in entries.iter().enumerate() {
            if let Some(existing) = property_named(j, entry, "id") {
                plan.ids.push(static_string(j, j.ast.child(existing, "value")));
                continue;
            }
            if let Some(preset) = shared.get(&entry) {
                plan.positional |= preset.1;
                plan.branch_positional |= preset.1;
                plan.ids.push(Some(preset.0.clone()));
                plan.assigned.push((entry, preset.0.clone()));
                continue;
            }
            let id = match derived_id(j, entry, "label").or_else(|| derived_id(j, entry, "onActivate")) {
                Some(id) => id,
                None => {
                    plan.positional = true;
                    format!("{}-{}", side, index)
                }
            };
            let unique = unique_id(&taken, &id);
            taken.insert(unique.clone());
            plan.ids.push(Some(unique.clone()));
            plan.assigned.push((entry, unique));
        }
    }
    plan
}

/// Writes a plan's ids into its entries.
fn apply_ids(j: &mut J, plan: &IdPlan) {
    for (entry, id) in &plan.assigned {
        let k = j.identifier("id");
        let v = j.string_literal(id);
        let p = obj_prop(j, k, v);
        let mut props = j.ast.list(*entry, "properties");
        props.insert(0, p);
        j.ast.set_list(*entry, "properties", props);
    }
}

/// The ids each branch of a conditional takes, or None when the keys cannot
/// stay alike exactly where the deprecated props kept them.
fn branch_plans(j: &J, objects: &[SwipeObject]) -> Option<Vec<IdPlan>> {
    let none = HashMap::new();
    let mut before = vec![];
    for o in objects {
        before.push(branch_key(j, &o.sides, &none)?);
    }
    let alike = before[0] == before[1];
    let reserved = literal_ids(j, objects);
    let shared = if alike { shared_ids(j, objects, &reserved) } else { Shared::new() };
    let plans: Vec<IdPlan> = objects.iter().map(|o| plan_ids(j, &o.sides, &shared, &reserved)).collect();
    let after: Vec<Option<String>> = objects.iter().enumerate().map(|(i, o)| branch_key(j, &o.sides, &plans[i].assigned.iter().cloned().collect())).collect();
    if (after[0] == after[1]) == alike {
        Some(plans)
    } else {
        None
    }
}

/// The name for a swipe: its ids in camelCase, or `rowSwipe`.
fn swipe_name(ids: &[Option<String>], positional: bool) -> String {
    if positional || ids.is_empty() || ids.len() > 3 {
        return "rowSwipe".into();
    }
    let mut words: Vec<String> = vec![];
    for id in ids {
        let id = match id {
            Some(id) if jsre::test("^[a-z][a-z0-9-]*$", "", id) => id,
            _ => return "rowSwipe".into(),
        };
        words.extend(id.split('-').filter(|w| !w.is_empty()).map(|w| w.to_string()));
    }
    let mut out = String::new();
    for (i, w) in words.iter().enumerate() {
        if i == 0 {
            out.push_str(w);
        } else {
            let mut cs = w.chars();
            if let Some(f) = cs.next() {
                out.extend(f.to_uppercase());
                out.push_str(cs.as_str());
            }
        }
    }
    out + "Swipe"
}

/// Whether `node` lies inside `outer` in the source.
fn within(j: &J, node: usize, outer: usize) -> bool {
    let (a, b) = (j.ast.node(node), j.ast.node(outer));
    match (a.start, a.end, b.start, b.end) {
        (Some(s), Some(e), Some(os), Some(oe)) => s >= os && e <= oe,
        _ => false,
    }
}

fn parent_node(p: &NPath) -> Option<usize> {
    p.parent()
}

/// Whether an identifier reads a variable.
fn is_reference(j: &J, path: &NPath) -> bool {
    let node = path.node;
    let parent = match parent_node(path) {
        Some(p) => p,
        None => return true,
    };
    let is = |k: &str| j.ast.child(parent, k) == Some(node);
    match j.ast.ty(parent) {
        "MemberExpression" | "OptionalMemberExpression" => is("object") || matches!(j.ast.get(parent, "computed"), V::Bool(true)),
        "ObjectProperty" | "Property" => {
            let gp = path.parent_path().and_then(|pp| pp.parent());
            if gp.map(|g| j.ast.is(g, "ObjectPattern")).unwrap_or(false) {
                return false;
            }
            matches!(j.ast.get(parent, "computed"), V::Bool(true)) || is("value")
        }
        "ObjectMethod" | "ClassMethod" | "ClassPrivateMethod" | "ClassProperty" | "ClassPrivateProperty" => (matches!(j.ast.get(parent, "computed"), V::Bool(true)) && is("key")) || is("value"),
        "VariableDeclarator" => is("init"),
        "FunctionDeclaration" | "FunctionExpression" | "ArrowFunctionExpression" => is("body"),
        "ClassDeclaration" | "ClassExpression" => is("superClass"),
        "AssignmentPattern" => is("right"),
        "ArrayPattern" | "ObjectPattern" | "RestElement" | "LabeledStatement" | "BreakStatement" | "ContinueStatement" | "ImportSpecifier" | "ImportDefaultSpecifier" | "ImportNamespaceSpecifier" | "ExportSpecifier" | "CatchClause" => false,
        _ => true,
    }
}

/// The parent paths of `path`, nearest first, up to (not including) `stop`.
fn parents_until(path: &NPath, stop: usize) -> Vec<NPath> {
    let mut out = vec![];
    let mut p = path.parent_path();
    while let Some(q) = p {
        if q.node == stop {
            break;
        }
        p = q.parent_path();
        out.push(q);
    }
    out
}

fn in_type(j: &J, path: &NPath, stop: usize) -> bool {
    parents_until(path, stop).iter().any(|p| {
        let ty = j.ast.ty(p.node);
        (ty.starts_with("TS") && !is_type_wrapper(ty)) || ty == "TypeAnnotation"
    })
}

fn has_own_this(j: &J, path: &NPath, stop: usize) -> bool {
    parents_until(path, stop).iter().any(|p| matches!(j.ast.ty(p.node), "FunctionExpression" | "FunctionDeclaration" | "ObjectMethod" | "ClassMethod" | "ClassPrivateMethod"))
}

/// The statement of `body` that holds a path.
fn statement_in(body: &[usize], path: &NPath) -> Option<usize> {
    std::iter::once(path.node).chain(path.ancestors()).find(|n| body.contains(n))
}

fn contains(j: &J, root: usize, target: usize) -> bool {
    let start = NPath { node: root, parents: vec![] };
    let mut hit = false;
    j.walk(&start, &mut |p| {
        if p.node == target {
            hit = true;
        }
    });
    hit
}

/// The statement of `body` that holds a row, by path or else by node.
fn statement_holding(j: &J, body: &[usize], path: &NPath) -> Option<usize> {
    statement_in(body, path).or_else(|| body.iter().copied().find(|&s| contains(j, s, path.node)))
}

/// Whether `path` lies inside an entry's `onActivate` function in `object`.
fn in_activate(j: &J, path: &NPath, object: usize) -> bool {
    for q in parents_until(path, object) {
        let node = q.node;
        if j.ast.is(node, "ObjectMethod") {
            // `keyOf` reads only properties, so a method never counts.
            continue;
        }
        let property = q.parent();
        if is_fn_type(j.ast.ty(node)) {
            if let Some(prop) = property {
                if matches!(j.ast.ty(prop), "ObjectProperty" | "Property") && j.ast.child(prop, "value") == Some(node) && key_of(j, prop).as_deref() == Some("onActivate") {
                    return true;
                }
            }
        }
    }
    false
}

fn hook_name(j: &J, callee: Option<usize>) -> Option<String> {
    let c = callee?;
    match j.ast.ty(c) {
        "Identifier" => j.ast.name(c).map(|s| s.to_string()),
        "MemberExpression" if !j.ast.flag(c, "computed") => j.ast.child(c, "property").and_then(|p| j.ast.name(p).map(|s| s.to_string())),
        _ => None,
    }
}

fn is_hook_call(j: &J, node: Option<usize>, names: &[&str]) -> bool {
    let call = match unwrap(j, node) {
        Some(c) if j.ast.is(c, "CallExpression") => c,
        _ => return false,
    };
    let callee = unwrap(j, j.ast.child(call, "callee"));
    hook_name(j, callee).map(|n| names.contains(&n.as_str())).unwrap_or(false)
}

/// Whether a binding never changes between renders.
fn is_stable(j: &J, scope: &NPath, name: &str) -> bool {
    let bindings = j.bindings_of(scope, name);
    !bindings.is_empty()
        && bindings.iter().all(|b| {
            let parent_path = match b.parent_path() {
                Some(p) => p,
                None => return false,
            };
            let parent = parent_path.node;
            if j.ast.is(parent, "ArrayPattern") {
                let declarator = parent_path.parent();
                return j.ast.list_opt(parent, "elements").get(1).copied().flatten() == Some(b.node)
                    && declarator.map(|d| j.ast.is(d, "VariableDeclarator") && is_hook_call(j, j.ast.child(d, "init"), &["useState", "useReducer"])).unwrap_or(false);
            }
            j.ast.is(parent, "VariableDeclarator") && j.ast.child(parent, "id") == Some(b.node) && is_hook_call(j, j.ast.child(parent, "init"), &["useRef"])
        })
}

struct Analysis<'a> {
    created: &'a HashSet<usize>,
    options: &'a HashSet<usize>,
}

impl Analysis<'_> {
    /// Whether a swipe's options hold only values that stay the same where
    /// its definition goes (`owner` None: module scope).
    fn fixed_where_defined(&self, j: &J, object_path: &NPath, owner: Option<usize>) -> bool {
        let object = object_path.node;
        let lookup_node = |p: &NPath, name: &str| j.lookup(p, name);
        let reads_namespace = |p: &NPath| {
            let mut node = Some(p.node);
            while let Some(n) = node {
                if matches!(j.ast.ty(n), "MemberExpression" | "OptionalMemberExpression") && !j.ast.flag(n, "computed") {
                    node = unwrap(j, j.ast.child(n, "object"));
                } else {
                    break;
                }
            }
            let n = match node {
                Some(n) if j.ast.is(n, "Identifier") => n,
                _ => return false,
            };
            let name = j.ast.name(n).unwrap_or("");
            let bindings = lookup_node(p, name).map(|s| j.bindings_of(&s, name)).unwrap_or_default();
            !bindings.is_empty() && bindings.iter().all(|b| b.parent().map(|x| j.ast.is(x, "ImportNamespaceSpecifier")).unwrap_or(false))
        };
        let owner_local = |p: &NPath, name: &str| owner.is_some() && lookup_node(p, name).map(|s| Some(s.node) == owner).unwrap_or(false);
        let changing_local = |p: &NPath, name: &str| owner_local(p, name) && !is_stable(j, &lookup_node(p, name).unwrap(), name);
        let own_binding = |p: &NPath, name: &str| lookup_node(p, name).map(|s| within(j, s.node, object)).unwrap_or(false);
        let chain_start = |node: usize| {
            let mut current = unwrap(j, Some(node));
            while let Some(c) = current {
                match j.ast.ty(c) {
                    "MemberExpression" | "OptionalMemberExpression" => current = unwrap(j, j.ast.child(c, "object")),
                    "CallExpression" | "OptionalCallExpression" => current = unwrap(j, j.ast.child(c, "callee")),
                    _ => break,
                }
            }
            current.filter(|&c| j.ast.is(c, "Identifier"))
        };
        let mut fixed = true;
        for p in j.find_from(object_path, Some("Node")) {
            if !fixed || self.created.contains(&p.node) || in_activate(j, &p, object) || in_type(j, &p, object) {
                continue;
            }
            let ty = j.ast.ty(p.node);
            if RUNS_CODE.contains(&ty) {
                let is_read = matches!(ty, "MemberExpression" | "OptionalMemberExpression");
                let is_call = matches!(ty, "CallExpression" | "OptionalCallExpression");
                let start = if is_read || is_call { chain_start(p.node) } else { None };
                fixed = (is_read && reads_namespace(&p))
                    || start
                        .map(|s| {
                            let name = j.ast.name(s).unwrap_or("").to_string();
                            own_binding(&p, &name) || changing_local(&p, &name)
                        })
                        .unwrap_or(false);
                continue;
            }
            if ty != "Identifier" || !is_reference(j, &p) {
                continue;
            }
            let name = j.ast.name(p.node).unwrap_or("").to_string();
            if owner_local(&p, &name) || own_binding(&p, &name) {
                continue;
            }
            let scope = match lookup_node(&p, &name) {
                Some(s) => s,
                None => {
                    fixed = FIXED_GLOBALS.contains(&name.as_str());
                    continue;
                }
            };
            fixed = j.bindings_of(&scope, &name).iter().all(|binding| {
                let declarator_path = binding.parent_path();
                let declarator = declarator_path.as_ref().map(|d| d.node);
                let statement = declarator_path.as_ref().and_then(|d| d.parent());
                match declarator.map(|d| j.ast.ty(d)) {
                    Some("ImportSpecifier" | "ImportDefaultSpecifier" | "ImportNamespaceSpecifier" | "FunctionDeclaration" | "ClassDeclaration") => true,
                    Some("VariableDeclarator") => j.ast.child(declarator.unwrap(), "id") == Some(binding.node) && statement.map(|s| j.ast.is(s, "VariableDeclaration") && j.ast.str_of(s, "kind") == Some("const")).unwrap_or(false),
                    _ => false,
                }
            });
        }
        fixed
    }

    /// Where a swipe's options can be built once.
    fn placement_of(&self, j: &J, row_path: &NPath, object_path: &NPath) -> Option<Placement> {
        let object = object_path.node;
        let mut movable = true;
        for p in j.find_in(object_path, "ThisExpression") {
            movable = movable && has_own_this(j, &p, object);
        }
        struct Outer {
            name: String,
            scope: NPath,
            in_handler: bool,
        }
        let mut outer: Vec<Outer> = vec![];
        let mut read = |p: &NPath, movable: &mut bool| {
            if self.created.contains(&p.node) || !is_reference(j, p) || in_type(j, p, object) {
                return;
            }
            let name = j.ast.name(p.node).unwrap_or("").to_string();
            if name == "arguments" {
                *movable = false;
                return;
            }
            if let Some(scope) = j.lookup(p, &name) {
                if !within(j, scope.node, object) {
                    outer.push(Outer { name, scope, in_handler: in_activate(j, p, object) });
                }
            }
        };
        for p in j.find_from(object_path, Some("Identifier")) {
            read(&p, &mut movable);
        }
        for p in j.find_from(object_path, Some("JSXIdentifier")) {
            let parent = match p.parent() {
                Some(x) => x,
                None => continue,
            };
            let name = j.ast.name(p.node).unwrap_or("");
            let pty = j.ast.ty(parent);
            if (matches!(pty, "JSXOpeningElement" | "JSXClosingElement") && j.ast.child(parent, "name") == Some(p.node) && jsre::test("^[A-Z_$]", "", name)) || (pty == "JSXMemberExpression" && j.ast.child(parent, "object") == Some(p.node)) {
                read(&p, &mut movable);
            }
        }
        if !movable {
            return None;
        }
        let mut changes: HashMap<String, bool> = HashMap::new();
        for r in &outer {
            let through = !r.in_handler;
            let key = format!("{}\u{0}{}", r.name, through);
            if !changes.contains_key(&key) {
                let v = self.reassigned(j, &r.scope, &r.name, through);
                changes.insert(key.clone(), v);
            }
            if changes[&key] {
                return None;
            }
        }
        let local: Vec<&Outer> = outer.iter().filter(|r| !j.ast.is(r.scope.node, "Program")).collect();
        if local.is_empty() {
            let body = j.ast.list(j.program(), "body");
            let row = statement_in(&body, row_path);
            let index_of = |n: Option<usize>| n.and_then(|n| body.iter().position(|&x| x == n)).map(|i| i as i64).unwrap_or(-1);
            let mut last_dependency: i64 = -1;
            for r in &outer {
                for binding in j.bindings_of(&r.scope, &r.name) {
                    let declared = statement_in(&body, &binding);
                    let hoisted = declared.map(|d| matches!(j.ast.ty(d), "ImportDeclaration" | "FunctionDeclaration") || j.ast.child(d, "declaration").map(|x| j.ast.is(x, "FunctionDeclaration")).unwrap_or(false)).unwrap_or(false);
                    if declared.is_none() || (!hoisted && index_of(declared) >= index_of(row)) {
                        return None;
                    }
                    if !hoisted && !r.in_handler {
                        last_dependency = last_dependency.max(index_of(declared));
                    }
                }
            }
            let row = row?;
            if !self.fixed_where_defined(j, object_path, None) {
                return None;
            }
            let after = after_for(j, Some(row), &body, last_dependency);
            if after != After::Undefined && reached_above(j, &body, index_for(j, &body, after, index_of(Some(row)), true), row) {
                return None;
            }
            return Some(Placement { owner: None, deps: vec![], after });
        }
        let owner = local[0].scope.clone();
        let func = owner.node;
        let name = if is_fn_type(j.ast.ty(func)) { function_name(j, &owner) } else { None };
        let name = name?;
        if !jsre::test("^(?:[A-Z]|use[A-Z0-9])", "", &name) || local.iter().any(|r| r.scope.node != func) {
            return None;
        }
        let params = j.ast.list(func, "params");
        let is_param = |name: &str| j.bindings_of(&owner, name).iter().all(|b| params.iter().any(|&param| within(j, b.node, param)));
        let fbody = j.ast.child(func, "body");
        let statements = fbody.filter(|&b| j.ast.is(b, "BlockStatement")).map(|b| j.ast.list(b, "body"));
        let row = statements.as_ref().and_then(|s| statement_holding(j, s, row_path));
        let mut last_dependency: i64 = -1;
        if let Some(statements) = &statements {
            let row = row?;
            let index = statements.iter().position(|&x| x == row).unwrap();
            if statements[..index].iter().any(|&s| returns(j, &V::Node(s))) {
                return None;
            }
            for r in &local {
                if is_param(&r.name) {
                    continue;
                }
                for binding in j.bindings_of(&owner, &r.name) {
                    let declared = statement_in(statements, &binding);
                    let di = declared.and_then(|d| statements.iter().position(|&x| x == d));
                    match di {
                        Some(di) if di < index => last_dependency = last_dependency.max(di as i64),
                        _ => return None,
                    }
                }
            }
        } else if !local.iter().all(|r| is_param(&r.name)) {
            return None;
        }
        let mut deps: Vec<String> = vec![];
        for r in &local {
            if !deps.contains(&r.name) && !is_stable(j, &owner, &r.name) {
                deps.push(r.name.clone());
            }
        }
        if !self.fixed_where_defined(j, object_path, Some(func)) {
            return None;
        }
        let after = match &statements {
            None => After::Undefined,
            Some(s) => after_for(j, row, s, last_dependency),
        };
        if after != After::Undefined {
            let s = statements.as_ref().unwrap();
            let ri = row.and_then(|r| s.iter().position(|&x| x == r)).map(|i| i as i64).unwrap_or(-1);
            if reached_above(j, s, index_for(j, s, after, ri, false), row.unwrap()) {
                return None;
            }
        }
        Some(Placement { owner: Some(func), deps, after })
    }

    /// Whether a binding takes another value after its declaration.
    fn reassigned(&self, j: &J, scope: &NPath, name: &str, through: bool) -> bool {
        if j.bindings_of(scope, name).len() > 1 {
            return true;
        }
        j.find_from(scope, Some("Identifier")).into_iter().any(|p| j.ast.name(p.node) == Some(name) && !self.created.contains(&p.node) && j.lookup(&p, name).map(|s| s.node) == Some(scope.node) && self.written(j, &p, through))
    }

    /// Whether an identifier is written, or (with `through`) written through.
    fn written(&self, j: &J, path: &NPath, through: bool) -> bool {
        let mut child = path.clone();
        let mut parent = path.parent_path();
        let mut member = false;
        while let Some(pp) = &parent {
            let node = pp.node;
            let ty = j.ast.ty(node);
            let reads = through && matches!(ty, "MemberExpression" | "OptionalMemberExpression") && j.ast.child(node, "object") == Some(child.node);
            let wraps = matches!(ty, "TSNonNullExpression" | "TSAsExpression" | "TSSatisfiesExpression" | "TSTypeAssertion" | "ParenthesizedExpression") && j.ast.child(node, "expression") == Some(child.node);
            let chooses = through && ((ty == "ConditionalExpression" && j.ast.child(node, "test") != Some(child.node)) || ty == "LogicalExpression" || (ty == "SequenceExpression" && j.ast.list(node, "expressions").last().copied() == Some(child.node)));
            if !reads && !wraps && !chooses {
                break;
            }
            member = member || reads;
            child = pp.clone();
            parent = pp.parent_path();
        }
        if member {
            if let Some(called) = parent.as_ref().map(|p| p.node) {
                let cty = j.ast.ty(called);
                if (matches!(cty, "CallExpression" | "OptionalCallExpression") && j.ast.child(called, "callee") == Some(child.node)) || (cty == "UnaryExpression" && j.ast.str_of(called, "operator") == Some("delete") && j.ast.child(called, "argument") == Some(child.node)) {
                    return true;
                }
            }
        }
        if through && self.escapes(j, &child) {
            return true;
        }
        while let Some(pp) = &parent {
            let node = pp.node;
            let ty = j.ast.ty(node);
            let nests = matches!(ty, "ArrayPattern" | "ObjectPattern" | "RestElement")
                || (ty == "AssignmentPattern" && j.ast.child(node, "left") == Some(child.node))
                || (matches!(ty, "ObjectProperty" | "Property") && j.ast.child(node, "value") == Some(child.node) && pp.parent().map(|g| j.ast.is(g, "ObjectPattern")).unwrap_or(false));
            if !nests {
                break;
            }
            child = pp.clone();
            parent = pp.parent_path();
        }
        match parent.map(|p| p.node) {
            Some(node) => {
                let ty = j.ast.ty(node);
                (ty == "AssignmentExpression" && j.ast.child(node, "left") == Some(child.node)) || ty == "UpdateExpression" || (matches!(ty, "ForInStatement" | "ForOfStatement") && j.ast.child(node, "left") == Some(child.node))
            }
            None => false,
        }
    }

    /// Whether a value read here is handed on.
    fn escapes(&self, j: &J, path: &NPath) -> bool {
        let mut child = path.clone();
        let mut parent = path.parent_path();
        while let Some(pp) = &parent {
            let node = pp.node;
            let ty = j.ast.ty(node);
            let chooses = (ty == "ConditionalExpression" && j.ast.child(node, "test") != Some(child.node))
                || ty == "LogicalExpression"
                || (ty == "SequenceExpression" && j.ast.list(node, "expressions").last().copied() == Some(child.node))
                || (matches!(ty, "TSNonNullExpression" | "TSAsExpression" | "TSSatisfiesExpression" | "TSTypeAssertion" | "ParenthesizedExpression") && j.ast.child(node, "expression") == Some(child.node));
            if !chooses {
                break;
            }
            child = pp.clone();
            parent = pp.parent_path();
        }
        let parent = match parent {
            Some(p) => p,
            None => return false,
        };
        let node = parent.node;
        let ty = j.ast.ty(node);
        if matches!(ty, "CallExpression" | "OptionalCallExpression" | "NewExpression") && j.ast.list(node, "arguments").contains(&child.node) {
            return true;
        }
        if std::iter::once(parent.node).chain(parent.ancestors()).any(|n| self.options.contains(&n)) {
            return false;
        }
        (ty == "VariableDeclarator" && j.ast.child(node, "init") == Some(child.node))
            || (ty == "AssignmentExpression" && j.ast.child(node, "right") == Some(child.node))
            || (matches!(ty, "ObjectProperty" | "Property") && j.ast.child(node, "value") == Some(child.node) && parent.parent().map(|g| j.ast.is(g, "ObjectExpression")).unwrap_or(false))
            || (ty == "ArrayExpression" && !dependency_list(j, &parent))
            || ty == "SpreadElement"
            || ty == "ReturnStatement"
            || (ty == "ArrowFunctionExpression" && j.ast.child(node, "body") == Some(child.node))
    }
}

/// Whether a statement returns from its function.
fn returns(j: &J, v: &V) -> bool {
    match v {
        V::Arr(a) => a.iter().any(|x| returns(j, x)),
        V::Obj(o) => o.iter().any(|(k, x)| !SKIPPED_KEYS.contains(k) && returns(j, x)),
        V::Node(n) => {
            let ty = j.ast.ty(*n);
            if ty == "ReturnStatement" {
                return true;
            }
            if is_fn_type(ty) || matches!(ty, "ObjectMethod" | "ClassMethod" | "ClassDeclaration" | "ClassExpression") {
                return false;
            }
            j.ast.node(*n).fields.iter().any(|(k, x)| !SKIPPED_KEYS.contains(k) && returns(j, x))
        }
        _ => false,
    }
}

fn wraps_component(j: &J, call: usize, func: usize) -> bool {
    let callee = unwrap(j, j.ast.child(call, "callee"));
    let name = match callee {
        Some(c) if j.ast.is(c, "Identifier") => j.ast.name(c).map(|s| s.to_string()),
        Some(c) if j.ast.is(c, "MemberExpression") && !j.ast.flag(c, "computed") => j.ast.child(c, "property").and_then(|p| j.ast.name(p).map(|s| s.to_string())),
        _ => None,
    };
    matches!(name.as_deref(), Some("memo" | "forwardRef")) && unwrap(j, j.ast.list_opt(call, "arguments").first().copied().flatten()) == Some(func)
}

/// A function's name, or the name of the variable it is assigned to.
fn function_name(j: &J, path: &NPath) -> Option<String> {
    if let Some(n) = j.ast.child(path.node, "id").and_then(|i| j.ast.name(i)).filter(|n| !n.is_empty()) {
        return Some(n.to_string());
    }
    let mut node = path.node;
    let mut parent = path.parent_path();
    while let Some(p) = parent.clone() {
        if j.ast.is(p.node, "CallExpression") && wraps_component(j, p.node, node) {
            node = p.node;
            parent = p.parent_path();
        } else {
            break;
        }
    }
    let p = parent?;
    if j.ast.is(p.node, "VariableDeclarator") {
        let id = j.ast.child(p.node, "id")?;
        if j.ast.is(id, "Identifier") {
            return j.ast.name(id).map(|s| s.to_string());
        }
    }
    None
}

fn dependency_list(j: &J, path: &NPath) -> bool {
    let call = match path.parent() {
        Some(c) if j.ast.is(c, "CallExpression") => c,
        _ => return false,
    };
    let callee = j.ast.child(call, "callee");
    let name = hook_name(j, callee);
    let index = name.and_then(|n| DEPENDENCY_ARGUMENT.iter().find(|(k, _)| *k == n).map(|(_, i)| *i));
    match index {
        Some(i) => j.ast.list_opt(call, "arguments").get(i).copied().flatten() == Some(path.node),
        None => false,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum After {
    Undefined,
    Top,
    Stmt(usize),
}

struct Placement {
    /// The owner function, or None at module scope.
    owner: Option<usize>,
    deps: Vec<String>,
    after: After,
}

fn after_for(j: &J, row: Option<usize>, body: &[usize], last_dependency: i64) -> After {
    let hoisted = row
        .map(|r| {
            let ty = j.ast.ty(r);
            ty == "FunctionDeclaration" || (matches!(ty, "ExportNamedDeclaration" | "ExportDefaultDeclaration") && j.ast.child(r, "declaration").map(|d| j.ast.is(d, "FunctionDeclaration")).unwrap_or(false))
        })
        .unwrap_or(false);
    if !hoisted {
        return After::Undefined;
    }
    if last_dependency >= 0 {
        After::Stmt(body[last_dependency as usize])
    } else {
        After::Top
    }
}

/// The index in `body` a definition goes to.
fn index_for(j: &J, body: &[usize], after: After, before: i64, is_module: bool) -> i64 {
    match after {
        After::Undefined => before,
        After::Stmt(s) => body.iter().position(|&x| x == s).map(|i| i as i64).unwrap_or(-1) + 1,
        After::Top => {
            let mut after_imports = 0;
            if is_module {
                for (i, &s) in body.iter().enumerate() {
                    if j.ast.is(s, "ImportDeclaration") {
                        after_imports = i as i64 + 1;
                    }
                }
            }
            after_imports
        }
    }
}

fn names_any(j: &J, node: usize, callers: &HashSet<String>) -> bool {
    let start = NPath { node, parents: vec![] };
    let mut hit = false;
    j.walk(&start, &mut |p| {
        if hit {
            return;
        }
        let ty = j.ast.ty(p.node);
        if (ty == "JSXIdentifier" || (ty == "Identifier" && is_reference(j, p))) && j.ast.name(p.node).map(|n| callers.contains(n)).unwrap_or(false) {
            hit = true;
        }
    });
    hit
}

/// Whether code in `body` above `index` can call the hoisted function that
/// `row` declares before a definition placed at `index` runs.
fn reached_above(j: &J, body: &[usize], index: i64, row: usize) -> bool {
    let declared = |s: usize| {
        if j.ast.is(s, "FunctionDeclaration") {
            Some(s)
        } else {
            j.ast.child(s, "declaration").filter(|&d| j.ast.is(d, "FunctionDeclaration"))
        }
    };
    let name = match declared(row).and_then(|f| j.ast.child(f, "id")).and_then(|i| j.ast.name(i).map(|s| s.to_string())) {
        Some(n) => n,
        None => return false,
    };
    let mut callers: HashSet<String> = HashSet::new();
    callers.insert(name);
    let mut grew = true;
    while grew {
        grew = false;
        for &s in body {
            if let Some(f) = declared(s) {
                if let Some(id) = j.ast.child(f, "id").and_then(|i| j.ast.name(i).map(|s| s.to_string())) {
                    if !callers.contains(&id) && j.ast.child(f, "body").map(|b| names_any(j, b, &callers)).unwrap_or(false) {
                        callers.insert(id);
                        grew = true;
                    }
                }
            }
        }
    }
    let end = (index.max(0) as usize).min(body.len());
    body[..end].iter().any(|&s| names_any(j, s, &callers))
}

/// Where a definition goes: (container node, index), or None for an owner
/// whose body is an expression.
fn insertion_point(j: &J, placement: &Placement, row_path: &NPath) -> Option<(usize, i64)> {
    match placement.owner {
        None => {
            let prog = j.program();
            let body = j.ast.list(prog, "body");
            let before = statement_in(&body, row_path).and_then(|s| body.iter().position(|&x| x == s)).map(|i| i as i64).unwrap_or(-1);
            Some((prog, index_for(j, &body, placement.after, before, true)))
        }
        Some(owner) => {
            let block = j.ast.child(owner, "body").filter(|&b| j.ast.is(b, "BlockStatement"))?;
            let body = j.ast.list(block, "body");
            let before = match statement_holding(j, &body, row_path) {
                None => body.len() as i64 - 1,
                Some(r) => body.iter().position(|&x| x == r).map(|i| i as i64).unwrap_or(-1),
            };
            Some((block, index_for(j, &body, placement.after, before, false)))
        }
    }
}

/// `Array.prototype.splice(index, 0, item)` index rules.
fn splice_index(index: i64, len: usize) -> usize {
    if index < 0 {
        (len as i64 + index).max(0) as usize
    } else {
        (index as usize).min(len)
    }
}

fn insert_definition(j: &mut J, placement: &Placement, row_path: &NPath, declaration: usize) {
    match insertion_point(j, placement, row_path) {
        None => {
            let owner = placement.owner.unwrap();
            let old = j.ast.child(owner, "body").unwrap();
            let ret = j.b("ReturnStatement", vec![("argument", V::Node(old))]);
            let block = j.b("BlockStatement", vec![("body", V::Arr(vec![V::Node(declaration), V::Node(ret)]))]);
            j.ast.set_node(owner, "body", block);
        }
        Some((container, index)) => {
            let mut body = j.ast.list(container, "body");
            let at = splice_index(index, body.len());
            body.insert(at, declaration);
            j.ast.set_list(container, "body", body);
        }
    }
}

/// The expression `useMemo` is called by, adding it to a `react` import.
fn ensure_use_memo(j: &mut J) -> usize {
    let mut local: Option<String> = None;
    let mut named: Option<usize> = None;
    let mut namespace: Option<String> = None;
    for p in j.find("ImportDeclaration") {
        if source_value(j, p.node).as_deref() != Some("react") || j.ast.str_of(p.node, "importKind") == Some("type") {
            continue;
        }
        for s in j.ast.list(p.node, "specifiers") {
            if j.ast.is(s, "ImportSpecifier") {
                if j.ast.str_of(s, "importKind") == Some("type") {
                    continue;
                }
                if named.is_none() {
                    named = Some(p.node);
                }
                let imported = j.ast.child(s, "imported");
                let iname = imported.and_then(|i| j.ast.str_of(i, "name").map(|x| x.to_string()).or_else(|| j.ast.get(i, "value").as_str().map(|x| x.to_string())));
                if iname.as_deref() == Some("useMemo") {
                    local = Some(local_name(j, s).unwrap_or_else(|| "useMemo".into()));
                }
            } else if namespace.is_none() {
                namespace = local_name(j, s);
            }
        }
    }
    if let Some(l) = local {
        return j.identifier(&l);
    }
    if named.is_none() {
        if let Some(ns) = namespace {
            let o = j.identifier(&ns);
            let p = j.identifier("useMemo");
            return j.member(o, p, false);
        }
    }
    let name = free_name(j, "useMemo");
    let spec = import_specifier(j, "useMemo", &name);
    match named {
        Some(n) => push_specifier(j, n, spec),
        None => {
            let src = j.string_literal("react");
            let declaration = j.b("ImportDeclaration", vec![("specifiers", V::Arr(vec![V::Node(spec)])), ("source", V::Node(src))]);
            insert_import(j, declaration);
        }
    }
    j.identifier(&name)
}

/// Whether a node is an object literal with no spread and no swipe key.
fn has_no_swipe_key(j: &J, node: Option<usize>) -> bool {
    let object = match unwrap(j, node) {
        Some(o) if j.ast.is(o, "ObjectExpression") => o,
        _ => return false,
    };
    j.ast.list(object, "properties").into_iter().all(|p| {
        let key = key_of(j, p).or_else(|| if j.ast.is(p, "ObjectMethod") && !j.ast.flag(p, "computed") { j.ast.child(p, "key").and_then(|k| j.ast.name(k).map(|s| s.to_string())) } else { None });
        key.map(|k| !SWIPE_PROPS.contains(&k.as_str())).unwrap_or(false)
    })
}

/// Whether a spread provably carries no swipe prop.
fn carries_no_swipe_props(j: &J, spread: usize, row_path: &NPath) -> bool {
    let argument = match unwrap(j, j.ast.child(spread, "argument")) {
        Some(a) if j.ast.is(a, "Identifier") => a,
        _ => return false,
    };
    let name = j.ast.name(argument).unwrap_or("").to_string();
    let bindings = j.lookup(row_path, &name).map(|s| j.bindings_of(&s, &name)).unwrap_or_default();
    if bindings.len() != 1 {
        return false;
    }
    let b = &bindings[0];
    let declarator_path = b.parent_path();
    let declarator = declarator_path.as_ref().map(|d| d.node);
    if !declarator.map(|d| j.ast.is(d, "VariableDeclarator")).unwrap_or(false) {
        return mapped_values_have_no_swipe_key(j, b);
    }
    let d = declarator.unwrap();
    j.ast.child(d, "id") == Some(b.node) && declarator_path.as_ref().and_then(|dp| dp.parent()).map(|s| j.ast.str_of(s, "kind") == Some("const")).unwrap_or(false) && has_no_swipe_key(j, j.ast.child(d, "init"))
}

fn mapped_values_have_no_swipe_key(j: &J, binding: &NPath) -> bool {
    let pattern_path = binding.parent_path();
    let pattern = pattern_path.as_ref().map(|p| p.node);
    let place: i64 = match pattern {
        Some(p) if j.ast.is(p, "ArrayPattern") => j.ast.list_opt(p, "elements").iter().position(|e| *e == Some(binding.node)).map(|i| i as i64).unwrap_or(-1),
        _ => -1,
    };
    let param = if place >= 0 { pattern_path.clone().unwrap() } else { binding.clone() };
    let callback = param.parent();
    let call = param.parent_path().and_then(|p| p.parent());
    let callee = call.and_then(|c| j.ast.child(c, "callee"));
    let array = unwrap(j, callee.and_then(|c| j.ast.child(c, "object")));
    let ok = matches!(ty_of(j, callback), "ArrowFunctionExpression" | "FunctionExpression")
        && j.ast.list_opt(callback.unwrap(), "params").first().copied().flatten() == Some(param.node)
        && ty_of(j, call) == "CallExpression"
        && j.ast.list_opt(call.unwrap(), "arguments").first().copied().flatten() == callback
        && ty_of(j, callee) == "MemberExpression"
        && !j.ast.flag(callee.unwrap(), "computed")
        && j.ast.child(callee.unwrap(), "property").and_then(|p| j.ast.name(p)) == Some("map")
        && ty_of(j, array) == "ArrayExpression";
    if !ok {
        return false;
    }
    j.ast.list_opt(array.unwrap(), "elements").into_iter().all(|element| {
        if place < 0 {
            return has_no_swipe_key(j, element);
        }
        match unwrap(j, element) {
            Some(e) if j.ast.is(e, "ArrayExpression") => has_no_swipe_key(j, j.ast.list_opt(e, "elements").get(place as usize).copied().flatten()),
            _ => false,
        }
    })
}

/// The identifier or member chain `a.b.c` a node is, unwrapped.
fn chain(j: &J, node: Option<usize>) -> Option<usize> {
    let v = unwrap(j, node)?;
    match j.ast.ty(v) {
        "Identifier" => Some(v),
        "MemberExpression" if !j.ast.flag(v, "computed") && ty_of(j, j.ast.child(v, "property")) == "Identifier" && chain(j, j.ast.child(v, "object")).is_some() => Some(v),
        _ => None,
    }
}

fn same_chain(j: &J, a: Option<usize>, b: Option<usize>) -> bool {
    let left = chain(j, a);
    let right = chain(j, b);
    if ty_of(j, left) == "Identifier" || ty_of(j, right) == "Identifier" {
        return ty_of(j, left) == ty_of(j, right) && left.and_then(|l| j.ast.name(l)) == right.and_then(|r| j.ast.name(r));
    }
    match (left, right) {
        (Some(l), Some(r)) => {
            let ln = j.ast.child(l, "property").and_then(|p| j.ast.name(p));
            let rn = j.ast.child(r, "property").and_then(|p| j.ast.name(p));
            ln == rn && same_chain(j, j.ast.child(l, "object"), j.ast.child(r, "object"))
        }
        _ => false,
    }
}

fn chain_root(j: &J, node: Option<usize>) -> Option<usize> {
    let mut v = chain(j, node);
    while let Some(x) = v {
        if j.ast.is(x, "MemberExpression") {
            v = chain(j, j.ast.child(x, "object"));
        } else {
            break;
        }
    }
    v
}

/// Makes each handler that takes nothing and compares the row's own
/// `itemKey` value with `===` or `!==` take `itemKey` from `onActivate`.
fn read_item_key(j: &mut J, row_path: &NPath, object_path: &NPath, sides: &Sides, key_attribute: usize, created: &mut HashSet<usize>) {
    let key = chain(j, attribute_value(j, key_attribute));
    let key_root = chain_root(j, key);
    let key_root = match key_root {
        Some(k) => k,
        None => return,
    };
    let root_name = j.ast.name(key_root).unwrap_or("").to_string();
    let key_scope = match j.lookup(row_path, &root_name) {
        Some(s) if !j.ast.is(s.node, "Program") => s.node,
        _ => return,
    };
    let key = key.unwrap();
    let key_is_identifier = j.ast.is(key, "Identifier");
    for (_, entries) in sides {
        for &entry in entries {
            let handler = unwrap(j, property_named(j, entry, "onActivate").and_then(|p| j.ast.child(p, "value")));
            let handler = match handler {
                Some(h) if matches!(j.ast.ty(h), "ArrowFunctionExpression" | "FunctionExpression") && j.ast.list(h, "params").is_empty() => h,
                _ => continue,
            };
            let handler_path = match j.find_from(object_path, Some("Node")).into_iter().find(|p| p.node == handler) {
                Some(p) => p,
                None => continue,
            };
            if j.find_from(&handler_path, Some("Identifier")).iter().any(|p| j.ast.name(p.node) == Some("itemKey")) {
                continue;
            }
            let reads: Vec<NPath> = j
                .find_from(&handler_path, Some(if key_is_identifier { "Identifier" } else { "MemberExpression" }))
                .into_iter()
                .filter(|p| same_chain(j, Some(p.node), Some(key)) && (!key_is_identifier || is_reference(j, p)) && j.lookup(p, &root_name).map(|s| s.node) == Some(key_scope))
                .collect();
            if reads.is_empty() {
                continue;
            }
            let compared = reads.iter().all(|p| p.parent().map(|x| j.ast.is(x, "BinaryExpression") && matches!(j.ast.str_of(x, "operator"), Some("===" | "!=="))).unwrap_or(false));
            if !compared {
                continue;
            }
            for p in &reads {
                let replacement = j.identifier("itemKey");
                created.insert(replacement);
                j.replace(p, replacement);
            }
            // A parsed pattern keeps its one-line source when printed.
            let mode = j.mode;
            let file = match crate::commands::upgrade::recast::parse(&mut j.ast, "({itemKey}) => {}", mode) {
                Ok(p) => p.file,
                Err(_) => continue,
            };
            let arrow = j.find_from(&NPath { node: file, parents: vec![] }, Some("ArrowFunctionExpression")).first().map(|p| p.node);
            let pattern = match arrow.and_then(|a| j.ast.list(a, "params").first().copied()) {
                Some(p) => p,
                None => continue,
            };
            if let Some(prop) = j.ast.list(pattern, "properties").first().copied() {
                if let Some(k) = j.ast.child(prop, "key") {
                    created.insert(k);
                }
                if let Some(v) = j.ast.child(prop, "value") {
                    created.insert(v);
                }
            }
            j.ast.set_list(handler, "params", vec![pattern]);
        }
    }
}

/// A key for a node's shape that ignores source positions.
fn shape_of(j: &J, v: &V, out: &mut String) {
    match v {
        V::Undef => out.push('u'),
        V::Null => out.push('n'),
        V::Bool(b) => out.push_str(if *b { "t" } else { "f" }),
        V::Num(n) => {
            out.push('#');
            out.push_str(&crate::json::js_number_to_string(*n));
        }
        V::Str(s) => {
            out.push_str(&format!("{:?}", s));
        }
        V::Arr(a) => {
            out.push('[');
            for x in a {
                shape_of(j, x, out);
                out.push(',');
            }
            out.push(']');
        }
        V::Obj(o) => {
            out.push('{');
            for (k, x) in o {
                if SKIPPED_KEYS.contains(k) {
                    continue;
                }
                out.push_str(k);
                out.push(':');
                shape_of(j, x, out);
                out.push(',');
            }
            out.push('}');
        }
        V::Node(n) => {
            let node = j.ast.node(*n);
            // A builder's node carries every default field, so it never
            // prints like a parsed one.
            out.push_str(if node.start.is_none() && node.original.is_none() { "<b:" } else { "<p:" });
            out.push_str(node.ty);
            for (k, x) in &node.fields {
                if SKIPPED_KEYS.contains(k) {
                    continue;
                }
                out.push(' ');
                out.push_str(k);
                out.push('=');
                shape_of(j, x, out);
            }
            out.push('>');
        }
    }
}

enum Rewrite {
    Drop { opening: usize, attrs: Vec<usize> },
    Migrate(Box<Migration>),
}

struct Migration {
    row_path: NPath,
    opening: usize,
    actions: usize,
    behavior: Option<usize>,
    value: Option<usize>,
    objects: Vec<SwipeObject>,
    plans: Option<Vec<IdPlan>>,
    behavior_value: Option<usize>,
    behavior_text: Option<String>,
    key_attribute: Option<usize>,
    place_comment: &'static str,
}

pub fn migrate_item_swipe_actions(source: &str, path: &str, _o: &Value) -> TResult {
    let mut j = parse_file(source, path)?;
    let mut has_changes = false;
    let mut rewrites: Vec<Rewrite> = vec![];
    let mut created: HashSet<usize> = HashSet::new();
    let mut swipe_options: HashSet<usize> = HashSet::new();
    for p in j.find("JSXAttribute") {
        let n = j.ast.child(p.node, "name");
        if n.and_then(|n| j.ast.str_of(n, "name")) != Some("swipeActions") {
            continue;
        }
        fn collect(j: &J, node: Option<usize>, out: &mut HashSet<usize>) {
            let v = match unwrap(j, node) {
                Some(v) => v,
                None => return,
            };
            match j.ast.ty(v) {
                "ObjectExpression" => {
                    out.insert(v);
                }
                "ConditionalExpression" => {
                    collect(j, j.ast.child(v, "consequent"), out);
                    collect(j, j.ast.child(v, "alternate"), out);
                }
                "LogicalExpression" => {
                    collect(j, j.ast.child(v, "left"), out);
                    collect(j, j.ast.child(v, "right"), out);
                }
                _ => {}
            }
        }
        let expr = j.ast.child(p.node, "value").and_then(|v| j.ast.child(v, "expression"));
        collect(&j, expr, &mut swipe_options);
    }

    let mi = |s: &str| jsre::test(CORE_IMPORT_RE, "", s);
    let norm = |s: &str| s.to_string();
    let old: &[&str] = &["swipeActions", "swipeBehavior"];
    let comps: &[(&str, &[&str])] = &[("Item", old), ("ListItem", old)];
    let opts = PropOptions { matches_import: &mi, components: comps, normalize: &norm };
    let imports = imported_components(&j, &opts);
    if !imports.direct.is_empty() || !imports.namespaces.is_empty() {
        for row_path in j.find("JSXOpeningElement") {
            let name = match j.ast.child(row_path.node, "name") {
                Some(n) => n,
                None => continue,
            };
            let resolved = match resolve_imported_component(&j, name, &row_path, &imports, &opts) {
                Some(r) => r,
                None => continue,
            };
            let opening = row_path.node;
            let attributes = j.ast.list(opening, "attributes");
            let named = |j: &J, name: &str| attributes.iter().copied().find(|&a| j.ast.is(a, "JSXAttribute") && j.ast.child(a, "name").and_then(|n| j.ast.str_of(n, "name")) == Some(name));
            let actions = named(&j, "swipeActions");
            let behavior = named(&j, "swipeBehavior");
            let swipe = named(&j, "swipe");
            let spreads: Vec<usize> = attributes.iter().copied().filter(|&a| j.ast.is(a, "JSXSpreadAttribute")).collect();
            if swipe.is_some() {
                if actions.is_some() || behavior.is_some() {
                    rewrites.push(Rewrite::Drop { opening, attrs: actions.into_iter().chain(behavior).collect() });
                }
                continue;
            }
            if spreads.iter().any(|&s| !carries_no_swipe_props(&j, s, &row_path)) {
                let target = actions.or(behavior).unwrap_or(spreads[0]);
                has_changes = add_comment(&mut j, target, SPREAD_COMMENT) || has_changes;
                continue;
            }
            let actions = match actions {
                Some(a) => a,
                None => {
                    if let Some(b) = behavior {
                        rewrites.push(Rewrite::Drop { opening, attrs: vec![b] });
                    }
                    continue;
                }
            };
            let value = attribute_value(&j, actions);
            let objects = match swipe_objects(&j, value) {
                Some(o) => o,
                None => {
                    has_changes = add_comment(&mut j, actions, VALUE_COMMENT) || has_changes;
                    continue;
                }
            };
            let plans = if objects.len() == 2 {
                match branch_plans(&j, &objects) {
                    Some(p) => Some(p),
                    None => {
                        has_changes = add_comment(&mut j, actions, BRANCH_KEY_COMMENT) || has_changes;
                        continue;
                    }
                }
            } else {
                None
            };
            let behavior_value = behavior.and_then(|b| attribute_value(&j, b));
            let behavior_text = behavior_value.and_then(|b| static_string(&j, Some(b)));
            let is_list_item = resolved.0 == "ListItem";
            let key_attribute = if is_list_item { named(&j, "itemKey") } else { None };
            let place_comment = if is_list_item { PLACE_COMMENT } else { ITEM_PLACE_COMMENT };
            rewrites.push(Rewrite::Migrate(Box::new(Migration { row_path: row_path.clone(), opening, actions, behavior, value, objects, plans, behavior_value, behavior_text, key_attribute, place_comment })));
        }
    }

    let mut definitions: HashMap<String, String> = HashMap::new();
    let mut definition_nodes: HashMap<String, usize> = HashMap::new();
    let mut owners: Vec<usize> = vec![];
    for rewrite in rewrites {
        match rewrite {
            Rewrite::Drop { opening, attrs } => {
                let kept: Vec<usize> = j.ast.list(opening, "attributes").into_iter().filter(|a| !attrs.contains(a)).collect();
                j.ast.set_list(opening, "attributes", kept);
            }
            Rewrite::Migrate(m) => {
                let create = ensure_create_import(&mut j);
                let mut expression = unwrap(&j, m.value);
                for (index, o) in m.objects.iter().enumerate() {
                    let object_path = j.find_from(&m.row_path, Some("ObjectExpression")).into_iter().find(|p| p.node == o.object);
                    let object_path = match object_path {
                        Some(p) => p,
                        None => continue,
                    };
                    if let Some(k) = m.key_attribute {
                        read_item_key(&mut j, &m.row_path, &object_path, &o.sides, k, &mut created);
                    }
                    let plan = match &m.plans {
                        None => {
                            let p = plan_ids(&j, &o.sides, &Shared::new(), &HashSet::new());
                            apply_ids(&mut j, &p);
                            p
                        }
                        Some(plans) => {
                            apply_ids(&mut j, &plans[index]);
                            plans[index].clone()
                        }
                    };
                    let name_comment = if plan.branch_positional { BRANCH_NAME_COMMENT } else { NAME_COMMENT };
                    if let Some(bv) = m.behavior_value {
                        if m.behavior_text.as_deref() != Some("reveal") {
                            let b = match &m.behavior_text {
                                None => bv,
                                Some(t) => j.string_literal(t),
                            };
                            options_of(&mut j, o.object, b);
                        }
                    }
                    let analysis = Analysis { created: &created, options: &swipe_options };
                    let placement = analysis.placement_of(&j, &m.row_path, &object_path);
                    let replacement = match placement {
                        None => {
                            let callee = j.identifier(&create);
                            let call = j.b("CallExpression", vec![("callee", V::Node(callee)), ("arguments", V::Arr(vec![V::Node(o.object)]))]);
                            add_comment(&mut j, m.actions, m.place_comment);
                            if plan.positional {
                                add_comment(&mut j, m.actions, name_comment);
                            }
                            call
                        }
                        Some(placement) => {
                            let owner_key = match placement.owner {
                                None => "module".to_string(),
                                Some(owner) => {
                                    if !owners.contains(&owner) {
                                        owners.push(owner);
                                    }
                                    format!("owner-{}", owners.iter().position(|&x| x == owner).unwrap())
                                }
                            };
                            let mut shape = String::new();
                            shape_of(&j, &V::Node(o.object), &mut shape);
                            let key = format!("{}\u{0}{}", owner_key, shape);
                            let mut name = definitions.get(&key).cloned();
                            if let Some(n) = &name {
                                if placement.after != After::Undefined {
                                    let point = insertion_point(&j, &placement, &m.row_path);
                                    let at = point.map(|(c, _)| j.ast.list(c, "body").iter().position(|&x| Some(x) == definition_nodes.get(n).copied()).map(|i| i as i64).unwrap_or(-1)).unwrap_or(-1);
                                    if point.is_none() || at == -1 || at > point.unwrap().1 {
                                        name = None;
                                    }
                                }
                            }
                            let name = match name {
                                Some(n) => n,
                                None => {
                                    let name = free_name(&j, &swipe_name(&plan.ids, plan.positional));
                                    let callee = j.identifier(&create);
                                    let call = j.b("CallExpression", vec![("callee", V::Node(callee)), ("arguments", V::Arr(vec![V::Node(o.object)]))]);
                                    let init = match placement.owner {
                                        None => call,
                                        Some(_) => {
                                            let memo = ensure_use_memo(&mut j);
                                            let arrow = j.b("ArrowFunctionExpression", vec![("params", V::Arr(vec![])), ("body", V::Node(call))]);
                                            let mut deps = vec![];
                                            for dep in &placement.deps {
                                                let d = j.identifier(dep);
                                                created.insert(d);
                                                deps.push(V::Node(d));
                                            }
                                            let arr = j.b("ArrayExpression", vec![("elements", V::Arr(deps))]);
                                            j.b("CallExpression", vec![("callee", V::Node(memo)), ("arguments", V::Arr(vec![V::Node(arrow), V::Node(arr)]))])
                                        }
                                    };
                                    let id = j.identifier(&name);
                                    let declarator = j.b("VariableDeclarator", vec![("id", V::Node(id)), ("init", V::Node(init))]);
                                    let declaration = j.b("VariableDeclaration", vec![("kind", V::s("const")), ("declarations", V::Arr(vec![V::Node(declarator)]))]);
                                    if plan.positional {
                                        add_comment(&mut j, declaration, name_comment);
                                    }
                                    insert_definition(&mut j, &placement, &m.row_path, declaration);
                                    definition_nodes.insert(name.clone(), declaration);
                                    definitions.insert(key, name.clone());
                                    name
                                }
                            };
                            j.identifier(&name)
                        }
                    };
                    match o.replace {
                        None => expression = Some(replacement),
                        Some((cond, branch)) => j.ast.set_node(cond, branch, replacement),
                    }
                }
                let n = j.jsx_identifier("swipe");
                j.ast.set_node(m.actions, "name", n);
                let container = j.jsx_expression_container(expression.unwrap());
                j.ast.set_node(m.actions, "value", container);
                let kept: Vec<usize> = j.ast.list(m.opening, "attributes").into_iter().filter(|&a| Some(a) != m.behavior).collect();
                j.ast.set_list(m.opening, "attributes", kept);
            }
        }
        has_changes = true;
    }
    if !has_changes {
        return Ok(None);
    }
    Ok(Some(j.to_source_single()))
}

//! The keys in a theme's part blocks that Core cannot build as written
//! (`api/theme/build/style-keys.mjs`): a pseudo key that is no single
//! selector (`pseudoKeyProblem`), a key a block holds where none nests, a
//! custom property whose name Core renames, a vendor prefix written without
//! its dash, and a map of values to blocks as other styling libraries write
//! variants (`partKeyProblem`). The editor's judge of a theme's own source
//! refuses them with these reasons.

use crate::css::parser::{parse_selector_list, Node, NodeKind};
use crate::css::tokenizer as t;
use super::err::{not_cloned, R};
use crate::json::Value;
use std::collections::HashSet;

/// The editor's tables of what a theme's own source may write.
pub fn own_table(key: &str) -> &'static Value {
    &super::tables::data()["own"][key]
}

fn own_set(key: &str) -> HashSet<String> {
    own_table(key).as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// `isBlock(value)`: a plain object (an array, a boxed primitive or a
/// value the engine marks is a value).
pub fn is_block(v: &Value) -> bool {
    matches!(v, Value::Object(m) if !m.contains_key("__js"))
}

/// `value === undefined` over the engine's marked values.
pub fn is_undefined(v: Option<&Value>) -> bool {
    match v {
        None => true,
        Some(Value::Object(m)) => m.get("__js").and_then(|x| x.as_str()) == Some("undefined"),
        _ => false,
    }
}

fn utf16_slice(s: &str, from: usize, to: usize) -> String {
    let u: Vec<u16> = s.encode_utf16().collect();
    let from = from.min(u.len());
    let to = to.clamp(from, u.len());
    String::from_utf16_lossy(&u[from..to])
}

fn closer(o: char) -> char {
    match o {
        '(' => ')',
        '[' => ']',
        _ => '}',
    }
}

/// `pseudoKeyProblem(key)`.
pub fn pseudo_key_problem(key: &str) -> R<Option<String>> {
    let mut open: Vec<char> = vec![];
    let mut unclosed: Option<&str> = None;
    let mut commas: Vec<usize> = vec![];
    let units: Vec<u16> = key.encode_utf16().collect();
    t::tokenize(&units, |ty, start, end| {
        let text = String::from_utf16_lossy(&units[start..end]);
        if ty == t::FUNCTION || ty == t::LEFT_PARENTHESIS {
            open.push('(');
        } else if ty == t::LEFT_SQUARE_BRACKET {
            open.push('[');
        } else if ty == t::LEFT_CURLY_BRACKET {
            open.push('{');
        } else if (ty == t::RIGHT_PARENTHESIS || ty == t::RIGHT_SQUARE_BRACKET || ty == t::RIGHT_CURLY_BRACKET) && !open.is_empty() && closer(*open.last().unwrap()).to_string() == text {
            open.pop();
        } else if ty == t::COMMA && open.is_empty() {
            commas.push(start);
        } else if (ty == t::STRING && (text.encode_utf16().count() < 2 || text.chars().last() != text.chars().next())) || ty == t::BAD_STRING {
            unclosed.get_or_insert("a quote");
        } else if ty == t::COMMENT && !(text.starts_with("/*") && text.ends_with("*/") && text.encode_utf16().count() >= 4) {
            unclosed.get_or_insert("a comment");
        }
    });
    let drops = "the build writes a selector the browser reads on through the rules after it, and it drops them all";
    if let Some(u) = unclosed {
        return Ok(Some(format!("{key} leaves {u} open, so {drops}")));
    }
    if !open.is_empty() {
        let closed = format!("{key}{}", open.iter().rev().map(|o| closer(*o)).collect::<String>());
        let what = if *open.last().unwrap() == '(' { "a parenthesis" } else { "a bracket" };
        let meant = if pseudo_key_problem(&closed)?.is_some() { String::new() } else { format!("; did you mean '{closed}'?") };
        return Ok(Some(format!("{key} leaves {what} open, so {drops}{meant}")));
    }
    let ast = match parse_selector_list(&format!(".p{key}"), true) {
        Ok(a) => a,
        // css-tree's own reason for a selector it refuses is not kept by
        // the clone's parser.
        Err(_) => return not_cloned("experimental theme editor: css-tree's reason for a pseudo key it cannot parse"),
    };
    if commas.is_empty() {
        return compound_problem(key, &ast);
    }
    let mut members: Vec<String> = vec![];
    for (i, at) in std::iter::once(None).chain(commas.iter().map(|c| Some(*c))).enumerate() {
        let start = at.map(|a| a + 1).unwrap_or(0);
        let end = commas.get(i).copied().unwrap_or(units.len());
        let m = super::jsr::trim(&utf16_slice(key, start, end)).to_string();
        if !m.is_empty() {
            members.push(m);
        }
    }
    if members.len() < 2 {
        return Ok(Some(format!("{key} holds an empty selector, so the browser drops the rule{}", members.first().map(|m| format!(": write '{m}'")).unwrap_or_default())));
    }
    Ok(Some(format!(
        "{key} is a selector list, and the build puts the part's selector before its first member only, so {} would style every element {} in the app: give each its own key, {}",
        members[1..].join(", "),
        if members.len() > 2 { "they match" } else { "it matches" },
        members.iter().map(|m| format!("'{m}': {{…}}")).collect::<Vec<_>>().join(", ")
    )))
}

/// `textOf(key, node)`.
fn text_of(key: &str, n: &Node) -> String {
    let l = n.loc.expect("parsed with positions");
    utf16_slice(key, l.start.offset.saturating_sub(2), l.end.offset.saturating_sub(2))
}

/// What may follow a pseudo-element: (pseudo-classes, or every one; and
/// whether a pseudo-element may).
#[derive(Clone)]
struct After {
    classes: Option<Vec<&'static str>>,
    elements: bool,
}

fn after_pseudo_element_table(name: &str) -> Option<After> {
    Some(match name {
        "file-selector-button" | "details-content" => After { classes: None, elements: true },
        "selection" => After { classes: Some(vec!["window-inactive"]), elements: false },
        "search-text" => After { classes: Some(vec!["current"]), elements: false },
        "scroll-marker" => After { classes: Some(vec!["target-current"]), elements: false },
        "scroll-marker-group" => After { classes: None, elements: false },
        _ => return None,
    })
}

const AFTER_PSEUDO_ELEMENT_NAMES: [&str; 6] = ["file-selector-button", "details-content", "selection", "search-text", "scroll-marker", "scroll-marker-group"];

/// `knownPseudoElements()`, in order.
fn known_pseudo_elements() -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut add = |s: String| {
        if !out.contains(&s) {
            out.push(s);
        }
    };
    for k in own_table("mdnSelectors").as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
        if let Some(rest) = k.strip_prefix("::") {
            add(rest.strip_suffix("()").unwrap_or(rest).to_string());
        }
    }
    for k in AFTER_PSEUDO_ELEMENT_NAMES {
        add(k.to_string());
    }
    add("highlight".to_string());
    out
}

/// `knownPseudoClasses()`, in order.
fn known_pseudo_classes() -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for k in own_table("mdnSelectors").as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
        if k.starts_with(':') && !k.starts_with("::") {
            let n = &k[1..];
            let n = n.strip_suffix("()").unwrap_or(n).to_string();
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

fn near_in(list: &[String], name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    let max = if name.encode_utf16().count() > 5 { 2 } else { 1 };
    list.iter().find(|k| crate::text::levenshtein::levenshtein_within(k, &lower, 2, true) <= max).cloned()
}

/// `nearPseudoClass(name)`.
fn near_pseudo_class(name: &str) -> Option<String> {
    let known = known_pseudo_classes();
    if known.contains(&name.to_lowercase()) {
        return None;
    }
    near_in(&known, name)
}

/// `nearPseudoElement(name)`.
fn near_pseudo_element(name: &str) -> Option<String> {
    near_in(&known_pseudo_elements(), name)
}

/// `afterPseudoElement(element)`.
fn after_pseudo_element(name: &str, functional: bool) -> After {
    let lower = name.to_lowercase();
    if name.starts_with('-') || !known_pseudo_elements().contains(&lower) {
        return After { classes: None, elements: true };
    }
    if functional {
        return if lower == "highlight" { After { classes: Some(vec![]), elements: false } } else { After { classes: None, elements: true } };
    }
    after_pseudo_element_table(&lower).unwrap_or(After { classes: Some(vec![]), elements: false })
}

/// css-tree's `walk(ast, fn)`: every node, depth first, before its children.
fn walk<'a>(n: &'a Node, f: &mut dyn FnMut(&'a Node)) {
    f(n);
    if let NodeKind::Nth { nth, selector } = &n.kind {
        walk(nth, f);
        if let Some(s) = selector {
            walk(s, f);
        }
        return;
    }
    if let Some(c) = n.kind.children() {
        for x in c {
            walk(x, f);
        }
    }
}

fn pseudo_name(n: &Node) -> Option<(&str, bool, bool)> {
    match &n.kind {
        NodeKind::PseudoClassSelector { name, children } => Some((name, false, children.is_some())),
        NodeKind::PseudoElementSelector { name, children } => Some((name, true, children.is_some())),
        _ => None,
    }
}

/// `compoundProblem(key, ast)`.
fn compound_problem(key: &str, ast: &Node) -> R<Option<String>> {
    let mut why: Option<String> = None;
    let mut capitals: Vec<&Node> = vec![];
    let known_elements = known_pseudo_elements();
    walk(ast, &mut |node| {
        let Some((name, element, _)) = pseudo_name(node) else { return };
        let colons = if element { "::" } else { ":" };
        if element && !name.starts_with('-') && !name.contains('\\') && !known_elements.contains(&name.to_lowercase()) && near_pseudo_element(name).is_some() {
            why.get_or_insert(format!("{key} names ::{name}, a pseudo-element no browser knows, so the browser drops the rule; did you mean ::{}?", near_pseudo_element(name).unwrap()));
        } else if !element && !name.starts_with('-') && !name.contains('\\') && near_pseudo_class(name).is_some() {
            why.get_or_insert(format!("{key} names :{name}, a pseudo-class no browser knows, so the browser drops the rule; did you mean :{}?", near_pseudo_class(name).unwrap()));
        } else if name.contains('\\') {
            why.get_or_insert(format!("{key} escapes a character in {colons}{name}, so the browser reads a pseudo name \"{}\" it does not know and drops the rule", super::jsr::replace(r"\\(.)", "g", name, "$1")));
        } else if !element && name != name.to_lowercase() && ["hover", "active"].contains(&name.to_lowercase().as_str()) {
            capitals.push(node);
        }
    });
    if why.is_some() {
        return Ok(why);
    }
    walk(ast, &mut |node| {
        if why.is_some() {
            return;
        }
        let NodeKind::PseudoClassSelector { name, children: Some(_) } = &node.kind else { return };
        if !["is", "where", "not", "has"].contains(&name.to_lowercase().as_str()) {
            return;
        }
        let outer = name.clone();
        walk(node, &mut |inner| {
            if why.is_none() && matches!(inner.kind, NodeKind::PseudoElementSelector { .. }) {
                why = Some(format!(
                    "{key} puts {} inside :{outer}(), and a pseudo-element matches no element there, so the rule never applies{}: write the pseudo-element on its own, after the part",
                    text_of(key, inner),
                    if ["is", "where"].contains(&outer.to_lowercase().as_str()) { "" } else { " (the browser drops it)" }
                ));
            }
        });
    });
    if why.is_some() {
        return Ok(why);
    }
    walk(ast, &mut |selector| {
        if why.is_some() {
            return;
        }
        let NodeKind::Selector(children) = &selector.kind else { return };
        let mut element: Option<&Node> = None;
        let mut classes: Vec<&Node> = vec![];
        for node in children {
            if why.is_some() {
                return;
            }
            if matches!(node.kind, NodeKind::Combinator(_)) {
                element = None;
                continue;
            }
            let takes = element.map(|e| {
                let (n, _, f) = pseudo_name(e).unwrap();
                after_pseudo_element(n, f)
            });
            match &node.kind {
                NodeKind::PseudoElementSelector { .. } => {
                    if let (Some(tk), Some(e)) = (&takes, element) {
                        if !tk.elements {
                            why = Some(format!(
                                "{key} holds two pseudo-elements ({}, {}), and {} takes none after it, so the browser drops the rule: give each its own key",
                                text_of(key, e),
                                text_of(key, node),
                                text_of(key, e)
                            ));
                        }
                    }
                    element = Some(node);
                }
                NodeKind::PseudoClassSelector { name, .. } => {
                    let (Some(tk), Some(e)) = (&takes, element) else { continue };
                    let Some(list) = &tk.classes else { continue };
                    if list.contains(&name.to_lowercase().as_str()) {
                        continue;
                    }
                    let single = children.iter().all(|x| !matches!(x.kind, NodeKind::Combinator(_))) && children.last().map(|l| std::ptr::eq(l, node)).unwrap_or(false);
                    classes.push(node);
                    let moved = if single {
                        let at = e.loc.unwrap().start.offset.saturating_sub(2);
                        Some(format!("{}{}{}", utf16_slice(key, 0, at), classes.iter().map(|c| text_of(key, c)).collect::<String>(), text_of(key, e)))
                    } else {
                        None
                    };
                    let only = if list.is_empty() { "no pseudo-class".to_string() } else { format!("only {}", list.iter().map(|c| format!(":{c}")).collect::<Vec<_>>().join(", ")) };
                    let fix = match moved {
                        Some(m) if matches!(pseudo_key_problem(&m), Ok(None)) => format!("; to style it while the part is {}, write '{m}'", text_of(key, node)),
                        _ => String::new(),
                    };
                    why = Some(format!("{key} puts {} after {}, which takes {only} after it, so the browser drops the rule{fix}", text_of(key, node), text_of(key, e)));
                }
                _ => {}
            }
        }
    });
    if why.is_some() {
        return Ok(why);
    }
    if capitals.is_empty() {
        return Ok(None);
    }
    let mut fixed: Vec<u16> = key.encode_utf16().collect();
    for node in capitals.iter().rev() {
        let (name, element, _) = pseudo_name(node).unwrap();
        let at = node.loc.unwrap().start.offset - 2 + if element { 2 } else { 1 };
        let len = name.encode_utf16().count();
        let lower: Vec<u16> = String::from_utf16_lossy(&fixed[at..at + len]).to_lowercase().encode_utf16().collect();
        fixed.splice(at..at + len, lower);
    }
    Ok(Some(format!(
        "{key} writes {} in capitals, which a browser reads either way, but Core reads :hover and :active by their lower-case names (a disabled part's hover guard, the press model): write '{}'",
        capitals.iter().map(|n| format!(":{}", pseudo_name(n).unwrap().0)).collect::<Vec<_>>().join(", "),
        String::from_utf16_lossy(&fixed)
    )))
}

/// `partPropertyNameProblem(name)`.
pub fn part_property_name_problem(name: &str) -> Option<String> {
    let built = super::jsr::replace_with(r"[A-Z]", "g", name, |m, _| format!("-{}", m[0].unwrap_or("").to_lowercase()));
    if super::jsr::test(r"^(webkit|moz|ms|o)-", "", &built) {
        return Some(format!("{name} builds {built}, with no leading dash, a property no browser reads: a vendor prefix starts with a dash, so write '-{built}'"));
    }
    if built.starts_with('-') && !super::jsr::test(r"^-(webkit|moz|ms|o|khtml)-[a-z]", "", &built) {
        let meant = if super::jsr::test("[a-z]", "", name) {
            let mut c = name.chars();
            c.next().map(|f| f.to_lowercase().collect::<String>() + c.as_str()).unwrap_or_default()
        } else {
            name.to_lowercase()
        };
        let such = if super::jsr::test("^[A-Za-z]", "", name) { format!(", such as {meant}") } else { String::new() };
        return Some(format!("{name} builds {built}, a property no browser reads: a property name starts with a lower-case letter{such}"));
    }
    None
}

/// The block a key is in (`PartBlock`).
#[derive(Clone, Copy, PartialEq)]
pub enum PartBlock {
    Style,
    Mode,
    Pseudo,
}

/// `innerBlock(key, kind)`.
pub fn inner_block(key: &str, kind: PartBlock) -> PartBlock {
    if kind == PartBlock::Style && (key == "@light" || key == "@dark") {
        PartBlock::Mode
    } else {
        PartBlock::Pseudo
    }
}

/// `partKeyProblem(key, value, kind)`.
pub fn part_key_problem(key: &str, value: &Value, kind: PartBlock) -> R<Option<String>> {
    if is_undefined(Some(value)) {
        return Ok(None);
    }
    if super::jsr::trim(key).is_empty() {
        return Ok(Some(format!(
            "an empty key holds {}, which the build writes as a declaration with no property, and the browser drops it: name the property or the pseudo key",
            if is_block(value) { "a block" } else { "a value" }
        )));
    }
    if key.starts_with("--") {
        return Ok(part_custom_property_problem(key));
    }
    if is_block(value) {
        if key.starts_with(':') && kind != PartBlock::Pseudo {
            return pseudo_key_problem(key);
        }
        if kind == PartBlock::Style && (key == "@light" || key == "@dark") {
            return Ok(None);
        }
        if kind == PartBlock::Style {
            if let Some(keys) = variant_map_keys(key, value) {
                return Ok(Some(variant_map_message(key, &keys)));
            }
        }
        let only = match kind {
            PartBlock::Pseudo => "a pseudo key holds properties only".to_string(),
            k => format!("only a pseudo key (':hover', '::before'){} holds one here", if k == PartBlock::Style { " or @light / @dark" } else { "" }),
        };
        return Ok(Some(format!("{key} holds a block, but {only}, so the build writes it as a declaration the browser drops")));
    }
    if key.starts_with(':') || key.starts_with('@') {
        return Ok(None);
    }
    Ok(part_property_name_problem(key))
}

/// `partCustomPropertyProblem(name)`.
pub fn part_custom_property_problem(name: &str) -> Option<String> {
    if name == "--" {
        return Some("-- is no custom property name (CSS keeps it for itself), so the browser drops the declaration: give the property a name after the dashes, such as --my-value".into());
    }
    if !super::jsr::test("[A-Z]", "", name) {
        return None;
    }
    let built = super::jsr::replace_with(r"[A-Z]", "g", name, |m, _| format!("-{}", m[0].unwrap_or("").to_lowercase()));
    let lower = if super::jsr::test("[a-z][A-Z]", "", name) { built.clone() } else { name.to_lowercase() };
    Some(format!("{name} has capitals, and the build writes a part's property names in kebab case, so it would set {built} while var({name}) reads {name} (custom properties are case-sensitive): name it in lower case, such as {lower}, wherever the theme sets or reads it"))
}

/// `variantMapKeys(key, value)`.
pub fn variant_map_keys(key: &str, value: &Value) -> Option<Vec<String>> {
    if key.is_empty() || key == "selectors" || super::jsr::test("^[:@&]", "", key) || !is_block(value) {
        return None;
    }
    let entries_all: Vec<(&String, &Value)> = value.as_object()?.iter().collect();
    if entries_all.is_empty() || entries_all.iter().any(|(k, _)| !super::jsr::test(r"^[\w-]+$", "", k)) || !entries_all.iter().all(|(_, v)| is_block(v) && !v.as_object().unwrap().is_empty()) {
        return None;
    }
    if key == "variants" {
        let inner: Vec<Option<Vec<String>>> = entries_all.iter().map(|(k, v)| variant_map_keys(k, v)).collect();
        if inner.iter().all(|x| x.is_some()) {
            return Some(inner.into_iter().flatten().flatten().collect());
        }
    }
    Some(entries_all.iter().map(|(k, _)| format!("{key}:{k}")).collect())
}

/// `variantMapMessage(key, keys)`.
fn variant_map_message(key: &str, keys: &[String]) -> String {
    let shown: Vec<String> = keys.iter().take(3).map(|k| format!("'{k}': {{…}}")).collect();
    format!(
        "{key} holds a block for each value, as other styling libraries write variants, and the build writes it as a declaration the browser drops: write each value as a style key of the part, such as {}{} (join keys with + for several props at once)",
        shown.join(", "),
        if keys.len() > 3 { ", …" } else { "" }
    )
}

/// The pseudo-class names the editor's tables know (`CSS_PSEUDO_CLASSES`).
pub fn css_pseudo_classes() -> HashSet<String> {
    own_set("pseudoClasses")
}

/// `CSS_PSEUDO_ELEMENTS`, in order.
pub fn css_pseudo_elements() -> Vec<String> {
    own_table("pseudoElements").as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// `CSS_PSEUDO_CLASSES`, in order.
pub fn css_pseudo_classes_list() -> Vec<String> {
    own_table("pseudoClasses").as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// `ONE_COLON_PSEUDO_ELEMENTS`.
pub fn one_colon_pseudo_elements() -> HashSet<String> {
    own_set("oneColonPseudoElements")
}

/// `vendorProperties()`, in order.
pub fn vendor_properties() -> Vec<String> {
    own_table("vendorProperties").as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

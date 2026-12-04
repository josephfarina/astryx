//! The theme settings a build writes that do not show as written
//! (`api/theme/build/setting-effects.mjs`): read from the component rules
//! Core generates for the theme, through the css-tree port beside this
//! module. A declaration of the theme does not show as written when another
//! rule of the theme layer that reaches the same element sets the same
//! property (or a shorthand over it, or a longhand of it) to another value
//! and wins there: `hidden` everywhere, `loses` in a narrower situation, or
//! `collides` where the cascade, not the theme, decides.

use super::css_data::{covers_property, longhands_of};
use crate::css::generate::{generate, GenError};
use crate::css::parser::{parse_stylesheet, Node, NodeKind};
use crate::js::live::LiveSession;
use crate::json::{self, Map, Value};
use boa_engine::{JsObject, JsValue};
use std::collections::HashMap;

/// JS `\s` (and what `String#trim` removes).
fn js_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{B}' | '\u{C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}')
}

fn js_trim(s: &str) -> &str {
    s.trim_matches(js_space)
}

/// A JS line terminator, which `.` in a regular expression does not match.
fn line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// What a selector reaches: its part, the attributes and states its subject
/// requires, the pseudo-element it styles, and the rest as conditions.
#[derive(Clone, Debug)]
pub struct Situation {
    pub part: String,
    /// Attribute name to value (None: present), in the order first set.
    pub attrs: Vec<(String, Option<String>)>,
    pub states: Vec<String>,
    pub element: String,
    pub conditions: Vec<String>,
    pub specificity: [i64; 3],
}

impl Situation {
    fn attr(&self, name: &str) -> Option<&Option<String>> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }
    fn set_attr(&mut self, name: String, value: Option<String>) {
        match self.attrs.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = value,
            None => self.attrs.push((name, value)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Decl {
    pub selector: String,
    pub property: String,
    pub value: String,
    pub important: bool,
    pub order: usize,
    pub rule: usize,
    pub at: Situation,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum From {
    Theme,
    Extended,
}

impl From {
    fn name(self) -> &'static str {
        match self {
            From::Theme => "theme",
            From::Extended => "extended",
        }
    }
}

/// One side of a rule as a build reports it, with the key path a source
/// writes it at.
#[derive(Clone, Debug)]
pub struct RuleSide {
    pub part: String,
    pub key: String,
    pub state: Option<String>,
    pub element: Option<String>,
    pub conditions: Vec<String>,
    pub property: String,
    pub value: String,
    pub from: From,
    pub signature: String,
    pub path: Option<Vec<String>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Hidden,
    Loses,
    Collides,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Hidden => "hidden",
            Kind::Loses => "loses",
            Kind::Collides => "collides",
        }
    }
    fn rank(self) -> u8 {
        match self {
            Kind::Hidden => 0,
            Kind::Loses => 1,
            Kind::Collides => 2,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Rival {
    pub kind: Kind,
    pub wins: bool,
    pub by: RuleSide,
    pub why: String,
}

#[derive(Clone, Debug)]
pub struct Issue {
    pub mine: RuleSide,
    pub kind: Kind,
    pub wins: bool,
    pub by: RuleSide,
    pub why: String,
    pub against: Vec<Rival>,
}

// --- reading the rules ---

fn text(n: &Node) -> Result<String, GenError> {
    generate(n)
}

fn compare(a: &[i64; 3], b: &[i64; 3]) -> i64 {
    let d0 = a[0] - b[0];
    if d0 != 0 {
        return d0;
    }
    let d1 = a[1] - b[1];
    if d1 != 0 {
        return d1;
    }
    a[2] - b[2]
}

/// The selectors inside a pseudo-class's argument, each as its node list.
fn selectors_in(node: &Node) -> Vec<&Vec<Node>> {
    fn visit<'a>(n: &'a Node, out: &mut Vec<&'a Vec<Node>>) {
        if let NodeKind::Selector(c) = &n.kind {
            out.push(c);
        } else if let Some(children) = n.children() {
            for c in children {
                visit(c, out);
            }
        }
    }
    let mut out = Vec::new();
    for c in node.children().map(|c| c.as_slice()).unwrap_or(&[]) {
        visit(c, &mut out);
    }
    out
}

fn most_specific(list: &[&Vec<Node>]) -> Option<[i64; 3]> {
    let mut all: Vec<[i64; 3]> = list.iter().map(|s| specificity_of(s)).collect();
    all.sort_by(|a, b| compare(a, b).cmp(&0));
    all.last().copied()
}

/// The specificity of a selector node list, by Selectors Level 4.
fn specificity_of(nodes: &[Node]) -> [i64; 3] {
    let mut s = [0i64; 3];
    let add = |s: &mut [i64; 3], m: [i64; 3]| {
        s[0] += m[0];
        s[1] += m[1];
        s[2] += m[2];
    };
    for n in nodes {
        match &n.kind {
            NodeKind::IdSelector(_) => s[0] += 1,
            NodeKind::ClassSelector(_) | NodeKind::AttributeSelector { .. } => s[1] += 1,
            NodeKind::TypeSelector(name) if name != "*" => s[2] += 1,
            NodeKind::PseudoElementSelector { .. } => s[2] += 1,
            NodeKind::PseudoClassSelector { name, .. } => {
                let name = name.to_lowercase();
                if name == "where" {
                    continue;
                }
                let list = selectors_in(n);
                if matches!(name.as_str(), "is" | "not" | "has" | "matches") {
                    if let Some(m) = most_specific(&list) {
                        add(&mut s, m);
                    }
                } else if is_nth_child(&name) && !list.is_empty() {
                    s[1] += 1;
                    if let Some(m) = most_specific(&list) {
                        add(&mut s, m);
                    }
                } else {
                    s[1] += 1;
                }
            }
            _ => {}
        }
    }
    s
}

fn is_nth_child(name: &str) -> bool {
    name == "nth-child" || name == "nth-last-child"
}

/// The part a class names (`astryx-<part>`).
fn part_class(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("astryx-")?;
    (!rest.is_empty() && !rest.chars().any(line_terminator)).then_some(rest)
}

/// The situation a selector reaches; None for one that reaches no part.
fn situation_of(nodes: &[Node], media: &[String]) -> Result<Option<Situation>, GenError> {
    let last_combinator = nodes.iter().rposition(|n| matches!(n.kind, NodeKind::Combinator(_)));
    let subject = match last_combinator {
        Some(i) => &nodes[i + 1..],
        None => nodes,
    };
    let mut at = Situation { part: String::new(), attrs: Vec::new(), states: Vec::new(), element: String::new(), conditions: media.to_vec(), specificity: specificity_of(nodes) };
    if let Some(i) = last_combinator {
        at.conditions.push(text(&NodeKind::Selector(nodes[..i].to_vec()).into())?);
    }
    fn read(compound: &[Node], at: &mut Situation) -> Result<(), GenError> {
        for n in compound {
            match &n.kind {
                NodeKind::ClassSelector(name) => match part_class(name) {
                    Some(p) if at.part.is_empty() => at.part = p.to_string(),
                    _ => at.states.push(text(n)?),
                },
                NodeKind::AttributeSelector { name, value, .. } => {
                    let v = match value.as_deref().map(|v| (&v.kind, v)) {
                        Some((NodeKind::Str(s), _)) => Some(s.clone()),
                        Some((_, other)) => Some(text(other)?),
                        None => None,
                    };
                    at.set_attr(name.clone(), v);
                }
                NodeKind::PseudoClassSelector { name, .. } => {
                    let name = name.to_lowercase();
                    let list = selectors_in(n);
                    if name == "is" && list.len() == 1 && !list[0].iter().any(|c| matches!(c.kind, NodeKind::Combinator(_))) {
                        let inner = list[0].clone();
                        read(&inner, at)?;
                    } else if name == "where" {
                        at.conditions.push(text(n)?);
                    } else {
                        at.states.push(text(n)?);
                    }
                }
                NodeKind::PseudoElementSelector { .. } => at.element.push_str(&text(n)?),
                _ => at.states.push(text(n)?),
            }
        }
        Ok(())
    }
    read(subject, &mut at)?;
    Ok(if at.part.is_empty() { None } else { Some(at) })
}

/// The media conditions Core wraps a themed `:active` in (the press model).
const COARSE_POINTER: [&str; 2] = ["(pointer:coarse)", "notalland(pointer:coarse)"];

/// `declarationsOf(rules)`: every declaration of a list of rules, in cascade
/// order, with the situation its selector reaches (one per selector).
pub fn declarations_of(rules: &[String]) -> Result<Vec<Decl>, GenError> {
    let ast = parse_stylesheet(&rules.join("\n"));
    let mut out = Vec::new();
    let mut order = 0usize;
    let mut rule = 0usize;
    fn walk(node: &Node, media: &[String], coarse: bool, out: &mut Vec<Decl>, order: &mut usize, rule: &mut usize) -> Result<(), GenError> {
        for child in node.children().map(|c| c.as_slice()).unwrap_or(&[]) {
            if let NodeKind::Atrule { name, prelude, block } = &child.kind {
                let prelude = match prelude {
                    Some(p) => text(p)?,
                    None => String::new(),
                };
                // A themed `:active` is one setting Core writes twice: as
                // `:active` off a coarse pointer, and under one as its press
                // attribute. The first is read as plain `:active`; the press
                // copy is skipped.
                let bare: String = prelude.chars().filter(|c| !js_space(*c)).collect();
                if name == "media" && COARSE_POINTER.contains(&bare.as_str()) {
                    if let Some(b) = block {
                        walk(b, media, bare == "(pointer:coarse)", out, order, rule)?;
                    }
                    continue;
                }
                if let Some(b) = block {
                    let mut m = media.to_vec();
                    m.push(js_trim(&format!("@{name} {prelude}")).to_string());
                    walk(b, &m, coarse, out, order, rule)?;
                }
                continue;
            }
            let NodeKind::Rule { prelude, block } = &child.kind else { continue };
            let NodeKind::SelectorList(selectors) = &prelude.kind else { continue };
            if coarse && text(prelude)?.contains("[data-astryx-press") {
                continue;
            }
            *rule += 1;
            for d in block.children().map(|c| c.as_slice()).unwrap_or(&[]) {
                let NodeKind::Declaration { important, property, value } = &d.kind else { continue };
                *order += 1;
                let value = match &value.kind {
                    NodeKind::Raw(v) => js_trim(v).to_string(),
                    _ => js_trim(&text(value)?).to_string(),
                };
                for sel in selectors {
                    let NodeKind::Selector(nodes) = &sel.kind else { continue };
                    let Some(at) = situation_of(nodes, media)? else { continue };
                    out.push(Decl { selector: text(sel)?, property: property.to_lowercase(), value: value.clone(), important: important.is_some(), order: *order, rule: *rule, at });
                }
            }
        }
        Ok(())
    }
    walk(&ast, &[], false, &mut out, &mut order, &mut rule)?;
    Ok(out)
}

// --- comparing situations ---

/// The style key a situation's attributes name (`base` with none).
fn key_of(at: &Situation) -> String {
    let pairs: Vec<String> = at
        .attrs
        .iter()
        .map(|(name, value)| {
            let prop = camel_attr(name.strip_prefix("data-").unwrap_or(name));
            match value {
                Some(v) if *v != prop => format!("{prop}:{v}"),
                _ => prop,
            }
        })
        .collect();
    if pairs.is_empty() {
        "base".into()
    } else {
        pairs.join("+")
    }
}

/// `.replace(/-([a-z0-9])/g, (_, c) => c.toUpperCase())`.
fn camel_attr(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '-' && i + 1 < chars.len() && (chars[i + 1].is_ascii_lowercase() || chars[i + 1].is_ascii_digit()) {
            out.push(chars[i + 1].to_ascii_uppercase());
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Whether `b`'s situation holds wherever `a`'s does.
fn within(a: &Situation, b: &Situation, conditions: bool) -> bool {
    for (name, value) in &b.attrs {
        match a.attr(name) {
            Some(v) if v == value => {}
            _ => return false,
        }
    }
    b.states.iter().all(|s| a.states.contains(s)) && (!conditions || b.conditions.iter().all(|c| a.conditions.contains(c)))
}

/// The selectors a zero-weight `:not()` condition rules out.
fn ruled_out(condition: &str) -> Vec<String> {
    match condition.strip_prefix(":where(:not(").and_then(|r| r.strip_suffix("))")) {
        Some(inner) if !inner.chars().any(line_terminator) => split_list(inner),
        _ => Vec::new(),
    }
}

fn split_list(list: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i64;
    let mut start = 0usize;
    for (i, c) in list.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(js_trim(&list[start..i]).to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(js_trim(&list[start..]).to_string());
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

fn adds_state(a: &Situation, b: &Situation) -> bool {
    b.states.iter().any(|s| !a.states.contains(s)) || b.attrs.iter().any(|(n, _)| a.attr(n).is_none())
}

/// Whether `b` is a variant of `a`'s part: an attribute it adds is a visual
/// prop with a value, and it adds no other state.
fn variant_rival(a: &Situation, b: &Situation) -> bool {
    let added: Vec<&(String, Option<String>)> = b.attrs.iter().filter(|(n, _)| a.attr(n).is_none()).collect();
    added.iter().any(|(name, value)| matches!(value, Some(v) if v != name.strip_prefix("data-").unwrap_or(name))) && b.states.iter().all(|s| a.states.contains(s))
}

/// Core's private variables (`--_…`, `--astryx-…`), never a setting.
fn private_variable(property: &str) -> bool {
    property.starts_with("--_") || property.starts_with("--astryx-")
}

/// Whether a situation's attributes hold a prop named for the property.
fn choice_at_use(property: &str, at: &Situation) -> bool {
    at.attrs.iter().any(|(name, _)| {
        let prop = name.strip_prefix("data-").unwrap_or(name);
        property == prop || property.ends_with(&format!("-{prop}"))
    })
}

/// `:is(…)` as a whole state, its list.
fn is_list(state: &str) -> Option<&str> {
    let inner = state.strip_prefix(":is(")?.strip_suffix(')')?;
    (!inner.chars().any(line_terminator)).then_some(inner)
}

/// Whether one element can be in both situations at once.
fn meet(a: &Situation, b: &Situation) -> bool {
    if a.part != b.part || a.element != b.element {
        return false;
    }
    for (name, value) in &b.attrs {
        if let Some(v) = a.attr(name) {
            if v != value {
                return false;
            }
        }
    }
    let cond = |s: &Situation| -> Vec<String> { s.conditions.iter().filter(|c| ruled_out(c).is_empty()).cloned().collect() };
    let ca = cond(a);
    let cb = cond(b);
    if !ca.is_empty() && !cb.is_empty() && !(ca.iter().all(|c| cb.contains(c)) || cb.iter().all(|c| ca.contains(c))) {
        return false;
    }
    let excludes = |x: &Situation, y: &Situation| {
        x.conditions.iter().any(|c| {
            let out = ruled_out(c);
            y.states.iter().any(|s| out.contains(s) || is_list(s).map_or(false, |inner| split_list(inner).iter().all(|i| out.contains(i))))
        })
    };
    !excludes(a, b) && !excludes(b, a)
}

fn side(d: &Decl, from: From) -> RuleSide {
    RuleSide {
        part: d.at.part.clone(),
        key: key_of(&d.at),
        state: if d.at.states.is_empty() { None } else { Some(d.at.states.join("")) },
        element: if d.at.element.is_empty() { None } else { Some(d.at.element.clone()) },
        conditions: d.at.conditions.clone(),
        property: d.property.clone(),
        value: d.value.clone(),
        from,
        signature: signature_of(&d.at),
        path: None,
    }
}

fn situation_text(s: &RuleSide) -> String {
    format!(
        "{}{}{}{}",
        s.part,
        s.element.as_deref().unwrap_or(""),
        if s.key == "base" { String::new() } else { format!(" {}", s.key) },
        s.state.as_ref().map(|st| format!(" {st}")).unwrap_or_default()
    )
}

/// JS default sort: by UTF-16 code units of each item's string.
fn js_sorted(mut items: Vec<(String, Value)>) -> Vec<Value> {
    items.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    items.into_iter().map(|(_, v)| v).collect()
}

/// What tells one situation from another.
fn signature_of(at: &Situation) -> String {
    let s = |v: &str| Value::String(v.to_string());
    let attrs = js_sorted(
        at.attrs
            .iter()
            .map(|(n, v)| (format!("{n},{}", v.as_deref().unwrap_or("")), Value::Array(vec![s(n), v.as_deref().map(s).unwrap_or(Value::Null)])))
            .collect(),
    );
    let strings = |list: &[String]| js_sorted(list.iter().map(|x| (x.clone(), s(x))).collect());
    json::stringify(&Value::Array(vec![s(&at.part), s(&at.element), Value::Array(attrs), Value::Array(strings(&at.states)), Value::Array(strings(&at.conditions))]), 0)
}

/// Where the theme's sources write a declaration: its key path and which
/// source (0 nearest).
pub struct Written {
    pub path: Vec<String>,
    pub layer: usize,
}

struct How {
    kind: Kind,
    wins: bool,
    theirs: From,
    weight: i64,
    part: bool,
}

/// `settingEffectIssues(rules, writtenAt, {skip})`.
pub fn setting_effect_issues(rules: &[String], written_at: &mut dyn FnMut(&RuleSide) -> Option<Written>, skip: &dyn Fn(&RuleSide) -> bool) -> Result<Vec<Issue>, GenError> {
    let decls: Vec<Decl> = declarations_of(rules)?.into_iter().filter(|d| !skip(&side(d, From::Theme))).collect();
    let written: Vec<Option<Written>> = decls.iter().map(|d| written_at(&side(d, From::Theme))).collect();
    let layer_of = |i: usize| -> u64 { written[i].as_ref().map(|w| w.layer as u64).unwrap_or(u64::MAX) };
    let mut by_part: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, d) in decls.iter().enumerate() {
        match by_part.iter_mut().find(|(p, _)| *p == d.at.part) {
            Some((_, list)) => list.push(i),
            None => by_part.push((d.at.part.clone(), vec![i])),
        }
    }
    let rivals_of = |part: &str| -> Vec<usize> { by_part.iter().find(|(p, _)| p == part).map(|(_, l)| l.clone()).unwrap_or_default() };

    let settled_where_both = |a: usize, b: usize, layer: u64| -> bool {
        let (da, db) = (&decls[a], &decls[b]);
        let mut both = da.at.clone();
        for (n, v) in &db.at.attrs {
            both.set_attr(n.clone(), v.clone());
        }
        for s in &db.at.states {
            if !both.states.contains(s) {
                both.states.push(s.clone());
            }
        }
        let mut states: Vec<String> = Vec::new();
        for s in &both.states {
            if !states.contains(s) {
                states.push(s.clone());
            }
        }
        both.states = states;
        let mut conditions: Vec<String> = Vec::new();
        for c in da.at.conditions.iter().chain(db.at.conditions.iter()) {
            if !conditions.contains(c) {
                conditions.push(c.clone());
            }
        }
        both.conditions = conditions;
        rivals_of(&da.at.part).into_iter().any(|c| {
            if c == a || c == b || layer_of(c) > layer {
                return false;
            }
            let dc = &decls[c];
            if dc.at.element != da.at.element {
                return false;
            }
            if dc.property != da.property && !covers_property(&dc.property, &da.property) {
                return false;
            }
            if !within(&both, &dc.at, true) {
                return false;
            }
            let w = compare(&dc.at.specificity, &db.at.specificity);
            w > 0 || (w == 0 && dc.order > db.order)
        })
    };

    let against = |a: usize, b: usize, layer: u64| -> Option<How> {
        let (da, db) = (&decls[a], &decls[b]);
        if b == a || db.value == da.value || !meet(&da.at, &db.at) {
            return None;
        }
        // A rule for a prop named for the property is the choice made where
        // the part is used: it is meant to win.
        if choice_at_use(&da.property, &db.at) {
            return None;
        }
        let whole = db.property == da.property || covers_property(&db.property, &da.property);
        let part = !whole && longhands_of(&da.property).iter().any(|p| *p == db.property);
        if !whole && !part {
            return None;
        }
        let theirs = if layer_of(b) == layer { From::Theme } else { From::Extended };
        if part && theirs == From::Theme {
            return None;
        }
        let weight = compare(&db.at.specificity, &da.at.specificity);
        let b_wins = if db.important != da.important { db.important } else { weight > 0 || (weight == 0 && db.order > da.order) };
        let covers = within(&da.at, &db.at, true);
        let narrower = !covers && within(&db.at, &da.at, false);
        let kind = if b_wins {
            Some(if covers && whole {
                Kind::Hidden
            } else if covers || narrower {
                Kind::Loses
            } else {
                Kind::Collides
            })
        } else if weight == 0 && !covers && !narrower && da.important == db.important {
            Some(Kind::Collides)
        } else {
            None
        };
        let kind = kind?;
        if kind != Kind::Hidden && adds_state(&da.at, &db.at) && !variant_rival(&da.at, &db.at) {
            return None;
        }
        if (kind == Kind::Collides || kind == Kind::Loses) && settled_where_both(a, b, layer) {
            return None;
        }
        if theirs == From::Theme && (kind == Kind::Loses || (kind == Kind::Collides && (!b_wins || !variant_rival(&da.at, &db.at)))) {
            return None;
        }
        Some(How { kind, wins: !b_wins, theirs, weight, part })
    };

    let mut found: Vec<(String, Issue)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for a in 0..decls.len() {
        let layer = layer_of(a);
        if layer == u64::MAX || private_variable(&decls[a].property) {
            continue;
        }
        let rivals = rivals_of(&decls[a].at.part);
        // A setting a nearer source hides everywhere it reaches is that
        // source's choice: none of its other rivals counts.
        if rivals.iter().any(|&b| layer_of(b) < layer && against(a, b, layer_of(b)).map_or(false, |h| h.kind == Kind::Hidden)) {
            continue;
        }
        let mut mine = side(&decls[a], From::Theme);
        mine.path = written[a].as_ref().map(|w| w.path.clone());
        let id = format!(
            "{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}",
            mine.part,
            mine.element.as_deref().unwrap_or("null"),
            mine.key,
            mine.state.as_deref().unwrap_or("null"),
            mine.conditions.join(" "),
            mine.property
        );
        for &b in &rivals {
            if layer_of(b) < layer {
                continue;
            }
            let Some(how) = against(a, b, layer) else { continue };
            let mut by = side(&decls[b], how.theirs);
            by.path = written[b].as_ref().map(|w| w.path.clone());
            let why = why_of(how.kind, how.wins, &mine, &by, how.weight, how.part);
            let entry = Rival { kind: how.kind, wins: how.wins, by, why };
            match index.get(&id) {
                None => {
                    index.insert(id.clone(), found.len());
                    found.push((
                        id.clone(),
                        Issue { mine: mine.clone(), kind: entry.kind, wins: entry.wins, by: entry.by.clone(), why: entry.why.clone(), against: vec![entry] },
                    ));
                }
                Some(&i) => {
                    let prev = &mut found[i].1;
                    prev.against.push(entry.clone());
                    if entry.kind.rank() < prev.kind.rank() {
                        prev.kind = entry.kind;
                        prev.wins = entry.wins;
                        prev.by = entry.by;
                        prev.why = entry.why;
                    }
                }
            }
        }
    }
    Ok(found.into_iter().map(|(_, i)| i).collect())
}

fn why_of(kind: Kind, wins: bool, mine: &RuleSide, theirs: &RuleSide, weight: i64, part: bool) -> String {
    let whose = if theirs.from == From::Extended { "the theme it extends, or Core" } else { "this theme" };
    let place = match &theirs.path {
        Some(p) => path_text(&p[..p.len().saturating_sub(1)]),
        None => situation_text(theirs),
    };
    let other = format!("{}: {} ({place}, from {whose})", theirs.property, theirs.value);
    let sets = if theirs.property == mine.property {
        "sets it again".to_string()
    } else if part {
        format!("sets {}, part of {}", theirs.property, mine.property)
    } else {
        format!("sets {} through {}", mine.property, theirs.property)
    };
    match kind {
        Kind::Hidden => format!("never shows: {other} {sets}{}", if weight > 0 { " with a more specific selector" } else { " later at the same weight" }),
        Kind::Loses => format!("does not show on {}: {other} {sets} there", situation_text(theirs)),
        Kind::Collides => {
            if wins {
                format!("shows on {} only because it comes later than {other}, at the same weight", situation_text(theirs))
            } else {
                format!(
                    "does not show where {} also holds: {other} {sets} and wins {}",
                    situation_text(theirs),
                    if weight > 0 { "by a more specific selector" } else { "by coming later" }
                )
            }
        }
    }
}

/// `keyAccess(key)`: `.key`, or `["key"]` for one that is no identifier.
fn key_access(key: &str) -> String {
    let mut chars = key.chars();
    let ident = match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' || c == '$' => chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$'),
        _ => false,
    };
    if ident {
        format!(".{key}")
    } else {
        format!("[{}]", json::stringify(&Value::String(key.to_string()), 0))
    }
}

/// A key path as a theme source reads: `components.tab.selected`.
fn path_text(keys: &[String]) -> String {
    let mut out = keys.first().cloned().unwrap_or_else(|| "undefined".into());
    for k in keys.iter().skip(1) {
        out.push_str(&key_access(k));
    }
    out
}

/// `settingPath(s)`: where a side is written in a theme's source.
fn setting_path(part: &str, key: &str, state: Option<&str>, element: Option<&str>) -> String {
    let nested = format!("{}{}", state.unwrap_or(""), element.unwrap_or(""));
    format!("components{}{}{}", key_access(part), key_access(key), if nested.is_empty() { String::new() } else { key_access(&nested) })
}

/// A property as a theme source writes it: camelCase, a vendor prefix
/// capitalized, a custom property as it is.
fn camel(property: &str) -> String {
    if property.starts_with("--") {
        return property.to_string();
    }
    let mut s = property.to_string();
    let b = s.as_bytes();
    if b.len() >= 2 && b[0] == b'-' && b[1].is_ascii_lowercase() {
        s = format!("{}{}", (b[1] as char).to_ascii_uppercase(), &s[2..]);
    }
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '-' && i + 1 < chars.len() && chars[i + 1].is_ascii_lowercase() {
            out.push(chars[i + 1].to_ascii_uppercase());
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// The key both situations hold in: every prop and state either names.
fn both_keys(a: &str, b: &str) -> String {
    let mut pairs: Vec<&str> = Vec::new();
    for k in [a, b] {
        if k == "base" {
            continue;
        }
        for p in k.split('+') {
            if !pairs.contains(&p) {
                pairs.push(p);
            }
        }
    }
    if pairs.is_empty() {
        "base".into()
    } else {
        pairs.join("+")
    }
}

fn opt(v: Option<&str>) -> Value {
    v.map(|s| Value::String(s.to_string())).unwrap_or(Value::Null)
}

fn strings(list: &[String]) -> Value {
    Value::Array(list.iter().map(|s| Value::String(s.clone())).collect())
}

/// `ruleEntry(r)`: a rule as reported.
fn rule_entry(r: &RuleSide) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("part".into(), Value::String(r.part.clone()));
    m.insert("element".into(), opt(r.element.as_deref()));
    m.insert("key".into(), Value::String(r.key.clone()));
    m.insert("state".into(), opt(r.state.as_deref()));
    m.insert("conditions".into(), strings(&r.conditions));
    m.insert("property".into(), Value::String(r.property.clone()));
    m.insert("value".into(), Value::String(r.value.clone()));
    m.insert("from".into(), Value::String(r.from.name().into()));
    m.insert("path".into(), r.path.as_deref().map(strings).unwrap_or(Value::Null));
    m
}

/// A setting as a build reports it, with its source path, message and fix.
pub struct IssueEntry {
    pub path: Vec<String>,
    pub message: String,
    pub fix: String,
    /// The whole entry, as `--json` writes it.
    pub json: Map<String, Value>,
}

/// `settingIssueEntries(issues)`: one per setting, each with the source path
/// it is written at, its message and the change that makes it show.
pub fn setting_issue_entries(issues: &[Issue]) -> Vec<IssueEntry> {
    let mut out: Vec<IssueEntry> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for issue in issues {
        let m = &issue.mine;
        let id = [
            m.path.as_ref().map(|p| p.join("\u{1}")).unwrap_or_else(|| m.conditions.join(" ")),
            m.part.clone(),
            m.key.clone(),
            m.state.clone().unwrap_or_default(),
            m.element.clone().unwrap_or_default(),
            m.property.clone(),
            m.value.clone(),
            issue.kind.name().to_string(),
            issue.by.key.clone(),
            issue.by.state.clone().unwrap_or_default(),
            issue.by.property.clone(),
        ]
        .join("\u{0}");
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let block_keys = |x: &RuleSide| -> Vec<String> {
            match &x.path {
                Some(p) => p[..p.len().saturating_sub(1)].to_vec(),
                None => {
                    let mut k = vec!["components".to_string(), x.part.clone(), x.key.clone()];
                    if x.state.is_some() || x.element.is_some() {
                        k.push(format!("{}{}", x.state.as_deref().unwrap_or(""), x.element.as_deref().unwrap_or("")));
                    }
                    k
                }
            }
        };
        let at = match &m.path {
            Some(p) => path_text(&p[..p.len().saturating_sub(1)]),
            None => setting_path(&m.part, &m.key, m.state.as_deref(), m.element.as_deref()),
        };
        // A fix for a setting of one color mode names a block of that mode.
        let mode = m.path.as_ref().and_then(|p| p.iter().find(|k| *k == "@light" || *k == "@dark").cloned());
        let in_mode = |keys: Vec<String>| -> Vec<String> {
            match &mode {
                Some(md) if !keys.contains(md) => {
                    let mut k: Vec<String> = keys.iter().take(3).cloned().collect();
                    k.push(md.clone());
                    k.extend(keys.iter().skip(3).cloned());
                    k
                }
                _ => keys,
            }
        };
        let by = path_text(&in_mode(block_keys(&issue.by)));
        let prop = camel(&m.property);
        let other = camel(&issue.by.property);
        let fix = match issue.kind {
            Kind::Hidden => {
                if by == at {
                    format!("write {prop} after {other} in {at}, or give its value in {other}")
                } else if issue.by.signature == m.signature {
                    if other == prop {
                        format!("{by} builds the same rule as {at}, later, and sets {prop} again: write them as one block, with the {prop} you want")
                    } else {
                        format!("{by} builds the same rule as {at}, later: write them as one block, with {prop} after {other}")
                    }
                } else {
                    format!("set {prop} in {by} instead: that rule wins everywhere this one reaches")
                }
            }
            Kind::Loses => format!("set {prop} in {by} too: that rule wins there"),
            Kind::Collides => {
                let mut states: Vec<&str> = Vec::new();
                for s in [m.state.as_deref(), issue.by.state.as_deref()].into_iter().flatten() {
                    if !s.is_empty() && !states.contains(&s) {
                        states.push(s);
                    }
                }
                let state = states.join("");
                let both_side = RuleSide {
                    part: m.part.clone(),
                    key: both_keys(&m.key, &issue.by.key),
                    state: if state.is_empty() { None } else { Some(state) },
                    element: m.element.clone(),
                    path: None,
                    ..m.clone()
                };
                let both = path_text(&in_mode(block_keys(&both_side)));
                format!("set {prop} in {both}, so one rule says what shows when both hold")
            }
        };
        let path = m.path.clone().unwrap_or_else(|| {
            let mut k = vec!["components".to_string(), m.part.clone(), m.key.clone()];
            if m.state.is_some() || m.element.is_some() {
                k.push(format!("{}{}", m.state.as_deref().unwrap_or(""), m.element.as_deref().unwrap_or("")));
            }
            k.push(prop.clone());
            k
        });
        let message = format!("{at}.{prop} ({}) {}", m.value, issue.why);
        let mut json = rule_entry(m);
        json.remove("from");
        json.remove("path");
        json.insert("path".into(), strings(&path));
        json.insert("kind".into(), Value::String(issue.kind.name().into()));
        json.insert("wins".into(), Value::Bool(issue.wins));
        json.insert("by".into(), Value::Object(rule_entry(&issue.by)));
        json.insert("why".into(), Value::String(issue.why.clone()));
        json.insert(
            "against".into(),
            Value::Array(
                issue
                    .against
                    .iter()
                    .map(|r| {
                        let mut e = Map::new();
                        e.insert("kind".into(), Value::String(r.kind.name().into()));
                        e.insert("wins".into(), Value::Bool(r.wins));
                        e.insert("by".into(), Value::Object(rule_entry(&r.by)));
                        e.insert("why".into(), Value::String(r.why.clone()));
                        Value::Object(e)
                    })
                    .collect(),
            ),
        );
        json.insert("message".into(), Value::String(message.clone()));
        json.insert("fix".into(), Value::String(fix.clone()));
        out.push(IssueEntry { path, message, fix, json });
    }
    out
}

// --- the blocks a declaration comes from ---

/// The custom property each block of a probe carries its own value in.
pub const PROBE: &str = "--astryx-setting-probe";

fn declaration_key(signature: &str, property: &str, value: &str) -> String {
    format!("{signature}\u{0}{property}\u{0}{value}")
}

/// `blockPaths`, after Core generated the probed parts: each declaration
/// (situation, property, value) to the block paths that write it. `paths`
/// are the probe paths by their index, `rules` Core's rules for the probes.
pub fn block_paths(paths: &[Vec<String>], rules: &[String]) -> Result<HashMap<String, Vec<Vec<String>>>, GenError> {
    let decls = declarations_of(rules)?;
    let mut block_of_rule: HashMap<usize, &Vec<String>> = HashMap::new();
    for d in &decls {
        if d.property == PROBE {
            // `paths[Number(value)]`: an index the probe wrote.
            if let Some(at) = d.value.parse::<usize>().ok().filter(|_| d.value.bytes().all(|b| b.is_ascii_digit())).and_then(|i| paths.get(i)) {
                block_of_rule.insert(d.rule, at);
            }
        }
    }
    let mut out: HashMap<String, Vec<Vec<String>>> = HashMap::new();
    for d in &decls {
        if d.property == PROBE {
            continue;
        }
        let Some(at) = block_of_rule.get(&d.rule) else { continue };
        let key = declaration_key(&signature_of(&d.at), &d.property, &d.value);
        let list = out.entry(key).or_default();
        if !list.iter().any(|p| p == *at) {
            list.push((*at).clone());
        }
    }
    Ok(out)
}

/// `declarationPaths(at, blocks)`: the key paths a theme source may write a
/// declaration at.
pub fn declaration_paths(at: &RuleSide, blocks: &HashMap<String, Vec<Vec<String>>>) -> Vec<Vec<String>> {
    blocks
        .get(&declaration_key(&at.signature, &at.property, &at.value))
        .map(|list| {
            list.iter()
                .map(|p| {
                    let mut k = p.clone();
                    k.push(camel(&at.property));
                    k
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `settingIssueLocation(entry)`: ` (line 12)`, ` (file, line 12)`, or nothing.
pub fn setting_issue_location(line: Option<usize>, file: Option<&str>) -> String {
    match line {
        Some(l) => format!(" ({}line {l})", file.map(|f| format!("{f}, ")).unwrap_or_default()),
        None => String::new(),
    }
}

/// `generatedSettingNotice(count, file, by)`.
pub fn generated_setting_notice(count: usize, file: &str, by: Option<&str>) -> String {
    let one = count == 1;
    format!(
        "{count} {} that {file} writes {} not show as written; that file is generated, so fix {} in its generator{} (--json lists {})",
        if one { "setting" } else { "settings" },
        if one { "does" } else { "do" },
        if one { "it" } else { "them" },
        by.map(|b| format!(", {b}")).unwrap_or_default(),
        if one { "it" } else { "each" }
    )
}

// --- a theme build's settings ---

/// A reported setting with where its source writes it: its line, and the
/// file (as the reader sees it) when that is not the theme's own.
pub struct Placed {
    pub entry: IssueEntry,
    pub line: Option<usize>,
    pub file: Option<String>,
}

impl Placed {
    /// The entry as `--json` writes it, with `line` and `file`.
    pub fn json(&self) -> Value {
        let mut m = self.entry.json.clone();
        m.insert("line".into(), self.line.map(Value::from).unwrap_or(Value::Null));
        if let Some(f) = &self.file {
            m.insert("file".into(), Value::String(f.clone()));
        }
        Value::Object(m)
    }

    /// The warning a build prints for it.
    pub fn warning(&self) -> String {
        format!("{}{}. Fix: {}.", self.entry.message, setting_issue_location(self.line, self.file.as_deref()), self.entry.fix)
    }
}

/// What a theme build reads of its settings: every one that does not show
/// as written, those it warns about one by one, and one note per generated
/// file for the rest.
pub struct ThemeSettings {
    pub issues: Vec<Placed>,
    pub listed: Vec<usize>,
    /// (file as the reader sees it, note text).
    pub notes: Vec<(String, String)>,
}

/// `Object.entries(o)`.
fn js_entries(s: &mut LiveSession, o: &JsObject) -> Vec<(String, JsValue)> {
    let object = s.global("Object");
    let f = object.as_object().map(|ob| s.get(&ob, "entries")).unwrap_or_default();
    let Ok(arr) = s.call(&f, &[o.clone().into()]) else { return Vec::new() };
    let Some(arr) = arr.as_object() else { return Vec::new() };
    let len = {
        let l = s.get(&arr, "length");
        s.string(&l).parse::<usize>().unwrap_or(0)
    };
    let mut out = Vec::new();
    for i in 0..len {
        let pair = s.get(&arr, &i.to_string());
        let Some(pair) = pair.as_object() else { continue };
        let k = s.get(&pair, "0");
        let v = s.get(&pair, "1");
        out.push((s.string(&k), v));
    }
    out
}

/// `v && typeof v === 'object'`.
fn is_object(v: &JsValue) -> bool {
    v.as_object().map_or(false, |o| !o.is_callable())
}

fn set(s: &mut LiveSession, o: &JsObject, key: &str, v: JsValue) {
    let _ = o.set(boa_engine::JsString::from(key), v, true, s.ctx());
}

/// `probe(block, at, modes)` of `blockPaths`: the block with a probe value
/// of its own beside its declarations, each nested state (and color mode)
/// probed too; `paths` takes each block's path, by the probe's value.
fn probe(s: &mut LiveSession, block: &JsValue, at: Vec<String>, modes: bool, paths: &mut Vec<Vec<String>>) -> JsObject {
    let out = boa_engine::object::ObjectInitializer::new(s.ctx()).build();
    if let Some(b) = block.as_object().filter(|_| is_object(block)) {
        for (k, v) in js_entries(s, &b) {
            if is_object(&v) && k.starts_with(':') {
                let mut next = at.clone();
                next.push(k.clone());
                let p = probe(s, &v, next, false, paths);
                set(s, &out, &k, p.into());
            } else if is_object(&v) && modes && (k == "@light" || k == "@dark") {
                let mut next = at.clone();
                next.push(k.clone());
                let p = probe(s, &v, next, true, paths);
                set(s, &out, &k, p.into());
            } else {
                set(s, &out, &k, v);
            }
        }
    }
    paths.push(at);
    let index = (paths.len() - 1).to_string();
    set(s, &out, PROBE, JsValue::from(boa_engine::JsString::from(index.as_str())));
    out
}

/// The probed parts of a theme's resolved components, and each probe's
/// block path.
fn probes(s: &mut LiveSession, components: &JsValue) -> (JsObject, Vec<Vec<String>>) {
    let out = boa_engine::object::ObjectInitializer::new(s.ctx()).build();
    let mut paths = Vec::new();
    let Some(c) = components.as_object().filter(|_| !components.is_null_or_undefined()) else { return (out, paths) };
    for (part, keys) in js_entries(s, &c) {
        let Some(keys_obj) = keys.as_object().filter(|_| is_object(&keys)) else { continue };
        let part_out = boa_engine::object::ObjectInitializer::new(s.ctx()).build();
        set(s, &out, &part, part_out.clone().into());
        for (key, block) in js_entries(s, &keys_obj) {
            let p = probe(s, &block, vec!["components".into(), part.clone(), key.clone()], true, &mut paths);
            set(s, &part_out, &key, p.into());
        }
    }
    (out, paths)
}

/// The settings of a theme being built (`themeBuildInternal`): the
/// component rules Core generated for it are read for settings that do not
/// show as written, each placed at the line of the theme's file, or of a
/// local theme it extends, that writes it.
pub fn theme_settings(
    s: &mut LiveSession,
    core: &JsObject,
    resolved: &JsValue,
    component: &[String],
    file_path: &str,
    source: &str,
    export_name: &str,
    cwd: &str,
    dead_keys: &std::collections::HashSet<String>,
) -> Result<ThemeSettings, String> {
    use super::nodepath;
    use super::placement::extended_theme_sources;
    // Where a setting is written, nearest first: the theme's own objects in
    // its file, then a base the file also defines, then each local theme it
    // extends in its own file (each read the same two ways).
    struct Writer {
        file: String,
        index: std::rc::Rc<super::keypath::KeyIndex>,
        bases: bool,
        generated: Option<Option<String>>,
    }
    let mut sources = vec![(file_path.to_string(), source.to_string(), export_name.to_string())];
    for b in extended_theme_sources(file_path, source) {
        sources.push((b.file, b.source, b.export_name));
    }
    let mut written_in: Vec<Writer> = Vec::new();
    for (file, text, export) in &sources {
        let index = std::rc::Rc::new(super::keypath::key_path_index_for(text, file, Some(export)));
        let generated = crate::discovery::file_protection::generated_source(text, file).map(|g| g.by);
        for bases in [false, true] {
            written_in.push(Writer { file: file.clone(), index: index.clone(), bases, generated: generated.clone() });
        }
    }
    let line_of = |w: &Writer, keys: &[String]| w.index.line_from_root(keys, w.bases);

    let (probed, paths) = {
        let components = resolved.as_object().map(|o| s.get(&o, "components")).unwrap_or_default();
        probes(s, &components)
    };
    let define = s.get(core, "defineTheme");
    let generate_fn = s.get(core, "generateThemeRulesSplit");
    let input = boa_engine::object::ObjectInitializer::new(s.ctx()).build();
    let name = resolved.as_object().map(|o| s.get(&o, "name")).unwrap_or_default();
    set(s, &input, "name", name);
    set(s, &input, "components", probed.into());
    let defined = s.call(&define, &[input.into()]).map_err(|e| s.error_message(&e).unwrap_or_default())?;
    let dropped = s.new_array();
    let rules = s.call(&generate_fn, &[defined, dropped]).map_err(|e| s.error_message(&e).unwrap_or_default())?;
    let probe_rules = match rules.as_object() {
        Some(o) => {
            let c = s.get(&o, "component");
            s.string_items(&c)
        }
        None => Vec::new(),
    };
    let blocks = block_paths(&paths, &probe_rules).map_err(|e| e.0)?;

    let mut written_at = |at: &RuleSide| -> Option<Written> {
        for (layer, w) in written_in.iter().enumerate() {
            for keys in declaration_paths(at, &blocks) {
                if line_of(w, &keys).is_some() {
                    return Some(Written { path: keys, layer });
                }
            }
        }
        None
    };
    let skip = |at: &RuleSide| declaration_paths(at, &blocks).iter().any(|p| p.len() > 2 && dead_keys.contains(&format!("{}\u{0}{}", p[1], p[2])));
    let issues = setting_effect_issues(component, &mut written_at, &skip).map_err(|e| e.0)?;
    let shown_of = |file: &str| {
        let r = nodepath::relative(cwd, cwd, file);
        if r.is_empty() {
            file.to_string()
        } else {
            r
        }
    };
    let mut placed = Vec::new();
    for entry in setting_issue_entries(&issues) {
        let writer = written_in.iter().find(|w| line_of(w, &entry.path).is_some());
        let line = writer.and_then(|w| line_of(w, &entry.path));
        let file = writer.filter(|w| w.file != file_path).map(|w| shown_of(&w.file));
        placed.push(Placed { entry, line, file });
    }
    // A generated file is not where the fix of its settings goes, its
    // generator is: one note per such file, and a warning for each other.
    let mut listed = Vec::new();
    let mut generated: Vec<(Option<String>, usize, Option<String>)> = Vec::new();
    for (i, p) in placed.iter().enumerate() {
        let mark = written_in
            .iter()
            .find(|w| match &p.file {
                Some(f) => shown_of(&w.file) == *f,
                None => w.file == file_path,
            })
            .and_then(|w| w.generated.clone());
        let Some(by) = mark else {
            listed.push(i);
            continue;
        };
        match generated.iter_mut().find(|g| g.0 == p.file) {
            Some(g) => {
                g.1 += 1;
                g.2 = by;
            }
            None => generated.push((p.file.clone(), 1, by)),
        }
    }
    let notes = generated
        .into_iter()
        .map(|(file, count, by)| {
            let shown = file.unwrap_or_else(|| shown_of(file_path));
            let text = generated_setting_notice(count, &shown, by.as_deref());
            (shown, text)
        })
        .collect();
    Ok(ThemeSettings { issues: placed, listed, notes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl_json(d: &Decl) -> Value {
        let s = |v: &str| Value::String(v.to_string());
        serde_json::json!({
            "selector": d.selector,
            "property": d.property,
            "value": d.value,
            "important": d.important,
            "order": d.order,
            "rule": d.rule,
            "at": {
                "part": d.at.part,
                "attrs": d.at.attrs.iter().map(|(n, v)| Value::Array(vec![s(n), v.as_deref().map(s).unwrap_or(Value::Null)])).collect::<Vec<_>>(),
                "states": d.at.states,
                "element": d.at.element,
                "conditions": d.at.conditions,
                "specificity": d.at.specificity,
            },
        })
    }

    /// What the JS reader answers for each recorded case
    /// (scripts/record-setting-effects.mjs).
    #[test]
    fn recorded_cases() {
        let cases: Value = serde_json::from_str(include_str!("setting_effects_cases.json")).unwrap();
        for case in cases["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let rules: Vec<String> = case["rules"].as_array().unwrap().iter().map(|r| r.as_str().unwrap().to_string()).collect();
            let decls = declarations_of(&rules).ok().unwrap();
            let want = case["decls"].as_array().unwrap();
            assert_eq!(decls.len(), want.len(), "{name}: declaration count");
            for (d, w) in decls.iter().zip(want) {
                assert_eq!(&decl_json(d), w, "{name}");
            }
            let mut written = |at: &RuleSide| -> Option<Written> {
                if at.value.contains("var(") {
                    return None;
                }
                let mut path = vec!["components".to_string(), at.part.clone(), at.key.clone()];
                if at.state.is_some() || at.element.is_some() {
                    path.push(format!("{}{}", at.state.as_deref().unwrap_or(""), at.element.as_deref().unwrap_or("")));
                }
                path.push(camel(&at.property));
                Some(Written { path, layer: if at.key == "base" && at.state.is_none() { 0 } else { 1 } })
            };
            let issues = setting_effect_issues(&rules, &mut written, &|_| false).ok().unwrap();
            let entries: Vec<Value> = setting_issue_entries(&issues).into_iter().map(|e| Value::Object(e.json)).collect();
            assert_eq!(&Value::Array(entries), &case["entries"], "{name}: entries");
        }
    }

    #[test]
    fn situations_and_specificity() {
        let rules = vec![
            ".astryx-button:where(:not([data-disabled])):hover[data-variant=\"primary\"] { color: red; }".to_string(),
            "  @media (prefers-color-scheme: dark) {\n  [data-x] .astryx-card::before { padding: 1px 2px !important }\n  }".to_string(),
        ];
        let d = declarations_of(&rules).unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].at.part, "button");
        assert_eq!(d[0].at.states, vec![":hover"]);
        assert_eq!(d[0].at.conditions, vec![":where(:not([data-disabled]))"]);
        assert_eq!(d[0].at.specificity, [0, 3, 0]);
        assert_eq!(key_of(&d[0].at), "variant:primary");
        assert_eq!(d[1].at.conditions, vec!["@media (prefers-color-scheme:dark)", "[data-x]"]);
        assert_eq!(d[1].at.element, "::before");
        assert!(d[1].important);
        assert_eq!(d[1].value, "1px 2px");
    }
}

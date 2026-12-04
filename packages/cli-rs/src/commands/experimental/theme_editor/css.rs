//! Port of the editor's CSS knowledge (`_css.mjs`): whether a value matches
//! a property's grammar (a var() read as an ordinary value, math read as
//! its type), the keywords and types a grammar takes, a `font` value's
//! parts, and the readings of a family list. Over the shared css-tree port
//! (`crate::css`).

use super::jsr;
use crate::css::lexer::{Input, Lexer, MatchTree};
use crate::css::parser::{parse_value, Node, NodeKind};
use crate::css::syntax::{self, SyntaxNode};
use indexmap::{IndexMap, IndexSet};
use std::rc::Rc;

/// What a var() or env() may stand for while the rest of a value is matched.
const VAR_STANDS_FOR: [&str; 7] = ["0", "1px", "1ms", "red", "ease", "serif", "0 0 red"];

/// CSS math functions, whose insides css-tree's grammar does not check.
pub const MATH: [&str; 21] = ["calc", "min", "max", "clamp", "round", "mod", "rem", "abs", "sign", "pow", "sqrt", "hypot", "log", "exp", "sin", "cos", "tan", "asin", "acos", "atan", "atan2"];

fn is_math(name: &str) -> bool {
    MATH.contains(&name.to_lowercase().as_str())
}

/// `parse(v, {context: 'value'})`, or None where css-tree throws.
fn parse(v: &str, positions: bool) -> Option<Node> {
    parse_value(v, positions).ok()
}

fn generate(n: &Node) -> String {
    crate::css::generate::generate(n).unwrap_or_default()
}

/// css-tree's `walk(ast, {enter, leave})` over a value: `enter` returns
/// false to skip a node's children.
fn walk(n: &Node, enter: &mut dyn FnMut(&Node) -> bool, leave: &mut dyn FnMut(&Node)) {
    if enter(n) {
        if let Some(c) = n.kind.children() {
            for x in c {
                walk(x, enter, leave);
            }
        }
        if let NodeKind::Ratio { left, right } = &n.kind {
            walk(left, enter, leave);
            if let Some(r) = right {
                walk(r, enter, leave);
            }
        }
    }
    leave(n);
}

/// `withFallbacks(value)`: each `var(--x, f)` as its fallback; None when
/// no var() has one.
pub fn with_fallbacks(value: &str) -> Option<String> {
    fn pass(v: &str, any: &mut bool) -> String {
        let Some(at) = jsr::search(r"var\(", "i", v) else { return v.to_string() };
        let chars: Vec<char> = v.chars().collect();
        // Work in UTF-16-free char indices: the scan reads ASCII brackets.
        let at = v[..at].chars().count();
        let (mut depth, mut comma, mut end) = (0i32, None, None);
        let mut i = at + 4;
        while i < chars.len() {
            match chars[i] {
                '(' => depth += 1,
                ')' => {
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                    depth -= 1;
                }
                ',' if depth == 0 && comma.is_none() => comma = Some(i),
                _ => {}
            }
            i += 1;
        }
        let s = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
        let Some(end) = end else { return v.to_string() };
        match comma {
            None => format!("{}{}", s(0, end + 1), pass(&s(end + 1, chars.len()), any)),
            Some(c) => {
                *any = true;
                format!("{}{}{}", s(0, at), pass(jsr::trim(&s(c + 1, end)), any), pass(&s(end + 1, chars.len()), any))
            }
        }
    }
    let mut any = false;
    let out = pass(value, &mut any);
    any.then_some(out)
}

/// `varReferences(value)`: each var() or env() reference, with where it
/// starts (a byte index).
pub fn var_references(value: &str) -> Vec<(usize, String)> {
    jsr::found_all(r"(?<![\w.-])(?:var|env)\([^()]*(?:\([^()]*\)[^()]*)*\)", "gi", value)
}

/// `propertyGrammar(prop)`: a property's grammar as css-tree holds it.
pub fn property_grammar(prop: &str) -> Option<Rc<SyntaxNode>> {
    Lexer::base().properties.get(prop).and_then(|d| d.syntax().ok().flatten())
}

thread_local! {
    static STANDARD: std::cell::RefCell<std::collections::HashMap<String, Option<String>>> = Default::default();
    static TYPES: std::cell::RefCell<std::collections::HashMap<String, IndexSet<String>>> = Default::default();
    static GENERICS: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// `standardSyntax(property)`: a grammar without its legacy Internet
/// Explorer alternatives, or None when it has none.
fn standard_syntax(property: &str) -> Option<String> {
    if let Some(v) = STANDARD.with(|c| c.borrow().get(property).cloned()) {
        return v;
    }
    let mut out = None;
    if let Some(g) = property_grammar(property) {
        if let SyntaxNode::Group { terms, combinator, .. } = &*g {
            if combinator.as_str() == "|" {
                let kept: Vec<&Rc<SyntaxNode>> = terms.iter().filter(|t| !matches!(&***t, SyntaxNode::Type { name, .. } if name.starts_with("-ms-"))).collect();
                if !kept.is_empty() && kept.len() < terms.len() {
                    out = Some(kept.iter().map(|t| syntax::generate(t)).collect::<Vec<_>>().join(" | "));
                }
            }
        }
    }
    STANDARD.with(|c| c.borrow_mut().insert(property.to_string(), out.clone()));
    out
}

/// What a match is made against.
#[derive(Clone, Copy)]
enum Against<'a> {
    Property(&'a str),
    Grammar(&'a str),
    Type(&'a str),
}

fn matches(lexer: &Lexer, against: Against, ast: &Node) -> bool {
    let r = match against {
        Against::Property(p) => lexer.match_property(p, Input::Ast(ast)),
        Against::Grammar(g) => lexer.match_grammar(g, Input::Ast(ast)),
        Against::Type(t) => lexer.match_type(t, Input::Ast(ast)),
    };
    matches!(r, Ok(m) if m.error.is_none())
}

/// `matchValue(property, value)`: the parsed value when it matches the
/// property's grammar, a var() read as an ordinary value.
pub fn match_value(property: &str, value: &str) -> Option<Node> {
    let standard = standard_syntax(property);
    match &standard {
        Some(g) => match_with(value, Against::Grammar(g)),
        None => match_with(value, Against::Property(property)),
    }
}

/// `matchType(type, value)`.
pub fn match_type(ty: &str, value: &str) -> Option<Node> {
    match_with(value, Against::Type(ty))
}

/// `matchWith(value, match)`.
fn match_with(value: &str, against: Against) -> Option<Node> {
    let lexer = Lexer::base();
    if jsr::test(r"\\[09]\s*$", "", value) {
        return None;
    }
    let mut value = value.to_string();
    for _ in 0..4 {
        let next = jsr::replace_fn(
            r"\b(?:color-mix|light-dark|rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\)",
            "gi",
            &value,
            |g| {
                let m = g[0].unwrap();
                if jsr::test(r"\bvar\(", "i", m) { "red".to_string() } else { m.to_string() }
            },
        );
        if next == value {
            break;
        }
        value = next;
    }
    let refs = var_references(&value);
    let stand_in = |stands: &[&str]| -> String {
        let mut out = String::new();
        let mut last = 0;
        for (i, (at, text)) in refs.iter().enumerate() {
            out.push_str(&format!("{} {} ", &value[last..*at], stands[i]));
            last = at + text.len();
        }
        out + &value[last..]
    };
    let try_one = |v: &str| -> Option<Node> {
        let ast = parse(v, false)?;
        let plain = math_as_values(&ast)?;
        plain.iter().all(|x| parse(x, false).map(|a| matches(&lexer, against, &a)).unwrap_or(false)).then_some(ast)
    };
    if refs.is_empty() {
        return try_one(&value);
    }
    if refs.len() == 1 && jsr::trim(&value) == refs[0].1 {
        return parse(&value, false);
    }
    if refs.len() > 3 {
        for stand in VAR_STANDS_FOR {
            if let Some(a) = try_one(&stand_in(&vec![stand; refs.len()])) {
                return Some(a);
            }
        }
        return None;
    }
    fn fill(stands: &mut Vec<&'static str>, n: usize, try_one: &dyn Fn(&[&str]) -> Option<Node>) -> Option<Node> {
        if stands.len() == n {
            return try_one(stands);
        }
        for stand in VAR_STANDS_FOR {
            stands.push(stand);
            let r = fill(stands, n, try_one);
            stands.pop();
            if r.is_some() {
                return r;
            }
        }
        None
    }
    fill(&mut vec![], refs.len(), &|s: &[&str]| try_one(&stand_in(s)))
}

/// The CSS type of each unit a math function may hold (`UNIT_TYPES`).
fn unit_type(unit: &str) -> Option<String> {
    super::tables::data()["gate"]["unitTypes"].get(unit.to_lowercase()).and_then(|v| v.as_str()).map(String::from)
}

/// `TYPE_SAMPLES`.
fn type_sample(ty: &str) -> Option<&'static str> {
    Some(match ty {
        "number" => "1",
        "percent" => "1%",
        "length" => "1px",
        "time" => "1s",
        "angle" => "1deg",
        "frequency" => "1hz",
        "resolution" => "1dppx",
        _ => return None,
    })
}

/// `addTypes(a, b)`.
fn add_types(a: Option<String>, b: Option<String>) -> Option<String> {
    let (a, b) = (a?, b?);
    if a == "any" {
        return Some(b);
    }
    if b == "any" {
        return Some(a);
    }
    if a == b {
        return Some(a);
    }
    let bare = |t: &str| t.trim_end_matches('%').to_string();
    if a == "number" || b == "number" {
        return None;
    }
    if a == "percent" {
        return Some(format!("{}%", bare(&b)));
    }
    if b == "percent" {
        return Some(format!("{}%", bare(&a)));
    }
    (bare(&a) == bare(&b)).then(|| format!("{}%", bare(&a)))
}

/// `mathType(fn)`: the CSS type of a math function, or None when the math
/// is unsound.
fn math_type(fn_name: &str, children: &[Node]) -> Option<String> {
    let fname = fn_name.to_lowercase();
    fn leaf(node: &Node, fname: &str) -> Option<String> {
        match &node.kind {
            NodeKind::Number(_) => Some("number".into()),
            NodeKind::Percentage(_) => Some("percent".into()),
            NodeKind::Dimension { unit, .. } => unit_type(unit),
            NodeKind::Identifier(name) => {
                let w = name.to_lowercase();
                if ["e", "pi", "infinity", "-infinity", "nan"].contains(&w.as_str()) {
                    return Some("number".into());
                }
                (w == "none" && fname == "clamp").then(|| "any".into())
            }
            NodeKind::Function { name, children } => {
                let n = name.to_lowercase();
                if n == "var" || n == "env" {
                    return Some("any".into());
                }
                if is_math(&n) { math_type(name, children) } else { None }
            }
            NodeKind::Parentheses(c) => expression(&c.iter().collect::<Vec<_>>(), fname),
            _ => None,
        }
    }
    fn expression(nodes: &[&Node], fname: &str) -> Option<String> {
        let items: Vec<&&Node> = nodes.iter().filter(|n| !matches!(n.kind, NodeKind::WhiteSpace(_))).collect();
        if items.is_empty() {
            return None;
        }
        let mut terms: Vec<Option<String>> = vec![];
        // None: no term yet; Some(None): a term of no type.
        let mut current: Option<Option<String>> = None;
        let mut op = String::new();
        for node in items {
            if let NodeKind::Operator(v) = &node.kind {
                let o = v.trim().to_string();
                current.as_ref()?;
                if o == "+" || o == "-" {
                    terms.push(current.take().unwrap());
                } else {
                    op = o;
                }
                continue;
            }
            let t = leaf(node, fname);
            current = Some(match current {
                None => t,
                Some(c) => {
                    if op == "*" {
                        if c.as_deref() == Some("number") {
                            t
                        } else if t.as_deref() == Some("number") {
                            c
                        } else if c.as_deref() == Some("any") || t.as_deref() == Some("any") {
                            Some("any".into())
                        } else {
                            None
                        }
                    } else if op == "/" {
                        if t.as_deref() == Some("number") || t.as_deref() == Some("any") { c } else { None }
                    } else {
                        return None;
                    }
                }
            });
            op.clear();
            if matches!(current, Some(None)) {
                return None;
            }
        }
        let current = current?;
        if !op.is_empty() {
            return None;
        }
        terms.push(current);
        let mut it = terms.into_iter();
        let first = it.next()?;
        it.fold(first, add_types)
    }
    let mut args: Vec<Vec<&Node>> = vec![vec![]];
    for n in children {
        if matches!(&n.kind, NodeKind::Operator(v) if v.trim() == ",") {
            args.push(vec![]);
        } else {
            args.last_mut().unwrap().push(n);
        }
    }
    if fname == "round" && args.len() > 1 && args[0].iter().filter(|n| !matches!(n.kind, NodeKind::WhiteSpace(_))).count() == 1 {
        let w = args[0].iter().find_map(|n| if let NodeKind::Identifier(x) = &n.kind { Some(x.to_lowercase()) } else { None }).unwrap_or_else(|| "undefined".into());
        if ["nearest", "up", "down", "to-zero"].contains(&w.as_str()) {
            args.remove(0);
        }
    }
    let types: Vec<Option<String>> = args.iter().map(|a| expression(a, &fname)).collect();
    if types.iter().any(|t| t.is_none()) {
        return None;
    }
    let is_number = |t: &Option<String>| matches!(t.as_deref(), Some("number" | "any"));
    let fold = |types: Vec<Option<String>>| {
        let mut it = types.into_iter();
        let first = it.next()?;
        it.fold(first, add_types)
    };
    match fname.as_str() {
        "pow" => (types.len() == 2 && types.iter().all(is_number)).then(|| "number".into()),
        "sqrt" | "exp" => (types.len() == 1 && is_number(&types[0])).then(|| "number".into()),
        "log" => (types.len() <= 2 && types.iter().all(is_number)).then(|| "number".into()),
        "sin" | "cos" | "tan" => (types.len() == 1 && (is_number(&types[0]) || types[0].as_deref() == Some("angle"))).then(|| "number".into()),
        "asin" | "acos" | "atan" => (types.len() == 1 && is_number(&types[0])).then(|| "angle".into()),
        "atan2" => (types.len() == 2 && add_types(types[0].clone(), types[1].clone()).is_some()).then(|| "angle".into()),
        "sign" => (types.len() == 1).then(|| "number".into()),
        "abs" | "calc" => {
            if types.len() == 1 {
                types[0].clone()
            } else {
                None
            }
        }
        "mod" | "rem" => {
            if types.len() == 2 {
                add_types(types[0].clone(), types[1].clone())
            } else {
                None
            }
        }
        "round" => {
            if types.len() <= 2 {
                fold(types)
            } else {
                None
            }
        }
        _ => {
            if fname == "clamp" && types.len() != 3 {
                return None;
            }
            fold(types)
        }
    }
}

/// `mathAsValues(ast)`: the value with each outermost math function put as
/// plain values of its type; None when a math function is unsound.
fn math_as_values(ast: &Node) -> Option<Vec<String>> {
    let mut found: Vec<(String, Vec<Option<&'static str>>)> = vec![];
    let mut sound = true;
    walk(
        ast,
        &mut |node| {
            let NodeKind::Function { name, children } = &node.kind else { return true };
            if !is_math(name) {
                return true;
            }
            match math_type(name, children) {
                None => sound = false,
                Some(t) if t == "any" => {}
                Some(t) => {
                    let samples = if let Some(b) = t.strip_suffix('%') { vec![type_sample(b), Some("1%")] } else { vec![type_sample(&t)] };
                    found.push((generate(node), samples));
                }
            }
            false
        },
        &mut |_| {},
    );
    if !sound || found.iter().any(|(_, s)| s.iter().any(|x| x.is_none())) {
        return None;
    }
    let mut out = vec![generate(ast)];
    for (text, samples) in &found {
        out = out.iter().flat_map(|v| samples.iter().map(move |x| v.replacen(text.as_str(), &format!(" {} ", x.unwrap()), 1))).collect();
    }
    out.truncate(16);
    Some(out)
}

/// One number a value holds: its value, unit (`''` for a plain number) and
/// the function it sits in.
pub struct NumberIn {
    pub value: f64,
    pub unit: String,
    pub func: Option<String>,
}

/// `numbersIn(ast)`.
pub fn numbers_in(ast: &Node) -> Vec<NumberIn> {
    let mut out = vec![];
    let fns = std::cell::RefCell::new(Vec::<String>::new());
    walk(
        ast,
        &mut |node| {
            match &node.kind {
                NodeKind::Function { name, .. } => fns.borrow_mut().push(name.to_lowercase()),
                NodeKind::Dimension { value, unit } => out.push(NumberIn { value: crate::css::lexer::generic::js_number(value), unit: unit.to_lowercase(), func: fns.borrow().last().cloned() }),
                NodeKind::Number(v) => out.push(NumberIn { value: crate::css::lexer::generic::js_number(v), unit: String::new(), func: fns.borrow().last().cloned() }),
                NodeKind::Percentage(v) => out.push(NumberIn { value: crate::css::lexer::generic::js_number(v), unit: "%".into(), func: fns.borrow().last().cloned() }),
                _ => {}
            }
            true
        },
        &mut |node| {
            if matches!(node.kind, NodeKind::Function { .. }) {
                fns.borrow_mut().pop();
            }
        },
    );
    out
}

/// `belowRange(property, value)`.
pub fn below_range(property: &str, value: &str) -> bool {
    let lexer = Lexer::base();
    let Some(ast) = parse(value, false) else { return false };
    let Ok(r) = lexer.match_property(property, Input::Ast(&ast)) else { return false };
    if r.error.is_some() {
        return false;
    }
    let Some(m) = &r.matched else { return false };
    let mut below = false;
    fn visit(m: &MatchTree, in_width: bool, below: &mut bool) {
        let here = in_width || m.syntax.as_ref().map(|s| s.type_name() == "Type" && s.name() == Some("line-width")).unwrap_or(false);
        if here && m.token.as_deref().map(|t| t.starts_with('-')).unwrap_or(false) {
            *below = true;
        }
        for c in &m.children {
            visit(c, here, below);
        }
    }
    visit(m, false, &mut below);
    let nums = numbers_in(&ast);
    if jsr::test("-duration$", "", property) && nums.iter().any(|n| n.value < 0.0 && (n.unit == "s" || n.unit == "ms")) {
        below = true;
    }
    if !below && nums.iter().any(|n| n.value < 0.0) {
        let current = Lexer::current();
        let positive = parse(&jsr::replace(r"(^|[\s(,/])-(?=\.?\d)", "g", value, "$1"), false);
        let errs = |a: &Node| current.match_property(property, Input::Ast(a)).map(|m| m.error.is_some()).unwrap_or(true);
        below = errs(&ast) && positive.map(|p| !errs(&p)).unwrap_or(false);
    }
    below
}

/// `keywordsOf(prop)`: the keywords a property's grammar takes, through the
/// types it names.
pub fn keywords_of(prop: &str) -> Vec<String> {
    let lexer = Lexer::base();
    let mut seen: IndexSet<String> = IndexSet::new();
    let mut words: IndexSet<String> = IndexSet::new();
    fn walk_syntax(lexer: &Lexer, syntax: Option<Rc<SyntaxNode>>, seen: &mut IndexSet<String>, words: &mut IndexSet<String>) {
        let Some(s) = syntax else { return };
        let mut next: Vec<Option<Rc<SyntaxNode>>> = vec![];
        syntax::walk(&s, &mut |n| match n {
            SyntaxNode::Keyword { name } => {
                if !name.starts_with('-') {
                    words.insert(name.clone());
                }
            }
            SyntaxNode::Type { name, .. } if !seen.contains(name) => {
                seen.insert(name.clone());
                next.push(lexer.types.get(name).and_then(|d| d.syntax().ok().flatten()));
                walk_syntax(lexer, next.pop().unwrap(), seen, words);
            }
            SyntaxNode::Property { name } if !seen.contains(&format!("'{name}'")) => {
                seen.insert(format!("'{name}'"));
                walk_syntax(lexer, lexer.get_property(name).and_then(|d| d.syntax().ok().flatten()), seen, words);
            }
            _ => {}
        });
    }
    walk_syntax(&lexer, property_grammar(prop), &mut seen, &mut words);
    words.into_iter().collect()
}

/// `genericFamilies()`: the CSS generic font families the grammar lists.
pub fn generic_families() -> Vec<String> {
    if let Some(g) = GENERICS.with(|g| g.borrow().clone()) {
        return g;
    }
    let lexer = Lexer::current();
    let mut seen: IndexSet<String> = IndexSet::new();
    let mut words: IndexSet<String> = IndexSet::new();
    fn walk_syntax(lexer: &Lexer, syntax: Option<Rc<SyntaxNode>>, seen: &mut IndexSet<String>, words: &mut IndexSet<String>) {
        let Some(s) = syntax else { return };
        syntax::walk(&s, &mut |n| match n {
            SyntaxNode::Keyword { name } => {
                if !name.starts_with('-') {
                    words.insert(name.clone());
                }
            }
            SyntaxNode::Type { name, .. } if !name.starts_with('-') && !seen.contains(name) => {
                seen.insert(name.clone());
                walk_syntax(lexer, lexer.types.get(name).and_then(|d| d.syntax().ok().flatten()), seen, words);
            }
            _ => {}
        });
    }
    walk_syntax(&lexer, lexer.types.get("generic-family").and_then(|d| d.syntax().ok().flatten()), &mut seen, &mut words);
    let out: Vec<String> = words.into_iter().collect();
    GENERICS.with(|g| *g.borrow_mut() = Some(out.clone()));
    out
}

/// `initialOf(prop)`: the initial value MDN gives a property, when it is a
/// value the property takes.
pub fn initial_of(prop: &str) -> Option<String> {
    let mdn = &crate::css::lexer::data().mdn_properties;
    let initial = mdn.get(prop).and_then(|p| p.get("initial"))?;
    if let Some(a) = initial.as_array() {
        return a.first().and_then(|x| x.as_str()).filter(|x| !x.is_empty()).and_then(initial_of);
    }
    let s = initial.as_str()?;
    (!jsr::test(r"^[a-z]+[A-Z]\w*$", "", s) && match_value(prop, s).is_some()).then(|| s.to_string())
}

/// `sameKindValues(v)`: the items and their kind when every item is of the
/// first one's kind.
pub fn same_kind_values(v: &str) -> Option<(Vec<String>, String)> {
    let items = super::css_color::split_top(jsr::trim(v), ' ');
    let kind = |x: &str| -> Option<String> {
        if jsr::test(r"^var\(", "i", x) {
            return Some("var".into());
        }
        jsr::exec(r"^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?([a-z%]*)$", "i", x).and_then(|m| m[1].clone()).map(|u| u.to_lowercase())
    };
    let first = kind(items.first().map(|s| s.as_str()).unwrap_or(""));
    if items.len() < 2 || first.is_none() || items.iter().any(|x| kind(x) != first) {
        return None;
    }
    Some((items, first.unwrap()))
}

/// `FONT_TYPE_LONGHAND`.
fn font_type_longhand(name: &str) -> Option<&'static str> {
    Some(match name {
        "font-variant-css2" => "font-variant-caps",
        "font-width-css3" | "font-stretch-absolute" => "font-stretch",
        "system-family-name" => "system",
        _ => return None,
    })
}

/// `fontShorthandParts(value)`: a `font` value's parts by the longhand each
/// sets, as written; `{repeat, part}` for a part given twice; None for any
/// other value.
pub fn font_shorthand_parts(value: &str) -> Option<IndexMap<String, String>> {
    const LONGHANDS: [&str; 5] = ["font-weight", "font-style", "font-variant-caps", "font-stretch", "font-size"];
    let trimmed = jsr::trim(value).to_string();
    if generic_families().contains(&trimmed.to_lowercase()) {
        return Some([("font-family".to_string(), trimmed)].into_iter().collect());
    }
    let one = |k: &str, v: &str| -> IndexMap<String, String> { [("repeat".to_string(), k.to_string()), ("part".to_string(), v.to_string())].into_iter().collect() };
    if !value.contains(',') {
        let mut each: IndexMap<String, String> = IndexMap::new();
        let words = super::css_color::split_top(&trimmed, ' ');
        let mut all = true;
        let normals = words.iter().filter(|w| w.to_lowercase() == "normal").count();
        let size_at = words.iter().position(|w| match_value("font-size", w.split('/').next().unwrap_or("")).is_some() && !jsr::test("^[a-z-]+$", "i", w));
        if let Some(at) = size_at {
            if words[at + 1..].iter().any(|w| w.to_lowercase() == "normal") {
                all = false;
            }
        }
        for w in words.iter().filter(|x| x.to_lowercase() != "normal") {
            if !all {
                break;
            }
            let lower = w.to_lowercase();
            if each.contains_key("font-size") {
                all = false;
                break;
            }
            if let Some(m) = jsr::exec(r"^([^/]+)/([^/]+)$", "", w) {
                let (a, b) = (m[1].clone().unwrap_or_default(), m[2].clone().unwrap_or_default());
                if match_value("font-size", &a).is_some() && match_value("line-height", &b).is_some() {
                    each.insert("font-size".into(), a);
                    each.insert("line-height".into(), b);
                    continue;
                }
            }
            let takers: Vec<&str> = LONGHANDS.iter().copied().filter(|p| keywords_of(p).contains(&lower)).collect();
            let keyword = takers.iter().copied().find(|p| !each.contains_key(*p));
            if !takers.is_empty() && keyword.is_none() {
                return Some(one(&lower, takers[0]));
            }
            let prop = keyword.or_else(|| ["font-size", "font-weight"].into_iter().find(|p| !each.contains_key(*p) && !jsr::test("^[a-z-]+$", "i", w) && match_value(p, w).is_some()));
            let Some(prop) = prop else {
                all = false;
                break;
            };
            each.insert(prop.to_string(), if jsr::test("^[a-z-]+$", "i", w) { lower } else { w.clone() });
        }
        let mut n = 0;
        while all && n < normals {
            let free = LONGHANDS.iter().copied().find(|p| !each.contains_key(*p) && keywords_of(p).iter().any(|k| k == "normal"));
            let Some(free) = free else {
                return Some(one("normal", &LONGHANDS.iter().copied().filter(|p| keywords_of(p).iter().any(|k| k == "normal")).collect::<Vec<_>>().join(", ")));
            };
            each.insert(free.to_string(), "normal".into());
            n += 1;
        }
        if all && !words.is_empty() {
            return Some(each);
        }
    }
    let ast = parse(value, true)?;
    let lexer = Lexer::base();
    let r = lexer.match_property("font", Input::Ast(&ast)).ok()?;
    if r.error.is_some() {
        return None;
    }
    let m = r.matched.as_ref()?;
    let mut parts: IndexMap<String, Vec<&Node>> = IndexMap::new();
    fn visit<'a>(m: &MatchTree<'a>, under: Option<String>, parts: &mut IndexMap<String, Vec<&'a Node>>) {
        let name = if under.as_deref() == Some("font-family") {
            under.clone()
        } else {
            match &m.syntax {
                Some(s) if s.type_name() == "Property" && s.name() != Some("font") => s.name().map(String::from),
                Some(s) if s.type_name() == "Type" && s.name().and_then(font_type_longhand).is_some() => s.name().and_then(font_type_longhand).map(String::from),
                Some(s) if s.type_name() == "Type" && s.name().map(|n| n.contains("family")).unwrap_or(false) => Some("font-family".into()),
                _ => under.clone(),
            }
        };
        if let (Some(node), Some(n)) = (m.node, &name) {
            parts.entry(n.clone()).or_default().push(node);
        }
        for c in &m.children {
            visit(c, name.clone(), parts);
        }
    }
    visit(m, None, &mut parts);
    let mut out = IndexMap::new();
    for (k, nodes) in parts {
        let v = if k == "font-family" {
            let off = nodes[0].loc.as_ref().map(|l| l.start.offset).unwrap_or(0);
            jsr::trim(&jsr::slice16(value, off, jsr::len16(value))).to_string()
        } else {
            nodes.iter().map(|n| generate(n)).collect::<Vec<_>>().join(" ")
        };
        out.insert(k, v);
    }
    (!out.is_empty()).then_some(out)
}

/// `grammarText(syntax)`: a grammar as text, cut at a whole term when long.
pub fn grammar_text(s: &SyntaxNode) -> String {
    let text = syntax::generate(s);
    if text.encode_utf16().count() <= 120 {
        return text;
    }
    let head: String = String::from_utf16_lossy(&text.encode_utf16().take(120).collect::<Vec<_>>());
    format!("{} | …", jsr::replace(r"\s*\|[^|]*$", "", &head, ""))
}

/// `grammarTypes(prop)`: every type a property's grammar names.
pub fn grammar_types(prop: &str) -> IndexSet<String> {
    if let Some(t) = TYPES.with(|c| c.borrow().get(prop).cloned()) {
        return t;
    }
    let lexer = Lexer::base();
    let mut found: IndexSet<String> = IndexSet::new();
    let mut seen: IndexSet<String> = IndexSet::new();
    fn walk_syntax(lexer: &Lexer, syntax: Option<Rc<SyntaxNode>>, seen: &mut IndexSet<String>, found: &mut IndexSet<String>) {
        let Some(s) = syntax else { return };
        syntax::walk(&s, &mut |n| match n {
            SyntaxNode::Type { name, .. } => {
                found.insert(name.clone());
                if !seen.contains(name) {
                    seen.insert(name.clone());
                    walk_syntax(lexer, lexer.types.get(name).and_then(|d| d.syntax().ok().flatten()), seen, found);
                }
            }
            SyntaxNode::Property { name } if !seen.contains(&format!("'{name}'")) => {
                seen.insert(format!("'{name}'"));
                walk_syntax(lexer, lexer.properties.get(name).and_then(|d| d.syntax().ok().flatten()), seen, found);
            }
            _ => {}
        });
    }
    walk_syntax(&lexer, property_grammar(prop), &mut seen, &mut found);
    TYPES.with(|c| c.borrow_mut().insert(prop.to_string(), found.clone()));
    found
}

/// `takesPercentage(prop)`.
pub fn takes_percentage(prop: &str) -> bool {
    grammar_types(prop).iter().any(|n| n.contains("percentage"))
}

/// `takesWholeNumbersOnly(prop)`.
pub fn takes_whole_numbers_only(prop: &str) -> bool {
    let types = grammar_types(prop);
    types.contains("integer") && !types.iter().any(|n| jsr::test("^(number|length|percentage|length-percentage|dimension|angle|time|frequency|resolution|flex|ratio)$", "", n))
}

/// The generic font families CSS names, which are never quoted.
const GENERIC_FAMILIES: [&str; 13] = ["serif", "sans-serif", "monospace", "cursive", "fantasy", "system-ui", "math", "emoji", "fangsong", "ui-serif", "ui-sans-serif", "ui-monospace", "ui-rounded"];

/// `familyListMeant(value)`: a family list with its missing commas put back.
pub fn family_list_meant(value: &str) -> Option<String> {
    let ast = parse(value, false)?;
    let mut entries: Vec<Vec<(bool, String)>> = vec![vec![]];
    let mut ok = true;
    for n in ast.kind.children().cloned().unwrap_or_default() {
        match &n.kind {
            NodeKind::Operator(v) if v == "," => entries.push(vec![]),
            NodeKind::Str(s) => entries.last_mut().unwrap().push((true, s.clone())),
            NodeKind::Identifier(s) => entries.last_mut().unwrap().push((false, s.clone())),
            _ => ok = false,
        }
    }
    if !ok {
        return None;
    }
    let generic = |v: &str| GENERIC_FAMILIES.contains(&v.to_lowercase().as_str());
    let quoted = |v: &str| crate::json::stringify(&crate::json::Value::String(v.to_string()), 0);
    let mut families: Vec<String> = vec![];
    let mut changed = false;
    for entry in &entries {
        if entry.is_empty() {
            return None;
        }
        if entry.len() == 1 || entry.iter().all(|(q, v)| !q && !generic(v)) {
            families.push(if entry.len() == 1 && entry[0].0 { quoted(&entry[0].1) } else { entry.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>().join(" ") });
            continue;
        }
        changed = true;
        let mut words: Vec<String> = vec![];
        for (q, v) in entry {
            if *q || generic(v) {
                if !words.is_empty() {
                    families.push(words.join(" "));
                    words.clear();
                }
                families.push(if *q { quoted(v) } else { v.clone() });
            } else {
                words.push(v.clone());
            }
        }
        if !words.is_empty() {
            families.push(words.join(" "));
        }
    }
    if !changed || families.iter().any(|f| f.contains('\\')) {
        return None;
    }
    Some(families.join(", "))
}

/// `BOX_SIDES`.
pub const BOX_SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

/// `sidesOf(prop, v)`: a box longhand's value as each side's.
pub fn sides_of(prop: &str, v: &str) -> Option<IndexMap<String, String>> {
    use crate::commands::theme_build::css_data::longhands_of;
    let direct: Vec<String> = match jsr::exec(r"^(border-(?:block|inline))-(width|style|color)$", "", prop) {
        Some(m) => {
            let (a, b) = (m[1].clone().unwrap_or_default(), m[2].clone().unwrap_or_default());
            vec![format!("{a}-start-{b}"), format!("{a}-end-{b}")]
        }
        None => longhands_of(prop).iter().filter(|p| longhands_of(p).is_empty()).cloned().collect(),
    };
    let w: Vec<String> = super::css_color::split_top(jsr::trim(v), ' ').iter().map(|x| jsr::trim(x).to_string()).collect();
    if w.is_empty() || jsr::test("!important", "i", v) {
        return None;
    }
    let start = direct.iter().find(|p| jsr::test("-start(-|$)", "", p));
    let end = direct.iter().find(|p| jsr::test("-end(-|$)", "", p));
    if let (2, Some(s), Some(e)) = (direct.len(), start, end) {
        if w.len() <= 2 {
            return Some([(s.clone(), w[0].clone()), (e.clone(), w.get(1).cloned().unwrap_or_else(|| w[0].clone()))].into_iter().collect());
        }
    }
    let named: Vec<Option<&String>> = BOX_SIDES.iter().map(|side| direct.iter().find(|p| jsr::test(&format!("-{side}(-|$)"), "", p))).collect();
    if direct.len() != 4 || named.iter().any(|x| x.is_none()) || w.len() > 4 {
        return None;
    }
    let t = w[0].clone();
    let r = w.get(1).cloned().unwrap_or_else(|| t.clone());
    let bo = w.get(2).cloned().unwrap_or_else(|| t.clone());
    let l = w.get(3).cloned().unwrap_or_else(|| r.clone());
    let vals = [t, r, bo, l];
    Some(named.iter().zip(vals).map(|(p, v)| (p.unwrap().clone(), v)).collect())
}

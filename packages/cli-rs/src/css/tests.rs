//! css-tree's own answers, recorded from Node by scripts/csslexer-oracle.mjs
//! into testdata/csslexer.json, made again here and compared group by group.
//! Set CSSLEXER_FULL to a file to write every answer, one a line, for a
//! diff with the oracle's `--full` output.

use super::lexer::{Input, Lexer, MatchError, MatchResult, MatchTree, Thrown};
use super::parser::{parse_value, Node, NodeKind, Pos};
use super::syntax::{self, SyntaxNode};
use crate::json::Value;
use std::collections::HashMap;
use std::rc::Rc;

fn j(s: &str) -> String {
    crate::json::stringify(&Value::String(s.to_string()), 0)
}

fn sha(text: &str) -> String {
    crate::recorded::short_sha256(text)
}

fn pool() -> Vec<String> {
    include_str!("testdata/pool.txt").lines().filter(|l| !l.is_empty()).map(|l| serde_json::from_str::<String>(l).unwrap()).collect()
}

fn numbering(ast: &Node) -> HashMap<*const Node, usize> {
    fn visit(n: &Node, ids: &mut HashMap<*const Node, usize>) {
        let next = ids.len();
        ids.insert(n as *const Node, next);
        for c in n.children().into_iter().flatten() {
            visit(c, ids);
        }
    }
    let mut ids = HashMap::new();
    visit(ast, &mut ids);
    ids
}

fn syn(s: Option<&super::lexer::graph::MatchSyntax>) -> String {
    match s {
        None => "_".into(),
        Some(s) => {
            let rest = match s.name() {
                Some(n) => n.to_string(),
                None => syntax::generate(s.node().unwrap()),
            };
            format!("{}:{rest}", s.type_name())
        }
    }
}

fn pos(p: Pos) -> String {
    format!("{},{},{}", p.offset, p.line, p.column)
}

fn tree(m: &MatchTree, ids: &HashMap<*const Node, usize>) -> String {
    match &m.token {
        None => format!("{{{}{}}}", syn(m.syntax.as_ref()), m.children.iter().map(|c| tree(c, ids)).collect::<String>()),
        Some(tok) => format!(
            "({} {} {})",
            syn(m.syntax.as_ref()),
            j(tok),
            m.node.map_or("-".to_string(), |n| ids.get(&(n as *const Node)).map_or("?".into(), |i| i.to_string()))
        ),
    }
}

fn answer(r: Result<MatchResult, Thrown>, ast: Option<&Node>) -> String {
    let r = match r {
        Err(Thrown(m)) => return format!("T {}", j(&m)),
        Ok(r) => r,
    };
    let it = r.iterations.map_or("-".to_string(), |i| i.to_string());
    if let Some(e) = &r.error {
        return match e {
            MatchError::Match(m) => format!(
                "E SyntaxMatchError {it} {} {} {} {} {} {} {}",
                j(&m.raw_message),
                j(&m.syntax),
                j(&m.css),
                m.mismatch_offset,
                m.mismatch_length,
                pos(m.start),
                pos(m.end)
            ),
            MatchError::Reference { message, reference } => {
                format!("E SyntaxReferenceError {it} {} {}", j(message), reference.as_deref().map_or("null".into(), j))
            }
            MatchError::Error(m) => format!("E Error {it} {}", j(m)),
        };
    }
    let ids = ast.map(numbering).unwrap_or_default();
    format!("M {it} {}", tree(r.matched.as_ref().unwrap(), &ids))
}

struct Parsed {
    cache: HashMap<String, Option<Rc<Node>>>,
}

impl Parsed {
    fn get(&mut self, v: &str) -> Option<Rc<Node>> {
        self.cache.entry(v.to_string()).or_insert_with(|| parse_value(v, false).ok().map(Rc::new)).clone()
    }
}

fn match_line<'a>(parsed: &mut Parsed, v: &str, f: impl Fn(&Node) -> Result<MatchResult<'_>, Thrown>) -> String {
    match parsed.get(v) {
        None => "P".into(),
        Some(ast) => answer(f(&ast), Some(&ast)),
    }
}

fn keywords(lexer: &Lexer, syntax: Option<Rc<SyntaxNode>>) -> Vec<String> {
    fn walk(lexer: &Lexer, s: &SyntaxNode, seen: &mut Vec<String>, words: &mut Vec<String>) {
        let mut refs: Vec<(bool, String)> = Vec::new();
        let mut visit_all: Vec<&SyntaxNode> = Vec::new();
        syntax::walk(s, &mut |n| visit_all.push(n));
        for n in visit_all {
            match n {
                SyntaxNode::Keyword { name } => {
                    if !words.contains(name) {
                        words.push(name.clone());
                    }
                }
                SyntaxNode::Type { name, .. } | SyntaxNode::Property { name } => {
                    let is_type = matches!(n, SyntaxNode::Type { .. });
                    let key = format!("{}:{name}", n.type_name());
                    if !seen.contains(&key) {
                        seen.push(key);
                        let d = if is_type { lexer.types.get(name) } else { lexer.properties.get(name) };
                        if let Some(inner) = d.and_then(|d| d.syntax().ok().flatten()) {
                            walk(lexer, &inner, seen, words);
                        }
                    }
                    refs.push((is_type, name.clone()));
                }
                _ => {}
            }
        }
    }
    let mut seen = Vec::new();
    let mut words = Vec::new();
    if let Some(s) = syntax {
        walk(lexer, &s, &mut seen, &mut words);
    }
    words
}

fn keyword_inputs(words: &[String]) -> Vec<String> {
    let mut out: Vec<String> = words.iter().take(24).cloned().collect();
    for w in words.iter().take(8) {
        let u: Vec<u16> = w.encode_utf16().collect();
        out.push(w.to_uppercase());
        out.push(String::from_utf16_lossy(&u[..u.len().saturating_sub(1)]));
        out.push(format!("{w}s"));
    }
    out
}

fn kind_name(k: &NodeKind) -> &'static str {
    match k {
        NodeKind::Value(_) => "Value",
        NodeKind::WhiteSpace(_) => "WhiteSpace",
        NodeKind::Identifier(_) => "Identifier",
        NodeKind::Function { .. } => "Function",
        NodeKind::Number(_) => "Number",
        NodeKind::Dimension { .. } => "Dimension",
        NodeKind::Percentage(_) => "Percentage",
        NodeKind::Hash(_) => "Hash",
        NodeKind::Str(_) => "String",
        NodeKind::Url(_) => "Url",
        NodeKind::UnicodeRange(_) => "UnicodeRange",
        NodeKind::Operator(_) => "Operator",
        NodeKind::Raw(_) => "Raw",
        NodeKind::Parentheses(_) => "Parentheses",
        NodeKind::Brackets(_) => "Brackets",
        _ => "Other",
    }
}

fn own_text(k: &NodeKind) -> String {
    match k {
        NodeKind::WhiteSpace(v)
        | NodeKind::Identifier(v)
        | NodeKind::Number(v)
        | NodeKind::Percentage(v)
        | NodeKind::Hash(v)
        | NodeKind::Str(v)
        | NodeKind::Url(v)
        | NodeKind::UnicodeRange(v)
        | NodeKind::Operator(v)
        | NodeKind::Raw(v) => v.clone(),
        NodeKind::Function { name, .. } => name.clone(),
        NodeKind::Dimension { value, .. } => value.clone(),
        _ => String::new(),
    }
}

#[test]
fn css_tree_answers() {
    let recording: Value = serde_json::from_str(include_str!("testdata/csslexer.json")).unwrap();
    let pool = pool();
    let base = Lexer::base();
    let current = Lexer::current();
    let made = recording["made"].as_object().unwrap().clone();
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    let mut parsed = Parsed { cache: HashMap::new() };

    for (label, lexer) in [("base", &base), ("current", &current)] {
        for dict in ["types", "properties"] {
            let d = if dict == "types" { &lexer.types } else { &lexer.properties };
            let mut lines = Vec::new();
            for (name, desc) in d {
                lines.push(match desc.syntax() {
                    Err(e) => format!("{name} T {}", j(&e.message)),
                    Ok(None) => format!("{name} -"),
                    Ok(Some(s)) => {
                        let mut kinds = Vec::new();
                        syntax::walk(&s, &mut |n| kinds.push(n.type_name()));
                        format!("{name} {} {} {}", j(&syntax::generate(&s)), j(&syntax::generate_with(&s, false, true)), kinds.join(","))
                    }
                });
            }
            groups.push((format!("syntax {label} {dict}"), lines));
        }
    }

    let mut lines = Vec::new();
    for v in &pool {
        let Ok(ast) = parse_value(v, true) else {
            lines.push("P".to_string());
            continue;
        };
        let mut parts = Vec::new();
        fn visit(n: &Node, parts: &mut Vec<String>) {
            let loc = n.loc.map_or("-".to_string(), |l| format!("{}-{}", pos(l.start), pos(l.end)));
            let unit = match &n.kind {
                NodeKind::Dimension { unit, .. } => format!("/{unit}"),
                _ => String::new(),
            };
            parts.push(format!("{}{unit} {} {loc}", kind_name(&n.kind), j(&own_text(&n.kind))));
            for c in n.children().into_iter().flatten() {
                visit(c, parts);
            }
        }
        visit(&ast, &mut parts);
        lines.push(format!("{} {}", j(&crate::css::generate::generate(&ast).unwrap()), parts.join(" ")));
    }
    groups.push(("parse".into(), lines));

    let mut names: Vec<String> = base.property_names().map(String::from).collect();
    for n in current.property_names() {
        if !names.iter().any(|x| x == n) {
            names.push(n.to_string());
        }
    }
    for name in &names {
        let mut lines = Vec::new();
        let own = base.properties.get(name).and_then(|d| d.syntax().ok().flatten());
        let words = keywords(&base, own.clone());
        lines.push(format!("keywords {}", crate::json::stringify(&Value::Array(words.iter().map(|w| Value::String(w.clone())).collect()), 0)));
        let mut inputs: Vec<String> = pool.clone();
        inputs.extend(keyword_inputs(&words));
        inputs.extend(made.get(name).and_then(|m| m.as_array()).into_iter().flatten().map(|v| v.as_str().unwrap().to_string()));
        for v in &inputs {
            lines.push(match_line(&mut parsed, v, |ast| base.match_property(name, ast)));
        }
        let cur = current.properties.get(name).and_then(|d| d.syntax().ok().flatten());
        if let Some(cur) = &cur {
            if own.as_ref().map_or(true, |o| syntax::generate(o) != syntax::generate(cur)) {
                for v in &inputs {
                    lines.push(match_line(&mut parsed, v, |ast| current.match_property(name, ast)));
                }
            }
        }
        if let Some(own) = &own {
            let text = syntax::generate(own);
            for v in pool.iter().take(40) {
                lines.push(match_line(&mut parsed, v, |ast| base.match_grammar(&text, ast)));
            }
        }
        groups.push((format!("property {name}"), lines));
    }

    for (name, desc) in &current.types {
        let mut lines = Vec::new();
        for v in &pool {
            lines.push(match_line(&mut parsed, v, |ast| base.match_type(name, ast)));
        }
        match base.types.get(name) {
            Some(b) => {
                if let (Ok(Some(a)), Ok(Some(b))) = (desc.syntax(), b.syntax()) {
                    if syntax::generate(&a) != syntax::generate(&b) {
                        for v in &pool {
                            lines.push(match_line(&mut parsed, v, |ast| current.match_type(name, ast)));
                        }
                    }
                }
            }
            None => {
                for v in &pool {
                    lines.push(match_line(&mut parsed, v, |ast| current.match_type(name, ast)));
                }
            }
        }
        groups.push((format!("type {name}"), lines));
    }

    let mut lines = Vec::new();
    for p in ["colour", "--x", "-webkit-box-shadow", "-moz-margin-start", "*zoom", "_width", "COLOR", "Margin", "-webkit-", "unknown"] {
        for v in ["red", "1px", "inherit", "auto"] {
            lines.push(match_line(&mut parsed, v, |ast| base.match_property(p, ast)));
        }
    }
    for ty in ["nope", "Color", "length()"] {
        lines.push(match_line(&mut parsed, "1px", |ast| base.match_type(ty, ast)));
    }
    for g in ["<length> | auto", "[ a | b ]#", "a && b && c && d && e && f && g", "a || b || c || d || e || f || g", "<number [0,1]>", "<nope>", "<length>{2,}", "foo( <number> )"] {
        for v in ["1px", "a b", "g f e d c b a", "a, b", "0.5", "2", "foo(1)", "auto", "1px 2px 3px"] {
            lines.push(match_line(&mut parsed, v, |ast| base.match_grammar(g, ast)));
        }
    }
    for v in ["1px solid red", "red", "bold 12px/1.5 serif", ""] {
        lines.push(answer(base.match_property("border", Input::Text(v)), None));
        lines.push(answer(base.match_property("font", Input::Text(v)), None));
    }
    for v in pool.iter().take(120) {
        let Ok(ast) = parse_value(v, true) else {
            lines.push("P".into());
            continue;
        };
        lines.push(answer(base.match_property("font", &ast), Some(&ast)));
        lines.push(answer(base.match_property("margin", &ast), Some(&ast)));
    }
    groups.push(("misc".into(), lines));

    let mut lines = Vec::new();
    for g in [
        "a |", "| a", "a | | b", "<length", "<'color", "[ a ", "a{1", "'x", "<number [0,]>", "<x [a,1]>", "a&b", "a ]", "{1}", "<boolean-expr[ <test> ]>", "a+#", "a{1,2}?", "a#?", "f( a b ) c", "<'a'>#", "@media x",
        "<number [-∞,∞]>", "<angle [-90deg,90deg]>",
    ] {
        lines.push(match syntax::parse(g) {
            Ok(s) => j(&syntax::generate(&s)),
            Err(e) => format!("T {} {}", j(&e.message), e.offset),
        });
    }
    groups.push(("definition syntax".into(), lines));

    if let Ok(file) = std::env::var("CSSLEXER_FULL") {
        let mut text = String::new();
        for (name, lines) in &groups {
            text.push_str(&format!("## {name}\n"));
            for l in lines {
                text.push_str(l);
                text.push('\n');
            }
        }
        std::fs::write(file, text).unwrap();
    }

    let want = recording["groups"].as_array().unwrap();
    let mut failed: Vec<String> = Vec::new();
    let total: usize = want.iter().map(|g| g["lines"].as_u64().unwrap() as usize).sum();
    let mut matched = 0;
    let got: HashMap<&str, &Vec<String>> = groups.iter().map(|(n, l)| (n.as_str(), l)).collect();
    for g in want {
        let name = g["name"].as_str().unwrap();
        match got.get(name) {
            Some(lines) if sha(&lines.join("\n")) == g["sha256"].as_str().unwrap() => matched += lines.len(),
            Some(lines) => failed.push(format!("{name}: {} lines, want {}; first: {:?}", lines.len(), g["lines"], lines.first())),
            None => failed.push(format!("{name}: missing")),
        }
    }
    assert_eq!(groups.len(), want.len(), "group count");
    assert!(failed.is_empty(), "{matched}/{total} answers match; {} groups differ:\n{}", failed.len(), failed.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

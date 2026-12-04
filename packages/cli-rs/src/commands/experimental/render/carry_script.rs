//! The page's script reading the images the first paint carries, so the
//! file holds each one once (`withCarriedPaths` and the image sinks of
//! `foundation/render/render-page.mjs` and `client-bundle.mjs`).

use super::srcset::{format_srcset, parse_srcset, Candidate};
use indexmap::IndexMap;
use oxc::allocator::Allocator;
use oxc::ast::ast::{Expression, ObjectPropertyKind, PropertyKey};
use oxc::ast_visit::{walk, Visit};
use oxc::parser::Parser;
use oxc::span::SourceType;

/// The name the script reads the markup's carried values from.
pub const CARRIED_VALUES: &str = "__astryxCarried";

/// The script's reader of one candidate of a carried `srcset`, by its place.
const CARRIED_CANDIDATE: &str = "__astryxCandidate";

/// The script's first statement: each value the markup carries, read from
/// the first paint by its number.
pub fn carried_prelude() -> String {
    let attr = super::assets::CARRY_ATTR;
    format!(
        "var {CARRIED_VALUES}=(()=>{{const v=[];for(const e of document.querySelectorAll('[{attr}]'))for(const c of e.getAttribute('{attr}').split(' ')){{const [a,i]=c.split(':');v[+i]??=e.getAttribute(a)}}return v}})();"
    )
}

/// `remoteAddress(url)`: https, or an address with no scheme.
pub fn remote_address(url: &str) -> bool {
    regress::Regex::with_flags(r"^(https?:)?\/\/", "i").unwrap().find(crate::commands::gap_report::api::js_trim(url)).is_some()
}

/// The values a page's script reads as written: each local value the
/// markup's rewrite replaced, and each `srcset` that lists a remote
/// candidate with only its local candidates replaced.
pub fn local_rewrites(rewrites: &IndexMap<String, String>) -> IndexMap<String, String> {
    let mut out = IndexMap::new();
    for (was, now) in rewrites {
        let trimmed = crate::commands::gap_report::api::js_trim(was);
        let written = if trimmed.chars().any(|c| c.is_whitespace()) { Some(parse_srcset(was)) } else { None };
        let Some(written) = written.filter(|w| w.iter().any(|c| remote_address(&c.url))) else {
            if !remote_address(was) {
                out.insert(was.clone(), now.clone());
            }
            continue;
        };
        let carried = parse_srcset(now);
        if written.len() != carried.len() {
            continue;
        }
        let mixed: Vec<Candidate> = written.iter().zip(carried.iter()).map(|(w, c)| if remote_address(&w.url) { w.clone() } else { c.clone() }).collect();
        if mixed.iter().zip(written.iter()).any(|(m, w)| m.url != w.url || m.descriptor != w.descriptor) {
            out.insert(was.clone(), format_srcset(&mixed));
        }
    }
    out
}

/// `carriedSrcsets(carried, srcsets, rewrites)`.
fn carried_srcsets(carried: &IndexMap<String, usize>, srcsets: &[String], rewrites: &IndexMap<String, String>) -> Vec<(String, usize, Vec<Candidate>)> {
    let mut lists = vec![];
    for (was, i) in carried {
        let Some(now) = rewrites.get(was) else { continue };
        if !srcsets.contains(was) {
            continue;
        }
        let written = parse_srcset(was);
        if parse_srcset(now).len() == written.len() {
            lists.push((was.clone(), *i, written));
        }
    }
    lists
}

/// `listedCandidates(carried, srcsets, rewrites)`.
pub fn listed_candidates(carried: &IndexMap<String, usize>, srcsets: &[String], rewrites: &IndexMap<String, String>) -> IndexMap<String, (usize, usize)> {
    let mut listed = IndexMap::new();
    for (_, i, written) in carried_srcsets(carried, srcsets, rewrites) {
        for (k, c) in written.iter().enumerate() {
            listed.entry(c.url.clone()).or_insert((i, k));
        }
    }
    listed
}

/// A read of the first paint's carried data: the value's mark, and for a
/// candidate of a `srcset`, its place there.
#[derive(Clone)]
pub struct Read {
    pub url: String,
    pub mark: usize,
    pub place: Option<usize>,
}

/// `firstPaintRead(url, carried, listed)`.
pub fn first_paint_read(url: &str, carried: &IndexMap<String, usize>, listed: &IndexMap<String, (usize, usize)>) -> Option<Read> {
    if let Some(mark) = carried.get(url) {
        return Some(Read { url: url.to_string(), mark: *mark, place: None });
    }
    listed.get(url).map(|(i, k)| Read { url: url.to_string(), mark: *i, place: Some(*k) })
}

/// `imageSinks(entries, reads, from)`.
pub fn image_sinks(entries: &[(String, String)], reads: &[Read]) -> String {
    let q = |s: &str| crate::json::stringify(&crate::json::Value::String(s.to_string()), 0);
    let entries_json = format!("[{}]", entries.iter().map(|(u, d)| format!("[{},{}]", q(u), q(d))).collect::<Vec<_>>().join(","));
    let carried = if reads.is_empty() {
        format!("new Map({entries_json})")
    } else {
        let reads_json = format!(
            "[{}]",
            reads
                .iter()
                .map(|r| match r.place {
                    Some(k) => format!("[{},{},{k}]", q(&r.url), r.mark),
                    None => format!("[{},{}]", q(&r.url), r.mark),
                })
                .collect::<Vec<_>>()
                .join(",")
        );
        format!(
            "new Map([...{entries_json}, ...{reads_json}.map(([u, i, k]) => [u, k === undefined ? {CARRIED_VALUES}[i] : parse({CARRIED_VALUES}[i] ?? '')[k]?.url]).filter(e => e[1])])"
        )
    };
    super::script::script_safe(&format!("{}(parse => {carried});", super::script_text::SINKS))
}

/// `inlineCarried(script, rewrites)`.
fn inline_carried(script: &str, rewrites: &IndexMap<String, String>) -> String {
    let children = regress::Regex::new(r"\bchildren:\s*$").unwrap();
    let mut out = script.to_string();
    for (was, now) in rewrites {
        if now.contains(['"', '\'', '`', '\\', '\n', '<']) || was.contains(['"', '\'', '`', '\\', '\n']) {
            continue;
        }
        for quote in ['"', '\'', '`'] {
            let literal = format!("{quote}{was}{quote}");
            let parts: Vec<&str> = out.split(literal.as_str()).collect();
            let mut joined = String::new();
            for (i, part) in parts.iter().enumerate() {
                joined.push_str(part);
                if i == parts.len() - 1 {
                    break;
                }
                if children.find(part).is_some() {
                    joined.push_str(&literal);
                } else {
                    joined.push_str(&format!("{quote}{now}{quote}"));
                }
            }
            out = joined;
        }
        if now.contains(|c: char| c.is_whitespace() || c == '(' || c == ')') {
            continue;
        }
        for form in [format!("url({was})"), format!("url(\"{was}\")"), format!("url('{was}')")] {
            out = out.replace(&form, &format!("url({now})"));
        }
    }
    out
}

#[derive(Clone, Copy)]
enum Index {
    One(usize),
    Candidate(usize, usize),
}

/// `carriedTokens(script, rewrites, carried, srcsets, painted)`.
fn carried_tokens(script: &str, rewrites: &IndexMap<String, String>, carried: &IndexMap<String, usize>, srcsets: &[String], painted: &IndexMap<String, String>) -> Vec<(usize, usize, Index)> {
    let mut index_of: IndexMap<String, Index> = IndexMap::new();
    let quoted = |v: &str| !v.contains(['"', '\'', '`', '\\', '\n']) && ['"', '\'', '`'].iter().any(|q| script.contains(&format!("{q}{v}{q}")));
    for (was, now) in rewrites {
        if let Some(index) = carried.get(was) {
            if painted.get(was) == Some(now) && quoted(was) {
                index_of.insert(was.clone(), Index::One(*index));
            }
        }
    }
    for (_, i, written) in carried_srcsets(carried, srcsets, rewrites) {
        for (k, c) in written.iter().enumerate() {
            if !index_of.contains_key(&c.url) && rewrites.contains_key(&c.url) && !regress::Regex::with_flags(r"^(https?:)?\/\/", "i").unwrap().find(&c.url).is_some() && quoted(&c.url) {
                index_of.insert(c.url.clone(), Index::Candidate(i, k));
            }
        }
    }
    if index_of.is_empty() {
        return vec![];
    }
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, script, SourceType::cjs()).parse();
    if ret.fatal_error || !ret.diagnostics.is_empty() {
        return vec![];
    }
    struct V<'m> {
        index_of: &'m IndexMap<String, Index>,
        found: Vec<(usize, usize, Index)>,
    }
    impl<'a, 'm> V<'m> {
        fn take(&mut self, value: &str, start: u32, end: u32) {
            if let Some(i) = self.index_of.get(value) {
                self.found.push((start as usize, end as usize, *i));
            }
        }
    }
    impl<'a, 'm> Visit<'a> for V<'m> {
        fn visit_expression(&mut self, e: &Expression<'a>) {
            match e {
                Expression::StringLiteral(s) => if let Some(v) = s.value.as_str() { self.take(v, s.span.start, s.span.end) },
                Expression::TemplateLiteral(t) if t.expressions.is_empty() => {
                    if let Some(cooked) = t.quasis.first().and_then(|q| q.value.cooked.as_ref()) {
                        if let Some(v) = cooked.as_str() { self.take(v, t.span.start, t.span.end); }
                    }
                }
                _ => {}
            }
            walk::walk_expression(self, e);
        }
        fn visit_property_key(&mut self, key: &PropertyKey<'a>) {
            // A string where a member's name goes is a name, not a value.
            if matches!(key, PropertyKey::StringLiteral(_)) || matches!(key, PropertyKey::TemplateLiteral(_)) {
                return;
            }
            walk::walk_property_key(self, key);
        }
        fn visit_object_property_kind(&mut self, p: &ObjectPropertyKind<'a>) {
            if let ObjectPropertyKind::ObjectProperty(prop) = p {
                let named_children = !prop.computed
                    && match &prop.key {
                        PropertyKey::StaticIdentifier(id) => id.name == "children",
                        PropertyKey::StringLiteral(s) => s.value == "children",
                        _ => false,
                    };
                let shows_text = named_children && matches!(&prop.value, Expression::StringLiteral(_)) || named_children && matches!(&prop.value, Expression::TemplateLiteral(t) if t.expressions.is_empty());
                if shows_text {
                    self.visit_property_key(&prop.key);
                    return;
                }
            }
            walk::walk_object_property_kind(self, p);
        }
    }
    let mut v = V { index_of: &index_of, found: vec![] };
    v.visit_program(&ret.program);
    v.found.sort_by_key(|f| f.0);
    v.found
}

/// Whether a script parses (`new vm.Script`), in strict mode for a module.
fn parses(script: &str, strict: bool) -> bool {
    let text = if strict { format!("\"use strict\";{script}") } else { script.to_string() };
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, &text, SourceType::cjs()).parse();
    !ret.fatal_error && ret.diagnostics.is_empty()
}

/// `withCarriedPaths(script, rewrites, carried, srcsets, painted, strict)`.
pub fn with_carried_paths(script: &str, rewrites: &IndexMap<String, String>, carried: &IndexMap<String, usize>, srcsets: &[String], painted: &IndexMap<String, String>, strict: bool) -> String {
    let inline = inline_carried(script, rewrites);
    let tokens = carried_tokens(script, rewrites, carried, srcsets, painted);
    if tokens.is_empty() {
        return inline;
    }
    let mut marked = String::new();
    let mut at = 0;
    for (start, end, index) in &tokens {
        marked.push_str(&script[at..*start]);
        match index {
            Index::One(i) => marked.push_str(&format!("\u{E000}{i}\u{E001}")),
            Index::Candidate(i, k) => marked.push_str(&format!("\u{E000}{i}.{k}\u{E001}")),
        }
        at = *end;
    }
    marked.push_str(&script[at..]);
    let candidates = tokens.iter().any(|t| matches!(t.2, Index::Candidate(..)));
    let inlined = inline_carried(&marked, rewrites);
    let mark_re = regress::Regex::new("\u{E000}(\\d+)(?:\\.(\\d+))?\u{E001}").unwrap();
    let mut body = String::new();
    let mut at = 0;
    for m in mark_re.find_iter(&inlined) {
        body.push_str(&inlined[at..m.start()]);
        let before = inlined[..m.start()].chars().next_back();
        if before.map_or(false, |c| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
            body.push(' ');
        }
        let i = &inlined[m.group(1).unwrap()];
        match m.group(2) {
            None => body.push_str(&format!("{CARRIED_VALUES}[{i}]")),
            Some(k) => body.push_str(&format!("{CARRIED_CANDIDATE}({i},{})", &inlined[k])),
        }
        at = m.end();
    }
    body.push_str(&inlined[at..]);
    let read = format!(
        "{}{}{body}",
        carried_prelude(),
        if candidates { format!("var {CARRIED_CANDIDATE}=(i,k)=>({})({CARRIED_VALUES}[i]??'')[k]?.url;", super::script_text::PARSE_SRCSET) } else { String::new() }
    );
    if parses(&read, strict) {
        read
    } else {
        inline
    }
}


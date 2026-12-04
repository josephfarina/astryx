//! Port of `foundation/render/class-alias.mjs`: shorter class lists for an
//! exported page's first paint. Each list of StyleX classes that repeats
//! becomes one alias class, and every rule that names one of its classes
//! also names the alias in the same place.
//!
//! The selectors are read the way postcss-selector-parser reads them for
//! what this needs: each class, the selector (compound list) that holds it,
//! the combinators before it there, and the pseudo-classes around it; a
//! selector keeps its own text, so a form with an alias in a class's place
//! is the selector as written with that class's name changed.

use super::css::{self, Kind};
use indexmap::IndexMap;
use std::collections::{HashMap, HashSet};

/// The prefix of an alias class.
pub const ALIAS_PREFIX: &str = "_a";
/// The fewest bytes of repeated class lists worth reading the stylesheet for.
const MIN_SAVING: usize = 16 * 1024;
/// At most this many selectors one selector becomes with its aliases.
const MAX_FORMS: usize = 64;
const UNSAFE_PSEUDO: [&str; 3] = [":not", ":nth-child", ":nth-last-child"];

fn stylex_class(c: &str) -> bool {
    let b = c.as_bytes();
    b.len() >= 6 && b[0] == b'x' && b[1..].iter().all(|x| x.is_ascii_digit() || x.is_ascii_lowercase())
}

/// One class a selector names.
#[derive(Debug, Clone)]
struct ClassAt {
    value: String,
    /// Where its name starts and ends in the selector's text.
    start: usize,
    end: usize,
    /// The compound list (top selector or a pseudo's argument) that holds it.
    container: usize,
    /// The combinators before it in that list.
    combinators: usize,
    /// Inside :not() or :nth-child(… of S).
    in_unsafe: bool,
}

/// One selector of a list, with its classes.
#[derive(Debug, Clone)]
struct Sel {
    text: String,
    classes: Vec<ClassAt>,
}

/// An attribute selector on the class attribute.
struct ClassAttr {
    value: Option<String>,
    operator: String,
    insensitive: bool,
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
}

/// Read a selector list: its selectors, each with its classes; `None` when
/// the list does not read as selectors.
fn parse_list(text: &str) -> Option<Vec<Sel>> {
    let mut out = vec![];
    for (start, end) in split_top(text, 0, text.len())? {
        let mut classes = vec![];
        let mut containers = 0usize;
        walk_selector(text, start, end, &mut containers, false, &mut classes, &mut vec![])?;
        // Offsets relative to the selector's own text.
        for c in &mut classes {
            c.start -= start;
            c.end -= start;
        }
        out.push(Sel { text: text[start..end].to_string(), classes });
    }
    Some(out)
}

/// Split `text[from..to]` on its top-level commas.
fn split_top(text: &str, from: usize, to: usize) -> Option<Vec<(usize, usize)>> {
    let b = text.as_bytes();
    let mut parts = vec![];
    let mut depth = 0i32;
    let mut start = from;
    let mut i = from;
    while i < to {
        match b[i] {
            b'\\' => i += 1,
            b'"' | b'\'' => {
                let q = b[i];
                i += 1;
                while i < to && b[i] != q {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                if i >= to {
                    return None;
                }
            }
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            b',' if depth == 0 => {
                parts.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return None;
    }
    parts.push((start, to));
    Some(parts)
}

/// Walk one selector's compounds, recording its classes and its attribute
/// selectors on `class`.
fn walk_selector(text: &str, from: usize, to: usize, containers: &mut usize, in_unsafe: bool, classes: &mut Vec<ClassAt>, attrs: &mut Vec<ClassAttr>) -> Option<()> {
    let container = *containers;
    *containers += 1;
    let b = text.as_bytes();
    let mut combinators = 0usize;
    // Leading and trailing white space belong to the selector, not a combinator.
    let mut i = from;
    while i < to && (b[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    let mut end = to;
    while end > i && (b[end - 1] as char).is_ascii_whitespace() {
        end -= 1;
    }
    let mut pending_space = false;
    let mut seen_compound = false;
    while i < end {
        let c = b[i];
        if (c as char).is_ascii_whitespace() {
            pending_space = true;
            i += 1;
            continue;
        }
        if c == b'>' || c == b'+' || c == b'~' {
            combinators += 1;
            pending_space = false;
            seen_compound = false;
            i += 1;
            continue;
        }
        if pending_space && seen_compound {
            combinators += 1;
        }
        pending_space = false;
        seen_compound = true;
        match c {
            b'.' => {
                let start = i + 1;
                let mut j = start;
                let mut value = String::new();
                while j < end {
                    let ch = text[j..].chars().next().unwrap();
                    if ch == '\\' {
                        let rest = &text[j + 1..];
                        let next = rest.chars().next()?;
                        value.push(next);
                        j += 1 + next.len_utf8();
                    } else if ident_char(ch) {
                        value.push(ch);
                        j += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                if value.is_empty() {
                    return None;
                }
                classes.push(ClassAt { value, start, end: j, container, combinators, in_unsafe });
                i = j;
            }
            b'[' => {
                let close = find_close(text, i, end, b'[', b']')?;
                if let Some(a) = parse_attribute(&text[i + 1..close]) {
                    attrs.push(a);
                }
                i = close + 1;
            }
            b':' => {
                let mut j = i + 1;
                if j < end && b[j] == b':' {
                    j += 1;
                }
                while j < end && ident_char(text[j..].chars().next().unwrap()) {
                    j += text[j..].chars().next().unwrap().len_utf8();
                }
                let name = text[i..j].to_ascii_lowercase();
                if j < end && b[j] == b'(' {
                    let close = find_close(text, j, end, b'(', b')')?;
                    let unsafe_here = in_unsafe || UNSAFE_PSEUDO.contains(&name.as_str());
                    for (s, e) in split_top(text, j + 1, close)? {
                        walk_selector(text, s, e, containers, unsafe_here, classes, attrs)?;
                    }
                    i = close + 1;
                } else {
                    i = j;
                }
            }
            b'"' | b'\'' | b'(' | b')' | b']' => return None,
            _ => {
                let ch = text[i..].chars().next().unwrap();
                i += ch.len_utf8();
            }
        }
    }
    Some(())
}

fn find_close(text: &str, open_at: usize, to: usize, open: u8, close: u8) -> Option<usize> {
    let b = text.as_bytes();
    let mut depth = 0i32;
    let mut i = open_at;
    while i < to {
        match b[i] {
            b'\\' => i += 1,
            b'"' | b'\'' => {
                let q = b[i];
                i += 1;
                while i < to && b[i] != q {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            x if x == open => depth += 1,
            x if x == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_attribute(inner: &str) -> Option<ClassAttr> {
    let t = inner.trim();
    let name_end = t.find(|c: char| !(ident_char(c) || c == '|')).unwrap_or(t.len());
    let name = &t[..name_end];
    if !name.eq_ignore_ascii_case("class") {
        return None;
    }
    let rest = t[name_end..].trim_start();
    if rest.is_empty() {
        return Some(ClassAttr { value: None, operator: String::new(), insensitive: false });
    }
    let op_len = rest.find('=').map(|i| i + 1)?;
    let operator = rest[..op_len].trim().to_string();
    let mut v = rest[op_len..].trim_start();
    let value;
    if v.starts_with('"') || v.starts_with('\'') {
        let q = v.chars().next().unwrap();
        let close = v[1..].find(q)? + 1;
        value = v[1..close].to_string();
        v = &v[close + 1..];
    } else {
        let e = v.find(char::is_whitespace).unwrap_or(v.len());
        value = v[..e].to_string();
        v = &v[e..];
    }
    let flag = v.trim();
    Some(ClassAttr { value: Some(value), operator, insensitive: flag.eq_ignore_ascii_case("i") })
}

/// The selectors inside each top-level pair of parentheses of an at-rule's
/// prelude.
fn parenthesized(params: &str) -> Vec<String> {
    let mut out = vec![];
    let mut depth = 0;
    let mut start = 0;
    for (i, c) in params.char_indices() {
        if c == '(' {
            if depth == 0 {
                start = i + 1;
            }
            depth += 1;
        } else if c == ')' && depth > 0 {
            depth -= 1;
            if depth == 0 {
                out.push(params[start..i].to_string());
            }
        }
    }
    out
}

fn class_attr_re() -> regress::Regex {
    regress::Regex::new(r#"\sclass="([^"]*)""#).unwrap()
}

fn split_ws(s: &str) -> impl Iterator<Item = &str> {
    s.split(super::html_reader::js_space)
}

/// `aliasClasses(markup, css, packageClasses, scriptNames)`.
pub fn alias_classes(markup: &str, css_text: &str, package_classes: &HashSet<String>, script_names: &HashSet<String>) -> (String, String) {
    let unchanged = || (markup.to_string(), css_text.to_string());
    let attr = class_attr_re();
    let mut counts: IndexMap<String, usize> = IndexMap::new();
    for m in attr.find_iter(markup) {
        let key = split_ws(&markup[m.group(1).unwrap()]).filter(|c| stylex_class(c) && package_classes.contains(*c)).collect::<Vec<_>>().join(" ");
        if !key.is_empty() {
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    let mut most = 0usize;
    let mut candidates: HashSet<String> = HashSet::new();
    for (key, count) in &counts {
        if *count < 3 {
            continue;
        }
        most += (count - 1) * key.len();
        for c in key.split(' ') {
            candidates.insert(c.to_string());
        }
    }
    if most < MIN_SAVING {
        return unchanged();
    }
    let may_name_re = regress::Regex::new(r"\.(x[0-9a-z]{5,})").unwrap();
    let may_name = |text: &str| may_name_re.find_iter(text).any(|m| candidates.contains(&text[m.group(1).unwrap()]));
    let Ok(mut tree) = css::parse(css_text) else { return unchanged() };
    let in_keyframes = |tree: &css::Tree, id: usize| {
        tree.nodes[id].parent.map_or(false, |p| matches!(&tree.nodes[p].kind, Kind::AtRule { name, .. } if name.to_lowercase().ends_with("keyframes")))
    };
    let mut unsafe_set: HashSet<String> = HashSet::new();
    let mut selector_bytes: HashMap<String, usize> = HashMap::new();
    let mut rules: Vec<(usize, Vec<Sel>)> = vec![];
    let ids = tree.walk();
    for &id in &ids {
        if let Kind::AtRule { params, .. } = &tree.nodes[id].kind {
            if !may_name(params) {
                continue;
            }
            for inner in parenthesized(params) {
                for m in regress::Regex::new(r"\.((?:\\.|[A-Za-z0-9_-])+)").unwrap().find_iter(&inner) {
                    unsafe_set.insert(inner[m.group(1).unwrap()].to_string());
                }
            }
        }
    }
    for &id in &ids {
        let Kind::Rule { selector, .. } = &tree.nodes[id].kind else { continue };
        if in_keyframes(&tree, id) || !may_name(selector) {
            continue;
        }
        let Some(sels) = parse_list(selector) else { return unchanged() };
        for sel in &sels {
            let size = sel.text.trim().len() + 1;
            let mut compound: HashMap<String, (usize, usize)> = HashMap::new();
            for c in &sel.classes {
                *selector_bytes.entry(c.value.clone()).or_insert(0) += size;
                let at = (c.container, c.combinators);
                if let Some(prev) = compound.get(&c.value) {
                    if *prev != at {
                        unsafe_set.insert(c.value.clone());
                    }
                }
                compound.insert(c.value.clone(), at);
                if c.in_unsafe {
                    unsafe_set.insert(c.value.clone());
                }
            }
        }
        rules.push((id, sels));
    }
    let mut taken: HashSet<String> = HashSet::new();
    for m in attr.find_iter(markup) {
        for c in split_ws(&markup[m.group(1).unwrap()]) {
            if c.starts_with(ALIAS_PREFIX) {
                taken.insert(c.to_string());
            }
        }
    }
    for m in regress::Regex::new(&format!("\\.({ALIAS_PREFIX}[\\w-]*)")).unwrap().find_iter(css_text) {
        taken.insert(css_text[m.group(1).unwrap()].to_string());
    }
    for n in script_names {
        if n.starts_with(ALIAS_PREFIX) {
            taken.insert(n.clone());
        }
    }
    let class_attribute = regress::Regex::with_flags(r"\[[^\]]*\bclass\b", "i").unwrap();
    let mut attribute_reads: Vec<String> = vec![];
    for &id in &ids {
        match &tree.nodes[id].kind {
            Kind::Rule { selector, .. } if !in_keyframes(&tree, id) && class_attribute.find(selector).is_some() => attribute_reads.push(selector.clone()),
            Kind::AtRule { params, .. } if class_attribute.find(params).is_some() => attribute_reads.extend(parenthesized(params)),
            _ => {}
        }
    }
    for text in &attribute_reads {
        let mut attrs = vec![];
        let Some(parts) = split_top(text, 0, text.len()) else { return unchanged() };
        let mut containers = 0;
        for (s, e) in parts {
            if walk_selector(text, s, e, &mut containers, false, &mut vec![], &mut attrs).is_none() {
                return unchanged();
            }
        }
        for a in attrs {
            let Some(value) = a.value else { continue };
            if a.operator != "~=" {
                return unchanged();
            }
            taken.insert(value.clone());
            for c in &candidates {
                let same = if a.insensitive { c.to_lowercase() == value.to_lowercase() } else { *c == value };
                if same {
                    unsafe_set.insert(c.clone());
                }
            }
        }
    }
    for _ in 0..4 {
        if let Some(result) = with_aliases(markup, &counts, &mut tree, &rules, &selector_bytes, &mut unsafe_set, &taken, &candidates) {
            return result;
        }
    }
    unchanged()
}

#[allow(clippy::too_many_arguments)]
fn with_aliases(
    markup: &str,
    counts: &IndexMap<String, usize>,
    tree: &mut css::Tree,
    rules: &[(usize, Vec<Sel>)],
    selector_bytes: &HashMap<String, usize>,
    unsafe_set: &mut HashSet<String>,
    taken: &HashSet<String>,
    candidates: &HashSet<String>,
) -> Option<(String, String)> {
    let aliasable = |c: &str, unsafe_set: &HashSet<String>| candidates.contains(c) && selector_bytes.contains_key(c) && !unsafe_set.contains(c);
    let mut lists: IndexMap<String, usize> = IndexMap::new();
    for (key, count) in counts {
        let k = key.split(' ').filter(|c| aliasable(c, unsafe_set)).collect::<Vec<_>>().join(" ");
        if !k.is_empty() {
            *lists.entry(k).or_insert(0) += count;
        }
    }
    let mut sorted: Vec<(String, usize)> = lists.into_iter().collect();
    sorted.sort_by(|a, b| ((b.1 * b.0.len()) as i64).cmp(&((a.1 * a.0.len()) as i64)));
    let mut alias_of: IndexMap<String, String> = IndexMap::new();
    let mut next: u64 = 0;
    for (key, count) in &sorted {
        let mut name = format!("{ALIAS_PREFIX}{}", radix36(next));
        while taken.contains(&name) {
            next += 1;
            name = format!("{ALIAS_PREFIX}{}", radix36(next));
        }
        let added: usize = key.split(' ').map(|c| selector_bytes.get(c).copied().unwrap_or(0)).sum();
        if (*count as i64) * (key.len() as i64 - name.len() as i64) > added as i64 {
            alias_of.insert(key.clone(), name);
            next += 1;
        }
    }
    if alias_of.is_empty() {
        return Some((markup.to_string(), tree.to_string()));
    }
    let mut holders: HashMap<String, Vec<String>> = HashMap::new();
    for (key, name) in &alias_of {
        for c in key.split(' ') {
            holders.entry(c.to_string()).or_default().push(name.clone());
        }
    }
    let mut selectors: Vec<(usize, String)> = vec![];
    for (id, sels) in rules {
        let mut forms: Vec<String> = vec![];
        let mut too_many = false;
        for sel in sels {
            let mut named: Vec<String> = vec![];
            for c in &sel.classes {
                if holders.contains_key(&c.value) && !named.contains(&c.value) {
                    named.push(c.value.clone());
                }
            }
            if named.is_empty() {
                continue;
            }
            let choices: Vec<Vec<String>> = named.iter().map(|c| std::iter::once(c.clone()).chain(holders[c].iter().cloned()).collect()).collect();
            let total: usize = choices.iter().map(|l| l.len()).product();
            if total > MAX_FORMS {
                for c in &named {
                    unsafe_set.insert(c.clone());
                }
                too_many = true;
                continue;
            }
            for k in 1..total {
                let mut rest = k;
                let mut pick: HashMap<&str, &str> = HashMap::new();
                for list in &choices {
                    pick.insert(&list[0], &list[rest % list.len()]);
                    rest /= list.len();
                }
                let mut text = String::new();
                let mut at = 0;
                for c in &sel.classes {
                    text.push_str(&sel.text[at..c.start]);
                    match pick.get(c.value.as_str()) {
                        Some(p) => text.push_str(p),
                        None => text.push_str(&sel.text[c.start..c.end]),
                    }
                    at = c.end;
                }
                text.push_str(&sel.text[at..]);
                forms.push(text.trim().to_string());
            }
        }
        if too_many {
            return None;
        }
        if !forms.is_empty() {
            let Kind::Rule { selector, .. } = &tree.nodes[*id].kind else { continue };
            selectors.push((*id, format!("{selector},{}", forms.join(","))));
        }
    }
    for (id, selector) in selectors {
        if let Kind::Rule { selector: s, selector_raw, .. } = &mut tree.nodes[id].kind {
            *s = selector;
            *selector_raw = None;
        }
    }
    let attr = class_attr_re();
    let mut named: HashMap<String, Option<String>> = HashMap::new();
    let mut out = String::with_capacity(markup.len());
    let mut last = 0;
    for m in attr.find_iter(markup) {
        let list = &markup[m.group(1).unwrap()];
        let replaced = named
            .entry(list.to_string())
            .or_insert_with(|| {
                let classes: Vec<&str> = split_ws(list).filter(|c| !c.is_empty()).collect();
                let stylex: Vec<&str> = classes.iter().copied().filter(|c| stylex_class(c) && aliasable(c, unsafe_set)).collect();
                alias_of.get(&stylex.join(" ")).map(|name| {
                    let mut kept: Vec<String> = classes.iter().filter(|c| !stylex.contains(c)).map(|c| c.to_string()).collect();
                    kept.push(name.clone());
                    kept.join(" ")
                })
            })
            .clone();
        out.push_str(&markup[last..m.start()]);
        match replaced {
            Some(r) => out.push_str(&format!(" class=\"{r}\"")),
            None => out.push_str(&markup[m.range()]),
        }
        last = m.end();
    }
    out.push_str(&markup[last..]);
    Some((out, tree.to_string()))
}

fn radix36(mut n: u64) -> String {
    if n == 0 {
        return "0".into();
    }
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = vec![];
    while n > 0 {
        out.push(digits[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap()
}

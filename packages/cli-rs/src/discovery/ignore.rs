//! Port of the `ignore` npm package (7.0.x), the gitignore matcher the JS CLI
//! resolves. Bracket expressions follow git's `wildmatch.c`: they are scanned
//! out of the pattern first and held behind placeholders, so the replacer
//! chain never sees their bodies.

use std::cell::RefCell;
use std::collections::HashMap;

const ESCAPE: char = '\\';
const SPACE: char = ' ';
const SLASH: char = '/';
const PLACEHOLDER: char = '\u{0000}';
const TRAILING_WILDCARD: char = '\u{E000}';
const TRAILING_DOUBLESTAR: char = '\u{E001}';
const NEVER_MATCH: &str = "[]";
const NON_SLASH: &str = "(?!\\/)";
const WILDCARD: &str = "[^\\/]*";
const CLASS_MEMBERS_TO_ESCAPE: &str = "\\]^-[";
const REGEX_LITERAL_SPECIAL: &str = ".*+?()[]{}^$|\\/";

/// git's ASCII-only ctype classes; `/` is in none of them.
fn posix_class(name: &str) -> Option<&'static str> {
    Some(match name {
        "alnum" => "0-9A-Za-z",
        "alpha" => "A-Za-z",
        "blank" => " \\t",
        "cntrl" => "\\x00-\\x1f\\x7f",
        "digit" => "0-9",
        "graph" => "!-.0-~",
        "lower" => "a-z",
        "print" => " -.0-~",
        "punct" => "!-.:-@\\[-`{-~",
        "space" => " \\t\\n\\r",
        "upper" => "A-Z",
        "xdigit" => "0-9A-Fa-f",
        _ => return None,
    })
}

fn regex(src: &str) -> Result<regress::Regex, String> {
    regress::Regex::new(src).map_err(|e| format!("Invalid regular expression: /{src}/: {e}"))
}

fn escape_member(c: char) -> String {
    if CLASS_MEMBERS_TO_ESCAPE.contains(c) {
        format!("\\{c}")
    } else {
        c.to_string()
    }
}

fn class_source(negated: bool, body: &str) -> Result<String, String> {
    if negated {
        return Ok(format!("[^\\/{body}]"));
    }
    let source = format!("[{body}]");
    Ok(if regex(&source)?.find("/").is_some() { format!("{NON_SLASH}{source}") } else { source })
}

/// The bracket expression starting at `p[start] == '['`: its last index and
/// its regex source, or None when it never closes.
fn scan_bracket(p: &[char], start: usize) -> Result<Option<(usize, String)>, String> {
    let length = p.len();
    let at = |i: usize| p.get(i).copied();
    let mut index = start + 1;
    let mut negated = false;
    if matches!(at(index), Some('!' | '^')) {
        negated = true;
        index += 1;
    }
    let mut body = String::new();
    let mut prev: Option<char> = None;
    loop {
        let Some(c) = at(index) else { return Ok(None) };
        if c == ESCAPE {
            let Some(escaped) = at(index + 1) else { return Ok(None) };
            body += &escape_member(escaped);
            prev = Some(escaped);
            index += 1;
        } else if c == '-' && prev.is_some() && index + 1 < length && p[index + 1] != ']' {
            index += 1;
            let mut to = at(index);
            if to == Some(ESCAPE) {
                index += 1;
                to = at(index);
            }
            if let Some(to) = to {
                // JS compares the two as strings: by UTF-16 code unit.
                if first_unit(prev.unwrap()) <= first_unit(to) {
                    body += &format!("-{}", escape_member(to));
                }
            }
            prev = None;
        } else if c == '[' && at(index + 1) == Some(':') {
            let name_start = index + 2;
            let mut end = name_start;
            while end < length && p[end] != ']' {
                end += 1;
            }
            if end == length {
                return Ok(None);
            }
            if end > name_start && p[end - 1] == ':' {
                let name: String = p[name_start..end - 1].iter().collect();
                let Some(members) = posix_class(&name) else { return Ok(None) };
                body += members;
                prev = None;
                index = end;
            } else {
                body += &escape_member('[');
                prev = Some('[');
                index = name_start - 2;
            }
        } else {
            body += &escape_member(c);
            prev = Some(c);
        }
        index += 1;
        if at(index) == Some(']') {
            return Ok(Some((index, class_source(negated, &body)?)));
        }
    }
}

fn first_unit(c: char) -> u16 {
    let mut b = [0u16; 2];
    c.encode_utf16(&mut b)[0]
}

fn is_reserved(c: char) -> bool {
    c == PLACEHOLDER || c == TRAILING_WILDCARD || c == TRAILING_DOUBLESTAR
}

/// Every bracket expression (and every escape the chain must not see)
/// replaced by a placeholder; the held sources come back after the chain.
fn extract_brackets(pattern: &str) -> Result<(String, Vec<String>), String> {
    let p: Vec<char> = pattern.chars().collect();
    let length = p.len();
    let mut sources: Vec<String> = Vec::new();
    let mut hold = |s: String| {
        sources.push(s);
        format!("{PLACEHOLDER}{}{PLACEHOLDER}", sources.len() - 1)
    };
    let mut out = String::new();
    let mut index = 0;
    while index < length {
        let c = p[index];
        if c == ESCAPE {
            let escaped = p.get(index + 1).copied();
            match escaped {
                None => out += &hold(NEVER_MATCH.into()),
                Some(SLASH) if index + 2 == length => out += &hold(NEVER_MATCH.into()),
                Some(e @ ('*' | '[' | SPACE)) => {
                    out.push(ESCAPE);
                    out.push(e);
                }
                Some(e) => {
                    let held = if REGEX_LITERAL_SPECIAL.contains(e) {
                        format!("\\{e}")
                    } else if is_reserved(e) {
                        format!("[{e}]")
                    } else {
                        e.to_string()
                    };
                    out += &hold(held);
                }
            }
            index += 2;
        } else if is_reserved(c) {
            out += &hold(format!("[{c}]"));
            index += 1;
        } else if c == '[' {
            match scan_bracket(&p, index)? {
                None => {
                    out += &hold(NEVER_MATCH.into());
                    index = length;
                }
                Some((end, source)) => {
                    out += &hold(source);
                    index = end + 1;
                }
            }
        } else {
            out.push(c);
            index += 1;
        }
    }
    Ok((out, sources))
}

/// JS `s.replace(re, f)`; the callback gets the groups (0 = the match, None
/// for one that did not take part) and the match's byte offset.
fn replace(s: &str, re: &str, global: bool, f: &dyn Fn(&[Option<&str>], usize) -> String) -> String {
    let r = regress::Regex::new(re).expect("regex");
    let mut out = String::new();
    let mut last = 0;
    for m in r.find_iter(s) {
        out.push_str(&s[last..m.start()]);
        let groups: Vec<Option<&str>> = m.groups().map(|g| g.map(|g| &s[g])).collect();
        out.push_str(&f(&groups, m.start()));
        last = m.end();
        if !global {
            break;
        }
    }
    out.push_str(&s[last..]);
    out
}

fn grp<'a>(m: &[Option<&'a str>], i: usize) -> &'a str {
    m.get(i).copied().flatten().unwrap_or("")
}

/// The replacer chain, in the package's order. `required` is the package's
/// shortcut: a step whose matcher needs it is skipped without it (no effect
/// on the result).
fn make_regex_prefix(pattern: &str) -> Result<String, String> {
    let pattern = if regress::Regex::new(r"^\/\*{2,}$").unwrap().find(pattern).is_some() { "**" } else { pattern };
    let (mut s, sources) = extract_brackets(pattern)?;

    s = replace(&s, r"(\\+)( ?)", true, &|m, _| {
        let run = grp(m, 1);
        if grp(m, 2).is_empty() {
            run.to_string()
        } else {
            format!("{} ", &run[..run.len() - run.len() % 2])
        }
    });
    s = replace(&s, r"(^|\/)\*{3,}(?=\/|$)", true, &|m, _| format!("{}**", grp(m, 1)));
    s = replace(&s, r"[\\$.|*+(){^]", true, &|m, _| format!("\\{}", grp(m, 0)));
    s = replace(&s, r"(?!\\)\?", true, &|_, _| "[^/]".into());
    s = replace(&s, r"^\/", false, &|_, _| "^".into());
    s = replace(&s, r"\/", true, &|_, _| "\\/".into());
    s = replace(&s, r"^\^*(?:\\\*\\\*\\\/)+", false, &|_, _| "^(?:.*\\/)?".into());
    if !s.is_empty() && !s.starts_with('^') {
        let inner_slash = regress::Regex::new(r"\/(?!$)").unwrap().find(pattern).is_some();
        s = format!("{}{s}", if inner_slash { "^" } else { "(?:^|\\/)" });
    }
    let whole = s.clone();
    s = replace(&s, r"\\\/\\\*\\\*(?=\\\/|$)", true, &|_, index| {
        if index + 6 < whole.len() {
            if &whole[index + 6..] == "\\/" {
                "(?:\\/[^\\/]+)+".into()
            } else {
                "(?:\\/[^\\/]+)*".into()
            }
        } else {
            format!("\\/{TRAILING_DOUBLESTAR}")
        }
    });
    s = replace(&s, r"(^|[^\\]+)(\\\*)+(?=.+)", true, &|m, _| format!("{}{}", grp(m, 1), grp(m, 2).replace("\\*", "[^\\/]*")));
    s = replace(&s, r"(^|[^\\])((?:\\\\)*)\\\*$", false, &|m, _| {
        if grp(m, 2).is_empty() {
            format!("{}{TRAILING_WILDCARD}", grp(m, 1))
        } else {
            grp(m, 0).to_string()
        }
    });
    s = replace(&s, r"\\\\\\(?=[$.|*+(){^])", true, &|_, _| "\\".into());
    s = replace(&s, r"\\\\", true, &|_, _| "\\".into());
    s = replace(&s, r"\\\[([^\]/]*?)($|\])", true, &|m, _| format!("\\[{}{}", grp(m, 1), grp(m, 2)));
    match s.chars().last() {
        None | Some(TRAILING_WILDCARD | TRAILING_DOUBLESTAR) => {}
        Some(SLASH) => s.push('$'),
        Some(_) => s.push_str("(?=$|\\/$)"),
    }

    if sources.is_empty() {
        return Ok(s);
    }
    Ok(replace(&s, "\\x00(\\d+)\\x00", true, &|m, _| sources[grp(m, 1).parse::<usize>().unwrap()].clone()))
}

enum Token {
    Wildcard,
    Single(String),
    Boundary(String),
}

/// Every wildcard of a run but the last pinned to stop where the fixed piece
/// after it begins (same matches, no backtracking blow-up).
fn pin_wildcards(source: &str) -> String {
    if !source.contains(WILDCARD) {
        return source.to_string();
    }
    let c: Vec<char> = source.chars().collect();
    let wild: Vec<char> = WILDCARD.chars().collect();
    let length = c.len();
    let slice = |a: usize, b: usize| c[a..b.min(length)].iter().collect::<String>();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < length {
        let ch = c[index];
        if c[index..].starts_with(&wild) {
            tokens.push(Token::Wildcard);
            index += wild.len();
        } else if ch == '[' {
            let mut end = index + 1;
            if c.get(end) == Some(&'^') {
                end += 1;
            }
            if c.get(end) == Some(&']') {
                end += 1;
            }
            while end < length && c[end] != ']' {
                end += if c[end] == ESCAPE { 2 } else { 1 };
            }
            end += 1;
            tokens.push(Token::Single(slice(index, end)));
            index = end;
        } else if ch == ESCAPE {
            tokens.push(Token::Single(slice(index, index + 2)));
            index += 2;
        } else if ch == '(' {
            let mut depth = 0i32;
            let mut end = index;
            loop {
                match c.get(end) {
                    Some(&ESCAPE) => end += 1,
                    Some('(') => depth += 1,
                    Some(')') => depth -= 1,
                    _ => {}
                }
                end += 1;
                if !(end < length && depth > 0) {
                    break;
                }
            }
            if c.get(end).is_some_and(|x| "*+?".contains(*x)) {
                end += 1;
            }
            tokens.push(Token::Boundary(slice(index, end)));
            index = end;
        } else if ch == '^' || ch == '$' {
            tokens.push(Token::Boundary(ch.to_string()));
            index += 1;
        } else {
            tokens.push(Token::Single(ch.to_string()));
            index += 1;
        }
    }

    let mut out = String::new();
    let flush = |run: &mut Vec<Token>, out: &mut String| {
        let last_wildcard = run.iter().rposition(|t| matches!(t, Token::Wildcard));
        for (at, token) in run.iter().enumerate() {
            match token {
                Token::Single(s) => out.push_str(s),
                Token::Wildcard if Some(at) == last_wildcard => out.push_str(WILDCARD),
                Token::Wildcard => {
                    let mut sep = String::new();
                    for t in &run[at + 1..] {
                        match t {
                            Token::Single(s) => sep.push_str(s),
                            _ => break,
                        }
                    }
                    out.push_str(&format!("(?:(?!{sep})[^\\/])*"));
                }
                Token::Boundary(_) => {}
            }
        }
        run.clear();
    };
    let mut run = Vec::new();
    for token in tokens {
        match token {
            Token::Boundary(b) => {
                flush(&mut run, &mut out);
                out.push_str(&b);
            }
            t => run.push(t),
        }
    }
    flush(&mut run, &mut out);
    out
}

/// `IgnoreRule#regex` (the `.test` / `.ignores` mode).
fn make_regex(prefix: &str, ignore_case: bool) -> Result<regress::Regex, String> {
    let s = replace(prefix, &format!("(^|\\\\\\/)?{TRAILING_WILDCARD}$"), false, &|m, _| {
        let p1 = grp(m, 1);
        let pre = if p1.is_empty() { "[^/]*".to_string() } else { format!("{p1}[^/]+") };
        format!("{pre}(?=$|\\/$)")
    });
    let s = replace(&s, &format!("{TRAILING_DOUBLESTAR}$"), false, &|_, _| ".+(?=$|\\/$)".into());
    let src = pin_wildcards(&s);
    let flags = if ignore_case { "i" } else { "" };
    regress::Regex::with_flags(&src, flags).map_err(|e| format!("Invalid regular expression: /{src}/{flags}: {e}"))
}

/// Trailing line ends dropped, then trailing spaces unless the last one is
/// escaped (which stays as one space).
fn trim_end(body: &str) -> String {
    let c: Vec<char> = body.chars().collect();
    let mut end = c.len();
    while end > 0 && matches!(c[end - 1], '\r' | '\n') {
        end -= 1;
    }
    let line_end = end;
    while end > 0 && c[end - 1] == SPACE {
        end -= 1;
    }
    if end == line_end {
        return c[..end].iter().collect();
    }
    let mut backslashes = 0;
    while backslashes < end && c[end - backslashes - 1] == ESCAPE {
        backslashes += 1;
    }
    if backslashes % 2 == 1 {
        let mut s: String = c[..end - 1].iter().collect();
        s.push(SPACE);
        s
    } else {
        c[..end].iter().collect()
    }
}

fn matches_basename(body: &str) -> bool {
    match body.find(SLASH) {
        None => true,
        Some(i) => i == body.len() - 1,
    }
}

/// JS `s.lastIndexOf('/', from)`.
fn last_slash(s: &str, from: isize) -> Option<usize> {
    let from = from.max(0) as usize;
    s.as_bytes()[..(from + 1).min(s.len())].iter().rposition(|&b| b == b'/')
}

fn end_from(path: &str) -> isize {
    let end = path.len() as isize - 1;
    if path.ends_with('/') { end - 1 } else { end }
}

fn basename_of(path: &str) -> &str {
    match last_slash(path, end_from(path)) {
        None => path,
        Some(i) => &path[i + 1..],
    }
}

fn parent_of(path: &str) -> String {
    if path.starts_with('/') || path.contains("//") {
        let mut slices: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        slices.pop();
        return if slices.is_empty() { String::new() } else { format!("{}/", slices.join("/")) };
    }
    match last_slash(path, end_from(path)) {
        None => String::new(),
        Some(cut) => path[..cut + 1].to_string(),
    }
}

fn is_not_relative(path: &str) -> bool {
    let b = path.as_bytes();
    match b.first() {
        Some(b'/') => return true,
        Some(b'.') => {}
        _ => return false,
    }
    if b.len() == 1 {
        return true;
    }
    match b[1] {
        b'/' => return true,
        b'.' => {}
        _ => return false,
    }
    b.len() == 2 || b[2] == b'/'
}

struct Rule {
    negative: bool,
    basename_only: bool,
    regex: regress::Regex,
}

/// `ignore({ignorecase})`.
pub struct Ignore {
    ignore_case: bool,
    rules: Vec<Rule>,
    basename_count: usize,
    cache: RefCell<HashMap<String, (bool, bool)>>,
}

impl Ignore {
    pub fn new(ignore_case: bool) -> Ignore {
        Ignore { ignore_case, rules: vec![], basename_count: 0, cache: Default::default() }
    }

    /// `.add(text)`: one pattern per line. Errs only when a pattern compiles
    /// to a regex the engine rejects (the JS `new RegExp` throws).
    pub fn add(&mut self, text: &str) -> Result<(), String> {
        let mut added = false;
        let lines = replace(text, "\\r?\\n", true, &|_, _| "\n".into());
        for line in lines.split('\n').filter(|l| !l.is_empty()) {
            if regress::Regex::new(r"(?:[^\\]|^)\\$").unwrap().find(line).is_some() {
                continue;
            }
            if let Some(rule) = self.create_rule(line)? {
                added = true;
                if rule.basename_only {
                    self.basename_count += 1;
                }
                self.rules.push(rule);
            }
        }
        if added {
            self.cache.borrow_mut().clear();
        }
        Ok(())
    }

    fn create_rule(&self, pattern: &str) -> Result<Option<Rule>, String> {
        let mut body = pattern.strip_prefix('\u{FEFF}').unwrap_or(pattern).to_string();
        if body.starts_with('#') {
            return Ok(None);
        }
        let negative = body.starts_with('!');
        if negative {
            body.remove(0);
        }
        if body.ends_with([SPACE, '\r', '\n']) {
            body = trim_end(&body);
        }
        if body.is_empty() {
            return Ok(None);
        }
        if let Some(r) = body.strip_prefix("\\!") {
            body = format!("!{r}");
        } else if let Some(r) = body.strip_prefix("\\#") {
            body = format!("#{r}");
        }
        let prefix = make_regex_prefix(&body)?;
        Ok(Some(Rule { negative, basename_only: matches_basename(&body), regex: make_regex(&prefix, self.ignore_case)? }))
    }

    /// `RuleManager#test`: the last rule that matches decides.
    fn rules_test(&self, path: &str) -> (bool, bool) {
        let shortcut = self.basename_count * 2 >= self.rules.len();
        let basename = if shortcut { basename_of(path) } else { path };
        for rule in self.rules.iter().rev() {
            let subject = if shortcut && rule.basename_only { basename } else { path };
            if rule.regex.find(subject).is_some() {
                return (!rule.negative, rule.negative);
            }
        }
        (false, false)
    }

    fn t(&self, path: &str) -> (bool, bool) {
        if let Some(v) = self.cache.borrow().get(path) {
            return *v;
        }
        let parent_path = parent_of(path);
        let parent = if parent_path.is_empty() { None } else { Some(self.t(&parent_path)) };
        let r = match parent {
            Some(p) if p.0 => p,
            _ => self.rules_test(path),
        };
        self.cache.borrow_mut().insert(path.to_string(), r);
        r
    }

    /// `.test(path)`: `(ignored, unignored)`; Err for a path `ignore`
    /// rejects (empty, or not relative).
    pub fn test(&self, path: &str) -> Result<(bool, bool), String> {
        if path.is_empty() {
            return Err("path must not be empty".into());
        }
        if is_not_relative(path) {
            return Err(format!("path should be a `path.relative()`d string, but got \"{path}\""));
        }
        Ok(self.t(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ignored(pattern: &str, path: &str) -> bool {
        let mut i = Ignore::new(false);
        i.add(pattern).unwrap();
        i.test(path).unwrap().0
    }

    #[test]
    fn gitignore_semantics() {
        let mut i = Ignore::new(false);
        i.add("node_modules\n*.log\n!keep.log\n/dist/\nsrc/**/gen\n").unwrap();
        assert_eq!(i.test("a/node_modules/x").unwrap().0, true);
        assert_eq!(i.test("x.log").unwrap().0, true);
        assert_eq!(i.test("keep.log").unwrap(), (false, true));
        assert_eq!(i.test("dist/a.js").unwrap().0, true);
        assert_eq!(i.test("a/dist/a.js").unwrap().0, false);
        assert_eq!(i.test("src/a/b/gen").unwrap().0, true);
        assert_eq!(i.test("src/gen").unwrap().0, true);
    }

    #[test]
    fn bracket_expressions_follow_wildmatch() {
        assert!(ignored("[z-a].txt", "z.txt"));
        assert!(!ignored("[z-a].txt", "a.txt"));
        assert!(ignored("[[:digit:]].txt", "7.txt"));
        assert!(!ignored("[[:nope:]].txt", "n.txt"));
        assert!(ignored("[]a].txt", "].txt"));
        assert!(ignored("[!a].txt", "b.txt"));
        assert!(!ignored("[!a].txt", "a.txt"));
        assert!(!ignored("[abc", "a"));
        assert!(ignored("f*o/*/*", "foo/b/c"));
    }
}

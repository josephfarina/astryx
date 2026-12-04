//! JavaScript regular expressions (through `regress`, the engine Boa uses)
//! with the `String#replace`, `RegExp#exec`, `test` and `String#split`
//! behavior the editor's JS relies on.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    static CACHE: RefCell<HashMap<(String, String), Rc<regress::Regex>>> = RefCell::new(HashMap::new());
}

/// The compiled pattern (the `g` and `y` flags are the caller's to apply).
pub fn re(pattern: &str, flags: &str) -> Rc<regress::Regex> {
    let f: String = flags.chars().filter(|c| *c != 'g' && *c != 'y').collect();
    CACHE.with(|c| {
        let key = (pattern.to_string(), f.clone());
        if let Some(r) = c.borrow().get(&key) {
            return r.clone();
        }
        let r = Rc::new(regress::Regex::with_flags(pattern, f.as_str()).unwrap_or_else(|e| panic!("bad regex {pattern}: {e}")));
        c.borrow_mut().insert(key, r.clone());
        r
    })
}

/// `/pattern/flags.test(s)`.
pub fn test(pattern: &str, flags: &str, s: &str) -> bool {
    re(pattern, flags).find(s).is_some()
}

/// `/pattern/flags.exec(s)`: the groups of the first match (0 is the whole
/// match), or None.
pub fn exec(pattern: &str, flags: &str, s: &str) -> Option<Vec<Option<String>>> {
    let r = re(pattern, flags);
    let m = r.find(s)?;
    Some(m.groups().map(|g| g.map(|rg| s[rg].to_string())).collect())
}

/// The first match's group `i`, or None.
pub fn group(pattern: &str, flags: &str, s: &str, i: usize) -> Option<String> {
    exec(pattern, flags, s).and_then(|g| g.get(i).cloned().flatten())
}

/// `s.matchAll(/pattern/g)`: every match's groups.
pub fn match_all(pattern: &str, flags: &str, s: &str) -> Vec<Vec<Option<String>>> {
    let r = re(pattern, flags);
    r.find_iter(s).map(|m| m.groups().map(|g| g.map(|rg| s[rg].to_string())).collect()).collect()
}

/// `s.replace(/pattern/flags, fn)`: every match with `g`, else the first.
/// The function gets the groups (0 is the whole match) and the match's
/// byte offset.
pub fn replace_with(pattern: &str, flags: &str, s: &str, mut f: impl FnMut(&[Option<&str>], usize) -> String) -> String {
    let r = re(pattern, flags);
    let global = flags.contains('g');
    let mut out = String::new();
    let mut last = 0;
    for m in r.find_iter(s) {
        let range = m.range();
        let groups: Vec<Option<&str>> = m.groups().map(|g| g.map(|rg| &s[rg])).collect();
        out.push_str(&s[last..range.start]);
        out.push_str(&f(&groups, range.start));
        last = range.end;
        if !global {
            break;
        }
    }
    out.push_str(&s[last..]);
    out
}

/// `s.replace(/pattern/flags, fn)` with the groups only.
pub fn replace_fn(pattern: &str, flags: &str, s: &str, mut f: impl FnMut(&[Option<&str>]) -> String) -> String {
    replace_with(pattern, flags, s, |g, _| f(g))
}

/// `s.replace(/pattern/flags, replacement)` with `$1`, `$&` and `$$`.
pub fn replace(pattern: &str, flags: &str, s: &str, replacement: &str) -> String {
    replace_fn(pattern, flags, s, |g| expand(replacement, g))
}

fn expand(rep: &str, g: &[Option<&str>]) -> String {
    let b = rep.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'$' && i + 1 < b.len() {
            let c = b[i + 1];
            if c == b'$' {
                out.push('$');
                i += 2;
                continue;
            }
            if c == b'&' {
                out.push_str(g[0].unwrap_or(""));
                i += 2;
                continue;
            }
            if c.is_ascii_digit() {
                let mut n = (c - b'0') as usize;
                let mut len = 2;
                if i + 2 < b.len() && b[i + 2].is_ascii_digit() {
                    let n2 = n * 10 + (b[i + 2] - b'0') as usize;
                    if n2 < g.len() {
                        n = n2;
                        len = 3;
                    }
                }
                if n > 0 && n < g.len() {
                    out.push_str(g[n].unwrap_or(""));
                    i += len;
                    continue;
                }
            }
        }
        let ch = rep[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// `s.split(/pattern/flags)`, captured groups spliced in as JS does.
pub fn split(pattern: &str, flags: &str, s: &str) -> Vec<String> {
    let r = re(pattern, flags);
    if s.is_empty() {
        return if r.find(s).is_some() { vec![] } else { vec![String::new()] };
    }
    let mut out = Vec::new();
    let (mut p, mut q) = (0usize, 0usize);
    while q < s.len() {
        let Some(m) = r.find_from(s, q).next() else { break };
        let (st, en) = (m.range().start, m.range().end);
        if st >= s.len() {
            break;
        }
        if en == p {
            q = next_char(s, st);
            continue;
        }
        out.push(s[p..st].to_string());
        for g in m.groups().skip(1) {
            out.push(g.map(|rg| s[rg].to_string()).unwrap_or_default());
        }
        p = en;
        q = p;
    }
    out.push(s[p.min(s.len())..].to_string());
    out
}

fn next_char(s: &str, i: usize) -> usize {
    s[i..].chars().next().map(|c| i + c.len_utf8()).unwrap_or(s.len() + 1)
}

/// `s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')`.
pub fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if ".*+?^${}()|[]\\".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// JS `\s`: whitespace and line terminators.
pub fn is_ws(c: char) -> bool {
    crate::cli::format::js_ws(c)
}

/// `String#trim`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_ws)
}

/// The length of a string in UTF-16 code units (`s.length`).
pub fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `s.slice(0, n)` in UTF-16 code units.
pub fn slice16(s: &str, from: usize, to: usize) -> String {
    let u: Vec<u16> = s.encode_utf16().collect();
    let to = to.min(u.len());
    let from = from.min(to);
    String::from_utf16_lossy(&u[from..to])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn splits_as_js() {
        assert_eq!(split(r"\s*,\s*", "", "a, b ,c"), vec!["a", "b", "c"]);
        assert_eq!(split(r"\s+", "", "a b"), vec!["a", "b"]);
        assert_eq!(split(r"(,)", "", "a,b"), vec!["a", ",", "b"]);
        assert_eq!(split(r"\s*", "", "ab"), vec!["a", "b"]);
        assert_eq!(split(r",", "", ""), vec![""]);
    }
}

/// `re.exec(s)` with where it matched: (index, whole match, group 1, group 2).
pub fn exec_at(pattern: &str, flags: &str, s: &str) -> Option<(usize, String, String, String)> {
    let r = re(pattern, flags);
    let m = r.find(s)?;
    let g = |i: usize| m.group(i).map(|x| s[x].to_string()).unwrap_or_default();
    Some((m.start(), s[m.range()].to_string(), g(1), g(2)))
}

/// `s.search(re)`: where the first match starts (a byte index).
pub fn search(pattern: &str, flags: &str, s: &str) -> Option<usize> {
    re(pattern, flags).find(s).map(|m| m.start())
}

/// `[...s.matchAll(re)]` as (byte index, whole match).
pub fn found_all(pattern: &str, flags: &str, s: &str) -> Vec<(usize, String)> {
    re(pattern, flags).find_iter(s).map(|m| (m.start(), s[m.range()].to_string())).collect()
}

//! Port of the reading `_normal.mjs` gives a typed or saved thing and value
//! before any check: `normalizeEntry` and the helpers it reads with.

use super::jsr;
use super::tables;

const CURLY_DOUBLE: [char; 4] = ['\u{201C}', '\u{201D}', '\u{201E}', '\u{201F}'];
const CURLY_SINGLE: [char; 4] = ['\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'];

fn quote_pair(c: char) -> Option<char> {
    Some(match c {
        '\u{300C}' => '\u{300D}',
        '\u{300E}' => '\u{300F}',
        '\u{00AB}' => '\u{00BB}',
        '\u{00BB}' => '\u{00AB}',
        '\u{2039}' => '\u{203A}',
        '\u{203A}' => '\u{2039}',
        '\u{FF02}' => '\u{FF02}',
        '\u{FF07}' => '\u{FF07}',
        '`' => '`',
        _ => return None,
    })
}

/// `normalValueText(v)`.
pub fn normal_value_text(v: &str) -> String {
    let chars: Vec<char> = v.chars().collect();
    let mut out = String::new();
    let mut plain = String::new();
    let flush = |out: &mut String, plain: &mut String| {
        let p = jsr::replace(r"[\u200B-\u200D\u2060\uFEFF]", "g", plain, "");
        let p = jsr::replace(r"[\u00A0\u1680\u2000-\u200A\u202F\u205F\u3000]", "g", &p, " ");
        out.push_str(&p);
        plain.clear();
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != c {
                j += if chars[j] == '\\' { 2 } else { 1 };
            }
            if j < chars.len() {
                flush(&mut out, &mut plain);
                out.extend(&chars[i..=j]);
                i = j + 1;
                continue;
            }
        }
        let kind: Option<&[char; 4]> = if CURLY_DOUBLE.contains(&c) {
            Some(&CURLY_DOUBLE)
        } else if CURLY_SINGLE.contains(&c) {
            Some(&CURLY_SINGLE)
        } else {
            None
        };
        let mut j: isize = -1;
        if let Some(k) = kind {
            for (n, ch) in chars.iter().enumerate().skip(i + 1) {
                if k.contains(ch) {
                    j = n as isize;
                    break;
                }
            }
        } else if let Some(close) = quote_pair(c) {
            j = chars.iter().enumerate().skip(i + 1).find(|(_, ch)| **ch == close).map(|(n, _)| n as isize).unwrap_or(-1);
        }
        if j > i as isize {
            let j = j as usize;
            flush(&mut out, &mut plain);
            let inner: String = chars[i + 1..j].iter().collect();
            let single = kind == Some(&CURLY_SINGLE) || c == '\u{FF07}';
            let mark = if single {
                if inner.contains('\'') {
                    '"'
                } else {
                    '\''
                }
            } else if inner.contains('"') {
                '\''
            } else {
                '"'
            };
            out.push(mark);
            out.push_str(&inner);
            out.push(mark);
            i = j + 1;
            continue;
        }
        plain.push(if kind == Some(&CURLY_DOUBLE) {
            '"'
        } else if kind == Some(&CURLY_SINGLE) {
            '\''
        } else {
            c
        });
        i += 1;
    }
    flush(&mut out, &mut plain);
    out
}

/// `escapesMeant(thing, value)`.
pub fn escapes_meant(thing: &str, value: &str) -> String {
    let mut v = value.to_string();
    if jsr::test("^content$", "i", thing) {
        let v = jsr::replace_fn(r"\\u\{?([0-9a-f]{2,6})\}?", "gi", &v, |g| format!("\\{} ", g[1].unwrap().to_uppercase()));
        let v = jsr::replace_fn(r"\\x([0-9a-f]{4}|[0-9a-f]{2})", "gi", &v, |g| format!("\\{} ", g[1].unwrap().to_uppercase()));
        let v = v.replace("\\n", "\\A ").replace("\\t", "\\9 ").replace("\\r", "\\D ");
        return v;
    }
    v = jsr::replace_fn(r"\b(light-dark|rgba?|hsla?|hwb|lab|lch|oklab|oklch|color|color-mix|calc|min|max|clamp|var)\(", "gi", &v, |g| g[0].unwrap().to_lowercase());
    if jsr::test("font", "i", thing) {
        v = jsr::replace_fn(r"\\(?:u\{?([0-9a-f]{4,6})\}?|x([0-9a-f]{2}))", "gi", &v, |g| {
            let h = g[1].or(g[2]).unwrap();
            let c = u32::from_str_radix(h, 16).ok().and_then(char::from_u32);
            match c {
                Some(c) if jsr::test(r"^[\p{L}\p{N} _-]$", "u", &c.to_string()) => c.to_string(),
                _ => g[0].unwrap().to_string(),
            }
        });
    }
    if !jsr::test(r#"^\s*"(?:[^"\\]|\\.)*"\s*$"#, "", &v) {
        v = jsr::replace(r#"\\([#"' ])"#, "g", &v, "$1");
    } else {
        v = jsr::replace(r"\\([# ])", "g", &v, "$1");
    }
    let t = jsr::trim(&v).to_string();
    if jsr::test(r"^[\[{]", "", &t) {
        let j: serde_json::Value = match crate::js::jsonparse::parse(&t) {
            Ok(j) => j,
            Err(_) => {
                let Some(items) = jsr::exec(r"^\[\s*('(?:[^'\\]|\\.)*'\s*(?:,\s*'(?:[^'\\]|\\.)*'\s*)*),?\s*\]$", "", &t) else { return v };
                let inner = items[1].clone().unwrap_or_default();
                serde_json::Value::Array(jsr::match_all(r"'((?:[^'\\]|\\.)*)'", "g", &inner).into_iter().map(|x| serde_json::Value::String(jsr::replace(r"\\(.)", "g", x[1].as_deref().unwrap_or(""), "$1"))).collect())
            }
        };
        let text = |x: &serde_json::Value| -> Option<String> {
            match x {
                serde_json::Value::String(s) => Some(s.clone()),
                serde_json::Value::Number(n) => Some(crate::json::js_number_to_string(n.as_f64().unwrap_or(0.0))),
                _ => None,
            }
        };
        if let serde_json::Value::Array(a) = &j {
            if !a.is_empty() && a.iter().all(|x| text(x).is_some()) {
                if a.len() == 1 {
                    return text(&a[0]).unwrap();
                }
                if jsr::test("font", "i", thing) {
                    return a
                        .iter()
                        .map(|x| {
                            let s = text(x).unwrap();
                            if jsr::test(r"\s", "", &s) && !jsr::test(r#"^["']"#, "", &s) {
                                format!("\"{s}\"")
                            } else {
                                s
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                }
                return v;
            }
        }
        if let serde_json::Value::Object(m) = &j {
            let inner = if m.contains_key("$value") { m.get("$value") } else if m.contains_key("value") { m.get("value") } else { None };
            if let Some(s) = inner.and_then(|x| text(x)) {
                let unit = m.get("unit").and_then(|u| u.as_str()).unwrap_or("");
                return format!("{s}{unit}");
            }
            if m.len() == 1 {
                let (k, x) = m.iter().next().unwrap();
                if jsr::test(r"^(--)?[a-z][a-z0-9-]*$", "i", k) {
                    if let Some(s) = text(x) {
                        return format!("{k}: {s}");
                    }
                }
            }
        }
    }
    v
}

/// `withoutDebris(v)`.
pub fn without_debris(v: &str) -> String {
    let mut s = jsr::replace(r"\s*,+\s*$", "", &jsr::replace(r"^\s*[=:]\s*", "", v, ""), "");
    struct Scan {
        dq: usize,
        sq: usize,
        open: usize,
        close: usize,
    }
    let scan = |t: &str| {
        let c: Vec<char> = t.chars().collect();
        let mut r = Scan { dq: 0, sq: 0, open: 0, close: 0 };
        let mut q: Option<char> = None;
        let mut i = 0;
        while i < c.len() {
            let ch = c[i];
            if ch == '\\' {
                i += 2;
                continue;
            }
            if let Some(qq) = q {
                if ch == qq {
                    q = None;
                    if ch == '"' {
                        r.dq += 1
                    } else {
                        r.sq += 1
                    }
                }
                i += 1;
                continue;
            }
            if ch == '"' || ch == '\'' {
                q = Some(ch);
                if ch == '"' {
                    r.dq += 1
                } else {
                    r.sq += 1
                }
            } else if ch == '(' {
                r.open += 1
            } else if ch == ')' {
                r.close += 1
            }
            i += 1;
        }
        r
    };
    for mark in ['"', '\''] {
        let sc = scan(&s);
        let n = if mark == '"' { sc.dq } else { sc.sq };
        if n % 2 == 1 {
            if s.ends_with(mark) && !s.ends_with(&format!("\\{mark}")) {
                s.pop();
            } else if s.starts_with(mark) {
                s.remove(0);
            }
        }
    }
    let sc = scan(&s);
    if sc.close > sc.open && s.ends_with(')') {
        s.pop();
    }
    if s == jsr::trim(v) {
        v.to_string()
    } else {
        jsr::trim(&s).to_string()
    }
}

/// `withoutSecondDeclaration(v)`.
pub fn without_second_declaration(v: &str) -> String {
    let mut q: Option<char> = None;
    let mut iter = v.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if let Some(qq) = q {
            if c == '\\' {
                iter.next();
            } else if c == qq {
                q = None;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            q = Some(c);
        } else if c == ';' {
            let rest = &v[i + 1..];
            if jsr::test(r"^\s*[a-z-]+\s*:", "i", rest) && !jsr::test(r"^\s*(?:light|dark)\s*:", "i", rest) {
                return v[..i].to_string();
            }
        }
    }
    v.to_string()
}

/// `trimInsideQuotes(v)`: from each quote, the shortest run to the same
/// quote (an escaped character skipped), its spaces at both ends dropped.
pub fn trim_inside_quotes(v: &str) -> String {
    trim_inside_quotes_scan(v)
}

/// The scan behind trimInsideQuotes: from each quote, the shortest run to
/// the same quote (an escaped character skipped, a quote of the other kind
/// part of the run), its inner spaces at both ends dropped.
fn trim_inside_quotes_scan(v: &str) -> String {
    let c: Vec<char> = v.chars().collect();
    let is_sp = |ch: char| jsr::is_ws(ch) || ch == '\u{00A0}' || ch == '\u{202F}' || ('\u{2000}'..='\u{200A}').contains(&ch) || ch == '\u{3000}';
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let q = c[i];
        if q == '"' || q == '\'' {
            // Find the closing quote: chars other than the quote and
            // backslash, or a backslash pair.
            let mut j = i + 1;
            let mut ok = false;
            while j < c.len() {
                if c[j] == q {
                    ok = true;
                    break;
                }
                if c[j] == '\\' {
                    if j + 1 < c.len() {
                        j += 2;
                        continue;
                    }
                    break;
                }
                j += 1;
            }
            if ok {
                let inner: String = c[i + 1..j].iter().collect();
                let trimmed = inner.trim_matches(is_sp);
                out.push(q);
                out.push_str(trimmed);
                out.push(q);
                i = j + 1;
                continue;
            }
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

/// `MODE_WORDS`.
fn mode_words(w: &str) -> Option<&'static str> {
    match w {
        "day" | "daytime" => Some("light"),
        "night" | "nighttime" => Some("dark"),
        _ => None,
    }
}

/// `modeWord(text)`.
pub fn mode_word(text: &str) -> Option<&'static str> {
    let w = jsr::replace(r"[\s_]+", "g", &jsr::trim(text).to_lowercase(), "-");
    if let Some(m) = jsr::exec(r"^(?:(light|dark)(?:-?only|-?mode)?|mode-?(light|dark))$", "", &w) {
        let g = m[1].clone().or(m[2].clone()).unwrap();
        return Some(if g == "light" { "light" } else { "dark" });
    }
    mode_words(&w)
}

/// A pasted line's scope (`EntryScope`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EntryScope {
    pub on: Option<String>,
    pub only: bool,
    pub when: Option<String>,
    pub state: Option<String>,
    pub mode: Option<String>,
    pub label: Option<String>,
}

fn mode_label(label: &str) -> String {
    jsr::trim(&jsr::replace(r"[\s-]*\b(only|mode)$", "i", jsr::trim(label), "")).to_string()
}

fn label_scope(label: &str) -> EntryScope {
    let word = mode_label(label);
    if mode_word(&word).is_some() || jsr::test(r"\b(only|mode)\s*$", "i", jsr::trim(label)) {
        EntryScope { mode: Some(word), ..Default::default() }
    } else {
        EntryScope { label: Some(word), ..Default::default() }
    }
}

fn printed_scope(text: &str) -> Option<(String, EntryScope)> {
    let m = jsr::exec(r"^(.+?)\s+(?:\(whole theme\)|on ([a-z][a-z0-9-]*)( only)?(?: when (\S+))?(?: :([a-z-]+))?)(?:\s+\[([^\]]+)\])?\s*$", "i", text)?;
    let mut scope = EntryScope::default();
    scope.on = m[2].clone().filter(|s| !s.is_empty());
    scope.only = m[3].as_deref().map(|s| !s.is_empty()).unwrap_or(false);
    scope.when = m[4].clone().filter(|s| !s.is_empty());
    scope.state = m[5].clone().filter(|s| !s.is_empty());
    scope.mode = m[6].as_deref().filter(|s| !s.is_empty()).map(mode_label);
    Some((m[1].clone().unwrap_or_default(), scope))
}

/// `{...a, ...b}` for scopes: b's given fields over a's.
fn merge(a: &EntryScope, b: &EntryScope) -> EntryScope {
    EntryScope {
        on: b.on.clone().or(a.on.clone()),
        only: b.only || a.only,
        when: b.when.clone().or(a.when.clone()),
        state: b.state.clone().or(a.state.clone()),
        mode: b.mode.clone().or(a.mode.clone()),
        label: b.label.clone().or(a.label.clone()),
    }
}

/// What `normalizeEntry` reads.
#[derive(Debug, Clone, Default)]
pub struct Entry {
    pub thing: String,
    pub value: Option<String>,
    pub pasted: bool,
    pub dropped: Option<String>,
    pub scope: Option<EntryScope>,
}

fn blank(v: &Option<String>) -> bool {
    v.as_deref().map(|x| jsr::trim(x).is_empty()).unwrap_or(true)
}

/// `normalizeEntry(thing, value)`.
pub fn normalize_entry(thing: &str, value: Option<&str>) -> Entry {
    let mut t = jsr::trim(&normal_value_text(thing)).to_string();
    let mut v: Option<String> = value.map(normal_value_text);
    let mut pasted = false;
    if blank(&v) && jsr::test(r"^\{[\s\S]*\}$", "", &t) {
        let inner = jsr::slice16(&t, 1, jsr::len16(&t) - 1);
        t = jsr::replace(r",\s*$", "", jsr::trim(&inner), "");
    } else if t.starts_with('{') && v.as_deref().map(|x| jsr::test(r"\}\s*$", "", x)).unwrap_or(false) {
        t = jsr::trim(&t[1..]).to_string();
        v = v.map(|x| jsr::replace(r"\s*\}\s*$", "", &x, ""));
    }
    let whole = if blank(&v) {
        Some(t.clone())
    } else if jsr::test(r"^\[ok\]$", "i", &t) {
        Some(format!("{t} {}", jsr::trim(v.as_deref().unwrap())))
    } else {
        None
    };
    if let Some(whole) = whole {
        let head = jsr::exec(r"^(?:\[ok\]\s*)?[a-z][a-z0-9-]*:\s+(\S+\s*(?:=|\S.*?(?:->|\u2192)).*)$", "i", &whole);
        let status = jsr::exec(r"^\[ok\]\s+(\S.*)$", "i", &whole);
        if head.is_some() || status.is_some() {
            v = None;
        }
        if let Some(h) = head {
            t = jsr::trim(h[1].as_deref().unwrap_or("")).to_string();
            pasted = true;
        } else if let Some(s) = status {
            t = jsr::trim(s[1].as_deref().unwrap_or("")).to_string();
            pasted = true;
        }
    }
    let mut scope: Option<EntryScope> = None;
    let joined = if blank(&v) { t.clone() } else { format!("{t} {}", v.as_deref().unwrap()) };
    let changed = jsr::exec(r"^(\S+?)(?:\s*[(\[]([A-Za-z][^)\]]*)[)\]]\s*:?(?:\s+(\S.*?))?|\s*:?\s+(\S.*?))\s*(?:->|\u2192)\s*(\S.*?)\s*$", "", &joined);
    if let Some(ch) = changed {
        t = ch[1].clone().unwrap_or_default();
        v = ch[5].clone();
        pasted = true;
        if let Some((pv, ps)) = v.as_deref().and_then(printed_scope) {
            v = Some(pv);
            scope = Some(ps);
        }
        if let Some(l) = ch[2].as_deref().filter(|l| !jsr::trim(l).is_empty()) {
            scope = Some(merge(&scope.unwrap_or_default(), &label_scope(l)));
        }
    } else if blank(&v) || jsr::test(r"^\s*[(\[][A-Za-z][^)\]]*[)\]]\s*[:=]", "", v.as_deref().unwrap_or("")) || jsr::test(r"^[^\s:=]+\s*[:=]\s*\S", "", &t) {
        let src = if blank(&v) { t.clone() } else { format!("{t} {}", v.as_deref().unwrap()) };
        if let Some(m) = jsr::exec(r"^(\S+?)(?:\s*[(\[]([A-Za-z][^)\]]*)[)\]])?\s*([:=])\s*(.+?)\s*;?\s*$", "", &src) {
            let m1 = m[1].clone().unwrap_or_default();
            if !jsr::test("^https?$", "i", &m1) {
                t = m1;
                v = m[4].clone();
                pasted = true;
                if let Some(l) = m[2].as_deref().filter(|l| !jsr::trim(l).is_empty()) {
                    scope = Some(label_scope(l));
                }
                if m[3].as_deref() == Some("=") {
                    if let Some((pv, ps)) = v.as_deref().and_then(printed_scope) {
                        v = Some(pv);
                        scope = Some(merge(&ps, &scope.clone().unwrap_or_default()));
                    }
                }
            }
        }
    }
    if jsr::test(r"\s*[:=]+$", "", &t) {
        t = jsr::replace(r"\s*[:=]+$", "", &t, "");
        pasted = true;
    }
    if let Some(q) = jsr::exec(r#"^(["'])(.+)\1$"#, "", &t) {
        t = jsr::trim(q[2].as_deref().unwrap_or("")).to_string();
        pasted = true;
        if let Some(vv) = v.clone() {
            if let Some(jv) = jsr::exec(r#"^\s*("(?:[^"\\]|\\.)*")\s*,?\s*$"#, "", &vv) {
                if let Ok(serde_json::Value::String(s)) = crate::js::jsonparse::parse(jv[1].as_deref().unwrap_or("")) {
                    v = Some(s);
                }
            }
        }
    }
    t = jsr::replace_fn(r"^[-\u2010-\u2015\u2212\uFE58\uFE63\uFF0D]+", "", &t, |g| {
        let run = g[0].unwrap();
        if run.chars().any(|c| c != '-') {
            "--".to_string()
        } else {
            run.to_string()
        }
    });
    if t.starts_with("--") {
        t = format!("--{}", jsr::replace(r"[\u2010-\u2015\u2212\uFE58\uFE63\uFF0D]", "g", &t[2..], "-"));
    }
    if let Some(r) = jsr::exec(r"^var\(\s*(--[a-z0-9-]+)\s*\)$", "i", &t) {
        t = r[1].clone().unwrap_or_default();
    }
    if !t.starts_with('-') {
        let d = jsr::replace(r"[_\s\u2010-\u2015\u2212\uFE58\uFE63\uFF0D]+", "g", &t, "-");
        let d = jsr::replace(r"([a-z0-9])([A-Z])", "g", &d, "$1-$2").to_lowercase();
        if tables::is_dial(&d) {
            t = d;
        }
    }
    if let Some(vv) = v.clone() {
        v = Some(escapes_meant(&t, &vv));
    }
    let mut dropped = None;
    if let Some(vv) = v.clone() {
        let cut = without_second_declaration(&vv);
        if cut != vv {
            let rest = jsr::trim(&jsr::replace(r"^\s*;\s*", "", &vv[cut.len()..], "")).to_string();
            if !rest.is_empty() {
                dropped = Some(rest);
            }
        }
        v = Some(cut);
    }
    if pasted {
        if let Some(vv) = v.clone() {
            v = Some(jsr::replace(r";+\s*$", "", &jsr::replace(r"\s*!\s*important\s*;?\s*$", "i", &vv, ""), ""));
        }
    }
    if let Some(vv) = v.clone() {
        v = Some(without_debris(&vv));
    }
    let font = jsr::test("font", "i", &t);
    if let Some(vv) = v.clone() {
        if font && jsr::test(r#"^"(?:[^"\\]|\\.)*"$"#, "", jsr::trim(&vv)) && vv.contains("\\\"") {
            if let Ok(serde_json::Value::String(s)) = crate::js::jsonparse::parse(jsr::trim(&vv)) {
                v = Some(s);
            }
        }
    }
    if let Some(vv) = v.clone() {
        if font && jsr::test(r#"\\["']"#, "", &vv) {
            v = Some(jsr::replace(r#"\\(["'])"#, "g", &vv, "$1"));
        }
    }
    if let Some(vv) = v.clone() {
        if font {
            v = Some(trim_inside_quotes(&vv));
        }
    }
    Entry { thing: t, value: v, pasted, dropped, scope }
}

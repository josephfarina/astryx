//! Selectors as linkedom matches them (css-select over css-what, in HTML
//! mode): compound selectors with tag, id, class, attribute and pseudo-class
//! parts, joined by the four combinators, in comma lists. A pseudo-class
//! css-select does not know is an error, as it throws one.

use super::dom::{Dom, Kind};

#[derive(Debug, Clone)]
pub enum Part {
    Tag(String),
    Universal,
    Attr { name: String, op: AttrOp, value: String, ignore_case: bool },
    Pseudo { name: String, arg: Option<PseudoArg> },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AttrOp {
    Exists,
    Equals,
    Includes,
    DashMatch,
    Prefix,
    Suffix,
    Substring,
    Not,
}

#[derive(Debug, Clone)]
pub enum PseudoArg {
    Selector(List),
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Comb {
    Descendant,
    Child,
    Adjacent,
    Sibling,
}

/// One selector: compounds, each with the combinator that joins it to the
/// one before (the first's is unused).
pub type Complex = Vec<(Comb, Vec<Part>)>;
pub type List = Vec<Complex>;

/// css-select's pseudo-classes that are selectors of their own.
fn alias(name: &str) -> Option<&'static str> {
    const TEXT_CONTROL: &str = "input:is([type=text i],[type=search i],[type=url i],[type=tel i],[type=email i],[type=password i],[type=date i],[type=month i],[type=week i],[type=time i],[type=datetime-local i],[type=number i])";
    let _ = TEXT_CONTROL;
    Some(match name {
        "any-link" => ":is(a, area, link)[href]",
        "link" => ":any-link:not(:visited)",
        "disabled" => ":is(:is(button, input, select, textarea, optgroup, option)[disabled], optgroup[disabled] > option, fieldset[disabled]:not(fieldset[disabled] legend:first-of-type *))",
        "enabled" => ":is(button, input, select, textarea, optgroup, option, fieldset):not(:disabled)",
        "checked" => ":is(:is(input[type=radio], input[type=checkbox])[checked], :selected)",
        "required" => ":is(input, select, textarea)[required]",
        "optional" => ":is(input, select, textarea):not([required])",
        "read-only" => "[readonly]:is(textarea, input:is([type=text i],[type=search i],[type=url i],[type=tel i],[type=email i],[type=password i],[type=date i],[type=month i],[type=week i],[type=time i],[type=datetime-local i],[type=number i]))",
        "read-write" => ":not([readonly]):is(textarea, input:is([type=text i],[type=search i],[type=url i],[type=tel i],[type=email i],[type=password i],[type=date i],[type=month i],[type=week i],[type=time i],[type=datetime-local i],[type=number i]))",
        "selected" => "option:is([selected], select:not([multiple]):not(:has(> option[selected])) > :first-of-type)",
        "checkbox" => "[type=checkbox]",
        "file" => "[type=file]",
        "password" => "[type=password]",
        "radio" => "[type=radio]",
        "reset" => "[type=reset]",
        "image" => "[type=image]",
        "submit" => "[type=submit]",
        "parent" => ":not(:empty)",
        "header" => ":is(h1, h2, h3, h4, h5, h6)",
        "button" => ":is(button, input[type=button])",
        "input" => ":is(input, textarea, select, button)",
        "text" => "input:is(:not([type!='']), [type=text])",
        _ => return None,
    })
}

const SIMPLE_PSEUDOS: [&str; 10] = ["empty", "first-child", "last-child", "first-of-type", "last-of-type", "only-of-type", "only-child", "root", "scope", "hover"];
const DYNAMIC: [&str; 2] = ["visited", "active"];
const ARG_PSEUDOS: [&str; 7] = ["nth-child", "nth-last-child", "nth-of-type", "nth-last-of-type", "contains", "icontains", "lang"];
const SUB_PSEUDOS: [&str; 6] = ["is", "matches", "where", "not", "has", "any"];

struct P<'a> {
    s: &'a [char],
    i: usize,
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_' || (c as u32) >= 0x80 || c == '\\'
}

impl P<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn ws(&mut self) -> bool {
        let st = self.i;
        while matches!(self.peek(), Some(c) if c.is_whitespace()) {
            self.i += 1;
        }
        self.i > st
    }
    fn ident(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c == '\\' {
                self.i += 1;
                // A hex escape, or the next character as written.
                let mut hex = String::new();
                while hex.len() < 6 && matches!(self.peek(), Some(h) if h.is_ascii_hexdigit()) {
                    hex.push(self.peek().unwrap());
                    self.i += 1;
                }
                if !hex.is_empty() {
                    if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        out.push(ch);
                    }
                    if self.peek() == Some(' ') {
                        self.i += 1;
                    }
                } else if let Some(n) = self.peek() {
                    out.push(n);
                    self.i += 1;
                }
                continue;
            }
            if !is_ident(c) {
                break;
            }
            out.push(c);
            self.i += 1;
        }
        out
    }
    fn quoted(&mut self) -> Result<String, String> {
        let q = self.peek().unwrap();
        self.i += 1;
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return Err("Unmatched quote".into()),
                Some(c) if c == q => {
                    self.i += 1;
                    return Ok(out);
                }
                Some('\\') => {
                    self.i += 1;
                    if let Some(c) = self.peek() {
                        out.push(c);
                        self.i += 1;
                    }
                }
                Some(c) => {
                    out.push(c);
                    self.i += 1;
                }
            }
        }
    }

    fn list(&mut self, nested: bool) -> Result<List, String> {
        let mut out = vec![];
        loop {
            self.ws();
            let complex = self.complex(nested)?;
            if complex.is_empty() {
                return Err("Empty sub-selector".into());
            }
            out.push(complex);
            self.ws();
            match self.peek() {
                Some(',') => {
                    self.i += 1;
                }
                Some(')') if nested => return Ok(out),
                None => return Ok(out),
                Some(c) => return Err(format!("Unmatched selector: {c}")),
            }
        }
    }

    fn complex(&mut self, nested: bool) -> Result<Complex, String> {
        let mut out: Complex = vec![];
        let mut comb = Comb::Descendant;
        loop {
            let had_ws = self.ws();
            match self.peek() {
                None => break,
                Some(',') => break,
                Some(')') if nested => break,
                Some('>') | Some('+') | Some('~') => {
                    comb = match self.peek().unwrap() {
                        '>' => Comb::Child,
                        '+' => Comb::Adjacent,
                        _ => Comb::Sibling,
                    };
                    self.i += 1;
                    // A leading combinator is relative to the scope.
                    if out.is_empty() {
                        out.push((Comb::Descendant, vec![Part::Pseudo { name: "scope".into(), arg: None }]));
                    }
                    continue;
                }
                _ => {}
            }
            let _ = had_ws;
            let compound = self.compound(nested)?;
            if compound.is_empty() {
                return Err(format!("Unmatched selector: {}", self.peek().map(String::from).unwrap_or_default()));
            }
            out.push((comb, compound));
            comb = Comb::Descendant;
        }
        Ok(out)
    }

    fn compound(&mut self, nested: bool) -> Result<Vec<Part>, String> {
        let mut parts = vec![];
        loop {
            match self.peek() {
                Some('*') => {
                    self.i += 1;
                    parts.push(Part::Universal);
                }
                Some('#') => {
                    self.i += 1;
                    let v = self.ident();
                    parts.push(Part::Attr { name: "id".into(), op: AttrOp::Equals, value: v, ignore_case: false });
                }
                Some('.') => {
                    self.i += 1;
                    let v = self.ident();
                    parts.push(Part::Attr { name: "class".into(), op: AttrOp::Includes, value: v, ignore_case: false });
                }
                Some('[') => {
                    self.i += 1;
                    self.ws();
                    let name = self.ident().to_lowercase();
                    self.ws();
                    let op = match self.peek() {
                        Some(']') => AttrOp::Exists,
                        Some('=') => AttrOp::Equals,
                        Some(c) => {
                            let o = match c {
                                '~' => AttrOp::Includes,
                                '|' => AttrOp::DashMatch,
                                '^' => AttrOp::Prefix,
                                '$' => AttrOp::Suffix,
                                '*' => AttrOp::Substring,
                                '!' => AttrOp::Not,
                                _ => return Err(format!("Malformed attribute selector at {}", self.i)),
                            };
                            self.i += 1;
                            if self.peek() != Some('=') {
                                return Err("Expected =".into());
                            }
                            o
                        }
                        None => return Err("Malformed attribute selector".into()),
                    };
                    let mut value = String::new();
                    let mut ignore_case = false;
                    if op != AttrOp::Exists {
                        self.i += 1;
                        self.ws();
                        value = match self.peek() {
                            Some('"') | Some('\'') => self.quoted()?,
                            _ => self.ident(),
                        };
                        self.ws();
                        match self.peek() {
                            Some('i') | Some('I') => {
                                ignore_case = true;
                                self.i += 1;
                                self.ws();
                            }
                            Some('s') | Some('S') => {
                                self.i += 1;
                                self.ws();
                            }
                            _ => {}
                        }
                    }
                    if self.peek() != Some(']') {
                        return Err("Attribute selector didn't terminate".into());
                    }
                    self.i += 1;
                    parts.push(Part::Attr { name, op, value, ignore_case });
                }
                Some(':') => {
                    self.i += 1;
                    if self.peek() == Some(':') {
                        return Err("Pseudo-elements are not supported by css-select".into());
                    }
                    let name = self.ident().to_lowercase();
                    let arg = if self.peek() == Some('(') {
                        self.i += 1;
                        if SUB_PSEUDOS.contains(&name.as_str()) || alias(&name).is_some() {
                            let l = self.list(true)?;
                            if self.peek() != Some(')') {
                                return Err(format!("Missing closing parenthesis in :{name}"));
                            }
                            self.i += 1;
                            Some(PseudoArg::Selector(l))
                        } else {
                            let mut depth = 1;
                            let mut text = String::new();
                            while let Some(c) = self.peek() {
                                self.i += 1;
                                if c == '(' {
                                    depth += 1;
                                } else if c == ')' {
                                    depth -= 1;
                                    if depth == 0 {
                                        break;
                                    }
                                }
                                text.push(c);
                            }
                            if depth != 0 {
                                return Err(format!("Missing closing parenthesis in :{name}"));
                            }
                            Some(PseudoArg::Text(text.trim().to_string()))
                        }
                    } else {
                        None
                    };
                    parts.push(Part::Pseudo { name, arg });
                }
                Some(c) if is_ident(c) && parts.is_empty() => {
                    let t = self.ident().to_lowercase();
                    parts.push(Part::Tag(t));
                }
                _ => break,
            }
            if nested && self.peek() == Some(')') {
                break;
            }
        }
        // Each pseudo-class must be one css-select knows.
        for p in &parts {
            if let Part::Pseudo { name, arg } = p {
                let known = SIMPLE_PSEUDOS.contains(&name.as_str()) || DYNAMIC.contains(&name.as_str()) || ARG_PSEUDOS.contains(&name.as_str()) || SUB_PSEUDOS.contains(&name.as_str()) || alias(name).is_some();
                if !known {
                    return Err(match arg {
                        Some(PseudoArg::Text(t)) => format!("Unknown pseudo-class :{name}({t})"),
                        _ => format!("Unknown pseudo-class :{name}"),
                    });
                }
            }
        }
        Ok(parts)
    }
}

/// Parse a selector list, or css-select's error.
pub fn parse(sel: &str) -> Result<List, String> {
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<String, Result<List, String>>> = std::cell::RefCell::new(std::collections::HashMap::new());
    }
    if let Some(r) = CACHE.with(|c| c.borrow().get(sel).cloned()) {
        return r;
    }
    let chars: Vec<char> = sel.chars().collect();
    let mut p = P { s: &chars, i: 0 };
    let r = p.list(false);
    CACHE.with(|c| c.borrow_mut().insert(sel.to_string(), r.clone()));
    r
}

fn is_el(d: &Dom, id: usize) -> bool {
    matches!(d.nodes[id].kind, Kind::Element { .. })
}

fn local(d: &Dom, id: usize) -> &str {
    match &d.nodes[id].kind {
        Kind::Element { local, .. } => local,
        _ => "",
    }
}

fn siblings(d: &Dom, id: usize) -> Vec<usize> {
    match d.nodes[id].parent {
        Some(p) => d.nodes[p].children.clone(),
        None => vec![id],
    }
}

fn element_parent(d: &Dom, id: usize) -> Option<usize> {
    d.nodes[id].parent.filter(|p| is_el(d, *p))
}

fn text_of(d: &Dom, id: usize) -> String {
    match &d.nodes[id].kind {
        Kind::Text(t) => t.clone(),
        Kind::Element { .. } => d.nodes[id].children.iter().map(|c| text_of(d, *c)).collect(),
        _ => String::new(),
    }
}

/// css-select's attributes whose values compare case-insensitively in HTML.
fn case_insensitive_attr(name: &str) -> bool {
    matches!(
        name,
        "accept" | "accept-charset" | "align" | "alink" | "axis" | "bgcolor" | "charset" | "checked" | "clear" | "codetype" | "color" | "compact" | "declare" | "defer" | "dir" | "direction" | "disabled"
            | "enctype" | "face" | "frame" | "hreflang" | "http-equiv" | "lang" | "language" | "link" | "media" | "method" | "multiple" | "nohref" | "noresize" | "noshade" | "nowrap" | "readonly"
            | "rel" | "rev" | "rules" | "scope" | "scrolling" | "selected" | "shape" | "target" | "text" | "type" | "valign" | "valuetype" | "vlink"
    )
}

/// `an+b` as nth-check reads it: whether position `pos` (0-based) matches.
fn nth(rule: &str, pos: usize) -> bool {
    let r = rule.trim().to_lowercase();
    let (a, b): (i64, i64) = match r.as_str() {
        "even" => (2, 0),
        "odd" => (2, 1),
        _ => {
            let r = r.replace(' ', "");
            match r.find('n') {
                None => (0, r.parse().unwrap_or(i64::MIN)),
                Some(i) => {
                    let a = match &r[..i] {
                        "" | "+" => 1,
                        "-" => -1,
                        x => x.parse().unwrap_or(0),
                    };
                    let b = if i + 1 < r.len() { r[i + 1..].parse().unwrap_or(0) } else { 0 };
                    (a, b)
                }
            }
        }
    };
    let n = pos as i64 + 1;
    if a == 0 {
        return n == b;
    }
    (n - b) % a == 0 && (n - b) / a >= 0
}

fn match_part(d: &Dom, id: usize, part: &Part, scope: Option<usize>) -> bool {
    match part {
        Part::Universal => true,
        Part::Tag(t) => local(d, id).to_lowercase() == *t,
        Part::Attr { name, op, value, ignore_case } => {
            let actual = d.attr(id, name);
            let Some(actual) = actual else { return *op == AttrOp::Not };
            let ci = *ignore_case || case_insensitive_attr(name);
            let (a, v) = if ci { (actual.to_lowercase(), value.to_lowercase()) } else { (actual, value.clone()) };
            match op {
                AttrOp::Exists => true,
                AttrOp::Equals => a == v,
                AttrOp::Not => a != v,
                AttrOp::Includes => !v.is_empty() && !v.contains(char::is_whitespace) && a.split(|c: char| c.is_ascii_whitespace()).any(|t| t == v),
                AttrOp::DashMatch => a == v || a.starts_with(&format!("{v}-")),
                AttrOp::Prefix => !v.is_empty() && a.starts_with(&v),
                AttrOp::Suffix => !v.is_empty() && a.ends_with(&v),
                AttrOp::Substring => !v.is_empty() && a.contains(&v),
            }
        }
        Part::Pseudo { name, arg } => {
            if let Some(a) = alias(name) {
                let list = parse(a).unwrap_or_default();
                return matches_list(d, id, &list, scope);
            }
            let sibs = || siblings(d, id);
            match name.as_str() {
                "empty" => d.nodes[id].children.iter().all(|c| !is_el(d, *c) && text_of(d, *c).chars().all(|ch| matches!(ch, ' ' | '\t' | '\r' | '\n'))),
                "first-child" => sibs().into_iter().find(|s| is_el(d, *s)) == Some(id),
                "last-child" => sibs().into_iter().rev().find(|s| is_el(d, *s)) == Some(id),
                "first-of-type" => sibs().into_iter().find(|s| is_el(d, *s) && local(d, *s) == local(d, id)) == Some(id),
                "last-of-type" => sibs().into_iter().rev().find(|s| is_el(d, *s) && local(d, *s) == local(d, id)) == Some(id),
                "only-of-type" => sibs().into_iter().all(|s| s == id || !is_el(d, s) || local(d, s) != local(d, id)),
                "only-child" => sibs().into_iter().all(|s| s == id || !is_el(d, s)),
                "root" => element_parent(d, id).is_none(),
                "scope" => match scope {
                    Some(s) => s == id,
                    None => element_parent(d, id).is_none(),
                },
                "hover" | "visited" | "active" => false,
                "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
                    let rule = match arg {
                        Some(PseudoArg::Text(t)) => t.clone(),
                        _ => String::new(),
                    };
                    if element_parent(d, id).is_none() && d.nodes[id].parent.is_none() {
                        return false;
                    }
                    let of_type = name.ends_with("of-type");
                    let mut list = sibs();
                    if name.contains("last") {
                        list.reverse();
                    }
                    let mut pos = 0;
                    for s in list {
                        if s == id {
                            break;
                        }
                        if is_el(d, s) && (!of_type || local(d, s) == local(d, id)) {
                            pos += 1;
                        }
                    }
                    nth(&rule, pos)
                }
                "contains" | "icontains" => {
                    let t = match arg {
                        Some(PseudoArg::Text(t)) => t.clone(),
                        _ => String::new(),
                    };
                    let text = text_of(d, id);
                    if name == "icontains" {
                        text.to_lowercase().contains(&t.to_lowercase())
                    } else {
                        text.contains(&t)
                    }
                }
                "lang" => false,
                "is" | "matches" | "where" | "any" => match arg {
                    Some(PseudoArg::Selector(l)) => matches_list(d, id, l, scope),
                    _ => false,
                },
                "not" => match arg {
                    Some(PseudoArg::Selector(l)) => !matches_list(d, id, l, scope),
                    _ => true,
                },
                "has" => match arg {
                    Some(PseudoArg::Selector(l)) => {
                        let mut all = vec![];
                        d.descendants(id, &mut all);
                        // A relative selector (`> x`) is relative to the element.
                        all.iter().any(|x| matches_list(d, *x, l, Some(id)))
                    }
                    _ => false,
                },
                _ => false,
            }
        }
    }
}

fn match_compound(d: &Dom, id: usize, parts: &[Part], scope: Option<usize>) -> bool {
    is_el(d, id) && parts.iter().all(|p| match_part(d, id, p, scope))
}

fn match_complex(d: &Dom, id: usize, c: &[(Comb, Vec<Part>)], scope: Option<usize>) -> bool {
    let Some(((comb, last), rest)) = c.split_last() else { return true };
    if !match_compound(d, id, last, scope) {
        return false;
    }
    if rest.is_empty() {
        return true;
    }
    match comb {
        Comb::Child => element_parent(d, id).is_some_and(|p| match_complex(d, p, rest, scope)),
        Comb::Descendant => {
            let mut cur = element_parent(d, id);
            while let Some(p) = cur {
                if match_complex(d, p, rest, scope) {
                    return true;
                }
                cur = element_parent(d, p);
            }
            false
        }
        Comb::Adjacent | Comb::Sibling => {
            let sibs = siblings(d, id);
            let at = sibs.iter().position(|s| *s == id).unwrap_or(0);
            let before: Vec<usize> = sibs[..at].iter().copied().filter(|s| is_el(d, *s)).collect();
            if *comb == Comb::Adjacent {
                before.last().is_some_and(|p| match_complex(d, *p, rest, scope))
            } else {
                before.iter().any(|p| match_complex(d, *p, rest, scope))
            }
        }
    }
}

pub fn matches_list(d: &Dom, id: usize, list: &List, scope: Option<usize>) -> bool {
    list.iter().any(|c| match_complex(d, id, c, scope))
}

/// The elements below `root` a selector matches, in document order, not
/// looking inside a template (linkedom's querySelectorAll).
pub fn query_all(d: &Dom, root: usize, list: &List, scope: Option<usize>) -> Vec<usize> {
    let mut out = vec![];
    fn walk(d: &Dom, id: usize, list: &List, scope: Option<usize>, out: &mut Vec<usize>) {
        for &c in &d.nodes[id].children {
            if is_el(d, c) {
                if matches_list(d, c, list, scope) {
                    out.push(c);
                }
                if local(d, c) != "template" {
                    walk(d, c, list, scope, out);
                }
            }
        }
    }
    walk(d, root, list, scope, &mut out);
    out
}

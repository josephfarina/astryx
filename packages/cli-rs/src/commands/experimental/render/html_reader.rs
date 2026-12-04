//! Port of `foundation/render/html-reader.mjs`: a small HTML reader for the
//! files a render writes and the files someone sends back, with the
//! tokenizer rules browsers follow for raw text, scripts and foreign
//! (SVG, MathML) content.

use std::collections::HashMap;

pub const VOID: [&str; 15] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "keygen", "link", "meta", "param", "source", "track", "wbr"];
pub const RAW_TEXT: [&str; 8] = ["script", "style", "textarea", "title", "iframe", "xmp", "noembed", "noframes"];

/// Whether a character is JS whitespace (`\s`).
pub fn js_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// `s.replace(/\s+/g, ' ')`.
pub fn collapse_space(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_space = false;
    for c in s.chars() {
        if js_space(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// `s.trim()`.
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(js_space)
}

/// `decode(s)`: the entities a render writes, and numeric references.
pub fn decode(s: &str) -> String {
    let hex = regress::Regex::with_flags("&#x([0-9a-f]+);", "gi").unwrap();
    let dec = regress::Regex::new("&#(\\d+);").unwrap();
    let replace = |re: &regress::Regex, text: &str, radix: u32| -> String {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for m in re.find_iter(text) {
            out.push_str(&text[last..m.start()]);
            let digits = &text[m.group(1).unwrap()];
            match u32::from_str_radix(digits, radix).ok().and_then(char::from_u32) {
                Some(c) => out.push(c),
                None => out.push_str(&text[m.range()]),
            }
            last = m.end();
        }
        out.push_str(&text[last..]);
        out
    };
    let s = replace(&hex, s, 16);
    let s = replace(&dec, &s, 10);
    s.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", "\u{a0}").replace("&amp;", "&")
}

fn space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

/// A tag `readTag` read.
#[derive(Debug, Clone)]
pub struct Tag {
    pub tag: String,
    /// Each attribute: name, raw value, where its name starts and where it ends.
    pub attrs: Vec<(String, String, usize, usize)>,
    pub self_closing: bool,
    pub end: usize,
}

/// `readTag(html, i)`: the tag whose name starts at `i`, or `None` when the
/// file ends inside it.
pub fn read_tag(html: &str, mut i: usize) -> Option<Tag> {
    let b = html.as_bytes();
    let n = b.len();
    let name_start = i;
    while i < n && !space(b[i]) && b[i] != b'/' && b[i] != b'>' {
        i += 1;
    }
    if i >= n {
        return None;
    }
    let tag = html[name_start..i].to_ascii_lowercase();
    let mut attrs = vec![];
    let mut self_closing = false;
    while i < n && b[i] != b'>' {
        if space(b[i]) {
            i += 1;
            continue;
        }
        if b[i] == b'/' {
            self_closing = b.get(i + 1) == Some(&b'>');
            i += 1;
            continue;
        }
        let name_at = i;
        i += 1;
        while i < n && !space(b[i]) && b[i] != b'/' && b[i] != b'>' && b[i] != b'=' {
            i += 1;
        }
        let name = html[name_at..i].to_ascii_lowercase();
        let mut j = i;
        while j < n && space(b[j]) {
            j += 1;
        }
        let mut value = String::new();
        if b.get(j) == Some(&b'=') {
            j += 1;
            while j < n && space(b[j]) {
                j += 1;
            }
            let quote = b.get(j).copied();
            if quote == Some(b'"') || quote == Some(b'\'') {
                let close = html[j + 1..].find(quote.unwrap() as char)? + j + 1;
                value = html[j + 1..close].to_string();
                i = close + 1;
            } else {
                let from = j;
                while j < n && !space(b[j]) && b[j] != b'>' {
                    j += 1;
                }
                value = html[from..j].to_string();
                i = j;
            }
        }
        attrs.push((name, value, name_at, i));
    }
    if i >= n {
        None
    } else {
        Some(Tag { tag, attrs, self_closing, end: i + 1 })
    }
}

fn end_tag_at(html: &str, tag: &str, from: usize) -> usize {
    let re = regress::Regex::with_flags(&format!("</{}(?=[\\t\\n\\f\\r />])", tag), "gi").unwrap();
    re.find_from(html, from).next().map_or(html.len(), |m| m.start())
}

fn script_end(html: &str, from: usize) -> usize {
    let piece = regress::Regex::with_flags("<!--|-->|<\\/?script(?=[\\t\\n\\f\\r />])", "gi").unwrap();
    #[derive(PartialEq)]
    enum S {
        Data,
        Escaped,
        Double,
    }
    let mut state = S::Data;
    for m in piece.find_from(html, from) {
        let found = html[m.range()].to_ascii_lowercase();
        if found == "<!--" {
            if state == S::Data {
                state = S::Escaped;
            }
            let after = &html[(m.start() + 4).min(html.len())..(m.start() + 6).min(html.len())];
            if state == S::Escaped && (after.starts_with('>') || after.starts_with("->")) {
                state = S::Data;
            }
        } else if found == "-->" {
            state = S::Data;
        } else if found == "</script" {
            if state == S::Double {
                state = S::Escaped;
            } else {
                return m.start();
            }
        } else if state == S::Escaped {
            state = S::Double;
        }
    }
    html.len()
}

const MATH_TEXT_POINTS: [&str; 5] = ["mi", "mo", "mn", "ms", "mtext"];
const SVG_HTML_POINTS: [&str; 3] = ["foreignobject", "desc", "title"];
const BREAKOUT: [&str; 46] = [
    "b", "big", "blockquote", "body", "br", "center", "code", "dd", "div", "dl", "dt", "em", "embed", "h1", "h2", "h3", "h4", "h5", "h6", "head", "hr",
    "i", "img", "li", "listing", "menu", "meta", "nobr", "ol", "p", "pre", "ruby", "s", "small", "span", "strong", "strike", "sub", "sup", "table", "tt",
    "u", "ul", "var", "", "",
];
const SPECIAL: [&str; 92] = [
    "address", "applet", "area", "article", "aside", "base", "basefont", "bgsound", "blockquote", "body", "br", "button", "caption", "center", "col",
    "colgroup", "dd", "details", "dir", "div", "dl", "dt", "embed", "fieldset", "figcaption", "figure", "footer", "form", "frame", "frameset", "h1", "h2",
    "h3", "h4", "h5", "h6", "head", "header", "hgroup", "hr", "html", "iframe", "img", "input", "keygen", "li", "link", "listing", "main", "marquee",
    "menu", "meta", "nav", "noembed", "noframes", "noscript", "object", "ol", "p", "param", "plaintext", "pre", "script", "search", "section", "select",
    "source", "style", "summary", "table", "tbody", "td", "template", "textarea", "tfoot", "th", "thead", "title", "tr", "track", "ul", "wbr", "xmp", "",
    "", "", "", "", "", "", "", "",
];

#[derive(Clone)]
struct Open {
    ns: &'static str,
    tag: String,
    html_point: bool,
    text_point: bool,
}

fn breaks_out(tag: &str, attrs: &[(String, String, usize, usize)]) -> bool {
    (!tag.is_empty() && BREAKOUT.contains(&tag)) || (tag == "font" && attrs.iter().any(|(n, ..)| n == "color" || n == "face" || n == "size"))
}

fn foreign_element(ns: &'static str, tag: &str, attrs: &[(String, String, usize, usize)]) -> Open {
    let encoding = attrs.iter().find(|(n, ..)| n == "encoding").map(|(_, v, ..)| v.to_lowercase()).unwrap_or_default();
    let html_point = if ns == "svg" {
        SVG_HTML_POINTS.contains(&tag)
    } else {
        tag == "annotation-xml" && (encoding == "text/html" || encoding == "application/xhtml+xml")
    };
    Open { ns, tag: tag.to_string(), html_point, text_point: ns == "math" && MATH_TEXT_POINTS.contains(&tag) }
}

fn start_is_html(node: Option<&Open>, tag: &str) -> bool {
    match node {
        None => true,
        Some(n) => {
            n.ns == "html"
                || (n.text_point && tag != "mglyph" && tag != "malignmark")
                || (n.ns == "math" && n.tag == "annotation-xml" && tag == "svg")
                || n.html_point
        }
    }
}

fn close_end(open: &mut Vec<Open>, tag: &str) {
    let mut k = open.len() as isize - 1;
    if k >= 0 && open[k as usize].ns != "html" {
        while k >= 0 && open[k as usize].ns != "html" {
            if open[k as usize].tag == tag {
                open.truncate(k as usize);
                return;
            }
            k -= 1;
        }
    }
    while k >= 0 {
        let node = &open[k as usize];
        if node.tag == tag {
            open.truncate(k as usize);
            return;
        }
        let special = if node.ns == "html" { !node.tag.is_empty() && SPECIAL.contains(&node.tag.as_str()) } else { node.html_point || node.text_point };
        if special {
            return;
        }
        k -= 1;
    }
}

/// A token `scanHtml` yields.
#[derive(Debug, Clone)]
pub enum Token {
    Text { start: usize, end: usize },
    Raw { start: usize, end: usize },
    Comment { start: usize, end: usize },
    Cdata { start: usize, end: usize },
    Doctype { start: usize, end: usize },
    Start { tag: String, attrs: Vec<(String, String, usize, usize)>, self_closing: bool, start: usize, end: usize },
    End { tag: String, start: usize, end: usize },
}

impl Token {
    pub fn end(&self) -> usize {
        match self {
            Token::Text { end, .. }
            | Token::Raw { end, .. }
            | Token::Comment { end, .. }
            | Token::Cdata { end, .. }
            | Token::Doctype { end, .. }
            | Token::Start { end, .. }
            | Token::End { end, .. } => *end,
        }
    }
}

fn letter(b: Option<&u8>) -> bool {
    b.map_or(false, |c| c.is_ascii_alphabetic())
}

/// `scanHtml(html)`: every token in order.
pub fn scan_html(html: &str) -> Vec<Token> {
    let b = html.as_bytes();
    let n = b.len();
    let mut out = vec![];
    let mut at = 0usize;
    let mut text = 0usize;
    let mut open: Vec<Open> = vec![];
    let break_out = |open: &mut Vec<Open>| {
        while let Some(node) = open.last() {
            if node.ns == "html" || node.html_point || node.text_point {
                break;
            }
            open.pop();
        }
    };
    while at < n {
        let Some(off) = html[at..].find('<') else { break };
        let lt = at + off;
        let next = b.get(lt + 1).copied();
        let mut as_html = true;
        let token: Option<Token>;
        let doctype = html.len() >= lt + 9 && html[lt..lt + 9].eq_ignore_ascii_case("<!doctype");
        let foreign_now = open.last().map_or(false, |o| o.ns != "html");
        if html[lt..].starts_with("<!--") {
            let close = html[lt + 2..].find("-->").map(|i| i + lt + 2);
            token = Some(Token::Comment { start: lt, end: close.map_or(n, |c| c + 3) });
        } else if foreign_now && html[lt..].starts_with("<![CDATA[") {
            let close = html[(lt + 9).min(n)..].find("]]>").map(|i| i + lt + 9);
            token = Some(Token::Cdata { start: lt, end: close.map_or(n, |c| c + 3) });
        } else if doctype {
            let Some(close) = html[lt..].find('>').map(|i| i + lt) else { break };
            token = Some(Token::Doctype { start: lt, end: close + 1 });
        } else if next == Some(b'?') || next == Some(b'!') || (next == Some(b'/') && !letter(b.get(lt + 2)) && lt + 2 < n) {
            let close = html[(lt + 2).min(n)..].find('>').map(|i| i + lt + 2);
            token = Some(Token::Comment { start: lt, end: close.map_or(n, |c| c + 1) });
        } else if letter(next.as_ref()) || (next == Some(b'/') && letter(b.get(lt + 2))) {
            let closing = next == Some(b'/');
            let Some(read) = read_tag(html, lt + if closing { 2 } else { 1 }) else { break };
            if closing {
                if foreign_now && (read.tag == "p" || read.tag == "br") {
                    break_out(&mut open);
                } else {
                    close_end(&mut open, &read.tag);
                }
                token = Some(Token::End { tag: read.tag, start: lt, end: read.end });
            } else {
                as_html = start_is_html(open.last(), &read.tag);
                if !as_html && breaks_out(&read.tag, &read.attrs) {
                    break_out(&mut open);
                    as_html = true;
                }
                let self_closing = read.self_closing && (!as_html || read.tag == "svg" || read.tag == "math");
                token = Some(Token::Start { tag: read.tag, attrs: read.attrs, self_closing, start: lt, end: read.end });
            }
        } else {
            token = None;
        }
        let Some(token) = token else {
            at = lt + 1;
            continue;
        };
        if lt > text {
            out.push(Token::Text { start: text, end: lt });
        }
        let end = token.end();
        out.push(token.clone());
        at = end;
        text = end;
        let Token::Start { tag, attrs, self_closing, .. } = token else { continue };
        if !as_html || tag == "svg" || tag == "math" {
            let ns: &'static str = if as_html {
                if tag == "svg" {
                    "svg"
                } else {
                    "math"
                }
            } else if open.last().map_or(false, |o| o.ns == "math") {
                "math"
            } else {
                "svg"
            };
            if !self_closing {
                open.push(foreign_element(ns, &tag, &attrs));
            }
            continue;
        }
        if !open.is_empty() && !VOID.contains(&tag.as_str()) {
            open.push(Open { ns: "html", tag: tag.clone(), html_point: false, text_point: false });
        }
        if tag == "plaintext" {
            if at < n {
                out.push(Token::Raw { start: at, end: n });
            }
            return out;
        }
        if RAW_TEXT.contains(&tag.as_str()) {
            let stop = if tag == "script" { script_end(html, at) } else { end_tag_at(html, &tag, at) };
            out.push(Token::Raw { start: at, end: stop });
            at = stop;
            text = stop;
        }
    }
    if n > text {
        out.push(Token::Text { start: text, end: n });
    }
    out
}

/// A node `parseHtml` builds.
#[derive(Debug, Clone)]
pub enum Node {
    Text(String),
    El(El),
}

#[derive(Debug, Clone)]
pub struct El {
    pub tag: String,
    pub attrs: HashMap<String, String>,
    pub attr_order: Vec<String>,
    pub children: Vec<Node>,
}

/// `parseHtml(html)`.
pub fn parse_html(html: &str) -> El {
    let mut stack: Vec<El> = vec![El { tag: "#root".into(), attrs: HashMap::new(), attr_order: vec![], children: vec![] }];
    fn close_to(stack: &mut Vec<El>, len: usize) {
        while stack.len() > len {
            let el = stack.pop().unwrap();
            stack.last_mut().unwrap().children.push(Node::El(el));
        }
    }
    for token in scan_html(html) {
        match token {
            Token::Text { start, end } => stack.last_mut().unwrap().children.push(Node::Text(decode(&html[start..end]))),
            Token::Raw { start, end } => stack.last_mut().unwrap().children.push(Node::Text(html[start..end].to_string())),
            Token::Cdata { start, end } => {
                let closed = end >= 3 && html[..end].ends_with("]]>") && end - 3 >= start + 9;
                let stop = if closed { end - 3 } else { end };
                stack.last_mut().unwrap().children.push(Node::Text(html[(start + 9).min(stop)..stop].to_string()));
            }
            Token::End { tag, .. } => {
                if let Some(at) = stack.iter().rposition(|e| e.tag == tag) {
                    if at > 0 {
                        close_to(&mut stack, at);
                    }
                }
            }
            Token::Start { tag, attrs, self_closing, .. } => {
                let mut map = HashMap::new();
                let mut order = vec![];
                for (name, value, ..) in attrs {
                    if !map.contains_key(&name) {
                        order.push(name.clone());
                    }
                    map.insert(name, decode(&value));
                }
                let el = El { tag: tag.clone(), attrs: map, attr_order: order, children: vec![] };
                if !self_closing && (RAW_TEXT.contains(&tag.as_str()) || !VOID.contains(&tag.as_str())) {
                    stack.push(el);
                } else {
                    stack.last_mut().unwrap().children.push(Node::El(el));
                }
            }
            Token::Comment { .. } | Token::Doctype { .. } => {}
        }
    }
    close_to(&mut stack, 1);
    stack.pop().unwrap()
}

/// `isAstryxMarkup(html)`.
pub fn is_astryx_markup(html: &str) -> bool {
    regress::Regex::new(r#"\sclass="(?:[^"]*\s)?astryx-[a-z0-9]"#).unwrap().find(html).is_some()
}

/// `textRuns(markup)` (markup-edits.mjs): the text of the markup, one run
/// per text node, as a reader sees it.
pub fn text_runs(markup: &str) -> Vec<String> {
    fn walk(node: &Node, raw: bool, runs: &mut Vec<String>) {
        match node {
            Node::Text(t) => {
                let decoded;
                let text = if raw {
                    decoded = decode(t);
                    &decoded
                } else {
                    t
                };
                let collapsed = collapse_space(text);
                let trimmed = js_trim(&collapsed);
                if !trimmed.is_empty() {
                    runs.push(trimmed.to_string());
                }
            }
            Node::El(el) => {
                if el.tag == "script" || el.tag == "style" {
                    return;
                }
                for child in &el.children {
                    walk(child, el.tag == "textarea" || el.tag == "title", runs);
                }
            }
        }
    }
    let mut runs = vec![];
    walk(&Node::El(parse_html(markup)), false, &mut runs);
    runs
}

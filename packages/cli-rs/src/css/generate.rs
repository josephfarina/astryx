//! css-tree's generator (`lib/generator`, each node's `generate`, the
//! `safe` whitespace rules of `token-before.js`).

use super::parser::{Node, NodeKind};
use super::tokenizer::{self as t};
use std::collections::HashSet;
use std::sync::OnceLock;

/// A pair half: a token type, or a delim's character.
#[derive(Clone, Copy)]
enum K {
    T(u8),
    C(char),
}

fn code_of(k: K) -> u32 {
    match k {
        K::T(ty) => (ty as u32) << 1,
        K::C(c) => ((c as u32).min(0x80) << 6) << 1,
    }
}

/// `code(type, value)`: a delim by its first character.
fn code(ty: u8, value: &[u16]) -> u32 {
    if ty == t::DELIM {
        let c = value.first().map(|&c| c as u32).unwrap_or(0);
        return (c.min(0x80) << 6) << 1;
    }
    (ty as u32) << 1
}

fn safe_pairs() -> &'static HashSet<u32> {
    static SET: OnceLock<HashSet<u32>> = OnceLock::new();
    SET.get_or_init(|| {
        use K::*;
        let fun = T(t::FUNCTION);
        let id = T(t::IDENT);
        let url = T(t::URL);
        let bad = T(t::BAD_URL);
        let num = T(t::NUMBER);
        let pct = T(t::PERCENTAGE);
        let dim = T(t::DIMENSION);
        let cdc = T(t::CDC);
        let hash = T(t::HASH);
        let at = T(t::AT_KEYWORD);
        let rp = T(t::RIGHT_PARENTHESIS);
        let mut pairs: Vec<(K, K)> = Vec::new();
        let common = [id, fun, url, bad, C('-'), num, pct, dim, cdc];
        for n in common.iter().chain([T(t::LEFT_PARENTHESIS)].iter()) {
            pairs.push((id, *n));
        }
        for prev in [at, hash, dim, C('#'), C('-')] {
            for n in common {
                pairs.push((prev, n));
            }
        }
        for n in [id, fun, url, bad, num, pct, dim, C('%'), cdc] {
            pairs.push((num, n));
        }
        for n in [id, fun, url, bad, C('-'), cdc] {
            pairs.push((C('@'), n));
        }
        for n in [num, pct, dim] {
            pairs.push((C('.'), n));
            pairs.push((C('+'), n));
        }
        pairs.push((C('/'), C('*')));
        // safe
        pairs.extend([
            (id, hash),
            (dim, hash),
            (hash, hash),
            (at, T(t::LEFT_PARENTHESIS)),
            (at, T(t::STRING)),
            (at, T(t::COLON)),
            (pct, pct),
            (pct, dim),
            (pct, fun),
            (pct, C('-')),
            (rp, id),
            (rp, fun),
            (rp, pct),
            (rp, dim),
            (rp, hash),
            (rp, C('-')),
        ]);
        pairs.into_iter().map(|(a, b)| (code_of(a) << 16) | code_of(b)).collect()
    })
}

/// One token the generator writes, with the node that wrote it (none for
/// the whitespace it adds itself): `prepareTokens`'s `astToTokens`.
#[derive(Clone, Debug)]
pub struct GenToken<'a> {
    pub ty: u8,
    pub value: String,
    pub node: Option<&'a Node>,
}

struct Gen<'a> {
    out: Vec<u16>,
    prev: u32,
    tokens: Option<Vec<GenToken<'a>>>,
    current: Option<&'a Node>,
}

/// A node css-tree cannot generate (a Ratio without its right term, whose
/// generator passes a number as a node).
#[derive(Debug)]
pub struct GenError(pub String);

/// `cssTree.generate(node)`.
pub fn generate(node: &Node) -> Result<String, GenError> {
    let mut g = Gen { out: Vec::new(), prev: 0, tokens: None, current: None };
    g.node(node)?;
    Ok(String::from_utf16_lossy(&g.out))
}

/// `syntax.generate(node, astToTokens)`: the tokens `generate` writes, each
/// with the innermost node being generated when it is written.
pub fn generate_tokens(node: &Node) -> Result<Vec<GenToken<'_>>, GenError> {
    let mut g = Gen { out: Vec::new(), prev: 0, tokens: Some(Vec::new()), current: None };
    g.node(node)?;
    Ok(g.tokens.unwrap_or_default())
}

impl<'a> Gen<'a> {
    fn token_before(&mut self, ty: u8, value: &[u16]) -> u32 {
        let next = code(ty, value);
        let c = value.first().map(|&c| c as u32).unwrap_or(0);
        let set = safe_pairs();
        let ws = if (c == 0x2D && ty != t::IDENT && ty != t::FUNCTION && ty != t::CDC) || c == 0x2B {
            set.contains(&(((self.prev & 0xFFFE) << 16) | (c << 7)))
        } else {
            set.contains(&(((self.prev & 0xFFFE) << 16) | next))
        };
        next | ws as u32
    }

    fn emit(&mut self, value: &[u16], ty: u8, auto: bool) {
        match &mut self.tokens {
            Some(list) => list.push(GenToken {
                ty,
                value: String::from_utf16_lossy(value),
                node: if auto { None } else { self.current },
            }),
            None => self.out.extend_from_slice(value),
        }
    }

    fn raw_token(&mut self, ty: u8, value: &[u16], suppress: bool) {
        self.prev = self.token_before(ty, value);
        if !suppress && self.prev & 1 == 1 {
            self.emit(&[0x20], t::WHITE_SPACE, true);
        }
        self.emit(value, ty, false);
        if ty == t::DELIM && value.first() == Some(&0x5C) {
            self.emit(&[0x0A], t::WHITE_SPACE, true);
        }
    }

    fn token(&mut self, ty: u8, value: &str) {
        let v: Vec<u16> = value.encode_utf16().collect();
        self.raw_token(ty, &v, false);
    }

    fn tokenize(&mut self, raw: &str) {
        let s: Vec<u16> = raw.encode_utf16().collect();
        let mut toks: Vec<(u8, usize, usize)> = Vec::new();
        t::tokenize(&s, |ty, a, b| toks.push((ty, a, b)));
        for (ty, a, b) in toks {
            self.raw_token(ty, &s[a..b], a != 0);
        }
    }

    fn list(&mut self, children: &'a [Node], comma: bool) -> Result<(), GenError> {
        for (i, c) in children.iter().enumerate() {
            if comma && i > 0 {
                self.token(t::COMMA, ",");
            }
            self.node(c)?;
        }
        Ok(())
    }

    fn node(&mut self, node: &'a Node) -> Result<(), GenError> {
        let outer = self.current.replace(node);
        let done = self.node_kind(node);
        self.current = outer;
        done
    }

    fn node_kind(&mut self, node: &'a Node) -> Result<(), GenError> {
        match &node.kind {
            NodeKind::Value(c) => self.list(c, false)?,
            NodeKind::WhiteSpace(v) => self.token(t::WHITE_SPACE, v),
            NodeKind::StyleSheet(c) | NodeKind::AtrulePrelude(c) | NodeKind::Selector(c) => self.list(c, false)?,
            NodeKind::Comment(v) => self.token(t::COMMENT, &format!("/*{v}*/")),
            NodeKind::Cdo => self.token(t::CDO, "<!--"),
            NodeKind::Cdc => self.token(t::CDC, "-->"),
            NodeKind::Atrule { name, prelude, block } => {
                self.token(t::AT_KEYWORD, &format!("@{name}"));
                if let Some(p) = prelude {
                    self.node(p)?;
                }
                match block {
                    Some(b) => self.node(b)?,
                    None => self.token(t::SEMICOLON, ";"),
                }
            }
            NodeKind::Rule { prelude, block } => {
                self.node(prelude)?;
                self.node(block)?;
            }
            NodeKind::SelectorList(c) | NodeKind::MediaQueryList(c) | NodeKind::LayerList(c) => self.list(c, true)?,
            NodeKind::Block(c) => {
                self.token(t::LEFT_CURLY_BRACKET, "{");
                for (i, n) in c.iter().enumerate() {
                    if i > 0 && matches!(c[i - 1].kind, NodeKind::Declaration { .. }) {
                        self.token(t::SEMICOLON, ";");
                    }
                    self.node(n)?;
                }
                self.token(t::RIGHT_CURLY_BRACKET, "}");
            }
            NodeKind::Declaration { important, property, value } => {
                self.token(t::IDENT, property);
                self.token(t::COLON, ":");
                self.node(value)?;
                if let Some(i) = important {
                    self.token(t::DELIM, "!");
                    self.token(t::IDENT, i);
                }
            }
            NodeKind::Raw(v) | NodeKind::TypeSelector(v) | NodeKind::Combinator(v) | NodeKind::Operator(v) | NodeKind::Layer(v) | NodeKind::UnicodeRange(v) => self.tokenize(v),
            NodeKind::IdSelector(n) => self.token(t::DELIM, &format!("#{n}")),
            NodeKind::ClassSelector(n) => {
                self.token(t::DELIM, ".");
                self.token(t::IDENT, n);
            }
            NodeKind::AttributeSelector { name, matcher, value, flags } => {
                self.token(t::DELIM, "[");
                self.token(t::IDENT, name);
                if let Some(m) = matcher {
                    self.tokenize(m);
                    if let Some(v) = value {
                        self.node(v)?;
                    }
                }
                if let Some(f) = flags {
                    self.token(t::IDENT, f);
                }
                self.token(t::DELIM, "]");
            }
            NodeKind::PseudoClassSelector { name, children } | NodeKind::PseudoElementSelector { name, children } => {
                self.token(t::COLON, ":");
                if matches!(node.kind, NodeKind::PseudoElementSelector { .. }) {
                    self.token(t::COLON, ":");
                }
                match children {
                    None => self.token(t::IDENT, name),
                    Some(c) => {
                        self.token(t::FUNCTION, &format!("{name}("));
                        self.list(c, false)?;
                        self.token(t::RIGHT_PARENTHESIS, ")");
                    }
                }
            }
            NodeKind::NestingSelector => self.token(t::DELIM, "&"),
            NodeKind::Percentage(v) => self.token(t::PERCENTAGE, &format!("{v}%")),
            NodeKind::Nth { nth, selector } => {
                self.node(nth)?;
                if let Some(s) = selector {
                    self.token(t::IDENT, "of");
                    self.node(s)?;
                }
            }
            NodeKind::AnPlusB { a, b } => match a.as_deref().filter(|a| !a.is_empty()) {
                Some(a) => {
                    let a = match a {
                        "+1" | "1" => "n".to_string(),
                        "-1" => "-n".to_string(),
                        _ => format!("{a}n"),
                    };
                    match b.as_deref().filter(|b| !b.is_empty()) {
                        Some(b) => {
                            let b = if b.starts_with('-') || b.starts_with('+') { b.to_string() } else { format!("+{b}") };
                            self.tokenize(&(a + &b));
                        }
                        None => self.tokenize(&a),
                    }
                }
                None => self.tokenize(b.as_deref().unwrap_or("")),
            },
            NodeKind::Identifier(n) => self.token(t::IDENT, n),
            NodeKind::Str(v) => self.token(t::STRING, &encode_string(v)),
            NodeKind::MediaQuery { modifier, media_type, condition } => {
                if let Some(m) = media_type.as_deref().filter(|m| !m.is_empty()) {
                    if let Some(md) = modifier.as_deref().filter(|m| !m.is_empty()) {
                        self.token(t::IDENT, md);
                    }
                    self.token(t::IDENT, m);
                    if let Some(c) = condition {
                        self.token(t::IDENT, "and");
                        self.node(c)?;
                    }
                } else if let Some(c) = condition {
                    self.node(c)?;
                }
            }
            NodeKind::Condition { children, .. } => {
                for c in children {
                    if matches!(c.kind, NodeKind::Condition { .. }) {
                        self.token(t::LEFT_PARENTHESIS, "(");
                        self.node(c)?;
                        self.token(t::RIGHT_PARENTHESIS, ")");
                    } else {
                        self.node(c)?;
                    }
                }
            }
            NodeKind::Feature { name, value } => {
                self.token(t::LEFT_PARENTHESIS, "(");
                self.token(t::IDENT, name);
                if let Some(v) = value {
                    self.token(t::COLON, ":");
                    self.node(v)?;
                }
                self.token(t::RIGHT_PARENTHESIS, ")");
            }
            NodeKind::FeatureRange { left, left_comparison, middle, right_comparison, right } => {
                self.token(t::LEFT_PARENTHESIS, "(");
                self.node(left)?;
                self.tokenize(left_comparison);
                self.node(middle)?;
                if let Some(r) = right {
                    self.tokenize(right_comparison.as_deref().unwrap_or(""));
                    self.node(r)?;
                }
                self.token(t::RIGHT_PARENTHESIS, ")");
            }
            NodeKind::FeatureFunction { feature, value } => {
                self.token(t::FUNCTION, &format!("{feature}("));
                self.node(value)?;
                self.token(t::RIGHT_PARENTHESIS, ")");
            }
            NodeKind::GeneralEnclosed { function, children } => {
                match function {
                    Some(f) => self.token(t::FUNCTION, &format!("{f}(")),
                    None => self.token(t::LEFT_PARENTHESIS, "("),
                }
                self.list(children, false)?;
                self.token(t::RIGHT_PARENTHESIS, ")");
            }
            NodeKind::SupportsDeclaration(d) => {
                self.token(t::LEFT_PARENTHESIS, "(");
                self.node(d)?;
                self.token(t::RIGHT_PARENTHESIS, ")");
            }
            NodeKind::Scope { root, limit } => {
                if let Some(r) = root {
                    self.token(t::LEFT_PARENTHESIS, "(");
                    self.node(r)?;
                    self.token(t::RIGHT_PARENTHESIS, ")");
                }
                if let Some(l) = limit {
                    self.token(t::IDENT, "to");
                    self.token(t::LEFT_PARENTHESIS, "(");
                    self.node(l)?;
                    self.token(t::RIGHT_PARENTHESIS, ")");
                }
            }
            NodeKind::Function { name, children } => {
                self.token(t::FUNCTION, &format!("{name}("));
                self.list(children, false)?;
                self.token(t::RIGHT_PARENTHESIS, ")");
            }
            NodeKind::Parentheses(c) => {
                self.token(t::LEFT_PARENTHESIS, "(");
                self.list(c, false)?;
                self.token(t::RIGHT_PARENTHESIS, ")");
            }
            NodeKind::Brackets(c) => {
                self.token(t::DELIM, "[");
                self.list(c, false)?;
                self.token(t::DELIM, "]");
            }
            NodeKind::Hash(v) => self.token(t::HASH, &format!("#{v}")),
            NodeKind::Dimension { value, unit } => self.token(t::DIMENSION, &format!("{value}{unit}")),
            NodeKind::Number(v) => self.token(t::NUMBER, v),
            NodeKind::Url(v) => self.token(t::URL, &encode_url(v)),
            NodeKind::Ratio { left, right } => {
                self.node(left)?;
                self.token(t::DELIM, "/");
                match right {
                    Some(r) => self.node(r)?,
                    None => return Err(GenError("Unknown node type: undefined".into())),
                }
            }
        }
        Ok(())
    }
}

fn hex(code: u32) -> String {
    format!("{code:x}")
}

/// `utils/string.js` `encode(str)`, in double quotes.
pub fn encode_string(s: &str) -> String {
    let mut out = String::from("\"");
    let mut ws_before_hex = false;
    let units: Vec<u16> = s.encode_utf16().collect();
    let mut i = 0;
    while i < units.len() {
        let code = units[i] as u32;
        if code == 0 {
            out.push('\u{FFFD}');
            i += 1;
            continue;
        }
        if code <= 0x1F || code == 0x7F {
            out.push('\\');
            out.push_str(&hex(code));
            ws_before_hex = true;
            i += 1;
            continue;
        }
        if code == 0x22 || code == 0x5C {
            out.push('\\');
            out.push(code as u8 as char);
            ws_before_hex = false;
        } else {
            if ws_before_hex && (t::is_hex_digit(code) || t::is_white_space(code)) {
                out.push(' ');
            }
            push_unit(&mut out, &units, &mut i);
            ws_before_hex = false;
            continue;
        }
        i += 1;
    }
    out.push('"');
    out
}

/// Push the character at `units[*i]` (a whole surrogate pair) and step past it.
fn push_unit(out: &mut String, units: &[u16], i: &mut usize) {
    let c = units[*i];
    if (0xD800..0xDC00).contains(&c) && *i + 1 < units.len() && (0xDC00..0xE000).contains(&units[*i + 1]) {
        out.push_str(&String::from_utf16_lossy(&units[*i..*i + 2]));
        *i += 2;
    } else {
        out.push_str(&String::from_utf16_lossy(&units[*i..*i + 1]));
        *i += 1;
    }
}

/// `utils/url.js` `encode(str)`.
pub fn encode_url(s: &str) -> String {
    let mut out = String::from("url(");
    let mut ws_before_hex = false;
    let units: Vec<u16> = s.encode_utf16().collect();
    let mut i = 0;
    while i < units.len() {
        let code = units[i] as u32;
        if code == 0 {
            out.push('\u{FFFD}');
            i += 1;
            continue;
        }
        if code <= 0x1F || code == 0x7F {
            out.push('\\');
            out.push_str(&hex(code));
            ws_before_hex = true;
            i += 1;
            continue;
        }
        if matches!(code, 0x20 | 0x5C | 0x22 | 0x27 | 0x28 | 0x29) {
            out.push('\\');
            out.push(code as u8 as char);
            ws_before_hex = false;
            i += 1;
        } else {
            if ws_before_hex && t::is_hex_digit(code) {
                out.push(' ');
            }
            push_unit(&mut out, &units, &mut i);
            ws_before_hex = false;
        }
    }
    out.push(')');
    out
}

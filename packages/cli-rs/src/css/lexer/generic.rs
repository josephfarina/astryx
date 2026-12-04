//! css-tree's generic types (`lib/lexer/generic.js`, `generic-an-plus-b.js`,
//! `generic-urange.js`): the types the lexer matches with code rather than
//! with a grammar (`<number>`, `<length>`, `<custom-ident>`, …). Each one
//! takes the token at the cursor and a look at the tokens after it, and
//! answers how many tokens it takes (0 for no match).

use super::matcher::{Thrown, Token};
use crate::css::syntax::{Bound, Range};
use crate::css::tokenizer::{self as t, consume_number, is_digit, is_hex_digit, is_identifier_start};

pub const CSS_WIDE_KEYWORDS: [&str; 5] = ["initial", "inherit", "unset", "revert", "revert-layer"];

const CALC: [&str; 3] = ["calc(", "-moz-calc(", "-webkit-calc("];
const COMPARISON: [&str; 3] = ["min(", "max(", "clamp("];
const STEPPED: [&str; 3] = ["round(", "mod(", "rem("];
const TRIG_NUMBER: [&str; 3] = ["sin(", "cos(", "tan("];
const TRIG_ANGLE: [&str; 4] = ["asin(", "acos(", "atan(", "atan2("];
const OTHER_NUMBER: [&str; 5] = ["pow(", "sqrt(", "log(", "exp(", "sign("];
const EXP: [&str; 1] = ["hypot("];
const SIGN: [&str; 1] = ["abs("];

/// Which math functions a numeric type takes in its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MathNames {
    Number,
    Percentage,
    Dimension,
}

impl MathNames {
    fn names(self) -> Vec<&'static str> {
        let groups: Vec<&[&str]> = match self {
            MathNames::Number => vec![&CALC, &COMPARISON, &STEPPED, &TRIG_NUMBER, &OTHER_NUMBER, &EXP, &SIGN],
            MathNames::Percentage => vec![&CALC, &COMPARISON, &STEPPED, &EXP, &SIGN],
            MathNames::Dimension => vec![&CALC, &COMPARISON, &STEPPED, &TRIG_ANGLE, &EXP, &SIGN],
        };
        groups.into_iter().flatten().copied().collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Base {
    TokenType(u8),
    Percentage,
    /// `zero(next)`: a literal 0, or what `next` takes.
    Zero(Option<Box<Base>>),
    Number,
    Integer,
    CustomIdent,
    DashedIdent,
    CustomPropertyName,
    HexColor,
    IdSelector,
    AnPlusB,
    Urange,
    DeclarationValue,
    AnyValue,
    /// A dimension, of these units (any unit when None).
    Dimension(Option<Vec<String>>),
    AttrUnit(Vec<String>),
}

/// A generic type: its check, wrapped by `math()` when math functions may
/// stand for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Generic {
    pub math: Option<MathNames>,
    pub base: Base,
}

pub type Next<'n, 'a> = &'n dyn Fn(usize) -> Option<&'n Token<'a>>;

fn cc(v: &[u16], i: usize) -> u32 {
    v.get(i).map_or(0, |&c| c as u32)
}

fn eq_str(actual: &[u16], expected: &str) -> bool {
    t::cmp_str(actual, 0, actual.len(), expected)
}

fn is_postfix_ie_hack(v: &[u16], offset: usize) -> bool {
    if offset + 2 != v.len() {
        return false;
    }
    cc(v, offset) == 0x5C && is_digit(cc(v, offset + 1))
}

/// `Number(text)` for the text of a CSS number: NaN when it is none.
pub fn js_number(text: &str) -> f64 {
    let s = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}');
    if s.is_empty() {
        return 0.0;
    }
    match s {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    let bytes = s.as_bytes();
    if bytes.len() > 2 && bytes[0] == b'0' && matches!(bytes[1], b'x' | b'X' | b'o' | b'O' | b'b' | b'B') {
        let radix = match bytes[1] {
            b'x' | b'X' => 16,
            b'o' | b'O' => 8,
            _ => 2,
        };
        return u64::from_str_radix(&s[2..], radix).map_or(f64::NAN, |n| n as f64);
    }
    if !s.chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E')) {
        return f64::NAN;
    }
    s.parse::<f64>().unwrap_or(f64::NAN)
}

fn out_of_range(opts: Option<&Range>, value: &[u16], num_end: Option<usize>) -> bool {
    let Some(range) = opts else { return false };
    let text = match num_end {
        Some(end) if end != value.len() => String::from_utf16_lossy(&value[..end.min(value.len())]),
        _ => String::from_utf16_lossy(value),
    };
    let num = js_number(&text);
    if num.is_nan() {
        return true;
    }
    if let Some(Bound::Number(min)) = &range.min {
        if num < *min {
            return true;
        }
    }
    if let Some(Bound::Number(max)) = &range.max {
        if num > *max {
            return true;
        }
    }
    false
}

fn balance_pair(ty: u8) -> u8 {
    match ty {
        t::FUNCTION | t::LEFT_PARENTHESIS => t::RIGHT_PARENTHESIS,
        t::LEFT_SQUARE_BRACKET => t::RIGHT_SQUARE_BRACKET,
        t::LEFT_CURLY_BRACKET => t::RIGHT_CURLY_BRACKET,
        _ => 0,
    }
}

/// The balanced run of tokens a function token opens, and how many there are.
fn consume_function<'n, 'a>(first: &'n Token<'a>, next: Next<'n, 'a>) -> usize {
    let mut close: u8 = 0;
    let mut stash: Vec<u8> = Vec::new();
    let mut length = 0;
    let mut token = Some(first);
    while let Some(tok) = token {
        match tok.ty {
            t::RIGHT_CURLY_BRACKET | t::RIGHT_PARENTHESIS | t::RIGHT_SQUARE_BRACKET => {
                if tok.ty != close {
                    break;
                }
                close = stash.pop().unwrap_or(0);
                if stash.is_empty() {
                    length += 1;
                    break;
                }
            }
            t::FUNCTION | t::LEFT_PARENTHESIS | t::LEFT_SQUARE_BRACKET | t::LEFT_CURLY_BRACKET => {
                stash.push(close);
                close = balance_pair(tok.ty);
            }
            _ => {}
        }
        length += 1;
        token = next(length);
    }
    length
}

/// `declarationValue` (`any_value` false) and `anyValue`.
fn value_run<'n, 'a>(first: Option<&'n Token<'a>>, next: Next<'n, 'a>, any_value: bool) -> usize {
    let Some(first) = first else { return 0 };
    let mut close: u8 = 0;
    let mut stash: Vec<u8> = Vec::new();
    let mut length = 0;
    let mut token = Some(first);
    while let Some(tok) = token {
        match tok.ty {
            t::BAD_STRING | t::BAD_URL => break,
            t::RIGHT_CURLY_BRACKET | t::RIGHT_PARENTHESIS | t::RIGHT_SQUARE_BRACKET => {
                if tok.ty != close {
                    break;
                }
                close = stash.pop().unwrap_or(0);
            }
            t::SEMICOLON if !any_value => {
                if close == 0 {
                    break;
                }
            }
            t::DELIM if !any_value => {
                if close == 0 && tok.value == "!" {
                    break;
                }
            }
            t::FUNCTION | t::LEFT_PARENTHESIS | t::LEFT_SQUARE_BRACKET | t::LEFT_CURLY_BRACKET => {
                stash.push(close);
                close = balance_pair(tok.ty);
            }
            _ => {}
        }
        length += 1;
        token = next(length);
    }
    length
}

impl Generic {
    /// How many tokens this type takes at `token` (`state.fn(token,
    /// getNextToken, opts)`), or the error css-tree throws.
    pub fn take<'n, 'a>(&self, token: Option<&'n Token<'a>>, next: Next<'n, 'a>, opts: Option<&Range>) -> Result<usize, Thrown> {
        let Some(tok) = token else { return Ok(0) };
        if let Some(math) = self.math {
            if tok.ty == t::FUNCTION && math.names().iter().any(|n| eq_str(&tok.v, n)) {
                return Ok(consume_function(tok, next));
            }
        }
        self.base.take(token, next, opts)
    }
}

impl Base {
    fn take<'n, 'a>(&self, token: Option<&'n Token<'a>>, next: Next<'n, 'a>, opts: Option<&Range>) -> Result<usize, Thrown> {
        Ok(match self {
            Base::TokenType(ty) => token.map_or(0, |t| (t.ty == *ty) as usize),
            Base::Percentage => match token {
                Some(tok) if tok.ty == t::PERCENTAGE => (!out_of_range(opts, &tok.v, Some(tok.v.len().saturating_sub(1)))) as usize,
                _ => 0,
            },
            Base::Zero(next_type) => {
                if let Some(tok) = token {
                    if tok.ty == t::NUMBER && js_number(&tok.value) == 0.0 {
                        return Ok(1);
                    }
                }
                match next_type {
                    Some(b) => b.take(token, next, opts)?,
                    None => 0,
                }
            }
            Base::Number => {
                let Some(tok) = token else { return Ok(0) };
                let end = consume_number(&tok.v, 0);
                let is_number = end == tok.v.len();
                if !is_number && !is_postfix_ie_hack(&tok.v, end) {
                    return Ok(0);
                }
                (!out_of_range(opts, &tok.v, Some(end))) as usize
            }
            Base::Integer => {
                let Some(tok) = token.filter(|t| t.ty == t::NUMBER) else { return Ok(0) };
                let mut i = if matches!(cc(&tok.v, 0), 0x2B | 0x2D) { 1 } else { 0 };
                while i < tok.v.len() {
                    if !is_digit(cc(&tok.v, i)) {
                        return Ok(0);
                    }
                    i += 1;
                }
                (!out_of_range(opts, &tok.v, Some(i))) as usize
            }
            Base::CustomIdent => {
                let Some(tok) = token.filter(|t| t.ty == t::IDENT) else { return Ok(0) };
                let name: Vec<u16> = tok.value.to_lowercase().encode_utf16().collect();
                if CSS_WIDE_KEYWORDS.iter().any(|k| eq_str(&name, k)) || eq_str(&name, "default") {
                    0
                } else {
                    1
                }
            }
            Base::DashedIdent => dashed_ident(token) as usize,
            Base::CustomPropertyName => (dashed_ident(token) && token.map_or(false, |t| t.value != "--")) as usize,
            Base::HexColor => {
                let Some(tok) = token.filter(|t| t.ty == t::HASH) else { return Ok(0) };
                let len = tok.v.len();
                if !matches!(len, 4 | 5 | 7 | 9) {
                    return Ok(0);
                }
                (1..len).all(|i| is_hex_digit(cc(&tok.v, i))) as usize
            }
            Base::IdSelector => {
                let Some(tok) = token.filter(|t| t.ty == t::HASH) else { return Ok(0) };
                is_identifier_start(cc(&tok.v, 1), cc(&tok.v, 2), cc(&tok.v, 3)) as usize
            }
            Base::AnPlusB => an_plus_b(token, next)?,
            Base::Urange => urange(token, next),
            Base::DeclarationValue => value_run(token, next, false),
            Base::AnyValue => value_run(token, next, true),
            Base::Dimension(units) => {
                let Some(tok) = token.filter(|t| t.ty == t::DIMENSION) else { return Ok(0) };
                let end = consume_number(&tok.v, 0);
                if let Some(units) = units {
                    let solidus = tok.v[end.min(tok.v.len())..].iter().position(|&c| c == 0x5C).map(|i| i + end);
                    let unit = match solidus {
                        Some(at) if is_postfix_ie_hack(&tok.v, at) => &tok.v[end..at],
                        _ => &tok.v[end.min(tok.v.len())..],
                    };
                    let unit = String::from_utf16_lossy(unit).to_lowercase();
                    if !units.iter().any(|u| *u == unit) {
                        return Ok(0);
                    }
                }
                (!out_of_range(opts, &tok.v, Some(end))) as usize
            }
            Base::AttrUnit(units) => match token {
                None => 0,
                Some(tok) if tok.ty == t::DELIM && tok.value == "%" => 1,
                Some(tok) if tok.ty == t::IDENT && units.iter().any(|u| *u == tok.value.to_lowercase()) => 1,
                _ => 0,
            },
        })
    }
}

fn dashed_ident(token: Option<&Token>) -> bool {
    match token {
        Some(tok) if tok.ty == t::IDENT => cc(&tok.v, 0) == 0x2D && cc(&tok.v, 1) == 0x2D,
        _ => false,
    }
}

// --- An+B ---

fn is_delim(token: Option<&Token>, code: u32) -> bool {
    matches!(token, Some(tok) if tok.ty == t::DELIM && cc(&tok.v, 0) == code)
}

fn skip_sc<'n, 'a>(mut token: Option<&'n Token<'a>>, mut offset: usize, next: Next<'n, 'a>) -> usize {
    while let Some(tok) = token {
        if tok.ty != t::WHITE_SPACE && tok.ty != t::COMMENT {
            break;
        }
        offset += 1;
        token = next(offset);
    }
    offset
}

fn check_integer(token: Option<&Token>, mut value_offset: usize, disallow_sign: bool, offset: usize) -> usize {
    let Some(tok) = token else { return 0 };
    let code = cc(&tok.v, value_offset);
    if code == 0x2B || code == 0x2D {
        if disallow_sign {
            return 0;
        }
        value_offset += 1;
    }
    while value_offset < tok.v.len() {
        if !is_digit(cc(&tok.v, value_offset)) {
            return 0;
        }
        value_offset += 1;
    }
    offset + 1
}

fn consume_b<'n, 'a>(token: Option<&'n Token<'a>>, offset_: usize, next: Next<'n, 'a>) -> usize {
    let mut sign = false;
    let mut offset = skip_sc(token, offset_, next);
    let mut token = next(offset);
    let Some(mut tok) = token else { return offset_ };
    if tok.ty != t::NUMBER {
        if is_delim(token, 0x2B) || is_delim(token, 0x2D) {
            sign = true;
            offset += 1;
            offset = skip_sc(next(offset), offset, next);
            token = next(offset);
            match token {
                Some(n) if n.ty == t::NUMBER => tok = n,
                _ => return 0,
            }
        } else {
            return offset_;
        }
    }
    if !sign {
        let code = cc(&tok.v, 0);
        if code != 0x2B && code != 0x2D {
            return 0;
        }
    }
    check_integer(Some(tok), if sign { 0 } else { 1 }, sign, offset)
}

fn an_plus_b<'n, 'a>(token: Option<&'n Token<'a>>, next: Next<'n, 'a>) -> Result<usize, Thrown> {
    let mut offset = 0;
    let Some(mut tok) = token else { return Ok(0) };
    let cmp_n = |v: &[u16], i: usize| (cc(v, i) | 32) == 0x6E && i < v.len();
    if tok.ty == t::NUMBER {
        return Ok(check_integer(Some(tok), 0, false, offset));
    }
    if tok.ty == t::IDENT && cc(&tok.v, 0) == 0x2D {
        if !cmp_n(&tok.v, 1) {
            return Ok(0);
        }
        return Ok(match tok.v.len() {
            2 => {
                offset += 1;
                consume_b(next(offset), offset, next)
            }
            3 => {
                if cc(&tok.v, 2) != 0x2D {
                    return Ok(0);
                }
                offset += 1;
                offset = skip_sc(next(offset), offset, next);
                check_integer(next(offset), 0, true, offset)
            }
            _ => {
                if cc(&tok.v, 2) != 0x2D {
                    return Ok(0);
                }
                check_integer(Some(tok), 3, true, offset)
            }
        });
    }
    let plus_then_ident = if tok.ty != t::IDENT && is_delim(Some(tok), 0x2B) {
        match next(offset + 1) {
            None => return Err(Thrown("Cannot read properties of null (reading 'type')".into())),
            Some(n) => n.ty == t::IDENT,
        }
    } else {
        false
    };
    if tok.ty == t::IDENT || plus_then_ident {
        if tok.ty != t::IDENT {
            offset += 1;
            match next(offset) {
                Some(n) => tok = n,
                None => return Ok(0),
            }
        }
        if !cmp_n(&tok.v, 0) {
            return Ok(0);
        }
        return Ok(match tok.v.len() {
            1 => {
                offset += 1;
                consume_b(next(offset), offset, next)
            }
            2 => {
                if cc(&tok.v, 1) != 0x2D {
                    return Ok(0);
                }
                offset += 1;
                offset = skip_sc(next(offset), offset, next);
                check_integer(next(offset), 0, true, offset)
            }
            _ => {
                if cc(&tok.v, 1) != 0x2D {
                    return Ok(0);
                }
                check_integer(Some(tok), 2, true, offset)
            }
        });
    }
    if tok.ty == t::DIMENSION {
        let code = cc(&tok.v, 0);
        let sign = if code == 0x2B || code == 0x2D { 1 } else { 0 };
        let mut i = sign;
        while i < tok.v.len() && is_digit(cc(&tok.v, i)) {
            i += 1;
        }
        if i == sign {
            return Ok(0);
        }
        if !cmp_n(&tok.v, i) {
            return Ok(0);
        }
        if i + 1 == tok.v.len() {
            offset += 1;
            return Ok(consume_b(next(offset), offset, next));
        }
        if cc(&tok.v, i + 1) != 0x2D {
            return Ok(0);
        }
        if i + 2 == tok.v.len() {
            offset += 1;
            offset = skip_sc(next(offset), offset, next);
            return Ok(check_integer(next(offset), 0, true, offset));
        }
        return Ok(check_integer(Some(tok), i + 2, true, offset));
    }
    Ok(0)
}

// --- urange ---

fn hex_sequence(v: &[u16], offset: usize, allow_dash: bool) -> usize {
    let mut hexlen = 0;
    let mut pos = offset;
    while pos < v.len() {
        let code = cc(v, pos);
        if code == 0x2D && allow_dash && hexlen != 0 {
            hex_sequence(v, offset + hexlen + 1, false);
            return 6;
        }
        if !is_hex_digit(code) {
            return 0;
        }
        hexlen += 1;
        if hexlen > 6 {
            return 0;
        }
        pos += 1;
    }
    hexlen
}

fn with_question_marks<'n, 'a>(mut consumed: usize, mut length: usize, next: Next<'n, 'a>) -> usize {
    if consumed == 0 {
        return 0;
    }
    while is_delim(next(length), 0x3F) {
        consumed += 1;
        if consumed > 6 {
            return 0;
        }
        length += 1;
    }
    length
}

fn urange<'n, 'a>(token: Option<&'n Token<'a>>, next: Next<'n, 'a>) -> usize {
    let mut length = 0;
    let Some(tok) = token else { return 0 };
    if tok.ty != t::IDENT || (cc(&tok.v, 0) | 32) != 0x75 || tok.v.is_empty() {
        return 0;
    }
    length += 1;
    let Some(tok) = next(length) else { return 0 };
    if is_delim(Some(tok), 0x2B) {
        length += 1;
        let Some(tok) = next(length) else { return 0 };
        if tok.ty == t::IDENT {
            length += 1;
            return with_question_marks(hex_sequence(&tok.v, 0, true), length, next);
        }
        if is_delim(Some(tok), 0x3F) {
            length += 1;
            return with_question_marks(1, length, next);
        }
        return 0;
    }
    if tok.ty == t::NUMBER {
        let consumed = hex_sequence(&tok.v, 1, true);
        if consumed == 0 {
            return 0;
        }
        length += 1;
        let Some(tok) = next(length) else { return length };
        if tok.ty == t::DIMENSION || tok.ty == t::NUMBER {
            if cc(&tok.v, 0) != 0x2D || hex_sequence(&tok.v, 1, false) == 0 {
                return 0;
            }
            return length + 1;
        }
        return with_question_marks(consumed, length, next);
    }
    if tok.ty == t::DIMENSION {
        length += 1;
        return with_question_marks(hex_sequence(&tok.v, 1, true), length, next);
    }
    0
}

/// The default unit groups (`lib/lexer/units.js`).
pub fn default_units() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        (
            "length",
            vec![
                "cm", "mm", "q", "in", "pt", "pc", "px", "em", "rem", "ex", "rex", "cap", "rcap", "ch", "rch", "ic", "ric", "lh", "rlh", "vw", "svw", "lvw", "dvw", "vh", "svh", "lvh", "dvh", "vi", "svi", "lvi", "dvi", "vb", "svb", "lvb", "dvb", "vmin", "svmin", "lvmin", "dvmin", "vmax", "svmax", "lvmax", "dvmax", "cqw", "cqh", "cqi", "cqb", "cqmin", "cqmax",
            ],
        ),
        ("angle", vec!["deg", "grad", "rad", "turn"]),
        ("time", vec!["s", "ms"]),
        ("frequency", vec!["hz", "khz"]),
        ("resolution", vec!["dpi", "dpcm", "dppx", "x"]),
        ("flex", vec!["fr"]),
        ("decibel", vec!["db"]),
        ("semitones", vec!["st"]),
    ]
}

/// `createGenericTypes(units)`, in its key order.
pub fn generic_types() -> Vec<(String, Generic)> {
    let units: Vec<(&str, Vec<String>)> = default_units().into_iter().map(|(g, u)| (g, u.into_iter().map(String::from).collect())).collect();
    let unit = |g: &str| units.iter().find(|(n, _)| *n == g).map(|(_, u)| u.clone()).unwrap_or_default();
    let plain = |base: Base| Generic { math: None, base };
    let mut out: Vec<(String, Generic)> = Vec::new();
    let token_types: [(&str, u8); 24] = [
        ("ident-token", t::IDENT),
        ("function-token", t::FUNCTION),
        ("at-keyword-token", t::AT_KEYWORD),
        ("hash-token", t::HASH),
        ("string-token", t::STRING),
        ("bad-string-token", t::BAD_STRING),
        ("url-token", t::URL),
        ("bad-url-token", t::BAD_URL),
        ("delim-token", t::DELIM),
        ("number-token", t::NUMBER),
        ("percentage-token", t::PERCENTAGE),
        ("dimension-token", t::DIMENSION),
        ("whitespace-token", t::WHITE_SPACE),
        ("CDO-token", t::CDO),
        ("CDC-token", t::CDC),
        ("colon-token", t::COLON),
        ("semicolon-token", t::SEMICOLON),
        ("comma-token", t::COMMA),
        ("[-token", t::LEFT_SQUARE_BRACKET),
        ("]-token", t::RIGHT_SQUARE_BRACKET),
        ("(-token", t::LEFT_PARENTHESIS),
        (")-token", t::RIGHT_PARENTHESIS),
        ("{-token", t::LEFT_CURLY_BRACKET),
        ("}-token", t::RIGHT_CURLY_BRACKET),
    ];
    for (name, ty) in token_types {
        out.push((name.into(), plain(Base::TokenType(ty))));
    }
    out.push(("string".into(), plain(Base::TokenType(t::STRING))));
    out.push(("ident".into(), plain(Base::TokenType(t::IDENT))));
    out.push(("percentage".into(), Generic { math: Some(MathNames::Percentage), base: Base::Percentage }));
    out.push(("zero".into(), plain(Base::Zero(None))));
    out.push(("number".into(), Generic { math: Some(MathNames::Number), base: Base::Number }));
    out.push(("integer".into(), Generic { math: Some(MathNames::Number), base: Base::Integer }));
    out.push(("custom-ident".into(), plain(Base::CustomIdent)));
    out.push(("dashed-ident".into(), plain(Base::DashedIdent)));
    out.push(("custom-property-name".into(), plain(Base::CustomPropertyName)));
    out.push(("hex-color".into(), plain(Base::HexColor)));
    out.push(("id-selector".into(), plain(Base::IdSelector)));
    out.push(("an-plus-b".into(), plain(Base::AnPlusB)));
    out.push(("urange".into(), plain(Base::Urange)));
    out.push(("declaration-value".into(), plain(Base::DeclarationValue)));
    out.push(("any-value".into(), plain(Base::AnyValue)));
    let dim = |units: Option<Vec<String>>| Generic { math: Some(MathNames::Dimension), base: Base::Dimension(units) };
    out.push(("dimension".into(), dim(None)));
    out.push(("angle".into(), dim(Some(unit("angle")))));
    out.push(("decibel".into(), dim(Some(unit("decibel")))));
    out.push(("frequency".into(), dim(Some(unit("frequency")))));
    out.push(("flex".into(), dim(Some(unit("flex")))));
    out.push((
        "length".into(),
        Generic { math: Some(MathNames::Dimension), base: Base::Zero(Some(Box::new(Base::Dimension(Some(unit("length")))))) },
    ));
    out.push(("resolution".into(), dim(Some(unit("resolution")))));
    out.push(("semitones".into(), dim(Some(unit("semitones")))));
    out.push(("time".into(), dim(Some(unit("time")))));
    let mut all: Vec<String> = Vec::new();
    for g in ["length", "angle", "time", "frequency", "resolution", "flex", "decibel", "semitones"] {
        for u in unit(g) {
            let u = u.to_lowercase();
            if !all.contains(&u) {
                all.push(u);
            }
        }
    }
    out.push(("attr-unit".into(), plain(Base::AttrUnit(all))));
    out
}

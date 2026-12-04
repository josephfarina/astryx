//! css-tree's tokenizer (`lib/tokenizer`): CSS Syntax Level 3 tokens over
//! UTF-16 code units, as css-tree reads a JS string.

pub const EOF: u8 = 0;
pub const IDENT: u8 = 1;
pub const FUNCTION: u8 = 2;
pub const AT_KEYWORD: u8 = 3;
pub const HASH: u8 = 4;
pub const STRING: u8 = 5;
pub const BAD_STRING: u8 = 6;
pub const URL: u8 = 7;
pub const BAD_URL: u8 = 8;
pub const DELIM: u8 = 9;
pub const NUMBER: u8 = 10;
pub const PERCENTAGE: u8 = 11;
pub const DIMENSION: u8 = 12;
pub const WHITE_SPACE: u8 = 13;
pub const CDO: u8 = 14;
pub const CDC: u8 = 15;
pub const COLON: u8 = 16;
pub const SEMICOLON: u8 = 17;
pub const COMMA: u8 = 18;
pub const LEFT_SQUARE_BRACKET: u8 = 19;
pub const RIGHT_SQUARE_BRACKET: u8 = 20;
pub const LEFT_PARENTHESIS: u8 = 21;
pub const RIGHT_PARENTHESIS: u8 = 22;
pub const LEFT_CURLY_BRACKET: u8 = 23;
pub const RIGHT_CURLY_BRACKET: u8 = 24;
pub const COMMENT: u8 = 25;

pub fn is_digit(c: u32) -> bool {
    (0x30..=0x39).contains(&c)
}

pub fn is_hex_digit(c: u32) -> bool {
    is_digit(c) || (0x41..=0x46).contains(&c) || (0x61..=0x66).contains(&c)
}

fn is_uppercase_letter(c: u32) -> bool {
    (0x41..=0x5A).contains(&c)
}

fn is_letter(c: u32) -> bool {
    is_uppercase_letter(c) || (0x61..=0x7A).contains(&c)
}

fn is_name_start(c: u32) -> bool {
    is_letter(c) || c >= 0x80 || c == 0x5F
}

pub fn is_name(c: u32) -> bool {
    is_name_start(c) || is_digit(c) || c == 0x2D
}

fn is_non_printable(c: u32) -> bool {
    c <= 0x08 || c == 0x0B || (0x0E..=0x1F).contains(&c) || c == 0x7F
}

pub fn is_newline(c: u32) -> bool {
    c == 0x0A || c == 0x0D || c == 0x0C
}

pub fn is_white_space(c: u32) -> bool {
    is_newline(c) || c == 0x20 || c == 0x09
}

pub fn is_valid_escape(first: u32, second: u32) -> bool {
    first == 0x5C && !is_newline(second) && second != 0
}

pub fn is_identifier_start(first: u32, second: u32, third: u32) -> bool {
    if first == 0x2D {
        return is_name_start(second) || second == 0x2D || is_valid_escape(second, third);
    }
    if is_name_start(first) {
        return true;
    }
    if first == 0x5C {
        return is_valid_escape(first, second);
    }
    false
}

pub fn is_number_start(first: u32, second: u32, third: u32) -> bool {
    if first == 0x2B || first == 0x2D {
        return is_digit(second) || (second == 0x2E && is_digit(third));
    }
    if first == 0x2E {
        return is_digit(second);
    }
    is_digit(first)
}

/// The categories `charCodeCategory` sorts a code unit into.
#[derive(PartialEq, Eq, Clone, Copy)]
enum Cat {
    WhiteSpace,
    Digit,
    NameStart,
    NonPrintable,
    Eof,
    Char(u32),
}

fn category(c: u32) -> Cat {
    if c >= 0x80 {
        return Cat::NameStart;
    }
    if is_white_space(c) {
        Cat::WhiteSpace
    } else if is_digit(c) {
        Cat::Digit
    } else if is_name_start(c) {
        Cat::NameStart
    } else if is_non_printable(c) {
        // U+0000 is non-printable before it is EOF.
        Cat::NonPrintable
    } else if c == 0 {
        Cat::Eof
    } else {
        Cat::Char(c)
    }
}

/// `charCodeAt(offset)`, 0 past the end.
#[inline]
pub fn at(s: &[u16], i: usize) -> u32 {
    s.get(i).map(|&c| c as u32).unwrap_or(0)
}

/// `charCodeAt` where JS gives NaN past the end: None.
#[inline]
fn at_nan(s: &[u16], i: usize) -> Option<u32> {
    s.get(i).map(|&c| c as u32)
}

pub fn get_newline_length(s: &[u16], offset: usize, code: u32) -> usize {
    if code == 13 && at(s, offset + 1) == 10 {
        2
    } else {
        1
    }
}

/// `cmpChar`: the unit at `offset`, lowercased, is `reference`.
pub fn cmp_char(s: &[u16], offset: usize, reference: u32) -> bool {
    let Some(mut c) = at_nan(s, offset) else { return false };
    if is_uppercase_letter(c) {
        c |= 32;
    }
    c == reference
}

/// `cmpStr`: `s[start..end]`, ASCII lowercased, is `reference`.
pub fn cmp_str(s: &[u16], start: usize, end: usize, reference: &str) -> bool {
    let r: Vec<u16> = reference.encode_utf16().collect();
    if end < start || end - start != r.len() || end > s.len() {
        return false;
    }
    for i in start..end {
        let mut c = s[i] as u32;
        if is_uppercase_letter(c) {
            c |= 32;
        }
        if c != r[i - start] as u32 {
            return false;
        }
    }
    true
}

pub fn find_white_space_start(s: &[u16], offset: isize) -> usize {
    let mut o = offset;
    while o >= 0 {
        if !is_white_space(s.get(o as usize).map(|&c| c as u32).unwrap_or(u32::MAX)) {
            break;
        }
        o -= 1;
    }
    (o + 1) as usize
}

pub fn find_white_space_end(s: &[u16], mut offset: usize) -> usize {
    while offset < s.len() && is_white_space(s[offset] as u32) {
        offset += 1;
    }
    offset
}

fn find_decimal_number_end(s: &[u16], mut offset: usize) -> usize {
    while offset < s.len() && is_digit(s[offset] as u32) {
        offset += 1;
    }
    offset
}

pub fn consume_escaped(s: &[u16], mut offset: usize) -> usize {
    offset += 2;
    if is_hex_digit(at(s, offset - 1)) {
        let max = s.len().min(offset + 5);
        while offset < max {
            if !is_hex_digit(at(s, offset)) {
                break;
            }
            offset += 1;
        }
        let code = at(s, offset);
        if is_white_space(code) {
            offset += get_newline_length(s, offset, code);
        }
    }
    offset
}

pub fn consume_name(s: &[u16], mut offset: usize) -> usize {
    while offset < s.len() {
        let code = s[offset] as u32;
        if is_name(code) {
            offset += 1;
            continue;
        }
        if is_valid_escape(code, at(s, offset + 1)) {
            offset = consume_escaped(s, offset);
            continue;
        }
        break;
    }
    offset
}

pub fn consume_number(s: &[u16], mut offset: usize) -> usize {
    let mut code = at_nan(s, offset);
    if code == Some(0x2B) || code == Some(0x2D) {
        offset += 1;
        code = at_nan(s, offset);
    }
    if code.map(is_digit).unwrap_or(false) {
        offset = find_decimal_number_end(s, offset + 1);
        code = at_nan(s, offset);
    }
    if code == Some(0x2E) && at_nan(s, offset + 1).map(is_digit).unwrap_or(false) {
        offset += 2;
        offset = find_decimal_number_end(s, offset);
    }
    if cmp_char(s, offset, 101) {
        let mut sign = 0;
        let mut c = at_nan(s, offset + 1);
        if c == Some(0x2D) || c == Some(0x2B) {
            sign = 1;
            c = at_nan(s, offset + 2);
        }
        if c.map(is_digit).unwrap_or(false) {
            offset = find_decimal_number_end(s, offset + 1 + sign + 1);
        }
    }
    offset
}

fn consume_bad_url_remnants(s: &[u16], mut offset: usize) -> usize {
    while offset < s.len() {
        let code = s[offset] as u32;
        if code == 0x29 {
            offset += 1;
            break;
        }
        if is_valid_escape(code, at(s, offset + 1)) {
            offset = consume_escaped(s, offset);
        }
        offset += 1;
    }
    offset
}

/// `decodeEscaped(escaped)`.
pub fn decode_escaped(escaped: &[u16]) -> Vec<u16> {
    if escaped.len() == 1 && !is_hex_digit(escaped[0] as u32) {
        return vec![escaped[0]];
    }
    let text = String::from_utf16_lossy(escaped);
    let hex: String = text.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    let mut code = u32::from_str_radix(&hex, 16).unwrap_or(0);
    if code == 0 || (0xD800..=0xDFFF).contains(&code) || code > 0x10FFFF {
        code = 0xFFFD;
    }
    let ch = char::from_u32(code).unwrap_or('\u{FFFD}');
    let mut buf = [0u16; 2];
    ch.encode_utf16(&mut buf).to_vec()
}

/// `tokenize(source, onToken)`: each token as (type, start, end).
pub fn tokenize(s: &[u16], mut on_token: impl FnMut(u8, usize, usize)) {
    let len = s.len();
    let bom = matches!(at(s, 0), 0xFEFF | 0xFFFE) as usize;
    let mut start = bom;
    let mut offset = bom;
    while offset < len {
        let code = s[offset] as u32;
        let ty: u8;
        match category(code) {
            Cat::WhiteSpace => {
                ty = WHITE_SPACE;
                offset = find_white_space_end(s, offset + 1);
            }
            Cat::Char(0x22) | Cat::Char(0x27) => {
                ty = consume_string_token(s, &mut offset, None);
            }
            Cat::Char(0x23) => {
                if is_name(at(s, offset + 1)) || is_valid_escape(at(s, offset + 1), at(s, offset + 2)) {
                    ty = HASH;
                    offset = consume_name(s, offset + 1);
                } else {
                    ty = DELIM;
                    offset += 1;
                }
            }
            Cat::Char(0x28) => {
                ty = LEFT_PARENTHESIS;
                offset += 1;
            }
            Cat::Char(0x29) => {
                ty = RIGHT_PARENTHESIS;
                offset += 1;
            }
            Cat::Char(0x2B) => {
                if is_number_start(code, at(s, offset + 1), at(s, offset + 2)) {
                    ty = consume_numeric_token(s, &mut offset);
                } else {
                    ty = DELIM;
                    offset += 1;
                }
            }
            Cat::Char(0x2C) => {
                ty = COMMA;
                offset += 1;
            }
            Cat::Char(0x2D) => {
                if is_number_start(code, at(s, offset + 1), at(s, offset + 2)) {
                    ty = consume_numeric_token(s, &mut offset);
                } else if at(s, offset + 1) == 0x2D && at(s, offset + 2) == 0x3E {
                    ty = CDC;
                    offset += 3;
                } else if is_identifier_start(code, at(s, offset + 1), at(s, offset + 2)) {
                    ty = consume_ident_like_token(s, &mut offset);
                } else {
                    ty = DELIM;
                    offset += 1;
                }
            }
            Cat::Char(0x2E) => {
                if is_number_start(code, at(s, offset + 1), at(s, offset + 2)) {
                    ty = consume_numeric_token(s, &mut offset);
                } else {
                    ty = DELIM;
                    offset += 1;
                }
            }
            Cat::Char(0x2F) => {
                if at(s, offset + 1) == 0x2A {
                    ty = COMMENT;
                    offset = match find(s, &[0x2A, 0x2F], offset + 2) {
                        Some(i) => i + 2,
                        None => len,
                    };
                } else {
                    ty = DELIM;
                    offset += 1;
                }
            }
            Cat::Char(0x3A) => {
                ty = COLON;
                offset += 1;
            }
            Cat::Char(0x3B) => {
                ty = SEMICOLON;
                offset += 1;
            }
            Cat::Char(0x3C) => {
                if at(s, offset + 1) == 0x21 && at(s, offset + 2) == 0x2D && at(s, offset + 3) == 0x2D {
                    ty = CDO;
                    offset += 4;
                } else {
                    ty = DELIM;
                    offset += 1;
                }
            }
            Cat::Char(0x40) => {
                if is_identifier_start(at(s, offset + 1), at(s, offset + 2), at(s, offset + 3)) {
                    ty = AT_KEYWORD;
                    offset = consume_name(s, offset + 1);
                } else {
                    ty = DELIM;
                    offset += 1;
                }
            }
            Cat::Char(0x5B) => {
                ty = LEFT_SQUARE_BRACKET;
                offset += 1;
            }
            Cat::Char(0x5C) => {
                if is_valid_escape(code, at(s, offset + 1)) {
                    ty = consume_ident_like_token(s, &mut offset);
                } else {
                    ty = DELIM;
                    offset += 1;
                }
            }
            Cat::Char(0x5D) => {
                ty = RIGHT_SQUARE_BRACKET;
                offset += 1;
            }
            Cat::Char(0x7B) => {
                ty = LEFT_CURLY_BRACKET;
                offset += 1;
            }
            Cat::Char(0x7D) => {
                ty = RIGHT_CURLY_BRACKET;
                offset += 1;
            }
            Cat::Digit => {
                ty = consume_numeric_token(s, &mut offset);
            }
            Cat::NameStart => {
                ty = consume_ident_like_token(s, &mut offset);
            }
            _ => {
                ty = DELIM;
                offset += 1;
            }
        }
        on_token(ty, start, offset);
        start = offset;
    }
}

fn find(s: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if from > s.len() {
        return None;
    }
    s[from..].windows(needle.len()).position(|w| w == needle).map(|i| i + from)
}

fn consume_numeric_token(s: &[u16], offset: &mut usize) -> u8 {
    *offset = consume_number(s, *offset);
    if is_identifier_start(at(s, *offset), at(s, *offset + 1), at(s, *offset + 2)) {
        *offset = consume_name(s, *offset);
        return DIMENSION;
    }
    if at(s, *offset) == 0x25 {
        *offset += 1;
        return PERCENTAGE;
    }
    NUMBER
}

fn consume_ident_like_token(s: &[u16], offset: &mut usize) -> u8 {
    let name_start = *offset;
    *offset = consume_name(s, *offset);
    if cmp_str(s, name_start, *offset, "url") && at(s, *offset) == 0x28 {
        *offset = find_white_space_end(s, *offset + 1);
        if at(s, *offset) == 0x22 || at(s, *offset) == 0x27 {
            *offset = name_start + 4;
            return FUNCTION;
        }
        return consume_url_token(s, offset);
    }
    if at(s, *offset) == 0x28 {
        *offset += 1;
        return FUNCTION;
    }
    IDENT
}

fn consume_string_token(s: &[u16], offset: &mut usize, ending: Option<u32>) -> u8 {
    let ending = match ending {
        Some(e) => e,
        None => {
            let e = at(s, *offset);
            *offset += 1;
            e
        }
    };
    while *offset < s.len() {
        let code = s[*offset] as u32;
        let cat = category(code);
        if cat == Cat::Char(ending) {
            *offset += 1;
            return STRING;
        }
        match cat {
            Cat::WhiteSpace => {
                if is_newline(code) {
                    *offset += get_newline_length(s, *offset, code);
                    return BAD_STRING;
                }
            }
            Cat::Char(0x5C) => {
                if *offset != s.len() - 1 {
                    let next = at(s, *offset + 1);
                    if is_newline(next) {
                        *offset += get_newline_length(s, *offset + 1, next);
                    } else if is_valid_escape(code, next) {
                        *offset = consume_escaped(s, *offset) - 1;
                    }
                }
            }
            _ => {}
        }
        *offset += 1;
    }
    STRING
}

fn consume_url_token(s: &[u16], offset: &mut usize) -> u8 {
    *offset = find_white_space_end(s, *offset);
    while *offset < s.len() {
        let code = s[*offset] as u32;
        match category(code) {
            Cat::Char(0x29) => {
                *offset += 1;
                return URL;
            }
            Cat::WhiteSpace => {
                *offset = find_white_space_end(s, *offset);
                if at(s, *offset) == 0x29 || *offset >= s.len() {
                    if *offset < s.len() {
                        *offset += 1;
                    }
                    return URL;
                }
                *offset = consume_bad_url_remnants(s, *offset);
                return BAD_URL;
            }
            Cat::Char(0x22) | Cat::Char(0x27) | Cat::Char(0x28) | Cat::NonPrintable => {
                *offset = consume_bad_url_remnants(s, *offset);
                return BAD_URL;
            }
            Cat::Char(0x5C) => {
                if is_valid_escape(code, at(s, *offset + 1)) {
                    *offset = consume_escaped(s, *offset) - 1;
                } else {
                    *offset = consume_bad_url_remnants(s, *offset);
                    return BAD_URL;
                }
            }
            _ => {}
        }
        *offset += 1;
    }
    URL
}

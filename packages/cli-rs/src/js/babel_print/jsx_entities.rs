//! The entities @babel/parser decodes in JSX text and attribute strings
//! (`jsxReadEntity`), from its table, compiled into jsx_entities.json by
//! scripts/gen-jsx-entities.mjs; a test fails when the table is stale.

use std::collections::HashMap;
use std::sync::OnceLock;

fn table() -> &'static HashMap<String, String> {
    static T: OnceLock<HashMap<String, String>> = OnceLock::new();
    T.get_or_init(|| {
        let v: serde_json::Value = serde_json::from_str(include_str!("jsx_entities.json")).expect("jsx_entities.json");
        v["entities"].as_object().map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()).unwrap_or_default()
    })
}

/// The text of a JSX string or text as @babel/parser reads it: each entity
/// decoded, and in text (`crlf`) each `\r\n` read as `\n`.
pub fn decode_with(raw: &str, crlf: bool) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\r' && crlf && chars.get(i + 1) == Some(&'\n') {
            out.push('\n');
            i += 2;
            continue;
        }
        if c != '&' {
            out.push(c);
            i += 1;
            continue;
        }
        let start = i + 1;
        if let Some(e) = read_entity(&chars, start) {
            out.push_str(&e.0);
            i = e.1;
        } else {
            out.push('&');
            i = start;
        }
    }
    out
}

/// JSX text: entities decoded, `\r\n` read as `\n`.
pub fn decode(raw: &str) -> String {
    decode_with(raw, true)
}

/// JSX attribute string: entities decoded.
pub fn decode_attr(raw: &str) -> String {
    decode_with(raw, false)
}

/// `jsxReadEntity` from just after `&`: the text and the position after it.
fn read_entity(chars: &[char], start: usize) -> Option<(String, usize)> {
    let mut pos = start;
    if chars.get(pos) == Some(&'#') {
        pos += 1;
        let mut radix = 10;
        if chars.get(pos) == Some(&'x') {
            radix = 16;
            pos += 1;
        }
        let digits_start = pos;
        while pos < chars.len() && chars[pos].is_digit(radix) {
            pos += 1;
        }
        if pos == digits_start || chars.get(pos) != Some(&';') {
            return None;
        }
        let digits: String = chars[digits_start..pos].iter().collect();
        let cp = u32::from_str_radix(&digits, radix).ok()?;
        return Some((char::from_u32(cp)?.to_string(), pos + 1));
    }
    let mut count = 0;
    let mut semi = false;
    while count < 10 && pos < chars.len() {
        count += 1;
        semi = chars[pos] == ';';
        if semi {
            break;
        }
        pos += 1;
    }
    if !semi {
        return None;
    }
    let desc: String = chars[start..pos].iter().collect();
    table().get(&desc).map(|e| (e.clone(), pos + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_as_babel_reads() {
        assert_eq!(decode("a &amp; b"), "a & b");
        assert_eq!(decode("&copy; &#65;&#x42; &nope; & x"), "\u{a9} AB &nope; & x");
        assert_eq!(decode("a\r\nb"), "a\nb");
        assert_eq!(decode_attr("a\r\nb"), "a\r\nb");
    }

    /// jsx_entities.json holds the table of the @babel/parser installed
    /// beside the CLI, when it is.
    #[test]
    fn entities_are_current() {
        let cli = crate::cli::env::cli_root();
        let resolve = |spec: &str, from: &std::path::Path| match crate::js::resolve::resolve(spec, from, crate::js::resolve::Mode::Cjs) {
            Ok(crate::js::resolve::Resolved::File(p)) => Some(p),
            _ => None,
        };
        let Some(core) = resolve("@babel/core", &cli.join("package.json")) else { return };
        let Some(parser) = resolve("@babel/parser", &core) else { return };
        let text = std::fs::read_to_string(&parser).unwrap();
        let start = text.find("const entities = {").unwrap();
        let end = start + text[start..].find("\n};").unwrap();
        let re = regress::Regex::new(r#"^\s*([A-Za-z0-9]+): "((?:[^"\\]|\\.)*)",?$"#).unwrap();
        let mut found = 0;
        for line in text[start..end].lines() {
            let Some(m) = re.find(line) else { continue };
            let name = &line[m.group(1).unwrap()];
            let lit: String = serde_json::from_str(&format!("\"{}\"", &line[m.group(2).unwrap()])).unwrap();
            assert_eq!(table().get(name), Some(&lit), "jsx_entities.json is stale: run node scripts/gen-jsx-entities.mjs");
            found += 1;
        }
        assert_eq!(found, table().len(), "jsx_entities.json is stale: run node scripts/gen-jsx-entities.mjs");
    }
}

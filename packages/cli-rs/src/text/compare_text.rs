//! `compareText(a, b)` (foundation/text/compare-text.mjs): a fixed order for
//! names that never depends on the host's locale. Case is ignored first;
//! separators, punctuation, symbols, digits and letters sort in that class
//! order, then by code point; a shorter text sorts first; an exact tie on the
//! lowercase text goes by the original code units, reversed.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Mutex;

/// The class of a code point: separator, punctuation, symbol, number, letter,
/// then everything else.
fn character_class(code: u32) -> i64 {
    static CACHE: Mutex<Option<HashMap<u32, i64>>> = Mutex::new(None);
    let mut guard = CACHE.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    if let Some(v) = map.get(&code) {
        return *v;
    }
    let ch = char::from_u32(code).map(|c| c.to_string()).unwrap_or_default();
    let classes = [r"\p{Z}", r"\p{P}", r"\p{S}", r"\p{N}", r"\p{L}"];
    let value = classes
        .iter()
        .position(|p| regress::Regex::with_flags(p, "u").map(|r| r.find(&ch).is_some()).unwrap_or(false))
        .map(|i| i as i64)
        .unwrap_or(classes.len() as i64);
    map.insert(code, value);
    value
}

fn code_point_at(units: &[u16], i: usize) -> u32 {
    let c = units[i] as u32;
    if (0xd800..0xdc00).contains(&c) && i + 1 < units.len() {
        let d = units[i + 1] as u32;
        if (0xdc00..0xe000).contains(&d) {
            return 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00);
        }
    }
    c
}

/// `compareText(a, b)`.
pub fn compare_text(a: &str, b: &str) -> Ordering {
    let x: Vec<u16> = super::js_lower(a).encode_utf16().collect();
    let y: Vec<u16> = super::js_lower(b).encode_utf16().collect();
    let (mut i, mut j) = (0usize, 0usize);
    while i < x.len() && j < y.len() {
        let cx = code_point_at(&x, i);
        let cy = code_point_at(&y, j);
        if cx != cy {
            let d = character_class(cx) - character_class(cy);
            let d = if d != 0 { d } else { cx as i64 - cy as i64 };
            return d.cmp(&0);
        }
        i += if cx > 0xffff { 2 } else { 1 };
        j += if cy > 0xffff { 2 } else { 1 };
    }
    let rest = (x.len() - i) as i64 - (y.len() - j) as i64;
    if rest != 0 {
        return rest.cmp(&0);
    }
    super::code_unit_cmp(b, a)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orders_names() {
        assert_eq!(compare_text("table", "table-filter"), Ordering::Less);
        assert_eq!(compare_text("B", "a"), Ordering::Greater);
        assert_eq!(compare_text("a", "A"), Ordering::Less);
        assert_eq!(compare_text("a-b", "ab"), Ordering::Less);
    }
}

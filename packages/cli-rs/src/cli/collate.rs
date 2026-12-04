//! `String#localeCompare` for the names the shell sorts (command names,
//! flags): the shared ICU root collation.

pub use crate::text::collate::locale_compare;

use std::cmp::Ordering;
use std::sync::OnceLock;

/// The character classes `compareText` orders by: separators, punctuation,
/// symbols, numbers, letters, then everything else.
fn character_class(code: u32) -> i64 {
    static CLASSES: OnceLock<Vec<regress::Regex>> = OnceLock::new();
    let classes = CLASSES.get_or_init(|| {
        ["\\p{Z}", "\\p{P}", "\\p{S}", "\\p{N}", "\\p{L}"].iter().map(|p| regress::Regex::with_flags(p, "u").expect("class pattern")).collect()
    });
    let Some(c) = char::from_u32(code) else { return classes.len() as i64 };
    let text = c.to_string();
    classes.iter().position(|re| re.find(&text).is_some()).unwrap_or(classes.len()) as i64
}

/// `compareText(a, b)` (foundation/text/compare-text.mjs): case-insensitive,
/// by character class then code point, shorter first, then by code units
/// descending.
pub fn compare_text(a: &str, b: &str) -> Ordering {
    let x: Vec<u16> = a.to_lowercase().encode_utf16().collect();
    let y: Vec<u16> = b.to_lowercase().encode_utf16().collect();
    let point = |s: &[u16], i: usize| -> u32 {
        let hi = s[i] as u32;
        if (0xd800..0xdc00).contains(&hi) && i + 1 < s.len() && (0xdc00..0xe000).contains(&(s[i + 1] as u32)) {
            0x10000 + ((hi - 0xd800) << 10) + (s[i + 1] as u32 - 0xdc00)
        } else {
            hi
        }
    };
    let (mut i, mut j) = (0usize, 0usize);
    while i < x.len() && j < y.len() {
        let cx = point(&x, i);
        let cy = point(&y, j);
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
    b.encode_utf16().cmp(a.encode_utf16())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;
    #[test]
    fn icu_root_order() {
        // ICU root puts `_` before `-`, unlike code-unit order.
        assert_eq!(locale_compare("a_b", "a-b"), Ordering::Less);
        assert_eq!(locale_compare("aB", "Ab"), Ordering::Less);
        assert_eq!(locale_compare("é", "f"), Ordering::Less);
    }

    #[test]
    fn compare_text_orders_by_class() {
        assert_eq!(compare_text("theme add", "theme build"), Ordering::Less);
        assert_eq!(compare_text("a-b", "ab"), Ordering::Less);
        assert_eq!(compare_text("B", "b"), Ordering::Greater);
    }
}

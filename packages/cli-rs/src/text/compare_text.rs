//! Port of `foundation/text/compare-text.mjs`: `compareText(a, b)`, a fixed
//! text order that needs no locale data. Case is ignored first; at the first
//! different character, separators sort before punctuation, then symbols,
//! numbers, letters and anything else; then by code point.

use std::cmp::Ordering;
use std::sync::OnceLock;

fn classes() -> &'static [regress::Regex; 5] {
    static CLASSES: OnceLock<[regress::Regex; 5]> = OnceLock::new();
    CLASSES.get_or_init(|| {
        [r"\p{Z}", r"\p{P}", r"\p{S}", r"\p{N}", r"\p{L}"].map(|p| regress::Regex::with_flags(p, "u").unwrap())
    })
}

/// `characterClass(code)`.
fn character_class(c: char) -> usize {
    let s = c.to_string();
    classes().iter().position(|re| re.find(&s).is_some()).unwrap_or(5)
}

/// `compareText(a, b)` as an ordering.
pub fn compare_text(a: &str, b: &str) -> Ordering {
    let x: Vec<char> = super::js_lower(a).chars().collect();
    let y: Vec<char> = super::js_lower(b).chars().collect();
    let mut i = 0;
    while i < x.len() && i < y.len() {
        let (cx, cy) = (x[i], y[i]);
        if cx != cy {
            return character_class(cx).cmp(&character_class(cy)).then((cx as u32).cmp(&(cy as u32)));
        }
        i += 1;
    }
    let rest = |v: &[char]| v[i..].iter().map(|c| c.len_utf16()).sum::<usize>() as i64;
    match (rest(&x) - rest(&y)).cmp(&0) {
        Ordering::Equal => super::code_unit_cmp(b, a),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order() {
        assert_eq!(compare_text("a", "B"), Ordering::Less);
        assert_eq!(compare_text("a-b", "ab"), Ordering::Less);
        assert_eq!(compare_text("a1", "aa"), Ordering::Less);
        assert_eq!(compare_text("A", "a"), Ordering::Greater);
        assert_eq!(compare_text("ab", "a"), Ordering::Greater);
    }
}

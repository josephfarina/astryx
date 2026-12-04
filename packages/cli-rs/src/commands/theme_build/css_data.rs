//! The answers theme build asks of css-tree (foundation/runtime/
//! css-tree.mjs): whether a name is a CSS property's, whether a value is no
//! color, and which properties a shorthand sets, from the shared port of
//! css-tree's lexer and its data (`crate::css::lexer`).

use crate::css::lexer::{data, Lexer};
use crate::css::parser::parse_value;

/// `name in cssTree().lexer.properties`.
pub fn is_property(name: &str) -> bool {
    Lexer::base().properties.contains_key(name)
}

/// `longhandsOf(prop)`: every longhand a shorthand sets, through the
/// shorthands inside it (border sets border-color, so border-top-color), as
/// mdn-data's `computed` lists name them; empty for no shorthand.
pub fn longhands_of(prop: &str) -> std::rc::Rc<Vec<String>> {
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<Vec<String>>>> = Default::default();
    }
    if let Some(hit) = CACHE.with(|c| c.borrow().get(prop).cloned()) {
        return hit;
    }
    let mut out: Vec<String> = Vec::new();
    let mut add = |out: &mut Vec<String>, p: &str| {
        if !out.iter().any(|x| x == p) {
            out.push(p.to_string());
        }
    };
    if let Some(list) = data().mdn_properties.get(prop).and_then(|r| r.get("computed")).and_then(|v| v.as_array()) {
        for p in list {
            let Some(p) = p.as_str() else { continue };
            if p == prop {
                continue;
            }
            add(&mut out, p);
            for q in longhands_of(p).iter() {
                add(&mut out, q);
            }
        }
    }
    let out = std::rc::Rc::new(out);
    CACHE.with(|c| c.borrow_mut().insert(prop.to_string(), out.clone()));
    out
}

/// `coversProperty(a, b)`: setting `a` sets `b` too, as one of its
/// longhands or a shorthand whose every longhand `a` sets.
pub fn covers_property(a: &str, b: &str) -> bool {
    if a == b {
        return false;
    }
    let of = longhands_of(a);
    if of.iter().any(|x| x == b) {
        return true;
    }
    let sub = longhands_of(b);
    !sub.is_empty() && sub.iter().all(|x| of.iter().any(|y| y == x))
}

/// `isOtherThanColor(value)`: whether css-tree reads the value, and
/// `<color>` does not match it.
pub fn is_other_than_color(value: &str) -> bool {
    let Ok(ast) = parse_value(value, false) else { return false };
    Lexer::base().match_type("color", &ast).map_or(false, |r| r.error.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// css-tree's `lexer.matchType('color', …)` answers, recorded from Node.
    #[test]
    fn colors_as_css_tree_reads_them() {
        for (v, other) in [
            ("red", false),
            ("RED", false),
            ("currentcolor", false),
            ("#fff", false),
            ("#ffff", false),
            ("#12345", true),
            ("inherit", true),
            ("10px", true),
            ("red blue", true),
            ("Canvas", false),
            ("-webkit-link", false),
            ("transparent", false),
            ("  red  ", false),
            ("ActiveBorder", true),
            ("rebeccapurple", false),
            ("#FFF", false),
        ] {
            assert_eq!(is_other_than_color(v), other, "{v}");
        }
        assert!(is_property("color-scheme"));
        assert!(covers_property("border", "border-top-color"));
        assert!(covers_property("border", "border-top"));
        assert!(!covers_property("overflow", "overflow-wrap"));
        assert!(!covers_property("transform", "transform-origin"));
        assert!(longhands_of("color").is_empty());
        assert!(!is_property("colorPrimary"));
    }
}

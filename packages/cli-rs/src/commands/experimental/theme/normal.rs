//! The editor's word readers the theme commands share: ports of
//! api/theme-edit/_normal.mjs `typoLimit`, `typoNear`, `typoOf` and
//! `booleanWord`.

use crate::text::levenshtein::levenshtein_within;

fn js_trim_lower(s: &str) -> String {
    s.trim_matches(crate::cli::format::js_ws).to_lowercase()
}

/// `typoLimit(typed)`: the edits a typo of a word may hold.
pub fn typo_limit(typed: &str) -> usize {
    let t = typed.trim_matches(crate::cli::format::js_ws);
    let n = t.trim_start_matches('-').encode_utf16().count();
    if n < 4 {
        0
    } else if n <= 5 {
        1
    } else {
        2
    }
}

/// `typoNear(typed, word)`: `word` is within the typo limit of `typed`.
pub fn typo_near(typed: &str, word: &str) -> bool {
    let t = js_trim_lower(typed);
    let limit = typo_limit(&t);
    levenshtein_within(&t, &js_trim_lower(word), limit, true) <= limit
}

/// `/^[a-z][a-z-]{3,}$/`.
fn plain_word(w: &str) -> bool {
    let mut chars = w.chars();
    matches!(chars.next(), Some('a'..='z')) && w.len() >= 4 && chars.all(|c| c.is_ascii_lowercase() || c == '-')
}

/// `typoOf(typed, word)`: both plain words of four letters or more, near.
pub fn typo_of(typed: &str, word: &str) -> bool {
    let t = js_trim_lower(typed);
    let w = js_trim_lower(word);
    plain_word(&t) && plain_word(&w) && typo_near(&t, &w)
}

/// `booleanWord(word)`: yes, no, or neither.
pub fn boolean_word(word: Option<&str>) -> Option<bool> {
    let w = js_trim_lower(word.unwrap_or(""));
    const YES: [&str; 5] = ["true", "yes", "y", "on", "1"];
    const NO: [&str; 5] = ["false", "no", "n", "off", "0"];
    if YES.contains(&w.as_str()) {
        return Some(true);
    }
    if NO.contains(&w.as_str()) {
        return Some(false);
    }
    let mut read: Vec<bool> = Vec::new();
    for x in YES.iter().chain(NO.iter()).filter(|x| x.len() > 3 && typo_near(&w, x)) {
        let yes = YES.contains(x);
        if !read.contains(&yes) {
            read.push(yes);
        }
    }
    if read.len() == 1 {
        Some(read[0])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typos() {
        assert!(typo_of("lsit", "list"));
        assert!(typo_of("remve", "remove"));
        assert!(!typo_of("ls", "list"));
        assert_eq!(boolean_word(Some("ture")), Some(true));
        assert_eq!(boolean_word(Some("maybe")), None);
    }
}

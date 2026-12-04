//! Search's reading of keywords and query words that name another entry
//! (`_named-keywords.mjs`). A component or hook doc's declared keyword that
//! is exactly another entry's whole name points the reader at that entry, so
//! search does not count it as a match, unless the entry's own description
//! uses the word too or the other entry belongs with it. The view also marks
//! the catalog `ownEvidence`, and gives each doc that opens a level the docs
//! beneath it (`_summarizes`).

use super::cand::{js_str, Candidate};
use super::words::{alnum_runs, joined, lower, plural_of};
use crate::json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// A joined word with its plural or singular, by search's plural rule.
fn forms(word: &str) -> Vec<String> {
    let mut out = vec![word.to_string()];
    for plural in [format!("{word}s"), format!("{word}es")] {
        if plural_of(&plural, word) {
            out.push(plural);
        }
    }
    let n = word.len();
    for cut in [1, 2] {
        let single = if n >= cut { &word[..n - cut] } else { "" };
        if plural_of(word, single) {
            out.push(single.to_string());
        }
    }
    out
}

/// Whether a joined word is a run of adjacent words of a text.
fn in_words(words: &[String], word: &str) -> bool {
    for i in 0..words.len() {
        if !word.starts_with(words[i].as_str()) {
            continue;
        }
        let mut at = 0;
        let mut j = i;
        while j < words.len() && word[at..].starts_with(words[j].as_str()) {
            at += words[j].len();
            if at == word.len() {
                return true;
            }
            j += 1;
        }
    }
    false
}

fn str_field(c: &Value, key: &str) -> Option<String> {
    match c.get(key) {
        None | Some(Value::Null) => None,
        Some(v) => Some(js_str(v)),
    }
}

/// Whether two entries belong together: one is the other's family, they
/// share a family, or one is the other's hook.
fn related(a: &Value, b: &Value) -> bool {
    let (an, bn) = (str_field(a, "name").unwrap_or_default(), str_field(b, "name").unwrap_or_default());
    let (af, bf) = (str_field(a, "_family"), str_field(b, "_family"));
    if let Some(af) = af.as_deref().filter(|f| !f.is_empty()) {
        if af == bn || Some(af) == bf.as_deref() {
            return true;
        }
    }
    if bf.as_deref() == Some(an.as_str()) {
        return true;
    }
    let (x, y) = (joined(&an), joined(&bn));
    x == format!("use{y}") || y == format!("use{x}")
}

fn declaring(c: &Value) -> bool {
    matches!(c.get("domain").and_then(|d| d.as_str()), Some("component" | "hook"))
}

fn names_of(c: &Value) -> Vec<String> {
    let mut out = vec![str_field(c, "name").unwrap_or_else(|| "undefined".into())];
    if let Some(Value::Array(a)) = c.get("aliases") {
        out.extend(a.iter().map(js_str));
    }
    out
}

/// `withoutOtherNames(all, named)`: the component and hook entries, each
/// with the keywords that name another entry left out.
pub fn without_other_names(all: &[Value], named: &[&Value]) -> Vec<Value> {
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (k, c) in named.iter().enumerate() {
        if !declaring(c) {
            continue;
        }
        for name in names_of(c) {
            let key = joined(&name);
            if key.is_empty() {
                continue;
            }
            by_name.entry(key).or_default().push(k);
        }
    }
    all.iter()
        .map(|c| {
            let Some(Value::Array(keywords)) = c.get("keywords") else { return c.clone() };
            if !declaring(c) || keywords.is_empty() {
                return c.clone();
            }
            let name = str_field(c, "name");
            let mut described: Option<Vec<String>> = None;
            let kept: Vec<Value> = keywords
                .iter()
                .filter(|keyword| {
                    let word = joined(&js_str(keyword));
                    if word.is_empty() {
                        return true;
                    }
                    let word_forms = forms(&word);
                    let mut others: Vec<&Value> = Vec::new();
                    for form in &word_forms {
                        for &k in by_name.get(form).map(|v| v.as_slice()).unwrap_or(&[]) {
                            let o = named[k];
                            if !std::ptr::eq(o, c) && str_field(o, "name") != name {
                                others.push(o);
                            }
                        }
                    }
                    if others.is_empty() {
                        return true;
                    }
                    let words = described.get_or_insert_with(|| {
                        alnum_runs(&lower(&str_field(c, "description").unwrap_or_default()))
                    });
                    if word_forms.iter().any(|f| in_words(words, f)) {
                        return true;
                    }
                    others.iter().any(|o| related(c, o))
                })
                .cloned()
                .collect();
            if kept.len() == keywords.len() {
                return c.clone();
            }
            let mut out = c.clone();
            if let Value::Object(m) = &mut out {
                m.insert("keywords".into(), Value::Array(kept));
            }
            out
        })
        .collect()
}

/// `withSummarized(all)`: each doc that opens a level holds the docs beneath
/// it (the pages under its route and their sections).
pub fn with_summarized(all: &mut [Candidate]) {
    let mut below: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, c) in all.iter().enumerate() {
        let Some(topic) = c.topic.as_deref().filter(|_| c.domain == "doc") else { continue };
        for (at, _) in topic.match_indices('/') {
            if at == 0 {
                break;
            }
            below.entry(topic[..at].to_string()).or_default().push(i);
        }
    }
    if below.is_empty() {
        return;
    }
    let lists: HashMap<String, Arc<Vec<Candidate>>> = below
        .into_iter()
        .map(|(route, ids)| (route, Arc::new(ids.iter().map(|&i| all[i].clone()).collect())))
        .collect();
    for c in all.iter_mut() {
        if c.domain != "doc" {
            continue;
        }
        if let Some(docs) = c.topic.as_deref().and_then(|t| lists.get(t)) {
            c.summarizes = Some(docs.clone());
        }
    }
}

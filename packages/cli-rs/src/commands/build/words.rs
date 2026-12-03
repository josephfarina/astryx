//! The words build's page ranker reads (`api/build/kit/words.mjs`): a
//! template's terms and families, an idea's modifiers, containers and phrase
//! pairs, and search's synonyms.

use super::js::{self, re, Regex};
use super::vocab::{stem, stopwords, SYNONYMS};
use indexmap::{IndexMap, IndexSet};
use std::sync::OnceLock;

/// A page template the kit can recommend starting from.
#[derive(Debug, Clone, Default)]
pub struct PageTemplate {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub package: String,
    pub category: String,
    pub keywords: Vec<String>,
    pub file_path: String,
    pub command: String,
    /// The template's own `isHiddenFromOverview`: never taken as the app shell.
    pub hidden: bool,
    pub is_ready: bool,
    /// The components its page composes, read from its source on first use.
    pub components_cell: std::cell::OnceCell<Vec<String>>,
}

impl PageTemplate {
    /// The components its page composes; empty when the source cannot be read.
    pub fn components(&self) -> &[String] {
        self.components_cell.get_or_init(|| match std::fs::read_to_string(&self.file_path) {
            Ok(src) if !self.file_path.is_empty() => crate::commands::template::source::components_in_source(&src),
            _ => Vec::new(),
        })
    }
}

/// A block the kit can name, as search names a block result.
#[derive(Debug, Clone, Default)]
pub struct BlockTemplate {
    pub name: String,
    pub package: String,
    pub display_name: String,
    pub description: String,
    pub command: String,
    pub is_ready: bool,
}

/// A component, as the ranker reads it.
#[derive(Debug, Clone, Default)]
pub struct ComponentWords {
    pub name: String,
    pub keywords: Vec<String>,
    /// The category its own doc files it under, e.g. `Table & List`.
    pub category: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdeaKind {
    Page,
    Part,
    Edit,
}

pub const SHELL_FAMILY: &str = "Shell";

pub fn head_end() -> &'static Regex {
    re(
        r":|,|;|\(|\s[-\u2013\u2014]\s|\b(?:with|showing|listing|for|that|where|plus|including|containing|featuring|which|to|from|of)\b",
        "i",
    )
}

pub fn container_phrase() -> &'static Regex {
    re(r"\b(?:in|inside|within)\s+(?:a|an|the)\s+([a-z-]+)(?:\s+([a-z-]+))?", "i")
}

pub fn phrase_end() -> &'static Regex {
    re(r"[^a-z0-9\s-]+|\s(?:and|or|with|for|of|to|in|on|at|by|from|the|a|an|plus)\s", "")
}

const OVERLAY_FRAMES: &[&str] = &["modal", "dialog", "drawer", "sheet", "popup", "overlay"];

fn is_content_word(t: &str) -> bool {
    t.len() >= 2 && (t == "side" || !stopwords().contains(t))
}

/// Content terms of a text: lowercase alphanumeric words, stopwords removed,
/// stemmed.
pub fn terms(text: &str) -> Vec<String> {
    js::alnum_runs(&js::lower(text))
        .into_iter()
        .filter(|t| is_content_word(t))
        .map(|t| stem(&t))
        .collect()
}

/// The terms of an idea that only ever modify another word, each with the
/// words it modifies.
pub fn modifiers_of(query: &str) -> IndexMap<String, IndexSet<String>> {
    let mut heads = IndexSet::new();
    let mut modifiers: IndexMap<String, IndexSet<String>> = IndexMap::new();
    for phrase in js::split(&js::lower(query), phrase_end()) {
        let words = terms(&phrase);
        for (i, w) in words.iter().enumerate() {
            if i == words.len() - 1 {
                heads.insert(w.clone());
            } else {
                modifiers.entry(w.clone()).or_default().insert(words[i + 1].clone());
            }
        }
    }
    for h in &heads {
        modifiers.shift_remove(h);
    }
    modifiers
}

/// Adjacent term pairs the texts name, "a b".
pub fn pairs_of(texts: &[&str]) -> IndexSet<String> {
    let mut pairs = IndexSet::new();
    for text in texts {
        for phrase in js::split(&js::lower(text), phrase_end()) {
            let words = terms(&phrase);
            for i in 1..words.len() {
                pairs.insert(format!("{} {}", words[i - 1], words[i]));
            }
        }
    }
    pairs
}

/// The overlay frames a text names in a container phrase ("in a modal").
pub fn containers_of(query: &str) -> IndexSet<String> {
    let mut found = IndexSet::new();
    let r = container_phrase();
    for m in r.find_iter(query) {
        let g1 = m.group(1).map(|g| &query[g]).unwrap_or("");
        let g2 = m.group(2).map(|g| &query[g]).unwrap_or("");
        for t in terms(&format!("{g1} {g2}")) {
            if OVERLAY_FRAMES.contains(&t.as_str()) {
                found.insert(t);
            }
        }
    }
    found
}

/// Lowercase alphanumeric words joined by single spaces.
pub fn normalized(text: &str) -> String {
    js::alnum_runs(&js::lower(text)).join(" ")
}

/// Stemmed synonym lookup built from search's vocabulary, both directions.
pub fn synonyms_of() -> &'static IndexMap<String, IndexSet<String>> {
    static S: OnceLock<IndexMap<String, IndexSet<String>>> = OnceLock::new();
    S.get_or_init(|| {
        let mut index: IndexMap<String, IndexSet<String>> = IndexMap::new();
        let mut add = |a: String, b: String| {
            index.entry(a).or_default().insert(b);
        };
        for (key, values) in SYNONYMS {
            let k = stem(key);
            for value in values.iter() {
                let v = stem(value);
                add(k.clone(), v.clone());
                add(v.clone(), k.clone());
                for other in values.iter() {
                    if other != value {
                        add(v.clone(), stem(other));
                    }
                }
            }
        }
        index
    })
}

/// A template's family: its category before " - ", trimmed.
pub fn family_of(page: &PageTemplate) -> String {
    js_trim(page.category.split(" - ").next().unwrap_or(""))
}

/// `String#trim` (JS whitespace).
pub fn js_trim(s: &str) -> String {
    s.trim_matches(|c: char| crate::cli::format::js_ws(c)).to_string()
}

/// Family words, from the templates' own ids: a word in the ids of two or
/// more templates of one family, plus the family's name when a template
/// carries it. Each word maps to its family.
pub fn family_words_of(pages: &[PageTemplate]) -> IndexMap<String, String> {
    let mut id_words: IndexMap<String, IndexMap<String, usize>> = IndexMap::new();
    for page in pages {
        let family = family_of(page);
        let counts = id_words.entry(family).or_default();
        let mut seen = IndexSet::new();
        for w in page.name.split('-') {
            if !seen.insert(w) {
                continue;
            }
            if js::len16(w) >= 3 {
                *counts.entry(stem(w)).or_insert(0) += 1;
            }
        }
    }
    let mut family_of_word = IndexMap::new();
    for (family, counts) in &id_words {
        let mut heads: Vec<String> = counts.iter().filter(|(_, c)| **c >= 2).map(|(w, _)| w.clone()).collect();
        let norm = normalized(family);
        let name = norm.split(' ').last().unwrap_or("").to_string();
        if js::len16(&name) >= 3 && counts.contains_key(&stem(&name)) {
            heads.push(stem(&name));
        }
        for head in heads {
            family_of_word.entry(head).or_insert_with(|| family.clone());
        }
    }
    family_of_word
}

/// Whether a ranked template can be the app shell: a template of the Shell
/// family that is not kept off the gallery (`isAppShell`).
pub fn is_app_shell(page: Option<&super::rank::RankedPage>) -> bool {
    page.map(|p| p.family == SHELL_FAMILY && !p.hidden).unwrap_or(false)
}

/// A place phrase: a preposition of place, then a determiner ("above the
/// table", "into my dashboard").
pub fn place_phrase() -> &'static Regex {
    re(
        r"\b(?:to|into|onto|in|inside|within|on|above|below|beside|under|next to)\s+(?:the|a|an|my|our|this|each|every|existing)\b",
        "i",
    )
}

/// A template's keywords as the units a request can match (`keywordUnits`):
/// each keyword's words, as the reader reads them, joined by single spaces.
pub fn keyword_units(keywords: &[String], read: impl Fn(&str) -> Vec<String>) -> Vec<String> {
    keywords.iter().map(|k| read(k).join(" ")).filter(|u| !u.is_empty()).collect()
}

/// The phrase units (two or more words) a request names, in order
/// (`phrasesIn`); with `one_word`, a one-word unit counts too.
pub fn phrases_in<'a>(words: &[String], units: impl IntoIterator<Item = &'a String>, one_word: bool) -> IndexSet<String> {
    let text = format!(" {} ", words.join(" "));
    let mut found = IndexSet::new();
    for unit in units {
        if (one_word || unit.contains(' ')) && text.contains(&format!(" {unit} ")) {
            found.insert(unit.clone());
        }
    }
    found
}

/// The words a template's keyword units give an idea (`keywordWordsFor`):
/// each one-word keyword, and every word of each phrase the idea names.
pub fn keyword_words_for(units: &[String], words: &[String]) -> Vec<String> {
    let named = phrases_in(words, units.iter(), false);
    units
        .iter()
        .flat_map(|unit| {
            if !unit.contains(' ') {
                vec![unit.clone()]
            } else if named.contains(unit) {
                unit.split(' ').map(str::to_string).collect()
            } else {
                Vec::new()
            }
        })
        .collect()
}

/// What each frame of an idea holds (`framesOf`): frame term -> the terms
/// that name what sits in it.
pub fn frames_of(query: &str) -> IndexMap<String, IndexSet<String>> {
    let mut held: IndexMap<String, IndexSet<String>> = IndexMap::new();
    for m in container_phrase().find_iter(query) {
        let g1 = m.group(1).map(|g| &query[g]).unwrap_or("");
        let g2 = m.group(2).map(|g| &query[g]).unwrap_or("");
        let inside = terms(&format!("{g1} {g2}"));
        let frames: Vec<&String> = inside.iter().filter(|t| OVERLAY_FRAMES.contains(&t.as_str())).collect();
        if frames.is_empty() {
            continue;
        }
        let before = js::split(&js::lower(&query[..m.start()]), phrase_end());
        let lead = terms(before.last().map(|s| s.as_str()).unwrap_or(""));
        let mut holds: IndexSet<String> = IndexSet::new();
        if let Some(l) = lead.last() {
            holds.insert(l.clone());
        }
        for t in &inside {
            if !OVERLAY_FRAMES.contains(&t.as_str()) {
                holds.insert(t.clone());
            }
        }
        for f in frames {
            let set = held.entry(f.clone()).or_default();
            for t in &holds {
                set.insert(t.clone());
            }
        }
    }
    held
}

/// The parts of a page template its name and descriptor words come from.
#[derive(Debug, Clone, Default)]
pub struct NamedTemplate {
    pub name: String,
    pub display_name: String,
    pub category: String,
    pub keywords: Vec<String>,
    pub description: String,
}

impl From<&PageTemplate> for NamedTemplate {
    fn from(p: &PageTemplate) -> Self {
        NamedTemplate {
            name: p.name.clone(),
            display_name: p.display_name.clone(),
            category: p.category.clone(),
            keywords: p.keywords.clone(),
            description: p.description.clone(),
        }
    }
}

/// The fewest letters a slipped word has before it can be read as a name.
const SLIP_MIN_LENGTH: usize = 6;

/// Whether a typed name is a name with two neighbouring letters swapped.
fn swaps_two(typed: &str, name: &str) -> bool {
    let t: Vec<u16> = typed.encode_utf16().collect();
    let n: Vec<u16> = name.encode_utf16().collect();
    if t.len() != n.len() {
        return false;
    }
    let diff: Vec<usize> = (0..t.len()).filter(|&i| t[i] != n[i]).collect();
    diff.len() == 2 && diff[1] == diff[0] + 1 && t[diff[0]] == n[diff[1]] && t[diff[1]] == n[diff[0]]
}

/// Every stemmed word the page templates' own descriptors use.
fn descriptor_words_of(pages: &[NamedTemplate]) -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    for p in pages {
        let mut parts: Vec<&str> = vec![&p.name, &p.display_name, &p.category];
        parts.extend(p.keywords.iter().map(|s| s.as_str()));
        parts.push(&p.description);
        for w in js::alnum_runs(&js::lower(&parts.join(" "))) {
            set.insert(stem(&w));
        }
    }
    set
}

/// `[A-Za-z0-9]+(?:[-_][A-Za-z0-9]+)*` tokens with their byte offsets.
fn name_tokens(text: &str) -> Vec<(usize, &str)> {
    let r = re(r"[A-Za-z0-9]+(?:[-_][A-Za-z0-9]+)*", "");
    r.find_iter(text).map(|m| (m.start(), &text[m.start()..m.end()])).collect()
}

fn plain_words(s: &str) -> Vec<String> {
    js::lower(s).split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit())).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// `readNames(idea, pages)`: an idea with every run of its words that names a
/// page template written as that template's own words.
pub fn read_names(idea: &str, pages: &[NamedTemplate]) -> String {
    use crate::text::suggest_order::{match_whole_name, name_words as fold_words};
    let text = idea;
    let names: Vec<String> = pages.iter().map(|p| p.name.clone()).collect();
    let known = descriptor_words_of(pages);
    let tokens = name_tokens(text);
    let longest = names.iter().map(|n| n.split('-').count()).max().unwrap_or(1).max(1);
    let mut out = String::new();
    let mut at = 0usize;
    let mut i = 0usize;
    while i < tokens.len() {
        let mut matched = 0usize;
        let mut name: Option<String> = None;
        let mut n = longest.min(tokens.len() - i);
        while n >= 1 && name.is_none() {
            let run = &tokens[i..i + n];
            let gaps = run.windows(2).all(|w| {
                let between = &text[w[0].0 + w[0].1.len()..w[1].0];
                !between.is_empty() && between.chars().all(crate::cli::format::js_ws)
            });
            if gaps {
                let typed = run.iter().map(|t| t.1).collect::<Vec<_>>().join(" ");
                if let Some(found) = match_whole_name(&typed, &names) {
                    let name_words: Vec<&str> = found.split('-').collect();
                    let words = plain_words(&typed);
                    let typed_fold = fold_words(&typed).join("");
                    let name_fold = fold_words(found).join("");
                    let same_words = words.len() == name_words.len() && typed_fold == name_fold;
                    let slipped: Vec<&String> = words.iter().filter(|w| !name_words.contains(&w.as_str())).collect();
                    let joined = words.len() < name_words.len();
                    let skip = same_words
                        || (!joined && slipped.iter().any(|w| known.contains(&stem(w))))
                        || (typed_fold != name_fold
                            && (!swaps_two(&typed_fold, &name_fold) || slipped.iter().any(|w| js::len16(w) < SLIP_MIN_LENGTH)));
                    if !skip {
                        name = Some(found.to_string());
                        matched = n;
                    }
                }
            }
            n -= 1;
        }
        let Some(name) = name else {
            i += 1;
            continue;
        };
        let first = tokens[i];
        let last = tokens[i + matched - 1];
        out.push_str(&text[at..first.0]);
        out.push_str(&name.split('-').collect::<Vec<_>>().join(" "));
        at = last.0 + last.1.len();
        i += matched;
    }
    out.push_str(&text[at..]);
    out
}

/// `readNames` over the project's ready page templates.
pub fn read_page_names(idea: &str, pages: &[PageTemplate]) -> String {
    let named: Vec<NamedTemplate> = pages.iter().map(NamedTemplate::from).collect();
    read_names(idea, &named)
}

//! Port of `api/discover/search/search.mjs`: free-text search over every item
//! and package discover knows, ranked by search's own scoring, so a query
//! reads the same way here as in `astryx search` (synonyms, stems, typos,
//! words in any order). Always a list (`discover.search`).

use super::model::{DResult, DiscoverError, InstalledPackage, DISCOVER_KINDS};
use super::util::{js_sort_by, len16, levenshtein, lower, slice16};
use crate::commands::search::cand::Candidate;
use crate::commands::search::score::{score_query, QueryCtx};
use crate::commands::search::words::{
    has_ws, phrase_words, spell_identifiers, stem, synonym_index, tokenize_query, word_forms, words_of, SEARCH_DOMAINS,
};
use crate::json::{Map, Value};
use std::collections::HashMap;

/// One thing discover can find: a package, or an item it adds.
#[derive(Clone, Debug, Default)]
pub struct SearchItem {
    pub package: String,
    pub kind: String,
    pub name: String,
    pub installed: bool,
    pub title: Option<String>,
    pub summary: Option<String>,
    pub keywords: Option<Vec<String>>,
    pub description: Option<String>,
    pub package_description: Option<String>,
}

#[derive(Clone, Copy)]
struct Score {
    matched: usize,
    total: usize,
    score: i64,
}

/// `byMatch(a, b)`.
fn by_match(a: &Score, b: &Score) -> f64 {
    let d = b.matched as f64 - a.matched as f64;
    if d != 0.0 {
        return d;
    }
    (b.score - a.score) as f64
}

fn js_trim(s: &str) -> &str {
    s.trim_matches(crate::discovery::paths::js_ws)
}

/// `queryOf(query)`.
struct Query {
    term: String,
    tokens: Vec<String>,
    words: Vec<String>,
}

fn query_of(query: &str) -> Query {
    let trimmed = js_trim(query);
    let spelled = spell_identifiers(trimmed);
    Query { term: lower(trimmed), tokens: tokenize_query(&spelled), words: phrase_words(&spelled) }
}

/// `domainOf(kind)`.
fn domain_of(kind: &str) -> &str {
    if SEARCH_DOMAINS.contains(&kind) {
        kind
    } else {
        "template"
    }
}

/// `candidateOf(item, packageText)`.
fn candidate_of(item: &SearchItem, package_text: Option<&str>) -> Candidate {
    let mut m = Map::new();
    m.insert("domain".into(), domain_of(&item.kind).into());
    m.insert("name".into(), item.name.clone().into());
    let aliases: Vec<Value> = item.title.iter().map(|t| Value::String(t.clone())).collect();
    m.insert("aliases".into(), Value::Array(aliases));
    m.insert(
        "keywords".into(),
        Value::Array(item.keywords.iter().flatten().map(|k| Value::String(k.clone())).collect()),
    );
    m.insert("weakKeywords".into(), Value::Array(words_of(&item.name).into_iter().map(Value::String).collect()));
    let description = item.summary.clone().or_else(|| item.description.clone()).unwrap_or_default();
    m.insert("description".into(), description.into());
    m.insert("prose".into(), Value::Array(package_text.iter().map(|p| Value::String(p.to_string())).collect()));
    Candidate::from_json(&Value::Object(m))
}

/// `rank(item, words)`.
fn rank(ctx: &mut QueryCtx, item: &SearchItem) -> Option<Score> {
    let own = score_query(ctx, &candidate_of(item, None), false).0?;
    let own = Score { matched: own.matched, total: own.total, score: own.score };
    let with_package = match &item.package_description {
        Some(text) if item.kind != "package" && own.matched < own.total => score_query(ctx, &candidate_of(item, Some(text)), false)
            .0
            .map(|h| Score { matched: h.matched, total: h.total, score: h.score }),
        _ => None,
    };
    Some(match with_package {
        Some(w) if by_match(&w, &own) < 0.0 => w,
        _ => own,
    })
}

/// `letterCounts(word)`: by code point.
fn letter_counts(word: &str) -> HashMap<char, usize> {
    let mut counts = HashMap::new();
    for c in word.chars() {
        *counts.entry(c).or_insert(0) += 1;
    }
    counts
}

/// `sharedLetters(counts, text)`.
fn shared_letters(counts: &HashMap<char, usize>, text: &str) -> usize {
    let mut left = counts.clone();
    let mut shared = 0;
    for c in text.chars() {
        if let Some(n) = left.get_mut(&c) {
            if *n > 0 {
                shared += 1;
                *n -= 1;
            }
        }
    }
    shared
}

/// `mayMatch(words)`: a cheap test that rules out an item no word can reach,
/// before the full ranking runs.
struct MayMatch {
    all: bool,
    prefixes: Vec<String>,
    fuzzy: bool,
    typed: Vec<(String, HashMap<char, usize>)>,
}

impl MayMatch {
    fn new(q: &Query) -> MayMatch {
        if q.tokens.is_empty() {
            return MayMatch { all: true, prefixes: vec![], fuzzy: false, typed: vec![] };
        }
        let mut prefixes: Vec<String> = vec![];
        let mut synonyms: Vec<String> = vec![];
        let index = synonym_index();
        for token in &q.tokens {
            let joined_token: String = token.chars().filter(|c| *c != '-' && *c != '_').collect();
            let alike: Vec<String> = index.get(token).cloned().unwrap_or_default();
            synonyms.extend(alike.iter().cloned());
            let mut words: Vec<String> = vec![];
            for w in std::iter::once(token.clone()).chain([joined_token]).chain(alike) {
                if !words.contains(&w) {
                    words.push(w);
                }
            }
            for word in words {
                let mut forms = vec![word.clone(), stem(&word)];
                forms.extend(word_forms(&word));
                for form in forms {
                    let prefix = slice16(&form, 3.max(len16(&form).saturating_sub(1)));
                    if !prefixes.contains(&prefix) {
                        prefixes.push(prefix);
                    }
                }
            }
        }
        let fuzzy = q.tokens.len() <= 1 || !has_ws(&q.term);
        let typed = std::iter::once(&q.term)
            .chain(q.tokens.iter())
            .chain(synonyms.iter())
            .map(|w| lower(w))
            .filter(|w| len16(w) >= 5)
            .map(|w| {
                let letters = letter_counts(&w);
                (w, letters)
            })
            .collect();
        MayMatch { all: false, prefixes, fuzzy, typed }
    }

    /// `nearLength(text)`: within three edits of a typed word means within
    /// three letters of its length and sharing all but three of its letters.
    fn near_length(&self, text: Option<&str>) -> bool {
        let Some(text) = text else { return false };
        if len16(text) < 5 {
            return false;
        }
        let low = lower(text);
        let n = len16(&low) as i64;
        self.typed.iter().any(|(word, letters)| {
            let m = len16(word) as i64;
            (n - m).abs() <= 3 && shared_letters(letters, &low) as i64 >= n.max(m) - 3
        })
    }

    fn test(&self, item: &SearchItem) -> bool {
        if self.all {
            return true;
        }
        let mut parts: Vec<&str> = vec![];
        for s in [Some(&item.name), item.title.as_ref(), item.summary.as_ref(), item.description.as_ref(), item.package_description.as_ref()]
            .into_iter()
            .flatten()
        {
            if !s.is_empty() {
                parts.push(s);
            }
        }
        for k in item.keywords.iter().flatten() {
            if !k.is_empty() {
                parts.push(k);
            }
        }
        let text = lower(&parts.join("\n"));
        if self.prefixes.iter().any(|p| text.contains(p.as_str())) {
            return true;
        }
        self.fuzzy
            && (self.near_length(Some(&item.name))
                || self.near_length(item.title.as_deref())
                || item.keywords.iter().flatten().any(|k| self.near_length(Some(k))))
    }
}

fn kind_order(kind: &str) -> f64 {
    if kind == "package" {
        return 0.0;
    }
    DISCOVER_KINDS.iter().position(|k| *k == kind).map(|i| (i + 1) as f64).unwrap_or(-1.0)
}

/// `rankItems(items, words, {type, only})`.
fn rank_items(items: Vec<SearchItem>, q: &Query, type_: Option<&str>, only: Option<&str>) -> Vec<(SearchItem, Score)> {
    let may = MayMatch::new(q);
    let mut ctx = QueryCtx::new(&q.term, q.tokens.clone(), q.words.clone());
    let mut scored: Vec<(SearchItem, Score)> = items
        .into_iter()
        .filter(|item| type_.is_none_or(|t| item.kind == t))
        .filter(|item| may.test(item))
        .filter(|item| match only {
            Some("installed") => item.installed,
            Some("available") => !item.installed,
            _ => true,
        })
        .filter_map(|item| rank(&mut ctx, &item).map(|s| (item, s)))
        .collect();
    js_sort_by(&mut scored, |(a, sa), (b, sb)| {
        let d = by_match(sa, sb);
        if d != 0.0 {
            return d;
        }
        let d = b.installed as i32 as f64 - a.installed as i32 as f64;
        if d != 0.0 {
            return d;
        }
        let d = kind_order(&a.kind) - kind_order(&b.kind);
        if d != 0.0 {
            return d;
        }
        let d = super::util::ord_to_num(crate::text::compare_text::compare_text(&a.package, &b.package));
        if d != 0.0 {
            return d;
        }
        super::util::ord_to_num(crate::text::compare_text::compare_text(&a.name, &b.name))
    });
    let every: Vec<(SearchItem, Score)> = scored.iter().filter(|(_, s)| s.matched >= s.total).cloned().collect();
    if every.is_empty() {
        scored
    } else {
        every
    }
}

/// `answersAny(packages, query, {items, type})`: whether `search` would list
/// any match. The cut after the ranking keeps the items that match every word
/// when there are some, so the list is empty exactly when no item matches.
pub fn answers_any(packages: &[InstalledPackage], query: &str, items: Vec<SearchItem>, type_: Option<&str>) -> bool {
    if js_trim(query).is_empty() {
        return false;
    }
    let q = query_of(query);
    let may = MayMatch::new(&q);
    let mut ctx = QueryCtx::new(&q.term, q.tokens.clone(), q.words.clone());
    installed_components_of(packages)
        .into_iter()
        .chain(items)
        .any(|item| type_.is_none_or(|t| item.kind == t) && may.test(&item) && rank(&mut ctx, &item).is_some())
}

/// `installedComponentsOf(packages)`.
fn installed_components_of(packages: &[InstalledPackage]) -> Vec<SearchItem> {
    packages
        .iter()
        .flat_map(|p| {
            p.components.iter().map(move |name| SearchItem {
                package: p.name.clone(),
                kind: "component".into(),
                name: name.clone(),
                installed: true,
                ..Default::default()
            })
        })
        .collect()
}

/// `search(packages, query, {items, type, only, limit})`.
pub fn search(
    packages: &[InstalledPackage],
    query: &str,
    items: Vec<SearchItem>,
    type_: Option<&str>,
    only: Option<&str>,
    limit: Option<usize>,
) -> DResult<Value> {
    if js_trim(query).is_empty() {
        return Err(DiscoverError::new(
            "A search query is required",
            vec![("astryx discover button".into(), "example".into())],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    let low = lower(query);
    let q = query_of(query);
    let installed = installed_components_of(packages);
    let mut all = installed.clone();
    all.extend(items);
    let ranked = rank_items(all, &q, type_, only);
    if !ranked.is_empty() {
        let total = ranked.len();
        let matches: Vec<Value> = ranked
            .iter()
            .take(limit.unwrap_or(usize::MAX))
            .map(|(i, _)| {
                let mut m = Map::new();
                m.insert("package".into(), i.package.clone().into());
                m.insert("component".into(), i.name.clone().into());
                m.insert("kind".into(), i.kind.clone().into());
                m.insert("installed".into(), i.installed.into());
                if let Some(t) = i.title.clone().filter(|t| !t.is_empty()) {
                    m.insert("title".into(), t.into());
                }
                if let Some(t) = i.summary.clone().filter(|t| !t.is_empty()) {
                    m.insert("summary".into(), t.into());
                }
                if i.kind == "icon-set" {
                    m.insert("experimental".into(), true.into());
                }
                Value::Object(m)
            })
            .collect();
        let shown = matches.len();
        let mut data = Map::new();
        data.insert("query".into(), query.into());
        data.insert("matches".into(), Value::Array(matches));
        if shown < total {
            data.insert("total".into(), crate::json::num(total as f64));
        }
        let mut r = Map::new();
        r.insert("type".into(), "discover.search".into());
        r.insert("data".into(), Value::Object(data));
        return Ok(Value::Object(r));
    }
    let mut fuzzy: Vec<(String, String, usize)> = installed
        .into_iter()
        .map(|i| {
            let d = levenshtein(&low, &lower(&i.name));
            (i.package, i.name, d)
        })
        .filter(|x| x.2 <= 3)
        .collect();
    fuzzy.sort_by_key(|x| x.2);
    fuzzy.truncate(5);
    if !fuzzy.is_empty() {
        return Err(DiscoverError::new(
            format!("\"{query}\" not found"),
            fuzzy.into_iter().map(|(p, n, _)| (format!("{p}/{n}"), "similar name".into())).collect(),
            "ERR_NOT_FOUND",
        ));
    }
    Err(DiscoverError::new(format!("\"{query}\" not found in any package"), vec![], "ERR_NOT_FOUND"))
}

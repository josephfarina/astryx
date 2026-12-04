//! The lexical ranker (`_lexical.mjs` `rankLexical`) and the result shape
//! (`_result.mjs` `toResult`).

use super::cand::Candidate;
use super::score::*;
use super::words::*;
use crate::json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// One search result, with the fields ranking reads kept typed.
#[derive(Debug, Clone)]
pub struct SearchResult {
    pub domain: String,
    pub name: String,
    pub package: Option<String>,
    pub section: Option<String>,
    pub score: i64,
    pub reason: String,
    pub matched: usize,
    pub total: usize,
    /// Index of the candidate in the catalog.
    pub cand: usize,
    pub description: String,
}

/// `toResult(candidate, ...)` as JSON, key order as the JS spread builds it.
pub fn result_json(r: &SearchResult, c: &Candidate, outside: bool) -> Value {
    let mut m = Map::new();
    let s = |x: &str| Value::String(x.to_string());
    m.insert("domain".into(), s(&c.domain));
    m.insert("name".into(), s(c.result_name()));
    if let Some(p) = &c.package {
        m.insert("package".into(), s(p));
    }
    m.insert("score".into(), Value::from(r.score));
    m.insert("reason".into(), s(&r.reason));
    m.insert("description".into(), s(&r.description));
    match c.domain.as_str() {
        "component" => {
            if let Some(i) = &c.import {
                m.insert("import".into(), s(i));
            }
            m.insert(
                "command".into(),
                s(&c.command.clone().unwrap_or_else(|| format!("astryx component {}", c.name))),
            );
            if let Some(d) = &c.deprecated {
                m.insert("deprecated".into(), d.clone());
            }
        }
        "hook" => {
            if let Some(i) = &c.import {
                m.insert("import".into(), s(i));
            }
            m.insert("command".into(), s(&format!("astryx hook {}", c.name)));
        }
        "doc" => {
            m.insert("name".into(), s(c.topic.as_deref().unwrap_or(&c.name)));
            if let Some(sec) = c.section.as_deref().filter(|x| !x.is_empty()) {
                m.insert("section".into(), s(sec));
            }
            if let Some(t) = &c.title {
                m.insert("title".into(), s(t));
            }
            m.insert("command".into(), s(&c.command.clone().unwrap_or_else(|| format!("astryx docs {}", c.name))));
            if let Some(p) = c.parent.as_deref().filter(|x| !x.is_empty()) {
                m.insert("parent".into(), s(p));
            }
        }
        "template" => {
            if let Some(d) = c.display_name.as_ref() {
                m.insert("displayName".into(), d.clone());
            }
            if let Some(k) = c.kind.as_ref() {
                m.insert("kind".into(), k.clone());
            }
            let kind = c.kind.as_ref().map(super::cand::js_str).unwrap_or_else(|| "undefined".into());
            m.insert(
                "command".into(),
                s(&format!("astryx template {} --type {}", c.command_name.as_deref().unwrap_or(&c.name), kind)),
            );
            m.insert("isReady".into(), Value::Bool(!c.not_ready));
        }
        "theme" => {
            if let Some(d) = c.display_name.as_ref() {
                m.insert("displayName".into(), d.clone());
            }
            let verb = if outside { "eject" } else { "add" };
            m.insert("command".into(), s(&format!("astryx theme {verb} {}", c.name)));
        }
        _ => {}
    }
    Value::Object(m)
}

/// `namesWhole(candidate, term)`.
pub fn names_whole(c: &Candidate, term: &str) -> bool {
    let nospace = strip_ws(term);
    std::iter::once(&c.name).chain(c.aliases.iter()).any(|n| {
        let l = lower(n);
        l == term || (c.domain != "doc" && !has_ws_us_dash(&l) && l == nospace)
    })
}

/// The catalog a ranking reads.
pub struct Catalog {
    pub all: Vec<Candidate>,
    /// Whether the gather read the components (`searchedComponents`).
    pub searched_components: bool,
    pub outside: bool,
    pub core_skipped: Option<String>,
    /// Search's reading (`ownEvidence`, set by the search view).
    pub own_evidence: bool,
}

/// The lexical response, typed. Results are identified by their candidate
/// (`SearchResult::cand`): each candidate gives at most one result.
#[derive(Clone)]
pub struct Lexical {
    pub query: String,
    pub match_count: usize,
    pub results: Vec<SearchResult>,
    /// Entries whose name the query writes, which lead (`namedLeadsOf`).
    pub leads: HashSet<usize>,
    /// Each part's result mapped to its family root's (`rootLeadsOf`).
    pub root_leads: HashMap<usize, usize>,
    /// Parts whose root leads them only inside their run (`weakRootsOf`).
    pub weak_roots: HashSet<usize>,
    /// Each part whose root moved directly before it (`movedRootsOf`).
    pub moved_roots: HashMap<usize, usize>,
}

pub struct Ranked {
    result: SearchResult,
    priority: u8,
    key: f64,
    alias: Alias,
    alias_words: usize,
    span: Option<(usize, usize)>,
    word: Option<(usize, usize)>,
    /// Each content token's hit, as `scoreQuery` scored it.
    hits: Vec<(String, Option<Hit>)>,
}

/// `localeCompare` (ICU root collation).
pub fn locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    super::collate::compare(a, b)
}

/// The fewest words a name needs for the query to name it by writing its
/// words apart.
const SPELLED_NAME_WORDS: usize = 3;

/// `readsMentionAsWords(query)`: `/^[A-Z][\w$]*$/` on the trimmed query.
pub fn reads_mention_as_words(query: &str) -> bool {
    let t = js_trim(query);
    let b = t.as_bytes();
    !b.is_empty() && b[0].is_ascii_uppercase() && b[1..].iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'$')
}

/// `identifierReading(query, all)`: whether a one-identifier query is read
/// as its words, and the entries whose text mentions it whole.
fn identifier_reading(query: &str, all: &[Candidate]) -> (bool, HashSet<usize>) {
    let trimmed = js_trim(query);
    let term = lower(trimmed);
    let spelled = spell_identifiers(trimmed);
    let one = !has_ws(&term) && spelled != term && !all.iter().any(|c| names_whole(c, &term));
    let mentions_split = one && reads_mention_as_words(query);
    let mut mentioned = HashSet::new();
    let mut whole_hit = false;
    let mut other_hit = false;
    if one {
        let t = Term::new(&term);
        for (i, c) in all.iter().enumerate() {
            let Some(hit) = score_candidate(&t, c, Opts { mentions: mentions_split, ..Opts::new() }) else { continue };
            whole_hit = true;
            if !mentions_split || !hit.in_text {
                other_hit = true;
                break;
            }
            mentioned.insert(i);
        }
    }
    let split = one && (!whole_hit || (mentions_split && !other_hit));
    (split, if split { mentioned } else { HashSet::new() })
}

fn leaf(s: &str) -> &str {
    &s[s.rfind('/').map(|i| i + 1).unwrap_or(0)..]
}

/// `rankLexical(query, {limit}, catalog)`.
pub fn rank_lexical(query: &str, limit: usize, catalog: &Catalog) -> Lexical {
    let trimmed = js_trim(query);
    let term = lower(trimmed);
    let all = &catalog.all;
    let own_evidence = catalog.own_evidence;
    let spelled = spell_identifiers(trimmed);
    let exact = all.iter().any(|c| names_whole(c, &term));
    let (split, mentioned) = identifier_reading(query, all);
    let whole_tokens = if mentioned.is_empty() { None } else { Some(tokenize_query(&term)) };
    let whole_words = if mentioned.is_empty() { None } else { Some(phrase_words(&term)) };
    let tokens = tokenize_query(if split { &spelled } else { &term });
    let words = if exact {
        Vec::new()
    } else {
        phrase_words(if split || has_ws(&term) { &spelled } else { &term })
    };
    let query_words = phrase_words(&spelled);
    // Which typed word (split at spaces) each query word comes from.
    let typed_words: Vec<usize> = split_ws(trimmed)
        .iter()
        .enumerate()
        .flat_map(|(n, typed)| phrase_words(&spell_identifiers(typed)).into_iter().map(move |_| n))
        .collect();
    let typed_as: Vec<usize> =
        if typed_words.len() == query_words.len() { typed_words } else { (0..query_words.len()).collect() };
    // `typedAs[i]` with JS's out-of-range `undefined`.
    let typed_at = |i: isize| -> Option<usize> { if i < 0 { None } else { typed_as.get(i as usize).copied() } };
    let typed: HashSet<String> = {
        let b = query.as_bytes();
        let mut out = HashSet::new();
        let mut i = 0;
        while i < b.len() {
            if b[i].is_ascii_alphanumeric() {
                let s = i;
                while i < b.len() && b[i].is_ascii_alphanumeric() {
                    i += 1;
                }
                let w = &query[s..i];
                if w.bytes().any(|c| c.is_ascii_uppercase()) {
                    out.insert(w.to_ascii_lowercase());
                }
            } else {
                i += 1;
            }
        }
        out
    };
    let mut spans: HashMap<String, (usize, usize)> = HashMap::new();
    let mut len = query_words.len().min(MAX_RUN_WORDS);
    while len >= 1 {
        for a in 0..=query_words.len() - len {
            if len == 1 && !typed.contains(&query_words[a]) {
                continue;
            }
            let run = query_words[a..a + len].concat();
            spans.entry(run).or_insert((a, a + len));
        }
        len -= 1;
    }
    // In search's reading, a word typed as one is a run, however many words
    // it spells.
    if own_evidence {
        let mut a = 0;
        while a < typed_as.len() {
            let mut b = a;
            while b < typed_as.len() && typed_as[b] == typed_as[a] {
                b += 1;
            }
            let run = query_words[a..b].concat();
            if b - a > MAX_RUN_WORDS && !spans.contains_key(&run) {
                spans.insert(run, (a, b));
            }
            a = b;
        }
    }
    // The names a candidate goes by, or None when it goes by none.
    let names_of = |c: &Candidate| -> Option<Vec<String>> {
        if c.domain != "doc" {
            let mut v = vec![c.name.clone()];
            v.extend(c.aliases.iter().cloned());
            return Some(v);
        }
        if !own_evidence || c.topic.as_deref().is_some_and(|t| t != c.name) {
            return None;
        }
        Some(vec![c.name.clone(), leaf(&c.name).to_string()])
    };
    let word_named = |c: &Candidate| -> Option<(usize, usize)> {
        let doc = c.domain == "doc";
        for name in names_of(c).unwrap_or_default() {
            if doc && phrase_words(&spell_identifiers(&name)).len() < 2 {
                continue;
            }
            let n = joined(&name);
            let plural = format!("{n}s");
            if let Some(at) = query_words.iter().position(|w| *w == n || *w == plural) {
                return Some((at, at + 1));
            }
        }
        None
    };
    let named_span = |c: &Candidate| -> Option<(usize, usize)> {
        let doc = c.domain == "doc";
        let names = names_of(c)?;
        let mut best: Option<(usize, usize)> = None;
        for name in names {
            let n = joined(&name);
            let span = spans
                .get(&n)
                .or_else(|| spans.get(&format!("{n}s")))
                .or_else(|| if es_ending(&n) { spans.get(&format!("{n}es")) } else { None })
                .copied();
            if doc && span.is_some_and(|s| s.1 - s.0 < 2) {
                continue;
            }
            if let Some(s) = span {
                if best.is_none_or(|b| s.1 - s.0 > b.1 - b.0) {
                    best = Some(s);
                }
            }
        }
        best
    };
    let spelled_span = |c: &Candidate| -> Option<(usize, usize)> {
        let doc = c.domain == "doc";
        if doc && c.topic.as_deref().is_some_and(|t| t != c.name) {
            return None;
        }
        let names: Vec<String> = if doc {
            vec![leaf(&c.name).to_string()]
        } else {
            let mut v = vec![c.name.clone()];
            v.extend(c.aliases.iter().cloned());
            v
        };
        let mut best: Option<(usize, usize)> = None;
        for name in names {
            let words = phrase_words(&spell_identifiers(&name));
            if words.len() < SPELLED_NAME_WORDS {
                continue;
            }
            if best.is_some_and(|b| b.1 - b.0 >= words.len()) {
                continue;
            }
            if words.len() > query_words.len() {
                continue;
            }
            for a in 0..=query_words.len() - words.len() {
                let b = a + words.len();
                let run = &query_words[a..b];
                let typos: Vec<usize> =
                    (0..words.len()).filter(|&n| !same_phrase_word(&run[n], &words[n])).collect();
                let first_unit = |s: &str| s.encode_utf16().next();
                if typed_at(a as isize - 1) == typed_at(a as isize)
                    || typed_at(b as isize) == typed_at(b as isize - 1)
                    || typed_at(a as isize) == typed_at(b as isize - 1)
                    || typos.len() > 1
                    || typos.iter().any(|&n| first_unit(&run[n]) != first_unit(&words[n]))
                    || (typos.len() == 1 && {
                        let (x, y) = (run.concat(), words.concat());
                        typo_distance(&x, &y, jlen(&x), jlen(&y)).is_none()
                    })
                {
                    continue;
                }
                best = Some((a, b));
                break;
            }
        }
        best
    };
    // In search's reading, the query words that name a component or hook
    // outright and no doc.
    let named_words: HashSet<String> = if own_evidence {
        let mut named = HashSet::new();
        let mut doc_names: Vec<String> = Vec::new();
        for c in all.iter() {
            if c.domain == "doc" {
                for name in [Some(c.name.clone()), c.topic.clone()] {
                    let route = name.unwrap_or_default();
                    doc_names.push(joined(leaf(&route)));
                }
            } else if c.domain == "component" || c.domain == "hook" {
                if let Some(span) = named_span(c).or_else(|| word_named(c)) {
                    for w in &query_words[span.0..span.1] {
                        named.insert(w.clone());
                    }
                }
            }
        }
        named.retain(|w| !doc_names.iter().any(|n| n == w || plural_of(w, n) || plural_of(n, w)));
        named
    } else {
        HashSet::new()
    };

    // Each candidate scores on its own; the scoring runs on a few threads,
    // each with its own term cache, and keeps the catalog order.
    let idx: Vec<usize> = (0..all.len()).collect();
    let mut ranked: Vec<Ranked> = super::gather::par_map_chunks(&idx, |part: &[usize]| {
        let mut q = QueryCtx::new(&term, tokens.clone(), words.clone());
        q.own_evidence = own_evidence;
        let mut qw = whole_tokens.as_ref().map(|wt| {
            let mut x = QueryCtx::new(&term, wt.clone(), whole_words.clone().unwrap_or_default());
            x.own_evidence = own_evidence;
            x
        });
        let mut out = Vec::new();
        for &ci in part {
            let c = &all[ci];
            let mut token_hits = TokenHits::new();
            let (as_words, compound) = score_query_with(&mut q, c, false, Some(&named_words), Some(&mut token_hits));
            let as_whole = match qw.as_mut() {
                Some(x) if mentioned.contains(&ci) => score_query_with(x, c, false, None, None).0,
                _ => None,
            };
            let hit = match (&as_whole, &as_words) {
                (Some(_), None) => as_whole.clone(),
                (Some(w), Some(a)) if w.score > a.score => as_whole.clone(),
                _ => as_words.clone(),
            };
            if let Some(hit) = hit {
                let priority = domain_priority_with(&mut q, c, &hit, &compound, Some(&token_hits));
                let mut seen = HashSet::new();
                let hits: Vec<(String, Option<Hit>)> = tokens
                    .iter()
                    .filter(|t| seen.insert(t.as_str()))
                    .filter_map(|t| token_hits.get(t).map(|h| (t.clone(), h.clone())))
                    .collect();
                out.push(Ranked {
                    result: SearchResult {
                        domain: c.domain.clone(),
                        name: if c.domain == "doc" {
                            c.topic.clone().unwrap_or_else(|| c.name.clone())
                        } else {
                            c.result_name().to_string()
                        },
                        package: c.package.clone(),
                        section: if c.domain == "doc" { c.section.clone().filter(|s| !s.is_empty()) } else { None },
                        score: hit.score,
                        reason: hit.reason.clone(),
                        matched: hit.matched,
                        total: hit.total,
                        cand: ci,
                        description: c.description.clone(),
                    },
                    priority,
                    key: hit.score as f64,
                    alias: hit.alias,
                    alias_words: hit.alias_words,
                    span: named_span(c),
                    word: word_named(c),
                    hits,
                });
            }
        }
        out
    });
    let mut q = QueryCtx::new(&term, tokens.clone(), words.clone());
    q.own_evidence = own_evidence;
    let inside = |inner: (usize, usize), outer: (usize, usize)| {
        outer.0 <= inner.0 && outer.1 >= inner.1 && outer.1 - outer.0 > inner.1 - inner.0
    };
    let named: Vec<bool> = ranked
        .iter()
        .enumerate()
        .map(|(i, r)| {
            r.span.is_some_and(|s| {
                !ranked.iter().enumerate().any(|(j, o)| j != i && o.span.is_some_and(|os| inside(s, os)))
            })
        })
        .collect();
    let named_floor = ranked
        .iter()
        .zip(&named)
        .filter(|(_, n)| **n)
        .map(|(r, _)| r.key)
        .fold(f64::INFINITY, f64::min);
    let longest_named =
        ranked.iter().zip(&named).filter(|(_, n)| **n).map(|(r, _)| r.span.map_or(0, |s| s.1 - s.0)).max().unwrap_or(0);
    for i in 0..ranked.len() {
        if named[i] {
            continue;
        }
        let r = &ranked[i];
        if r.alias == Alias::No || r.word.is_some() {
            continue;
        }
        if r.alias == Alias::Partial && r.alias_words > longest_named {
            continue;
        }
        let c = &all[r.result.cand];
        let own = score_query(&mut q, c, true).0.map_or(0, |h| h.score) as f64;
        let r = &mut ranked[i];
        r.key = own.max(r.key.min(named_floor - 0.5));
    }

    let domain_order = |d: &str| -> i32 {
        match d {
            "component" => 0,
            "hook" => 1,
            "doc" => 2,
            "template" => 3,
            "theme" => 4,
            _ => 9,
        }
    };
    let by_score = |x: &Ranked, y: &Ranked| -> std::cmp::Ordering {
        let d = y.key - x.key;
        if d != 0.0 {
            return if d > 0.0 { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Less };
        }
        let dd = domain_order(&x.result.domain) - domain_order(&y.result.domain);
        if dd != 0 {
            return dd.cmp(&0);
        }
        crate::text::compare_text::compare_text(&x.result.name, &y.result.name)
    };
    let mut order: Vec<usize> = (0..ranked.len()).collect();
    let (mut others, mut docs): (Vec<usize>, Vec<usize>) = order.drain(..).partition(|&i| ranked[i].result.domain != "doc");
    others.sort_by(|&a, &b| by_score(&ranked[a], &ranked[b]));
    let has_others = !others.is_empty();
    docs.sort_by(|&a, &b| {
        let (x, y) = (&ranked[a], &ranked[b]);
        let p = if has_others {
            (y.priority as i32) - (x.priority as i32)
        } else {
            ((y.priority == 2) as i32) - ((x.priority == 2) as i32)
        };
        if p != 0 {
            return p.cmp(&0);
        }
        by_score(x, y)
    });
    // `scored` holds positions in `ranked`.
    let mut scored: Vec<usize> = Vec::with_capacity(ranked.len());
    let (mut i, mut j) = (0, 0);
    while i < others.len() || j < docs.len() {
        let other_first = if j >= docs.len() {
            true
        } else if i >= others.len() {
            false
        } else {
            let (o, d) = (&ranked[others[i]], &ranked[docs[j]]);
            (o.priority != 0 && d.priority == 0) || by_score(o, d) == std::cmp::Ordering::Less
        };
        if other_first {
            scored.push(others[i]);
            i += 1;
        } else {
            scored.push(docs[j]);
            j += 1;
        }
    }
    // Read as its words, an identifier text mentions keeps that text ahead
    // of every entry its words only match.
    if !mentioned.is_empty() {
        let ahead: HashSet<usize> = (0..ranked.len())
            .filter(|&k| {
                let r = &ranked[k];
                mentioned.contains(&r.result.cand) || r.span.is_some() || r.word.is_some()
            })
            .collect();
        scored.sort_by_key(|k| !ahead.contains(k));
    }
    // Where the query writes the entry's name of two or more words as one
    // whole typed word.
    let typed_span = |r: &Ranked| -> Option<(usize, usize)> {
        let span = match r.span {
            Some(s) if s.1 - s.0 >= 2 => Some(s),
            _ => match r.word {
                Some(w) if phrase_words(&spell_identifiers(&all[r.result.cand].name)).len() >= 2 => Some(w),
                _ => None,
            },
        }?;
        let (a, b) = (span.0 as isize, span.1 as isize);
        if typed_at(a) == typed_at(b - 1) && typed_at(a - 1) != typed_at(a) && typed_at(b) != typed_at(b - 1) {
            Some(span)
        } else {
            None
        }
    };
    let typed_list: Vec<(usize, (usize, usize))> = if own_evidence {
        (0..ranked.len()).filter_map(|k| typed_span(&ranked[k]).map(|s| (k, s))).collect()
    } else {
        Vec::new()
    };
    let runs: Vec<(usize, usize)> = ranked.iter().filter_map(|r| r.span).collect();
    let typed_named: Vec<(usize, (usize, usize))> =
        typed_list.into_iter().filter(|(_, span)| !runs.iter().any(|run| inside(*span, *run))).collect();
    let spelled_out: Vec<(usize, (usize, usize))> = if own_evidence {
        (0..ranked.len()).filter_map(|k| spelled_span(&all[ranked[k].result.cand]).map(|s| (k, s))).collect()
    } else {
        Vec::new()
    };
    let mut longer = runs.clone();
    longer.extend(spelled_out.iter().map(|(_, s)| *s));
    let spelled_named: Vec<(usize, (usize, usize))> = spelled_out
        .into_iter()
        .filter(|(k, span)| !typed_named.iter().any(|t| t.0 == *k) && !longer.iter().any(|run| inside(*span, *run)))
        .collect();
    // A longer name of another entry the query holds names that entry more
    // fully, so the name inside it does not lead.
    let mut labels: Vec<((usize, usize), usize)> = Vec::new();
    if !typed_named.is_empty() || !spelled_named.is_empty() {
        let spelled_words = |text: &str| phrase_words(&spell_identifiers(text));
        for (ci, c) in all.iter().enumerate() {
            let mut list: Vec<String> =
                vec![c.display_name.as_ref().filter(|d| !d.is_null()).map(super::cand::js_str).unwrap_or_default()];
            list.extend(c.titles.iter().flatten().cloned());
            for label in list {
                if let Some(at) = held_title(&query_words, &[label], &spelled_words) {
                    labels.push((at, ci));
                }
            }
        }
    }
    let typed_leads: HashSet<usize> = typed_named
        .iter()
        .filter(|(_, span)| !labels.iter().any(|(at, _)| inside(*span, *at)))
        .map(|(k, _)| *k)
        .collect();
    let spelled_leads: Vec<usize> = spelled_named
        .iter()
        .filter(|(k, span)| !labels.iter().any(|(at, of)| *of != ranked[*k].result.cand && inside(*span, *at)))
        .map(|(k, _)| *k)
        .collect();
    let spelled_led: HashSet<usize> = spelled_leads.iter().copied().collect();
    let mut leads: HashSet<usize> = typed_leads.clone();
    leads.extend(spelled_leads.iter().copied());
    if !typed_leads.is_empty() {
        scored.sort_by_key(|k| !typed_leads.contains(k));
    }
    if !spelled_leads.is_empty() {
        let mut a = 0;
        while a < scored.len() {
            let mut b = a + 1;
            while b < scored.len() && ranked[scored[b]].result.score == ranked[scored[a]].result.score {
                b += 1;
            }
            if scored[a..b].iter().any(|k| spelled_led.contains(k)) {
                scored[a..b].sort_by_key(|k| !spelled_led.contains(k));
            }
            a = b;
        }
    }

    // A family's root leads a part of its own family when the part adds
    // nothing the reader asked for.
    let mut root_leads: HashMap<usize, usize> = HashMap::new();
    let mut weak_roots: HashSet<usize> = HashSet::new();
    if ranked.iter().any(|r| all[r.result.cand].family.as_deref().is_some_and(|f| !f.is_empty())) {
        let mut by_name: HashMap<String, usize> = HashMap::new();
        for (k, r) in ranked.iter().enumerate() {
            by_name.entry(format!("{}:{}", r.result.domain, r.result.name)).or_insert(k);
        }
        let asked = name_words(query);
        let typed_joined: Vec<String> = split_ws(trimmed).iter().map(|t| joined(t)).collect();
        let misspelled = |r: &Ranked, family: &str| -> bool {
            let name = &all[r.result.cand].name;
            phrase_words(&spell_identifiers(name)).len() >= 2 && {
                let fam = joined(family);
                let nj = joined(name);
                typed_joined.iter().any(|t| {
                    *t != fam && !plural_of(t, &fam) && typo_distance(t, &nj, jlen(t), jlen(&nj)).is_some()
                })
            }
        };
        let strong = |root: &Ranked, terms: Option<&HashSet<String>>| -> bool {
            let scores: Vec<i64> = root
                .hits
                .iter()
                .filter(|(t, _)| terms.is_none_or(|ts| ts.contains(&fold(t))))
                .map(|(_, h)| h.as_ref().map_or(0, |h| h.score))
                .collect();
            if scores.is_empty() {
                root.key >= STRONG_TOKEN_SCORE as f64
            } else {
                scores.iter().all(|s| *s >= STRONG_TOKEN_SCORE)
            }
        };
        for (k, r) in ranked.iter().enumerate() {
            let Some(family) = all[r.result.cand].family.as_deref().filter(|f| !f.is_empty()) else { continue };
            let Some(&rk) = by_name.get(&format!("{}:{}", r.result.domain, family)) else { continue };
            if rk == k || typed_span(r).is_some() || misspelled(r, family) || spelled_led.contains(&k) {
                continue;
            }
            let root = &ranked[rk];
            let of_part = answered_terms(&r.result.reason);
            let of_root = answered_terms(&root.result.reason);
            if let Some(or) = &of_root {
                if of_part.as_ref().is_none_or(|op| op.iter().any(|w| !or.contains(w))) {
                    continue;
                }
            }
            let root_words = name_words(family);
            let own: Vec<String> = name_words(&r.result.name)
                .into_iter()
                .filter(|w| !root_words.iter().any(|word| word.starts_with(w.as_str())))
                .collect();
            if own.iter().any(|w| asked.iter().any(|q| same_word(q, w))) {
                continue;
            }
            root_leads.insert(r.result.cand, root.result.cand);
            if !strong(root, of_part.as_ref()) {
                weak_roots.insert(r.result.cand);
            }
        }
    }

    let match_count = scored.len();
    let results: Vec<SearchResult> = scored.iter().take(limit).map(|&k| ranked[k].result.clone()).collect();
    Lexical {
        query: trimmed.to_string(),
        match_count,
        results,
        leads: leads.iter().map(|&k| ranked[k].result.cand).collect(),
        root_leads,
        weak_roots,
        moved_roots: HashMap::new(),
    }
}

/// `answeredTerms(reason)`: the terms a reason lists, folded, or None when
/// the match answered the whole query.
pub fn answered_terms(reason: &str) -> Option<HashSet<String>> {
    matched_terms(reason).map(|m| m.split(", ").map(fold).collect())
}

/// `/^matches \d+\/\d+ terms: (.*)$/`.
pub fn matched_terms(reason: &str) -> Option<&str> {
    let rest = reason.strip_prefix("matches ")?;
    let d1 = rest.bytes().take_while(|c| c.is_ascii_digit()).count();
    if d1 == 0 {
        return None;
    }
    let rest = rest[d1..].strip_prefix('/')?;
    let d2 = rest.bytes().take_while(|c| c.is_ascii_digit()).count();
    if d2 == 0 {
        return None;
    }
    let rest = rest[d2..].strip_prefix(" terms: ")?;
    if rest.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    Some(rest)
}

/// The lexical response as JSON (`{type, data, meta?}`).
pub fn response_json(lex: &Lexical, catalog: &Catalog, results: &[SearchResult]) -> Value {
    let mut data = Map::new();
    data.insert("query".into(), Value::String(lex.query.clone()));
    data.insert("matchCount".into(), Value::from(lex.match_count));
    data.insert(
        "results".into(),
        Value::Array(results.iter().map(|r| result_json(r, &catalog.all[r.cand], catalog.outside)).collect()),
    );
    let mut m = Map::new();
    m.insert("type".into(), Value::String("search".into()));
    m.insert("data".into(), Value::Object(data));
    if let Some(reason) = catalog.core_skipped.as_deref().filter(|s| !s.is_empty()) {
        let mut partial = Map::new();
        partial.insert(
            "skipped".into(),
            Value::Array(vec!["component".into(), "hook".into(), "template".into()]),
        );
        partial.insert("reason".into(), Value::String(reason.into()));
        let mut meta = Map::new();
        meta.insert("partial".into(), Value::Object(partial));
        m.insert("meta".into(), Value::Object(meta));
    }
    Value::Object(m)
}

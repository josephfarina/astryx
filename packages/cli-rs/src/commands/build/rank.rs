//! The page ranker behind build's START (`api/build/kit/rank.mjs`).

use super::js::{self, num_cmp};
use super::weights::{named_outright, tie_reading};
use super::words::{
    containers_of, family_words_of, frames_of, head_end, is_app_shell, keyword_units, keyword_words_for, modifiers_of,
    normalized, pairs_of, read_page_names, synonyms_of, terms, IdeaKind, PageTemplate,
};
use crate::text::compare_text::compare_text;
use indexmap::{IndexMap, IndexSet};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct RankedPage {
    pub name: String,
    pub score: f64,
    pub hits: usize,
    pub family_named: bool,
    pub head_named: bool,
    pub container_matched: bool,
    pub family: String,
    pub base: bool,
    pub matched: IndexSet<String>,
    pub typical: f64,
    pub hidden: bool,
}

/// `FIELD_WEIGHT.keywords`.
const KEYWORD_WEIGHT: f64 = 2.0;
const SYNONYM_SHARE: f64 = 0.5;
const CONTAINER: f64 = 2.0;
const MODIFIER: f64 = 0.5;
const HEAD_FAMILY: f64 = 12.0;
const BODY_FAMILY: f64 = 2.0;
const FAMILY_BASE: f64 = 2.0;
pub const START_SCORE: f64 = 10.0;
const START_TERMS: usize = 2;

struct Doc {
    family: String,
    bag: HashMap<String, f64>,
    bag_order: Vec<String>,
    phrases: Vec<String>,
    pairs: IndexSet<String>,
}

pub fn rank_pages(idea: &str, pages: &[PageTemplate]) -> Vec<RankedPage> {
    let query_owned = read_page_names(idea, pages);
    let query = query_owned.as_str();
    let docs: Vec<Doc> = pages
        .iter()
        .map(|page| {
            let mut parts = page.category.split(" - ");
            let family = parts.next().unwrap_or("").to_string();
            let variant = parts.collect::<Vec<_>>().join(" - ");
            let id = page.name.replace('-', " ");
            let phrases: Vec<String> = keyword_units(&page.keywords, terms).into_iter().filter(|u| u.contains(' ')).collect();
            // A one-word keyword is a term like any other. A longer one gives
            // its words only to an idea that names the whole phrase.
            let keywords = page.keywords.iter().filter(|k| terms(k).len() == 1).cloned().collect::<Vec<_>>().join(", ");
            let all_keywords = page.keywords.join(", ");
            let fields: [(&str, f64); 6] = [
                (&id, 3.0),
                (&variant, 3.0),
                (&family, 2.0),
                (&page.display_name, 2.0),
                (&keywords, KEYWORD_WEIGHT),
                (&page.description, 1.0),
            ];
            let mut bag: HashMap<String, f64> = HashMap::new();
            let mut bag_order = Vec::new();
            for (text, weight) in fields.iter() {
                for t in terms(text) {
                    match bag.get_mut(&t) {
                        Some(v) => {
                            if *weight > *v {
                                *v = *weight
                            }
                        }
                        None => {
                            bag_order.push(t.clone());
                            bag.insert(t, *weight);
                        }
                    }
                }
            }
            // Each keyword is its own phrase: a pair never spans two of them.
            let mut texts: Vec<&str> = fields.iter().map(|(t, _)| *t).collect();
            texts.push(&all_keywords);
            Doc { family: super::words::js_trim(&family), bag, bag_order, phrases, pairs: pairs_of(&texts) }
        })
        .collect();

    let mut df: HashMap<String, usize> = HashMap::new();
    for d in &docs {
        for t in &d.bag_order {
            *df.entry(t.clone()).or_insert(0) += 1;
        }
    }
    let n = docs.len() as f64;
    // `own` is 1 when the template carries `t` only through a phrase keyword
    // the idea names, so it counts among the templates that carry `t`.
    let idf = |t: &str, own: usize| -> f64 {
        let d = df.get(t).copied().unwrap_or(0) + own;
        if d > 0 {
            let d = d as f64;
            js::ln(1.0 + (n - d + 0.5) / (d + 0.5))
        } else {
            0.0
        }
    };
    // How many templates of each family carry each term.
    let mut family_df: HashMap<&str, HashMap<&str, usize>> = HashMap::new();
    for d in &docs {
        let counts = family_df.entry(d.family.as_str()).or_default();
        for t in &d.bag_order {
            *counts.entry(t.as_str()).or_insert(0) += 1;
        }
    }

    let family_of_word = family_words_of(pages);
    let families_in = |ts: &[String]| -> IndexSet<String> {
        ts.iter().filter_map(|t| family_of_word.get(t).cloned()).collect()
    };

    let query_words = terms(query);
    let query_terms: Vec<String> = query_words.iter().cloned().collect::<IndexSet<_>>().into_iter().collect();
    let head_families = families_in(&terms(&js::split_first(query, head_end())));
    let named_families = families_in(&query_terms);
    let modifiers: IndexMap<String, IndexSet<String>> = modifiers_of(query);
    let containers = containers_of(query);
    let frames = frames_of(query);
    let syn = synonyms_of();

    let mut ranked: Vec<RankedPage> = docs
        .iter()
        .zip(pages)
        .map(|(doc, page)| {
            let mut score = 0.0f64;
            let mut hits = 0;
            let mut container_matched = false;
            let mut matched = IndexSet::new();
            let bag = |t: &str| doc.bag.get(t).copied().unwrap_or(0.0);
            // The words of the phrase keywords this idea names count as keywords.
            let phrase_words: std::collections::HashSet<String> =
                keyword_words_for(&doc.phrases, &query_words).into_iter().collect();
            let weight_of = |t: &str| js_max2(bag(t), if phrase_words.contains(t) { KEYWORD_WEIGHT } else { 0.0 });
            for t in &query_terms {
                let discounted = match modifiers.get(t) {
                    Some(modified) => !modified.iter().any(|n| doc.pairs.contains(&format!("{t} {n}"))),
                    None => false,
                };
                let own = if doc.bag.contains_key(t) { 0 } else { phrase_words.contains(t) as usize };
                let direct = idf(t, own) * weight_of(t) * if discounted { MODIFIER } else { 1.0 };
                let mut via_synonym = 0.0f64;
                if let Some(set) = syn.get(t) {
                    for s in set {
                        if query_terms.contains(s) {
                            continue;
                        }
                        via_synonym = js_max2(via_synonym, SYNONYM_SHARE * idf(s, 0) * bag(s));
                    }
                }
                let value = js_max2(direct, via_synonym) * if containers.contains(t) { CONTAINER } else { 1.0 };
                if value > 0.0 {
                    score += value;
                    hits += 1;
                    matched.insert(t.clone());
                    // A frame is start evidence only when it holds the
                    // template's family itself, not a part placed on some page.
                    if frames.get(t).map(|h| h.iter().any(|h| family_of_word.get(h) == Some(&doc.family))).unwrap_or(false) {
                        container_matched = true;
                    }
                }
            }
            let family_named = named_families.contains(&doc.family);
            let head_named = head_families.contains(&doc.family);
            if head_named {
                score += HEAD_FAMILY;
            } else if family_named {
                score += BODY_FAMILY;
            }
            let base = normalized(&page.name) == normalized(&doc.family);
            if family_named && base {
                score += FAMILY_BASE;
            }
            let in_family = family_df.get(doc.family.as_str());
            let mut shared = 0usize;
            for t in &doc.bag_order {
                shared += in_family.and_then(|f| f.get(t.as_str())).copied().unwrap_or(1) - 1;
            }
            RankedPage {
                name: page.name.clone(),
                typical: if doc.bag.is_empty() { 0.0 } else { shared as f64 / doc.bag.len() as f64 },
                hidden: page.hidden,
                score,
                hits,
                family_named,
                head_named,
                container_matched,
                family: doc.family.clone(),
                base,
                matched,
            }
        })
        .collect();
    ranked.sort_by(|a, b| num_cmp(b.score - a.score).then_with(|| (b.base as i32).cmp(&(a.base as i32))));
    base_first(settle_ties(ranked, query, pages))
}

/// `settleTies`: order each run of templates the ranker scores exactly the
/// same (all bases or all variants): the one the idea names outright first,
/// then by how strongly each one's own descriptor answers the idea, then by
/// how typical of its family it is, then by name.
fn settle_ties(ranked: Vec<RankedPage>, query: &str, pages: &[PageTemplate]) -> Vec<RankedPage> {
    let mut out = Vec::with_capacity(ranked.len());
    let mut i = 0;
    while i < ranked.len() {
        let mut j = i + 1;
        while j < ranked.len() && ranked[j].score == ranked[i].score && ranked[j].base == ranked[i].base {
            j += 1;
        }
        let mut run: Vec<RankedPage> = ranked[i..j].to_vec();
        if run.len() > 1 {
            let names: Vec<String> = run.iter().map(|r| r.name.clone()).collect();
            let reading = tie_reading(&names, query, pages);
            let named = named_outright(&names, query, pages);
            let mut keyed: Vec<(RankedPage, f64, bool)> =
                run.into_iter().zip(reading).zip(named).map(|((r, a), o)| (r, a, o)).collect();
            keyed.sort_by(|a, b| {
                (b.2 as i32 - a.2 as i32)
                    .cmp(&0)
                    .then_with(|| num_cmp(b.1 - a.1))
                    .then_with(|| num_cmp(b.0.typical - a.0.typical))
                    .then_with(|| compare_text(&a.0.name, &b.0.name))
            });
            run = keyed.into_iter().map(|k| k.0).collect();
        } else {
            run.sort_by(|a, b| compare_text(&a.name, &b.name));
        }
        out.extend(run);
        i = j;
    }
    out
}

/// `Math.max(a, b)` for non-NaN numbers.
fn js_max2(a: f64, b: f64) -> f64 {
    crate::route::js_max(&[a, b])
}

fn base_first(ranked: Vec<RankedPage>) -> Vec<RankedPage> {
    let Some(top) = ranked.first() else { return ranked };
    if top.base || !top.family_named {
        return ranked;
    }
    let Some(bi) = ranked.iter().position(|r| r.base && r.family == top.family) else { return ranked };
    let base = &ranked[bi];
    if base.score < START_SCORE || (base.hits < START_TERMS && !base.head_named) {
        return ranked;
    }
    // The frame is what a template is, and pickStart takes it as evidence.
    let own = top.matched.iter().filter(|t| !base.matched.contains(*t)).count();
    if own >= START_TERMS || (top.container_matched && !base.container_matched) {
        return ranked;
    }
    let mut out = Vec::with_capacity(ranked.len());
    out.push(ranked[bi].clone());
    for (i, r) in ranked.into_iter().enumerate() {
        if i != bi {
            out.push(r);
        }
    }
    out
}

pub fn pick_alternatives(ranked: &[RankedPage], start_name: &str, count: usize) -> Vec<RankedPage> {
    ranked
        .iter()
        .filter(|r| r.name != start_name && r.hits > 0 && r.score >= START_SCORE / 2.0)
        .take(count)
        .cloned()
        .collect()
}

pub fn pick_start(ranked: &[RankedPage], kind: IdeaKind, piece_words: &std::collections::HashSet<String>) -> Option<RankedPage> {
    if kind != IdeaKind::Page {
        let lead = ranked.first();
        // A family word that heads the idea and is also a component's name
        // names the piece, not its place.
        let names_piece = lead.map(|l| l.head_named && terms(&l.family).iter().any(|t| piece_words.contains(t))).unwrap_or(false);
        if let Some(l) = lead.filter(|l| kind == IdeaKind::Part && l.base && l.family_named && !names_piece) {
            return Some(l.clone());
        }
        let shell = pick_start(ranked, IdeaKind::Page, piece_words);
        return if is_app_shell(shell.as_ref()) { shell } else { None };
    }
    let top = ranked.first()?;
    if top.score < START_SCORE {
        return None;
    }
    if top.hits >= START_TERMS || top.family_named || top.container_matched {
        Some(top.clone())
    } else {
        None
    }
}

//! Search's tree and learned searchers: the entry table (`_entries.mjs`), the
//! signals and their weighted rank (`_features.mjs`), the band-keeping order
//! (`_order.mjs`), the searchers (`_main-searcher.mjs` and its two topic
//! twins) and the root classifier (`tree.mjs`, `foundation/route`).

use super::cand::Candidate;
use super::lexical::*;
use super::words::*;
use crate::json::Value;
use std::collections::{HashMap, HashSet};

pub const DOMAINS: [&str; 5] = ["component", "hook", "doc", "template", "theme"];

#[derive(Debug, Clone, serde::Deserialize)]
pub struct SearcherWeights {
    pub w: Vec<f64>,
    pub mu: Vec<f64>,
    pub sd: Vec<f64>,
}

pub use crate::route::ClassifierWeights;

#[derive(Debug, Clone, Default)]
pub struct Card {
    pub what: String,
    pub synonyms: Vec<String>,
    pub props: Vec<String>,
}

pub struct SearchData {
    pub cards: HashMap<String, Card>,
    pub router: ClassifierWeights,
    pub main: SearcherWeights,
    pub doc: SearcherWeights,
    pub template: SearcherWeights,
    /// The CLI root, where build's block-picker weights are read on first use.
    pub cli_root: std::path::PathBuf,
}

fn read_json(path: &std::path::Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

impl SearchData {
    /// `loadSearchData()`: the static files beside `api/search`.
    pub fn load(cli_root: &std::path::Path) -> SearchData {
        let dir = cli_root.join("api").join("search");
        let cards_v = read_json(&dir.join("_cards.json"));
        let mut cards = HashMap::new();
        if let Value::Object(m) = &cards_v {
            for (k, v) in m {
                let list = |key: &str| -> Vec<String> {
                    v.get(key)
                        .and_then(|x| x.as_array())
                        .map(|a| a.iter().map(super::cand::js_str).collect())
                        .unwrap_or_default()
                };
                cards.insert(
                    k.clone(),
                    Card {
                        what: v.get("what").map(super::cand::js_str).unwrap_or_default(),
                        synonyms: list("synonyms"),
                        props: list("props"),
                    },
                );
            }
        }
        let router_v = read_json(&dir.join("tree.weights.json"));
        let router = ClassifierWeights::from_json(&router_v).expect("router weights");
        let sw = |f: &str| -> SearcherWeights { serde_json::from_value(read_json(&dir.join(f))).expect("weights") };
        SearchData {
            cards,
            router,
            main: sw("_main-searcher.weights.json"),
            doc: sw("_doc-searcher.weights.json"),
            template: sw("_template-searcher.weights.json"),
            cli_root: cli_root.to_path_buf(),
        }
    }
}

use crate::route::classify;

// ── _entries.mjs ────────────────────────────────────────────────────

pub struct Field {
    pub post: HashMap<String, Vec<(usize, f64)>>,
    pub idf: HashMap<String, f64>,
    pub len: Vec<f64>,
    pub avg: f64,
    /// The largest idf in the field (`rarest`).
    pub rarest: f64,
}

pub struct EntryTable {
    pub ids: Vec<String>,
    pub index: HashMap<String, usize>,
    pub domain: Vec<usize>,
    pub name: Vec<Vec<String>>,
    pub fields: [Field; 3],
}

fn entry_id(c: &Candidate) -> String {
    if c.domain == "doc" {
        let sec = c.section.as_deref().filter(|s| !s.is_empty()).map(|s| format!("#{s}")).unwrap_or_default();
        format!("doc:{}{}", c.topic.as_deref().unwrap_or(&c.name), sec)
    } else {
        format!("{}:{}", c.domain, c.result_name())
    }
}

/// `entryOf(table, res)`.
pub fn entry_of(table: &EntryTable, r: &SearchResult) -> Option<usize> {
    let sec = r.section.as_deref().filter(|s| !s.is_empty()).map(|s| format!("#{s}")).unwrap_or_default();
    let id = format!("{}:{}{}", r.domain, r.name, sec);
    let pkg = r.package.as_deref().unwrap_or("undefined");
    table.index.get(&format!("{id}|{pkg}")).or_else(|| table.index.get(&id)).copied()
}

fn counts(list: Vec<String>) -> Vec<(String, f64)> {
    let mut order: Vec<(String, f64)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for w in list {
        if let Some(&i) = at.get(&w) {
            order[i].1 += 1.0;
        } else {
            at.insert(w.clone(), order.len());
            order.push((w, 1.0));
        }
    }
    order
}

/// `buildTable(all, cards)`.
pub fn build_table(all: &[Candidate], cards: &HashMap<String, Card>) -> EntryTable {
    let mut by: HashMap<String, Vec<usize>> = HashMap::new();
    let mut by_order: Vec<String> = Vec::new();
    let mut owner: HashMap<String, String> = HashMap::new();
    for (ci, c) in all.iter().enumerate() {
        let plain = entry_id(c);
        let pkg = c.package.clone().unwrap_or_default();
        owner.entry(plain.clone()).or_insert_with(|| pkg.clone());
        let id = if &pkg == owner.get(&plain).unwrap() {
            plain
        } else {
            format!("{plain}|{}", c.package.as_deref().unwrap_or("undefined"))
        };
        by.entry(id.clone())
            .or_insert_with(|| {
                by_order.push(id.clone());
                Vec::new()
            })
            .push(ci);
    }
    let mut ids = by_order;
    ids.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    // Each entry's word counts are its own: work them out on a few threads.
    let per: Vec<(usize, Vec<String>, [Vec<(String, f64)>; 3])> = super::gather::par_map(&ids, |id: &String| {
        let group = &by[id];
        let plain = id.split('|').next().unwrap().split('#').next().unwrap();
        let colon = plain.find(':').unwrap_or(0);
        let (d, name) = (&plain[..colon], &plain[colon + 1..]);
        let nw: Vec<String> = name_words(name).iter().map(|w| fold(w)).collect();
        let dom = DOMAINS.iter().position(|x| *x == d).unwrap_or(usize::MAX);
        let mut text: Vec<&str> = Vec::new();
        for &ci in group {
            let c = &all[ci];
            text.push(&c.description);
            text.extend(c.keywords.iter().map(|s| s.as_str()));
            text.extend(c.aliases.iter().map(|s| s.as_str()));
            if let Some(t) = &c.titles {
                text.extend(t.iter().map(|s| s.as_str()));
            }
            text.extend(c.guidance.iter().take(10).map(|s| s.as_str()));
            text.extend(c.prose.iter().take(4).map(|s| s.as_str()));
        }
        let card = if d == "component" || d == "hook" { cards.get(name) } else { None };
        let mut name_list = nw.clone();
        name_list.push(nw.concat());
        let name_counts = counts(name_list);
        let desc_counts = counts(qwords(&text.join(" ")).iter().map(|w| fold(w)).collect());
        let card_counts = counts(match card {
            Some(card) => {
                let mut parts = vec![card.what.clone()];
                parts.extend(card.synonyms.iter().cloned());
                parts.extend(card.props.iter().cloned());
                qwords(&parts.join(" ")).iter().map(|w| fold(w)).collect()
            }
            None => Vec::new(),
        });
        (dom, nw, [name_counts, desc_counts, card_counts])
    });
    let mut docs: [Vec<Vec<(String, f64)>>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let mut domain = Vec::new();
    let mut names = Vec::new();
    for (dom, nw, [a, b, c]) in per {
        domain.push(dom);
        names.push(nw);
        docs[0].push(a);
        docs[1].push(b);
        docs[2].push(c);
    }
    let n = ids.len() as f64;
    let fields = docs.map(|field_docs| {
        let mut post: HashMap<String, Vec<(usize, f64)>> = HashMap::new();
        let mut df: HashMap<String, f64> = HashMap::new();
        let mut len = Vec::new();
        for (k, m) in field_docs.iter().enumerate() {
            let mut l = 1.0;
            for (w, c) in m {
                l += c;
                *df.entry(w.clone()).or_insert(0.0) += 1.0;
                post.entry(w.clone()).or_default().push((k, *c));
            }
            len.push(l);
        }
        let idf: HashMap<String, f64> = df.iter().map(|(w, d)| (w.clone(), crate::js::jsmath::log(1.0 + (n - d + 0.5) / (d + 0.5)))).collect();
        let avg = len.iter().fold(0.0, |a, b| a + b) / n;
        let rarest = idf.values().copied().fold(0.0f64, |a: f64, x: f64| if x > a { x } else { a });
        Field { post, idf, len, avg, rarest }
    });
    EntryTable { index: ids.iter().enumerate().map(|(k, id)| (id.clone(), k)).collect(), ids, domain, name: names, fields }
}

// ── _features.mjs ───────────────────────────────────────────────────

const S: usize = 19;
const PER: [usize; 8] = [0, 1, 9, 10, 11, 12, 15, 17];

fn signals(table: &EntryTable, query: &str, lexical: &[SearchResult], route: &[f64]) -> Vec<[f64; S]> {
    let n = table.ids.len();
    let mut rows = vec![[0.0f64; S]; n];
    let mut seen = HashSet::new();
    let mut r = 0usize;
    for res in lexical {
        let Some(k) = entry_of(table, res) else { continue };
        if !seen.insert(k) {
            continue;
        }
        r += 1;
        let x = &mut rows[k];
        x[0] = res.score as f64 / 100.0;
        x[1] = 1.0 / r as f64;
        x[2] = 1.0;
        x[3] = if r <= 20 { 1.0 } else { 0.0 };
    }
    for k in 0..n {
        if let Some(cell) = rows[k].get_mut(4 + table.domain[k]) {
            *cell = 1.0;
        }
    }
    let mut qw: Vec<String> = Vec::new();
    for w in query_words(query) {
        if !qw.contains(&w) {
            qw.push(w);
        }
    }
    if !qw.is_empty() {
        let mut hits = vec![vec![0u8; n]; qw.len()];
        for (j, f) in table.fields.iter().enumerate() {
            for (a, w) in qw.iter().enumerate() {
                if let Some(list) = f.post.get(w) {
                    let idf = f.idf.get(w).copied().unwrap_or(0.0);
                    for &(k, c) in list {
                        rows[k][9 + j] += (idf * c * 2.2) / (c + 1.2 * (0.25 + (0.75 * f.len[k]) / f.avg));
                        hits[a][k] = 1;
                    }
                }
            }
        }
        for k in 0..n {
            let mut cov = 0usize;
            for h in &hits {
                cov += h[k] as usize;
            }
            rows[k][12] = cov as f64 / qw.len() as f64;
            rows[k][13] = if cov == qw.len() && qw.len() > 1 { 1.0 } else { 0.0 };
            rows[k][14] = hits[qw.len() - 1][k] as f64;
        }
    }
    for k in 0..n {
        rows[k][15] = route.get(table.domain[k]).copied().unwrap_or(f64::NAN);
        rows[k][16] = route[5];
    }
    let all: Vec<String> = qwords(query).iter().map(|w| fold(w)).collect();
    let spaced = format!(" {} ", all.join(" "));
    let mut runs = HashSet::new();
    for len in 1..=3 {
        if len > all.len() {
            break;
        }
        for a in 0..=all.len() - len {
            runs.insert(all[a..a + len].concat());
        }
    }
    let whole = all.concat();
    for k in 0..n {
        let nw = &table.name[k];
        if nw.is_empty() {
            continue;
        }
        let j = nw.concat();
        if spaced.contains(&format!(" {} ", nw.join(" "))) || runs.contains(&j) {
            rows[k][17] = 1.0;
            if j == whole {
                rows[k][18] = 1.0;
            }
        }
    }
    rows
}

fn rank(table: &EntryTable, rows: &[[f64; S]], weights: &SearcherWeights) -> Vec<usize> {
    let (w, mu, sd) = (&weights.w, &weights.mu, &weights.sd);
    let score: Vec<f64> = rows
        .iter()
        .enumerate()
        .map(|(k, x)| {
            let mut s = 0.0f64;
            for j in 0..S {
                s += ((x[j] - mu[j]) / sd[j]) * w[j];
            }
            let d = table.domain[k];
            for (p, &j) in PER.iter().enumerate() {
                for dd in 0..DOMAINS.len() {
                    let c = S + p * DOMAINS.len() + dd;
                    let v = if dd == d { x[j] } else { 0.0 };
                    s += ((v - mu[c]) / sd[c]) * w[c];
                }
            }
            super::score::js_round(s * 1e9) / 1e9
        })
        .collect();
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&a, &b| {
        let d = score[b] - score[a];
        if d != 0.0 && !d.is_nan() {
            return if d > 0.0 { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Less };
        }
        a.cmp(&b)
    });
    order
}

// ── _order.mjs ──────────────────────────────────────────────────────

const BANDS: [i64; 7] = [195, 188, 170, 160, 151, 100, 55];
const FULL_COVERAGE: i64 = 151;
/// How many parts of the first result lead their ties, across an answer.
const PARTS_FIRST: usize = 2;

pub fn band_of(score: i64) -> usize {
    BANDS.iter().position(|f| score >= *f).unwrap_or(BANDS.len())
}

struct Item {
    res: SearchResult,
    i: usize,
    band: usize,
    learned: f64,
}

fn block_of(it: &Item) -> (usize, i64) {
    (it.band, it.res.score)
}

fn keep_lexical(items: Vec<Item>, pick: impl Fn(&Item) -> bool) -> Vec<Item> {
    let at: Vec<usize> = items.iter().enumerate().filter(|(_, it)| pick(it)).map(|(j, _)| j).collect();
    reorder_at(items, &at)
}

/// Put the items at positions `at` back in lexical (`i`) order among themselves.
fn reorder_at(items: Vec<Item>, at: &[usize]) -> Vec<Item> {
    if at.len() < 2 {
        return items;
    }
    let mut sorted: Vec<usize> = at.to_vec();
    sorted.sort_by_key(|&j| items[j].i);
    let mut slots: Vec<Option<Item>> = items.into_iter().map(Some).collect();
    let taken: Vec<Item> = sorted.iter().map(|&j| slots[j].take().unwrap()).collect();
    for (n, it) in taken.into_iter().enumerate() {
        slots[at[n]] = Some(it);
    }
    slots.into_iter().map(|x| x.unwrap()).collect()
}

fn integration_ties(items: Vec<Item>) -> Vec<Item> {
    let mut groups: Vec<(i64, Vec<usize>)> = Vec::new();
    for (j, it) in items.iter().enumerate() {
        let pkg = it.res.package.as_deref().unwrap_or("");
        if pkg.is_empty() || pkg.starts_with("@astryxdesign/") {
            continue;
        }
        match groups.iter_mut().find(|g| g.0 == it.res.score) {
            Some(g) => g.1.push(j),
            None => groups.push((it.res.score, vec![j])),
        }
    }
    let mut out = items;
    for (_, at) in groups {
        out = reorder_at(out, &at);
    }
    out
}

fn folded_name(name: &str) -> Vec<String> {
    name_words(name).iter().map(|w| fold(w)).collect()
}

/// `tiesByFit(ranked, table, blockOf, lead)`.
fn ties_by_fit(ranked: Vec<Item>, table: &EntryTable, lead: Option<usize>) -> Vec<Item> {
    if ranked.len() < 3 {
        return ranked;
    }
    let first = folded_name(&ranked[lead.unwrap_or(0)].res.name);
    let idf = &table.fields[1].idf;
    let rarest = table.fields[1].rarest;
    let related = |it: &Item| -> bool {
        let name = folded_name(&it.res.name);
        (!first.is_empty() && name.len() > first.len() && first.iter().enumerate().all(|(n, w)| &name[n] == w))
            || it.res.reason.starts_with("member of ")
    };
    let rarity = |it: &Item| -> f64 {
        let Some(m) = matched_terms(&it.res.reason) else { return 0.0 };
        let mut sum = 0.0;
        for t in m.split(", ") {
            for part in qwords(t) {
                sum += idf.get(&fold(&part)).copied().unwrap_or(rarest);
            }
        }
        sum
    };
    let mut iter = ranked.into_iter();
    let mut out = vec![iter.next().unwrap()];
    let mut parts = 0;
    let at = |it: &Item| (block_of(it), it.res.domain.clone());
    let mut rest_slots: Vec<Option<Item>> = iter.map(Some).collect();
    let mut i = 0;
    while i < rest_slots.len() {
        let key = at(rest_slots[i].as_ref().unwrap());
        let mut j = i;
        while j < rest_slots.len() && at(rest_slots[j].as_ref().unwrap()) == key {
            j += 1;
        }
        let run: Vec<Item> = (i..j).map(|x| rest_slots[x].take().unwrap()).collect();
        if run.len() > 1 {
            let mut keyed: Vec<(Item, usize, bool, f64)> = run
                .into_iter()
                .enumerate()
                .map(|(n, it)| {
                    let r = parts < PARTS_FIRST && related(&it);
                    if r {
                        parts += 1;
                    }
                    let f = rarity(&it);
                    (it, n, r, f)
                })
                .collect();
            keyed.sort_by(|a, b| {
                let r = (b.2 as i32) - (a.2 as i32);
                if r != 0 {
                    return r.cmp(&0);
                }
                let f = b.3 - a.3;
                if f != 0.0 && !f.is_nan() {
                    return if f > 0.0 { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Less };
                }
                a.1.cmp(&b.1)
            });
            out.extend(keyed.into_iter().map(|k| k.0));
        } else {
            out.extend(run);
        }
        i = j;
    }
    out
}

/// Whether a match is a part of another: its doc lists it in the other's
/// family, or its name words start with the other's whole name words.
fn part_of(it: &Item, of: &Item, families: &HashMap<String, String>) -> bool {
    if families.get(&format!("{}:{}", it.res.domain, it.res.name)) == Some(&of.res.name) {
        return true;
    }
    let root = folded_name(&of.res.name);
    let name = folded_name(&it.res.name);
    name.len() > root.len() && root.iter().enumerate().all(|(n, w)| &name[n] == w)
}

/// `tieByOwnName(ranked, query, blockOf, families)`.
fn tie_by_own_name(mut ranked: Vec<Item>, query: &str, families: &HashMap<String, String>) -> Vec<Item> {
    let Some(terms) = ranked.first().and_then(|f| answered_terms(&f.res.reason)) else { return ranked };
    if ranked.len() < 2 {
        return ranked;
    }
    let mut asked: Vec<String> = Vec::new();
    for w in query_words(query) {
        if !asked.contains(&w) {
            asked.push(w);
        }
    }
    let in_name = |it: &Item| -> usize {
        let own: HashSet<String> = folded_name(&it.res.name).into_iter().collect();
        asked.iter().filter(|w| own.contains(*w)).count()
    };
    let same = |other: Option<HashSet<String>>| other.is_some_and(|o| o.len() == terms.len() && o.iter().all(|w| terms.contains(w)));
    let mut best = 0;
    let mut most = in_name(&ranked[0]);
    for j in 1..ranked.len() {
        let (first, it) = (&ranked[0], &ranked[j]);
        if block_of(it) != block_of(first) {
            break;
        }
        if it.res.domain != first.res.domain || part_of(it, first, families) {
            continue;
        }
        if !same(answered_terms(&it.res.reason)) {
            continue;
        }
        let n = in_name(it);
        if n > most {
            best = j;
            most = n;
        }
    }
    if best == 0 {
        return ranked;
    }
    let it = ranked.remove(best);
    ranked.insert(0, it);
    ranked
}

/// `rootsFirst(ranked, roots, moved, weak)`: a root placed below its part
/// moves directly before it.
fn roots_first(mut out: Vec<Item>, roots: &HashMap<usize, usize>, moved: &mut HashMap<usize, usize>, weak: &HashSet<usize>) -> Vec<Item> {
    let mut a = 0;
    while a < out.len() {
        if let Some(&root) = roots.get(&out[a].res.cand) {
            if let Some(b) = (a + 1..out.len()).find(|&n| out[n].res.cand == root) {
                if !(weak.contains(&out[a].res.cand) && out[b].band != out[a].band) {
                    let it = out.remove(b);
                    out.insert(a, it);
                    moved.insert(out[a + 1].res.cand, root);
                }
            }
        }
        a += 1;
    }
    out
}

/// `orderMatches(table, order, lexical, query, limit, families)`.
fn order_matches(
    table: &EntryTable,
    order: &[usize],
    lexical: Lexical,
    query: &str,
    limit: usize,
    families: &HashMap<String, String>,
) -> Lexical {
    let mut place: HashMap<usize, usize> = HashMap::new();
    for (i, &k) in order.iter().enumerate() {
        place.insert(k, i);
    }
    let mut run: i64 = -1;
    let mut last: Option<(usize, bool)> = None;
    let Lexical { query: lq, match_count, results, leads, root_leads, weak_roots, .. } = lexical;
    let items: Vec<Item> = results
        .into_iter()
        .enumerate()
        .map(|(i, res)| {
            let key = (band_of(res.score), res.domain == "doc");
            if Some(key) != last {
                run += 1;
                last = Some(key);
            }
            let learned = match entry_of(table, &res) {
                Some(k) => place.get(&k).map_or(f64::INFINITY, |p| *p as f64),
                None => f64::INFINITY,
            };
            Item { res, i, band: run as usize, learned }
        })
        .collect();
    let named = |it: &Item| -> bool {
        let r = &it.res.reason;
        (it.res.score >= 95 && (r.starts_with("exact name") || r.starts_with("plural of the name") || r.starts_with("name ")))
            || leads.contains(&it.res.cand)
    };
    let mut block: HashMap<(usize, i64), f64> = HashMap::new();
    for it in &items {
        let at = if named(it) { -1.0 } else { it.learned };
        let k = block_of(it);
        if !block.contains_key(&k) || at == -1.0 {
            block.insert(k, at);
        }
    }
    let mut ranked = items;
    ranked.sort_by(|x, y| {
        x.band
            .cmp(&y.band)
            .then_with(|| {
                let a = block[&block_of(x)];
                let b = block[&block_of(y)];
                // (a - b) with Infinity - Infinity = NaN treated as 0.
                let d = a - b;
                if d.is_nan() || d == 0.0 {
                    std::cmp::Ordering::Equal
                } else if d < 0.0 {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Greater
                }
            })
            .then_with(|| x.i.cmp(&y.i))
    });
    if qwords(query).len() <= 2 {
        ranked = keep_lexical(ranked, |it| it.res.score >= FULL_COVERAGE);
    }
    ranked = integration_ties(ranked);
    if ranked.len() > 1 && !named(&ranked[0]) {
        ranked = tie_by_own_name(ranked, query, families);
    }
    // The fit order reads the parts of the result that leads once the roots
    // move: a part's root, when the part comes first.
    let lead = ranked.first().and_then(|head| {
        let root = root_leads.get(&head.res.cand)?;
        let at = ranked.iter().position(|it| it.res.cand == *root)?;
        if weak_roots.contains(&head.res.cand) && ranked[at].band != head.band {
            None
        } else {
            Some(at)
        }
    });
    ranked = ties_by_fit(ranked, table, lead);
    let mut moved = HashMap::new();
    if !root_leads.is_empty() {
        ranked = roots_first(ranked, &root_leads, &mut moved, &weak_roots);
    }
    ranked.truncate(limit);
    Lexical {
        query: lq,
        match_count,
        results: ranked.into_iter().map(|it| it.res).collect(),
        leads,
        root_leads,
        weak_roots,
        moved_roots: moved,
    }
}

// ── _fit-order.mjs ──────────────────────────────────────────────────

/// An entry stays in place when its fit is at least this times the median.
const FIT_BAR: f64 = 1.7;
/// An entry whose name spells at least this many query words never moves.
const NAME_WORDS: usize = 2;
/// The first result stays; the pass orders the places after it up to here.
pub const FIT_PLACES: usize = 10;

/// An entry's docs text: its name words, display name or first title,
/// description, and keywords.
fn fit_doc_text(c: &Candidate) -> String {
    use crate::commands::build::blocks::words_of as bwords;
    let display = match c.display_name.as_ref() {
        Some(v) if !v.is_null() => super::cand::js_str(v),
        _ => match &c.titles {
            Some(t) => t.first().cloned().unwrap_or_default(),
            None => String::new(),
        },
    };
    [bwords(&c.name).join(" "), display, c.description.clone(), c.keywords.join(" ")].join(" ")
}

/// Each candidate by `domain:name`; a doc also by its topic and by
/// `topic#section`. The first candidate with a key owns it.
fn fit_keys(all: &[Candidate]) -> HashMap<String, usize> {
    let mut by: HashMap<String, usize> = HashMap::new();
    for (i, c) in all.iter().enumerate() {
        let mut keys = vec![format!("{}:{}", c.domain, c.result_name())];
        if c.domain == "doc" {
            if let Some(t) = c.topic.as_deref().filter(|t| !t.is_empty()) {
                keys.push(match c.section.as_deref().filter(|s| !s.is_empty()) {
                    Some(sec) => format!("doc:{t}#{sec}"),
                    None => format!("doc:{t}"),
                });
            }
        }
        for k in keys {
            by.entry(k).or_insert(i);
        }
    }
    by
}

/// `withFitOrder(response, candidates, query, weights)`.
fn with_fit_order(mut lex: Lexical, all: &[Candidate], query: &str, cli_root: &std::path::Path) -> Lexical {
    use crate::commands::build::blocks::{doc_side_of, match_of, request_side_of, stem_of, terms_of, words_of as bwords};
    let results = &lex.results;
    let mut held: HashSet<usize> = HashSet::new();
    let mut pairs: HashMap<usize, usize> = HashMap::new();
    for k in 1..results.len() {
        if lex.moved_roots.get(&results[k].cand) == Some(&results[k - 1].cand) {
            held.insert(results[k].cand);
            held.insert(results[k - 1].cand);
            pairs.insert(results[k].cand, results[k - 1].cand);
        }
    }
    if results.len() < 3 {
        return lex;
    }
    let by_cand: HashMap<usize, usize> = results.iter().enumerate().map(|(k, r)| (r.cand, k)).collect();
    let run_of = |r: &SearchResult| (band_of(r.score), r.domain == "doc");
    let run_at = |k: usize| {
        let r = &results[k];
        match pairs.get(&r.cand).and_then(|p| by_cand.get(p)) {
            Some(&pk) => run_of(&results[pk]),
            None => run_of(r),
        }
    };
    let pair_at = |k: usize| k < results.len() && pairs.get(&results[k].cand) == Some(&results[k - 1].cand);
    let end = FIT_PLACES.min(results.len());
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 1;
    while i < end {
        let mut j = i;
        while j < end && run_at(j) == run_at(i) {
            j += 1;
        }
        if pair_at(j) {
            j += 1;
        }
        runs.push((i, j));
        i = j;
    }
    if !runs.iter().any(|(i, j)| j - i > 1) {
        return lex;
    }
    let Some(w) = crate::commands::build::env::load_block_picker(cli_root) else { return lex };
    let request = request_side_of(query, w);
    let query_terms: HashSet<String> = terms_of(query).into_iter().filter(|t| !t.contains('_')).collect();
    let named = |r: &SearchResult| -> bool {
        held.contains(&r.cand) || {
            let set: HashSet<String> = bwords(&r.name).iter().map(|x| stem_of(x)).filter(|x| query_terms.contains(x)).collect();
            set.len() >= NAME_WORDS
        }
    };
    let keys = fit_keys(all);
    let side_of = |r: &SearchResult| {
        if r.domain == "doc" {
            if let Some(sec) = r.section.as_deref().filter(|s| !s.is_empty()) {
                if let Some(&ci) = keys.get(&format!("doc:{}#{sec}", r.name)) {
                    return doc_side_of(&fit_doc_text(&all[ci]), w);
                }
            }
        }
        match keys.get(&format!("{}:{}", r.domain, r.name)) {
            Some(&ci) => doc_side_of(&fit_doc_text(&all[ci]), w),
            None => {
                let c = &all[r.cand];
                let display = c.display_name.as_ref().filter(|d| !d.is_null()).map(super::cand::js_str).unwrap_or_default();
                doc_side_of(&format!("{} {} {}", bwords(&r.name).join(" "), display, r.description), w)
            }
        }
    };
    let mut out = lex.results.clone();
    for (i, j) in runs {
        if j - i < 2 {
            continue;
        }
        let run = &lex.results[i..j];
        let fits: Vec<f64> = run.iter().map(|r| match_of(&request, &side_of(r), w)).collect();
        let mut sorted = fits.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let n = sorted.len();
        let median = if n % 2 == 1 { sorted[(n - 1) / 2] } else { (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0 };
        if !(median > 0.0) {
            continue;
        }
        let bar = FIT_BAR * median;
        let kept: Vec<bool> = run.iter().enumerate().map(|(k, r)| fits[k] >= bar || named(r)).collect();
        let moved: Vec<SearchResult> = run
            .iter()
            .enumerate()
            .filter(|(k, _)| kept[*k])
            .chain(run.iter().enumerate().filter(|(k, _)| !kept[*k]))
            .map(|(_, r)| r.clone())
            .collect();
        for (k, r) in moved.into_iter().enumerate() {
            out[i + k] = r;
        }
    }
    lex.results = out;
    lex
}

// ── the searchers and the tree ──────────────────────────────────────

fn loose_name(text: &str) -> String {
    let l = lower(text);
    let mut out = String::new();
    let mut in_sep = false;
    for ch in l.chars() {
        if ch == '-' || ch == '_' || ch == '/' {
            if !in_sep {
                out.push(' ');
                in_sep = true;
            }
        } else {
            out.push(ch);
            in_sep = false;
        }
    }
    // \s+ -> ' ' then trim.
    let mut out2 = String::new();
    let mut in_ws = false;
    for ch in out.chars() {
        if js_space(ch) {
            if !in_ws {
                out2.push(' ');
                in_ws = true;
            }
        } else {
            out2.push(ch);
            in_ws = false;
        }
    }
    js_trim(&out2).to_string()
}

fn names_loosely(c: &Candidate, loose: &str) -> bool {
    if loose.is_empty() {
        return false;
    }
    let mut names: Vec<&str> = vec![&c.name];
    names.extend(c.aliases.iter().map(|s| s.as_str()));
    for x in [&c.title, &c.topic, &c.result_name, &c.command_name].into_iter().flatten() {
        names.push(x);
    }
    names.iter().any(|n| {
        if n.is_empty() {
            return false;
        }
        let whole = loose_name(n);
        let last = loose_name(n.rsplit('/').next().unwrap_or(""));
        whole == loose || last == loose
    })
}

/// `rankWith(request, catalog, weights)`.
pub fn rank_with(query: &str, limit: usize, catalog: &Catalog, data: &SearchData, weights: &SearcherWeights) -> Lexical {
    let term = lower(js_trim(query));
    let loose = loose_name(&term);
    if catalog.all.iter().any(|c| names_whole(c, &term) || names_loosely(c, &loose)) {
        return rank_lexical(query, limit, catalog);
    }
    // The entry table does not depend on the query's matches: build it
    // beside the lexical ranking.
    let (table, lexical) = std::thread::scope(|scope| {
        let t = scope.spawn(|| build_table(&catalog.all, &data.cards));
        let lexical = rank_lexical(query, usize::MAX, catalog);
        (t.join().unwrap(), lexical)
    });
    let route = classify(&data.router, &router_tokens(query));
    let rows = signals(&table, query, &lexical.results, &route);
    let order = rank(&table, &rows, weights);
    // Each family member's `domain:name`, mapped to its family.
    let families: HashMap<String, String> = catalog
        .all
        .iter()
        .filter_map(|c| c.family.as_ref().filter(|f| !f.is_empty()).map(|f| (format!("{}:{}", c.domain, c.name), f.clone())))
        .collect();
    // The fit pass reads the first FIT_PLACES results at every limit.
    let ordered = with_fit_order(
        order_matches(&table, &order, lexical, query, limit.max(FIT_PLACES), &families),
        &catalog.all,
        query,
        &data.cli_root,
    );
    let mut out = ordered;
    out.results.truncate(limit);
    out
}

/// `runTree(SEARCH_TREE, ...)`: the root classifier, then the searcher.
pub fn run_tree(query: &str, limit: usize, catalog: &Catalog, data: &SearchData) -> Lexical {
    let p = classify(&data.router, &router_tokens(query));
    let max = p.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let best = p.iter().position(|x| *x == max).unwrap_or(0);
    let class = data.router.classes.get(best).map(|s| s.as_str()).unwrap_or("");
    let weights = match class {
        "doc" if p[best] >= 0.4 => &data.doc,
        "template" if p[best] >= 0.4 => &data.template,
        _ => &data.main,
    };
    rank_with(query, limit, catalog, data, weights)
}

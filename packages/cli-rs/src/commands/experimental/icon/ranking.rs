//! Port of `foundation/discovery/icon-ranking.mjs`: icon records and the
//! ranking every icon read uses. Pure: no environment access.
//!
//! A ranked entry is the JS `IconMatchEntry` object: the icon record, then
//! `reason` and `score`, in that key order.

use crate::discovery::icon_definition_discovery as defs;
use crate::discovery::icon_set_discovery::DiscoveredIconSet;
use crate::discovery::jsort::cmp_utf16;
use crate::discovery::paths::js_ws;
use crate::json::{Map, Value};
use std::collections::HashMap;

/// One ranked entry (`IconMatchEntry`).
pub type Entry = Map<String, Value>;

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn strs(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

fn u16len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// JS `s.split(/\s+/)`.
fn split_ws(s: &str) -> Vec<&str> {
    // A run of whitespace is one separator; a leading or trailing run leaves
    // an empty piece at that end.
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_ws = false;
    for (i, c) in s.char_indices() {
        if js_ws(c) {
            if !in_ws {
                out.push(&s[start..i]);
                in_ws = true;
            }
        } else if in_ws {
            start = i;
            in_ws = false;
        }
    }
    out.push(if in_ws { "" } else { &s[start..] });
    out
}

/// JS `s.split(/\s+/).filter(Boolean)`.
fn words_ws(s: &str) -> Vec<&str> {
    s.split(js_ws).filter(|w| !w.is_empty()).collect()
}

fn has_ws(s: &str) -> bool {
    s.chars().any(js_ws)
}

fn js_trim(s: &str) -> &str {
    s.trim_matches(js_ws)
}

/// The icons of a set's data file.
pub fn icons_of(set: &DiscoveredIconSet) -> Vec<Value> {
    set.data.get("icons").and_then(|v| v.as_array()).cloned().unwrap_or_default()
}

/// `definitionsByIcon(data)`: definition names by icon id, in `map` order.
pub fn definitions_by_icon(data: &Value) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(m) = data.get("map").and_then(|m| m.as_object()) {
        for (name, id) in m {
            out.entry(id.as_str().unwrap_or("").to_string()).or_default().push(name.clone());
        }
    }
    out
}

/// `importLine(exportName, module, local)`.
pub fn import_line(export: &str, module: &str, local: Option<&str>) -> String {
    let local = local.unwrap_or(export);
    let binding = if local == export { export.to_string() } else { format!("{export} as {local}") };
    format!("import {{{binding}}} from '{module}';")
}

/// `iconRecord(set, icon, definitions)`.
pub fn icon_record(set: &DiscoveredIconSet, icon: &Value, definitions: Option<&[String]>) -> Entry {
    let module = icon.get("module").and_then(|m| m.as_str()).map(String::from).unwrap_or_else(|| s(&set.data, "module"));
    let id = s(icon, "id");
    let export = s(icon, "export");
    let defs: Vec<String> = match definitions {
        Some(d) => d.to_vec(),
        None => definitions_by_icon(&set.data).remove(&id).unwrap_or_default(),
    };
    let mut m = Map::new();
    m.insert("set".into(), Value::String(set.name.clone()));
    m.insert("id".into(), Value::String(id));
    m.insert("package".into(), Value::String(set.package.clone()));
    m.insert("module".into(), Value::String(module.clone()));
    m.insert("export".into(), Value::String(export.clone()));
    m.insert("import".into(), Value::String(import_line(&export, &module, None)));
    m.insert("words".into(), Value::Array(strs(icon.get("words")).into_iter().map(Value::String).collect()));
    m.insert("definitions".into(), Value::Array(defs.into_iter().map(Value::String).collect()));
    let variants = icon.get("variants").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    m.insert(
        "variants".into(),
        Value::Array(
            variants
                .iter()
                .map(|v| {
                    let mut vm = Map::new();
                    vm.insert("variant".into(), v.get("variant").cloned().unwrap_or(Value::Null));
                    vm.insert(
                        "module".into(),
                        Value::String(v.get("module").and_then(|x| x.as_str()).map(String::from).unwrap_or_else(|| module.clone())),
                    );
                    vm.insert("export".into(), v.get("export").cloned().unwrap_or(Value::Null));
                    Value::Object(vm)
                })
                .collect(),
        ),
    );
    m
}

/// The score of a ranked entry.
pub fn score(e: &Entry) -> f64 {
    e.get("score").and_then(|v| v.as_f64()).unwrap_or(0.0)
}

fn squash(v: &str) -> String {
    v.to_lowercase().chars().filter(|c| !(js_ws(*c) || *c == '_' || *c == '-')).collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tier {
    Definition,
    Exact,
    Prefix,
    Partial,
}

#[derive(Debug, Clone)]
struct IconMatch {
    tier: Tier,
    name: bool,
    meaning: bool,
    rank: i64,
    reason: String,
}

struct ReadyQuery {
    text: String,
    joined: String,
    id: String,
    spaced: bool,
    long: bool,
    tokens: Vec<String>,
}

fn ready_query(query: &str) -> ReadyQuery {
    let mut id = String::new();
    let mut in_ws = false;
    for c in query.chars() {
        if js_ws(c) {
            if !in_ws {
                id.push('-');
            }
            in_ws = true;
        } else {
            id.push(c);
            in_ws = false;
        }
    }
    let compact: String = query.chars().filter(|c| !js_ws(*c)).collect();
    ReadyQuery {
        text: query.to_string(),
        joined: squash(query),
        id,
        spaced: has_ws(query),
        long: u16len(&compact) >= 3,
        tokens: words_ws(query).into_iter().map(String::from).collect(),
    }
}

struct ReadyIcon {
    id: String,
    words: Vec<String>,
    definitions: Vec<String>,
    lower_definitions: Vec<String>,
    /// (old name, definition, lower old name)
    replaced: Vec<(String, String, String)>,
    parts: Vec<String>,
    tags: Vec<String>,
    spaced_words: Vec<bool>,
}

fn ready_icon(id: &str, words: Vec<String>, definitions: &[String], replaced: &[(String, String)]) -> ReadyIcon {
    let parts: Vec<String> = id.split('-').map(String::from).collect();
    let tags = words.iter().filter(|w| *w != id && !parts.contains(w)).cloned().collect();
    let spaced_words = words.iter().map(|w| has_ws(w)).collect();
    ReadyIcon {
        id: id.to_string(),
        words,
        definitions: definitions.to_vec(),
        lower_definitions: definitions.iter().map(|d| d.to_lowercase()).collect(),
        replaced: replaced.iter().map(|(n, d)| (n.clone(), d.clone(), n.to_lowercase())).collect(),
        parts,
        tags,
        spaced_words,
    }
}

fn index_of(v: &[String], x: &str) -> i64 {
    v.iter().position(|y| y == x).map(|p| p as i64).unwrap_or(-1)
}

fn match_ready(q: &ReadyQuery, ready: &ReadyIcon) -> Option<IconMatch> {
    let query = q.text.as_str();
    let at = index_of(&ready.lower_definitions, &q.joined);
    if at >= 0 {
        return Some(IconMatch {
            tier: Tier::Definition,
            name: false,
            meaning: false,
            rank: 0,
            reason: format!("meaning \"{}\"", ready.definitions[at as usize]),
        });
    }
    // The name of a definition another one replaced answers with the icon its
    // successor draws.
    if let Some((name, definition, _)) = ready.replaced.iter().find(|(_, _, lower)| *lower == q.joined) {
        return Some(IconMatch {
            tier: Tier::Definition,
            name: false,
            meaning: false,
            rank: 0,
            reason: format!("meaning \"{definition}\" (replaced \"{name}\")"),
        });
    }
    let tag_at = index_of(&ready.tags, query);
    let whole_id = ready.id == q.id;
    let part_word = !whole_id && ready.parts.iter().any(|p| p == query) && ready.words.iter().any(|w| w == query);
    if whole_id || part_word || tag_at >= 0 {
        return Some(IconMatch {
            tier: Tier::Exact,
            name: whole_id || part_word,
            meaning: !whole_id && !part_word,
            rank: if whole_id {
                0
            } else if part_word {
                2
            } else {
                tag_at
            },
            reason: if whole_id { format!("id \"{}\"", ready.id) } else { format!("word \"{query}\"") },
        });
    }
    let plural = if q.spaced {
        None
    } else {
        ready.words.iter().enumerate().find(|(i, w)| !ready.spaced_words[*i] && *w != query && plural_pair(w, query)).map(|(_, w)| w)
    };
    if let Some(plural) = plural {
        let named = ready.parts.iter().any(|p| p == plural);
        return Some(IconMatch {
            tier: Tier::Exact,
            name: named,
            meaning: !named,
            rank: if named {
                if *plural == ready.id {
                    1
                } else {
                    3
                }
            } else {
                ready.tags.len() as i64 + index_of(&ready.tags, plural)
            },
            reason: format!("word \"{plural}\""),
        });
    }
    if let Some(prefix) = ready.words.iter().find(|w| w.starts_with(query)) {
        return Some(IconMatch {
            tier: Tier::Prefix,
            name: false,
            meaning: false,
            rank: 0,
            reason: format!("word \"{prefix}\" starts with \"{query}\""),
        });
    }
    // A letter or two inside a word (`x` in `box`) says nothing about it.
    if q.long {
        let contains = std::iter::once(&ready.id).chain(ready.words.iter()).find(|t| t.contains(query));
        if let Some(c) = contains {
            return Some(IconMatch { tier: Tier::Partial, name: false, meaning: false, rank: 0, reason: format!("partial \"{c}\"") });
        }
    }
    if q.tokens.len() > 1 {
        let all_parts: Vec<&str> =
            ready.id.split('-').chain(ready.words.iter().flat_map(|w| split_ws(w))).collect();
        if q.tokens.iter().all(|t| all_parts.iter().any(|p| p.starts_with(t.as_str()))) {
            return Some(IconMatch {
                tier: Tier::Partial,
                name: false,
                meaning: false,
                rank: 0,
                reason: format!("partial \"{}\"", q.tokens.join(" ")),
            });
        }
    }
    None
}

/// Whether two words are one word's singular and plural, never the same word.
fn same_word(a: &str, b: &str) -> bool {
    if a == b || has_ws(a) || has_ws(b) {
        return false;
    }
    plural_pair(a, b)
}

/// Whether one of two different words without spaces is the other's plural.
fn plural_pair(a: &str, b: &str) -> bool {
    let (short, long) = if u16len(a) < u16len(b) { (a, b) } else { (b, a) };
    u16len(short) >= 2 && (long == format!("{short}s") || long == format!("{short}es"))
}

/// Words that ask for an icon outright.
const ICON_WORDS: [&str; 2] = ["icon", "icons"];

/// Words that phrase a query without naming anything.
const FILLER_WORDS: [&str; 12] = ["a", "an", "the", "go", "to", "my", "of", "for", "with", "and", "icon", "icons"];

/// Words that may sit between `with` and the icon word of a feature.
const ARTICLES: [&str; 3] = ["a", "an", "the"];

/// Words after an icon word that describe the glyph itself.
const GLYPH_WORDS: [&str; 2] = ["of", "for"];

fn is_icon_word(w: &str) -> bool {
    ICON_WORDS.contains(&w)
}

fn is_filler(w: &str) -> bool {
    FILLER_WORDS.contains(&w)
}

fn is_glyph_word(w: Option<&String>) -> bool {
    w.is_some_and(|w| GLYPH_WORDS.contains(&w.as_str()))
}

/// Whether the icon word at `at` names a feature of something else.
fn feature_icon_word(words: &[String], at: usize) -> bool {
    let mut before = at as i64 - 1;
    while before >= 0 && ARTICLES.contains(&words[before as usize].as_str()) {
        before -= 1;
    }
    before >= 0 && words[before as usize] == "with" && !is_glyph_word(words.get(at + 1))
}

/// `placeWords(query, componentNames)`: the words of a query that say where
/// its icon goes, not what it shows.
fn place_words(query: &str, component_names: &dyn Fn() -> Vec<String>) -> Vec<String> {
    let typed: Vec<&str> = words_ws(js_trim(query));
    let words: Vec<String> = typed.iter().map(|w| w.to_lowercase()).collect();
    let mut at = words.len() as i64 - 1;
    while at >= 0 && !is_icon_word(&words[at as usize]) {
        at -= 1;
    }
    let before: Vec<String> = words[..(at.max(0) as usize)].to_vec();
    let after: Vec<String> =
        if at + 1 <= words.len() as i64 { words[((at + 1) as usize)..].iter().filter(|w| !before.contains(w)).cloned().collect() } else { vec![] };
    if at < 1 || after.is_empty() || is_glyph_word(words.get((at + 1) as usize)) || before.iter().all(|w| is_filler(w)) {
        return Vec::new();
    }
    let at = at as usize;
    let names: Vec<Vec<String>> = component_names().iter().map(|n| spoken_name(n).split(' ').map(String::from).collect()).collect();
    let mut places: Vec<String> = Vec::new();
    let mut place = |word: &str, places: &mut Vec<String>| {
        if !before.iter().any(|b| b == word) && !is_filler(word) && !places.iter().any(|p| p == word) {
            places.push(word.to_string());
        }
    };
    for start in at + 1..words.len() {
        for parts in &names {
            let spelled = parts.iter().enumerate().all(|(k, part)| match words.get(start + k) {
                Some(word) => word == part || (k == parts.len() - 1 && same_word(part, word)),
                None => false,
            });
            if spelled {
                for w in &words[start..(start + parts.len()).min(words.len())] {
                    place(w, &mut places);
                }
                continue;
            }
            let joined = parts.join("");
            if words[start] == joined || same_word(&joined, &words[start]) {
                place(&words[start].clone(), &mut places);
                for w in export_name_words(typed[start]).split(' ') {
                    place(w, &mut places);
                }
            }
        }
    }
    places
}

/// `ICON_EXPORT_NAME_RE`: `<Name>Icon`.
pub fn is_icon_export_name(word: &str) -> bool {
    let mut cs = word.chars();
    cs.next().is_some_and(|c| c.is_ascii_uppercase())
        && word.ends_with("Icon")
        && word.len() >= 5
        && word.chars().all(|c| c.is_ascii_alphanumeric())
}

/// `asksForIcon(query, context)`: whether a query asks for an icon.
pub fn asks_for_icon(query: &str, set_names: &[String], declared_names: &[String], answers_entry: bool) -> bool {
    let sets: Vec<String> = set_names.iter().map(|n| n.to_lowercase()).collect();
    let words: Vec<&str> = split_ws(js_trim(query));
    let lower: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    words.iter().enumerate().any(|(at, word)| {
        if declared_names.iter().any(|d| d == word) {
            return false;
        }
        if is_icon_word(&lower[at]) {
            return !(answers_entry && feature_icon_word(&lower, at));
        }
        sets.contains(&lower[at]) || is_icon_export_name(word)
    })
}

/// A query as typed: trimmed and lower-case, one space between words.
fn typed_query(query: &str) -> String {
    words_ws(&js_trim(query).to_lowercase()).join(" ")
}

/// `iconQuery(query)`: the query without the words that only phrase it.
pub fn icon_query(query: &str) -> String {
    let typed = typed_query(query);
    let words: Vec<&str> = typed.split(' ').filter(|w| !w.is_empty()).collect();
    let named: Vec<&str> = words.iter().copied().filter(|w| !is_filler(w)).collect();
    if words.len() > 1 && !named.is_empty() { named.join(" ") } else { words.join(" ") }
}

/// `exportNameWords(query)`: each run of letters and digits that holds a
/// capital letter read as the icon id its export name stands for.
fn export_name_words(query: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.chars().any(|c| c.is_ascii_uppercase()) {
            out.push_str(&super::writer::icon_id_of(run).replace('-', " "));
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in query.chars() {
        if c.is_ascii_alphanumeric() {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

/// `answeringMatches(ranked)`: the whole-word matches when there are any,
/// else word starts, else partial matches.
pub fn answering_matches(ranked: Vec<Entry>) -> Vec<Entry> {
    for floor in [80.0, 60.0] {
        if ranked.iter().any(|e| score(e) >= floor) {
            return ranked.into_iter().filter(|e| score(e) >= floor).collect();
        }
    }
    ranked
}

fn score_of(m: &IconMatch, leading_name: bool) -> i64 {
    match m.tier {
        Tier::Definition => 100,
        Tier::Exact => {
            if (leading_name && m.name) || (!leading_name && m.meaning) {
                90
            } else {
                80
            }
        }
        Tier::Prefix => 60,
        Tier::Partial => 40,
    }
}

/// `leadingReading`: whether the name reading leads.
fn leading_is_name(matches: &[&IconMatch]) -> bool {
    let (mut names, mut meanings) = (0, 0);
    for m in matches {
        if m.tier != Tier::Exact {
            continue;
        }
        if m.name {
            names += 1;
        }
        if m.meaning {
            meanings += 1;
        }
    }
    names > meanings
}

/// `spokenName(name)`: a definition name read as lower-case words.
pub fn spoken_name(name: &str) -> String {
    let cs: Vec<char> = name.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        if i + 1 < cs.len() && (cs[i].is_ascii_lowercase() || cs[i].is_ascii_digit()) && cs[i + 1].is_ascii_uppercase() {
            out.push(cs[i]);
            out.push(' ');
            out.push(cs[i + 1]);
            i += 2;
        } else {
            out.push(cs[i]);
            i += 1;
        }
    }
    out.to_lowercase()
}

/// `withDefinitionWords(icon, definitions, lookup)`: the icon's own words,
/// then the name (read as words) and words of every definition the set maps
/// it for.
fn with_definition_words(words: &[String], definitions: &[String], lookup: &dyn Fn(&str) -> Option<Vec<String>>) -> Vec<String> {
    let mut out = words.to_vec();
    for name in definitions {
        let mut extra = vec![spoken_name(name)];
        extra.extend(lookup(name).unwrap_or_default());
        for w in extra {
            let lower = w.to_lowercase();
            if !out.contains(&lower) {
                out.push(lower);
            }
        }
    }
    out
}

/// One searchable icon of a set, worked out once per search.
struct Searchable {
    icon: Value,
    definitions: Vec<String>,
    ready: ReadyIcon,
    terms: std::cell::OnceCell<Vec<String>>,
}

/// The old names of a set's own definitions: a live set's aliases, or a
/// set with none.
fn replaced_names(set: &DiscoveredIconSet, name: &str) -> Vec<String> {
    defs::replaced_names_of(name, Some(&set.definition_aliases))
}

fn searchable_icons(set: &DiscoveredIconSet) -> Vec<Searchable> {
    let astryx = defs::astryx_definitions_by_name();
    let by_icon = definitions_by_icon(&set.data);
    let words_of_doc = |doc: &Value| strs(doc.get("words"));
    let lookup = |name: &str| -> Option<Vec<String>> {
        if let Some((_, doc)) = astryx.iter().find(|(n, _)| n == name) {
            return Some(words_of_doc(doc));
        }
        set.definitions.iter().find(|d| d.name() == name).map(|d| words_of_doc(&d.doc))
    };
    icons_of(set)
        .into_iter()
        .map(|icon| {
            let id = s(&icon, "id");
            let definitions = by_icon.get(&id).cloned().unwrap_or_default();
            let words = with_definition_words(&strs(icon.get("words")), &definitions, &lookup);
            let replaced: Vec<(String, String)> = definitions
                .iter()
                .flat_map(|d| replaced_names(set, d).into_iter().map(move |n| (n, d.clone())))
                .collect();
            let ready = ready_icon(&id, words, &definitions, &replaced);
            Searchable { icon, definitions, ready, terms: std::cell::OnceCell::new() }
        })
        .collect()
}

/// This search's worked-out sets, by set position.
struct Kept<'a> {
    sets: &'a [&'a DiscoveredIconSet],
    lists: Vec<std::cell::OnceCell<Vec<Searchable>>>,
}

impl<'a> Kept<'a> {
    fn new(sets: &'a [&'a DiscoveredIconSet]) -> Self {
        Kept { sets, lists: sets.iter().map(|_| std::cell::OnceCell::new()).collect() }
    }
    fn of(&self, i: usize) -> &[Searchable] {
        self.lists[i].get_or_init(|| searchable_icons(self.sets[i]))
    }
}

/// `rankIcons(sets, query, {words, componentNames})`.
pub fn rank_icons(sets: &[&DiscoveredIconSet], query: &str, words: bool, component_names: &dyn Fn() -> Vec<String>) -> Vec<Entry> {
    let kept = Kept::new(sets);
    let typed = typed_query(query);
    let as_typed = rank_term(&kept, &typed);
    if as_typed.iter().any(|e| score(e) >= 80.0) {
        return as_typed;
    }
    let named = icon_query(query);
    let as_named = if named == typed { as_typed.clone() } else { rank_term(&kept, &named) };
    let answered = if !as_named.is_empty() { as_named } else { as_typed };
    let spelled = icon_query(&export_name_words(query));
    let as_spelled = if spelled.is_empty() || spelled == named || spelled == typed { Vec::new() } else { rank_term(&kept, &spelled) };
    let best = if top_score(&as_spelled) > top_score(&answered) { as_spelled } else { answered };
    if !best.is_empty() {
        return best;
    }
    if !words {
        return Vec::new();
    }
    let mut asked: Vec<String> = Vec::new();
    for w in named.split(' ').chain(spelled.split(' ')) {
        if !asked.iter().any(|a| a == w) {
            asked.push(w.to_string());
        }
    }
    if asked.len() > 1 {
        rank_words(&kept, &asked.join(" "), &place_words(query, component_names))
    } else {
        Vec::new()
    }
}

fn top_score(ranked: &[Entry]) -> f64 {
    ranked.first().map(score).unwrap_or(f64::NEG_INFINITY)
}

/// The score of a word match: below every other tier.
const WORD_MATCH_SCORE: i64 = 20;

fn with_reason_score(mut record: Entry, reason: String, score: i64) -> Entry {
    record.insert("reason".into(), Value::String(reason));
    record.insert("score".into(), Value::from(score));
    record
}

/// `iconTerms(icon)`: its id parts and the parts of its words.
fn icon_terms(ready: &ReadyIcon) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let parts = ready.id.split('-').map(String::from).chain(
        ready.words.iter().flat_map(|w| w.split(|c: char| js_ws(c) || c == '-').map(String::from).collect::<Vec<_>>()),
    );
    // `split(/[\s-]+/)` keeps empty pieces only at the ends; they are filtered.
    for p in parts {
        if !p.is_empty() && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// `rankWords`: icons that carry one or more words of a query of several
/// words, set order first and then best first within a set.
fn rank_words(kept: &Kept, term: &str, places: &[String]) -> Vec<Entry> {
    let mut words: Vec<&str> = Vec::new();
    for w in term.split(' ') {
        if !words.contains(&w) {
            words.push(w);
        }
    }
    let mut total = 0usize;
    struct Hit<'b> {
        set: usize,
        each: &'b Searchable,
        carried: Vec<String>,
        named: Vec<String>,
    }
    let mut hits: Vec<Hit> = Vec::new();
    for set_index in 0..kept.sets.len() {
        for each in kept.of(set_index) {
            total += 1;
            let terms = each.terms.get_or_init(|| icon_terms(&each.ready));
            let carried: Vec<String> =
                words.iter().filter(|w| terms.iter().any(|t| t == *w || same_word(t, w))).map(|w| w.to_string()).collect();
            if !carried.is_empty() {
                let named = mapped_name_words(&each.definitions, &words);
                hits.push(Hit { set: set_index, each, carried, named });
            }
        }
    }
    let mut carriers: HashMap<String, usize> = HashMap::new();
    for hit in &hits {
        for w in &hit.carried {
            *carriers.entry(w.clone()).or_default() += 1;
        }
    }
    let weight = |w: &str| crate::js::jsmath::log(((total + 1) as f64) / ((carriers.get(w).copied().unwrap_or(0) + 1) as f64));
    let weigh = |counted: &[&String]| counted.iter().fold(0.0f64, |sum, w| sum + weight(w));
    struct Ranked<'b> {
        hit: Hit<'b>,
        value: f64,
        place_value: f64,
        unasked: usize,
    }
    let mut ranked: Vec<Ranked> = hits
        .into_iter()
        .map(|hit| {
            let counted: Vec<&String> = hit.carried.iter().chain(hit.named.iter()).collect();
            let value = weigh(&counted.iter().copied().filter(|w| !places.contains(w)).collect::<Vec<_>>());
            let place_value = weigh(&counted.iter().copied().filter(|w| places.contains(w)).collect::<Vec<_>>());
            let unasked = hit.each.ready.id.split('-').filter(|part| !words.iter().any(|w| w == part || same_word(w, part))).count();
            Ranked { hit, value, place_value, unasked }
        })
        .collect();
    ranked.sort_by(|a, b| {
        a.hit
            .set
            .cmp(&b.hit.set)
            .then_with(|| b.value.partial_cmp(&a.value).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| b.place_value.partial_cmp(&a.place_value).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| a.unasked.cmp(&b.unasked))
            .then_with(|| cmp_utf16(&a.hit.each.ready.id, &b.hit.each.ready.id))
    });
    ranked
        .into_iter()
        .map(|r| {
            let record = icon_record(kept.sets[r.hit.set], &r.hit.each.icon, Some(&r.hit.each.definitions));
            with_reason_score(record, format!("words \"{}\"", r.hit.carried.join("\", \"")), WORD_MATCH_SCORE)
        })
        .collect()
}

/// `mappedNameWords(definitions, words)`: the query words that spell out the
/// whole name of a definition the set maps the icon for.
fn mapped_name_words(definitions: &[String], words: &[&str]) -> Vec<String> {
    let mut named: Vec<String> = Vec::new();
    for name in definitions {
        let spoken = spoken_name(name);
        let asked: Vec<Option<&str>> =
            spoken.split(' ').map(|part| words.iter().copied().find(|w| *w == part || same_word(w, part))).collect();
        if asked.iter().all(|a| a.is_some_and(|w| !w.is_empty())) {
            for w in asked.into_iter().flatten() {
                if !named.iter().any(|n| n == w) {
                    named.push(w.to_string());
                }
            }
        }
    }
    named
}

/// `rankTerm`: {@link rank_icons} for one normalized query.
fn rank_term(kept: &Kept, term: &str) -> Vec<Entry> {
    let query = ready_query(term);
    struct Hit<'b> {
        set: usize,
        each: &'b Searchable,
        m: IconMatch,
    }
    let mut hits: Vec<Hit> = Vec::new();
    for set_index in 0..kept.sets.len() {
        for each in kept.of(set_index) {
            if let Some(m) = match_ready(&query, &each.ready) {
                hits.push(Hit { set: set_index, each, m });
            }
        }
    }
    let leading_name = leading_is_name(&hits.iter().map(|h| &h.m).collect::<Vec<_>>());
    struct Found {
        entry: Entry,
        score: i64,
        id: String,
        rank: i64,
        whole: bool,
        set: usize,
    }
    let mut found: Vec<Found> = hits
        .into_iter()
        .map(|h| {
            let score = score_of(&h.m, leading_name);
            let record = icon_record(kept.sets[h.set], &h.each.icon, Some(&h.each.definitions));
            Found {
                entry: with_reason_score(record, h.m.reason.clone(), score),
                score,
                id: h.each.ready.id.clone(),
                rank: if h.m.tier == Tier::Exact { h.m.rank } else { 0 },
                whole: names_whole_id(&h.each.ready.id, term),
                set: h.set,
            }
        })
        .collect();
    found.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.set.cmp(&b.set))
            .then_with(|| a.rank.cmp(&b.rank))
            .then_with(|| b.whole.cmp(&a.whole))
            .then_with(|| cmp_utf16(&a.id, &b.id))
    });
    found.into_iter().map(|f| f.entry).collect()
}

/// Whether the query names every word of an icon's id.
fn names_whole_id(id: &str, term: &str) -> bool {
    let asked: Vec<&str> = term.split(' ').collect();
    id.split('-').all(|part| asked.iter().any(|w| *w == part || plural_pair(w, part)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spoken() {
        assert_eq!(spoken_name("externalLink"), "external link");
        assert_eq!(spoken_name("arrowUp2"), "arrow up2");
    }
    #[test]
    fn export_words() {
        assert_eq!(export_name_words("SearchIcon now"), "search now");
    }
}

//! Word weights for build's START (`api/build/kit/weights.mjs`): checked-in
//! per-template word weights, blended with the page ranker's scores. The call
//! model (the file's top-level tables and blend) decides page or app shell;
//! an optional pick model (`pick`) chooses which page once the call model
//! calls a page.

use super::js::{self, re};
use super::rank::RankedPage;
use super::vocab::stopwords;
use super::words::{keyword_units, keyword_words_for, read_page_names, PageTemplate};
use crate::text::compare_text::compare_text;
use indexmap::IndexSet;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

pub const SHELL: &str = "SHELL";
const SHELL_FAMILY: &str = "Shell";

#[derive(Debug, Clone)]
pub struct WeightTable {
    pub words: Vec<String>,
    pub bias: Vec<f64>,
    pub clip: f64,
    pub step: f64,
    /// One per word: UTF-16 code units, one per candidate.
    pub rows: Vec<Vec<u16>>,
    pub index: HashMap<String, usize>,
}

#[derive(Debug, Clone)]
pub struct PickModel {
    pub tables: Option<Vec<WeightTable>>,
    pub blend: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct WeightsFile {
    pub candidates: Vec<String>,
    pub tables: Vec<WeightTable>,
    pub blend: Vec<f64>,
    pub pick: Option<PickModel>,
}

fn num(v: &serde_json::Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}

/// A word model's tables, each with a weight per candidate (`isWordModel`).
fn parse_tables(v: &serde_json::Value, n: usize) -> Option<Vec<WeightTable>> {
    let tables_v = v.as_array()?;
    if tables_v.is_empty() {
        return None;
    }
    let mut tables = Vec::new();
    for t in tables_v {
        let words: Vec<String> =
            t.get("words")?.as_array()?.iter().map(|w| w.as_str().map(str::to_string)).collect::<Option<_>>()?;
        let rows_v = t.get("rows")?.as_array()?;
        if rows_v.len() != words.len() {
            return None;
        }
        let mut rows = Vec::new();
        for r in rows_v {
            let u: Vec<u16> = r.as_str()?.encode_utf16().collect();
            if u.len() != n {
                return None;
            }
            rows.push(u);
        }
        let bias: Vec<f64> = t.get("bias")?.as_array()?.iter().map(num).collect::<Option<_>>()?;
        if bias.len() != n {
            return None;
        }
        let clip = num(t.get("clip")?)?;
        let step = num(t.get("step")?)?;
        // `new Map(words.map((w, i) => [w, i]))`: a repeated word keeps its last row.
        let mut index = HashMap::new();
        for (i, w) in words.iter().enumerate() {
            index.insert(w.clone(), i);
        }
        tables.push(WeightTable { words, bias, clip, step, rows, index });
    }
    Some(tables)
}

/// A word model's blend: three numbers per member (the tables plus the
/// ranker) and one for the shell.
fn parse_blend(v: &serde_json::Value, tables: usize) -> Option<Vec<f64>> {
    let blend: Vec<f64> = v.as_array()?.iter().map(num).collect::<Option<_>>()?;
    (blend.len() == 3 * (tables + 1) + 1).then_some(blend)
}

impl WeightsFile {
    /// Parse and validate a weights file as `isWeightsFile` does. A malformed
    /// `pick` block is ignored, so one model then does both decisions
    /// (`hasPickModel`).
    pub fn from_json(file: &serde_json::Value) -> Option<WeightsFile> {
        let candidates: Vec<String> =
            file.get("candidates")?.as_array()?.iter().map(|c| c.as_str().map(str::to_string)).collect::<Option<_>>()?;
        let n = candidates.len();
        if n == 0 {
            return None;
        }
        let tables = parse_tables(file.get("tables")?, n)?;
        let blend = parse_blend(file.get("blend")?, tables.len())?;
        let pick = file.get("pick").filter(|p| !p.is_null()).and_then(|p| {
            let own = match p.get("tables") {
                None | Some(serde_json::Value::Null) => None,
                Some(t) => Some(parse_tables(t, n)?),
            };
            let count = own.as_ref().map_or(tables.len(), |t| t.len());
            let blend = parse_blend(p.get("blend")?, count)?;
            Some(PickModel { tables: own, blend })
        });
        Some(WeightsFile { candidates, tables, blend, pick })
    }

    fn has_pick_model(&self) -> bool {
        self.pick.is_some()
    }

    /// The call model: the file's top-level tables and blend.
    fn call(&self) -> Model<'_> {
        Model { candidates: &self.candidates, tables: &self.tables, blend: &self.blend }
    }

    /// `pickModel(weights)`: its `pick` blend, over its own tables or else the
    /// top-level ones; else the file's own model.
    fn pick_model(&self) -> Model<'_> {
        match &self.pick {
            Some(p) => Model { candidates: &self.candidates, tables: p.tables.as_deref().unwrap_or(&self.tables), blend: &p.blend },
            None => self.call(),
        }
    }
}

/// One word model over a weights file's candidates.
#[derive(Clone, Copy)]
struct Model<'a> {
    candidates: &'a [String],
    tables: &'a [WeightTable],
    blend: &'a [f64],
}

// The Porter (1980) stemmer.
const CONS: &str = "[^aeiou][^aeiouy]*";
const VOW: &str = "[aeiouy][aeiou]*";

fn mgr0() -> &'static js::Regex {
    re(&format!("^({CONS})?{VOW}{CONS}"), "")
}
fn meq1() -> &'static js::Regex {
    re(&format!("^({CONS})?{VOW}{CONS}({VOW})?$"), "")
}
fn mgr1() -> &'static js::Regex {
    re(&format!("^({CONS})?{VOW}{CONS}{VOW}{CONS}"), "")
}
fn has_vowel() -> &'static js::Regex {
    re(&format!("^({CONS})?[aeiouy]"), "")
}
fn cvc() -> &'static js::Regex {
    re(&format!("^{CONS}[aeiouy][^aeiouwxy]$"), "")
}

fn step2(s: &str) -> &'static str {
    match s {
        "ational" => "ate",
        "tional" => "tion",
        "enci" => "ence",
        "anci" => "ance",
        "izer" => "ize",
        "bli" => "ble",
        "alli" => "al",
        "entli" => "ent",
        "eli" => "e",
        "ousli" => "ous",
        "ization" => "ize",
        "ation" => "ate",
        "ator" => "ate",
        "alism" => "al",
        "iveness" => "ive",
        "fulness" => "ful",
        "ousness" => "ous",
        "aliti" => "al",
        "iviti" => "ive",
        "biliti" => "ble",
        "logi" => "log",
        _ => unreachable!(),
    }
}

fn step3(s: &str) -> &'static str {
    match s {
        "icate" => "ic",
        "ative" => "",
        "alize" => "al",
        "iciti" => "ic",
        "ical" => "ic",
        "ful" => "",
        "ness" => "",
        _ => unreachable!(),
    }
}

/// Groups of an anchored regex match on `w`.
fn exec(pattern: &str, w: &str) -> Option<Vec<String>> {
    let r = re(pattern, "");
    let m = r.find(w)?;
    Some(
        m.groups()
            .map(|g| g.map(|g| w[g].to_string()).unwrap_or_default())
            .collect(),
    )
}

thread_local! {
    static STEMS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// The Porter stem of a lowercase word.
pub fn porter(word: &str) -> String {
    if let Some(s) = STEMS.with(|c| c.borrow().get(word).cloned()) {
        return s;
    }
    let out = porter_uncached(word);
    STEMS.with(|c| c.borrow_mut().insert(word.to_string(), out.clone()));
    out
}

fn porter_uncached(word: &str) -> String {
    let mut w = word.to_string();
    if js::len16(&w) < 3 || w.chars().any(|c| c.is_ascii_digit()) {
        return w;
    }
    let leading_y = w.starts_with('y');
    if leading_y {
        w = format!("Y{}", &w[1..]);
    }
    if let Some(m) = exec(r"^(.+?)(ss|i)es$", &w) {
        w = format!("{}{}", m[1], m[2]);
    } else if let Some(m) = exec(r"^(.+?)([^s])s$", &w) {
        w = format!("{}{}", m[1], m[2]);
    }
    if let Some(m) = exec(r"^(.+?)eed$", &w) {
        if js::test(&m[1], mgr0()) {
            w = slice_end(&w, 1);
        }
    } else if let Some(m) = exec(r"^(.+?)(ed|ing)$", &w).filter(|m| js::test(&m[1], has_vowel())) {
        w = m[1].clone();
        if js::test(&w, re(r"(at|bl|iz)$", "")) {
            w.push('e');
        } else if js::test(&w, re(r"([^aeiouylsz])\1$", "")) {
            w = slice_end(&w, 1);
        } else if js::test(&w, cvc()) {
            w.push('e');
        }
    }
    if let Some(m) = exec(r"^(.+?)y$", &w).filter(|m| js::test(&m[1], has_vowel())) {
        w = format!("{}i", m[1]);
    }
    if let Some(m) = exec(
        r"^(.+?)(ational|tional|enci|anci|izer|bli|alli|entli|eli|ousli|ization|ation|ator|alism|iveness|fulness|ousness|aliti|iviti|biliti|logi)$",
        &w,
    )
    .filter(|m| js::test(&m[1], mgr0()))
    {
        w = format!("{}{}", m[1], step2(&m[2]));
    }
    if let Some(m) = exec(r"^(.+?)(icate|ative|alize|iciti|ical|ful|ness)$", &w).filter(|m| js::test(&m[1], mgr0())) {
        w = format!("{}{}", m[1], step3(&m[2]));
    }
    if let Some(m) =
        exec(r"^(.+?)(al|ance|ence|er|ic|able|ible|ant|ement|ment|ent|ou|ism|ate|iti|ous|ive|ize)$", &w)
    {
        if js::test(&m[1], mgr1()) {
            w = m[1].clone();
        }
    } else if let Some(m) = exec(r"^(.+?)(s|t)(ion)$", &w) {
        if js::test(&format!("{}{}", m[1], m[2]), mgr1()) {
            w = format!("{}{}", m[1], m[2]);
        }
    }
    if let Some(m) = exec(r"^(.+?)e$", &w) {
        if js::test(&m[1], mgr1()) || (js::test(&m[1], meq1()) && !js::test(&m[1], cvc())) {
            w = m[1].clone();
        }
    }
    if js::test(&w, re(r"ll$", "")) && js::test(&w, mgr1()) {
        w = slice_end(&w, 1);
    }
    if leading_y {
        w = format!("y{}", js::slice16(&w, 1, usize::MAX));
    }
    w
}

/// `w.slice(0, -k)` in UTF-16 units.
fn slice_end(w: &str, k: usize) -> String {
    let n = js::len16(w);
    js::slice16(w, 0, n.saturating_sub(k))
}

/// Lowercase words of an idea that can carry weight: two or more
/// characters, no digits.
pub fn weight_words(idea: &str) -> Vec<String> {
    let l = js::lower(idea);
    js::split(&l, re(r"[^a-z0-9]+", ""))
        .into_iter()
        .filter(|w| js::len16(w) >= 2 && !w.chars().any(|c| c.is_ascii_digit()))
        .collect()
}

fn table_scores(table: &WeightTable, words: &[String], n: usize) -> Vec<f64> {
    let mut out: Vec<f64> = table.bias.iter().take(n).copied().collect();
    while out.len() < n {
        // `Float64Array.from(bias.slice(0, n))` is never short: bias has n.
        out.push(0.0);
    }
    for w in words {
        let Some(&i) = table.index.get(w) else { continue };
        let row = &table.rows[i];
        for c in 0..n {
            let code = row.get(c).map(|x| *x as f64).unwrap_or(f64::NAN);
            out[c] += (code - 97.0) * table.step - table.clip;
        }
    }
    out
}

fn round4(x: f64) -> f64 {
    js::round(x * 1e4) / 1e4
}

/// The ranker's scores as a blend member.
fn ranker_scores(ranked: &[RankedPage], pick: Option<&RankedPage>) -> HashMap<String, f64> {
    let mut out: indexmap::IndexMap<String, f64> = indexmap::IndexMap::new();
    for r in ranked {
        if r.family != SHELL_FAMILY {
            out.insert(r.name.clone(), r.score);
        }
    }
    let mut vals: Vec<f64> = vec![0.0];
    vals.extend(out.values().copied());
    let top = crate::route::js_max(&vals);
    let page_start = pick.filter(|p| p.family != SHELL_FAMILY).map(|p| p.name.clone());
    out.insert(SHELL.to_string(), if page_start.is_some() { -1.0 } else { top + 1.0 });
    if let Some(ps) = page_start {
        out.insert(ps, top + 2.0);
    }
    out.into_iter().collect()
}

fn member_features(v: &[Option<f64>]) -> Vec<[f64; 3]> {
    let finite: Vec<f64> = v.iter().filter_map(|x| *x).collect();
    let len = finite.len().max(1) as f64;
    let mean = finite.iter().fold(0.0, |a, b| a + b) / len;
    let var = finite.iter().fold(0.0, |a, b| a + (b - mean) * (b - mean)) / len;
    let mut sd = var.sqrt();
    if sd == 0.0 || sd.is_nan() {
        sd = 1.0;
    }
    let val: Vec<f64> = v.iter().map(|x| x.unwrap_or(-1e9)).collect();
    // Equal values share the average of the ranks they span, so the
    // candidates' order in the weights file never decides.
    let rank: Vec<f64> = val
        .iter()
        .map(|&x| {
            let above = val.iter().filter(|&&y| y > x).count() as f64;
            let equal = val.iter().filter(|&&y| y == x).count() as f64;
            above + (equal - 1.0) / 2.0
        })
        .collect();
    v.iter()
        .enumerate()
        .map(|(i, x)| {
            [
                match x {
                    None => -4.0,
                    Some(x) => {
                        let z = (x - mean) / sd;
                        // Math.max(-4, Math.min(4, z))
                        crate::route::js_max(&[-4.0, js_min(4.0, z)])
                    }
                },
                1.0 / (rank[i] + 1.0),
                if rank[i] == 0.0 { 1.0 } else { 0.0 },
            ]
        })
        .collect()
}

fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b {
        a
    } else {
        b
    }
}

/// `contentWords(text)`: a text's words, stemmed, less search's stopwords.
fn content_words(text: &str) -> Vec<String> {
    weight_words(text).into_iter().filter(|w| !stopwords().contains(w.as_str())).map(|w| porter(&w)).collect()
}

/// `descriptorWordsFor(texts, keywords, order)`.
fn descriptor_words_for(texts: &[&str], keywords: &[String], order: &[String]) -> HashSet<String> {
    let mut out: HashSet<String> = content_words(&texts.join(" ")).into_iter().collect();
    out.extend(keyword_words_for(&keyword_units(keywords, content_words), order));
    out
}

/// How many of the idea's words a template's own descriptor names: its
/// display name, its category, and its keywords.
fn own_words(name: &str, catalog: &[PageTemplate], order: &[String]) -> usize {
    let Some(t) = catalog.iter().find(|c| c.name == name) else { return 0 };
    let own = descriptor_words_for(&[&t.display_name, &t.category], &t.keywords, order);
    let said: IndexSet<&String> = order.iter().collect();
    said.iter().filter(|w| own.contains(**w)).count()
}

/// A template's family: the part of its category before ` - `.
fn family_of(name: &str, catalog: &[PageTemplate]) -> String {
    let cat = catalog.iter().find(|c| c.name == name).map(|t| t.category.as_str()).unwrap_or("");
    super::words::js_trim(cat.split(" - ").next().unwrap_or(""))
}

const FAMILY_SLACK: usize = 2;

fn family_at(name: &str, catalog: &[PageTemplate], order: &[String]) -> f64 {
    let t = catalog.iter().find(|c| c.name == name);
    let cat = t.map(|t| t.category.as_str()).unwrap_or("");
    let family: Vec<String> = weight_words(cat.split(" - ").next().unwrap_or("")).iter().map(|w| porter(w)).collect();
    let at = if family.is_empty() { None } else { order.iter().position(|w| family.contains(w)) };
    match at {
        Some(i) => i as f64,
        None => f64::INFINITY,
    }
}

struct Blend {
    cands: Vec<String>,
    scores: Vec<f64>,
    position: HashMap<String, usize>,
}

fn blend(idea: &str, ranked: &[RankedPage], pick: Option<&RankedPage>, catalog: &[PageTemplate], weights: Model) -> Blend {
    let ready: HashSet<&str> = catalog.iter().map(|t| t.name.as_str()).collect();
    let shell_ids: HashSet<&str> = ranked.iter().filter(|r| r.family == SHELL_FAMILY).map(|r| r.name.as_str()).collect();
    let mut cands: Vec<String> =
        weights.candidates.iter().filter(|c| *c == SHELL || ready.contains(c.as_str())).cloned().collect();
    for t in catalog {
        if !shell_ids.contains(t.name.as_str()) && !weights.candidates.contains(&t.name) {
            cands.push(t.name.clone());
        }
    }
    let mut position = HashMap::new();
    for (i, c) in weights.candidates.iter().enumerate() {
        position.insert(c.clone(), i);
    }
    // A template the idea names in any case or with a swapped pair of
    // letters reads as its id's words, as the page ranker reads it.
    let mut words: Vec<String> = Vec::new();
    for w in weight_words(&read_page_names(idea, catalog)) {
        let s = porter(&w);
        if !words.contains(&s) {
            words.push(s);
        }
    }
    let mut members: Vec<Vec<Option<f64>>> = weights
        .tables
        .iter()
        .map(|table| {
            let s = table_scores(table, &words, weights.candidates.len());
            cands.iter().map(|c| position.get(c).map(|&i| round4(s[i]))).collect()
        })
        .collect();
    let from_ranker = ranker_scores(ranked, pick);
    let ranker_member: Vec<Option<f64>> = cands.iter().map(|c| from_ranker.get(c).map(|x| round4(*x))).collect();
    members.insert(1, ranker_member);
    let feats: Vec<Vec<[f64; 3]>> = members.iter().map(|m| member_features(m)).collect();
    let scores = cands
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut s = 0.0;
            let mut j = 0;
            for f in &feats {
                for x in f[i] {
                    s += x * weights.blend[j];
                    j += 1;
                }
            }
            s + (if c == SHELL { 1.0 } else { 0.0 }) * weights.blend[j]
        })
        .collect();
    Blend { cands, scores, position }
}

/// `typicalOfTie(name, ranked, cands)`: the most typical of the ready
/// templates the ranker ties with `name` in its family.
fn typical_of_tie(name: &str, ranked: &[RankedPage], cands: &[String]) -> String {
    let Some(me) = ranked.iter().find(|r| r.name == name) else { return name.to_string() };
    if me.family == SHELL_FAMILY || me.family.is_empty() {
        return name.to_string();
    }
    let mut chosen = me;
    for r in ranked {
        if r.score == me.score && r.family == me.family && r.base == me.base && cands.contains(&r.name) && r.typical > chosen.typical {
            chosen = r;
        }
    }
    chosen.name.clone()
}

/// The words a template's whole descriptor gives an idea: its display name,
/// category, keywords, description, and the components its page composes.
fn descriptor_words(t: &PageTemplate, order: &[String]) -> HashSet<String> {
    let components: Vec<String> =
        t.components().iter().map(|c| camel_spaced(c)).collect();
    let mut texts: Vec<&str> = vec![&t.display_name, &t.category, &t.description];
    texts.extend(components.iter().map(|s| s.as_str()));
    descriptor_words_for(&texts, &t.keywords, order)
}

/// `namedOutright(names, idea, catalog)`: which of a set of templates the
/// idea names by its whole name, display name or id, as consecutive words.
pub fn named_outright(names: &[String], idea: &str, catalog: &[PageTemplate]) -> Vec<bool> {
    let said: Vec<String> = weight_words(idea).iter().map(|w| porter(w)).collect();
    let holds = |phrase: &[String]| {
        !phrase.is_empty() && (0..said.len()).any(|i| phrase.iter().enumerate().all(|(k, w)| said.get(i + k) == Some(w)))
    };
    names
        .iter()
        .map(|name| {
            let display = catalog.iter().find(|c| &c.name == name).map(|t| t.display_name.clone()).unwrap_or_default();
            [display, name.replace('-', " ")]
                .iter()
                .any(|text| holds(&weight_words(text).iter().map(|w| porter(w)).collect::<Vec<_>>()))
        })
        .collect()
}

/// `tieReading(names, idea, catalog)`: how strongly each tied template's own
/// descriptor answers the idea.
pub fn tie_reading(names: &[String], idea: &str, catalog: &[PageTemplate]) -> Vec<f64> {
    let families: HashSet<String> = names.iter().map(|n| family_of(n, catalog)).collect();
    let pool: Vec<&PageTemplate> = catalog.iter().filter(|t| families.contains(&family_of(&t.name, catalog))).collect();
    let order = content_words(idea);
    let mut words: HashMap<&str, HashSet<String>> = HashMap::new();
    for t in &pool {
        words.insert(&t.name, descriptor_words(t, &order));
    }
    let df = |w: &str| pool.iter().filter(|t| words.get(t.name.as_str()).map(|s| s.contains(w)).unwrap_or(false)).count();
    let said: IndexSet<&String> = order.iter().collect();
    let empty = HashSet::new();
    let own: Vec<&HashSet<String>> = names.iter().map(|n| words.get(n.as_str()).unwrap_or(&empty)).collect();
    let n = pool.len() as f64;
    (0..names.len())
        .map(|i| {
            let mut s = 0.0;
            for w in &said {
                if !own[i].contains(*w) || own.iter().all(|o| o.contains(*w)) {
                    continue;
                }
                let d = df(w) as f64;
                s += js::ln(1.0 + (n - d + 0.5) / (d + 0.5));
            }
            s
        })
        .collect()
}

/// `fullerOfTie(name, idea, ranked, cands, catalog)`: settles an exact tie in
/// the ranker by the tied templates' own descriptors.
fn fuller_of_tie(name: &str, idea: &str, ranked: &[RankedPage], cands: &[String], catalog: &[PageTemplate]) -> String {
    let Some(me) = ranked.iter().find(|r| r.name == name) else { return name.to_string() };
    if me.family == SHELL_FAMILY || me.family.is_empty() {
        return name.to_string();
    }
    let tied: Vec<&RankedPage> = ranked
        .iter()
        .filter(|r| r.score == me.score && r.family == me.family && r.base == me.base && cands.contains(&r.name))
        .collect();
    if tied.len() < 2 {
        return name.to_string();
    }
    let tied_names: Vec<String> = tied.iter().map(|r| r.name.clone()).collect();
    let named = named_outright(&tied_names, idea, catalog);
    if named.iter().filter(|b| **b).count() == 1 {
        return tied[named.iter().position(|b| *b).unwrap()].name.clone();
    }
    let score = tie_reading(&tied_names, idea, catalog);
    let top = crate::route::js_max(&score);
    if top == 0.0 {
        return typical_of_tie(name, ranked, cands);
    }
    let leaders: Vec<&RankedPage> = tied.iter().enumerate().filter(|(i, _)| score[*i] >= top - 1e-9).map(|(_, r)| *r).collect();
    if leaders.len() == 1 {
        return leaders[0].name.clone();
    }
    let lead = if leaders.iter().any(|r| r.name == name) { me } else { leaders[0] };
    let leader_names: Vec<String> = leaders.iter().map(|r| r.name.clone()).collect();
    typical_of_tie(&lead.name, ranked, &leader_names)
}

/// `bestPage(...)`: the pick model's best ready, non-shell template that `ok`
/// accepts.
fn best_page(
    idea: &str,
    ranked: &[RankedPage],
    pick: Option<&RankedPage>,
    catalog: &[PageTemplate],
    weights: &WeightsFile,
    ok: &dyn Fn(&str) -> bool,
) -> Option<String> {
    pick_order(idea, ranked, pick, catalog, weights).into_iter().find(|c| ok(c))
}

/// `pickOrder(...)`: every ready, non-shell template in the pick model's
/// order, best first; an exact tie is ordered as the ranker orders one.
fn pick_order(idea: &str, ranked: &[RankedPage], pick: Option<&RankedPage>, catalog: &[PageTemplate], weights: &WeightsFile) -> Vec<String> {
    let b = blend(idea, ranked, pick, catalog, weights.pick_model());
    let mut sorted: Vec<(String, f64)> =
        b.cands.iter().enumerate().map(|(i, c)| (c.clone(), b.scores[i])).filter(|x| x.0 != SHELL).collect();
    sorted.sort_by(|x, y| js::num_cmp(y.1 - x.1));
    let typical: HashMap<&str, f64> = ranked.iter().map(|r| (r.name.as_str(), r.typical)).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < sorted.len() {
        let mut j = i + 1;
        while j < sorted.len() && sorted[j].1 == sorted[i].1 {
            j += 1;
        }
        let mut run: Vec<String> = sorted[i..j].iter().map(|x| x.0.clone()).collect();
        if run.len() > 1 {
            let reading = tie_reading(&run, idea, catalog);
            let named = named_outright(&run, idea, catalog);
            let at: HashMap<String, f64> = run.iter().cloned().zip(reading).collect();
            let outright: HashMap<String, bool> = run.iter().cloned().zip(named).collect();
            run.sort_by(|a, b| {
                (outright[b] as i32 - outright[a] as i32)
                    .cmp(&0)
                    .then_with(|| js::num_cmp(at[b] - at[a]))
                    .then_with(|| {
                        js::num_cmp(typical.get(b.as_str()).copied().unwrap_or(0.0) - typical.get(a.as_str()).copied().unwrap_or(0.0))
                    })
                    .then_with(|| compare_text(a, b))
            });
        }
        out.extend(run);
        i = j;
    }
    out
}

/// `pickFit(...)`: the pick model's probability for a page template among
/// the ready, non-shell templates.
pub fn pick_fit(
    name: &str,
    idea: &str,
    ranked: &[RankedPage],
    pick: Option<&RankedPage>,
    catalog: &[PageTemplate],
    weights: Option<&WeightsFile>,
) -> Option<f64> {
    let weights = weights?;
    let b = blend(&read_page_names(idea, catalog), ranked, pick, catalog, weights.pick_model());
    if !b.position.contains_key(name) {
        return None;
    }
    let pages: Vec<f64> = b.cands.iter().zip(&b.scores).filter(|(c, _)| *c != SHELL).map(|(_, s)| *s).collect();
    let at = b.cands.iter().filter(|c| *c != SHELL).position(|c| c == name)?;
    let top = crate::route::js_max(&pages);
    let sum = pages.iter().fold(0.0, |t, s| t + js::exp(s - top));
    Some(round4(js::exp(pages[at] - top) / sum))
}

/// Every ready, non-shell template in the pick model's order, best first.
pub fn blend_order(
    idea: &str,
    ranked: &[RankedPage],
    pick: Option<&RankedPage>,
    catalog: &[PageTemplate],
    weights: Option<&WeightsFile>,
) -> Option<Vec<String>> {
    let weights = weights?;
    Some(pick_order(&read_page_names(idea, catalog), ranked, pick, catalog, weights))
}

/// Where an idea starts, by the blended weights: `Some(Some(id))` a template,
/// `Some(None)` the app shell, `None` without weights.
pub fn weigh_start(
    idea: &str,
    ranked: &[RankedPage],
    pick: Option<&RankedPage>,
    catalog: &[PageTemplate],
    weights: Option<&WeightsFile>,
    new_page: bool,
) -> Option<Option<String>> {
    let weights = weights?;
    let read = read_page_names(idea, catalog);
    let b = blend(&read, ranked, pick, catalog, weights.call());
    let best = |ok: &dyn Fn(&str) -> bool| -> Option<String> {
        let mut at: Option<usize> = None;
        for c in 0..b.cands.len() {
            if ok(&b.cands[c]) && (at.is_none() || b.scores[c] > b.scores[at.unwrap()]) {
                at = Some(c);
            }
        }
        at.map(|i| b.cands[i].clone())
    };
    let kept = pick.filter(|p| p.family != SHELL_FAMILY && b.cands.contains(&p.name)).map(|p| p.name.clone());
    if kept.is_some() && pick.map(|p| p.container_matched).unwrap_or(false) {
        return Some(kept);
    }
    if let Some(k) = kept.as_ref().filter(|k| !b.position.contains_key(*k)) {
        let Some(listed) = best_page(&read, ranked, pick, catalog, weights, &|c| b.position.contains_key(c)) else {
            return Some(kept);
        };
        let order = content_words(&read);
        let mine = own_words(k, catalog, &order);
        let theirs = own_words(&listed, catalog, &order);
        let stays = mine >= theirs
            || (family_at(k, catalog, &order) < family_at(&listed, catalog, &order) && mine + FAMILY_SLACK >= theirs);
        if !stays {
            return Some(Some(listed));
        }
        return Some(Some(fuller_of_tie(k, &read, ranked, &b.cands, catalog)));
    }
    let top = best(&|_| true);
    if top.as_deref() != Some(SHELL) {
        return Some(best_page(&read, ranked, pick, catalog, weights, &|_| true).or(top));
    }
    if new_page && kept.is_some() {
        return Some(kept);
    }
    Some(None)
}

/// `blendSummary(...)`: the call model's scores for the app shell, the best
/// non-shell template and the runner-up, with the page to start from.
pub struct BlendSummary {
    pub shell: f64,
    pub best: Option<String>,
    pub best_score: f64,
    pub second_score: f64,
}

pub fn blend_summary(
    idea: &str,
    ranked: &[RankedPage],
    pick: Option<&RankedPage>,
    catalog: &[PageTemplate],
    weights: Option<&WeightsFile>,
) -> Option<BlendSummary> {
    let weights = weights?;
    let read = read_page_names(idea, catalog);
    let b = blend(&read, ranked, pick, catalog, weights.call());
    let mut shell = 0.0;
    let mut rest: Vec<(String, f64, usize)> = Vec::new();
    for i in 0..b.cands.len() {
        if b.cands[i] == SHELL {
            shell = b.scores[i];
        } else {
            rest.push((b.cands[i].clone(), b.scores[i], i));
        }
    }
    rest.sort_by(|x, y| js::num_cmp(y.1 - x.1).then(x.2.cmp(&y.2)));
    Some(BlendSummary {
        shell,
        best: if weights.has_pick_model() {
            best_page(&read, ranked, pick, catalog, weights, &|_| true)
        } else {
            rest.first().map(|r| r.0.clone())
        },
        best_score: rest.first().map(|r| r.1).unwrap_or(0.0),
        second_score: rest.get(1).map(|r| r.1).unwrap_or(0.0),
    })
}

/// `name.replace(/([a-z0-9])([A-Z])/g, '$1 $2')`.
pub fn camel_spaced(name: &str) -> String {
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for c in name.chars() {
        if c.is_ascii_uppercase() && prev.map(|p| p.is_ascii_lowercase() || p.is_ascii_digit()).unwrap_or(false) {
            out.push(' ');
        }
        out.push(c);
        prev = Some(c);
    }
    out
}

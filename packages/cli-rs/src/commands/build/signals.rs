//! What build weighs for one request (`api/build/kit/signals.mjs`).

use super::answer::{FOUNDATION, FRAME};
use super::kind::{idea_kind, name_terms};
use super::rank::{pick_start, rank_pages};
use super::shellcall::ShellWeights;
use super::start::{as_template, choose_start, pick_start_alternatives, StartInputs};
use super::weights::{named_outright, pick_fit, WeightsFile};
use super::words::{read_names, read_page_names, BlockTemplate, ComponentWords, IdeaKind, NamedTemplate, PageTemplate};
use crate::json::Value;
use std::collections::{HashMap, HashSet};

const PAGE_DIRECT: f64 = 95.0;
const PAGE_FLOOR: f64 = 50.0;
const DOMAIN_FLOOR: f64 = 60.0;
const PAGE_COVERAGE: f64 = 0.5;
pub const CORE_PROVIDER_ID: &str = "@astryxdesign/core";

/// One search result and the coverage search kept for it.
#[derive(Debug, Clone)]
pub struct Scored {
    pub entry: Value,
    pub coverage: Option<(f64, f64)>,
}

/// What build reads from search's lexical ranker.
#[derive(Debug, Clone)]
pub struct SearchCore {
    pub query: String,
    pub match_count: f64,
    pub results: Vec<Scored>,
    /// The components the search was scored against (None when narrowed away).
    pub searched_components: Option<Vec<ComponentWords>>,
}

/// An error a build run reports (`AstryxError`: message, code, suggestions).
#[derive(Debug, Clone)]
pub struct BuildError {
    pub message: String,
    pub code: String,
    pub suggestions: Vec<crate::cli::command::Suggestion>,
}

/// The environment a build reads: search, templates, components, notes.
pub trait BuildEnv {
    /// Whether the run's base is Core (`runBase`): the always-on names and
    /// the Core a kit needs belong to a run on Core.
    fn on_core(&self) -> bool;
    /// `coreDirOrThrow(buildCoreContentDir, cwd)`.
    fn require_core(&self) -> Result<(), BuildError>;
    /// `searchCore(query, {cwd, type, limit, readyTemplatesOnly})`.
    fn search_core(&self, query: &str, kind: Option<&str>, limit: f64, ready_only: bool) -> Result<SearchCore, BuildError>;
    /// `loadTemplates(cwd)`.
    fn load_templates(&self) -> Templates;
    /// `loadComponents(cwd)`.
    fn load_components(&self) -> Vec<ComponentWords>;
    /// `templateSetupNotes(template, cwd)`.
    fn template_setup_notes(&self, t: &PageTemplate) -> Vec<String>;
    /// `pageDestination(id, cwd)`.
    fn page_destination(&self, id: &str) -> Option<String>;
    fn weights(&self) -> Option<&WeightsFile>;
    fn shell_weights(&self) -> Option<&ShellWeights>;
    fn block_picker(&self) -> Option<&super::blocks::BlockPickerWeights>;
}

/// Every ready page template and every block, and the page templates that
/// are not ready yet (`loadTemplates`).
#[derive(Debug, Clone, Default)]
pub struct Templates {
    pub pages: Vec<PageTemplate>,
    pub blocks: Vec<BlockTemplate>,
    pub not_ready_pages: Vec<NamedTemplate>,
}

pub type BlockScore = (String, f64, Option<f64>, Option<f64>);

pub struct KitSignals {
    pub query: String,
    /// The query as build matches it (`readNames`).
    pub idea: String,
    pub match_count: f64,
    pub direct_match: bool,
    pub start: Option<Value>,
    pub pages: Vec<Value>,
    pub blocks: Vec<Value>,
    pub domain: Vec<Value>,
    pub kit_blocks: Vec<String>,
    pub frame: Vec<String>,
    pub foundation: Vec<String>,
    pub searched: Vec<BlockScore>,
    pub searched_entries: HashMap<String, Value>,
    pub foreign: Vec<String>,
    pub catalog: Vec<BlockTemplate>,
    pub components: Vec<ComponentWords>,
}

fn sget<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

fn score(v: &Value) -> f64 {
    v.get("score").and_then(|x| x.as_f64()).unwrap_or(f64::NAN)
}

fn is_int(x: f64) -> bool {
    x.is_finite() && x.fract() == 0.0
}

/// The not-ready page template the idea names and search matches directly
/// (`namedNotReady`); only then does build pay for a search that keeps them.
fn named_not_ready(
    query: &str,
    not_ready: &[NamedTemplate],
    search_all: impl FnOnce() -> Result<Vec<Scored>, BuildError>,
    page_match: impl Fn(&Scored) -> bool,
) -> Result<Option<String>, BuildError> {
    let names: HashSet<&str> = not_ready
        .iter()
        .filter(|t| {
            let only = NamedTemplate { name: t.name.clone(), ..Default::default() };
            let as_page = PageTemplate {
                name: t.name.clone(),
                display_name: t.display_name.clone(),
                category: t.category.clone(),
                keywords: t.keywords.clone(),
                description: t.description.clone(),
                ..Default::default()
            };
            named_outright(&[t.name.clone()], &read_names(query, &[only]), &[as_page])[0]
        })
        .map(|t| t.name.as_str())
        .collect();
    if names.is_empty() {
        return Ok(None);
    }
    let all = search_all()?;
    Ok(all
        .iter()
        .find(|r| names.contains(sget(&r.entry, "name")) && page_match(r) && score(&r.entry) >= PAGE_DIRECT)
        .map(|r| sget(&r.entry, "name").to_string()))
}

pub fn kit_signals(query: &str, kind: Option<&str>, limit: f64, env: &dyn BuildEnv) -> Result<KitSignals, BuildError> {
    let on_core = env.on_core();
    if kind != Some("doc") && on_core {
        env.require_core()?;
    }
    // The always-on names are Core components, so they belong to a run on
    // Core and to no other base.
    let frame: Vec<String> = if on_core { FRAME.iter().map(|s| s.to_string()).collect() } else { Vec::new() };
    let foundation: Vec<String> = if on_core { FOUNDATION.iter().map(|s| s.to_string()).collect() } else { Vec::new() };
    // A kit narrowed to components or hooks has no page to start from.
    let wants_pages = kind.is_none() || kind == Some("template");
    let templates = if wants_pages { env.load_templates() } else { Templates::default() };
    let catalog = &templates.pages;
    let searched_query = if wants_pages { read_page_names(query, catalog) } else { query.to_string() };
    let search_limit = if is_int(limit) && limit > 0.0 { limit.max(200.0) } else { limit };
    // Build starts only from ready page templates, so it reads search as if a
    // template not ready yet were absent.
    let result = env.search_core(&searched_query, kind, search_limit, true)?;
    let results = &result.results;
    let match_count = result.match_count;

    let covers = |r: &Scored| -> bool {
        let total = r.coverage.map(|c| c.1).unwrap_or(1.0);
        if total <= 1.0 {
            return true;
        }
        r.coverage.map(|c| c.0).unwrap_or(0.0) / total >= PAGE_COVERAGE
    };
    let page_match = |r: &Scored| {
        sget(&r.entry, "domain") == "template" && sget(&r.entry, "kind") != "block" && score(&r.entry) >= PAGE_FLOOR && covers(r)
    };
    let matched_pages: Vec<&Scored> = results.iter().filter(|r| page_match(r)).take(3).collect();
    let named_unready = named_not_ready(
        query,
        &templates.not_ready_pages,
        || env.search_core(&searched_query, kind, search_limit, false).map(|r| r.results),
        page_match,
    )?;
    let searched_blocks: Vec<&Scored> = results
        .iter()
        .filter(|r| sget(&r.entry, "domain") == "template" && sget(&r.entry, "kind") == "block")
        .collect();
    let blocks: Vec<&Scored> = searched_blocks.iter().copied().filter(|r| score(&r.entry) >= DOMAIN_FLOOR).take(5).collect();
    let always: HashSet<&str> = frame.iter().chain(foundation.iter()).map(|s| s.as_str()).collect();
    let domain: Vec<&Scored> = results
        .iter()
        .filter(|r| {
            let d = sget(&r.entry, "domain");
            (d == "component" || d == "hook") && score(&r.entry) >= DOMAIN_FLOOR && !always.contains(sget(&r.entry, "name"))
        })
        .take(6)
        .collect();
    let direct_match = !matched_pages.is_empty() && score(&matched_pages[0].entry) >= PAGE_DIRECT;

    let pages: Vec<Value> = matched_pages
        .iter()
        .map(|p| {
            let mut e = p.entry.clone();
            if !direct_match {
                let cmd = format!("{} --skeleton", crate::cli::format::js_string(e.get("command").unwrap_or(&Value::Null)));
                if let Some(m) = e.as_object_mut() {
                    m.insert("command".into(), Value::String(cmd));
                }
            }
            e
        })
        .collect();

    // `arr.slice(0, Math.max(0, budget))`; budget may be NaN (slice reads it as 0).
    let mut budget = limit;
    let mut to_limit = |n: usize| -> usize {
        let b = if budget.is_nan() { 0.0 } else { budget.max(0.0) };
        let take = if b >= n as f64 { n } else { b.floor() as usize };
        budget -= take as f64;
        take
    };
    let pages_kept: Vec<Value> = pages.iter().take(to_limit(pages.len())).cloned().collect();
    let blocks_kept: Vec<Value> = blocks.iter().take(to_limit(blocks.len())).map(|r| r.entry.clone()).collect();
    let domain_kept: Vec<Value> = domain.iter().take(to_limit(domain.len())).map(|r| r.entry.clone()).collect();

    let ranked = if wants_pages { rank_pages(query, catalog) } else { Vec::new() };
    let components: Vec<ComponentWords> = if wants_pages {
        match &result.searched_components {
            Some(c) => c.clone(),
            None => env.load_components(),
        }
    } else {
        Vec::new()
    };
    let idea = if wants_pages { idea_kind(query, catalog, &components) } else { IdeaKind::Page };
    let place_of = |t: &PageTemplate| env.page_destination(&t.name);
    let piece_words: HashSet<String> = components.iter().map(|c| name_terms(c).last().cloned().unwrap_or_default()).collect();
    let page_names: Vec<String> = matched_pages.iter().map(|p| sget(&p.entry, "name").to_string()).collect();
    let inputs = StartInputs {
        weights: env.weights(),
        shell_weights: env.shell_weights(),
        place_of: &place_of,
        unready: named_unready,
        piece_words: &piece_words,
    };
    let chosen = if wants_pages { choose_start(&ranked, idea, &page_names, direct_match, catalog, query, &inputs) } else { None };
    let start = chosen.map(|mut c| {
        let name = sget(&Value::Object(c.clone()), "name").to_string();
        // How clearly the pick model prefers the start over the other pages.
        if sget(&Value::Object(c.clone()), "basis") != "fallback" {
            let page_pick = pick_start(&ranked, IdeaKind::Page, &HashSet::new());
            if let Some(fit) = pick_fit(&name, query, &ranked, page_pick.as_ref(), catalog, env.weights()) {
                c.insert("fit".into(), crate::json::num(fit));
            }
        }
        let alts: Vec<Value> = pick_start_alternatives(&ranked, idea, &name, catalog, query, env.weights())
            .iter()
            .filter_map(|r| {
                catalog.iter().find(|t| t.name == r.name).map(|t| {
                    let mut m = as_template(t, place_of(t).as_deref());
                    m.insert("isReady".into(), Value::Bool(t.is_ready));
                    Value::Object(m)
                })
            })
            .collect();
        c.insert("alternatives".into(), Value::Array(alts));
        let start_template = catalog.iter().find(|t| t.name == name);
        if let Some(t) = start_template {
            let notes = env.template_setup_notes(t);
            if !notes.is_empty() {
                c.insert("notes".into(), Value::Array(notes.into_iter().map(Value::String).collect()));
            }
        }
        c.insert("isReady".into(), Value::Bool(start_template.map(|t| t.is_ready).unwrap_or(true)));
        Value::Object(c)
    });

    let searched: Vec<BlockScore> = searched_blocks
        .iter()
        .map(|r| (sget(&r.entry, "name").to_string(), score(&r.entry), r.coverage.map(|c| c.0), r.coverage.map(|c| c.1)))
        .collect();
    let mut searched_entries = HashMap::new();
    for r in searched_blocks.iter().rev() {
        searched_entries.insert(sget(&r.entry, "name").to_string(), r.entry.clone());
    }
    let mut foreign: Vec<String> = Vec::new();
    {
        let mut seen = HashSet::new();
        let pkgs = blocks_kept
            .iter()
            .map(|b| (sget(b, "name").to_string(), b.get("package").and_then(|x| x.as_str()).map(str::to_string)))
            .chain(searched_blocks.iter().map(|r| {
                (sget(&r.entry, "name").to_string(), r.entry.get("package").and_then(|x| x.as_str()).map(str::to_string))
            }))
            .chain(templates.blocks.iter().map(|b| (b.name.clone(), Some(b.package.clone()))));
        for (name, pkg) in pkgs {
            if pkg.as_deref() != Some(CORE_PROVIDER_ID) && seen.insert(name.clone()) {
                foreign.push(name);
            }
        }
    }
    Ok(KitSignals {
        query: super::words::js_trim(query),
        idea: searched_query,
        match_count,
        direct_match,
        start,
        kit_blocks: blocks_kept.iter().map(|b| sget(b, "name").to_string()).collect(),
        frame,
        foundation,
        pages: pages_kept,
        blocks: blocks_kept,
        domain: domain_kept,
        searched,
        searched_entries,
        foreign,
        catalog: templates.blocks.clone(),
        components,
    })
}

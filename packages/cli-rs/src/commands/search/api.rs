//! `search(query, options)` and `searchCore(query, options)` (`search.mjs`):
//! gather the candidates a query's domains hold, then rank them.

use super::cand::Candidate;
use super::gather;
use super::index::{check_search_args, SearchError};
use super::learned::{run_tree, SearchData};
use super::lexical::{rank_lexical, response_json, Catalog, Lexical};
use super::words::CORELESS_DOMAINS;
use crate::json::Value;
use std::path::Path;

/// What a gather found (`gatherCandidates`).
pub struct Gathered {
    pub catalog: Catalog,
    pub core_skipped_code: Option<String>,
    /// The component candidates' `(name, keywords, category)` when components were read.
    pub components: Vec<gather::ComponentWords>,
}

/// The gathered candidates as JSON (for checks against an exported index).
pub fn gather_values(cwd: &Path, type_: Option<&str>) -> Result<Vec<Value>, SearchError> {
    gather_raw(cwd, type_).map(|r| r.0)
}

/// `resolveSearchCore(type, requireCoreDir, cwd)` then `gatherDomains`.
pub fn gather_candidates(cwd: &Path, type_: Option<&str>) -> Result<Gathered, SearchError> {
    let (all, searched_components, outside, core_skipped, core_skipped_code, components) = gather_raw(cwd, type_)?;
    Ok(Gathered {
        catalog: Catalog {
            all: gather::par_map(&all, Candidate::from_json),
            searched_components,
            outside,
            core_skipped,
            own_evidence: false,
        },
        core_skipped_code,
        components,
    })
}

/// The other declaring domain, whose names a search for one `type` still reads.
fn naming_domain(type_: &str) -> Option<&'static str> {
    match type_ {
        "component" => Some("hook"),
        "hook" => Some("component"),
        _ => None,
    }
}

/// `searchCatalog(options)`: the gathered catalog as search reads it
/// (`searchView`, _named-keywords.mjs). The names come from every component
/// and hook, so a search for one `type` keeps and drops the keywords an open
/// search does.
pub fn search_catalog(cwd: &Path, type_: Option<&str>) -> Result<Gathered, SearchError> {
    let (all, searched_components, outside, core_skipped, core_skipped_code, components) = gather_raw(cwd, type_)?;
    let other = match type_.and_then(naming_domain) {
        Some(d) => gather_raw(cwd, Some(d))?.0,
        None => Vec::new(),
    };
    let named: Vec<&Value> = all.iter().chain(other.iter()).collect();
    let viewed = super::view::without_other_names(&all, &named);
    let mut cands = gather::par_map(&viewed, Candidate::from_json);
    super::view::with_summarized(&mut cands);
    // The view's components carry the keywords search reads.
    let components = components
        .into_iter()
        .map(|(name, kw, category)| {
            let kept = viewed
                .iter()
                .zip(&all)
                .find(|(_, orig)| orig["domain"].as_str() == Some("component") && orig["name"].as_str() == Some(name.as_str()))
                .map(|(v, _)| v["keywords"].as_array().map(|a| a.iter().map(super::cand::js_str).collect()).unwrap_or_default())
                .unwrap_or(kw);
            (name, kept, category)
        })
        .collect();
    Ok(Gathered {
        catalog: Catalog { all: cands, searched_components, outside, core_skipped, own_evidence: true },
        core_skipped_code,
        components,
    })
}

/// `withoutShareGuides(gathered)`: the catalog without the experimental
/// shareable-page guides.
fn without_share_guides(all: Vec<Value>) -> Vec<Value> {
    all.into_iter().filter(|c| c.get("_experimentalGuide") != Some(&Value::Bool(true))).collect()
}

/// Whether a package.json is in `dir` or a folder above it.
fn has_package_json_above(dir: &Path) -> bool {
    let mut at = Some(dir);
    while let Some(d) = at {
        if d.join("package.json").exists() {
            return true;
        }
        at = d.parent();
    }
    false
}

type Raw = (Vec<Value>, bool, bool, Option<String>, Option<String>, Vec<gather::ComponentWords>);

fn gather_raw(cwd: &Path, type_: Option<&str>) -> Result<Raw, SearchError> {
    let cwd_s = cwd.to_string_lossy().to_string();
    // Doc tokens render in the project's package manager
    // (`runWithDocPackageManager`).
    crate::discovery::doc_compiler::links::set_doc_pm(&crate::discovery::package_manager::doc_package_manager(Some(&cwd_s)));
    let needs_core = type_.is_none_or(|t| !CORELESS_DOMAINS.contains(&t));
    let mut core_dir = None;
    let mut core_skipped = None;
    let mut core_skipped_code = None;
    // `searchCoreContentDir`: no Core folder in a run whose base is not Core.
    if needs_core && type_.is_some() {
        match crate::discovery::paths::core_content_dir(&cwd_s) {
            Ok(d) => core_dir = d,
            Err(e) => {
                return Err(SearchError { message: e.message, suggestions: Vec::new(), code: e.code.to_string() })
            }
        }
    } else if needs_core {
        match crate::discovery::paths::core_content_dir(&cwd_s) {
            Ok(d) => core_dir = d,
            Err(e) => {
                core_skipped = Some(e.message);
                core_skipped_code = Some(e.code.to_string());
            }
        }
    }
    let core_found = needs_core && core_skipped.is_none();
    let wants = |d: &str| (type_.is_none() && (core_found || CORELESS_DOMAINS.contains(&d))) || type_ == Some(d);
    let pm = crate::discovery::package_manager::doc_package_manager(Some(&cwd_s));
    let core = core_dir.as_ref().map(|d| Path::new(d).to_path_buf());
    let mut all: Vec<Value> = Vec::new();
    if let Some(core) = core.as_deref() {
        gather::preload_core(core, wants("component"), wants("hook"));
    }
    let components = if wants("component") {
        gather::gather_components(core.as_deref(), cwd)
            .map_err(|m| SearchError { message: m, suggestions: Vec::new(), code: "ERR_UNKNOWN".into() })?
    } else {
        Vec::new()
    };
    let component_kw: Vec<gather::ComponentWords> = components.iter().map(gather::component_words).collect();
    all.extend(components);
    if wants("hook") {
        all.extend(gather::gather_hooks(core.as_deref()));
    }
    if wants("doc") {
        let docs = super::docs::project_docs(&cwd_s, &pm, false).unwrap_or_else(|| gather::own_docs(&pm));
        all.extend(docs);
    }
    if wants("template") {
        all.extend(gather::gather_templates(&crate::cli::env::cli_root(), cwd));
    }
    let mut themes_found = false;
    if wants("theme") {
        let themes = gather::gather_themes(&crate::cli::env::cli_root(), cwd);
        themes_found = !themes.is_empty();
        all.extend(themes);
    }
    let outside = themes_found && crate::discovery::release::is_outside_project(&cwd_s);
    // The shareable-page guides answer in an Astryx project and outside any
    // package; in a package without Astryx, search gathers as if they were
    // absent (`shareGuidesFor`).
    let outside_project = crate::discovery::release::is_outside_project(&cwd_s);
    let all = if !outside_project || !has_package_json_above(&std::path::absolute(cwd).unwrap_or(cwd.to_path_buf())) {
        all
    } else {
        without_share_guides(all)
    };
    Ok((all, wants("component"), outside, core_skipped, core_skipped_code, component_kw))
}

/// `search(query, {cwd, type, limit})`: the response JSON.
pub fn search(query: &str, cwd: &Path, type_: Option<&str>, limit: Option<f64>, cli_root: &Path) -> Result<Value, SearchError> {
    check_search_args(query, type_, limit)?;
    let g = search_catalog(cwd, type_)?;
    let data = SearchData::load(cli_root);
    let limit = limit.map_or(20, to_limit);
    let lex = run_tree(query, limit, &g.catalog, &data);
    let mut response = response_json(&lex, &g.catalog, &lex.results);
    link_search_response(&mut response, cwd);
    Ok(response)
}

/// `linkSearchResponse(response, cwd)`: every inline `{@link <target>}` in a
/// component or template result's description resolved to the command that
/// opens the doc it names, as `astryx component` and `astryx template` print
/// it, and its doc tokens rendered.
pub fn link_search_response(response: &mut Value, cwd: &Path) {
    let Some(results) = response.pointer_mut("/data/results").and_then(|r| r.as_array_mut()) else { return };
    let linkable = |r: &Value, domain: &str| {
        r["domain"].as_str() == Some(domain) && r["description"].as_str().is_some_and(|d| d.contains("{@"))
    };
    if !results.iter().any(|r| linkable(r, "component") || linkable(r, "template")) {
        return;
    }
    // Template descriptions (`linkOwnedTexts`).
    let templates: Vec<usize> = (0..results.len()).filter(|&i| linkable(&results[i], "template")).collect();
    let items: Vec<(String, String)> = templates
        .iter()
        .map(|&i| {
            (
                results[i]["description"].as_str().unwrap_or("").to_string(),
                results[i]["package"].as_str().unwrap_or(crate::discovery::component_discovery::CORE_PACKAGE).to_string(),
            )
        })
        .collect();
    for (&i, text) in templates.iter().zip(crate::commands::component::links::link_owned_texts(&items, cwd)) {
        results[i]["description"] = Value::String(text);
    }
    for r in results.iter_mut() {
        if !linkable(r, "component") {
            continue;
        }
        let package = r["package"].as_str().map(String::from);
        let read = crate::commands::component::links::link_component_response(
            crate::commands::component::api::Response::new(
                "component.detail",
                package.as_deref(),
                serde_json::json!({ "description": r["description"].clone() }),
            ),
            cwd,
        );
        r["description"] = read.data["description"].clone();
    }
}

fn to_limit(l: f64) -> usize {
    if l > 1e15 {
        usize::MAX
    } else {
        l as usize
    }
}

/// `searchCore(query, {cwd, type, limit})`, as `build` reads it.
pub struct CoreAnswer {
    pub query: String,
    pub match_count: usize,
    /// Each result's JSON, with its coverage `(matched, total)`.
    pub results: Vec<(Value, Option<(usize, usize)>)>,
    /// The components the search read (`searchedComponents`), when it read them.
    pub searched_components: Option<Vec<gather::ComponentWords>>,
    pub response: Value,
}

pub fn search_core(query: &str, cwd: &Path, type_: Option<&str>, limit: Option<f64>) -> Result<CoreAnswer, SearchError> {
    search_core_with(query, cwd, type_, limit, CoreOptions::default())
}

/// `searchCore`'s reading options.
#[derive(Default, Clone, Copy)]
pub struct CoreOptions {
    /// Rank as search reads keywords (`ownKeywords`).
    pub own_keywords: bool,
    /// Leave out every page template that is not ready yet
    /// (`readyTemplatesOnly`); only build sets it.
    pub ready_templates_only: bool,
}

/// `searchCore(query, {cwd, type, limit, ownKeywords, readyTemplatesOnly})`.
pub fn search_core_with(
    query: &str,
    cwd: &Path,
    type_: Option<&str>,
    limit: Option<f64>,
    options: CoreOptions,
) -> Result<CoreAnswer, SearchError> {
    check_search_args(query, type_, limit)?;
    let mut g = if options.own_keywords {
        search_catalog(cwd, type_)?
    } else {
        // build ranks without the shareable-page guides
        let mut g = gather_candidates(cwd, type_)?;
        g.catalog.all.retain(|c| !c.experimental_guide);
        g
    };
    if options.ready_templates_only {
        g.catalog.all.retain(|c| !(c.not_ready && c.kind.as_ref().and_then(|k| k.as_str()) == Some("page")));
    }
    let lex: Lexical = rank_lexical(query, limit.map_or(20, to_limit), &g.catalog);
    let response = response_json(&lex, &g.catalog, &lex.results);
    let results = response["data"]["results"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .zip(&lex.results)
        .map(|(v, r)| (v, Some((r.matched, r.total))))
        .collect();
    Ok(CoreAnswer {
        query: lex.query.clone(),
        match_count: lex.match_count,
        results,
        searched_components: if g.catalog.searched_components { Some(g.components) } else { None },
        response,
    })
}

/// `componentKeywords(coreDir, cwd)`: every component with its keywords
/// (empty when Core cannot be listed; see [`try_component_keywords`]).
pub fn component_keywords(core_dir: &Path, cwd: &Path) -> Vec<gather::ComponentWords> {
    try_component_keywords(core_dir, cwd).unwrap_or_default()
}

/// `componentKeywords(coreDir, cwd)`, with the error Node throws when Core's
/// `src` cannot be listed.
pub fn try_component_keywords(core_dir: &Path, cwd: &Path) -> Result<Vec<gather::ComponentWords>, SearchError> {
    gather::component_keywords(Some(core_dir), cwd)
        .map_err(|m| SearchError { message: m, suggestions: Vec::new(), code: "ERR_UNKNOWN".into() })
}

//! The page template a kit starts from (`api/build/kit/start.mjs`): for a
//! whole page, the page the word weights and the page-pick model choose from
//! the ranker's list; for a part or an edit, where the ranker's placement
//! rules put it; else the app shell.

use super::kind::asks_for_new_page;
use super::rank::{pick_alternatives, pick_start, RankedPage};
use super::shellcall::{has_edit_phrase, shell_call_score, ShellWeights};
use super::weights::{blend_order, blend_summary, named_outright, weigh_start, WeightsFile};
use super::words::{is_app_shell, keyword_units, phrases_in, terms, IdeaKind, PageTemplate};
use crate::json::{Map, Value};
use std::collections::{HashMap, HashSet};

const FALLBACK_STARTS: &[&str] = &["shell-top-nav", "blank"];

/// Whether an idea names one of a shell variant's own keywords as a whole
/// phrase. The default app shell needs no such words.
fn names_shell_variant(page: Option<&RankedPage>, idea: &str, catalog: &[PageTemplate]) -> bool {
    let Some(page) = page else { return true };
    if page.name == FALLBACK_STARTS[0] {
        return true;
    }
    let keywords = catalog.iter().find(|t| t.name == page.name).map(|t| t.keywords.clone()).unwrap_or_default();
    let units = keyword_units(&keywords, terms);
    !phrases_in(&terms(idea), units.iter(), true).is_empty()
}

/// A page template as the kit names it: the command that selects exactly that
/// template and scaffolds it to `to`, or to the `<path>` placeholder.
pub fn as_template(t: &PageTemplate, to: Option<&str>) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("name".into(), Value::String(t.name.clone()));
    m.insert("package".into(), Value::String(t.package.clone()));
    m.insert("displayName".into(), Value::String(t.display_name.clone()));
    m.insert("description".into(), Value::String(t.description.clone()));
    m.insert("command".into(), Value::String(format!("{} {}", t.command, to.unwrap_or("<path>"))));
    m
}

fn placement(kind: IdeaKind, in_page: bool, variant: Option<&str>, base: Option<&str>) -> Option<String> {
    match kind {
        IdeaKind::Edit => Some("the idea changes a page you already have, so keep it and add components to it; a new page starts from the app shell.".into()),
        IdeaKind::Part => Some(if in_page {
            "the idea is a part of a page, so it starts from the page it names.".into()
        } else if let Some(v) = variant {
            format!("the idea is a part of `{v}`, a variant page; a part starts from a family's base page only when that page leads, so it starts from the app shell.")
        } else if let Some(b) = base {
            format!("the idea is a part of a page in `{b}`'s family; a part starts there only when `{b}` leads, so it starts from the app shell.")
        } else {
            "the idea is a part of a page and names no page, so it starts from the app shell.".into()
        }),
        IdeaKind::Page => None,
    }
}

fn capitalize(s: &str) -> String {
    // `place[0].toUpperCase() + place.slice(1)`; places are ASCII.
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Fixed coefficients of a logistic decision over build's own numbers: bias,
/// whole page, edit, blend margin over the shell, the shell's blend score, the
/// gap to the blend's second template, the idea's comma count, the text score
/// (shellcall) and its edit-word flag.
const LIFT: [f64; 9] = [-0.7707, 0.6706, -0.2642, 0.2815, -0.1621, 0.1759, 0.1713, 0.2891, -0.3491];

/// The decision replaces the shell with a page at or above this probability.
const LIFT_AT: f64 = 0.3;

/// The page template that replaces an app-shell start, or None to keep the
/// shell (`liftFromShell`).
fn lift_from_shell<'a>(
    ranked: &[RankedPage],
    kind: IdeaKind,
    catalog: &'a [PageTemplate],
    idea: &str,
    weights: Option<&WeightsFile>,
    shell_weights: Option<&ShellWeights>,
) -> Option<&'a PageTemplate> {
    let b = blend_summary(idea, ranked, pick_start(ranked, IdeaKind::Page, &HashSet::new()).as_ref(), catalog, weights)?;
    let best = b.best.as_ref()?;
    // A change to a page or app the builder already has keeps its shell.
    if has_edit_phrase(idea) {
        return None;
    }
    let text = shell_call_score(idea, kind, ranked, shell_weights);
    let x = [
        1.0,
        if kind == IdeaKind::Page { 1.0 } else { 0.0 },
        if kind == IdeaKind::Edit { 1.0 } else { 0.0 },
        b.best_score - b.shell,
        b.shell,
        b.best_score - b.second_score,
        idea.matches(',').count() as f64,
        text.as_ref().map(|t| t.score).unwrap_or(0.0),
        if text.as_ref().map(|t| t.edit).unwrap_or(false) { 1.0 } else { 0.0 },
    ];
    let logit = x.iter().enumerate().fold(0.0, |s, (i, v)| s + v * LIFT[i]);
    if 1.0 / (1.0 + super::js::exp(-logit)) < LIFT_AT {
        return None;
    }
    catalog.iter().find(|t| &t.name == best)
}

/// What a start is chosen from, beyond the ranker's list.
pub struct StartInputs<'a> {
    pub weights: Option<&'a WeightsFile>,
    pub shell_weights: Option<&'a ShellWeights>,
    /// The path a template is scaffolded to, quoted for a shell.
    pub place_of: &'a dyn Fn(&PageTemplate) -> Option<String>,
    /// A not-ready page template the idea names and search matched directly.
    pub unready: Option<String>,
    /// The last word of each component's name.
    pub piece_words: &'a HashSet<String>,
}

/// The start without its alternatives: `asTemplate` fields, then `basis` and
/// `reason`.
pub fn choose_start(
    ranked: &[RankedPage],
    kind: IdeaKind,
    page_names: &[String],
    direct_match: bool,
    catalog: &[PageTemplate],
    idea: &str,
    inputs: &StartInputs,
) -> Option<Map<String, Value>> {
    let direct: Option<&str> = if direct_match { page_names.first().map(|s| s.as_str()) } else { None };
    let unready = inputs.unready.as_deref();
    let loose = page_names.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(", ");
    let not_ready = |start_name: &str| format!("`{}` isn't ready yet, so build started from `{start_name}`.", unready.unwrap_or(""));
    let placed = |place: &str, start_name: &str| -> String {
        match direct {
            Some(d) if d != start_name => format!("Search matched `{d}` by name, but {place}"),
            _ => capitalize(place),
        }
    };
    let proposed = pick_start(ranked, kind, inputs.piece_words);
    let weighed: Option<Option<String>> = if kind == IdeaKind::Page {
        weigh_start(idea, ranked, proposed.as_ref(), catalog, inputs.weights, asks_for_new_page(idea, catalog))
    } else {
        None
    };
    // `kept`: Some(x) where the JS value is defined (x may be the shell's null).
    let kept: Option<Option<RankedPage>> = match &weighed {
        None => Some(proposed.clone()),
        Some(None) => Some(match &proposed {
            Some(p) if is_app_shell(Some(p)) || direct.is_some() => Some(p.clone()),
            _ => None,
        }),
        Some(Some(_)) => None,
    };
    let pick: Option<RankedPage> = match kept {
        None => {
            let w = weighed.clone().flatten().unwrap_or_default();
            ranked.iter().find(|r| r.name == w).cloned().or_else(|| proposed.clone())
        }
        Some(k) => {
            if is_app_shell(k.as_ref()) && direct.is_none() && !names_shell_variant(k.as_ref(), idea, catalog) {
                None
            } else {
                k
            }
        }
    };
    let lifted = if direct.is_none() && pick.as_ref().map(|p| p.family == "Shell").unwrap_or(true) {
        lift_from_shell(ranked, kind, catalog, idea, inputs.weights, inputs.shell_weights)
    } else {
        None
    };
    let closest = lifted.or_else(|| pick.as_ref().and_then(|p| catalog.iter().find(|t| t.name == p.name)));
    if let Some(closest) = closest {
        let agrees = Some(closest.name.as_str()) == direct;
        let place = match (&pick, lifted) {
            (Some(p), None) => placement(kind, p.base && p.family_named, None, None),
            _ => None,
        };
        let mut m = as_template(closest, (inputs.place_of)(closest).as_deref());
        m.insert("basis".into(), Value::String(if agrees { "direct" } else { "closest" }.into()));
        let reason = if unready.is_some() {
            not_ready(&closest.name)
        } else if let Some(place) = &place {
            placed(place, &closest.name)
        } else if agrees {
            "Matches the idea.".to_string()
        } else if let Some(d) = direct {
            format!("Search matched `{d}` by name, but this template fits more of the idea.")
        } else {
            "The closest template; none is exactly this page.".to_string()
        };
        m.insert("reason".into(), Value::String(reason));
        return Some(m);
    }
    for id in FALLBACK_STARTS {
        if let Some(shell) = catalog.iter().find(|t| t.name == *id) {
            let nearest = (ranked.first().map(|r| r.name == shell.name && r.hits > 0).unwrap_or(false))
                || (matches!(weighed, Some(None)) && proposed.as_ref().map(|p| p.family != "Shell").unwrap_or(false));
            let lead = ranked.first();
            let on_variant = kind == IdeaKind::Part
                && lead.map(|l| l.family_named && !l.base && !is_app_shell(Some(l))).unwrap_or(false);
            let variant = match lead {
                Some(l) if on_variant && named_outright(&[l.name.clone()], idea, catalog)[0] => Some(l.name.clone()),
                _ => None,
            };
            let base = match lead {
                Some(l) if on_variant => ranked.iter().find(|r| r.base && r.family == l.family).map(|r| r.name.clone()),
                _ => None,
            };
            let place = placement(kind, false, variant.as_deref(), base.as_deref());
            let mut m = as_template(shell, (inputs.place_of)(shell).as_deref());
            m.insert("basis".into(), Value::String("fallback".into()));
            let reason = if unready.is_some() {
                not_ready(&shell.name)
            } else if let Some(place) = &place {
                if variant.is_some() && variant.as_deref() == direct {
                    capitalize(place)
                } else {
                    placed(place, &shell.name)
                }
            } else if let Some(d) = direct {
                if matches!(weighed, Some(None)) {
                    format!("Search matched `{d}` by name, but the app shell is the closer start.")
                } else {
                    format!("Search matched `{d}` by name, but too little of the idea fits it, so start from the app shell.")
                }
            } else if nearest {
                "No template is a clear match; the app shell is the closest.".to_string()
            } else if !loose.is_empty() {
                format!("Search matched {loose} only loosely, so start from the app shell.")
            } else {
                "No template matched, so start from the app shell.".to_string()
            };
            m.insert("reason".into(), Value::String(reason));
            return Some(m);
        }
    }
    None
}

/// The next best page templates beside the start.
pub fn pick_start_alternatives(
    ranked: &[RankedPage],
    kind: IdeaKind,
    start_name: &str,
    catalog: &[PageTemplate],
    idea: &str,
    weights: Option<&WeightsFile>,
) -> Vec<RankedPage> {
    let eligible = pick_alternatives(ranked, start_name, ranked.len());
    let by_ranker: Vec<RankedPage> = eligible.iter().take(2).cloned().collect();
    if kind != IdeaKind::Page {
        return by_ranker;
    }
    let order = blend_order(idea, ranked, pick_start(ranked, kind, &HashSet::new()).as_ref(), catalog, weights);
    let (Some(weights), Some(order)) = (weights, order) else { return by_ranker };
    let listed: HashSet<&str> = weights.candidates.iter().map(|s| s.as_str()).collect();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for (i, name) in order.iter().enumerate() {
        at.insert(name.as_str(), i);
    }
    let slots: Vec<Option<RankedPage>> =
        by_ranker.iter().map(|r| if listed.contains(r.name.as_str()) { None } else { Some(r.clone()) }).collect();
    let mut rest: Vec<RankedPage> = eligible
        .iter()
        .filter(|r| listed.contains(r.name.as_str()) && at.contains_key(r.name.as_str()))
        .cloned()
        .collect();
    rest.sort_by_key(|r| at[r.name.as_str()]);
    let mut rest = rest.into_iter();
    slots.into_iter().filter_map(|slot| slot.or_else(|| rest.next())).collect()
}

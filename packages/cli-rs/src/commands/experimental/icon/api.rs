//! Port of `api/icon` (dispatcher, options, records, the read leaves:
//! search, detail, list, definitions, set icons) over the icon-set discovery
//! seam.

use super::meanings;
use super::ranking::{self, Entry};
use crate::cli::command::Suggestion;
use crate::discovery::icon_definition_discovery as defs;
use crate::discovery::icon_set_discovery::{self as isd, DiscoveredIconSet, IconSetChoice, WithdrawnIconSet};
use crate::discovery::nodepath as np;
use crate::json::{Map, Value};

pub const DEFAULT_ICON_LIMIT: f64 = 10.0;

#[derive(Debug, Clone)]
pub struct IconError {
    pub message: String,
    pub suggestions: Vec<Suggestion>,
    pub code: String,
}

pub fn ierr(message: impl Into<String>, suggestions: Vec<Suggestion>, code: &str) -> IconError {
    IconError { message: message.into(), suggestions, code: code.into() }
}

/// One installed icon set.
pub type IconSet = DiscoveredIconSet;

/// The project's installed sets in tie order, the withdrawn ones, and the
/// project's choice (indexes into `sets`).
pub struct IconSets {
    pub sets: Vec<IconSet>,
    pub withdrawn: Vec<WithdrawnIconSet>,
    pub choice: IconSetChoice,
}

/// `loadIconSets(cwd)`: `Project.load(cwd).iconSets({experimental: true})`.
pub fn load_icon_sets(cwd: &str) -> Result<IconSets, IconError> {
    // A config that fails to load fails the command, as Project.load throws.
    let project = crate::discovery::project::Project::load(&np::resolve1(cwd)).map_err(|m| ierr(m, vec![], "ERR_UNKNOWN"))?;
    let (sets, withdrawn, choice) = isd::project_icon_sets(&project);
    Ok(IconSets { sets, withdrawn, choice })
}

pub fn icon_set_key(s: &IconSet) -> String {
    s.key()
}

/// `setsNamed`.
pub fn sets_named<'a>(sets: &'a [IconSet], selector: &str) -> Vec<&'a IconSet> {
    let exact: Vec<&IconSet> = sets.iter().filter(|s| icon_set_key(s) == selector).collect();
    if !exact.is_empty() {
        exact
    } else {
        sets.iter().filter(|s| s.name == selector).collect()
    }
}

/// `withdrawnReason(withdrawn, selector)`.
fn withdrawn_reason(withdrawn: &[WithdrawnIconSet], selector: &str) -> Option<String> {
    let named = isd::withdrawn_named(withdrawn, selector);
    if named.is_empty() {
        return None;
    }
    Some(format!(
        "Icon set \"{selector}\" is installed but withdrawn: {}",
        named.iter().map(|w| w.reason.clone()).collect::<Vec<_>>().join(" ")
    ))
}

/// The command that makes an installed set the project's main set.
pub const ICON_USE_COMMAND: &str = "astryx experimental icon use <set>";

/// The command that reads the guide to making an icon set.
pub const ICON_SET_GUIDE_COMMAND: &str = "astryx docs cli/experimental/icon-sets";

/// The discover query that finds the icon sets a project could add.
pub const ICON_PACK_QUERY: &str = "icon set";

/// `noIconSetNext(discoverListsPacks)`: what to do when no icon set is
/// installed.
pub fn no_icon_set_next(discover_lists_packs: bool) -> String {
    let using = format!("then run `{ICON_USE_COMMAND}`. To make your own set, read `{ICON_SET_GUIDE_COMMAND}`.");
    if discover_lists_packs {
        format!("Find an icon set with `astryx discover \"{ICON_PACK_QUERY}\"`, install it, {using}")
    } else {
        format!("Install a package that ships an icon set, {using}")
    }
}

/// `discoverListsIconSet(cwd)`: whether `astryx discover "icon set"` lists an
/// icon set the project could add, read from the saved copies of its
/// discover catalogs. No discover source is called, so before a discover run
/// has saved a copy this is false.
pub fn discover_lists_icon_set(cwd: &str) -> bool {
    match crate::commands::discover::env_at(std::path::Path::new(cwd), &crate::cli::env::cli_root()) {
        Ok(env) => crate::commands::discover::api::lists_to_add(&env, ICON_PACK_QUERY, "icon-set"),
        Err(_) => false,
    }
}

/// `coreComponentNames(cwd)`: the component names of the Core the project
/// reads; empty when there is none or it cannot be read.
pub fn core_component_names(cwd: &str) -> Vec<String> {
    let Ok(project) = crate::discovery::project::Project::load(&np::resolve1(cwd)) else { return Vec::new() };
    let Some(core) = project.core_dir() else { return Vec::new() };
    match crate::discovery::component_discovery::try_discover_components(std::path::Path::new(&core)) {
        Ok(groups) => groups.into_values().flatten().collect(),
        Err(_) => Vec::new(),
    }
}

/// `unusableSet`.
pub fn unusable_set(sets: &[IconSet], withdrawn: &[WithdrawnIconSet], selector: &str) -> IconError {
    let reason = withdrawn_reason(withdrawn, selector);
    if reason.is_none() && sets.is_empty() {
        return if withdrawn.is_empty() {
            ierr(
                format!("No icon set named \"{selector}\": no icon set is installed."),
                vec![
                    Suggestion::new(ICON_USE_COMMAND, "after you install a package that ships an icon set"),
                    Suggestion::new(ICON_SET_GUIDE_COMMAND, "make your own icon set"),
                ],
                "ERR_NOT_FOUND",
            )
        } else {
            ierr(
                format!("No installed icon set named \"{selector}\""),
                vec![Suggestion::new("astryx experimental icon --list", "why each installed set is withdrawn")],
                "ERR_NOT_FOUND",
            )
        };
    }
    let candidates: Vec<String> = sets.iter().flat_map(|s| [s.name.clone(), icon_set_key(s)]).collect();
    ierr(
        reason.unwrap_or_else(|| format!("No installed icon set named \"{selector}\"")),
        closest(selector, &candidates, "installed icon set", 5),
        "ERR_NOT_FOUND",
    )
}

/// `oneNamedSet`.
pub fn one_named_set<'a>(sets: &'a [IconSet], withdrawn: &[WithdrawnIconSet], selector: &str) -> Result<&'a IconSet, IconError> {
    let named = sets_named(sets, selector);
    if named.is_empty() {
        return Err(unusable_set(sets, withdrawn, selector));
    }
    if named.len() > 1 {
        return Err(ierr(
            format!("\"{selector}\" names {} sets; name one as <package>/<set>", named.len()),
            named.iter().map(|s| Suggestion::new(icon_set_key(s), "name the package")).collect(),
            "ERR_INVALID_ARGUMENT",
        ));
    }
    Ok(named[0])
}

/// `levenshteinDistance` over UTF-16 code units.
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<u16> = a.encode_utf16().collect();
    let b: Vec<u16> = b.encode_utf16().collect();
    // levenshtein.mjs: a length gap over 5 is never a match.
    if a.len().abs_diff(b.len()) > 5 {
        return 999;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// `closest(wanted, candidates, reason, max)`.
pub fn closest(wanted: &str, candidates: &[String], reason: &str, max: usize) -> Vec<Suggestion> {
    let mut seen: Vec<String> = Vec::new();
    for c in candidates {
        if !seen.contains(c) {
            seen.push(c.clone());
        }
    }
    let mut scored: Vec<(usize, String)> = seen.into_iter().map(|n| (levenshtein(wanted, &n), n)).collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| crate::text::compare_text::compare_text(&a.1, &b.1)));
    scored.into_iter().take(max).map(|(_, n)| Suggestion::new(n, reason)).collect()
}

/// `refuseIgnoredPairs`.
pub fn refuse_ignored_pairs(given: &[(&str, bool)], pairs: &[(&str, &str)]) -> Result<(), IconError> {
    let has = |k: &str| given.iter().any(|(n, v)| *n == k && *v);
    for (a, b) in pairs {
        if has(a) && has(b) {
            return Err(ierr(format!("{a} and {b} cannot be used together"), vec![], "ERR_INVALID_OPTION"));
        }
    }
    Ok(())
}

/// JS `Number(string)`.
pub fn js_number(s: &str) -> f64 {
    let t = crate::commands::gap_report::api::js_trim(s);
    if t.is_empty() {
        return 0.0;
    }
    let radix = |p: &str, r: u32| -> Option<f64> {
        let rest = t.strip_prefix(p).or_else(|| t.strip_prefix(&p.to_uppercase()))?;
        if rest.is_empty() {
            return Some(f64::NAN);
        }
        let mut v = 0f64;
        for c in rest.chars() {
            v = v * r as f64 + c.to_digit(r)? as f64;
        }
        Some(v)
    };
    for (p, r) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if t.len() >= 2 && t[..2].eq_ignore_ascii_case(p) {
            return radix(p, r).unwrap_or(f64::NAN);
        }
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    let valid = {
        let b = t.strip_prefix(['+', '-']).unwrap_or(t);
        let (mant, exp) = match b.find(['e', 'E']) {
            Some(i) => (&b[..i], Some(&b[i + 1..])),
            None => (b, None),
        };
        let mant_ok = {
            let parts: Vec<&str> = mant.splitn(2, '.').collect();
            let int = parts[0];
            let frac = parts.get(1).copied().unwrap_or("");
            (!int.is_empty() || !frac.is_empty())
                && int.chars().all(|c| c.is_ascii_digit())
                && frac.chars().all(|c| c.is_ascii_digit())
        };
        let exp_ok = exp.is_none_or(|e| {
            let e = e.strip_prefix(['+', '-']).unwrap_or(e);
            !e.is_empty() && e.chars().all(|c| c.is_ascii_digit())
        });
        mant_ok && exp_ok
    };
    if !valid {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

pub struct IconOptions {
    pub list: bool,
    pub set: Option<String>,
    pub limit: Option<f64>,
    pub all_icons: bool,
    pub definitions: bool,
}

/// `passed(value)` for a string option.
fn passed_str(v: &Option<String>) -> bool {
    v.as_deref().is_some_and(|s| !s.is_empty())
}

/// `REFERENCE_RE`: `<set>/<id>` or `<package>/<set>/<id>`.
pub fn is_reference(s: &str) -> bool {
    let Some(first) = s.chars().next() else { return false };
    if crate::discovery::paths::js_ws(first) || first == '/' || s.chars().any(crate::discovery::paths::js_ws) {
        return false;
    }
    let Some(slash) = s.rfind('/') else { return false };
    if slash == 0 {
        return false;
    }
    let id = &s[slash + 1..];
    !id.is_empty() && id.split('-').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
}

pub enum IconResult {
    List(Value),
    Definitions(Value),
    SetIcons(Value),
    Search(Value),
    Detail { package: String, data: Value },
}

/// The `icon(query, options)` dispatcher.
pub fn icon(query: Option<&str>, o: &IconOptions, cwd: &str) -> Result<IconResult, IconError> {
    let given = crate::commands::gap_report::api::js_trim(query.unwrap_or(""));
    // Every listing takes nothing the others take, and a query or one icon
    // takes no listing.
    refuse_ignored_pairs(
        &[
            ("a query", !given.is_empty()),
            ("--list", o.list),
            ("--definitions", o.definitions),
            ("--all-icons", o.all_icons),
            ("--set", passed_str(&o.set)),
            ("--limit", o.limit.is_some()),
            ("a <set>/<id> query", is_reference(given)),
        ],
        &[
            ("--list", "a query"),
            ("--list", "--definitions"),
            ("--list", "--all-icons"),
            ("--list", "--set"),
            ("--list", "--limit"),
            ("--definitions", "a query"),
            ("--definitions", "--all-icons"),
            ("--definitions", "--limit"),
            ("--all-icons", "a query"),
            ("--all-icons", "--limit"),
            ("a <set>/<id> query", "--set"),
            ("a <set>/<id> query", "--limit"),
        ],
    )?;
    let limit = o.limit.unwrap_or(DEFAULT_ICON_LIMIT);
    let term = given;
    if o.list {
        return Ok(IconResult::List(icon_list(cwd)?));
    }
    if o.definitions {
        return Ok(IconResult::Definitions(icon_definitions(cwd, o.set.as_deref())?));
    }
    if o.all_icons {
        let Some(set) = &o.set else {
            return Err(ierr(
                "--all-icons lists every icon of one set: pass --set",
                vec![Suggestion::new("astryx experimental icon --set <name> --all-icons", "list one set's icons")],
                "ERR_INVALID_ARGUMENT",
            ));
        };
        return icon_set_icons(cwd, set).map(IconResult::SetIcons);
    }
    if term.is_empty() {
        return Err(ierr(
            "An icon query is required",
            vec![
                Suggestion::new("astryx experimental icon delete", "find icons by meaning"),
                Suggestion::new("astryx experimental icon --list", "list the installed sets"),
            ],
            "ERR_MISSING_ARGUMENT",
        ));
    }
    if !(limit.fract() == 0.0 && limit.is_finite()) || limit <= 0.0 {
        return Err(ierr(
            format!("Invalid limit \"{}\". Must be a positive integer.", crate::json::js_number_to_string(limit)),
            vec![],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    if is_reference(term) {
        return icon_detail(term, cwd);
    }
    icon_search(term, cwd, o.set.as_deref(), limit).map(IconResult::Search)
}

fn str_array(v: impl IntoIterator<Item = String>) -> Value {
    Value::Array(v.into_iter().map(Value::String).collect())
}

/// `icon.list`.
fn icon_list(cwd: &str) -> Result<Value, IconError> {
    let IconSets { sets, withdrawn, choice } = load_icon_sets(cwd)?;
    let astryx = defs::astryx_icon_definitions().definitions;
    let built_in: Vec<String> = astryx.iter().filter(|d| d.built_in()).map(|d| d.name().to_string()).collect();
    let order: Vec<usize> = if choice.status == "selected" { choice.order.clone() } else { Vec::new() };
    let unchosen = choice.status == "ambiguous" && choice.configured.is_none();
    let mut data = Map::new();
    data.insert("status".into(), Value::String(choice.status.into()));
    data.insert("projectSet".into(), choice.set.map(|i| Value::String(icon_set_key(&sets[i]))).unwrap_or(Value::Null));
    data.insert("reason".into(), Value::String(choice.reason.clone()));
    data.insert("order".into(), str_array(order.iter().map(|&i| icon_set_key(&sets[i]))));
    data.insert("variant".into(), choice.variant.clone().map(Value::String).unwrap_or(Value::Null));
    data.insert(
        "backups".into(),
        Value::Array(
            choice
                .backups
                .iter()
                .map(|b| {
                    let mut m = Map::new();
                    m.insert("iconSet".into(), Value::String(b.selector.clone()));
                    m.insert("status".into(), Value::String(b.status.into()));
                    m.insert("reason".into(), Value::String(b.reason.clone()));
                    Value::Object(m)
                })
                .collect(),
        ),
    );
    if unchosen {
        data.insert(
            "next".into(),
            Value::String(format!(
                "{} icon sets are installed and none is your main set: run `{}`.",
                sets.len(),
                isd::ICON_USE_ORDER_COMMAND
            )),
        );
    } else if sets.is_empty() && withdrawn.is_empty() {
        data.insert("next".into(), Value::String(no_icon_set_next(discover_lists_icon_set(cwd))));
    }
    let list: Vec<Value> = sets
        .iter()
        .enumerate()
        .map(|(i, set)| {
            let rank = order.iter().position(|&o| o == i);
            let mapped: Vec<String> = set.data.get("map").and_then(|m| m.as_object()).map(|m| m.keys().cloned().collect()).unwrap_or_default();
            let has = |n: &str| mapped.iter().any(|k| k == n);
            let mut m = Map::new();
            m.insert("name".into(), Value::String(set.name.clone()));
            m.insert("displayName".into(), Value::String(set.display_name.clone()));
            m.insert("description".into(), Value::String(set.description.clone()));
            m.insert("package".into(), Value::String(set.package.clone()));
            m.insert("license".into(), Value::String(set.license.clone()));
            m.insert("iconCount".into(), Value::from(ranking::icons_of(set).len()));
            m.insert("default".into(), set.data.get("default").cloned().unwrap_or(Value::Null));
            m.insert("variants".into(), set.data.get("variants").cloned().unwrap_or(Value::Null));
            let mut bi = Map::new();
            bi.insert("mapped".into(), Value::from(built_in.iter().filter(|n| has(n)).count()));
            bi.insert("total".into(), Value::from(built_in.len()));
            bi.insert("missing".into(), str_array(built_in.iter().filter(|n| !has(n)).cloned()));
            let (covered, total) = defs::astryx_definition_coverage(&mapped);
            let mut ax = Map::new();
            ax.insert("mapped".into(), Value::from(covered));
            ax.insert("total".into(), Value::from(total));
            let mut cov = Map::new();
            cov.insert("builtIn".into(), Value::Object(bi));
            cov.insert("astryx".into(), Value::Object(ax));
            cov.insert("own".into(), str_array(set.definitions.iter().map(|d| d.name().to_string())));
            m.insert("coverage".into(), Value::Object(cov));
            m.insert("project".into(), Value::Bool(choice.set == Some(i)));
            m.insert(
                "role".into(),
                match rank {
                    Some(0) => Value::String("main".into()),
                    Some(_) => Value::String("backup".into()),
                    None => Value::Null,
                },
            );
            m.insert("rank".into(), rank.map(|r| Value::from(r + 1)).unwrap_or(Value::Null));
            // A set the list leaves out draws no look in the project.
            if let Some(variant) = choice.variant.as_deref().filter(|v| !v.is_empty()) {
                let look = if rank.is_none() { None } else { isd::icon_set_look(set, variant) };
                m.insert("look".into(), look.map(Value::String).unwrap_or(Value::Null));
            }
            Value::Object(m)
        })
        .collect();
    data.insert("sets".into(), Value::Array(list));
    data.insert(
        "withdrawn".into(),
        Value::Array(
            withdrawn
                .iter()
                .map(|w| {
                    let mut m = Map::new();
                    m.insert("name".into(), Value::String(w.name.clone()));
                    m.insert("package".into(), Value::String(w.package.clone()));
                    m.insert("reason".into(), Value::String(w.reason.clone()));
                    Value::Object(m)
                })
                .collect(),
        ),
    );
    Ok(Value::Object(data))
}

/// `icon.definitions`.
fn icon_definitions(cwd: &str, selector: Option<&str>) -> Result<Value, IconError> {
    let checked = checked_set(cwd, selector)?;
    let meanings = meanings::template_icon_meanings();
    let mut data = Map::new();
    data.insert("set".into(), checked.as_ref().map(|(k, _)| Value::String(k.clone())).unwrap_or(Value::Null));
    let list: Vec<Value> = defs::astryx_icon_definitions()
        .definitions
        .iter()
        .map(|d| {
            let doc = &d.doc;
            let mut m = Map::new();
            m.insert("name".into(), Value::String(d.name().to_string()));
            m.insert("builtIn".into(), Value::Bool(d.built_in()));
            m.insert("description".into(), doc.get("description").cloned().unwrap_or(Value::Null));
            m.insert("words".into(), doc.get("words").cloned().unwrap_or(Value::Null));
            for k in ["group", "replaces"] {
                if let Some(v) = doc.get(k).filter(|v| v.as_str().is_some_and(|s| !s.is_empty())) {
                    m.insert(k.into(), v.clone());
                }
            }
            m.insert("templates".into(), Value::from(meanings.iter().find(|t| t.definition == d.name()).map(|t| t.templates).unwrap_or(0)));
            if let Some((_, map)) = &checked {
                let has = |n: &str| map.as_object().is_some_and(|o| o.contains_key(n));
                if has(d.name()) {
                    m.insert("mapped".into(), Value::Bool(true));
                } else {
                    m.insert("mapped".into(), Value::Bool(false));
                    let fallback =
                        crate::commands::template::placeholders::meaning_with_fallbacks(d.name()).into_iter().skip(1).find(|n| has(n));
                    if let Some(f) = fallback {
                        m.insert("fallback".into(), Value::String(f));
                    }
                }
            }
            Value::Object(m)
        })
        .collect();
    data.insert("definitions".into(), Value::Array(list));
    Ok(Value::Object(data))
}

/// `checkedSet(cwd, selector)`: the set the definitions are checked against,
/// as (key, map).
fn checked_set(cwd: &str, selector: Option<&str>) -> Result<Option<(String, Value)>, IconError> {
    let entry = |set: &IconSet| (icon_set_key(set), set.data.get("map").cloned().unwrap_or_else(|| Value::Object(Map::new())));
    let local = super::writer::find_local_icon_set(cwd, selector).ok();
    if let (Some(_), Some(l)) = (selector, &local) {
        return Ok(Some(entry(&l.set)));
    }
    if let Some(sel) = selector {
        let IconSets { sets, withdrawn, .. } = load_icon_sets(cwd)?;
        return Ok(Some(entry(one_named_set(&sets, &withdrawn, sel)?)));
    }
    // A project config this CLI cannot load names no set: the list still
    // answers, unchecked or checked against the local set.
    if let Ok(IconSets { sets, choice, .. }) = load_icon_sets(cwd) {
        if choice.status == "selected" {
            if let Some(i) = choice.set {
                return Ok(Some(entry(&sets[i])));
            }
        }
    }
    Ok(local.map(|l| entry(&l.set)))
}

/// `icon.setIcons`.
fn icon_set_icons(cwd: &str, set: &str) -> Result<Value, IconError> {
    let IconSets { sets, withdrawn, .. } = load_icon_sets(cwd)?;
    let only = one_named_set(&sets, &withdrawn, set)?;
    let mut drawn: Vec<(String, Vec<String>)> = Vec::new();
    if let Some(m) = only.data.get("map").and_then(|m| m.as_object()) {
        for (definition, id) in m {
            let id = id.as_str().unwrap_or("").to_string();
            match drawn.iter_mut().find(|(i, _)| *i == id) {
                Some((_, l)) => l.push(definition.clone()),
                None => drawn.push((id, vec![definition.clone()])),
            }
        }
    }
    let mut icons = ranking::icons_of(only);
    let id_of = |v: &Value| v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
    icons.sort_by(|a, b| crate::discovery::jsort::cmp_utf16(&id_of(a), &id_of(b)));
    let mut data = Map::new();
    data.insert("set".into(), Value::String(only.name.clone()));
    data.insert("package".into(), Value::String(only.package.clone()));
    data.insert("iconCount".into(), Value::from(icons.len()));
    data.insert(
        "icons".into(),
        Value::Array(
            icons
                .iter()
                .map(|i| {
                    let id = id_of(i);
                    let mut definitions = drawn.iter().find(|(d, _)| *d == id).map(|(_, l)| l.clone()).unwrap_or_default();
                    definitions.sort_by(|a, b| crate::discovery::jsort::cmp_utf16(a, b));
                    let mut m = Map::new();
                    m.insert("id".into(), Value::String(id));
                    m.insert("export".into(), i.get("export").cloned().unwrap_or(Value::Null));
                    m.insert("words".into(), i.get("words").cloned().unwrap_or(Value::Null));
                    m.insert("definitions".into(), str_array(definitions));
                    Value::Object(m)
                })
                .collect(),
        ),
    );
    Ok(Value::Object(data))
}

/// `projectLooks(choice)`: the look each set in the project's list draws, by
/// `<package>/<set>`.
fn project_looks(sets: &[IconSet], choice: &IconSetChoice) -> Vec<(String, String)> {
    let Some(variant) = choice.variant.as_deref().filter(|v| !v.is_empty()) else { return Vec::new() };
    choice.order.iter().map(|&i| (icon_set_key(&sets[i]), variant.to_string())).collect()
}

/// `icon.search`.
fn icon_search(query: &str, cwd: &str, set: Option<&str>, limit: f64) -> Result<Value, IconError> {
    let IconSets { sets, withdrawn, choice } = load_icon_sets(cwd)?;
    let no_set = sets.is_empty() && withdrawn.is_empty();
    let looks = project_looks(&sets, &choice);
    let names = std::cell::OnceCell::new();
    let component_names = || names.get_or_init(|| core_component_names(cwd)).clone();
    rank_icon_sets(&sets, &withdrawn, query, set, limit, &looks, no_set && discover_lists_icon_set(cwd), &component_names)
}

/// `rankIconSets(sets, withdrawn, query, options)`.
#[allow(clippy::too_many_arguments)]
pub fn rank_icon_sets(
    sets: &[IconSet],
    withdrawn: &[WithdrawnIconSet],
    query: &str,
    set: Option<&str>,
    limit: f64,
    looks: &[(String, String)],
    discover_lists_packs: bool,
    component_names: &dyn Fn() -> Vec<String>,
) -> Result<Value, IconError> {
    let searched: Vec<&IconSet> = match set {
        Some(sel) => {
            let named = sets_named(sets, sel);
            if named.is_empty() {
                return Err(unusable_set(sets, withdrawn, sel));
            }
            named
        }
        None => sets.iter().collect(),
    };
    // A withdrawn set is installed: `--list` says why it cannot be used.
    if sets.is_empty() && withdrawn.is_empty() {
        return Ok(no_icon_set(query, limit, discover_lists_packs, component_names));
    }
    let ranked = ranking::rank_icons(&searched, query, true, component_names);
    // A word start answers only when nothing matches a whole word, and a
    // partial match only when nothing matches a whole word or a word start.
    let matches = ranking::answering_matches(ranked);
    let count = matches.len();
    let shown: Vec<Entry> = matches
        .into_iter()
        .take(limit as usize)
        .map(|m| with_relatives(in_look(m, &searched, looks), &searched))
        .collect();
    let mut data = Map::new();
    data.insert("query".into(), Value::String(crate::commands::gap_report::api::js_trim(query).to_string()));
    data.insert("matchCount".into(), Value::from(count));
    data.insert(
        "matches".into(),
        Value::Array(with_meaning_imports(shown, query, &searched, component_names).into_iter().map(Value::Object).collect()),
    );
    Ok(Value::Object(data))
}

fn entry_str(e: &Entry, k: &str) -> String {
    e.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

fn entry_definitions(e: &Entry) -> Vec<String> {
    e.get("definitions").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

fn set_of_entry<'a>(sets: &[&'a IconSet], e: &Entry) -> Option<&'a IconSet> {
    let (package, name) = (entry_str(e, "package"), entry_str(e, "set"));
    sets.iter().copied().find(|s| s.package == package && s.name == name)
}

/// `withMeaningImports(matches, query, sets, componentNames)`.
fn with_meaning_imports(matches: Vec<Entry>, query: &str, sets: &[&IconSet], component_names: &dyn Fn() -> Vec<String>) -> Vec<Entry> {
    if !matches.iter().any(|m| !entry_definitions(m).is_empty()) {
        return matches;
    }
    // Sets with no definitions of their own share one order.
    let mut ranks: Vec<(Option<String>, Box<dyn Fn(&str) -> usize>)> = Vec::new();
    matches
        .into_iter()
        .map(|mut m| {
            let definitions = entry_definitions(&m);
            if definitions.is_empty() {
                return m;
            }
            let set = set_of_entry(sets, &m);
            let key = set.filter(|s| !s.definitions.is_empty()).map(icon_set_key);
            if !ranks.iter().any(|(k, _)| *k == key) {
                ranks.push((key.clone(), meaning_rank(query, set, component_names)));
            }
            let rank = &ranks.iter().find(|(k, _)| *k == key).unwrap().1;
            let mut sorted = definitions.clone();
            sorted.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| crate::discovery::jsort::cmp_utf16(a, b)));
            let meaning = &sorted[0];
            let line = ranking::import_line(&entry_str(&m, "export"), &entry_str(&m, "module"), Some(&super::writer::icon_export_name(meaning)));
            m.insert("meaningImport".into(), Value::String(line));
            m
        })
        .collect()
}

/// `meaningRank(query, set, componentNames)`: the definitions the query
/// matches, best first, then the built-in ones, then the rest.
fn meaning_rank(query: &str, set: Option<&IconSet>, component_names: &dyn Fn() -> Vec<String>) -> Box<dyn Fn(&str) -> usize> {
    let astryx: Vec<Value> = defs::astryx_icon_definitions().definitions.iter().map(|d| d.doc.clone()).collect();
    let name_of = |d: &Value| d.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let names: Vec<String> = astryx.iter().map(name_of).collect();
    let mut docs = astryx.clone();
    if let Some(s) = set {
        docs.extend(s.definitions.iter().map(|d| d.doc.clone()).filter(|d| !names.contains(&name_of(d))));
    }
    let matched: Vec<String> = definition_matches(query, &docs, set.map(|s| &s.definition_aliases), component_names)
        .into_iter()
        .map(|(doc, _)| name_of(&doc))
        .collect();
    let built_in: Vec<String> = astryx.iter().filter(|d| d.get("builtIn").and_then(|v| v.as_bool()) == Some(true)).map(name_of).collect();
    Box::new(move |name: &str| match matched.iter().position(|m| m == name) {
        Some(p) => p,
        None => matched.len() + if built_in.iter().any(|b| b == name) { 0 } else { 1 },
    })
}

/// `withRelatives(match, sets)`.
fn with_relatives(mut m: Entry, sets: &[&IconSet]) -> Entry {
    let definitions = entry_definitions(&m);
    if definitions.is_empty() {
        return m;
    }
    let set = set_of_entry(sets, &m);
    let mut docs: Vec<Value> = defs::astryx_icon_definitions().definitions.iter().map(|d| d.doc.clone()).collect();
    if let Some(s) = set {
        docs.extend(s.definitions.iter().map(|d| d.doc.clone()));
    }
    let relatives = defs::definition_relatives(&definitions, &docs);
    if !relatives.is_empty() {
        m.insert("relatives".into(), relatives_json(&relatives));
    }
    m
}

fn relatives_json(relatives: &[(String, String)]) -> Value {
    Value::Array(
        relatives
            .iter()
            .map(|(d, desc)| {
                let mut o = Map::new();
                o.insert("definition".into(), Value::String(d.clone()));
                o.insert("description".into(), Value::String(desc.clone()));
                Value::Object(o)
            })
            .collect(),
    )
}

/// `inLook(match, sets, looks)`.
fn in_look(mut m: Entry, sets: &[&IconSet], looks: &[(String, String)]) -> Entry {
    let key = format!("{}/{}", entry_str(&m, "package"), entry_str(&m, "set"));
    let Some((_, variant)) = looks.iter().find(|(k, _)| *k == key) else { return m };
    let Some(set) = set_of_entry(sets, &m) else { return m };
    let id = entry_str(&m, "id");
    let Some(icon) = ranking::icons_of(set).into_iter().find(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str())) else {
        return m;
    };
    let (module, export) = isd::icon_look_export(&icon, set, Some(variant));
    let look = isd::missing_icon_look(&icon, set, Some(variant));
    m.insert("module".into(), Value::String(module.clone()));
    m.insert("export".into(), Value::String(export.clone()));
    m.insert("import".into(), Value::String(ranking::import_line(&export, &module, None)));
    if let Some((asked, used)) = look {
        let mut o = Map::new();
        o.insert("asked".into(), Value::String(asked));
        o.insert("used".into(), used.map(Value::String).unwrap_or(Value::Null));
        m.insert("look".into(), Value::Object(o));
    }
    m
}

/// `noIconSet(query, limit, discoverListsPacks, componentNames)`: the answer
/// when no icon set is installed.
fn no_icon_set(query: &str, limit: f64, discover_lists_packs: bool, component_names: &dyn Fn() -> Vec<String>) -> Value {
    let docs: Vec<Value> = defs::astryx_icon_definitions().definitions.iter().map(|d| d.doc.clone()).collect();
    let name_of = |d: &Value| d.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let built = |d: &Value| d.get("builtIn").and_then(|v| v.as_bool()) == Some(true);
    let by_name = |n: &str| docs.iter().find(|d| name_of(d) == n);
    let found: Vec<Value> = definition_matches(query, &docs, None, component_names).into_iter().map(|(d, _)| d).collect();
    let matched: Vec<String> = found.iter().filter(|d| built(d)).map(name_of).collect();
    // With no set, Core draws only the built-in definitions, so a matching
    // definition that Core does not draw lists the built-in that draws in
    // its place. Only the ones that rank above every matching definition
    // with no such built-in count.
    let drawn_as = |d: &Value| -> Option<Value> {
        crate::commands::template::placeholders::meaning_with_fallbacks(&name_of(d))
            .iter()
            .filter_map(|n| by_name(n))
            .find(|each| built(each))
            .cloned()
    };
    let end = found.iter().position(|d| drawn_as(d).is_none());
    let counted: &[Value] = match end {
        Some(e) => &found[..e],
        None => &found[..],
    };
    let mut ordered: Vec<Value> = Vec::new();
    for d in counted {
        if let Some(drawn) = drawn_as(d).filter(|x| matched.contains(&name_of(x))) {
            ordered.push(drawn);
        }
    }
    ordered.extend(found.iter().filter(|d| built(d)).cloned());
    for d in counted {
        if built(d) {
            continue;
        }
        if let Some(drawn) = drawn_as(d).filter(|x| !matched.contains(&name_of(x))) {
            ordered.push(drawn);
        }
    }
    ordered.extend(found.iter().filter(|d| !built(d)).cloned());
    let mut unique: Vec<Value> = Vec::new();
    for d in ordered {
        if !unique.iter().any(|u| name_of(u) == name_of(&d)) {
            unique.push(d);
        }
    }
    let definitions: Vec<Value> = unique
        .iter()
        .take(limit as usize)
        .map(|d| {
            let relatives = defs::definition_relatives(&[name_of(d)], &docs);
            let mut o = Map::new();
            o.insert("name".into(), Value::String(name_of(d)));
            o.insert("builtIn".into(), Value::Bool(built(d)));
            o.insert("description".into(), d.get("description").cloned().unwrap_or(Value::Null));
            if let Some(g) = d.get("group").filter(|v| v.as_str().is_some_and(|s| !s.is_empty())) {
                o.insert("group".into(), g.clone());
            }
            if !relatives.is_empty() {
                o.insert("relatives".into(), relatives_json(&relatives));
            }
            Value::Object(o)
        })
        .collect();
    let mut data = Map::new();
    data.insert("query".into(), Value::String(crate::commands::gap_report::api::js_trim(query).to_string()));
    data.insert("matchCount".into(), Value::from(0));
    data.insert("matches".into(), Value::Array(vec![]));
    data.insert("reason".into(), Value::String("No icon set is installed.".into()));
    data.insert("definitions".into(), Value::Array(definitions));
    data.insert("next".into(), Value::String(no_icon_set_next(discover_lists_packs)));
    Value::Object(data)
}

/// A definition's name as an icon id: `chevronDown` is `chevron-down`.
fn definition_id(name: &str) -> String {
    ranking::spoken_name(name).replace(' ', "-")
}

/// `definitionMatches(query, docs, replacements, {componentNames})`: the
/// definitions that answer a query, each with its score, ranked as the
/// search ranks a set's icons.
pub fn definition_matches(
    query: &str,
    docs: &[Value],
    aliases: Option<&crate::discovery::replacement_aliases::ReplacementAliases>,
    component_names: &dyn Fn() -> Vec<String>,
) -> Vec<(Value, f64)> {
    let set = definition_set(docs, aliases);
    let ranked = ranking::answering_matches(ranking::rank_icons(&[&set], query, true, component_names));
    ranked
        .into_iter()
        .filter_map(|m| {
            let id = entry_str(&m, "id");
            docs.iter()
                .rev()
                .find(|d| definition_id(d.get("name").and_then(|v| v.as_str()).unwrap_or("")) == id)
                .map(|d| (d.clone(), ranking::score(&m)))
        })
        .collect()
}

/// `definitionSet(docs, replacements)`: icon definitions read as one set
/// whose `map` names one icon for each definition.
fn definition_set(docs: &[Value], aliases: Option<&crate::discovery::replacement_aliases::ReplacementAliases>) -> IconSet {
    let name_of = |d: &Value| d.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mut map = Map::new();
    let mut icons = Vec::new();
    for d in docs {
        let name = name_of(d);
        map.insert(name.clone(), Value::String(definition_id(&name)));
        let mut icon = Map::new();
        icon.insert("id".into(), Value::String(definition_id(&name)));
        icon.insert("export".into(), Value::String(name));
        icon.insert("words".into(), Value::Array(vec![]));
        icons.push(Value::Object(icon));
    }
    let mut data = Map::new();
    data.insert("schemaVersion".into(), Value::from(1));
    data.insert("module".into(), Value::String("@astryxdesign/cli".into()));
    data.insert("map".into(), Value::Object(map));
    data.insert("icons".into(), Value::Array(icons));
    let mut set = in_memory_set("definitions", "@astryxdesign/cli", Value::Object(data));
    set.definitions =
        docs.iter().map(|d| defs::DiscoveredIconDefinition { doc: d.clone(), file: String::new(), package: String::new() }).collect();
    set.definition_aliases = aliases.cloned().unwrap_or_default();
    set
}

/// A set that lives only in memory, for ranking things that read as icons:
/// a name, a package and a data file, nothing on disk.
pub fn in_memory_set(name: &str, package: &str, data: Value) -> IconSet {
    DiscoveredIconSet {
        name: name.into(),
        display_name: String::new(),
        description: String::new(),
        maintained: false,
        license: String::new(),
        package: package.into(),
        package_dir: None,
        dir: String::new(),
        doc_path: String::new(),
        data_path: String::new(),
        data,
        notices: Vec::new(),
        definitions: Vec::new(),
        definition_aliases: Default::default(),
        replaced_keys: Vec::new(),
        module_file: None,
    }
}

/// `icon.detail`.
fn icon_detail(reference: &str, cwd: &str) -> Result<IconResult, IconError> {
    let slash = reference.rfind('/').unwrap_or(0);
    let selector = &reference[..slash];
    let id = &reference[slash + 1..];
    let IconSets { sets, withdrawn, .. } = load_icon_sets(cwd)?;
    let named = sets_named(&sets, selector);
    if named.is_empty() {
        return Err(unusable_set(&sets, &withdrawn, selector));
    }
    if named.len() > 1 {
        return Err(ierr(
            format!(
                "Icon set name \"{selector}\" is installed by {}",
                named.iter().map(|s| s.package.clone()).collect::<Vec<_>>().join(" and ")
            ),
            named.iter().map(|s| Suggestion::new(format!("{}/{}/{id}", s.package, s.name), "name the package")).collect(),
            "ERR_INVALID_ARGUMENT",
        ));
    }
    let set = named[0];
    let icons = ranking::icons_of(set);
    let Some(icon) = icons.iter().find(|i| i.get("id").and_then(|v| v.as_str()) == Some(id)) else {
        let nearby: Vec<String> =
            ranking::rank_icons(&[set], &id.replace('-', " "), false, &Vec::new).into_iter().map(|e| format!("{}/{}", set.name, entry_str(&e, "id"))).collect();
        let suggestions = if !nearby.is_empty() {
            nearby.into_iter().take(5).map(|n| Suggestion::new(n, "similar icon")).collect()
        } else {
            let ids: Vec<String> = icons.iter().map(|i| i.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string()).collect();
            closest(id, &ids, "icon in this set", 5)
                .into_iter()
                .map(|s| Suggestion { name: format!("{}/{}", set.name, s.name), reason: s.reason })
                .collect()
        };
        return Err(ierr(format!("No icon \"{id}\" in icon set \"{}\"", set.name), suggestions, "ERR_NOT_FOUND"));
    };
    let mut record = ranking::icon_record(set, icon, None);
    if let Some(Value::Array(vs)) = record.get_mut("variants") {
        for v in vs.iter_mut() {
            let e = v["export"].as_str().unwrap_or("").to_string();
            let m = v["module"].as_str().unwrap_or("").to_string();
            if let Value::Object(o) = v {
                o.insert("import".into(), Value::String(ranking::import_line(&e, &m, None)));
            }
        }
    }
    Ok(IconResult::Detail { package: set.package.clone(), data: Value::Object(record) })
}

/// `refuseOutsideProject`.
pub fn refuse_outside_project(cwd: &str, command: &str, where_: &str) -> Result<(), IconError> {
    let outside = !crate::discovery::release::run_choice(cwd).in_project;
    if !outside || has_package_json_above(cwd) {
        return Ok(());
    }
    Err(ierr(format!("astryx {command} works only in a project. Run it in {where_}."), vec![], "ERR_PROJECT_REQUIRED"))
}

fn has_package_json_above(dir: &str) -> bool {
    let mut at = np::resolve1(dir);
    loop {
        if np::exists(&np::join2(&at, "package.json")) {
            return true;
        }
        let parent = np::dirname(&at);
        if parent == at {
            return false;
        }
        at = parent;
    }
}

/// The nearest directory at or above `cwd` with a package.json, else `cwd`.
pub fn find_project_dir(cwd: &str) -> String {
    let start = np::resolve1(cwd);
    let mut dir = start.clone();
    for _ in 0..50 {
        if np::exists(&np::join2(&dir, "package.json")) {
            return dir;
        }
        let parent = np::dirname(&dir);
        if parent == dir {
            break;
        }
        dir = parent;
    }
    start
}

/// `packageDirOf` (icon-set-writer).
pub fn package_dir_of(cwd: &str) -> Result<String, IconError> {
    let mut dir = np::resolve1(cwd);
    for _ in 0..50 {
        if np::exists(&np::join2(&dir, "package.json")) {
            return Ok(dir);
        }
        let parent = np::dirname(&dir);
        if parent == dir {
            break;
        }
        dir = parent;
    }
    Err(ierr("No package.json found. Run this command inside the icon-set package.", vec![], "ERR_FILE_NOT_FOUND"))
}

pub const MANIFEST_BASENAMES: [&str; 3] = ["astryx.integration.ts", "astryx.integration.mjs", "astryx.integration.js"];

/// `findLocalIntegrationManifestOrNull`.
pub fn find_local_manifest(package_dir: &str) -> Result<Option<String>, IconError> {
    let found: Vec<String> = MANIFEST_BASENAMES.iter().map(|n| np::join2(package_dir, n)).filter(|p| np::exists(p)).collect();
    match found.len() {
        0 => Ok(None),
        1 => Ok(Some(found[0].clone())),
        _ => Err(ierr(
            format!("Multiple integration manifests found ({}). Keep exactly one.", found.iter().map(|f| np::basename(f)).collect::<Vec<_>>().join(", ")),
            vec![],
            "ERR_UNKNOWN",
        )),
    }
}

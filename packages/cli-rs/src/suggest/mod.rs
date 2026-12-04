//! Port of `foundation/suggest/other-command.mjs` and the catalog reads of
//! `foundation/suggest/name-index.mjs`: the lookup commands' shared hint.
//!
//! When `component`, `hook`, `template` or `docs` finds no entry for a name,
//! and the name matches an entry another of those commands reads, the
//! not-found error suggests that command (`astryx hook useHotkeys`). A name
//! matches at one of seven tiers, best first ([`tier`]); a better tier wins,
//! and inside a tier the commands win in [`LOOKUP_COMMANDS`] order and docs
//! routes with the fewest segments first.
//!
//! The JS keeps a name index made from file names and doc text so that a
//! warm miss reads no doc. The index only says which catalogs can hold the
//! name; where it is a pure shortcut this port reads the catalog and filters
//! it, which gives the same answer. Where the index decides the answer (an
//! integration's components named only in doc text, an integration doc whose
//! text must spell the name), the same reads are made here.

use crate::discovery::component_discovery::{
    discover_components, discover_integration_components, find_component_readme, list_dir_entries, LoadedIntegration,
};
use crate::discovery::integrations::Record;
use crate::json::Value;
use crate::text::js_lower;
use crate::text::suggest_order::{close_name_score, contains_run, name_words, synonym_matches};
use std::path::{Path, PathBuf};

/// A lookup command whose misses can get the hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup {
    Component,
    Hook,
    Template,
    Docs,
}

/// The lookup commands, in the order the hint prefers them.
pub const LOOKUP_COMMANDS: [Lookup; 4] = [Lookup::Component, Lookup::Hook, Lookup::Template, Lookup::Docs];

impl Lookup {
    /// The command word.
    pub fn command(self) -> &'static str {
        match self {
            Lookup::Component => "component",
            Lookup::Hook => "hook",
            Lookup::Template => "template",
            Lookup::Docs => "docs",
        }
    }
    /// What an entry of the command is, as the hint's reason names it.
    fn entry_kind(self) -> &'static str {
        match self {
            Lookup::Component => "a component",
            Lookup::Hook => "a hook",
            Lookup::Template => "a template",
            Lookup::Docs => "a docs topic",
        }
    }
}

/// How closely a name matches what a reader typed, best first (`MATCH_TIER`).
pub mod tier {
    /// The whole name, in any case.
    pub const EXACT: u8 = 0;
    /// The whole name without spaces and hyphens, and a hook without `use`.
    pub const FOLDED: u8 = 1;
    /// Only the last segment of a path name; or a name the typed last path
    /// segment may mean.
    pub const SEGMENT: u8 = 2;
    /// A hook a `use…` name nearly spells.
    pub const NEAR: u8 = 3;
    /// A hook whose doc declares a keyword with exactly the typed words.
    pub const KEYWORD: u8 = 4;
    /// A hook whose name without its first word is a run of the typed words.
    pub const STEM: u8 = 5;
    /// A name that carries every typed word.
    pub const WORDS: u8 = 6;
    /// None of the above.
    pub const NONE: u8 = 7;
}

/// One hint: the command that reads the entry, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Hint {
    pub name: String,
    pub reason: String,
}

/// A hint and the tier its entry matches the typed name at; for the hook stem
/// tier, also the folded stem the typed words carry.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub hint: Hint,
    pub tier: u8,
    pub stem: Option<String>,
}

/// `foldEntryName(name)`: lower case, without spaces and hyphens.
pub fn fold_entry_name(name: &str) -> String {
    js_lower(name).chars().filter(|c| !(crate::discovery::paths::js_ws(*c) || *c == '-')).collect()
}

/// `nameTier(command, name, typed, tail)`.
fn name_tier(command: Lookup, name: &str, typed: &str, tail: &[String]) -> u8 {
    let lower = js_lower(typed);
    let wanted = fold_entry_name(typed);
    let folds = |spelling: &str| {
        let folded = fold_entry_name(spelling);
        folded == wanted || (command == Lookup::Hook && folded == format!("use{wanted}"))
    };
    if js_lower(name) == lower {
        return tier::EXACT;
    }
    if folds(name) {
        return tier::FOLDED;
    }
    if let Some(at) = name.rfind('/') {
        let last = &name[at + 1..];
        if js_lower(last) == lower || folds(last) {
            return tier::SEGMENT;
        }
    }
    if matches!(command, Lookup::Component | Lookup::Hook) && tail.contains(&fold_entry_name(name)) {
        return tier::SEGMENT;
    }
    tier::NONE
}

/// `beats(command, match, best)`.
fn beats(command: Lookup, name: &str, t: u8, best: Option<&(String, u8)>) -> bool {
    match best {
        None => t < tier::WORDS,
        Some((bn, bt)) if t != *bt => t < *bt,
        Some((bn, _)) => command == Lookup::Docs && name.split('/').count() < bn.split('/').count(),
    }
}

/// `bestMatch(command, names, typed, tail)`.
fn best_match(command: Lookup, names: &[String], typed: &str, tail: &[String]) -> Option<(String, u8)> {
    let mut best: Option<(String, u8)> = None;
    for name in names {
        let t = name_tier(command, name, typed, tail);
        if beats(command, name, t, best.as_ref()) {
            best = Some((name.clone(), t));
        }
        if t == tier::EXACT {
            break;
        }
    }
    best
}

/// `tailForms(typed)`: the folded names a typed name's last path segment may
/// mean: as typed, with its words singular, and with a final `s` or `es`
/// dropped.
pub fn tail_forms(typed: &str) -> Vec<String> {
    let last = &typed[typed.rfind('/').map_or(0, |i| i + 1)..];
    let folded = fold_entry_name(last);
    let mut forms = vec![folded.clone(), name_words(&folded).concat(), name_words(last).concat()];
    if folded.ends_with('s') && !folded.ends_with("ss") {
        forms.push(folded[..folded.len() - 1].to_string());
    }
    if folded.ends_with("es") {
        forms.push(folded[..folded.len() - 2].to_string());
    }
    let mut out: Vec<String> = Vec::new();
    for f in forms {
        if !f.is_empty() && !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

/// `hintFor(command, name, from, tier)`.
pub fn hint_for(command: Lookup, name: &str, from: Option<Lookup>, t: u8) -> Found {
    let reason = match from {
        Some(f) => format!("{}, not {}", command.entry_kind(), f.entry_kind()),
        None => command.entry_kind().to_string(),
    };
    Found { hint: Hint { name: format!("astryx {} {name}", command.command()), reason }, tier: t, stem: None }
}

/// The names each lookup command reads (`LookupNames`).
#[derive(Debug, Clone, Default)]
pub struct LookupNames {
    pub components: Vec<String>,
    pub hooks: Vec<String>,
    pub templates: Vec<String>,
    pub docs: Vec<String>,
}

impl LookupNames {
    fn of(&self, command: Lookup) -> &[String] {
        match command {
            Lookup::Component => &self.components,
            Lookup::Hook => &self.hooks,
            Lookup::Template => &self.templates,
            Lookup::Docs => &self.docs,
        }
    }
}

/// `otherCommand(typed, entries, from)`: the command, other than `from`,
/// that reads the entry `typed` names among `entries`.
pub fn other_command(typed: &str, entries: &LookupNames, from: Option<Lookup>) -> Option<Found> {
    if fold_entry_name(typed).is_empty() {
        return None;
    }
    let mut best: Option<Found> = None;
    for command in LOOKUP_COMMANDS {
        if Some(command) == from {
            continue;
        }
        if let Some((name, t)) = best_match(command, entries.of(command), typed, &[]) {
            if t < best.as_ref().map_or(tier::WORDS, |b| b.tier) {
                best = Some(hint_for(command, &name, from, t));
            }
        }
    }
    best
}

/// One entry of a suggestion list with the hint in it.
#[derive(Debug, Clone, PartialEq)]
pub enum Placed<T> {
    Own(T),
    Hint(Hint),
}

/// How [`with_other_command`] reads the command's own suggestions.
pub struct PlaceOptions<'a, T> {
    pub from: Lookup,
    /// The hint is the only suggestion.
    pub alone: bool,
    /// The names the command matched a suggestion by.
    pub names_of: &'a dyn Fn(&T) -> Vec<String>,
    /// The keywords the suggestion's doc declares and the synonyms its search
    /// card lists.
    pub keywords_of: &'a dyn Fn(&T) -> Vec<String>,
    /// The first suggestions that always stay ahead of the hint.
    pub pinned: usize,
}

/// `withOtherCommand(suggestions, found, typed, options)`: the hint goes
/// right after the last suggestion that matches `typed` at the hint's tier or
/// a better one, and the list never grows.
pub fn with_other_command<T: Clone>(suggestions: &[T], found: Option<&Found>, typed: &str, o: &PlaceOptions<T>) -> Vec<Placed<T>> {
    let own = || suggestions.iter().cloned().map(Placed::Own).collect::<Vec<_>>();
    let Some(found) = found else { return own() };
    if o.alone || suggestions.is_empty() {
        return vec![Placed::Hint(found.hint.clone())];
    }
    let by_hook = found.tier >= tier::NEAR && found.tier <= tier::KEYWORD;
    let stem = (found.tier == tier::STEM).then(|| found.stem.clone().unwrap_or_default());
    let wanted = fold_entry_name(typed);
    let declares = |s: &T| found.tier >= tier::FOLDED && (o.keywords_of)(s).iter().any(|k| fold_entry_name(k) == wanted);
    let matches_as_well = |s: &T| {
        let names = (o.names_of)(s);
        declares(s)
            || stem.as_ref().is_some_and(|st| names.iter().any(|n| !n.is_empty() && fold_entry_name(n).contains(st.as_str())))
            || names.iter().any(|n| !n.is_empty() && (name_tier(o.from, n, typed, &[]) <= found.tier || (by_hook && close_name_score(typed, n) > 0.0)))
            || (found.tier == tier::KEYWORD && {
                let mut card = crate::json::Map::new();
                card.insert("synonyms".into(), Value::Array((o.keywords_of)(s).into_iter().map(Value::String).collect()));
                let mut cards = crate::json::Map::new();
                cards.insert("own".into(), Value::Object(card));
                !synonym_matches(typed, &Value::Object(cards)).is_empty()
            })
    };
    let mut at = o.pinned.min(suggestions.len());
    for (index, s) in suggestions.iter().enumerate() {
        if matches_as_well(s) {
            at = at.max(index + 1);
        }
    }
    let mut out: Vec<Placed<T>> = suggestions[..at].iter().cloned().map(Placed::Own).collect();
    out.push(Placed::Hint(found.hint.clone()));
    out.extend(suggestions[at..].iter().cloned().map(Placed::Own));
    out.truncate(suggestions.len());
    out
}

/// What works out every route `astryx docs` reads in a project with these
/// integrations (the docs lookup owns it).
pub type DocsRoutes<'a> = &'a dyn Fn(&Path, &[Record]) -> Vec<String>;

/// The context of [`find_other_command`].
pub struct HintContext<'a> {
    /// The lookup command that did not find the name; without it, every
    /// lookup command is asked.
    pub from: Option<Lookup>,
    pub cwd: &'a Path,
    /// The Core folder the lookup found; looked up from `cwd` when `None`.
    pub core_dir: Option<PathBuf>,
    /// The integrations the lookup loaded; loaded from `cwd` when `None`.
    pub integrations: Option<Vec<Record>>,
    /// Every docs route; without it, no docs route is a hint.
    pub docs_routes: Option<DocsRoutes<'a>>,
    /// The folded names a component or hook may have for the typed last path
    /// segment to name it ([`tail_forms`]).
    pub tail: Vec<String>,
}

/// The lookups whose misses can get a near hook hint.
fn near_hook_from(from: Option<Lookup>) -> bool {
    matches!(from, Some(Lookup::Component | Lookup::Template))
}

/// `findOtherCommand(typed, context)`: [`other_command`] over the names the
/// project's catalogs hold. A catalog is asked only until a catalog before it
/// has an exact match. A check that fails gives no hint.
pub fn find_other_command(typed: &str, ctx: &HintContext) -> Option<Found> {
    let wanted = fold_entry_name(typed);
    if wanted.is_empty() {
        return None;
    }
    let tail = &ctx.tail;
    // A name with a `/` can be only an integration template's full id or a
    // docs route, or, through `tail`, name a component or hook by its last part.
    let is_path = typed.contains('/');
    // Err: the project's integrations could not be read (its config does
    // not load), and the lookups that need them are skipped.
    let integrations: Result<Vec<Record>, ()> = match &ctx.integrations {
        Some(v) => Ok(v.clone()),
        None => project_integrations(ctx.cwd),
    };
    let is_wanted_whole = |name: &str| fold_entry_name(name) == wanted;
    let is_wanted = |name: &str| is_wanted_whole(name) || tail.contains(&fold_entry_name(name));
    let is_wanted_hook = |name: &str| is_wanted(name) || fold_entry_name(name) == format!("use{wanted}");
    let core_dir: Option<PathBuf> =
        ctx.core_dir.clone().or_else(|| crate::discovery::paths::find_core_dir(&ctx.cwd.to_string_lossy()).map(PathBuf::from));
    let core_asked = core_dir.is_some() && (!is_path || !tail.is_empty());

    let integrations_ok = || integrations.as_ref().ok();
    let catalogs: [(Lookup, Box<dyn Fn() -> Option<LookupNames> + '_>); 5] = [
        (
            Lookup::Component,
            Box::new(|| {
                Some(LookupNames {
                    components: match (&core_dir, core_asked) {
                        (Some(core), true) => core_component_names(core, &is_wanted),
                        _ => Vec::new(),
                    },
                    ..Default::default()
                })
            }),
        ),
        (
            Lookup::Component,
            Box::new(|| {
                // `tail` reaches Core components only.
                let components = if is_path { Vec::new() } else { integration_component_names(integrations_ok()?, &wanted, &is_wanted_whole) };
                Some(LookupNames { components, ..Default::default() })
            }),
        ),
        (
            Lookup::Hook,
            Box::new(|| {
                Some(LookupNames {
                    hooks: match (&core_dir, core_asked) {
                        (Some(core), true) => {
                            crate::discovery::hook_discovery::get_all_hook_names(core.as_path()).into_iter().filter(|n| is_wanted_hook(n)).collect()
                        }
                        _ => Vec::new(),
                    },
                    ..Default::default()
                })
            }),
        ),
        (Lookup::Template, Box::new(|| Some(LookupNames { templates: template_names(integrations_ok()?, &wanted), ..Default::default() }))),
        (
            Lookup::Docs,
            Box::new(|| {
                let integrations = integrations_ok()?;
                if !is_path {
                    let roots = root_doc_names(integrations, &wanted, &is_wanted);
                    if !roots.is_empty() {
                        return Some(LookupNames { docs: roots, ..Default::default() });
                    }
                }
                let docs = match ctx.docs_routes {
                    Some(routes) => routes(ctx.cwd, integrations),
                    None => Vec::new(),
                };
                Some(LookupNames { docs, ..Default::default() })
            }),
        ),
    ];
    let mut best: Option<Found> = None;
    for (command, load) in catalogs.iter() {
        let command = *command;
        if Some(command) == ctx.from || (is_path && tail.is_empty() && command != Lookup::Template && command != Lookup::Docs) {
            continue;
        }
        // A lookup whose names cannot be read is skipped.
        let Some(entries) = load() else { continue };
        if let Some((name, t)) = best_match(command, entries.of(command), typed, tail) {
            if t < best.as_ref().map_or(tier::WORDS, |b| b.tier) {
                best = Some(hint_for(command, &name, ctx.from, t));
                if t == tier::EXACT {
                    break;
                }
            }
        }
    }
    if best.is_none() && !is_path && near_hook_from(ctx.from) {
        if let Some(core) = &core_dir {
            let from_component = ctx.from == Some(Lookup::Component);
            let hooks = crate::discovery::hook_discovery::discover_hook_keywords(core.as_path());
            if let Some((name, t, stem)) = hook_by_meaning(typed, &hooks, from_component, from_component) {
                let mut found = hint_for(Lookup::Hook, &name, ctx.from, t);
                found.stem = stem;
                best = Some(found);
            }
        }
    }
    best
}

/// `hookByMeaning(typed, hooks, {keywords, stems})`: the hook a name that is
/// no entry most likely means, with its tier and, for the stem tier, the
/// folded stem.
pub fn hook_by_meaning(typed: &str, hooks: &[(String, Vec<String>)], keywords: bool, stems: bool) -> Option<(String, u8, Option<String>)> {
    if let Some((name, t)) = hook_by_spelling(typed, hooks, keywords) {
        return Some((name, t, None));
    }
    if stems {
        return hook_by_stem(typed, hooks).map(|(n, t, s)| (n, t, Some(s)));
    }
    None
}

/// `/^use[A-Z0-9]/`.
fn hook_shaped(typed: &str) -> bool {
    typed.strip_prefix("use").and_then(|r| r.chars().next()).is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// `hookBySpelling(typed, hooks, keywords)`.
fn hook_by_spelling(typed: &str, hooks: &[(String, Vec<String>)], keywords: bool) -> Option<(String, u8)> {
    if hook_shaped(typed) {
        let mut best = 0.0;
        let mut name: Option<String> = None;
        for (hook, _) in hooks {
            let score = close_name_score(typed, hook);
            if score > best {
                best = score;
                name = Some(hook.clone());
            } else if score == best {
                name = None;
            }
        }
        return name.map(|n| (n, tier::NEAR));
    }
    if !keywords || name_words(typed).len() < 2 {
        return None;
    }
    let mut cards = crate::json::Map::new();
    for (hook, kws) in hooks {
        let mut card = crate::json::Map::new();
        card.insert("synonyms".into(), Value::Array(kws.iter().cloned().map(Value::String).collect()));
        cards.insert(hook.clone(), Value::Object(card));
    }
    let declared = synonym_matches(typed, &Value::Object(cards));
    (declared.len() == 1).then(|| (declared[0].clone(), tier::KEYWORD))
}

/// `hookByStem(typed, hooks)`: the hook whose stem (its name without the
/// first word, the verb) is the longest run of the typed words. A tie in
/// length means no hook.
pub fn hook_by_stem(typed: &str, hooks: &[(String, Vec<String>)]) -> Option<(String, u8, String)> {
    let words = name_words(typed);
    let mut best = 0;
    let mut found: Option<(String, u8, String)> = None;
    for (hook, _) in hooks {
        let hook_words = name_words(hook);
        let stem: Vec<String> = hook_words.iter().skip(1).cloned().collect();
        if stem.is_empty() || stem.len() < best || !contains_run(&words, &stem) {
            continue;
        }
        if stem.len() == best {
            found = None;
            continue;
        }
        best = stem.len();
        let folded = fold_entry_name(hook);
        let cut = crate::text::js_len(&hook_words[0]).min(folded.len());
        found = Some((hook.clone(), tier::STEM, folded[cut..].to_string()));
    }
    found
}

/// `projectIntegrations(cwd)`: the integrations the project at `cwd` loads.
fn project_integrations(cwd: &Path) -> Result<Vec<Record>, ()> {
    let cwd = cwd.to_string_lossy();
    if !crate::discovery::may_have_integrations::may_have_integrations(&cwd) {
        return Ok(Vec::new());
    }
    crate::discovery::project::Project::load(&cwd).map(|p| p.loaded_integrations).map_err(|_| ())
}

/// `coreComponentNames(...)`: the Core components the lookup opens whose
/// names `keep` accepts: each one discovery lists, then each top folder the
/// lookup opens by the folder's own doc without a component file of that name.
fn core_component_names(core_dir: &Path, keep: &dyn Fn(&str) -> bool) -> Vec<String> {
    let names: Vec<String> = discover_components(core_dir).into_values().flatten().filter(|n| keep(n)).collect();
    let src = core_dir.join("src");
    let opened: Vec<String> = list_dir_entries(&src)
        .into_iter()
        .filter(|e| e.is_dir && e.name != "node_modules")
        .map(|e| e.name)
        .filter(|top| keep(top) && !names.contains(top) && find_component_readme(core_dir, top) == Some(src.join(top).join(format!("{top}.doc.mjs"))))
        .collect();
    names.into_iter().chain(opened).collect()
}

/// `INTEGRATION_DOC_RE`.
fn is_integration_doc(name: &str) -> bool {
    [".doc.ts", ".doc.mjs", ".doc.js"].iter().any(|s| name.ends_with(s))
}

fn integration_doc_stem(name: &str) -> &str {
    [".doc.ts", ".doc.mjs", ".doc.js"].iter().find_map(|s| name.strip_suffix(s)).unwrap_or(name)
}

/// `componentNameIndex` + `integrationsFilesNaming` for one components
/// folder: whether its files can carry the folded name.
fn components_folder_names(dir: &Path, wanted: &str) -> bool {
    let plain = !wanted.is_empty() && wanted.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '$');
    let token = (!plain).then(|| {
        let escaped: String = wanted.chars().map(|c| if ".*+?^${}()|[]\\".contains(c) { format!("\\{c}") } else { c.to_string() }).collect();
        regress::Regex::with_flags(&format!(r"(?<![\w$]){escaped}(?![\w$])"), "i").ok()
    });
    let mut found = false;
    // The index skips `__tests__` folders; the spelling walk does not.
    walk(dir, plain, &mut |file, name| {
        if !is_integration_doc(name) {
            return false;
        }
        let stem = fold_entry_name(integration_doc_stem(name));
        if stem == wanted {
            found = true;
            return true;
        }
        let Ok(text) = std::fs::read_to_string(file) else {
            found = true;
            return true;
        };
        let hit = match &token {
            None => text_words(&text).iter().any(|w| *w == wanted),
            Some(Some(re)) => re.find(&text).is_some(),
            Some(None) => false,
        };
        if hit {
            found = true;
        }
        hit
    });
    found
}

/// The lower-cased words of a text that are component names (`WORD_RE`
/// matches that `COMPONENT_NAME_RE` accepts).
fn text_words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_alphanumeric() || c == '_' || c == '$' {
            cur.push(c);
        } else if !cur.is_empty() {
            if cur.starts_with(|f: char| f.is_ascii_uppercase()) {
                out.push(cur.to_ascii_lowercase());
            }
            cur.clear();
        }
    }
    out
}

/// Walks a folder's files, skipping `node_modules` (and `__tests__` when
/// `skip_tests`), until `visit` returns true.
fn walk(dir: &Path, skip_tests: bool, visit: &mut dyn FnMut(&Path, &str) -> bool) -> bool {
    for e in list_dir_entries(dir) {
        if e.name == "node_modules" || (skip_tests && e.is_dir && e.name == "__tests__") {
            continue;
        }
        let full = dir.join(&e.name);
        if e.is_dir {
            if walk(&full, skip_tests, visit) {
                return true;
            }
        } else if visit(&full, &e.name) {
            return true;
        }
    }
    false
}

/// `integrationComponentNames(...)`: the names `is_wanted` accepts among the
/// components the first integration whose files can carry the name lists.
fn integration_component_names(integrations: &[Record], wanted: &str, is_wanted: &dyn Fn(&str) -> bool) -> Vec<String> {
    for record in integrations {
        let integration = LoadedIntegration::from_record(record);
        let Some(dir) = integration.components.clone() else { continue };
        if !components_folder_names(&dir, wanted) {
            continue;
        }
        let found: Vec<String> = discover_integration_components(&integration, true).into_iter().map(|r| r.name).filter(|n| is_wanted(n)).collect();
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

/// `templateNames(integrations, ids, wanted)`: the template ids whose full id
/// or last segment folds to `wanted`: Core's, then each integration's.
fn template_names(integrations: &[Record], wanted: &str) -> Vec<String> {
    let is_wanted = |name: &str| fold_entry_name(name) == wanted || fold_entry_name(&name[name.rfind('/').map_or(0, |i| i + 1)..]) == wanted;
    let mut found = core_template_ids(&is_wanted);
    for record in integrations {
        let (templates, _) = crate::commands::template::integration::for_one(record);
        found.extend(templates.into_iter().map(|t| t.dir_name).filter(|id| is_wanted(id)));
    }
    found
}

/// `coreTemplateIds(keep)`: Core's page ids, then its block ids.
fn core_template_ids(keep: &dyn Fn(&str) -> bool) -> Vec<String> {
    // Core's templates show only in a run whose base is Core.
    if !crate::bases::state::on_core() {
        return Vec::new();
    }
    let cli_root = PathBuf::from(crate::discovery::paths::cli_root());
    let templates = cli_root.join("assets").join("templates");
    let mut pages: Vec<String> = list_dir_entries(&templates.join("pages")).into_iter().filter(|e| e.is_dir).map(|e| e.name).collect();
    pages.sort_by(|a, b| crate::text::code_unit_cmp(a, b));
    let mut ids: Vec<String> = pages.into_iter().filter(|p| keep(p)).collect();
    fn walk_blocks(dir: &Path, keep: &dyn Fn(&str) -> bool, ids: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let full = dir.join(&name);
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                walk_blocks(&full, keep, ids);
                continue;
            }
            let Some(suffix) = crate::commands::template::discovery::matched_suffix(&name) else { continue };
            let base = &name[..name.len() - suffix.len()];
            if keep(base) && dir.join(format!("{base}.tsx")).exists() {
                ids.push(base.to_string());
            }
        }
    }
    walk_blocks(&templates.join("blocks"), keep, &mut ids);
    ids
}

/// `rootNamespaceName(text)`: the name of a root namespace doc, from its text.
fn root_namespace_name(text: &str) -> Option<String> {
    let re = |p: &str| regress::Regex::with_flags(p, "u").expect("a doc pattern");
    if re(r#"["']?type["']?\s*:\s*["']namespace["']"#).find(text).is_none() {
        return None;
    }
    if re(r#"["']?placement["']?\s*:"#).find(text).is_some() {
        return None;
    }
    let m = re(r#"["']?name["']?\s*:\s*["']([\w-]+)["']"#).find(text)?;
    m.group(1).map(|r| text[r].to_string())
}

/// `BUILTIN_TOPIC_FILE_RE`: the stem of a `<name>.doc.mjs` file.
fn topic_stem(file: &str) -> Option<&str> {
    let stem = file.strip_suffix(".doc.mjs")?;
    (!stem.is_empty() && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')).then_some(stem)
}

/// One integration doc's declaration (`integrationDocDeclaration`).
struct Declared {
    name: String,
    placed: bool,
    level: Option<String>,
}

fn integration_doc_declaration(file: &Path) -> Option<Declared> {
    let file_s = file.to_string_lossy().into_owned();
    let data = crate::discovery::docs_discovery::load_topic_module(&file_s).ok()?;
    let label = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let doc = crate::discovery::doctypes::parse_readable_doc(&data, &label).ok()?;
    let name = doc.get("name")?.as_str()?.to_string();
    let placed = doc.get("placement").is_some_and(|p| !crate::discovery::docmod::is_nullish(Some(p)));
    let namespace = doc.get("type").and_then(|t| t.as_str()) == Some("namespace");
    let level = (!placed && !namespace).then(|| crate::discovery::doc_compiler::tree::topic_level(doc.get("category").and_then(|c| c.as_str())).to_string());
    Some(Declared { name, placed, level })
}

/// `spellingToken(wanted)`: the folded name's letters with optional spaces
/// or hyphens between them, as a whole word.
fn spelling_token(wanted: &str) -> Option<regress::Regex> {
    let letters: Vec<String> = wanted.chars().map(|c| if ".*+?^${}()|[]\\".contains(c) { format!("\\{c}") } else { c.to_string() }).collect();
    regress::Regex::with_flags(&format!(r"(?<![\w$-]){}(?![\w$-])", letters.join(r"[\s-]*")), "i").ok()
}

/// The integration docs of these docs folders, in walk order.
fn integration_doc_files(docs_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    walk(docs_dir, false, &mut |file, name| {
        if is_integration_doc(name) {
            out.push(file.to_path_buf());
        }
        false
    });
    out
}

/// `rootDocNames(docsDirs, index, wanted, isWanted)`: the root routes of the
/// docs tree whose names `is_wanted` accepts.
fn root_doc_names(integrations: &[Record], wanted: &str, is_wanted: &dyn Fn(&str) -> bool) -> Vec<String> {
    let docs_dirs: Vec<PathBuf> = integrations.iter().filter_map(|r| r.get("docs").and_then(|d| d.as_str()).filter(|d| !d.is_empty()).map(PathBuf::from)).collect();
    let declarations: Vec<(PathBuf, Option<Declared>)> =
        docs_dirs.iter().flat_map(|d| integration_doc_files(d)).map(|f| { let d = integration_doc_declaration(&f); (f, d) }).collect();
    // The docs a run on Core reads and this run leaves out.
    let left_out = crate::bases::core_docs::core_only_doc_names();
    let served = |name: &str| is_wanted(name) && !left_out.iter().any(|n| n == name);
    let filled: Vec<&str> = declarations.iter().filter_map(|(_, d)| d.as_ref().and_then(|d| d.level.as_deref())).collect();
    let builtin_dir = PathBuf::from(crate::discovery::paths::cli_root()).join("assets").join("docs");
    let mut builtin: Vec<String> = crate::discovery::docs_discovery::discover_builtin_topics().into_iter().map(|(name, _)| name).filter(|n| served(n)).collect();
    for entry in list_dir_entries(&builtin_dir.join("tree")) {
        let Some(stem) = topic_stem(&entry.name) else { continue };
        if !is_wanted(stem) {
            continue;
        }
        let text = std::fs::read_to_string(builtin_dir.join("tree").join(&entry.name)).unwrap_or_default();
        if let Some(name) = root_namespace_name(&text).filter(|n| served(n)) {
            builtin.push(name);
        }
    }
    for level in crate::discovery::doc_compiler::tree::topic_level_routes() {
        if served(level) || (is_wanted(level) && filled.contains(&level)) {
            builtin.push(level.to_string());
        }
    }
    if !builtin.is_empty() {
        return builtin;
    }
    // A topic or root namespace: a doc without `placement`, whose text spells
    // the name.
    let Some(token) = spelling_token(wanted).filter(|_| !wanted.is_empty()) else { return Vec::new() };
    declarations
        .into_iter()
        .filter_map(|(file, d)| {
            let d = d?;
            if d.placed || !is_wanted(&d.name) {
                return None;
            }
            let text = std::fs::read_to_string(&file).ok()?;
            token.find(&text).is_some().then_some(d.name)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folds_and_tails() {
        assert_eq!(fold_entry_name("Top Nav-Bar"), "topnavbar");
        assert_eq!(tail_forms("components/Tabs"), vec!["tabs".to_string(), "tab".to_string()]);
        assert!(hook_shaped("useFoo") && !hook_shaped("user"));
    }
    #[test]
    fn places_the_hint_after_matching_suggestions() {
        let found = hint_for(Lookup::Docs, "layout", Some(Lookup::Component), tier::EXACT);
        let names = |s: &String| vec![s.clone()];
        let none = |_: &String| Vec::new();
        let o = PlaceOptions { from: Lookup::Component, alone: false, names_of: &names, keywords_of: &none, pinned: 0 };
        let placed = with_other_command(&["AppShell".to_string(), "Grid".to_string()], Some(&found), "layout", &o);
        assert_eq!(placed[0], Placed::Hint(found.hint.clone()));
        assert_eq!(placed.len(), 2);
    }
}

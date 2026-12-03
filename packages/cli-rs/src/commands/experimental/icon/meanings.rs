//! Port of `foundation/discovery/template-icon-meanings.mjs`: the icon
//! meanings the bundled templates use, with how many templates use each.

use crate::discovery::icon_definition_discovery as defs;
use crate::discovery::jsort::cmp_utf16;
use crate::json::Value;

/// One meaning the templates use: (definition, templates).
#[derive(Debug, Clone)]
pub struct TemplateMeaning {
    pub definition: String,
    pub templates: usize,
}

/// `countTemplateMeanings(templates, known)`: each template's declared icons
/// and placeholder meanings, read as current definitions, counted once per
/// template; most used first, then by name.
pub fn count_template_meanings(templates: &[(Option<Value>, Vec<String>)], known: &[String]) -> Vec<TemplateMeaning> {
    let is_known = |n: &str| known.iter().any(|k| k == n);
    let mut counts: indexmap::IndexMap<String, usize> = indexmap::IndexMap::new();
    for (icons, placeholders) in templates {
        let declared: Vec<String> = match icons {
            Some(Value::Object(m)) => m.values().filter_map(|v| v.as_str().map(String::from)).collect(),
            Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            _ => Vec::new(),
        };
        let mut used: Vec<String> = Vec::new();
        for value in declared.into_iter().chain(placeholders.iter().cloned()) {
            let current = if is_known(&value) { Some(value) } else { defs::current_definition_name(&value) };
            if let Some(c) = current.filter(|c| is_known(c)) {
                if !used.contains(&c) {
                    used.push(c);
                }
            }
        }
        for d in used {
            *counts.entry(d).or_default() += 1;
        }
    }
    let mut out: Vec<TemplateMeaning> = counts.into_iter().map(|(definition, templates)| TemplateMeaning { definition, templates }).collect();
    out.sort_by(|a, b| b.templates.cmp(&a.templates).then_with(|| cmp_utf16(&a.definition, &b.definition)));
    out
}

thread_local! {
    static CACHED: std::cell::OnceCell<Vec<TemplateMeaning>> = const { std::cell::OnceCell::new() };
}

/// `templateIconMeanings()`: the meanings Core's bundled templates use,
/// read once per process.
pub fn template_icon_meanings() -> Vec<TemplateMeaning> {
    CACHED.with(|c| {
        c.get_or_init(|| {
            let root = crate::cli::env::cli_root();
            let templates: Vec<(Option<Value>, Vec<String>)> = crate::commands::template::discovery::discover_core(&root)
                .into_iter()
                .map(|t| {
                    let placeholders = if t.file_path.is_empty() {
                        Vec::new()
                    } else {
                        std::fs::read_to_string(&t.file_path)
                            .map(|src| crate::commands::template::placeholders::placeholder_meanings_in(&src))
                            .unwrap_or_default()
                    };
                    (t.icons.clone(), placeholders)
                })
                .collect();
            let known: Vec<String> = defs::astryx_definitions_by_name().into_iter().map(|(n, _)| n).collect();
            count_template_meanings(&templates, &known)
        })
        .clone()
    })
}

/// `unmappedTemplateMeanings(meanings, map)`: the meanings no name of whose
/// fallback chain the map names.
pub fn unmapped_template_meanings(meanings: &[TemplateMeaning], map: Option<&Value>) -> Vec<TemplateMeaning> {
    let has = |n: &str| map.and_then(|m| m.as_object()).is_some_and(|m| m.contains_key(n));
    meanings
        .iter()
        .filter(|each| !crate::commands::template::placeholders::meaning_with_fallbacks(&each.definition).iter().any(|n| has(n)))
        .cloned()
        .collect()
}

/// `templateMeaningsLine(unmapped, set, run)`: the receipt line naming the
/// template meanings a set leaves unmapped; None when there are none.
pub fn template_meanings_line(unmapped: &[TemplateMeaning], set: &str, run: &str) -> Option<String> {
    const SHOWN: usize = 8;
    if unmapped.is_empty() {
        return None;
    }
    let named: Vec<String> = unmapped
        .iter()
        .take(SHOWN)
        .enumerate()
        .map(|(index, each)| {
            let unit = if index == 0 {
                if each.templates == 1 {
                    " template"
                } else {
                    " templates"
                }
            } else {
                ""
            };
            format!("{} ({}{unit})", each.definition, each.templates)
        })
        .collect();
    let more = if unmapped.len() > SHOWN { format!(", and {} more", unmapped.len() - SHOWN) } else { String::new() };
    Some(format!(
        "Templates use {} {} this set does not map: {}{more}. Map one: `{run} experimental icon map <definition> <icon id> --set {set}`.",
        unmapped.len(),
        if unmapped.len() == 1 { "meaning" } else { "meanings" },
        named.join(", ")
    ))
}

/// The `{unmapped: [{definition, templates}]}` JSON of a set's template
/// meanings.
pub fn template_meanings_json(unmapped: &[TemplateMeaning]) -> Value {
    let list: Vec<Value> = unmapped
        .iter()
        .map(|m| {
            let mut o = crate::json::Map::new();
            o.insert("definition".into(), Value::String(m.definition.clone()));
            o.insert("templates".into(), Value::from(m.templates));
            Value::Object(o)
        })
        .collect();
    let mut o = crate::json::Map::new();
    o.insert("unmapped".into(), Value::Array(list));
    Value::Object(o)
}

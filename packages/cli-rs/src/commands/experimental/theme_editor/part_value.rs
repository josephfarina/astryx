//! The part a word or a value names as `--on` reads it (`_check.mjs`):
//! `partNamed`, `partInValue`; and `modeColorBelongs`, the one mode a
//! whole-theme page or text color suits.

use super::compile::js::{js_str, tf};
use super::compile::parts::{group, has_target};
use super::context::Ctx;
use super::css_color::{parse_color, ratio, split_top};
use super::err::R;
use super::jsr;
use super::types::ThemeData;

/// `partNamed(ctx, w)`: the part or group a word names (a plural is its
/// part).
pub fn part_named(ctx: &Ctx, w: &str) -> Option<String> {
    let word = jsr::replace(r"\s+", "g", &jsr::trim(w).to_lowercase(), "-");
    [word.clone(), jsr::replace("e?s$", "", &word, ""), jsr::replace("s$", "", &word, "")].into_iter().find(|x| !x.is_empty() && (has_target(ctx, x) || group(ctx, x).is_some()))
}

/// What `partInValue` gives: the part, the value left, the state named.
pub struct InValue {
    pub on: String,
    pub value: String,
    pub state: Option<String>,
}

/// `partInValue(ctx, text)`: the part a value names beside the value.
pub fn part_in_value(ctx: &Ctx, text: &str) -> Option<InValue> {
    let t = jsr::trim(text).to_string();
    let mut readings: Vec<(String, String, Option<String>)> = vec![];
    if let Some(l) = jsr::exec(r"^([a-z][a-z -]*?)\s*(?::\s*([a-z][a-z-]*)\s*)?[:=]\s*(\S.*)$", "i", &t) {
        readings.push((l[1].clone().unwrap_or_default(), l[3].clone().unwrap_or_default(), l[2].clone()));
    }
    if let Some(on) = jsr::exec(r"^(\S.*?)\s+on\s+([a-z][a-z -]*)$", "i", &t) {
        readings.push((on[2].clone().unwrap_or_default(), on[1].clone().unwrap_or_default(), None));
    }
    let words = jsr::split(r"\s+", "", &t);
    if words.len() > 1 {
        readings.push((words[0].clone(), words[1..].join(" "), None));
        readings.push((words[words.len() - 1].clone(), words[..words.len() - 1].join(" "), None));
    }
    let state_words = super::compile::js::strs(Some(&super::prop_problem::part_table("stateWords")));
    for (part, value, state) in readings {
        let Some(found) = part_named(ctx, &part) else { continue };
        if jsr::trim(&value).is_empty() {
            continue;
        }
        let read = state.as_deref().map(super::load::state_spelling);
        if state.is_some() && !state_words.contains(read.as_ref().unwrap()) {
            continue;
        }
        return Some(InValue { on: found, value: jsr::trim(&value).to_string(), state: read.filter(|r| !r.is_empty()) });
    }
    None
}

/// `modeColorBelongs(ctx, data, token, value)`: the one mode a whole-theme
/// page or text color belongs to, or None.
pub fn mode_color_belongs(ctx: &Ctx, data: &ThemeData, token: &str, value: &str) -> R<Option<String>> {
    if !jsr::test("^--color-(background-body|text-primary)$", "", token) {
        return Ok(None);
    }
    if super::contrast::modes_of(data).len() < 2 {
        return Ok(None);
    }
    let Some(want) = parse_color(jsr::trim(value)) else { return Ok(None) };
    let other = if token == "--color-background-body" { "--color-text-primary" } else { "--color-background-body" };
    let saved: Vec<_> = data.settings.iter().filter(|x| x.str("thing") == Some(other) && tf(&x.fields, "on").is_none()).collect();
    let defaults = super::parts::token_defaults(&ctx.project);
    let shown = |m: &str| {
        let own = saved.iter().find(|x| x.str("mode") == Some(m)).or_else(|| saved.iter().find(|x| tf(&x.fields, "mode").is_none()));
        let raw = match own.and_then(|x| x.fields.get("value")).filter(|v| !v.is_null()) {
            Some(v) => js_str(Some(v)),
            None => defaults.get(other).filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_default(),
        };
        let inner = jsr::exec(r"^light-dark\(\s*([\s\S]*)\)$", "i", jsr::trim(&raw)).and_then(|x| x[1].clone());
        let sides: Option<Vec<String>> = inner.map(|i| split_top(&i, ',').into_iter().map(|x| jsr::trim(&x).to_string()).collect());
        match sides {
            Some(s) if s.len() == 2 => parse_color(&s[if m == "dark" { 1 } else { 0 }]),
            _ => parse_color(&raw),
        }
    };
    let mut kept: Vec<(&str, f64)> = vec![];
    for m in ["light", "dark"] {
        let Some(against) = shown(m) else { return Ok(None) };
        kept.push((m, ratio(&want, &against)));
    }
    let mut sorted = kept.clone();
    sorted.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let (best, worst) = (sorted[0], sorted[1]);
    Ok((best.1 >= 4.5 && worst.1 < 3.0).then(|| best.0.to_string()))
}

//! Port of the setting checks in `_check.mjs` (`checkSetting`,
//! `checkTyped`, `checkOne`) and `valueProblem` (`_settings.mjs`), for a
//! dial given one plain word with no scope: the rest of the checks (a
//! value with a label, a pair, a part's name or several words; colors,
//! fonts and the scaled dials; tokens and part properties) are not cloned
//! yet, and say so.

use super::dials::dial_number;
use super::err::{not_cloned, refuse, Extra, R};
use super::jsr;
use super::names::{closest_of, nearest};
use super::tables::{self, P};
use crate::json::{Map, Value};

/// The scope flags of a setting (`SetFlags`).
#[derive(Debug, Clone, Default)]
pub struct Flags {
    pub on: Option<String>,
    pub when: Option<String>,
    pub state: Option<String>,
    pub mode: Option<String>,
    pub only: bool,
}

fn how(thing: &str) -> String {
    format!("{P} how {thing}")
}

/// `dialWordOf(thing, value)`: a dial's own words in any case.
pub fn dial_word_of(thing: &str, value: &str) -> Option<String> {
    let d = tables::dial(thing)?;
    let words: Vec<&str> = d.values.split('|').filter(|w| jsr::test("^[a-z][a-z-]*$", "", w)).collect();
    let lower = jsr::trim(value).to_lowercase();
    if lower.is_empty() {
        return None;
    }
    let read: Vec<String> = if thing == "font" { vec![lower.clone()] } else { jsr::split(r"\s+", "", &lower) };
    read.iter().all(|w| words.contains(&w.as_str())).then_some(lower)
}

/// `normalValue(thing, value)` for a setting that is no font.
fn normal_value(value: &str) -> String {
    let one = jsr::replace(r"\s*[\r\n]+\s*", "g", value, " ");
    jsr::trim(&jsr::replace(r"\t+", "g", &one, " ")).to_string()
}

/// `DIAL_WORDS[thing][word]`.
fn dial_word(thing: &str, word: &str) -> Option<String> {
    tables::data()["dialWords"].get(thing).and_then(|m| m.get(word)).and_then(|v| v.as_str()).map(String::from)
}

/// The dials one plain word is checked for here.
const KEYWORD_DIALS: [&str; 4] = ["surfaces", "buttons", "badges", "type"];

/// `checkSetting(ctx, slug, data, thing, value, flags, unset)`.
pub fn check_setting(slug: &str, thing: &str, value: Option<&str>, flags: &Flags, unset: bool) -> R<Map<String, Value>> {
    if unset {
        return not_cloned("experimental theme editor: the checks of an undo");
    }
    if flags.on.is_some() || flags.when.is_some() || flags.state.is_some() || flags.mode.is_some() || flags.only {
        return not_cloned("experimental theme editor: the checks of a setting with a scope");
    }
    if tables::dial(thing).is_none() {
        return not_cloned("experimental theme editor: the checks of a token or a part's property");
    }
    if thing == "font" {
        return not_cloned("experimental theme editor: the checks of the font dial");
    }
    let value = value.map(|v| dial_word_of(thing, v).unwrap_or_else(|| v.to_string()));
    if let Some(v) = &value {
        // A value with a label, a pair, a function, quotes or several words
        // takes the readers this port does not have yet.
        if jsr::test(r#"[:=/,;(){}<>\[\]"'`\\#]|\S\s+\S"#, "", v) {
            return not_cloned("experimental theme editor: the checks of a value with marks or several words");
        }
        if jsr::test(r"\b(?:NaN|undefined)\b", "", v) {
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &format!("\"{}\" holds {}, which is no CSS value: Core refuses a theme that resolves to it.", jsr::trim(v), if jsr::test(r"\bNaN\b", "", v) { "NaN" } else { "undefined" }),
                Extra::run([how(thing)]),
            ));
        }
    }
    let s = check_one(slug, thing, value.as_deref())?;
    if let Some(why) = value_problem(&s) {
        return Err(refuse("ERR_THEME_BAD_VALUE", &format!("{why}."), Extra::run([how(thing)])));
    }
    Ok(s)
}

/// `checkOne(...)` for a dial with no scope.
fn check_one(slug: &str, thing: &str, value: Option<&str>) -> R<Map<String, Value>> {
    let Some(value) = value.filter(|v| !jsr::trim(v).is_empty()) else {
        return Err(refuse("ERR_MISSING_ARGUMENT", &format!("Give a value for {thing}."), Extra::run([format!("{P} set --help")])));
    };
    let v = dial_number(thing, &normal_value(value));
    let mut s = Map::new();
    s.insert("thing".into(), Value::String(thing.into()));
    s.insert("value".into(), Value::String(v.clone()));
    s.insert("source".into(), Value::String("dial".into()));
    if thing == "corners" || thing == "spacing" {
        let w = v.to_lowercase();
        let (more, less) = if thing == "corners" {
            (r"^(rounder|softer|bigger|larger|curvier|more rounded)$", r"^(sharper|squarer|smaller|tighter|harder|less rounded)$")
        } else {
            (r"^(roomier|looser|bigger|larger|wider|airier|more spacious)$", r"^(tighter|denser|smaller|narrower|more compact|closer)$")
        };
        if jsr::test(more, "", &w) {
            return check_one(slug, thing, Some("more"));
        }
        if jsr::test(less, "", &w) {
            return check_one(slug, thing, Some("less"));
        }
    }
    let d = tables::dial(thing).expect("a dial");
    if (v == "more" || v == "less") && !["corners", "spacing", "text-size", "vibrancy"].contains(&thing) {
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("\"{v}\" steps a dial with a scale (corners, spacing, text-size, vibrancy); {thing} takes one of {}.", d.values.replace('|', ", ")),
            Extra::run([how(thing)]),
        ));
    }
    if KEYWORD_DIALS.contains(&thing) {
        let ok: Vec<String> = d.values.split('|').map(String::from).collect();
        let lower = v.to_lowercase();
        if !ok.contains(&v) {
            let meant = dial_word(thing, &lower);
            let near: Vec<String> = if ok.contains(&lower) {
                vec![lower.clone()]
            } else if let Some(m) = meant {
                vec![m]
            } else {
                closest_of(&lower, &ok)
            };
            let text_size_word = ["small", "medium", "large", "larger"].contains(&lower.as_str());
            if thing == "type" && (text_size_word || jsr::test("[a-z%]$", "", &lower)) {
                return not_cloned("experimental theme editor: type given a text size");
            }
            let run: Vec<String> = if let Some(first) = near.first() {
                let _ = first;
                near.iter().map(|x| format!("{P} set {slug} {thing} {x}")).collect()
            } else if thing == "type" && ratio_preset(&lower).is_some() {
                vec![format!("{P} set {slug} type {}", ratio_preset(&lower).unwrap())]
            } else if super::tables::data()["corners"].as_array().unwrap().iter().any(|c| c[0].as_str() == Some(jsr::replace("s$", "", &lower, "").as_str())) || (jsr::test("[a-z%]$", "", &lower) && length_px(&lower).is_some()) {
                return not_cloned("experimental theme editor: a corner size given to a look dial");
            } else {
                let mut r: Vec<String> = if jsr::test(r"^[+-]?\d*\.?\d+$", "", &lower) {
                    ok.iter().filter(|w| jsr::test("^[a-z-]+$", "", w)).take(4).map(|w| format!("{P} set {slug} {thing} {w}")).collect()
                } else {
                    vec![]
                };
                r.push(how(thing));
                r
            };
            return Err(refuse("ERR_THEME_BAD_VALUE", &format!("{thing} takes {}, not \"{v}\".", d.values), Extra { run: crate::commands::experimental::theme::context::lines(run), did_you_mean: near, ..Default::default() }));
        }
        return Ok(s);
    }
    if thing == "mode" {
        let modes = ["both", "light-only", "dark-only"];
        if !modes.contains(&v.as_str()) {
            let lower = jsr::replace(r"^mode\s*[=:]\s*", "", &v.to_lowercase(), "");
            let near: Vec<String> = match super::dials::mode_dial_value(&v) {
                Some(m) => vec![m],
                None => nearest(&lower, &modes.iter().map(|m| m.to_string()).collect::<Vec<_>>(), 3),
            };
            let run: Vec<String> = match near.first() {
                Some(n) => vec![format!("{P} set {slug} mode {n}")],
                None => modes.iter().map(|m| format!("{P} set {slug} mode {m}")).collect(),
            };
            return Err(refuse("ERR_THEME_BAD_VALUE", &format!("mode takes both, light-only, or dark-only, not \"{v}\"."), Extra { run: crate::commands::experimental::theme::context::lines(run), did_you_mean: near, ..Default::default() }));
        }
        return Ok(s);
    }
    not_cloned(&format!("experimental theme editor: the checks of the {thing} dial"))
}

/// `ratioPreset(v)`: the type preset nearest a scale ratio.
fn ratio_preset(v: &str) -> Option<String> {
    if !jsr::test(r"^\d+(\.\d+)?$", "", v) {
        return None;
    }
    let r = super::catalog::js_number(v);
    if !(r > 1.0 && r <= 2.0) {
        return None;
    }
    let styles = tables::data()["typeStyles"].as_object()?;
    let mut best: Option<(&String, f64)> = None;
    for (name, st) in styles {
        let ratio = st["ratio"].as_f64()?;
        match best {
            Some((_, b)) if (ratio - r).abs() >= (b - r).abs() => {}
            _ => best = Some((name, ratio)),
        }
    }
    best.map(|(n, _)| n.clone())
}

/// `lengthPx(v)`.
pub fn length_px(v: &str) -> Option<f64> {
    let m = jsr::exec(r"^\s*([+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?)\s*(px|rem|em)?\s*$", "i", v)?;
    let n = super::catalog::js_number(m[1].as_deref()?);
    Some(if m[2].as_deref().unwrap_or("px").eq_ignore_ascii_case("px") { n } else { n * 16.0 })
}

/// `valueProblem(s)` for a dial set with one plain word.
fn value_problem(s: &Map<String, Value>) -> Option<String> {
    let thing = s["thing"].as_str().unwrap_or("");
    let value = s["value"].as_str().unwrap_or("");
    let d = tables::dial(thing)?;
    let words: Vec<&str> = d.values.split('|').filter(|w| !w.starts_with('<')).collect();
    if !words.contains(&value) || value == "more" || value == "less" {
        return Some(format!("{thing} \"{value}\" is not a value {thing} takes ({})", d.values.replace("|more|less", "")));
    }
    None
}

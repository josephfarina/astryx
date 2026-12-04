//! Readings of a word typed for a thing that is no dial, token or CSS
//! property (`_check.mjs`): `dialValueOf`, `valueFor`, `cornersRead`,
//! `groupOfPropType`, `typoNear`, and the density rung a word names
//! (`THING_HINTS.density`).

use super::gate::comma_numbers;
use super::jsr;
use super::prop_problem::{is_color_prop, part_table};
use super::tables;

/// `typoNear(typed, word)`.
pub fn typo_near(typed: &str, word: &str) -> bool {
    crate::commands::experimental::theme::normal::typo_near(typed, word)
}

/// `dialValueOf(word, value)`: the dial and value a word typed as the
/// setting means with its value, by `DIAL_VALUE_WORDS`.
pub fn dial_value_of(word: &str, value: &str) -> Option<(String, String)> {
    let bare = jsr::replace(r"[-_ ]?(?:colou?r|mode)$", "", word, "");
    let w = if bare.is_empty() { word.to_string() } else { bare };
    let typed = jsr::trim(value).to_lowercase();
    part_table("dialValueWords").as_array()?.iter().find_map(|x| {
        let words = x["words"].as_str()?;
        let values = super::compile::js::strs(x.get("values"));
        (jsr::test(words, "", &w) && values.contains(&typed)).then(|| (x["dial"].as_str().unwrap_or("").to_string(), x["value"].as_str().unwrap_or("").to_string()))
    })
}

/// `valueFor(dial, v)`: the value a dial's line carries.
pub fn value_for(dial: &str, v: &str) -> String {
    if tables::palette_dials().iter().any(|d| d == dial) {
        return if super::css_color::color_problem(v).is_some() { "#7c3aed".into() } else { v.to_string() };
    }
    if dial == "vibrancy" {
        let ok = jsr::test("^(more|less)$", "", v) || (jsr::test(r"^\d{1,3}$", "", v) && super::compile::js::number(v) <= 100.0);
        return if ok { v.to_string() } else { "60".into() };
    }
    v.to_string()
}

/// `cornersRead(v)`: a corners rung, square, or a length in px.
pub fn corners_read(v: &str) -> Option<String> {
    let lower = comma_numbers(&jsr::trim(v).to_lowercase(), false);
    let rungs: Vec<String> = tables::data()["corners"].as_array()?.iter().filter_map(|c| c[0].as_str().map(String::from)).collect();
    if rungs.contains(&lower) {
        return Some(lower);
    }
    if jsr::test("^(0|none|sharp|zero|flat)$", "", &lower) {
        return Some("square".into());
    }
    if jsr::test(r"^[+-]?\d*\.?\d+$", "", &lower) {
        return None;
    }
    let px = super::check::length_px(&lower)?;
    (px >= 0.0).then(|| format!("{}px", crate::json::js_number_to_string(super::css_color::js_round(px * 100.0) / 100.0)))
}

/// `groupOfPropType(prop)`: the kind of value a property takes.
pub fn group_of_prop_type(prop: &str) -> String {
    if is_color_prop(prop) {
        "color"
    } else if jsr::test("shadow", "", prop) {
        "shadow"
    } else if jsr::test("weight|line-height|opacity", "", prop) {
        "number"
    } else if jsr::test("family", "", prop) {
        "font"
    } else {
        "size"
    }
    .to_string()
}

/// `densityWords(...kinds)`.
fn density_words(kinds: &[&str]) -> String {
    let d = part_table("density");
    kinds.iter().flat_map(|k| super::compile::js::strs(d.get(*k))).collect::<Vec<_>>().join("|")
}

/// The spacing rung the density hint carries for a word: a rung as it
/// is, a word for more or less room as the rung that way.
pub fn density_rung(w: &str) -> Option<String> {
    if super::compile::js::spacing().iter().any(|(n, _)| n == w) {
        return Some(w.to_string());
    }
    if jsr::test(&format!("^(?:{})$", density_words(&["roomy"])), "", w) {
        return Some("roomy".into());
    }
    if jsr::test(&format!("^(?:{}|small|less)$", density_words(&["dense", "crowded"])), "", w) {
        return Some("compact".into());
    }
    None
}

//! Port of the checks of a part property's value against CSS (`_check.mjs`):
//! `propertyProblem` (the grammar, with the repair it offers),
//! `tokenKindMismatch` (a var() of a token of the wrong kind),
//! `propertyValueProblem` (all of them, as one reason), `nearestColorName`,
//! `oneLength` and `boxSides`.

use super::context::Ctx;
use super::css::{below_range, grammar_text, initial_of, keywords_of, match_type, match_value, property_grammar, same_kind_values, sides_of, var_references, with_fallbacks};
use super::css_color::{css_number, is_color_value, split_top, CSS_WIDE, NAMED};
use super::gate::{comma_numbers, thousands_setting, typo_of, units_joined};
use super::jsr;
use super::names::nearest;
use super::typed_value::{color_as_css_reads, example_of, math_function, unknown_var_ref, value_meant, CUSTOM_PROPERTY};
use crate::json::{Map, Value};

/// `COLOR_PROPS.test(prop)`: whether a property's value is one plain color.
pub fn is_color_prop(prop: &str) -> bool {
    jsr::test(part_table("colorProps").as_str().unwrap_or("$^"), "", prop)
}

/// The editor's tables a property check reads (gen-editor-tables.mjs).
pub fn part_table(key: &str) -> &'static Value {
    &super::tables::data()["part"][key]
}

/// `OBSOLETE_KEYWORDS[prop]?.[word]`.
fn obsolete_keyword(prop: &str, word: &str) -> Option<String> {
    part_table("obsoleteKeywords").get(prop).and_then(|m| m.get(word)).and_then(|v| v.as_str()).map(String::from)
}

/// `PROPERTY_WORDS[prop]?.[word]`.
fn property_word(prop: &str, word: &str) -> Option<String> {
    part_table("propertyWords").get(prop).and_then(|m| m.get(word)).and_then(|v| v.as_str()).map(String::from)
}

/// `HEADING_WEIGHTS[w] ?? WEIGHT_WORDS[w]`, as text.
fn weight_of(w: &str) -> Option<String> {
    let num = |v: &Value| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(crate::json::js_number_to_string(n.as_f64().unwrap_or(0.0))),
        _ => None,
    };
    super::tables::data()["headingWeights"].get(w).and_then(num).or_else(|| super::tables::data()["gate"]["weightWords"].get(w).and_then(num))
}

/// `oneLength(v)`: one length, a variable giving one, or math giving one.
pub fn one_length(v: &str) -> bool {
    let t = jsr::trim(v);
    if split_top(t, ' ').len() != 1 {
        return false;
    }
    if let Some(m) = jsr::exec(r"^var\(\s*--[a-z0-9-]+\s*(?:,(.*))?\)$", "i", t) {
        return match &m[1] {
            None => true,
            Some(f) => one_length(f),
        };
    }
    if math_function(t) {
        return match_type("length", t).is_some();
    }
    matches!(css_number(t), Some((_, u)) if !u.is_empty() && u != "%")
}

/// `boxSides(prop, v)`: the sides a box shorthand of two to four values
/// gives out, each with the value typed for it; one working length said
/// for every side is that length alone (side '').
pub fn box_sides(prop: &str, v: &str) -> Option<Vec<(String, String)>> {
    if prop != "padding" && prop != "margin" {
        return None;
    }
    let n = split_top(jsr::trim(v), ' ').into_iter().filter(|x| !x.is_empty()).count();
    let sides = if n >= 2 { sides_of(prop, v) } else { None }?;
    let at = |side: &str| sides.get(&format!("{prop}-{side}")).cloned().unwrap_or_default();
    let (top, right, bottom, left) = (at("top"), at("right"), at("bottom"), at("left"));
    if top == right && right == bottom && bottom == left && one_length(&top) {
        return Some(vec![(String::new(), top)]);
    }
    let p = |a: &str, b: String| (a.to_string(), b);
    Some(match n {
        2 => vec![p("block", top), p("inline", right)],
        3 => vec![p("top", top), p("inline", right), p("bottom", bottom)],
        _ => vec![p("top", top), p("right", right), p("bottom", bottom), p("left", left)],
    })
}

/// `nearestColorName(v)`: the color a value typed as one most likely meant.
pub fn nearest_color_name(v: &str) -> Option<String> {
    if let Some(r) = color_as_css_reads(v) {
        return Some(r);
    }
    let w = jsr::trim(v).to_lowercase();
    if !jsr::test("^[a-z]+$", "", &w) {
        return None;
    }
    let names: Vec<String> = NAMED.iter().map(|(n, _)| n.to_string()).collect();
    nearest(&w, &names, 3).into_iter().next()
}

/// What `propertyProblem` gives: what the property takes, and a value
/// near the one typed that it takes.
#[derive(Debug, Clone)]
pub struct Grammar {
    pub takes: String,
    pub near: Option<String>,
}

const RESETS: &str = r"^(0|0px|none|1|auto|normal|initial|unset|inherit|revert|transparent)$";

/// `propertyProblem(prop, value)`: why a value is not one the property
/// takes, or None.
pub fn property_problem(prop: &str, value: &str) -> Option<Grammar> {
    let v = jsr::trim(value).to_string();
    let known = property_grammar(prop)?;
    if is_color_prop(prop) {
        return None;
    }
    let grammar = grammar_text(&known);
    if let Some(unset) = with_fallbacks(&v) {
        if match_value(prop, &v).is_some() && match_value(prop, &unset).is_none() {
            return Some(Grammar { takes: format!("a value its CSS grammar takes in each var() fallback too ({grammar})"), near: initial_of(prop) });
        }
    }
    if let Some(obsolete) = obsolete_keyword(prop, &v.to_lowercase()) {
        return Some(Grammar { takes: format!("a value current browsers apply (\"{v}\" is an old keyword none applies; {obsolete} does what it meant)"), near: Some(obsolete) });
    }
    if match_value(prop, &v).is_some() {
        return below_range(prop, &v).then(|| Grammar { takes: "a value of 0 or more".into(), near: None });
    }
    let as_type = if prop == "font-family" { "font" } else { "other" };
    if let Some(fixed) = value_meant(as_type, &v).into_iter().find(|c| match_value(prop, c).is_some()) {
        return Some(Grammar { takes: format!("a value its CSS grammar takes ({grammar})"), near: Some(fixed) });
    }
    let own: Vec<String> = keywords_of(prop).into_iter().filter(|k| match_value(prop, k).is_some()).collect();
    let typed = v.to_lowercase();
    let bare = |w: &str| jsr::replace(r"[-\s]", "g", w, "");
    let near: Option<String> = if jsr::test("^[a-z-]+$", "i", &v) {
        own.iter()
            .find(|k| bare(k) == bare(&typed))
            .cloned()
            .or_else(|| {
                let t = jsr::replace("(ed|d|s)$", "", &typed, "");
                own.iter().find(|k| **k == t).cloned()
            })
            .or_else(|| nearest(&typed, &own, 3).into_iter().next())
    } else {
        None
    };
    let joined = units_joined(&v);
    let with_px = if jsr::test(r"\d", "", &joined) {
        Some(jsr::replace_fn(r"(^|[\s/(,])([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)(?=$|[\s/),])", "gi", &joined, |m| {
            let pre = m[1].unwrap_or("");
            let num = m[2].unwrap_or("");
            if super::compile::js::number(num) == 0.0 {
                format!("{pre}{num}")
            } else {
                format!("{pre}{num}px")
            }
        }))
    } else {
        None
    };
    let typed_as = |x: &str| x == typed || typo_of(&typed, x);
    let takes = |x: Option<&str>| -> bool {
        let Some(x) = x else { return false };
        match_value(prop, x).is_some() && !below_range(prop, x) && !(jsr::test(RESETS, "i", jsr::trim(x)) && !typed_as(&jsr::trim(x).to_lowercase()))
    };
    let px_fits = !jsr::test("^(background|mask)$", "i", prop);
    let weight_word = jsr::replace(r"[\s-]+", "g", &typed, "");
    let weight = weight_of(&weight_word);
    let mapped: Option<String> = property_word(prop, &jsr::replace(r"\s+", "g", &typed, "-"))
        .or_else(|| if prop == "font-weight" { weight.clone() } else { None })
        .or_else(|| (prop == "content" && !jsr::test(r#"^["']|["']$"#, "", &v)).then(|| crate::json::stringify(&Value::String(v.clone()), 0)));
    let near_value = (|| {
        if let Some(m) = &mapped {
            if match_value(prop, m).is_some() {
                return Some(m.clone());
            }
        }
        if px_fits && takes(with_px.as_deref()) {
            return with_px.clone();
        }
        if takes(Some(&joined)) && joined != v {
            return Some(joined.clone());
        }
        if let Some(pair) = jsr::exec(r"^\s*([1-9]\d*)(\s*),(\s*)([1-9]\d*)\s*$", "", &v) {
            let a = pair[1].clone().unwrap_or_default();
            let before = pair[2].clone().unwrap_or_default();
            let after = pair[3].clone().unwrap_or_default();
            let b = pair[4].clone().unwrap_or_default();
            let decimal = before.is_empty() && after.is_empty() && (a == "1" || (jsr::len16(&a) == 1 && jsr::len16(&b) >= 2)) && takes(Some(&format!("{a}.{b}")));
            let slashed = format!("{a} / {b}");
            if !decimal && takes(Some(&slashed)) {
                return Some(slashed);
            }
        }
        let decimal = units_joined(&comma_numbers(&v, thousands_setting(prop)));
        if takes(Some(&decimal)) && decimal != v {
            return Some(decimal);
        }
        let same_kind = (|| {
            let all = split_top(jsr::trim(&v), ' ');
            let slashed = all.join(" / ");
            if all.len() == 2 && takes(Some(&slashed)) {
                return Some(slashed);
            }
            if all.len() > 1 && takes(Some(&all[..2].join(" / "))) {
                return None;
            }
            let (items, kind) = same_kind_values(&v)?;
            let first = items[0].clone();
            let px = (kind.is_empty()).then(|| format!("{first}px"));
            if takes(Some(&first)) {
                Some(first)
            } else if px_fits && px.is_some() && takes(px.as_deref()) {
                px
            } else {
                None
            }
        })();
        if same_kind.is_some() {
            return same_kind;
        }
        if let Some(n) = &near {
            if takes(Some(n)) {
                return Some(n.clone());
            }
        }
        let layers: Vec<String> = split_top(jsr::trim(&v), ',').into_iter().map(|x| jsr::trim(&x).to_string()).filter(|x| !x.is_empty()).collect();
        if layers.len() < 2 && !jsr::test(r",\s*,", "", &v) {
            return None;
        }
        let mut tries = vec![layers.join(", "), layers[..layers.len().saturating_sub(1)].join(", ")];
        tries.extend(layers.iter().cloned());
        tries.into_iter().find(|x| !x.is_empty() && *x != v && takes(Some(x)))
    })();
    Some(Grammar { takes: format!("a value its CSS grammar takes ({grammar})"), near: near_value })
}

/// What `tokenKindMismatch` gives.
#[derive(Debug, Clone)]
pub struct Mismatch {
    pub token: String,
    pub kind: String,
    pub takes: String,
    pub message: String,
}

/// `tokenKindMismatch(ctx, prop, v)`: a var() of a design token of a kind
/// the property does not take.
pub fn token_kind_mismatch(ctx: &Ctx, prop: &str, v: &str) -> Option<Mismatch> {
    match_value(prop, v)?;
    let lone = format!(r"^var\(\s*({CUSTOM_PROPERTY})\s*(?:,[^()]*)?\)$");
    for (at, text) in var_references(v) {
        let Some(m) = jsr::exec(&lone, "i", &text) else { continue };
        let token = m[1].clone().unwrap_or_default();
        if !ctx.c.is_token(&token) {
            continue;
        }
        let kind = ctx.c.type_of(&token).to_string();
        if kind == "other" {
            continue;
        }
        let sample = format!("{} {} {}", &v[..at], example_of(&kind, &token), &v[at + text.len()..]);
        if match_value(prop, &sample).is_some() {
            continue;
        }
        let px = match_value(prop, "1px").is_some();
        let red = match_value(prop, "red").is_some();
        let takes = if px && !red {
            Some("a length")
        } else if red && !px {
            Some("a color")
        } else {
            None
        };
        return Some(Mismatch {
            message: match takes {
                Some(t) => format!("{prop} takes {t}; {token} is a {kind}, so the browser would drop it"),
                None => format!("{prop} takes no {kind}; {token} is a {kind}, so the browser would drop it"),
            },
            takes: takes.map(String::from).unwrap_or_else(|| format!("no {kind}")),
            token,
            kind,
        });
    }
    None
}

/// `propertyValueProblem(ctx, prop, value, TOKENS, reads)`: why a part's
/// CSS property value is refused, as `set` refuses it, or None.
pub fn property_value_problem(ctx: &Ctx, prop: &str, value: &str, tokens: &Map<String, Value>, reads: Option<&[String]>) -> Option<String> {
    let v = jsr::trim(value);
    if let Some(r) = unknown_var_ref(v, tokens, prop, reads) {
        return Some(r.message);
    }
    if let Some(m) = token_kind_mismatch(ctx, prop, v) {
        return Some(m.message);
    }
    if CSS_WIDE.contains(&v.to_lowercase().as_str()) {
        return None;
    }
    if is_color_prop(prop) {
        let one = |x: &str| jsr::test(r"\bvar\(", "i", x) || is_color_value(x);
        if let Some((colors, max)) = super::contrast::border::color_sides(prop, v) {
            return if colors.len() > max {
                Some(format!("{prop} takes 1 to {max} colors, one per side; \"{v}\" has {}.", colors.len()))
            } else if colors.iter().all(|(c, _)| one(c)) {
                None
            } else {
                Some(format!("{prop} takes a color for each side; \"{v}\" is not that."))
            };
        }
        return if one(v) { None } else { Some(format!("{prop} takes a color; \"{v}\" is not one.")) };
    }
    property_problem(prop, v).map(|g| format!("{prop} takes {}; \"{v}\" is not one.", g.takes))
}

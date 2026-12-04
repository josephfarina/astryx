//! What a theme's own changes should have reached and did not
//! (`_missed.mjs`): each part, with why and the steps that reach it; and
//! the count a change's answer gives of them (`missedSummary` and
//! `missedParts` in `_edit.mjs`).

pub mod census;
pub mod heights;
#[cfg(test)]
mod tests;

use crate::commands::experimental::theme_editor::compile::colors::hex_to_oklch;
use crate::commands::experimental::theme_editor::compile::js::*;
use crate::commands::experimental::theme_editor::compile::parts::{has_target, parts_of, rec_field, target, target_states, variant_values};
use crate::commands::experimental::theme_editor::compile::reads::base_component;
use crate::commands::experimental::theme_editor::compile::sizes::{corners_plain, pill_shapes};
use crate::commands::experimental::theme_editor::compile::finish::role_reach;
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::css_color::{hex, parse_color, ratio, split_top, Rgb};
use crate::commands::experimental::theme_editor::err::R;
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::names::kebab;
use crate::commands::experimental::theme_editor::types::{Resolved, ThemeData};
use crate::json::{Map, Value};
use indexmap::IndexMap;

/// One part a theme's changes missed (`Missed`).
#[derive(Clone, Debug)]
pub struct Missed {
    pub kind: i64,
    pub part: String,
    pub state: Option<String>,
    pub when: Option<String>,
    pub why: String,
    pub aspect: String,
    /// Each step's `{thing, value, on?, when?, state?, mode?, only?}`.
    pub steps: Vec<Obj>,
    /// A border frame's entry (`{...x, kind, aspect}`), whose keys come in
    /// that order.
    framed: bool,
}

impl Missed {
    fn new(kind: i64, part: &str, why: String, aspect: &str, steps: Vec<Obj>) -> Missed {
        Missed { kind, part: part.to_string(), state: None, when: None, why, aspect: aspect.to_string(), steps, framed: false }
    }
    fn when(mut self, when: Option<String>) -> Missed {
        self.when = when;
        self
    }
    fn state(mut self, state: &str) -> Missed {
        self.state = Some(state.to_string());
        self
    }

    /// The entry as the JS object, in its key order.
    pub fn to_json(&self) -> Value {
        let mut o = Map::new();
        let steps = Value::Array(self.steps.iter().cloned().map(Value::Object).collect());
        if self.framed {
            o.insert("part".into(), jstr(&self.part));
            o.insert("why".into(), jstr(&self.why));
            o.insert("steps".into(), steps);
            o.insert("kind".into(), Value::from(self.kind));
            o.insert("aspect".into(), jstr(&self.aspect));
            return Value::Object(o);
        }
        o.insert("kind".into(), Value::from(self.kind));
        o.insert("part".into(), jstr(&self.part));
        if let Some(w) = &self.when {
            o.insert("when".into(), jstr(w));
        }
        if let Some(s) = &self.state {
            o.insert("state".into(), jstr(s));
        }
        o.insert("why".into(), jstr(&self.why));
        o.insert("aspect".into(), jstr(&self.aspect));
        o.insert("steps".into(), steps);
        Value::Object(o)
    }
}

/// A step, its keys in the order given (a None value leaves its key out).
fn step(pairs: &[(&str, Option<String>)]) -> Obj {
    let mut o = Obj::new();
    for (k, v) in pairs {
        if let Some(v) = v {
            o.insert(k.to_string(), Value::String(v.clone()));
        }
    }
    o
}

fn some(s: &str) -> Option<String> {
    Some(s.to_string())
}

/// `String(v)` for a token a mode may not hold.
fn s_of(v: Option<&String>) -> String {
    v.cloned().unwrap_or_else(|| "undefined".into())
}

const STATUS: [(&str, &str, &str); 4] = [("info", "info", "--color-info"), ("success", "success", "--color-success"), ("warning", "warning", "--color-warning"), ("error", "danger", "--color-error")];
const FILL: &str = r"^(background(-color|-image)?|--color-background-[\w-]+)$";

fn status(st: &str) -> (&'static str, &'static str) {
    let x = STATUS.iter().find(|x| x.0 == st).unwrap();
    (x.1, x.2)
}

/// `Math.round(x)`.
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// `missedSteps(ctx, data, res, base)`.
pub fn missed_steps(ctx: &Ctx, data: &ThemeData, res: &Resolved, base: &Value) -> R<Vec<Missed>> {
    if data.settings.is_empty() {
        return Ok(vec![]);
    }
    let modes: Vec<&'static str> = data.modes();
    let res_of = |m: &str| -> &IndexMap<String, String> { if m == "light" { &res.light } else { &res.dark } };
    let rv = |m: &str, t: &str| -> Option<&String> { res_of(m).get(t) };
    let bv = |m: &str, t: &str| -> String { js_str(base.get(m).and_then(|x| x.get(t))) };
    let settings: Vec<&Obj> = data.settings.iter().map(|s| &s.fields).collect();
    // (Each setting's parts, read once: partsOf gives the same each time.)
    let parts_cache: Vec<Vec<String>> = (0..settings.len()).map(|i| parts_of(ctx, settings[i], Some(i))).collect();
    let parts_at = |i: usize| &parts_cache[i];
    let state_of = |x: &Obj| -> String { x.get("state").filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_default() };
    let when_of = |x: &Obj| -> Option<String> { x.get("when").filter(|v| !v.is_null()).map(|v| js_str(Some(v))) };

    let dark_tint_words = || -> String {
        if !modes.contains(&"dark") {
            return String::new();
        }
        let tint = parse_color(&res.dark.get("--color-accent-muted").cloned().unwrap_or_default());
        let page = parse_color(&res.dark.get("--color-background-body").cloned().unwrap_or_default());
        let (Some(tint), Some(page)) = (tint, page) else { return String::new() };
        let set = settings.iter().any(|x| sf(x, "source") == Some("token") && sf(x, "thing") == Some("--color-accent-muted") && !truthy(x, "on") && !truthy(x, "state") && !truthy(x, "when"));
        let strong = !set && hex_to_oklch(&hex(&tint)).1 >= 0.1;
        let soft: Rgb = [js_round((tint[0] + page[0]) / 2.0), js_round((tint[1] + page[1]) / 2.0), js_round((tint[2] + page[2]) / 2.0)];
        format!(
            "; in dark the accent tint draws {}{}",
            hex(&tint),
            if strong { format!(", a strong block of the accent; for a softer one first: {} set {} --color-accent-muted '{}' --mode dark", super::tables::P, data.name, hex(&soft)) } else { String::new() }
        )
    };
    let changed = |token: &str| modes.iter().any(|m| s_of(rv(m, token)) != bv(m, token));
    let tokens: Vec<String> = res_of(modes[0]).keys().cloned().collect();
    let any = |re: &str| tokens.iter().any(|t| jsr::test(re, "", t) && changed(t));
    let accent = any("^--color-(accent|on-accent|text-accent)");
    let surfaces = any("^--color-background-(body|surface)$");
    let corners = any("^--radius-(?!full$)");
    let borders = any("^--border-width") && modes.iter().any(|m| !jsr::test(r"^0(?:px|rem|em)?$", "", jsr::trim(&rv(m, "--border-width").cloned().unwrap_or_default())));
    let has = |p: &str| has_target(ctx, p);
    let covers = |p: &str, things: &str, state: &str| (0..settings.len()).any(|i| {
        let x = settings[i];
        truthy(x, "on") && state_of(x) == state && parts_at(i).iter().any(|q| q == p) && jsr::test(things, "", &js_str(x.get("thing")))
    });
    let mut found: Vec<Missed> = vec![];
    let fills = |p: &str, prop: &dyn Fn(&str) -> bool| -> Vec<crate::commands::experimental::theme_editor::compiler::Read> {
        ctx.c.part_reads(p, None).into_iter().filter(|r| r.token.starts_with("--color-") && !r.token.starts_with("--color-overlay-") && r.props.iter().any(|x| prop(x))).collect()
    };
    let bg = |x: &str| x.starts_with("background");
    let text_tokens_of = |q: &str| uniq(fills(q, &|x| x == "color").into_iter().filter(|r| r.when.iter().any(|w| !jsr::test(":|selected", "", w))).map(|r| r.token));
    let vibrancy_moved = settings.iter().any(|x| sf(x, "source") == Some("dial") && sf(x, "thing") == Some("vibrancy"));
    let media_of = |p: &str| truthy_v(rec_field(ctx, p, "media"));
    let literal = |v: &str, m: &str| -> Option<Rgb> {
        let t = jsr::trim(v);
        let pair = jsr::exec(r"^light-dark\((.*)\)$", "is", t);
        let halves = pair.as_ref().map(|p| split_top(p[1].as_deref().unwrap_or(""), ','));
        let x = match &halves {
            Some(h) if h.len() == 2 => h[if m == "light" { 0 } else { 1 }].clone(),
            _ => v.to_string(),
        };
        let x = jsr::trim(&x).to_string();
        if x.starts_with("var(") {
            None
        } else {
            parse_color(&x)
        }
    };

    // (The theme's own surfaces changed: its neutral, surface, card or page
    // color. The same for every part.)
    let own_surfaces = any(r"^--color-(neutral|background-(body|surface|card))$");
    for p in ctx.c.map.keys().filter(|p| has(p)).cloned().collect::<Vec<_>>() {
        let p = p.as_str();
        let reads = fills(p, &bg);
        let rest: Vec<_> = reads.iter().filter(|r| r.when.iter().any(|w| w.is_empty())).collect();
        let rest_kept = !rest.is_empty() && !rest.iter().any(|r| changed(&r.token));
        const INVERTED: [&str; 2] = ["--color-background-inverted", "--color-text-primary"];
        let inverted: Option<String> = rest.iter().find(|r| INVERTED.contains(&r.token.as_str())).map(|r| r.token.clone());
        let stands_out = |v: String, m: &str| {
            let a = parse_color(&v);
            let b = parse_color(&s_of(rv(m, "--color-background-body")));
            match (a, b) {
                (Some(a), Some(b)) => ratio(&a, &b) >= 3.0,
                _ => true,
            }
        };
        let lost: Vec<&'static str> = match &inverted {
            Some(inv) => modes.iter().copied().filter(|m| !stands_out(s_of(rv(m, inv)), m)).collect(),
            None => vec![],
        };
        let text_tokens = text_tokens_of(p);
        let media = media_of(p);
        let holds_text = media || !text_tokens.is_empty();
        let readable_on = |m: &str, ground: String| -> String {
            let text = s_of(rv(m, "--color-text-primary"));
            let t = parse_color(&text);
            let g = parse_color(&ground);
            match (t, g) {
                (Some(t), Some(g)) if ratio(&t, &g) < 4.5 => {
                    if ratio(&[0.0, 0.0, 0.0], &g) >= ratio(&[255.0, 255.0, 255.0], &g) {
                        "#000000".into()
                    } else {
                        "#ffffff".into()
                    }
                }
                _ => text,
            }
        };
        let other_fills: Vec<(String, String)> = reads
            .iter()
            .flat_map(|r| {
                if Some(&r.token) == inverted.as_ref() {
                    return vec![];
                }
                r.when.iter().filter_map(|w| jsr::exec(r"^([\w-]+)=([\w-]+)$", "", w).map(|m| format!("{}:{}", m[1].as_deref().unwrap(), m[2].as_deref().unwrap()))).filter(|w| !w.is_empty()).map(|w| (w, r.token.clone())).collect()
            })
            .collect();
        let text_follows = |m: &str, fill_value: Option<String>, error: bool| -> bool {
            if !media {
                return false;
            }
            let tokens = res_of(m);
            let fv = fill_value.unwrap_or_default();
            let side = crate::commands::experimental::theme_editor::media::auto_media_side(Some(&fv), tokens, m, error);
            let key = if side == "off" { "--color-text-primary" } else if side == "dark" { "--color-on-dark" } else { "--color-on-light" };
            let text = parse_color(&tokens.get(key).cloned().unwrap_or_default());
            let g = parse_color(&fv);
            matches!((text, g), (Some(t), Some(g)) if ratio(&t, &g) >= 4.5)
        };
        let surface_steps = |ms: &[&'static str], inverse: bool| -> Vec<Obj> {
            let fill = |m: &str| -> String {
                let at = if inverse && modes.len() > 1 { *modes.iter().find(|x| **x != m).unwrap() } else { m };
                s_of(rv(at, "--color-background-surface"))
            };
            let mut out = vec![];
            if inverted.as_deref() == Some("--color-background-inverted") {
                for m in ms {
                    out.push(step(&[("thing", some("--color-background-inverted")), ("value", Some(fill(m))), ("on", some(p)), ("mode", some(m))]));
                    if !text_follows(m, Some(fill(m)), false) {
                        let things: Vec<String> = if media || text_tokens.is_empty() { vec!["color".into()] } else { text_tokens.clone() };
                        for thing in things {
                            out.push(step(&[("thing", Some(thing)), ("value", Some(readable_on(m, fill(m)))), ("on", some(p)), ("mode", some(m))]));
                        }
                    }
                    if media || text_tokens.is_empty() {
                        for (when, token) in &other_fills {
                            if text_follows(m, rv(m, token).cloned(), true) {
                                continue;
                            }
                            out.push(step(&[("thing", some("color")), ("value", Some(readable_on(m, s_of(rv(m, token))))), ("on", some(p)), ("mode", some(m)), ("when", Some(when.clone()))]));
                        }
                    }
                }
            } else {
                for m in ms {
                    out.push(step(&[("thing", some("background-color")), ("value", Some(fill(m))), ("on", some(p)), ("mode", some(m))]));
                    let things: Vec<String> = if text_tokens.is_empty() { vec!["color".into()] } else { text_tokens.clone() };
                    for thing in things {
                        out.push(step(&[("thing", Some(thing)), ("value", Some(readable_on(m, fill(m)))), ("on", some(p)), ("mode", some(m))]));
                    }
                }
            }
            out
        };
        let chosen = settings.iter().any(|x| sf(x, "source") == Some("token") && inverted.is_some() && sf(x, "thing") == inverted.as_deref() && !truthy(x, "on"));
        if let Some(inv) = &inverted {
            if holds_text
                && !covers(p, FILL, "")
                && (if !lost.is_empty() { surfaces && rest_kept } else { own_surfaces && !chosen && rest.iter().all(|r| &r.token == inv || !changed(&r.token)) })
            {
                let swap: Vec<_> = lost.iter().filter(|m| stands_out(s_of(rv(m, "--color-background-surface")), m)).collect();
                let looks_new: Vec<&'static str> = modes
                    .iter()
                    .copied()
                    .filter(|m| {
                        let now = parse_color(&rv(m, inv).cloned().unwrap_or_default());
                        let other = if modes.len() > 1 { *modes.iter().find(|x| *x != m).unwrap() } else { m };
                        let next = parse_color(&rv(other, "--color-background-surface").cloned().unwrap_or_default());
                        let (Some(now), Some(next)) = (now, next) else { return true };
                        let side = |c: &Rgb| ratio(&[255.0, 255.0, 255.0], c) >= ratio(&[0.0, 0.0, 0.0], c);
                        side(&now) != side(&next) || ratio(&now, &next) >= 1.5
                    })
                    .collect();
                if !lost.is_empty() || !looks_new.is_empty() {
                    let why = if !lost.is_empty() {
                        format!("still the base's inverted surface ({inv}), which no longer stands out from the page in {}", lost.join(" and "))
                    } else {
                        format!("still the base's dark inverted surface ({inv}); the theme's surfaces changed")
                    };
                    let steps = if !lost.is_empty() {
                        if swap.len() != lost.len() {
                            vec![]
                        } else {
                            surface_steps(&lost, false)
                        }
                    } else {
                        surface_steps(&looks_new, true)
                    };
                    found.push(Missed::new(0, p, why, "background", steps));
                }
            }
        }
        for (st, dial, token) in STATUS {
            if !settings.iter().any(|x| sf(x, "source") == Some("dial") && sf(x, "thing") == Some(dial) && !truthy(x, "on")) {
                continue;
            }
            let own = format!(r"^--color-background-{st}-[\w-]+$");
            for r in reads.iter().filter(|r| jsr::test(&own, "", &r.token) && !changed(&r.token)) {
                let when = r.when.iter().find_map(|w| jsr::exec(r"^([\w-]+)=([\w-]+)$", "", w)).map(|c| format!("{}:{}", c[1].as_deref().unwrap(), c[2].as_deref().unwrap()));
                if !r.when.iter().any(|w| w.is_empty()) && when.is_none() {
                    continue;
                }
                if covers(p, FILL, "") {
                    continue;
                }
                let ms: Vec<&str> = modes.iter().copied().filter(|m| s_of(rv(m, token)) != s_of(rv(m, &r.token))).collect();
                if ms.is_empty() {
                    continue;
                }
                let why = format!("{}its fill is still the base's {st} color ({}), which the theme's {dial} color does not reach", when.as_ref().map(|w| format!("{}, ", w.replacen(':', " ", 1))).unwrap_or_default(), r.token);
                let mut steps = vec![];
                for m in ms {
                    let value = s_of(rv(m, token));
                    steps.push(step(&[("thing", Some(r.token.clone())), ("value", Some(value.clone())), ("on", some(p)), ("when", when.clone()), ("mode", some(m))]));
                    if media && !text_follows(m, Some(value.clone()), st == "error") {
                        steps.push(step(&[("thing", some("color")), ("value", Some(readable_on(m, value))), ("on", some(p)), ("when", when.clone()), ("mode", some(m))]));
                    }
                }
                found.push(Missed::new(3, p, why, "background", steps).when(when));
            }
        }
        let base_look = base.get("components").and_then(|c| c.get(p)).and_then(|x| x.as_object()).cloned().unwrap_or_default();
        for (key, look) in &base_look {
            if key != "base" && !jsr::test(r"^[\w-]+:[\w-]+$", "", key) {
                continue;
            }
            let Some(look) = look.as_object() else { continue };
            let when: Option<String> = if key == "base" { None } else { Some(key.clone()) };
            let covered = |thing: &str| (0..settings.len()).any(|i| {
                let x = settings[i];
                truthy(x, "on") && !truthy(x, "state") && when_of(x) == when && parts_at(i).iter().any(|q| q == p) && sf(x, "thing") == Some(thing)
            });
            let mut pointed: Vec<Obj> = vec![];
            let mut names: Vec<String> = vec![];
            for (prop, v) in look {
                let Some(v) = v.as_str() else { continue };
                let role = jsr::test(r"^--color-(on-)?(accent|info|success|warning|error)(-[\w-]+)?$", "", prop);
                let to = jsr::group(r"^var\(\s*(--[\w-]+)\s*\)$", "", jsr::trim(v), 1);
                let Some(to) = to.filter(|to| role && to != prop) else { continue };
                if !changed(prop) || covered(prop) {
                    continue;
                }
                let ms: Vec<&str> = modes.iter().copied().filter(|m| s_of(rv(m, &to)) != s_of(rv(m, prop))).collect();
                if ms.is_empty() {
                    continue;
                }
                names.push(format!("{prop} at {to}"));
                for m in ms {
                    pointed.push(step(&[("thing", Some(prop.clone())), ("value", Some(s_of(rv(m, prop)))), ("on", some(p)), ("when", when.clone()), ("mode", some(m))]));
                }
            }
            if !pointed.is_empty() {
                let why = format!("{}the base theme points {} there, so the theme's own color does not reach it", when.as_ref().map(|w| format!("{}, ", w.replacen(':', " ", 1))).unwrap_or_default(), names.join(" and "));
                found.push(Missed::new(8, p, why, "background", pointed).when(when.clone()));
            }
            let Some(named) = jsr::group(r"^variant:(accent|info|success|warning|error)$", "", when.as_deref().unwrap_or(""), 1) else { continue };
            let moved = if named == "accent" { accent } else { changed(&format!("--color-{named}")) };
            if !moved {
                continue;
            }
            for (prop, thing, side) in [("backgroundColor", "background-color", "background"), ("color", "color", "text")] {
                let Some(v) = look.get(prop).and_then(|v| v.as_str()) else { continue };
                if v.contains("var(") || covered(thing) {
                    continue;
                }
                if !modes.iter().all(|m| literal(v, m).is_some()) {
                    continue;
                }
                let core = ctx.c.part_reads(p, Some(side)).into_iter().find(|r| r.when.iter().any(|w| *w == format!("variant={named}"))).map(|r| r.token);
                let token = core.unwrap_or_else(|| if side == "text" { format!("--color-text-{named}") } else { format!("--color-{named}") });
                if found.iter().any(|x| x.part == p && x.steps.iter().any(|st| sf(st, "thing") == Some(thing) && when_of(st) == when)) {
                    continue;
                }
                let why = format!(
                    "{}, its {} is a color of the base theme's palette written out ({v}), which the theme's {named} color does not reach",
                    when.as_deref().unwrap_or("undefined").replacen(':', " ", 1),
                    if side == "text" { "text" } else { "fill" }
                );
                found.push(Missed::new(8, p, why, if side == "text" { "text" } else { "background" }, vec![step(&[("thing", some(thing)), ("value", Some(format!("var({token})"))), ("on", some(p)), ("when", when.clone())])]).when(when.clone()));
            }
        }
        if !accent {
            continue;
        }
        const ACCENTS: [&str; 3] = ["--color-accent", "--color-text-accent", "--color-icon-accent"];
        for (key, look) in &base_look {
            if key != "base" && !jsr::test(r"^[\w-]+:[\w-]+$", "", key) {
                continue;
            }
            let Some(look) = look.as_object() else { continue };
            for (prop, thing, token) in [("color", "color", "--color-text-accent"), ("backgroundColor", "background-color", "--color-accent"), ("borderColor", "border-color", "--color-accent")] {
                let Some(v) = look.get(prop).and_then(|v| v.as_str()) else { continue };
                let when: Option<String> = if key == "base" { None } else { Some(key.clone()) };
                let is_base_accent = modes.iter().all(|m| {
                    let Some(c) = literal(v, m) else { return false };
                    ACCENTS.iter().any(|a| {
                        let b = parse_color(&base.get(*m).and_then(|x| x.get(*a)).map(|x| js_str(Some(x))).unwrap_or_default());
                        b.map_or(false, |b| b == c)
                    })
                });
                let moves = modes.iter().any(|m| s_of(rv(m, token)) != bv(m, token));
                if !is_base_accent
                    || !moves
                    || (0..settings.len()).any(|i| {
                        let x = settings[i];
                        truthy(x, "on") && !truthy(x, "state") && when_of(x) == when && parts_at(i).iter().any(|q| q == p) && (sf(x, "thing") == Some(thing) || (thing == "border-color" && sf(x, "thing") == Some("border")))
                    })
                {
                    continue;
                }
                let why = format!(
                    "{}its {} is the base theme's own accent ({v}), written as a color, which the accent leaves as it is",
                    when.as_ref().map(|w| format!("{}, ", w.replacen(':', " ", 1))).unwrap_or_default(),
                    if thing == "color" { "text".to_string() } else { thing.replacen("-color", "", 1) }
                );
                let aspect = if thing == "color" { "text" } else if thing == "border-color" { "border" } else { "background" };
                found.push(Missed::new(8, p, why, aspect, vec![step(&[("thing", some(thing)), ("value", Some(format!("var({token})"))), ("on", some(p)), ("when", when.clone())])]).when(when));
            }
        }
        let status_re = r"-(info|success|warning|error)(-|$)";
        let status_reads: Vec<_> = reads.iter().filter(|r| jsr::test(status_re, "", &r.token) && !changed(&r.token) && r.when.iter().any(|w| w.is_empty() || jsr::test(r"^variant=[\w-]+$", "", w))).collect();
        let statuses: Vec<String> = if vibrancy_moved {
            uniq(status_reads.iter().map(|r| jsr::group(status_re, "", &r.token, 1).unwrap()))
                .into_iter()
                .filter(|st| !settings.iter().any(|x| sf(x, "source") == Some("dial") && sf(x, "thing") == Some(status(st).0)))
                .collect()
        } else {
            vec![]
        };
        let status_looks: Vec<String> = if status_reads.iter().any(|r| r.when.iter().any(|w| w.is_empty())) {
            vec![]
        } else {
            uniq(status_reads.iter().flat_map(|r| r.when.iter().filter(|w| jsr::test(r"^variant=[\w-]+$", "", w)).map(|w| w.replacen('=', ":", 1))))
        };
        if !statuses.is_empty() && !covers(p, FILL, "") {
            let why = format!("still the base's {} color{} ({}): not generated at the theme's vibrancy", statuses.join(", "), if statuses.len() > 1 { "s" } else { "" }, status_reads[0].token);
            let steps = statuses
                .iter()
                .map(|st| {
                    let (dial, token) = status(st);
                    let v = base.get("light").and_then(|l| l.get(token)).filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_else(|| "#1f2937".into());
                    step(&[("thing", some(dial)), ("value", Some(v))])
                })
                .collect();
            found.push(Missed::new(3, p, why, "background", steps).when(if status_looks.is_empty() { None } else { Some(status_looks.join(", ")) }));
        }
        let name = target(ctx, p).and_then(|t| t.get("component").and_then(|c| c.as_str()).map(String::from));
        let disables = name.map_or(false, |n| truthy_v(ctx.project.components().get(&n).and_then(|c| c.get("props")).and_then(|p| p.get("isDisabled"))));
        let dims = rec_field(ctx, p, "own").and_then(|o| o.get("opacity")).and_then(|o| o.get("values")).and_then(|v| v.as_array()).map_or(false, |vs| {
            vs.iter().any(|v| {
                let n = match v {
                    Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
                    other => number(&js_str(Some(other))),
                };
                n > 0.0 && n < 1.0
            })
        });
        let accent_variants = uniq(reads.iter().filter(|r| r.token == "--color-accent").flat_map(|r| r.when.iter()).filter(|w| !w.contains(':')).filter_map(|w| jsr::group(r"(?:^|\s)variant=(\S+)", "", w, 1)).filter(|v| !v.is_empty()));
        if disables && dims && !accent_variants.is_empty() && !covers(p, FILL, "disabled") {
            let why = format!("disabled, the {} variant is drawn as the accent at reduced opacity, a translucent block of the new accent", accent_variants.join(", "));
            let steps = accent_variants
                .iter()
                .flat_map(|v| {
                    let when = Some(format!("variant:{v}"));
                    vec![
                        step(&[("thing", some("background-color")), ("value", some("var(--color-neutral)")), ("on", some(p)), ("when", when.clone()), ("state", some("disabled"))]),
                        step(&[("thing", some("color")), ("value", some("var(--color-text-primary)")), ("on", some(p)), ("when", when), ("state", some("disabled"))]),
                    ]
                })
                .collect();
            found.push(Missed::new(1, p, why, "background", steps).state("disabled"));
        }
        let states: Vec<String> = target_states(ctx, p).into_iter().filter(|st| !common_states().contains(st)).collect();
        for st in states {
            let term = format!(r"(^|[\s,]){st}=\S+");
            let without = |w: &str| jsr::trim(&jsr::replace(r"\s+", "g", &jsr::replace(&term, "", w, " "), " ")).to_string();
            let in_state: Vec<_> = reads
                .iter()
                .filter(|r| !r.token.starts_with("--color-overlay-") && r.when.iter().any(|w| jsr::test(&term, "", w) && !w.contains(':') && !r.when.contains(&without(w))))
                .collect();
            let base_draws = ["backgroundColor", "background"].iter().any(|prop| base_component(base, ctx, p, prop, None, Some(&st)).is_some());
            if !in_state.is_empty() && !base_draws && !in_state.iter().any(|r| changed(&r.token)) && !covers(p, FILL, &st) {
                let why = format!("{st}, it keeps the base's fill ({}){}", in_state[0].token, dark_tint_words());
                found.push(Missed::new(2, p, why, "background", vec![step(&[("thing", some("background-color")), ("value", some("var(--color-accent-muted)")), ("on", some(p)), ("state", Some(st.clone()))])]).state(&st));
            }
        }
    }

    let square_corners = modes.iter().all(|m| parse_float(&rv(m, "--radius-element").cloned().unwrap_or_default()) == 0.0);
    let corners_dial = |x: &Obj| sf(x, "source") == Some("dial") && sf(x, "thing") == Some("corners") && !truthy(x, "on");
    let squares_pills = settings.iter().any(|x| corners_dial(x) && jsr::test(r"^(?:square|0px)$", "", &corners_plain(&js_str(x.get("value"))).unwrap_or_default()));
    let element_corners = changed("--radius-element")
        && modes.iter().any(|m| {
            let v = parse_float(&rv(m, "--radius-element").cloned().unwrap_or_default());
            v.is_finite() && v < 1000.0
        });
    let corners_below_pill = settings.iter().any(|x| corners_dial(x) && corners_plain(&js_str(x.get("value"))).as_deref() != Some("pill"));
    let base_rounds_badge = base.get("components").and_then(|c| c.get("badge")).and_then(|b| b.as_object()).map_or(false, |b| b.values().any(|r| r.as_object().map_or(false, |r| r.contains_key("borderRadius"))));
    let corner_things = r"^(border-radius|corners|--radius-[\w-]+)$";
    if corners {
        for p in pill_shapes(ctx).0.into_iter().filter(|x| {
            has(x)
                && !covers(x, corner_things, "")
                && (if x == "badge" { (square_corners && !squares_pills && !corners_below_pill) || (element_corners && !corners_below_pill && !base_rounds_badge) } else { square_corners && !squares_pills })
        }) {
            found.push(Missed::new(4, &p, "still a full pill: it reads --radius-full, which the corners leave as they are".into(), "corners", vec![step(&[("thing", some("border-radius")), ("value", some("var(--radius-element)")), ("on", Some(p.clone()))])]));
        }
    }
    const RADII: [&str; 2] = ["--radius-element", "--radius-container"];
    let changed_radius = RADII.iter().find(|t| changed(t)).copied();
    let kept_radius = RADII.iter().find(|t| !changed(t)).copied();
    if let (Some(cr), Some(kr)) = (changed_radius, kept_radius) {
        if !settings.iter().any(|x| sf(x, "thing") == Some(kr)) && modes.iter().any(|m| s_of(rv(m, kr)) != s_of(rv(m, cr))) {
            let kept: Vec<String> = ctx
                .c
                .map
                .keys()
                .filter(|p| has(p))
                .filter(|p| !covers(p, corner_things, "") && ctx.c.part_reads(p, Some("corners")).iter().any(|r| r.token == kr && r.when.iter().any(|w| w.is_empty() || !jsr::test(r":|aria-|selected|\[", "", w))))
                .cloned()
                .collect();
            let lead = ["popover", "dialog", "hover-card"].iter().find(|p| kept.iter().any(|k| k == *p)).map(|s| s.to_string());
            if !kept.is_empty() {
                let values: Vec<String> = modes.iter().map(|m| s_of(rv(m, cr))).collect();
                let why = format!(
                    "still the base's corners ({kr}), beside the theme's {cr}: {} parts read it ({}{})",
                    kept.len(),
                    kept.iter().take(4).cloned().collect::<Vec<_>>().join(", "),
                    if kept.len() > 4 { ", …" } else { "" }
                );
                let steps = if values.iter().all(|v| *v == values[0]) {
                    vec![step(&[("thing", some(kr)), ("value", Some(values[0].clone()))])]
                } else {
                    modes.iter().enumerate().map(|(k, m)| step(&[("thing", some(kr)), ("value", Some(values[k].clone())), ("mode", some(m))])).collect()
                };
                found.push(Missed::new(4, &lead.unwrap_or_else(|| kept[0].clone()), why, "corners", steps));
            }
        }
    }
    let square = corners && modes.iter().all(|m| jsr::test(r"^0(px|rem)?$", "", jsr::trim(&s_of(rv(m, "--radius-element")))));
    let offsets: Vec<String> = modes.iter().map(|m| rv(m, "--focus-outline-offset").cloned().unwrap_or_default()).collect();
    if (square || borders)
        && !changed("--focus-outline-offset")
        && !settings.iter().any(|x| sf(x, "thing") == Some("--focus-outline-offset"))
        && offsets.iter().all(|o| jsr::test(r"^\d*\.?\d+(px|rem)?$", "", jsr::trim(o)) && parse_float(o) > 0.0)
    {
        let why = format!("the focus ring is still drawn {} outside each part, beside the theme's {}", offsets[0], if square { "square corners" } else { "border" });
        found.push(Missed::new(7, "focus-ring", why, "ring", vec![step(&[("thing", some("--focus-outline-offset")), ("value", some("-2px"))])]));
    }
    if square || borders {
        for p in ctx.c.map.keys().filter(|p| has(p)).cloned().collect::<Vec<_>>() {
            if covers(&p, r"^(box-shadow|--shadow-[\w-]+)$", "") {
                continue;
            }
            let Some(read) = ctx.c.part_reads(&p, Some("shadow")).into_iter().find(|r| r.token.starts_with("--shadow-") && r.when.iter().any(|w| w.is_empty()) && !changed(&r.token)) else { continue };
            let hard: Vec<(&str, Option<String>, String)> = modes
                .iter()
                .map(|m| {
                    let was = rv(m, &read.token).cloned().unwrap_or_default();
                    (*m, census::blur_scaled(&was, 0.0), was)
                })
                .collect();
            if hard.iter().any(|h| h.1.as_deref().map_or(true, |v| v.is_empty() || v == h.2)) {
                continue;
            }
            let same = hard.iter().all(|h| h.1 == hard[0].1);
            let why = format!("still a soft shadow ({}) beside the theme's {}", read.token, if square { "square corners" } else { "border" });
            let steps = if same {
                vec![step(&[("thing", some("box-shadow")), ("value", hard[0].1.clone()), ("on", Some(p.clone()))])]
            } else {
                hard.iter().map(|h| step(&[("thing", some("box-shadow")), ("value", h.1.clone()), ("on", Some(p.clone())), ("mode", some(h.0))])).collect()
            };
            found.push(Missed::new(6, &p, why, "shadow", steps));
        }
    }
    if borders {
        for mut x in border_frames(ctx, data, "var(--border-width) solid var(--color-border)") {
            x.kind = 5;
            x.aspect = "border".into();
            found.push(x);
        }
    }
    for split in heights::control_height_splits(ctx, data, res_of(modes[0])) {
        let s_thing = js_str(split.setting.get("thing"));
        let s_value = js_str(split.setting.get("value"));
        let lead = if split.reaches.contains(&split.part) {
            format!("{} is", split.part)
        } else {
            format!("{s_thing} {s_value} on {} reaches {}, so {}", split.part, split.reaches.join(", "), if split.reaches.len() > 1 { "they are" } else { "it is" })
        };
        let why = format!(
            "{lead} {}, while the other controls are {}: buttons, inputs, selectors and input groups share one height at each size",
            sizes_text(&split.at.iter().map(|a| (a.0.clone(), a.1.clone())).collect::<Vec<_>>()),
            sizes_text(&split.at.iter().map(|a| (a.0.clone(), a.2.join(" or "))).collect::<Vec<_>>())
        );
        let l = &split.line;
        let mut st = Obj::new();
        st.insert("thing".into(), Value::String(js_str(l.get("thing"))));
        st.insert("value".into(), Value::String(js_str(l.get("value"))));
        st.insert("on".into(), Value::String(js_str(l.get("on"))));
        if truthy(l, "when") {
            st.insert("when".into(), l.get("when").cloned().unwrap());
        }
        if truthy(l, "only") {
            st.insert("only".into(), Value::Bool(true));
        }
        if truthy(l, "mode") {
            st.insert("mode".into(), l.get("mode").cloned().unwrap());
        }
        found.push(Missed::new(9, &split.part, why, "size", vec![st]));
    }

    let reached = role_reach(ctx, data, base);
    let mut i = found.len();
    while i > 0 {
        i -= 1;
        let x = &found[i];
        let steps: Vec<Obj> = x
            .steps
            .iter()
            .filter(|st| !reached.iter().any(|r| r.part == x.part && r.when == when_of(st) && kebab(&r.prop) == js_str(st.get("thing")) && st.get("on").map(|o| js_str(Some(o))).unwrap_or_else(|| x.part.clone()) == x.part))
            .cloned()
            .collect();
        if steps.is_empty() {
            found.remove(i);
        } else if steps.len() < x.steps.len() {
            found[i].steps = steps;
        }
    }

    let mut by_kind: IndexMap<i64, Vec<Missed>> = IndexMap::new();
    for x in &found {
        by_kind.entry(x.kind).or_default().push(x.clone());
    }
    let mut kinds: Vec<i64> = by_kind.keys().copied().collect();
    kinds.sort();
    let mut ordered = vec![];
    let mut round = 0;
    while ordered.len() < found.len() {
        for k in &kinds {
            if let Some(x) = by_kind.get(k).and_then(|l| l.get(round)) {
                ordered.push(x.clone());
            }
        }
        round += 1;
    }
    Ok(ordered)
}

fn truthy_v(v: Option<&Value>) -> bool {
    crate::commands::experimental::theme_editor::jsv::truthy(v)
}

/// `sizesText(bySize)`.
fn sizes_text(by_size: &[(String, String)]) -> String {
    let values = uniq(by_size.iter().map(|x| x.1.clone()));
    if values.len() == 1 && by_size.len() == 3 {
        format!("{} at every size", values[0])
    } else {
        by_size.iter().map(|(s, v)| format!("{v} at {s}")).collect::<Vec<_>>().join(", ")
    }
}

/// `borderFrames(ctx, data, value)`.
pub fn border_frames(ctx: &Ctx, data: &ThemeData, value: &str) -> Vec<Missed> {
    let settings: Vec<&Obj> = data.settings.iter().map(|s| &s.fields).collect();
    let covered = |p: &str| (0..settings.len()).any(|i| {
        let x = settings[i];
        truthy(x, "on") && !truthy(x, "state") && parts_of(ctx, x, Some(i)).iter().any(|q| q == p) && jsr::test(r"^(border(-width|-style|-color)?|--border-[\w-]+)$", "", &js_str(x.get("thing")))
    });
    let fills = |p: &str| ctx.c.part_reads(p, None).into_iter().filter(|r| r.token.starts_with("--color-") && !r.token.starts_with("--color-overlay-") && r.props.iter().any(|x| x.starts_with("background"))).collect::<Vec<_>>();
    let mut out = vec![];
    for p in census::borderless_surfaces(ctx).into_iter().filter(|x| has_target(ctx, x) && !covered(x)) {
        let f = fills(&p);
        let variants = uniq(f.iter().flat_map(|r| r.when.iter()).filter(|w| !jsr::test(r":|aria-|selected|\[", "", w)).filter_map(|w| jsr::group(r"(?:^|\s)variant=(\S+)", "", w, 1)).filter(|v| !v.is_empty()));
        let box_at_rest = f.iter().any(|r| r.when.iter().any(|w| w.is_empty() || !jsr::test(r":|aria-|selected|\[", "", w)));
        if !box_at_rest {
            continue;
        }
        let all = strs(rec_field(ctx, &p, "attrs").and_then(|a| a.get("variant")));
        let scoped = !variants.is_empty() && all.iter().any(|v| !variants.contains(v));
        let settable = variant_values(ctx, &p).get("variant").cloned().unwrap_or_default();
        if scoped && !variants.iter().all(|v| settable.contains(v)) {
            continue;
        }
        let why = if scoped {
            format!("still borderless: the border width reaches no border it does not draw (the {} variant{}; the others draw no box)", variants.join(", "), if variants.len() > 1 { "s" } else { "" })
        } else {
            "still borderless: the border width reaches no border it does not draw".to_string()
        };
        let whens: Vec<Option<String>> = if scoped { variants.iter().map(|v| Some(format!("variant:{v}"))).collect() } else { vec![None] };
        let steps = whens.into_iter().map(|when| step(&[("thing", some("border")), ("value", some(value)), ("on", Some(p.clone())), ("when", when)])).collect();
        let mut m = Missed::new(0, &p, why, "", steps);
        m.framed = true;
        out.push(m);
    }
    out
}

/// One entry of `missedParts`: part, state, when, why, line.
pub struct MissedPart {
    pub part: String,
    pub state: Option<String>,
    pub when: Option<String>,
    pub why: String,
    pub line: String,
}

/// `missedParts(ctx, slug, data, res, base, {count})`. Only the count (the
/// entries without their lines) is ported: the lines follow each step as
/// set does.
pub fn missed_parts(ctx: &Ctx, _slug: &str, data: &ThemeData, res: &Resolved, base: &Value, count: bool) -> R<Vec<MissedPart>> {
    if !count {
        return crate::commands::experimental::theme_editor::err::not_cloned("experimental theme editor: missedParts' lines");
    }
    Ok(missed_steps(ctx, data, res, base)?
        .into_iter()
        .map(|x| {
            let when = x.when.clone().or_else(|| x.steps.iter().find_map(|st| st.get("when").filter(|w| truthy_v(Some(w))).map(|w| js_str(Some(w)))));
            MissedPart { part: x.part, state: x.state, when, why: x.why, line: String::new() }
        })
        .collect())
}

/// `missedSummary(ctx, slug, data, res, prior)`: `{missed, missedParts,
/// missedOn, missedWhere, missedNew?}`, empty when nothing is missed.
pub fn missed_summary(ctx: &Ctx, slug: &str, data: &ThemeData, res: &Resolved, prior: Option<(&ThemeData, &Resolved)>) -> R<Map<String, Value>> {
    if data.settings.is_empty() {
        return Ok(Map::new());
    }
    let base = crate::commands::experimental::theme_editor::base::base_resolved(&ctx.project, data.like.as_deref())?;
    let read;
    let res = if !res.light.is_empty() {
        res
    } else {
        read = crate::commands::experimental::theme_editor::resolved::resolved_tokens(ctx, slug)?;
        &read
    };
    // (`.catch(() => [])`: a miss that cannot be read is none.)
    let list = match missed_parts(ctx, slug, data, res, &base, true) {
        Ok(l) => l,
        Err(e) if is_not_cloned(&e) => return Err(e),
        Err(_) => vec![],
    };
    let on = uniq(list.iter().map(|m| m.part.clone()));
    if list.is_empty() {
        return Ok(Map::new());
    }
    let where_ = uniq(list.iter().map(|m| format!("{}{} {}", m.part, m.when.as_ref().map(|w| format!(" {w}")).unwrap_or_default(), m.state.clone().unwrap_or_else(|| "at rest".into()))));
    let key = |m: &MissedPart| format!("{}|{}|{}", m.part, m.state.clone().unwrap_or_default(), m.why);
    let had: Option<Vec<String>> = match prior {
        Some((pd, pr)) if !pd.settings.is_empty() => Some(match missed_parts(ctx, slug, pd, pr, &base, true) {
            Ok(l) => l.iter().map(key).collect(),
            Err(e) if is_not_cloned(&e) => return Err(e),
            Err(_) => vec![],
        }),
        Some(_) => Some(vec![]),
        None => None,
    };
    let mut out = Map::new();
    out.insert("missed".into(), Value::from(list.len()));
    out.insert("missedParts".into(), Value::from(on.len()));
    out.insert("missedOn".into(), Value::Array(on.into_iter().map(Value::String).collect()));
    out.insert("missedWhere".into(), Value::Array(where_.into_iter().map(Value::String).collect()));
    if let Some(had) = had {
        out.insert("missedNew".into(), Value::from(list.iter().filter(|m| !had.contains(&key(m))).count()));
    }
    Ok(out)
}

fn is_not_cloned(e: &crate::commands::experimental::theme_editor::err::Fail) -> bool {
    matches!(e, crate::commands::experimental::theme_editor::err::Fail::NotCloned(_))
}

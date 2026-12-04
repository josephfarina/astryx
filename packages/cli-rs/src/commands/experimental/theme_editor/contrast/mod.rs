//! Port of the theme editor's contrast checks (`contrastProblems` and the
//! checks it gathers, `_settings.mjs`): what a theme draws too faint to
//! read, each with the `set` line that fixes it where one line does.

pub mod bar_fit;
pub mod border;
pub mod floating;
pub mod leaked;
pub mod placeholder;
pub mod scoped_fill;
pub mod scoped_text;
pub mod styles;
pub mod text;
pub mod track;
pub mod layer;

#[cfg(test)]
mod recording;

use super::compiler::Jv;
use super::context::Ctx;
use super::css_color::{hex, parse_color, ratio, Rgb};
use super::err::R;
use super::types::{Resolved, Setting, ThemeData};
use crate::json::Value;

/// `ThemeProblem`: one problem the theme has, with the command that fixes
/// it, or none when no one command does. `key` names the problem whatever
/// its ratio, so a change that only moves a ratio makes no new problem.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeProblem {
    pub key: String,
    pub text: String,
    pub fix: Option<String>,
    /// A note: it fails no check (the JS `note: true`).
    pub note: bool,
}

impl ThemeProblem {
    pub fn new(key: impl Into<String>, text: impl Into<String>, fix: Option<String>) -> Self {
        ThemeProblem { key: key.into(), text: text.into(), fix, note: false }
    }
    /// `plain(text)`: a problem with no fix, keyed by its text.
    pub fn plain(text: impl Into<String>) -> Self {
        let text = text.into();
        ThemeProblem { key: text.clone(), text, fix: None, note: false }
    }
}

/// `isCheckNote(x)`: what cannot be measured, or the base theme's own.
pub fn is_check_note(x: &ThemeProblem) -> bool {
    x.note || x.text.starts_with("not checked") || x.text.starts_with("the base theme's ")
}

/// `contrastProblems(ctx, data, res)`.
pub fn contrast_problems(ctx: &Ctx, data: &ThemeData, res: &Resolved) -> R<Vec<ThemeProblem>> {
    let base = super::base::base_resolved(&ctx.project, data.like.as_deref())?;
    contrast_problems_on(ctx, data, res, &base)
}

/// `contrastProblems` on the base theme it measures against, read.
pub fn contrast_problems_on(ctx: &Ctx, data: &ThemeData, res: &Resolved, base: &Value) -> R<Vec<ThemeProblem>> {
    let forget = || {
        PARTS.with(|m| m.borrow_mut().clear());
        REACHED.with(|m| m.borrow_mut().clear());
        VARIANTS.with(|m| m.borrow_mut().clear());
    };
    forget();
    let out = text::Check::new(ctx, data, res, base).problems();
    forget();
    out
}

/// The modes a theme has (`modesOf(data)`).
pub fn modes_of(data: &ThemeData) -> Vec<String> {
    super::palette::modes_of(&data.mode).into_iter().map(String::from).collect()
}

/// `res[m]`.
pub fn res_mode<'a>(res: &'a Resolved, m: &str) -> &'a indexmap::IndexMap<String, String> {
    if m == "dark" {
        &res.dark
    } else {
        &res.light
    }
}

/// `res[m][k]` as the JS reads it.
pub fn res_get(res: &Resolved, m: &str, k: &str) -> Jv {
    Jv::from_opt(res_mode(res, m).get(k).map(|s| s.as_str()))
}

/// `base[m][k]` as the JS reads it (the base theme is the JSON of
/// `baseResolved`).
pub fn base_get(base: &Value, m: &str, k: &str) -> Jv {
    match base.get(m).and_then(|x| x.get(k)) {
        None => Jv::Undef,
        Some(Value::Null) => Jv::Null,
        Some(v) => Jv::S(super::jsv::string(Some(v))),
    }
}

/// `plainOn(rgb)`: the plain black or white that stands out most.
pub fn plain_on(rgb: &Rgb) -> &'static str {
    if ratio(&[0.0, 0.0, 0.0], rgb) >= ratio(&[255.0, 255.0, 255.0], rgb) {
        "#000000"
    } else {
        "#ffffff"
    }
}

/// `nearestReading(from, grounds, need)`: a color moved toward black or
/// white just far enough to reach a contrast on each ground.
pub fn nearest_reading(from: &Rgb, grounds: &[Rgb], need: f64) -> String {
    let to = plain_on(&grounds[0]);
    let end = parse_color(to).unwrap();
    for i in 0..=100 {
        let c: Rgb = std::array::from_fn(|k| super::css_color::js_round(from[k] + ((end[k] - from[k]) * i as f64) / 100.0));
        if grounds.iter().all(|g| ratio(&c, g) >= need) {
            return hex(&c);
        }
    }
    to.to_string()
}

/// The contrast under which a border no longer differs from the page.
pub const HAIRLINE_SHOWS: f64 = 1.02;

/// `LOOKS_ALIKE`: the OKLab distance under which two fills read as one.
pub const LOOKS_ALIKE: f64 = 0.1;

/// A setting's field, when it is a string (`x.on`, `x.when`, ...).
pub fn f<'a>(x: &'a Setting, k: &str) -> Option<&'a str> {
    x.str(k)
}

/// `!!x[k]`.
pub fn has(x: &Setting, k: &str) -> bool {
    super::jsv::truthy(x.fields.get(k))
}

/// `String(x.value)`.
pub fn value_of(x: &Setting) -> String {
    super::jsv::string(x.fields.get("value"))
}

/// `[...data.settings].reverse()`.
pub fn latest(data: &ThemeData) -> impl Iterator<Item = &Setting> {
    data.settings.iter().rev()
}

/// `[...data.settings].reverse().sort((a, b) => Number(!!b.state) -
/// Number(!!a.state))`: the latest first, those for a state before the rest.
pub fn latest_state_first(data: &ThemeData) -> Vec<&Setting> {
    let mut v: Vec<&Setting> = data.settings.iter().rev().collect();
    v.sort_by_key(|x| if has(x, "state") { 0 } else { 1 });
    v
}

/// `describe(s)`: a setting in words.
pub fn describe(s: &Setting) -> String {
    super::compile::describe(&s.fields)
}

/// `ctx.project.target.get(t)?.states ?? []`.
pub fn states_of(ctx: &Ctx, part: &str) -> Vec<String> {
    ctx.project.target(part).map(|t| strs(&t["states"])).unwrap_or_default()
}

/// A JSON array of strings.
pub fn strs(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// `ctx.C.MAP[t]`.
pub fn rec<'a>(ctx: &'a Ctx, part: &str) -> Option<&'a Value> {
    ctx.c.map.get(part)
}

/// `ctx.C.MAP[t]?.contains ?? []`.
pub fn contains(ctx: &Ctx, part: &str) -> Vec<String> {
    rec(ctx, part).map(|r| strs(&r["contains"])).unwrap_or_default()
}

/// `(ctx.C.MAP[a]?.contains ?? []).includes(b)`.
pub fn holds(ctx: &Ctx, a: &str, b: &str) -> bool {
    rec(ctx, a).and_then(|r| r["contains"].as_array()).map(|c| c.iter().any(|x| x.as_str() == Some(b))).unwrap_or(false)
}

/// `!!ctx.C.MAP[t]?.[k]`.
pub fn rec_truthy(ctx: &Ctx, part: &str, k: &str) -> bool {
    super::jsv::truthy(rec(ctx, part).and_then(|r| r.get(k)))
}

/// `ctx.C.MAP[t]?.attrs?.[k] ?? []`.
pub fn attr_values(ctx: &Ctx, part: &str, k: &str) -> Vec<String> {
    rec(ctx, part).map(|r| strs(&r["attrs"][k])).unwrap_or_default()
}

/// A JS number as a template literal writes it.
pub fn num(n: f64) -> String {
    crate::json::js_number_to_string(n)
}

/// A value as one color in a mode, as the checks after the text pairs read
/// one: its half of a `light-dark()`, and each `var()` it is (a fallback
/// ignored) read with `lookup`, at most `rounds` times. `trim` trims each
/// value read, as the floating panels' check does.
pub fn deep_in_mode(v: &str, m: &str, rounds: usize, trim: bool, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut x = super::jsr::trim(v).to_string();
    for _ in 0..rounds {
        if let Some(g) = super::jsr::exec(r"^light-dark\((.*)\)$", "is", &x) {
            let halves = super::css_color::split_top(g[1].as_deref().unwrap_or(""), ',');
            if halves.len() == 2 {
                x = super::jsr::trim(&halves[if m == "light" { 0 } else { 1 }]).to_string();
            }
        }
        let Some(r) = super::jsr::group(r"^var\(\s*(--[\w-]+)\s*(?:,[^)]*)?\)$", "", &x, 1) else { break };
        x = lookup(&r).unwrap_or_default();
        if trim {
            x = super::jsr::trim(&x).to_string();
        }
    }
    x
}

/// `ratioWords(r)`: a ratio cut down to two places.
pub fn ratio_words(r: f64) -> String {
    crate::commands::theme_build::fmt::to_fixed(crate::commands::theme_build::palette::color::ratio_down(r), 2)
}

/// `modeFlag(m)`: ` --mode <m>` for a theme with both modes.
pub fn mode_flag(data: &ThemeData, m: &str) -> String {
    if modes_of(data).len() > 1 {
        format!(" --mode {m}")
    } else {
        String::new()
    }
}

/// `res[m][k]` as text, when the theme has it.
pub fn res_str(res: &Resolved, m: &str, k: &str) -> Option<String> {
    res_mode(res, m).get(k).cloned()
}

/// `base[m][k]` as text, when the base has it.
pub fn base_str(base: &Value, m: &str, k: &str) -> Option<String> {
    base_get(base, m, k).str().map(String::from)
}

/// `compositeOver(c, alpha, under)`.
pub fn over(c: &Rgb, a: f64, under: &Rgb) -> Rgb {
    super::css_color::composite_over(c, a, under)
}

/// The page color in a mode, black or white when it is none.
pub fn page_or_plain(v: &str, m: &str) -> Rgb {
    parse_color(v).unwrap_or(if m == "dark" { [0.0; 3] } else { [255.0; 3] })
}

// ---- the helpers of other modules the checks call ----

thread_local! {
    /// The parts each setting lands on, read once for one run of the
    /// checks (keyed by the setting, which the run holds unchanged).
    static PARTS: std::cell::RefCell<std::collections::HashMap<*const Setting, std::rc::Rc<Vec<String>>>> = Default::default();
}

/// `partsOf(ctx, s)`: within a run of the checks, read once a setting.
pub fn parts_of(ctx: &Ctx, s: &Setting) -> std::rc::Rc<Vec<String>> {
    let k = s as *const Setting;
    if let Some(p) = PARTS.with(|m| m.borrow().get(&k).cloned()) {
        return p;
    }
    let p = std::rc::Rc::new(super::compile::parts_of(ctx, s).unwrap_or_default());
    PARTS.with(|m| m.borrow_mut().insert(k, p.clone()));
    p
}

/// `baseComponent(base, ctx, target, prop, {when, state})`.
pub fn base_component(base: &Value, ctx: &Ctx, target: &str, prop: &str, when: Option<&str>, state: Option<&str>) -> Option<String> {
    super::compile::base_component(base, ctx, target, prop, when, state)
}

/// `colorOnWholeFill(ctx, data, x, target)`.
pub fn color_on_whole_fill(ctx: &Ctx, data: &ThemeData, x: &Setting, target: Option<&str>) -> bool {
    match target {
        Some(t) if !t.is_empty() => super::compile::color_on_whole_fill(ctx, data, &x.fields, t),
        _ => false,
    }
}

thread_local! {
    static REACHED: std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<Vec<String>>>> = Default::default();
}

/// `colorTokensReached(ctx.C, part, ctx.project, ctx.parts.pairs)`, read
/// once a part within a run of the checks.
pub fn color_tokens_reached(ctx: &Ctx, part: &str) -> std::rc::Rc<Vec<String>> {
    if let Some(r) = REACHED.with(|m| m.borrow().get(part).cloned()) {
        return r;
    }
    let r = std::rc::Rc::new(super::compile::color_tokens_reached(ctx, part));
    REACHED.with(|m| m.borrow_mut().insert(part.to_string(), r.clone()));
    r
}

/// `barRows(ctx.C.MAP, holder)`.
pub fn bar_rows(ctx: &Ctx, holder: &str) -> Vec<String> {
    super::compile::bar_rows(ctx, holder)
}

/// `drawnValue(ctx.C.MAP[part], prop)`.
pub fn drawn_value(ctx: &Ctx, part: &str, prop: &str) -> Option<String> {
    super::compile::drawn_value(ctx, part, prop)
}

/// `blockSides(get, family)`.
pub fn block_sides(get: &dyn Fn(&str) -> Option<String>, family: &str) -> [Option<String>; 2] {
    super::compile::block_sides(get, family)
}

/// `sizePx(v, vars)`.
pub fn size_px(v: &str, vars: &crate::json::Map<String, Value>) -> Option<f64> {
    super::compile::size_px(v, vars)
}

/// `autoMediaPart(ctx, part)`.
pub fn auto_media_part(ctx: &Ctx, part: &str) -> bool {
    super::media::auto_media_part(ctx, part)
}

/// `autoMediaSide(fill, tokens, {mode, error})`.
pub fn auto_media_side(fill: Option<&str>, tokens: &indexmap::IndexMap<String, String>, mode: &str, error: bool) -> String {
    super::media::auto_media_side(fill, tokens, mode, error).to_string()
}

/// `badgeLooks(style, base)`.
pub fn badge_looks(style: &str, base: Option<&Value>) -> indexmap::IndexMap<String, indexmap::IndexMap<String, String>> {
    super::compile::badge_looks(style, base)
}

/// `familyRamp(cwd, slug, data, base, family)`.
pub fn family_ramp(ctx: &Ctx, data: &ThemeData, base: &Value, family: &str) -> R<Option<Value>> {
    super::palette::family_ramp(&ctx.project.cwd, &data.name, data, base, family)
}

/// The grounds of LIFT_PARTS (`LIFT_GROUND_TOKENS`).
pub fn lift_ground_tokens() -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for (_, _, g) in crate::commands::theme_build::palette::mapping::lift_parts() {
        if !v.contains(&g) {
            v.push(g);
        }
    }
    v
}

/// `oklabDistance(a, b)`.
pub fn oklab_distance(a: &Rgb, b: &Rgb) -> f64 {
    let x = super::css_color::oklab_of(a);
    let y = super::css_color::oklab_of(b);
    crate::js::jsmath::hypot(&[x[0] - y[0], x[1] - y[1], x[2] - y[2]])
}

thread_local! {
    static VARIANTS: std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<indexmap::IndexMap<String, Vec<String>>>>> = Default::default();
}

/// `ctx.C.variantValues(target)`, read once a part within a run of the
/// checks.
pub fn variant_values(ctx: &Ctx, target: &str) -> std::rc::Rc<indexmap::IndexMap<String, Vec<String>>> {
    if let Some(r) = VARIANTS.with(|m| m.borrow().get(target).cloned()) {
        return r;
    }
    let r = std::rc::Rc::new(ctx.c.variant_values(&ctx.project, target));
    VARIANTS.with(|m| m.borrow_mut().insert(target.to_string(), r.clone()));
    r
}

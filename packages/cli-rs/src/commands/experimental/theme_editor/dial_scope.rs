//! The DIALS branch of `checkOne` (`_check.mjs`) for a dial given a part
//! (`--on`, with `--when`, `--state` or `--only`): the dials that move the
//! whole theme refuse the part, with the line without it; corners and
//! spacing on a part, and the font dial on a role, are checked as the
//! whole-theme dial is, their lines keeping the scope.

use super::check::Flags;
use super::context::Ctx;
use super::err::{not_cloned, refuse, Fail, R};
use super::jsr;
use super::tables::{self, P};
use super::types::ThemeData;
use crate::commands::experimental::theme::context::Extra;
use crate::discovery::package_manager::quote_command_argument as q;
use crate::json::{Map, Value};

const HOW: &str = "how";

fn how(thing: &str) -> String {
    format!("{P} {HOW} {thing}")
}

fn sv(s: &Map<String, Value>, k: &str) -> Option<String> {
    s.get(k).and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(String::from)
}

fn scope_of(s: &Map<String, Value>) -> super::edit::Scope {
    super::edit::Scope { on: sv(s, "on"), when: sv(s, "when"), state: sv(s, "state"), mode: sv(s, "mode"), only: super::compile::js::truthy(s, "only") }
}

/// `FONT_ROLES`: the roles the font dial takes as `--on`.
fn is_role(on: &str) -> bool {
    tables::data()["fontRoles"].as_array().map(|a| a.iter().any(|x| x.as_str() == Some(on))).unwrap_or(["body", "heading", "code"].contains(&on))
}

/// The DIALS branch for a dial whose setting names a part.
pub fn check_dial_on(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, v: &str, mut s: Map<String, Value>, flags: &Flags, unset: bool) -> R<Map<String, Value>> {
    s.insert("source".into(), Value::String("dial".into()));
    let on = sv(&s, "on").unwrap_or_default();
    let on_flag = format!(" --on {on}");
    let d = tables::dial(thing).expect("a dial");
    if ["surfaces", "buttons", "badges", "type"].contains(&thing) {
        let first = d.values.split('|').next().unwrap_or("").to_string();
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("{thing} moves every part it covers; drop --on. For one part, set CSS properties --on <part>."),
            Extra::run([format!("{P} set {slug} {thing} {}", q(if v.is_empty() { &first } else { v }))]),
        ));
    }
    if thing == "headings" {
        let w = jsr::trim(v).to_lowercase();
        let rung = |k: &str| tables::data()[k].get(w.as_str()).map(|x| super::jsv::string(Some(x)));
        let run = if let Some(fw) = rung("headingWeights") {
            vec![format!("{P} set {slug} headings {w}"), format!("{P} set {slug} font-weight {fw} --on heading --when level:1")]
        } else if let Some(tr) = rung("headingTracking") {
            vec![format!("{P} set {slug} headings {w}"), format!("{P} set {slug} letter-spacing {} --on heading --when level:1", q(&tr))]
        } else {
            vec![how("headings")]
        };
        return Err(refuse("ERR_THEME_BAD_VALUE", "headings applies to every heading; drop --on. For one heading level use font-weight or letter-spacing --on heading --when level:<1-6>.", Extra::run(run)));
    }
    if unset {
        return Ok(s);
    }
    let step = v == "more" || v == "less";
    if tables::palette_dials().iter().any(|p| *p == thing) {
        let token = crate::commands::theme_build::palette::mapping::palette_token(thing);
        let value = q(if v.is_empty() { "#7c3aed" } else { v });
        let mode = sv(&s, "mode").map(|m| format!(" --mode {m}")).unwrap_or_default();
        let mut run = vec![format!("{P} set {slug} {token} {value}{on_flag}{mode}")];
        if ctx.unchecked_now().is_none() {
            let works = |t: &str| -> R<bool> {
                let f = Flags { on: sv(&s, "on"), when: sv(&s, "when"), state: sv(&s, "state"), ..Default::default() };
                match super::check::check_setting(ctx, slug, data, t, Some(if v.is_empty() { "#7c3aed" } else { v }), &f, false) {
                    Ok(_) => Ok(true),
                    Err(Fail::A(_)) => Ok(false),
                    Err(e) => Err(e),
                }
            };
            let direct = format!("{P} set {slug} background-color {value}{on_flag}");
            if thing == "neutral" {
                run.insert(0, direct);
            } else if !works(&token)? && works("background-color")? {
                run = vec![direct];
            }
        }
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("{thing} generates the colors of the whole theme, light and dark from one color; drop --on. For an exact color on one part or in one mode, set {}the token itself.", if thing == "neutral" { "the part's background, or " } else { "" }),
            Extra::run(run),
        ));
    }
    if s.get("mode").map(|m| !m.is_null()).unwrap_or(false) {
        let mut sc = scope_of(&s);
        sc.mode = None;
        return Err(refuse("ERR_THEME_NO_MODE", &format!("{thing} is not a color, so it is the same in light and dark; drop --mode."), Extra::run([super::edit::set_line(slug, thing, v, &sc, false)])));
    }
    let sc = scope_of(&s);
    let dial_data = super::check::dial_data(ctx, data);
    match thing {
        "corners" => {
            super::part_refusals::refuse_invisible_corners(ctx, slug, &s, data)?;
            refuse_radio_corners(ctx, slug, &s, data)?;
            if step {
                let next = corners_step(ctx, slug, data, v, &mut s)?;
                s.insert("value".into(), Value::String(next));
                return Ok(s);
            }
            let r = super::check::check_one_in(slug, &dial_data, thing, Some(v), &sc)?;
            Ok(merged(s, r))
        }
        "spacing" => {
            if s.contains_key("state") && sv(&s, "state").is_some() {
                let mut sc2 = sc.clone();
                sc2.state = None;
                sc2.mode = None;
                return Err(refuse("ERR_THEME_NO_EFFECT", "spacing does not change in a state; drop --state.", Extra::run([super::edit::set_line(slug, "spacing", if v.is_empty() { "roomy" } else { v }, &sc2, false)])));
            }
            if ctx.unchecked_now().is_none() {
                let reads = |t: &str| ctx.c.own(t).map(|own| own.values().any(|p| p.get("tokens").and_then(|x| x.as_object()).map(|m| m.keys().any(|k| jsr::test(r"^--(spacing-|size-element-)", "", k))).unwrap_or(false))).unwrap_or(false);
                let spaced: Vec<String> = super::compile::parts::parts_of(ctx, &s, None)
                    .into_iter()
                    .filter(|t| reads(t) || ctx.c.map.get(t.as_str()).map(|m| super::compile::js::strs(Some(&m["contains"])).iter().any(|x| reads(x))).unwrap_or(false))
                    .collect();
                if spaced.is_empty() {
                    return Err(refuse(
                        "ERR_THEME_NO_EFFECT",
                        &format!("{on} reads no spacing or control size, so spacing changes nothing you see there. For space around it, set margin or padding on it."),
                        Extra::run([format!("{P} set {slug} padding 8px{on_flag}")]),
                    ));
                }
            }
            if step {
                let rungs = scale("spacing");
                let next = ladder(ctx, slug, data, thing, v, &s, &rungs, "medium", &|k| past_spacing(ctx, slug, v, &s, k))?;
                s.insert("value".into(), Value::String(next));
                return Ok(s);
            }
            let r = super::check::check_one_in(slug, &dial_data, thing, Some(v), &sc)?;
            Ok(merged(s, r))
        }
        "text-size" => {
            let w = jsr::trim(v).to_lowercase();
            let rung = tables::data()["textSize"].as_array().and_then(|a| a.iter().find(|x| x[0].as_str() == Some(w.as_str())).and_then(|x| x[1].as_f64()));
            let px = rung.or_else(|| jsr::test(r"^\d+(\.\d+)?(px)?$", "", &w).then(|| super::catalog::js_number(&jsr::replace("px$", "", &w, ""))));
            let run = match px.filter(|p| *p > 0.0) {
                Some(p) => vec![super::edit::set_line(slug, "font-size", &format!("{}px", crate::json::js_number_to_string(p)), &sc, false)],
                None => vec![how("font-size")],
            };
            Err(refuse("ERR_THEME_BAD_VALUE", "text-size applies to the whole theme; for one part use font-size.", Extra::run(run)))
        }
        "vibrancy" => Err(refuse("ERR_THEME_BAD_VALUE", "vibrancy applies to every generated color of the theme; drop --on.", Extra::run([format!("{P} set {slug} vibrancy {}", q(v))]))),
        "font" => {
            if sc.when.is_some() || sc.state.is_some() {
                return Err(refuse(
                    "ERR_INVALID_ARGUMENT",
                    "font sets a role (body, heading, code) for the whole theme; it takes no --when or --state. For one part use font-family.",
                    Extra::run([format!(
                        "{P} set {slug} font-family {} --on heading{}{}",
                        q(v),
                        sc.when.as_ref().map(|w| format!(" --when {w}")).unwrap_or_default(),
                        sc.state.as_ref().map(|w| format!(" --state {w}")).unwrap_or_default()
                    )]),
                ));
            }
            if !is_role(&on) {
                return Err(font_on_part(slug, v, &on));
            }
            let r = super::check::check_one_in(slug, &dial_data, thing, Some(v), &sc)?;
            let _ = flags;
            Ok(merged(s, r))
        }
        "base" => {
            if tables::like().iter().any(|l| l == v) && !super::project::base_installed(&ctx.project.cwd, v) {
                let mut steps = super::new::on_built_in_steps_pub(&ctx.project.cwd, v, &format!("{P} set {slug} base {v}"));
                if data.like.is_none() {
                    steps.push(crate::cli::command::Suggestion { name: format!("{P} set {slug} base none"), reason: Some("build on no theme".into()) });
                }
                return Err(Fail::A(super::err::AErr::with(
                    &format!(
                        "The {v} theme is not installed, so {slug} cannot build on it. Install @astryxdesign/theme-{v}, then set the base again{}. Nothing was changed.",
                        match &data.like {
                            Some(l) => format!("; {slug} stays on {l} until then"),
                            None => ", or build on no theme".to_string(),
                        }
                    ),
                    steps,
                    "ERR_UNKNOWN_THEME",
                )));
            }
            Err(refuse("ERR_THEME_BAD_VALUE", "base applies to the whole theme; drop --on.", Extra::run([format!("{P} set {slug} base {}", q(v))])))
        }
        "mode" => Err(refuse("ERR_THEME_BAD_VALUE", "mode applies to the whole theme; drop --on.", Extra::run([format!("{P} set {slug} mode {}", q(v))]))),
        _ => not_cloned(&format!("experimental theme editor: the checks of {thing} with a scope")),
    }
}

/// The scoped setting with the value the dial's own checks read (and the
/// note they give).
fn merged(mut s: Map<String, Value>, r: Map<String, Value>) -> Map<String, Value> {
    for k in ["value", "note"] {
        if let Some(x) = r.get(k) {
            s.insert(k.into(), x.clone());
        }
    }
    s
}

/// The font dial on a part that is no role: a shorthand goes to its
/// longhands, a family to font-family on the part.
fn font_on_part(slug: &str, v: &str, on: &str) -> Fail {
    let parts = super::css::font_shorthand_parts(v);
    let family = parts.is_none() && super::css::match_value("font-family", v).is_some();
    let example = format!("{P} set {slug} font-family {} --on {on}", q(&super::typed_value::example_of("font", "font-family")));
    let runs: Vec<String> = match &parts {
        Some(p) if p.contains_key("system") || p.contains_key("repeat") => vec![example],
        Some(p) => p.iter().map(|(k, x)| format!("{P} set {slug} {k} {} --on {on}", q(x))).collect(),
        None if family => vec![format!("{P} set {slug} font-family {} --on {on}", q(&super::font::font_stack(v).unwrap_or_else(|| v.to_string())))],
        None => vec![example],
    };
    let message = match &parts {
        Some(p) if p.contains_key("repeat") => {
            let part = p.get("part");
            let rep = p.get("repeat").cloned().unwrap_or_default();
            if part.map(|x| x.contains(',')).unwrap_or(false) {
                format!("font --on takes body, heading, or code, and \"{v}\" gives {rep} more times than the parts that take it ({}), which no CSS font value does. For one part's font use font-family with a family, and set each other part of the font once.", part.unwrap())
            } else {
                format!("font --on takes body, heading, or code, and \"{v}\" gives {} twice ({rep} is the second), which no CSS font value does. For one part's font use font-family with a family, and set each other part of the font once.", part.cloned().unwrap_or_else(|| "one part of the font".into()))
            }
        }
        Some(p) if p.contains_key("system") => format!("font --on takes body, heading, or code, and \"{v}\" is a system font keyword of the CSS font shorthand, which sets every part of the font at once. For one part's font use font-family with a family."),
        Some(_) => "font --on takes body, heading, or code. For one part's font use font-family, and the other parts of the font shorthand one by one.".to_string(),
        None => "font --on takes body, heading, or code. For one part's font use font-family.".to_string(),
    };
    refuse("ERR_THEME_BAD_VALUE", &message, Extra::run(runs))
}

/// `refuseRadioCorners(ctx, slug, s, data)`: the corners dial on parts that
/// are all a radio's circle changes nothing; a border-radius on it does.
fn refuse_radio_corners(ctx: &Ctx, slug: &str, s: &Map<String, Value>, data: &ThemeData) -> R<()> {
    if ctx.unchecked_now().is_some() {
        return Ok(());
    }
    let parts = super::compile::parts::parts_of(ctx, s, None);
    if parts.is_empty() || !parts.iter().all(|t| super::compile::sizes::radio_circle(ctx, t)) {
        return Ok(());
    }
    let on = sv(s, "on").unwrap_or_default();
    let value = super::jsv::string(s.get("value"));
    let px = corner_px_of(&value);
    let saved = data.settings.iter().find(|x| x.str("thing") == Some("border-radius") && x.str("on") == Some(on.as_str()) && !super::compile::js::truthy(&x.fields, "when") && !super::compile::js::truthy(&x.fields, "state") && !super::compile::js::truthy(&x.fields, "mode"));
    let step = if px.is_finite() { None } else { Some(value.clone()) };
    let round = match &step {
        Some(st) => st == "more",
        None => px >= 9999.0,
    };
    let own: Option<String> = if round {
        saved.map(|_| format!("{P} undo {slug} border-radius --on {on}"))
    } else if step.is_some() {
        None
    } else {
        Some(super::edit::set_line(slug, "border-radius", &if px == 0.0 { "0".to_string() } else { format!("{}px", crate::json::js_number_to_string(px)) }, &scope_of(s), false))
    };
    let tail = if round {
        match saved {
            Some(x) => format!(" {slug} sets border-radius {} on it; undoing that gives the circle back: {}.", super::jsv::string(x.fields.get("value")), own.clone().unwrap_or_default().replacen(&format!("{P} "), "", 1)),
            None => " It is fully round already.".to_string(),
        }
    } else {
        own.as_ref().map(|o| format!(" A border-radius on it sets its shape: {}.", o.replacen(&format!("{P} "), "", 1))).unwrap_or_default()
    };
    Err(refuse(
        "ERR_THEME_NO_EFFECT",
        &format!("{on} is a radio's circle (border-radius 50%), not a corner, so the corners dial leaves it and changes nothing you see.{tail}"),
        Extra::run([own.unwrap_or_else(|| how(&on))]),
    ))
}

fn scale(key: &str) -> Vec<(String, f64)> {
    tables::data()[key].as_array().map(|a| a.iter().map(|r| (r[0].as_str().unwrap_or("").to_string(), r[1].as_f64().unwrap_or(f64::NAN))).collect()).unwrap_or_default()
}

fn base_of(ctx: &Ctx) -> Value {
    ctx.run.borrow().base.clone().unwrap_or_else(|| serde_json::json!({"light": {}, "dark": {}}))
}

fn light_of(base: &Value, k: &str) -> Option<String> {
    base.get("light").and_then(|l| l.get(k)).filter(|x| !x.is_null()).map(|x| super::jsv::string(Some(x)))
}

/// `ladder(L, def, past)` of `checkOne` for a dial on a part: the rung one
/// step that way from what the part shows, refused at the end.
#[allow(clippy::too_many_arguments)]
fn ladder(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, v: &str, s: &Map<String, Value>, l: &[(String, f64)], def: &str, past: &dyn Fn(f64) -> Option<String>) -> R<String> {
    let _ = ctx;
    let on = sv(s, "on").unwrap_or_default();
    let (when, state) = (sv(s, "when").unwrap_or_default(), sv(s, "state").unwrap_or_default());
    let only = super::compile::js::truthy(s, "only");
    let field = |x: &super::types::Setting, k: &str| x.str(k).unwrap_or("").to_string();
    let latest = |o: &str| -> Option<&super::types::Setting> {
        data.settings.iter().rev().find(|x| {
            x.str("thing") == Some(thing)
                && field(x, "on") == o
                && field(x, "when") == if o.is_empty() { String::new() } else { when.clone() }
                && field(x, "state") == if o.is_empty() { String::new() } else { state.clone() }
                && super::compile::js::truthy(&x.fields, "only") == (o == on && only)
        })
    };
    let fam = super::compile::js::family_of(&on);
    let plain_on = |o: &str| -> Option<&super::types::Setting> {
        data.settings.iter().rev().find(|x| x.str("thing") == Some(thing) && field(x, "on") == o && field(x, "when").is_empty() && field(x, "state").is_empty() && !super::compile::js::truthy(&x.fields, "only") == !(o == on && only))
    };
    let mine = latest(&on).or_else(|| if !when.is_empty() || !state.is_empty() { plain_on(&on) } else { None });
    let group = match &fam {
        Some(f) if *f != on => latest(f).or_else(|| if !when.is_empty() || !state.is_empty() { plain_on(f) } else { None }),
        _ => None,
    };
    let pos = |x: &super::types::Setting| data.settings.iter().position(|y| std::ptr::eq(y, x));
    let shown = match (mine, group) {
        (Some(m), Some(g)) => Some(if pos(g) > pos(m) { g } else { m }),
        (m, g) => m.or(g),
    };
    let readable = |x: &str| l.iter().any(|(n, _)| n == x) || super::check::length_px(x).is_some() || jsr::test(r"^\d*\.?\d+$", "", x);
    let own_whole = latest("").and_then(|x| x.fields.get("value")).map(|x| super::jsv::string(Some(x)));
    let cur = [shown.and_then(|x| x.fields.get("value")).map(|x| super::jsv::string(Some(x))), own_whole, Some(def.to_string())].into_iter().flatten().find(|x| readable(x)).unwrap_or_else(|| def.to_string());
    let at = l.iter().position(|(n, _)| *n == cur);
    let more = v == "more";
    if let Some(at) = at {
        let stepped = at as i64 + if more { 1 } else { -1 };
        if stepped >= 0 && (stepped as usize) < l.len() {
            return Ok(l[stepped as usize].0.clone());
        }
        let beyond = past(l[at].1);
        let mut run = vec![super::edit::set_line(slug, thing, if more { "less" } else { "more" }, &scope_of(s), false)];
        if let Some(b) = &beyond {
            run.push(b.clone());
        }
        return Err(refuse(
            "ERR_THEME_NO_EFFECT",
            &format!(
                "{thing} is already at its {} step, {}{}, so \"{v}\" has nowhere to go.{}",
                if more { "largest" } else { "smallest" },
                l[at].0,
                if on.is_empty() { String::new() } else { format!(" on {on}") },
                if beyond.is_some() { " An exact size goes past the rungs." } else { "" }
            ),
            Extra::run(run),
        ));
    }
    let px = super::check::length_px(&cur).or_else(|| jsr::test(r"^\d*\.?\d+$", "", &cur).then(|| super::catalog::js_number(&cur))).unwrap_or(f64::NAN);
    if px.is_nan() {
        return Ok(l[0].0.clone());
    }
    let next = if more { l.iter().find(|(_, n)| *n > px + 0.01) } else { l.iter().rev().find(|(_, n)| *n < px - 0.01) };
    match next {
        Some(n) => Ok(n.0.clone()),
        None => not_cloned(&format!("experimental theme editor: a step of {thing} past its last rung from a size")),
    }
}

/// `pastSpacing(rung)`: past spacing's last rung on a part, the control
/// height the part reads, one step past the rung's scale.
fn past_spacing(ctx: &Ctx, slug: &str, v: &str, s: &Map<String, Value>, k: f64) -> Option<String> {
    let on = sv(s, "on")?;
    let groups = super::compile::parts::groups_of(ctx);
    let parts = groups.get(&on).cloned().unwrap_or_else(|| vec![on.clone()]);
    let token = parts.iter().flat_map(|p| ctx.c.part_reads(p, Some("size"))).map(|r| r.token).find(|t| t.starts_with("--size-element-"))?;
    let base = base_of(ctx);
    let tokens = super::parts::token_defaults(&ctx.project);
    let px = super::check::length_px(&light_of(&base, &token).unwrap_or_default()).or_else(|| super::check::length_px(&tokens.get(&token).map(|x| super::jsv::string(Some(x))).unwrap_or_default()))?;
    let n = (px * k * if v == "more" { 1.15 } else { 0.87 }).round();
    Some(super::edit::set_line(slug, &token, &format!("{}px", crate::json::js_number_to_string(n)), &scope_of(s), false))
}

/// `tokenPx(base, token)`.
fn token_px(base: &Value, token: &str) -> Option<f64> {
    let mut v = light_of(base, token).unwrap_or_default();
    for _ in 0..5 {
        let Some(r) = jsr::group(r"^\s*var\((--[\w-]+)\)\s*$", "", &v, 1) else { break };
        v = light_of(base, &r).unwrap_or_default();
    }
    super::check::length_px(&v)
}

/// `basePartRadiusPx(ctx, base, part, when)`.
fn base_part_radius_px(ctx: &Ctx, base: &Value, part: &str, when: Option<&str>) -> Option<f64> {
    let cb = ctx.run.borrow().base.clone()?;
    let own = super::compile::reads::base_component(&cb, ctx, part, "borderRadius", when, None)?;
    if let Some(t) = jsr::group(r"var\(\s*(--radius-[\w-]+)", "", &own, 1) {
        return token_px(base, &t);
    }
    super::check::length_px(&own).map(|p| p.min(9999.0))
}

/// A corners step on a part: the next rung the part shows bigger or
/// smaller, measured as the build writes it for the radius token it reads.
fn corners_step(ctx: &Ctx, slug: &str, data: &ThemeData, v: &str, s: &mut Map<String, Value>) -> R<String> {
    use super::compile::sizes::{radius_at, radius_token_of};
    let corner_px = corner_px_of;
    let base = base_of(ctx);
    let on = sv(s, "on").unwrap_or_default();
    let (when, state) = (sv(s, "when").unwrap_or_default(), sv(s, "state").unwrap_or_default());
    let parts0 = super::compile::parts::parts_of(ctx, s, None);
    let part = parts0.first().cloned().unwrap_or_else(|| on.clone());
    let token = radius_token_of(ctx, &part, sv(s, "when").as_deref());
    let fam = super::compile::js::family_of(&on);
    let field = |x: &super::types::Setting, k: &str| x.str(k).unwrap_or("").to_string();
    let reaches = |i: usize, x: &super::types::Setting| {
        x.str("thing") == Some("corners")
            && super::compile::js::truthy(&x.fields, "on")
            && (field(x, "on") == on
                || fam.as_ref().map(|f| *f != on && field(x, "on") == *f && !super::compile::js::truthy(&x.fields, "only")).unwrap_or(false)
                || (!super::compile::js::truthy(&x.fields, "only") && super::compile::parts::parts_of(ctx, &x.fields, Some(i)).contains(&part)))
    };
    let on_part = data
        .settings
        .iter()
        .enumerate()
        .rev()
        .find(|(i, x)| reaches(*i, x) && field(x, "when") == when && field(x, "state") == state)
        .or_else(|| if !when.is_empty() || !state.is_empty() { data.settings.iter().enumerate().rev().find(|(i, x)| reaches(*i, x) && field(x, "when").is_empty() && field(x, "state").is_empty()) } else { None })
        .map(|(_, x)| x.clone());
    if let Some(op) = &on_part {
        if field(op, "on") == on && super::compile::js::truthy(&op.fields, "only") && !super::compile::js::truthy(s, "only") {
            s.insert("only".into(), Value::Bool(true));
        }
    }
    let val = |x: &super::types::Setting| super::jsv::string(x.fields.get("value"));
    let whole = data.settings.iter().rev().find(|x| x.str("thing") == Some("corners") && !super::compile::js::truthy(&x.fields, "on") && !corner_px(&val(x)).is_nan());
    let corners = super::compile::js::corners();
    let is_rung = |x: &str| corners.iter().any(|(n, _)| n == x);
    let exact = data.settings.iter().enumerate().rev().find(|(i, x)| x.str("source") == Some("property") && x.str("thing") == Some("border-radius") && super::compile::js::truthy(&x.fields, "on") && super::compile::parts::parts_of(ctx, &x.fields, Some(*i)).contains(&part) && field(x, "when") == when && field(x, "state") == state);
    let exact_px = exact.and_then(|(_, x)| super::check::length_px(&val(x)));
    let shown = if let Some(p) = exact_px {
        p
    } else if let Some(op) = on_part.as_ref().filter(|op| !corner_px(&val(op)).is_nan()) {
        if is_rung(&val(op)) || corner_px(&val(op)) >= 1000.0 { radius_at(&base, &val(op), &token) } else { corner_px(&val(op)) }
    } else if let Some(w) = whole {
        radius_at(&base, &val(w), &token)
    } else {
        base_part_radius_px(ctx, &base, &part, sv(s, "when").as_deref()).or_else(|| token_px(&base, &token)).unwrap_or_else(|| radius_at(&base, "medium", &token))
    };
    let round_px = corners.iter().find(|(n, _)| n == "round").map(|x| x.1).unwrap_or(16.0);
    let round_to_pill = format!("{}px", crate::json::js_number_to_string(round_px * 1.5));
    let ladder: Vec<String> = corners.iter().flat_map(|(n, _)| if n == "pill" { vec![round_to_pill.clone(), n.clone()] } else { vec![n.clone()] }).collect();
    let rungs: Vec<(String, f64)> = ladder.iter().map(|n| (n.clone(), if !is_rung(n) { corner_px(n) } else { radius_at(&base, n, &token) })).collect();
    let more = v == "more";
    let next = if more { rungs.iter().find(|(_, n)| *n > shown + 0.01) } else { rungs.iter().rev().find(|(_, n)| *n < shown - 0.01) };
    if next.is_none() && !shown.is_nan() {
        return Err(refuse(
            "ERR_THEME_NO_EFFECT",
            &format!("corners is already at the {} rung on {on}, so {v} has nowhere to go.", if more { "roundest" } else { "squarest" }),
            Extra::run([super::edit::set_line(slug, "corners", if more { "less" } else { "more" }, &scope_of(s), false)]),
        ));
    }
    Ok(next.map(|n| n.0.clone()).unwrap_or_else(|| "medium".into()))
}

/// `cornerPxOf(v)`: a rung's px, or the length in px, else NaN.
fn corner_px_of(v: &str) -> f64 {
    super::compile::js::corners().iter().find(|(n, _)| n == v).map(|x| x.1).or_else(|| super::check::length_px(v)).unwrap_or(f64::NAN)
}

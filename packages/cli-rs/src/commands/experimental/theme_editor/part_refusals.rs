//! The refusals of a part property that would never show where it is set
//! (`_check.mjs`): a text color under Core's media surface
//! (`mediaTextRefusal`), a property a line inside the part draws
//! (`lineRefusal`), an outline the part never draws (`noOutlineRefusal`), a
//! border color where the theme sets the border to none
//! (`borderNoneRefusal`), corners no edge shows (`refuseInvisibleCorners`),
//! and `--mode` on what is not a plain color; with `inheritedReach`,
//! `drawsLine` and `C.showsCorners`.

use super::check_part::{set_line, with, NO_EFFECT, NO_MODE};
use super::compile::js::{js_str, strs, tf, truthy, uniq, Obj};
use super::compile::parts::{box_frame_of, corner_parts, gives_edge, has_target, is_row_frame, own_of, parts_of, rec, rec_field, row_frame_of, target_keys};
use super::context::Ctx;
use super::css::{match_value, sides_of, BOX_SIDES};
use super::css_color::{is_color_value, split_top};
use super::err::{refuse, Extra, Fail, R};
use super::jsr;
use super::parts::INHERITED_TEXT;
use super::prop_problem::is_color_prop;
use super::tables::{self, HOW, P};
use super::types::ThemeData;
use crate::discovery::package_manager::quote_command_argument as q;
use crate::json::Value;
use indexmap::IndexMap;

fn parts(ctx: &Ctx, s: &Obj) -> Vec<String> {
    parts_of(ctx, s, None)
}

fn settings(data: &ThemeData) -> Vec<Obj> {
    data.settings.iter().map(|x| x.fields.clone()).collect()
}

/// `C.showsCorners(target)`: whether a part shows its corners.
pub fn shows_corners(ctx: &Ctx, target: &str) -> bool {
    let Some(own) = own_of(ctx, target) else { return true };
    let corners = tables::groups().get("corners").cloned().unwrap_or_default();
    for (p, v) in own {
        if corners.contains(p) || p == "box-shadow" {
            return true;
        }
        let values = strs(v.get("values"));
        if jsr::test(r"^border(-(top|right|bottom|left|block|inline))?(-width)?$", "", p) && values.iter().any(|x| !jsr::test("^(0|0px|none)$", "", x)) {
            return true;
        }
        if p == "background-color" || p == "background" || p == "background-image" {
            let always = v.get("tokens").and_then(|t| t.as_object()).map(|t| t.iter().any(|(tok, conds)| tok != "--color-background-body" && strs(Some(conds)).iter().any(|c| c == "always"))).unwrap_or(false);
            let raw = values.iter().any(|x| !jsr::test(r"var\(|transparent|inherit|none", "", x));
            if always || raw {
                return true;
            }
        }
    }
    false
}

/// `drawsLine(C, parts, prop, state, when)`: whether Core draws the line a
/// property names on any of the parts.
pub fn draws_line(ctx: &Ctx, parts: &[String], prop: &str, state: Option<&str>, when: Option<&str>) -> bool {
    let keys: Vec<String> = if prop == "border" {
        let mut k = vec!["border-width".to_string()];
        k.extend(["top", "right", "bottom", "left"].iter().map(|x| format!("border-{x}-width")));
        k
    } else if prop.starts_with("border-") {
        vec![format!("{prop}-width"), "border-width".into()]
    } else {
        vec![format!("{prop}-width")]
    };
    let w = when.unwrap_or("");
    let mut sp = w.split(':');
    let wp = sp.next().unwrap_or("").to_string();
    let wv = sp.next().unwrap_or("").to_string();
    let zero = |v: &str| jsr::test(r"^\s*0(?:px|rem|em)?\s*$", "", v);
    let none = |v: &str| jsr::test(r"^\s*(?:none|hidden)\b", "i", v);
    parts.iter().any(|t| {
        let at = rec_field(ctx, t, "at").and_then(|a| a.as_object());
        keys.iter().any(|k| {
            let rules = at.and_then(|a| a.get(k)).and_then(|r| r.as_object());
            let styles = at.and_then(|a| a.get(&jsr::replace("-width$", "", k, "-style"))).and_then(|r| r.as_object());
            rules.map(|rules| {
                rules.iter().any(|(sel, wv0)| {
                    let wtext = js_str(Some(wv0));
                    let style = styles.and_then(|st| st.get(sel)).map(|x| js_str(Some(x))).unwrap_or_default();
                    if zero(&wtext) || none(&style) {
                        return false;
                    }
                    if match state {
                        Some(st) => !sel.contains(st),
                        None => sel.contains(':'),
                    } {
                        return false;
                    }
                    let pairs: Vec<&str> = sel.split(' ').next().unwrap_or("").split(',').collect();
                    !(!wp.is_empty() && pairs.iter().any(|pr| pr.starts_with(&format!("{wp}="))) && !pairs.contains(&format!("{wp}={wv}").as_str()))
                })
            })
            .unwrap_or(false)
        })
    })
}

/// `mediaTextRefusal(ctx, slug, s, v)`.
pub fn media_text_refusal(ctx: &Ctx, slug: &str, s: &Obj, v: &str) -> R<()> {
    if tf(s, "source") == Some("property") && tf(s, "thing") == Some("color") {
        return Ok(());
    }
    let all = parts(ctx, s);
    let held: Vec<&String> = all.iter().filter(|t| super::jsv::truthy(rec_field(ctx, t, "media")) && !own_of(ctx, t).and_then(|o| o.get("color")).map(|x| super::jsv::truthy(Some(x))).unwrap_or(false)).collect();
    if all.is_empty() || held.len() != all.len() {
        return Ok(());
    }
    let part = held[0].clone();
    let sides = strs(rec_field(ctx, &part, "mediaSides"));
    let fixed = !super::media::auto_media_part(ctx, &part) && sides.len() == 1;
    let on = tf(s, "on").map(String::from).unwrap_or_else(|| part.clone());
    Err(refuse(
        NO_EFFECT,
        &format!(
            "{part}'s text sits on Core's media surface inside it, which sets the text color from --color-on-dark where that surface is dark and --color-on-light where it is light, so a text color token on {part} never reaches it; {}.",
            if fixed { format!("set --color-on-{} on {part} instead (its surface is always {})", sides[0], sides[0]) } else { format!("set its color on {part} instead") }
        ),
        Extra::run([format!(
            "{P} set {slug} {} {} --on {on}{}{}{}",
            if fixed { format!("--color-on-{}", sides[0]) } else { "color".into() },
            q(v),
            tf(s, "when").map(|w| format!(" --when {w}")).unwrap_or_default(),
            if truthy(s, "mode") && !fixed { format!(" --mode {}", js_str(s.get("mode"))) } else { String::new() },
            if truthy(s, "only") { " --only" } else { "" }
        )]),
    ))
}

/// `lineRefusal(ctx, slug, s, prop, v)`.
pub fn line_refusal(ctx: &Ctx, slug: &str, s: &Obj, prop: &str, v: &str) -> R<()> {
    let all = parts(ctx, s);
    let lines = |t: &str| strs(rec_field(ctx, t, "line"));
    let mode = tf(s, "mode");
    if jsr::test(r"^border(?:-(?:top|right|bottom|left|block|inline)(?:-(?:start|end))?)?-(color|width)$", "", prop)
        && !all.is_empty()
        && all.iter().all(|t| !lines(t).is_empty() && !own_of(ctx, t).map(|o| o.keys().any(|k| jsr::test(r"^border(?:-[a-z-]+)?(?:-style)?$", "", k) && !jsr::test("radius|color|width", "", k))).unwrap_or(false))
    {
        let part = all[0].clone();
        let width = prop.ends_with("-width");
        let own = own_of(ctx, &part);
        let toks: Vec<String> = uniq(lines(&part).iter().flat_map(|lp| own.and_then(|o| o.get(lp)).and_then(|x| x.get("tokens")).and_then(|t| t.as_object()).map(|t| t.keys().cloned().collect::<Vec<_>>()).unwrap_or_default()))
            .into_iter()
            .filter(|t| if width { jsr::test(r"^--border-width\b", "", t) } else { jsr::test("^--color-", "", t) })
            .collect();
        let on = tf(s, "on").map(String::from).unwrap_or_else(|| part.clone());
        let run: Vec<String> = if toks.is_empty() {
            vec![format!("{HOW} {part}")]
        } else {
            toks.iter()
                .map(|tok| format!("{P} set {slug} {tok} {} --on {on}{}{}", q(v), tf(s, "when").map(|w| format!(" --when {w}")).unwrap_or_default(), match (mode, width) {
                    (Some(m), false) => format!(" --mode {m}"),
                    _ => String::new(),
                }))
                .collect()
        };
        return Err(refuse(
            NO_EFFECT,
            &format!(
                "{part} draws no border: its line is drawn by an element inside it, so {prop} on {part} has no border to {}{}.",
                if width { "widen" } else { "color" },
                if toks.is_empty() { String::new() } else { format!("; the line reads {} for its {}", toks.join(" and "), if width { "thickness" } else { "color" }) }
            ),
            Extra::run(run),
        ));
    }
    let drawn = |t: &str| lines(t).iter().any(|x| x == prop) || (prop == "background" && lines(t).iter().any(|x| x == "background-color"));
    if all.is_empty() || !all.iter().all(|t| drawn(t)) {
        return Ok(());
    }
    let part = all[0].clone();
    let key = if prop == "background" { "background-color" } else { prop };
    let asked = jsr::exec(r"^variant:([\w-]+)$", "", tf(s, "when").unwrap_or("")).and_then(|m| m[1].clone());
    let mut by_token: IndexMap<String, Vec<String>> = IndexMap::new();
    if let Some(toks) = own_of(ctx, &part).and_then(|o| o.get(key)).and_then(|x| x.get("tokens")).and_then(|t| t.as_object()) {
        for (token, conds) in toks {
            for cond in strs(Some(conds)) {
                let variant = jsr::exec(r"\bvariant=([\w-]+)", "", &cond).and_then(|m| m[1].clone()).unwrap_or_default();
                if let Some(a) = &asked {
                    if !variant.is_empty() && &variant != a {
                        continue;
                    }
                }
                by_token.entry(token.clone()).or_default().push(variant);
            }
        }
    }
    let is_color = jsr::test("color|^background", "", key);
    let on = tf(s, "on").map(String::from).unwrap_or_else(|| part.clone());
    let run: Vec<String> = if is_color {
        by_token
            .keys()
            .map(|tok| format!("{P} set {slug} {tok} {} --on {on}{}{}", q(v), if asked.is_some() { format!(" --when {}", js_str(s.get("when"))) } else { String::new() }, mode.map(|m| format!(" --mode {m}")).unwrap_or_default()))
            .collect()
    } else {
        vec![format!("{HOW} {part}")]
    };
    Err(refuse(
        NO_EFFECT,
        &format!(
            "{part}'s line is drawn by an element inside it, so {prop} on {part} paints under the line and never shows{}.",
            if by_token.is_empty() { String::new() } else { format!("; the line reads {} for it", by_token.keys().cloned().collect::<Vec<_>>().join(" and ")) }
        ),
        Extra::run(run),
    ))
}

/// `noOutlineRefusal(ctx, slug, data, s, prop, v)`.
pub fn no_outline_refusal(ctx: &Ctx, slug: &str, data: &ThemeData, s: &Obj, prop: &str, v: &str) -> R<()> {
    let all = parts(ctx, s);
    let state_now = tf(s, "state").map(String::from);
    let draws_none = |t: &str| {
        let at = rec_field(ctx, t, "at");
        let mut styles: Vec<String> = vec![];
        for k in ["outline", "outline-style"] {
            if let Some(o) = at.and_then(|a| a.get(k)).and_then(|x| x.as_object()) {
                styles.extend(o.values().map(|x| js_str(Some(x))));
            }
        }
        if styles.is_empty() {
            !jsr::test("^focus(-visible)?$", "", state_now.as_deref().unwrap_or("undefined"))
        } else {
            styles.iter().all(|x| jsr::test(r"^\s*none\b", "", x) || jsr::test(r"^\s*0(px)?\s*$", "", x))
        }
    };
    let saved = settings(data);
    let styled = |t: &str| saved.iter().any(|y| jsr::test("^outline(-style)?$", "", &js_str(y.get("thing"))) && !jsr::test(r"^\s*none\b", "", &js_str(y.get("value"))) && parts(ctx, y).iter().any(|p| p == t));
    if all.is_empty() || !all.iter().all(|t| draws_none(t) && !styled(t)) {
        return Ok(());
    }
    let part = all[0].clone();
    let state = state_now.clone().unwrap_or_else(|| "focus-within".into());
    let ring = rec_field(ctx, &part, "at").and_then(|a| a.get("box-shadow")).and_then(|x| x.as_object()).map(|o| o.iter().any(|(k, x)| jsr::test(&format!(r":{}(?![\w-])", jsr::escape(&state)), "", k) && !jsr::test(r"^\s*none\s*$", "", &js_str(Some(x))))).unwrap_or(false);
    let on = tf(s, "on").map(String::from).unwrap_or_else(|| part.clone());
    Err(refuse(
        NO_EFFECT,
        &format!(
            "{on} draws no outline (Core sets its outline to none{}), so {prop} never shows there.",
            if ring { format!("; it shows {} with a ring in its box-shadow", if state == "hover" { "hover" } else { "focus" }) } else { String::new() }
        ),
        Extra::run([if ring && prop == "outline-color" {
            format!("{P} set {slug} box-shadow {} --on {on} --state {state}{}", q(&format!("inset 0 0 0 2px {v}")), tf(s, "mode").map(|m| format!(" --mode {m}")).unwrap_or_default())
        } else {
            format!("{HOW} {on}")
        }]),
    ))
}

/// `BORDER_COLOR_PROP`.
pub const BORDER_COLOR_PROP: &str = r"^border(?:-(?:top|right|bottom|left|block|inline)(?:-(?:start|end))?)?-color$";

/// `borderSides(thing)`: the sides a border property names.
pub fn border_sides(thing: &str) -> Vec<String> {
    let Some(m) = jsr::exec(r"^border-(top|right|bottom|left|block|inline)(?:-(start|end))?", "", thing) else { return BOX_SIDES.iter().map(|x| x.to_string()).collect() };
    let a = m[1].clone().unwrap_or_default();
    let b = m[2].clone();
    let v = |x: &[&str]| x.iter().map(|y| y.to_string()).collect();
    match a.as_str() {
        "block" => match b.as_deref() {
            Some(e) => v(&[if e == "start" { "top" } else { "bottom" }]),
            None => v(&["top", "bottom"]),
        },
        "inline" => match b.as_deref() {
            Some(e) => v(&[if e == "start" { "left" } else { "right" }]),
            None => v(&["left", "right"]),
        },
        _ => vec![a],
    }
}

/// `borderSidesOff(ctx, data, s, part)`: the sides of a part's border the
/// theme turns off where a color is asked, each with the setting that
/// does it.
pub fn border_sides_off(ctx: &Ctx, data: &ThemeData, s: &Obj, part: &str) -> IndexMap<String, Obj> {
    let edge = r"^border(?:-(?:top|right|bottom|left|block|inline)(?:-(?:start|end))?)?(?:-(width|style))?$";
    let blank = |t: Option<&str>| jsr::test("^(?:none|hidden|0(?:px|rem|em)?)$", "i", t.unwrap_or(""));
    let mut width_off: IndexMap<String, Obj> = IndexMap::new();
    let mut style_off: IndexMap<String, Obj> = IndexMap::new();
    for x in settings(data) {
        let thing = js_str(x.get("thing"));
        let Some(m) = jsr::exec(edge, "", &thing) else { continue };
        if tf(&x, "source") != Some("property") {
            continue;
        }
        if truthy(&x, "when") && x.get("when") != s.get("when") {
            continue;
        }
        if truthy(&x, "state") && x.get("state") != s.get("state") {
            continue;
        }
        if !parts(ctx, &x).iter().any(|p| p == part) {
            continue;
        }
        let sides = border_sides(&thing);
        let value = js_str(x.get("value"));
        let tokens: Vec<String> = jsr::split(r"\s+", "", jsr::trim(&value)).into_iter().filter(|t| !t.is_empty()).collect();
        let kind = m[1].clone();
        let per_side = if kind.is_some() { sides_of(&thing, &value) } else { None };
        let token_at = |side: &str| -> Option<String> {
            match &per_side {
                None => tokens.first().cloned(),
                Some(ps) => ps.iter().find(|(p, _)| border_sides(p).first().map(|f| f == side).unwrap_or(false)).map(|(_, v)| v.clone()),
            }
        };
        for side in sides {
            match kind.as_deref() {
                Some(k) => {
                    let off = if k == "width" { &mut width_off } else { &mut style_off };
                    if blank(token_at(&side).as_deref()) {
                        off.insert(side.clone(), x.clone());
                    } else {
                        off.shift_remove(&side);
                    }
                }
                None => {
                    let none = tokens.iter().any(|t| jsr::test("^(?:none|hidden)$", "i", t)) || !tokens.iter().any(|t| jsr::test("^(?:solid|dashed|dotted|double|groove|ridge|inset|outset)$", "i", t));
                    let zero = tokens.iter().any(|t| jsr::test("^0(?:px|rem|em)?$", "i", t));
                    if none || zero {
                        if none {
                            style_off.insert(side.clone(), x.clone());
                        } else {
                            style_off.shift_remove(&side);
                        }
                        if zero {
                            width_off.insert(side.clone(), x.clone());
                        } else {
                            width_off.shift_remove(&side);
                        }
                    } else {
                        width_off.shift_remove(&side);
                        style_off.shift_remove(&side);
                    }
                }
            }
        }
    }
    let mut off = IndexMap::new();
    for side in BOX_SIDES {
        if let Some(by) = style_off.get(side).or_else(|| width_off.get(side)) {
            off.insert(side.to_string(), by.clone());
        }
    }
    off
}

/// `borderSetToNone(ctx, data, s, part)`.
pub fn border_set_to_none(ctx: &Ctx, data: &ThemeData, s: &Obj, part: &str) -> Option<Obj> {
    let hidden = border_sides_off(ctx, data, s, part);
    let asked = border_sides(&js_str(s.get("thing")).replace("undefined", ""));
    if asked.iter().all(|side| hidden.contains_key(side)) {
        hidden.get(&asked[0]).cloned()
    } else {
        None
    }
}

/// `borderNoneRefusal(ctx, slug, data, s, prop)`.
pub fn border_none_refusal(ctx: &Ctx, slug: &str, data: &ThemeData, s: &Obj, prop: &str) -> R<()> {
    if ctx.unchecked_now().is_some() || !truthy(s, "on") || !jsr::test(BORDER_COLOR_PROP, "", prop) {
        return Ok(());
    }
    let all = parts(ctx, s);
    if all.is_empty() {
        return Ok(());
    }
    let Some(none) = all.iter().find_map(|t| border_set_to_none(ctx, data, s, t)) else { return Ok(()) };
    let thing = js_str(none.get("thing"));
    Err(refuse(
        NO_EFFECT,
        &format!(
            "{slug} sets {thing} {} on {}{}{}, so {prop} on {} has no line to color. Undo that first, then set the color: it brings the border it needs.",
            js_str(none.get("value")),
            js_str(none.get("on")),
            tf(&none, "when").map(|w| format!(" when {w}")).unwrap_or_default(),
            tf(&none, "state").map(|w| format!(" :{w}")).unwrap_or_default(),
            js_str(s.get("on"))
        ),
        Extra::run([set_line(slug, &thing, "", &none, true)]),
    ))
}

/// `inheritedReach(ctx, s, prop)`: what a text property CSS inherits, set
/// on a part, also reaches.
pub fn inherited_reach(ctx: &Ctx, s: &Obj, prop: &str) -> Option<String> {
    if !jsr::test(INHERITED_TEXT, "", prop) {
        return None;
    }
    let reached = uniq(parts(ctx, s).iter().flat_map(|t| {
        strs(rec_field(ctx, t, "contains")).into_iter().filter(|inner| has_target(ctx, inner) && !own_of(ctx, inner).and_then(|o| o.get(prop)).map(|x| super::jsv::truthy(Some(x))).unwrap_or(false)).collect::<Vec<_>>()
    }));
    if reached.is_empty() {
        return None;
    }
    Some(format!(
        "{prop} is inherited, so it also reaches {}{} inside {}, which set no {prop} of their own",
        reached.iter().take(4).cloned().collect::<Vec<_>>().join(", "),
        if reached.len() > 4 { " and more" } else { "" },
        js_str(s.get("on"))
    ))
}

/// `refuseInvisibleCorners(ctx, slug, s, data)`.
pub fn refuse_invisible_corners(ctx: &Ctx, slug: &str, s: &Obj, data: &ThemeData) -> R<()> {
    if ctx.unchecked_now().is_some() {
        return Ok(());
    }
    let all = parts(ctx, s);
    if all.is_empty() || all.iter().any(|t| shows_corners(ctx, t)) {
        return Ok(());
    }
    let thing = js_str(s.get("thing"));
    if thing == "corners" && all.iter().any(|t| corner_parts(ctx, t).iter().any(|x| x != t)) {
        return Ok(());
    }
    let on_row = is_row_frame(ctx, &all[0]);
    let edged = settings(data).iter().any(|x| tf(x, "source") == Some("property") && jsr::test("^(background|border|box-shadow|outline)", "", &js_str(x.get("thing"))) && (!on_row || gives_edge(x, Some(None))) && parts(ctx, x).iter().any(|t| all.contains(t)));
    if edged {
        return Ok(());
    }
    let kids: Vec<String> = strs(rec_field(ctx, &all[0], "contains")).into_iter().filter(|k| shows_corners(ctx, k) && rec(ctx, k).is_some()).take(3).collect();
    let on = js_str(s.get("on"));
    let value = js_str(s.get("value"));
    let frame = box_frame_of(ctx, s, None).or_else(|| on_row.then(|| all[0].clone()));
    if let Some(frame) = frame {
        let pager = if frame == on { target_keys(ctx).into_iter().find(|k| *k != frame && row_frame_of(ctx, k).as_deref() == Some(frame.as_str())) } else { Some(on.clone()) };
        let whole = thing == "border-radius" || thing == "corners";
        let cells: Vec<String> = pager.as_ref().map(|p| corner_parts(ctx, p).into_iter().filter(|k| k != p && *k != frame).collect()).unwrap_or_default();
        let per_page = match &pager {
            None => None,
            Some(p) if whole => Some(set_line(slug, "corners", &value, &with(s, &[("on", Some(p))]), false)),
            Some(_) if !cells.is_empty() => Some(cells.iter().map(|k| set_line(slug, &thing, &value, &with(s, &[("on", Some(k))]), false)).collect::<Vec<_>>().join(" && ")),
            _ => None,
        };
        let mut run = vec![format!("{HOW} {frame}")];
        run.extend(per_page.clone());
        return Err(refuse(
            NO_EFFECT,
            &format!(
                "{} has no border, fill or shadow yet, so its corners show nothing. Give {frame} an edge first, then set its corners.{}",
                if frame == on { format!("{frame} frames its component's controls as one strip and") } else { format!("{on}'s border radius goes on {frame}, the row that frames its controls as one strip, and {frame}") },
                per_page.map(|p| format!(" To round each page on its own instead: {p}.")).unwrap_or_default()
            ),
            Extra::run(run),
        ));
    }
    let mut run = vec![format!("{HOW} {on}")];
    run.extend(kids.iter().map(|k| set_line(slug, "corners", if truthy(s, "value") { &value } else { "round" }, &with(s, &[("on", Some(k))]), false)));
    Err(refuse(
        NO_EFFECT,
        &format!(
            "{on} has no background, border or shadow of its own, so rounding its corners changes nothing you see. To round {on} itself, give it a background or a border first, then set its corners.{}",
            if kids.is_empty() { String::new() } else { format!(" Parts inside it that do show an edge: {}.", kids.join(", ")) }
        ),
        Extra::run(run),
    ))
}

/// The `--mode` refusal of a part property that is no plain color: its
/// color per mode through its color longhand, or the value for both modes.
pub fn mode_refusal(ctx: &Ctx, slug: &str, s: &Obj, prop: &str, v: &str, mode: &str, on_flag: &str) -> Fail {
    let when_flag = format!("{}{}{}", tf(s, "when").map(|w| format!(" --when {w}")).unwrap_or_default(), tf(s, "state").map(|w| format!(" --state {w}")).unwrap_or_default(), if truthy(s, "only") { " --only" } else { "" });
    let words: Vec<String> = split_top(jsr::trim(v), ' ').into_iter().filter(|x| !x.is_empty()).collect();
    let color_word: Option<String> = if jsr::test(r"gradient\(", "i", v) { None } else { words.iter().find(|w| is_color_value(w) && !jsr::test("^(currentcolor|inherit|initial|unset|revert)$", "i", w)).cloned() };
    let css_props = tables::css_properties();
    let longhand_of = |part: &str| -> Option<String> {
        let p = format!("{prop}-{part}");
        css_props.contains(&p).then_some(p)
    };
    let alt: Option<String> = match &color_word {
        None => None,
        Some(_) if prop == "background" => Some("background-color".into()),
        Some(_) => (longhand_of("color").is_some() && is_color_prop(&format!("{prop}-color"))).then(|| format!("{prop}-color")),
    };
    let lined = jsr::test(r"^(?:border(?:-(?:top|right|bottom|left))?|outline)$", "", prop);
    let all = parts(ctx, s);
    let undrawn = lined && !draws_line(ctx, &all, prop, tf(s, "state"), None);
    let mut alt_when = String::new();
    if alt.as_deref() == Some("background-color") && !truthy(s, "when") {
        let g = ctx.c.group_of_prop("background-color").map(String::from);
        let reads = |t: &str| if g.is_some() { ctx.c.part_reads(t, g.as_deref()) } else { vec![] };
        let variants = uniq(all.iter().flat_map(|t| {
            reads(t).into_iter().filter(|r| r.props.iter().any(|p| p == "background-color")).flat_map(|r| r.when.clone()).filter_map(|w| jsr::exec(r"^variant=([\w-]+)$", "", &w).and_then(|m| m[1].clone())).collect::<Vec<_>>()
        }));
        let plain = all.iter().any(|t| reads(t).iter().any(|r| r.props.iter().any(|p| p == "background-color") && r.when.iter().any(|w| w.is_empty())));
        if !variants.is_empty() && !plain {
            alt_when = format!(" --when variant:{}", if variants.iter().any(|x| x == "default") { "default".to_string() } else { variants[0].clone() });
        }
    }
    let shape_lines: Vec<Option<String>> = if alt.is_some() && prop != "background" {
        words
            .iter()
            .filter(|w| Some(*w) != color_word.as_ref())
            .map(|w| {
                let longhand = ["style", "width", "line", "thickness"].iter().filter_map(|x| longhand_of(x)).find(|lh| match_value(lh, w).is_some() && !(lh.ends_with("-width") && jsr::test("^(none|hidden)$", "", w)));
                longhand.map(|lh| format!("{P} set {slug} {lh} {}{on_flag}{when_flag}   # both modes", q(w)))
            })
            .collect()
    } else {
        vec![]
    };
    let shape_runs: Vec<String> = shape_lines.iter().flatten().cloned().collect();
    let own_shadow = all.iter().any(|t| own_of(ctx, t).and_then(|o| o.get(prop)).map(|x| super::jsv::truthy(Some(x))).unwrap_or(false));
    let in_value: Option<String> = match &color_word {
        Some(cw) if alt.is_none() && jsr::test("shadow$", "", prop) && !own_shadow && match_value(prop, &v.replacen(cw.as_str(), "red", 1)).is_some() => {
            Some(v.replacen(cw.as_str(), &if mode == "dark" { format!("light-dark(transparent, {cw})") } else { format!("light-dark({cw}, transparent)") }, 1))
        }
        _ => None,
    };
    let runs: Option<Vec<String>> = if let Some(a) = &alt {
        if shape_runs.len() < shape_lines.len() || undrawn {
            None
        } else {
            let mut r = shape_runs.clone();
            r.push(format!("{P} set {slug} {a} {}{on_flag}{alt_when}{when_flag} --mode {mode}   # the color, {mode} only{}", q(color_word.as_deref().unwrap_or("")), if alt_when.is_empty() { "" } else { ", for each variant" }));
            Some(r)
        }
    } else {
        in_value.as_ref().map(|iv| vec![format!("{P} set {slug} {prop} {}{on_flag}{when_flag}   # the color in {mode} only", q(iv))])
    };
    let on = js_str(s.get("on"));
    let msg = match (&alt, undrawn) {
        (Some(_), true) => format!("--mode takes a plain color; {on} draws no {prop} now, and a line's width and style are the same in both modes, so it would show in the other mode too. Write its color in the value as light-dark(<light>, <dark>), with transparent for the mode that shows none."),
        (Some(a), false) => format!(
            "--mode takes a plain color; {prop} mixes a color with {}, so its color goes per mode through {a}{}.",
            if words.len() > 1 { "other words" } else { "nothing else" },
            if shape_lines.is_empty() { String::new() } else { format!(", and its {} for both modes", if prop == "text-decoration" { "line and style" } else { "width and style" }) }
        ),
        (None, _) if color_word.is_some() && jsr::test("shadow$", "", prop) => format!("--mode takes a plain color; {prop} mixes a color with sizes, so --mode cannot hold it. Its color can still differ between light and dark: write it in the value as light-dark(<light>, <dark>)."),
        _ => format!("--mode works on plain colors; {prop} is not a color, so it is set for both modes."),
    };
    let run = runs.unwrap_or_else(|| {
        vec![if color_word.is_some() {
            jsr::trim(&format!("{HOW} {}", tf(s, "on").unwrap_or(""))).to_string()
        } else {
            format!("{P} set {slug} {prop} {}{on_flag}{when_flag}   # both modes", q(v))
        }]
    });
    refuse(NO_MODE, &msg, Extra::run(run))
}

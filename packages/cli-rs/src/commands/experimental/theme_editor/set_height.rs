//! The controls' shared height in changeOnce (`_edit.mjs`): a height set on
//! a control is written as the size token every control takes at that size
//! (or, with --only, as that control's own), and the other heights at that
//! size give way to it, with what each keeps elsewhere and the note that
//! says it.

use super::compile::js::{js_str, only_means, sf, tf, truthy, Obj};
use super::compile::parts::{group, groups_of, is_control_height, members_of, part_has_when, parts_of};
use super::context::Ctx;
use super::err::R;
use super::missed::heights::{narrowed_group_height, sets_control_height, CONTROL_SIZES};
use super::compile::saved::{describe, key_of};
use super::tables::P;
use super::types::{Setting, ThemeData};
use crate::json::Value;

/// `sharedControlHeight`'s answer: the size, the token, whether it is kept
/// on one control, and the setting it is written as.
pub struct Shared {
    pub size: String,
    pub token: String,
    pub own: bool,
    pub setting: Obj,
}

/// `sharedControlHeight(ctx, s)`.
pub fn shared(ctx: &Ctx, s: &Obj) -> Option<Shared> {
    super::checkone::shared_control_height(ctx, s).map(|(size, token, own, setting)| Shared { size, token, own, setting })
}

/// What the shared height replaced, for its note.
#[derive(Default)]
pub struct Replaced {
    pub heights: Vec<Setting>,
    pub kept: Vec<String>,
    pub left_on: Vec<Setting>,
    pub last_every_size: Option<Setting>,
    pub own_heights: Vec<Setting>,
    pub own_replaced: Vec<Setting>,
    pub own_narrowed: Vec<String>,
}

/// `notControlsReached(ctx, x)`.
pub fn not_controls_reached(ctx: &Ctx, x: &Obj) -> Vec<String> {
    let controls = group(ctx, "controls").unwrap_or_default();
    parts_of(ctx, x, None).into_iter().filter(|t| !controls.contains(t) && part_has_when(ctx, t, tf(x, "when"), "[+,]")).collect()
}

fn token(thing: String, value: String, on: &str, only: bool, mode: Option<&Value>) -> Setting {
    let mut o = Obj::new();
    o.insert("thing".into(), Value::String(thing));
    o.insert("value".into(), Value::String(value));
    o.insert("source".into(), Value::String("token".into()));
    o.insert("on".into(), Value::String(on.to_string()));
    if only {
        o.insert("only".into(), Value::Bool(true));
    }
    if let Some(m) = mode {
        o.insert("mode".into(), m.clone());
    }
    Setting::new(o)
}

/// `carried(v)`: a carried height as the build showed it, every control
/// size token it reads read as the theme held it before this change.
pub fn carried(ctx: &Ctx, slug: &str, data: &ThemeData, before: &[Obj], v: &str) -> Option<String> {
    let cwd = &ctx.project.cwd;
    let mut known = true;
    let out = super::jsr::replace_with(r"var\(\s*(--size-element-(?:sm|md|lg))\s*(?:,[^()]*)?\)", "g", v, |m, _| {
        let tok = m[1].unwrap_or("").to_string();
        let held = before
            .iter()
            .filter(|y| sf(y, "source") == Some("token") && js_str(y.get("thing")) == tok && (!truthy(y, "on") || sf(y, "on") == Some("controls")) && !truthy(y, "when") && !truthy(y, "state"))
            .last()
            .and_then(|y| y.get("value").filter(|v| !v.is_null()).map(|v| super::jsv::string(Some(v))))
            .or_else(|| super::compile::own_source::own_source_token_values(cwd, slug).get(&tok).filter(|v| !v.is_null()).map(|v| super::jsv::string(Some(v))))
            .or_else(|| {
                data.like.as_deref().filter(|l| !l.is_empty()).and_then(|l| super::project::base_module(cwd, l)).and_then(|f| super::compile::own_source::top_tokens_of(&f).get(&tok).cloned().flatten())
            })
            .or_else(|| super::parts::token_defaults(&ctx.project).get(&tok).filter(|v| !v.is_null()).map(|v| super::jsv::string(Some(v))))
            .unwrap_or_default();
        let held = super::jsr::trim(&held).to_string();
        if held.is_empty() || super::jsr::test(r"var\(\s*--size-element-", "", &held) {
            known = false;
        }
        held
    });
    if known && super::missed::heights::control_height_value(&out) {
        Some(out)
    } else {
        None
    }
}

/// The heights a shared height replaces, as changeOnce writes them over
/// `data.settings`: the other control heights at its size (each left on
/// the parts that are not controls, and one set for every size kept at the
/// other sizes), the heights kept on one control there, and with --only the
/// plain heights saved for that control.
pub fn give_way(ctx: &Ctx, slug: &str, data: &mut ThemeData, sh: &Shared, s: &Setting, before: &[Obj]) -> R<Replaced> {
    let mut out = Replaced::default();
    let size = sh.size.as_str();
    let controls = group(ctx, "controls").unwrap_or_default();
    let sk = key_of(&s.fields);
    if !sh.own {
        out.heights = data.settings.iter().filter(|x| *x != s && key_of(&x.fields) != sk && sets_control_height(ctx, &x.fields, None, size)).cloned().collect();
        out.last_every_size = out.heights.iter().filter(|x| x.str("source") == Some("property") && !x.fields.get("when").map(|w| !w.is_null()).unwrap_or(false)).last().cloned();
        let mut next: Vec<Setting> = vec![];
        let all = data.settings.clone();
        for x in &all {
            if !out.heights.contains(x) {
                next.push(x.clone());
                continue;
            }
            let others: Vec<Setting> = if x.str("source") == Some("property") || groups_of(ctx).contains_key(x.str("on").unwrap_or("")) {
                let mut kept: Vec<Setting> = vec![];
                for t in not_controls_reached(ctx, &x.fields) {
                    if x.str("source") == Some("token") {
                        let reads = super::compile::own_source::base_component_reads(&ctx.project.cwd, data.like.as_deref(), &t);
                        if !reads.iter().any(|r| Some(r.as_str()) == x.str("thing")) {
                            let failure = super::check_token_on::check_token_on(ctx, slug, &t, x.str("thing").unwrap_or(""), &super::jsv::string(x.fields.get("value")), P, x.str("when"), "");
                            if failure.map(|f| !f.soft).unwrap_or(false) {
                                continue;
                            }
                        }
                    }
                    let mut y = x.fields.clone();
                    y.insert("on".into(), Value::String(t.clone()));
                    if only_means(Some(&t)) == "member" {
                        y.insert("only".into(), Value::Bool(true));
                    }
                    kept.push(Setting::new(y));
                }
                out.left_on.extend(kept.iter().cloned());
                kept
            } else {
                vec![]
            };
            next.extend(others);
            if Some(x) != out.last_every_size.as_ref() {
                continue;
            }
            let carry = carried(ctx, slug, data, before, &super::jsv::string(x.fields.get("value")));
            for z in CONTROL_SIZES {
                if z == size || carry.is_none() {
                    continue;
                }
                if all.iter().any(|y| y != x && !out.heights.contains(y) && sets_control_height(ctx, &y.fields, None, z)) {
                    continue;
                }
                out.kept.push(z.to_string());
                next.push(token(format!("--size-element-{z}"), carry.clone().unwrap(), "controls", false, x.fields.get("mode")));
            }
        }
        data.settings = next;
        out.own_heights = data
            .settings
            .iter()
            .filter(|x| {
                *x != s
                    && key_of(&x.fields) != sk
                    && !truthy(&x.fields, "state")
                    && controls.iter().any(|c| Some(c.as_str()) == x.str("on"))
                    && ((x.str("source") == Some("token") && x.str("thing") == Some(sh.token.as_str()) && !has_when(x))
                        || (x.str("source") == Some("property")
                            && x.fields.get("only") == Some(&Value::Bool(true))
                            && !narrowed_group_height(&x.fields)
                            && is_control_height(ctx, &x.fields)
                            && (!has_when(x) || x.str("when") == Some(format!("size:{size}").as_str()))))
            })
            .cloned()
            .collect();
        if !out.own_heights.is_empty() {
            let all = data.settings.clone();
            let mut next: Vec<Setting> = vec![];
            for x in &all {
                if !out.own_heights.contains(x) {
                    next.push(x.clone());
                    continue;
                }
                let value = if x.str("source") == Some("property") && !has_when(x) { carried(ctx, slug, data, before, &super::jsv::string(x.fields.get("value"))) } else { None };
                let Some(value) = value else { continue };
                let on = x.str("on").unwrap_or("").to_string();
                for z in CONTROL_SIZES {
                    if z == size || all.iter().any(|y| y.str("source") == Some("token") && y.str("thing") == Some(format!("--size-element-{z}").as_str()) && y.str("on") == Some(on.as_str())) {
                        continue;
                    }
                    next.push(token(format!("--size-element-{z}"), value.clone(), &on, only_means(Some(&on)) == "member", x.fields.get("mode")));
                }
            }
            data.settings = next;
        }
    } else {
        let own_on = js_str(sh.setting.get("on"));
        out.own_replaced = data
            .settings
            .iter()
            .filter(|x| {
                *x != s
                    && x.str("source") == Some("property")
                    && !truthy(&x.fields, "state")
                    && is_control_height(ctx, &x.fields)
                    && (!has_when(x) || x.str("when") == Some(format!("size:{size}").as_str()))
                    && parts_of(ctx, &x.fields, None).contains(&own_on)
            })
            .cloned()
            .collect();
        let all = data.settings.clone();
        let mut next: Vec<Setting> = vec![];
        for x in &all {
            if !out.own_replaced.contains(x) {
                next.push(x.clone());
                continue;
            }
            for t in parts_of(ctx, &x.fields, None).into_iter().filter(|t| *t != own_on && part_has_when(ctx, t, x.str("when"), "[+,]")) {
                let mut y = x.fields.clone();
                y.insert("on".into(), Value::String(t.clone()));
                if only_means(Some(&t)) == "member" {
                    y.insert("only".into(), Value::Bool(true));
                    y.insert("narrowed".into(), Value::Bool(true));
                }
                out.own_narrowed.push(t);
                next.push(Setting::new(y));
            }
            let value = if !has_when(x) { carried(ctx, slug, data, before, &super::jsv::string(x.fields.get("value"))) } else { None };
            if let Some(value) = value {
                for z in CONTROL_SIZES {
                    if z == size || all.iter().any(|y| y.str("source") == Some("token") && y.str("thing") == Some(format!("--size-element-{z}").as_str()) && y.str("on") == Some(own_on.as_str())) {
                        continue;
                    }
                    next.push(token(format!("--size-element-{z}"), value.clone(), &own_on, only_means(Some(&own_on)) == "member", x.fields.get("mode")));
                }
            }
        }
        data.settings = next;
    }
    Ok(out)
}

fn has_when(x: &Setting) -> bool {
    x.fields.get("when").map(|w| !w.is_null()).unwrap_or(false)
}

/// The note of a height written as a size token.
pub fn height_note(ctx: &Ctx, slug: &str, data: &ThemeData, before: &[Obj], sh: &Shared, asked: &Obj, s: &Setting, r: &Replaced) -> String {
    let asked_on = js_str(asked.get("on"));
    let when = tf(asked, "when");
    let uniq = |v: &[String]| {
        let mut o: Vec<String> = vec![];
        for x in v {
            if !o.contains(x) {
                o.push(x.clone());
            }
        }
        o
    };
    if sh.own {
        let mut t = format!("{} is {asked_on}'s own height at {}: written as {} on {asked_on} alone, so the other controls keep the height they share there", describe(asked), sh.size, sh.token);
        if !r.own_replaced.is_empty() {
            t.push_str(&format!("; it replaces {}", r.own_replaced.iter().map(|x| describe(&x.fields)).collect::<Vec<_>>().join(", ")));
            if !r.own_narrowed.is_empty() {
                t.push_str(&format!(", which stays on {}", uniq(&r.own_narrowed).join(", ")));
            }
        }
        return t;
    }
    let value = super::jsv::string(s.fields.get("value"));
    let mut t = format!(
        "{} is the height every control takes at {}: written as {} on controls, so buttons, inputs, selectors and input groups at {} are all {value} (a selector, typeahead or tokenizer whose content is taller keeps its content's height; a complex selector keeps its own)",
        describe(asked),
        sh.size,
        sh.token,
        sh.size
    );
    if when.is_none() {
        let left: Vec<&str> = CONTROL_SIZES.iter().copied().filter(|z| *z != sh.size && !r.kept.iter().any(|k| k == z)).collect();
        if !left.is_empty() {
            t.push_str(&format!("; at {} the controls keep their own heights (set one with --when size:{})", left.join(" and "), left[0]));
        }
    }
    if !r.heights.is_empty() {
        t.push_str(&format!("; it replaces {} at {}", r.heights.iter().map(|x| describe(&x.fields)).collect::<Vec<_>>().join(", "), sh.size));
    }
    if let (false, Some(last)) = (r.kept.is_empty(), &r.last_every_size) {
        let v = super::jsv::string(last.fields.get("value"));
        t.push_str(&format!("; {} stays every control's height at {}", carried(ctx, slug, data, before, &v).unwrap_or(v), uniq(&r.kept).join(" and ")));
    }
    if !r.own_heights.is_empty() {
        t.push_str(&format!(
            "; it replaces {}",
            r.own_heights
                .iter()
                .map(|x| {
                    let on = x.str("on").unwrap_or("");
                    format!("{} = {} on {on}, which was kept on {on} alone", if x.str("source") == Some("token") { "height" } else { x.str("thing").unwrap_or("") }, super::jsv::string(x.fields.get("value")))
                })
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    if !r.left_on.is_empty() {
        t.push_str(&format!(
            "; {}, as {}",
            r.left_on.iter().map(|x| format!("{} keeps {}", x.str("on").unwrap_or(""), super::jsv::string(x.fields.get("value")))).collect::<Vec<_>>().join(", "),
            if r.left_on.len() == 1 { "it is not a control" } else { "they are not controls" }
        ));
    }
    let not_controls = not_controls_reached(ctx, asked);
    let w = when.map(|w| format!(" --when {w}")).unwrap_or_default();
    let av = super::jsv::string(asked.get("value"));
    if !not_controls.is_empty() {
        t.push_str(&format!(
            "; {} {} own height (for this height there too: {})",
            not_controls.join(", "),
            if not_controls.len() == 1 { "is not a control and keeps its" } else { "are not controls and keep their" },
            not_controls.iter().map(|n| format!("{P} set {slug} height {av} --on {n}{w}")).collect::<Vec<_>>().join(", ")
        ));
    }
    let one = if groups_of(ctx).contains_key(&asked_on) {
        let controls = group(ctx, "controls").unwrap_or_default();
        members_of(ctx, &asked_on).into_iter().find(|t| controls.contains(t)).unwrap_or_else(|| "button".to_string())
    } else {
        asked_on.clone()
    };
    t.push_str(&format!("; to give one control alone another height: {P} set {slug} height {value} --on {one} --only{w}"));
    t
}

//! `floatingEdgeProblems`: a floating panel (or a part the theme fills on
//! the page) whose fill barely differs from the page, with no border and
//! no shadow to be seen by.

use super::super::css_color::{alpha_of, hex, parse_color, ratio};
use super::super::jsr;
use super::super::types::{Resolved, Setting, ThemeData};
use super::*;

/// `FLOATING_PANELS`.
pub const FLOATING_PANELS: [&str; 6] = ["dialog", "popover", "drawer", "hover-card", "dropdown-menu", "selector-popup"];

/// Below this contrast with the page, a floating panel with no border or
/// shadow reads as the page itself.
const FLOATING_SHOWS: f64 = 1.1;

pub fn floating_edge_problems(ctx: &Ctx, data: &ThemeData, res: &Resolved, base: &Value) -> Vec<ThemeProblem> {
    let map = &ctx.c.map;
    let own = &res.parts;
    let last = |tp: &str, thing: &str, m: Option<&str>| -> Option<&Setting> {
        latest(data).find(|x| !has(x, "state") && !has(x, "when") && (m.is_none() || !has(x, "mode") || f(x, "mode") == m) && jsr::test(thing, "", &super::super::jsv::string(x.fields.get("thing"))) && (f(x, "thing") == Some("surfaces") || parts_of(ctx, x).iter().any(|q| q == tp)))
    };
    let base_block = |tp: &str, k: &str| -> Option<Value> { base.get("components").and_then(|c| c.get(tp)).and_then(|b| b.get("base")).and_then(|b| b.get(k)).filter(|v| !v.is_null()).cloned() };
    let read = |v: &str, tp: &str, m: &str| {
        deep_in_mode(v, m, 6, true, |r| {
            if let Some(x) = own.get(tp).and_then(|o| o.get(r)) {
                return Some(x.clone());
            }
            if let Some(x) = base_block(tp, r) {
                return Some(super::super::jsv::string(Some(&x)));
            }
            res_str(res, m, r)
        })
    };
    let at_rest = |tp: &str, prop: &str| -> Option<String> {
        let at = map.get(tp).and_then(|r| r.get("at")).and_then(|a| a.get(prop)).and_then(|p| p.as_object())?;
        let k = at.keys().find(|x| !x.contains(' ') && !jsr::test("variant=|=", "", x)).or_else(|| at.keys().find(|x| !x.contains(' ')))?;
        Some(super::super::jsv::string(at.get(k)))
    };
    let surfaces = last("", "^surfaces$", None).and_then(|s| match s.fields.get("value") {
        None | Some(Value::Null) => None,
        Some(v) => Some(super::super::jsv::string(Some(v))),
    });
    let mut filled: indexmap::IndexSet<String> = indexmap::IndexSet::new();
    for x in &data.settings {
        if has(x, "on") && !has(x, "state") && !has(x, "when") && f(x, "source") == Some("property") && f(x, "thing").map(|th| jsr::test("^background(-color)?$", "", th)).unwrap_or(false) {
            filled.extend(parts_of(ctx, x).iter().cloned());
        }
    }
    let filled: Vec<String> = filled.into_iter().filter(|q| !FLOATING_PANELS.contains(&q.as_str())).collect();
    let mut out = vec![];
    let p_ = super::super::tables::P;
    for tp in FLOATING_PANELS.iter().map(|s| s.to_string()).chain(filled) {
        let floats = FLOATING_PANELS.contains(&tp.as_str());
        if ctx.project.target(&tp).is_none() || !super::super::jsv::truthy(map.get(&tp)) {
            continue;
        }
        let border = match last(&tp, "^border(-style|-width)?$", None) {
            Some(b) => !jsr::test(r"(^|\s)(none|hidden)(\s|$)|^0(px)?(\s|$)", "", &value_of(b)),
            None => match &surfaces {
                Some(s) => ["outlined", "glass", "flat"].contains(&s.as_str()),
                None => {
                    let style = base_block(&tp, "borderStyle").map(|v| super::super::jsv::string(Some(&v))).or_else(|| at_rest(&tp, "border-style"));
                    let width = base_block(&tp, "borderWidth").map(|v| super::super::jsv::string(Some(&v))).or_else(|| at_rest(&tp, "border-width"));
                    style.as_deref().map(|s| !s.is_empty()).unwrap_or(false) && !jsr::test("none|hidden", "", style.as_deref().unwrap()) && !jsr::test("^0(px)?$", "", jsr::trim(width.as_deref().unwrap_or("1px")))
                }
            },
        };
        if border {
            continue;
        }
        for m in modes_of(data) {
            let mode = m.as_str();
            let shadow_value = match last(&tp, "^box-shadow$", Some(mode)) {
                Some(s) => value_of(s),
                None => match &surfaces {
                    Some(s) if ["raised", "glass"].contains(&s.as_str()) => "shadow".into(),
                    Some(_) => "none".into(),
                    None => base_block(&tp, "boxShadow").map(|v| super::super::jsv::string(Some(&v))).or_else(|| at_rest(&tp, "box-shadow")).unwrap_or_else(|| "none".into()),
                },
            };
            let shadow = shadow_value == "shadow" || !jsr::test(r"^\s*(none|0 0 transparent)?\s*$", "", &read(&shadow_value, &tp, mode));
            if shadow {
                continue;
            }
            let fill_set = last(&tp, "^background(-color)?$", Some(mode));
            if !floats && fill_set.is_none() {
                continue;
            }
            let fill_value = match fill_set {
                Some(s) => value_of(s),
                None => base_block(&tp, "backgroundColor").map(|v| super::super::jsv::string(Some(&v))).or_else(|| at_rest(&tp, "background-color")).unwrap_or_default(),
            };
            let drawn = read(&fill_value, &tp, mode);
            let fill = parse_color(&drawn);
            let page = parse_color(&res_get(res, mode, "--color-background-body").js());
            let (Some(fill), Some(page)) = (fill, page) else { continue };
            if alpha_of(&drawn) < 1.0 {
                continue;
            }
            let r = ratio(&fill, &page);
            if r >= FLOATING_SHOWS {
                continue;
            }
            if !floats && hex(&fill) == hex(&page) {
                continue;
            }
            out.push(if floats {
                ThemeProblem::new(format!("floating|{tp}|{mode}"), format!("the {tp} ({}) is {}:1 on the page ({}) in {mode}, with no border or shadow: a panel floating over the page has no edge to be seen by", hex(&fill), ratio_words(r), hex(&page)), Some(format!("{p_} set {} border '1px solid var(--color-border)' --on {tp}", data.name)))
            } else {
                ThemeProblem {
                    key: format!("filled-on-page|{tp}|{mode}"),
                    note: true,
                    text: format!("the {tp}'s fill ({}) is {}:1 on the page ({}) in {mode}, with no border or shadow, so it barely shows where it sits on the page; to give it an edge: {p_} set {} border '1px solid var(--color-border)' --on {tp}", hex(&fill), ratio_words(r), hex(&page), data.name),
                    fix: None,
                }
            });
            break;
        }
    }
    out
}

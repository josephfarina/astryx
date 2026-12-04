//! The census readers the missed list takes from the editor's checks
//! (`_check.mjs`): the indicator lines, the dividers, the boxes drawn only
//! when selected and the surfaces the border width never reaches; and a
//! shadow's blur scaled (`_how-steps.mjs` `blurScaled`).

use crate::commands::experimental::theme_editor::compile::js::*;
use crate::commands::experimental::theme_editor::compile::parts::{contains, rec_field};
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::jsr;

fn map_keys(ctx: &Ctx) -> Vec<String> {
    ctx.c.map.keys().cloned().collect()
}

fn at(ctx: &Ctx, pt: &str) -> Obj {
    rec_field(ctx, pt, "at").and_then(|a| a.as_object()).cloned().unwrap_or_default()
}

/// `indicatorLines(C)`: part, side.
pub fn indicator_lines(ctx: &Ctx) -> Vec<(String, &'static str)> {
    let mut out = vec![];
    for pt in map_keys(ctx) {
        if !contains(ctx, &pt).is_empty() {
            continue;
        }
        let fills = ctx.c.part_reads(&pt, Some("background"));
        if fills.is_empty() {
            continue;
        }
        let a = at(ctx, &pt);
        let selected_only = fills.iter().all(|r| r.when.iter().all(|w| w.contains("selected=selected")));
        let anchored = a.values().flat_map(|v| v.as_object().map(|o| o.values().cloned().collect::<Vec<_>>()).unwrap_or_default()).any(|v| js_str(Some(&v)).contains("anchor-size("));
        if !selected_only && !anchored {
            continue;
        }
        let fixed_px = |side: &str| -> Option<String> {
            a.get(side).and_then(|m| m.as_object()).and_then(|m| m.iter().filter(|(sel, _)| !sel.contains(':')).find_map(|(_, v)| jsr::group(r"^\s*(\d*\.?\d+)px\s*$", "", &js_str(Some(v)), 1)))
        };
        for side in ["height", "width"] {
            let px = fixed_px(side);
            let other = fixed_px(if side == "height" { "width" } else { "height" });
            if let Some(px) = px {
                let n = number(&px);
                if n > 0.0 && n <= 4.0 && other.is_none() {
                    out.push((pt.clone(), side));
                    break;
                }
            }
        }
    }
    out
}

/// `dividerParts(C)`.
pub fn divider_parts(ctx: &Ctx) -> Vec<String> {
    map_keys(ctx)
        .into_iter()
        .filter(|pt| {
            let a = at(ctx, pt);
            let reads = |k: &str| a.get(k).and_then(|m| m.as_object()).map_or(false, |m| m.values().any(|v| js_str(Some(v)).contains("--border-width")));
            if reads("border-width") {
                return false;
            }
            let sides: Vec<&String> = a.keys().filter(|k| jsr::test(r"^border-[a-z-]+-width$", "", k) && reads(k)).collect();
            let inner = strs(rec_field(ctx, pt, "inside").and_then(|i| i.get("--border-width"))).iter().any(|p| jsr::test(r"^(height|width|block-size|inline-size)$", "", p));
            let cornered = ctx.c.part_reads(pt, Some("corners")).iter().any(|r| r.token.starts_with("--radius-"));
            !cornered && (sides.len() == 1 || (sides.is_empty() && inner))
        })
        .collect()
}

/// `selectedBoxes(C)`.
pub fn selected_boxes(ctx: &Ctx) -> Vec<String> {
    let lines: Vec<String> = indicator_lines(ctx).into_iter().map(|x| x.0).collect();
    let dividers = divider_parts(ctx);
    map_keys(ctx)
        .into_iter()
        .filter(|pt| {
            if lines.contains(pt) {
                return false;
            }
            if contains(ctx, pt).iter().any(|c| dividers.contains(c)) {
                return false;
            }
            let fills = ctx.c.part_reads(pt, Some("background"));
            let at_rest = fills.iter().any(|r| r.when.iter().any(|w| !jsr::test(r":|selected|\[", "", w)));
            let selected = fills.iter().any(|r| jsr::test("^--color-(?!overlay)", "", &r.token) && r.when.iter().any(|w| w.contains("selected=selected") && !w.contains(':')));
            let bordered = ctx.c.part_reads(pt, Some("border")).iter().any(|r| r.token == "--border-width" || r.token.starts_with("--color-border"));
            selected && !at_rest && !bordered
        })
        .collect()
}

/// `borderlessSurfaces(C)`.
pub fn borderless_surfaces(ctx: &Ctx) -> Vec<String> {
    let rest = |w: &[String]| w.iter().any(|w| !jsr::test(":|selected", "", w));
    let layered = |pt: &str| {
        rec_field(ctx, pt, "own").and_then(|o| o.as_object()).map_or(false, |o| o.values().any(|x| strs(x.get("values")).iter().any(|v| v.contains("--astryx-layer-"))))
    };
    let framed = |pt: &str| {
        ctx.c.part_reads(pt, Some("corners")).iter().any(|r| jsr::test(r"^--radius-(?:container|element)$", "", &r.token) && rest(&r.when))
            && ctx.c.part_reads(pt, Some("background")).iter().any(|r| rest(&r.when))
            && !contains(ctx, pt).is_empty()
    };
    let at_rest = |pt: &str, k: &str| -> Vec<String> { at(ctx, pt).get(k).and_then(|m| m.as_object()).map(|m| m.iter().filter(|(s, _)| !s.contains(':')).map(|(_, v)| js_str(Some(v))).collect()).unwrap_or_default() };
    let selected_only = selected_boxes(ctx);
    let label_box = |pt: &str| {
        !selected_only.iter().any(|x| x == pt)
            && at_rest(pt, "display").iter().any(|v| jsr::test(r"^inline-(?:flex|block)$", "", jsr::trim(v)))
            && at_rest(pt, "padding-inline").iter().chain(at_rest(pt, "padding").iter()).any(|v| !jsr::test(r"^\s*0(?:px)?\s*$", "", v))
            && ctx.c.part_reads(pt, Some("background")).iter().any(|r| rest(&r.when))
    };
    let fixed_line = |pt: &str| {
        at(ctx, pt).iter().any(|(k, v)| {
            jsr::test(r"^border(-[a-z-]+)?-width$", "", k)
                && v.as_object().map_or(false, |o| o.iter().any(|(sel, w)| {
                    let w = js_str(Some(w));
                    !sel.contains(':') && !jsr::test(r"^\s*0(?:px)?\s*$", "", &w) && !w.contains("var(")
                }))
        })
    };
    let fams = families();
    let mut candidates: Vec<String> = vec![];
    let mut add = |x: String| {
        if !candidates.contains(&x) {
            candidates.push(x);
        }
    };
    for x in fams.get("containers").cloned().unwrap_or_default() {
        add(x);
    }
    for x in fams.get("menus").cloned().unwrap_or_default() {
        add(x);
    }
    for pt in map_keys(ctx) {
        if layered(&pt) || framed(&pt) || label_box(&pt) || fixed_line(&pt) || ctx.c.part_reads(&pt, Some("shadow")).iter().any(|r| r.token.starts_with("--shadow-") && rest(&r.when)) {
            add(pt);
        }
    }
    candidates
        .into_iter()
        .filter(|pt| {
            !ctx.c.part_reads(pt, Some("border")).iter().any(|r| {
                (r.token == "--border-width" || r.token.starts_with("--color-border")) && {
                    let props = r.props.clone();
                    props.iter().any(|p| !jsr::test(r"^border-(top|bottom|left|right|(inline|block)(-(start|end))?)-", "", p))
                }
            })
        })
        .collect()
}

/// `blurScaled(shadow, f)`: the shadow with each layer's blur times `f`,
/// or none when no layer has one.
pub fn blur_scaled(shadow: &str, f: f64) -> Option<String> {
    let layers = jsr::split(r",(?![^(]*\))", "", shadow);
    let mut changed = false;
    let mut out: Vec<String> = vec![];
    for layer in layers {
        let mut depth = 0i32;
        let mut count = 0;
        let mut res = String::new();
        let mut last = 0usize;
        let found: Vec<(usize, String)> = jsr::re(r"[()]|-?\d*\.?\d+(?:px|rem|em)?(?![\w.%])", "").find_iter(&layer).map(|m| (m.range().start, layer[m.range()].to_string())).collect();
        for (idx, tok) in found {
            if tok == "(" {
                depth += 1;
            } else if tok == ")" {
                depth -= 1;
            } else if depth == 0 && (jsr::test(r"^-?\d", "", &tok) || jsr::test(r"^-?\.", "", &tok)) {
                let before = layer[..idx].chars().last();
                if idx == 0 || before.map_or(true, jsr::is_ws) {
                    count += 1;
                    if count == 3 {
                        if let Some(n) = jsr::exec(r"^(-?\d*\.?\d+)(px|rem|em)?$", "", &tok) {
                            let unit = n[2].clone().unwrap_or_else(|| "px".into());
                            let v = number(n[1].as_deref().unwrap()) * f;
                            let digits = if unit == "px" { 2 } else { 3 };
                            res.push_str(&layer[last..idx]);
                            res.push_str(&format!("{}{unit}", num(number(&crate::commands::theme_build::fmt::to_fixed(v, digits)))));
                            last = idx + tok.len();
                            changed = true;
                        }
                    }
                }
            }
        }
        res.push_str(&layer[last..]);
        out.push(res);
    }
    if changed {
        Some(out.join(","))
    } else {
        None
    }
}

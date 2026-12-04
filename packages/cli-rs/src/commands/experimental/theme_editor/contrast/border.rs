//! `borderContrastProblems`: a border color the theme sets below 3:1
//! against what the border sits on, where the base theme's was not as low.

use super::super::css_color::{alpha_of, is_color_value, parse_color, ratio, split_top};
use super::super::jsr;
use super::super::types::{Resolved, ThemeData};
use super::*;
use crate::discovery::package_manager::quote_command_argument;

/// The sides each count of colors names, as CSS gives them out.
fn side_names(n: usize) -> Vec<Vec<&'static str>> {
    match n {
        4 => vec![vec!["top"], vec!["right"], vec!["bottom"], vec!["left"]],
        3 => vec![vec!["top"], vec!["right", "left"], vec!["bottom"]],
        2 => vec![vec!["top", "bottom"], vec!["right", "left"]],
        _ => vec![],
    }
}

/// `colorSides(prop, value)`: a box color shorthand's colors as typed, one
/// per side, each with the sides it colors; None for a property that takes
/// one color, or for one value. The second field is the most it takes.
pub fn color_sides(prop: &str, value: &str) -> Option<(Vec<(String, Vec<String>)>, usize)> {
    let max = match prop {
        "border-color" => 4,
        "border-block-color" | "border-inline-color" => 2,
        _ => return None,
    };
    let parts: Vec<String> = split_top(jsr::trim(value), ' ').into_iter().map(|x| jsr::trim(&x).to_string()).filter(|x| !x.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }
    let logical = max == 2 && prop != "border-color";
    let names: Vec<Vec<&str>> = if logical { vec![vec!["start"], vec!["end"]] } else { side_names(parts.len()) };
    Some((parts.into_iter().enumerate().map(|(i, c)| (c, names.get(i).map(|n| n.iter().map(|s| s.to_string()).collect()).unwrap_or_default())).collect(), max))
}

pub fn border_contrast_problems(ctx: &Ctx, data: &ThemeData, res: &Resolved, base: &Value) -> Vec<ThemeProblem> {
    let fix_on = |ground: &str, page: &str, border: Option<&str>| -> Option<String> {
        let p = parse_color(page)?;
        let g0 = parse_color(ground)?;
        let g = over(&g0, alpha_of(ground), &p);
        let b0 = border.filter(|b| !b.is_empty()).and_then(parse_color);
        let Some(b0) = b0 else { return Some(plain_on(&g).to_string()) };
        Some(nearest_reading(&over(&b0, alpha_of(border.unwrap()), &g), &[g], 3.0))
    };
    let control = |t: &str| -> bool {
        let Some(r) = rec(ctx, t) else { return false };
        if r.is_null() {
            return false;
        }
        r["attrs"].as_object().map(|a| a.contains_key("disabled")).unwrap_or(false) || strs(&r["tags"]).iter().any(|g| g == "button" || g == "input" || g == "select")
    };
    let color_of_border = |v: &str| split_top(jsr::trim(v), ' ').into_iter().find(|w| jsr::test(r"^(light-dark|var)\(", "i", w) || is_color_value(w));
    let measure = |border: &str, ground: &str, page: &str| -> Option<f64> {
        let p = parse_color(page)?;
        let g0 = parse_color(ground)?;
        let b0 = parse_color(border)?;
        let g = over(&g0, alpha_of(ground), &p);
        let b = over(&b0, alpha_of(border), &g);
        Some(ratio(&b, &g))
    };
    let mut out: indexmap::IndexMap<String, ThemeProblem> = indexmap::IndexMap::new();
    let mut add = |key: String, text: String, fix: Option<String>| {
        out.entry(key.clone()).or_insert(ThemeProblem::new(key, text, fix));
    };
    let edge = |thing: &str| jsr::replace("-color$", "", thing, "");
    let p_ = super::super::tables::P;
    for m in modes_of(data) {
        let mode = m.as_str();
        let res_in = |v: &str| deep_in_mode(v, mode, 4, false, |r| res_str(res, mode, r));
        let base_in = |v: &str| deep_in_mode(v, mode, 4, false, |r| base_str(base, mode, r));
        let page = res_get(res, mode, "--color-background-body").js();
        let base_page = base_get(base, mode, "--color-background-body").js();
        for (i, x) in data.settings.iter().enumerate() {
            if has(x, "state") || has(x, "when") || (has(x, "mode") && f(x, "mode") != Some(mode)) {
                continue;
            }
            let parts = if has(x, "on") { (*parts_of(ctx, x)).clone() } else { vec![] };
            let thing = f(x, "thing").unwrap_or("undefined");
            let later = data.settings[i + 1..].iter().any(|y| {
                !has(y, "state")
                    && !has(y, "when")
                    && (!has(y, "mode") || f(y, "mode") == Some(mode))
                    && f(y, "source") == f(x, "source")
                    && if f(x, "source") == Some("token") {
                        f(y, "thing") == Some(thing) && !has(y, "on") && !has(x, "on")
                    } else {
                        edge(f(y, "thing").unwrap_or("undefined")) == edge(thing) && {
                            let theirs = parts_of(ctx, y);
                            parts.iter().all(|q| theirs.contains(q))
                        }
                    }
            });
            if later {
                continue;
            }
            if f(x, "source") == Some("token") && !has(x, "on") && jsr::test("^--color-border(-|$)", "", thing) {
                let now_v = res_in(&res_get(res, mode, thing).or_empty().to_string());
                let now = measure(&now_v, &page, &page);
                let was = measure(&base_in(&base_get(base, mode, thing).or_empty().to_string()), &base_page, &base_page);
                if let Some(now) = now {
                    if now < 3.0 && was.map(|w| if w >= 3.0 { w > now } else { now < HAIRLINE_SHOWS }).unwrap_or(true) {
                        let color = fix_on(&page, &page, Some(&now_v));
                        add(format!("border|{thing}|{mode}"), format!("the border {thing} ({now_v}) is {}:1 on the page in {mode} ({page}); a border needs 3:1 to show as an edge", ratio_words(now)), color.map(|c| format!("{p_} set {} {thing} '{c}'{}", data.name, mode_flag(data, mode))));
                    }
                }
                continue;
            }
            if f(x, "source") != Some("property") || !has(x, "on") || !jsr::test("^(border|border-color|outline|outline-color)$", "", thing) {
                continue;
            }
            let xv = value_of(x);
            let per_side = color_sides(thing, &xv);
            let side_colors: Option<Vec<(String, Vec<String>)>> = per_side.as_ref().map(|(c, _)| c.iter().filter(|(col, _)| !jsr::test("^transparent$", "i", col) && alpha_of(col) != 0.0).cloned().collect());
            let color = match &side_colors {
                Some(s) => s.first().map(|c| c.0.clone()),
                None if thing.ends_with("-color") => Some(xv.clone()),
                None => color_of_border(&xv),
            };
            let Some(color) = color.filter(|c| !c.is_empty()) else { continue };
            for tp in parts_of(ctx, x).iter().filter(|q| control(q)).cloned() {
                let own = latest(data).find(|y| !has(y, "state") && !has(y, "when") && (!has(y, "mode") || f(y, "mode") == Some(mode)) && f(y, "source") == Some("property") && f(y, "thing").map(|th| jsr::test("^background(-color)?$", "", th)).unwrap_or(false) && parts_of(ctx, y).contains(&tp));
                let read = ctx.c.part_reads(&tp, Some("background")).into_iter().find(|r| r.when.iter().any(|w| w.is_empty()) && r.props.iter().any(|p| p.starts_with("background")));
                let ground = match (own, &read) {
                    (Some(o), _) => res_in(&value_of(o)),
                    (None, Some(r)) => res_in(&format!("var({})", r.token)),
                    _ => page.clone(),
                };
                let ground_or_page = if ground.is_empty() { page.clone() } else { ground.clone() };
                let entries: Vec<(String, Vec<String>)> = side_colors.clone().unwrap_or_else(|| vec![(color.clone(), vec![])]);
                let mut measured: Vec<(String, Vec<String>, Option<f64>)> = entries
                    .into_iter()
                    .map(|(col, sides)| {
                        let c = res_in(&col);
                        let r = measure(&c, &ground_or_page, &page);
                        (c, sides, r)
                    })
                    .collect();
                measured.sort_by(|a, b| a.2.unwrap_or(f64::INFINITY).partial_cmp(&b.2.unwrap_or(f64::INFINITY)).unwrap_or(std::cmp::Ordering::Equal));
                let border = measured[0].0.clone();
                let now = measured[0].2;
                let faint_sides: Vec<&str> = ["top", "right", "bottom", "left", "start", "end"].into_iter().filter(|side| measured.iter().any(|y| y.0 == border && y.1.iter().any(|s| s == side))).collect();
                let which = |list: &[&str]| if list.len() > 1 { format!("{} and {}", list[..list.len() - 1].join(", "), list[list.len() - 1]) } else { list[0].to_string() };
                let edge_words = if side_colors.is_some() && !faint_sides.is_empty() { format!("the {} border{}", which(&faint_sides), if faint_sides.len() > 1 { "s" } else { "" }) } else { "the border".to_string() };
                let b_reads: Vec<_> = ctx.c.part_reads(&tp, Some("border")).into_iter().filter(|r| r.props.iter().any(|p| jsr::test("border.*color|^border$", "", p))).collect();
                let b_token = b_reads.iter().find(|r| r.when.iter().any(|w| w.is_empty())).or(b_reads.first()).map(|r| r.token.clone()).unwrap_or_else(|| "--color-border".into());
                let was_ground = match &read {
                    Some(r) => {
                        let g = base_in(&format!("var({})", r.token));
                        if g.is_empty() {
                            base_page.clone()
                        } else {
                            g
                        }
                    }
                    None => base_page.clone(),
                };
                let was = measure(&base_in(&format!("var({b_token})")), &was_ground, &base_page);
                let theme_was = measure(&res_in(&format!("var({b_token})")), &ground_or_page, &page);
                if let Some(now) = now {
                    if now < 3.0 && was.map(|w| w > now).unwrap_or(true) && theme_was.map(|w| w > now + 0.005).unwrap_or(true) {
                        let fixed = fix_on(&ground_or_page, &page, Some(&border));
                        let fix_value = match (&fixed, &per_side) {
                            (Some(fx), Some((cols, _))) => Some(cols.iter().map(|(col, _)| if res_in(col) == border && !jsr::test("^transparent$", "i", col) { fx.clone() } else { col.clone() }).collect::<Vec<_>>().join(" ")),
                            _ => fixed.clone(),
                        };
                        let prop = if thing.ends_with("-color") { thing.to_string() } else { format!("{}-color", jsr::replace("^(border|outline).*$", "", thing, "$1")) };
                        add(
                            format!("border|{thing}|{tp}|{mode}"),
                            format!(
                                "{edge_words} on {tp} ({border}) {} {}:1 on its {} in {mode}; a border needs 3:1 to show as an edge",
                                if side_colors.is_some() && faint_sides.len() > 1 { "are" } else { "is" },
                                ratio_words(now),
                                if !ground.is_empty() && ground != page { format!("background {ground}") } else { format!("page {page}") }
                            ),
                            fix_value.filter(|v| !v.is_empty()).map(|v| format!("{p_} set {} {prop} {} --on {tp}{}{}", data.name, quote_command_argument(&v), if has(x, "only") && f(x, "on") == Some(tp.as_str()) { " --only" } else { "" }, mode_flag(data, mode))),
                        );
                        break;
                    }
                }
            }
        }
    }
    out.into_values().collect()
}

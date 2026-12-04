//! `layerTextProblems`: a text token set on a bar also reaches the menus
//! and popovers its items open, drawn on the popover fill there.

use super::super::css_color::{alpha_of, hex, parse_color, ratio, Rgb};
use super::super::types::{Resolved, ThemeData};
use super::*;

const FILL: &str = "--color-background-popover";

struct Found {
    tok: String,
    m: String,
    parts: Vec<String>,
    text: Rgb,
    fill: Rgb,
    r: f64,
}

pub fn layer_text_problems(ctx: &Ctx, data: &ThemeData, res: &Resolved) -> Vec<ThemeProblem> {
    let map = &ctx.c.map;
    if !super::super::jsv::truthy(map.get("popover")) {
        return vec![];
    }
    let modes = modes_of(data);
    let mut bars: std::collections::HashSet<String> = Default::default();
    for h in map.keys() {
        let rows = bar_rows(ctx, h);
        if !rows.is_empty() {
            bars.insert(h.clone());
            bars.extend(rows);
        }
    }
    let in_mode = |v: &str, m: &str| deep_in_mode(v, m, 4, false, |r| res_str(res, m, r));
    let in_scope = |on: &str, tok: &str, m: &str| {
        let set = latest(data).find(|y| f(y, "source") == Some("token") && f(y, "thing") == Some(tok) && f(y, "on") == Some(on) && !has(y, "state") && !has(y, "when") && (!has(y, "mode") || f(y, "mode") == Some(m)));
        in_mode(&set.map(value_of).unwrap_or_else(|| format!("var({tok})")), m)
    };
    let mut found: indexmap::IndexMap<String, Found> = indexmap::IndexMap::new();
    for x in &data.settings {
        if f(x, "source") != Some("token") || !has(x, "on") || has(x, "state") || has(x, "when") || has(x, "only") {
            continue;
        }
        let thing = f(x, "thing").unwrap_or("undefined");
        if !super::super::jsr::test(r"^--color-(?:text|icon)-[\w-]+$", "", thing) || super::super::jsr::test(r"^--color-(?:text|icon)-disabled$", "", thing) {
            continue;
        }
        let on = f(x, "on").unwrap();
        if parts_of(ctx, x).iter().any(|p| p == "popover") || !bars.contains(on) {
            continue;
        }
        for m in &modes {
            let m = m.as_str();
            if has(x, "mode") && f(x, "mode") != Some(m) {
                continue;
            }
            let on_popover = data.settings.iter().any(|y| f(y, "source") == Some("token") && f(y, "thing") == Some(thing) && !has(y, "state") && !has(y, "when") && (!has(y, "mode") || f(y, "mode") == Some(m)) && parts_of(ctx, y).iter().any(|p| p == "popover"));
            if on_popover {
                continue;
            }
            let page = page_or_plain(&in_mode("var(--color-background-body)", m), m);
            let fill_value = in_scope(on, FILL, m);
            let text_value = in_scope(on, thing, m);
            let (Some(fill_rgb), Some(text_rgb)) = (parse_color(&fill_value), parse_color(&text_value)) else { continue };
            if alpha_of(&fill_value) < 1.0 {
                continue;
            }
            let fill = over(&fill_rgb, 1.0, &page);
            let text = over(&text_rgb, alpha_of(&text_value), &fill);
            let r = ratio(&text, &fill);
            if r >= 4.5 {
                continue;
            }
            let key = format!("layer-text|{thing}|{m}");
            match found.get_mut(&key) {
                Some(seen) => {
                    if !seen.parts.iter().any(|p| p == on) {
                        seen.parts.push(on.to_string());
                    }
                    if r < seen.r {
                        seen.text = text;
                        seen.fill = fill;
                        seen.r = r;
                    }
                }
                None => {
                    found.insert(key, Found { tok: thing.to_string(), m: m.to_string(), parts: vec![on.to_string()], text, fill, r });
                }
            }
        }
    }
    found
        .into_iter()
        .map(|(key, fd)| {
            let elsewhere = parse_color(&in_mode(&format!("var({})", fd.tok), &fd.m));
            let value = match elsewhere {
                Some(e) if ratio(&over(&e, 1.0, &fd.fill), &fd.fill) >= 4.5 => hex(&e),
                _ => nearest_reading(&fd.text, &[fd.fill], 4.5),
            };
            ThemeProblem::new(
                key,
                format!(
                    "a menu or popover opened from {}{} draws its {} ({}) on the popover fill ({}): {}:1 in {}; text needs 4.5:1",
                    fd.parts.iter().take(3).cloned().collect::<Vec<_>>().join(", "),
                    if fd.parts.len() > 3 { format!(" and {} more", fd.parts.len() - 3) } else { String::new() },
                    fd.tok,
                    hex(&fd.text),
                    hex(&fd.fill),
                    ratio_words(fd.r),
                    fd.m
                ),
                Some(format!("{} set {} {} '{value}' --on overlays{}", super::super::tables::P, data.name, fd.tok, mode_flag(data, &fd.m))),
            )
        })
        .collect()
}

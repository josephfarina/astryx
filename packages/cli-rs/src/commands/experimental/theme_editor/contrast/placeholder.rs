//! `placeholderProblems`: loading placeholders (the parts that paint
//! --color-skeleton) a person cannot see at their pulse's peak.

use super::super::css_color::{alpha_of, hex, parse_color, ratio, Rgb};
use super::super::types::{Resolved, ThemeData};
use super::*;
use super::super::err::R;
use crate::commands::theme_build::palette::color::{oklab_coordinates, oklab_coordinates_to_hex};

/// The peak opacity Core's loading placeholder pulses to.
const PLACEHOLDER_PEAK: f64 = 0.925;
/// The contrast under which a placeholder at that peak cannot be told from
/// what it sits on.
const PLACEHOLDER_SHOWS: f64 = 1.2;
const TOKEN: &str = "--color-skeleton";

pub fn placeholder_problems(ctx: &Ctx, data: &ThemeData, res: &Resolved, base: &Value) -> R<Vec<ThemeProblem>> {
    let parts: Vec<String> = ctx.c.map.keys().filter(|q| ctx.c.part_reads(q, Some("background")).iter().any(|r| r.token == TOKEN)).cloned().collect();
    if parts.is_empty() {
        return Ok(vec![]);
    }
    let modes = modes_of(data);
    let mut out = vec![];
    for m in &modes {
        let m = m.as_str();
        let v = res_get(res, m, TOKEN).or_empty().to_string();
        let c0 = parse_color(&v);
        let page = parse_color(res_get(res, m, "--color-background-body").or_empty());
        let surface = parse_color(res_get(res, m, "--color-background-surface").or_empty());
        let (Some(c0), Some(page)) = (c0, page) else { continue };
        let grounds: Vec<Rgb> = std::iter::once(page).chain(surface).collect();
        let a = alpha_of(&v) * PLACEHOLDER_PEAK;
        let worst = |c: &Rgb| grounds.iter().map(|g| ratio(&over(c, a, g), g)).fold(f64::INFINITY, f64::min);
        let r = worst(&c0);
        if r >= PLACEHOLDER_SHOWS {
            continue;
        }
        let same = [TOKEN, "--color-background-body", "--color-background-surface"].iter().all(|k| res_get(res, m, k).js() == base_get(base, m, k).js());
        let what = format!("the loading placeholder ({}, {TOKEN} {v}) is {}:1 on the page{} in {m} at its brightest", parts.iter().take(3).cloned().collect::<Vec<_>>().join(", "), ratio_words(r), if surface.is_some() { " or a surface" } else { "" });
        if same {
            out.push(ThemeProblem::new(format!("placeholder|{m}"), format!("the base theme's {}, so it barely shows; the base theme draws it so", &what[4..]), None));
            continue;
        }
        let [l0, ca, cb] = oklab_coordinates(&hex(&c0));
        let mut grays: Vec<(String, f64)> = family_ramp_neutral(ctx, data, base, m)?
            .into_iter()
            .filter(|x| parse_color(x).is_some())
            .map(|x| {
                let [l, a1, b1] = oklab_coordinates(&x);
                let d = crate::js::jsmath::hypot(&[l - l0, a1 - ca, b1 - cb]);
                (x, d)
            })
            .collect();
        grays.sort_by(|p, q| p.1.partial_cmp(&q.1).unwrap_or(std::cmp::Ordering::Equal));
        let mut fix: Option<String> = grays.iter().find(|g| worst(&parse_color(&g.0).unwrap()) >= PLACEHOLDER_SHOWS).map(|g| g.0.clone());
        let away = if plain_on(&page) == "#000000" { -1.0 } else { 1.0 };
        let mut i = 1;
        while i <= 100 && fix.is_none() {
            let shade = oklab_coordinates_to_hex([(l0 + (away * i as f64) / 200.0).min(1.0).max(0.0), ca, cb]);
            if let Some(c) = parse_color(&shade) {
                if worst(&c) >= PLACEHOLDER_SHOWS {
                    fix = Some(shade);
                }
            }
            i += 1;
        }
        out.push(ThemeProblem::new(
            format!("placeholder|{m}"),
            format!("{what}; a placeholder needs {}:1 to show", num(PLACEHOLDER_SHOWS)),
            fix.map(|fx| format!("{} set {} {TOKEN} '{fx}'{}", super::super::tables::P, data.name, if modes.len() > 1 { format!(" --mode {m}") } else { String::new() })),
        ));
    }
    Ok(out)
}

/// `Object.values(familyRamp(cwd, slug, data, base, 'neutral')?.[m] ?? {})`.
fn family_ramp_neutral(ctx: &Ctx, data: &ThemeData, base: &Value, m: &str) -> R<Vec<String>> {
    Ok(family_ramp(ctx, data, base, "neutral")?.and_then(|r| r.get(m).and_then(|x| x.as_object()).map(|x| x.values().map(|v| super::super::jsv::string(Some(v))).collect())).unwrap_or_default())
}

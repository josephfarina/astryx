//! `trackContrastProblems`: a value a part draws on a track (a progress
//! bar's fill, a slider's thumb) below 3:1 against the track.

use super::super::css_color::{alpha_of, hex, parse_color, ratio, split_top, Rgb};
use super::super::jsr;
use super::super::types::{Resolved, ThemeData};
use super::*;

/// A color read: its RGB, alpha and value.
struct Paint {
    rgb: Rgb,
    alpha: f64,
}

pub fn track_contrast_problems(ctx: &Ctx, data: &ThemeData, res: &Resolved, base: &Value) -> Vec<ThemeProblem> {
    let map = &ctx.c.map;
    let component = |q: &str| ctx.project.target(q).and_then(|t| t.get("component").and_then(|c| c.as_str()).map(String::from));
    let holders = |q: &str| -> Vec<String> { map.keys().filter(|h| holds(ctx, h, q)).cloned().collect() };
    let fill_read = |q: &str| -> Option<(String, Option<String>)> {
        let reads: Vec<_> = ctx.c.part_reads(q, Some("background")).into_iter().filter(|r| !r.token.is_empty() && r.props.iter().any(|p| jsr::test("^background(-color)?$", "", p))).collect();
        if let Some(rest) = reads.iter().find(|r| r.when.iter().any(|w| w.is_empty())) {
            return Some((rest.token.clone(), None));
        }
        let cond_re = r"^[\w-]+=[\w-]+$";
        let first = reads.iter().find(|r| r.when.iter().any(|w| jsr::test(cond_re, "", w)))?;
        let cond = first.when.iter().find(|w| jsr::test(cond_re, "", w))?;
        Some((first.token.clone(), Some(cond.replacen('=', ":", 1))))
    };
    let fill_token = |q: &str| fill_read(q).map(|r| r.0);
    let components = base.get("components");
    // `colorOn(token, t, m, tokens, own, blocks)`.
    let color_on = |token: &str, tp: &str, m: &str, tokens: &dyn Fn(&str) -> Option<String>, own: Option<&indexmap::IndexMap<String, indexmap::IndexMap<String, String>>>| -> Option<Paint> {
        let around: Vec<String> = std::iter::once(tp.to_string()).chain(holders(tp)).collect();
        let mut v = format!("var({token})");
        for _ in 0..6 {
            if let Some(g) = jsr::exec(r"^light-dark\((.*)\)$", "is", jsr::trim(&v)) {
                let halves = split_top(g[1].as_deref().unwrap_or(""), ',');
                if halves.len() == 2 {
                    v = jsr::trim(&halves[if m == "light" { 0 } else { 1 }]).to_string();
                }
            }
            let Some(r) = jsr::group(r"^var\(\s*(--[\w-]+)\s*(?:,[^)]*)?\)$", "", jsr::trim(&v), 1) else { break };
            let self_ref = format!("var({r})");
            let scoped = around.iter().filter_map(|a| {
                // `own?.[a]?.[ref] ?? blocks?.[a]?.base?.[ref] ?? (a block with it as a string)?.[ref]`
                if let Some(x) = own.and_then(|o| o.get(a)).and_then(|o| o.get(&r)) {
                    return Some(Value::String(x.clone()));
                }
                let blocks = components.and_then(|c| c.get(a));
                if let Some(x) = blocks.and_then(|b| b.get("base")).and_then(|b| b.get(&r)).filter(|x| !x.is_null()) {
                    return Some(x.clone());
                }
                blocks.and_then(|b| b.as_object()).and_then(|o| o.values().find(|b| b.is_object() && b.get(&r).map(|x| x.is_string()).unwrap_or(false))).and_then(|b| b.get(&r)).cloned()
            }).find(|x| x.as_str().map(|s| s != self_ref).unwrap_or(false));
            v = match scoped {
                Some(Value::String(s)) => s,
                _ => tokens(&r).unwrap_or_default(),
            };
        }
        let rgb = parse_color(jsr::trim(&v))?;
        Some(Paint { rgb, alpha: alpha_of(&v) })
    };
    let own_fill = |q: &str, m: &str, when: Option<&str>| -> Option<Paint> {
        let sets: Vec<_> = latest(data).filter(|x| !has(x, "state") && (!has(x, "when") || (when.is_some() && f(x, "when") == when)) && (!has(x, "mode") || f(x, "mode") == Some(m)) && f(x, "source") == Some("property") && f(x, "thing").map(|th| jsr::test("^background(-color)?$", "", th)).unwrap_or(false) && parts_of(ctx, x).iter().any(|p| p == q)).collect();
        let hit = sets.iter().find(|x| has(x, "when")).or(sets.first())?;
        let hv = value_of(hit);
        let one = match jsr::exec(r"^light-dark\((.*)\)$", "is", jsr::trim(&hv)) {
            Some(g) => jsr::trim(split_top(g[1].as_deref().unwrap_or(""), ',').get(if m == "light" { 0 } else { 1 }).map(|s| s.as_str()).unwrap_or("")).to_string(),
            None => jsr::trim(&hv).to_string(),
        };
        let v = match jsr::group(r"^var\(\s*(--[\w-]+)", "", &one, 1) {
            Some(r) => res_str(res, m, &r).unwrap_or_default(),
            None => one,
        };
        let rgb = parse_color(&v)?;
        Some(Paint { rgb, alpha: alpha_of(&v) })
    };
    let mut out = vec![];
    let own = &res.parts;
    let p_ = super::super::tables::P;
    for track in map.keys().filter(|q| q.ends_with("-track")) {
        if ctx.project.target(track).is_none() {
            continue;
        }
        let Some(track_token) = fill_token(track).filter(|x| !x.is_empty()) else { continue };
        let hs = holders(track);
        let mut cands: indexmap::IndexSet<String> = contains(ctx, track).into_iter().collect();
        for h in &hs {
            cands.extend(contains(ctx, h));
        }
        let fills: Vec<String> = cands.into_iter().filter(|fl| fl != track && !fl.ends_with("-track") && !hs.contains(fl) && component(fl).is_some() && component(fl) == component(track) && fill_token(fl).map(|x| !x.is_empty()).unwrap_or(false)).collect();
        for fill in fills {
            let fill_tok = fill_token(&fill).unwrap();
            let fill_when = fill_read(&fill).and_then(|r| r.1);
            let track_when = fill_read(track).and_then(|r| r.1);
            for m in modes_of(data) {
                let mode = m.as_str();
                let page = parse_color(&res_get(res, mode, "--color-background-body").js());
                let base_page = parse_color(&base_get(base, mode, "--color-background-body").js());
                let res_tok = |k: &str| res_str(res, mode, k);
                let base_tok = |k: &str| base_str(base, mode, k);
                let tr = own_fill(track, mode, track_when.as_deref()).or_else(|| color_on(&track_token, track, mode, &res_tok, Some(own)));
                let fi = own_fill(&fill, mode, fill_when.as_deref()).or_else(|| color_on(&fill_tok, &fill, mode, &res_tok, Some(own)));
                let btr = color_on(&track_token, track, mode, &base_tok, None);
                let bfi = color_on(&fill_tok, &fill, mode, &base_tok, None);
                let (Some(tr), Some(fi), Some(page)) = (tr, fi, page) else { continue };
                let inside = holds(ctx, track, &fill);
                let reads = |fp: &Paint, tp: &Paint, pg: &Rgb| -> f64 {
                    let g = over(&tp.rgb, tp.alpha, pg);
                    let on_track = ratio(&over(&fp.rgb, fp.alpha, &g), &g);
                    if inside {
                        on_track
                    } else {
                        on_track.max(ratio(&over(&fp.rgb, fp.alpha, pg), pg))
                    }
                };
                let ground = over(&tr.rgb, tr.alpha, &page);
                let now = reads(&fi, &tr, &page);
                let was = match (&btr, &bfi, &base_page) {
                    (Some(b1), Some(b2), Some(bp)) => Some(reads(b2, b1, bp)),
                    _ => None,
                };
                if now >= 3.0 || was.map(|w| w <= now).unwrap_or(false) {
                    continue;
                }
                let gray_tinted = data.settings.iter().any(|x| f(x, "source") == Some("dial") && f(x, "thing") == Some("neutral") && !has(x, "on"));
                let track_moved = own_fill(track, mode, track_when.as_deref()).is_some() || data.settings.iter().any(|x| f(x, "source") == Some("token") && f(x, "thing") == Some(track_token.as_str()) && !has(x, "state") && (!has(x, "mode") || f(x, "mode") == Some(mode))) || (!gray_tinted && btr.as_ref().map(|b| hex(&b.rgb) != hex(&tr.rgb)).unwrap_or(true));
                let fill_ground = if inside { ground } else { page };
                let color = if track_moved {
                    nearest_reading(&ground, &[over(&fi.rgb, fi.alpha, &ground)], 3.0)
                } else {
                    let mut gs = vec![ground];
                    if !inside {
                        gs.push(fill_ground);
                    }
                    nearest_reading(&over(&fi.rgb, fi.alpha, &ground), &gs, 3.0)
                };
                let w = if track_moved { track_when.clone() } else { fill_when.clone() };
                out.push(ThemeProblem::new(
                    format!("track|{track}|{fill}|{mode}"),
                    format!("the {fill} ({}) is {}:1 on the {track} ({}){} in {mode}; a value drawn on a track needs 3:1 to be read", hex(&fi.rgb), ratio_words(now), hex(&ground), if inside { "" } else { " and no better on the page" }),
                    Some(format!("{p_} set {} background-color '{color}' --on {}{}{}", data.name, if track_moved { track.as_str() } else { fill.as_str() }, w.map(|w| format!(" --when {w}")).unwrap_or_default(), mode_flag(data, mode))),
                ));
            }
        }
    }
    out
}

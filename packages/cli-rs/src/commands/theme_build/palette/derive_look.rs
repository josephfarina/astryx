//! Port of `api/theme/palette/generate/derive-look.mjs`: the colors a
//! palette derives beyond its own families (Core's category colors, the
//! chart colors, the status roles a theme leaves unset, the code colors),
//! and the seeds of the hues they grow from.

use super::color::*;
use super::generator::perceptual_delta;
use super::shade::{js_cmp, js_num, pcolor, Shade, Token};
use crate::js::jsmath;
use indexmap::IndexMap;

const TINT_LIGHT: [f64; 2] = [70.0, 95.0];
const TINT_DARK: [f64; 2] = [10.0, 35.0];
/// Core's category hues; gray is the neutral family's.
pub const CATEGORY_HUES: [&str; 10] = ["red", "orange", "yellow", "green", "teal", "cyan", "blue", "purple", "pink", "gray"];
/// The chart's series hues, in Core's series order.
pub const CHART_SERIES: [&str; 10] = ["blue", "orange", "purple", "green", "pink", "cyan", "red", "teal", "brown", "indigo"];
/// Each chart scale and the family it is drawn from.
pub const CHART_SCALES: [(&str, &str); 9] = [
    ("blue", "blue"),
    ("shamrock", "green"),
    ("orange", "orange"),
    ("pink", "pink"),
    ("purple", "purple"),
    ("red", "red"),
    ("teal", "teal"),
    ("yellow", "yellow"),
    ("gray", "neutral"),
];
const SCALE_STOPS: [f64; 5] = [92.0, 75.0, 55.0, 35.0, 15.0];
/// The seed each derived hue grows from.
pub const HUE_SEEDS: [(&str, &str); 11] = [
    ("red", "#d62830"),
    ("orange", "#d57113"),
    ("yellow", "#f8c723"),
    ("green", "#358a3a"),
    ("teal", "#0c7365"),
    ("cyan", "#0c6f82"),
    ("blue", "#0074e2"),
    ("purple", "#980fb2"),
    ("pink", "#b10e69"),
    ("brown", "#965E03"),
    ("indigo", "#6F8AFF"),
];

pub fn hue_seed(id: &str) -> Option<&'static str> {
    HUE_SEEDS.iter().find(|(k, _)| *k == id).map(|(_, v)| *v)
}

const BACKGROUND: [f64; 2] = [85.0, 25.0];
const BORDER: [f64; 2] = [80.0, 65.0];
const ICON: [f64; 2] = [25.0, 75.0];
const TEXT_STOPS: [f64; 2] = [25.0, 80.0];
const GRAY_BACKGROUND: [f64; 2] = [90.0, 20.0];
const GRAY_BORDER: [f64; 2] = [85.0, 15.0];
const GRAY_ICON: [f64; 2] = [30.0, 65.0];
const GRAY_TEXT: [f64; 2] = [10.0, 85.0];
const TEXT: f64 = 4.5;
const NON_TEXT: f64 = 3.0;
const ALIKE: f64 = 2.0;
const TINT_ALIKE: f64 = 1.5;
const GRAY_CHROMA: f64 = 0.02;

fn side(m: &str) -> usize {
    if m == "light" {
        0
    } else {
        1
    }
}

/// `Math.min(...xs)`.
pub fn min_of(xs: impl IntoIterator<Item = f64>) -> f64 {
    xs.into_iter().fold(f64::INFINITY, js_min)
}

/// `Math.max(...xs)`.
pub fn max_of(xs: impl IntoIterator<Item = f64>) -> f64 {
    xs.into_iter().fold(f64::NEG_INFINITY, js_max)
}

fn strength(color: &str) -> f64 {
    let o = hex_to_oklch(color);
    let most = max_oklch_chroma(o.h, o.l);
    if most > 0.0 {
        js_min(1.0, o.c / most)
    } else {
        0.0
    }
}

fn strength_scale(accent: Option<&str>) -> f64 {
    let mut core: Vec<f64> = HUE_SEEDS.iter().map(|(_, s)| strength(s)).collect();
    core.sort_by(|a, b| js_cmp(a - b));
    let median = core[core.len() / 2];
    match accent {
        Some(a) if !a.is_empty() && hex_to_oklch(a).c >= GRAY_CHROMA && median > 0.0 => {
            js_round(js_min(1.2, js_max(0.25, strength(a) / median)) * 20.0) / 20.0
        }
        _ => 1.0,
    }
}

/// `lookSeeds(accent, neutral)`.
pub fn look_seeds(accent: Option<&str>, neutral: Option<&str>) -> IndexMap<String, String> {
    let scale = strength_scale(accent);
    let lean = hue_lean(accent, neutral);
    HUE_SEEDS
        .iter()
        .map(|(h, s)| {
            let o = hex_to_oklch(s);
            (h.to_string(), oklch_clamped_hex(o.l, o.c * scale, lean(o.h)))
        })
        .collect()
}

const LEAN_TO_ACCENT: f64 = 10.0;
const LEAN_TO_NEUTRAL: f64 = 6.0;

fn hue_lean(accent: Option<&str>, neutral: Option<&str>) -> impl Fn(f64) -> f64 {
    let toward = |c: Option<&str>, share: f64, most: f64| -> Option<(f64, f64, f64)> {
        let c = c.filter(|c| !c.is_empty())?;
        let o = hex_to_oklch(c);
        if o.c < GRAY_CHROMA {
            return None;
        }
        Some((o.h, share, most))
    };
    let a = toward(accent, 0.15, LEAN_TO_ACCENT);
    let n = toward(neutral, 0.1, LEAN_TO_NEUTRAL);
    let apply = |t: Option<(f64, f64, f64)>, hue: f64| -> f64 {
        match t {
            None => 0.0,
            Some((h, share, most)) => {
                let gap = js_rem(h - hue + 540.0, 360.0) - 180.0;
                js_max(-most, js_min(most, gap * share))
            }
        }
    };
    move |hue| js_rem(js_round(hue + apply(a, hue) + apply(n, hue)) + 360.0, 360.0)
}

/// `tintStops(accent)`.
pub fn tint_stops(accent: Option<&str>) -> [f64; 2] {
    let Some(a) = accent.filter(|a| !a.is_empty()) else { return BACKGROUND };
    if hex_to_oklch(a).c < GRAY_CHROMA {
        return BACKGROUND;
    }
    let l = hex_to_oklch(a).l;
    if strength_scale(Some(a)) >= 1.1 || l < 0.4 {
        return [80.0, 30.0];
    }
    if l > 0.8 {
        return [90.0, 20.0];
    }
    BACKGROUND
}

/// `isLookFamily(family)`.
pub fn is_look_family(family: &crate::json::Value) -> bool {
    let Some(f) = family.as_object() else { return false };
    let core = f.get("id").and_then(|v| v.as_str()).and_then(hue_seed);
    let (Some(core), Some(seed)) = (core, f.get("seed").and_then(|v| v.as_str())) else { return false };
    if !f.keys().all(|k| ["id", "name", "seed"].contains(&k.as_str())) {
        return false;
    }
    let Ok(a) = try_hex_to_oklch(seed) else { return false };
    let b = hex_to_oklch(core);
    let turn = (js_rem(a.h - b.h + 540.0, 360.0) - 180.0).abs();
    let slack = 2.0 + LEAN_TO_ACCENT + LEAN_TO_NEUTRAL + (jsmath::atan2(0.004, js_max(a.c, 1e-6)) * 180.0) / std::f64::consts::PI;
    (a.l - b.l).abs() < 0.02 && (turn < slack || a.c < GRAY_CHROMA)
}

/// A family's shades by id, as a candidate's palette holds them.
pub type Palette = crate::json::Value;

fn has_family(palette: &Palette, id: &str) -> bool {
    super::shade::truthy(palette.get(id))
}

/// What `deriveLookColors` reads.
pub struct LookInput<'a> {
    pub palette: &'a Palette,
    pub accent: Option<String>,
    pub stops: Vec<f64>,
    pub modes: Vec<&'static str>,
    pub text: &'a dyn Fn(&str) -> Vec<String>,
    pub grounds: &'a dyn Fn(&str) -> Vec<String>,
    pub wanted: &'a dyn Fn(&str) -> bool,
    pub shown: Vec<&'static str>,
}

/// `DerivedLook`.
pub struct DerivedLook {
    pub tokens: IndexMap<String, Token>,
    pub badges: &'static str,
    pub chart: &'static str,
    pub limits: Vec<String>,
    pub moved: Vec<String>,
    pub alike: bool,
    pub unread: bool,
}

#[derive(Clone)]
struct Badge {
    fill: Shade,
    ink: (Shade, f64),
    icon: (Shade, f64),
}

fn both_modes(modes: &[&'static str], mut f: impl FnMut(&'static str) -> Shade) -> (Shade, Shade) {
    let pick = |m: &'static str| if modes.contains(&m) { m } else { modes[0] };
    let l = f(pick("light"));
    let d = f(pick("dark"));
    (l, d)
}

fn sorted_stops(stops: &[f64]) -> Vec<f64> {
    let mut s = stops.to_vec();
    s.sort_by(|a, b| js_cmp(a - b));
    s
}

/// `sorted.reduce((best, s) => |s-n| < |best-n| ? s : best, sorted[0])`.
fn near_in(sorted: &[f64], n: f64) -> f64 {
    let mut best = sorted[0];
    for &s in sorted {
        if (s - n).abs() < (best - n).abs() {
            best = s;
        }
    }
    best
}

fn shade_at(palette: &Palette, id: &str, m: &str, stop: f64) -> Shade {
    Shade::new(stop, pcolor(palette, id, m, stop))
}

/// `deriveLookColors(input)`.
pub fn derive_look_colors(input: &LookInput) -> DerivedLook {
    let palette = input.palette;
    let modes = &input.modes;
    let shown = &input.shown;
    let tint = tint_stops(input.accent.as_deref());
    let mut out = DerivedLook { tokens: IndexMap::new(), badges: "none", chart: "none", limits: vec![], moved: vec![], alike: false, unread: false };
    let sorted = sorted_stops(&input.stops);
    let near = |n: f64| near_in(&sorted, n);
    let at = |id: &str, m: &str, stop: f64| shade_at(palette, id, m, stop);
    let outward = |m: &str, s0: f64| -> Vec<f64> {
        let mut v = sorted.clone();
        let light = m == "light";
        v.sort_by(|a, b| {
            let d = (a - s0).abs() - (b - s0).abs();
            js_cmp(if d != 0.0 { d } else if light { a - b } else { b - a })
        });
        v
    };
    let lowest = |color: &str, on: &[String]| min_of(on.iter().map(|bg| contrast_ratio(color, bg)));
    let nearest = |id: &str, m: &str, start: f64, on: &[String], needs: f64| -> (Shade, f64) {
        let scored: Vec<(f64, f64)> = outward(m, near(start)).into_iter().map(|stop| (stop, lowest(&at(id, m, stop).color, on))).collect();
        let best = scored.iter().find(|x| x.1 >= needs).copied().unwrap_or_else(|| reduce_max(&scored));
        (at(id, m, best.0), best.1)
    };
    // `unmet` and `noteShort` write `out`: kept as plain functions over it.
    fn unmet(out: &mut DerivedLook, shown: &[&str], line: String, unread: bool, m: &str) {
        if !shown.contains(&m) {
            return;
        }
        if unread {
            out.unread = true;
        } else {
            out.alike = true;
        }
        if !out.limits.contains(&line) {
            out.limits.push(line);
        }
    }
    let note_short = |out: &mut DerivedLook, token: &str, m: &str, r: f64, needs: f64| {
        if r < needs {
            unmet(out, shown, format!("{token} reads at only {}:1 in {m} at its most readable shade (needs {}:1)", js_num(ratio_down(r)), js_num(needs)), true, m);
        }
    };
    let shift = |from: f64, to: f64| if to < from { "deeper" } else { "paler" };
    let fam_of = |h: &str| -> String { if h == "gray" { "neutral".into() } else { h.into() } };
    let hues: Vec<&str> = CATEGORY_HUES.iter().copied().filter(|h| *h != "gray" || has_family(palette, "neutral")).collect();
    if hues.iter().all(|h| has_family(palette, &fam_of(h))) {
        let start = |h: &str, role: &str, m: &str| -> f64 {
            let pair = if h == "gray" {
                match role {
                    "background" => GRAY_BACKGROUND,
                    "border" => GRAY_BORDER,
                    "icon" => GRAY_ICON,
                    _ => GRAY_TEXT,
                }
            } else {
                match role {
                    "background" => BACKGROUND,
                    "border" => BORDER,
                    "icon" => ICON,
                    _ => TEXT_STOPS,
                }
            };
            pair[side(m)]
        };
        let badge_on = |h: &str, m: &str, fill_stop: f64| -> Badge {
            let id = fam_of(h);
            let fill = at(&id, m, fill_stop);
            let mut on = vec![fill.color.clone()];
            on.extend((input.grounds)(m));
            Badge { ink: nearest(&id, m, start(h, "text", m), &on, TEXT), icon: nearest(&id, m, start(h, "icon", m), &on, NON_TEXT), fill }
        };
        let mut drawn: IndexMap<String, IndexMap<&str, Badge>> = hues.iter().map(|h| (h.to_string(), IndexMap::new())).collect();
        for &m in modes.iter() {
            let mut placed: Vec<(String, String, String)> = Vec::new();
            for &h in &hues {
                let id = fam_of(h);
                let s0 = near(if h == "gray" { start(h, "background", m) } else { tint[side(m)] });
                let [lo, hi] = if m == "light" { TINT_LIGHT } else { TINT_DARK };
                let light = m == "light";
                let mut carrying: Vec<f64> = sorted.iter().copied().filter(|x| *x >= lo && *x <= hi).collect();
                carrying.sort_by(|a, b| {
                    let d = (a - s0).abs() - (b - s0).abs();
                    js_cmp(if d != 0.0 { d } else if light { b - a } else { a - b })
                });
                let text = (input.text)(m);
                carrying.retain(|x| text.iter().all(|c| contrast_ratio(c, &at(&id, m, *x).color) >= TEXT));
                if carrying.is_empty() {
                    let worst = min_of(text.iter().map(|c| contrast_ratio(c, &at(&id, m, s0).color)));
                    unmet(&mut out, shown, format!("--color-background-{h} carries the theme's text at only {}:1 in {m} (needs {}:1)", js_num(ratio_down(worst)), js_num(TEXT)), true, m);
                }
                let grounds = (input.grounds)(m);
                let like = |b: &Badge, placed: &[(String, String, String)]| -> Option<String> {
                    placed
                        .iter()
                        .find(|p| {
                            let fill = perceptual_delta(&p.1, &b.fill.color);
                            fill < TINT_ALIKE || (fill < ALIKE && perceptual_delta(&p.2, &b.ink.0.color) < ALIKE)
                        })
                        .map(|p| p.0.clone())
                        .or_else(|| grounds.iter().any(|g| perceptual_delta(g, &b.fill.color) < TINT_ALIKE).then(|| "the page".to_string()))
                };
                let first = carrying.first().copied().unwrap_or(s0);
                let mut badge = badge_on(h, m, first);
                if let Some(twin) = like(&badge, &placed) {
                    let quieter = |x: f64| if light { x > first } else { x < first };
                    let mut tries: Vec<f64> = carrying.iter().copied().filter(|x| quieter(*x)).collect();
                    tries.extend(carrying.iter().skip(1).copied().filter(|x| !quieter(*x)));
                    let mut apart = None;
                    for s in tries {
                        let b = badge_on(h, m, s);
                        if like(&b, &placed).is_none() {
                            apart = Some(b);
                            break;
                        }
                    }
                    match apart {
                        None => unmet(&mut out, shown, format!("--color-background-{h} is drawn like {twin} in {m}: no tint of it that carries the text stands apart"), false, m),
                        Some(a) => {
                            if shown.contains(&m) {
                                out.moved.push(format!("--color-background-{h} takes a {} tint in {m}, apart from {twin}", shift(badge.fill.stop, a.fill.stop)));
                            }
                            badge = a;
                        }
                    }
                }
                note_short(&mut out, &format!("--color-text-{h}"), m, badge.ink.1, TEXT);
                note_short(&mut out, &format!("--color-icon-{h}"), m, badge.icon.1, NON_TEXT);
                placed.push((h.to_string(), badge.fill.color.clone(), badge.ink.0.color.clone()));
                drawn.get_mut(h).unwrap().insert(m, badge);
            }
        }
        for &h in &hues {
            let id = fam_of(h);
            let of = |m: &str| drawn[h][m].clone();
            let set: Vec<(String, (Shade, Shade))> = vec![
                (format!("--color-background-{h}"), both_modes(modes, |m| of(m).fill)),
                (format!("--color-text-{h}"), both_modes(modes, |m| of(m).ink.0)),
                (format!("--color-icon-{h}"), both_modes(modes, |m| of(m).icon.0)),
                (format!("--color-border-{h}"), both_modes(modes, |m| at(&id, m, near(start(h, "border", m))))),
            ];
            for (k, (l, d)) in set {
                if (input.wanted)(&k) {
                    out.tokens.insert(k, Token::new(&id, l, d));
                }
            }
        }
        out.badges = "derived";
    }
    if CHART_SERIES.iter().all(|h| has_family(palette, h)) {
        let mut chart: IndexMap<String, Token> = IndexMap::new();
        let mut picked: IndexMap<&str, IndexMap<&str, Shade>> = IndexMap::new();
        for h in CHART_SERIES {
            let mut per = IndexMap::new();
            for m in ["light", "dark"] {
                let mm = if modes.contains(&m) { m } else { modes[0] };
                let token = format!("--color-data-categorical-{h}");
                let (stop, r) = nearest(h, mm, if mm == "light" { 50.0 } else { 60.0 }, &(input.grounds)(mm), NON_TEXT);
                note_short(&mut out, &token, mm, r, NON_TEXT);
                per.insert(m, stop);
            }
            picked.insert(h, per);
        }
        for &m in modes.iter() {
            let mut placed: Vec<(&str, String)> = Vec::new();
            for h in CHART_SERIES {
                let own = picked[h][m].clone();
                if let Some(like) = placed.iter().find(|p| perceptual_delta(&p.1, &own.color) < ALIKE).map(|p| p.0) {
                    let grounds = (input.grounds)(m);
                    let apart = outward(m, own.stop).into_iter().find(|&stop| {
                        let c = at(h, m, stop).color;
                        lowest(&c, &grounds) >= NON_TEXT && placed.iter().all(|p| perceptual_delta(&p.1, &c) >= ALIKE)
                    });
                    match apart {
                        None => unmet(&mut out, shown, format!("--color-data-categorical-{h} is drawn like {like} in {m}: no shade of it that reads at {}:1 stands apart", js_num(NON_TEXT)), false, m),
                        Some(a) => {
                            picked.get_mut(h).unwrap().insert(m, at(h, m, a));
                            if shown.contains(&m) {
                                out.moved.push(format!("--color-data-categorical-{h} takes a {} shade in {m}, apart from {like}", shift(own.stop, a)));
                            }
                        }
                    }
                }
                placed.push((h, picked[h][m].color.clone()));
            }
        }
        for h in CHART_SERIES {
            let (l, d) = both_modes(modes, |m| picked[h][m].clone());
            chart.insert(format!("--color-data-categorical-{h}"), Token::new(h, l, d));
        }
        if has_family(palette, "neutral") {
            let mut ld = Vec::new();
            for m in ["light", "dark"] {
                let mm = if modes.contains(&m) { m } else { modes[0] };
                let (stop, r) = nearest("neutral", mm, 55.0, &(input.grounds)(mm), NON_TEXT);
                note_short(&mut out, "--color-data-neutral", mm, r, NON_TEXT);
                ld.push(stop);
            }
            let d = ld.pop().unwrap();
            let l = ld.pop().unwrap();
            chart.insert("--color-data-neutral".into(), Token::new("neutral", l, d));
        }
        for (scale, id) in CHART_SCALES {
            if has_family(palette, id) {
                for (i, stop) in SCALE_STOPS.iter().enumerate() {
                    let (l, d) = both_modes(modes, |m| at(id, m, near(*stop)));
                    chart.insert(format!("--color-data-{scale}-{}", i + 1), Token::new(id, l, d));
                }
            }
        }
        for (k, v) in chart {
            if (input.wanted)(&k) {
                out.tokens.insert(k, v);
            }
        }
        out.chart = "derived";
    }
    out
}

/// `scored.reduce((x, y) => (y.r > x.r ? y : x))`.
fn reduce_max(scored: &[(f64, f64)]) -> (f64, f64) {
    let mut best = scored[0];
    for &y in &scored[1..] {
        if y.1 > best.1 {
            best = y;
        }
    }
    best
}

/// `STATUS_ROLES`: each role's dial id and the word its tokens carry.
pub const STATUS_ROLES: [(&str, &str); 4] = [("info", "info"), ("success", "success"), ("warning", "warning"), ("danger", "error")];
const APART_FROM_ACCENT: f64 = 10.0;

/// `statusSeeds(base, accent)`.
pub fn status_seeds(base: &IndexMap<String, String>, accent: Option<&str>) -> IndexMap<String, String> {
    let scale = strength_scale(accent);
    base.iter()
        .map(|(id, color)| {
            let o = hex_to_oklch(color);
            (id.clone(), oklch_clamped_hex(o.l, o.c * scale, o.h))
        })
        .collect()
}

const FILL: [f64; 2] = [50.0, 70.0];
const WARNING_FILL: [f64; 2] = [85.0, 85.0];
const STATUS_TEXT: [f64; 2] = [45.0, 80.0];
const MUTED: [f64; 2] = [85.0, 75.0];
const MUTED_DARK_ALPHA: &str = "3D";
const ON_MUTED: [f64; 2] = [25.0, 80.0];

/// What `deriveStatusColors` reads.
pub struct StatusInput<'a> {
    pub palette: &'a Palette,
    pub stops: Vec<f64>,
    pub modes: Vec<&'static str>,
    pub roles: Vec<String>,
    pub grounds: &'a dyn Fn(&str) -> Vec<String>,
    pub inks: &'a dyn Fn(&str, &str) -> Vec<Shade>,
    pub accent: &'a dyn Fn(&str) -> Option<String>,
    pub wanted: &'a dyn Fn(&str) -> bool,
    pub shown: Vec<&'static str>,
}

/// `DerivedStatus`.
pub struct DerivedStatus {
    pub tokens: IndexMap<String, Token>,
    pub roles: Vec<String>,
    pub why: Vec<String>,
    pub short: Vec<String>,
}

/// `deriveStatusColors(input)`.
pub fn derive_status_colors(input: &StatusInput) -> DerivedStatus {
    let modes = &input.modes;
    let shown = &input.shown;
    let mut out = DerivedStatus { tokens: IndexMap::new(), roles: vec![], why: vec![], short: vec![] };
    let mut sorted: Vec<f64> = input.stops.iter().copied().filter(|s| *s > 0.0 && *s < 100.0).collect();
    sorted.sort_by(|a, b| js_cmp(a - b));
    let near = |n: f64| near_in(&sorted, n);
    let drawn = |m: &'static str| if modes.contains(&m) { m } else { modes[0] };
    for id in &input.roles {
        let Some(w) = STATUS_ROLES.iter().find(|(d, _)| d == id).map(|(_, w)| *w) else { continue };
        if !has_family(input.palette, id) {
            continue;
        }
        let at = |m: &str, stop: f64| shade_at(input.palette, id, m, stop);
        let mut fails: Vec<String> = Vec::new();
        let mut unread = false;
        let fail = |fails: &mut Vec<String>, unread: &mut bool, m: &str, line: String, text: bool| {
            if !shown.contains(&m) {
                return;
            }
            fails.push(line);
            if text {
                *unread = true;
            }
        };
        let pick = |fails: &mut Vec<String>, unread: &mut bool, token: &str, m: &str, start: f64, bg: &[String], needs: f64| -> Shade {
            let s0 = near(start);
            let light = m == "light";
            let mut order = sorted.clone();
            order.sort_by(|a, b| {
                let d = (a - s0).abs() - (b - s0).abs();
                js_cmp(if d != 0.0 { d } else if light { a - b } else { b - a })
            });
            let scored: Vec<(f64, f64)> = order.iter().map(|&stop| (stop, min_of(bg.iter().map(|c| contrast_ratio(&at(m, stop).color, c))))).collect();
            let best = scored.iter().find(|x| x.1 >= needs).copied().unwrap_or_else(|| reduce_max(&scored));
            if best.1 < needs {
                fail(fails, unread, m, format!("{token} reads at only {}:1 in {m} at its most readable shade (needs {}:1)", js_num(ratio_down(best.1)), js_num(needs)), true);
            }
            at(m, best.0)
        };
        let mut on_fill: IndexMap<&str, Shade> = IndexMap::new();
        let bright = id == "warning";
        let mut fill_of = |fails: &mut Vec<String>, unread: &mut bool, on_fill: &mut IndexMap<&'static str, Shade>, m: &'static str| -> Shade {
            let s0 = near((if bright { WARNING_FILL } else { FILL })[side(m)]);
            let mut order = sorted.clone();
            order.sort_by(|a, b| {
                let d = (a - s0).abs() - (b - s0).abs();
                js_cmp(if d != 0.0 { d } else { b - a })
            });
            let choices = (input.inks)(m, id);
            let a = (input.accent)(m);
            let grounds = (input.grounds)(m);
            let stands_out = |c: &str| bright || min_of(grounds.iter().map(|g| contrast_ratio(c, g))) >= NON_TEXT;
            let apart = |c: &str| match &a {
                Some(a) if !a.is_empty() => perceptual_delta(c, a) >= APART_FROM_ACCENT,
                _ => true,
            };
            let allowed: Vec<f64> = order.iter().copied().filter(|s| !(bright && m == "light" && *s > s0)).collect();
            let mut take = |fails: &mut Vec<String>, unread: &mut bool, s: f64, ink: &Shade| -> Shade {
                let c = at(m, s).color;
                if !stands_out(&c) {
                    fail(fails, unread, m, format!("--color-{w} stands out from the page at under {}:1 in {m}", js_num(NON_TEXT)), false);
                }
                if !apart(&c) {
                    fail(fails, unread, m, format!("--color-{w} is drawn like your accent in {m}"), false);
                }
                let r = contrast_ratio(&ink.color, &c);
                if r < TEXT {
                    fail(fails, unread, m, format!("--color-on-{w} reads at only {}:1 on --color-{w} in {m} at its most readable shade (needs {}:1)", js_num(ratio_down(r)), js_num(TEXT)), true);
                }
                on_fill.insert(m, ink.clone());
                at(m, s)
            };
            for keep in 0..3 {
                for ink in &choices {
                    for &s in &allowed {
                        let c = at(m, s).color;
                        let ok = match keep {
                            0 => stands_out(&c) && apart(&c),
                            1 => apart(&c),
                            _ => true,
                        };
                        if ok && contrast_ratio(&ink.color, &c) >= TEXT {
                            return take(fails, unread, s, ink);
                        }
                    }
                }
            }
            let mut best = allowed[0];
            for &y in &allowed[1..] {
                if contrast_ratio(&choices[0].color, &at(m, y).color) > contrast_ratio(&choices[0].color, &at(m, best).color) {
                    best = y;
                }
            }
            let first = choices[0].clone();
            take(fails, unread, best, &first)
        };
        let fill_l = fill_of(&mut fails, &mut unread, &mut on_fill, drawn("light"));
        let fill_d = fill_of(&mut fails, &mut unread, &mut on_fill, drawn("dark"));
        let fill_in = |m: &str| if m == "light" { fill_l.clone() } else { fill_d.clone() };
        let muted_of = |m: &'static str| -> Shade {
            let f = fill_in(m);
            let mut stop = near(MUTED[side(m)]);
            if m == "light" {
                let paler: Vec<f64> = sorted.iter().copied().filter(|s| *s > f.stop && at(m, *s).color != f.color).collect();
                if stop <= f.stop || at(m, stop).color == f.color {
                    stop = paler.first().copied().unwrap_or(stop);
                }
            }
            let solid = at(m, stop);
            if m == "dark" {
                let a = MUTED_DARK_ALPHA.to_lowercase();
                Shade { color: format!("{}{}", solid.color, a), alpha: Some(a), ..Shade::new(stop, String::new()) }
            } else {
                solid
            }
        };
        let muted_l = muted_of(drawn("light"));
        let muted_d = muted_of(drawn("dark"));
        let muted_in = |m: &str| if m == "light" { muted_l.clone() } else { muted_d.clone() };
        let tint_seen = |m: &str| -> Vec<String> {
            let mu = muted_in(m);
            match &mu.alpha {
                Some(a) => (input.grounds)(m)
                    .iter()
                    .map(|g| {
                        let top = hex_to_rgb_triple(&mu.color.chars().take(7).collect::<String>());
                        let alpha = i64::from_str_radix(a, 16).map(|v| v as f64).unwrap_or(f64::NAN) / 255.0;
                        rgb_triple_to_hex(composite_over(top, alpha, hex_to_rgb_triple(g)))
                    })
                    .collect(),
                None => vec![mu.color.clone()],
            }
        };
        let mut set: Vec<(String, (Shade, Shade))> = vec![
            (format!("--color-{w}"), (fill_l.clone(), fill_d.clone())),
            (format!("--color-{w}-muted"), (muted_l.clone(), muted_d.clone())),
        ];
        let mut two = |f: &mut dyn FnMut(&'static str) -> Shade| (f(drawn("light")), f(drawn("dark")));
        let text_t = format!("--color-text-{w}");
        let text = two(&mut |m| {
            let mut bg = (input.grounds)(m);
            bg.extend(tint_seen(m));
            pick(&mut fails, &mut unread, &text_t, m, STATUS_TEXT[side(m)], &bg, TEXT)
        });
        set.push((text_t.clone(), text));
        let om_t = format!("--color-on-{w}-muted");
        let om = two(&mut |m| pick(&mut fails, &mut unread, &om_t, m, ON_MUTED[side(m)], &tint_seen(m), TEXT));
        set.push((om_t.clone(), om));
        let icon_t = format!("--color-icon-{w}");
        let icon = two(&mut |m| pick(&mut fails, &mut unread, &icon_t, m, fill_in(m).stop, &(input.grounds)(m), NON_TEXT));
        set.push((icon_t.clone(), icon));
        let border_t = format!("--color-border-{w}");
        let border = two(&mut |m| pick(&mut fails, &mut unread, &border_t, m, fill_in(m).stop, &(input.grounds)(m), NON_TEXT));
        set.push((border_t.clone(), border));
        if unread {
            out.why.push(format!("{id} keeps the base theme's colors: no shade of its family reads"));
            out.short.push(id.clone());
            continue;
        }
        for line in &fails {
            if !out.why.contains(line) {
                out.why.push(line.clone());
            }
        }
        if !fails.is_empty() {
            out.short.push(id.clone());
        }
        out.roles.push(id.clone());
        for (k, (l, d)) in set {
            if (input.wanted)(&k) {
                out.tokens.insert(k, Token::new(id, l, d));
            }
        }
        let ink_token = format!("--color-on-{w}");
        if let (Some(l), Some(d)) = (on_fill.get(drawn("light")), on_fill.get(drawn("dark"))) {
            if (input.wanted)(&ink_token) {
                out.tokens.insert(ink_token, Token::new(l.family.as_deref().unwrap_or(""), l.clone(), d.clone()));
            }
        }
    }
    out
}

/// `SYNTAX_STOPS`: `[family, light stop, dark stop]` by syntax role.
pub const SYNTAX_STOPS: [(&str, &str, f64, f64); 13] = [
    ("keyword", "purple", 30.0, 80.0),
    ("string", "green", 30.0, 80.0),
    ("comment", "neutral", 35.0, 75.0),
    ("number", "orange", 30.0, 80.0),
    ("function", "blue", 30.0, 80.0),
    ("type", "purple", 30.0, 80.0),
    ("variable", "neutral", 5.0, 90.0),
    ("operator", "neutral", 35.0, 75.0),
    ("constant", "orange", 30.0, 80.0),
    ("tag", "red", 30.0, 80.0),
    ("attribute", "yellow", 30.0, 80.0),
    ("property", "teal", 30.0, 80.0),
    ("punctuation", "neutral", 35.0, 75.0),
];

/// What `deriveCodeColors` reads.
pub struct CodeInput<'a> {
    pub palette: &'a Palette,
    pub stops: Vec<f64>,
    pub modes: Vec<&'static str>,
    pub grounds: &'a dyn Fn(&str) -> Vec<String>,
    pub code_ground: &'a dyn Fn(&str) -> Option<String>,
    pub wanted: &'a dyn Fn(&str) -> bool,
}

/// `deriveCodeColors(input)`: the tokens, and the roles that keep the base
/// theme's.
pub fn derive_code_colors(input: &CodeInput) -> (IndexMap<String, Token>, Vec<String>) {
    let palette = input.palette;
    let modes = &input.modes;
    let mut tokens = IndexMap::new();
    let mut unreadable = Vec::new();
    let sorted = sorted_stops(&input.stops);
    let near = |n: f64| {
        let mut x = sorted[0];
        for &y in &sorted[1..] {
            if (y - n).abs() < (x - n).abs() {
                x = y;
            }
        }
        x
    };
    let at = |id: &str, m: &str, stop: f64| shade_at(palette, id, m, stop);
    let drawn = |m: &'static str| if modes.contains(&m) { m } else { modes[0] };
    let both = |v: &IndexMap<&str, Shade>| -> Option<(Shade, Shade)> { Some((v.get(drawn("light"))?.clone(), v.get(drawn("dark"))?.clone())) };
    let mut ground: IndexMap<&str, Shade> = IndexMap::new();
    if has_family(palette, "neutral") {
        let mut bg = IndexMap::new();
        for &m in modes.iter() {
            let stop = at("neutral", m, near(if m == "light" { 100.0 } else { 5.0 }));
            bg.insert(m, stop.clone());
            ground.insert(m, stop);
        }
        if let Some((l, d)) = both(&bg) {
            if (input.wanted)("--color-syntax-background") {
                tokens.insert("--color-syntax-background".to_string(), Token::new("neutral", l, d));
            }
        }
        let mut scrim = IndexMap::new();
        for &m in modes.iter() {
            let (stop, alpha) = if m == "light" { (10.0, "80") } else { (5.0, "cc") };
            let s = near(stop);
            let c = pcolor(palette, "neutral", m, s);
            scrim.insert(m, Shade { color: format!("{c}{alpha}"), alpha: Some(alpha.into()), ..Shade::new(s, String::new()) });
        }
        if let Some((l, d)) = both(&scrim) {
            if (input.wanted)("--color-overlay") {
                tokens.insert("--color-overlay".to_string(), Token::new("neutral", l, d));
            }
        }
    }
    for (role, id, light, dark) in SYNTAX_STOPS {
        let k = format!("--color-syntax-{role}");
        if !has_family(palette, id) || !(input.wanted)(&k) {
            continue;
        }
        let mut refs = IndexMap::new();
        let mut ok = true;
        for &m in modes.iter() {
            let mut on: Vec<String> = match (input.code_ground)(m) {
                Some(own) => vec![own],
                None => ground.get(m).map(|g| vec![g.color.clone()]).unwrap_or_default(),
            };
            on.extend((input.grounds)(m));
            let s0 = near(if m == "light" { light } else { dark });
            let lt = m == "light";
            let mut order = sorted.clone();
            order.sort_by(|a, b| {
                let d = (a - s0).abs() - (b - s0).abs();
                js_cmp(if d != 0.0 { d } else if lt { a - b } else { b - a })
            });
            let s = order.into_iter().find(|&x| on.iter().all(|bg| contrast_ratio(&pcolor(palette, id, m, x), bg) >= TEXT));
            match s {
                None => {
                    ok = false;
                    unreadable.push(format!("{k} ({m})"));
                    break;
                }
                Some(s) => {
                    refs.insert(m, at(id, m, s));
                }
            }
        }
        if ok {
            if let Some((l, d)) = both(&refs) {
                tokens.insert(k, Token::new(id, l, d));
            }
        }
    }
    (tokens, unreadable)
}

const CVD: [(&str, [[f64; 3]; 3]); 2] = [
    ("red-weak", [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]]),
    ("green-weak", [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.01182, 0.04294, 0.968881]]),
];
const CVD_SEVERITY: f64 = 0.6;
const CVD_ALIKE: f64 = 0.06;

/// `cvdClashes(fills)`: `(a, b, vision)` for each pair someone red-weak or
/// green-weak may not tell apart.
pub fn cvd_clashes(fills: &IndexMap<String, String>) -> Vec<(String, String, &'static str)> {
    let mut out = Vec::new();
    let roles: Vec<&String> = fills.keys().filter(|r| {
        let v = &fills[*r];
        v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit())
    }).collect();
    for (vision, mm) in CVD {
        let mut w = [[0.0; 3]; 3];
        for r in 0..3 {
            for c in 0..3 {
                let id = if r == c { 1.0 } else { 0.0 };
                w[r][c] = id + CVD_SEVERITY * (mm[r][c] - id);
            }
        }
        let seen = |hex: &str| -> Triple {
            let lin = hex_to_linear_rgb(hex);
            let ch = |row: [f64; 3]| js_min(1.0, js_max(0.0, row[0] * lin[0] + row[1] * lin[1] + row[2] * lin[2]));
            linear_rgb_to_oklab(ch(w[0]), ch(w[1]), ch(w[2]))
        };
        for i in 0..roles.len() {
            for j in i + 1..roles.len() {
                let x = seen(&fills[roles[i]]);
                let y = seen(&fills[roles[j]]);
                if jsmath::hypot(&[x[0] - y[0], x[1] - y[1], x[2] - y[2]]) < CVD_ALIKE {
                    out.push((roles[i].clone(), roles[j].clone(), vision));
                }
            }
        }
    }
    out
}

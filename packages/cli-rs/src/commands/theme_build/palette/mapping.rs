//! Port of `api/theme/palette/generate/mapping.mjs`: the palette-to-token
//! mapping of a palette made from color settings. Each color token's stop
//! in light and dark, with the contrast checks behind each choice.

use super::color::*;
use super::derive_look::{max_of, min_of};
use super::generator::{generate_tonal_palette, perceptual_delta, PALETTE_BLACK, PALETTE_WHITE};
use super::shade::{js_cmp, js_keys, js_num, pcolor, truthy, Shade, Token};
use crate::json::{self, Map, Value};
use indexmap::IndexMap;
use std::cell::RefCell;

pub type Rgb = [f64; 3];

/// The color settings. Each one is a palette family of the same id.
pub const PALETTE_DIALS: [&str; 6] = ["accent", "neutral", "success", "warning", "danger", "info"];
/// The generator's vibrancy when the theme sets none.
pub const VIBRANCY_DEFAULT: f64 = 50.0;
/// The Core token word of each status family.
pub const STATUS_TOKEN: [(&str, &str); 4] = [("success", "success"), ("warning", "warning"), ("danger", "error"), ("info", "info")];

pub fn status_word(dial: &str) -> Option<&'static str> {
    STATUS_TOKEN.iter().find(|(d, _)| *d == dial).map(|(_, w)| *w)
}

/// `paletteToken(dial)`.
pub fn palette_token(dial: &str) -> String {
    match dial {
        "accent" => "--color-accent".into(),
        "neutral" => "--color-background-surface".into(),
        d => format!("--color-{}", status_word(d).unwrap_or("undefined")),
    }
}

pub const TEXT: f64 = 4.5;
pub const NON_TEXT: f64 = 3.0;

/// `NEUTRAL_STOPS`: `[light, dark]` stops of the neutral color's tokens.
pub const NEUTRAL_STOPS: [(&str, [f64; 2]); 17] = [
    ("--color-background-body", [95.0, 10.0]),
    ("--color-background-surface", [100.0, 15.0]),
    ("--color-background-card", [100.0, 10.0]),
    ("--color-background-popover", [100.0, 10.0]),
    ("--color-background-muted", [95.0, 10.0]),
    ("--color-text-primary", [0.0, 100.0]),
    ("--color-text-secondary", [30.0, 65.0]),
    ("--color-text-disabled", [60.0, 35.0]),
    ("--color-icon-primary", [0.0, 100.0]),
    ("--color-icon-secondary", [45.0, 65.0]),
    ("--color-icon-disabled", [60.0, 35.0]),
    ("--color-border-emphasized", [85.0, 35.0]),
    ("--color-border-control", [55.0, 50.0]),
    ("--color-skeleton", [85.0, 35.0]),
    ("--color-on-dark", [100.0, 100.0]),
    ("--color-on-light", [5.0, 5.0]),
    ("--color-background-inverted", [10.0, 100.0]),
];

pub fn neutral_stop(token: &str) -> Option<[f64; 2]> {
    NEUTRAL_STOPS.iter().find(|(t, _)| *t == token).map(|(_, p)| *p)
}

/// Neutral tokens whose shade stays inside the ramp.
pub const NEUTRAL_INSIDE: [&str; 1] = ["--color-background-inverted"];
/// Neutral tints: `[[stop, alpha], [stop, alpha]]`.
pub const NEUTRAL_TINTS: [(&str, [(f64, &str); 2]); 3] = [
    ("--color-border", [(0.0, "14"), (100.0, "1a")]),
    ("--color-overlay-hover", [(0.0, "0d"), (100.0, "0d")]),
    ("--color-overlay-pressed", [(0.0, "1a"), (100.0, "1a")]),
];
pub const DARK_FILL: f64 = 70.0;
pub const TEXT_STOP: [f64; 2] = [45.0, 80.0];
pub const ACCENT_MUTED: [f64; 2] = [85.0, 30.0];
/// `STATUS_MUTED`: light stop, then `[stop, alpha]` in dark.
pub const STATUS_MUTED: (f64, (f64, &str)) = (85.0, (75.0, "3d"));
pub const ON_MUTED: [f64; 2] = [25.0, 80.0];
pub const BORDER: [f64; 2] = [80.0, 65.0];

/// The parts whose secondary text the official Neutral theme lifts.
pub const OFFICIAL_NEUTRAL_LIFTED: [(&str, &str); 14] = [
    ("item", "selected"),
    ("tree-list-item", "selected"),
    ("file-input", "mode:dropzone"),
    ("citation", "variant:number"),
    ("segmented-control-item", "base"),
    ("card", "variant:blue"),
    ("card", "variant:cyan"),
    ("card", "variant:green"),
    ("card", "variant:orange"),
    ("card", "variant:pink"),
    ("card", "variant:purple"),
    ("card", "variant:red"),
    ("card", "variant:teal"),
    ("card", "variant:yellow"),
];

fn lift_ground(part: &str, block: &str) -> String {
    if part == "segmented-control-item" {
        return "--color-neutral".into();
    }
    if part == "card" {
        if let Some(c) = block.strip_prefix("variant:") {
            if !c.is_empty() && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-') {
                return format!("--color-background-{c}");
            }
        }
    }
    "--color-accent-muted".into()
}

/// `LIFT_PARTS`: `[part, block, ground]`.
pub fn lift_parts() -> Vec<(&'static str, &'static str, String)> {
    OFFICIAL_NEUTRAL_LIFTED.iter().map(|(p, b)| (*p, *b, lift_ground(p, b))).collect()
}

/// `LIFT_GROUNDS`: what each lifted background is, and the parts on it.
pub fn lift_grounds() -> Vec<(String, String, String)> {
    let mut out = vec![
        ("--color-accent-muted".to_string(), "the accent tint".to_string(), "selected items and rows, a dropzone, numbered citations".to_string()),
        ("--color-neutral".to_string(), "the neutral track".to_string(), "segmented-control labels".to_string()),
    ];
    for (part, block, g) in lift_parts() {
        if part == "card" {
            let color = block.strip_prefix("variant:").unwrap_or(block);
            let entry = (g.clone(), format!("the {color} card fill"), format!("{color} cards"));
            match out.iter_mut().find(|e| e.0 == g) {
                Some(e) => *e = entry,
                None => out.push(entry),
            }
        }
    }
    out
}

/// Text on a fill, preferred first: `ON_FILL[mode]`.
fn on_fill(m: &str) -> [f64; 2] {
    if m == "light" {
        [100.0, 5.0]
    } else {
        [5.0, 100.0]
    }
}

/// `TOWARD_CONTRAST[mode]`.
fn toward(m: &str) -> f64 {
    if m == "light" {
        -1.0
    } else {
        1.0
    }
}

const GRAY_CHROMA: f64 = 0.02;

/// `isGray(seed)`.
pub fn is_gray(seed: &str) -> Result<bool, String> {
    Ok(try_hex_to_oklch(seed)?.c < GRAY_CHROMA)
}

/// `sameColor(a, b)`.
pub fn same_color(a: &str, b: &str) -> bool {
    match (normalize_color_str(a), normalize_color_str(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// `hex(rgb)`.
pub fn hex(rgb: &Rgb) -> String {
    let mut s = String::from("#");
    for x in rgb {
        s.push_str(&format!("{:02x}", js_round(js_max(0.0, js_min(255.0, *x))) as i64));
    }
    s
}

/// `ratio(a, b)`.
pub fn ratio(a: &Rgb, b: &Rgb) -> f64 {
    contrast_ratio(&hex(a), &hex(b))
}

/// `shade(s)`: a stop as text.
pub fn shade_text(s: f64) -> String {
    js_num(ratio_down(s))
}

/// `nearestShade(ramp, color)`.
pub fn nearest_shade(ramp: &Value, color: &str) -> Option<String> {
    let inner: Vec<String> = js_keys(Some(ramp)).into_iter().filter(|s| {
        let n = js_to_number(s);
        n > 0.0 && n < 100.0
    }).collect();
    let mut best = inner.first()?.clone();
    let col = |k: &str| ramp.get(k).map(|v| crate::cli::format::js_string(v)).unwrap_or_else(|| "undefined".into());
    for s in &inner[1..] {
        if perceptual_delta(&col(s), color) < perceptual_delta(&col(&best), color) {
            best = s.clone();
        }
    }
    Some(best)
}

/// `Number(s)` of a key.
pub fn js_to_number(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    t.parse::<f64>().ok().filter(|_| !t.contains(['_'])).unwrap_or(f64::NAN)
}

/// `nearestStop(stops, n)`: on a tie, the one nearer the middle.
pub fn nearest_stop(stops: &[f64], n: f64) -> f64 {
    let mut best = stops[0];
    for &s in &stops[1..] {
        let d = (s - n).abs() - (best - n).abs();
        if d < 0.0 || (d == 0.0 && (s - 50.0).abs() < (best - 50.0).abs()) {
            best = s;
        }
    }
    best
}

/// `seedStop(seed, config, kind)`.
pub fn seed_stop(seed: &str, config: &Value, kind: &str) -> Result<f64, String> {
    let mut req = Map::new();
    if truthy(config.get("stops")) {
        req.insert("stops".into(), config["stops"].clone());
    }
    if !matches!(config.get("vibrancy"), None | Some(Value::Null)) {
        req.insert("vibrancy".into(), config["vibrancy"].clone());
    }
    if kind == "neutral" {
        req.insert("neutralProfile".into(), Value::String("custom".into()));
    }
    req.insert("modeStrategy".into(), Value::String("light-only".into()));
    let mut fam = Map::new();
    fam.insert("id".into(), Value::String("seed".into()));
    fam.insert("seed".into(), Value::String(seed.into()));
    fam.insert("kind".into(), Value::String(kind.into()));
    req.insert("families".into(), Value::Array(vec![Value::Object(fam)]));
    let cand = generate_tonal_palette(&Value::Object(req))?;
    let ramp = &cand["palette"]["seed"]["light"];
    Ok(nearest_shade(ramp, seed).map(|s| js_to_number(&s)).unwrap_or(0.0))
}

/// `grownGrays(seed, m)`.
pub fn grown_grays(seed: &str, m: &str) -> Option<Value> {
    let mut req = Map::new();
    req.insert("modeStrategy".into(), Value::String(if m == "light" { "light-only" } else { "dark-only" }.into()));
    req.insert("neutralProfile".into(), Value::String("custom".into()));
    let mut fam = Map::new();
    fam.insert("id".into(), Value::String("gray".into()));
    fam.insert("seed".into(), Value::String(seed.into()));
    fam.insert("kind".into(), Value::String("neutral".into()));
    req.insert("families".into(), Value::Array(vec![Value::Object(fam)]));
    let cand = generate_tonal_palette(&Value::Object(req)).ok()?;
    cand["palette"]["gray"].get(m).cloned()
}

/// `textName(r)`.
pub fn text_name(r: &Shade) -> String {
    let f = r.family.as_deref();
    if f == Some("white") || (f == Some("neutral") && r.stop >= 95.0) {
        "white".into()
    } else if f == Some("black") || (f == Some("neutral") && r.stop <= 10.0) {
        "near-black".into()
    } else {
        format!("shade {}", js_num(r.stop))
    }
}

/// `String(v ?? '')`.
pub fn sval(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => crate::cli::format::js_string(v),
    }
}

/// What the mapping reads around the palette (`PaletteMappingContext`).
pub struct Context<'a> {
    pub base: Option<&'a Value>,
    /// The theme editor's own rules (`editor-look`) run.
    pub editor: bool,
    pub has: &'a dyn Fn(&str) -> bool,
    pub rgb: &'a dyn Fn(&str) -> Option<Rgb>,
    pub alpha: &'a dyn Fn(&str) -> f64,
    pub setting_of: Option<&'a dyn Fn(&str, &str) -> Option<Value>>,
    pub color_in: Option<&'a dyn Fn(&Value, &str) -> Option<String>>,
    pub set_exactly: Option<&'a dyn Fn(&str) -> bool>,
    pub set_line: Option<&'a dyn Fn(&str, &str, Option<&str>) -> String>,
    pub shown: Option<Vec<&'static str>>,
}

impl Context<'_> {
    /// `base?.[m]?.[token]`.
    pub fn base_of(&self, m: &str, token: &str) -> Option<&Value> {
        self.base.and_then(|b| b.get(m)).and_then(|x| x.get(token)).filter(|v| !v.is_null())
    }
}

/// One color setting: a palette family of the same id (`PaletteDial`).
#[derive(Clone, Debug)]
pub struct Dial {
    pub id: String,
    pub seed: String,
}

/// How the stop of an accent or status color's exact fill was settled.
#[derive(Clone, Debug)]
pub struct Fill {
    pub stop: f64,
    pub dark: bool,
    pub why: String,
    pub ratio: f64,
}

/// `fillAt(stop)`.
pub fn fill_at(stop: f64) -> Fill {
    Fill { stop, dark: false, why: String::new(), ratio: 0.0 }
}

/// `onFor`'s answer: the text on a fill.
pub struct OnFor {
    pub on: Shade,
    pub r: f64,
    pub other: Shade,
    pub other_r: f64,
    pub first: Shade,
    /// Whether the text taken is not the first choice (`on !== first`).
    pub moved: bool,
}

/// The look-ups shared by the planner and the mapping (`paletteTools`).
pub struct Tools<'a> {
    pub candidate: &'a Value,
    pub ctx: &'a Context<'a>,
    pub stops: Vec<f64>,
    pub neutral: bool,
    /// The first error a look-up threw: the mapping gives it instead of an
    /// answer, as the JS call throws it.
    pub thrown: RefCell<Option<String>>,
}

impl<'a> Tools<'a> {
    pub fn new(candidate: &'a Value, ctx: &'a Context<'a>) -> Tools<'a> {
        let stops = candidate.get("stops").and_then(|s| s.as_array()).map(|a| a.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect()).unwrap_or_default();
        Tools { candidate, ctx, stops, neutral: truthy(candidate["palette"].get("neutral")), thrown: RefCell::new(None) }
    }

    fn throw(&self, msg: String) {
        let mut t = self.thrown.borrow_mut();
        if t.is_none() {
            *t = Some(msg);
        }
    }

    pub fn parse(&self, v: &str) -> Option<Rgb> {
        (self.ctx.rgb)(v)
    }

    pub fn alpha(&self, v: &str) -> f64 {
        (self.ctx.alpha)(v)
    }

    /// `parseColor(x)` cast to a color: black when it reads none (the JS
    /// code would throw there; the first such read is kept as the error).
    fn rgb_of(&self, v: &str) -> Rgb {
        match self.parse(v) {
            Some(c) => c,
            None => {
                self.throw("Cannot read properties of null (reading '0')".into());
                [0.0, 0.0, 0.0]
            }
        }
    }

    pub fn contrast(&self, a: &str, b: &str) -> f64 {
        match (self.parse(a), self.parse(b)) {
            (Some(x), Some(y)) => ratio(&x, &y),
            _ => {
                self.throw(format!("No contrast between \"{a}\" and \"{b}\"."));
                f64::NAN
            }
        }
    }

    pub fn at(&self, n: f64) -> f64 {
        nearest_stop(&self.stops, n)
    }

    pub fn at_inside(&self, n: f64) -> f64 {
        let inner: Vec<f64> = self.stops.iter().copied().filter(|s| *s > 0.0 && *s < 100.0).collect();
        nearest_stop(&inner, n)
    }

    pub fn ref_(&self, id: &str, m: &str, stop: f64, alpha: Option<&str>) -> Shade {
        let color = pcolor(&self.candidate["palette"], id, m, stop);
        match alpha {
            Some(a) if !a.is_empty() => Shade { color: format!("{color}{a}"), alpha: Some(a.into()), ..Shade::new(stop, String::new()) },
            _ => Shade::new(stop, color),
        }
    }

    pub fn setting_of(&self, token: &str, m: &str) -> Option<Value> {
        self.ctx.setting_of.and_then(|f| f(token, m))
    }

    pub fn color_in(&self, value: Option<&Value>, m: &str) -> Option<String> {
        let value = match value {
            None | Some(Value::Null) => return None,
            Some(v) => v,
        };
        if let Some(f) = self.ctx.color_in {
            return f(value, m);
        }
        let v = sval(Some(value)).trim().to_string();
        self.parse(&v).map(|_| v)
    }

    pub fn exact_of(&self, token: &str, m: &str) -> Option<String> {
        let v = self.color_in(self.setting_of(token, m).as_ref(), m)?;
        let rgb = self.parse(&v)?;
        (self.alpha(&v) >= 1.0).then(|| hex(&rgb))
    }

    pub fn raw_of(&self, token: &str, m: &str) -> Option<String> {
        self.color_in(self.setting_of(token, m).as_ref(), m)
    }

    pub fn side(&self, m: &str) -> usize {
        let default = if m == "light" { 0 } else { 1 };
        let page = self.ctx.base_of(m, "--color-background-body");
        let text = sval(page);
        let rgb = if truthy(page) { self.parse(&text) } else { None };
        match rgb {
            Some(rgb) if self.alpha(&text) >= 1.0 => {
                if ratio(&rgb, &[255.0, 255.0, 255.0]) > ratio(&rgb, &[0.0, 0.0, 0.0]) {
                    1
                } else {
                    0
                }
            }
            _ => default,
        }
    }

    pub fn surfaces(&self, m: &str, id: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for n in ["--color-background-surface", "--color-background-body", "--color-background-card"] {
            let own = if self.neutral {
                neutral_stop(n).map(|p| self.ref_("neutral", m, self.at(p[self.side(m)]), None).color)
            } else {
                None
            };
            let v = self.exact_of(n, m).or(own).or_else(|| self.ctx.base_of(m, n).map(|v| sval(Some(v))));
            if let Some(v) = v.filter(|v| !v.is_empty()) {
                if let Some(rgb) = self.parse(&v) {
                    if self.alpha(&v) >= 1.0 {
                        out.push((n.to_string(), hex(&rgb)));
                    }
                }
            }
        }
        if out.is_empty() {
            let s = self.at(neutral_stop("--color-background-surface").unwrap()[self.side(m)]);
            out.push((format!("{id} shade {}", js_num(s)), self.ref_(id, m, s, None).color));
        }
        out
    }

    pub fn on_choices(&self, id: &str, m: &str) -> Vec<Shade> {
        let stops = if id == "warning" { [5.0, 100.0] } else { on_fill(m) };
        stops
            .iter()
            .map(|&s| {
                if self.neutral {
                    self.ref_("neutral", m, self.at(s), None).with_family("neutral")
                } else if s >= 50.0 {
                    Shade::new(100.0, PALETTE_WHITE.into()).with_family("white")
                } else {
                    Shade::new(0.0, PALETTE_BLACK.into()).with_family("black")
                }
            })
            .collect()
    }

    pub fn on_for(&self, id: &str, m: &str, fill: &str) -> OnFor {
        let choices = self.on_choices(id, m);
        let a = (choices[0].clone(), self.contrast(&choices[0].color, fill));
        let b = (choices[1].clone(), self.contrast(&choices[1].color, fill));
        let a_best = a.1 >= TEXT || a.1 >= b.1;
        let (mut best, other) = if a_best { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) };
        let mut moved = !a_best;
        if best.1 < TEXT {
            let dark = self.contrast(&best.0.color, PALETTE_WHITE) > self.contrast(fill, PALETTE_WHITE);
            let end = if self.neutral {
                self.ref_("neutral", m, self.at(if dark { 0.0 } else { 100.0 }), None).with_family("neutral")
            } else if dark {
                Shade::new(0.0, PALETTE_BLACK.into()).with_family("black")
            } else {
                Shade::new(100.0, PALETTE_WHITE.into()).with_family("white")
            };
            let r = self.contrast(&end.color, fill);
            if r > best.1 {
                best = (end, r);
                moved = true;
            }
        }
        OnFor { on: best.0, r: best.1, other: other.0, other_r: other.1, first: a.0, moved }
    }

    pub fn page(&self, color: &str, m: &str, id: &str) -> f64 {
        min_of(self.surfaces(m, id).iter().map(|(_, bg)| self.contrast(color, bg)))
    }

    pub fn solid(&self, color: &str, m: &str, id: &str) -> String {
        let rgb = self.rgb_of(color);
        let a = self.alpha(color);
        if a >= 1.0 {
            return hex(&rgb);
        }
        let under = self.rgb_of(&self.surfaces(m, id)[0].1);
        hex(&composite_over(rgb, a, under))
    }

    pub fn over(&self, name: &str, r: &Shade, under: &[(String, String)]) -> Vec<(String, String)> {
        let Some(alpha) = r.alpha.as_ref().filter(|a| !a.is_empty()) else { return vec![(name.to_string(), r.color.clone())] };
        let top = self.rgb_of(&r.color.chars().take(7).collect::<String>());
        let a = i64::from_str_radix(alpha, 16).map(|v| v as f64).unwrap_or(f64::NAN) / 255.0;
        under.iter().map(|(n, bg)| (format!("{name} over {n}"), hex(&composite_over(top, a, self.rgb_of(bg))))).collect()
    }
}

/// `darkExact(t, id, seed)`: `(ok, ratio, why)`.
pub fn dark_exact(t: &Tools, id: &str, seed: &str) -> (bool, f64, String) {
    let on = t.on_for(id, "dark", seed);
    if on.r < TEXT {
        let r = ratio_down(on.r);
        return (false, r, format!("your exact color reads at only {}:1 with any text shade, and text needs {}:1", js_num(r), js_num(TEXT)));
    }
    let p = t.page(seed, "dark", id);
    if p < NON_TEXT {
        let r = ratio_down(p);
        return (false, r, format!("your exact color stands out from the dark page at only {}:1, and a fill needs {}:1", js_num(r), js_num(NON_TEXT)));
    }
    (true, ratio_down(on.r), String::new())
}

/// `dialFamily(dial, config, modes)`: the family JSON and the seed's stop.
pub fn dial_family(dial: &Dial, config: &Value, modes: &[&str]) -> Result<(Value, f64), String> {
    let neutral = dial.id == "neutral";
    let kind = if neutral || is_gray(&dial.seed)? { Some("neutral") } else { None };
    let stop = seed_stop(&dial.seed, config, kind.unwrap_or("chromatic"))?;
    let ends = neutral && (same_color(&dial.seed, PALETTE_WHITE) || same_color(&dial.seed, PALETTE_BLACK));
    let anchors: Vec<Value> = if ends {
        vec![]
    } else {
        modes
            .iter()
            .filter(|m| neutral || **m == "light")
            .map(|m| {
                let mut a = Map::new();
                a.insert("mode".into(), Value::String(m.to_string()));
                a.insert("stop".into(), json::num(stop));
                a.insert("color".into(), Value::String(dial.seed.clone()));
                a.insert("policy".into(), Value::String("exact".into()));
                Value::Object(a)
            })
            .collect()
    };
    let mut f = Map::new();
    f.insert("id".into(), Value::String(dial.id.clone()));
    let mut cs = dial.id.chars();
    let name = match cs.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), cs.as_str()),
        None => "undefined".into(),
    };
    f.insert("name".into(), Value::String(name));
    f.insert("seed".into(), Value::String(dial.seed.clone()));
    if let Some(k) = kind {
        f.insert("kind".into(), Value::String(k.into()));
    }
    if !anchors.is_empty() {
        f.insert("anchors".into(), Value::Array(anchors));
    }
    Ok((Value::Object(f), stop))
}

/// `Number(v)` as JS coerces a JSON value.
pub fn num_of(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => js_to_number(s),
        Some(Value::Array(a)) if a.is_empty() => 0.0,
        Some(Value::Array(a)) if a.len() == 1 => num_of(Some(&a[0])),
        Some(_) => f64::NAN,
    }
}

/// The anchors' order the editor writes: light first, each by stop.
pub fn sort_anchors(anchors: &mut [Value]) {
    anchors.sort_by(|a, b| {
        let (am, bm) = (a.get("mode"), b.get("mode"));
        if am == bm || (am.is_none() && bm.is_none()) {
            js_cmp(num_of(a.get("stop")) - num_of(b.get("stop")))
        } else if am.and_then(|v| v.as_str()) == Some("light") {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        }
    });
}

/// `anchorDarkFills(config, dials, fills, context, replaced)`: the
/// families with the dark anchors the generator can hold. Errors are the
/// generator's own.
pub fn anchor_dark_fills(config: &Value, dials: &[Dial], fills: &mut IndexMap<String, Fill>, ctx: &Context, replaced: &mut dyn FnMut(&str, f64)) -> Result<Value, String> {
    let cand = generate_tonal_palette(config)?;
    let t = Tools::new(&cand, ctx);
    let mut add = Vec::new();
    for (id, fill) in fills.iter_mut() {
        let seed = dials.iter().find(|f| f.id == *id).map(|f| f.seed.clone()).unwrap_or_else(|| "undefined".into());
        let (ok, r, why) = dark_exact(&t, id, &seed);
        fill.why = why;
        fill.ratio = r;
        if ok {
            add.push(id.clone());
        }
    }
    if let Some(e) = t.thrown.borrow().clone() {
        return Err(e);
    }
    let mut next = config.clone();
    for id in add {
        let stop = fills[&id].stop;
        let mut tried = next.clone();
        if let Some(Value::Array(fams)) = tried.get_mut("families") {
            for f in fams.iter_mut() {
                if f.get("id").and_then(|v| v.as_str()) != Some(id.as_str()) {
                    continue;
                }
                let mut anchor = Map::new();
                anchor.insert("mode".into(), Value::String("dark".into()));
                anchor.insert("stop".into(), json::num(stop));
                anchor.insert("color".into(), f.get("seed").cloned().unwrap_or(Value::Null));
                anchor.insert("policy".into(), Value::String("exact".into()));
                let own: Vec<Value> = match f.get("anchors") {
                    None | Some(Value::Null) => vec![],
                    Some(Value::Array(a)) => a.clone(),
                    Some(_) => vec![],
                };
                let mut others: Vec<Value> = own
                    .iter()
                    .filter(|a| !(a.get("mode").and_then(|v| v.as_str()) == Some("dark") && a.get("stop").and_then(|v| v.as_f64()) == Some(stop)))
                    .cloned()
                    .collect();
                if others.len() < own.len() {
                    replaced(&id, stop);
                }
                others.push(Value::Object(anchor));
                sort_anchors(&mut others);
                if let Some(o) = f.as_object_mut() {
                    o.insert("anchors".into(), Value::Array(others));
                }
            }
        }
        if generate_tonal_palette(&tried).is_ok() {
            next = tried;
            fills.get_mut(&id).unwrap().dark = true;
        } else {
            fills.get_mut(&id).unwrap().why = "the dark shades cannot hold your exact color and stay in order from dark to light".into();
        }
    }
    Ok(next.get("families").cloned().unwrap_or(Value::Null))
}

/// `isLookToken(token)`: a category, chart or code color, or the scrim.
pub fn is_look_token(token: &str) -> bool {
    let Some(rest) = token.strip_prefix("--color-") else { return false };
    if rest == "overlay" {
        return true;
    }
    if let Some(d) = rest.strip_prefix("data-") {
        return !d.is_empty() && d.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    }
    if let Some(s) = rest.strip_prefix("syntax-") {
        return [
            "keyword", "string", "comment", "number", "function", "type", "variable", "operator", "constant", "tag", "attribute", "property", "punctuation", "background",
        ]
        .contains(&s);
    }
    for role in ["background-", "text-", "icon-", "border-"] {
        if let Some(h) = rest.strip_prefix(role) {
            return ["red", "orange", "yellow", "green", "teal", "cyan", "blue", "purple", "pink", "gray"].contains(&h);
        }
    }
    false
}

/// The text roles a rule block can set for what it draws.
pub const TEXT_PROPS: [&str; 4] = ["color", "--color-text-primary", "--color-text-secondary", "--color-text-accent"];

/// `round2(n)`.
pub fn round2(n: f64) -> f64 {
    js_round(n * 100.0) / 100.0
}

/// A contrast check (`ContrastCheck`), as the JS object is built: its keys
/// in the order they were set.
pub type Check = Map<String, Value>;

#[allow(clippy::too_many_arguments)]
pub fn check(token: &str, mode: &str, stop: f64, preferred: f64, against: &str, ratio: f64, needs: f64, pass: bool) -> Check {
    let mut c = Map::new();
    c.insert("token".into(), Value::String(token.into()));
    c.insert("mode".into(), Value::String(mode.into()));
    c.insert("stop".into(), json::num(stop));
    c.insert("preferred".into(), json::num(preferred));
    c.insert("against".into(), Value::String(against.into()));
    c.insert("ratio".into(), json::num(ratio));
    c.insert("needs".into(), json::num(needs));
    c.insert("pass".into(), Value::Bool(pass));
    c
}

/// The token mapping of a palette (`PaletteMapping`).
pub struct Mapping {
    pub tokens: IndexMap<String, Token>,
    pub contrast: Vec<Check>,
    pub exact: IndexMap<String, IndexMap<String, String>>,
    pub unread: IndexMap<String, String>,
    pub lift: Option<IndexMap<String, IndexMap<String, Shade>>>,
    pub categories: Value,
    pub statuses: Value,
    pub cvd: Vec<Value>,
    pub code: Vec<String>,
    pub kept: Vec<Value>,
}

impl Mapping {
    pub fn tokens_json(tokens: &IndexMap<String, Token>) -> Value {
        Value::Object(json::js_key_order(tokens.iter().map(|(k, v)| (k.clone(), v.to_json())).collect()))
    }

    /// The JS object's fields, in its key order.
    pub fn fields(&self) -> Vec<(&'static str, Value)> {
        let exact: Map<String, Value> = self
            .exact
            .iter()
            .map(|(k, v)| (k.clone(), Value::Object(v.iter().map(|(m, s)| (m.clone(), Value::String(s.clone()))).collect())))
            .collect();
        let lift = match &self.lift {
            None => Value::Null,
            Some(l) => Value::Object(l.iter().map(|(g, by)| (g.clone(), Value::Object(by.iter().map(|(m, s)| (m.clone(), s.to_json())).collect()))).collect()),
        };
        vec![
            ("tokens", Self::tokens_json(&self.tokens)),
            ("contrast", Value::Array(self.contrast.iter().map(|c| Value::Object(c.clone())).collect())),
            ("exact", Value::Object(json::js_key_order(exact))),
            ("unread", Value::Object(json::js_key_order(self.unread.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect()))),
            ("lift", lift),
            ("categories", self.categories.clone()),
            ("statuses", self.statuses.clone()),
            ("cvd", Value::Array(self.cvd.clone())),
            ("code", Value::Array(self.code.iter().map(|s| Value::String(s.clone())).collect())),
            ("kept", Value::Array(self.kept.clone())),
        ]
    }
}

fn names_of(id: &str) -> (Option<&'static str>, [Option<String>; 8]) {
    match id {
        "accent" => (
            None,
            [
                Some("--color-accent".into()),
                Some("--color-on-accent".into()),
                Some("--color-text-accent".into()),
                Some("--color-icon-accent".into()),
                Some("--color-accent-muted".into()),
                None,
                None,
                Some("--focus-outline-color".into()),
            ],
        ),
        _ => {
            let w = status_word(id).unwrap_or("undefined");
            (
                Some(w),
                [
                    Some(format!("--color-{w}")),
                    Some(format!("--color-on-{w}")),
                    Some(format!("--color-text-{w}")),
                    Some(format!("--color-icon-{w}")),
                    Some(format!("--color-{w}-muted")),
                    Some(format!("--color-on-{w}-muted")),
                    Some(format!("--color-border-{w}")),
                    None,
                ],
            )
        }
    }
}

const MODES: [&str; 2] = ["light", "dark"];

/// `mapPalette(candidate, dials, fills, context)`.
pub fn map_palette(candidate: &Value, dials: &[Dial], fills: &IndexMap<String, Fill>, ctx: &Context) -> Result<Mapping, String> {
    let t = Tools::new(candidate, ctx);
    let stops = t.stops.clone();
    let has = ctx.has;
    let mut tokens: IndexMap<String, Token> = IndexMap::new();
    let mut checks: Vec<Check> = Vec::new();
    let mut exact: IndexMap<String, IndexMap<String, String>> = IndexMap::new();
    let mut unread: IndexMap<String, String> = IndexMap::new();
    let set_exactly = |k: &str| ctx.set_exactly.map(|f| f(k)).unwrap_or(false);
    let reports = |k: &str| has(k) && !set_exactly(k);
    let put = |tokens: &mut IndexMap<String, Token>, token: &str, id: &str, light: Shade, dark: Shade| {
        if has(token) {
            tokens.insert(token.to_string(), Token::new(id, light, dark));
        }
    };
    let pick = |checks: &mut Vec<Check>, token: &str, id: &str, m: &str, start: f64, on: &[(String, String)], needs: f64| -> Shade {
        let usual = toward(m);
        let mut order = stops.clone();
        order.sort_by(|a, b| {
            let d = (a - start).abs() - (b - start).abs();
            js_cmp(if d != 0.0 { d } else if (b - a).signum() == usual { 1.0 } else { -1.0 })
        });
        let scored: Vec<(f64, f64)> = order
            .iter()
            .map(|&stop| {
                let c = t.ref_(id, m, stop, None).color;
                (stop, min_of(on.iter().map(|(_, bg)| t.contrast(&c, bg))))
            })
            .collect();
        let b = scored.iter().find(|x| x.1 >= needs).copied().unwrap_or_else(|| {
            let mut best = scored[0];
            for &y in &scored[1..] {
                if y.1 > best.1 {
                    best = y;
                }
            }
            best
        });
        if reports(token) {
            let against: Vec<&str> = on.iter().map(|(n, _)| n.as_str()).collect();
            checks.push(check(token, m, b.0, start, &against.join(", "), ratio_down(b.1), needs, b.1 >= needs));
        }
        t.ref_(id, m, b.0, None)
    };
    let neutral_dial = dials.iter().find(|f| f.id == "neutral");
    if neutral_dial.is_some() {
        for (token, pair) in NEUTRAL_STOPS {
            if token == "--color-text-secondary" || token == "--color-icon-secondary" {
                continue;
            }
            let inside = NEUTRAL_INSIDE.contains(&token);
            let at = |n: f64| if inside { t.at_inside(n) } else { t.at(n) };
            let l = t.ref_("neutral", "light", at(pair[t.side("light")]), None);
            let d = t.ref_("neutral", "dark", at(pair[t.side("dark")]), None);
            put(&mut tokens, token, "neutral", l, d);
        }
        for (token, pair) in NEUTRAL_TINTS {
            let mk = |m: &str| {
                let (s, a) = pair[t.side(m)];
                t.ref_("neutral", m, t.at(s), Some(a))
            };
            put(&mut tokens, token, "neutral", mk("light"), mk("dark"));
        }
        for (token, needs) in [("--color-text-secondary", TEXT), ("--color-icon-secondary", NON_TEXT)] {
            let pair = neutral_stop(token).unwrap();
            let l = pick(&mut checks, token, "neutral", "light", t.at(pair[t.side("light")]), &t.surfaces("light", "neutral"), needs);
            let d = pick(&mut checks, token, "neutral", "dark", t.at(pair[t.side("dark")]), &t.surfaces("dark", "neutral"), needs);
            put(&mut tokens, token, "neutral", l, d);
        }
        let surface = palette_token("neutral");
        let set: Vec<(String, Option<String>)> = MODES.iter().map(|m| (m.to_string(), t.exact_of(&surface, m))).collect();
        if set.iter().any(|(_, v)| v.is_some()) {
            exact.insert(surface, set.into_iter().filter_map(|(m, v)| v.map(|v| (m, v))).collect());
        }
    }
    for f in dials {
        if f.id == "neutral" {
            continue;
        }
        let (word, [fill_t, on_t, text_t, icon_t, muted_t, on_muted_t, border_t, focus_t]) = names_of(&f.id);
        let (fill_t, on_t, text_t, icon_t, muted_t) = (fill_t.unwrap(), on_t.unwrap(), text_t.unwrap(), icon_t.unwrap(), muted_t.unwrap());
        let plain = fills.get(&f.id).cloned().unwrap_or_else(|| fill_at(f64::NAN));
        let s = plain.stop;
        let mut exact_fill: IndexMap<String, String> = IndexMap::new();
        for m in MODES {
            match t.raw_of(&fill_t, m) {
                Some(v) if !v.is_empty() => {
                    exact_fill.insert(m.into(), v);
                }
                _ => {
                    if let Some(v) = t.setting_of(&fill_t, m) {
                        if !v.is_null() {
                            unread.insert(fill_t.clone(), sval(Some(&v)).trim().to_string());
                        }
                    }
                }
            }
        }
        if !exact_fill.is_empty() {
            let mut e = IndexMap::new();
            for (m, v) in &exact_fill {
                let written = sval(t.setting_of(&fill_t, m).as_ref()).trim().to_string();
                let color = match t.parse(v) {
                    Some(rgb) if t.alpha(v) >= 1.0 => hex(&rgb),
                    _ => v.clone(),
                };
                let has_var = written.to_ascii_lowercase().contains("var(");
                e.insert(m.clone(), if has_var { format!("{written} = {color}") } else { v.clone() });
            }
            exact.insert(fill_t.clone(), e);
        }
        let mut fill: IndexMap<&str, Shade> = IndexMap::new();
        for m in MODES {
            if m == "light" || plain.dark {
                let mut r = t.ref_(&f.id, m, s, None);
                r.exact = true;
                fill.insert(m, r);
                continue;
            }
            let start = t.at(DARK_FILL);
            let passes = |st: f64| {
                let c = t.ref_(&f.id, m, st, None).color;
                t.page(&c, m, &f.id) >= NON_TEXT && t.on_for(&f.id, m, &c).r >= TEXT
            };
            let inner_sorted = |from: f64| {
                let mut v: Vec<f64> = stops.iter().copied().filter(|x| *x > 0.0 && *x < 100.0).collect();
                v.sort_by(|a, b| {
                    let d = (a - from).abs() - (b - from).abs();
                    js_cmp(if d != 0.0 { d } else { b - a })
                });
                v
            };
            let found = inner_sorted(start).into_iter().find(|&x| passes(x)).unwrap_or(start);
            fill.insert(m, t.ref_(&f.id, m, found, None));
            let near = inner_sorted(s).into_iter().find(|&x| passes(x));
            let closer = match (near, ctx.set_line) {
                (Some(near), Some(set_line)) if (near - s).abs() < (found - s).abs() => {
                    let c = t.ref_(&f.id, m, near, None).color;
                    let o = t.on_for(&f.id, m, &c);
                    format!(
                        "; for a fill closer to your color in dark: {} (shade {}, the nearest that passes, with {} text at {}:1)",
                        set_line(&fill_t, &c, Some("dark")),
                        shade_text(near),
                        text_name(&o.on),
                        js_num(ratio_down(o.r))
                    )
                }
                _ => String::new(),
            };
            if reports(&fill_t) {
                let mut c = check(&fill_t, m, found, s, "the dark page and the text on it", plain.ratio, TEXT, true);
                let either = if found == start { String::new() } else { format!("; shade {} does not pass either, so it is the nearest shade that does", shade_text(start)) };
                c.insert("note".into(), Value::String(format!("in dark, {fill_t} is shade {}, not your exact color: {}{either}{closer}", shade_text(found), plain.why)));
                checks.push(c);
            }
        }
        put(&mut tokens, &fill_t, &f.id, fill["light"].clone(), fill["dark"].clone());
        let mut on_refs = Vec::new();
        for m in MODES {
            let used = exact_fill.get(m).cloned().unwrap_or_else(|| fill[m].color.clone());
            let shown = t.solid(&used, m, &f.id);
            let o = t.on_for(&f.id, m, &shown);
            let what = if exact_fill.contains_key(m) {
                let seen = if t.alpha(&used) < 1.0 { format!(", as it shows: {}", t.solid(&used, m, &f.id)) } else { String::new() };
                format!("your exact {fill_t} ({used}{seen})")
            } else {
                format!("{fill_t} (shade {})", shade_text(fill[m].stop))
            };
            if reports(&on_t) {
                let mut c = check(&on_t, m, o.on.stop, o.first.stop, &what, ratio_down(o.r), TEXT, o.r >= TEXT);
                if o.r < TEXT {
                    c.insert(
                        "note".into(),
                        Value::String(format!(
                            "text on {what} reads at only {}:1 in {m} with white or near-black text (needs {}:1); the fill keeps your color: pick a lighter or darker {}, or set {on_t} exactly",
                            js_num(ratio_down(o.r)),
                            js_num(TEXT),
                            f.id
                        )),
                    );
                } else if o.moved {
                    c.insert(
                        "note".into(),
                        Value::String(format!(
                            "{on_t} uses {} text in {m}, not {}, so it reads at {}:1 on {what}, where {} text reads at only {}:1 (button and badge labels are normal-size text, which needs {}:1); to keep {} text anyway, set {on_t} exactly",
                            text_name(&o.on),
                            text_name(&o.first),
                            js_num(ratio_down(o.r)),
                            text_name(&o.other),
                            js_num(ratio_down(o.other_r)),
                            js_num(TEXT),
                            text_name(&o.other)
                        )),
                    );
                }
                checks.push(c);
            }
            on_refs.push(o.on);
        }
        let on_d = on_refs.pop().unwrap();
        let on_l = on_refs.pop().unwrap();
        put(&mut tokens, &on_t, &f.id, on_l, on_d);
        if has(&fill_t) {
            let used = exact_fill.get("light").cloned().unwrap_or_else(|| fill["light"].color.clone());
            let shown = t.solid(&used, "light", &f.id);
            let p = t.page(&shown, "light", &f.id);
            let mut darker = None;
            if let Some(from) = t.parse(&shown) {
                for i in 1..=100 {
                    let k = 1.0 - i as f64 / 100.0;
                    let c = hex(&[js_round(from[0] * k), js_round(from[1] * k), js_round(from[2] * k)]);
                    if t.page(&c, "light", &f.id) >= NON_TEXT {
                        darker = Some(c);
                        break;
                    }
                }
            }
            if p < NON_TEXT {
                let mut c = check(&fill_t, "light", s, s, "the light page", ratio_down(p), NON_TEXT, false);
                let note = if exact_fill.contains_key("light") {
                    format!(
                        "in light, your exact {fill_t} ({used}) stands out from the page at only {}:1, and a fill needs {}:1, so its buttons and badges may not show: give it a darker color",
                        js_num(ratio_down(p)),
                        js_num(NON_TEXT)
                    )
                } else {
                    format!(
                        "in light, your exact {} stands out from the page at only {}:1, and a fill needs {}:1, so {fill_t} buttons and badges may not show: pick a darker {}",
                        f.id,
                        js_num(ratio_down(p)),
                        js_num(NON_TEXT),
                        f.id
                    )
                };
                c.insert("note".into(), Value::String(note));
                if let Some(d) = darker {
                    let mut fix = Map::new();
                    if exact_fill.contains_key("light") {
                        fix.insert("thing".into(), Value::String(fill_t.clone()));
                        fix.insert("value".into(), Value::String(d));
                        fix.insert("mode".into(), Value::String("light".into()));
                    } else {
                        fix.insert("thing".into(), Value::String(f.id.clone()));
                        fix.insert("value".into(), Value::String(d));
                    }
                    c.insert("fix".into(), Value::Object(fix));
                }
                checks.push(c);
            }
        }
        let muted_of = |m: &str| -> Shade {
            let i = t.side(m);
            let (st, alpha): (f64, Option<&str>) = if word.is_some() {
                if i == 0 {
                    (STATUS_MUTED.0, None)
                } else {
                    (STATUS_MUTED.1 .0, Some(STATUS_MUTED.1 .1))
                }
            } else {
                (ACCENT_MUTED[i], None)
            };
            let usual = if i == 0 { 1.0 } else { -1.0 };
            let mut order = stops.clone();
            order.sort_by(|a, b| {
                let d = (a - st).abs() - (b - st).abs();
                js_cmp(if d != 0.0 { d } else if (b - a).signum() == usual { 1.0 } else { -1.0 })
            });
            let own = fill[m].stop;
            let away = order.iter().copied().find(|x| *x != own);
            t.ref_(&f.id, m, away.unwrap_or(order[0]), alpha)
        };
        let muted_l = muted_of("light");
        let muted_d = muted_of("dark");
        put(&mut tokens, &muted_t, &f.id, muted_l.clone(), muted_d.clone());
        let muted_seen = |m: &str| -> Vec<(String, String)> {
            match t.raw_of(&muted_t, m).filter(|v| !v.is_empty()) {
                Some(own) => t
                    .surfaces(m, &f.id)
                    .iter()
                    .map(|(n, bg)| (format!("your exact {muted_t} over {n}"), hex(&composite_over(t.rgb_of(&own), t.alpha(&own), t.rgb_of(bg)))))
                    .collect(),
                None => t.over(&muted_t, if m == "light" { &muted_l } else { &muted_d }, &t.surfaces(m, &f.id)),
            }
        };
        let mut text_refs = Vec::new();
        for m in MODES {
            let mut grounds = t.surfaces(m, &f.id);
            grounds.extend(muted_seen(m));
            let shown = exact_fill.get(m).map(|v| t.solid(v, m, &f.id));
            let start = match &shown {
                Some(sh) => {
                    let mut x = stops[0];
                    for &y in &stops[1..] {
                        if perceptual_delta(&t.ref_(&f.id, m, y, None).color, sh) < perceptual_delta(&t.ref_(&f.id, m, x, None).color, sh) {
                            x = y;
                        }
                    }
                    x
                }
                None => s,
            };
            let own = match &shown {
                Some(sh) => Some(Shade { color: sh.clone(), ..t.ref_(&f.id, m, start, None) }),
                None if fill[m].exact => Some(t.ref_(&f.id, m, s, None)),
                None => None,
            };
            let shade = match own {
                Some(own) => {
                    let r = min_of(grounds.iter().map(|(_, bg)| t.contrast(&own.color, bg)));
                    if r >= TEXT && shown.is_none() {
                        if reports(&text_t) {
                            let against: Vec<&str> = grounds.iter().map(|(n, _)| n.as_str()).collect();
                            checks.push(check(&text_t, m, s, s, &against.join(", "), ratio_down(r), TEXT, true));
                        }
                        own
                    } else {
                        let before = checks.len();
                        let moved = pick(&mut checks, &text_t, &f.id, m, start, &grounds, TEXT);
                        if r < TEXT && checks.len() > before && (moved.stop != start || shown.as_deref().map(|s| !s.is_empty()).unwrap_or(false)) {
                            let low: Vec<String> = grounds
                                .iter()
                                .map(|(n, bg)| (n.clone(), t.contrast(&own.color, bg)))
                                .filter(|(_, x)| *x < TEXT)
                                .map(|(n, x)| format!("{}:1 on {n}", js_num(ratio_down(x))))
                                .collect();
                            let what = if f.id == "accent" { "links and accent text".to_string() } else { format!("{} text and icons", f.id) };
                            let note = format!(
                                "{text_t} {m}: your exact color ({}) reads at only {} (text needs {}:1), so {what} use shade {} ({}), the nearest that reads; the fill keeps your color, and an exact {text_t} keeps any color you give it",
                                own.color,
                                low.join(", "),
                                js_num(TEXT),
                                shade_text(moved.stop),
                                moved.color
                            );
                            checks.last_mut().unwrap().insert("note".into(), Value::String(note));
                        }
                        moved
                    }
                }
                None => pick(&mut checks, &text_t, &f.id, m, t.at(TEXT_STOP[t.side(m)]), &grounds, TEXT),
            };
            text_refs.push(shade);
        }
        let text_d = text_refs.pop().unwrap();
        let text_l = text_refs.pop().unwrap();
        put(&mut tokens, &text_t, &f.id, text_l.clone(), text_d.clone());
        put(&mut tokens, &icon_t, &f.id, text_l, text_d);
        if let Some(on_muted) = on_muted_t {
            let l = pick(&mut checks, &on_muted, &f.id, "light", t.at(ON_MUTED[t.side("light")]), &muted_seen("light"), TEXT);
            let d = pick(&mut checks, &on_muted, &f.id, "dark", t.at(ON_MUTED[t.side("dark")]), &muted_seen("dark"), TEXT);
            put(&mut tokens, &on_muted, &f.id, l, d);
        }
        if let Some(border) = border_t {
            let l = t.ref_(&f.id, "light", t.at(BORDER[t.side("light")]), None);
            let d = t.ref_(&f.id, "dark", t.at(BORDER[t.side("dark")]), None);
            put(&mut tokens, &border, &f.id, l, d);
        }
        if let Some(focus) = focus_t {
            if exact_fill.is_empty() {
                let l = pick(&mut checks, &focus, &f.id, "light", fill["light"].stop, &t.surfaces("light", &f.id), NON_TEXT);
                let d = pick(&mut checks, &focus, &f.id, "dark", fill["dark"].stop, &t.surfaces("dark", &f.id), NON_TEXT);
                put(&mut tokens, &focus, &f.id, l, d);
            }
        }
    }
    let lift = map_lift(&t, candidate, neutral_dial.is_some(), &tokens, &mut checks);
    let look = if ctx.editor {
        super::editor_look::grow_look(candidate, dials, ctx, &mut tokens, &MODES, &set_exactly, &t)
    } else {
        super::editor_look::EditorLook::none()
    };
    if let Some(e) = t.thrown.borrow().clone() {
        return Err(e);
    }
    Ok(Mapping {
        tokens,
        contrast: checks.into_iter().filter(|c| c.get("note").and_then(|v| v.as_str()) != Some("")).collect(),
        exact,
        unread,
        lift,
        categories: look.categories,
        statuses: look.statuses,
        cvd: look.cvd,
        code: look.code,
        kept: look.kept,
    })
}

/// One block of a part's styles.
fn part_style<'v>(components: Option<&'v Value>, part: &str, block: &str) -> Option<&'v Map<String, Value>> {
    components?.get(part)?.as_object()?.get(block)?.as_object()
}

/// The lifted secondary text of LIFT_PARTS.
fn map_lift(t: &Tools, candidate: &Value, neutral: bool, tokens: &IndexMap<String, Token>, checks: &mut Vec<Check>) -> Option<IndexMap<String, IndexMap<String, Shade>>> {
    let ctx = t.ctx;
    let value_of = |m: &str, token: &str| -> Option<String> {
        let v = t.raw_of(token, m).or_else(|| tokens.get(token).map(|x| x.mode(m).color.clone())).or_else(|| ctx.base_of(m, token).map(|v| sval(Some(v))));
        v.filter(|v| !v.is_empty() && t.parse(v).is_some())
    };
    let start_text = |m: &str| -> Option<String> {
        let v = tokens.get("--color-text-secondary").map(|x| x.mode(m).color.clone()).or_else(|| ctx.base_of(m, "--color-text-secondary").map(|v| sval(Some(v))));
        v.filter(|v| !v.is_empty()).and_then(|v| t.parse(&v)).map(|rgb| hex(&rgb))
    };
    let grays = |m: &str| -> Option<(Value, bool)> {
        if neutral {
            return Some((candidate["palette"]["neutral"].get(m).cloned().unwrap_or(Value::Object(Map::new())), true));
        }
        let seed = start_text(m)?;
        grown_grays(&seed, m).map(|r| (r, false))
    };
    let drawn = |name: &str, color: &str, under: &[(String, String)]| -> Vec<(String, String)> {
        let top = t.rgb_of(color);
        let a = t.alpha(color);
        under.iter().map(|(n, c)| (format!("{name} over {n}"), hex(&composite_over(top, a, t.rgb_of(c))))).collect()
    };
    let parts = lift_parts();
    let grounds_info = lift_grounds();
    let mut found: IndexMap<String, IndexMap<String, Shade>> = IndexMap::new();
    let mut seen_grounds: Vec<String> = Vec::new();
    for (_, _, g) in &parts {
        if !seen_grounds.contains(g) {
            seen_grounds.push(g.clone());
        }
    }
    for ground in seen_grounds {
        let (_, what, parts_words) = grounds_info.iter().find(|x| x.0 == ground).cloned().unwrap();
        let base_lift = |m: &str| -> Option<String> {
            for (part, block, g) in &parts {
                if *g != ground {
                    continue;
                }
                let v = part_style(ctx.base.and_then(|b| b.get("components")), part, block).and_then(|s| s.get("--color-text-secondary"));
                let pair = sides(v);
                let c = pair.and_then(|p| p.get(if m == "light" { 0 } else { 1 }).cloned()).map(|c| c.trim().to_string());
                if let Some(rgb) = c.filter(|c| !c.is_empty()).and_then(|c| t.parse(&c)) {
                    return Some(hex(&rgb));
                }
            }
            None
        };
        let mut by_mode: IndexMap<String, Shade> = IndexMap::new();
        for m in MODES {
            let own = t.raw_of("--color-text-secondary", m).filter(|v| !v.is_empty());
            let literal = |by_mode: &mut IndexMap<String, Shade>| {
                by_mode.insert(m.into(), Shade::new(0.0, own.clone().unwrap_or_default()).with_family("literal"));
            };
            let fill_color = value_of(m, &ground);
            let g = grays(m);
            let text_color = start_text(m);
            let (Some(fill_color), Some((ramp, palette)), Some(text_color)) = (fill_color, g, text_color) else {
                if own.is_some() {
                    literal(&mut by_mode);
                    continue;
                }
                break;
            };
            let seen = drawn(&what, &fill_color, &t.surfaces(m, "neutral"));
            let hover = value_of(m, "--color-overlay-hover");
            let mut on = seen.clone();
            if let Some(h) = hover.filter(|h| t.alpha(h) > 0.0) {
                for (n, c) in drawn("a hover", &h, &seen) {
                    let n = match n.strip_prefix("a hover over ") {
                        Some(rest) if !rest.contains('\n') => format!("{rest} under a hover"),
                        _ => n,
                    };
                    on.push((n, c));
                }
            }
            let rc = |k: f64| sval(ramp.get(js_num(k)));
            let mut keys: Vec<f64> = js_keys(Some(&ramp)).iter().map(|k| js_to_number(k)).collect();
            keys.sort_by(|a, b| js_cmp(a - b));
            if let Some(o) = &own {
                if t.parse(o).is_some() && min_of(on.iter().map(|(_, bg)| t.contrast(o, bg))) >= TEXT {
                    literal(&mut by_mode);
                    continue;
                }
            }
            let own_rgb = own.as_deref().and_then(|o| t.parse(o));
            let from = own_rgb.map(|r| hex(&r)).or_else(|| base_lift(m)).unwrap_or(text_color);
            let mut start = keys[0];
            for &y in &keys[1..] {
                if perceptual_delta(&rc(y), &from) < perceptual_delta(&rc(start), &from) {
                    start = y;
                }
            }
            let tw = toward(m);
            keys.sort_by(|a, b| {
                let d = (a - start).abs() - (b - start).abs();
                js_cmp(if d != 0.0 { d } else if (b - a).signum() == tw { 1.0 } else { -1.0 })
            });
            let scored: Vec<(f64, f64)> = keys.iter().map(|&stop| (stop, min_of(on.iter().map(|(_, bg)| t.contrast(&rc(stop), bg))))).collect();
            let b = scored.iter().find(|x| x.1 >= TEXT).copied().unwrap_or_else(|| {
                let mut best = scored[0];
                for &y in &scored[1..] {
                    if y.1 > best.1 {
                        best = y;
                    }
                }
                best
            });
            by_mode.insert(m.into(), if palette { t.ref_("neutral", m, b.0, None) } else { Shade::new(b.0, rc(b.0)).with_family("literal") });
            let moved = hex(&t.rgb_of(&rc(b.0))) != from;
            if b.1 < TEXT || moved {
                let mut c = check("--color-text-secondary", m, b.0, start, &format!("{what} over the surfaces"), ratio_down(b.1), TEXT, b.1 >= TEXT);
                c.insert("dials".into(), Value::Array(vec![Value::String("accent".into()), Value::String("neutral".into())]));
                let note = if b.1 >= TEXT {
                    format!(
                        "--color-text-secondary on {parts_words} uses {} in {m}, not {from}, so it stays readable ({}:1) on {what} and under a hover",
                        rc(b.0),
                        js_num(ratio_down(b.1))
                    )
                } else {
                    format!(
                        "--color-text-secondary on {parts_words} reads at only {}:1 in {m} on {what} even at {}, the most contrasting gray (needs {}:1): pick another accent or neutral, or set --color-text-secondary on those parts exactly",
                        js_num(ratio_down(b.1)),
                        rc(b.0),
                        js_num(TEXT)
                    )
                };
                c.insert("note".into(), Value::String(note));
                checks.push(c);
            }
        }
        if MODES.iter().all(|m| by_mode.contains_key(*m)) {
            found.insert(ground, by_mode);
        }
    }
    (!found.is_empty()).then_some(found)
}

/// `sides(v)`: a part-style value's light and dark halves.
fn sides(v: Option<&Value>) -> Option<Vec<String>> {
    match v {
        Some(Value::Array(a)) => Some(a.iter().map(|x| sval(Some(x))).collect()),
        Some(Value::String(s)) => {
            let tr = s.trim();
            match tr.strip_prefix("light-dark(").and_then(|r| r.strip_suffix(')')) {
                Some(inner) if !inner.is_empty() => Some(split_top_comma(inner)),
                _ => Some(vec![s.clone(), s.clone()]),
            }
        }
        _ => None,
    }
}

/// `splitTopComma(value)`.
pub fn split_top_comma(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in value.chars() {
        if c == '(' {
            depth += 1;
        }
        if c == ')' {
            depth -= 1;
        }
        if depth == 0 && c == ',' {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

/// `Math.max` of a list, for callers outside this module.
pub fn max_list(xs: &[f64]) -> f64 {
    max_of(xs.iter().copied())
}

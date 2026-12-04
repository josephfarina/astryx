//! compileTheme's last passes, after every setting is written: the heading
//! font and scale, the fills that follow the surface, the field edges, a
//! flat panel's pieces, the tokens written per mode, the role colors, the
//! phone rules, the bars and the later longhands.

use super::super::colors::{alpha_of, hex, hex_to_oklch, oklab_coordinates, oklab_coordinates_to_hex, parse_color, ratio};
use super::super::fonts::font_of;
use super::super::js::*;
use super::super::parts::rec_field;
use super::super::reads::field_edge_tokens;
use super::{Compile, Sx};
use crate::commands::experimental::theme_editor::err::R;
use crate::commands::experimental::theme_editor::jsr;
use crate::json::{Map, Value};

const SURFACE_FAMILY: [&str; 5] = ["--color-background-card", "--color-background-popover", "--color-background-muted", "--color-syntax-background", "--color-skeleton"];
const SMALL_STEPS: [(&str, f64); 5] = [("--font-size-sm", -1.0), ("--font-size-xs", -2.0), ("--font-size-2xs", -3.0), ("--font-size-3xs", -4.0), ("--font-size-4xs", -5.0)];
const PHONE_TYPE: &str = r"^--font-family|^--(text-[a-z0-9-]+|font)-weight";

fn is_piece_fill(k: &str) -> bool {
    (k.starts_with("--color-background-") && !jsr::test(r"^--color-background-(body|surface|card|popover|inverted)$", "", k)) || k == "--color-skeleton"
}

impl<'a> Compile<'a> {
    fn typo_family(&self, role: &str) -> Option<String> {
        self.theme.get("typography").and_then(|t| t.get(role)).and_then(|r| r.get("family")).filter(|v| !v.is_null()).map(|v| js_str(Some(v)))
    }

    pub fn finish(&mut self) -> R<Obj> {
        // A body font set alone keeps the base theme's heading font.
        let has_body = self.theme.get("typography").and_then(|t| t.get("body")).map_or(false, |v| !v.is_null());
        let has_heading = self.theme.get("typography").and_then(|t| t.get("heading")).map_or(false, |v| !v.is_null());
        if has_body && !has_heading {
            if let Some(h) = self.base_tok("light", "--font-family-heading").filter(|h| !h.is_empty()) {
                let f = font_of(&h);
                let typo = obj(&mut self.theme, "typography");
                let e = obj(typo, "heading");
                e.insert("family".into(), Value::String(f.family));
                e.insert("fallbacks".into(), Value::String(f.fallbacks));
            }
        }
        self.heading_title_font();
        self.scale_steps();
        self.surface_family();
        self.flat_panels();
        self.write_tokens();
        for r in super::super::finish::role_reach(self.ctx, &self.data, self.base) {
            let mine: Option<Value> = match &r.value {
                Some(v) => Some(Value::String(v.clone())),
                None => self.theme.get("tokens").and_then(|t| t.get(&r.prop)).filter(|v| !v.is_null()).cloned(),
            };
            let Some(mine) = mine else { continue };
            let mut f = Obj::new();
            f.insert("thing".into(), Value::String(String::new()));
            f.insert("value".into(), Value::String(String::new()));
            if let Some(w) = &r.when {
                f.insert("when".into(), Value::String(w.clone()));
            }
            let sx = Sx { id: None, f };
            let b = self.block(&sx, &r.part);
            if b.get(&r.prop).map_or(true, |v| v.is_null()) {
                let v = match &mine {
                    Value::Array(a) => format!("light-dark({}, {})", js_str(a.first()), js_str(a.get(1))),
                    other => js_str(Some(other)),
                };
                b.insert(r.prop.clone(), Value::String(v));
            }
        }
        self.phone();
        let mut notes = std::mem::take(&mut self.compile_notes);
        super::super::finish::bar_reach(self.ctx, &mut self.theme, &mut notes);
        self.compile_notes = notes;
        let base_blocks = self.base.get("components").cloned().unwrap_or(Value::Null);
        let comps = self.comps().clone();
        let mut out = Map::new();
        for (target, ks) in comps {
            let Value::Object(ks) = ks else {
                out.insert(target, ks);
                continue;
            };
            let mut nks = Map::new();
            for (key, mut b) in ks {
                super::super::finish::later_longhands_as_sides(&mut b, base_blocks.get(&target).and_then(|t| t.get(&key)));
                if key == "selected" && !strs(rec_field(self.ctx, &target, "contains")).is_empty() {
                    super::super::finish::text_color_reaches_inside(&mut b);
                }
                nks.insert(key, b);
            }
            out.insert(target, Value::Object(nks));
        }
        self.theme.insert("components".into(), Value::Object(out));
        if self.theme.get("tokens").and_then(|t| t.as_object()).map_or(false, |t| t.is_empty()) {
            del(&mut self.theme, "tokens");
        }
        if self.theme.get("components").and_then(|t| t.as_object()).map_or(false, |t| t.is_empty()) {
            del(&mut self.theme, "components");
        }
        Ok(std::mem::take(&mut self.theme))
    }

    fn heading_title_font(&mut self) {
        let latest = |me: &Self, f: &dyn Fn(&Sx) -> bool| me.settings.iter().rev().find(|x| f(x)).cloned();
        let font_family_of = |me: &Self, token: &str, from_tok: bool| -> String {
            let v = if from_tok { me.tok_half(token, "light") } else { None };
            font_of(&v.or_else(|| me.base_tok("light", token)).unwrap_or_default()).family
        };
        let base_one = font_family_of(self, "--font-family-heading", false) == font_family_of(self, "--font-family-body", false);
        let said = latest(self, &|x| sf(&x.f, "source") == Some("dial") && x.thing() == "font" && sf(&x.f, "on") == Some("heading")).or_else(|| {
            if base_one {
                latest(self, &|x| (sf(&x.f, "source") == Some("dial") && x.thing() == "font" && sf(&x.f, "on") == Some("body")) || (sf(&x.f, "source") == Some("token") && x.thing() == "--font-family-body" && !truthy(&x.f, "on")))
            } else {
                None
            }
        });
        let drawn = |me: &Self, role: &str| -> String {
            let tk = format!("--font-family-{role}");
            if me.tok_half(&tk, "light").is_some() {
                font_family_of(me, &tk, true)
            } else {
                me.typo_family(role).unwrap_or_else(|| font_family_of(me, &tk, false))
            }
        };
        let heading = drawn(self, "heading");
        let body = drawn(self, "body");
        let Some(said) = said else { return };
        if heading.is_empty() || heading == body {
            return;
        }
        for t in self.heading_elements("font-family", &|k| k == "--font-family-heading") {
            let own_font = self.settings.clone().iter().any(|x| sf(&x.f, "source") == Some("property") && x.thing() == "font-family" && !truthy(&x.f, "when") && !truthy(&x.f, "state") && self.parts(x).iter().any(|p| *p == t || strs(rec_field(self.ctx, p, "contains")).contains(&t)));
            if !own_font {
                let sx = said.with("on", None).with("mode", None);
                self.block(&sx, &t).insert("fontFamily".into(), Value::String("var(--font-family-heading)".into()));
            }
        }
    }

    fn scale_steps(&mut self) {
        let scale = self.theme.get("typography").and_then(|t| t.get("scale")).cloned();
        if let Some(sc) = scale.as_ref().filter(|v| !v.is_null()) {
            let r = sc.get("ratio").and_then(|v| v.as_f64());
            if r != Some(1.2) {
                let base = sc.get("base").and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
                for (k, step) in SMALL_STEPS {
                    if !self.settings.iter().any(|x| sf(&x.f, "source") == Some("token") && x.thing() == k && !truthy(&x.f, "on")) {
                        let v = round(base * crate::js::jsmath::pow(1.2, step)) / 16.0;
                        self.put_tok(k, &format!("{}rem", num(v)), None);
                    }
                }
            }
            let weight_tokens: Vec<String> = self.tokens.keys().filter(|k| jsr::test(r"^--font-weight-[a-z]+$", "", k)).cloned().collect();
            let as_ref = |me: &Self, v: &str| -> String {
                match weight_tokens.iter().find(|w| me.base_tok("light", w).or_else(|| me.tokens.get(*w).map(|x| js_str(Some(x)))).as_deref() == Some(v)) {
                    Some(n) => format!("var({n})"),
                    None => v.to_string(),
                }
            };
            let hwt: Vec<String> = self.tokens.keys().filter(|k| jsr::test(r"^--text-(heading|display)-\d-weight$", "", k)).cloned().collect();
            let mut heading: Vec<(String, String)> = vec![];
            for k in hwt {
                let level = jsr::group(r"^--text-heading-(\d)-weight$", "", &k, 1);
                let weight = self.tok_half(&k, "light").or_else(|| self.base_tok("light", &k).map(|b| as_ref(self, &b)));
                let Some(weight) = weight else { continue };
                if !self.tok.contains_key(&k) {
                    self.put_tok(&k, &weight, None);
                }
                if let Some(l) = level {
                    heading.push((l, weight));
                }
            }
            if !heading.is_empty() {
                let typo = obj(&mut self.theme, "typography");
                let h = obj(typo, "heading");
                let w = obj(h, "weights");
                for (l, v) in heading {
                    w.insert(l, Value::String(v));
                }
                *w = crate::json::js_key_order(std::mem::take(w));
            }
        }
    }

    fn pinned(&mut self, k: &str, m: &str) -> bool {
        self.own_token_values().contains_key(k) || self.settings.iter().any(|x| sf(&x.f, "source") == Some("token") && x.thing() == k && !truthy(&x.f, "on") && !truthy(&x.f, "when") && !truthy(&x.f, "state") && (!truthy(&x.f, "mode") || sf(&x.f, "mode") == Some(m)))
    }

    /// `written(k, m)`.
    fn written(&self, k: &str, m: &str) -> Option<String> {
        fn half(me: &Compile, raw: Option<String>, depth: usize, m: &str) -> Option<String> {
            let raw = raw?;
            if depth > 4 {
                return None;
            }
            let mut v = jsr::trim(&raw).to_string();
            if let Some(p) = jsr::group(r"^light-dark\((.*)\)$", "s", &v, 1) {
                let chars: Vec<char> = p.chars().collect();
                let mut d = 0i32;
                let mut cut: Option<usize> = None;
                let mut u16pos = 0usize;
                let mut cut16 = 0usize;
                for ch in &chars {
                    match ch {
                        '(' => d += 1,
                        ')' => d -= 1,
                        ',' if d == 0 => {
                            cut = Some(u16pos);
                            cut16 = u16pos;
                            break;
                        }
                        _ => {}
                    }
                    u16pos += ch.len_utf16();
                }
                if cut.is_none() {
                    return None;
                }
                let n = jsr::len16(&p);
                v = jsr::trim(&if m == "light" { jsr::slice16(&p, 0, cut16) } else { jsr::slice16(&p, cut16 + 1, n) }).to_string();
            }
            if let Some(r) = jsr::group(r"^var\(\s*(--[a-z0-9-]+)\s*\)$", "i", &v, 1) {
                return half(me, me.tok_half(&r, m).or_else(|| me.base_tok(m, &r)), depth + 1, m);
            }
            Some(v)
        }
        let v = half(self, self.tok_half(k, m), 0, m)?;
        let rgb = parse_color(&v)?;
        if alpha_of(&v) >= 1.0 {
            Some(hex(&rgb))
        } else {
            None
        }
    }

    fn base_color(&self, k: &str, m: &str) -> Option<String> {
        let v = self.base_tok(m, k)?;
        let rgb = parse_color(jsr::trim(&v))?;
        if alpha_of(&v) >= 1.0 {
            Some(hex(&rgb))
        } else {
            None
        }
    }

    fn surface_family(&mut self) {
        for m in ["light", "dark"] {
            if self.mode_only.map_or(false, |o| o != m) {
                continue;
            }
            let surface = if self.pinned("--color-background-surface", m) { self.written("--color-background-surface", m) } else { None };
            let base_surface = self.base_color("--color-background-surface", m);
            let base_page = self.base_color("--color-background-body", m);
            let page = self.written("--color-background-body", m).or(base_page.clone()).or(base_surface.clone());
            if let (Some(surface), Some(base_surface)) = (&surface, &base_surface) {
                for k in SURFACE_FAMILY {
                    if !(self.tokens.contains_key(k) || self.base_tok(m, k).is_some()) || self.pinned(k, m) {
                        continue;
                    }
                    let Some(from) = self.base_color(k, m) else { continue };
                    let [sl, sa, sb] = oklab_coordinates(surface);
                    let [from_l, _, _] = oklab_coordinates(&from);
                    let [bsl, _, _] = oklab_coordinates(base_surface);
                    let l = max(0.0, min(1.0, sl + from_l - bsl));
                    let mut color = oklab_coordinates_to_hex([l, sa, sb]);
                    if let (Some(bp), Some(pg)) = (&base_page, &page) {
                        let [bpl, _, _] = oklab_coordinates(bp);
                        let [pl, _, _] = oklab_coordinates(pg);
                        let inside = |x: f64, a: f64, b: f64| x >= min(a, b) && x <= max(a, b);
                        if inside(from_l, bpl, bsl) && !inside(oklab_coordinates(&color)[0], pl, sl) {
                            color = if (l - pl).abs() <= (l - sl).abs() { pg.clone() } else { surface.clone() };
                        }
                    }
                    self.put_tok(k, &color, Some(m));
                }
            }
            let border = if self.pinned("--color-border", m) { self.written("--color-border", m) } else { None };
            let field_edges = field_edge_tokens(self.ctx);
            let mut edges = field_edges.clone();
            if !field_edges.iter().any(|e| e.0 == "--color-border-emphasized") {
                edges.push(("--color-border-emphasized".into(), field_edges.first().map(|e| e.1.clone()).unwrap_or_else(|| "--color-background-surface".into())));
            }
            if let Some(border) = border {
                for (token, fill_tok) in &edges {
                    if token == "--color-border" || self.pinned(token, m) {
                        continue;
                    }
                    let fill = self.written(fill_tok, m).or_else(|| self.base_color(fill_tok, m)).or_else(|| self.written("--color-background-surface", m)).or_else(|| self.base_color("--color-background-surface", m));
                    let Some(fill) = fill else { continue };
                    let Some(shade) = shade_at(&border, &fill, 3.0) else { continue };
                    self.put_tok(token, &shade, Some(m));
                    if shade.to_lowercase() != border.to_lowercase() {
                        let who = if field_edges.iter().any(|e| e.0 == *token && e.1 == *fill_tok) { "fields" } else { "cards and dividers" };
                        let name = self.data.name.clone();
                        let q = crate::discovery::package_manager::quote_command_argument(&border);
                        let mode_flag = if self.data.mode == "both" { format!(" --mode {m}") } else { String::new() };
                        let p = crate::commands::experimental::theme_editor::tables::P;
                        self.note(format!("{who} kept at 3:1: their edge ({token}) is {shade} in {m} mode, the nearest shade of {border} that reads on their fill; for the exact color: `{p} set {name} {token} {q}{mode_flag}`"));
                    }
                }
            }
        }
    }

    /// `shown(k, m)`.
    fn shown(&self, k: &str, m: &str) -> Option<String> {
        let mut v = self.tok_half(k, m).or_else(|| self.base_tok(m, k)).unwrap_or_default();
        for _ in 0..4 {
            let Some(r) = jsr::group(r"^var\(\s*(--[\w-]+)\s*\)$", "", jsr::trim(&v), 1) else { break };
            v = self.tok_half(&r, m).or_else(|| self.base_tok(m, &r)).unwrap_or_default();
        }
        let rgb = parse_color(jsr::trim(&v))?;
        if alpha_of(&v) >= 1.0 {
            Some(hex(&rgb))
        } else {
            None
        }
    }

    fn flat_panels(&mut self) {
        for t in surface_parts().clone() {
            let own = super::super::parts::own_of(self.ctx, &t).and_then(|o| o.get("background-color")).and_then(|b| b.get("values")).and_then(|v| v.get(0)).map(|v| js_str(Some(v))).and_then(|v| jsr::group(r"^var\(\s*(--[\w-]+)\s*\)$", "", &v, 1));
            let keys: Vec<String> = self.theme.get("components").and_then(|c| c.get(&t)).and_then(|c| c.as_object()).map(|o| o.keys().cloned().collect()).unwrap_or_default();
            for bk in keys {
                let path = vec![t.clone(), bk.clone()];
                let is_muted = self.theme.get("components").and_then(|c| c.get(&t)).and_then(|c| c.get(&bk)).and_then(|b| b.get("backgroundColor")).and_then(|v| v.as_str()) == Some("var(--color-background-muted)");
                let Some(own) = own.clone().filter(|_| is_muted) else { continue };
                let own_fill = |me: &Self, m: &str| me.settings.iter().any(|x| sf(&x.f, "source") == Some("property") && jsr::test(r"^background(-color)?$", "", &x.thing()) && !truthy(&x.f, "state") && (!truthy(&x.f, "mode") || sf(&x.f, "mode") == Some(m)) && me.parts(x).contains(&t));
                let mut tint: [Option<String>; 2] = [None, None];
                let mut edge: [Option<String>; 2] = [None, None];
                for (i, m) in ["light", "dark"].iter().enumerate() {
                    let Some(fill) = self.shown("--color-background-muted", m) else { continue };
                    tint[i] = Some(fill.clone());
                    let surface = self.shown(&own, m);
                    let line = self.shown("--color-border-emphasized", m);
                    let (Some(surface), Some(line)) = (surface, line) else { continue };
                    if own_fill(self, m) {
                        continue;
                    }
                    let rgb = |x: &str| parse_color(x).unwrap();
                    let need = ratio(&rgb(&line), &rgb(&surface));
                    let [mut l, a, bb] = oklab_coordinates(&line);
                    let away = if oklab_coordinates(&fill)[0] > 0.5 { -1.0 } else { 1.0 };
                    let mut stepped = line.clone();
                    let mut i2 = 0;
                    while i2 < 40 && ratio(&rgb(&stepped), &rgb(&fill)) < need {
                        l = max(0.0, min(1.0, l + away * 0.02));
                        stepped = oklab_coordinates_to_hex([l, a, bb]);
                        i2 += 1;
                    }
                    if stepped != line {
                        edge[i] = Some(stepped);
                    }
                }
                if tint[0].is_none() && tint[1].is_none() {
                    continue;
                }
                let bg = match (&tint[0], &tint[1]) {
                    (Some(l), Some(d)) if l != d => format!("light-dark({l}, {d})"),
                    _ => tint[0].clone().or(tint[1].clone()).unwrap(),
                };
                let mut writes: Vec<(String, String)> = vec![("backgroundColor".into(), bg)];
                for k in self.tokens.keys().filter(|k| is_piece_fill(k)).cloned().collect::<Vec<_>>() {
                    if k == own {
                        continue;
                    }
                    let mut blends = [false, false];
                    for (i, m) in ["light", "dark"].iter().enumerate() {
                        if own_fill(self, m) {
                            blends[i] = false;
                            continue;
                        }
                        let v = self.shown(&k, m);
                        blends[i] = k == "--color-background-muted"
                            || match (&v, &tint[i]) {
                                (Some(v), Some(f)) => hex_to_oklch(v).1 < 0.02 && ratio(&parse_color(v).unwrap(), &parse_color(f).unwrap()) < 1.25,
                                _ => false,
                            };
                    }
                    if blends[0] && blends[1] {
                        writes.push((k.clone(), format!("var({own})")));
                    } else if blends[0] || blends[1] {
                        let sh = |me: &Self, m: &str| me.shown(&k, m).unwrap_or_else(|| "null".into());
                        writes.push((k.clone(), format!("light-dark({}, {})", if blends[0] { format!("var({own})") } else { sh(self, "light") }, if blends[1] { format!("var({own})") } else { sh(self, "dark") })));
                    }
                }
                if edge[0].is_some() || edge[1].is_some() {
                    let e = |me: &Self, i: usize, m: &str| edge[i].clone().or_else(|| me.shown("--color-border-emphasized", m)).unwrap_or_else(|| "null".into());
                    writes.push(("--color-border-emphasized".into(), format!("light-dark({}, {})", e(self, 0, "light"), e(self, 1, "dark"))));
                }
                let b = self.at(&path);
                for (k, v) in writes {
                    b.insert(k, Value::String(v));
                }
            }
        }
    }

    /// `shownHalf(k, side)`.
    fn shown_half(&self, k: &str, side: &str) -> Option<String> {
        let held = self.base_tok(side, k);
        let core = self.tokens.get(k).filter(|v| !v.is_null()).map(|v| js_str(Some(v)));
        let r = jsr::group(r"^var\(\s*(--[\w-]+)\s*\)$", "", jsr::trim(&core.clone().unwrap_or_default()), 1);
        if let Some(r) = r {
            if held.is_none() || self.base_tok(side, &r) == held {
                return core;
            }
        }
        held.or(core)
    }

    fn write_tokens(&mut self) {
        let mut out = Map::new();
        for (k, h) in self.tok.clone() {
            let l = h.light.clone().or_else(|| self.shown_half(&k, "light"));
            let d = h.dark.clone().or_else(|| self.shown_half(&k, "dark"));
            let jv = |x: &Option<String>| x.clone().map(Value::String).unwrap_or(Value::Null);
            let v = if l == d {
                jv(&l)
            } else if self.is_color(&k) {
                Value::Array(vec![jv(&l), jv(&d)])
            } else if self.mode_only == Some("dark") {
                jv(&d)
            } else {
                jv(&l)
            };
            out.insert(k, v);
        }
        let t = obj(&mut self.theme, "tokens");
        for (k, v) in out {
            t.insert(k, v);
        }
    }

    fn phone(&mut self) {
        let mut phone: Map<String, Value> = Map::new();
        for x in &self.settings {
            if sf(&x.f, "source") == Some("token") && !truthy(&x.f, "on") && !truthy(&x.f, "mode") && jsr::test(PHONE_TYPE, "", &x.thing()) {
                phone.insert(x.thing(), x.f.get("value").cloned().unwrap_or(Value::Null));
            }
        }
        let hw = self.settings.iter().rev().find(|x| x.thing() == "headings" && sf(&x.f, "axis") != Some("tracking") && !truthy(&x.f, "on")).cloned();
        if let Some(hw) = hw {
            if let Some(w) = top("headingWeights").get(hw.value()).filter(|w| !w.is_null()) {
                for k in self.tokens.keys().filter(|k| jsr::test(r"^--text-(heading|display)-\d-weight$", "", k)) {
                    if phone.get(k).map_or(true, |v| v.is_null()) {
                        phone.insert(k.clone(), w.clone());
                    }
                }
            }
        }
        if phone.is_empty() {
            return;
        }
        let when = serde_json::json!({"pointer": "coarse", "width": {"below": "lg"}});
        let rule = serde_json::json!({"when": when, "value": {"tokens": Value::Object(phone)}});
        let mut ad = Map::new();
        ad.insert("rules".into(), Value::Array(vec![rule]));
        self.theme.insert("adaptations".into(), Value::Object(ad));
    }
}

/// `shadeAt(color, ground, min)`.
pub fn shade_at(color: &str, ground: &str, min_: f64) -> Option<String> {
    use super::super::colors::oklch_clamped_hex;
    let c = parse_color(color)?;
    let g = parse_color(ground)?;
    if ratio(&c, &g) >= min_ {
        return Some(hex(&c));
    }
    let (l0, chroma, h) = hex_to_oklch(&hex(&c));
    let away = if hex_to_oklch(&hex(&g)).0 > 0.5 { -1.0 } else { 1.0 };
    for i in 1..=100 {
        let l = l0 + (away * i as f64) / 100.0;
        if !(0.0..=1.0).contains(&l) {
            break;
        }
        let shade = oklch_clamped_hex(l, chroma, h);
        let rgb = parse_color(&shade)?;
        if ratio(&rgb, &g) >= min_ {
            return Some(shade);
        }
    }
    None
}

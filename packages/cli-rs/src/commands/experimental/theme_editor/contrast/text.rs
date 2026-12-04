//! `contrastProblems` itself: the text pairs the census drew, and the ones
//! it measures per variant, in the top bar, as a part's own text and on
//! Core's media surfaces; each too faint, with the line that fixes it.

use super::super::compiler::{ContrastHelpers, Jv, Measured, PaintSide, TextPair};
use super::super::context::Ctx;
use super::super::css_color::{alpha_of, composite_over, hex, parse_color, ratio, Rgb};
use super::super::err::R;
use super::super::types::{Resolved, Setting, ThemeData};
use super::*;
use crate::json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The tokens a `var()` reads: the theme's, or the base theme's.
#[derive(Clone, Copy)]
pub enum Within<'a> {
    Res(&'a Resolved),
    Base(&'a Value),
}

impl Within<'_> {
    fn get(&self, m: &str, k: &str) -> Option<String> {
        match self {
            Within::Res(r) => res_mode(r, m).get(k).cloned(),
            Within::Base(b) => match base_get(b, m, k) {
                Jv::S(s) => Some(s),
                _ => None,
            },
        }
    }
}

/// `inMode(v, m, within)`: a color as a mode draws it.
pub fn in_mode(v: &Jv, m: &str, within: Within) -> Option<String> {
    let v = v.str()?;
    let t = jsr::trim(v);
    let split = jsr::exec(r"^light-dark\((.*),\s*([^,]*)\)$", "", t);
    let side = match &split {
        Some(g) => jsr::trim(g[if m == "dark" { 2 } else { 1 }].as_deref().unwrap_or("")).to_string(),
        None => t.to_string(),
    };
    match jsr::group(r"^var\(\s*(--[\w-]+)\s*\)$", "", &side, 1) {
        Some(r) => Some(within.get(m, &r).unwrap_or(side)),
        None => Some(side),
    }
}

use super::super::jsr;

/// `TOP_BAR_COMPONENTS`.
const TOP_BAR_COMPONENTS: [&str; 4] = ["TopNav", "TopNavHeading", "SegmentedControl", "SegmentedControlItem"];

const HEADER: &str = "app-shell-header";

/// One run of the check: the closures of `contrastProblems`.
pub struct Check<'a> {
    pub ctx: &'a Ctx,
    pub data: &'a ThemeData,
    pub res: &'a Resolved,
    pub base: &'a Value,
    states_of: RefCell<HashMap<(Option<String>, Option<String>), Option<String>>>,
    census: Vec<Rc<TextPair>>,
    // (The pairs are asked for the same side and mode many times, and a
    // pair object never changes: each answer is made once.)
    values: RefCell<HashMap<(usize, bool, bool, String), Jv>>,
    part_states: RefCell<HashMap<String, Vec<String>>>,
    drawn: RefCell<HashMap<(usize, String), Option<usize>>>,
    #[allow(clippy::type_complexity)]
    variants: RefCell<HashMap<(Option<String>, Option<String>, Option<String>, Option<String>, Option<String>), Option<String>>>,
}

fn tok0(s: &PaintSide) -> Option<&str> {
    s.tokens.first().map(|x| x.as_str())
}

/// `String(x)` of a first token: "undefined" when there is none.
fn tok0s(s: &PaintSide) -> &str {
    tok0(s).unwrap_or("undefined")
}

impl<'a> Check<'a> {
    pub fn new(ctx: &'a Ctx, data: &'a ThemeData, res: &'a Resolved, base: &'a Value) -> Self {
        let census = ctx.parts.get("pairs").and_then(|p| p.as_array()).map(|a| a.iter().map(|v| Rc::new(TextPair::of(v))).collect()).unwrap_or_default();
        Check { ctx, data, res, base, states_of: Default::default(), census, values: Default::default(), part_states: Default::default(), drawn: Default::default(), variants: Default::default() }
    }

    /// `parts(x)`: the parts a setting lands on, read once a setting.
    pub fn parts(&self, x: &Setting) -> Rc<Vec<String>> {
        parts_of(self.ctx, x)
    }

    fn on(&self, x: &Setting, t: Option<&str>) -> bool {
        t.map(|t| self.parts(x).iter().any(|q| q == t)).unwrap_or(false)
    }

    /// `override(side, 'bg', m, when, state)`: a part's own fill setting,
    /// or a token it sets that its fill reads.
    fn override_(&self, side: &PaintSide, m: &str, when: Option<&str>, state: Option<&str>) -> Option<String> {
        let target = side.target.as_deref().filter(|t| !t.is_empty())?;
        let hit = latest_state_first(self.data).into_iter().find(|x| {
            self.parts(x).iter().any(|q| q == target)
                && (!has(x, "when") || f(x, "when") == when)
                && (!has(x, "state") || (state.is_some() && f(x, "state") == state))
                && (!has(x, "mode") || f(x, "mode") == Some(m))
                && ((f(x, "source") == Some("property") && matches!(f(x, "thing"), Some("background" | "background-color"))) || (f(x, "source") == Some("token") && f(x, "thing").map(|th| side.tokens.iter().any(|k| k == th)).unwrap_or(false)))
        })?;
        setting_value(hit)
    }

    /// `onTint(p, m)`.
    fn on_tint(&self, p: &TextPair, m: &str) -> Option<String> {
        let tok = tok0(&p.fg)?;
        if !lift_ground_tokens().iter().any(|g| g == tok0s(&p.bg)) {
            return None;
        }
        let part = p.fg.target.clone().unwrap_or_else(|| p.text.clone());
        let own = self.res.parts.get(&part)?.get(tok)?;
        in_mode(&Jv::S(own.clone()), m, Within::Res(self.res))
    }

    /// `pairState(p)`: the state a pair is drawn in, or none at rest.
    pub fn pair_state(&self, p: &TextPair) -> Option<String> {
        // (It reads the pair's fill alone: made once for each fill.)
        let k = (p.bg.target.clone(), p.bg.tokens.first().cloned());
        if let Some(s) = self.states_of.borrow().get(&k) {
            return s.clone();
        }
        let found = self.pair_state_of(p);
        self.states_of.borrow_mut().insert(k, found.clone());
        found
    }

    fn pair_state_of(&self, p: &TextPair) -> Option<String> {
        let t = p.bg.target.as_deref().filter(|t| !t.is_empty())?;
        let tok = tok0(&p.bg).filter(|t| !t.is_empty())?;
        let states = self.states(t);
        let whens: Vec<String> = self.ctx.c.part_reads(t, Some("background")).into_iter().filter(|r| r.token == tok).flat_map(|r| r.when).filter(|w| !w.contains(':')).collect();
        if whens.is_empty() || whens.iter().any(|w| w.is_empty()) {
            return None;
        }
        let found: Vec<&String> = states.iter().filter(|st| whens.iter().all(|w| jsr::test(&format!(r"(^|[\s,]){st}="), "", w))).collect();
        (found.len() == 1).then(|| found[0].clone())
    }

    /// `ofBase(p, side, m, within, viaGround)`.
    fn of_base(&self, p: &TextPair, side: &str, m: &str, within: Within, via_ground: bool) -> Option<String> {
        let w = if side == "bg" { p.ground_when.as_deref().or(p.when.as_deref()) } else { p.when.as_deref() };
        let s = if side == "fg" { &p.fg } else { &p.bg };
        let target = s.target.as_deref().filter(|t| !t.is_empty())?;
        let bc = |t: &str, prop: &str, when: Option<&str>, state: Option<&str>| base_component(self.base, self.ctx, t, prop, when, state);
        let state = self.pair_state(p);
        if let Some(state) = state.as_deref() {
            if Some(target) == p.bg.target.as_deref() {
                let in_state = bc(target, if side == "fg" { "color" } else { "backgroundColor" }, w, Some(state)).or_else(|| if side == "bg" { bc(target, "background", w, Some(state)) } else { None });
                if let Some(v) = in_state.filter(|v| !v.is_empty()) {
                    return in_mode(&Jv::S(v), m, within);
                }
            }
        }
        let own = bc(target, if side == "fg" { "color" } else { "backgroundColor" }, w, None).or_else(|| if side == "bg" { bc(target, "background", w, None) } else { None }).or_else(|| {
            let g = p.bg.target.as_deref().filter(|g| !g.is_empty())?;
            if via_ground && side == "fg" && g != target {
                p.fg.tokens.iter().filter_map(|tok| bc(g, tok, p.ground_when.as_deref().or(p.when.as_deref()), None)).find(|v| !v.is_empty())
            } else {
                None
            }
        });
        let own = own.filter(|v| !v.is_empty())?;
        in_mode(&Jv::S(own), m, within)
    }

    /// `pairVariant(p)`: the variant a pair's text is drawn in.
    pub fn pair_variant(&self, p: &TextPair) -> Option<String> {
        // (It reads the pair's variant, text and fill alone: made once for
        // each.)
        let k = (p.when.clone(), p.fg.target.clone(), p.fg.tokens.first().cloned(), p.bg.target.clone(), p.bg.tokens.first().cloned());
        if let Some(v) = self.variants.borrow().get(&k) {
            return v.clone();
        }
        let v = self.pair_variant_of(p);
        self.variants.borrow_mut().insert(k, v.clone());
        v
    }

    fn pair_variant_of(&self, p: &TextPair) -> Option<String> {
        if let Some(w) = p.when.as_deref().filter(|w| !w.is_empty()) {
            return Some(w.to_string());
        }
        let t = p.fg.target.as_deref().filter(|t| !t.is_empty())?;
        let token = tok0(&p.fg).filter(|t| !t.is_empty())?;
        let c = &self.ctx.c;
        if p.bg.target.as_deref() == Some(t) {
            let mut conds: indexmap::IndexSet<String> = indexmap::IndexSet::new();
            for r in c.part_reads(t, Some("background")) {
                if Some(r.token.as_str()) == tok0(&p.bg) {
                    conds.extend(r.when);
                }
            }
            let one = if conds.len() == 1 { jsr::exec(r"^([\w-]+)=([\w-]+)$", "", &conds[0]) } else { None };
            let states = self.states(t);
            if let Some(one) = one {
                let (a, b) = (one[1].clone().unwrap(), one[2].clone().unwrap());
                if !states.contains(&a) {
                    return Some(format!("{a}:{b}"));
                }
            }
        }
        let takes: HashSet<String> = attr_values(self.ctx, t, "variant").into_iter().collect();
        let at_rest = |when: &[String]| -> Vec<String> { when.iter().filter_map(|w| jsr::group(r"^variant=([\w-]+)$", "", w, 1)).filter(|v| takes.contains(v)).collect() };
        let mut reading: indexmap::IndexSet<String> = indexmap::IndexSet::new();
        for r in c.part_reads(t, Some("text")) {
            if r.token == token {
                reading.extend(at_rest(&r.when));
            }
        }
        if reading.len() < 2 {
            return None;
        }
        let fills = c.part_reads(t, Some("background"));
        let filled: HashSet<String> = fills.iter().flat_map(|r| at_rest(&r.when)).collect();
        let on_fill: Option<HashSet<String>> = (p.bg.target.as_deref() == Some(t)).then(|| fills.iter().filter(|r| Some(r.token.as_str()) == tok0(&p.bg)).flat_map(|r| at_rest(&r.when)).collect());
        let hits: Vec<&String> = reading.iter().filter(|v| match &on_fill { Some(s) => s.contains(*v), None => !filled.contains(*v) }).collect();
        (hits.len() == 1).then(|| format!("variant:{}", hits[0]))
    }

    /// `textTokens(p, m, read)`: the text tokens a pair's text reads.
    pub fn text_tokens(&self, p: &TextPair, m: &str, base: bool) -> Vec<String> {
        let ctx = self.ctx;
        let t = p.fg.target.as_deref().filter(|t| !t.is_empty());
        if let Some(g) = p.bg.target.as_deref().filter(|g| !g.is_empty()) {
            let sides = rec(ctx, g).map(|r| strs(&r["mediaSides"])).unwrap_or_default();
            if Some(g) != t && rec_truthy(ctx, g, "media") && !auto_media_part(ctx, g) && sides.len() == 1 && jsr::test(r"^--color-text-(primary|secondary)$", "", tok0s(&p.fg)) {
                return vec![format!("--color-on-{}", sides[0])];
            }
        }
        let Some(t) = t else { return p.fg.tokens.clone() };
        if !rec_truthy(ctx, t, "media") || super::super::jsv::truthy(rec(ctx, t).and_then(|r| r.get("own")).and_then(|o| o.get("color"))) {
            return p.fg.tokens.clone();
        }
        let read = |q: &TextPair, side: &str, m: &str| if base { self.base_value(q, side, m) } else { self.value(q, side, m) };
        if auto_media_part(ctx, t) {
            let fill = read(p, "bg", m);
            let side = auto_media_side(fill.str(), res_mode(self.res, m), m, self.pair_variant(p).as_deref() == Some("type:error"));
            return vec![match side.as_str() {
                "off" => "--color-text-primary",
                "dark" => "--color-on-dark",
                _ => "--color-on-light",
            }
            .to_string()];
        }
        let Some(ground) = parse_color(read(p, "bg", m).or_empty()) else { return p.fg.tokens.clone() };
        vec![if plain_on(&ground) == "#ffffff" { "--color-on-dark" } else { "--color-on-light" }.to_string()]
    }

    /// `drawnBy(p, m)`: the setting that draws a pair's text in a mode.
    pub fn drawn_by(&self, p: &TextPair, m: &str) -> Option<&'a Setting> {
        let k = (p.id, m.to_string());
        if let Some(i) = self.drawn.borrow().get(&k) {
            return i.map(|i| &self.data.settings[i]);
        }
        let found = self.drawn_by_of(p, m);
        let i = found.map(|x| self.data.settings.iter().position(|y| std::ptr::eq(y, x)).unwrap());
        self.drawn.borrow_mut().insert(k, i);
        found
    }

    fn drawn_by_of(&self, p: &TextPair, m: &str) -> Option<&'a Setting> {
        let when = self.pair_variant(p);
        let in_state = self.pair_state(p);
        let data = self.data;
        let latest = |test: &dyn Fn(&Setting) -> bool, w: Option<&str>| -> Option<&'a Setting> {
            latest_state_first(data).into_iter().find(|x| {
                (!has(x, "state") || (in_state.is_some() && f(x, "state") == in_state.as_deref()))
                    && (!has(x, "when") || f(x, "when") == w)
                    && (!has(x, "mode") || f(x, "mode") == Some(m) || color_on_whole_fill(self.ctx, data, x, p.fg.target.as_deref()))
                    && test(x)
            })
        };
        let own = p.fg.target.as_deref();
        let around = if p.bg.target.as_deref() != own { p.bg.target.as_deref() } else { None };
        let tokens = self.text_tokens(p, m, false);
        let has_tok = |x: &Setting| f(x, "thing").map(|th| tokens.iter().any(|k| k == th)).unwrap_or(false);
        let mine = latest(&|x| f(x, "source") == Some("property") && f(x, "thing") == Some("color") && self.on(x, own), when.as_deref()).or_else(|| latest(&|x| f(x, "source") == Some("token") && has_tok(x) && self.on(x, own), when.as_deref()));
        if mine.is_some() {
            return mine;
        }
        if self.of_base(p, "fg", m, Within::Res(self.res), false).is_some() {
            return None;
        }
        let text_token_on = |x: &Setting, t: Option<&str>| -> bool {
            self.on(x, t)
                && if f(x, "source") == Some("token") {
                    has_tok(x)
                } else {
                    f(x, "source") == Some("property") && f(x, "thing") == Some("color") && color_tokens_reached(self.ctx, t.unwrap()).iter().any(|k| tokens.contains(k))
                }
        };
        let via_ground = latest(&|x| text_token_on(x, around), p.ground_when.as_deref().or(when.as_deref()));
        if via_ground.is_some() {
            return via_ground;
        }
        let region = p.over.as_ref().and_then(|o| o.target.as_deref());
        match region {
            Some(r) if !r.is_empty() && Some(r) != around && Some(r) != own => latest(&|x| text_token_on(x, Some(r)), None),
            _ => None,
        }
    }

    /// `inScheme(p, side, m)`.
    fn in_scheme<'m>(&self, p: &'m TextPair, side: &str, m: &'m str) -> &'m str {
        let Some(d) = p.drawn_in.as_deref() else { return m };
        let bg_is_over = p.over.as_ref().map(|o| Rc::ptr_eq(o, &p.bg)).unwrap_or(false);
        if side == "fg" || !bg_is_over {
            d
        } else {
            m
        }
    }

    /// `nearerFillOf(p, m)`: a fill the theme paints between the text and
    /// its ground: its value and the part it paints.
    pub fn nearer_fill_of(&self, p: &TextPair, m: &str) -> Option<(String, String)> {
        let t = p.fg.target.as_deref().filter(|t| !t.is_empty())?;
        let g = p.bg.target.as_deref().filter(|g| !g.is_empty())?;
        if g == t || p.over.is_some() {
            return None;
        }
        let between = |q: &str| q == t || (q != g && p.within.iter().any(|w| w == q) && holds(self.ctx, g, q));
        let fill = latest(self.data).find(|x| f(x, "source") == Some("property") && f(x, "thing").map(|th| jsr::test("^background(-color)?$", "", th)).unwrap_or(false) && !has(x, "when") && !has(x, "state") && (!has(x, "mode") || f(x, "mode") == Some(m)) && has(x, "on") && self.parts(x).iter().any(|q| between(q)))?;
        let part = self.parts(fill).iter().find(|q| between(q)).cloned().unwrap();
        Some((value_of(fill), part))
    }

    /// The states of a part (`ctx.project.target.get(t)?.states ?? []`).
    fn states(&self, part: &str) -> Vec<String> {
        if let Some(s) = self.part_states.borrow().get(part) {
            return s.clone();
        }
        let s = states_of(self.ctx, part);
        self.part_states.borrow_mut().insert(part.to_string(), s.clone());
        s
    }

    /// `value` or `baseValue`, made once for a pair, side and mode.
    fn memo(&self, p: &TextPair, side: &str, m0: &str, base: bool, f: impl FnOnce() -> Jv) -> Jv {
        let k = (p.id, side == "fg", base, m0.to_string());
        if let Some(v) = self.values.borrow().get(&k) {
            return v.clone();
        }
        let v = f();
        self.values.borrow_mut().insert(k, v.clone());
        v
    }

    /// `value(p, side, m)`: a side's color as the theme draws it.
    pub fn value(&self, p: &TextPair, side: &str, m0: &str) -> Jv {
        self.memo(p, side, m0, false, || self.value_of(p, side, m0))
    }

    fn value_of(&self, p: &TextPair, side: &str, m0: &str) -> Jv {
        let m = self.in_scheme(p, side, m0);
        let s = if side == "fg" { &p.fg } else { &p.bg };
        let tokens = if side == "fg" { self.text_tokens(p, m, false) } else { s.tokens.clone() };
        let set = if side == "fg" {
            match self.drawn_by(p, m) {
                Some(x) => setting_jv(x),
                None => Jv::Undef,
            }
        } else {
            match self.nearer_fill_of(p, m) {
                Some((v, _)) => Jv::S(v),
                None => {
                    let when = p.ground_when.clone().or_else(|| p.when.clone()).or_else(|| if s.target.is_some() && s.target == p.fg.target { self.pair_variant(p) } else { None });
                    self.override_(s, m, when.as_deref(), self.pair_state(p).as_deref()).map(Jv::S).unwrap_or(Jv::Null)
                }
            }
        };
        if let Some(v) = in_mode(&set, m, Within::Res(self.res)) {
            return Jv::S(v);
        }
        if let Some(v) = self.of_base(p, side, m, Within::Res(self.res), true) {
            return Jv::S(v);
        }
        if side == "fg" {
            if let Some(v) = self.on_tint(p, m) {
                return Jv::S(v);
            }
        }
        match tokens.first() {
            Some(k) => res_get(self.res, m, k),
            None => s.raw.clone().map(Jv::S).unwrap_or(Jv::Null),
        }
    }

    /// `baseValue(p, side, m)`: a side as the base theme draws it.
    pub fn base_value(&self, p: &TextPair, side: &str, m0: &str) -> Jv {
        self.memo(p, side, m0, true, || self.base_value_of(p, side, m0))
    }

    fn base_value_of(&self, p: &TextPair, side: &str, m0: &str) -> Jv {
        let m = self.in_scheme(p, side, m0);
        if self.on_tint(p, m).is_some() {
            return Jv::Null;
        }
        if let Some(own) = self.of_base(p, side, m, Within::Base(self.base), true).filter(|v| !v.is_empty()) {
            return Jv::S(own);
        }
        let s = if side == "fg" { &p.fg } else { &p.bg };
        let tokens = if side == "fg" { self.text_tokens(p, m, true) } else { s.tokens.clone() };
        match tokens.first() {
            Some(k) => base_get(self.base, m, k),
            None => s.raw.clone().map(Jv::S).unwrap_or(Jv::Null),
        }
    }

    /// `defaultVariant(q)`.
    fn default_variant(&self, q: &Rc<TextPair>) -> Rc<TextPair> {
        let Some(t) = q.fg.target.as_deref().filter(|t| !t.is_empty()) else { return q.clone() };
        if q.when.as_deref().map(|w| !w.is_empty()).unwrap_or(false) || q.bg.target.as_deref() != Some(t) {
            return q.clone();
        }
        let bg_reads = self.ctx.c.part_reads(t, Some("background"));
        let fg_reads = self.ctx.c.part_reads(t, Some("text"));
        let reads = |reads: &[super::super::compiler::Read], v: &str| reads.iter().find(|r| r.when.iter().any(|w| *w == format!("variant={v}"))).map(|r| r.token.clone());
        let variants: Vec<String> = attr_values(self.ctx, t, "variant").into_iter().filter(|v| reads(&bg_reads, v).as_deref() == tok0(&q.bg) && reads(&fg_reads, v).as_deref().or(tok0(&q.fg)) == tok0(&q.fg)).collect();
        if variants.len() == 1 {
            Rc::new(TextPair { when: Some(format!("variant:{}", variants[0])), ..q.spread() })
        } else {
            q.clone()
        }
    }

    /// The pairs measured per variant of their part (`variantPairs`).
    fn variant_pairs(&self) -> Vec<Rc<TextPair>> {
        let c = &self.ctx.c;
        let mut out: Vec<Rc<TextPair>> = vec![];
        let mut seen: HashSet<String> = HashSet::new();
        for p in &self.census {
            let Some(t) = p.fg.target.as_deref().filter(|t| !t.is_empty()) else { continue };
            if p.bg.target.as_deref() != Some(t) {
                continue;
            }
            let fg_reads = c.part_reads(t, Some("text"));
            let bg_reads = c.part_reads(t, Some("background"));
            let mut variants: indexmap::IndexSet<String> = indexmap::IndexSet::new();
            for r in &bg_reads {
                for w in &r.when {
                    if let Some(v) = jsr::group(r"^variant=([\w-]+)$", "", w, 1).filter(|v| !v.is_empty()) {
                        variants.insert(v);
                    }
                }
            }
            for v in variants {
                let vk = format!("variant={v}");
                let Some(bg_tok) = bg_reads.iter().find(|r| r.when.contains(&vk)).map(|r| r.token.clone()).filter(|x| !x.is_empty()) else { continue };
                let Some(fg_tok) = fg_reads.iter().find(|r| r.when.contains(&vk)).map(|r| r.token.clone()).or_else(|| tok0(&p.fg).map(String::from)).filter(|x| !x.is_empty()) else { continue };
                if Some(bg_tok.as_str()) == tok0(&p.bg) && Some(fg_tok.as_str()) == tok0(&p.fg) {
                    continue;
                }
                if !seen.insert(format!("{t}|{v}")) {
                    continue;
                }
                let twin = self.census.iter().find(|q| q.id != p.id && q.fg.target.as_deref() == Some(t) && q.bg.target.as_deref() == Some(t) && tok0(&q.fg) == Some(fg_tok.as_str()) && tok0(&q.bg) == Some(bg_tok.as_str()));
                let from = twin.unwrap_or(p);
                out.push(Rc::new(TextPair {
                    text: format!("{} (variant {v})", from.text),
                    when: Some(format!("variant:{v}")),
                    fg: Rc::new(PaintSide { tokens: vec![fg_tok], ..(*from.fg).clone() }),
                    bg: Rc::new(PaintSide { tokens: vec![bg_tok], ..(*from.bg).clone() }),
                    replaces: twin.map(|q| q.id).or(from.replaces),
                    ..from.spread()
                }));
            }
        }
        // Text on another part whose variants draw different grounds.
        let mut grounds_by_part: HashMap<String, indexmap::IndexMap<String, String>> = HashMap::new();
        for p in &self.census {
            let Some(g) = p.bg.target.as_deref().filter(|g| !g.is_empty()) else { continue };
            if Some(g) == p.fg.target.as_deref() {
                continue;
            }
            let grounds = grounds_by_part.entry(g.to_string()).or_insert_with(|| {
                let settable: Vec<String> = variant_values(self.ctx, g).get("variant").cloned().unwrap_or_default();
                let mut out = indexmap::IndexMap::new();
                if !settable.is_empty() {
                    for r in c.part_reads(g, Some("background")) {
                        for w in &r.when {
                            if let Some(v) = jsr::group(r"^variant=([\w-]+)$", "", w, 1).filter(|v| !v.is_empty()) {
                                if settable.contains(&v) && !out.contains_key(&v) {
                                    out.insert(v, r.token.clone());
                                }
                            }
                        }
                    }
                }
                out
            });
            if grounds.values().collect::<HashSet<_>>().len() < 2 {
                continue;
            }
            let split: Vec<Rc<TextPair>> = grounds
                .iter()
                .map(|(v, tok)| {
                    Rc::new(TextPair {
                        text: format!("{} (on {g}, variant {v})", p.text),
                        ground_when: Some(format!("variant:{v}")),
                        bg: Rc::new(PaintSide { tokens: vec![tok.clone()], ..(*p.bg).clone() }),
                        replaces: Some(p.id),
                        ..p.spread()
                    })
                })
                .collect();
            let differ = modes_of(self.data).iter().any(|m| split.iter().map(|q| parse_color(self.value(q, "bg", m).or_empty()).map(|c| plain_on(&c)).unwrap_or("")).collect::<HashSet<_>>().len() > 1);
            if differ {
                out.extend(split);
            }
        }
        out
    }

    /// The census's grounds of the header (`grounds`).
    fn header_grounds(&self) -> Vec<Rc<PaintSide>> {
        let mut m: indexmap::IndexMap<String, Rc<PaintSide>> = indexmap::IndexMap::new();
        for p in &self.census {
            if p.bg.target.as_deref() == Some(HEADER) {
                let k = if p.bg.tokens.is_empty() { p.bg.raw.clone().unwrap_or_else(|| "null".into()) } else { p.bg.tokens.join("+") };
                m.insert(k, p.bg.clone());
            }
        }
        m.into_values().collect()
    }

    /// `holderFill(t)`: the fill a part with none of its own sits on.
    fn holder_fill(&self, t: &str) -> Option<(String, String)> {
        let c = &self.ctx.c;
        let holders: Vec<&String> = c.map.iter().filter(|(_, r)| r["contains"].as_array().map(|a| a.iter().any(|x| x.as_str() == Some(t))).unwrap_or(false)).map(|(h, _)| h).collect();
        let nearest = holders.iter().find(|h| !holders.iter().any(|o| o != *h && holds(self.ctx, h, o)))?;
        let fills: Vec<_> = c.part_reads(nearest, Some("background")).into_iter().filter(|r| r.props.iter().any(|q| q.starts_with("background"))).collect();
        if fills.is_empty() {
            return None;
        }
        let own_text = c.part_reads(t, Some("text")).into_iter().find(|r| r.when.iter().any(|w| w.is_empty())).map(|r| r.token);
        let conds: Vec<String> = c.part_reads(nearest, Some("text")).into_iter().filter(|r| Some(&r.token) == own_text.as_ref()).flat_map(|r| r.when).filter(|w| !w.is_empty()).collect();
        let in_cond = if conds.is_empty() { None } else { fills.iter().find(|r| r.when.iter().any(|w| conds.contains(w)) && !r.when.iter().any(|w| w.is_empty())) };
        let at_rest = fills.iter().find(|r| r.when.iter().any(|w| w.is_empty()));
        in_cond.or(at_rest).map(|r| (nearest.to_string(), r.token.clone()))
    }

    /// The problems (`contrastProblems`'s answer).
    pub fn problems(&self) -> R<Vec<ThemeProblem>> {
        let ctx = self.ctx;
        let data = self.data;
        let res = self.res;
        let modes = modes_of(data);
        let variant_pairs = self.variant_pairs();
        // Text of a part in the app's top bar, over the header's grounds.
        let grounds = self.header_grounds();
        let mut in_header: indexmap::IndexSet<String> = contains(ctx, HEADER).into_iter().collect();
        for c in TOP_BAR_COMPONENTS {
            let k = super::super::names::kebab(c);
            if ctx.project.target(&k).is_some() {
                in_header.insert(k);
            }
        }
        let mut header_pairs: Vec<Rc<TextPair>> = vec![];
        for p in &self.census {
            if in_header.contains(&p.text) && p.bg.target.as_deref() != Some(HEADER) && p.bg.target.as_deref().map(|g| in_header.contains(g)).unwrap_or(true) {
                for over in &grounds {
                    header_pairs.push(Rc::new(TextPair { text: format!("{} in the {HEADER}", p.text), over: Some(over.clone()), ..p.spread() }));
                }
            }
        }
        // A part's own color set on it, its text no census pair draws.
        let mut own_text_pairs: Vec<Rc<TextPair>> = vec![];
        let drawn_parts: HashSet<Option<String>> = self.census.iter().map(|p| p.fg.target.clone()).collect();
        for x in &data.settings {
            if f(x, "source") != Some("property") || f(x, "thing") != Some("color") || !has(x, "on") || has(x, "state") {
                continue;
            }
            for tp in self.parts(x).iter() {
                if drawn_parts.contains(&Some(tp.clone())) {
                    continue;
                }
                let seen = self.census.iter().find(|p| p.bg.target.as_deref() == Some(tp.as_str())).map(|p| p.bg.clone());
                let fill = seen.as_ref().and_then(|s| s.tokens.first().cloned()).or_else(|| ctx.c.part_reads(tp, Some("background")).into_iter().find(|r| r.when.iter().any(|w| w.is_empty()) && r.props.iter().any(|q| q.starts_with("background"))).map(|r| r.token));
                let fill = fill.filter(|f| !f.is_empty());
                let holder = if seen.is_none() && fill.is_none() { self.holder_fill(tp) } else { None };
                let bg = match holder {
                    Some((part, token)) => PaintSide { target: Some(part), tokens: vec![token], raw: None },
                    None => PaintSide { target: Some(tp.clone()), tokens: fill.clone().into_iter().collect(), raw: if fill.is_some() { None } else { Some(seen.as_ref().and_then(|s| s.raw.clone()).unwrap_or_else(|| "transparent".into())) } },
                };
                own_text_pairs.push(Rc::new(TextPair {
                    id: TextPair::next_id(),
                    text: tp.clone(),
                    sample: "text written straight in it".into(),
                    own_color: true,
                    fg: Rc::new(PaintSide { target: Some(tp.clone()), tokens: vec![], raw: None }),
                    bg: Rc::new(bg),
                    over: None,
                    within: vec![],
                    when: f(x, "when").filter(|w| !w.is_empty()).map(String::from),
                    ground_when: None,
                    replaces: None,
                    media_of: None,
                    drawn_in: None,
                    page_of: None,
                }));
            }
        }
        // Text of a part with its own fill inside Core's media surface.
        let mut media_pairs: Vec<Rc<TextPair>> = vec![];
        let mut media_seen: HashSet<String> = HashSet::new();
        for (m, r) in ctx.c.map.iter() {
            let sides = strs(&r["mediaSides"]);
            let inside: HashSet<String> = strs(&r["contains"]).into_iter().collect();
            if !super::super::jsv::truthy(r.get("media")) || sides.is_empty() || inside.is_empty() {
                continue;
            }
            let reads = ctx.c.part_reads(m, Some("background"));
            let ground = reads.iter().find(|r| r.when.iter().any(|w| w.is_empty())).or(reads.first()).map(|r| r.token.clone()).filter(|g| !g.is_empty());
            for q0 in variant_pairs.iter().chain(self.census.iter()) {
                let q = self.default_variant(q0);
                let Some(t) = q.fg.target.as_deref().filter(|t| !t.is_empty()) else { continue };
                if t == m || !inside.contains(t) || q.bg.target.as_deref() != Some(t) || !["--color-text-primary", "--color-text-secondary"].contains(&tok0s(&q.fg)) {
                    continue;
                }
                for side in &sides {
                    let k = format!("{t}|{}|{side}", q.when.clone().unwrap_or_else(|| q.text.clone()));
                    if !media_seen.insert(k) {
                        continue;
                    }
                    media_pairs.push(Rc::new(TextPair {
                        text: format!("{} on {m}", q.text),
                        fg: Rc::new(PaintSide { tokens: vec![if side == "dark" { "--color-on-dark" } else { "--color-on-light" }.to_string()], ..(*q.fg).clone() }),
                        media_of: Some(m.clone()),
                        drawn_in: Some(side.clone()),
                        page_of: Some(q.clone()),
                        over: match &ground {
                            Some(g) => Some(Rc::new(PaintSide { target: Some(m.clone()), tokens: vec![g.clone()], raw: None })),
                            None => q.over.clone(),
                        },
                        ..q.spread()
                    }));
                }
            }
        }
        let extra: Vec<Rc<TextPair>> = variant_pairs.iter().chain(header_pairs.iter()).chain(own_text_pairs.iter()).chain(media_pairs.iter()).cloned().collect();
        let page = |m: &str| res_get(res, m, "--color-background-body");
        let drawn_by_rule = |p: &TextPair, side: &str, m: &str| self.of_base(p, side, self.in_scheme(p, side, m), Within::Base(self.base), true).is_some();
        let value = |p: &TextPair, side: &str, m: &str| self.value(p, side, m);
        let base_value = |p: &TextPair, side: &str, m: &str| self.base_value(p, side, m);
        let (measured, unchecked) = ctx.c.contrast(&value, &base_value, &modes, &ContrastHelpers { page: &page, drawn_by_rule: &drawn_by_rule }, &self.census, &extra);
        // Text on a media surface: one problem, not one for each mode.
        let mut media_problems: HashSet<String> = HashSet::new();
        let problems: Vec<Measured> = measured
            .into_iter()
            .filter(|x| match x.pair.drawn_in.as_deref() {
                None => true,
                Some(d) => media_problems.insert(format!("{}|{}|{d}", x.part, x.pair.when.as_deref().unwrap_or(""))),
            })
            .collect();
        Fixes { check: self, problems: &problems, variant_pairs: &variant_pairs, grounds: &grounds, modes: &modes, unchecked: &unchecked }.all()
    }
}

/// `x.value` as `inMode` reads it.
fn setting_jv(x: &Setting) -> Jv {
    match x.fields.get("value") {
        None => Jv::Undef,
        Some(Value::Null) => Jv::Null,
        Some(v) => Jv::S(super::super::jsv::string(Some(v))),
    }
}

/// `hit?.value ?? null`, as text.
fn setting_value(x: &Setting) -> Option<String> {
    setting_jv(x).str().map(String::from)
}

/// The rest of `contrastProblems`: each measured problem said with its
/// fix, and the other checks after it.
struct Fixes<'c, 'a> {
    check: &'c Check<'a>,
    problems: &'c [Measured],
    variant_pairs: &'c [Rc<TextPair>],
    grounds: &'c [Rc<PaintSide>],
    modes: &'c [String],
    unchecked: &'c [String],
}

struct Item<'x> {
    x: &'x Measured,
    problem: ThemeProblem,
}

impl Fixes<'_, '_> {
    fn mode_flag(&self, m: &str) -> String {
        if self.modes.len() > 1 {
            format!(" --mode {m}")
        } else {
            String::new()
        }
    }

    /// `wholeOf(pair, m)`: the whole-theme text token setting that draws a
    /// pair's text, when no setting on a part does.
    fn whole_of<'s>(&'s self, pair: &TextPair, m: &str) -> Option<&'s Setting> {
        let c = self.check;
        if c.drawn_by(pair, m).is_some() || pair.media_of.is_some() {
            return None;
        }
        let toks = c.text_tokens(pair, m, false);
        latest(c.data).find(|y| f(y, "source") == Some("token") && !has(y, "on") && !has(y, "when") && !has(y, "state") && (!has(y, "mode") || f(y, "mode") == Some(m)) && f(y, "thing").map(|th| toks.iter().any(|k| k == th)).unwrap_or(false))
    }

    fn all(&self) -> R<Vec<ThemeProblem>> {
        let c = self.check;
        let ctx = c.ctx;
        let data = c.data;
        let res = c.res;
        let base = c.base;
        let mut whole_grounds: HashMap<String, Vec<Rgb>> = HashMap::new();
        for x in self.problems {
            if let Some(w) = self.whole_of(&x.pair, &x.mode) {
                whole_grounds.entry(format!("{}|{}", f(w, "thing").unwrap_or("undefined"), x.mode)).or_default().push(x.ground);
            }
        }
        let scoped = super::scoped_text::scoped_text_problems(ctx, data, res);
        let badge_style = latest(data).find(|x| f(x, "source") == Some("dial") && f(x, "thing") == Some("badges") && !has(x, "on"));
        let styled_badges: Option<HashSet<String>> = badge_style.map(|b| badge_looks(&value_of(b), None).into_keys().collect());
        let variant_of = |x: &Measured| -> Option<String> { jsr::group(r"^variant:([\w-]+)$", "", x.when.as_deref().unwrap_or(""), 1).or_else(|| c.pair_variant(&x.pair)) };
        let items: Vec<Item> = self
            .problems
            .iter()
            .filter(|x| !(styled_badges.as_ref().map(|s| (x.part == "badge" || x.text_part.as_deref() == Some("badge")) && s.contains(&variant_of(x).unwrap_or_else(|| "null".into()))).unwrap_or(false)))
            .map(|x| Item { x, problem: self.problem(x, &whole_grounds) })
            .collect();
        let mut out = self.one_note_per_cause(items);
        out.extend(super::border::border_contrast_problems(ctx, data, res, base));
        out.extend(super::track::track_contrast_problems(ctx, data, res, base));
        out.extend(super::scoped_fill::scoped_fill_pair_problems(ctx, data, res));
        out.extend(super::layer::layer_text_problems(ctx, data, res));
        out.extend(super::floating::floating_edge_problems(ctx, data, res, base));
        out.extend(scoped.problems);
        out.extend(super::styles::button_style_problems(ctx, data, res));
        out.extend(super::styles::badge_style_problems(ctx, data, res, base));
        out.extend(super::placeholder::placeholder_problems(ctx, data, res, base)?);
        out.extend(super::leaked::leaked_button_problems(ctx, data, res));
        out.extend(super::bar_fit::bar_fit_problems(ctx, data, res));
        out.extend(self.destructive_lookalike());
        let scoped_left: indexmap::IndexSet<usize> = scoped.unmeasured.iter().copied().collect();
        if !scoped_left.is_empty() {
            let shown: Vec<String> = scoped_left.iter().take(3).map(|i| describe(&data.settings[*i])).collect();
            out.push(ThemeProblem::plain(format!("not checked: text contrast for {}{}, set for one variant or state", shown.join("; "), if scoped_left.len() > 3 { format!(" and {} more", scoped_left.len() - 3) } else { String::new() })));
        }
        if !self.unchecked.is_empty() {
            out.push(ThemeProblem::plain(format!(
                "not checked: text on or in {}{}, which the editor cannot read as one fixed color",
                self.unchecked.iter().take(3).cloned().collect::<Vec<_>>().join(", "),
                if self.unchecked.len() > 3 { format!(" and {} more", self.unchecked.len() - 3) } else { String::new() }
            )));
        }
        // `sayOnce`: two pairs that read the same are said once.
        let mut seen: HashSet<String> = HashSet::new();
        Ok(out.into_iter().filter(|x| seen.insert(format!("{}\u{0}{}", x.text, x.fix.as_deref().unwrap_or("")))).collect())
    }

    /// One measured problem: its key, its words and its fix.
    fn problem(&self, x: &Measured, whole_grounds: &HashMap<String, Vec<Rgb>>) -> ThemeProblem {
        let c = self.check;
        let pair = &x.pair;
        let key = format!(
            "{}text|{}|{}|{}|{}|{}|{}|{}|{}",
            if x.base { "base|" } else { "" },
            x.part,
            x.text_part.as_deref().unwrap_or(""),
            x.fg_token.as_deref().unwrap_or(""),
            x.bg_part.as_deref().unwrap_or(""),
            pair.bg.tokens.join("+"),
            x.when.as_deref().unwrap_or(""),
            x.sample,
            x.mode
        );
        let mode_words = match (&pair.drawn_in, &pair.media_of) {
            (Some(d), media) => format!("{d} ({} draws it in its {d} scheme)", media.as_deref().unwrap_or("undefined")),
            _ => x.mode.clone(),
        };
        let on = c.nearer_fill_of(pair, c.in_scheme(pair, "bg", &x.mode)).map(|(_, p)| p).or_else(|| x.bg_part.clone()).unwrap_or_else(|| "the page".into());
        let text = format!(
            "{}text in {} (\"{}\") is {}:1 in {} ({} on {}'s {}{}); text needs 4.5:1{}",
            if x.base { "the base theme's " } else { "" },
            x.part,
            x.sample,
            num(x.ratio),
            mode_words,
            x.fg,
            on,
            x.bg,
            x.over.as_ref().map(|o| format!(" over {o}")).unwrap_or_default(),
            if x.base { "; the base theme draws it so" } else { "" }
        );
        ThemeProblem::new(key, text, self.fix(x, whole_grounds))
    }

    /// The fix of one measured problem: the setting that wins in CSS, where
    /// one does, else the text token where the text sits.
    fn fix(&self, x: &Measured, whole_grounds: &HashMap<String, Vec<Rgb>>) -> Option<String> {
        let c = self.check;
        let ctx = c.ctx;
        let data = c.data;
        let res = c.res;
        let p = super::super::tables::P;
        let slug = &data.name;
        let pair: &TextPair = &x.pair;
        let mode = x.mode.as_str();
        let pair_in = c.pair_state(pair);
        let state_flag = pair_in.as_ref().map(|s| format!(" --state {s}")).unwrap_or_default();
        let state_on = |part: Option<&str>| -> String {
            match &pair_in {
                Some(s) if part.map(|q| q.is_empty() || c.states(q).contains(s)).unwrap_or(true) => format!(" --state {s}"),
                _ => String::new(),
            }
        };
        let fg_now = parse_color(c.value(pair, "fg", mode).or_empty());
        let own_role = fg_now.is_some() && jsr::test(r"^--color-text-(?!primary$)[\w-]+$", "", tok0s(&pair.fg));
        let page = parse_color(res_get(res, mode, "--color-background-body").or_empty());
        let grounds_there: Vec<Rgb> = if own_role {
            let mut g = vec![x.ground];
            for q in &c.census {
                if (q.bg.target == x.bg_part || q.fg.target == x.text_part) && tok0(&q.fg) == tok0(&pair.fg) {
                    let v = c.value(q, "bg", mode);
                    let col = parse_color(v.or_empty());
                    let a = alpha_of(v.or_empty());
                    let col = match (col, page) {
                        (Some(cc), Some(pg)) if a < 1.0 => Some(composite_over(&cc, a, &pg)),
                        (cc, _) => cc,
                    };
                    if let Some(cc) = col {
                        if plain_on(&cc) == plain_on(&x.ground) {
                            g.push(cc);
                        }
                    }
                }
            }
            g
        } else {
            vec![]
        };
        let color = format!("'{}'", if own_role { nearest_reading(&fg_now.unwrap(), &grounds_there, 4.5) } else { plain_on(&x.ground).to_string() });
        if pair.over.is_some() && pair.media_of.is_none() {
            let own = c.value(pair, "bg", mode);
            let sides: HashSet<Option<&'static str>> = self
                .grounds
                .iter()
                .map(|g| {
                    let under = parse_color(c.value(&TextPair { bg: g.clone(), ..pair.spread() }, "bg", mode).or_empty());
                    let top = parse_color(own.or_empty());
                    let a = alpha_of(own.or_empty());
                    let rgb = match (top, under) {
                        (Some(tp), Some(u)) => Some(if a >= 1.0 { tp } else { composite_over(&tp, a, &u) }),
                        _ => under,
                    };
                    rgb.map(|r| plain_on(&r))
                })
                .collect();
            if sides.len() > 1 {
                return None;
            }
        }
        let drawn = c.drawn_by(pair, mode);
        let variant = c.pair_variant(pair);
        let when = |w: Option<&str>| w.filter(|w| !w.is_empty()).map(|w| format!(" --when {w}")).unwrap_or_default();
        let only = |part: Option<&str>| -> &str {
            match part {
                Some(q) if !q.is_empty() && data.settings.iter().any(|s| f(s, "on") == Some(q) && has(s, "only")) => " --only",
                _ => "",
            }
        };
        let mf = |m: &str| self.mode_flag(m);
        let text_part = x.text_part.as_deref().filter(|q| !q.is_empty());
        let bg_part = x.bg_part.as_deref().filter(|q| !q.is_empty());
        if let (Some(on_media), Some(drawn_in)) = (pair.media_of.as_deref(), pair.drawn_in.as_deref()) {
            let q = pair.page_of.as_ref();
            let v = q.map(|q| c.value(q, "bg", drawn_in)).unwrap_or(Jv::Null);
            let page = parse_color(res_get(res, drawn_in, "--color-background-body").or_empty());
            let col = parse_color(v.or_empty());
            let a = alpha_of(v.or_empty());
            let vs = match &v {
                Jv::S(s) => s.clone(),
                _ => String::new(),
            };
            let through = !jsr::test(r"gradient\(|url\(", "", &vs) && (col.is_none() || a < 1.0);
            let ground = if !through {
                None
            } else {
                match (col, page) {
                    (Some(cc), Some(pg)) => Some(composite_over(&cc, a, &pg)),
                    _ => page,
                }
            };
            let theirs = c.drawn_by(pair, drawn_in);
            if let Some(g) = ground {
                if plain_on(&g) != plain_on(&x.ground) {
                    if theirs.map(|s| f(s, "thing") == Some("color")).unwrap_or(false) {
                        return None;
                    }
                    let want = plain_on(&x.ground);
                    let bars = c.census.iter().any(|q| {
                        if q.bg.target.as_deref() != Some(on_media) || !tok0s(&q.bg).starts_with("--color-on-") {
                            return false;
                        }
                        parse_color(c.value(q, "bg", drawn_in).or_empty()).map(|g| plain_on(&g) != want).unwrap_or(false)
                    });
                    if !bars {
                        return Some(format!("{p} set {slug} --color-on-{drawn_in} {color} --on {on_media}"));
                    }
                    let tok = pair.over.as_ref().and_then(|o| o.tokens.first()).filter(|t| !t.is_empty());
                    let was = tok.map(|t| base_get(c.base, mode, t)).filter(|w| w.truthy());
                    return match (tok, was) {
                        (Some(tk), Some(w)) if w != res_get(res, mode, tk) => Some(format!("{p} set {slug} {tk} '{}'{state_flag}{}", w.js(), mf(mode))),
                        _ => None,
                    };
                }
            }
            if let Some(tp) = text_part {
                return Some(format!("{p} set {slug} color {color} --on {tp}{}{}{}", only(Some(tp)), when(theirs.and_then(|s| f(s, "when")).or(variant.as_deref())), mf(drawn_in)));
            }
        }
        if let (Some(d), Some(tp), Some(bp)) = (drawn, text_part, bg_part) {
            if f(d, "thing") == Some("color") && bp != tp && has(d, "on") && c.parts(d).iter().any(|q| q == tp) {
                let fg = parse_color(c.value(pair, "fg", mode).or_empty());
                let pane = latest(data).find(|y| f(y, "source") == Some("property") && f(y, "thing").map(|th| jsr::test("^background(-color)?$", "", th)).unwrap_or(false) && !has(y, "when") && !has(y, "state") && (!has(y, "mode") || f(y, "mode") == Some(mode)) && has(y, "on") && f(y, "on") != Some(bp) && c.parts(y).iter().any(|q| holds(ctx, q, tp)));
                let pane_color = pane.and_then(|y| parse_color(&value_of(y)));
                if let (Some(pane), Some(fg), Some(pc)) = (pane, fg, pane_color) {
                    if holds(ctx, bp, tp) && ratio(&fg, &pc) >= 4.5 {
                        return Some(format!("{p} set {slug} background-color '{}' --on {bp}{}{}{}", value_of(pane), only(Some(bp)), state_on(Some(bp)), mf(mode)));
                    }
                }
            }
        }
        let whole = self.whole_of(pair, mode);
        let whole_on = whole.and_then(|w| whole_grounds.get(&format!("{}|{mode}", f(w, "thing").unwrap_or("undefined"))));
        if let (Some(w), Some(on)) = (whole, whole_on) {
            if on.len() > 1 && on.iter().all(|g| plain_on(g) == plain_on(&on[0])) {
                if let Some(fg) = parse_color(c.value(pair, "fg", mode).or_empty()) {
                    return Some(format!("{p} set {slug} {} '{}'{}", f(w, "thing").unwrap_or("undefined"), nearest_reading(&fg, on, 4.5), mf(mode)));
                }
            }
        }
        if let Some(d) = drawn {
            let d_on = f(d, "on").filter(|o| !o.is_empty());
            let on_text = d_on.is_some() && c.parts(d).iter().any(|q| Some(q.as_str()) == x.text_part.as_deref().or(Some("null")));
            let v: Option<String> = f(d, "when").map(String::from).or_else(|| if on_text { variant.clone() } else { None });
            let name = v.as_deref().and_then(|v| jsr::group(r"^variant:([\w-]+)$", "", v, 1));
            let thing = f(d, "thing").unwrap_or("undefined");
            if let (Some(name), Some(don), Some(tp)) = (name, d_on, text_part) {
                if !has(d, "when") && don != tp && !attr_values(ctx, don, "variant").contains(&name) {
                    return Some(format!("{p} set {slug} {thing} {color} --on {tp}{}{}{}{}", only(Some(tp)), when(v.as_deref()), state_on(Some(tp)), mf(mode)));
                }
            }
            return Some(format!("{p} set {slug} {thing} {color}{}{}{}{}", d_on.map(|o| format!(" --on {o}{}", if has(d, "only") { " --only" } else { "" })).unwrap_or_default(), when(v.as_deref()), state_on(d_on), mf(mode)));
        }
        if let Some(tp) = text_part {
            if auto_media_part(ctx, tp) {
                return Some(format!("{p} set {slug} color {color} --on {tp}{}{}{}{}", only(Some(tp)), when(variant.as_deref()), state_on(Some(tp)), mf(mode)));
            }
        }
        let ground_token = tok0(&pair.bg).unwrap_or("").to_string();
        if let Some(bp) = bg_part {
            if rec_truthy(ctx, bp, "media") && !auto_media_part(ctx, bp) && jsr::test(r"^--color-on-(dark|light)$", "", &ground_token) {
                let fg = parse_color(c.value(pair, "fg", mode).or_empty());
                return fg.map(|fg| format!("{p} set {slug} {ground_token} '{}' --on {bp}{}", plain_on(&fg), only(Some(bp))));
            }
        }
        let sides_over = match pair.replaces {
            Some(was) => self.variant_pairs.iter().filter(|q| q.replaces == Some(was)).map(|q| parse_color(c.value(q, "bg", mode).or_empty()).map(|g| plain_on(&g))).collect::<HashSet<_>>().len(),
            None => 1,
        };
        if let Some(tp) = text_part {
            if c.of_base(pair, "fg", mode, Within::Res(res), false).is_some() {
                return if sides_over > 1 { None } else { Some(format!("{p} set {slug} color {color} --on {tp}{}{}{}{}", only(Some(tp)), when(variant.as_deref()), state_on(Some(tp)), mf(mode))) };
            }
        }
        let token = if x.fg_token.as_deref().map(|t| !t.is_empty()).unwrap_or(false) { c.text_tokens(pair, mode, false).into_iter().next() } else { None };
        let grounds_of = |test: &dyn Fn(&TextPair) -> bool| -> usize { c.census.iter().filter(|q| q.bg.target == x.bg_part && test(q)).map(|q| parse_color(c.value(q, "bg", mode).or_empty()).map(|g| plain_on(&g)).unwrap_or("")).collect::<HashSet<_>>().len() };
        let region = pair.over.as_ref().and_then(|o| o.target.as_deref()).filter(|r| !r.is_empty());
        if let (Some(tk), Some(r)) = (token.as_deref().filter(|t| !t.is_empty()), region) {
            if pair.media_of.is_none() {
                return Some(format!("{p} set {slug} {tk} {color} --on {r}{}{}{}", only(Some(r)), state_on(Some(r)), mf(mode)));
            }
        }
        let token = token.filter(|t| !t.is_empty());
        let mixed = token.is_some() && bg_part.is_some() && x.bg_part != x.text_part && !x.when.as_deref().map(|w| !w.is_empty()).unwrap_or(false) && !pair.ground_when.as_deref().map(|w| !w.is_empty()).unwrap_or(false) && grounds_of(&|_| true) > 1;
        if mixed {
            let tk = token.as_deref().unwrap();
            return match text_part {
                Some(tp) if grounds_of(&|q| q.fg.target.as_deref() == Some(tp)) == 1 => Some(format!("{p} set {slug} {tk} {color} --on {tp}{}{}{}{}", only(Some(tp)), when(variant.as_deref()), state_on(Some(tp)), mf(mode))),
                _ => None,
            };
        }
        let ground_part = c.nearer_fill_of(pair, c.in_scheme(pair, "bg", mode)).map(|(_, part)| part).or_else(|| x.bg_part.clone());
        if let Some(tk) = token.as_deref() {
            return Some(if bg_part.is_some() && x.bg_part != x.text_part {
                let gp = ground_part.clone().unwrap_or_else(|| "null".into());
                format!("{p} set {slug} {tk} {color} --on {gp}{}{}{}{}", only(Some(&gp)), when(pair.ground_when.as_deref().filter(|w| !w.is_empty()).or(x.when.as_deref())), state_on(ground_part.as_deref()), mf(mode))
            } else {
                format!("{p} set {slug} {tk} {color}{}{}{}{}", text_part.map(|tp| format!(" --on {tp}{}", only(Some(tp)))).unwrap_or_default(), when(variant.as_deref()), state_on(x.text_part.as_deref()), mf(mode))
            });
        }
        text_part.map(|tp| format!("{p} set {slug} color {color} --on {tp}{}{}{}{}", only(Some(tp)), when(x.when.as_deref()), state_on(Some(tp)), mf(mode)))
    }

    /// `destructiveLookalike()`: a destructive button drawn so close to the
    /// primary one that the two read alike.
    fn destructive_lookalike(&self) -> Vec<ThemeProblem> {
        let c = self.check;
        let res = c.res;
        let pair_of = |v: &str| -> Option<Rc<TextPair>> {
            self.variant_pairs
                .iter()
                .find(|q| q.fg.target.as_deref() == Some("button") && q.when.as_deref() == Some(&format!("variant:{v}")))
                .cloned()
                .or_else(|| if v == "primary" { c.census.iter().find(|q| q.fg.target.as_deref() == Some("button") && q.bg.target.as_deref() == Some("button") && c.pair_variant(q).is_none()).cloned() } else { None })
        };
        let (Some(primary), Some(destructive)) = (pair_of("primary"), pair_of("destructive")) else { return vec![] };
        let mut out = vec![];
        for m in self.modes {
            let page = parse_color(&res_get(res, m, "--color-background-body").js());
            let drawn = |q: &TextPair| -> Option<Rgb> {
                let v = match c.value(q, "bg", m) {
                    Jv::S(s) => s,
                    _ => String::new(),
                };
                let col = parse_color(&v)?;
                let page = page?;
                if jsr::test(r"gradient\(|url\(", "", &v) {
                    return None;
                }
                Some(composite_over(&col, alpha_of(&v), &page))
            };
            let (Some(a), Some(b)) = (drawn(&primary), drawn(&destructive)) else { continue };
            let d = oklab_distance(&a, &b);
            if d >= LOOKS_ALIKE {
                continue;
            }
            let name = &c.data.name;
            let p = super::super::tables::P;
            out.push(ThemeProblem {
                key: format!("lookalike|button|destructive|{m}"),
                note: true,
                text: format!("the destructive button ({}) looks like the primary button ({}) in {m}, so Delete and Save read alike; to draw it in the theme's danger color: {p} set {name} background-color 'var(--color-error)' --on button --when variant:destructive && {p} set {name} color 'var(--color-on-error)' --on button --when variant:destructive", hex(&b), hex(&a)),
                fix: None,
            });
            break;
        }
        out
    }

    /// `oneNotePerCause(list)`.
    fn one_note_per_cause(&self, list: Vec<Item>) -> Vec<ThemeProblem> {
        enum Slot {
            P(ThemeProblem),
            Variants(String),
            Cause(String),
        }
        let mut causes: HashMap<String, Vec<Item>> = HashMap::new();
        let mut variants: HashMap<String, Vec<Item>> = HashMap::new();
        let mut out: Vec<Slot> = vec![];
        for it in list {
            let x = it.x;
            let on_variant = x.pair.ground_when.clone().or_else(|| x.when.clone()).unwrap_or_default();
            let fg_token = x.fg_token.as_deref().filter(|t| !t.is_empty());
            let bg_part = x.bg_part.as_deref().filter(|t| !t.is_empty());
            if !x.base && on_variant.starts_with("variant:") && fg_token.is_some() && bg_part.is_some() && it.problem.fix.as_deref().map(|f| f.contains(&format!(" --on {} --when {on_variant}", bg_part.unwrap()))).unwrap_or(true) {
                let k = format!("variants|{}|{}|{}|{}|{}|{}|{}", fg_token.unwrap(), x.fg, x.text_part.as_deref().unwrap_or(""), bg_part.unwrap(), x.sample, x.mode, if it.problem.fix.is_none() { "none" } else { "lines" });
                if !variants.contains_key(&k) {
                    variants.insert(k.clone(), vec![]);
                    out.push(Slot::Variants(k.clone()));
                }
                variants.get_mut(&k).unwrap().push(it);
                continue;
            }
            if !x.base {
                out.push(Slot::P(it.problem));
                continue;
            }
            let k = format!("base|{}|{}|{}|{}", x.fg, x.bg, x.when.as_deref().unwrap_or(""), x.mode);
            if !causes.contains_key(&k) {
                causes.insert(k.clone(), vec![]);
                out.push(Slot::Cause(k.clone()));
            }
            causes.get_mut(&k).unwrap().push(it);
        }
        let with_line = |n: ThemeProblem| match &n.fix {
            Some(fx) => ThemeProblem { text: format!("{}; to fix it in this theme: {fx}", n.text), ..n.clone() },
            None => n,
        };
        let range = |ratios: &[f64]| {
            let lo = ratios.iter().cloned().fold(f64::INFINITY, f64::min);
            let hi = ratios.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            if lo == hi {
                num(lo)
            } else {
                format!("{}–{}", num(lo), num(hi))
            }
        };
        let mut result = vec![];
        for o in out {
            match o {
                Slot::P(p) => result.push(p),
                Slot::Variants(k) => {
                    let across = variants.remove(&k).unwrap();
                    if across.len() < 3 {
                        result.extend(across.into_iter().map(|g| g.problem));
                        continue;
                    }
                    let x = across[0].x;
                    let ratios: Vec<f64> = across.iter().map(|g| g.x.ratio).collect();
                    let names: Vec<String> = across.iter().map(|g| g.x.pair.ground_when.clone().or_else(|| g.x.when.clone()).map(|w| w.strip_prefix("variant:").map(String::from).unwrap_or(w)).unwrap_or_else(|| "null".into())).collect();
                    let fix = if across.iter().all(|g| g.problem.fix.as_deref().map(|f| !f.is_empty()).unwrap_or(false)) { Some(across.iter().map(|g| g.problem.fix.clone().unwrap()).collect::<Vec<_>>().join(" && ")) } else { None };
                    result.push(ThemeProblem::new(
                        k,
                        format!(
                            "text (\"{}\") in {} on {} {} variants ({}{}) is {}:1 in {} ({} on each variant's fill); text needs 4.5:1",
                            x.sample,
                            x.text_part.clone().unwrap_or_else(|| x.part.clone()),
                            names.len(),
                            x.bg_part.as_deref().unwrap_or("null"),
                            names.iter().take(4).cloned().collect::<Vec<_>>().join(", "),
                            if names.len() > 4 { format!(" and {} more", names.len() - 4) } else { String::new() },
                            range(&ratios),
                            x.mode,
                            x.fg
                        ),
                        fix,
                    ));
                }
                Slot::Cause(k) => {
                    let group = causes.remove(&k).unwrap();
                    if group.len() == 1 {
                        result.push(with_line(group.into_iter().next().unwrap().problem));
                        continue;
                    }
                    let x = group[0].x;
                    let ratios: Vec<f64> = group.iter().map(|g| g.x.ratio).collect();
                    let mut texts: indexmap::IndexSet<String> = indexmap::IndexSet::new();
                    for g in &group {
                        texts.insert(format!("{} (\"{}\"){}", g.x.part, g.x.sample, g.x.bg_part.as_deref().filter(|b| !b.is_empty()).map(|b| format!(" on {b}")).unwrap_or_default()));
                    }
                    let shown: Vec<String> = texts.iter().take(3).cloned().collect();
                    let fix = group.iter().find(|g| g.problem.fix.as_deref().map(|f| !f.is_empty()).unwrap_or(false)).and_then(|g| g.problem.fix.clone());
                    result.push(with_line(ThemeProblem::new(
                        k,
                        format!(
                            "the base theme's {} on {} is {}:1 in {}, in {} texts: {}{}; text needs 4.5:1; the base theme draws it so",
                            x.fg,
                            x.bg,
                            range(&ratios),
                            x.mode,
                            texts.len(),
                            shown.join(", "),
                            if texts.len() > 3 { format!(" and {} more", texts.len() - 3) } else { String::new() }
                        ),
                        fix,
                    )));
                }
            }
        }
        result
    }
}

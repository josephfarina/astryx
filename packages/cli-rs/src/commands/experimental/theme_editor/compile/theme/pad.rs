//! compileTheme's padding and corner writers: the padding a part's box
//! reads through Core's variables (`containerSides`, `emitPadding`), one
//! side per direction (`boxSides`), each corner (`cornerRadii`), a shadow
//! over Core's own layers, and the order Core writes the blocks in.

use super::super::js::*;
use super::{Compile, Sx};
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::css_color::{css_number, split_top};
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::names::{camel, kebab};
use crate::json::{Map, Value};
use indexmap::IndexMap;

/// `ctx.derived`: Core's registry of the variables a part's plain radius or
/// padding also writes, or empty on a Core without it.
pub fn derived(ctx: &Ctx) -> Value {
    if let Some(d) = ctx.run.borrow().derived.clone() {
        return d;
    }
    let file = ctx.project.core_dir.join("dist").join("theme").join("derivedVarRegistry.js");
    let v = if file.exists() {
        crate::js::live::with_live(|s| {
            let Ok(ns) = s.import(&file, &crate::js::ImportOptions::default()) else { return Value::Object(Map::new()) };
            let r = s.get(&ns, "derivedVarRegistry");
            if r.is_null_or_undefined() {
                return Value::Object(Map::new());
            }
            s.to_value(&r).unwrap_or(Value::Object(Map::new()))
        })
    } else {
        Value::Object(Map::new())
    };
    ctx.run.borrow_mut().derived = Some(v.clone());
    v
}

fn derived_of(ctx: &Ctx, target: &str) -> Vec<Value> {
    derived(ctx).get(target).and_then(|d| d.as_array()).cloned().unwrap_or_default()
}

fn has_expand(ctx: &Ctx, target: &str) -> bool {
    derived_of(ctx, target).iter().any(|d| d.get("property").and_then(|p| p.as_str()) == Some("padding") && truthy(d.as_object().unwrap_or(&Obj::new()), "expand"))
}

fn vars_of(ctx: &Ctx, target: &str, prop: &str) -> Option<Vec<String>> {
    derived_of(ctx, target).iter().find(|d| d.get("property").and_then(|p| p.as_str()) == Some(prop) && d.get("vars").and_then(|v| v.as_array()).map_or(false, |a| !a.is_empty())).map(|d| strs(d.get("vars")))
}

/// `boxSide(x, dir)`.
pub fn box_side(x: &str, dir: &str) -> String {
    match x {
        "block-start" => "top".into(),
        "block-end" => "bottom".into(),
        "inline-start" => if dir == "ltr" { "left" } else { "right" }.into(),
        "inline-end" => if dir == "ltr" { "right" } else { "left" }.into(),
        _ => x.to_string(),
    }
}

/// `paddingSides(prop, value)`.
pub fn padding_sides(prop: &str, value: &str) -> IndexMap<String, String> {
    let w: Vec<String> = split_top(jsr::trim(value), ' ').iter().map(|y| jsr::trim(y).to_string()).collect();
    let g = |i: usize| w.get(i).cloned();
    let mut m = IndexMap::new();
    if prop == "padding" {
        let top = g(0).unwrap_or_default();
        let right = g(1).unwrap_or_else(|| top.clone());
        let bottom = g(2).unwrap_or_else(|| top.clone());
        let left = g(3).unwrap_or_else(|| right.clone());
        for (k, v) in [("top", top), ("right", right), ("bottom", bottom), ("left", left)] {
            m.insert(k.to_string(), v);
        }
        return m;
    }
    if prop == "padding-block" || prop == "padding-inline" {
        let axis = &prop["padding-".len()..];
        let a = g(0).unwrap_or_default();
        m.insert(format!("{axis}-start"), a.clone());
        m.insert(format!("{axis}-end"), g(1).unwrap_or(a));
        return m;
    }
    let side = prop.strip_prefix("padding-").unwrap_or("");
    if jsr::test(r"^(top|right|bottom|left|(block|inline)-(start|end))$", "", side) {
        m.insert(side.to_string(), g(0).unwrap_or_default());
    }
    m
}

/// The own box: the sides the own source pads, per direction.
pub struct OwnBox {
    pub ltr: Vec<String>,
    pub rtl: Vec<String>,
}

impl<'a> Compile<'a> {
    /// `ownBox(target, s)`.
    pub fn own_box(&self, target: &str, when: Option<&str>, state: Option<&str>) -> OwnBox {
        let mut out = OwnBox { ltr: vec![], rtl: vec![] };
        let st = state.map(|s| format!(":{s}"));
        for k in super::super::own_source::own_part_tokens(&self.ctx.project.cwd, &self.data.name, target, when.unwrap_or("base"), st.as_deref()).keys() {
            for x in padding_sides(k, "0").keys() {
                for (dir, list) in [("ltr", &mut out.ltr), ("rtl", &mut out.rtl)] {
                    let b = box_side(x, dir);
                    if !list.contains(&b) {
                        list.push(b);
                    }
                }
            }
        }
        out
    }

    /// `containerSides(target, s)`.
    pub fn container_sides(&self, target: &str, s: &Sx) -> Option<IndexMap<String, String>> {
        let prop = kebab(&s.thing());
        if s.get("mode").is_some() || !jsr::test(r"^padding(-block|-inline|-left|-right|-top|-bottom|-block-start|-block-end|-inline-start|-inline-end)?$", "", &prop) {
            return None;
        }
        if !has_expand(self.ctx, target) {
            return None;
        }
        let scoped0 = has(&s.f, "when") || has(&s.f, "state");
        let raw = jsr::trim(&s.value()).to_string();
        let value = if jsr::test(r"^(initial|unset)$", "i", &raw) { "0".to_string() } else { raw.clone() };
        let physical = match prop.as_str() {
            "padding-block-start" | "padding-top" => Some("block-start"),
            "padding-block-end" | "padding-bottom" => Some("block-end"),
            "padding-inline-start" => Some("inline-start"),
            "padding-inline-end" => Some("inline-end"),
            _ => None,
        };
        let mut m = IndexMap::new();
        if let Some(ph) = physical {
            m.insert(if scoped0 { format!("--astryx-{target}-padding-{ph}") } else { camel(&format!("padding-{ph}")) }, value);
            return Some(m);
        }
        if prop == "padding-left" || prop == "padding-right" {
            m.insert(camel(&prop), value);
            return Some(m);
        }
        let w: Vec<String> = split_top(&value, ' ').iter().map(|x| jsr::trim(x).to_string()).collect();
        if w.is_empty() || w.len() > if prop == "padding" { 4 } else { 2 } {
            return None;
        }
        let scoped = scoped0;
        let core_splits_wrong = value != raw || value.contains('(') || (prop == "padding" && w.len() == 4 && w[1] != w[3]);
        let groups = super::super::parts::groups_of(self.ctx);
        let part_sides = self.settings.iter().any(|x| {
            let f = &x.f;
            let xp = kebab(&x.thing());
            (x.id != s.id || s.id.is_none())
                && sf(f, "source") == Some("property")
                && (f.get("on") == s.f.get("on") || groups.get(&js_str(f.get("on"))).map_or(false, |g| g.iter().any(|t| t == target)))
                && !has(f, "when")
                && !has(f, "state")
                && (xp.starts_with("padding-") || (xp == "padding" && jsr::test(r"\(|\S+\s+\S+\s+\S+\s+\S+", "", &x.value())))
        });
        if !core_splits_wrong && !part_sides {
            return None;
        }
        let mut side: Vec<(String, String)> = vec![];
        if prop == "padding" {
            let top = w[0].clone();
            let right = w.get(1).cloned().unwrap_or_else(|| top.clone());
            let bottom = w.get(2).cloned().unwrap_or_else(|| top.clone());
            let left = w.get(3).cloned().unwrap_or_else(|| right.clone());
            side = vec![("block-start".into(), top), ("inline-end".into(), right), ("block-end".into(), bottom), ("inline-start".into(), left)];
        } else {
            let axis = &prop["padding-".len()..];
            side.push((format!("{axis}-start"), w[0].clone()));
            side.push((format!("{axis}-end"), w.get(1).cloned().unwrap_or_else(|| w[0].clone())));
        }
        Some(side.into_iter().map(|(k, v)| (if scoped { format!("--astryx-{target}-padding-{k}") } else { camel(&format!("padding-{k}")) }, v)).collect())
    }

    /// `withCoreShadowLayers(target, v)`.
    pub fn with_core_shadow_layers(&self, target: &str, v: &str) -> String {
        let at = super::super::parts::at_of(self.ctx, target, "box-shadow").cloned().unwrap_or_default();
        let rest = at.iter().find(|(k, _)| !jsr::test(":|selected=", "", k)).map(|(_, v)| js_str(Some(v)));
        let value = jsr::trim(v).to_string();
        let is_elevation = |layer: &str| {
            let name = jsr::group(r"^var\(\s*(--_[a-z0-9-]+)", "", layer, 1);
            let values = name.map(|n| super::super::parts::core_var_values(self.ctx, &n)).unwrap_or_default();
            !values.is_empty() && values.iter().all(|x| jsr::test(r"^(?:var\(\s*--shadow-[a-z0-9-]+\s*\)|0 0 transparent|none)$", "", x))
        };
        let none = jsr::test("^none$", "i", &value);
        let layers: Vec<String> = split_top(&rest.unwrap_or_default(), ',').iter().map(|x| jsr::trim(x).to_string()).filter(|x| jsr::test(r"^var\(\s*--_", "", x) && !(none && is_elevation(x))).collect();
        if layers.is_empty() || layers.iter().all(|l| value.contains(l.as_str())) {
            return v.to_string();
        }
        if none {
            layers.join(", ")
        } else {
            format!("{}, {value}", layers.join(", "))
        }
    }

    /// `baseWritesRadius(target, when)`.
    pub fn base_writes_radius(&self, target: &str, when: Option<&str>) -> bool {
        let rules = self.base.get("components").and_then(|c| c.get(target));
        let Some(rules) = rules else { return false };
        [rules.get("base"), when.and_then(|w| rules.get(w))].into_iter().flatten().any(|r| r.as_object().map_or(false, |o| o.contains_key("borderRadius")))
    }

    /// `cornerRadii(target, s)`.
    pub fn corner_radii(&self, target: &str, s: &Sx) -> Option<IndexMap<String, String>> {
        if s.get("mode").is_some() || kebab(&s.thing()) != "border-radius" {
            return None;
        }
        vars_of(self.ctx, target, "borderRadius")?;
        let parts: Vec<Vec<String>> = split_top(jsr::trim(&s.value()), '/').iter().map(|x| split_top(jsr::trim(x), ' ').iter().map(|y| jsr::trim(y).to_string()).collect()).collect();
        let across = parts.first().cloned().unwrap_or_default();
        let down = parts.get(1).cloned();
        if across.is_empty() || (across.len() == 1 && down.is_none()) {
            return None;
        }
        let four = |w: &[String]| -> [String; 4] {
            let tl = w[0].clone();
            let tr = w.get(1).cloned().unwrap_or_else(|| tl.clone());
            let br = w.get(2).cloned().unwrap_or_else(|| tl.clone());
            let bl = w.get(3).cloned().unwrap_or_else(|| tr.clone());
            [tl, tr, br, bl]
        };
        let h = four(&across);
        let v = down.filter(|d| !d.is_empty()).map(|d| four(&d));
        let corner = |i: usize| match &v {
            Some(v) if v[i] != h[i] => format!("{} {}", h[i], v[i]),
            _ => h[i].clone(),
        };
        let mut m = IndexMap::new();
        m.insert("borderRadius".into(), h[0].clone());
        m.insert("borderTopLeftRadius".into(), corner(0));
        m.insert("borderTopRightRadius".into(), corner(1));
        m.insert("borderBottomRightRadius".into(), corner(2));
        m.insert("borderBottomLeftRadius".into(), corner(3));
        Some(m)
    }

    /// `boxSides(target, s)`: the plain sides, then per-direction rules.
    pub fn box_sides(&self, target: &str, s: &Sx) -> Option<Vec<(String, Value)>> {
        let prop = kebab(&s.thing());
        if s.get("mode").is_some() {
            return None;
        }
        if has_expand(self.ctx, target) || vars_of(self.ctx, target, "padding").is_none() {
            return None;
        }
        let sides: &[&str] = match prop.as_str() {
            "padding-block-start" => &["block-start"],
            "padding-block-end" => &["block-end"],
            "padding-inline-start" => &["inline-start"],
            "padding-inline-end" => &["inline-end"],
            "padding-block" => &["block-start", "block-end"],
            "padding-inline" => &["inline-start", "inline-end"],
            _ => return None,
        };
        let w: Vec<String> = split_top(jsr::trim(&s.value()), ' ').iter().map(|x| jsr::trim(x).to_string()).collect();
        let mut plain = Obj::new();
        let mut ltr = Obj::new();
        let mut rtl = Obj::new();
        for (i, side) in sides.iter().enumerate() {
            let v = Value::String(w.get(i).cloned().or_else(|| w.first().cloned()).unwrap_or_else(|| "undefined".into()));
            match *side {
                "block-start" => {
                    plain.insert("paddingTop".into(), v);
                }
                "block-end" => {
                    plain.insert("paddingBottom".into(), v);
                }
                "inline-start" => {
                    ltr.insert("paddingLeft".into(), v.clone());
                    rtl.insert("paddingRight".into(), v);
                }
                _ => {
                    ltr.insert("paddingRight".into(), v.clone());
                    rtl.insert("paddingLeft".into(), v);
                }
            }
        }
        let mut out: Vec<(String, Value)> = plain.into_iter().collect();
        if !ltr.is_empty() {
            out.push((":dir(ltr)".into(), Value::Object(ltr)));
            out.push((":dir(rtl)".into(), Value::Object(rtl)));
        }
        Some(out)
    }

    /// `wrappedPadding(target, s)`.
    pub fn wrapped_padding(&self, target: &str, s: &Sx) -> Option<Vec<(String, Value)>> {
        if s.get("mode").is_some() || table("wrappedParts").get(target).is_none() || kebab(&s.thing()) != "padding" {
            return None;
        }
        vars_of(self.ctx, target, "padding").and_then(|v| v.first().cloned()).map(|_| vec![])
    }

    /// `padVars(target)`.
    pub fn pad_vars(&self, target: &str) -> Option<String> {
        if has_expand(self.ctx, target) {
            return Some(format!("--astryx-{target}-padding"));
        }
        if card_like().iter().any(|c| c == target) {
            Some("--astryx-card-padding".into())
        } else {
            None
        }
    }

    /// `queuePadding(s, target)`.
    pub fn queue_padding(&mut self, s: &Sx, target: &str) {
        let key = format!("{target}\0{}\0{}", or_empty(&s.f, "when"), or_empty(&s.f, "state"));
        let e = self.pad_queue.entry(key).or_insert_with(|| (target.to_string(), s.clone(), vec![]));
        e.2.push(s.clone());
    }

    /// `narrowSelector(target, s)`.
    pub fn narrow_selector(&self, target: &str, s: &Sx) -> Option<String> {
        let (key, pseudo) = self.slot(s, target);
        if s.get("state").is_some() && key != s.get("when").unwrap_or("base") {
            return None;
        }
        let attrs: String = match s.get("when") {
            Some(w) => w.split('+').map(|p| {
                let mut it = p.split(':');
                let k = it.next().unwrap_or("");
                let v = it.next().unwrap_or("undefined");
                format!("[data-{k}=\"{v}\"]")
            }).collect(),
            None => String::new(),
        };
        Some(format!(".astryx-{target}{attrs}{}", pseudo.unwrap_or_default()))
    }

    /// `basePaddingVars(owner, mine)`.
    fn base_padding_vars(&self, owner: &str, mine: &Obj) -> Vec<String> {
        let prefix = format!("--astryx-{owner}-padding");
        let mut ks: Vec<(String, String)> = vec![];
        if let Some(fb) = self.base.get("components").and_then(|c| c.get(owner)).and_then(|o| o.get("base")).and_then(|b| b.as_object()) {
            for (k, v) in fb {
                if let Some(s) = v.as_str() {
                    ks.push((k.clone(), s.to_string()));
                }
            }
        }
        for (k, v) in mine {
            if let Some(s) = v.as_str() {
                ks.push((k.clone(), s.to_string()));
            }
        }
        for (k, v) in super::super::own_source::own_part_tokens(&self.ctx.project.cwd, &self.data.name, owner, "base", None) {
            if let Some(v) = v {
                if !k.starts_with("--") {
                    ks.push((camel(&k), v));
                }
            }
        }
        let (mut bs, mut inn, mut be, mut is, mut ie): (Option<String>, Option<String>, Option<String>, Option<String>, Option<String>) = (None, None, None, None, None);
        for (k, v) in ks {
            let w: Vec<String> = split_top(jsr::trim(&v), ' ');
            match k.as_str() {
                "padding" => {
                    bs = w.first().cloned();
                    inn = w.get(1).or(w.first()).cloned();
                    be = w.get(2).or(w.first()).cloned();
                    is = None;
                    ie = None;
                }
                "paddingBlock" => {
                    bs = w.first().cloned();
                    be = w.get(1).or(w.first()).cloned();
                }
                "paddingInline" => {
                    if w.len() > 1 {
                        is = Some(w[0].clone());
                        ie = Some(w[1].clone());
                    } else {
                        inn = w.first().cloned();
                    }
                }
                "paddingTop" | "paddingBlockStart" => bs = Some(v),
                "paddingBottom" | "paddingBlockEnd" => be = Some(v),
                "paddingInlineStart" => is = Some(v),
                "paddingInlineEnd" => ie = Some(v),
                _ => {}
            }
        }
        let mut out: Vec<String> = mine.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
        let add = |x: String, out: &mut Vec<String>| {
            if !out.contains(&x) {
                out.push(x);
            }
        };
        let i_s = is.clone().or(inn.clone());
        let i_e = ie.clone().or(inn.clone());
        if i_s.is_some() && i_s == i_e && bs == i_s && be == i_s {
            add(prefix.clone(), &mut out);
        } else {
            if is.is_some() || ie.is_some() {
                if i_s.is_some() {
                    add(format!("{prefix}-inline-start"), &mut out);
                }
                if i_e.is_some() {
                    add(format!("{prefix}-inline-end"), &mut out);
                }
            } else if inn.is_some() {
                add(format!("{prefix}-inline"), &mut out);
            }
            if bs.is_some() {
                add(format!("{prefix}-block-start"), &mut out);
            }
            if be.is_some() {
                add(format!("{prefix}-block-end"), &mut out);
            }
        }
        out
    }

    /// `emitPadding()`.
    pub fn emit_padding(&mut self) {
        let mut narrow: IndexMap<String, IndexMap<String, Vec<String>>> = IndexMap::new();
        let length = |v: &str| -> String {
            match css_number(v) {
                Some((n, u)) if u.is_empty() && n == 0.0 => "0px".into(),
                _ => v.to_string(),
            }
        };
        let queue: Vec<(String, Sx, Vec<Sx>)> = self.pad_queue.values().cloned().collect();
        let add_names = |narrow: &mut IndexMap<String, IndexMap<String, Vec<String>>>, owner: &str, sel: String, names: Vec<String>| {
            let by = narrow.entry(owner.to_string()).or_default();
            let set = by.entry(sel).or_default();
            for n in names {
                if !set.contains(&n) {
                    set.push(n);
                }
            }
        };
        for (target, s, list) in &queue {
            let own = self.own_box(target, s.get("when"), s.get("state"));
            if own.ltr.len() == 4 && own.rtl.len() == 4 {
                continue;
            }
            let prefix = self.pad_vars(target).unwrap_or_default();
            let owner = prefix.strip_prefix("--astryx-").and_then(|x| x.strip_suffix("-padding")).unwrap_or("").to_string();
            let scoped = *target != owner || has(&s.f, "when") || has(&s.f, "state");
            let mut side: [IndexMap<String, String>; 2] = [IndexMap::new(), IndexMap::new()];
            for x in list {
                let prop = kebab(&x.thing());
                let raw = jsr::trim(&x.value()).to_string();
                let value = if jsr::test(r"^(initial|unset|inherit|revert|revert-layer)$", "i", &raw) { "initial".to_string() } else { raw };
                let w: Vec<String> = split_top(&value, ' ').iter().map(|y| length(jsr::trim(y))).collect();
                let one = length(&value);
                let g = |i: usize| w.get(i).cloned();
                for (di, dir) in ["ltr", "rtl"].iter().enumerate() {
                    let o = &mut side[di];
                    let left = if *dir == "ltr" { "inline-start" } else { "inline-end" };
                    let right = if *dir == "ltr" { "inline-end" } else { "inline-start" };
                    match prop.as_str() {
                        "padding" => {
                            let top = g(0).unwrap_or_else(|| "undefined".into());
                            let r = g(1).unwrap_or_else(|| top.clone());
                            let bottom = g(2).unwrap_or_else(|| top.clone());
                            let l = g(3).unwrap_or_else(|| r.clone());
                            o.insert("block-start".into(), top);
                            o.insert(right.into(), r);
                            o.insert("block-end".into(), bottom);
                            o.insert(left.into(), l);
                        }
                        "padding-block" => {
                            let a = g(0).unwrap_or_else(|| "undefined".into());
                            o.insert("block-start".into(), a.clone());
                            o.insert("block-end".into(), g(1).unwrap_or(a));
                        }
                        "padding-inline" => {
                            let a = g(0).unwrap_or_else(|| "undefined".into());
                            o.insert("inline-start".into(), a.clone());
                            o.insert("inline-end".into(), g(1).unwrap_or(a));
                        }
                        "padding-top" => {
                            o.insert("block-start".into(), one.clone());
                        }
                        "padding-bottom" => {
                            o.insert("block-end".into(), one.clone());
                        }
                        "padding-left" => {
                            o.insert(left.into(), one.clone());
                        }
                        "padding-right" => {
                            o.insert(right.into(), one.clone());
                        }
                        _ => {
                            let k = prop.strip_prefix("padding-").unwrap_or("");
                            if jsr::test(r"^(block|inline)-(start|end)$", "", k) {
                                o.insert(k.into(), one.clone());
                            }
                        }
                    }
                }
            }
            for (di, dir) in ["ltr", "rtl"].iter().enumerate() {
                let own_list = if di == 0 { &own.ltr } else { &own.rtl };
                side[di].retain(|x, _| !own_list.contains(&box_side(x, dir)));
            }
            let mut plain: Vec<(String, String)> = vec![];
            let mut ltr: Vec<(String, String)> = vec![];
            let mut rtl: Vec<(String, String)> = vec![];
            for k in ["block-start", "block-end", "inline-start", "inline-end"] {
                let (a, b) = (side[0].get(k), side[1].get(k));
                if a.is_some() && a == b {
                    plain.push((format!("{prefix}-{k}"), a.unwrap().clone()));
                } else {
                    if let Some(a) = a {
                        ltr.push((format!("{prefix}-{k}"), a.clone()));
                    }
                    if let Some(b) = b {
                        rtl.push((format!("{prefix}-{k}"), b.clone()));
                    }
                }
            }
            let lowered = *target == owner && s.get("when").is_none() && s.get("state").is_none();
            if lowered {
                plain = plain.into_iter().map(|(k, v)| (camel(&format!("padding-{}", &k[prefix.len() + 1..])), v)).collect();
            }
            if *target != owner {
                for (k, v) in &plain {
                    if !ltr.iter().any(|(x, _)| x == k) {
                        ltr.push((k.clone(), v.clone()));
                    }
                    if !rtl.iter().any(|(x, _)| x == k) {
                        rtl.push((k.clone(), v.clone()));
                    }
                }
            }
            if scoped {
                if let Some(sel) = self.narrow_selector(target, s) {
                    let names: Vec<String> = plain.iter().chain(ltr.iter()).chain(rtl.iter()).map(|(k, _)| k.clone()).collect();
                    add_names(&mut narrow, &owner, sel, names);
                }
            }
            for (k, v) in &plain {
                self.put_comp(s, target, k, v);
            }
            for (dir, rule) in [(":dir(ltr)", &ltr), (":dir(rtl)", &rtl)] {
                if !rule.is_empty() {
                    let r: Obj = rule.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
                    self.merge_dir(s, target, dir, &r);
                }
            }
        }
        let owners = uniq(queue.iter().filter(|(t, s, _)| s.get("when").is_none() && s.get("state").is_none() && self.pad_vars(t).is_some()).map(|(t, _, _)| {
            let p = self.pad_vars(t).unwrap();
            p.strip_prefix("--astryx-").and_then(|x| x.strip_suffix("-padding")).unwrap_or("").to_string()
        }));
        let logical = ["block-start", "block-end", "inline-start", "inline-end"];
        for owner in owners {
            let values = self.ctx.c.variant_values(&self.ctx.project, &owner);
            for (prop, vals) in values {
                for v in vals {
                    let when = format!("{prop}:{v}");
                    let own = self.own_box(&owner, Some(&when), None);
                    if own.ltr.is_empty() && own.rtl.is_empty() {
                        continue;
                    }
                    let mut vf = Obj::new();
                    vf.insert("when".into(), Value::String(when.clone()));
                    let variant = Sx { id: None, f: vf };
                    let l: Vec<&str> = logical.iter().copied().filter(|x| own.ltr.contains(&box_side(x, "ltr"))).collect();
                    let r: Vec<&str> = logical.iter().copied().filter(|x| own.rtl.contains(&box_side(x, "rtl"))).collect();
                    {
                        let b = self.block(&variant, &owner);
                        for x in l.iter().filter(|x| r.contains(x)) {
                            let k = format!("--astryx-{owner}-padding-{x}");
                            if b.get(&k).map_or(true, |v| v.is_null()) {
                                b.insert(k, jstr("initial"));
                            }
                        }
                        for pair in ["block", "inline"] {
                            if [format!("{pair}-start"), format!("{pair}-end")].iter().all(|x| l.contains(&x.as_str()) && r.contains(&x.as_str())) {
                                let k = format!("--astryx-{owner}-padding-{pair}");
                                if b.get(&k).map_or(true, |v| v.is_null()) {
                                    b.insert(k, jstr("initial"));
                                }
                            }
                        }
                    }
                    if let Some(sel) = self.narrow_selector(&owner, &variant) {
                        let mut names: Vec<String> = uniq(l.iter().chain(r.iter()).map(|x| x.to_string())).into_iter().map(|x| format!("--astryx-{owner}-padding-{x}")).collect();
                        for pair in ["block", "inline"] {
                            if l.iter().chain(r.iter()).any(|x| x.starts_with(pair)) {
                                names.push(format!("--astryx-{owner}-padding-{pair}"));
                            }
                        }
                        add_names(&mut narrow, &owner, sel, names);
                    }
                    for (dir, xs) in [(":dir(ltr)", l.iter().filter(|x| !r.contains(x)).collect::<Vec<_>>()), (":dir(rtl)", r.iter().filter(|x| !l.contains(x)).collect::<Vec<_>>())] {
                        if !xs.is_empty() {
                            let rule: Obj = xs.iter().map(|x| (format!("--astryx-{owner}-padding-{x}"), jstr("initial"))).collect();
                            self.merge_dir(&variant, &owner, dir, &rule);
                        }
                    }
                }
            }
        }
        for (owner, by_sel) in narrow {
            let b0 = self.at(&[owner.clone(), "base".into()]).clone();
            let own = self.base_padding_vars(&owner, &b0);
            for (sel, names) in by_sel {
                let b = self.at(&[owner.clone(), "base".into()]);
                let mut reset = Obj::new();
                for name in names {
                    if !b.contains_key(&name) && !own.contains(&name) {
                        reset.insert(name, jstr("initial"));
                    }
                }
                if !reset.is_empty() {
                    let key = format!(":where({sel} *)");
                    let r = obj(b, &key);
                    for (k, v) in reset {
                        r.insert(k, v);
                    }
                }
            }
        }
    }

    /// `orderBlocks()`.
    pub fn order_blocks(&mut self) {
        fn dir_first(b: &Obj) -> Obj {
            let mut b = b.clone();
            let marked: Vec<String> = b.keys().filter(|k| jsr::test(r"^:is\(\[data-", "", k)).cloned().collect();
            if !marked.is_empty() {
                let modes: Vec<String> = b.keys().filter(|k| jsr::test(r"^@(light|dark)$", "", k)).cloned().collect();
                for m in modes {
                    let Some(Value::Object(block)) = b.get(&m).cloned() else { continue };
                    let own: Vec<String> = block.keys().cloned().collect();
                    if !own.iter().any(|k| k.starts_with(':') && !jsr::test(r"^:is\(\[data-", "", k)) {
                        continue;
                    }
                    let mut block = block;
                    for k in &marked {
                        let mine = block.get(k).cloned();
                        let plain = b.get(k).cloned();
                        let v = match (&mine, &plain) {
                            (Some(Value::Object(x)), Some(Value::Object(p))) if own.contains(k) => {
                                let mut merged = p.clone();
                                for (kk, vv) in x {
                                    merged.insert(kk.clone(), vv.clone());
                                }
                                Some(Value::Object(merged))
                            }
                            _ => mine.filter(|v| !v.is_null()).or(plain),
                        };
                        // (A value neither has is undefined, which JSON drops.)
                        if let Some(v) = v {
                            block.insert(k.clone(), v);
                        }
                    }
                    b.insert(m, Value::Object(block));
                }
            }
            let keys: Vec<String> = b.keys().cloned().collect();
            let plain: Vec<&String> = keys.iter().filter(|k| !k.starts_with(':')).collect();
            let dirs: Vec<&String> = keys.iter().filter(|k| jsr::test(r"^:(where\()?dir\(", "", k)).collect();
            let resets: Vec<&String> = keys.iter().filter(|k| jsr::test(r"^:where\((?!:?dir\().* \*\)$", "", k)).collect();
            let marks: Vec<&String> = keys.iter().filter(|k| jsr::test(r"^:is\(\[data-", "", k)).collect();
            let rest: Vec<&String> = keys.iter().filter(|k| k.starts_with(':') && !jsr::test(r"^:(where\()?dir\(", "", k) && !resets.contains(k) && !marks.contains(k)).collect();
            let mut out = Obj::new();
            for k in plain.into_iter().chain(resets).chain(dirs).chain(rest).chain(marks) {
                let v = b.get(k).cloned().unwrap();
                let nested = (k.starts_with(':') || jsr::test(r"^@(light|dark)$", "", k)) && v.is_object();
                out.insert(k.clone(), if nested { Value::Object(dir_first(v.as_object().unwrap())) } else { v });
            }
            out
        }
        let comps = self.comps().clone();
        let mut ordered = Obj::new();
        for (t, v) in comps.iter().filter(|(t, _)| !card_like().contains(t)).chain(comps.iter().filter(|(t, _)| card_like().contains(t))) {
            ordered.insert(t.clone(), v.clone());
        }
        let variant_only = |k: &str| jsr::test(r"^variant:[^\s,]+$", "", k);
        let mut out = Obj::new();
        for (target, blocks) in ordered {
            let Some(bo) = blocks.as_object() else {
                out.insert(target, blocks);
                continue;
            };
            let ks: Vec<String> = bo.keys().cloned().collect();
            let mut nb = Obj::new();
            for k in ks.iter().filter(|k| *k == "base").chain(ks.iter().filter(|k| variant_only(k))).chain(ks.iter().filter(|k| *k != "base" && !variant_only(k))) {
                let v = bo.get(k).cloned().unwrap();
                nb.insert(k.clone(), if v.is_object() { Value::Object(dir_first(v.as_object().unwrap())) } else { v });
            }
            out.insert(target, Value::Object(nb));
        }
        self.theme.insert("components".into(), Value::Object(out));
    }
}

#[allow(dead_code)]
fn _unused(_: Map<String, Value>) {}

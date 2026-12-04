//! compileTheme's `putComp` (one property written on a part, with what it
//! brings back of Core's: the focus outline, the hover and press overlays,
//! the rings in a shadow) and the variant values it reads.

use super::super::colors::parse_color;
use super::super::finish::{background_color_layer, layer_parts, own_image_layer};
use super::super::js::*;
use super::super::parts::{at_of, focus_state_of, target};
use super::{Compile, Sx};
use crate::commands::experimental::theme_editor::css_color::split_top;
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::names::{camel, kebab};
use crate::commands::theme_build::css_data::covers_property;
use crate::json::Value;
use indexmap::IndexMap;

const GRAD: &str = r"gradient\(|url\(";

/// `colorFamily(p)`.
fn color_family(p: &str) -> String {
    let k = kebab(p);
    if k == "background" {
        "background-color".into()
    } else {
        k
    }
}

/// `halfOf(x, side)`.
fn half_of(x: &str, side: usize) -> String {
    let inner = jsr::group(r"^light-dark\((.*)\)$", "s", jsr::trim(x), 1);
    let halves = inner.map(|i| split_top(&i, ',')).unwrap_or_default();
    if halves.len() == 2 {
        jsr::trim(&halves[side - 1]).to_string()
    } else {
        jsr::trim(x).to_string()
    }
}

fn is_str_grad(v: Option<&Value>) -> Option<String> {
    v.and_then(|v| v.as_str()).filter(|s| jsr::test(GRAD, "i", s)).map(String::from)
}

impl<'a> Compile<'a> {
    /// `variantsReading(ctx, target, prop, state)`.
    pub fn variants_reading(&self, target: &str, prop: &str, state: Option<&str>) -> Vec<String> {
        let k = kebab(prop);
        let Some(g) = self.ctx.c.group_of_prop(if k == "background" { "background-color" } else { &k }).map(String::from) else { return vec![] };
        let reads: Vec<_> = self.ctx.c.part_reads(target, Some(&g)).into_iter().filter(|x| x.props.iter().any(|p| *p == k || (k == "background" && p == "background-color"))).collect();
        let named = |ok: &dyn Fn(&str) -> bool| uniq(reads.iter().flat_map(|x| x.when.clone()).filter(|w| ok(w)).filter_map(|w| jsr::group(r"(?:^|,)variant=([\w-]+)", "", &w, 1)).map(|n| format!("variant:{n}")));
        if let Some(st) = state.filter(|s| !s.is_empty()) {
            let in_state = named(&|w: &str| w.contains(&format!(":{st}")));
            if !in_state.is_empty() {
                return in_state;
            }
        }
        if reads.iter().any(|x| x.when.iter().any(|w| w.is_empty())) {
            vec![]
        } else {
            named(&|w: &str| jsr::test(r"^variant=[\w-]+$", "", w))
        }
    }

    /// `exactVariantValue(target, css, name, state, stateOnly)`.
    fn exact_variant_value(&self, target: &str, css: &str, name: &str, state: Option<&str>, state_only: bool) -> Option<String> {
        let when = format!("variant:{name}");
        let kebabs: Vec<&str> = if css == "background-color" { vec!["background-color", "background"] } else { vec![css] };
        let props: Vec<String> = kebabs.iter().map(|k| camel(k)).collect();
        let steps: Vec<Option<&str>> = match state {
            Some(st) => {
                if state_only {
                    vec![Some(st)]
                } else {
                    vec![Some(st), None]
                }
            }
            None => vec![None],
        };
        for st in &steps {
            for p in &props {
                if let Some(b) = super::super::reads::base_component(self.base, self.ctx, target, p, Some(&when), *st) {
                    return Some(b);
                }
            }
        }
        let key_of = |k: &str| -> Option<String> {
            let mut it = k.splitn(2, ' ');
            let attrs = it.next().unwrap_or("");
            let rest = k.split(' ').nth(1).unwrap_or("").to_string();
            if attrs.split(',').any(|a| a == format!("variant={name}")) {
                Some(rest)
            } else {
                None
            }
        };
        for st in &steps {
            for p in &kebabs {
                for (k, val) in at_of(self.ctx, target, p).cloned().unwrap_or_default() {
                    let Some(cond) = key_of(&k) else { continue };
                    let hit = match st {
                        Some(st) => cond.contains(&format!(":{st}")),
                        None => cond.is_empty(),
                    };
                    if hit {
                        return Some(js_str(Some(&val)));
                    }
                }
            }
        }
        if state_only {
            return None;
        }
        match css {
            "background-color" => Some("transparent".into()),
            "color" => None,
            _ => Some("currentcolor".into()),
        }
    }

    /// `putComp(s, target, prop, v)`.
    pub fn put_comp(&mut self, s: &Sx, target: &str, prop: &str, v: &str) {
        let mut v = v.to_string();
        if kebab(prop) == "box-shadow" {
            v = self.with_core_shadow_layers(target, &v);
        }
        let bpath = self.block_path(s, target);
        self.at(&bpath);
        let kp = kebab(prop);
        let scoped = s.get("mode").is_some() || s.get("when").is_some() || s.get("state").is_some();
        if scoped && jsr::test(r"^background(-image)?$", "", &kp) && jsr::test(r"gradient\(", "i", &v) && {
            let imgs = if kp == "background" { background_color_layer(&v).0 } else { v.clone() };
            split_top(&imgs, ',').iter().all(|x| layer_parts(jsr::trim(x)).other.is_empty())
        } {
            let mpath = match s.get("mode") {
                Some(m) => self.mode_block_path(s, target, m),
                None => bpath.clone(),
            };
            let (images, color) = if kp == "background" { background_color_layer(&v) } else { (v.clone(), None) };
            let parts: Vec<_> = split_top(&images, ',').iter().map(|x| jsr::trim(x).to_string()).filter(|x| !x.is_empty()).map(|x| layer_parts(&x)).collect();
            let mb = self.at(&mpath);
            let under = mb.get("background").cloned();
            del(mb, "background");
            del(mb, "background-image");
            del(mb, "backgroundImage");
            if let Some(Value::String(u)) = &under {
                if mb.get("backgroundColor").map_or(true, |x| x.is_null()) {
                    mb.insert("backgroundColor".into(), s_(background_color_layer(u).1.unwrap_or_else(|| "transparent".into())));
                }
            }
            mb.insert("backgroundImage".into(), s_(parts.iter().map(|x| x.image.clone()).collect::<Vec<_>>().join(", ")));
            if parts.iter().any(|x| !x.position.is_empty()) {
                mb.insert("backgroundPosition".into(), s_(parts.iter().map(|x| if x.position.is_empty() { "0% 0%".into() } else { x.position.clone() }).collect::<Vec<_>>().join(", ")));
            }
            if parts.iter().any(|x| !x.size.is_empty()) {
                mb.insert("backgroundSize".into(), s_(parts.iter().map(|x| if x.size.is_empty() { "auto".into() } else { x.size.clone() }).collect::<Vec<_>>().join(", ")));
            }
            if parts.iter().any(|x| !x.repeat.is_empty()) {
                mb.insert("backgroundRepeat".into(), s_(parts.iter().map(|x| if x.repeat.is_empty() { "repeat".into() } else { x.repeat.clone() }).collect::<Vec<_>>().join(", ")));
            }
            if parts.is_empty() {
                del(mb, "backgroundImage");
            }
            if let Some(c) = color.filter(|c| !c.is_empty()) {
                mb.insert("backgroundColor".into(), s_(c));
            }
            return;
        }
        let mut sp = s.f.clone();
        sp.insert("thing".into(), s_(prop.to_string()));
        let on_whole_fill = super::super::reads::color_on_whole_fill(self.ctx, &self.data, &sp, target);
        if on_whole_fill {
            if let Some(m) = s.get("mode") {
                self.note(format!("{target}'s own background is the same in both modes, so its {m} text color is written for both: a region drawn in the other mode (a lightbox, an overlay) keeps the text on that background"));
            }
        }
        let mode: Option<String> = if on_whole_fill {
            None
        } else {
            match sf(&s.f, "mode") {
                Some(m) => Some(m.to_string()),
                None => match self.mode_only {
                    Some(mo) if parse_color(jsr::trim(&v)).is_some() => Some(mo.to_string()),
                    _ => None,
                },
            }
        };
        let mode = mode.filter(|m| !m.is_empty());
        if let Some(mode) = &mode {
            if s.get("when").is_none() && !jsr::test(r"gradient\(|url\(|image-set\(", "i", &v) && !self.variants_reading(target, prop, s.get("state")).is_empty() {
                let css = color_family(prop);
                let b = self.at(&bpath).clone();
                let plain_image = if css == "background-color" && !own_image_layer(&s.f) { ["background", "backgroundImage"].iter().find_map(|k| is_str_grad(b.get(*k))) } else { None };
                if let Some(pi) = plain_image {
                    self.note(format!("{target}'s own background is an image ({pi}), which covers the {mode} color: it does not show until that background is a color"));
                }
                let mut names: Vec<String> = self.ctx.c.variant_values(&self.ctx.project, target).get("variant").cloned().unwrap_or_default();
                for n in strs(super::super::parts::rec_field(self.ctx, target, "attrs").and_then(|a| a.get("variant"))) {
                    if !names.contains(&n) {
                        names.push(n);
                    }
                }
                for name in names {
                    let x = self.exact_variant_value(target, &css, &name, s.get("state"), false);
                    let variant = s.with("when", Some(&format!("variant:{name}")));
                    let vb = self.block(&variant.with("mode", None), target).clone();
                    let mut family = vec![css.clone()];
                    if css == "background-color" {
                        family.push("background".into());
                    }
                    let mut img_keys = family.clone();
                    if css == "background-color" {
                        img_keys.push("background-image".into());
                    }
                    if let Some(image) = img_keys.iter().find_map(|k| is_str_grad(vb.get(&camel(k)))) {
                        self.note(format!("{target} variant:{name} keeps its own background image ({image}), so the {mode} color is not written there"));
                        continue;
                    }
                    let mb = self.mode_block(&variant, target, mode);
                    for k in &family {
                        del(mb, &camel(k));
                    }
                    mb.insert(camel(&css), s_(v.clone()));
                    if s.get("state").is_none() && !self.settings.iter().any(|y| y.f.get("on") == s.f.get("on") && sf(&y.f, "state") == Some("hover") && color_family(&y.thing()) == color_family(&s.thing())) {
                        let hover = self.exact_variant_value(target, &css, &name, Some("hover"), true);
                        if let Some(h) = hover {
                            if Some(&h) != x.as_ref() {
                                let hv = variant.with("state", Some("hover"));
                                let mb = self.mode_block(&hv, target, mode);
                                if mb.get(&camel(&css)).map_or(true, |x| x.is_null()) {
                                    mb.insert(camel(&css), s_(half_of(&h, if mode == "light" { 1 } else { 2 })));
                                }
                            }
                        }
                    }
                }
                return;
            }
        }
        if let Some(mode) = &mode {
            let b = self.at(&bpath).clone();
            if color_family(prop) == "background-color" && !own_image_layer(&s.f) && ["background", "backgroundImage"].iter().any(|k| is_str_grad(b.get(*k)).is_some()) {
                self.note(format!(
                    "{target}{}{} has a background image (a gradient) over its color, so the {mode} color does not show until that background is a color",
                    s.get("when").map(|w| format!(" {w}")).unwrap_or_default(),
                    s.get("state").map(|w| format!(" :{w}")).unwrap_or_default()
                ));
            }
        }
        if s.get("when").is_some() || s.get("state").is_some() || mode.is_some() {
            let lost: Vec<Sx> = self
                .settings
                .iter()
                .filter(|x| (x.id != s.id || s.id.is_none()) && sf(&x.f, "source") == Some("property") && !truthy(&x.f, "when") && !truthy(&x.f, "state") && !truthy(&x.f, "mode") && covers_property(&kebab(prop), &kebab(&x.thing())))
                .cloned()
                .collect();
            for x in lost {
                if !self.parts(&x).iter().any(|p| p == target) {
                    continue;
                }
                let xt = kebab(&x.thing());
                let kp = kebab(prop);
                self.note(format!(
                    "{target}{}{}{}: its {kp} resets the {xt} set on the whole {target}, so that {xt} does not apply there; set {xt} in the same scope too, or give {kp} as its longhands",
                    s.get("when").map(|w| format!(" {w}")).unwrap_or_default(),
                    s.get("state").map(|w| format!(" :{w}")).unwrap_or_default(),
                    mode.as_ref().map(|m| format!(" in {m}")).unwrap_or_default()
                ));
            }
        }
        if let Some(mode) = &mode {
            let mb = self.mode_block(s, target, mode);
            if color_family(prop) == "background-color" {
                for k in ["background", "backgroundColor"] {
                    if mb.get(k).and_then(|x| x.as_str()).map_or(false, |x| !jsr::test(GRAD, "i", x)) {
                        del(mb, k);
                    }
                }
            }
            mb.insert(prop.to_string(), s_(v.clone()));
        } else {
            self.at(&bpath).insert(prop.to_string(), s_(v.clone()));
        }
        let kp = kebab(prop);
        if jsr::test(r"^outline(-style|-width)?$", "", &kp) && s.get("state").is_none() {
            self.with_focus_outline(s, target);
        }
        if kp == "background" && s.get("state").is_none() && !jsr::test(r"gradient\(|url\(|image-set\(", "i", &v) {
            self.with_overlay_states(s, target);
        }
        if kp == "box-shadow" && s.get("state").is_none() {
            self.with_ring_states(s, target, Some(&v));
        } else if kp == "box-shadow" && matches!(s.get("state"), Some("hover") | Some("active")) && !self.settings.clone().iter().any(|y| sf(&y.f, "source") == Some("property") && kebab(&y.thing()) == "box-shadow" && !truthy(&y.f, "state") && self.parts(y).iter().any(|p| p == target)) {
            self.with_ring_states(&s.with("state", None), target, None);
        }
        if kp == "box-shadow" && s.get("state").is_some() && s.get("when").is_none() {
            let st = s.get("state").unwrap().to_string();
            let at = at_of(self.ctx, target, "box-shadow").cloned().unwrap_or_default();
            let in_state = |k: &str| jsr::test(&format!(r"\s:{}(?![\w-])", jsr::escape(&st)), "", k);
            let plain = at.iter().find(|(k, x)| in_state(k) && !jsr::test(r"\bstatus=", "", k) && !jsr::test(r"^\s*none\s*$", "", &js_str(Some(x)))).map(|(_, x)| js_str(Some(x)));
            if let Some(plain) = plain.filter(|p| v.contains(p.as_str())) {
                for (k, ring) in &at {
                    let Some(status) = jsr::group(r"\bstatus=([\w-]+)", "", k, 1) else { continue };
                    if !in_state(k) || js_str(Some(ring)) == plain {
                        continue;
                    }
                    let when = format!("status:{status}");
                    if self.settings.clone().iter().any(|y| sf(&y.f, "source") == Some("property") && kebab(&y.thing()) == "box-shadow" && sf(&y.f, "state") == Some(st.as_str()) && sf(&y.f, "when") == Some(when.as_str()) && self.parts(y).iter().any(|p| p == target)) {
                        continue;
                    }
                    let nv = v.replacen(&plain, &js_str(Some(ring)), 1);
                    self.block(&s.with("when", Some(&when)), target).insert("boxShadow".into(), s_(nv));
                }
            }
        }
    }

    /// `withOverlayStates(s, target)`.
    fn with_overlay_states(&mut self, s: &Sx, target: &str) {
        let at = at_of(self.ctx, target, "background-image").cloned().unwrap_or_default();
        let pieces_of = |w: Option<&str>| -> Vec<String> { w.map(|w| w.split('+').filter(|x| !x.is_empty()).map(String::from).collect()).unwrap_or_default() };
        let scope = pieces_of(s.get("when"));
        let in_scope = |attrs: &str| {
            let held: Vec<(String, Option<String>)> = attrs.split(',').map(|a| {
                let mut it = a.split('=');
                (it.next().unwrap_or("").to_string(), it.next().map(String::from))
            }).collect();
            scope.iter().all(|p| {
                let mut it = p.split(':');
                let key = it.next().unwrap_or("");
                let value = it.next().map(String::from);
                let h = held.iter().rev().find(|(k, _)| k == key);
                jsr::test(r"^(?:size|density|elevation)$", "", key) || h.is_none() || h.unwrap().1 == value
            })
        };
        let resting = at.iter().any(|(k, val)| {
            let mut it = k.split(' ');
            let attrs = it.next().unwrap_or("");
            let rest: Vec<&str> = it.collect();
            jsr::trim(&rest.join(" ")).is_empty() && attrs.split(',').all(|a| jsr::test(r"^(?:variant|size|elevation|shape|density)=", "", a)) && !jsr::test(r"^\s*none\s*$", "i", &js_str(Some(val))) && in_scope(attrs)
        });
        if resting {
            return;
        }
        for state in ["hover", "active"] {
            let drawn = at.iter().any(|(k, val)| {
                let mut it = k.split(' ');
                let attrs = it.next().unwrap_or("");
                let rest: Vec<&str> = it.collect();
                jsr::test(&format!(r"^:{state}(?![\w-])"), "", &rest.join(" ")) && !jsr::test(r"^\s*none\s*$", "i", &js_str(Some(val))) && in_scope(attrs)
            });
            if !drawn {
                continue;
            }
            let set_by_theme: Vec<Sx> = self.settings.clone().into_iter().filter(|y| sf(&y.f, "source") == Some("property") && jsr::test(r"^background(-image)?$", "", &kebab(&y.thing())) && sf(&y.f, "state") == Some(state) && pieces_of(sf(&y.f, "when")).iter().all(|p| scope.contains(p)) && self.parts(y).iter().any(|p| p == target)).collect();
            let same_scope = |y: &Sx| pieces_of(sf(&y.f, "when")).len() == scope.len();
            if set_by_theme.iter().any(|y| same_scope(y) && !truthy(&y.f, "mode")) {
                continue;
            }
            let mut wider: Vec<&Sx> = set_by_theme.iter().filter(|z| !same_scope(z)).collect();
            wider.sort_by_key(|y| pieces_of(sf(&y.f, "when")).len());
            for y in wider {
                if !set_by_theme.iter().any(|z| same_scope(z) && z.f.get("mode") == y.f.get("mode")) {
                    let mut ny = y.with("when", s.get("when"));
                    ny = ny.with("state", Some(state));
                    self.put_comp(&ny, target, &y.thing(), &y.value());
                }
            }
            if set_by_theme.iter().any(|y| !truthy(&y.f, "mode")) {
                continue;
            }
            let own_modes: Vec<Option<String>> = uniq(set_by_theme.iter().map(|y| or_empty(&y.f, "mode"))).into_iter().map(|m| if m.is_empty() { None } else { Some(m) }).collect();
            let ss = s.with("state", Some(state));
            if own_modes.is_empty() {
                self.block(&ss, target).insert("backgroundImage".into(), s_("revert-layer".into()));
            } else {
                for m in ["light", "dark"] {
                    if !own_modes.contains(&Some(m.to_string())) {
                        self.mode_block(&ss, target, m).insert("backgroundImage".into(), s_("revert-layer".into()));
                    }
                }
            }
        }
    }

    /// `withFocusOutline(s, target)`.
    fn with_focus_outline(&mut self, s: &Sx, target: &str) {
        let at = super::super::parts::rec_field(self.ctx, target, "at").and_then(|a| a.as_object()).cloned().unwrap_or_default();
        let state = focus_state_of(self.ctx, target).unwrap_or("focus-visible").to_string();
        let own_focus: Vec<Sx> = self.settings.clone().into_iter().filter(|y| sf(&y.f, "source") == Some("property") && kebab(&y.thing()).starts_with("outline") && or_empty(&y.f, "state").starts_with("focus") && self.parts(y).iter().any(|p| p == target)).collect();
        let put_focus = |me: &mut Self, p: &str, variant: &str, when: Option<&str>, x: &str| {
            let held: Vec<&str> = when.unwrap_or("").split('+').collect();
            let own: Vec<&Sx> = own_focus
                .iter()
                .filter(|y| {
                    let yt = kebab(&y.thing());
                    (yt == "outline" || yt == p) && (!has(&y.f, "when") || (!variant.is_empty() && sf(&y.f, "when") == Some(format!("variant:{variant}").as_str())) || js_str(y.f.get("when")).split('+').all(|pc| held.contains(&pc)))
                })
                .collect();
            if own.iter().any(|y| !truthy(&y.f, "mode")) {
                return;
            }
            let modes: Vec<String> = own.iter().map(|y| or_empty(&y.f, "mode")).collect();
            let sx = s.with("state", Some(&state)).with("when", when);
            if modes.is_empty() {
                me.block(&sx, target).insert(camel(p), s_(x.to_string()));
                return;
            }
            for m in ["light", "dark"] {
                if !modes.iter().any(|x| x == m) {
                    me.mode_block(&sx, target, m).insert(camel(p), s_(x.to_string()));
                }
            }
        };
        let focus_values = |p: &str| -> IndexMap<String, String> {
            let mut out = IndexMap::new();
            for (k, val) in entries(at.get(p)) {
                let mut it = k.split(' ');
                let attrs = it.next().unwrap_or("");
                let rest: Vec<&str> = it.collect();
                if !rest.join(" ").contains(":focus") {
                    continue;
                }
                let variant = attrs.split(',').map(|a| a.split('=').collect::<Vec<_>>()).find(|a| a[0] == "variant").and_then(|a| a.get(1).map(|x| x.to_string())).unwrap_or_default();
                out.entry(variant).or_insert_with(|| js_str(Some(&val)));
            }
            out
        };
        let variants: Vec<String> = uniq(at.values().flat_map(|m| keys(Some(m))).map(|k| k.split(' ').next().unwrap_or("").split(',').map(|a| a.split('=').collect::<Vec<_>>()).find(|a| a[0] == "variant").and_then(|a| a.get(1).map(|x| x.to_string())).unwrap_or_default()));
        let drawn = ["outline-style", "outline-width"].iter().any(|p| focus_values(p).values().any(|x| !jsr::test(r"^(none|0(px)?|hidden)$", "i", x)));
        if let Some(sw) = s.get("when").map(String::from) {
            let pieces = |w: Option<&str>| -> Vec<String> { w.unwrap_or("").split('+').filter(|x| !x.is_empty()).map(String::from).collect() };
            let held = pieces(Some(&sw));
            let same_scope = |y: &Sx| or_empty(&y.f, "when") == sw;
            let longhands = |y: &Sx| -> Vec<(String, String)> {
                let v = y.value();
                if kebab(&y.thing()) != "outline" {
                    return vec![(kebab(&y.thing()), v)];
                }
                let mut got: IndexMap<String, String> = IndexMap::new();
                let mut open = vec![];
                for w in split_top(&v, ' ').into_iter().filter(|x| !x.is_empty()) {
                    if jsr::test(r"^(?:none|hidden|dotted|dashed|solid|double|groove|ridge|inset|outset|auto)$", "i", &w) {
                        got.insert("outline-style".into(), w);
                    } else if jsr::test(r"^(?:thin|medium|thick|-?[\d.]+[a-z%]*|(?:calc|min|max|clamp)\(.*\))$", "i", &w) {
                        got.insert("outline-width".into(), w);
                    } else if jsr::test(r"^(?:var|env)\(", "i", &w) {
                        open.push(w);
                    } else {
                        got.insert("outline-color".into(), w);
                    }
                }
                let unsaid: Vec<&str> = ["outline-style", "outline-width", "outline-color"].into_iter().filter(|k| !got.contains_key(*k)).collect();
                if open.len() > 1 || (open.len() == 1 && unsaid.len() != 1) {
                    return vec![("outline".into(), v)];
                }
                if open.len() == 1 {
                    got.insert(unsaid[0].into(), open[0].clone());
                }
                got.into_iter().collect()
            };
            let mut wider: Vec<&Sx> = own_focus.iter().filter(|z| !same_scope(z) && pieces(sf(&z.f, "when")).iter().all(|p| held.contains(p))).collect();
            wider.sort_by_key(|a| pieces(sf(&a.f, "when")).len());
            for y in wider {
                for (long, v) in longhands(y) {
                    if !own_focus.iter().any(|z| same_scope(z) && (!has(&z.f, "mode") || z.f.get("mode") == y.f.get("mode")) && (kebab(&z.thing()) == "outline" || kebab(&z.thing()) == long)) {
                        let ny = y.with("thing", Some(&long)).with("when", Some(&sw)).with("state", Some(&state));
                        self.put_comp(&ny, target, &long, &v);
                    }
                }
            }
        }
        if !drawn {
            return;
        }
        for p in ["outline-style", "outline-width", "outline-color", "outline-offset"] {
            let vals = focus_values(p);
            if vals.is_empty() {
                continue;
            }
            let asked = s.get("when").unwrap_or("").split('+').find_map(|pc| jsr::group(r"^variant:(.+)$", "", pc, 1)).filter(|x| !x.is_empty());
            let mut counts: IndexMap<String, usize> = IndexMap::new();
            for x in vals.values() {
                *counts.entry(x.clone()).or_default() += 1;
            }
            let mut cs: Vec<(String, usize)> = counts.into_iter().collect();
            cs.sort_by(|a, b| b.1.cmp(&a.1));
            let common = cs[0].0.clone();
            if let Some(asked) = asked {
                if let Some(x) = vals.get(&asked).or(vals.get("")).cloned() {
                    let w = s.get("when").map(String::from);
                    put_focus(self, p, &asked, w.as_deref(), &x);
                }
                continue;
            }
            let every = vals.contains_key("") || variants.iter().all(|x| x.is_empty() || vals.contains_key(x));
            if every {
                put_focus(self, p, "", None, &common);
            }
            for (variant, x) in &vals {
                if !variant.is_empty() && (!every || *x != common) {
                    put_focus(self, p, variant, Some(&format!("variant:{variant}")), x);
                }
            }
        }
    }

    /// `withRingStates(s, target, v)`.
    fn with_ring_states(&mut self, s: &Sx, target_: &str, v: Option<&str>) {
        let none = v.map_or(false, |v| jsr::test(r"^\s*none\s*$", "i", v));
        let focus_only = v.is_none();
        let props = target(self.ctx, target_).map(|t| strs(t.get("props"))).unwrap_or_default();
        let at = at_of(self.ctx, target_, "box-shadow").cloned().unwrap_or_default();
        const ORDER: [&str; 5] = ["hover", "active", "focus", "focus-visible", "focus-within"];
        let keyed: Vec<Vec<(String, Option<String>)>> = at.keys().map(|k| k.split(' ').next().unwrap_or("").split(',').filter(|x| !x.is_empty()).map(|a| {
            let mut it = a.split('=');
            (it.next().unwrap_or("").to_string(), it.next().map(String::from))
        }).collect()).collect();
        let tells = |key: &str| {
            let vals: std::collections::HashSet<Option<String>> = keyed.iter().map(|l| l.iter().find(|(k, _)| k == key).and_then(|x| x.1.clone())).collect();
            vals.len() > 1
        };
        struct Set {
            pairs: Vec<String>,
            rest: Option<String>,
            states: IndexMap<String, String>,
        }
        let mut sets: IndexMap<String, Set> = IndexMap::new();
        let mut ringed: Vec<String> = vec![];
        for (k, value) in &at {
            let mut it = k.split(' ');
            let attrs = it.next().unwrap_or("");
            let cond = it.collect::<Vec<_>>().join(" ");
            let pairs: Vec<(String, String)> = attrs.split(',').filter(|x| !x.is_empty()).map(|a| {
                let mut it = a.split('=');
                (it.next().unwrap_or("").to_string(), it.next().unwrap_or("undefined").to_string())
            }).filter(|(k, _)| tells(k)).collect();
            if pairs.iter().any(|(k, _)| !props.contains(k)) {
                continue;
            }
            let mut names: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}:{v}")).collect();
            names.sort();
            let id = names.join("+");
            let set = sets.entry(id).or_insert(Set { pairs: names, rest: None, states: IndexMap::new() });
            if cond.is_empty() {
                set.rest = Some(js_str(Some(value)));
                continue;
            }
            let Some(state) = ORDER.iter().find(|x| jsr::test(&format!(r"^:{x}(?![\w-])"), "", &cond)) else { continue };
            set.states.insert(state.to_string(), js_str(Some(value)));
            if !jsr::test(r"^\s*none\s*$", "i", &js_str(Some(value))) && !ringed.iter().any(|r| r == state) {
                ringed.push(state.to_string());
            }
        }
        if ringed.is_empty() {
            return;
        }
        let ids: Vec<String> = sets.keys().cloned().collect();
        let parent_of = |id: &str| -> Option<String> {
            let set = &sets[id];
            let mut c: Vec<&String> = ids.iter().filter(|x| *x != id && sets[*x].pairs.len() < set.pairs.len() && sets[*x].pairs.iter().all(|p| set.pairs.contains(p))).collect();
            c.sort_by(|a, b| sets[*b].pairs.len().cmp(&sets[*a].pairs.len()));
            c.first().map(|x| x.to_string())
        };
        let core_of = |id: &str, state: &str| -> Option<String> {
            if let Some(o) = sets[id].states.get(state) {
                return Some(o.clone());
            }
            if parent_of(id).is_some() {
                sets[id].rest.clone()
            } else {
                None
            }
        };
        let asked: Vec<String> = s.get("when").unwrap_or("").split('+').filter(|x| !x.is_empty()).map(String::from).collect();
        let settings = self.settings.clone();
        let own_state = |me: &Self, state: &str, pairs: &[String]| settings.iter().any(|y| sf(&y.f, "source") == Some("property") && kebab(&y.thing()) == "box-shadow" && sf(&y.f, "state") == Some(state) && (!has(&y.f, "when") || js_str(y.f.get("when")).split('+').all(|p| pairs.iter().any(|x| x == p))) && me.parts(y).iter().any(|p| p == target_));
        for id in &ids {
            let pairs = sets[id].pairs.clone();
            if !asked.iter().all(|p| pairs.contains(p)) {
                continue;
            }
            let parent = parent_of(id);
            for state in ORDER.iter().filter(|x| ringed.iter().any(|r| r == *x)) {
                if focus_only && !state.starts_with("focus") {
                    continue;
                }
                if own_state(self, state, &pairs) {
                    continue;
                }
                let Some(core) = core_of(id, state) else { continue };
                let when = if pairs.is_empty() { None } else { Some(pairs.join("+")) };
                let sx = s.with("state", Some(state)).with("when", when.as_deref());
                if focus_only {
                    self.block(&sx, target_).insert("boxShadow".into(), s_(core));
                    continue;
                }
                let core_none = jsr::test(r"^\s*none\s*$", "i", &core);
                if none && core_none {
                    let above = parent.as_ref().and_then(|p| core_of(p, state));
                    if above.as_ref().map_or(true, |a| jsr::test(r"^\s*none\s*$", "i", a)) {
                        continue;
                    }
                    let pp = parent.as_ref().map(|p| sets[p].pairs.clone()).unwrap_or_default();
                    if !asked.iter().all(|p| pp.contains(p)) {
                        continue;
                    }
                }
                let v = v.unwrap();
                let val = if none { core } else if core_none { v.to_string() } else { format!("{core}, {v}") };
                self.block(&sx, target_).insert("boxShadow".into(), s_(val));
            }
        }
    }
}

fn s_(v: String) -> Value {
    Value::String(v)
}

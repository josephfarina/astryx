//! compileTheme's settings pass: the palette's tokens and lifted text, then
//! each dial, exact token and part property, in the order that lets an
//! exact setting win over a dial.

use super::super::colors::{alpha_of, composite_over, parse_color, ratio};
use super::super::fonts::{alone_fallbacks, font_key, font_of, installed_kind_fallbacks, open_font, preset, unquote_family};
use super::super::js::*;
use super::super::parts::{corner_parts, grows_with_content, not_growing_whens, own_of, rec_field};
use super::super::reads::*;
use super::super::sizes::*;
use super::pad::padding_sides;
use super::{Compile, Sx};
use crate::commands::experimental::theme_editor::css_color::split_top;
use crate::commands::experimental::theme_editor::err::R;
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::names::{camel, kebab};
use crate::json::{Map, Value};
use indexmap::IndexMap;

impl<'a> Compile<'a> {
    pub fn run(&mut self) -> R<()> {
        let cwd = self.ctx.project.cwd.clone();
        let pal = crate::commands::experimental::theme_editor::palette::palette_mapping(&cwd, &self.data.name, &self.data, self.base, &self.tokens)?;
        let keep = self.ctx.run.borrow().keep_stops.clone();
        let pal = if pal.is_null() { pal } else { crate::commands::experimental::theme_editor::palette::keep_shades(pal, keep.as_ref(), self.base)? };
        for (k, v) in entries(pal.get("tokens")) {
            let l = js_str(v.get("light").and_then(|x| x.get("color")));
            let d = js_str(v.get("dark").and_then(|x| x.get("color")));
            self.put_tok_pair(&k, &l, &d);
        }
        self.lift(&pal);
        self.settings_pass()?;
        Ok(())
    }

    fn lift(&mut self, pal: &Value) {
        let mut exact: [Option<String>; 2] = [None, None];
        for x in &self.settings {
            if sf(&x.f, "source") == Some("token") && x.thing() == "--color-text-secondary" && !truthy(&x.f, "on") && !truthy(&x.f, "when") && !truthy(&x.f, "state") {
                for (i, m) in ["light", "dark"].iter().enumerate() {
                    if !truthy(&x.f, "mode") || sf(&x.f, "mode") == Some(m) {
                        exact[i] = Some(x.value());
                    }
                }
            }
        }
        let pal_lift = pal.get("lift").filter(|l| !l.is_null() && l != &&Value::Bool(false));
        if pal_lift.is_none() && exact.iter().all(|e| e.is_none()) {
            return;
        }
        let parts = table("liftParts").as_array().cloned().unwrap_or_default();
        for row in parts {
            let target = js_str(row.get(0));
            let key = js_str(row.get(1));
            let ground = js_str(row.get(2));
            let mut lift: Option<[Option<String>; 2]> = pal_lift.and_then(|l| l.get(&ground)).filter(|g| !g.is_null()).map(|g| [g.get("light").and_then(|x| x.get("color")).map(|c| js_str(Some(c))), g.get("dark").and_then(|x| x.get("color")).map(|c| js_str(Some(c)))]);
            if lift.is_none() {
                let own = self.base.get("components").and_then(|c| c.get(&target)).and_then(|t| t.get(&key)).and_then(|b| b.get("--color-text-secondary")).cloned();
                let split = own.as_ref().and_then(|o| o.as_str()).and_then(|o| jsr::exec(r"^light-dark\((.*),\s*([^,]*)\)$", "", jsr::trim(o)));
                let base_at = |me: &Self, m: &str| -> Option<String> {
                    match (&split, &own) {
                        (Some(sp), _) => Some(jsr::trim(sp[if m == "light" { 1 } else { 2 }].as_deref().unwrap()).to_string()),
                        (None, Some(o)) if !o.is_null() => Some(js_str(Some(o))),
                        _ => me.base_tok(m, "--color-text-secondary"),
                    }
                };
                let drawn_as = |me: &Self, k: &str, m: &str| -> String {
                    let mut v = me.tok_half(k, m).or_else(|| me.base_tok(m, k)).unwrap_or_default();
                    for _ in 0..6 {
                        let Some(r) = jsr::group(r"^var\(\s*(--[\w-]+)\s*\)$", "", jsr::trim(&v), 1) else { break };
                        v = me.tok_half(&r, m).or_else(|| me.base_tok(m, &r)).unwrap_or_default();
                    }
                    v
                };
                let at = |me: &Self, i: usize, m: &str| -> Option<String> {
                    let Some(ex) = exact[i].clone() else { return base_at(me, m) };
                    let fill = drawn_as(me, &ground, m);
                    let under = parse_color(&drawn_as(me, "--color-background-surface", m));
                    let top = parse_color(&fill);
                    let text = parse_color(&ex);
                    let (Some(top), Some(under), Some(text)) = (top, under, text) else { return Some(ex) };
                    let seen = composite_over(&top, alpha_of(&fill), &under);
                    let fallback = base_at(me, m);
                    let back = parse_color(&fallback.clone().unwrap_or_else(|| "undefined".into()));
                    if ratio(&text, &seen) >= 4.5 || back.is_none() || ratio(back.as_ref().unwrap(), &seen) <= ratio(&text, &seen) {
                        Some(ex)
                    } else {
                        fallback
                    }
                };
                lift = Some([at(self, 0, "light"), at(self, 1, "dark")]);
            }
            let Some(lift) = lift else { continue };
            if !self.has_target(&target) {
                continue;
            }
            let mut value = lift;
            for x in self.settings.clone() {
                if sf(&x.f, "source") == Some("token") && x.thing() == "--color-text-secondary" && truthy(&x.f, "on") && !truthy(&x.f, "when") && !truthy(&x.f, "state") && self.parts(&x).contains(&target) {
                    for (i, m) in ["light", "dark"].iter().enumerate() {
                        if !truthy(&x.f, "mode") || sf(&x.f, "mode") == Some(m) {
                            value[i] = Some(x.value());
                        }
                    }
                }
            }
            let lv = super::super::finish::lift_value(value[0].as_deref(), value[1].as_deref(), None);
            self.at(&[target.clone(), key.clone()]).insert("--color-text-secondary".into(), Value::String(lv));
        }
    }

    /// `tok[k]?.[m]`.
    pub fn tok_half(&self, k: &str, m: &str) -> Option<String> {
        self.tok.get(k).and_then(|t| if m == "light" { t.light.clone() } else { t.dark.clone() })
    }

    fn heading_weight_tokens(&self) -> Vec<String> {
        self.tokens.keys().filter(|k| jsr::test(r"^--text-(heading|display)-\d-weight$", "", k)).cloned().collect()
    }

    /// `headingElements(prop, heading)`.
    pub fn heading_elements(&self, prop: &str, heading: &dyn Fn(&str) -> bool) -> Vec<String> {
        self.ctx
            .c
            .map
            .iter()
            .filter(|(t, r)| self.has_target(t) && strs(r.get("tags")).iter().any(|g| jsr::test(r"^h[1-6]$", "", g)) && !keys(r.get("own").and_then(|o| o.get(prop)).and_then(|p| p.get("tokens"))).iter().any(|k| heading(k)))
            .map(|(t, _)| t.clone())
            .collect()
    }

    fn settings_pass(&mut self) -> R<()> {
        let headings_axis = |me: &Self, axis: &str| me.settings.iter().any(|x| x.thing() == "headings" && sf(&x.f, "axis").unwrap_or("weight") == axis && !matches!(x.f.get("axis"), Some(v) if !v.is_null() && !v.is_string()));
        let hwt = self.heading_weight_tokens();
        let ordered: Vec<Sx> = self.settings.iter().filter(|x| sf(&x.f, "source") == Some("dial") && !truthy(&x.f, "on")).chain(self.settings.iter().filter(|x| sf(&x.f, "source") == Some("dial") && truthy(&x.f, "on"))).chain(self.settings.iter().filter(|x| sf(&x.f, "source") != Some("dial"))).cloned().collect();
        let regions_with_own_background: Vec<String> = uniq(self.settings.clone().iter().filter(|x| sf(&x.f, "source") == Some("property") && !truthy(&x.f, "mode") && jsr::test(r"^background(-color|-image)?$", "", &kebab(&x.thing()))).flat_map(|x| self.parts(x)));
        let mut fixed: Vec<Vec<String>> = vec![];
        let base_size = base_text_px(self.base);
        let rem = |v: Option<String>| v.filter(|v| jsr::test(r"^[\d.]+rem$", "", v)).map(|v| parse_float(&v));
        let (b0, b3) = (rem(self.base_tok("light", "--font-size-base")), rem(self.base_tok("light", "--font-size-2xl")));
        let base_ratio = match (b0, b3) {
            (Some(a), Some(b)) if a != 0.0 && b != 0.0 => round(crate::js::jsmath::pow(b / a, 1.0 / 3.0) * 100.0) / 100.0,
            _ => 1.2,
        };
        for s in ordered {
            let thing = s.thing();
            let value = s.value();
            let parts: Vec<String> = if group_roles().iter().any(|g| Some(g.as_str()) == s.get("on")) {
                self.parts(&s).into_iter().filter(|t| !self.settings.iter().any(|x| x.id != s.id && sf(&x.f, "on") == Some(t.as_str()) && kebab(&x.thing()) == kebab(&thing) && or_empty(&x.f, "when") == or_empty(&s.f, "when") && or_empty(&x.f, "state") == or_empty(&s.f, "state") && (!truthy(&x.f, "mode") || x.f.get("mode") == s.f.get("mode")))).collect()
            } else {
                self.parts(&s)
            };
            let src = sf(&s.f, "source").unwrap_or("").to_string();
            if src == "dial" {
                match thing.as_str() {
                    "corners" => self.corners(&s, &parts),
                    "font" => self.font(&s),
                    "surfaces" => self.surfaces(&s),
                    "buttons" => {
                        let nm = s.with("mode", None);
                        let looks: Vec<(&str, &str)> = match value.as_str() {
                            "outline" => vec![("backgroundColor", "transparent"), ("color", "var(--color-text-accent)"), ("borderStyle", "solid"), ("borderWidth", "1px"), ("borderColor", "var(--color-accent)")],
                            "soft" => vec![("backgroundColor", "var(--color-accent-muted)"), ("color", "var(--color-text-accent)")],
                            _ => vec![],
                        };
                        let primary = self.block(&nm.with("when", Some("variant:primary")), "button");
                        for (k, v) in looks {
                            primary.insert(k.into(), jstr(v));
                        }
                        if value == "caps" {
                            let b = self.block(&nm, "button");
                            for (k, v) in [("textTransform", "uppercase"), ("letterSpacing", "0.06em"), ("fontWeight", "700"), ("flexShrink", "0")] {
                                b.insert(k.into(), jstr(v));
                            }
                        }
                    }
                    "badges" => self.badges(&s),
                    "type" => {
                        let t = top("typeStyles").get(&value).cloned().unwrap_or(Value::Null);
                        let size = self.settings.iter().rev().find(|x| sf(&x.f, "source") == Some("dial") && x.thing() == "text-size" && !truthy(&x.f, "on")).map(|x| x.value());
                        let typo = obj(&mut self.theme, "typography");
                        let old_base = typo.get("scale").and_then(|sc| sc.get("base")).cloned();
                        let b = match size {
                            Some(sz) => num_v(text_px(&sz)),
                            None => old_base.filter(|v| !v.is_null()).unwrap_or(num_v(base_size)),
                        };
                        let mut scale = Map::new();
                        scale.insert("base".into(), b);
                        scale.insert("ratio".into(), t.get("ratio").cloned().unwrap_or(Value::Null));
                        typo.insert("scale".into(), Value::Object(scale));
                        if let Some(w) = t.get("weight").and_then(|w| w.as_str()).filter(|w| !w.is_empty()) {
                            if !headings_axis(self, "weight") {
                                for k in &hwt {
                                    self.put_tok(k, w, None);
                                }
                            }
                        }
                        if let Some(tr) = t.get("tracking").and_then(|w| w.as_str()).filter(|w| !w.is_empty()) {
                            if !headings_axis(self, "tracking") {
                                self.block(&s.with("mode", None), "heading").insert("letterSpacing".into(), jstr(tr));
                            }
                        }
                    }
                    "headings" => {
                        if sf(&s.f, "axis") == Some("tracking") {
                            let v = top("headingTracking").get(&value).cloned().unwrap_or(Value::Null);
                            self.block(&s.with("mode", None), "heading").insert("letterSpacing".into(), v);
                        } else {
                            let w = js_str(top("headingWeights").get(&value));
                            for k in &hwt {
                                self.put_tok(k, &w, None);
                            }
                            let hw = hwt.clone();
                            for t in self.heading_elements("font-weight", &|k| hw.iter().any(|x| x == k)) {
                                self.block(&s.with("mode", None), &t).insert("fontWeight".into(), jstr(&w));
                            }
                        }
                    }
                    "text-size" => {
                        let ty = self.settings.iter().rev().find(|x| sf(&x.f, "source") == Some("dial") && x.thing() == "type").map(|x| x.value());
                        let typo = obj(&mut self.theme, "typography");
                        let old_ratio = typo.get("scale").and_then(|sc| sc.get("ratio")).cloned();
                        let r = match ty {
                            Some(t) => top("typeStyles").get(&t).and_then(|x| x.get("ratio")).cloned().unwrap_or(Value::Null),
                            None => old_ratio.filter(|v| !v.is_null()).unwrap_or(num_v(base_ratio)),
                        };
                        let mut scale = Map::new();
                        scale.insert("base".into(), num_v(text_px(&value)));
                        scale.insert("ratio".into(), r);
                        typo.insert("scale".into(), Value::Object(scale));
                    }
                    "spacing" => self.spacing(&s, &parts),
                    _ => {}
                }
            } else if src == "token" {
                if !parts.is_empty() {
                    for t in &parts {
                        let held = if parts.len() == 1 && jsr::test(r"^--text-[a-z0-9-]*size$", "", &thing) && !super::super::own_source::base_component_reads(&self.ctx.project.cwd, self.data.like.as_deref(), t).contains(&thing) {
                            held_size_token_for(self.ctx, s.get("state"), t, &thing, &value, check_token_on_held(self.ctx, t, &thing))
                        } else {
                            None
                        };
                        let p = held.unwrap_or_else(|| thing.clone());
                        self.put_comp(&s, t, &p, &value);
                    }
                } else {
                    let m = sf(&s.f, "mode").map(String::from);
                    self.put_tok(&thing, &value, m.as_deref());
                }
            } else if src == "property" {
                self.property(&s, &parts, &regions_with_own_background, &mut fixed);
            }
        }
        self.emit_padding();
        for p in fixed {
            let r = self.at(&p);
            del(r, "backgroundAttachment");
            r.insert("backgroundAttachment".into(), jstr("fixed"));
        }
        self.order_blocks();
        Ok(())
    }

    fn corners(&mut self, s: &Sx, parts: &[String]) {
        let value = s.value();
        let px = if corner_px(&value) >= 1000.0 { 9999.0 } else { corner_px(&value) };
        let pill = px >= 9999.0;
        let rung = corners().iter().any(|(n, _)| *n == value);
        let derived = |me: &Self, token: &str| format!("{}px", num(radius_at(me.base, &value, token)));
        let nm = s.with("mode", None);
        if !parts.is_empty() {
            for t in parts.iter().flat_map(|p| corner_parts(self.ctx, p)).collect::<Vec<_>>() {
                if radio_circle(self.ctx, &t) {
                    continue;
                }
                let v = if rung || pill { derived(self, &radius_token_of(self.ctx, &t, s.get("when"))) } else { format!("{}px", num(px)) };
                let token = if self.base_writes_radius(&t, s.get("when")) { None } else { positional_corner_token(self.ctx, &t) };
                self.put_comp(&nm, &t, token.as_deref().unwrap_or("borderRadius"), &v);
            }
            return;
        }
        let keep = self.ctx.run.borrow().keep_radii.clone();
        for token in DIAL_RADII {
            let v = keep.as_ref().and_then(|k| k.get(token)).filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_else(|| derived(self, token));
            self.put_tok(token, &v, None);
        }
        let plain = corners_plain(&value).unwrap_or_default();
        if !self.settings.iter().any(|x| x.thing() == "--radius-full" && !truthy(&x.f, "on")) {
            for t in pill_shapes(self.ctx).0 {
                let square = jsr::test(r"^(?:square|0px)$", "", &plain);
                let ok = if t == "badge" { plain != "pill" && (square || !self.base_writes_radius(&t, None)) } else { square };
                if ok && self.has_target(&t) && !self.settings.iter().any(|x| sf(&x.f, "on") == Some(t.as_str()) && (x.thing() == "corners" || jsr::test("radius$", "", &x.thing()))) {
                    self.put_comp(&nm, &t, "borderRadius", "var(--radius-element)");
                }
            }
        }
        for (t, when, radius) in base_radii(self.base) {
            let token = radius_token_of(self.ctx, &t, when.as_deref());
            if self.has_target(&t) && DIAL_RADII.contains(&token.as_str()) && radius != format!("var({token})") {
                self.put_comp(&nm.with("when", when.as_deref()), &t, "borderRadius", &format!("var({token})"));
            }
        }
        let chat = chat_radius_value(self.base);
        self.put_tok("--radius-chat", &chat, None);
    }

    fn font(&mut self, s: &Sx) {
        let value = s.value();
        let mut f = font_of(&value);
        let known = preset(&value).is_some() || open_font(&value).is_some();
        if !value.contains(',') && !known {
            for token in ["--font-family-heading", "--font-family-body", "--font-family-code"] {
                let Some(stack) = self.base_tok("light", token).filter(|x| !x.is_empty()) else { continue };
                if !stack.contains(',') {
                    continue;
                }
                let own = font_of(&stack);
                if font_key(&own.family) != font_key(&f.family) {
                    continue;
                }
                f.fallbacks = jsr::trim(&stack[stack.find(',').unwrap() + 1..]).to_string();
                break;
            }
        }
        if !value.contains(',') && !known && f.fallbacks == alone_fallbacks(&unquote_family(&f.family)).join(", ") {
            if let Some(fb) = installed_kind_fallbacks(self.ctx, &f.family) {
                f.fallbacks = fb;
            }
        }
        let roles: Vec<String> = match s.get("on") {
            Some(on) => vec![on.to_string()],
            None => vec!["body".into(), "heading".into()],
        };
        let typo = obj(&mut self.theme, "typography");
        for r in roles {
            let fallbacks = if r == "code" && !value.contains(',') && !f.fallbacks.contains("monospace") { "ui-monospace, monospace".to_string() } else { f.fallbacks.clone() };
            let e = obj(typo, &r);
            e.insert("family".into(), jstr(&f.family));
            e.insert("fallbacks".into(), jstr(&fallbacks));
        }
    }

    fn surfaces(&mut self, s: &Sx) {
        let value = s.value();
        let nm = s.with("mode", None);
        let surface_variants_of = |me: &Self, t: &str| -> Option<(String, Vec<String>)> {
            let plain_re = r"^(?:transparent|inherit|none|var\(--color-background-(?:card|surface|body|popover|muted)\))$";
            let fills: Vec<(IndexMap<String, String>, bool)> = super::super::parts::at_of(me.ctx, t, "background-color")
                .map(|m| m.iter().filter(|(c, _)| !jsr::test(r"[\s:\[]", "", c) && *c != "always").map(|(c, v)| {
                    let props: IndexMap<String, String> = c.split(',').map(|kv| {
                        let mut it = kv.split('=');
                        (it.next().unwrap_or("").to_string(), it.next().unwrap_or("undefined").to_string())
                    }).collect();
                    (props, jsr::test(plain_re, "", jsr::trim(&js_str(Some(v)))))
                }).collect())
                .unwrap_or_default();
            if !fills.iter().any(|f| !f.1) {
                return None;
            }
            let axes = uniq(fills.iter().flat_map(|f| f.0.keys().cloned()));
            for axis in axes {
                let plain: Vec<Option<String>> = uniq_opt(fills.iter().filter(|f| f.1).map(|f| f.0.get(&axis).cloned()));
                let colored: Vec<Option<String>> = uniq_opt(fills.iter().filter(|f| !f.1).map(|f| f.0.get(&axis).cloned()));
                if colored.iter().all(|v| v.is_some() && !plain.contains(v)) && plain.iter().all(|v| v.is_some()) {
                    return Some((axis, plain.into_iter().flatten().collect()));
                }
            }
            None
        };
        for t in surface_parts().iter().filter(|x| self.has_target(x)).cloned().collect::<Vec<_>>() {
            let floating = floating_panels().contains(&t) && table("floatingSurfaces").get(&value).is_some();
            let look: Map<String, Value> = (if floating { table("floatingSurfaces").get(&value) } else { table("surfaces").get(&value) }).and_then(|l| l.as_object()).cloned().unwrap_or_default();
            let paints_none = super::super::parts::at_of(self.ctx, &t, "background-color").is_none() && super::super::parts::at_of(self.ctx, &t, "border-radius").is_none();
            let fill = if paints_none { super::super::parts::contains(self.ctx, &t).into_iter().find(|k| super::super::parts::at_of(self.ctx, k, "background-color").is_some() && super::super::parts::at_of(self.ctx, k, "border-radius").is_some()) } else { None };
            let Some(fill) = fill else {
                let keep = surface_variants_of(self, &t);
                let own_fills: Vec<Sx> = self.settings.clone().into_iter().filter(|o| !truthy(&o.f, "state") && !truthy(&o.f, "when") && jsr::test(r"^(?:background-color|background)$", "", &kebab(&o.thing())) && (sf(&o.f, "on") == Some(t.as_str()) || self.parts(o).contains(&t))).collect();
                let bg = look.get("backgroundColor").filter(|v| !v.is_null()).cloned();
                if !own_fills.is_empty() && bg.is_some() {
                    {
                        let b = self.block(&nm, &t);
                        for (k, v) in look.iter().filter(|(k, _)| *k != "backgroundColor") {
                            b.insert(k.clone(), v.clone());
                        }
                    }
                    let covered: Vec<String> = uniq(own_fills.iter().flat_map(|o| match tf(&o.f, "mode") {
                        Some(m) => vec![m.to_string()],
                        None => vec!["light".into(), "dark".into()],
                    }));
                    for mode in ["light", "dark"].iter().filter(|m| !covered.iter().any(|c| c == *m)) {
                        let whens: Vec<Option<String>> = match &keep {
                            Some((axis, plain)) => plain.iter().map(|v| Some(format!("{axis}:{v}"))).collect(),
                            None => vec![None],
                        };
                        for when in whens {
                            let sx = s.with("mode", Some(mode)).with("when", when.as_deref());
                            self.block(&sx, &t).insert("backgroundColor".into(), bg.clone().unwrap());
                        }
                    }
                    continue;
                }
                if let (Some((axis, plain)), Some(bgc)) = (&keep, &bg) {
                    {
                        let b = self.block(&nm, &t);
                        for (k, v) in look.iter().filter(|(k, _)| *k != "backgroundColor") {
                            b.insert(k.clone(), v.clone());
                        }
                    }
                    for v in plain {
                        self.block(&nm.with("when", Some(&format!("{axis}:{v}"))), &t).insert("backgroundColor".into(), bgc.clone());
                    }
                    continue;
                }
                let b = self.block(&nm, &t);
                for (k, v) in &look {
                    b.insert(k.clone(), v.clone());
                }
                continue;
            };
            let edge: Vec<(String, Value)> = look.iter().filter(|(k, _)| jsr::test("^(border|boxShadow)", "", k)).map(|(k, v)| (k.clone(), v.clone())).collect();
            let rest: Vec<(String, Value)> = look.iter().filter(|(k, _)| !jsr::test("^(border|boxShadow)", "", k)).map(|(k, v)| (k.clone(), v.clone())).collect();
            {
                let b = self.block(&nm, &fill);
                for (k, v) in edge {
                    b.insert(k, v);
                }
            }
            if !rest.is_empty() {
                let b = self.block(&nm, &t);
                for (k, v) in rest {
                    b.insert(k, v);
                }
            }
        }
    }

    fn badge_own_properties(&self, variant: &str, mode: &str) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for x in &self.settings {
            let f = &x.f;
            if sf(f, "source") == Some("property") && !truthy(f, "state") && (!truthy(f, "mode") || sf(f, "mode") == Some(mode)) && (!has(f, "when") || sf(f, "when") == Some(format!("variant:{variant}").as_str())) && truthy(f, "on") && self.parts(x).iter().any(|p| p == "badge") {
                let prop = kebab(&x.thing());
                if !out.contains(&prop) {
                    out.push(prop.clone());
                }
                for l in crate::commands::theme_build::css_data::longhands_of(&prop).iter() {
                    if !out.contains(l) {
                        out.push(l.clone());
                    }
                }
            }
        }
        out
    }

    fn badges(&mut self, s: &Sx) {
        let style = s.value();
        for (variant, look) in badge_looks(&style, Some(self.base)) {
            let at = s.with("mode", None).with("when", Some(&format!("variant:{variant}")));
            let mut both: Vec<(String, String)> = vec![];
            let mut one: [Vec<(String, String)>; 2] = [vec![], vec![]];
            let owned: [Vec<String>; 2] = [self.badge_own_properties(&variant, "light"), self.badge_own_properties(&variant, "dark")];
            for (prop, v) in &look {
                let all = crate::commands::theme_build::css_data::longhands_of(&kebab(prop));
                let full: Vec<String> = if all.is_empty() { vec![kebab(prop)] } else { all.iter().cloned().collect() };
                let left: Vec<Vec<String>> = owned.iter().map(|own| full.iter().filter(|l| !own.contains(l)).cloned().collect()).collect();
                if left.iter().all(|l| l.len() == full.len()) {
                    both.push((prop.clone(), v.clone()));
                } else {
                    for i in 0..2 {
                        if left[i].len() == full.len() {
                            one[i].push((prop.clone(), v.clone()));
                        } else {
                            for l in &left[i] {
                                one[i].push((camel(l), v.clone()));
                            }
                        }
                    }
                }
            }
            if !both.is_empty() {
                let b = self.block(&at, "badge");
                for (k, v) in both {
                    b.insert(k, jstr(&v));
                }
            }
            if style != "solid" {
                let tint = look.get("backgroundColor").cloned();
                let mut on_page = Map::new();
                on_page.insert("backgroundColor".into(), jstr("var(--color-background-body)"));
                if let Some(t) = tint.filter(|t| !t.is_empty() && t != "transparent") {
                    on_page.insert("backgroundImage".into(), jstr(&format!("linear-gradient({t}, {t})")));
                }
                let mut in_buttons: Vec<(String, Map<String, Value>)> = super::super::reads::BADGE_IN_BUTTON.iter().map(|(k, c)| (k.to_string(), c.iter().map(|(a, b)| (a.to_string(), jstr(b))).collect())).collect();
                in_buttons.push((super::super::reads::BADGE_IN_SECONDARY_BUTTON.to_string(), on_page));
                for (inside, colors) in in_buttons {
                    let left: Vec<Map<String, Value>> = owned.iter().map(|own| colors.iter().filter(|(p, _)| !own.contains(&kebab(p)) && !(p.as_ref() as &str == "backgroundImage" && own.iter().any(|o| o == "background-color"))).map(|(k, v)| (k.clone(), v.clone())).collect()).collect();
                    let same = json(&Value::Object(left[0].clone())) == json(&Value::Object(left[1].clone()));
                    if same && !left[0].is_empty() {
                        let b = self.block(&at, "badge");
                        let r = obj(b, &inside);
                        for (k, v) in &left[0] {
                            r.insert(k.clone(), v.clone());
                        }
                    } else if !same {
                        for (i, m) in ["light", "dark"].iter().enumerate() {
                            if !left[i].is_empty() {
                                let mb = self.mode_block(&at, "badge", m);
                                let r = obj(mb, &inside);
                                for (k, v) in &left[i] {
                                    r.insert(k.clone(), v.clone());
                                }
                            }
                        }
                    }
                }
            }
            for (i, m) in ["light", "dark"].iter().enumerate() {
                if !one[i].is_empty() {
                    let mb = self.mode_block(&at, "badge", m);
                    for (k, v) in &one[i] {
                        mb.insert(k.clone(), jstr(v));
                    }
                }
            }
        }
        let kept = badge_kept(&style, Some(self.base));
        if !kept.is_empty() {
            self.note(if style == "solid" {
                format!("badges solid: no strong color of their own reads on this base, so the {} badges keep their tint", kept.join(", "))
            } else {
                format!("badges outline: their own text color does not read on this base, so the {} badges draw the primary text inside a line of their color", kept.join(", "))
            });
        }
    }

    fn spacing(&mut self, s: &Sx, parts: &[String]) {
        let f = spacing().iter().find(|(n, _)| *n == s.value()).map(|x| x.1).unwrap_or(1.0);
        let mut dial_vars = Map::new();
        {
            let mut steps: Vec<(String, f64)> = vec![];
            for (k, core) in self.tokens.clone() {
                let v = self.base_tok("light", &k).unwrap_or_else(|| js_str(Some(&core)));
                if k.starts_with("--spacing-") && v.ends_with("rem") {
                    steps.push((k, parse_float(&v) * 16.0));
                }
            }
            let kt = self.kept_tokens(None);
            let mut kept_steps: IndexMap<String, f64> = IndexMap::new();
            for (k, v) in &kt {
                if k.starts_with("--spacing-") {
                    if let Some(n) = size_px(v, &Map::new()) {
                        kept_steps.insert(k.clone(), n);
                    }
                }
            }
            let mut no_room = vec![];
            for (k, n) in spacing_steps(&steps, f, &kept_steps, &mut no_room) {
                let nv = format!("{}rem", num(js_to_fixed3(n / 16.0)));
                dial_vars.insert(k.clone(), jstr(&if kept_steps.contains_key(&k) { kt.get(&k).cloned().unwrap_or_default() } else { nv.clone() }));
                if !kept_steps.contains_key(&k) {
                    if !parts.is_empty() {
                        if !self.kept_tokens(None).contains_key(&k) {
                            for t in parts {
                                self.block(s, t).insert(k.clone(), jstr(&nv));
                            }
                        }
                    } else {
                        self.put_tok(&k, &nv, None);
                    }
                }
            }
            for k in no_room {
                self.size_notes.push(format!("{k} has no room between the exact spacing steps kept around it, so it takes the value of the one below it"));
            }
        }
        let sizes: Vec<(String, String)> = self.tokens.iter().filter(|(k, _)| k.starts_with("--size-element-")).map(|(k, v)| (k.clone(), self.base_tok("light", k).unwrap_or_else(|| js_str(Some(v))))).collect();
        let size_parts: Vec<Option<String>> = if !parts.is_empty() {
            parts.iter().map(|p| Some(p.clone())).collect()
        } else {
            let mut v: Vec<Option<String>> = vec![None];
            for t in uniq(self.settings.clone().iter().filter(|x| sf(&x.f, "source") == Some("token") && x.thing().starts_with("--size-element-") && truthy(&x.f, "on") && !truthy(&x.f, "when") && !truthy(&x.f, "state")).flat_map(|x| self.parts(x))) {
                v.push(Some(t));
            }
            v
        };
        for t in size_parts {
            let mut kept: IndexMap<String, f64> = IndexMap::new();
            for (k, v) in self.kept_sizes(t.as_deref()) {
                if let Some(n) = size_px(&v, &dial_vars) {
                    kept.insert(k, n);
                }
            }
            let mut no_room = vec![];
            for (k, nv) in control_sizes(&sizes, f, &kept, &mut no_room) {
                match &t {
                    Some(t) => {
                        self.block(s, t).insert(k, Value::String(nv));
                    }
                    None => self.put_tok(&k, &nv, None),
                }
            }
            for k in no_room {
                self.size_notes.push(format!("{k}{} has no room between the exact sizes kept around it, so it takes the size of the one below it", t.as_ref().map(|t| format!(" on {t}")).unwrap_or_default()));
            }
        }
        let mut scopes: IndexMap<String, (String, String)> = IndexMap::new();
        for x in self.settings.clone() {
            if sf(&x.f, "source") == Some("token") && x.thing().starts_with("--size-element-") && truthy(&x.f, "on") && truthy(&x.f, "when") && !truthy(&x.f, "state") {
                for t in self.parts(&x) {
                    if parts.is_empty() || parts.contains(&t) {
                        let w = js_str(x.f.get("when"));
                        scopes.insert(format!("{t} {w}"), (t, w));
                    }
                }
            }
        }
        for (t, when) in scopes.into_values() {
            let mut kept: IndexMap<String, f64> = IndexMap::new();
            for (k, v) in self.kept_sizes(Some(&t)) {
                if let Some(n) = size_px(&v, &dial_vars) {
                    kept.insert(k, n);
                }
            }
            for x in self.settings.clone() {
                if sf(&x.f, "source") == Some("token") && x.thing().starts_with("--size-element-") && sf(&x.f, "when") == Some(when.as_str()) && !truthy(&x.f, "state") && self.parts(&x).contains(&t) {
                    if let Some(n) = size_px(&x.value(), &dial_vars) {
                        kept.insert(x.thing(), n);
                    }
                }
            }
            let mut no_room = vec![];
            for (k, nv) in control_sizes(&sizes, f, &kept, &mut no_room) {
                self.block(&s.with("when", Some(&when)), &t).insert(k, Value::String(nv));
            }
            for k in no_room {
                self.size_notes.push(format!("{k} on {t} when {when} has no room between the exact sizes kept around it, so it takes the size of the one below it"));
            }
        }
    }

    fn property(&mut self, s: &Sx, parts: &[String], regions_with_own_background: &[String], fixed: &mut Vec<Vec<String>>) {
        let thing = s.thing();
        let kt = kebab(&thing);
        let value = s.value();
        let mut page_parts: Vec<String> = vec![];
        if parts.iter().any(|p| p == "app-shell") && jsr::test(r"^background(-color|-image)?$", "", &kt) && s.get("when").is_none() && s.get("state").is_none() {
            for region in ["app-shell-header", "app-shell-sidenav"] {
                if self.has_target(region) && !regions_with_own_background.iter().any(|r| r == region) {
                    page_parts.push(region.into());
                }
            }
            let panel_own = self.settings.clone().iter().any(|x| sf(&x.f, "source") == Some("property") && jsr::test(r"^background(-color|-image)?$", "", &kebab(&x.thing())) && !truthy(&x.f, "when") && !truthy(&x.f, "state") && (!truthy(&x.f, "mode") || x.f.get("mode") == s.f.get("mode")) && self.parts(x).iter().any(|p| p == "layout-content"));
            if self.has_target("layout-content") && !panel_own {
                let mode = s.get("mode").map(String::from);
                let lc = self.at(&["layout-content".into(), "base".into()]);
                let scope = match &mode {
                    Some(m) => obj(lc, &format!("@{m}")),
                    None => lc,
                };
                let main = obj(scope, r#":where(.astryx-app-shell [role="main"])"#);
                if !["background", "backgroundColor", "backgroundImage"].iter().any(|k| main.contains_key(*k)) {
                    main.insert("backgroundColor".into(), s_("transparent"));
                }
            }
            if value.contains("gradient(") {
                for t in std::iter::once("app-shell".to_string()).chain(page_parts.iter().cloned()) {
                    let p = match s.get("mode") {
                        Some(m) => {
                            let ss = s.with("state", None);
                            let p = self.mode_block_path(&ss, &t, m);
                            self.at(&p);
                            p
                        }
                        None => {
                            let p = self.block_path(&s.with("mode", None), &t);
                            self.at(&p);
                            p
                        }
                    };
                    fixed.push(p);
                }
            }
            self.note("the page background on app-shell also paints the shell's header and side nav (they stay opaque when content scrolls under them) and makes the main content area see-through; what is drawn inside keeps its colors, and in the default elevated layout the content panel keeps its own surface".into());
        }
        let reads_itself = |tok: &str| jsr::test(&format!(r"var\(\s*{tok}\s*[,)]"), "", &value);
        for t in parts.iter().chain(page_parts.iter()).cloned().collect::<Vec<_>>() {
            let prop_tokens = if kt == "color" { color_prop_tokens(self.ctx, &t, s.get("when")) } else { vec![] };
            if !prop_tokens.is_empty() {
                let named = jsr::group(r"^color:([\w-]+)$", "", s.get("when").unwrap_or(""), 1);
                let scope = if named.is_some() { s.with("when", None) } else { s.clone() };
                for tok in prop_tokens {
                    if !reads_itself(&tok) {
                        self.put_comp(&scope, &t, &tok, &value);
                    }
                }
                continue;
            }
            if kt == "color" && rec_field(self.ctx, &t, "media").map_or(false, |m| !m.is_null() && m != &Value::Bool(false)) && !own_of(self.ctx, &t).map_or(false, |o| truthy(o, "color")) {
                for tok in ["--color-on-dark", "--color-on-light"] {
                    if !reads_itself(tok) {
                        self.put_comp(s, &t, tok, &value);
                    }
                }
            }
            if s.get("state").is_none() && ["font-size", "font-weight", "line-height", "letter-spacing"].contains(&kt.as_str()) {
                let toks = inner_prop_tokens(self.ctx, &t, &kt);
                let lines = column_line_tokens(self.ctx, &t, &kt);
                if toks.len() == 1 {
                    self.put_comp(s, &t, &toks[0], &value);
                } else if !lines.is_empty() && lines.join(",") == toks.join(",") {
                    for tok in lines {
                        self.put_comp(s, &t, &tok, &value);
                    }
                } else if kt == "font-size" && parts.len() == 1 {
                    if let Some(main) = main_text_size_token(self.ctx, &t, &self.tokens) {
                        if !names_token(&value, &main) {
                            self.put_comp(s, &t, &main, &value);
                            continue;
                        }
                    }
                }
            }
            if kt == "color" {
                for tok in color_tokens_reached(self.ctx, &t) {
                    if !reads_itself(&tok) {
                        self.put_comp(s, &t, &tok, &value);
                    }
                }
            }
            if jsr::test("^padding(-|$)", "", &kt) && grows_with_content(self.ctx, &t, s.get("when")) {
                let sides = padding_sides(&kt, &value);
                for (x, v) in &sides {
                    if jsr::test(r"^(left|right|inline-(start|end))$", "", x) {
                        self.put_comp(s, &t, &camel(&format!("padding-{x}")), v);
                    }
                }
                for when in not_growing_whens(self.ctx, &t, s.get("when")) {
                    for (x, v) in &sides {
                        if !jsr::test(r"^(left|right|inline-(start|end))$", "", x) {
                            self.put_comp(&s.with("when", Some(&when)), &t, &camel(&format!("padding-{x}")), v);
                        }
                    }
                }
                continue;
            }
            if self.pad_vars(&t).is_some() && jsr::test("^padding(-|$)", "", &kt) {
                self.queue_padding(s, &t);
                continue;
            }
            if jsr::test("^padding(-|$)", "", &kt) && s.get("mode").is_none() && self.pad_vars(&t).is_none() {
                let own = self.own_box(&t, s.get("when"), s.get("state"));
                if !own.ltr.is_empty() || !own.rtl.is_empty() {
                    for (x, v) in padding_sides(&kt, &value) {
                        let prop = camel(&format!("padding-{x}"));
                        let in_l = own.ltr.contains(&super::pad::box_side(&x, "ltr"));
                        let in_r = own.rtl.contains(&super::pad::box_side(&x, "rtl"));
                        if in_l && in_r {
                            continue;
                        }
                        if !in_l && !in_r {
                            self.put_comp(s, &t, &prop, &v);
                            continue;
                        }
                        let mut r = Map::new();
                        r.insert(prop, s_(&v));
                        self.merge_dir(s, &t, if in_l { ":dir(rtl)" } else { ":dir(ltr)" }, &r);
                    }
                    continue;
                }
            }
            let corner_token = if kt == "border-radius" && s.get("mode").is_none() && split_top(jsr::trim(&value), ' ').len() == 1 && !value.contains('/') {
                if self.base_writes_radius(&t, s.get("when")) {
                    None
                } else {
                    positional_corner_token(self.ctx, &t)
                }
            } else {
                None
            };
            let sides: Option<Vec<(String, Value)>> = match corner_token {
                Some(ct) => Some(vec![(ct, s_(&value))]),
                None => self
                    .wrapped_padding(&t, s)
                    .or_else(|| self.container_sides(&t, s).map(|m| m.into_iter().map(|(k, v)| (k, s_(&v))).collect()))
                    .or_else(|| self.corner_radii(&t, s).map(|m| m.into_iter().map(|(k, v)| (k, s_(&v))).collect()))
                    .or_else(|| self.box_sides(&t, s)),
            };
            match &sides {
                Some(sd) => {
                    for (k, v) in sd {
                        if k.starts_with(':') && v.is_object() {
                            self.merge_dir(s, &t, k, v.as_object().unwrap());
                        } else {
                            self.put_comp(s, &t, k, &js_str(Some(v)));
                        }
                    }
                }
                None => self.put_comp(s, &t, &camel(&thing), &value),
            }
            {
                let covers: Option<&[&str]> = match kt.as_str() {
                    "padding" | "padding-inline" => Some(&["paddingLeft", "paddingRight"]),
                    "padding-inline-start" => Some(&["paddingLeft"]),
                    "padding-inline-end" => Some(&["paddingRight"]),
                    "padding-left" | "padding-right" => Some(&[]),
                    _ => None,
                };
                if let Some(plain) = covers {
                    let per_direction = sides.as_ref().map_or(false, |sd| sd.iter().any(|(x, _)| x.starts_with(':')));
                    self.block(s, &t);
                    if !per_direction {
                        let b = self.block(s, &t);
                        for k in plain {
                            if b.get(*k).map_or(false, |v| !v.is_null()) && !sides.as_ref().map_or(false, |sd| sd.iter().any(|(x, _)| x == k)) {
                                del(b, k);
                            }
                        }
                    }
                    let dir_sides: Vec<&str> = match kt.as_str() {
                        "padding" | "padding-inline" => vec!["paddingLeft", "paddingRight"],
                        "padding-left" => vec!["paddingLeft"],
                        "padding-right" => vec!["paddingRight"],
                        _ => vec![],
                    };
                    if !dir_sides.is_empty() && !per_direction {
                        for d in [":dir(ltr)", ":dir(rtl)"] {
                            let (path, key) = self.dir_block(s, &t, d);
                            let db = self.at(&path);
                            let Some(Value::Object(rule)) = db.get_mut(&key) else { continue };
                            for x in &dir_sides {
                                rule.shift_remove(*x);
                            }
                            if rule.is_empty() {
                                del(db, &key);
                            }
                        }
                    }
                }
            }
            if let Some(sd) = &sides {
                if sd.iter().any(|(k, _)| k == "borderTopLeftRadius") {
                    let b = self.block(s, &t);
                    for (k, _) in sd {
                        del(b, k);
                    }
                    for (k, v) in sd {
                        b.insert(k.clone(), v.clone());
                    }
                }
            }
        }
    }
}

fn s_(v: &str) -> Value {
    Value::String(v.to_string())
}

fn num_v(n: f64) -> Value {
    crate::json::num(n)
}

/// `Number(x.toFixed(3))`.
fn js_to_fixed3(x: f64) -> f64 {
    number(&crate::commands::theme_build::fmt::to_fixed(x, 3))
}

fn uniq_opt(it: impl Iterator<Item = Option<String>>) -> Vec<Option<String>> {
    let mut out: Vec<Option<String>> = vec![];
    for x in it {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

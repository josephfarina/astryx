//! Port of `_compiler.mjs` (`makeCompiler`): the type of every token, from
//! Core's own token groups, and what each part reads, from the part data.

use super::cache::ThemeProject;
use super::jsr;
use crate::json::Value;
use indexmap::IndexMap;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// `isColorToken(name)`.
pub fn is_color_token(name: &str) -> bool {
    jsr::test(r"^--color-|^--syntax-|^--focus-outline-color$", "", name)
}

/// One token a part reads (`Read`).
#[derive(Debug, Clone)]
pub struct Read {
    pub token: String,
    pub props: Vec<String>,
    pub when: Vec<String>,
}

/// One place a token feeds a part.
#[derive(Debug, Clone)]
pub struct Feed {
    pub part: String,
    pub prop: String,
    pub when: String,
}

/// The compiler over one project's part data.
pub struct Compiler {
    pub map: crate::json::Map<String, Value>,
    pub pairs: Vec<Value>,
    types: IndexMap<String, String>,
    group_of_prop: HashMap<String, String>,
    paints: RefCell<HashMap<String, bool>>,
    reads: RefCell<HashMap<String, Vec<Read>>>,
    readers: RefCell<HashMap<String, Vec<String>>>,
    targets: Vec<Value>,
}

/// One export of Core's theme module, as data.
pub fn core_export(project: &ThemeProject, name: &str) -> Value {
    crate::js::live::with_live(|s| {
        let Ok(ns) = s.import(&project.theme_file, &crate::js::ImportOptions::default()) else { return Value::Null };
        let v = s.get(&ns, name);
        if v.is_null_or_undefined() {
            return Value::Null;
        }
        s.to_value(&v).unwrap_or(Value::Null)
    })
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

impl Compiler {
    /// `makeCompiler(project, parts)`.
    pub fn new(project: &ThemeProject, parts: &Value) -> Compiler {
        let mut types: IndexMap<String, String> = IndexMap::new();
        let group_vars = |obj: &Value| -> Vec<String> {
            obj.as_object()
                .map(|m| m.values().filter_map(|v| jsr::group(r"var\((--[a-zA-Z0-9-]+)", "", &js_string(v), 1)).collect())
                .unwrap_or_default()
        };
        for (group, ty) in [
            ("colorVars", "color"),
            ("shadowVars", "shadow"),
            ("radiusVars", "size"),
            ("spacingVars", "size"),
            ("sizeVars", "size"),
            ("textSizeVars", "size"),
            ("borderVars", "size"),
            ("fontWeightVars", "number"),
            ("durationVars", "time"),
            ("easeVars", "easing"),
        ] {
            for k in group_vars(&core_export(project, group)) {
                types.entry(k).or_insert_with(|| ty.to_string());
            }
        }
        for k in super::parts::token_defaults(project).keys() {
            if types.contains_key(k) {
                continue;
            }
            let ty = if is_color_token(k) {
                "color"
            } else if jsr::test("^--font-family", "", k) {
                "font"
            } else if jsr::test(r"^--font-weight|^--text-.*-weight$", "", k) {
                "number"
            } else if jsr::test("^--shadow", "", k) {
                "shadow"
            } else if jsr::test(r"^--(radius|spacing|size|text-.*-size|border-width|focus-outline-(width|offset))", "", k) {
                "size"
            } else if jsr::test("leading|line-height", "", k) {
                "number"
            } else {
                "other"
            };
            types.insert(k.clone(), ty.to_string());
        }
        Compiler::from_types(types, project, parts)
    }

    /// The compiler over part data, with the type of every token given.
    pub fn from_types(types: IndexMap<String, String>, project: &ThemeProject, parts: &Value) -> Compiler {
        // The aspect group of each property: the first group that lists it.
        let mut group_of_prop = HashMap::new();
        for (g, ps) in super::tables::groups().iter().rev() {
            for p in ps.iter().rev() {
                group_of_prop.insert(p.clone(), g.clone());
            }
        }
        Compiler {
            map: parts.get("map").and_then(|m| m.as_object()).cloned().unwrap_or_default(),
            pairs: parts.get("pairs").and_then(|p| p.as_array()).cloned().unwrap_or_default(),
            types,
            group_of_prop,
            paints: Default::default(),
            reads: Default::default(),
            readers: Default::default(),
            targets: project.targets.borrow().clone(),
        }
    }

    /// `typeOf(tok)`.
    pub fn type_of(&self, tok: &str) -> &str {
        self.types.get(tok).map(|s| s.as_str()).unwrap_or("other")
    }

    /// `isToken(tok)`: whether Core defines the token.
    pub fn is_token(&self, tok: &str) -> bool {
        self.types.contains_key(tok)
    }

    /// `groupOfProp(p)`.
    pub fn group_of_prop(&self, p: &str) -> Option<&str> {
        self.group_of_prop.get(p).map(|s| s.as_str())
    }

    /// `groupOfToken(t)`.
    pub fn group_of_token(t: &str) -> Option<&'static str> {
        if jsr::test("^--color-(text|on|icon)-", "", t) || t == "--color-on-accent" {
            return Some("text");
        }
        if t.starts_with("--color-border") {
            return Some("border");
        }
        if t == "--color-shadow" || t.starts_with("--shadow-") {
            return Some("shadow");
        }
        if t.starts_with("--color-") {
            return Some("background");
        }
        if t.starts_with("--radius-") {
            return Some("corners");
        }
        if t.starts_with("--spacing-") {
            return Some("spacing");
        }
        if jsr::test("^--(font|text)-", "", t) {
            return Some("font");
        }
        if t.starts_with("--size-") {
            return Some("size");
        }
        if t.starts_with("--border-width") {
            return Some("border");
        }
        None
    }

    fn target(&self, key: &str) -> Option<&Value> {
        self.targets.iter().find(|t| t["key"].as_str() == Some(key))
    }

    /// `paintsBy(target, prop)`: whether a visual prop changes a color the
    /// part paints.
    fn paints_by(&self, target: &str, prop: &str) -> bool {
        let id = format!("{target}|{prop}");
        if let Some(k) = self.paints.borrow().get(&id) {
            return *k;
        }
        let mut found = false;
        if let Some(at) = self.map.get(target).and_then(|m| m.get("at")).and_then(|a| a.as_object()) {
            'outer: for (p, rules) in at {
                if !jsr::test(r"(^|-)color$|^background(-color)?$|^fill$|^stroke$", "", p) {
                    continue;
                }
                let mut by_rest: IndexMap<String, HashSet<String>> = IndexMap::new();
                for (key, value) in rules.as_object().into_iter().flatten() {
                    let mut sp = key.split(' ');
                    let attrs = sp.next().unwrap_or("");
                    let css: Vec<&str> = sp.collect();
                    let list: Vec<&str> = if attrs.contains('=') { attrs.split(',').collect() } else { vec![] };
                    let pre = format!("{prop}=");
                    if !list.iter().any(|kv| kv.starts_with(&pre)) {
                        continue;
                    }
                    let mut rest: Vec<&str> = list.iter().filter(|kv| !kv.starts_with(&pre)).copied().collect();
                    rest.extend(css);
                    by_rest.entry(rest.join(" ")).or_default().insert(js_string(value));
                }
                if by_rest.values().any(|v| v.len() > 1) {
                    found = true;
                    break 'outer;
                }
            }
        }
        self.paints.borrow_mut().insert(id, found);
        found
    }

    /// `shortCond(target, cond)`: a condition, kept to what a person can act on.
    pub fn short_cond(&self, target: &str, cond: &str) -> String {
        if cond == "always" {
            return String::new();
        }
        let attrs = self.map.get(target).and_then(|m| m.get("attrs")).and_then(|a| a.as_object());
        let mut sp = cond.split(' ');
        let attr_part = sp.next().unwrap_or("");
        let css: Vec<&str> = sp.collect();
        let t = self.target(target);
        let props = t.map(|t| strs(&t["props"])).unwrap_or_default();
        let states = t.map(|t| strs(&t["states"])).unwrap_or_default();
        let has_attrs = attr_part.contains('=');
        let kept: Vec<String> = if has_attrs { attr_part.split(',').map(String::from).collect::<Vec<_>>() } else { vec![] }
            .into_iter()
            .filter(|kv| {
                let k = kv.split('=').next().unwrap_or("");
                if t.is_none() || !props.iter().any(|p| p == k) || states.iter().any(|s| s == k) {
                    return true;
                }
                attrs.and_then(|a| a.get(k)).and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0) > 1 && self.paints_by(target, k)
            })
            .collect();
        let css_words: Vec<&str> = if has_attrs { css } else { std::iter::once(attr_part).chain(css).collect() };
        let css_part = jsr::replace(r#"\[data-astryx-press="[a-z]+"\]"#, "g", &css_words.join(" "), ":active");
        let css_part = jsr::trim(&css_part).to_string();
        kept.into_iter().chain(std::iter::once(css_part)).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ")
    }

    pub(crate) fn own(&self, target: &str) -> Option<&crate::json::Map<String, Value>> {
        self.map.get(target).and_then(|m| m.get("own")).and_then(|o| o.as_object())
    }

    /// `partReads(target, group)`: the tokens a part reads for one aspect
    /// (or every aspect); unconditional reads first.
    pub fn part_reads(&self, target: &str, group: Option<&str>) -> Vec<Read> {
        let key = format!("{target}\0{}", group.unwrap_or(""));
        if let Some(r) = self.reads.borrow().get(&key) {
            return r.clone();
        }
        let mut out: IndexMap<String, (IndexMap<String, ()>, IndexMap<String, ()>)> = IndexMap::new();
        for (prop, v) in self.own(target).into_iter().flatten() {
            if let Some(g) = group {
                if self.group_of_prop(prop) != Some(g) {
                    continue;
                }
            }
            for (tok, conds) in v.get("tokens").and_then(|t| t.as_object()).into_iter().flatten() {
                let e = out.entry(tok.clone()).or_default();
                e.0.insert(prop.clone(), ());
                for c in strs(conds) {
                    e.1.insert(self.short_cond(target, &c), ());
                }
            }
        }
        let mut reads: Vec<Read> = out.into_iter().map(|(token, (p, w))| Read { token, props: p.into_keys().collect(), when: w.into_keys().collect() }).collect();
        // A stable sort, as Array.prototype.sort is.
        reads.sort_by_key(|r| if r.when.iter().any(|w| w.is_empty()) { 0 } else { 1 });
        self.reads.borrow_mut().insert(key, reads.clone());
        reads
    }

    /// `allReads(target)`: every token the part or anything inside it reads.
    pub fn all_reads(&self, target: &str) -> IndexMap<String, ()> {
        let mut s = IndexMap::new();
        let mut add = |t: &str| {
            for v in self.own(t).into_iter().flatten().map(|(_, v)| v) {
                for k in v.get("tokens").and_then(|t| t.as_object()).into_iter().flatten().map(|(k, _)| k) {
                    s.insert(k.clone(), ());
                }
            }
            for k in self.map.get(t).and_then(|m| m.get("inside")).and_then(|i| i.as_object()).into_iter().flatten().map(|(k, _)| k) {
                s.insert(k.clone(), ());
            }
        };
        add(target);
        for c in self.map.get(target).map(|m| strs(&m["contains"])).unwrap_or_default() {
            add(&c);
        }
        s
    }

    /// `anyReader(tok)`: the parts that read a token anywhere.
    pub fn any_reader(&self, tok: &str) -> Vec<String> {
        if let Some(r) = self.readers.borrow().get(tok) {
            return r.clone();
        }
        let r: Vec<String> = self
            .map
            .iter()
            .filter(|(_, m)| {
                m.get("own").and_then(|o| o.as_object()).map(|o| o.values().any(|v| v.get("tokens").and_then(|t| t.as_object()).map(|t| t.contains_key(tok)).unwrap_or(false))).unwrap_or(false)
                    || m.get("inside").and_then(|i| i.as_object()).map(|i| i.contains_key(tok)).unwrap_or(false)
            })
            .map(|(k, _)| k.clone())
            .collect();
        self.readers.borrow_mut().insert(tok.to_string(), r.clone());
        r
    }

    /// `feeds(target, token)`: each property of the part (or of a part
    /// inside it) that reads the token, with its condition.
    pub fn feeds(&self, target: &str, token: &str) -> Vec<Feed> {
        let mut out = vec![];
        let contains = self.map.get(target).map(|m| strs(&m["contains"])).unwrap_or_default();
        for t in std::iter::once(target.to_string()).chain(contains) {
            for (prop, v) in self.own(&t).into_iter().flatten() {
                for c in v.get("tokens").and_then(|x| x.get(token)).map(strs).unwrap_or_default() {
                    out.push(Feed { part: t.clone(), prop: prop.clone(), when: self.short_cond(&t, &c) });
                }
            }
            for prop in self.map.get(&t).and_then(|m| m.get("inside")).and_then(|i| i.get(token)).map(strs).unwrap_or_default() {
                out.push(Feed { part: t.clone(), prop, when: String::new() });
            }
        }
        out
    }
}

/// `String(v)` of a part-data value.
fn js_string(v: &Value) -> String {
    super::jsv::string(Some(v))
}

impl Compiler {
    /// `variantValues(target)`: each visual prop of a part and its values,
    /// from the component doc, else the values seen in the catalog.
    pub fn variant_values(&self, project: &ThemeProject, target: &str) -> IndexMap<String, Vec<String>> {
        let tg = project.target(target);
        let comps = project.components();
        let comp = tg.as_ref().and_then(|t| t.get("component")).and_then(|c| c.as_str());
        let info = comp.and_then(|c| comps.get(c));
        let class = format!("astryx-{target}");
        let pascal = jsr::replace_fn(r"(^|-)([a-z0-9])", "g", target, |m| m[2].unwrap_or("").to_uppercase());
        let find = |c: Option<&Value>| c.and_then(|c| c.get("targets")).and_then(|t| t.as_array()).and_then(|a| a.iter().find(|x| x.get("className").and_then(|v| v.as_str()) == Some(class.as_str()))).cloned();
        let t = find(comps.get(&pascal)).or_else(|| find(info)).or_else(|| info.and_then(|i| i.get("targets")).and_then(|t| t.get(0)).cloned());
        let from_docs = t.as_ref().and_then(|t| t.get("values")).cloned().unwrap_or(Value::Null);
        let elsewhere = |p: &str| -> Option<Vec<String>> {
            comps
                .values()
                .flat_map(|c| c.get("targets").and_then(|t| t.as_array()).cloned().unwrap_or_default())
                .find(|x| x.get("className").and_then(|v| v.as_str()) == Some(class.as_str()) && x.get("values").and_then(|v| v.get(p)).and_then(|v| v.as_array()).map_or(false, |a| !a.is_empty()))
                .map(|x| strs(&x["values"][p]))
        };
        let seen = self.map.get(target).and_then(|r| r.get("attrs")).cloned().unwrap_or(Value::Null);
        let mut out = IndexMap::new();
        for p in tg.as_ref().map(|t| strs(&t["props"])).unwrap_or_default() {
            let docs = from_docs.get(&p).and_then(|v| v.as_array()).filter(|a| !a.is_empty());
            let v = match docs {
                Some(_) => strs(&from_docs[&p]),
                None => elsewhere(&p).or_else(|| seen.get(&p).filter(|v| !v.is_null()).map(strs)).unwrap_or_default(),
            };
            out.insert(p, v);
        }
        for st in tg.as_ref().map(|t| strs(&t["states"])).unwrap_or_default() {
            let vals = seen.get(&st).map(strs).unwrap_or_default();
            if vals.iter().any(|v| *v != st) {
                out.insert(st, vals);
            }
        }
        out
    }
}

// ---- the text pairs and their contrast (`contrast`, `gradientStops`) ----

/// `PaintSide`: one side of a text pair, the part that paints it and the
/// tokens it reads, or the raw value it paints.
#[derive(Debug, Clone, PartialEq)]
pub struct PaintSide {
    pub target: Option<String>,
    pub tokens: Vec<String>,
    pub raw: Option<String>,
}

impl PaintSide {
    /// A census side, `{target, tokens, raw}`.
    pub fn of(v: &Value) -> PaintSide {
        PaintSide { target: v.get("target").and_then(|x| x.as_str()).map(String::from), tokens: strs(&v["tokens"]), raw: v.get("raw").and_then(|x| x.as_str()).map(String::from) }
    }
}

/// `TextPair`, with the fields the contrast check adds to the census's
/// pairs. A JS pair is an object: `id` stands for its identity (a spread
/// copy is a new object, with a new id), and a side is shared by `Rc` as
/// the JS shares one object.
#[derive(Debug, Clone)]
pub struct TextPair {
    pub id: usize,
    pub text: String,
    pub sample: String,
    pub fg: std::rc::Rc<PaintSide>,
    pub bg: std::rc::Rc<PaintSide>,
    pub over: Option<std::rc::Rc<PaintSide>>,
    pub within: Vec<String>,
    pub when: Option<String>,
    pub ground_when: Option<String>,
    pub own_color: bool,
    /// The id of the census pair this one is measured in place of.
    pub replaces: Option<usize>,
    pub media_of: Option<String>,
    pub drawn_in: Option<String>,
    pub page_of: Option<std::rc::Rc<TextPair>>,
}

thread_local! {
    static PAIR_IDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl TextPair {
    /// A new pair object's identity.
    pub fn next_id() -> usize {
        PAIR_IDS.with(|c| {
            let n = c.get() + 1;
            c.set(n);
            n
        })
    }
    /// A census pair (`{text, fg, bg, sample, within, over?}`).
    pub fn of(v: &Value) -> TextPair {
        TextPair {
            id: TextPair::next_id(),
            text: js_string(&v["text"]),
            sample: js_string(&v["sample"]),
            fg: std::rc::Rc::new(PaintSide::of(&v["fg"])),
            bg: std::rc::Rc::new(PaintSide::of(&v["bg"])),
            over: v.get("over").filter(|o| o.is_object()).map(|o| std::rc::Rc::new(PaintSide::of(o))),
            within: strs(&v["within"]),
            when: v.get("when").and_then(|x| x.as_str()).map(String::from),
            ground_when: None,
            own_color: false,
            replaces: None,
            media_of: None,
            drawn_in: None,
            page_of: None,
        }
    }
    /// `{...p}`: the same fields in a new object.
    pub fn spread(&self) -> TextPair {
        TextPair { id: TextPair::next_id(), ..self.clone() }
    }
}

/// A value as the JS checks hold it: `undefined`, `null` or a string.
#[derive(Debug, Clone, PartialEq)]
pub enum Jv {
    Undef,
    Null,
    S(String),
}

impl Jv {
    /// `String(v)`.
    pub fn js(&self) -> String {
        match self {
            Jv::Undef => "undefined".into(),
            Jv::Null => "null".into(),
            Jv::S(s) => s.clone(),
        }
    }
    /// `String(v ?? '')`.
    pub fn or_empty(&self) -> &str {
        match self {
            Jv::S(s) => s,
            _ => "",
        }
    }
    /// The string, when it is one.
    pub fn str(&self) -> Option<&str> {
        match self {
            Jv::S(s) => Some(s),
            _ => None,
        }
    }
    /// `v != null`.
    pub fn is_some(&self) -> bool {
        matches!(self, Jv::S(_))
    }
    /// `!!v`.
    pub fn truthy(&self) -> bool {
        matches!(self, Jv::S(s) if !s.is_empty())
    }
    /// `a ?? b`.
    pub fn or_else(self, f: impl FnOnce() -> Jv) -> Jv {
        if self.is_some() {
            self
        } else {
            f()
        }
    }
    pub fn from_opt(v: Option<&str>) -> Jv {
        v.map(|s| Jv::S(s.to_string())).unwrap_or(Jv::Undef)
    }
}

/// One text the theme made too faint (`contrast`'s problem).
#[derive(Debug, Clone)]
pub struct Measured {
    pub part: String,
    pub mode: String,
    pub ratio: f64,
    pub sample: String,
    pub fg: String,
    pub bg_part: Option<String>,
    pub over: Option<String>,
    pub bg: String,
    pub fg_token: Option<String>,
    pub text_part: Option<String>,
    pub when: Option<String>,
    pub ground: super::css_color::Rgb,
    pub pair: std::rc::Rc<TextPair>,
    pub base: bool,
}

/// The helpers `contrast` measures with (`page`, `drawnByRule`).
pub struct ContrastHelpers<'a> {
    pub page: &'a dyn Fn(&str) -> Jv,
    pub drawn_by_rule: &'a dyn Fn(&TextPair, &str, &str) -> bool,
}

impl Compiler {
    /// `gradientStops(v)`: the color stops of a background made of
    /// gradients, or None when a layer is an image or a stop has no color.
    pub fn gradient_stops(v: &str) -> Option<Vec<String>> {
        let top = |x: &str| -> Vec<String> { super::css_color::split_top(x, ',').into_iter().map(|p| jsr::trim(&p).to_string()).filter(|p| !p.is_empty()).collect() };
        let mut stops = vec![];
        for layer in top(v) {
            let Some(m) = jsr::exec(r"^(?:repeating-)?(?:linear|radial|conic)-gradient\((.*)\)$", "s", &layer) else {
                if jsr::test(r"url\(|gradient\(", "", &layer) {
                    return None;
                }
                stops.push(layer);
                continue;
            };
            for arg in top(m[1].as_deref().unwrap_or("")) {
                if jsr::test(r"^(to\b|at\b|from\b|-?[\d.]+(deg|turn|rad|grad)\b|circle\b|ellipse\b|closest|farthest)", "", &arg) {
                    continue;
                }
                let color = jsr::trim(&jsr::replace(r"(\s+-?[\d.]+(%|px|rem|em)?)+$", "", &arg, "")).to_string();
                if color.is_empty() || jsr::test(r"^-?[\d.]+(%|px|rem|em)?$", "", &color) {
                    continue;
                }
                stops.push(color);
            }
        }
        (!stops.is_empty()).then_some(stops)
    }

    /// `colorBehindText(v)`: the color a one-layer linear or radial
    /// gradient has where centered text sits, or None.
    fn color_behind_text(v: &str) -> Option<String> {
        use super::css_color::{alpha_of, js_round, parse_color, split_top};
        let n = crate::json::js_number_to_string;
        let t = jsr::trim(v);
        let m = jsr::exec(r"^(linear|radial)-gradient\((.*)\)$", "s", t)?;
        if split_top(t, ',').len() != 1 {
            return None;
        }
        let mut args: Vec<String> = split_top(m[2].as_deref().unwrap_or(""), ',').iter().map(|x| jsr::trim(x).to_string()).collect();
        if args.first().map(|a| !a.is_empty() && jsr::test(r"^(to\b|at\b|-?[\d.]+(deg|turn|rad|grad)\b|circle\b|ellipse\b|closest|farthest)", "", a)).unwrap_or(false) {
            args.remove(0);
        }
        struct Stop {
            c: super::css_color::Rgb,
            a: f64,
            at: Option<f64>,
        }
        let mut stops: Vec<Stop> = vec![];
        for arg in &args {
            let pos = jsr::group(r"\s(-?[\d.]+)%$", "", arg, 1);
            let color = jsr::trim(&jsr::replace(r"(\s+-?[\d.]+(%|px|rem|em)?)+$", "", arg, "")).to_string();
            let c = parse_color(&color)?;
            stops.push(Stop { c, a: alpha_of(&color), at: pos.map(|p| super::catalog::js_number(&p) / 100.0) });
        }
        if stops.len() < 2 {
            return None;
        }
        let len = stops.len();
        for (i, x) in stops.iter_mut().enumerate() {
            if x.at.is_none() {
                x.at = Some(i as f64 / (len - 1) as f64);
            }
        }
        let at = if m[1].as_deref() == Some("linear") { 0.5 } else { 0.0 };
        // (`at >= x` is false for NaN, as in the JS.)
        let i = stops.iter().position(|x| x.at.unwrap() >= at);
        let rgba = |c: &[f64], a: f64| format!("rgba({}, {})", c.iter().map(|v| n(*v)).collect::<Vec<_>>().join(", "), n(a));
        match i {
            None | Some(0) => Some(rgba(&stops[0].c, stops[0].a)),
            Some(i) => {
                let (lo, hi) = (&stops[i - 1], &stops[i]);
                let span = hi.at.unwrap() - lo.at.unwrap();
                let f = if span > 0.0 { (at - lo.at.unwrap()) / span } else { 0.0 };
                let mix: Vec<f64> = (0..3).map(|k| js_round(lo.c[k] + (hi.c[k] - lo.c[k]) * f)).collect();
                Some(rgba(&mix, lo.a + (hi.a - lo.a) * f))
            }
        }
    }

    /// `contrast(value, baseValue, modes, helpers, extra)`: every text pair
    /// below 4.5:1 now and not as low in the base theme, and the values set
    /// that have no fixed color to check.
    pub fn contrast(&self, value: &dyn Fn(&TextPair, &str, &str) -> Jv, base_value: &dyn Fn(&TextPair, &str, &str) -> Jv, modes: &[String], h: &ContrastHelpers, census: &[std::rc::Rc<TextPair>], extra: &[std::rc::Rc<TextPair>]) -> (Vec<Measured>, Vec<String>) {
        use super::css_color::{alpha_of, composite_over, parse_color, ratio, Rgb};
        let page = h.page;
        let drawn = |fg: &Jv, bg: &Jv, m: &str, beneath: &Jv, on_page: bool| -> Option<(Rgb, Rgb)> {
            let page_color = parse_color(page(m).or_empty()).unwrap_or(if m == "dark" { [0.0; 3] } else { [255.0; 3] });
            let region = parse_color(beneath.or_empty());
            let ground = match region {
                None => page_color,
                Some(r) if on_page => composite_over(&r, alpha_of(beneath.or_empty()), &page_color),
                Some(r) => r,
            };
            let bg_alpha = alpha_of(bg.or_empty());
            let back = parse_color(bg.or_empty());
            let under = if bg_alpha == 0.0 { Some(ground) } else { back.map(|b| composite_over(&b, bg_alpha, &ground)) };
            let top = parse_color(fg.or_empty());
            let (under, top) = (under?, top?);
            Some((composite_over(&top, alpha_of(fg.or_empty()), &under), under))
        };
        let mut out: Vec<Measured> = vec![];
        let mut seen: HashSet<String> = HashSet::new();
        let mut unchecked: IndexMap<String, ()> = IndexMap::new();
        let replaced: HashSet<usize> = extra.iter().filter_map(|x| x.replaces).collect();
        for p in census.iter().chain(extra.iter()) {
            if replaced.contains(&p.id) {
                continue;
            }
            if jsr::test(r"^--color-(text|icon)-disabled$", "", p.fg.tokens.first().map(|s| s.as_str()).unwrap_or("undefined")) {
                continue;
            }
            if p.fg.target != p.bg.target && p.bg.target.as_deref().map(|t| !t.is_empty()).unwrap_or(false) && !p.own_color && !self.part_reads(p.bg.target.as_deref().unwrap(), Some("text")).is_empty() {
                continue;
            }
            for m in modes {
                let m = m.as_str();
                let fg = value(p, "fg", m);
                let whole = value(p, "bg", m);
                let region = p.over.as_ref().map(|o| TextPair { bg: o.clone(), ..p.spread() });
                let beneath = match &region {
                    Some(r) => value(r, "bg", m),
                    None => page(m),
                };
                let base_beneath = match &region {
                    Some(r) => base_value(r, "bg", m),
                    None => page(m),
                };
                let whole_s = whole.js();
                if region.is_some() && p.media_of.is_none() && alpha_of(whole.or_empty()) >= 1.0 && !jsr::test(r"gradient|url\(", "", &whole_s) {
                    continue;
                }
                let behind = if jsr::test("gradient", "", &whole_s) { Compiler::color_behind_text(&whole_s) } else { None };
                let stops: Option<Vec<Jv>> = match &behind {
                    Some(b) => Some(vec![Jv::S(b.clone())]),
                    None if jsr::test(r"gradient|url\(", "", &whole_s) => Compiler::gradient_stops(&whole_s).map(|v| v.into_iter().map(Jv::S).collect()),
                    None => Some(vec![whole.clone()]),
                };
                let Some(stops) = stops else {
                    if whole != base_value(p, "bg", m) {
                        unchecked.insert(whole_s, ());
                    }
                    continue;
                };
                let on_page = p.media_of.is_none();
                let measured: Vec<(Jv, Option<(Rgb, Rgb)>)> = stops.iter().map(|stop| (stop.clone(), drawn(&fg, stop, m, &beneath, on_page))).collect();
                if stops.len() > 1 && measured.iter().any(|x| x.1.is_none()) {
                    if whole != base_value(p, "bg", m) {
                        unchecked.insert(whole_s, ());
                    }
                    continue;
                }
                let mut worst = 0;
                for b in 1..measured.len() {
                    if let (Some(a), Some(bb)) = (&measured[worst].1, &measured[b].1) {
                        if ratio(&bb.0, &bb.1) < ratio(&a.0, &a.1) {
                            worst = b;
                        }
                    }
                }
                let bg = measured[worst].0.clone();
                let Some(pair) = measured[worst].1 else {
                    for (v, side) in [(&fg, "fg"), (&bg, "bg")] {
                        if v.truthy() && parse_color(v.or_empty()).is_none() && alpha_of(v.or_empty()) != 0.0 && *v != base_value(p, side, m) {
                            unchecked.insert(v.js(), ());
                        }
                    }
                    continue;
                };
                let r = ratio(&pair.0, &pair.1);
                if r >= 4.5 {
                    continue;
                }
                let was = drawn(&base_value(p, "fg", m), &base_value(p, "bg", m), m, &base_beneath, true);
                let base_drawn = fg == base_value(p, "fg", m) && bg == base_value(p, "bg", m) && beneath == base_beneath;
                if let Some(w) = &was {
                    if ratio(&w.0, &w.1) <= r + 0.05 && !base_drawn {
                        continue;
                    }
                }
                let base = was.map(|w| ratio(&w.0, &w.1) <= r + 0.05).unwrap_or(false);
                let key = format!("{}|{}|{}|{}|{}|{}|{}", p.text, p.fg.tokens.first().map(|s| s.as_str()).unwrap_or(""), p.bg.target.as_deref().unwrap_or(""), fg.js(), bg.js(), beneath.js(), m);
                if !seen.insert(key) {
                    continue;
                }
                let fg_name = if fg != base_value(p, "fg", m) || (h.drawn_by_rule)(p, "fg", m) { fg.js() } else { p.fg.tokens.first().cloned().unwrap_or_else(|| fg.js()) };
                let over = if region.is_some() && alpha_of(bg.or_empty()) < 1.0 {
                    let o = p.over.as_ref().unwrap();
                    Some(format!("{}'s {}", o.target.clone().unwrap_or_else(|| "null".into()), if beneath != base_beneath { beneath.js() } else { o.tokens.first().cloned().unwrap_or_else(|| beneath.js()) }))
                } else {
                    None
                };
                let bg_name = if behind.is_some() {
                    format!("{}, its gradient where the text sits", bg.js())
                } else if stops.len() > 1 {
                    format!("{}, a stop of its gradient", bg.js())
                } else if bg != base_value(p, "bg", m) || (h.drawn_by_rule)(p, "bg", m) {
                    bg.js()
                } else {
                    p.bg.tokens.first().cloned().unwrap_or_else(|| bg.js())
                };
                out.push(Measured {
                    part: p.text.clone(),
                    mode: m.to_string(),
                    ratio: crate::commands::theme_build::palette::color::ratio_down(r),
                    sample: p.sample.clone(),
                    fg: fg_name,
                    bg_part: p.bg.target.clone(),
                    over,
                    bg: bg_name,
                    fg_token: p.fg.tokens.first().cloned(),
                    text_part: p.fg.target.clone(),
                    when: p.when.clone(),
                    ground: pair.1,
                    pair: p.clone(),
                    base,
                });
            }
        }
        (out, unchecked.into_keys().collect())
    }
}

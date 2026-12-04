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

    fn own(&self, target: &str) -> Option<&crate::json::Map<String, Value>> {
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

//! Port of the part data (`_parts.mjs`): what each themeable part reads,
//! from the catalog rendered with the project's own React, joined to the
//! rules of Core's stylesheet (`declarations`, `walkMarkup`), cached in
//! `node_modules/.cache/astryx-theme/<coreKey>/parts.json`.

use super::cache::ThemeProject;
use super::err::R;
use super::jsr;
use crate::json::{Map, Value};
use indexmap::{IndexMap, IndexSet};
use std::collections::HashSet;
use std::path::Path;

/// `INHERITED_TEXT`.
pub const INHERITED_TEXT: &str = r"^(font-(size|weight|style|family|variant)|text-(transform|align)|letter-spacing|line-height|white-space|word-spacing)$";

const VOID: [&str; 15] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "keygen", "link", "meta", "param", "source", "track", "wbr"];

/// `codeFingerprint(url)` of a CLI module: its text and every module it
/// imports by a relative path, hashed in the order they are read.
pub fn code_fingerprint(file: &Path) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut seen: HashSet<std::path::PathBuf> = HashSet::new();
    fn walk(file: &Path, hash: &mut Sha256, seen: &mut HashSet<std::path::PathBuf>) {
        if !seen.insert(file.to_path_buf()) {
            return;
        }
        let Ok(src) = std::fs::read_to_string(file) else { return };
        hash.update(format!("{}\0{src}\0", file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).as_bytes());
        for m in jsr::match_all(r#"(?:\bfrom|\bimport\s*\(?)\s*['"](\.{1,2}\/[^'"]+)['"]"#, "g", &src) {
            let target = crate::js::resolve::normalize(&file.parent().unwrap().join(m[1].as_deref().unwrap()));
            walk(&target, hash, seen);
        }
    }
    walk(file, &mut hash, &mut seen);
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>()[..16].to_string()
}

/// `CENSUS_KEY`.
pub fn census_key(cli_root: &Path) -> String {
    thread_local! {
        static KEY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    }
    KEY.with(|k| k.borrow_mut().get_or_insert_with(|| code_fingerprint(&cli_root.join("api/theme-edit/_parts.mjs"))).clone())
}

#[derive(Clone, Debug)]
pub struct Decl {
    pub prop: String,
    pub value: String,
    pub cond: String,
}

/// `withoutForcedColors(css)`.
fn without_forced_colors(css: &str) -> String {
    let re = jsr::re(r"@media\s*\(\s*forced-colors\s*:\s*active\s*\)\s*\{", "");
    let b = css.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    let mut from = 0;
    while let Some(m) = re.find_from(css, from).next() {
        out.push_str(&css[i..m.range().start]);
        let mut depth = 1;
        let mut j = m.range().end;
        while j < b.len() && depth > 0 {
            if b[j] == b'{' {
                depth += 1;
            } else if b[j] == b'}' {
                depth -= 1;
            }
            j += 1;
        }
        i = j;
        from = j;
        if from >= css.len() {
            break;
        }
    }
    out.push_str(&css[i.min(css.len())..]);
    out
}

/// `declarations(css)`.
pub fn declarations(css: &str) -> std::collections::HashMap<String, Vec<Decl>> {
    let mut decls: std::collections::HashMap<String, Vec<Decl>> = std::collections::HashMap::new();
    let text = without_forced_colors(css);
    for m in jsr::match_all(r"\.(x[a-z0-9]+)((?:\.x[a-z0-9]+|[:\[][^{]*)?)\{([^{}]*)\}", "g", &text) {
        let cls = m[1].clone().unwrap();
        let rest = m[2].clone().unwrap_or_default();
        let body = m[3].clone().unwrap_or_default();
        let cond = jsr::replace(r"\.x[a-z0-9]+", "g", &rest, "");
        let cond = cond.replace(r":not(#\#)", "");
        let cond = jsr::replace(r":where\([^)]*\)\)?", "g", &cond, "");
        let cond = jsr::trim(&cond).to_string();
        for d in body.split(';') {
            let Some(i) = d.find(':') else { continue };
            let prop = jsr::trim(&d[..i]).to_string();
            let value = jsr::trim(&d[i + 1..]).to_string();
            if prop.is_empty() {
                continue;
            }
            decls.entry(cls.clone()).or_default().push(Decl { prop, value, cond: cond.clone() });
        }
    }
    decls
}

fn refs(v: &str) -> Vec<String> {
    jsr::match_all(r"var\((--[a-zA-Z0-9_-]+)", "g", v).into_iter().filter_map(|m| m[1].clone()).collect()
}

struct Refs(std::collections::HashMap<String, Vec<String>>);
impl Refs {
    fn of(&mut self, v: &str) -> Vec<String> {
        if let Some(r) = self.0.get(v) {
            return r.clone();
        }
        let r = refs(v);
        self.0.insert(v.to_string(), r.clone());
        r
    }
}

type Env = std::rc::Rc<IndexMap<String, String>>;

/// `expand(v, env, tokens)`.
fn expand(v: &str, env: &Env, tokens: &HashSet<String>, r: &mut Refs, seen: &mut HashSet<String>, depth: usize) -> IndexSet<String> {
    let mut out = IndexSet::new();
    for x in r.of(v) {
        if tokens.contains(&x) {
            out.insert(x);
        } else if let Some(val) = env.get(&x) {
            if !val.is_empty() && !seen.contains(&x) && depth < 8 {
                seen.insert(x.clone());
                for t in expand(&val.clone(), env, tokens, r, seen, depth + 1) {
                    out.insert(t);
                }
            }
        }
    }
    out
}

fn exp(v: &str, env: &Env, tokens: &HashSet<String>, r: &mut Refs) -> IndexSet<String> {
    expand(v, env, tokens, r, &mut HashSet::new(), 0)
}

/// `resolvePrivate(v, env, tokens)`.
fn resolve_private(v: &str, env: &Env, tokens: &HashSet<String>, depth: usize) -> String {
    if depth > 8 {
        return v.to_string();
    }
    let out = jsr::replace_fn(r"var\((--[a-zA-Z0-9_-]+)\)", "g", v, |g| {
        let name = g[1].unwrap();
        match env.get(name) {
            Some(x) if !tokens.contains(name) => x.clone(),
            _ => g[0].unwrap().to_string(),
        }
    });
    if out == v {
        v.to_string()
    } else {
        resolve_private(&out, env, tokens, depth + 1)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub target: Option<String>,
    pub tokens: Vec<String>,
    pub raw: Option<String>,
}

impl Paint {
    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("target".into(), self.target.clone().map(Value::String).unwrap_or(Value::Null));
        m.insert("tokens".into(), Value::Array(self.tokens.iter().cloned().map(Value::String).collect()));
        m.insert("raw".into(), self.raw.clone().map(Value::String).unwrap_or(Value::Null));
        Value::Object(m)
    }
    fn key(&self) -> String {
        format!("{}:{}", self.target.clone().unwrap_or_else(|| "null".into()), if self.tokens.is_empty() { self.raw.clone().unwrap_or_else(|| "null".into()) } else { self.tokens.join("+") })
    }
}

#[derive(Default)]
struct Own {
    tokens: IndexMap<String, IndexSet<String>>,
    values: IndexSet<String>,
}

#[derive(Default)]
struct Rec {
    own: IndexMap<String, Own>,
    at: IndexMap<String, IndexMap<String, String>>,
    inside: IndexMap<String, IndexSet<String>>,
    attrs: IndexMap<String, IndexSet<String>>,
    contains: IndexSet<String>,
    repeats: IndexSet<String>,
    holds_variants: Option<IndexMap<String, IndexSet<String>>>,
    tags: IndexSet<String>,
    inner_corners: IndexSet<String>,
    media: bool,
    media_sides: Option<IndexSet<String>>,
    line: Option<IndexSet<String>>,
    line_added: Option<Vec<(String, String, IndexSet<String>, bool)>>,
    held: Option<IndexMap<String, IndexSet<String>>>,
    alone: bool,
    borrowed: Option<IndexMap<String, IndexSet<String>>>,
    listed: Option<IndexSet<String>>,
    drawn_as: Option<IndexSet<String>>,
    inner_sets: Option<IndexMap<String, IndexSet<String>>>,
    under_input: Option<String>,
}

struct Frame {
    env: Env,
    target: Option<String>,
    all: Option<Vec<String>>,
    fg: Option<Paint>,
    bg: Option<Paint>,
    cond: String,
    kids: Vec<String>,
    input: bool,
    owns: bool,
    seen_parts: IndexMap<String, usize>,
    seen: IndexMap<String, usize>,
}

impl Frame {
    fn parts(&self) -> Vec<String> {
        match &self.all {
            Some(a) => a.clone(),
            None => self.target.iter().cloned().collect(),
        }
    }
}

struct Pair {
    text: String,
    fg: Paint,
    bg: Paint,
    sample: String,
    within: Vec<String>,
}

/// The targets by key: (visual props, states).
pub type Targets = std::collections::HashMap<String, (Vec<String>, Vec<String>)>;

/// `walkMarkup(html, decls, tokens, targets)`: the map and the pairs, as
/// JSON.
pub fn walk_markup(html: &str, decls: &std::collections::HashMap<String, Vec<Decl>>, tokens: &HashSet<String>, targets: &Targets) -> (Map<String, Value>, Vec<Value>) {
    let mut map: IndexMap<String, Rec> = IndexMap::new();
    let mut r = Refs(std::collections::HashMap::new());
    let mut stack: Vec<Frame> = vec![Frame { env: std::rc::Rc::new(IndexMap::new()), target: None, all: None, fg: None, bg: None, cond: String::new(), kids: vec![], input: false, owns: false, seen_parts: IndexMap::new(), seen: IndexMap::new() }];
    let mut pairs: IndexMap<String, Pair> = IndexMap::new();
    let add_pair = |pairs: &mut IndexMap<String, Pair>, stack: &[Frame], target: &str, fg: &Paint, bg: &Paint, sample: &str| {
        let k = format!("{target}|{}|{}", fg.key(), bg.key());
        let mut within: IndexSet<String> = pairs.get(&k).map(|p| p.within.iter().cloned().collect()).unwrap_or_default();
        for anc in stack {
            for at in anc.parts() {
                if at != target {
                    within.insert(at);
                }
            }
        }
        let p = Pair { text: target.to_string(), fg: fg.clone(), bg: bg.clone(), sample: jsr::slice16(sample, 0, 30), within: within.into_iter().collect() };
        pairs.insert(k, p);
    };
    let mut lined: HashSet<String> = HashSet::new();
    let re = jsr::re(r"([^<]+)|<(\/?)([a-zA-Z][a-zA-Z0-9-]*)([^>]*?)(\/?)>", "");
    let paints_re = r"^(background(-color)?|border(-[a-z-]+)?-color)$";
    for m in re.find_iter(html) {
        let g = |i: usize| m.group(i).map(|rg| &html[rg]);
        if let Some(text) = g(1) {
            let top = stack.last().unwrap();
            let t = jsr::trim(text);
            if let (Some(tt), Some(fg), Some(bg)) = (&top.target, &top.fg, &top.bg) {
                if !t.is_empty() && !jsr::test("^skip to", "i", t) {
                    let (tt, fg, bg) = (tt.clone(), fg.clone(), bg.clone());
                    add_pair(&mut pairs, &stack, &tt, &fg, &bg, t);
                }
            }
            continue;
        }
        let close = g(2).unwrap_or("");
        let tag = g(3).unwrap_or("");
        let attrs = g(4).unwrap_or("");
        let self_close = !g(5).unwrap_or("").is_empty();
        if !close.is_empty() {
            if stack.len() > 1 {
                let done = stack.pop().unwrap();
                if done.input {
                    let fallback = done.target.clone().or_else(|| stack.last().and_then(|f| f.target.clone())).unwrap_or_default();
                    for k in &done.kids {
                        let rec = map.get_mut(k).unwrap();
                        if rec.under_input.is_none() {
                            rec.under_input = Some(fallback.clone());
                        }
                    }
                }
            }
            continue;
        }
        let cls: Vec<String> = jsr::group(r#"class="([^"]*)""#, "", attrs, 1).unwrap_or_default().split(jsr::is_ws).filter(|s| !s.is_empty()).map(String::from).collect();
        let parent_idx = stack.len() - 1;
        let named: Vec<String> = cls.iter().filter(|c| c.starts_with("astryx-") && !c.starts_with("astryx-theme")).cloned().collect();
        let keys: Vec<String> = named.iter().map(|c| c[7..].to_string()).collect();
        let parent_target = stack[parent_idx].target.clone();
        let declared_by: Vec<&(Vec<String>, Vec<String>)> = if keys.is_empty() { parent_target.iter().filter_map(|k| targets.get(k)).collect() } else { keys.iter().filter_map(|k| targets.get(k)).collect() };
        let props: HashSet<&String> = declared_by.iter().flat_map(|t| t.0.iter()).collect();
        let states: HashSet<&String> = declared_by.iter().flat_map(|t| t.1.iter()).collect();
        let mut data_attrs: IndexMap<String, String> = IndexMap::new();
        for x in jsr::match_all(r#"\bdata-([a-z][\w-]*)="([^"]*)""#, "g", attrs) {
            let k = x[1].clone().unwrap();
            if props.contains(&k) || states.contains(&k) {
                data_attrs.insert(k, x[2].clone().unwrap_or_default());
            }
        }
        let own_state = data_attrs.keys().any(|k| states.contains(k));
        let ctx_re = if own_state { r#"\b(aria-expanded)="([^"]*)""# } else { r#"\b(aria-(?:current|pressed|expanded))="([^"]*)""# };
        let context: Vec<String> = jsr::match_all(ctx_re, "g", attrs).into_iter().filter(|x| x[2].as_deref() != Some("false")).map(|x| format!("{}={}", x[1].clone().unwrap(), x[2].clone().unwrap_or_default())).collect();
        let open = context.iter().any(|c| c == "aria-expanded=true");
        let mut env: Env = stack[parent_idx].env.clone();
        let own: Vec<Decl> = cls.iter().flat_map(|c| decls.get(c).cloned().unwrap_or_default()).collect();
        let mut copied = false;
        for d in &own {
            if d.prop.starts_with("--") && d.cond.is_empty() {
                if !copied {
                    env = std::rc::Rc::new((*env).clone());
                    copied = true;
                }
                std::rc::Rc::get_mut(&mut env).unwrap().insert(d.prop.clone(), d.value.clone());
            }
        }
        let target = named.first().map(|c| c[7..].to_string()).or(parent_target.clone());
        let owns_target = !named.is_empty();
        let end = m.range().end;
        let empty = self_close || VOID.contains(&tag.to_lowercase().as_str()) || html[end..].starts_with(&format!("</{tag}>"));
        let after = &html[end..];
        let holds_text = !empty && !starts_with_svg(after) && !own.iter().any(|d| (d.prop == "clip" && d.value != "auto") || (d.prop == "clip-path" && jsr::test(r"inset\(\s*50%", "", &d.value)));
        let paints = |d: &Decl, r: &mut Refs| d.cond.is_empty() && jsr::test(paints_re, "", &d.prop) && !exp(&d.value, &env, tokens, r).is_empty();
        let line_of = if !owns_target && empty {
            match &parent_target {
                Some(pt) if own.iter().any(|d| paints(d, &mut r)) && (lined.contains(pt) || !map.get(pt).map(|rec| rec.own.keys().any(|p| jsr::test("^background(-color)?$", "", p))).unwrap_or(false)) => Some(pt.clone()),
                _ => None,
            }
        } else {
            None
        };
        if let Some(l) = &line_of {
            lined.insert(l.clone());
        }
        let line_parts: Vec<String> = match &line_of {
            Some(l) => stack[parent_idx].all.clone().unwrap_or_else(|| vec![l.clone()]),
            None => vec![],
        };
        let walk_targets: Vec<Option<String>> = if owns_target { keys.iter().cloned().map(Some).collect() } else { match &stack[parent_idx].all { Some(a) => a.iter().cloned().map(Some).collect(), None => vec![target.clone()] } };
        for t in walk_targets {
            let Some(t) = t else { continue };
            let as_own = owns_target || line_parts.contains(&t);
            map.entry(t.clone()).or_default();
            if owns_target {
                let mine = targets.get(&t);
                let rec = map.get_mut(&t).unwrap();
                if named.len() == 1 {
                    rec.alone = true;
                }
                for o in &keys {
                    if *o != t {
                        rec.drawn_as.get_or_insert_with(IndexSet::new).insert(o.clone());
                    }
                }
                for (k, v) in &data_attrs {
                    if mine.map(|mm| mm.0.contains(k) || mm.1.contains(k)).unwrap_or(true) {
                        rec.attrs.entry(k.clone()).or_default().insert(v.clone());
                    } else {
                        rec.borrowed.get_or_insert_with(IndexMap::new).entry(k.clone()).or_default().insert(v.clone());
                    }
                }
            } else if jsr::test(r#"\bdata-astryx-media=""#, "", attrs) {
                let rec = map.get_mut(&t).unwrap();
                rec.media = true;
                if let Some(side) = jsr::group(r#"\bdata-astryx-media="(dark|light)""#, "", attrs, 1) {
                    rec.media_sides.get_or_insert_with(IndexSet::new).insert(side);
                }
                for tk in ["--color-on-dark", "--color-on-light"] {
                    if tokens.contains(tk) {
                        rec.inside.entry(tk.to_string()).or_default().insert("color".into());
                    }
                }
            }
            let cond0 = if owns_target {
                data_attrs.iter().map(|(k, v)| format!("{k}={v}")).chain(context.iter().cloned()).collect::<Vec<_>>().join(",")
            } else {
                stack[parent_idx].cond.clone()
            };
            for d in &own {
                if d.prop.starts_with("--") {
                    continue;
                }
                if open && !d.cond.is_empty() && d.cond.contains("disabled") {
                    continue;
                }
                let toks = exp(&d.value, &env, tokens, &mut r);
                let cond = [cond0.as_str(), d.cond.as_str()].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" ");
                let line_prop = line_parts.contains(&t) && (paints(d, &mut r) || jsr::test(r"^border(-[a-z-]+)?-(width|style)$", "", &d.prop) || (jsr::test("^(height|width|block-size|inline-size)$", "", &d.prop) && toks.contains("--border-width")));
                let rec = map.get_mut(&t).unwrap();
                if !owns_target {
                    for k in &toks {
                        rec.inside.entry(k.clone()).or_default().insert(d.prop.clone());
                    }
                }
                if !owns_target && toks.is_empty() && jsr::test(INHERITED_TEXT, "", &d.prop) && !jsr::test("^(inherit|unset|initial|revert)$", "", jsr::trim(&d.value)) && holds_text {
                    rec.inner_sets.get_or_insert_with(IndexMap::new).entry(d.prop.clone()).or_default().insert(jsr::trim(&d.value).to_string());
                }
                if as_own && (owns_target || line_prop) {
                    let ck = if cond.is_empty() { "always".to_string() } else { cond.clone() };
                    if line_prop && !owns_target {
                        rec.line.get_or_insert_with(IndexSet::new).insert(d.prop.clone());
                        if !rec.own.contains_key(&d.prop) {
                            rec.line_added.get_or_insert_with(Vec::new).push((d.prop.clone(), ck.clone(), toks.clone(), false));
                        } else if !rec.at.get(&d.prop).map(|a| a.contains_key(&ck)).unwrap_or(false) {
                            rec.line_added.get_or_insert_with(Vec::new).push((d.prop.clone(), ck.clone(), toks.clone(), true));
                        }
                    }
                    rec.own.entry(d.prop.clone()).or_default();
                    let at = rec.at.entry(d.prop.clone()).or_default();
                    if !at.contains_key(&ck) {
                        at.insert(ck.clone(), resolve_private(&d.value, &env, tokens, 0));
                    }
                    let p = rec.own.get_mut(&d.prop).unwrap();
                    p.values.insert(if jsr::len16(&d.value) > 80 { format!("{}...", jsr::slice16(&d.value, 0, 80)) } else { d.value.clone() });
                    for tk in &toks {
                        p.tokens.entry(tk.clone()).or_default().insert(ck.clone());
                    }
                }
            }
        }
        let mut fg = stack[parent_idx].fg.clone();
        let mut bg = stack[parent_idx].bg.clone();
        for d in &own {
            if !d.cond.is_empty() {
                continue;
            }
            if d.prop == "color" && !jsr::test("^(inherit|currentcolor|unset|initial)$", "i", &d.value) {
                let t: Vec<String> = exp(&d.value, &env, tokens, &mut r).into_iter().collect();
                fg = Some(Paint { target: target.clone(), raw: if t.is_empty() { Some(d.value.clone()) } else { None }, tokens: t });
            }
            if d.prop == "background-color" {
                let t: Vec<String> = exp(&d.value, &env, tokens, &mut r).into_iter().collect();
                if !t.is_empty() || !jsr::test(r"transparent|^\s*inherit\s*$", "i", &d.value) {
                    bg = Some(Paint { target: target.clone(), raw: if t.is_empty() { Some(d.value.clone()) } else { None }, tokens: t });
                }
            }
        }
        if tag.to_lowercase() == "input" {
            if let (Some(tg), Some(f), Some(b)) = (&target, &fg, &bg) {
                let attr = |n: &str| jsr::group(&format!(r#"\b{n}="([^"]*)""#), "", attrs, 1).map(|v| jsr::trim(&v).to_string()).unwrap_or_default();
                let ty = {
                    let t = attr("type");
                    if t.is_empty() {
                        "text".to_string()
                    } else {
                        t
                    }
                };
                if !jsr::test("^(checkbox|radio|hidden|range|color|file|submit|button|reset|image)$", "", &ty) {
                    let (tg, f, b) = (tg.clone(), f.clone(), b.clone());
                    if !attr("value").is_empty() {
                        add_pair(&mut pairs, &stack, &tg, &f, &b, &attr("value"));
                    }
                    let ph = own.iter().find(|d| d.prop == "color" && d.cond.contains("placeholder"));
                    if !attr("placeholder").is_empty() && ph.is_some() {
                        let ph = ph.unwrap();
                        let t: Vec<String> = exp(&ph.value, &env, tokens, &mut r).into_iter().collect();
                        let p = Paint { target: Some(tg.clone()), raw: if t.is_empty() { Some(ph.value.clone()) } else { None }, tokens: t };
                        add_pair(&mut pairs, &stack, &tg, &p, &b, &attr("placeholder"));
                    } else if !attr("placeholder").is_empty() && attr("value").is_empty() {
                        add_pair(&mut pairs, &stack, &tg, &f, &b, &attr("placeholder"));
                    }
                }
            }
        }
        if owns_target {
            if let Some(ni) = (0..stack.len()).rev().find(|&i| !stack[i].parts().is_empty()) {
                let nparts = stack[ni].parts();
                for t in &keys {
                    let c = {
                        let e = stack[ni].seen_parts.entry(t.clone()).or_insert(0);
                        *e += 1;
                        *e
                    };
                    if c == 2 {
                        for at in &nparts {
                            if at != t {
                                map.get_mut(at).unwrap().repeats.insert(t.clone());
                            }
                        }
                    }
                }
            }
        }
        if owns_target {
            for t in &keys {
                for ai in 0..stack.len() {
                    for at in stack[ai].parts() {
                        if at == *t {
                            continue;
                        }
                        map.get_mut(&at).unwrap().contains.insert(t.clone());
                        let sk = format!("{at}\0{t}");
                        let c = {
                            let e = stack[ai].seen.entry(sk).or_insert(0);
                            *e += 1;
                            *e
                        };
                        if c == 2 {
                            map.get_mut(&at).unwrap().listed.get_or_insert_with(IndexSet::new).insert(t.clone());
                        }
                        if let Some(variant) = data_attrs.get("variant") {
                            map.get_mut(&at).unwrap().holds_variants.get_or_insert_with(IndexMap::new).entry(t.clone()).or_default().insert(variant.clone());
                        }
                        for d in &own {
                            if d.cond.is_empty() && !d.prop.starts_with("--") {
                                for tk in exp(&d.value, &env, tokens, &mut r) {
                                    map.get_mut(&at).unwrap().held.get_or_insert_with(IndexMap::new).entry(tk).or_default().insert(d.prop.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        if owns_target {
            for t in &keys {
                map.get_mut(t).unwrap().tags.insert(tag.to_lowercase());
            }
            if let Some(pt) = &parent_target {
                if !named.contains(&format!("astryx-{pt}")) {
                    for d in &own {
                        if jsr::test(r"^border-(start|end)-(start|end)-radius$", "", &d.prop) {
                            for tok in exp(&d.value, &env, tokens, &mut r) {
                                if tok.starts_with("--radius-") {
                                    map.get_mut(pt).unwrap().inner_corners.insert(tok);
                                }
                            }
                        }
                    }
                }
            }
        }
        let cond_here = if owns_target { data_attrs.iter().map(|(k, v)| format!("{k}={v}")).chain(context.iter().cloned()).collect::<Vec<_>>().join(",") } else { stack[parent_idx].cond.clone() };
        if tag.to_lowercase() == "input" && own.iter().any(|d| (d.prop == "opacity" && jsr::test(r"^0(?:\.0+)?$", "", jsr::trim(&d.value))) || (d.prop == "position" && jsr::trim(&d.value) == "absolute")) {
            stack[parent_idx].input = true;
        } else if owns_target {
            let mut i = stack.len() - 1;
            while i >= 1 {
                stack[i].kids.extend(keys.iter().cloned());
                if stack[i].owns {
                    break;
                }
                i -= 1;
            }
        }
        if !self_close && !VOID.contains(&tag.to_lowercase().as_str()) {
            let all = if owns_target { Some(keys.clone()) } else { stack[parent_idx].all.clone() };
            stack.push(Frame { env, target, all, fg, bg, cond: cond_here, kids: vec![], input: false, owns: owns_target, seen_parts: IndexMap::new(), seen: IndexMap::new() });
        }
    }
    for v in map.values_mut() {
        if !v.contains.is_empty() {
            if let Some(added) = v.line_added.take() {
                for (prop, cond, toks, kept) in added {
                    if !kept {
                        v.own.shift_remove(&prop);
                        v.at.shift_remove(&prop);
                        continue;
                    }
                    if let Some(a) = v.at.get_mut(&prop) {
                        a.shift_remove(&cond);
                    }
                    for tk in &toks {
                        if let Some(o) = v.own.get_mut(&prop) {
                            if let Some(s) = o.tokens.get_mut(tk) {
                                s.shift_remove(&cond);
                            }
                        }
                    }
                }
                v.line = None;
            }
        }
    }
    let set = |s: &IndexSet<String>| Value::Array(s.iter().cloned().map(Value::String).collect());
    let set_map = |m: &IndexMap<String, IndexSet<String>>| Value::Object(m.iter().map(|(k, s)| (k.clone(), set(s))).collect());
    let mut out = Map::new();
    for (t, v) in &map {
        let mut o = Map::new();
        let mut own = Map::new();
        for (p, x) in &v.own {
            let mut e = Map::new();
            e.insert("tokens".into(), Value::Object(x.tokens.iter().map(|(k, s)| (k.clone(), Value::Array(s.iter().take(12).cloned().map(Value::String).collect()))).collect()));
            e.insert("values".into(), Value::Array(x.values.iter().take(6).cloned().map(Value::String).collect()));
            own.insert(p.clone(), Value::Object(e));
        }
        o.insert("own".into(), Value::Object(own));
        o.insert("at".into(), Value::Object(v.at.iter().map(|(p, m)| (p.clone(), Value::Object(m.iter().map(|(k, x)| (k.clone(), Value::String(x.clone()))).collect()))).collect()));
        o.insert("inside".into(), set_map(&v.inside));
        if let Some(is) = &v.inner_sets {
            o.insert("innerSets".into(), set_map(is));
        }
        let attrs: IndexMap<String, IndexSet<String>> = if v.alone {
            v.attrs.clone()
        } else {
            let mut m: IndexMap<String, IndexSet<String>> = IndexMap::new();
            for (k, s) in v.borrowed.clone().unwrap_or_default() {
                let mut all = s.clone();
                for x in v.attrs.get(&k).cloned().unwrap_or_default() {
                    all.insert(x);
                }
                m.insert(k, all);
            }
            for (k, s) in &v.attrs {
                m.insert(k.clone(), s.clone());
            }
            m
        };
        o.insert("attrs".into(), set_map(&attrs));
        o.insert("contains".into(), set(&v.contains));
        if !v.repeats.is_empty() {
            o.insert("repeats".into(), set(&v.repeats));
        }
        if let Some(l) = v.listed.as_ref().filter(|l| !l.is_empty()) {
            o.insert("listed".into(), set(l));
        }
        if let Some(d) = v.drawn_as.as_ref().filter(|d| !d.is_empty()) {
            o.insert("drawnAs".into(), set(d));
        }
        if let Some(h) = &v.holds_variants {
            o.insert("holdsVariants".into(), set_map(h));
        }
        o.insert("tags".into(), set(&v.tags));
        if let Some(u) = &v.under_input {
            o.insert("underInput".into(), Value::String(u.clone()));
        }
        o.insert("innerCorners".into(), set(&v.inner_corners));
        if v.media {
            o.insert("media".into(), Value::Bool(true));
        }
        if let Some(ms) = v.media_sides.as_ref().filter(|s| !s.is_empty()) {
            let mut sorted: Vec<String> = ms.iter().cloned().collect();
            sorted.sort();
            o.insert("mediaSides".into(), Value::Array(sorted.into_iter().map(Value::String).collect()));
        }
        if let Some(l) = v.line.as_ref().filter(|l| !l.is_empty()) {
            o.insert("line".into(), set(l));
        }
        if let Some(h) = &v.held {
            o.insert("held".into(), set_map(h));
        }
        out.insert(t.clone(), Value::Object(o));
    }
    let pairs: Vec<Value> = pairs
        .into_values()
        .map(|p| {
            let mut m = Map::new();
            m.insert("text".into(), Value::String(p.text));
            m.insert("fg".into(), p.fg.to_json());
            m.insert("bg".into(), p.bg.to_json());
            m.insert("sample".into(), Value::String(p.sample));
            m.insert("within".into(), Value::Array(p.within.into_iter().map(Value::String).collect()));
            Value::Object(m)
        })
        .collect();
    (out, pairs)
}

/// The theming targets by key, as `project.target` holds them.
pub fn targets_of(project: &ThemeProject) -> Targets {
    let mut t = Targets::new();
    for x in project.targets.borrow().iter() {
        let strs = |k: &str| x[k].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
        let key = x["key"].as_str().unwrap_or("").to_string();
        t.insert(key, (strs("props"), strs("states")));
    }
    t
}

/// A folder's `.js` modules, depth first, as `fs.readdirSync` lists them.
fn modules(dir: &Path) -> Vec<std::path::PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut entries: Vec<(String, bool)> = rd.filter_map(|e| e.ok()).map(|e| (e.file_name().to_string_lossy().to_string(), e.file_type().map(|t| t.is_dir()).unwrap_or(false))).collect();
    entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    entries
        .into_iter()
        .flat_map(|(name, is_dir)| {
            let p = dir.join(&name);
            if is_dir {
                modules(&p)
            } else if name.ends_with(".js") {
                vec![p]
            } else {
                vec![]
            }
        })
        .collect()
}

fn folder_of(info: &Value) -> Option<String> {
    info.get("importPath").and_then(|x| x.as_str()).and_then(|p| p.split('/').last()).map(String::from)
}

fn uniq_push(arr: &mut Value, v: &str) {
    let a = arr.as_array_mut().unwrap();
    if !a.iter().any(|x| x.as_str() == Some(v)) {
        a.push(Value::String(v.to_string()));
    }
}

fn obj_entry<'a>(m: &'a mut Map<String, Value>, k: &str) -> &'a mut Map<String, Value> {
    if !m.contains_key(k) {
        m.insert(k.to_string(), Value::Object(Map::new()));
    }
    m.get_mut(k).unwrap().as_object_mut().unwrap()
}

/// `addInlineStatePaint(project, map)`.
fn add_inline_state_paint(project: &ThemeProject, map: &mut Map<String, Value>) {
    let dist = project.core_dir.join("dist");
    let inline_paint = |source: &str| -> (Vec<String>, Vec<String>) {
        let props = jsr::match_all(r"\.style\.([a-z][A-Za-z]*)\s*=(?!=)", "g", source).into_iter().map(|m| jsr::replace_fn("[A-Z]", "g", m[1].as_deref().unwrap(), |g| format!("-{}", g[0].unwrap().to_lowercase()))).collect();
        let toks = jsr::match_all(r#"colorVars\[['"](--color-[\w-]+)['"]\]"#, "g", source).into_iter().map(|m| m[1].clone().unwrap()).collect();
        (props, toks)
    };
    for (name, info) in project.components() {
        let Some(folder) = folder_of(info) else { continue };
        if folder.is_empty() || folder != *name {
            continue;
        }
        let with_states: Vec<&Value> = info["targets"].as_array().map(|a| a.iter().filter(|t| t["states"].as_array().map(|s| !s.is_empty()).unwrap_or(false)).collect()).unwrap_or_default();
        if with_states.is_empty() {
            continue;
        }
        let folder_dir = dist.join(&folder);
        for file in modules(&folder_dir) {
            let Ok(source) = std::fs::read_to_string(&file) else { continue };
            let states: Vec<String> = jsr::match_all(r"themeDataAttributes\(\{\s*([\w-]+):\s*'\1'\s*\}\)", "g", &source).into_iter().map(|m| m[1].clone().unwrap()).collect();
            if states.is_empty() {
                continue;
            }
            let (mut props, mut color_tokens) = inline_paint(&source);
            if props.is_empty() {
                for m in jsr::match_all(r#"from\s+['"](\.{1,2}\/[^'"]+\.js)['"]"#, "g", &source) {
                    let target = crate::js::resolve::normalize(&file.parent().unwrap().join(m[1].as_deref().unwrap()));
                    if !target.to_string_lossy().starts_with(&format!("{}/", folder_dir.to_string_lossy())) {
                        continue;
                    }
                    let Ok(imported) = std::fs::read_to_string(&target) else { continue };
                    let (p, c) = inline_paint(&imported);
                    if !p.is_empty() && c.len() == 1 {
                        props = p;
                        color_tokens = c;
                        break;
                    }
                }
            }
            if props.is_empty() || color_tokens.len() != 1 {
                continue;
            }
            for t in &with_states {
                let key = t["className"].as_str().unwrap_or("").trim_start_matches("astryx-").to_string();
                let key = if t["className"].as_str().unwrap_or("").starts_with("astryx-") { key } else { t["className"].as_str().unwrap_or("").to_string() };
                let Some(rec) = map.get_mut(&key).and_then(|r| r.as_object_mut()) else { continue };
                let tstates: Vec<&str> = t["states"].as_array().unwrap().iter().filter_map(|x| x.as_str()).collect();
                for state in states.iter().filter(|st| tstates.contains(&st.as_str())) {
                    for prop in &props {
                        let inline = obj_entry(rec, "inline");
                        let st = obj_entry(inline, state);
                        st.insert(prop.clone(), Value::String(color_tokens[0].clone()));
                        let own = obj_entry(rec, "own");
                        if !own.contains_key(prop) {
                            let mut e = Map::new();
                            e.insert("tokens".into(), Value::Object(Map::new()));
                            e.insert("values".into(), Value::Array(vec![]));
                            own.insert(prop.clone(), Value::Object(e));
                        }
                        let tokens = own.get_mut(prop).unwrap().as_object_mut().unwrap();
                        let tokens = obj_entry(tokens, "tokens");
                        let list = tokens.entry(color_tokens[0].clone()).or_insert_with(|| Value::Array(vec![]));
                        uniq_push(list, &format!("{state}={state}"));
                    }
                }
            }
        }
    }
}

const RING_TOKENS: [(&str, &str); 3] = [("outline-width", "--focus-outline-width"), ("outline-style", "--focus-outline-style"), ("outline-color", "--focus-outline-color")];

/// `addIndicatorRings(project, map)`.
fn add_indicator_rings(project: &ThemeProject, map: &mut Map<String, Value>) {
    let comps = project.components();
    let indicators = |c: Option<&Value>| -> Vec<String> {
        c.and_then(|c| c["targets"].as_array()).map(|a| a.iter().map(|t| jsr::replace("^astryx-", "", t["className"].as_str().unwrap_or(""), "")).filter(|k| k.ends_with("-indicator")).collect()).unwrap_or_default()
    };
    for (name, info) in comps {
        let source = match folder_of(info).filter(|f| !f.is_empty()) {
            Some(at) => match std::fs::read_to_string(project.core_dir.join("dist").join(&at).join(format!("{name}.js"))) {
                Ok(s) => s,
                Err(_) => continue,
            },
            None => String::new(),
        };
        if !source.contains("useIndicatorFocusRing") {
            continue;
        }
        let own = indicators(Some(info));
        let keys = if !own.is_empty() { own } else { indicators(info.get("subComponentOf").and_then(|p| p.as_str()).and_then(|p| comps.get(p))) };
        for key in keys {
            if !map.contains_key(&key) {
                let mut r = Map::new();
                r.insert("own".into(), Value::Object(Map::new()));
                r.insert("inside".into(), Value::Object(Map::new()));
                r.insert("attrs".into(), Value::Object(Map::new()));
                r.insert("contains".into(), Value::Array(vec![]));
                map.insert(key.clone(), Value::Object(r));
            }
            let rec = map.get_mut(&key).unwrap().as_object_mut().unwrap();
            for (prop, token) in RING_TOKENS {
                let inside = obj_entry(rec, "inside");
                let list = inside.entry(token.to_string()).or_insert_with(|| Value::Array(vec![]));
                uniq_push(list, prop);
                let inline = obj_entry(rec, "inline");
                obj_entry(inline, "").insert(prop.to_string(), Value::String(token.to_string()));
            }
        }
    }
}

/// The part data from the rendered catalog's markup: `buildPartData` after
/// the render.
pub fn part_data_of(project: &ThemeProject, cli_root: &Path, markup: &str, css: &str, tokens: &HashSet<String>, items: usize) -> Value {
    let targets = targets_of(project);
    let at = markup.find("<div data-astryx-open-layers=");
    let decls = declarations(css);
    let (mut map, mut pairs) = walk_markup(at.map(|a| &markup[..a]).unwrap_or(markup), &decls, tokens, &targets);
    if let Some(a) = at {
        let (lmap, lpairs) = walk_markup(&markup[a..], &decls, tokens, &targets);
        let added: Vec<String> = lmap.keys().filter(|k| !map.contains_key(*k)).cloned().collect();
        for k in &added {
            map.insert(k.clone(), lmap[k].clone());
        }
        for (k, rec) in &lmap {
            if added.contains(k) {
                continue;
            }
            let Some(page) = map.get_mut(k).and_then(|p| p.as_object_mut()) else { continue };
            if let Some(at) = rec.get("at").and_then(|a| a.as_object()) {
                for (prop, by_cond) in at {
                    for (cond, v) in by_cond.as_object().cloned().unwrap_or_default() {
                        if jsr::test(r"(?:^|,)aria-expanded=true\b", "", cond.split(' ').next().unwrap_or("")) {
                            let pat = obj_entry(page, "at");
                            let pp = obj_entry(pat, prop);
                            pp.entry(cond.clone()).or_insert(v);
                        }
                    }
                }
            }
        }
        let mut seen: HashSet<String> = pairs.iter().map(|x| crate::json::stringify(x, 0)).collect();
        for x in lpairs {
            let names = [x["text"].clone(), x["fg"]["target"].clone(), x["bg"]["target"].clone()];
            let hit = names.iter().any(|t| added.contains(&super::jsv::string(Some(t))));
            let key = crate::json::stringify(&x, 0);
            if hit && !seen.contains(&key) {
                seen.insert(key);
                pairs.push(x);
            }
        }
    }
    add_inline_state_paint(project, &mut map);
    add_indicator_rings(project, &mut map);
    let mut d = Map::new();
    d.insert("censusKey".into(), Value::String(census_key(cli_root)));
    d.insert("coreKey".into(), Value::String(project.core_key.clone()));
    d.insert("map".into(), Value::Object(map));
    d.insert("pairs".into(), Value::Array(pairs));
    d.insert("rendered".into(), Value::from(markup.matches("<section data-cat=").count()));
    d.insert("items".into(), Value::from(items));
    Value::Object(d)
}

/// `project.core.tokenDefaults`: Core's theme module's token defaults.
pub fn token_defaults(project: &ThemeProject) -> Map<String, Value> {
    project.token_defaults.get_or_init(|| read_token_defaults(project)).clone()
}

fn read_token_defaults(project: &ThemeProject) -> Map<String, Value> {
    crate::js::live::with_live(|s| {
        let Ok(ns) = s.import(&project.theme_file, &crate::js::ImportOptions::default()) else { return Map::new() };
        let td = s.get(&ns, "tokenDefaults");
        if td.is_null_or_undefined() {
            return Map::new();
        }
        s.to_value(&td).ok().and_then(|v| v.as_object().cloned()).unwrap_or_default()
    })
}

/// `/^\s*<svg\b/i.test(after)`, read from the start alone.
fn starts_with_svg(after: &str) -> bool {
    let t = after.trim_start_matches(jsr::is_ws);
    let b = t.as_bytes();
    b.len() >= 4 && b[..4].eq_ignore_ascii_case(b"<svg") && b.get(4).map(|c| !(c.is_ascii_alphanumeric() || *c == b'_')).unwrap_or(true)
}

// ---- the render (renderGenerated) and the cache (partData) ----

/// How long the editor's own pages may take to render: three times a page's.
const EDITOR_RENDER_MS: u64 = 3 * 60_000;
/// The file in a render folder that names the process that made it.
const RENDER_OWNER: &str = ".astryx-render-owner.json";

/// Six base-36 letters, as `Math.random().toString(36).slice(2, 8)` gives.
pub fn random_suffix() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    let mut n = h.finish();
    let mut tag = String::new();
    for _ in 0..6 {
        tag.push(char::from_digit((n % 36) as u32, 36).unwrap());
        n /= 36;
    }
    tag
}

/// `RUN`: one name per process, so two commands at once never share a folder.
fn run_name() -> String {
    thread_local! {
        static RUN: String = {
            use std::hash::{BuildHasher, Hasher};
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
            let mut n = h.finish();
            let mut tag = String::new();
            for _ in 0..6 {
                tag.push(char::from_digit((n % 36) as u32, 36).unwrap());
                n /= 36;
            }
            format!("{}-{tag}", std::process::id())
        };
    }
    RUN.with(|r| r.clone())
}

/// `renderDir(project)`.
pub fn render_dir(project: &ThemeProject) -> std::path::PathBuf {
    project.cwd.join("themes").join(format!(".astryx-render-{}", run_name()))
}

thread_local! {
    /// The renders of this process running now, which share its folder.
    static IN_FLIGHT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `processSpace()`: the host and the pid namespace.
fn process_space() -> String {
    let ns = std::fs::read_link("/proc/self/ns/pid").map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").map(|h| h.trim_end_matches('\n').to_string()).unwrap_or_default();
    format!("{host}\0{ns}")
}

/// `renderOwnerGone(dir, pid)`.
fn render_owner_gone(dir: &Path, pid: i64) -> bool {
    let Some(owner) = std::fs::read_to_string(dir.join(RENDER_OWNER)).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { return false };
    if owner.get("space").and_then(|s| s.as_str()) != Some(process_space().as_str()) || owner.get("pid").and_then(|p| p.as_i64()) != Some(pid) {
        return false;
    }
    unsafe { libc::kill(pid as i32, 0) != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) }
}

/// `sweepRenders(themes)`: render folders a stopped command left.
fn sweep_renders(themes: &Path) {
    let Ok(rd) = std::fs::read_dir(themes) else { return };
    let me = std::process::id() as i64;
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        let Some(g) = jsr::exec(r"^\.astryx-render-(\d+)-[a-z0-9]+$", "", &n) else { continue };
        let pid: i64 = g[1].as_deref().unwrap_or("0").parse().unwrap_or(0);
        if pid == me {
            continue;
        }
        let p = themes.join(&n);
        let Ok(st) = std::fs::symlink_metadata(&p) else { continue };
        if !st.is_dir() {
            continue;
        }
        let age_ms = st.modified().ok().and_then(|m| std::time::SystemTime::now().duration_since(m).ok()).map(|d| d.as_millis()).unwrap_or(0);
        if !render_owner_gone(&p, pid) && age_ms < 10 * 60_000 {
            continue;
        }
        let _ = std::fs::remove_dir_all(&p);
    }
}

/// `removeEmptyFolder(dir, {deep: true})`: the folder and, inside it first,
/// every folder left empty; a folder with a file in it stays.
fn remove_empty_folder(dir: &Path) -> bool {
    let Ok(st) = std::fs::symlink_metadata(dir) else { return false };
    if !st.is_dir() {
        return false;
    }
    let mut empty = true;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let is_dir = std::fs::symlink_metadata(&p).map(|m| m.is_dir()).unwrap_or(false);
            if !(is_dir && remove_empty_folder(&p)) {
                empty = false;
            }
        }
    }
    empty && std::fs::remove_dir(dir).is_ok()
}

/// `renderGenerated(project, file, source, extra, opts)`: the page's HTML
/// and its markup (the body, without the embedded source block).
pub fn render_generated(project: &ThemeProject, file: &str, source: &str, open_layers: bool) -> R<(String, String)> {
    render_generated_with(project, file, source, &[], open_layers)
}

/// [`render_generated`] with `extra`: files written beside the page, each
/// a name inside the render folder and its text.
pub fn render_generated_with(project: &ThemeProject, file: &str, source: &str, extra: &[(String, String)], open_layers: bool) -> R<(String, String)> {
    let dir = render_dir(project);
    let themes = dir.parent().unwrap().to_path_buf();
    sweep_renders(&themes);
    let made_themes = !themes.exists()
        || std::fs::read_dir(&themes)
            .map(|rd| {
                let names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
                !names.is_empty() && names.iter().all(|n| n.starts_with(".astryx-render-"))
            })
            .unwrap_or(false);
    let _ = std::fs::create_dir_all(&dir);
    let entry = dir.join(file);
    IN_FLIGHT.with(|c| c.set(c.get() + 1));
    let result = (|| -> R<(String, String)> {
        let _ = std::fs::write(dir.join(RENDER_OWNER), format!("{}\n", serde_json::json!({"pid": std::process::id(), "space": process_space()})));
        let stripped = crate::commands::template::source::replace_demo_media(source, "").map(|(s, _)| s).unwrap_or_else(|_| source.to_string());
        let _ = std::fs::write(&entry, stripped);
        for (name, text) in extra {
            let at = dir.join(name);
            if let Some(parent) = at.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&at, text);
        }
        let entry_s = super::project::s(&entry);
        let page = render_page_of(&entry_s, file, open_layers, &super::project::s(&project.cwd));
        let page = match page {
            Ok(p) => p,
            Err(e) => {
                let missing = e.code == "ERR_RENDER_MISSING_DEPENDENCY";
                let slow = e.code == "ERR_RENDER_TIMEOUT";
                let message = if slow {
                    format!("The components did not finish rendering within {} seconds, so the render was stopped. The theme files are written; only its pages were not rendered. The machine may be busy: run show again when it is less loaded.", EDITOR_RENDER_MS / 1000)
                } else {
                    format!(
                        "Could not render the components with this project's React: {}{}",
                        e.message,
                        if missing { " The theme command renders components on the server, so react and react-dom must be installed." } else { "" }
                    )
                };
                let suggestions = if missing { vec![super::err::sugg(super::project::install_line(&project.cwd, &["react".into(), "react-dom".into()]), "install them")] } else { vec![] };
                return Err(super::err::aerr(message, suggestions, if missing { "ERR_RENDER_MISSING_DEPENDENCY" } else { "ERR_RENDER_FAILED" }));
            }
        };
        let base = dir.file_name().unwrap().to_string_lossy().to_string();
        let html = page.html.split(base.as_str()).collect::<Vec<_>>().join(".astryx-render");
        let body = match html.find("<body>") {
            Some(i) => &html[i + 6..],
            None => &html[..],
        };
        let markup = match body.find("<script type=") {
            Some(e) => body[..e].to_string(),
            None => body.to_string(),
        };
        Ok((html, markup))
    })();
    let _ = std::fs::remove_file(&entry);
    for (name, _) in extra {
        let _ = std::fs::remove_file(dir.join(name));
    }
    let left = IN_FLIGHT.with(|c| {
        c.set(c.get() - 1);
        c.get()
    });
    if left == 0 {
        let _ = std::fs::remove_file(dir.join(RENDER_OWNER));
    }
    remove_empty_folder(if made_themes { &themes } else { &dir });
    result
}

/// `renderPage(entry, {markupOnly, leaveLargeStyleAssets, openLayers})`:
/// the page without its script.
fn render_page_of(entry: &str, file: &str, open_layers: bool, cwd: &str) -> Result<crate::commands::experimental::render::render_page::Rendered, crate::commands::experimental::render::page::RenderError> {
    use crate::commands::experimental::render::{page, render_page, worker};
    use crate::discovery::nodepath as np;
    let dir = np::dirname(entry);
    let served = if crate::discovery::release::run_choice(&dir).in_project {
        None
    } else {
        crate::discovery::paths::require_core_dir(&dir).ok().map(|d| page::Served { dir: d, integrations: vec![] })
    };
    let root = render_page::project_of(&dir).unwrap_or_else(|| dir.clone());
    let title = jsr::replace(r"\.[^.]+$", "", file, "");
    let msg = worker::run_worker_with(entry, &root, served.as_ref(), EDITOR_RENDER_MS, None, open_layers)?;
    // (renderPage is given no version: the page names no CLI release.)
    let opts = render_page::Options { title: Some(&title), version: None, served: served.as_ref(), output: None, cwd, cut_font_faces: false, keep_class_names: false, markup_only: true };
    render_page::render_page(entry, &opts, msg)
}

/// `buildPartData(project)`.
pub fn build_part_data(project: &ThemeProject) -> R<Value> {
    let (items, imports) = super::catalog::catalog_items(project);
    let mut all = items;
    all.push(super::catalog::Item { name: "sample-page".into(), label: String::new(), tree: super::catalog::sample_page() });
    let source = super::catalog::page_source(&all, &imports, "catalog", "", "");
    let (_, markup) = render_generated(project, "catalog.mjs", &source, true)?;
    let css = core_stylesheet(project).unwrap_or_default();
    let tokens: HashSet<String> = token_defaults(project).keys().cloned().collect();
    let cli = crate::cli::env::cli_root();
    Ok(part_data_of(project, &cli, &markup, &css, &tokens, all.len()))
}

/// Core's stylesheet (`@astryxdesign/core/astryx.css` as the app resolves it).
fn core_stylesheet(project: &ThemeProject) -> Option<String> {
    let from = super::project::s(&project.cwd.join("package.json"));
    let file = crate::commands::experimental::render::page::resolve_served("@astryxdesign/core/astryx.css", &from, None)?;
    std::fs::read_to_string(file).ok()
}

/// `partData(project)`: from the cache, or built and written there.
pub fn part_data(project: &ThemeProject) -> R<Value> {
    let Some(cache) = &project.cache_dir else { return build_part_data(project) };
    let file = cache.join("parts.json");
    if let Some(cached) = std::fs::read_to_string(&file).ok().and_then(|t| crate::js::jsonparse::parse(&t).ok()) {
        let cli = crate::cli::env::cli_root();
        let ok = cached.get("censusKey").and_then(|v| v.as_str()) == Some(census_key(&cli).as_str())
            && cached.get("coreKey").and_then(|v| v.as_str()) == Some(project.core_key.as_str())
            && cached.get("map").and_then(|m| m.as_object()).map(|m| m.values().all(|v| v.is_object())).unwrap_or(false)
            && cached.get("pairs").map(|p| p.is_array()).unwrap_or(false);
        if ok {
            return Ok(cached);
        }
    }
    let data = build_part_data(project)?;
    if std::fs::create_dir_all(cache).is_ok() {
        let part = cache.join(format!("parts.json.{}", run_name()));
        if std::fs::write(&part, crate::json::stringify(&data, 0)).is_ok() {
            let _ = std::fs::rename(&part, &file);
        }
    }
    Ok(data)
}

/// `addCensusStates(project, parts)`: each `name=name` condition a part's own
/// element is marked with that its doc does not list, less its visual props,
/// joins the part's states.
pub fn add_census_states(project: &ThemeProject, parts: &Value) {
    let Some(map) = parts.get("map").and_then(|m| m.as_object()) else { return };
    let mut named: Vec<(String, Vec<String>)> = vec![];
    for (part, rec) in map {
        let mut found: Vec<String> = vec![];
        let attrs = rec.get("attrs").and_then(|a| a.as_object());
        for by_cond in rec.get("at").and_then(|a| a.as_object()).map(|m| m.values().cloned().collect::<Vec<_>>()).unwrap_or_default() {
            for cond in by_cond.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default() {
                let first = jsr::split(r"\s", "", &cond).into_iter().next().unwrap_or_default();
                for pair in first.split(',') {
                    if let Some(name) = jsr::group(r"^([a-z][\w-]*)=\1$", "", pair, 1) {
                        if attrs.map(|a| a.contains_key(&name)).unwrap_or(false) && !found.contains(&name) {
                            found.push(name);
                        }
                    }
                }
            }
        }
        if !found.is_empty() {
            named.push((part.clone(), found));
        }
    }
    let mut targets = project.targets.borrow_mut();
    let mut census = project.census_states.borrow_mut();
    for (part, names) in named {
        let Some(t) = targets.iter_mut().find(|t| t["key"].as_str() == Some(part.as_str())) else { continue };
        let props: Vec<String> = t["props"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
        for name in names {
            let has = t["states"].as_array().map(|a| a.iter().any(|v| v.as_str() == Some(name.as_str()))).unwrap_or(false);
            if !props.contains(&name) && !has {
                if let Some(a) = t.get_mut("states").and_then(|v| v.as_array_mut()) {
                    a.push(Value::String(name.clone()));
                }
                let seen = census.entry(part.clone()).or_default();
                if !seen.contains(&name) {
                    seen.push(name);
                }
            }
        }
    }
}

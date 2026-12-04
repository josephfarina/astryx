//! Port of the catalog the part data is read from: `demoProps`,
//! `catalogVariants` and `catalogItems` (`_parts.mjs`), and `pageSource`
//! and `elementNames` (`_catalog.mjs`). The trees are the shape of a
//! component doc's playground defaults (`{__element, props, children}`).

use super::cache::{literals, ThemeProject};
use super::jsr;
use super::jsv::{as_obj, is_undef, json_view, present, string};
use super::tables;
use crate::json::{Map, Value};

const LIFECYCLE_FLAGS: [&str; 5] = ["isDisabled", "isOpen", "isDefaultOpen", "hasAutoFocus", "isHidden"];

fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

fn sample_source() -> Value {
    let mut m = Map::new();
    m.insert("__code".into(), s("SAMPLE_SOURCE"));
    Value::Object(m)
}

/// `SAMPLE_PAGE`.
pub fn sample_page() -> Value {
    tables::data()["catalog"]["samplePage"].clone()
}

/// `sampleOf(name, type)`: None is undefined.
fn sample_of(name: &str, ty: &str) -> Option<Value> {
    if ty.contains("=>") {
        return None;
    }
    let t: Vec<String> = ty.split('|').map(|x| jsr::trim(x).to_string()).filter(|x| x != "null" && x != "undefined").collect();
    let t = t.join(" | ");
    if t == "string" || jsr::test("ReactNode$", "", &t) {
        return Some(s(name));
    }
    if t == "boolean" {
        return Some(Value::Bool(false));
    }
    if t == "number" {
        return Some(Value::from(1));
    }
    if jsr::test(r"^SearchSource\b", "", &t) {
        return Some(sample_source());
    }
    let words = literals(&t);
    if let Some(w) = words.first() {
        return Some(s(w));
    }
    if jsr::test(r"^\d+(\s*\|\s*\d+)*$", "", &t) {
        return Some(crate::json::num(js_number(t.split('|').next().unwrap_or(""))));
    }
    if t == "ISODateString" {
        return Some(s("2026-01-12"));
    }
    if t == "DateRange" {
        let mut m = Map::new();
        m.insert("start".into(), s("2026-01-12"));
        m.insert("end".into(), s("2026-01-16"));
        return Some(Value::Object(m));
    }
    if jsr::test(r"(^|\|)\s*null\s*(\||$)", "", ty) {
        return Some(Value::Null);
    }
    None
}

/// `Number(text)`.
pub fn js_number(text: &str) -> f64 {
    let t = jsr::trim(text);
    if t.is_empty() {
        return 0.0;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

fn prop<'a>(info: &'a Value, name: &str) -> Option<&'a Value> {
    present(info.get("props").and_then(|p| p.get(name)))
}

fn prop_type(info: &Value, name: &str) -> Option<String> {
    prop(info, name).map(|p| string(p.get("type")))
}

fn slots0(d: &Value) -> Option<Value> {
    d.get("slots").and_then(|x| x.as_array()).and_then(|a| a.first()).filter(|x| !is_undef(Some(x))).cloned()
}

/// `slotItems(slot, selected)`.
fn slot_items(slot: &Value, selected: Option<&Value>) -> Value {
    let selected = match selected {
        Some(Value::Array(a)) => a.first(),
        other => other,
    };
    let sel_str = selected.and_then(|v| v.as_str());
    Value::Array(
        (1..=3)
            .map(|i| {
                let mut props = as_obj(slot.get("props")).cloned().unwrap_or_default();
                if let Some(Value::String(l)) = props.get("label").cloned() {
                    props.insert("label".into(), s(&format!("{l} {i}")));
                }
                if props.contains_key("value") || sel_str.is_some() {
                    let v = if i == 1 && sel_str.is_some() {
                        s(sel_str.unwrap())
                    } else {
                        let base = match present(props.get("value")) {
                            Some(v) => string(Some(v)),
                            None => "item".into(),
                        };
                        s(&format!("{base}-{i}"))
                    };
                    props.insert("value".into(), v);
                }
                let mut out = slot.as_object().cloned().unwrap_or_default();
                out.insert("props".into(), Value::Object(props));
                Value::Object(out)
            })
            .collect(),
    )
}

/// `isItemOf(project, name)`.
fn is_item_of(project: &ThemeProject, name: &str) -> bool {
    let comps = project.components();
    let Some(parent) = comps.get(name).and_then(|c| c.get("subComponentOf")).and_then(|p| p.as_str()) else { return false };
    let slots = comps.get(parent).and_then(|c| prop(c, "children")).and_then(|c| c.get("slots")).and_then(|s| s.as_array()).cloned().unwrap_or_default();
    slots.iter().any(|s| s.get("__element").and_then(|e| e.as_str()) == Some(name))
}

fn has_defaults(info: &Value) -> bool {
    matches!(present(info.get("defaults")), Some(Value::Object(m)) if !m.contains_key("__js")) || matches!(present(info.get("defaults")), Some(Value::Array(_)))
}

/// `needsParent(project, name)`.
pub fn needs_parent(project: &ThemeProject, name: &str) -> bool {
    let Some(info) = project.components().get(name) else { return false };
    let Some(parent) = info.get("subComponentOf").and_then(|p| p.as_str()) else { return false };
    if is_item_of(project, name) {
        return true;
    }
    !has_defaults(info) && name.starts_with(parent) && name != parent
}

/// `{...value}` for an object (an array spreads its indices).
fn spread(v: &Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m.clone(),
        Value::Array(a) => a.iter().enumerate().map(|(i, x)| (i.to_string(), x.clone())).collect(),
        _ => Map::new(),
    }
}

/// `demoProps(project, name)`.
pub fn demo_props(project: &ThemeProject, name: &str) -> Option<Map<String, Value>> {
    let comps = project.components();
    let info = comps.get(name)?;
    let given: Option<Map<String, Value>> = if has_defaults(info) { Some(spread(present(info.get("defaults")).unwrap())) } else { None };
    let props_doc: Map<String, Value> = as_obj(info.get("props")).cloned().unwrap_or_default();
    if given.is_none() && (!jsr::test("^[A-Z]", "", name) || info["targets"].as_array().map(|a| a.is_empty()).unwrap_or(true) || props_doc.is_empty() || needs_parent(project, name)) {
        return None;
    }
    let had_given = given.is_some();
    let mut props = given.unwrap_or_default();
    if had_given {
        for (p, d) in &props_doc {
            if props.contains_key(p) || jsr::test("^on[A-Z]", "", p) || p == "children" {
                continue;
            }
            let ty = string(d.get("type"));
            if d.get("required") != Some(&Value::Bool(true)) && !jsr::test(r"^SearchSource\b", "", &ty) {
                continue;
            }
            if let Some(v) = slots0(d).or_else(|| sample_of(name, &ty)) {
                props.insert(p.clone(), v);
            }
        }
    } else {
        for (p, d) in &props_doc {
            if d.get("required") != Some(&Value::Bool(true)) || jsr::test("^on[A-Z]", "", p) {
                continue;
            }
            let ty = string(d.get("type"));
            if p == "children" && d.get("slots").and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false) {
                continue;
            }
            let v = slots0(d).filter(|x| !x.is_null()).or_else(|| sample_of(name, &ty).filter(|x| !x.is_null())).or_else(|| if jsr::test(r"(^|\|)\s*null\s*($|\|)", "", &ty) { Some(Value::Null) } else { None });
            match v {
                None => return None,
                Some(v) => {
                    props.insert(p.clone(), v);
                }
            }
        }
    }
    let kids = props_doc.get("children").filter(|k| !is_undef(Some(k)));
    let kids_required = kids.map(|k| k.get("required") == Some(&Value::Bool(true))).unwrap_or(false);
    let kids_slots = kids.and_then(|k| k.get("slots")).and_then(|s| s.as_array()).cloned().unwrap_or_default();
    let parent_item = match info.get("subComponentOf").and_then(|p| p.as_str()) {
        Some(parent) if kids_required && kids_slots.is_empty() => Some(format!("{parent}Item")),
        _ => None,
    };
    let slot: Option<Value> = kids_slots.first().filter(|x| !is_undef(Some(x))).cloned().or_else(|| {
        let pi = parent_item.as_ref()?;
        comps.get(pi).and_then(|c| prop(c, "label"))?;
        let mut m = Map::new();
        m.insert("__element".into(), s(pi));
        let mut pp = Map::new();
        pp.insert("label".into(), s("Item"));
        m.insert("props".into(), Value::Object(pp));
        Some(Value::Object(m))
    });
    if !props.contains_key("children") && kids.is_some() {
        if let Some(slot) = &slot {
            if let Some(el) = slot.get("__element").and_then(|e| e.as_str()).filter(|e| !e.is_empty()) {
                if kids_required || el.starts_with(name) {
                    let slot_value = present(slot.get("props").and_then(|p| p.get("value")));
                    if prop(info, "value").is_some() && !props.contains_key("value") && slot_value.is_some() {
                        let first = format!("{}-1", string(slot_value));
                        let is_list = jsr::test(r"\[\]\s*$", "", &prop_type(info, "value").map(|t| if t == "undefined" { String::new() } else { t }).unwrap_or_default());
                        props.insert("value".into(), if is_list { Value::Array(vec![s(&first)]) } else { s(&first) });
                    }
                    let mut children = slot_items(slot, props.get("value"));
                    let icon_prop = comps.get(el).and_then(|c| as_obj(c.get("props"))).and_then(|ps| {
                        ps.iter().find(|(p, d)| jsr::test("^(icon|startIcon|leadingIcon)$", "", p) && jsr::test("IconType|IconName", "", &match present(d.get("type")) { Some(t) => string(Some(t)), None => String::new() })).map(|(p, _)| p.clone())
                    });
                    if let (Some(ip), Some(first)) = (icon_prop, children.as_array_mut().and_then(|a| a.first_mut())) {
                        let fp = first.get("props").cloned().unwrap_or(Value::Object(Map::new()));
                        if present(fp.get(&ip)).is_none() {
                            let mut np = spread(&fp);
                            np.insert(ip, s("check"));
                            first.as_object_mut().unwrap().insert("props".into(), Value::Object(np));
                        }
                    }
                    props.insert("children".into(), children);
                }
            }
        }
    }
    Some(props)
}

/// `{...a, ...b}`.
fn merged(a: &Map<String, Value>, b: &[(&str, Value)]) -> Map<String, Value> {
    let mut m = a.clone();
    for (k, v) in b {
        m.insert(k.to_string(), v.clone());
    }
    m
}

/// `catalogVariants(project, name, cap, opts)`: (label, props) each.
pub fn catalog_variants(project: &ThemeProject, name: &str, cap: usize, shown: bool) -> Vec<(String, Map<String, Value>)> {
    let comps = project.components();
    let info = &comps[name];
    let Some(own) = demo_props(project, name) else { return vec![] };
    let mut demo = own.clone();
    if prop(info, "hasAutoFocus").is_some() {
        demo.insert("hasAutoFocus".into(), Value::Bool(false));
    }
    if prop(info, "autoFocus").is_some() && super::jsv::truthy(own.get("autoFocus")) {
        demo.insert("autoFocus".into(), Value::Bool(false));
    }
    let opened = |d: &Map<String, Value>| -> Map<String, Value> {
        let mut m = d.clone();
        if !d.contains_key("isOpen") {
            m.insert("isOpen".into(), Value::Bool(true));
        }
        if prop(info, "label").is_some() && present(d.get("label")).is_none() {
            m.insert("label".into(), s(&format!("{name} example")));
        }
        m
    };
    let opens = info.get("opens") == Some(&Value::Bool(true));
    if opens && shown {
        return vec![(String::new(), opened(&demo))];
    }
    let base = if opens { opened(&demo) } else { demo };
    let targets = info["targets"].as_array().cloned().unwrap_or_default();
    let values: Map<String, Value> = targets.first().and_then(|t| as_obj(t.get("values"))).cloned().unwrap_or_default();
    let mut variants: Vec<(String, Map<String, Value>)> = vec![(String::new(), base.clone())];
    let number_union = |t: &str| jsr::test(r"^\s*\d+(\s*\|\s*\d+)*\s*$", "", t);
    for (p, vals) in &values {
        if jsr::test("^(size|density|elevation)$", "", p) || prop(info, p).is_none() || number_union(&match present(prop(info, p).unwrap().get("type")) { Some(t) => string(Some(t)), None => String::new() }) {
            continue;
        }
        for v in vals.as_array().cloned().unwrap_or_default() {
            let v = v.as_str().unwrap_or("").to_string();
            let vt = match present(prop(info, "value").and_then(|x| x.get("type"))) {
                Some(t) => string(Some(t)),
                None => String::new(),
            };
            let first_upper = v.chars().next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
            let rest: String = v.chars().skip(1).collect();
            let pattern = format!("{first_upper}{rest}$");
            let kind = vt.split('|').map(|x| jsr::trim(x).to_string()).find(|x| regress::Regex::new(&pattern).map(|r| r.find(x).is_some()).unwrap_or(false));
            let sample = kind.and_then(|k| sample_of(name, &k));
            let p_type = string(prop(info, p).and_then(|x| x.get("type")));
            let mut entries: Vec<(&str, Value)> = vec![(p.as_str(), if p_type.starts_with('{') {
                let mut m = Map::new();
                m.insert("type".into(), s(&v));
                Value::Object(m)
            } else {
                s(&v)
            })];
            if let Some(sv) = sample.filter(|x| !x.is_null()) {
                if jsr::test("^[a-z]", "", &v) {
                    entries.push(("value", sv));
                }
            }
            variants.push((v.clone(), merged(&base, &entries)));
        }
    }
    let mut states: Vec<String> = Vec::new();
    for t in &targets {
        for st in t.get("states").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            let st = string(Some(&st));
            if !states.contains(&st) {
                states.push(st);
            }
        }
    }
    let value_type = match present(prop(info, "value").and_then(|x| x.get("type"))) {
        Some(t) => string(Some(t)),
        None => String::new(),
    };
    if states.iter().any(|x| x == "checked") {
        for word in literals(&value_type) {
            if word != "true" && word != "false" {
                variants.push((word.clone(), merged(&base, &[("value", s(&word))])));
            }
        }
    }
    if states.iter().any(|x| x == "checked") && prop(info, "value").is_some() && value_type.starts_with("boolean") {
        let on = base.get("value") != Some(&Value::Bool(true));
        let mut entries: Vec<(&str, Value)> = vec![("value", Value::Bool(on))];
        if matches!(base.get("label"), Some(Value::String(_))) {
            entries.push(("label", s(if on { "On" } else { "Off" })));
        }
        variants.push((if on { "on" } else { "off" }.into(), merged(&base, &entries)));
    }
    if states.iter().any(|x| x == "disabled") && prop(info, "isDisabled").is_some() {
        variants.push(("disabled".into(), merged(&base, &[("isDisabled", Value::Bool(true))])));
    }
    for p in values.keys() {
        let ty = match prop(info, p).and_then(|x| present(x.get("type"))) {
            Some(t) => string(Some(t)),
            None => String::new(),
        };
        if !number_union(&ty) {
            continue;
        }
        for n in ty.split('|').map(js_number) {
            let same = base.get(p).and_then(|b| b.as_f64()) == Some(n);
            if !same {
                variants.push((format!("{p} {}", crate::json::js_number_to_string(n)), merged(&base, &[(p.as_str(), crate::json::num(n))])));
            }
        }
    }
    if let Some(ps) = as_obj(info.get("props")) {
        for (p, d) in ps {
            let ty = match present(d.get("type")) {
                Some(t) => string(Some(t)),
                None => String::new(),
            };
            if jsr::test("^(is|has)[A-Z]", "", p) && !LIFECYCLE_FLAGS.contains(&p.as_str()) && jsr::trim(&ty) == "boolean" && base.get(p) != Some(&Value::Bool(true)) {
                let mut entries: Vec<(&str, Value)> = vec![(p.as_str(), Value::Bool(true))];
                let needs = flag_needs(info, p, &base);
                for (k, v) in &needs {
                    entries.push((k.as_str(), v.clone()));
                }
                variants.push((p.clone(), merged(&base, &entries)));
            }
        }
    }
    variants.truncate(cap);
    variants
}

/// `flagNeeds(info, flag, base)`.
fn flag_needs(info: &Value, flag: &str, base: &Map<String, Value>) -> Vec<(String, Value)> {
    let Some(word) = jsr::group("^(?:is|has)([A-Z][a-z0-9]*)", "", flag, 1) else { return vec![] };
    let mut c = word.chars();
    let prop_name = match c.next() {
        Some(f) => format!("{}{}", f.to_lowercase(), c.collect::<String>()),
        None => String::new(),
    };
    let slot = prop(info, &prop_name).and_then(slots0);
    match slot {
        Some(slot) if !prop_name.is_empty() && prop_name != flag && present(base.get(&prop_name)).is_none() => vec![(prop_name, slot)],
        _ => vec![],
    }
}

/// One catalog item.
pub struct Item {
    pub name: String,
    pub label: String,
    pub tree: Value,
}

fn tree(name: &str, props: Map<String, Value>) -> Value {
    let mut m = Map::new();
    m.insert("__element".into(), s(name));
    m.insert("props".into(), Value::Object(props));
    Value::Object(m)
}

/// `elementNames(v)`.
pub fn element_names(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Array(a) => {
            for x in a {
                element_names(x, out);
            }
        }
        Value::Object(m) => {
            if let Some(Value::String(e)) = m.get("__element") {
                if !out.contains(e) {
                    out.push(e.clone());
                }
            }
            if let Some(Value::String(h)) = m.get("__plugin") {
                if !out.contains(h) {
                    out.push(h.clone());
                }
            }
            for x in m.values() {
                element_names(x, out);
            }
        }
        _ => {}
    }
}

/// `importPathOf(project, name)`.
pub fn import_path_of(project: &ThemeProject, name: &str) -> Option<String> {
    let spec = match project.components().get(name).and_then(|c| present(c.get("importPath"))).and_then(|x| x.as_str()) {
        Some(sp) => sp.to_string(),
        None => crate::discovery::component_discovery::resolve_import_path(project.core_dir.as_path(), name),
    };
    if spec.is_empty() || spec == "@astryxdesign/core" {
        None
    } else {
        Some(spec)
    }
}

/// `catalogItems(project)`: the items and their imports.
pub fn catalog_items(project: &ThemeProject) -> (Vec<Item>, Vec<(String, String)>) {
    let mut items = Vec::new();
    for name in project.components().keys() {
        for (label, props) in catalog_variants(project, name, 24, false) {
            items.push(Item { name: name.clone(), label, tree: tree(name, props) });
        }
    }
    for (name, info) in project.components() {
        let Some(mobile) = as_obj(info.get("mobile")) else { continue };
        let Some(demo) = demo_props(project, name) else { continue };
        let mut props = demo;
        for (k, v) in mobile {
            props.insert(k.clone(), v.clone());
        }
        items.push(Item { name: name.clone(), label: "mobile".into(), tree: tree(name, props) });
    }
    let mut names = Vec::new();
    let trees: Vec<Value> = items.iter().map(|i| i.tree.clone()).collect();
    element_names(&Value::Array(vec![Value::Array(trees), sample_page()]), &mut names);
    let mut imports = Vec::new();
    for n in names {
        if let Some(spec) = import_path_of(project, &n) {
            imports.push((n, spec));
        }
    }
    (items, imports)
}

fn js(v: &str) -> String {
    serde_json::to_string(v).unwrap()
}

/// `pageSource({items, imports, theme: null, layout})` for a page with no
/// theme.
pub fn page_source(items: &[Item], imports: &[(String, String)], layout: &str, title: &str, section: &str) -> String {
    let items: Vec<Value> = items
        .iter()
        .map(|it| {
            let mut m = Map::new();
            m.insert("name".into(), s(&it.name));
            m.insert("label".into(), s(&it.label));
            m.insert("tree".into(), it.tree.clone());
            Value::Object(m)
        })
        .collect();
    let imports: Vec<(String, Binding)> = imports.iter().map(|(n, sp)| (n.clone(), Binding::Spec(sp.clone()))).collect();
    page_source_of(&items, &imports, None, layout, title, section)
}

/// `Binding`: a module specifier bound to the export named like the
/// element, or a module and the export it is.
#[derive(Debug, Clone, PartialEq)]
pub enum Binding {
    Spec(String),
    Export { from: String, export: String },
}

impl Binding {
    /// `bindingFrom(b)`.
    pub fn from(&self) -> &str {
        match self {
            Binding::Spec(s) => s,
            Binding::Export { from, .. } => from,
        }
    }
}

/// A page's theme: its module and css as import specifiers relative to the
/// page, and its mode (`system`, `light` or `dark`).
#[derive(Debug, Clone)]
pub struct PageTheme {
    pub module: String,
    pub css: Vec<String>,
    pub mode: String,
}

/// `pageSource({items, imports, theme, layout, title, section})`: each item
/// as the JS object it is (`CatalogItem`, key order kept).
pub fn page_source_of(items: &[Value], imports: &[(String, Binding)], theme: Option<&PageTheme>, layout: &str, title: &str, section: &str) -> String {
    let mut by_module: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for (name, b) in imports {
        let exp = match b {
            Binding::Spec(_) => name.clone(),
            Binding::Export { export, .. } => export.clone(),
        };
        match by_module.iter_mut().find(|(sp, _)| sp == b.from()) {
            Some((_, l)) => l.push((name.clone(), exp)),
            None => by_module.push((b.from().to_string(), vec![(name.clone(), exp)])),
        }
    }
    let mut lines: Vec<String> = vec![
        "// Generated by astryx experimental theme. It is rebuilt on every run.".into(),
        "import * as React from 'react';".into(),
        "import {renderToStaticMarkup} from 'react-dom/server';".into(),
    ];
    if let Some(t) = theme {
        lines.push("import {Theme} from '@astryxdesign/core/theme';".into());
        lines.push(format!("import * as ThemeModule from {};", js(&t.module)));
        for c in &t.css {
            lines.push(format!("import {};", js(c)));
        }
    }
    let mut entries = Vec::new();
    for (i, (spec, names)) in by_module.iter().enumerate() {
        lines.push(format!("import * as M{i} from {};", js(spec)));
        for (n, exp) in names {
            entries.push(format!("{}: M{i}[{}]", js(n), js(exp)));
        }
    }
    lines.push(format!("const C = {{{}}};", entries.join(", ")));
    for l in PAGE_HEAD {
        lines.push(l.to_string());
    }
    let cat = &tables::data()["catalog"];
    lines.push(format!("const SAMPLE_ITEMS = {};", crate::json::stringify(&cat["sampleSearchItems"], 0)));
    for l in PAGE_SAMPLE {
        lines.push(l.to_string());
    }
    lines.push(format!("const ITEMS = {};", crate::json::stringify(&json_view(&Value::Array(items.to_vec())), 0)));
    lines.push(if theme.is_some() {
        "const theme = Object.values(ThemeModule).find(v => v && typeof v === \"object\" && typeof v.name === \"string\");".into()
    } else {
        "const theme = null;".into()
    });
    lines.push(format!("const MODE = {};", js(theme.map(|t| t.mode.as_str()).unwrap_or("light"))));
    lines.push(PAGE_HTML.replace("__LAYER_GLOBAL__", &js(cat["layerGlobal"].as_str().unwrap())));
    lines.push(PAGE_MODES.into());
    lines.push(format!("const LAYOUT = {};", js(layout)));
    for f in cat["pageFunctions"].as_array().unwrap() {
        lines.push(f.as_str().unwrap().to_string());
    }
    lines.push(format!("const SECTION = {};", js(section)));
    lines.push(format!("const TITLE = {};", js(title)));
    lines.push(format!("const SHEET_CSS = {};", js(cat["sheetCss"].as_str().unwrap())));
    lines.push(cat["pageBody"].as_str().unwrap().to_string());
    format!("{}\n", lines.join("\n"))
}

const PAGE_HEAD: [&str; 7] = [
    "const noop = () => {};",
    "const HANDLERS = [\"onChange\", \"onClick\", \"onDismiss\", \"onOpenChange\", \"onSelect\", \"onValueChange\"];",
    "const isEl = v => Boolean(v && typeof v === \"object\" && !Array.isArray(v) && v.__element);",
    "function el(v) { if (Array.isArray(v)) return v.map(el); if (v && typeof v === \"object\" && v.__element) { const T = C[v.__element] ?? (/^[a-z][a-z0-9]*$/.test(v.__element) ? v.__element : null); if (!T) return null; const props = fix(v.props ?? {}); if (props.plugins && Object.values(props.plugins).some(isPlugin)) return React.createElement(Plugged, {T, props}); return React.createElement(T, props, ...[].concat(v.children ?? []).map(el)); } return v; }",
    "const isPlugin = v => Boolean(v && typeof v === \"object\" && typeof v.__plugin === \"string\");",
    "const PLUGIN_CONFIG = {useTableSelection: (spec, props) => ({getIsItemSelected: item => (spec.selected ?? []).includes(String(item[props.idKey ?? \"id\"])), onSelectItem: noop, onSelectAll: noop, getIsAllSelected: () => false, getIsIndeterminate: () => (spec.selected ?? []).length > 0}), useTableSortable: spec => ({sort: spec.sort ?? [], onSortChange: noop})};",
    "function Plugged({T, props}) { const plugins = {}; for (const [k, spec] of Object.entries(props.plugins)) plugins[k] = isPlugin(spec) && C[spec.__plugin] && PLUGIN_CONFIG[spec.__plugin] ? C[spec.__plugin](PLUGIN_CONFIG[spec.__plugin](spec, props)) : spec; return React.createElement(T, {...props, plugins}); }",
];

const PAGE_SAMPLE: [&str; 2] = [
    "const SAMPLE_SOURCE = {search: q => SAMPLE_ITEMS.filter(i => i.label.toLowerCase().includes(String(q).toLowerCase())), bootstrap: () => SAMPLE_ITEMS, cancel: () => {}};",
    "function fix(p) { const o = {}; for (const [k, v] of Object.entries(p)) o[k] = v && typeof v === \"object\" && v.__code === \"SAMPLE_SOURCE\" ? SAMPLE_SOURCE : isEl(v) || (Array.isArray(v) && v.some(isEl)) ? el(v) : v; for (const k of HANDLERS) if (!(k in o)) o[k] = noop; return o; }",
];

const PAGE_HTML: &str = "function html(tree, mode = MODE, open = false) { try { const node = el(tree); const whole = theme ? React.createElement(Theme, {theme, mode}, node) : node; const markup = renderToStaticMarkup(whole); const layered = markup.includes('<template></template>'); if (open === 'ifOpen' && !layered) return null; const mounted = open === 'mounted' || open === true && !layered || !open && markup.includes(' inert=\"\"'); const draw = (open && layered) || mounted ? globalThis[__LAYER_GLOBAL__] : null; return draw ? draw(whole, mounted ? 'mounted' : open === 'ifOpen') : markup; } catch { return null; } }";

const PAGE_MODES: &str = "function modes(tree, open) { if (!theme || MODE !== \"system\") { const one = html(tree, MODE, open); return one == null ? null : {one}; } const light = html(tree, \"light\", open); const dark = html(tree, \"dark\", open); if (light == null && dark == null) return null; return light === dark ? {one: light} : {light: light ?? \"\", dark: dark ?? \"\"}; }";

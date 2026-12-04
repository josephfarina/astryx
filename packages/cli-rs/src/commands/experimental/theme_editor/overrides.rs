//! `findOverrides(cssText, theme)` (`_settings.mjs`) and the filter
//! `buildThemeSteps` puts on what it finds: a plain part setting a more
//! specific rule of the built stylesheet beats, which the build repeats on
//! that rule.

use super::compile::js::Obj;
use super::jsr;
use super::names::kebab;
use crate::commands::theme_build::css_data::covers_property;
use crate::json::Value;
use std::path::Path;

/// One setting a more specific rule beats.
#[derive(Debug, Clone)]
pub struct Override {
    pub target: String,
    pub key: String,
    pub prop: String,
    pub value: Value,
    pub state: Option<String>,
    pub mode: Option<&'static str>,
}

/// `styleKeyOf(key)`.
pub fn style_key_of(key: &str) -> String {
    if key == "base" {
        return key.into();
    }
    let mut parts: Vec<String> = key.split('+').map(|p| if p.contains(':') { p.to_string() } else { format!("{p}:{p}") }).collect();
    parts.sort();
    parts.join("+")
}

/// A selector's text with every group that starts with `open` taken out.
fn without_group(text: &str, open: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if text[i..].starts_with(open) {
            let mut depth = 0;
            let mut j = i + open.len() - 1;
            while j < b.len() {
                if b[j] == b'(' {
                    depth += 1;
                } else if b[j] == b')' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                j += 1;
            }
            i = j + 1;
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// `schemeBlocks(cssText)`: [start, end, mode] spans of the text.
fn scheme_blocks(css: &str) -> Vec<(usize, usize, &'static str)> {
    let re = jsr::re(r"@media\s*\(prefers-color-scheme:\s*(light|dark)\)\s*\{", "g");
    let b = css.as_bytes();
    let mut out = vec![];
    for m in re.find_iter(css) {
        let mode = if css[m.group(1).unwrap()].starts_with('l') { "light" } else { "dark" };
        let mut depth = 1;
        let mut i = m.end();
        while i < b.len() && depth > 0 {
            if b[i] == b'{' {
                depth += 1;
            } else if b[i] == b'}' {
                depth -= 1;
            }
            i += 1;
        }
        out.push((m.start(), i, mode));
    }
    out
}

/// `scopeMode(scope)`.
fn scope_mode(scope: &str) -> Option<&'static str> {
    let text = without_group(scope, ":not(");
    let mut modes: Vec<String> = vec![];
    for alt in text.split(',') {
        if let Some(m) = jsr::match_all(r#"\[data-(?:theme|astryx-scheme|astryx-media)="(light|dark)"\]"#, "g", alt).last() {
            let v = m[1].clone().unwrap_or_default();
            if !modes.contains(&v) {
                modes.push(v);
            }
        }
    }
    match modes.as_slice() {
        [m] if m == "light" => Some("light"),
        [m] if m == "dark" => Some("dark"),
        _ => None,
    }
}

struct VariantRule {
    attrs: Vec<(String, String)>,
    state: Option<String>,
    declared: Vec<String>,
    mode: Option<&'static str>,
}

/// `variantRules(cssText, target)`.
fn variant_rules(css: &str, target: &str) -> Vec<VariantRule> {
    let blocks = scheme_blocks(css);
    let re = jsr::re(&format!(r#"\.astryx-{}((?:\[data-[a-z-]+="[^"]*"\])+)([^{{}}]*)\{{([^}}]*)\}}"#, target.replace('-', r"\-")), "g");
    let mut out = vec![];
    for m in re.find_iter(css) {
        let g = |i: usize| m.group(i).map(|r| &css[r]).unwrap_or("");
        let rest = without_group(g(2), ":where(");
        if !jsr::test(r"^\)?(?::[a-z-]+)*\)?\s*$", "", &rest) {
            continue;
        }
        let pseudo: Vec<String> = jsr::match_all(":[a-z-]+", "g", &rest).into_iter().filter_map(|x| x[0].clone()).collect();
        if pseudo.len() > 1 {
            continue;
        }
        let at = m.start();
        out.push(VariantRule {
            attrs: jsr::match_all(r#"\[data-([a-z-]+)="([^"]*)"\]"#, "g", g(1)).into_iter().map(|a| (a[1].clone().unwrap_or_default(), a[2].clone().unwrap_or_default())).collect(),
            state: pseudo.first().cloned(),
            declared: jsr::match_all(r"(?:^|[;\s])([a-z-]+)\s*:", "g", g(3)).into_iter().filter_map(|d| d[1].clone()).collect(),
            mode: blocks.iter().find(|(s, e, _)| at > *s && at < *e).map(|b| b.2).or_else(|| scope_mode(g(2))),
        });
    }
    out
}

fn same_property(a: &str, b: &str) -> bool {
    let (x, y) = (kebab(a), kebab(b));
    x == y || covers_property(&x, &y) || covers_property(&y, &x)
}

/// `findOverrides(cssText, theme)`.
pub fn find_overrides(css: &str, theme: &Value) -> Vec<Override> {
    let mut extra = vec![];
    for (target, keys) in theme.get("components").and_then(|c| c.as_object()).cloned().unwrap_or_default() {
        let Some(keys) = keys.as_object() else { continue };
        let Some(base) = keys.get("base").and_then(|b| b.as_object()) else { continue };
        let rules = variant_rules(css, &target);
        if rules.is_empty() {
            continue;
        }
        let key_of = |attrs: &[(String, String)]| -> String {
            let key = attrs.iter().map(|(k, v)| if k == v { k.clone() } else { format!("{k}:{v}") }).collect::<Vec<_>>().join("+");
            keys.keys().find(|k| style_key_of(k) == style_key_of(&key)).cloned().unwrap_or(key)
        };
        let own_choice = |css: &str, attrs: &[(String, String)]| attrs.iter().any(|(k, _)| css == k || css.ends_with(&format!("-{k}")));
        let mut scopes: Vec<(Option<&'static str>, &Obj)> = vec![(None, base)];
        for m in ["light", "dark"] {
            if let Some(o) = base.get(&format!("@{m}")).and_then(|x| x.as_object()) {
                scopes.push((Some(m), o));
            }
        }
        for (mode, decls) in scopes {
            let props: Vec<&String> = decls.keys().filter(|p| !p.starts_with("--") && !p.starts_with(':') && !p.starts_with('@')).collect();
            let last: Vec<&String> = props.iter().enumerate().filter(|(i, p)| !props[i + 1..].iter().any(|later| same_property(later, p))).map(|(_, p)| *p).collect();
            let in_mode = |r: &VariantRule| mode.is_none() || r.mode.is_none() || r.mode == mode;
            let mut seen_resting: Vec<String> = vec![];
            for r in rules.iter().filter(|x| x.state.is_none() && in_mode(x)) {
                for prop in &last {
                    if own_choice(&kebab(prop), &r.attrs) {
                        continue;
                    }
                    let key = key_of(&r.attrs);
                    let id = format!("{key} {prop}");
                    if !seen_resting.contains(&id) && r.declared.iter().any(|d| same_property(d, &kebab(prop))) {
                        seen_resting.push(id);
                        extra.push(Override { target: target.clone(), key: key.clone(), prop: (*prop).clone(), value: decls[prop.as_str()].clone(), state: None, mode });
                    }
                }
            }
            for (state, decl) in decls {
                if !jsr::test("^:[a-z-]+$", "", state) {
                    continue;
                }
                let Some(decl) = decl.as_object() else { continue };
                let state_props: Vec<&String> = decl.keys().filter(|p| !p.starts_with("--") && !p.starts_with(':')).collect();
                if state_props.is_empty() {
                    continue;
                }
                let mut seen: Vec<String> = vec![];
                for r in rules.iter().filter(|x| (x.state.is_none() || x.state.as_deref() == Some(state.as_str())) && in_mode(x)) {
                    for prop in &state_props {
                        let css = kebab(prop);
                        if own_choice(&css, &r.attrs) {
                            continue;
                        }
                        let key = key_of(&r.attrs);
                        let id = format!("{key} {prop}");
                        if !seen.contains(&id) && r.declared.iter().any(|d| same_property(d, &css)) {
                            seen.push(id);
                            extra.push(Override { target: target.clone(), key, prop: (*prop).clone(), value: decl[prop.as_str()].clone(), state: Some(state.clone()), mode });
                        }
                    }
                }
            }
        }
    }
    extra
}

/// The overrides `buildThemeSteps` repeats: those the variant's own rule,
/// or the own source's state rule, does not already decide.
pub fn overrides_to_repeat(cwd: &Path, slug: &str, css: &str, theme: &Value, base: &Value) -> Vec<Override> {
    let own_rule = |target: &str, key: &str| -> Obj {
        let mut out = Obj::new();
        for (k, r) in theme.get("components").and_then(|c| c.get(target)).and_then(|t| t.as_object()).cloned().unwrap_or_default() {
            if style_key_of(&k) == style_key_of(key) {
                if let Some(r) = r.as_object() {
                    for (a, b) in r {
                        out.insert(a.clone(), b.clone());
                    }
                }
            }
        }
        out
    };
    let own_holds = |target: &str, state: &str, prop: &str| {
        let own = super::compile::own_source::own_part_tokens(cwd, slug, target, "base", Some(state));
        let css = kebab(prop);
        own.keys().any(|o| *o == css || covers_property(o, &css) || covers_property(&css, o))
    };
    let at = |r: Option<&Value>, state: Option<&str>| -> Obj {
        let r = match state {
            Some(s) => r.and_then(|r| r.get(s)),
            None => r,
        };
        r.and_then(|x| x.as_object()).cloned().unwrap_or_default()
    };
    find_overrides(css, theme)
        .into_iter()
        .filter(|x| {
            let rule = Value::Object(own_rule(&x.target, &x.key));
            let st = x.state.as_deref();
            let decls: Obj = match x.mode {
                Some(m) => {
                    let mut o = at(Some(&rule), st);
                    for (k, v) in at(rule.get(&format!("@{m}")), st) {
                        o.insert(k, v);
                    }
                    o
                }
                None => {
                    let light = at(rule.get("@light"), st);
                    let dark = at(rule.get("@dark"), st);
                    let mut o = at(Some(&rule), st);
                    for (k, v) in light {
                        if dark.keys().any(|d| *d == k || covers_property(&kebab(d), &kebab(&k)) || covers_property(&kebab(&k), &kebab(d))) {
                            o.insert(k, v);
                        }
                    }
                    o
                }
            };
            let decided = decls.iter().any(|(k, v)| {
                if k.starts_with(':') {
                    return false;
                }
                if *k == x.prop || covers_property(&kebab(k), &kebab(&x.prop)) {
                    return true;
                }
                if !covers_property(&kebab(&x.prop), &kebab(k)) {
                    return false;
                }
                let base_rule = base.get("components").and_then(|c| c.get(&x.target)).and_then(|t| t.get(&x.key));
                let held = match st {
                    Some(s) => base_rule.and_then(|r| r.get(s)),
                    None => base_rule,
                }
                .and_then(|r| r.get(k))
                .filter(|v| !v.is_null());
                held.is_some() && super::css::sides_of(&kebab(k), &super::jsv::string(Some(v))).is_none()
            });
            !decided && !(st.is_some() && own_holds(&x.target, st.unwrap(), &x.prop))
        })
        .collect()
}

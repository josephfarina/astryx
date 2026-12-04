//! Port of `themePartValues(cwd, name, part)` (`_resolved.mjs`) and the
//! readers it shares with `how` (`partShows`, `partValues`, `mergeRules`,
//! `resolveIn`, `scopedTokens` of `_how-commands.mjs`; `condition` of
//! `_how.mjs`; `partStates` of `_settings.mjs`): what one part of a theme
//! shows, each property with its value in each mode, the declaration that
//! gives it, the tokens it reads, and who decides it.

use super::context::Ctx;
use super::err::{aerr, not_cloned, plain, sugg, R};
use super::jsr;
use super::tables::{self, P};
use crate::commands::theme_build::css_data::{covers_property, longhands_of};
use crate::json::{Map, Value};
use indexmap::IndexMap;
use std::path::Path;

type Tokens = IndexMap<String, String>;

/// A theme as the answer reads it.
struct LoadedTheme {
    kind: String,
    tokens: (Tokens, Tokens),
    components: Map<String, Value>,
    parent_tokens: (Tokens, Tokens),
    parent_components: Map<String, Value>,
    core_tokens: (Tokens, Tokens),
    /// An editor theme's settings (`settingAt` reads them).
    data: Option<super::types::ThemeData>,
}

fn js_string(v: &Value) -> String {
    super::jsv::string(Some(v))
}

/// `physical(prop)`.
fn physical(prop: &str) -> String {
    let mut p = jsr::replace(r"-inline-start(?=$|-)", "", prop, "-left");
    p = jsr::replace(r"-inline-end(?=$|-)", "", &p, "-right");
    p = jsr::replace(r"-block-start(?=$|-)", "", &p, "-top");
    p = jsr::replace(r"-block-end(?=$|-)", "", &p, "-bottom");
    for (a, b) in [
        ("border-start-start-radius", "border-top-left-radius"),
        ("border-start-end-radius", "border-top-right-radius"),
        ("border-end-start-radius", "border-bottom-left-radius"),
        ("border-end-end-radius", "border-bottom-right-radius"),
        ("inset-inline-start", "left"),
        ("inset-inline-end", "right"),
        ("inset-block-start", "top"),
        ("inset-block-end", "bottom"),
    ] {
        if p == a {
            p = b.to_string();
        }
    }
    p
}

/// `sets(a, b)`: a rule that sets `a` also sets what `b` shows.
fn sets(a: &str, b: &str) -> bool {
    a == b || physical(a) == physical(b) || covers_property(a, b) || covers_property(&physical(a), &physical(b))
}

/// `kebab(k)`.
fn kebab(k: &str) -> String {
    if k.starts_with("--") {
        return k.to_string();
    }
    jsr::replace_fn("[A-Z]", "g", k, |g| format!("-{}", g[0].unwrap().to_lowercase()))
}

/// One value a rule's `@light` or `@dark` block sets.
#[derive(Clone)]
struct ModeSet {
    when: String,
    state: String,
    property: String,
    mode: &'static str,
    value: String,
}

/// `foldModes(comp)`.
fn fold_modes(comp: Option<&Value>) -> (Map<String, Value>, Vec<ModeSet>) {
    let mut rules = Map::new();
    let mut sets = vec![];
    for (when, rule) in comp.and_then(|c| c.as_object()).cloned().unwrap_or_default() {
        let Some(r) = rule.as_object() else {
            rules.insert(when, rule);
            continue;
        };
        let mut kept = Map::new();
        for (k, v) in r {
            if k != "@light" && k != "@dark" {
                kept.insert(k.clone(), v.clone());
                continue;
            }
            let mode = if k == "@light" { "light" } else { "dark" };
            for (k2, v2) in v.as_object().cloned().unwrap_or_default() {
                match v2.as_object() {
                    Some(inner) => {
                        for (k3, v3) in inner {
                            sets.push(ModeSet { when: when.clone(), state: k2.clone(), property: kebab(k3), mode, value: js_string(v3) });
                        }
                    }
                    None if !v2.is_null() => sets.push(ModeSet { when: when.clone(), state: String::new(), property: kebab(&k2), mode, value: js_string(&v2) }),
                    None => sets.push(ModeSet { when: when.clone(), state: String::new(), property: kebab(&k2), mode, value: "null".into() }),
                }
            }
        }
        rules.insert(when, Value::Object(kept));
    }
    (rules, sets)
}

/// `sameWhen(a, b)`.
fn same_when(a: &str, b: &str) -> bool {
    let words = |w: &str| {
        let mut v: Vec<String> = jsr::split(r"[\s+]", "", w).into_iter().filter(|x| !x.is_empty()).map(|x| if jsr::test(r"^[a-z][\w-]*:[^\s:]+$", "i", &x) { x.replacen(':', "=", 1) } else { x }).collect();
        v.sort();
        v.join(" ")
    };
    words(a) == words(b)
}

/// `tokensIn(value)`: the public tokens a declaration reads.
fn tokens_in(value: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for m in jsr::match_all(r"var\(\s*(--[a-z0-9-]+)", "gi", value) {
        let t = m[1].clone().unwrap_or_default();
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out.retain(|t| !jsr::test(r"^--(?:_|astryx-)", "", t));
    out
}

/// `tokenChain(value, map)`.
fn token_chain(value: &str, map: &Tokens) -> Vec<String> {
    fn walk(v: &str, depth: usize, map: &Tokens, out: &mut Vec<String>) {
        for t in tokens_in(v) {
            if out.contains(&t) {
                continue;
            }
            out.push(t.clone());
            if depth < 8 {
                if let Some(x) = map.get(&t) {
                    walk(&x.clone(), depth + 1, map, out);
                }
            }
        }
    }
    let mut out = vec![];
    walk(value, 0, map, &mut out);
    out
}

/// `mergeRules(...sources)`.
pub fn merge_rules(sources: &[&Map<String, Value>]) -> Map<String, Value> {
    let mut rules: Map<String, Value> = Map::new();
    for src in sources {
        for (when, rule) in src.iter() {
            let next = match rule.as_object() {
                Some(r) => {
                    let mut m = rules.get(when).and_then(|x| x.as_object()).cloned().unwrap_or_default();
                    for (k, v) in r {
                        m.insert(k.clone(), v.clone());
                    }
                    Value::Object(m)
                }
                None => rule.clone(),
            };
            rules.insert(when.clone(), next);
        }
    }
    rules
}

/// `partValues(comp)`: each declaration of a part's rules by `when|state|prop`.
pub fn part_values(comp: &Map<String, Value>) -> IndexMap<String, String> {
    let mut out: IndexMap<String, String> = IndexMap::new();
    for (when, rules) in comp {
        for (k, v) in rules.as_object().cloned().unwrap_or_default() {
            match v.as_object() {
                Some(inner) => {
                    for (k2, v2) in inner {
                        out.insert(format!("{when}|{k}|{}", kebab(k2)), js_string(v2));
                    }
                }
                None => {
                    out.insert(format!("{when}||{}", kebab(&k)), js_string(&v));
                }
            }
        }
    }
    let entries: Vec<(String, String)> = out.iter().map(|(a, b)| (a.clone(), b.clone())).collect();
    for (k, v) in entries {
        if k.ends_with("|background") && !jsr::test(r"gradient|url\(", "", &v) {
            let bc = format!("{}background-color", &k[..k.len() - "background".len()]);
            if !out.contains_key(&bc) {
                out.insert(bc, v);
            }
        }
    }
    out
}

/// `resolveIn(v, map, mode)`.
pub fn resolve_in(v: &str, map: &Tokens, mode: &str) -> String {
    let mut out = v.to_string();
    for _ in 0..8 {
        let next = jsr::replace_fn(r"var\(\s*(--[a-z0-9-]+)\s*(?:,\s*([^()]*))?\)", "gi", &out, |g| map.get(g[1].unwrap()).cloned().or_else(|| g[2].map(String::from)).unwrap_or_else(|| g[0].unwrap().to_string()));
        let next = jsr::replace_fn(r"light-dark\(\s*([^,()]+(?:\([^()]*\))?)\s*,\s*([^()]+(?:\([^()]*\))?)\s*\)", "gi", &next, |g| if mode == "light" { g[1].unwrap().to_string() } else { g[2].unwrap().to_string() });
        if next == out {
            break;
        }
        out = next;
    }
    jsr::trim(&out).to_lowercase()
}

/// `scopedTokens(rules, tokens, when)`.
pub fn scoped_tokens(rules: &Map<String, Value>, tokens: &Tokens, when: &str) -> Tokens {
    let mut t = tokens.clone();
    let list: Vec<&str> = if when == "base" { vec!["base"] } else { vec!["base", when] };
    for w in list {
        for (k, v) in rules.get(w).and_then(|r| r.as_object()).cloned().unwrap_or_default() {
            if k.starts_with("--") {
                if let Some(s) = v.as_str() {
                    t.insert(k, s.to_string());
                }
            }
        }
    }
    t
}

/// What `partShows` gives for each `when|state|prop`.
#[derive(Clone)]
struct Shown {
    light: String,
    dark: String,
    raw: String,
}

/// `partShows(C, baseComponents, compiled, toks, part)` with no base
/// components (as `show --on` calls it).
fn part_shows(ctx: &Ctx, components: &Map<String, Value>, toks: &(Tokens, Tokens), part: &str) -> IndexMap<String, Shown> {
    let rules = merge_rules(&[&Map::new(), components.get(part).and_then(|c| c.as_object()).unwrap_or(&Map::new())]);
    let own = part_values(&rules);
    let mut raw: IndexMap<String, String> = own.clone();
    let main_when = |ws: &[String]| ws.iter().any(|w| w.is_empty() || jsr::test("^variant=(default|primary|accent|neutral)$|^size=md$", "", w));
    let at = ctx.c.map.get(part).and_then(|p| p.get("at")).and_then(|a| a.as_object()).cloned().unwrap_or_default();
    let decl_of = |prop: &str, w: &str, token: &str| -> String {
        let empty = Map::new();
        let at_prop = at.get(prop).and_then(|x| x.as_object()).unwrap_or(&empty);
        let attrs: Vec<&str> = if w.is_empty() { vec![] } else { w.split(' ').collect() };
        let key = at_prop.keys().find(|k| attrs.iter().all(|x| k.split(',').any(|y| y == *x)));
        let decl = key.map(|k| js_string(&at_prop[k])).unwrap_or_default();
        let toks: std::collections::HashSet<String> = jsr::match_all(r"var\(\s*(--[a-z][a-z0-9-]*)", "g", &decl).into_iter().filter_map(|m| m[1].clone()).filter(|t| !jsr::test("^--(_|astryx-)", "", t)).collect();
        if decl.contains(token) && toks.len() > 1 {
            decl
        } else {
            format!("var({token})")
        }
    };
    let groups: Vec<String> = tables::groups().keys().cloned().collect();
    for g in &groups {
        for r in ctx.c.part_reads(part, Some(g)) {
            let when: Vec<String> = if r.when.is_empty() { vec![String::new()] } else { r.when.clone() };
            if main_when(&when) {
                for prop in &r.props {
                    let key = format!("base||{prop}");
                    let w = when.iter().find(|x| main_when(&[(*x).clone()])).cloned();
                    if !raw.contains_key(&key) {
                        raw.insert(key, decl_of(prop, w.as_deref().unwrap_or(""), &r.token));
                    }
                }
            }
        }
    }
    for g in &groups {
        for r in ctx.c.part_reads(part, Some(g)) {
            let when: Vec<String> = if r.when.is_empty() { vec![String::new()] } else { r.when.clone() };
            for prop in &r.props {
                for w in &when {
                    if jsr::test("::|:active|:hover|:focus|:checked|:disabled", "", w) {
                        continue;
                    }
                    let key = format!("{}||{prop}", if w.is_empty() { "base".to_string() } else { w.replacen('=', ":", 1) });
                    if !raw.contains_key(&key) {
                        let v = own.get(&format!("base||{prop}")).cloned().unwrap_or_else(|| decl_of(prop, w, &r.token));
                        raw.insert(key, v);
                    }
                }
            }
        }
    }
    let mut out = IndexMap::new();
    for (k, v) in raw {
        let when = k.split('|').next().unwrap_or("").to_string();
        out.insert(
            k,
            Shown {
                light: resolve_in(&v, &scoped_tokens(&rules, &toks.0, &when), "light"),
                dark: resolve_in(&v, &scoped_tokens(&rules, &toks.1, &when), "dark"),
                raw: v,
            },
        );
    }
    out
}

/// `ARIA_STATES`: name -> attribute.
const ARIA_STATES: [(&str, &str); 3] = [("current", "aria-current"), ("pressed", "aria-pressed"), ("expanded", "aria-expanded")];

/// `COMMON_STATES`.
const COMMON_STATES: [&str; 6] = ["hover", "active", "focus", "focus-visible", "focus-within", "disabled"];

fn strs(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_array()).map(|a| a.iter().map(js_string).collect()).unwrap_or_default()
}

/// `partStates(ctx, part)`.
fn part_states(ctx: &Ctx, part: &str) -> Vec<String> {
    let Some(t) = ctx.project.target(part) else { return COMMON_STATES.iter().map(|s| s.to_string()).collect() };
    let states = strs(t.get("states"));
    let own: Vec<String> = states.iter().map(|s| jsr::replace(r"^is(?=[A-Z])", "", s, "").to_lowercase()).collect();
    let mut aria: Vec<String> = vec![];
    for by_cond in ctx.c.map.get(part).and_then(|p| p.get("at")).and_then(|a| a.as_object()).map(|m| m.values().cloned().collect::<Vec<_>>()).unwrap_or_default() {
        for cond in by_cond.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default() {
            for (name, attr) in ARIA_STATES {
                if cond.contains(&format!("{attr}=")) && !aria.contains(&name.to_string()) {
                    aria.push(name.to_string());
                }
            }
        }
    }
    let mut out: Vec<String> = vec![];
    for s in states.iter().cloned().chain(COMMON_STATES.iter().map(|s| s.to_string())).chain(aria.into_iter().filter(|a| !own.contains(a))) {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// `condition(ctx, target, cond)`: a condition as the flags `set` takes.
fn condition(ctx: &Ctx, target: &str, cond: &str) -> String {
    if jsr::trim(cond).is_empty() {
        return "always".into();
    }
    let t = ctx.project.target(target);
    let props = strs(t.as_ref().and_then(|t| t.get("props")));
    let states = part_states(ctx, target);
    let values = ctx.c.variant_values(&ctx.project, target);
    let at: Vec<Map<String, Value>> = ctx.c.map.get(target).and_then(|p| p.get("at")).and_then(|a| a.as_object()).map(|m| m.values().filter_map(|v| v.as_object().cloned()).collect()).unwrap_or_default();
    let mut seen: IndexMap<String, Vec<String>> = IndexMap::new();
    for by_cond in &at {
        for c in by_cond.keys() {
            for m in jsr::match_all(r"(?:^|[\s,])([a-z][\w-]*)=([^\s,]*)", "gi", c) {
                let e = seen.entry(m[1].clone().unwrap_or_default()).or_default();
                let v = m[2].clone().unwrap_or_default();
                if !e.contains(&v) {
                    e.push(v);
                }
            }
        }
    }
    let aria_of = |attr: &str| ARIA_STATES.iter().find(|(_, a)| *a == attr).map(|(n, _)| n.to_string());
    let words: Vec<String> = jsr::split(r"\s+", "", jsr::trim(cond));
    let is_attr = |w: &str| jsr::test(r"^[a-z][\w-]*=[^\s]*$", "i", w);
    let attrs: Vec<String> = words.iter().filter(|w| is_attr(w)).flat_map(|w| w.split(',').map(String::from).collect::<Vec<_>>()).collect();
    let css = words.iter().filter(|w| !is_attr(w)).cloned().collect::<Vec<_>>().join(" ");
    let mut flags: Vec<String> = vec![];
    let mut why: Option<String> = None;
    for kv in &attrs {
        let mut it = kv.splitn(2, '=');
        let k = it.next().unwrap_or("").to_string();
        let v = it.next().unwrap_or("").to_string();
        let aria = aria_of(&k);
        if aria.as_ref().map(|a| states.contains(a)).unwrap_or(false) && v != "false" {
            flags.push(format!("--state {}", aria.unwrap()));
        } else if !props.contains(&k)
            && !states.contains(&k)
            && aria.is_none()
            && seen.get(&k).map(|s| s.len() == 1).unwrap_or(false)
            && at.iter().all(|by| by.keys().all(|c| jsr::trim(c).is_empty() || jsr::test(&format!(r"(^|[\s,]){}=", jsr::escape(&k)), "", c)))
        {
            continue;
        } else if (v == k || v == "true") && states.contains(&k) {
            flags.push(format!("--state {k}"));
        } else if props.contains(&k) && values.get(&k).map(|vs| vs.is_empty() || vs.contains(&v)).unwrap_or(true) {
            flags.push(format!("--when {k}:{v}"));
        } else if states.contains(&k) {
            flags.push(format!("--when {k}:{v}"));
        } else if why.is_none() {
            why = Some(format!("{target} has no {k} prop or state that set can name"));
        }
    }
    if !css.is_empty() {
        let m = jsr::exec(r"^:([a-z-]+)$", "", &css).and_then(|m| m[1].clone());
        let aria = jsr::exec(r#"^(?::is\()?\[(aria-[a-z]+)="?([\w-]+)"?\]"#, "", &css);
        if let Some(st) = m.filter(|st| states.contains(st)) {
            flags.push(format!("--state {st}"));
        } else if let Some(a) = aria.as_ref().filter(|a| {
            let name = aria_of(a[1].as_deref().unwrap_or(""));
            name.map(|n| states.contains(&n)).unwrap_or(false) && a[2].as_deref() != Some("false") && !jsr::test(r"::|:(?!is\(|not\()", "", &jsr::replace(r"^:is\(|\)$", "g", &css, ""))
        }) {
            flags.push(format!("--state {}", aria_of(a[1].as_deref().unwrap_or("")).unwrap()));
        } else if why.is_none() {
            why = Some(format!("{css} is a CSS selector that set cannot name"));
        }
    }
    if flags.iter().filter(|f| f.starts_with("--when")).count() > 1 && why.is_none() {
        why = Some("set names one --when at a time".into());
    }
    let state_flags: Vec<String> = flags.iter().filter(|f| f.starts_with("--state")).cloned().collect();
    if state_flags.len() > 1 {
        let joined = format!("--state {}", state_flags.iter().map(|f| f[8..].to_string()).collect::<Vec<_>>().join("+"));
        let mut next: Vec<String> = flags.iter().filter(|f| !f.starts_with("--state")).cloned().collect();
        next.push(joined);
        flags = next;
    }
    match why {
        Some(w) => format!("{} (not settable: {w})", jsr::trim(cond)),
        None => flags.join(" "),
    }
}

/// The JS glue of `loadNamedTheme` for a theme the project lists: Core's
/// resolved tokens of the theme and of the theme it extends, and their part
/// styles.
const LOADED: &str = r#"(core, theme, parentInput) => {
  const parent = parentInput ? core.defineTheme(parentInput) : null;
  return {
    light: core.resolveThemeTokens(theme, {mode: 'light'}),
    dark: core.resolveThemeTokens(theme, {mode: 'dark'}),
    components: theme.components ?? {},
    parent: parent ? {light: core.resolveThemeTokens(parent, {mode: 'light'}), dark: core.resolveThemeTokens(parent, {mode: 'dark'}), components: parent.components ?? {}} : null,
  };
}"#;

fn token_map(v: &Value) -> Tokens {
    v.as_object().map(|m| m.iter().map(|(k, x)| (k.clone(), js_string(x))).collect()).unwrap_or_default()
}

/// `loadNamedTheme(ctx, cwd, name)`.
fn load_named_theme(ctx: &Ctx, cwd: &Path, name: &str) -> R<LoadedTheme> {
    let core_defaults = super::base::base_resolved(&ctx.project, None)?;
    if super::settings::edited_themes(cwd)?.iter().any(|t| t == name) {
        let mut data = super::settings::load_theme(cwd, name)?;
        let base = super::base::base_resolved(&ctx.project, data.like.as_deref())?;
        let compiled = super::compile::compile_theme(ctx, &mut data, &base)?;
        let tokens = own_tokens(ctx, &compiled, &base)?;
        let empty = Map::new();
        let under = base.get("components").and_then(|c| c.as_object()).unwrap_or(&empty);
        let over = compiled.get("components").and_then(|c| c.as_object()).unwrap_or(&empty);
        let mut components = Map::new();
        for part in under.keys().chain(over.keys()) {
            if components.contains_key(part) {
                continue;
            }
            let u = under.get(part).and_then(|x| x.as_object()).cloned().unwrap_or_default();
            let o = over.get(part).and_then(|x| x.as_object()).cloned().unwrap_or_default();
            components.insert(part.clone(), Value::Object(merge_rules(&[&u, &o])));
        }
        return Ok(LoadedTheme {
            kind: "editor".into(),
            tokens,
            components,
            parent_tokens: (token_map(&base["light"]), token_map(&base["dark"])),
            parent_components: under.clone(),
            core_tokens: (token_map(&core_defaults["light"]), token_map(&core_defaults["dark"])),
            data: Some(data),
        });
    }
    let cli_root = crate::cli::env::cli_root();
    let c = cwd.to_string_lossy().to_string();
    let st = crate::commands::theme::discovery::available_state(&cli_root, &c, true);
    let matches: Vec<&crate::commands::theme::discovery::Theme> = st.themes.iter().filter(|t| t.slug.to_lowercase() == name.to_lowercase()).collect();
    if matches.len() > 1 || st.skipped.iter().any(|b| b.slug.to_lowercase() == name.to_lowercase()) {
        return not_cloned("experimental theme editor: show --on for a theme several packages provide or a broken local theme");
    }
    let Some(found) = matches.first() else {
        return Err(aerr(
            format!("No theme named \"{name}\" in this project: an editor theme, a local theme or an installed theme package."),
            vec![sugg("astryx theme list".to_string(), "the themes this project has"), sugg(format!("{P} new {name} --like neutral"), "or start one")],
            "ERR_UNKNOWN_THEME",
        ));
    };
    let file = crate::discovery::nodepath::resolve(&[&found.source_dir, &found.entry]);
    let loaded = crate::js::live::with_live(|s| -> R<Result<Value, String>> {
        let (theme, chain, core) = match crate::commands::theme_build::build_impl::load_theme_input(s, &c, &cli_root.to_string_lossy(), &file) {
            Ok(x) => x,
            Err(why) => return Ok(Err(why)),
        };
        let f = s.ctx().eval(boa_engine::Source::from_bytes(LOADED)).map_err(|e| plain(e.to_string()))?;
        let parent = chain.first().cloned().map(boa_engine::JsValue::from).unwrap_or_default();
        let out = s.call(&f, &[core.into(), theme.into(), parent]).map_err(|e| plain(s.error_message(&e).unwrap_or_else(|| s.string(&e))))?;
        Ok(Ok(s.to_value(&out).map_err(plain)?))
    })?;
    let v = match loaded {
        Ok(v) => v,
        Err(why) => {
            let rel = crate::commands::swizzle::jspath::relative(&c, &file);
            return Err(aerr(
                format!("The {} theme does not load: {why}.", found.slug),
                vec![sugg(format!("astryx theme build {} --check", if rel.is_empty() { file.clone() } else { rel }), "see why")],
                "ERR_THEME_INVALID",
            ));
        }
    };
    let core_tokens = (token_map(&core_defaults["light"]), token_map(&core_defaults["dark"]));
    let parent = v.get("parent").filter(|p| !p.is_null());
    Ok(LoadedTheme {
        kind: found.source.clone(),
        tokens: (token_map(&v["light"]), token_map(&v["dark"])),
        components: v["components"].as_object().cloned().unwrap_or_default(),
        parent_tokens: match parent {
            Some(p) => (token_map(&p["light"]), token_map(&p["dark"])),
            None => core_tokens.clone(),
        },
        parent_components: parent.and_then(|p| p["components"].as_object().cloned()).unwrap_or_default(),
        core_tokens,
        data: None,
    })
}

/// `core.expandTypeScale({base, ratio})`, or null when Core cannot.
const EXPAND_SCALE: &str = r#"(core, base, ratio) => {
  if (typeof core.expandTypeScale !== 'function') return null;
  try { return core.expandTypeScale({base, ratio}) ?? null; } catch { return null; }
}"#;

/// `ownTokens(compiled, base, core)`: the base's tokens with what the
/// compiled theme sets over them, in each mode.
fn own_tokens(ctx: &Ctx, compiled: &Value, base: &Value) -> R<(Tokens, Tokens)> {
    let mut light = token_map(&base["light"]);
    let mut dark = token_map(&base["dark"]);
    let scale = compiled.get("typography").and_then(|t| t.get("scale"));
    if let Some(sc) = scale.filter(|sc| sc.get("base").map(|b| b.is_number()).unwrap_or(false) && sc.get("ratio").map(|r| r.is_number()).unwrap_or(false)) {
        let core = super::base::import(&ctx.project.theme_file)?;
        let (b, r) = (sc["base"].as_f64().unwrap(), sc["ratio"].as_f64().unwrap());
        let expanded = crate::js::live::with_live(|s| -> R<Value> {
            let f = s.ctx().eval(boa_engine::Source::from_bytes(EXPAND_SCALE)).map_err(|e| plain(e.to_string()))?;
            let out = s.call(&f, &[core.clone().into(), boa_engine::JsValue::from(b), boa_engine::JsValue::from(r)]).map_err(|e| plain(s.error_message(&e).unwrap_or_else(|| s.string(&e))))?;
            s.to_value(&out).map_err(plain)
        })?;
        for (k, v) in expanded.as_object().cloned().unwrap_or_default() {
            if let Some(v) = v.as_str() {
                if jsr::test(r"^--font-size-|^--text-.*-size$", "", &k) {
                    light.insert(k.clone(), v.to_string());
                    dark.insert(k, v.to_string());
                }
            }
        }
    }
    for (k, v) in compiled.get("tokens").and_then(|t| t.as_object()).cloned().unwrap_or_default() {
        let (a, b) = match &v {
            Value::Array(p) => (p.first().cloned(), p.get(1).cloned()),
            Value::Object(o) => (o.get("light").cloned(), o.get("dark").cloned()),
            x => (Some(x.clone()), Some(x.clone())),
        };
        if let Some(Value::String(a)) = a {
            light.insert(k.clone(), a);
        }
        if let Some(Value::String(b)) = b {
            dark.insert(k, b);
        }
    }
    Ok((light, dark))
}

/// `settingAt(property, part, when, state)`: the property setting of an
/// editor theme that wrote a rule on the part, `(when, state, exact)`.
fn setting_at(ctx: &Ctx, data: &super::types::ThemeData, property: &str, part: &str, when: &str, state: &str) -> Option<(Value, Value, bool)> {
    use super::compile::parts::{census_states_of, control_of, state_slot};
    let t = ctx.project.target(part);
    let reaches = |on: Option<&str>| match on {
        None => false,
        Some(on) => on == part || super::compile::js::families().get(on).map(|m| m.iter().any(|x| x == part)).unwrap_or(false),
    };
    let mine: Vec<&super::types::Setting> = data.settings.iter().filter(|s| reaches(s.str("on")) && s.str("source") == Some("property") && sets(&super::jsv::string(s.fields.get("thing")), property)).collect();
    let own = strs(t.as_ref().and_then(|t| t.get("states")));
    let values = t.as_ref().and_then(|t| t.get("stateValues")).and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let control = control_of(ctx, part);
    let census = census_states_of(ctx, part);
    let slot_of = |s: &super::types::Setting| state_slot(&own, s.str("state"), s.str("when"), &control, &values, &census);
    let field = |s: &super::types::Setting, k: &str| s.fields.get(k).filter(|v| !v.is_null()).cloned().unwrap_or(Value::Null);
    if let Some(s) = mine.iter().find(|s| {
        let slot = slot_of(s);
        slot.key == when && slot.pseudo.as_deref().unwrap_or("") == state
    }) {
        return Some((field(s, "when"), field(s, "state"), true));
    }
    mine.iter()
        .find(|s| {
            let slot = slot_of(s);
            !super::jsv::truthy(s.fields.get("when")) && s.fields.get("when").map(|w| w.is_null()).unwrap_or(true) && when != "base" && slot.key == "base" && slot.pseudo.as_deref().unwrap_or("") == state
        })
        .map(|s| (Value::Null, field(s, "state"), false))
}

/// `pairOf(light, dark)`.
fn pair_of(light: &str, dark: &str) -> Value {
    let or_null = |v: &str| if v.contains("var(") { Value::Null } else { Value::String(v.to_string()) };
    if light == dark {
        return or_null(light);
    }
    let mut m = Map::new();
    m.insert("light".into(), or_null(light));
    m.insert("dark".into(), or_null(dark));
    Value::Object(m)
}

/// One row of the answer, with the rule key it came from.
struct Row {
    v: Map<String, Value>,
    own: bool,
}

/// `themePartValues(cwd, name, part)` after the checks of the part.
pub fn part_values_of(ctx: &Ctx, cwd: &Path, name: &str, key: &str) -> R<Value> {
    let theme = load_named_theme(ctx, cwd, name)?;
    let (folded_rules, folded_sets) = fold_modes(theme.components.get(key));
    let (parent_rules_raw, parent_sets) = fold_modes(theme.parent_components.get(key));
    if !folded_sets.is_empty() || !parent_sets.is_empty() {
        return not_cloned("experimental theme editor: show --on for a part a mode block sets");
    }
    let mut comps = theme.components.clone();
    comps.insert(key.to_string(), Value::Object(folded_rules.clone()));
    let shows = part_shows(ctx, &comps, &theme.tokens, key);
    let own = part_values(&folded_rules);
    let inherited = part_values(&parent_rules_raw);
    let theme_rules = merge_rules(&[&folded_rules]);
    let parent_rules = merge_rules(&[&parent_rules_raw]);
    let inside = |when: &str| {
        (
            (scoped_tokens(&theme_rules, &theme.tokens.0, when), scoped_tokens(&theme_rules, &theme.tokens.1, when)),
            (scoped_tokens(&parent_rules, &theme.parent_tokens.0, when), scoped_tokens(&parent_rules, &theme.parent_tokens.1, when)),
        )
    };
    let rule_props: Vec<Vec<String>> = own.keys().map(|k| k.split('|').map(String::from).collect()).collect();
    let ruled_over = |when: &str, property: &str| rule_props.iter().any(|r| r[1].is_empty() && (r[0] == when || r[0] == "base") && r[2] != property && sets(&r[2], property));
    let order: Vec<String> = own.keys().cloned().collect();
    let overwritten = |k: &str| {
        let parts: Vec<&str> = k.split('|').collect();
        let (when, state, property) = (parts[0], parts[1], parts[2]);
        let longs: Vec<String> = longhands_of(property).iter().map(|p| physical(p)).collect();
        if longs.is_empty() {
            return false;
        }
        let at = order.iter().position(|x| x == k).unwrap_or(0);
        let later: Vec<String> = order[at + 1..].iter().map(|x| x.split('|').map(String::from).collect::<Vec<_>>()).filter(|x| x[0] == when && x[1] == state).map(|x| physical(&x[2])).collect();
        longs.iter().all(|p| later.iter().any(|l| l == p || longhands_of(l).iter().any(|x| x == p)))
    };
    let t = ctx.project.target(key);
    let t_states = strs(t.as_ref().and_then(|t| t.get("states")));
    let cond_of = |when: &str, state: &str, rule_property: Option<&str>| -> Map<String, Value> {
        if let (Some(p), Some(data)) = (rule_property, theme.data.as_ref()) {
            if let Some((w, st, true)) = setting_at(ctx, data, p, key, when, state) {
                let mut m = Map::new();
                m.insert("when".into(), w);
                m.insert("state".into(), st);
                return m;
            }
        }
        let mut words: Vec<String> = if when == "base" { vec![] } else { jsr::split(r"\+|\s+", "", when) };
        if !state.is_empty() {
            words.push(state.to_string());
        }
        let words: Vec<String> = words
            .into_iter()
            .filter(|w| !w.is_empty())
            .map(|w| {
                if jsr::test(r"^[a-z][\w-]*:[^\s:]+$", "i", &w) {
                    w.replacen(':', "=", 1)
                } else if jsr::test(r"^[a-z][\w-]*$", "i", &w) && t_states.contains(&w) {
                    let sv = t.as_ref().and_then(|t| t.get("stateValues")).and_then(|x| x.get(&w)).map(js_string).unwrap_or_else(|| w.clone());
                    format!("{w}={sv}")
                } else {
                    w
                }
            })
            .collect();
        let flags = condition(ctx, key, &words.join(" "));
        let mut m = Map::new();
        if let Some(u) = jsr::exec(r"\(not settable: (.*)\)$", "", &flags) {
            let mut attrs: Vec<String> = words.iter().filter(|w| jsr::test(r"^[a-z][\w-]*=", "i", w)).cloned().collect();
            attrs.sort();
            attrs.extend(words.iter().filter(|w| !jsr::test(r"^[a-z][\w-]*=", "i", w)).cloned());
            m.insert("when".into(), Value::String(attrs.join(" ")));
            m.insert("state".into(), Value::Null);
            m.insert("notSettable".into(), Value::String(u[1].clone().unwrap_or_default()));
            return m;
        }
        let pick = |re: &str| jsr::exec(re, "", &flags).and_then(|x| x[1].clone()).map(Value::String).unwrap_or(Value::Null);
        m.insert("when".into(), pick(r"--when (\S+)"));
        m.insert("state".into(), pick(r"--state (\S+)"));
        m
    };
    let mut rows: Vec<Row> = vec![];
    for (k, v) in &shows {
        let parts: Vec<&str> = k.split('|').collect();
        let (when, state, property) = (parts[0], parts[1], parts[2]);
        if !own.contains_key(k) && ruled_over(when, property) {
            continue;
        }
        if own.contains_key(k) && overwritten(k) {
            continue;
        }
        let rule_key = if own.contains_key(k) { k.clone() } else { format!("base||{property}") };
        let (at_theme, at_parent) = inside(when);
        let light = token_chain(&v.raw, &at_theme.0);
        let dark = token_chain(&v.raw, &at_theme.1);
        let changed = |a: &(Tokens, Tokens), b: &(Tokens, Tokens)| light.iter().any(|t| a.0.get(t) != b.0.get(t)) || dark.iter().any(|t| a.1.get(t) != b.1.get(t));
        let mine = changed(&at_theme, &at_parent);
        let mut source = "core";
        if own.get(&rule_key) == Some(&v.raw) {
            let inherited_rule = inherited.get(&rule_key) == Some(&v.raw);
            source = if !inherited_rule || mine { "theme" } else { "base" };
        } else if mine {
            source = "theme";
        } else if changed(&at_parent, &theme.core_tokens) {
            source = "base";
        }
        let mut row = Map::new();
        row.insert("property".into(), Value::String(property.to_string()));
        for (a, b) in cond_of(when, state, if own.contains_key(k) { Some(property) } else { None }) {
            row.insert(a, b);
        }
        row.insert("value".into(), pair_of(&v.light, &v.dark));
        row.insert("expression".into(), Value::String(v.raw.clone()));
        let arr = |x: &[String]| Value::Array(x.iter().map(|s| Value::String(s.clone())).collect());
        row.insert(
            "tokens".into(),
            if light.join(" ") == dark.join(" ") {
                arr(&light)
            } else {
                let mut m = Map::new();
                m.insert("light".into(), arr(&light));
                m.insert("dark".into(), arr(&dark));
                Value::Object(m)
            },
        );
        row.insert("source".into(), Value::String(source.into()));
        rows.push(Row { v: row, own: own.contains_key(k) });
    }
    // At rest first, then each variant (a stable sort).
    rows.sort_by_key(|r| !r.v["when"].is_null());
    let key_of = |r: &Row| crate::json::stringify(&Value::Array(vec![r.v["property"].clone(), r.v["when"].clone(), r.v["state"].clone()]), 0);
    let ruled: std::collections::HashSet<String> = rows.iter().filter(|r| r.own).map(key_of).collect();
    let mut seen_rows = std::collections::HashSet::new();
    let unique: Vec<&Row> = rows
        .iter()
        .filter(|r| {
            if !r.own && ruled.contains(&key_of(r)) {
                return false;
            }
            let id = crate::json::stringify(&Value::Array(vec![r.v["property"].clone(), r.v["when"].clone(), r.v["state"].clone(), r.v["value"].clone(), r.v["expression"].clone()]), 0);
            seen_rows.insert(id)
        })
        .collect();
    let said: Vec<Value> = unique
        .iter()
        .filter(|v| {
            !unique.iter().any(|o| {
                !std::ptr::eq(*o, **v)
                    && o.v["when"] == v.v["when"]
                    && o.v["state"] == v.v["state"]
                    && o.v["property"] != v.v["property"]
                    && sets(o.v["property"].as_str().unwrap_or(""), v.v["property"].as_str().unwrap_or(""))
                    && !sets(v.v["property"].as_str().unwrap_or(""), o.v["property"].as_str().unwrap_or(""))
                    && crate::json::stringify(&o.v["value"], 0) == crate::json::stringify(&v.v["value"], 0)
                    && o.v["expression"] == v.v["expression"]
            })
        })
        .map(|r| Value::Object(r.v.clone()))
        .collect();
    let mut data = Map::new();
    data.insert("theme".into(), Value::String(name.to_string()));
    data.insert("kind".into(), Value::String(theme.kind));
    data.insert("part".into(), Value::String(key.to_string()));
    data.insert("values".into(), Value::Array(said));
    let mut top = Map::new();
    top.insert("type".into(), Value::String("themeEdit.showPart".into()));
    top.insert("data".into(), Value::Object(data));
    Ok(Value::Object(top))
}

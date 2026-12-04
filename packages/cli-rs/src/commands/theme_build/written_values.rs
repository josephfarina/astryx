//! Values Core writes as they are but no browser reads, read from the live
//! theme. Port of api/theme/build/written-values.mjs (`writtenValueProblems`
//! and what it uses), with css-tree's answers from `css_data`.

use boa_engine::object::builtins::JsArray;
use boa_engine::{js_string, Context, JsObject, JsValue};

/// One problem: the key path, why, and whether no output can be written.
pub struct Problem {
    pub path: Vec<String>,
    pub why: String,
    pub unbuildable: bool,
}

fn problem(path: Vec<String>, why: String) -> Problem {
    Problem { path, why, unbuildable: false }
}

fn with(at: &[String], more: &[&str]) -> Vec<String> {
    let mut p = at.to_vec();
    p.extend(more.iter().map(|s| s.to_string()));
    p
}

/// `Object.prototype.toString.call(v)`.
fn tag(v: &JsValue, ctx: &mut Context) -> String {
    let object = ctx.global_object().get(js_string!("Object"), ctx).unwrap_or_default();
    let proto = object.as_object().and_then(|o| o.get(js_string!("prototype"), ctx).ok()).unwrap_or_default();
    let f = proto.as_object().and_then(|p| p.get(js_string!("toString"), ctx).ok()).unwrap_or_default();
    match f.as_object().map(|f| f.call(v, &[], ctx)) {
        Some(Ok(s)) => s.as_string().map(|s| s.to_std_string_lossy()).unwrap_or_default(),
        _ => String::new(),
    }
}

fn is_block(v: &JsValue) -> bool {
    v.as_object().map_or(false, |o| !o.is_array())
}

fn is_plain_block(v: &JsValue, ctx: &mut Context) -> bool {
    is_block(v) && tag(v, ctx) == "[object Object]"
}

/// `boxed(value)`: a `new String(…)`, `new Number(…)` or `new Boolean(…)`.
fn boxed(v: &JsValue, ctx: &mut Context) -> bool {
    is_block(v) && matches!(tag(v, ctx).as_str(), "[object String]" | "[object Number]" | "[object Boolean]")
}

/// `value.valueOf()`.
fn value_of(v: &JsValue, ctx: &mut Context) -> JsValue {
    let Some(o) = v.as_object() else { return v.clone() };
    let f = o.get(js_string!("valueOf"), ctx).unwrap_or_default();
    match f.as_object().map(|f| f.call(v, &[], ctx)) {
        Some(Ok(r)) => r,
        _ => v.clone(),
    }
}

/// `String(value)`, or None where it throws.
fn written_as(v: &JsValue, ctx: &mut Context) -> Option<String> {
    if let Some(sym) = v.as_symbol() {
        return Some(sym.descriptive_string().to_std_string_lossy());
    }
    v.to_string(ctx).ok().map(|s| s.to_std_string_lossy())
}

/// `typeof value`.
fn type_of(v: &JsValue) -> String {
    v.js_type_of().to_std_string_lossy()
}

/// `Object.entries(o)`.
fn entries(o: &JsObject, ctx: &mut Context) -> Vec<(String, JsValue)> {
    let object = ctx.global_object().get(js_string!("Object"), ctx).unwrap_or_default();
    let f = object.as_object().and_then(|ob| ob.get(js_string!("entries"), ctx).ok()).unwrap_or_default();
    let Some(Ok(arr)) = f.as_object().map(|f| f.call(&JsValue::undefined(), &[o.clone().into()], ctx)) else { return vec![] };
    let Some(a) = arr.as_object().and_then(|a| JsArray::from_object(a.clone()).ok()) else { return vec![] };
    let n = a.length(ctx).unwrap_or(0);
    let mut out = Vec::new();
    for i in 0..n {
        let Ok(pair) = a.get(i, ctx) else { continue };
        let Some(p) = pair.as_object() else { continue };
        let k = p.get(0, ctx).unwrap_or_default();
        let v = p.get(1, ctx).unwrap_or_default();
        out.push((written_as(&k, ctx).unwrap_or_default(), v));
    }
    out
}

fn get(o: &JsValue, key: &str, ctx: &mut Context) -> JsValue {
    o.as_object().and_then(|o| o.get(boa_engine::JsString::from(key), ctx).ok()).unwrap_or_default()
}

fn has(o: &JsValue, key: &str, ctx: &mut Context) -> bool {
    o.as_object().map_or(false, |o| o.has_property(boa_engine::JsString::from(key), ctx).unwrap_or(false))
}

/// `partJsonText(value)`: `JSON.stringify(value, bigIntAsText)`, or None
/// where it throws.
fn part_json_text(v: &JsValue, ctx: &mut Context) -> Option<String> {
    let json = ctx.global_object().get(js_string!("JSON"), ctx).ok()?;
    let stringify = json.as_object()?.get(js_string!("stringify"), ctx).ok()?;
    let replacer = boa_engine::NativeFunction::from_fn_ptr(|_, args, ctx| {
        let v = args.get(1).cloned().unwrap_or_default();
        if v.is_bigint() {
            return Ok(v.to_string(ctx)?.into());
        }
        Ok(v)
    })
    .to_js_function(ctx.realm());
    let r = stringify.as_object()?.call(&json, &[v.clone(), replacer.into()], ctx).ok()?;
    r.as_string().map(|s| s.to_std_string_lossy())
}

/// JS `String#trim` is empty.
fn blank(s: &str) -> bool {
    s.trim_matches(|c: char| crate::cli::format::js_ws(c) || c == '\u{2028}' || c == '\u{2029}').is_empty()
}

/// `nonText(key, value)`.
fn non_text(key: &str, v: &JsValue, ctx: &mut Context) -> Option<String> {
    if boxed(v, ctx) {
        let p = value_of(v, ctx);
        return non_text(key, &p, ctx);
    }
    if let Some(b) = v.as_boolean() {
        return Some(format!("{key} holds {b}, which the build writes as it is ({key}: {b}), a value no browser reads: give it a CSS value in quotes"));
    }
    if let Some(n) = v.as_number() {
        if !n.is_finite() {
            let shown = crate::json::js_number_to_string(n);
            return Some(format!("{key} holds {shown}, a number no CSS value holds (a computed value gone wrong, such as a division by zero), which the build writes as it is: give it a CSS value in quotes"));
        }
    }
    if v.is_bigint() {
        let d = written_as(v, ctx).unwrap_or_default();
        return Some(format!("{key} holds {d}n, a BigInt, which the build writes as {d}: give it a CSS value in quotes"));
    }
    if v.as_object().map_or(false, |o| o.is_callable()) {
        let text = written_as(v, ctx).map(|t| {
            let collapsed = regress::Regex::new(r"\s+").unwrap().find_iter(&t).fold((String::new(), 0), |(mut acc, last), m| {
                acc.push_str(&t[last..m.start()]);
                acc.push(' ');
                (acc, m.end())
            });
            let mut s = collapsed.0;
            s.push_str(&t[collapsed.1..]);
            String::from_utf16_lossy(&s.encode_utf16().take(60).collect::<Vec<u16>>())
        });
        return Some(format!(
            "{key} holds a function, which the build writes as its source text ({}), a value no browser reads: call it, or give it a CSS value in quotes",
            text.unwrap_or_else(|| "undefined".into())
        ));
    }
    if v.is_symbol() {
        return Some(format!("{key} holds a symbol, which the build cannot write as text: give it a CSS value in quotes"));
    }
    if is_block(v) {
        let pair = is_plain_block(v, ctx) && (has(v, "light", ctx) || has(v, "dark", ctx));
        let written = written_as(v, ctx).unwrap_or_else(|| "no text".into());
        return Some(format!(
            "{key} holds an object, which the build writes as {written}, a value no browser reads: give it a CSS value in quotes{}",
            if pair { ", or a [light, dark] pair such as ['#fff', '#000']" } else { "" }
        ));
    }
    None
}

/// `entriesNotRead(field, value)`.
fn entries_not_read(field: &str, v: &JsValue, ctx: &mut Context) -> String {
    let kind = match v.as_string() {
        Some(s) => s.to_std_string_lossy(),
        None => {
            let t = tag(v, ctx);
            t.get(8..t.len().saturating_sub(1)).unwrap_or("").to_string()
        }
    };
    format!("{field} holds a {kind}, whose entries the build does not read (it reads an object's own keys), so it builds nothing from it: give it an object, such as {{'--color-accent': 'red'}}")
}

/// The custom properties a value's `var()`s read, with whether each gives a
/// fallback (`VAR_REF`).
pub fn var_refs(text: &str) -> Vec<(String, bool)> {
    let re = regress::Regex::with_flags(r"var\(\s*(--(?:[\w-]|[^\x00-\x7F])+)\s*(,)?", "giu").unwrap();
    re.find_iter(text).filter_map(|m| Some((text[m.group(1)?].to_string(), m.group(2).is_some()))).collect()
}

/// `unsetVarRead(key, value, reads)`.
fn unset_var_read(key: &str, value: &str, reads: Option<&dyn Fn(&str) -> bool>) -> Option<String> {
    let reads = reads?;
    var_refs(value).into_iter().find(|(name, comma)| !comma && name != key && !reads(name)).map(|(n, _)| n)
}

/// `tokenNameProblem(key, value, isProperty)`.
fn token_name_problem(key: &str, v: &JsValue) -> Option<String> {
    if v.is_undefined() {
        return None;
    }
    let bare = key.trim_start_matches('-');
    if !key.starts_with("--") && super::css_data::is_property(key) {
        return None;
    }
    if !key.starts_with("--") {
        return Some(format!("{key} is no token name: the build writes it as a declaration on the theme's root, which no browser reads as a token; a token name starts with two dashes, such as --{bare}"));
    }
    if key.starts_with("---") {
        return Some(format!("{key} starts with three dashes, so it sets a custom property no token or part reads: a token name starts with two, such as --{bare}"));
    }
    if let Some(s) = v.as_string() {
        if blank(&s.to_std_string_lossy()) {
            return Some(format!("{key} holds an empty value, so the build writes {key}: ; and what reads it gets nothing: give it a value, or leave it out"));
        }
    }
    None
}

/// `tokenValueProblem(key, value, reads, isNonColor)`.
fn token_value_problem(key: &str, v: &JsValue, reads: Option<&dyn Fn(&str) -> bool>, ctx: &mut Context) -> Option<String> {
    if v.is_null() || v.is_undefined() {
        return None;
    }
    if let Some(arr) = v.as_object().filter(|o| o.is_array()) {
        let a = JsArray::from_object(arr).ok()?;
        let n = a.length(ctx).unwrap_or(0) as usize;
        let items: Vec<JsValue> = (0..n).map(|i| a.get(i as u64, ctx).unwrap_or_default()).collect();
        let shown = format!(
            "light-dark({})",
            items.iter().map(|h| written_as(h, ctx).unwrap_or_default()).collect::<Vec<_>>().join(", ")
        );
        if n != 2 {
            return Some(format!(
                "{key} holds {n} values, but a [light, dark] pair holds two, so the build writes {}, which the browser drops: give it ['<light>', '<dark>']",
                if n == 0 { "light-dark(undefined, undefined)" } else { "light-dark() from the first two" }
            ));
        }
        let side = |i: usize| if i == 0 { "light" } else { "dark" };
        if let Some(i) = items.iter().position(|h| h.is_null() || h.is_undefined()) {
            return Some(format!("{key} gives no {} half, so the build writes {shown}, and the browser drops the whole value, in both modes: give both halves, or one value for both modes", side(i)));
        }
        let halves: Vec<JsValue> = items.iter().map(|h| if boxed(h, ctx) { value_of(h, ctx) } else { h.clone() }).collect();
        if let Some(h) = halves.iter().find(|h| !h.is_string() && !h.is_number()) {
            return Some(format!("{key} holds a half that is no text ({}), so the build writes {shown}, which the browser drops: give each half a CSS value in quotes", type_of(h)));
        }
        if let Some(i) = halves.iter().position(|h| h.as_string().map_or(false, |s| blank(&s.to_std_string_lossy()))) {
            return Some(format!("{key} gives an empty {} half, so the build writes {shown}, and the browser drops the whole value, in both modes: give both halves a color, or one value for both modes", side(i)));
        }
        if let Some(i) = halves.iter().position(|h| h.is_number()) {
            let num = written_as(&halves[i], ctx).unwrap_or_default();
            return Some(format!("{key} gives the number {num} as its {} half, so the build writes {shown}, and light-dark() takes colors only, so the browser drops the whole value, in both modes: give both halves a color, or one value for both modes", side(i)));
        }
        let texts: Vec<String> = halves.iter().map(|h| written_as(h, ctx).unwrap_or_default()).collect();
        // A half with a function in it may be a color syntax newer than the
        // CSS data: never judged.
        if let Some(i) = texts.iter().position(|t| !t.contains('(') && super::css_data::is_other_than_color(t)) {
            return Some(format!("{key} gives a {} half that is no color ({}), so the build writes {shown}, and light-dark() takes colors only, so the browser drops the whole value, in both modes: give both halves a color, or one value for both modes", side(i), texts[i]));
        }
        for (i, t) in texts.iter().enumerate() {
            if let Some(why) = unset_var_read(key, t, reads) {
                return Some(format!("{key} gives a {} half that reads var({why}), which no token sets, so the build writes {shown}, and the browser drops the whole value, in both modes: read a token, or give a fallback (var({why}, <value>))", side(i)));
            }
        }
        return None;
    }
    if let Some(bad) = non_text(key, v, ctx) {
        return Some(bad);
    }
    let v = if boxed(v, ctx) { value_of(v, ctx) } else { v.clone() };
    let text = v.as_string()?.to_std_string_lossy();
    unset_var_read(key, &text, reads).map(|name| {
        format!("{key} reads var({name}), which no token sets, so it has no value and the browser drops what reads it: read a token, or give a fallback (var({name}, <value>))")
    })
}

/// `customPropertyCycle(name, values)` over the var() names each custom
/// property reads.
pub fn custom_property_cycle(name: &str, values: &[(String, Vec<String>)]) -> Option<Vec<String>> {
    fn walk(name: &str, at: &str, trail: Vec<String>, values: &[(String, Vec<String>)], seen: &mut Vec<String>) -> Option<Vec<String>> {
        let reads = values.iter().find(|(k, _)| k == at).map(|(_, r)| r.clone()).unwrap_or_default();
        for next in reads {
            if next == name {
                let mut t = trail.clone();
                t.push(next);
                return Some(t);
            }
            if seen.contains(&next) || !values.iter().any(|(k, _)| *k == next) || trail.len() > 32 {
                continue;
            }
            seen.push(next.clone());
            let mut t = trail.clone();
            t.push(next.clone());
            if let Some(found) = walk(name, &next, t, values, seen) {
                return Some(found);
            }
        }
        None
    }
    walk(name, name, vec![name.to_string()], values, &mut Vec::new())
}

/// `cycleProblem(name, values)`.
pub fn cycle_problem(name: &str, values: &[(String, Vec<String>)]) -> Option<String> {
    let cycle = custom_property_cycle(name, values)?;
    Some(if cycle.len() == 2 {
        format!("{name} reads var({name}), itself, so it has no value at all (a var() fallback does not count) and the browser drops what reads it: give it a value, or read another token")
    } else {
        format!(
            "{name} reads {}: they read each other, so none has a value (a var() fallback does not count) and the browser drops what reads them: give one of them a value",
            cycle[1..].iter().map(|n| format!("var({n})")).collect::<Vec<_>>().join(", which reads ")
        )
    })
}

/// The var() names each value reads (`varNames`), for the cycle check.
fn var_names(v: &JsValue, ctx: &mut Context) -> Vec<String> {
    let parts: Vec<JsValue> = match v.as_object().filter(|o| o.is_array()).and_then(|a| JsArray::from_object(a).ok()) {
        Some(a) => {
            let n = a.length(ctx).unwrap_or(0);
            (0..n).map(|i| a.get(i, ctx).unwrap_or_default()).collect()
        }
        None => vec![v.clone()],
    };
    parts.iter().filter_map(|p| p.as_string().map(|s| s.to_std_string_lossy())).flat_map(|t| var_refs(&t).into_iter().map(|(n, _)| n)).collect()
}

fn custom_reads(pairs: &[(String, JsValue)], ctx: &mut Context) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for (k, v) in pairs {
        let names = var_names(v, ctx);
        match out.iter_mut().find(|(x, _)| x == k) {
            Some(slot) => slot.1 = names,
            None => out.push((k.clone(), names)),
        }
    }
    out
}

/// The options `writtenValueProblems` takes: `reads` whether a var() of a
/// name reads a value; `root_tokens` Core's token definitions on the page's
/// root; the tokens Core sets on each surface.
pub struct Options<'a> {
    pub reads: Option<&'a dyn Fn(&str) -> bool>,
    pub root_tokens: JsValue,
    pub on_dark_defaults: JsValue,
    pub on_light_defaults: JsValue,
}

fn part(node: &JsValue, at: Vec<String>, depth: usize, out: &mut Vec<Problem>, ctx: &mut Context) {
    let Some(o) = node.as_object().filter(|o| !o.is_array()) else { return };
    if depth > 12 {
        return;
    }
    let pairs = entries(&o, ctx);
    let own: Vec<(String, JsValue)> = pairs.iter().filter(|(k, _)| k.starts_with("--")).cloned().collect();
    let own_reads = custom_reads(&own, ctx);
    for (k, v) in &pairs {
        let path = with(&at, &[k]);
        if is_plain_block(v, ctx) {
            part(v, path, depth + 1, out, ctx);
            continue;
        }
        if v.is_symbol() {
            out.push(Problem { path, why: format!("{k} holds a symbol, which has no text the build can write: give it a CSS value in quotes"), unbuildable: true });
            continue;
        }
        if boxed(v, ctx) {
            let p = value_of(v, ctx);
            if let Some(why) = non_text(k, &p, ctx) {
                out.push(problem(path, why));
            }
            continue;
        }
        let array = v.as_object().map_or(false, |o| o.is_array());
        if array || is_block(v) {
            let what = if array { "an array" } else { "an object" };
            match part_json_text(v, ctx) {
                None => out.push(Problem { path, why: format!("{k} holds {what} that holds itself, which has no text the build can write: give it a CSS value in quotes"), unbuildable: true }),
                Some(text) => out.push(problem(path, format!("{k} holds {what}, which the build writes as JSON text ({text}), a value no browser reads: give it a CSS value in quotes"))),
            }
            continue;
        }
        let why = non_text(k, v, ctx).or_else(|| if k.starts_with("--") { cycle_problem(k, &own_reads) } else { None });
        if let Some(why) = why {
            out.push(problem(path, why));
        }
    }
}

fn visit(surface: &JsValue, at: Vec<String>, defaults: &JsValue, o: &Options, out: &mut Vec<Problem>, ctx: &mut Context) {
    if !is_block(surface) || has(surface, "__built", ctx) {
        return;
    }
    let input = has(surface, "__inputTokens", ctx);
    let values_of = |map: &str, ctx: &mut Context| if map == "tokens" && input { get(surface, "__inputTokens", ctx) } else { get(surface, map, ctx) };
    let page = at.is_empty();
    let mut on_element: Vec<(String, JsValue)> = Vec::new();
    let mut spread = |v: &JsValue, on_element: &mut Vec<(String, JsValue)>, ctx: &mut Context| {
        if let Some(obj) = v.as_object().filter(|_| is_block(v)) {
            for (k, val) in entries(&obj, ctx) {
                match on_element.iter_mut().find(|(x, _)| *x == k) {
                    Some(slot) => slot.1 = val,
                    None => on_element.push((k, val)),
                }
            }
        }
    };
    if page {
        spread(&o.root_tokens, &mut on_element, ctx);
        if input {
            let t = get(surface, "tokens", ctx);
            spread(&t, &mut on_element, ctx);
        }
    }
    let local = values_of("localTokens", ctx);
    spread(&local, &mut on_element, ctx);
    let tokens = values_of("tokens", ctx);
    spread(&tokens, &mut on_element, ctx);
    let element_reads = custom_reads(&on_element, ctx);
    for map in ["tokens", "localTokens"] {
        let values = values_of(map, ctx);
        if is_block(&values) && !is_plain_block(&values, ctx) {
            out.push(problem(with(&at, &[map]), entries_not_read(map, &values, ctx)));
            continue;
        }
        let Some(obj) = values.as_object().filter(|_| is_block(&values)) else { continue };
        for (k, v) in entries(&obj, ctx) {
            if map == "tokens" {
                if let Some(d) = defaults.as_object() {
                    if d.has_own_property(boa_engine::JsString::from(k.as_str()), ctx).unwrap_or(false) {
                        let dv = d.get(boa_engine::JsString::from(k.as_str()), ctx).unwrap_or_default();
                        if dv.strict_equals(&v) {
                            continue;
                        }
                    }
                }
            }
            let block = is_block(&v) && !boxed(&v, ctx);
            let textless = if v.is_symbol() {
                Some("a symbol")
            } else if block && part_json_text(&v, ctx).is_none() {
                Some("an object that holds itself")
            } else if block && written_as(&v, ctx).is_none() {
                Some("an object with no text form (one made with no prototype)")
            } else {
                None
            };
            if let Some(t) = textless {
                out.push(Problem {
                    path: with(&at, &[map, &k]),
                    why: format!("{k} holds {t}, which has no text the build can write: give it a CSS value in quotes"),
                    unbuildable: true,
                });
                continue;
            }
            let why = token_name_problem(&k, &v)
                .or_else(|| token_value_problem(&k, &v, o.reads, ctx))
                .or_else(|| cycle_problem(&k, &element_reads));
            if let Some(why) = why {
                out.push(problem(with(&at, &[map, &k]), why));
            }
        }
    }
    let components = get(surface, "components", ctx);
    if let Some(c) = components.as_object().filter(|_| is_block(&components)) {
        for (name, styles) in entries(&c, ctx) {
            let Some(st) = styles.as_object().filter(|_| is_block(&styles)) else { continue };
            for (key, rules) in entries(&st, ctx) {
                part(&rules, with(&at, &["components", &name, &key]), 0, out, ctx);
            }
        }
    }
}

/// `writtenValueProblems(theme, options)`.
pub fn written_value_problems(theme: &JsValue, o: &Options, ctx: &mut Context) -> Vec<Problem> {
    let mut out = Vec::new();
    visit(theme, vec![], &JsValue::undefined(), o, &mut out, ctx);
    let or = |a: JsValue, b: JsValue| if a.is_null_or_undefined() { b } else { a };
    let dark = or(get(theme, "onDark", ctx), get(theme, "__onDark", ctx));
    visit(&dark, vec!["onDark".into()], &o.on_dark_defaults, o, &mut out, ctx);
    let light = or(get(theme, "onLight", ctx), get(theme, "__onLight", ctx));
    visit(&light, vec!["onLight".into()], &o.on_light_defaults, o, &mut out, ctx);
    let adaptations = get(theme, "adaptations", ctx);
    let rules = {
        let r = get(&adaptations, "rules", ctx);
        if r.is_null_or_undefined() {
            let a = get(theme, "__adaptations", ctx);
            get(&a, "rules", ctx)
        } else {
            r
        }
    };
    if let Some(a) = rules.as_object().filter(|o| o.is_array()).and_then(|a| JsArray::from_object(a).ok()) {
        let n = a.length(ctx).unwrap_or(0);
        for i in 0..n {
            let rule = a.get(i, ctx).unwrap_or_default();
            let value = get(&rule, "value", ctx);
            visit(&value, vec!["adaptations".into(), "rules".into(), i.to_string(), "value".into()], &JsValue::undefined(), o, &mut out, ctx);
        }
    }
    out
}

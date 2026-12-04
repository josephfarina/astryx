//! `judgeBlock` of `ownTokenProblems` (`_edit.mjs`): one block of what a
//! theme gives (its tokens and local tokens, its parts, its onDark and
//! onLight surfaces, each adaptation rule's value), judged with the rules
//! `set` uses.

use super::err::R;
use super::names::nearest;
use super::own_judge::OwnJudge as Judge;
use super::own_tokens::{label_of, At, Places};
use super::own_values::{as_written, custom_property_cycle, cycle_problem, describe_value, vars_in, J};
use super::style_keys::{css_pseudo_classes, inner_block, part_key_problem, vendor_properties, PartBlock};
use crate::json::Value;

type Where<'w> = &'w dyn Fn(&Places, &str, &str) -> At;

fn with(path: &[String], more: &[&str]) -> Vec<String> {
    let mut p = path.to_vec();
    p.extend(more.iter().map(|s| s.to_string()));
    p
}

fn uniq_push(v: &mut Vec<String>, xs: impl IntoIterator<Item = String>) {
    for x in xs {
        if !v.contains(&x) {
            v.push(x);
        }
    }
}

/// `refuse(at, key, why, value, loc)` of one block.
#[allow(clippy::too_many_arguments)]
fn refuse(j: &mut Judge, at: &[String], key: &str, why: String, value: String, loc: Option<At>, prefix: &str, wh: Where) {
    let scope = at.join(".");
    let label = label_of(at);
    let token = super::jsr::trim(&format!("{prefix}{}{key}", if label.is_empty() { String::new() } else { format!("{label} ") })).to_string();
    let at = match loc {
        Some(l) => l,
        None if !at.is_empty() || !prefix.is_empty() => wh(&j.places, &scope, key),
        None => j.places.where_of(key),
    };
    j.out.push(super::own_tokens::OwnProblem { token, key: Some(key.to_string()), value, why, run: vec![], line: at.line, file: at.file });
}

/// `pseudoTypo(key, states)`.
fn pseudo_typo(key: &str, states: &[String]) -> Option<(String, String, bool)> {
    let bare = super::jsr::replace_with(r#"\[[^\]]*\]|"[^"]*"|'[^']*'"#, "g", key, |m, _| " ".repeat(m[0].unwrap_or("").encode_utf16().count()));
    let classes = super::style_keys::css_pseudo_classes_list();
    let elements = super::style_keys::css_pseudo_elements();
    let one_colon = super::style_keys::one_colon_pseudo_elements();
    let common: Vec<String> = ["hover", "active", "focus", "focus-visible", "focus-within", "disabled"].iter().map(|s| s.to_string()).collect();
    for (byte, whole) in super::jsr::found_all(r"(::?)([a-z-]+)", "gi", &bare) {
        let index = super::jsr::len16(&bare[..byte]);
        let groups = super::jsr::exec(r"^(::?)([a-z-]+)$", "i", &whole).unwrap_or_default();
        let colons = groups.get(1).cloned().flatten().unwrap_or_default();
        let raw = groups.get(2).cloned().flatten().unwrap_or_default();
        let name = raw.to_lowercase();
        if name.starts_with('-') {
            continue;
        }
        let element = colons == "::";
        let known = if element { elements.contains(&name) } else { classes.contains(&name) || one_colon.contains(&name) };
        if known {
            continue;
        }
        let near = if element {
            nearest(&name, &elements, 3).into_iter().next()
        } else {
            let mut st: Vec<String> = states.to_vec();
            st.extend(common.iter().cloned());
            nearest(&name, &st, 3).into_iter().next().or_else(|| nearest(&name, &classes, 3).into_iter().next())
        };
        let Some(near) = near.filter(|n| *n != name) else { continue };
        let u: Vec<u16> = key.encode_utf16().collect();
        let end = index + whole.encode_utf16().count();
        let fixed = format!("{}{colons}{near}{}", String::from_utf16_lossy(&u[..index]), String::from_utf16_lossy(&u[end.min(u.len())..]));
        return Some((format!("{colons}{raw}"), fixed, element));
    }
    None
}

/// `judgeBlock(block, path, around, where, prefix)`.
pub fn judge_block(j: &mut Judge, block: &J, path: &[String], around: &[String], wh: Where, prefix: &str) -> R<()> {
    judge_block_in(j, block, path, around, wh, prefix, &[])
}

#[allow(clippy::too_many_arguments)]
pub fn judge_block_in(j: &mut Judge, block: &J, path: &[String], around: &[String], wh: Where, prefix: &str, root: &[String]) -> R<()> {
    if !block.is_object() {
        return Ok(());
    }
    let mut reads: Vec<String> = around.to_vec();
    uniq_push(&mut reads, vars_in(&block.get("tokens")));
    uniq_push(&mut reads, vars_in(&block.get("localTokens")));
    let surface = path.last().map_or(false, |l| l == "onDark" || l == "onLight");
    let fields = crate::commands::theme_build::input_fields::core_input_fields(&j.ctx.project.theme_file.to_string_lossy());
    let takes: Option<Vec<String>> = fields.and_then(|f| if path.is_empty() { Some(f.theme) } else if surface { Some(f.surface) } else { None });
    if let Some(takes) = &takes {
        let offered: Vec<String> = takes.iter().filter(|f| !f.starts_with("__")).cloned().collect();
        for k in block.keys() {
            if takes.contains(&k) {
                continue;
            }
            let near = nearest(&k, &offered, 3).into_iter().next();
            let whose = if path.is_empty() { "defineTheme takes".to_string() } else { format!("{} takes", label_of(path)) };
            let loc = if prefix.is_empty() { j.places.where_key(&path.join("."), &k) } else { None };
            refuse(j, path, &k, format!("{k} is no field {whose}, so the build reads nothing from it{}", near.map(|n| format!("; did you mean {n}?")).unwrap_or_default()), String::new(), loc, prefix, wh);
        }
    }
    // Tokens and local tokens are set on one element.
    let mut on_element: Vec<(String, J)> = vec![];
    for map in ["localTokens", "tokens"] {
        let m = block.get(map);
        if m.is_object() {
            for (k, v) in m.entries() {
                on_element.retain(|(x, _)| *x != k);
                on_element.push((k, v));
            }
        }
    }
    for map in ["tokens", "localTokens"] {
        let m = block.get(map);
        if !m.is_object() {
            continue;
        }
        let top = path.is_empty() && map == "tokens";
        let at: Vec<String> = if top && prefix.is_empty() { vec![] } else { with(path, &[map]) };
        let mut key_path = root.to_vec();
        key_path.extend(path.iter().cloned());
        let copies: Vec<String> = if map == "tokens" { j.copies.iter().find(|(p, _)| *p == key_path).map(|(_, c)| c.clone()).unwrap_or_default() } else { vec![] };
        for (k, v) in m.entries() {
            if copies.contains(&k) {
                continue;
            }
            if !copies.is_empty() && k.starts_with("--_") {
                refuse(j, &at, &k, format!("{k} is a private variable (--_*) that a defined theme's tokens carry, as they carry Core's own copies such as {}: the map is spread from one, so spread only the tokens you change, or extend that theme with extends", copies[0]), String::new(), None, prefix, wh);
                continue;
            }
            if map == "localTokens" && !v.is_undef() {
                if let Some(pv) = j.shadowed_part_var(&k, false) {
                    refuse_shadowed(j, &at, &k, &v, &pv, "in the page's localTokens", prefix, wh);
                    continue;
                }
            }
            if let Some(cycle) = custom_property_cycle(&k, &on_element) {
                if cycle.len() > 2 || (block.get("localTokens").is_object() && block.get("localTokens").has(&k)) {
                    let why = cycle_problem(&k, &on_element).unwrap_or_default();
                    refuse(j, &at, &k, why, as_written(&v), None, prefix, wh);
                    continue;
                }
            }
            token(j, block, path, &at, &k, &v, &reads, map == "tokens", surface, prefix, wh)?;
        }
    }
    let components = block.get("components");
    if components.is_object() {
        for (name, styles) in components.entries() {
            if styles.is_undef() {
                continue;
            }
            let cpath = with(path, &["components"]);
            let ckey = |j: &Judge| if prefix.is_empty() { j.places.where_key(&cpath.join("."), &name) } else { None };
            if !styles.is_object() {
                let loc = ckey(j);
                refuse(j, &cpath, &name, format!("{name} holds {}, which the build cannot read as a part's style keys: give it style keys, such as {name}: {{base: {{…}}}}, or remove it", describe_value(&styles)), String::new(), loc, prefix, wh);
                continue;
            }
            if j.ctx.project.target(&name).is_none() {
                let targets = j.ctx.project.targets.borrow().clone();
                let by_class = targets.iter().find(|t| format!(".{}", t["className"].as_str().unwrap_or("")) == name).and_then(|t| t["key"].as_str().map(String::from));
                let keys: Vec<String> = targets.iter().filter_map(|t| t["key"].as_str().map(String::from)).collect();
                let near = by_class.clone().or_else(|| nearest(&name, &keys, 3).into_iter().next());
                let tail = match (&by_class, &near) {
                    (Some(b), _) => format!("; the components map names a part by its key: {b}"),
                    (None, Some(n)) => format!("; did you mean {n}?"),
                    _ => String::new(),
                };
                let loc = ckey(j);
                refuse(j, &cpath, &name, format!("{name} is no component Core themes, so the build writes nothing for it{tail}"), String::new(), loc, prefix, wh);
                continue;
            }
            let npath = with(path, &["components", &name]);
            for (key, b) in styles.entries() {
                if matches!(b, J::Null) {
                    refuse(j, &npath, &key, format!("{key} holds null, which the build cannot read as a block: give it properties, such as {key}: {{color: …}}, or remove it"), String::new(), None, prefix, wh);
                } else if !b.is_undef() && !b.is_object() {
                    let shown = crate::json::stringify(&super::own_values::to_value(&b), 0);
                    refuse(j, &npath, &key, format!("{name}'s entries are style keys (such as base) that each hold a block of properties, and {key} holds {}, which the build cannot read as one: write it inside a style key, such as base: {{{key}: {shown}}}", describe_value(&b)), String::new(), None, prefix, wh);
                }
            }
            part(j, &styles, &npath, &reads, 0, PartBlock::Style, prefix, wh)?;
        }
    }
    for s in ["onDark", "onLight"] {
        judge_block_in(j, &block.get(s), &with(path, &[s]), &reads, wh, prefix, root)?;
    }
    if let J::Arr(rules) = block.get("adaptations").get("rules") {
        for (i, rule) in rules.iter().enumerate() {
            judge_block_in(j, &rule.get("value"), &with(path, &["adaptations", "rules", &i.to_string(), "value"]), &reads, wh, prefix, root)?;
        }
    }
    Ok(())
}

/// `refuseShadowed(at, k, v, partVar, where)`.
#[allow(clippy::too_many_arguments)]
fn refuse_shadowed(j: &mut Judge, at: &[String], k: &str, v: &J, pv: &(String, String), place: &str, prefix: &str, wh: Where) {
    let key = j.part_key_of(&pv.1);
    let typo = pv.0 != k;
    let written = as_written(v);
    let shown = crate::json::stringify(&Value::String(if written.is_empty() { "…".into() } else { written.clone() }), 0);
    let why = format!(
        "{}{} is a variable {} sets on its own element, so a value {place} never reaches it: set it on the part, components: {{{key}: {{base: {{'{}': {shown}}}}}}}",
        if typo { format!("\"{k}\" is not a design token; did you mean {}? ", pv.0) } else { String::new() },
        pv.0,
        pv.1,
        pv.0
    );
    refuse(j, at, k, why, written, None, prefix, wh);
}

/// `token(at, k, v, here, designMap)`.
#[allow(clippy::too_many_arguments)]
fn token(j: &mut Judge, block: &J, path: &[String], at: &[String], k: &str, v: &J, here: &[String], design_map: bool, surface: bool, prefix: &str, wh: Where) -> R<()> {
    let loc = if !at.is_empty() || !prefix.is_empty() { wh(&j.places, &at.join("."), k) } else { j.places.where_of(k) };
    if design_map && !j.known.contains_key(k) {
        let names: Vec<String> = j.known.keys().cloned().collect();
        if let Some(near) = nearest(k, &names, 3).into_iter().next() {
            refuse(j, at, k, format!("\"{k}\" is not a design token, so the build writes a custom property nothing reads; did you mean {near}? A custom property of the theme's own goes in localTokens"), as_written(v), None, prefix, wh);
            return Ok(());
        }
        if let Some(pv) = j.shadowed_part_var(k, true) {
            refuse_shadowed(j, at, k, v, &pv, "in the page's tokens", prefix, wh);
            return Ok(());
        }
    }
    if k.starts_with("--_") {
        refuse(j, at, k, format!("{k} is a private variable (--_*), which Core sets itself, so the build refuses a theme that sets one: remove it"), String::new(), None, prefix, wh);
        return Ok(());
    }
    if v.is_undef() {
        return Ok(());
    }
    if at.is_empty() && prefix.is_empty() && j.named.iter().any(|n| n == k) {
        return Ok(());
    }
    let element = if surface && !at.iter().any(|x| x == "components") {
        let core = if path.last().map(|s| s.as_str()) == Some("onDark") { j.loaded.on_dark.clone() } else { j.loaded.on_light.clone() };
        let mut e: Vec<(String, J)> = core.entries();
        for map in ["localTokens", "tokens"] {
            for (x, y) in block.get(map).entries() {
                e.retain(|(n, _)| *n != x);
                e.push((x, y));
            }
        }
        Some(super::own_tokens::element_map(&e))
    } else {
        None
    };
    let file = j.file_name(&loc);
    if let Some(why) = j.judge(k, v, &file, here, element.as_ref())? {
        refuse(j, at, k, why, as_written(v), None, prefix, wh);
    }
    Ok(())
}

/// `part(node, at, outer, depth, kind)`: a part's style block.
#[allow(clippy::too_many_arguments)]
fn part(j: &mut Judge, node: &J, at: &[String], outer: &[String], depth: usize, kind: PartBlock, prefix: &str, wh: Where) -> R<()> {
    if !node.is_object() || depth > 12 {
        return Ok(());
    }
    let named = at.iter().rposition(|x| x == "components").and_then(|i| at.get(i + 1)).cloned();
    let component = named.clone().filter(|n| j.ctx.project.target(n).is_some());
    let target = component.as_ref().and_then(|c| j.ctx.project.target(c));
    let part_vars: Vec<(String, String)> = match &target {
        Some(t) => j.vars.iter().filter(|x| x["component"] == t["component"]).filter_map(|x| Some((x["name"].as_str()?.to_string(), x["default"].as_str().unwrap_or("").to_string()))).collect(),
        None => vec![],
    };
    let mut here: Vec<String> = outer.to_vec();
    uniq_push(&mut here, vars_in(node));
    uniq_push(&mut here, part_vars.iter().filter(|(n, _)| j.element_vars.contains(n)).map(|(n, _)| n.clone()));
    let states: Vec<String> = target.as_ref().and_then(|t| t["states"].as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let pseudo = css_pseudo_classes();
    let scope = at.join(".");
    for (k, v) in node.entries() {
        if depth == 0 && !v.is_object() {
            continue;
        }
        if depth > 0 && v.is_object() && super::jsr::test("^[a-z-]+$", "i", &k) && (pseudo.contains(&k.to_lowercase()) || states.contains(&k)) {
            let loc = j.places.where_key(&scope, &k);
            refuse(j, at, &k, format!("{k} holds a block, and a pseudo-class starts with a colon: write it as ':{k}'"), String::new(), loc, prefix, wh);
            continue;
        }
        if k.starts_with(':') {
            if let Some((written, fixed, element)) = pseudo_typo(&k, &states) {
                let loc = j.places.where_key(&scope, &k);
                refuse(j, at, &k, format!("{written} is no {} a browser knows, so the build writes a selector that never matches; did you mean {fixed}?", if element { "pseudo-element" } else { "pseudo-class" }), String::new(), loc, prefix, wh);
                continue;
            }
        }
        let unwritable = if depth == 0 {
            None
        } else {
            match part_key_problem(&k, &super::own_values::to_value(&v), kind)? {
                Some(p) => Some(p),
                None if k.starts_with("--") => {
                    let customs: Vec<(String, J)> = node.entries().into_iter().filter(|(n, _)| n.starts_with("--")).collect();
                    cycle_problem(&k, &customs)
                }
                None => None,
            }
        };
        if let Some(why) = unwritable {
            let is_pseudo = k.starts_with(':');
            let loc = if is_pseudo { j.places.where_key(&scope, &k) } else { None };
            refuse(j, at, &k, why, if is_pseudo { String::new() } else { as_written(&v) }, loc, prefix, wh);
            continue;
        }
        if k.starts_with("--") && component.is_some() && !v.is_undef() {
            let comp = component.clone().unwrap();
            let own = part_vars.iter().find(|(n, _)| *n == k).cloned();
            let other = if own.is_some() { None } else { j.shadowed_part_var(&k, false) };
            if let Some(o) = other.filter(|o| Some(o.1.as_str()) != target.as_ref().and_then(|t| t["component"].as_str())) {
                refuse_shadowed(j, at, &k, &v, &o, &format!("on {}", named.clone().unwrap_or_default()), prefix, wh);
                continue;
            }
            let near = if own.is_none() && k.starts_with(&format!("--{comp}-")) && !j.read_vars.contains(&k) {
                let names: Vec<String> = part_vars.iter().map(|(n, _)| n.clone()).collect();
                nearest(&k, &names, 3).into_iter().next()
            } else {
                None
            };
            if let Some(near) = near {
                let list = part_vars.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>().join(", ");
                refuse(j, at, &k, format!("{k} is no variable {comp} reads ({list}), and nothing in the theme reads it, so the build writes a custom property that never applies; did you mean {near}?"), as_written(&v), None, prefix, wh);
                continue;
            }
            let reads = own.as_ref().and_then(|(_, d)| super::jsr::exec(&format!(r"^var\(\s*({})\s*\)$", super::typed_value::CUSTOM_PROPERTY), "i", d)).and_then(|m| m[1].clone());
            if let Some(reads) = reads.filter(|r| j.known.contains_key(r)) {
                let loc = wh(&j.places, &scope, &k);
                let file = j.file_name(&loc);
                if let Some(why) = j.judge(&reads, &v, &file, &here, None)? {
                    let why = super::jsr::replace(r"\.+$", "", &why, "");
                    refuse(j, at, &k, format!("{k} defaults to var({reads}), so it takes what {reads} takes: {why}"), as_written(&v), None, prefix, wh);
                }
                continue;
            }
        }
        if k.starts_with("--") {
            token(j, node, at, at, &k, &v, &here, false, false, prefix, wh)?;
            continue;
        }
        if v.is_block() {
            let next = if depth == 0 { PartBlock::Style } else { inner_block(&k, kind) };
            part(j, &v, &with(at, &[&k]), &here, depth + 1, next, prefix, wh)?;
            continue;
        }
        let prop = super::jsr::replace_with(r"[A-Z]", "g", &k, |m, _| format!("-{}", m[0].unwrap_or("").to_lowercase()));
        if prop.starts_with('-') {
            let bare = super::jsr::replace(r"^-[a-z]+-", "", &prop, "");
            let vendor = vendor_properties();
            if !v.is_undef() && !vendor.contains(&prop) && !super::tables::css_properties().contains(&bare) {
                let near = nearest(&prop, &vendor, 3).into_iter().next();
                refuse(j, at, &k, format!("{k} is no vendor property a browser knows, so the build writes a declaration no browser reads{}", near.map(|n| format!("; did you mean '{n}'?")).unwrap_or_default()), String::new(), None, prefix, wh);
            }
            continue;
        }
        if v.is_undef() {
            continue;
        }
        let loc = wh(&j.places, &scope, &k);
        if matches!(v, J::Null) && (super::tables::css_properties().contains(&prop) || super::jsr::test("^[:@]", "", &k)) {
            continue;
        }
        if !super::tables::css_properties().contains(&prop) {
            let camel: Vec<String> = css_properties_in_order().iter().map(|p| super::jsr::replace_with(r"-([a-z])", "g", p, |m, _| m[1].unwrap_or("").to_uppercase())).collect();
            let near = nearest(&k, &camel, 3).into_iter().next();
            refuse(j, at, &k, format!("{k} is not a CSS property, so the build writes a declaration no browser reads{}", near.map(|n| format!("; did you mean {n}?")).unwrap_or_default()), String::new(), None, prefix, wh);
            continue;
        }
        let file = j.file_name(&loc);
        if let Some(why) = j.judge_property(&prop, &v, &file, &here, component.as_deref())? {
            let value = v.as_str().map(String::from).unwrap_or_default();
            refuse(j, at, &prop, why, value, Some(loc), prefix, wh);
        }
    }
    Ok(())
}

/// `cssProperties()`, in the order the data lists them.
fn css_properties_in_order() -> Vec<String> {
    super::tables::data()["cssProperties"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

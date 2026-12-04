//! Ports from `_settings.mjs` and `_parts.mjs` of where a setting lands:
//! the groups `--on` takes (`groupsOf`, `familyRoles`), the parts a setting
//! styles (`partsOf` and the frames, fills, borders and corners it reads),
//! the controls that grow with their content, a part's states (`stateSlot`,
//! `partStates`, `controlOf`), and the bars a height reaches (`barRows`).

use super::js::*;
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::names::kebab;
use crate::json::Value;
use indexmap::IndexMap;
use std::rc::Rc;

/// The part census record of a part (`C.MAP[part]`).
pub fn rec<'a>(ctx: &'a Ctx, part: &str) -> Option<&'a Obj> {
    ctx.c.map.get(part).and_then(|v| v.as_object())
}

/// `C.MAP[part]?.<k>`.
pub fn rec_field<'a>(ctx: &'a Ctx, part: &str, k: &str) -> Option<&'a Value> {
    rec(ctx, part).and_then(|r| r.get(k))
}

/// `C.MAP[part]?.own ?? {}` as an object.
pub fn own_of<'a>(ctx: &'a Ctx, part: &str) -> Option<&'a Obj> {
    rec_field(ctx, part, "own").and_then(|v| v.as_object())
}

/// `C.MAP[part]?.at?.[prop]`.
pub fn at_of<'a>(ctx: &'a Ctx, part: &str, prop: &str) -> Option<&'a Obj> {
    rec_field(ctx, part, "at").and_then(|v| v.get(prop)).and_then(|v| v.as_object())
}

/// `C.MAP[part]?.contains ?? []`.
pub fn contains(ctx: &Ctx, part: &str) -> Vec<String> {
    strs(rec_field(ctx, part, "contains"))
}

/// `ctx.project.target.get(t)`.
pub fn target(ctx: &Ctx, t: &str) -> Option<Value> {
    ctx.project.target(t)
}

/// `ctx.project.target.has(t)`.
pub fn has_target(ctx: &Ctx, t: &str) -> bool {
    ctx.project.targets.borrow().iter().any(|x| x["key"].as_str() == Some(t))
}

/// The keys of `ctx.project.target`, in order.
pub fn target_keys(ctx: &Ctx) -> Vec<String> {
    ctx.project.targets.borrow().iter().filter_map(|x| x["key"].as_str().map(String::from)).collect()
}

/// A target's states (`t.states ?? []`).
pub fn target_states(ctx: &Ctx, t: &str) -> Vec<String> {
    target(ctx, t).map(|x| strs(x.get("states"))).unwrap_or_default()
}

/// A target's component.
pub fn component_of(ctx: &Ctx, t: &str) -> Option<String> {
    target(ctx, t).and_then(|x| x.get("component").and_then(|c| c.as_str()).map(String::from))
}

/// `censusStatesOf(project, part)`.
pub fn census_states_of(ctx: &Ctx, part: &str) -> Vec<String> {
    if !has_target(ctx, part) {
        return vec![];
    }
    ctx.project.census_states.borrow().get(part).cloned().unwrap_or_default()
}

/// `groupsOf(ctx)`: every group `--on` takes, by name.
pub fn groups_of(ctx: &Ctx) -> Rc<IndexMap<String, Vec<String>>> {
    if let Some(g) = ctx.run.borrow().groups.clone() {
        return g;
    }
    let mut table: IndexMap<String, Vec<String>> = IndexMap::new();
    for (name, members) in families() {
        table.insert(name.clone(), members.clone());
    }
    let statuses: Vec<String> = crate::commands::experimental::theme_editor::palette::STATUS_TOKEN.iter().map(|(_, t)| t.to_string()).collect();
    let roles = family_roles(ctx, &families().get("inputs").cloned().unwrap_or_default(), &statuses);
    for name in group_roles() {
        if let Some(r) = roles.get(name) {
            if !r.is_empty() && !has_target(ctx, name) {
                table.insert(name.clone(), r.clone());
            }
        }
    }
    let g = Rc::new(table);
    ctx.run.borrow_mut().groups = Some(g.clone());
    g
}

/// `membersOf(ctx, name)`.
pub fn members_of(ctx: &Ctx, name: &str) -> Vec<String> {
    groups_of(ctx).get(name).cloned().unwrap_or_else(|| vec![name.to_string()])
}

/// The members of a group, or none.
pub fn group(ctx: &Ctx, name: &str) -> Option<Vec<String>> {
    groups_of(ctx).get(name).cloned()
}

const CONTROL_HEIGHT_PROPS: &str = r"^(height|min-height|block-size)$";
const CONTROL_SIZE_TOKEN: &str = r"^--size-element-(sm|md|lg)$";

/// `familyRoles(C, project, inputs, statusWords)`.
pub fn family_roles(ctx: &Ctx, inputs: &[String], status_words: &[String]) -> IndexMap<String, Vec<String>> {
    let mut out: IndexMap<String, Vec<String>> = IndexMap::new();
    for k in ["button-like", "overlays", "option-rows", "selected-items", "accent-fills", "inset-fields", "status-surfaces", "overlay-headers", "controls"] {
        out.insert(k.to_string(), vec![]);
    }
    let values = |key: &str, prop: &str, keep: &dyn Fn(&str) -> bool| -> Vec<String> {
        at_of(ctx, key, prop).map(|m| m.iter().filter(|(c, _)| keep(c)).map(|(_, v)| js_str(Some(v)).trim().to_string()).collect()).unwrap_or_default()
    };
    let clear = |v: &str| jsr::test(r"^(?:transparent|none|rgba\(0, ?0, ?0, ?0\))$", "", v);
    let targets: Vec<Value> = ctx.project.targets.borrow().clone();
    let comps = ctx.project.components();
    for tg in &targets {
        let key = tg["key"].as_str().unwrap_or("").to_string();
        let Some(r) = rec(ctx, &key) else { continue };
        let tags = strs(r.get("tags"));
        let tg_states = strs(tg.get("states"));
        let mut states = tg_states.clone();
        states.extend(keys(r.get("attrs")));
        let selectable = states.iter().any(|st| st == "selected" || st == "active");
        let highlighted = states.iter().any(|st| st == "highlighted");
        let pressed = json(r.get("at").unwrap_or(&Value::Object(Obj::new()))).contains("data-astryx-press");
        let doc_states: Vec<String> = tg_states.clone();
        let rest = values(&key, "background-color", &|cond: &str| {
            !jsr::test(r"[\s:\[]", "", cond)
                && (cond == "always"
                    || cond.split(',').all(|kv| {
                        let mut it = kv.split('=');
                        let k = it.next().unwrap_or("");
                        let v = it.next();
                        Some(k) != v && !doc_states.iter().any(|d| d == k) && !k.starts_with("aria-")
                    }))
        });
        let comp = tg.get("component").and_then(|c| c.as_str()).and_then(|c| comps.get(c));
        let own = comp.and_then(|c| c.get("targets")).and_then(|t| t.get(0)).and_then(|t| t.get("className")).and_then(|c| c.as_str()) == Some(&format!("astryx-{key}"));
        let category = comp.and_then(|c| c.get("category")).and_then(|c| c.as_str()).unwrap_or("").to_string();
        if !tags.is_empty() && tags.iter().all(|t| t == "button") && pressed && !selectable && !highlighted && (rest.iter().any(|v| !clear(v)) || states.iter().any(|st| jsr::test("pressed", "i", st))) {
            out["button-like"].push(key.clone());
        }
        if category == "Overlay" && own && values(&key, "background-color", &|c: &str| !jsr::test(r"[\s:\[]", "", c)).iter().any(|v| jsr::test(r"--color-background-(?:surface|popover)\b", "", v)) {
            out["overlays"].push(key.clone());
        }
        if !tags.is_empty() && tags.iter().all(|t| t == "div" || t == "li") && !rest.is_empty() && rest.iter().all(|v| clear(v)) && (highlighted || (pressed && !selectable)) {
            out["option-rows"].push(key.clone());
        }
        if selectable && values(&key, "background-color", &|c: &str| jsr::test(r"(?:^|,)(?:selected=selected|active=active)(?:,|$)", "", c) && !jsr::test(r"[\s:\[]", "", c)).iter().any(|v| !clear(v)) {
            out["selected-items"].push(key.clone());
        }
        if rest.iter().any(|v| v == "var(--color-accent)") {
            out["accent-fills"].push(key.clone());
        }
        if inputs.contains(&key) || rest.iter().any(|v| v == "var(--color-track)") {
            out["inset-fields"].push(key.clone());
        }
        let status_props: Vec<String> = r
            .get("attrs")
            .and_then(|a| a.as_object())
            .map(|m| m.iter().filter(|(_, vals)| vals.as_array().map_or(false, |a| a.iter().any(|v| status_words.contains(&js_str(Some(v)))))).map(|(k, _)| k.clone()).collect())
            .unwrap_or_default();
        if !status_props.is_empty() {
            let fills: Vec<(String, String)> = at_of(ctx, &key, "background-color").map(|m| m.iter().filter(|(c, _)| !jsr::test(r"[\s:\[]", "", c)).map(|(c, v)| (c.clone(), js_str(Some(v)))).collect()).unwrap_or_default();
            let status_fill = format!(r"--color-(?:background-)?(?:{})\b", status_words.join("|"));
            let by_status: Vec<&(String, String)> = fills.iter().filter(|(c, _)| status_props.iter().any(|k| jsr::test(&format!("(?:^|,){k}="), "", c))).collect();
            let distinct: std::collections::HashSet<&String> = fills.iter().map(|(_, v)| v).collect();
            if contains(ctx, &key).iter().any(|c| c == "button") && (by_status.iter().any(|(_, v)| jsr::test(&status_fill, "", v)) || distinct.len() > 1) {
                out["status-surfaces"].push(key.clone());
            }
        }
        if category == "Overlay" && !own && contains(ctx, &key).iter().any(|c| c == "heading") && contains(ctx, &key).iter().any(|c| c == "button") {
            out["overlay-headers"].push(key.clone());
        }
        let sized_own = |part: &str| -> bool {
            own_of(ctx, part).map_or(false, |o| o.iter().any(|(prop, v)| jsr::test(CONTROL_HEIGHT_PROPS, "", prop) && keys(v.get("tokens")).iter().any(|t| jsr::test(CONTROL_SIZE_TOKEN, "", t))))
        };
        let tg_comp = tg.get("component").cloned().unwrap_or(Value::Null);
        let sized = sized_own(&key) || (own && inputs.contains(&key) && targets.iter().any(|t| t["key"].as_str() != Some(key.as_str()) && t.get("component").cloned().unwrap_or(Value::Null) == tg_comp && sized_own(t["key"].as_str().unwrap_or(""))));
        if sized && (inputs.contains(&key) || out["button-like"].contains(&key) || (category == "Form Controls" && own)) {
            out["controls"].push(key.clone());
        }
    }
    out
}

/// `partHasWhen(ctx, part, when, sep)`.
pub fn part_has_when(ctx: &Ctx, part: &str, when: Option<&str>, sep: &str) -> bool {
    let Some(when) = when.filter(|w| !w.is_empty()) else { return true };
    let values = variant_values(ctx, part);
    jsr::split(sep, "", when).iter().all(|term| {
        let mut it = term.split(':');
        let axis = it.next().unwrap_or("");
        let value = it.next();
        match (values.get(axis), value) {
            (Some(vals), Some(v)) => vals.iter().any(|x| x == v),
            (Some(_), None) => false,
            _ => false,
        }
    })
}

/// `C.variantValues(target)`.
pub fn variant_values(ctx: &Ctx, part: &str) -> IndexMap<String, Vec<String>> {
    ctx.c.variant_values(&ctx.project, part)
}

/// `partsOf(ctx, s)`: the parts a setting styles. `id` is the setting's
/// place in the theme's settings (`ctx.themeSettings`), for the frame
/// that piece narrows; none for a setting made for one write.
pub fn parts_of(ctx: &Ctx, s: &Obj, id: Option<usize>) -> Vec<String> {
    let Some(on) = tf(s, "on") else { return vec![] };
    let thing = js_str(s.get("thing"));
    if thing == "font" {
        return vec![];
    }
    let has = |t: &String| has_target(ctx, t);
    let spread = |members: Vec<String>| -> Vec<String> {
        if jsr::test(r"^border(?!.*radius)(-|$)", "", &thing) {
            uniq(members.iter().flat_map(|t| border_parts(ctx, t)))
        } else if jsr::test(r"^background(-color)?$", "", &thing) {
            uniq(members.iter().flat_map(|t| fill_parts(ctx, t)))
        } else {
            members
        }
    };
    if let Some(g) = group(ctx, on) {
        return spread(g.into_iter().filter(|t| has(t)).collect());
    }
    let fam = family_of(on);
    let when = sf(s, "when");
    let takes_when = |m: &String| m == on || part_has_when(ctx, m, when, ",");
    let controls: Option<Vec<String>> = if jsr::test(CONTROL_HEIGHT_PROPS, "", &kebab(&thing)) { Some(group(ctx, "controls").unwrap_or_default()) } else { None };
    let keeps_own_height = |m: &String| match &controls {
        None => true,
        Some(c) => c.iter().any(|x| x == on) || m == on || !group(ctx, fam.as_deref().unwrap_or("")).unwrap_or_default().iter().any(|x| c.contains(x)),
    };
    if let Some(f) = &fam {
        if only_means(Some(on)) == "member" && !truthy(s, "only") {
            return spread(group(ctx, f).unwrap_or_default().into_iter().filter(|m| has(m)).filter(|m| drawn_alike(ctx, s, m)).filter(|m| takes_when(m)).filter(|m| keeps_own_height(m)).collect());
        }
    }
    match box_frame_of(ctx, s, id) {
        Some(frame) => vec![frame],
        None => vec![on.to_string()],
    }
}

pub const FRAME_THING: &str = r"^(?:box-shadow|border(?:-(?:width|style|color))?|border(?:-(?:top|bottom)-(?:left|right))?-radius|border-(?:start|end)-(?:start|end)-radius)$";
pub const FILL_THING: &str = r"^background(?:-color|-image)?$";

/// `boxFrameOf(ctx, s)`.
pub fn box_frame_of(ctx: &Ctx, s: &Obj, id: Option<usize>) -> Option<String> {
    let on = tf(s, "on")?;
    if families().contains_key(on) {
        return None;
    }
    let thing = kebab(&js_str(s.get("thing")));
    if !jsr::test(FRAME_THING, "", &thing) {
        return None;
    }
    let settings: Vec<Obj> = ctx.run.borrow().theme_settings.as_ref().map(|v| v.iter().map(|x| x.fields.clone()).collect()).unwrap_or_default();
    if let Some((wid, wider)) = wider_frame_of(&settings, s, id) {
        return box_frame_of(ctx, &wider, Some(wid));
    }
    if fills_part(&settings, on, s.get("mode"), s.get("when")) {
        return None;
    }
    if let Some(own) = own_of(ctx, on) {
        if own.keys().any(|k| jsr::test(r"^(?:border(?!.*radius)|background)", "", k)) {
            return None;
        }
    }
    row_frame_of(ctx, on)
}

fn drawn_alike(ctx: &Ctx, s: &Obj, member: &str) -> bool {
    let on = tf(s, "on");
    if Some(member) == on || on.is_none() {
        return true;
    }
    let thing = js_str(s.get("thing"));
    if thing.starts_with("--") {
        return true;
    }
    let prop = if thing == "corners" { "border-radius".to_string() } else { kebab(&thing) };
    let rest = |part: &str| -> Option<String> {
        let at = at_of(ctx, part, &prop)?;
        let mut vals: Vec<String> = at.iter().filter(|(c, _)| !c.contains(':')).map(|(_, v)| js_str(Some(v)).trim().to_string()).collect();
        if vals.is_empty() {
            return None;
        }
        vals = uniq(vals);
        vals.sort();
        Some(vals.join(" | "))
    };
    let a = rest(on.unwrap());
    let b = rest(member);
    a.is_none() || b.is_none() || a == b
}

/// `rowFrameOf(ctx, part)`.
pub fn row_frame_of(ctx: &Ctx, part: &str) -> Option<String> {
    let component = component_of(ctx, part)?;
    let edges = rounded_parts_inside(ctx, part);
    let own: Vec<&String> = edges.iter().filter(|t| t.as_str() != part && component_of(ctx, t).as_deref() == Some(component.as_str())).collect();
    if own.is_empty() {
        return None;
    }
    let mut cands: Vec<String> = contains(ctx, part)
        .into_iter()
        .filter(|t| {
            !edges.contains(t)
                && component_of(ctx, t).as_deref() == Some(component.as_str())
                && !own_of(ctx, t).map_or(false, |o| o.keys().any(|k| jsr::test(r"^border(?!.*radius)", "", k)))
                && own.iter().all(|e| strs(rec_field(ctx, t, "repeats")).contains(e))
        })
        .collect();
    cands.sort_by_key(|a| contains(ctx, a).len());
    cands.into_iter().next()
}

/// `isRowFrame(ctx, part)`.
pub fn is_row_frame(ctx: &Ctx, part: &str) -> bool {
    target_keys(ctx).iter().any(|k| k != part && row_frame_of(ctx, k).as_deref() == Some(part))
}

/// `roundedPartsInside(ctx, part)`.
pub fn rounded_parts_inside(ctx: &Ctx, part: &str) -> Vec<String> {
    let Some(r) = rec(ctx, part) else { return vec![] };
    if r.get("own").and_then(|o| o.get("border-radius")).map_or(false, |v| !v.is_null()) {
        return vec![];
    }
    strs(r.get("contains")).into_iter().filter(|t| own_of(ctx, t).and_then(|o| o.get("border-radius")).map_or(false, |v| !v.is_null()) && t.starts_with(&format!("{part}-")) && has_target(ctx, t)).collect()
}

/// `borderParts(ctx, part)`.
pub fn border_parts(ctx: &Ctx, part: &str) -> Vec<String> {
    if own_of(ctx, part).map_or(false, |o| o.keys().any(|k| jsr::test(r"^border(?!.*radius)", "", k))) {
        return vec![part.to_string()];
    }
    let inner: Vec<String> = rounded_parts_inside(ctx, part).into_iter().filter(|t| t != part && draws_border(ctx, t)).collect();
    if inner.is_empty() {
        vec![part.to_string()]
    } else {
        inner
    }
}

fn draws_border(ctx: &Ctx, part: &str) -> bool {
    own_of(ctx, part).map_or(false, |o| {
        o.iter().any(|(k, r)| jsr::test(r"^border(?:-(?:top|right|bottom|left))?-(?:style|width)$", "", k) && strs(r.get("values")).iter().any(|v| !jsr::test(r"^(?:none|hidden|0(?:px)?)$", "", v.trim())))
    })
}

/// `fillParts(ctx, part)`.
pub fn fill_parts(ctx: &Ctx, part: &str) -> Vec<String> {
    let fills = |p: &str| own_of(ctx, p).map_or(false, |o| truthy(o, "background-color") || truthy(o, "background"));
    if fills(part) {
        return vec![part.to_string()];
    }
    let inner: Vec<String> = corner_parts(ctx, part).into_iter().filter(|t| t != part && fills(t)).collect();
    if inner.is_empty() {
        vec![part.to_string()]
    } else {
        inner
    }
}

/// `cornerParts(ctx, part)`.
pub fn corner_parts(ctx: &Ctx, part: &str) -> Vec<String> {
    let Some(r) = rec(ctx, part) else { return vec![part.to_string()] };
    if r.get("own").map_or(false, |o| truthy(o.as_object().unwrap_or(&Obj::new()), "border-radius")) {
        return vec![part.to_string()];
    }
    let inner = rounded_parts_inside(ctx, part);
    if inner.is_empty() {
        vec![part.to_string()]
    } else {
        inner
    }
}

/// `fillsPart(settings, part, scope)`.
pub fn fills_part(settings: &[Obj], part: &str, mode: Option<&Value>, when: Option<&Value>) -> bool {
    settings.iter().any(|x| {
        sf(x, "on") == Some(part)
            && sf(x, "source") == Some("property")
            && !truthy(x, "state")
            && (!truthy(x, "mode") || x.get("mode") == mode)
            && when_covers(x.get("when"), when)
            && jsr::test(FILL_THING, "", &kebab(&js_str(x.get("thing"))))
            && gives_edge(x, None)
    })
}

/// `widerFrameOf(settings, s)`: with its place in the settings.
pub fn wider_frame_of(settings: &[Obj], s: &Obj, id: Option<usize>) -> Option<(usize, Obj)> {
    if !truthy(s, "mode") && !truthy(s, "when") {
        return None;
    }
    let pieces = |w: Option<&Value>| match w {
        None | Some(Value::Null) => 0,
        v => js_str(v).split('+').filter(|x| !x.is_empty()).count(),
    };
    settings.iter().enumerate().find(|(i, x)| {
        Some(*i) != id
            && x.get("on") == s.get("on")
            && sf(x, "source") == Some("property")
            && !truthy(x, "state")
            && jsr::test(FRAME_THING, "", &kebab(&js_str(x.get("thing"))))
            && (!truthy(x, "mode") || x.get("mode") == s.get("mode"))
            && when_covers(x.get("when"), s.get("when"))
            && ((truthy(s, "mode") && !truthy(x, "mode")) || pieces(x.get("when")) < pieces(s.get("when")))
    }).map(|(i, x)| (i, x.clone()))
}

/// `whenCovers(wide, narrow)`.
pub fn when_covers(wide: Option<&Value>, narrow: Option<&Value>) -> bool {
    let w = match wide {
        None | Some(Value::Null) => return true,
        Some(Value::String(s)) if s.is_empty() => return true,
        Some(Value::Bool(false)) => return true,
        v => js_str(v),
    };
    let n = match narrow {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    };
    let pieces: Vec<&str> = n.split('+').filter(|x| !x.is_empty()).collect();
    w.split('+').all(|p| pieces.contains(&p))
}

/// `seeThrough(value)`.
pub fn see_through(value: Option<&Value>) -> bool {
    let v = match value {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    };
    jsr::test(r"^(?:none|hidden|initial|unset|0(?:px)?|transparent)$", "i", v.trim()) || super::colors::alpha_of_value(value) == 0.0
}

/// `givesEdge(x, state)`: `state` None, Some(None) for true (any), or a state.
pub fn gives_edge(x: &Obj, state: Option<Option<&str>>) -> bool {
    let thing = kebab(&match x.get("thing") {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    });
    let state_ok = !truthy(x, "state") || matches!(state, Some(None)) || matches!(state, Some(Some(st)) if sf(x, "state") == Some(st));
    state_ok && (jsr::test(FILL_THING, "", &thing) || jsr::test(r"^(?:border(?!.*radius)|box-shadow|outline)", "", &thing)) && !see_through(x.get("value"))
}

/// `growsWithContent(ctx, part, when)`.
pub fn grows_with_content(ctx: &Ctx, part: &str, when: Option<&str>) -> bool {
    if !group(ctx, "controls").unwrap_or_default().iter().any(|x| x == part) {
        return false;
    }
    let terms: Vec<Vec<String>> = when.map(|w| jsr::split(r"[+,]", "", w).iter().map(|t| t.trim().split(':').map(String::from).collect()).collect()).unwrap_or_default();
    let drawn_for = |cond: &str| {
        terms.iter().all(|t| {
            let axis = &t[0];
            let value = t.get(1);
            let named = cond.split(',').map(|c| c.split('=').collect::<Vec<_>>()).find(|a| a[0] == axis);
            match named {
                None => true,
                Some(a) => a.get(1).map(|x| x.to_string()) == value.cloned(),
            }
        })
    };
    let reads_size = |prop: &str| at_of(ctx, part, prop).map_or(false, |m| m.iter().any(|(c, v)| drawn_for(c) && jsr::test(r"var\(\s*--size-element-(sm|md|lg)\b", "", &js_str(Some(v)))));
    reads_size("min-height") && !reads_size("height")
}

/// `variantsNotGrowing(ctx, part)`.
pub fn variants_not_growing(ctx: &Ctx, part: &str) -> Vec<String> {
    if !grows_with_content(ctx, part, None) {
        return vec![];
    }
    for (axis, values) in entries(rec_field(ctx, part, "attrs")) {
        let vals = strs(Some(&values));
        let not: Vec<String> = vals.iter().filter(|v| !grows_with_content(ctx, part, Some(&format!("{axis}:{v}")))).cloned().collect();
        if !not.is_empty() && not.len() < vals.len() {
            return not.into_iter().map(|v| format!("{axis}:{v}")).collect();
        }
    }
    vec![]
}

/// `notGrowingWhens(ctx, part, when)`.
pub fn not_growing_whens(ctx: &Ctx, part: &str, when: Option<&str>) -> Vec<String> {
    if when.map_or(false, |w| w.contains(',')) {
        return vec![];
    }
    let axes: Vec<String> = when.map(|w| w.split('+').map(|t| t.trim().split(':').next().unwrap_or("").to_string()).collect()).unwrap_or_default();
    variants_not_growing(ctx, part)
        .into_iter()
        .filter(|v| !axes.contains(&v.split(':').next().unwrap_or("").to_string()))
        .map(|v| match when {
            None => v,
            Some(w) => format!("{w}+{v}"),
        })
        .collect()
}

/// `isControlHeight(ctx, s)`.
pub fn is_control_height(ctx: &Ctx, s: &Obj) -> bool {
    let prop = kebab(&match s.get("thing") {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    });
    if prop == "height" || prop == "block-size" {
        return true;
    }
    let Some(on) = sf(s, "on") else { return false };
    if prop != "min-height" {
        return false;
    }
    let controls = group(ctx, "controls").unwrap_or_default();
    let reached: Vec<String> = members_of(ctx, on).into_iter().filter(|t| controls.contains(t)).collect();
    !reached.is_empty() && reached.iter().all(|t| grows_with_content(ctx, t, sf(s, "when")))
}

/// `focusStateOf(ctx, part)`.
pub fn focus_state_of(ctx: &Ctx, part: &str) -> Option<&'static str> {
    let conds = own_of(ctx, part).map(|o| json(&Value::Object(o.clone()))).unwrap_or_else(|| "{}".into());
    ["focus-within", "focus-visible", "focus"].into_iter().find(|st| conds.contains(&format!(":{st}")))
}

/// The ARIA states (`ARIA_STATES`): name, attribute, selector.
pub const ARIA_STATES: [(&str, &str, &str); 3] = [
    ("current", "aria-current", r#"[aria-current]:not([aria-current="false"])"#),
    ("pressed", "aria-pressed", r#"[aria-pressed="true"]"#),
    ("expanded", "aria-expanded", r#"[aria-expanded="true"]"#),
];

const HELD_STATES: [(&str, &str); 5] = [
    ("hover", ":hover"),
    ("active", ":active"),
    ("focus", ":has(:is(input,button,select,textarea):focus)"),
    ("focus-visible", ":has(:is(input,button,select,textarea):focus-visible)"),
    ("focus-within", ":focus-within"),
];

/// A part's control (`Control`).
#[derive(Clone, Debug, Default)]
pub struct Control {
    pub wraps: bool,
    pub under: Option<String>,
}

/// `stateKey(state, control)`.
pub fn state_key(state: &str, control: &Control) -> String {
    if let Some((_, _, sel)) = ARIA_STATES.iter().find(|(n, _, _)| *n == state) {
        return format!(":is({sel})");
    }
    if let Some(under) = &control.under {
        if let Some((_, held)) = HELD_STATES.iter().find(|(n, _)| *n == state) {
            return format!(":where(.astryx-{under}{held} *)");
        }
    }
    if state != "disabled" {
        return format!(":{state}");
    }
    if control.wraps {
        r#":is(:disabled,[aria-disabled="true"],:has(:is(input,button,select,textarea):is(:disabled,[aria-disabled="true"])))"#.into()
    } else {
        r#":is(:disabled,[aria-disabled="true"])"#.into()
    }
}

/// `controlOf(ctx, target)`.
pub fn control_of(ctx: &Ctx, t: &str) -> Control {
    let under = rec_field(ctx, t, "underInput").and_then(|u| u.as_str()).filter(|u| !u.is_empty()).map(String::from);
    Control { wraps: wraps_one_control(ctx, t), under }
}

/// `partComponentDocs(ctx, part)`: each with its name.
pub fn part_component_docs(ctx: &Ctx, part: &str) -> Vec<(String, Value)> {
    let comps = ctx.project.components();
    let pascal = jsr::replace_fn(r"(^|-)([a-z0-9])", "g", part, |m| m[2].unwrap_or("").to_uppercase());
    let mut out = vec![];
    for n in [component_of(ctx, part), Some(pascal)].into_iter().flatten() {
        if let Some(d) = comps.get(&n) {
            out.push((n, d.clone()));
        }
    }
    out
}

/// `wrapsOneControl(ctx, target)`.
pub fn wraps_one_control(ctx: &Ctx, t: &str) -> bool {
    part_component_docs(ctx, t).iter().any(|(_, d)| {
        jsr::test("form", "i", &match d.get("category") {
            None | Some(Value::Null) => String::new(),
            v => js_str(v),
        }) && keys(d.get("props")).iter().any(|p| jsr::test("disabled", "i", p))
            && d.get("props").and_then(|p| p.get("children")).and_then(|c| c.get("type")).and_then(|t| t.as_str()) != Some("ReactNode")
    })
}

/// A target's state values (`t.stateValues ?? {}`).
pub fn state_values(ctx: &Ctx, t: &str) -> Obj {
    target(ctx, t).and_then(|x| x.get("stateValues").and_then(|v| v.as_object()).cloned()).unwrap_or_default()
}

/// A slot (`{key, pseudo}`).
#[derive(Clone, Debug)]
pub struct Slot {
    pub key: String,
    pub pseudo: Option<String>,
}

/// `stateSlot(own, state, when, wrapsControl, values, census)`.
pub fn state_slot(own: &[String], state: Option<&str>, when: Option<&str>, control: &Control, values: &Obj, census: &[String]) -> Slot {
    let pieces: Vec<&str> = match state {
        Some(s) if !s.is_empty() => s.split('+').collect(),
        _ => vec![],
    };
    let val = |p: &str| values.get(p).map(|v| js_str(Some(v)));
    let marked: Vec<String> = pieces.iter().filter(|p| census.iter().any(|c| c == *p)).map(|p| format!(r#":is([data-{p}="{}"])"#, val(p).unwrap_or_else(|| p.to_string()))).collect();
    let keyed: Vec<String> = pieces
        .iter()
        .filter(|p| own.iter().any(|o| o == *p) && !census.iter().any(|c| c == *p))
        .map(|p| match val(p) {
            Some(v) if !v.is_empty() && v != *p => format!("{p}:{v}"),
            _ => p.to_string(),
        })
        .collect();
    let mut pseudo: Vec<String> = pieces.iter().filter(|p| !own.iter().any(|o| o == *p)).map(|p| state_key(p, control)).collect();
    pseudo.extend(marked);
    let pseudo = pseudo.join("");
    let mut key: Vec<String> = when.map(|w| vec![w.to_string()]).unwrap_or_default();
    key.extend(keyed);
    let key = key.join("+");
    Slot { key: if key.is_empty() { "base".into() } else { key }, pseudo: if pseudo.is_empty() { None } else { Some(pseudo) } }
}

/// `stateSlot` for a part, as compileTheme calls it (the part's states,
/// control, state values and census states).
pub fn slot_of(ctx: &Ctx, t: &str, state: Option<&str>, when: Option<&str>) -> Slot {
    state_slot(&target_states(ctx, t), state, when, &control_of(ctx, t), &state_values(ctx, t), &census_states_of(ctx, t))
}

/// `ariaStates(C, part)`.
pub fn aria_states(ctx: &Ctx, part: &str) -> Vec<String> {
    let mut found: Vec<String> = vec![];
    for (_, by_cond) in entries(rec_field(ctx, part, "at")) {
        for cond in keys(Some(&by_cond)) {
            for (name, attr, _) in ARIA_STATES {
                if cond.contains(&format!("{attr}=")) && !found.iter().any(|f| f == name) {
                    found.push(name.to_string());
                }
            }
        }
    }
    found
}

/// `partStates(ctx, part)`.
pub fn part_states(ctx: &Ctx, part: &str) -> Vec<String> {
    let Some(t) = target(ctx, part) else { return common_states().clone() };
    let states = strs(t.get("states"));
    let own: Vec<String> = states.iter().map(|st| jsr::replace(r"^is(?=[A-Z])", "", st, "").to_lowercase()).collect();
    let mut all = states.clone();
    all.extend(common_states().iter().cloned());
    all.extend(aria_states(ctx, part).into_iter().filter(|a| !own.contains(a)));
    uniq(all)
}

/// `partState(ctx, part, state)`.
pub fn part_state(ctx: &Ctx, part: &str, state: &str) -> String {
    let states = part_states(ctx, part);
    let flat = |x: &str| jsr::replace(r"[-_\s]", "g", x, "").to_lowercase();
    let bare = |x: &str| flat(&jsr::replace("^aria-", "i", &jsr::replace(r"^is(?=[A-Z])|^is-(?=[a-z])", "", x, ""), ""));
    let forms = |x: &str| vec![flat(x), format!("is{}", bare(x)), format!("aria{}", bare(x))];
    let pieces: Vec<String> = state
        .split('+')
        .map(|p| {
            states
                .iter()
                .find(|x| flat(x) == flat(p))
                .or_else(|| states.iter().find(|x| flat(x) == bare(p)))
                .or_else(|| states.iter().find(|x| forms(x).contains(&flat(p))))
                .cloned()
                .unwrap_or_else(|| p.to_string())
        })
        .collect();
    let at = |p: &String| states.iter().position(|x| x == p).unwrap_or(states.len());
    let mut u = uniq(pieces);
    u.sort_by_key(|a| at(a));
    u.join("+")
}

/// `coreVarValues(project, name)`.
pub fn core_var_values(ctx: &Ctx, name: &str) -> Vec<String> {
    let css = core_css(ctx);
    if css.is_empty() {
        return vec![];
    }
    let esc = jsr::escape(name);
    uniq(jsr::match_all(&format!(r"{esc}\s*:\s*([^;}}]+)"), "g", &css).into_iter().map(|m| m[1].clone().unwrap_or_default().trim().to_string()))
}

fn core_css(ctx: &Ctx) -> Rc<String> {
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<std::path::PathBuf, Rc<String>>> = Default::default();
    }
    let file = match crate::js::resolve::resolve("@astryxdesign/core/astryx.css", &ctx.project.cwd.join("noop.js"), crate::js::resolve::Mode::Cjs) {
        Ok(crate::js::resolve::Resolved::File(f)) => f,
        _ => return Rc::new(String::new()),
    };
    CACHE.with(|c| {
        if let Some(t) = c.borrow().get(&file) {
            return t.clone();
        }
        let t = Rc::new(std::fs::read_to_string(&file).unwrap_or_default());
        c.borrow_mut().insert(file, t.clone());
        t
    })
}

const BLOCK_BOX: &str = r"^(height|min-height|max-height|(min-|max-)?block-size|padding(-(top|bottom|block(-start|-end)?))?|margin-(top|bottom|block(-start|-end)?))$";
const CONTROL_TAGS: [&str; 6] = ["button", "a", "input", "select", "textarea", "label"];

/// `drawnValue(rec, prop)`.
pub fn drawn_value(ctx: &Ctx, part: &str, prop: &str) -> Option<String> {
    let at = at_of(ctx, part, prop)?;
    if let Some(a) = at.get("always").filter(|v| !v.is_null()) {
        return Some(js_str(Some(a)));
    }
    let vals = uniq(at.values().map(|v| js_str(Some(v))));
    if vals.len() == 1 {
        Some(vals[0].clone())
    } else {
        None
    }
}

/// `barRows(map, holder)`.
pub fn bar_rows(ctx: &Ctx, holder: &str) -> Vec<String> {
    let inside = contains(ctx, holder);
    let frame = |p: &str| !keys(rec_field(ctx, p, "at")).iter().any(|k| jsr::test(BLOCK_BOX, "", k));
    let control = |p: &str| strs(rec_field(ctx, p, "tags")).iter().any(|t| CONTROL_TAGS.contains(&t.to_lowercase().as_str()));
    if control(holder) {
        return vec![];
    }
    let listed = strs(rec_field(ctx, holder, "listed"));
    inside
        .iter()
        .filter(|r| {
            if listed.contains(r) || control(r) {
                return false;
            }
            if contains(ctx, r).len() < 2 {
                return false;
            }
            if !jsr::test(r"^(inline-)?flex$", "", &drawn_value(ctx, r, "display").unwrap_or_default())
                || jsr::test("^column", "", &drawn_value(ctx, r, "flex-direction").unwrap_or_default())
                || drawn_value(ctx, r, "align-items").as_deref() != Some("center")
                || drawn_value(ctx, r, "width").as_deref() != Some("100%")
            {
                return false;
            }
            inside.iter().filter(|p| p != r && contains(ctx, p).contains(r)).all(|p| frame(p))
        })
        .cloned()
        .collect()
}

/// `blockSides(get, family)`.
pub fn block_sides(get: &dyn Fn(&str) -> Option<String>, family: &str) -> [Option<String>; 2] {
    let (head, tail) = if family == "padding" { ("padding", "") } else { ("border", "-width") };
    let name = |side: &str| format!("{head}-{side}{tail}");
    let all = get(family).and_then(|w| sides_of(family, &w));
    let ends = get(&name("block")).and_then(|b| sides_of(&name("block"), &b));
    let pick = |a: &str, b: &str, e: &str, w: &str| -> Option<String> {
        get(&name(a)).or_else(|| get(&name(b))).or_else(|| ends.as_ref().and_then(|m| m.get(&name(e)).cloned())).or_else(|| all.as_ref().and_then(|m| m.get(&name(w)).cloned()))
    };
    [pick("top", "block-start", "block-start", "top"), pick("bottom", "block-end", "block-end", "bottom")]
}

/// `sidesOf(prop, v)` (`_css.mjs`).
pub fn sides_of(prop: &str, v: &str) -> Option<IndexMap<String, String>> {
    use crate::commands::theme_build::css_data::longhands_of;
    let direct: Vec<String> = match jsr::exec(r"^(border-(?:block|inline))-(width|style|color)$", "", prop) {
        Some(m) => {
            let (a, b) = (m[1].clone().unwrap(), m[2].clone().unwrap());
            vec![format!("{a}-start-{b}"), format!("{a}-end-{b}")]
        }
        None => longhands_of(prop).iter().filter(|p| longhands_of(p).is_empty()).cloned().collect(),
    };
    let w: Vec<String> = crate::commands::experimental::theme_editor::css_color::split_top(v.trim(), ' ').iter().map(|x| x.trim().to_string()).collect();
    if w.is_empty() || jsr::test("!important", "i", v) {
        return None;
    }
    let start = direct.iter().find(|p| jsr::test("-start(-|$)", "", p));
    let end = direct.iter().find(|p| jsr::test("-end(-|$)", "", p));
    if direct.len() == 2 && start.is_some() && end.is_some() && w.len() <= 2 {
        let mut m = IndexMap::new();
        m.insert(start.unwrap().clone(), w[0].clone());
        m.insert(end.unwrap().clone(), w.get(1).unwrap_or(&w[0]).clone());
        return Some(m);
    }
    let named: Vec<Option<&String>> = ["top", "right", "bottom", "left"].iter().map(|side| direct.iter().find(|p| jsr::test(&format!("-{side}(-|$)"), "", p))).collect();
    if direct.len() != 4 || named.iter().any(|x| x.is_none()) || w.len() > 4 {
        return None;
    }
    let t = w[0].clone();
    let r = w.get(1).cloned().unwrap_or_else(|| t.clone());
    let bo = w.get(2).cloned().unwrap_or_else(|| t.clone());
    let l = w.get(3).cloned().unwrap_or_else(|| r.clone());
    let vals = [t, r, bo, l];
    let mut m = IndexMap::new();
    for (i, p) in named.into_iter().enumerate() {
        m.insert(p.unwrap().clone(), vals[i].clone());
    }
    Some(m)
}

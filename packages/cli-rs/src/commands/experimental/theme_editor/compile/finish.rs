//! What compileTheme does to the theme once its settings are written
//! (`_settings.mjs`): a role color reaching the parts the base draws it on
//! (`roleReach`), a bar's height reaching its row (`barReach`), later
//! longhands written as sides (`laterLonghandsAsSides`), a selected part's
//! text color reaching inside it, and the background layer readers.

use super::colors::{is_color_value, parse_color};
use super::js::*;
use super::parts::*;
use super::sizes::size_px;
use crate::commands::experimental::theme_editor::compiler::is_color_token;
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::css_color::split_top;
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::names::{camel, kebab};
use crate::commands::experimental::theme_editor::types::ThemeData;
use crate::json::Value;

/// `textColorReachesInside(b)`.
pub fn text_color_reaches_inside(b: &mut Value) {
    let Some(o) = b.as_object_mut() else { return };
    if let Some(color) = o.get("color").and_then(|c| c.as_str()).map(String::from) {
        if !jsr::test(r"^(?:inherit|currentcolor|unset|initial|revert)$", "i", jsr::trim(&color)) {
            for token in ["--color-text-primary", "--color-text-secondary"] {
                if !o.contains_key(token) {
                    o.insert(token.into(), Value::String(color.clone()));
                }
            }
        }
    }
    let ks: Vec<String> = o.keys().cloned().collect();
    for k in ks {
        if k.starts_with(':') || k.starts_with('@') {
            if let Some(v) = o.get_mut(&k) {
                if v.is_object() {
                    text_color_reaches_inside(v);
                }
            }
        }
    }
}

/// `backgroundColorLayer(value)`: images, color.
pub fn background_color_layer(value: &str) -> (String, Option<String>) {
    let layers: Vec<String> = split_top(value, ',').iter().map(|x| jsr::trim(x).to_string()).filter(|x| !x.is_empty()).collect();
    let last = layers.last().cloned().unwrap_or_default();
    let words: Vec<String> = split_top(&last, ' ').iter().map(|x| jsr::trim(x).to_string()).collect();
    let at = words.iter().position(|w| {
        if jsr::test(r"gradient\(|url\(", "i", w) || !is_color_value(w) {
            return false;
        }
        match jsr::group(r"^var\(\s*(--[\w-]+)\s*\)$", "i", w, 1) {
            None => true,
            Some(t) => is_color_token(&t),
        }
    });
    let Some(at) = at else { return (value.to_string(), None) };
    let rest: String = words.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, w)| w.clone()).collect::<Vec<_>>().join(" ");
    let mut images: Vec<String> = layers[..layers.len() - 1].to_vec();
    if !rest.is_empty() {
        images.push(rest);
    }
    (images.join(", "), Some(words[at].clone()))
}

/// One layer's parts (`layerParts`).
pub struct Layer {
    pub image: String,
    pub position: String,
    pub size: String,
    pub repeat: String,
    pub other: Vec<String>,
}

/// `layerParts(layer)`.
pub fn layer_parts(layer: &str) -> Layer {
    let image_re = r"^(?:(?:-(?:webkit|moz|o|ms)-)?(?:repeating-)?(?:linear|radial|conic)-gradient|url|(?:-webkit-)?image-set)\(";
    let all: Vec<String> = split_top(jsr::trim(layer), ' ').into_iter().filter(|x| !x.is_empty()).collect();
    let Some(at) = all.iter().position(|w| jsr::test(image_re, "i", w)) else {
        return Layer { image: layer.to_string(), position: String::new(), size: String::new(), repeat: String::new(), other: if all.len() > 1 { all } else { vec![] } };
    };
    let rest: Vec<&String> = all.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, w)| w).collect();
    let rep = r"^(repeat|no-repeat|repeat-x|repeat-y|space|round)$";
    let repeat = rest.iter().filter(|w| jsr::test(rep, "i", w)).map(|w| w.as_str()).collect::<Vec<_>>().join(" ");
    let words = rest.iter().filter(|w| !jsr::test(rep, "i", w)).map(|w| w.as_str()).collect::<Vec<_>>().join(" ");
    let pieces: Vec<String> = words.split('/').map(|x| jsr::trim(x).to_string()).collect();
    let position = pieces.first().cloned().unwrap_or_default();
    let size = pieces.get(1).cloned().unwrap_or_default();
    let length = r"^(?:0|-?[\d.]+(?:%|[a-z]+)|(?:calc|min|max|clamp|var)\(.*\))$";
    let mut other: Vec<String> = pieces.iter().skip(2).cloned().collect();
    other.extend(split_top(&position, ' ').into_iter().filter(|w| !w.is_empty() && !jsr::test(r"^(?:left|right|top|bottom|center)$", "i", w) && !jsr::test(length, "i", w)));
    other.extend(split_top(&size, ' ').into_iter().filter(|w| !w.is_empty() && !jsr::test(r"^(?:auto|cover|contain)$", "i", w) && !jsr::test(length, "i", w)));
    Layer { image: all[at].clone(), position, size, repeat, other }
}

/// `ownImageLayer(s)`.
pub fn own_image_layer(s: &Obj) -> bool {
    kebab(&js_str(s.get("thing"))) == "background" && jsr::test(r"gradient\(|url\(", "i", &js_str(s.get("value")))
}

fn covers_side(a: &str, b: &str) -> bool {
    use crate::commands::theme_build::css_data::covers_property;
    if covers_property(a, b) {
        return true;
    }
    let root = jsr::replace(r"-(inline|block)(-start|-end)?(?=-|$)", "", b, "");
    root != b && (a == root || covers_property(a, &root))
}

/// `laterLonghandsAsSides(b, baseBlock)`.
pub fn later_longhands_as_sides(b: &mut Value, base_block: Option<&Value>) {
    let Some(base_block) = base_block.filter(|v| v.is_object()) else { return };
    let Some(o) = b.as_object_mut() else { return };
    let ks: Vec<String> = o.keys().cloned().collect();
    for k in &ks {
        if k.starts_with(':') {
            if let Some(v) = o.get_mut(k) {
                if v.is_object() {
                    later_longhands_as_sides(v, base_block.get(k));
                }
            }
        }
    }
    let mut out = Obj::new();
    let mut changed = false;
    for (i, k) in ks.iter().enumerate() {
        let v = o.get(k).cloned().unwrap();
        let css = kebab(k);
        let sides = match &v {
            Value::String(s) if !k.starts_with('-') && base_block.get(k).map_or(false, |x| x.is_string()) && ks[..i].iter().any(|e| !e.starts_with(':') && covers_side(&kebab(e), &css)) => sides_of(&css, s),
            _ => None,
        };
        let Some(sides) = sides else {
            out.insert(k.clone(), v);
            continue;
        };
        changed = true;
        for (p, x) in sides {
            del(&mut out, &camel(&p));
            out.insert(camel(&p), Value::String(x));
        }
    }
    if changed {
        *o = out;
    }
}

const BLOCK_PADDING_KEYS: [&str; 6] = ["padding", "paddingBlock", "paddingTop", "paddingBottom", "paddingBlockStart", "paddingBlockEnd"];

fn bar_length(v: &str) -> bool {
    let t = jsr::trim(v);
    if jsr::test(r"^(calc|var|min|max|clamp)\(", "i", t) {
        return true;
    }
    size_px(t, &Obj::new()).map_or(false, |n| n > 0.0)
}

struct Reach {
    holder: String,
    said: String,
    height: Option<String>,
    set: Obj,
    written: Vec<String>,
}

/// `barReach(ctx, theme)`, its notes added to `notes`.
pub fn bar_reach(ctx: &Ctx, theme: &mut Obj, notes: &mut Vec<String>) {
    let Some(comps) = theme.get("components").and_then(|c| c.as_object()).cloned() else { return };
    let mut by_row: indexmap::IndexMap<String, Vec<Reach>> = indexmap::IndexMap::new();
    for (holder, ks) in &comps {
        let Some(b) = ks.get("base").filter(|b| b.is_object()) else { continue };
        let bo = b.as_object().unwrap();
        let nn = |k: &str| bo.get(k).filter(|v| !v.is_null()).map(|v| js_str(Some(v)));
        let given = nn("height").or_else(|| nn("blockSize")).or_else(|| nn("minHeight"));
        let height = given.filter(|g| bar_length(g));
        let pads: Vec<&str> = BLOCK_PADDING_KEYS.iter().copied().filter(|k| bo.get(*k).map_or(false, |v| !v.is_null())).collect();
        let own_side = |prop: &str| nn(&camel(prop));
        let vertical = block_sides(&own_side, "padding").iter().any(|v| v.as_ref().map_or(false, |v| !jsr::test(r"^0(px|rem|em)?$", "", jsr::trim(v))));
        if height.is_none() && !vertical {
            continue;
        }
        let said = match &height {
            Some(h) => format!("height {h}"),
            None => "its vertical padding".into(),
        };
        let rows = bar_rows(ctx, holder);
        if rows.len() > 1 {
            notes.push(format!("{said} on {holder} reaches none of the rows inside it, as more than one fills it ({}): set the height on the one you mean", rows.join(", ")));
            continue;
        }
        if rows.is_empty() {
            continue;
        }
        let row = rows[0].clone();
        let rb = comps.get(&row).and_then(|r| r.get("base")).cloned().unwrap_or(Value::Object(Obj::new()));
        let rnn = |k: &str| rb.get(k).map_or(false, |v| !v.is_null());
        let mut set = Obj::new();
        let mut written = vec![];
        if !BLOCK_PADDING_KEYS.iter().any(|k| rnn(k)) {
            set.insert("paddingBlock".into(), jstr("0"));
            written.push("padding-block 0".to_string());
        }
        if let Some(h) = &height {
            if !rnn("height") && !rnn("minHeight") && !rnn("blockSize") {
                let getter = |prop: &str| -> Option<String> {
                    if !pads.is_empty() {
                        nn(&camel(prop))
                    } else {
                        drawn_value(ctx, holder, prop)
                    }
                };
                let sides: Vec<String> = block_sides(&getter, "padding").into_iter().flatten().filter(|v| !jsr::test(r"^0(px|rem|em)?$", "", jsr::trim(v))).collect();
                let key = if nn("height").or_else(|| nn("blockSize")).as_ref() == Some(h) { "height" } else { "minHeight" };
                let val = if sides.is_empty() { h.clone() } else { format!("calc({h} - {})", sides.join(" - ")) };
                set.insert(key.into(), jstr(&val));
                written.push(format!("{} {val}", if key == "height" { "height" } else { "min-height" }));
                if !rnn("alignContent") {
                    set.insert("alignContent".into(), jstr("center"));
                    written.push("align-content center".into());
                }
            }
        }
        if !written.is_empty() {
            by_row.entry(row).or_default().push(Reach { holder: holder.clone(), said, height: height.clone(), set, written });
        }
    }
    for (row, reaches) in by_row {
        let holders: Vec<String> = ctx.c.map.keys().filter(|h| {
            let r = bar_rows(ctx, h);
            r.len() == 1 && r[0] == row
        }).cloned().collect();
        let named = reaches.iter().map(|r| format!("{} on {}", r.said, r.holder)).collect::<Vec<_>>().join(", ");
        let sets = uniq(reaches.iter().map(|r| json(&Value::Object(r.set.clone()))));
        if sets.len() > 1 {
            let heights: std::collections::HashSet<Option<String>> = reaches.iter().map(|r| r.height.clone()).collect();
            if heights.len() == 1 {
                let each = reaches
                    .iter()
                    .map(|r| format!("{} leaves {}", r.holder, r.set.get("height").or(r.set.get("minHeight")).map(|v| js_str(Some(v))).unwrap_or_else(|| "its own height".into())))
                    .collect::<Vec<_>>()
                    .join("; ");
                notes.push(format!("{named} reach {row}, the row inside each, which takes one height in every bar that holds it ({}): the bars pad it differently ({each}), so it takes neither; set a height on {row} itself", holders.join(", ")));
            } else {
                notes.push(format!("{named} reach {row}, the row inside each, which takes one height in every bar that holds it ({}): as their heights differ, it takes neither; give those bars the same height, or set one on {row}", holders.join(", ")));
            }
            continue;
        }
        let first = &reaches[0];
        let c = obj(theme, "components");
        let rbase = obj(obj(c, &row), "base");
        for (k, v) in &first.set {
            rbase.insert(k.clone(), v.clone());
        }
        notes.push(format!(
            "{named} {} {row}, the row inside it ({}), so the items it holds sit in the middle of the bar{}; a value you set on {row} itself stays yours",
            if reaches.len() > 1 { "reach" } else { "reaches" },
            first.written.join(", "),
            if holders.len() > 1 { format!("; {row} takes this in every bar that holds it ({})", holders.join(", ")) } else { String::new() }
        ));
    }
}

const ROLE_OF_DIAL: [(&str, &str); 5] = [("accent", "accent"), ("success", "success"), ("warning", "warning"), ("danger", "error"), ("info", "info")];

/// One place a role color reaches (`roleReach`).
pub struct RoleReach {
    pub part: String,
    pub when: Option<String>,
    pub prop: String,
    pub value: Option<String>,
}

/// `roleReach(ctx, data, base)`.
pub fn role_reach(ctx: &Ctx, data: &ThemeData, base: &Value) -> Vec<RoleReach> {
    let mut roles: Vec<String> = vec![];
    let mut add_role = |r: String, roles: &mut Vec<String>| {
        if !roles.contains(&r) {
            roles.push(r);
        }
    };
    for x in &data.settings {
        let x = &x.fields;
        if truthy(x, "on") || truthy(x, "state") || truthy(x, "when") {
            continue;
        }
        let thing = js_str(x.get("thing"));
        if sf(x, "source") == Some("dial") {
            if let Some((_, r)) = ROLE_OF_DIAL.iter().find(|(d, _)| *d == thing) {
                add_role(r.to_string(), &mut roles);
            }
        }
        if sf(x, "source") == Some("token") && !truthy(x, "mode") {
            if let Some(t) = jsr::group(r"^--color-(accent|info|success|warning|error)(?:-[\w-]+)?$", "", &thing, 1) {
                add_role(t, &mut roles);
            }
        }
    }
    for w in crate::commands::experimental::theme_editor::palette::derived_status_words(&crate::commands::experimental::theme_editor::palette::fields(&data.settings)) {
        add_role(w, &mut roles);
    }
    let mut out: Vec<RoleReach> = vec![];
    if roles.is_empty() {
        return out;
    }
    let modes = crate::commands::experimental::theme_editor::palette::modes_of(&data.mode);
    let literal = |v: &str, m: &str| -> Option<crate::commands::experimental::theme_editor::css_color::Rgb> {
        let pair = jsr::exec(r"^light-dark\((.*)\)$", "is", jsr::trim(v));
        let halves = pair.map(|p| split_top(p[1].as_deref().unwrap(), ','));
        let x = match &halves {
            Some(h) if h.len() == 2 => jsr::trim(&h[if m == "light" { 0 } else { 1 }]).to_string(),
            _ => jsr::trim(v).to_string(),
        };
        if x.starts_with("var(") {
            None
        } else {
            parse_color(&x)
        }
    };
    let base_tok = |m: &str, k: &str| -> Option<String> { base.get(m).and_then(|b| b.get(k)).filter(|v| !v.is_null()).map(|v| js_str(Some(v))) };
    const ACCENTS: [&str; 3] = ["--color-accent", "--color-text-accent", "--color-icon-accent"];
    for (part, looks) in entries(base.get("components")) {
        if !has_target(ctx, &part) {
            continue;
        }
        for (key, look) in entries(Some(&looks)) {
            if key != "base" && !jsr::test(r"^[\w-]+:[\w-]+$", "", &key) {
                continue;
            }
            let Some(look) = look.as_object() else { continue };
            let when = if key == "base" { None } else { Some(key.clone()) };
            let owns = |prop: &str| {
                data.settings.iter().enumerate().any(|(i, x)| {
                    let x = &x.fields;
                    let th = js_str(x.get("thing"));
                    truthy(x, "on") && !truthy(x, "state") && x.get("when").and_then(|w| w.as_str()).map(String::from) == when && parts_of(ctx, x, Some(i)).contains(&part) && (th == prop || th == kebab(prop) || (prop == "borderColor" && th == "border"))
                })
            };
            let mut add = |prop: &str, value: Option<String>, out: &mut Vec<RoleReach>| {
                if owns(prop) || out.iter().any(|o| o.part == part && o.when == when && o.prop == prop) {
                    return;
                }
                out.push(RoleReach { part: part.clone(), when: when.clone(), prop: prop.to_string(), value });
            };
            let named = jsr::group(r"^variant:(accent|info|success|warning|error)$", "", when.as_deref().unwrap_or(""), 1);
            if let Some(named) = named.filter(|n| roles.contains(n)) {
                for (prop, side) in [("backgroundColor", "background"), ("color", "text")] {
                    let Some(v) = look.get(prop).and_then(|v| v.as_str()) else { continue };
                    if let Some(r) = jsr::group(r"^var\(\s*(--[\w-]+)\s*\)$", "", jsr::trim(v), 1) {
                        if jsr::test(&format!("-{named}(-|$)"), "", &r) {
                            continue;
                        }
                        let same = |k: &str| modes.iter().filter(|m| base_tok(m, k).map_or(false, |bk| bk.to_lowercase() == base_tok(m, &r).unwrap_or_default().to_lowercase())).count();
                        let cands: Vec<String> = if side == "text" { vec![format!("--color-on-{named}-muted"), format!("--color-text-{named}"), format!("--color-on-{named}")] } else { vec![format!("--color-{named}-muted"), format!("--color-{named}")] };
                        let mut scored: Vec<(String, usize)> = cands.into_iter().map(|k| {
                            let n = same(&k);
                            (k, n)
                        }).filter(|x| x.1 > 0).collect();
                        scored.sort_by(|a, b| b.1.cmp(&a.1));
                        if let Some((pick, _)) = scored.first() {
                            add(prop, Some(format!("var({pick})")), &mut out);
                            continue;
                        }
                    } else if !modes.iter().all(|m| literal(v, m).is_some()) {
                        continue;
                    }
                    let core = ctx.c.part_reads(&part, Some(side)).into_iter().find(|r| r.when.iter().any(|w| w.contains(&format!("variant={named}")))).map(|r| r.token);
                    let tok = core.unwrap_or_else(|| if side == "text" { format!("--color-text-{named}") } else { format!("--color-{named}") });
                    add(prop, Some(format!("var({tok})")), &mut out);
                }
            }
            for (prop, v) in look.iter() {
                let Some(role) = jsr::group(r"^--color-(?:on-)?(accent|info|success|warning|error)(?:-[\w-]+)?$", "", prop, 1) else { continue };
                let Some(v) = v.as_str() else { continue };
                if !roles.contains(&role) {
                    continue;
                }
                if let Some(to) = jsr::group(r"^var\(\s*(--[\w-]+)\s*\)$", "", jsr::trim(v), 1) {
                    if to != *prop {
                        add(prop, None, &mut out);
                    }
                }
            }
            if roles.iter().any(|r| r == "accent") {
                for (prop, token) in [("color", "--color-text-accent"), ("backgroundColor", "--color-accent"), ("borderColor", "--color-accent")] {
                    let Some(v) = look.get(prop).and_then(|v| v.as_str()) else { continue };
                    let is_base_accent = modes.iter().all(|m| {
                        let Some(c) = literal(v, m) else { return false };
                        ACCENTS.iter().any(|a| parse_color(&base_tok(m, a).unwrap_or_default()).map_or(false, |b| b == c))
                    });
                    if is_base_accent {
                        add(prop, Some(format!("var({token})")), &mut out);
                    }
                }
            }
        }
    }
    out
}

/// `liftValue(lift, only)`.
pub fn lift_value(light: Option<&str>, dark: Option<&str>, only: Option<&str>) -> String {
    match only {
        Some("light") => light.unwrap_or("undefined").to_string(),
        Some(_) => dark.unwrap_or("undefined").to_string(),
        None => format!("light-dark({}, {})", light.unwrap_or("undefined"), dark.unwrap_or("undefined")),
    }
}

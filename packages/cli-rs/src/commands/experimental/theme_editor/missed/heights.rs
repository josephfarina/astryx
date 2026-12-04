//! The controls' shared heights (`_settings.mjs`): a height saved on some
//! controls the others do not take (`controlHeightSplits`), with what it
//! reads: whether a setting sets a control's height at a size, whether
//! `--on` names controls, and whether a value can be a height
//! (`_color.mjs` `isSize`).

use crate::commands::experimental::theme_editor::compile::js::*;
use crate::commands::experimental::theme_editor::compile::parts::{group, groups_of, is_control_height, members_of, parts_of};
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::types::ThemeData;
use crate::json::Value;
use indexmap::IndexMap;

pub const CONTROL_SIZES: [&str; 3] = ["sm", "md", "lg"];

/// `isSize(v, name)`.
pub fn is_size(v: &str, name: &str) -> bool {
    use crate::commands::experimental::theme_editor::css::{match_type, MATH};
    let s = jsr::trim(v);
    if s == "0" {
        return true;
    }
    if let Some((value, unit)) = crate::commands::experimental::theme_editor::css_color::css_number(s) {
        if !unit.is_empty() && match_type("length-percentage", s).is_some() {
            return value >= 0.0 || jsr::test("offset|tracking|letter-spacing|indent", "", name);
        }
    }
    if jsr::test(r"^var\(\s*--[a-z0-9-]+\s*\)$", "i", s) {
        return true;
    }
    if jsr::test(r"^env\([a-z-]+(,.*)?\)$", "i", s) {
        return true;
    }
    jsr::test(&format!(r"\b({})\(", MATH.join("|")), "i", s) && match_type("length-percentage", s).is_some()
}

/// `controlHeightValue(v)`.
pub fn control_height_value(v: &str) -> bool {
    let x = jsr::trim(v);
    if jsr::replace(r"var\([^)]*\)", "g", x, "").contains('%') {
        return false;
    }
    is_size(x, "height")
}

/// `namesControls(ctx, on)`.
pub fn names_controls(ctx: &Ctx, on: &str) -> bool {
    let controls = group(ctx, "controls").unwrap_or_default();
    if controls.len() < 2 {
        return false;
    }
    let members = members_of(ctx, on);
    let inputs = group(ctx, "inputs").unwrap_or_default();
    members.iter().any(|t| controls.contains(t)) && members.iter().all(|t| controls.contains(t) || inputs.contains(t))
}

/// `narrowedGroupHeight(x)`.
pub fn narrowed_group_height(x: &Obj) -> bool {
    sf(x, "source") == Some("property") && x.get("only") == Some(&Value::Bool(true)) && x.get("narrowed") == Some(&Value::Bool(true))
}

/// `setsControlHeight(ctx, x, size)`.
pub fn sets_control_height(ctx: &Ctx, x: &Obj, id: Option<usize>, size: &str) -> bool {
    if truthy(x, "state") || !truthy(x, "on") {
        return false;
    }
    if truthy(x, "only") && !narrowed_group_height(x) {
        return false;
    }
    let on = js_str(x.get("on"));
    let controls = group(ctx, "controls").unwrap_or_default();
    if sf(x, "source") == Some("token") {
        return groups_of(ctx).contains_key(&on) && members_of(ctx, &on).iter().any(|t| controls.contains(t)) && js_str(x.get("thing")) == format!("--size-element-{size}") && !has(x, "when");
    }
    if sf(x, "source") != Some("property") || !is_control_height(ctx, x) || (has(x, "when") && js_str(x.get("when")) != format!("size:{size}")) {
        return false;
    }
    parts_of(ctx, x, id).iter().any(|t| controls.contains(t))
}

/// One split (`controlHeightSplits`).
pub struct Split {
    pub setting: Obj,
    pub part: String,
    pub reaches: Vec<String>,
    pub at: Vec<(String, String, Vec<String>)>,
    pub line: Obj,
}

/// `controlHeightSplits(ctx, data, resolved)`.
pub fn control_height_splits(ctx: &Ctx, data: &ThemeData, resolved: &IndexMap<String, String>) -> Vec<Split> {
    let controls = group(ctx, "controls").unwrap_or_default();
    if controls.len() < 2 {
        return vec![];
    }
    let height_of = |part: &str, size: &str| -> (Option<usize>, String) {
        let last = data.settings.iter().enumerate().filter(|(i, x)| sets_control_height(ctx, &x.fields, Some(*i), size) && parts_of(ctx, &x.fields, Some(*i)).iter().any(|p| p == part)).map(|(i, _)| i).last();
        let value = match last {
            Some(i) => match data.settings[i].fields.get("value") {
                None | Some(Value::Null) => resolved.get(&format!("--size-element-{size}")).cloned().unwrap_or_default(),
                v => js_str(v),
            },
            None => resolved.get(&format!("--size-element-{size}")).cloned().unwrap_or_default(),
        };
        (last, value)
    };
    let mut splits: IndexMap<usize, (String, Vec<String>, Vec<(String, String, Vec<String>)>)> = IndexMap::new();
    for size in CONTROL_SIZES {
        let heights: Vec<(String, Option<usize>, String)> = controls.iter().map(|t| {
            let (s, v) = height_of(t, size);
            (t.clone(), s, v)
        }).collect();
        for (_, hs, hv) in &heights {
            let Some(si) = hs else { continue };
            let st = &data.settings[*si].fields;
            if sf(st, "on") == Some("controls") {
                continue;
            }
            if !control_height_value(&js_str(st.get("value"))) {
                continue;
            }
            let others = uniq(heights.iter().filter(|o| o.1 != Some(*si) && o.2 != *hv).map(|o| o.2.clone()));
            if others.is_empty() {
                continue;
            }
            let e = splits.entry(*si).or_insert_with(|| (js_str(st.get("on")), heights.iter().filter(|o| o.1 == Some(*si)).map(|o| o.0.clone()).collect(), vec![]));
            if !e.2.iter().any(|a| a.0 == size) {
                e.2.push((size.to_string(), hv.clone(), others));
            }
        }
    }
    splits
        .into_iter()
        .map(|(si, (part, reaches, at))| {
            let setting = data.settings[si].fields.clone();
            let on = js_str(setting.get("on"));
            let is_group = groups_of(ctx).contains_key(&on);
            let names = names_controls(ctx, &on);
            let token = sf(&setting, "source") == Some("token");
            let mut line = Obj::new();
            line.insert("thing".into(), Value::String(if token { "height".into() } else { js_str(setting.get("thing")) }));
            line.insert("value".into(), Value::String(js_str(setting.get("value"))));
            line.insert("source".into(), jstr("property"));
            line.insert("on".into(), Value::String(if is_group && !names { reaches.first().cloned().unwrap_or_else(|| on.clone()) } else { on.clone() }));
            if !(names || is_group) {
                line.insert("only".into(), Value::Bool(true));
            }
            if truthy(&setting, "when") {
                line.insert("when".into(), setting.get("when").cloned().unwrap());
            }
            if token {
                let sz = jsr::group(r"^--size-element-(\w+)$", "", &js_str(setting.get("thing")), 1).unwrap_or_else(|| "undefined".into());
                line.insert("when".into(), Value::String(format!("size:{sz}")));
            }
            if truthy(&setting, "mode") {
                line.insert("mode".into(), setting.get("mode").cloned().unwrap());
            }
            Split { setting, part, reaches, at, line }
        })
        .collect()
}

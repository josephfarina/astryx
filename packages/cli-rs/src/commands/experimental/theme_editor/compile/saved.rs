//! A saved setting read as the build reads it (`_settings.mjs`): its value
//! and scope checked (`valueProblem`, `scopeProblem`), its identity
//! (`keyOf`), one line for it (`describe`), its saved `only` and states read
//! by the part (`readSavedOnly`, `readSavedStates`), and the settings as
//! loaded or as the file keeps them (`loadedForm`, `savedForm`).

use super::js::*;
use super::parts::{group, has_target, is_control_height, part_state, part_states};
use crate::commands::experimental::theme_editor::compiler::is_color_token;
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::names::kebab;
use crate::commands::experimental::theme_editor::palette::PALETTE_DIALS;
use crate::commands::experimental::theme_editor::types::{Setting, ThemeData};
use crate::json::Value;

const STATE_NAME: &str = r"^[a-z][a-zA-Z-]*(\+[a-z][a-zA-Z-]*)*$";

/// `JSON.stringify(v)` of a field (undefined prints as such).
fn stringify(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(v) => json(v),
    }
}

/// `${x}` of a field.
fn templ(v: Option<&Value>) -> String {
    js_str(v)
}

fn scope_problem(s: &Obj) -> Option<String> {
    let thing = templ(s.get("thing"));
    if has(s, "on") && !jsr::test(r"^[a-z][a-z0-9-]*$", "", &templ(s.get("on"))) {
        return Some(format!("{thing} is set on \"{}\", which is not a part or group name", templ(s.get("on"))));
    }
    if has(s, "state") && !jsr::test(STATE_NAME, "", &templ(s.get("state"))) {
        return Some(format!("{thing} has state \"{}\", which is not a state name", templ(s.get("state"))));
    }
    if has(s, "when") && !jsr::test(r"^[\w-]+:[\w.-]+(?:\+[\w-]+:[\w.-]+)*$", "", &templ(s.get("when"))) {
        return Some(format!("{thing} has --when \"{}\", which is not prop:value", templ(s.get("when"))));
    }
    if (has(s, "when") || has(s, "state")) && !has(s, "on") {
        return Some(format!("{thing} has a variant or state but no part"));
    }
    None
}

/// `valueProblem(s)`: what is wrong with a setting's value, or none.
pub fn value_problem(s: &Obj) -> Option<String> {
    let thing = templ(s.get("thing"));
    if !s.contains_key("value") {
        return Some(format!("{thing} has no value"));
    }
    let Some(value) = sf(s, "value") else {
        return Some(format!("{thing} has a value that is not text ({})", stringify(s.get("value"))));
    };
    for k in ["on", "when", "state", "mode"] {
        if has(s, k) && sf(s, k).is_none() {
            return Some(format!("{thing} has a {k} that is not text"));
        }
    }
    if let Some(p) = scope_problem(s) {
        return Some(p);
    }
    let bad = format!("{thing} \"{value}\"");
    let source = sf(s, "source");
    let checked = if source == Some("dial") && thing == "font" { value.replace('\'', "") } else { value.to_string() };
    if !super::colors::is_safe_value(&checked) {
        return Some(format!("{bad} cannot be a CSS value"));
    }
    if source == Some("token") {
        if let Some(m) = tf(s, "mode") {
            if !is_color_token(&thing) {
                return Some(format!("{thing} is set for {m} only, but only colors differ by mode"));
            }
        }
        if jsr::test(&format!(r"var\(\s*{thing}\s*[,)]"), "i", value) {
            return Some(format!("{bad} reads itself"));
        }
    }
    if source != Some("dial") {
        return None;
    }
    let Some(d) = crate::commands::experimental::theme_editor::tables::dial(&thing) else {
        return Some(format!("{thing} is not a dial"));
    };
    let palette = PALETTE_DIALS.contains(&thing.as_str());
    if palette && super::colors::is_color_value(value) {
        if let Some(seed) = crate::commands::experimental::theme_editor::css_color::color_problem(value) {
            return Some(format!("{bad} {}", seed.message));
        }
    }
    if has(s, "axis") && thing != "headings" {
        return Some(format!("{thing} has an axis ({}), which only headings takes", stringify(s.get("axis"))));
    }
    if thing == "headings" {
        let axis = s.get("axis");
        if has(s, "axis") && sf(s, "axis") != Some("weight") && sf(s, "axis") != Some("tracking") {
            return Some(format!("headings has axis {}, not weight or tracking", stringify(axis)));
        }
        let half = if sf(s, "axis") == Some("tracking") { top("headingTracking") } else { top("headingWeights") };
        let half = half.as_object().unwrap();
        if !half.contains_key(value) {
            let axis_name = match axis {
                None | Some(Value::Null) => "weight".to_string(),
                v => js_str(v),
            };
            return Some(format!("{bad} is not a {axis_name} headings takes ({})", half.keys().cloned().collect::<Vec<_>>().join("|")));
        }
    }
    let values = d.values.clone();
    let words: Vec<&str> = values.split('|').filter(|w| !w.starts_with('<')).collect();
    let ok = if thing == "corners" {
        words.contains(&value) || jsr::test(r"^\d+(\.\d+)?px$", "", value)
    } else if thing == "text-size" {
        words.contains(&value) || (jsr::test(r"^\d+(\.\d+)?$", "", value) && {
            let n: f64 = value.parse().unwrap_or(f64::NAN);
            n >= 10.0 && n <= 32.0
        })
    } else if thing == "vibrancy" {
        jsr::test(r"^\d{1,3}$", "", value) && value.parse::<f64>().unwrap_or(f64::NAN) <= 100.0
    } else if palette {
        super::colors::is_color_value(value)
    } else if thing == "font" {
        !jsr::trim(value).is_empty()
    } else {
        words.contains(&value)
    };
    if !ok || value == "more" || value == "less" {
        return Some(format!("{bad} is not a value {thing} takes ({})", values.replacen("|more|less", "", 1)));
    }
    None
}

/// `keyOf(s)`: the identity of a setting.
pub fn key_of(s: &Obj) -> String {
    let thing = templ(s.get("thing"));
    let axis = if thing == "headings" {
        match s.get("axis") {
            None | Some(Value::Null) => "weight".to_string(),
            v => js_str(v),
        }
    } else {
        String::new()
    };
    [thing, axis, or_empty(s, "on"), or_empty(s, "when"), or_empty(s, "state"), or_empty(s, "mode"), if truthy(s, "only") { "only".into() } else { String::new() }].join("|")
}

/// `describe(s)`: one line for a setting.
pub fn describe(s: &Obj) -> String {
    let where_ = if truthy(s, "on") {
        format!(
            " on {}{}{}{}",
            templ(s.get("on")),
            if truthy(s, "only") { " only" } else { "" },
            if truthy(s, "when") { format!(" when {}", templ(s.get("when"))) } else { String::new() },
            if truthy(s, "state") { format!(" :{}", templ(s.get("state"))) } else { String::new() }
        )
    } else if truthy(s, "mode") {
        format!(" (whole theme, {} mode only)", templ(s.get("mode")))
    } else {
        " (whole theme)".to_string()
    };
    let value = match s.get("value") {
        None => "(no value)".to_string(),
        v => templ(v),
    };
    let tail = if truthy(s, "mode") && truthy(s, "on") { format!(" [{} only]", templ(s.get("mode"))) } else { String::new() };
    format!("{} = {value}{where_}{tail}", templ(s.get("thing")))
}

const CONTROL_HEIGHT_PROPS: &str = r"^(height|min-height|block-size)$";

/// `onlyHeightShape(s)`.
pub fn only_height_shape(s: &Obj) -> bool {
    sf(s, "on").is_some()
        && jsr::test(CONTROL_HEIGHT_PROPS, "", &kebab(&match s.get("thing") {
            None | Some(Value::Null) => String::new(),
            v => js_str(v),
        }))
        && !truthy(s, "state")
        && (!has(s, "when") || jsr::test(r"^size:(sm|md|lg)$", "", &templ(s.get("when"))))
}

/// `onlyFits(s, ctx)`.
pub fn only_fits(s: &Obj, ctx: Option<&Ctx>) -> bool {
    let on = sf(s, "on");
    if only_means(on) == "member" {
        return true;
    }
    let Some(ctx) = ctx else { return false };
    let Some(on) = on.filter(|x| !x.is_empty()) else { return false };
    only_height_shape(s) && group(ctx, on).is_none() && is_control_height(ctx, s) && group(ctx, "controls").unwrap_or_default().iter().any(|x| x == on)
}

/// `onlyReadNote(s)`, for the settings loader.
pub fn only_read_note_pub(s: &Obj) -> String {
    only_read_note(s)
}

fn only_read_note(s: &Obj) -> String {
    let mut q = s.clone();
    q.insert("value".into(), Value::String("?".into()));
    format!(
        "{} was saved with only, which changes nothing there ({} is styled on its own already; only {} spread to their group), so it is read as without it; the next change saves it so",
        describe(&q).replacen(" = ?", "", 1),
        templ(s.get("on")),
        auto_spread().join(" and ")
    )
}

/// `dropEarlierOfRead(data, read, notes)`, for the settings loader.
pub fn drop_earlier_of_read_pub(data: &mut ThemeData, read: &[usize], notes: &mut Vec<String>) {
    drop_earlier_of_read(data, read, notes)
}

fn drop_earlier_of_read(data: &mut ThemeData, read: &[usize], notes: &mut Vec<String>) {
    if read.is_empty() {
        return;
    }
    // (Identity: each setting by its place in the list as it is now.)
    let mut last: std::collections::HashMap<String, usize> = Default::default();
    for (i, s) in data.settings.iter().enumerate() {
        if sf(&s.fields, "thing").is_some() {
            last.insert(key_of(&s.fields), i);
        }
    }
    let dropped: Vec<usize> = data
        .settings
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            sf(&s.fields, "thing").is_some() && {
                let l = last[&key_of(&s.fields)];
                l != *i && (read.contains(i) || read.contains(&l))
            }
        })
        .map(|(i, _)| i)
        .collect();
    if dropped.is_empty() {
        return;
    }
    let gone: Vec<Setting> = dropped.iter().map(|i| data.settings[*i].clone()).collect();
    let mut i = 0;
    data.settings.retain(|_| {
        let keep = !dropped.contains(&i);
        i += 1;
        keep
    });
    for s in gone {
        notes.push(format!("{} sits where a later entry of the same setting does, read without only, and that later one is the one that shows; the earlier one is left out", describe(&s.fields)));
    }
}

fn read_saved_only(ctx: &Ctx, data: &mut ThemeData) {
    let mut read: Vec<usize> = vec![];
    let mut notes = data.entry_notes.take().unwrap_or_default();
    for (i, s) in data.settings.iter_mut().enumerate() {
        if s.fields.get("only") != Some(&Value::Bool(true)) {
            continue;
        }
        let Some(on) = sf(&s.fields, "on").map(String::from) else { continue };
        if only_means(Some(&on)) != "own" || only_fits(&s.fields, Some(ctx)) {
            continue;
        }
        s.fields.shift_remove("only");
        read.push(i);
        notes.push(only_read_note(&s.fields));
    }
    drop_earlier_of_read(data, &read, &mut notes);
    data.entry_notes = Some(notes);
}

/// `savedStateRead(ctx, s)`.
pub fn saved_state_read(ctx: &Ctx, s: &Obj) -> Option<String> {
    let on = sf(s, "on")?;
    let state = sf(s, "state")?;
    if !has_target(ctx, on) {
        return None;
    }
    let read = part_state(ctx, on, state);
    let states = part_states(ctx, on);
    if read.split('+').all(|p| states.iter().any(|x| x == p)) {
        Some(read)
    } else {
        None
    }
}

/// `readSavedStates(ctx, data)`: each saved state read as the part's own,
/// in place, with a note.
pub fn read_saved_states(ctx: &Ctx, data: &mut ThemeData) {
    read_saved_only(ctx, data);
    let mut notes = data.entry_notes.take();
    for s in data.settings.iter_mut() {
        let Some(read) = saved_state_read(ctx, &s.fields) else { continue };
        let state = sf(&s.fields, "state").map(String::from);
        let was = s.saved_state.clone().or_else(|| state.clone());
        if Some(&read) == state.as_ref() && was == state {
            continue;
        }
        if s.loaded_state.is_none() {
            s.loaded_state = Some(state.clone().unwrap_or_default());
        }
        if let Some(n) = notes.as_mut() {
            n.push(format!(
                "{} on {} was saved with state {}, read as {read}",
                templ(s.fields.get("thing")),
                templ(s.fields.get("on")),
                match &was {
                    Some(w) => quote(w),
                    None => "undefined".into(),
                }
            ));
        }
        s.fields.insert("state".into(), Value::String(read));
    }
    data.entry_notes = notes;
}

/// `loadedForm(data)`: each state readSavedStates read put back as loaded.
pub fn loaded_form(data: &ThemeData) -> ThemeData {
    let mut out = data.clone();
    out.entry_notes = None;
    out.settings = data
        .settings
        .iter()
        .map(|s| match &s.loaded_state {
            Some(st) => {
                let mut x = s.spread();
                x.fields.insert("state".into(), Value::String(st.clone()));
                x
            }
            None => s.clone(),
        })
        .collect();
    out
}

/// `savedSetting(s)`: the entry without its notes.
pub fn saved_setting(s: &Setting) -> Setting {
    let mut x = s.spread();
    x.fields.shift_remove("note");
    x.fields.shift_remove("stateNote");
    x
}

/// `savedForm(data)`: the settings as the file keeps them.
pub fn saved_form(data: &ThemeData) -> ThemeData {
    let mut out = data.clone();
    out.entry_notes = None;
    out.settings = data.settings.iter().map(saved_setting).collect();
    out
}

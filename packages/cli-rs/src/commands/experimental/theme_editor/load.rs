//! `loadTheme(cwd, slug, skip)` past its refusals of a missing theme
//! (`_settings.mjs`): the files it refuses by name (links, folders,
//! unreadable files, pipes), the settings file read as the editor writes
//! it (`readEntryWords` and the readers it shares: field names in other
//! letters, typed entries, a dial, token, property or state saved in
//! another form, `only` that means nothing), the checks of the whole file
//! (`settingsProblem`), and the data every command works on.

use super::compile::js::{has, js_str, json, quote, sf, top, Obj};
use super::compile::saved::{describe, drop_earlier_of_read_pub, key_of, only_height_shape, only_read_note_pub, value_problem};
use super::err::{aerr, sugg, R};
use super::jsr;
use super::settings::{exists, shown, theme_files};
use super::tables;
use super::types::{Setting, ThemeData};
use crate::json::{Map, Value};
use std::path::Path;

/// What a command changes or removes (`skip`): its value is not checked.
pub enum Skip<'a> {
    None,
    Thing(&'a str),
    /// One setting; `removing` for an undo.
    Entry(&'a Obj, bool),
}

const ENTRY_FIELDS: [&str; 11] = ["thing", "value", "setting", "source", "axis", "on", "when", "state", "mode", "only", "narrowed"];
const TOP_FIELDS: [&str; 6] = ["name", "mode", "like", "settings", "lifted", "palette"];
const STATE_NAME: &str = r"^[a-z][a-zA-Z-]*(\+[a-z][a-zA-Z-]*)*$";
const COMMON_STATES: [&str; 6] = ["hover", "active", "focus", "focus-visible", "focus-within", "disabled"];
const SOURCES: [&str; 3] = ["dial", "token", "property"];

fn is_dial(x: &str) -> bool {
    tables::dial(x).is_some()
}

/// `typeof v === 'string' ? v : …` for a source field that may be missing.
fn source_is(s: &Obj, list: &[&str], blank_ok: bool) -> bool {
    match s.get("source") {
        None | Some(Value::Null) => blank_ok,
        Some(Value::String(x)) if x.is_empty() => blank_ok,
        Some(Value::String(x)) => list.contains(&x.as_str()),
        _ => false,
    }
}

/// `String(v ?? '')`.
fn str_or_empty(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    }
}

/// `x.on` read as JS truthiness.
fn truthy_field(s: &Obj, k: &str) -> bool {
    super::compile::js::truthy(s, k)
}

/// `typoNear(a, b)`.
fn typo_near(a: &str, b: &str) -> bool {
    crate::commands::experimental::theme::normal::typo_near(a, b)
}

/// `stateSpelling(text)`.
pub fn state_spelling(text: &str) -> String {
    jsr::split(r"\s*\+\s*", "", text)
        .iter()
        .map(|piece| {
            let p = jsr::replace(r"^:+", "", jsr::trim(piece), "");
            let p = jsr::replace(r"([a-z0-9])([A-Z])", "g", &p, "$1-$2");
            jsr::replace(r"[\s_]+", "g", &p, "-").to_lowercase()
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// `savedEntryScope(entry)`.
fn saved_entry_scope(entry: &Value) -> String {
    let Some(o) = entry.as_object() else { return json(entry) };
    let mut at: indexmap::IndexMap<String, String> = indexmap::IndexMap::new();
    for (k, v) in o {
        at.insert(jsr::trim(k).to_lowercase(), jsr::trim(&js_str(Some(v))).to_lowercase());
    }
    json(&Value::Array(["thing", "on", "when", "state", "mode", "only"].iter().map(|k| Value::String(at.get(*k).cloned().unwrap_or_default())).collect()))
}

/// `topFieldNames(data)`: the top fields in other letters read as the
/// editor's, and the fields it does not read named.
fn top_field_names(data: &mut Value) -> Vec<String> {
    let Some(d) = data.as_object_mut() else { return vec![] };
    let mut notes = vec![];
    let keys: Vec<String> = d.keys().cloned().collect();
    for k in keys {
        let lower = jsr::trim(&k).to_lowercase();
        let field = TOP_FIELDS.iter().find(|f| **f == lower).map(|f| f.to_string()).or_else(|| if lower == "base" { Some("like".to_string()) } else { None });
        let Some(field) = field else { continue };
        if field == k {
            continue;
        }
        if d.contains_key(&field) {
            if field == "settings" && d["settings"].is_array() && d[&k].is_array() {
                let held: Vec<String> = d["settings"].as_array().unwrap().iter().map(saved_entry_scope).collect();
                let theirs = d[&k].as_array().unwrap().clone();
                let more: Vec<Value> = theirs.iter().filter(|e| !held.contains(&saved_entry_scope(e))).cloned().collect();
                let fewer = more.len() < theirs.len();
                d.get_mut("settings").unwrap().as_array_mut().unwrap().extend(more);
                notes.push(format!("the settings file writes both \"settings\" and \"{k}\"; read as one list{}", if fewer { ", \"settings\" winning where both set one thing" } else { "" }));
            } else {
                notes.push(format!("the settings file writes both \"{field}\" and \"{k}\"; \"{field}\" is read"));
            }
            d.shift_remove(&k);
            continue;
        }
        let v = d[&k].clone();
        d.insert(field.clone(), v);
        d.shift_remove(&k);
        notes.push(if lower == "base" { format!("the settings file writes the {lower} as \"{k}\", read as {field}") } else { format!("the settings file writes \"{k}\" in other letters, read as {field}") });
    }
    for k in d.keys() {
        if TOP_FIELDS.contains(&k.as_str()) {
            continue;
        }
        let near: Vec<&&str> = TOP_FIELDS.iter().filter(|f| typo_near(&jsr::trim(k).to_lowercase(), f)).collect();
        notes.push(format!(
            "the settings file has \"{k}\", a field the editor does not read{}, so it is not used",
            if near.len() == 1 { format!(" (it reads \"{}\")", near[0]) } else { String::new() }
        ));
    }
    notes
}

/// `entryFieldOf(k)`.
fn entry_field_of(k: &str) -> Option<&'static str> {
    let name = jsr::replace("^[-\u{2013}\u{2014}]+", "", &jsr::trim(k).to_lowercase(), "");
    ENTRY_FIELDS.iter().find(|f| **f == name).copied()
}

/// `entryFieldTwins(entry)`: `(key, field, read)`.
fn entry_field_twins(entry: &Value) -> Vec<(String, String, String)> {
    let Some(o) = entry.as_object() else { return vec![] };
    let mut groups: Vec<(String, Vec<String>)> = vec![];
    for key in o.keys() {
        let Some(field) = entry_field_of(key) else { continue };
        let as_ = if field == "setting" { "thing" } else { field };
        match groups.iter_mut().find(|(f, _)| f == as_) {
            Some((_, ks)) => ks.push(key.clone()),
            None => groups.push((as_.to_string(), vec![key.clone()])),
        }
    }
    let mut out = vec![];
    for (field, keys) in groups {
        if keys.len() < 2 {
            continue;
        }
        let read = if keys.contains(&field) { field.clone() } else { keys[0].clone() };
        for k in keys.iter().filter(|k| **k != read) {
            out.push((k.clone(), field.clone(), read.clone()));
        }
    }
    out
}

/// `entryFieldNames(entry)`.
fn entry_field_names(entry: &Value) -> Value {
    let Some(o) = entry.as_object() else { return entry.clone() };
    let dropped: Vec<String> = entry_field_twins(entry).into_iter().map(|t| t.0).collect();
    let mut out = Map::new();
    for (k, x) in o {
        if dropped.contains(k) {
            continue;
        }
        let key = entry_field_of(k).map(String::from).unwrap_or_else(|| k.clone());
        out.insert(key, x.clone());
    }
    Value::Object(out)
}

/// `printedEntry(entry)`: Some(new entry) when it names its thing under
/// `setting`.
fn printed_entry(entry: &Value) -> Option<Value> {
    let o = entry.as_object()?;
    if o.contains_key("thing") || !o.get("setting").map(|v| v.is_string()).unwrap_or(false) || !o.contains_key("value") {
        return None;
    }
    let mut out = Map::new();
    out.insert("thing".into(), o["setting"].clone());
    for (k, v) in o {
        if k != "setting" {
            out.insert(k.clone(), v.clone());
        }
    }
    Some(Value::Object(out))
}

/// `readTypedEntries(data, notes)`.
fn read_typed_entries(data: &mut Value, notes: &mut Vec<String>) {
    let Some(list) = data.get("settings").and_then(|s| s.as_array()).cloned() else { return };
    let mut out = vec![];
    for saved in list {
        let fields = entry_field_names(&saved);
        let twins = entry_field_twins(&saved);
        let named = match (fields.get("thing"), fields.get("setting")) {
            (Some(Value::String(t)), _) => t.clone(),
            (_, Some(Value::String(t))) => t.clone(),
            _ => json(&saved),
        };
        for (key, _, read) in &twins {
            notes.push(format!(
                "{named} writes both \"{read}\" and \"{key}\"; \"{read}\" is read ({}, not {})",
                json(saved.get(read).unwrap_or(&Value::Null)),
                json(saved.get(key).unwrap_or(&Value::Null))
            ));
        }
        let renamed = saved.as_object().map(|o| {
            o.keys().any(|k| match entry_field_of(k) {
                Some(field) => field != k && !twins.iter().any(|t| &t.0 == k) && !o.contains_key(field),
                None => false,
            })
        });
        if renamed == Some(true) {
            notes.push(format!("{} writes its field names in other letters, read as {}", json(&saved), json(&fields)));
        }
        if let Some(fo) = fields.as_object().filter(|o| o.get("thing").map(|t| t.is_string()).unwrap_or(false)) {
            for k in fo.keys() {
                if ENTRY_FIELDS.contains(&k.as_str()) || ["parts", "masked", "note"].contains(&k.as_str()) {
                    continue;
                }
                let near: Vec<&&str> = ENTRY_FIELDS.iter().filter(|f| typo_near(&k.to_lowercase(), f)).collect();
                notes.push(format!(
                    "{named} has \"{k}\", a field the editor does not read{}, so it is not used",
                    if near.len() == 1 { format!(" (it reads \"{}\")", near[0]) } else { String::new() }
                ));
            }
        }
        let s = match printed_entry(&fields) {
            Some(p) => {
                notes.push(format!("{} names its thing under \"setting\", read as {}", json(&fields), js_str(p.get("thing"))));
                p
            }
            None => fields,
        };
        let pair: Option<(String, String)> = match &s {
            Value::String(t) if !jsr::trim(t).is_empty() => jsr::exec(r"^\s*(\S+?)\s*[:=]?\s+(.+?)\s*$", "", t)
                .or_else(|| jsr::exec(r"^\s*(\S+?)\s*[:=]\s*(.+?)\s*$", "", t))
                .map(|m| (m[1].clone().unwrap_or_default(), m[2].clone().unwrap_or_default())),
            Value::Object(o) if o.len() == 1 => {
                let (k, v) = o.iter().next().unwrap();
                if !ENTRY_FIELDS.contains(&k.as_str()) && (v.is_string() || v.is_number()) {
                    Some((k.clone(), js_str(Some(v))))
                } else {
                    None
                }
            }
            _ => None,
        };
        let Some((a, b)) = pair else {
            out.push(s);
            continue;
        };
        let read = super::normal::normalize_entry(&a, Some(&b));
        let value = read.value.clone().unwrap_or_default();
        if read.thing.is_empty() || read.value.is_none() || value.is_empty() {
            out.push(s);
            continue;
        }
        notes.push(format!("{} was saved as a typed setting, read as {} = {value}", json(&s), read.thing));
        let mut e = Map::new();
        e.insert("thing".into(), Value::String(read.thing.clone()));
        e.insert("value".into(), Value::String(value));
        if is_dial(&read.thing) {
            e.insert("source".into(), Value::String("dial".into()));
        } else if read.thing.starts_with("--") {
            e.insert("source".into(), Value::String("token".into()));
        }
        out.push(Value::Object(e));
    }
    data.as_object_mut().unwrap().insert("settings".into(), Value::Array(out));
}

/// `entryProblem(s, data)`.
fn entry_problem(s: &Obj, settings: &[Value]) -> Option<String> {
    if let Some(p) = value_problem(s) {
        return Some(p);
    }
    if sf(s, "thing") == Some("vibrancy") && sf(s, "source") == Some("dial") && !settings.iter().any(|x| x.as_object().map(|x| sf(x, "source") == Some("dial") && sf(x, "thing").map(|t| tables::palette_dials().iter().any(|d| d == t)).unwrap_or(false)).unwrap_or(false)) {
        return Some(format!("vibrancy {} saturates the colors the color dials make, and no color dial is set, so it does nothing", json(s.get("value").unwrap_or(&Value::Null))));
    }
    None
}

/// `twinInLetters(s, read, data)`.
fn twin_in_letters(s: &Obj, read: &str, settings: &[Value]) -> bool {
    let mut q = s.clone();
    q.insert("thing".into(), Value::String(read.to_string()));
    js_str(s.get("thing")).to_lowercase() == read.to_lowercase() && entry_problem(&q, settings).is_none()
}

/// `readEntryWords(data, early)`: each entry read as the editor writes it,
/// with a note for each change; the states saved as typed (SAVED_STATE).
fn read_entry_words(data: &mut Value, early: Vec<String>) -> (Vec<String>, Vec<Option<String>>) {
    let mut notes = early;
    notes.extend(top_field_names(data));
    if let Some(d) = data.as_object_mut() {
        if let Some(l) = d.get("lifted").filter(|l| !l.is_null()) {
            let ok = l.as_array().map(|a| a.iter().all(|x| x.is_string())).unwrap_or(false);
            if !ok {
                notes.push(format!("lifted was {}, not a list of text; the build writes it again", json(l)));
                d.shift_remove("lifted");
            }
        }
    }
    read_typed_entries(data, &mut notes);
    let n = data.get("settings").and_then(|s| s.as_array()).map(|a| a.len()).unwrap_or(0);
    let mut saved_states: Vec<Option<String>> = vec![None; n];
    for i in 0..n {
        let settings: Vec<Value> = data["settings"].as_array().unwrap().clone();
        let Some(mut s) = settings[i].as_object().cloned() else { continue };
        if !s.get("thing").map(|t| t.is_string()).unwrap_or(false) {
            continue;
        }
        let others = |pred: &dyn Fn(&Obj) -> bool| settings.iter().enumerate().any(|(j, x)| j != i && x.as_object().map(|x| pred(x)).unwrap_or(false));
        // A setting and its value saved the other way round.
        {
            let thing = js_str(s.get("thing"));
            let kind_of = |x: &str| -> Option<&'static str> {
                if is_dial(x) {
                    Some("dial")
                } else if x.starts_with("--") {
                    Some("token")
                } else if truthy_field(&s, "on") && tables::css_properties().contains(x) {
                    Some("property")
                } else {
                    None
                }
            };
            let as_saved = super::normal::normalize_entry(&thing, Some(&str_or_empty(s.get("value")))).thing;
            let swapped = match s.get("value") {
                Some(Value::String(v)) => Some(super::normal::normalize_entry(v, Some(&thing))),
                _ => None,
            };
            if let Some(sw) = swapped {
                let kind = if sw.thing.is_empty() { None } else { kind_of(&sw.thing) };
                if let (None, Some(kind), Some(val)) = (kind_of(&as_saved), kind, sw.value.clone()) {
                    if !val.is_empty() && source_is(&s, &[kind], true) {
                        notes.push(format!("{thing} = {} was saved the other way round, read as {} = {val}", js_str(s.get("value")), sw.thing));
                        s.insert("thing".into(), Value::String(sw.thing.clone()));
                        s.insert("value".into(), Value::String(val));
                    }
                }
            }
        }
        // A dial name saved in a typed form.
        if !is_dial(&th(&s)) && source_is(&s, &["dial"], true) && !truthy_field(&s, "on") {
            let value = str_or_empty(s.get("value"));
            let entry = super::normal::normalize_entry(&th(&s), Some(&value));
            let read = if entry.value.clone().unwrap_or_default() == value { entry.thing.clone() } else { String::new() };
            let held = others(&|x: &Obj| sf(x, "thing") == Some(read.as_str()) && !truthy_field(x, "on"));
            if read != th(&s) && is_dial(&read) && (!held || twin_in_letters(&s, &read, &settings)) {
                notes.push(format!("{} was saved as \"{}\", read as {read}", th(&s), th(&s)));
                s.insert("thing".into(), Value::String(read));
            }
        }
        // A CSS property saved in another form on a part.
        if truthy_field(&s, "on") && !th(&s).starts_with("--") && !tables::css_properties().contains(&th(&s)) && source_is(&s, &["property"], true) {
            if let Some(read) = super::names::property_spelling(&th(&s)) {
                let mut q = s.clone();
                q.insert("thing".into(), Value::String(read.clone()));
                let k = key_of(&q);
                let held = others(&|x: &Obj| key_of(x) == k);
                if !held || twin_in_letters(&s, &read, &settings) {
                    notes.push(format!("{} was saved as \"{}\", read as {read}", th(&s), th(&s)));
                    s.insert("thing".into(), Value::String(read));
                }
            }
        }
        // A token saved in other letters.
        if th(&s).starts_with("--") && th(&s) != th(&s).to_lowercase() && source_is(&s, &["token"], true) {
            let lower = th(&s).to_lowercase();
            let on = s.get("on").filter(|v| !v.is_null()).cloned().unwrap_or(Value::Null);
            let held = others(&|x: &Obj| sf(x, "thing") == Some(lower.as_str()) && x.get("on").filter(|v| !v.is_null()).cloned().unwrap_or(Value::Null) == on);
            if !held || twin_in_letters(&s, &lower, &settings) {
                notes.push(format!("{} was saved as \"{}\", read as {lower}", th(&s), th(&s)));
                s.insert("thing".into(), Value::String(lower));
            }
        }
        // A token saved in another form (`var(--x)`).
        if !th(&s).starts_with("--") && source_is(&s, &["token"], true) {
            let value = str_or_empty(s.get("value"));
            let entry = super::normal::normalize_entry(&th(&s), Some(&value));
            let read = if entry.value.clone().unwrap_or_default() == value { entry.thing.clone() } else { String::new() };
            let on = s.get("on").filter(|v| !v.is_null()).cloned().unwrap_or(Value::Null);
            let held = others(&|x: &Obj| sf(x, "thing") == Some(read.as_str()) && x.get("on").filter(|v| !v.is_null()).cloned().unwrap_or(Value::Null) == on);
            if read.starts_with("--") && !held {
                notes.push(format!("{} was saved as \"{}\", read as {read}", th(&s), th(&s)));
                s.insert("thing".into(), Value::String(read));
            }
        }
        // A mode that names both modes or none.
        if let Some(m) = sf(&s, "mode").map(String::from) {
            if jsr::test("^(both|)$", "i", jsr::trim(&m)) {
                let mut q = s.clone();
                q.shift_remove("mode");
                let k = key_of(&q);
                let t = th(&s);
                if !others(&|x: &Obj| sf(x, "thing") == Some(t.as_str()) && key_of(x) == k) {
                    notes.push(format!("{} was saved with mode {}, read as both modes", th(&s), quote(&m)));
                    s.shift_remove("mode");
                }
            }
        }
        if let Some(m) = sf(&s, "mode").map(String::from) {
            if m != "light" && m != "dark" {
                if let Some(read) = super::normal::mode_word(&m) {
                    notes.push(format!("{} was saved with mode {}, read as {read}", th(&s), quote(&m)));
                    s.insert("mode".into(), Value::String(read.into()));
                }
            }
        }
        // A state saved in other letters or with its colon.
        if let Some(st) = sf(&s, "state").map(String::from) {
            let read = state_spelling(&st);
            if !read.is_empty() && read != st {
                if COMMON_STATES.contains(&read.as_str()) || read == jsr::replace(r"^:+", "", jsr::trim(&st), "").to_lowercase() {
                    notes.push(format!("{} was saved with state {}, read as {read}", th(&s), quote(&st)));
                    s.insert("state".into(), Value::String(read));
                } else if !jsr::test(STATE_NAME, "", &st) {
                    saved_states[i] = Some(st.clone());
                    s.insert("state".into(), Value::String(read));
                }
            }
        }
        // A part saved in other letters, with spaces, or as a list of one.
        {
            let one = match s.get("on") {
                Some(Value::Array(a)) if a.len() == 1 && a[0].is_string() => Some(a[0].clone()),
                v => v.cloned(),
            };
            let part = match &one {
                Some(Value::String(o)) if jsr::test(r"^\s*[a-z][a-z0-9-]*\s*$", "i", o) => Some(jsr::trim(o).to_lowercase()),
                _ => None,
            };
            if let Some(part) = part {
                if s.get("on") != Some(&Value::String(part.clone())) {
                    notes.push(format!("{} was saved on {}, read as {part}", th(&s), json(s.get("on").unwrap_or(&Value::Null))));
                    s.insert("on".into(), Value::String(part));
                }
            }
        }
        // A dial's word saved in other letters, a size saved with its unit.
        if source_is(&s, &["dial"], true) || js_str(s.get("source")).to_lowercase() == "dial" {
            if let Some(v) = sf(&s, "value").map(String::from) {
                let number = super::dials::dial_number(&th(&s), &v);
                let word = super::check::dial_word_of(&th(&s), &v).or_else(|| if th(&s) == "corners" { super::check::corners_plain_pub(&v) } else if number != v { Some(number.clone()) } else { None });
                if let Some(word) = word.filter(|w| *w != v) {
                    notes.push(format!("{} was saved as {}, read as {word}", th(&s), quote(&v)));
                    s.insert("value".into(), Value::String(word));
                }
            }
        }
        // A headings word filed under the other half.
        if th(&s) == "headings" {
            if let Some(v) = sf(&s, "value").map(String::from) {
                let axis = s.get("axis").filter(|a| !a.is_null()).cloned();
                if axis.is_none() || axis.as_ref().and_then(|a| a.as_str()).map(|a| a == "weight" || a == "tracking").unwrap_or(false) {
                    let half = if top("headingTracking").get(&v).is_some() {
                        Some("tracking")
                    } else if top("headingWeights").get(&v).is_some() {
                        Some("weight")
                    } else {
                        None
                    };
                    let now = axis.as_ref().map(|a| js_str(Some(a))).unwrap_or_else(|| "weight".into());
                    if let Some(half) = half.filter(|h| *h != now) {
                        notes.push(format!("headings \"{v}\" was saved under {now}, read as {half}"));
                        if half == "tracking" {
                            s.insert("axis".into(), Value::String("tracking".into()));
                        } else {
                            s.shift_remove("axis");
                        }
                    }
                }
            }
        }
        // `only` written as a yes or no in text or a number.
        let only_word = match s.get("only") {
            Some(Value::String(x)) => super::names::boolean_word(x),
            Some(Value::Number(n)) => super::names::boolean_word(&js_str(Some(&Value::Number(n.clone())))),
            _ => None,
        };
        if let Some(read) = only_word {
            notes.push(format!("{} was saved with only {}, read as {read}", th(&s), json(&s["only"])));
            if read {
                s.insert("only".into(), Value::Bool(true));
            } else {
                s.shift_remove("only");
            }
        } else if s.get("only") == Some(&Value::Bool(false)) {
            s.shift_remove("only");
        }
        if s.get("narrowed").map(|v| !v.is_null() && *v != Value::Bool(true)).unwrap_or(false) {
            notes.push(format!(
                "{} was saved with narrowed {}, read as kept on {} alone",
                th(&s),
                json(&s["narrowed"]),
                match s.get("on") {
                    None | Some(Value::Null) => "its part".to_string(),
                    v => js_str(v),
                }
            ));
            s.shift_remove("narrowed");
        }
        if !source_is(&s, &SOURCES, false) {
            let typed = sf(&s, "source").map(|x| jsr::trim(x).to_string()).unwrap_or_default();
            let read: Option<&str> = if !typed.is_empty() {
                SOURCES.iter().find(|x| **x == typed.to_lowercase()).copied()
            } else if matches!(s.get("source"), None | Some(Value::Null)) || sf(&s, "source") == Some("") {
                if is_dial(&th(&s)) {
                    Some("dial")
                } else if th(&s).starts_with("--") {
                    Some("token")
                } else if truthy_field(&s, "on") {
                    Some("property")
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(read) = read {
                notes.push(if !typed.is_empty() {
                    format!("{} was saved with source {}, read as {read}", th(&s), json(&s["source"]))
                } else {
                    format!("{} was saved with no source, read as {read}", th(&s))
                });
                s.insert("source".into(), Value::String(read.into()));
            }
        }
        data.as_object_mut().unwrap().get_mut("settings").unwrap().as_array_mut().unwrap()[i] = Value::Object(s);
    }
    (notes, saved_states)
}

fn th(s: &Obj) -> String {
    js_str(s.get("thing"))
}

/// `topFieldNames(data)`, for the damaged-file readers.
pub fn top_field_names_pub(data: &mut Value) -> Vec<String> {
    top_field_names(data)
}

/// `readTypedEntries(data, notes)`, for the damaged-file readers.
pub fn read_typed_entries_pub(data: &mut Value, notes: &mut Vec<String>) {
    read_typed_entries(data, notes)
}

/// `onlyReads(s)`.
fn only_reads(s: &Obj) -> bool {
    sf(s, "on").map(|on| super::compile::js::only_means(Some(on)) != "group").unwrap_or(false)
}

/// `entryDamage(s)`.
pub fn entry_damage(s: &Obj) -> Option<&'static str> {
    if !s.get("thing").map(|t| t.is_string()).unwrap_or(false) {
        return None;
    }
    if !source_is(s, &SOURCES, false) {
        return Some("source");
    }
    for k in ["on", "when", "state"] {
        if has(s, k) && (!s[k].is_string() || (k == "on" && jsr::trim(sf(s, k).unwrap()).is_empty())) {
            return Some(k);
        }
    }
    if has(s, "mode") && sf(s, "mode") != Some("light") && sf(s, "mode") != Some("dark") {
        return Some("mode");
    }
    if has(s, "mode") && sf(s, "source") == Some("dial") {
        return Some("mode");
    }
    if has(s, "only") && (s["only"] != Value::Bool(true) || !only_reads(s)) {
        return Some("only");
    }
    None
}

fn removes(skip: &Skip) -> bool {
    matches!(skip, Skip::Entry(_, true))
}

/// `skips(s, skip)`.
pub fn skips(s: &Obj, skip: &Skip) -> bool {
    match skip {
        Skip::None => false,
        Skip::Thing(t) => sf(s, "thing") == Some(*t),
        Skip::Entry(k, _) => {
            let or_empty = |o: &Obj, f: &str| match o.get(f) {
                None | Some(Value::Null) => String::new(),
                v => js_str(v),
            };
            let same = |f: &str| or_empty(s, f) == or_empty(k, f) || (removes(skip) && !super::compile::js::truthy(k, f) && entry_damage(s) == Some(match f {
                "on" => "on",
                "when" => "when",
                "state" => "state",
                _ => "mode",
            }));
            let axis = k.get("axis").filter(|a| !a.is_null());
            s.get("thing") == k.get("thing")
                && (sf(s, "thing") != Some("headings")
                    || axis.is_none()
                    || !matches!(s.get("axis"), None | Some(Value::Null)) && !matches!(sf(s, "axis"), Some("weight") | Some("tracking"))
                    || s.get("axis").filter(|a| !a.is_null()).map(|a| js_str(Some(a))).unwrap_or_else(|| "weight".into()) == js_str(axis))
                && same("on")
                && same("when")
                && same("state")
                && same("mode")
        }
    }
}

/// `JSON.stringify(v)` inside a template: `undefined` for a field not there.
fn json_or_undefined(v: Option<&Value>) -> String {
    v.map(json).unwrap_or_else(|| "undefined".into())
}

/// `unreadFieldsText(s)`.
fn unread_fields_text(s: &Obj) -> String {
    let unread: Vec<&String> = s.keys().filter(|k| !ENTRY_FIELDS.contains(&k.as_str()) && !["parts", "masked", "note"].contains(&k.as_str())).collect();
    if unread.is_empty() {
        return String::new();
    }
    format!(
        "; it has {}, {} the editor does not read (the part a setting styles is \"on\")",
        unread.iter().map(|k| quote(k)).collect::<Vec<_>>().join(", "),
        if unread.len() == 1 { "a field" } else { "fields" }
    )
}

/// `settingsProblem(data, skip)`.
pub fn settings_problem(data: &Value, skip: &Skip) -> Option<String> {
    let Some(d) = data.as_object() else { return Some("the file is not a settings object".into()) };
    let fixing = match skip {
        Skip::None => false,
        Skip::Thing(t) => !t.is_empty(),
        Skip::Entry(k, _) => super::compile::js::truthy(k, "thing"),
    };
    let mode = d.get("mode");
    if !fixing && !matches!(mode.and_then(|m| m.as_str()), Some("both") | Some("light-only") | Some("dark-only")) {
        return Some(match mode {
            None | Some(Value::Null) => "it has no mode".into(),
            m => format!("mode \"{}\" is not both, light-only or dark-only", js_str(m)),
        });
    }
    if !fixing {
        if let Some(l) = d.get("like").filter(|l| !l.is_null()) {
            if !l.as_str().map(|l| tables::like().iter().any(|x| x == l)).unwrap_or(false) {
                return Some(format!("base \"{}\" is not a built-in theme ({})", js_str(Some(l)), tables::like().join(", ")));
            }
        }
    }
    let Some(settings) = d.get("settings").and_then(|s| s.as_array()) else { return Some("settings is not a list".into()) };
    if let Some(l) = d.get("lifted").filter(|l| !l.is_null()) {
        if !l.as_array().map(|a| a.iter().all(|x| x.is_string())).unwrap_or(false) {
            return Some(format!("lifted is {}, not a list of text (the build writes it; remove the field and the next build writes it again)", json(l)));
        }
    }
    let mut twins: std::collections::HashMap<String, usize> = Default::default();
    for s in settings {
        if let Some(o) = s.as_object().filter(|o| o.get("thing").map(|t| t.is_string()).unwrap_or(false)) {
            *twins.entry(key_of(o)).or_default() += 1;
        }
    }
    let mut keys: Map<String, Value> = Map::new();
    for s in settings {
        let Some(o) = s.as_object().filter(|o| o.get("thing").map(|t| t.is_string()).unwrap_or(false)) else {
            return Some("a setting has no thing or value".into());
        };
        let thing = js_str(o.get("thing"));
        if removes(skip) && skips(o, skip) && entry_damage(o).is_some() {
            continue;
        }
        if !source_is(o, &SOURCES, false) {
            return Some(match o.get("source") {
                None | Some(Value::Null) => format!("{thing} has no source (dial, token or property){}", unread_fields_text(o)),
                Some(Value::String(x)) if x.is_empty() => format!("{thing} has no source (dial, token or property){}", unread_fields_text(o)),
                Some(v) => format!("{thing} has source {}, not dial, token or property", json(v)),
            });
        }
        if has(o, "mode") && sf(o, "mode") != Some("light") && sf(o, "mode") != Some("dark") {
            return Some(format!("{thing} has mode {}, not light or dark", json(&o["mode"])));
        }
        if has(o, "mode") && sf(o, "source") == Some("dial") {
            return Some(format!("{thing} has mode {}, but a dial is the same in light and dark, so set takes no --mode for it", js_str(o.get("mode"))));
        }
        if has(o, "only") && o["only"] != Value::Bool(true) {
            return Some(format!("{thing} has only {}, not true or false", json(&o["only"])));
        }
        if o.get("only") == Some(&Value::Bool(true)) && !only_reads(o) {
            let mut q = o.clone();
            q.shift_remove("only");
            q.insert("value".into(), Value::String("?".into()));
            return Some(format!(
                "{} has only, which is for one member of a group ({})",
                describe(&q).replacen(" = ?", "", 1),
                if super::compile::js::truthy(o, "on") { format!("not the {} group itself", js_str(o.get("on"))) } else { "it names no part".into() }
            ));
        }
        let key = key_of(o);
        if let Some(first) = keys.get(&key) {
            if !skips(o, skip) {
                let mut q = o.clone();
                q.insert("value".into(), Value::String("?".into()));
                return Some(format!(
                    "{} is listed twice ({}, {})",
                    describe(&q).replacen(" = ?", "", 1),
                    json_or_undefined(first.get("value")),
                    json_or_undefined(o.get("value"))
                ));
            }
        }
        keys.insert(key.clone(), s.clone());
        if !skips(o, skip) && twins.get(&key).copied().unwrap_or(0) < 2 {
            if let Some(p) = entry_problem(o, settings) {
                return Some(p);
            }
        }
    }
    None
}

/// `readHistory(file).steps`: the settings text before each change, oldest
/// first (the steps after the last damaged one).
pub fn read_history(cwd: &Path, file: &Path) -> R<Vec<String>> {
    Ok(read_history_dropped(cwd, file)?.0)
}

/// `readHistory(file)`: the steps, and how many damaged steps were dropped.
pub fn read_history_dropped(cwd: &Path, file: &Path) -> R<(Vec<String>, usize)> {
    if !exists(file) {
        return Ok((vec![], 0));
    }
    if let Some(why) = unreadable_reason(file) {
        let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let _ = cwd;
        return Err(aerr(
            format!("{name} {why}, so the undo history cannot be read. Give it back its place or its read permission; nothing was changed."),
            vec![sugg(format!("ls -la {}", crate::discovery::package_manager::quote_command_argument(&file.to_string_lossy())), "see what is there")],
            "ERR_THEME_INVALID",
        ));
    }
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let Ok(h) = serde_json::from_str::<Value>(text.strip_prefix('\u{feff}').unwrap_or(&text)) else { return Ok((vec![], 1)) };
    let Some(list) = h.as_array() else { return Ok((vec![], 1)) };
    let ok = |x: &Value| x.as_str().and_then(|t| settings_json(t)).map(|d| settings_shape_ok(&d)).unwrap_or(false);
    let last = list.iter().rposition(|x| !ok(x)).map(|i| i as isize).unwrap_or(-1);
    Ok((list[(last + 1) as usize..].iter().map(|x| x.as_str().unwrap_or_default().to_string()).collect(), (last + 1) as usize))
}

/// `settingsJson(text)`.
pub fn settings_json(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text.strip_prefix('\u{feff}').unwrap_or(text)).ok()
}

/// `settingsShapeOk(data)`.
pub fn settings_shape_ok(data: &Value) -> bool {
    data.as_object().map(|d| d.get("settings").map(|s| s.is_array()).unwrap_or(false)).unwrap_or(false)
}

/// `unreadableReason(file)`.
pub fn unreadable_reason(file: &Path) -> Option<String> {
    let st = match std::fs::metadata(file) {
        Ok(st) => st,
        Err(e) => {
            return match e.raw_os_error() {
                Some(libc::ENOENT) | Some(libc::ENOTDIR) => None,
                _ => Some(format!("it cannot be read ({})", errno_name(&e))),
            }
        }
    };
    if st.is_dir() {
        return Some("it is a folder, not a file".into());
    }
    if std::fs::File::open(file).is_err() {
        return Some("it cannot be read (EACCES: permission denied)".into());
    }
    None
}

/// Node's code for an error (`EACCES`, …).
fn errno_name(e: &std::io::Error) -> &'static str {
    match e.raw_os_error() {
        Some(libc::EACCES) => "EACCES",
        Some(libc::EPERM) => "EPERM",
        Some(libc::ELOOP) => "ELOOP",
        Some(libc::ENAMETOOLONG) => "ENAMETOOLONG",
        Some(libc::EIO) => "EIO",
        _ => "unknown error",
    }
}

/// `refuseIrregular(cwd, file, kind)`.
fn refuse_irregular(cwd: &Path, file: &Path, kind: &str) -> super::err::Fail {
    let rel = shown(cwd, file);
    aerr(
        format!("{rel} is {kind}, not a file, where the theme keeps a file, so no command reads or replaces it: remove it, then run the command again. Nothing was changed."),
        vec![sugg(format!("ls -la {}", crate::discovery::package_manager::quote_command_argument(&rel)), "see what is there")],
        "ERR_FILE_EXISTS",
    )
}

fn irregular(file: &Path) -> Option<&'static str> {
    crate::commands::theme_build::source::irregular_file_kind(&file.to_string_lossy()).filter(|k| *k != "a folder")
}

/// `builtFiles(cwd, slug, data)`.
pub fn built_files(cwd: &Path, slug: &str, settings: &[Setting]) -> Vec<std::path::PathBuf> {
    let f = theme_files(cwd, slug);
    let pal = super::palette::palette_files(slug);
    let colors = settings.iter().any(|s| s.str("source") == Some("dial") && s.str("thing").map(|t| tables::palette_dials().iter().any(|d| d == t)).unwrap_or(false));
    let mut out = vec![f.settings_ts, f.ts, f.css, f.js, f.dir.join(format!("{slug}.d.ts")), f.dir.join(format!("{slug}.css.d.ts"))];
    if colors {
        out.extend([pal.config, pal.palette, pal.refs, pal.receipt].iter().map(|p| cwd.join(p)));
    }
    out
}

/// `refuseUnreadable(cwd, files)`.
fn refuse_unreadable(cwd: &Path, files: &[std::path::PathBuf]) -> R<()> {
    for file in files {
        let Ok(st) = std::fs::metadata(file) else { continue };
        if let Some(kind) = irregular(file) {
            return Err(refuse_irregular(cwd, file, kind));
        }
        let rel = shown(cwd, file);
        if st.is_dir() {
            return Err(aerr(
                format!("{rel} is a folder where the build writes a file, so the theme cannot be built. Move or rename the folder, then run the command again. Nothing was changed."),
                vec![sugg(format!("ls -la {}", crate::discovery::package_manager::quote_command_argument(&rel)), "see what is there")],
                "ERR_FILE_EXISTS",
            ));
        }
        if let Err(e) = std::fs::OpenOptions::new().read(true).write(true).open(file) {
            let code = match errno_name(&e) {
                "unknown error" => "EACCES",
                c => c,
            };
            return Err(aerr(
                format!("{rel} cannot be read or replaced ({code}: its permissions), so the theme cannot be built. Give yourself read and write permission on it (chmod u+rw {rel}), then run the command again. Nothing was changed."),
                vec![sugg(format!("ls -la {}", crate::discovery::package_manager::quote_command_argument(&rel)), "see its permissions")],
                "ERR_WRITE_FAILED",
            ));
        }
    }
    Ok(())
}

/// `refuseUnreadable(cwd, files)`, for the build's checks.
pub fn refuse_unreadable_pub(cwd: &Path, files: &[std::path::PathBuf]) -> R<()> {
    refuse_unreadable(cwd, files)
}

/// `refuseUnreadableFiles(cwd, slug)`, for undo.
pub fn refuse_unreadable_files_pub(cwd: &Path, slug: &str) -> R<()> {
    refuse_unreadable_files(cwd, slug)
}

/// `refuseUnreadableFiles(cwd, slug)`.
fn refuse_unreadable_files(cwd: &Path, slug: &str) -> R<()> {
    let f = theme_files(cwd, slug);
    let mut files = built_files(cwd, slug, &[]);
    files.push(f.dir.join(format!("{slug}.variants.d.ts")));
    refuse_unreadable(cwd, &files)?;
    for n in super::writer::app_copy::app_copy_names(slug) {
        let file = cwd.join("src").join("themes").join(slug).join(n);
        if let Some(kind) = irregular(&file) {
            return Err(refuse_irregular(cwd, &file, kind));
        }
    }
    for file in [&f.settings, &f.ts, &f.history] {
        if let Some(kind) = irregular(file) {
            return Err(refuse_irregular(cwd, file, kind));
        }
        if let Some(why) = unreadable_reason(file) {
            let rel = file.strip_prefix(cwd).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| file.to_string_lossy().to_string());
            return Err(aerr(
                format!("{rel} {why}, so the theme cannot be read. Put the file back in its place (or give it read permission); nothing was changed."),
                vec![sugg(format!("ls -la {}", crate::discovery::package_manager::quote_command_argument(&rel)), "see what is there")],
                "ERR_THEME_INVALID",
            ));
        }
    }
    Ok(())
}

/// `readMeaninglessOnly(data, notes)`: `only` on a part styled on its own
/// read as without it.
fn read_meaningless_only(data: &mut ThemeData, notes: &mut Vec<String>) {
    let mut read: Vec<usize> = vec![];
    for (i, s) in data.settings.iter_mut().enumerate() {
        if s.str("thing").is_none() || s.fields.get("only") != Some(&Value::Bool(true)) {
            continue;
        }
        let Some(on) = s.str("on").map(String::from) else { continue };
        if super::compile::js::only_means(Some(&on)) != "own" || only_height_shape(&s.fields) {
            continue;
        }
        s.fields.shift_remove("only");
        read.push(i);
        notes.push(only_read_note_pub(&s.fields));
    }
    drop_earlier_of_read_pub(data, &read, notes);
}

/// The sentinel field of a settings entry that is no object (it rides
/// along as it is).
const ORIGINAL: &str = "\u{0}original";

/// `readEntryWords(data, early)` with the `only` reader that ends it: the
/// entries read in place, the notes, and the entries as settings (with the
/// state each saved as typed).
pub fn read_entry_words_full(data: &mut Value, early: Vec<String>) -> (Vec<String>, Vec<Setting>) {
    let (mut notes, saved_states) = read_entry_words(data, early);
    let list = data.get("settings").and_then(|s| s.as_array()).cloned().unwrap_or_default();
    let settings: Vec<Setting> = list
        .iter()
        .zip(saved_states)
        .map(|(s, st)| {
            let fields = match s.as_object() {
                Some(o) => o.clone(),
                None => {
                    let mut m = Map::new();
                    m.insert(ORIGINAL.into(), s.clone());
                    m
                }
            };
            Setting { fields, saved_state: st, loaded_state: None }
        })
        .collect();
    let mut tmp = ThemeData { settings, ..Default::default() };
    read_meaningless_only(&mut tmp, &mut notes);
    if let Some(d) = data.as_object_mut() {
        if d.get("settings").map(|s| s.is_array()).unwrap_or(false) {
            d.insert("settings".into(), Value::Array(tmp.settings.iter().map(setting_value).collect()));
        }
    }
    (notes, tmp.settings)
}

/// A setting as the JSON entry it is.
pub fn setting_value(s: &Setting) -> Value {
    s.fields.get(ORIGINAL).cloned().unwrap_or_else(|| Value::Object(s.fields.clone()))
}

/// The settings file's object as the editor's data.
pub fn theme_data_of(data: &Value, settings: Vec<Setting>, notes: Vec<String>) -> ThemeData {
    let d = data.as_object().cloned().unwrap_or_default();
    ThemeData {
        name: d.get("name").map(|n| js_str(Some(n))).unwrap_or_default(),
        like: d.get("like").and_then(|l| l.as_str()).map(String::from),
        mode: d.get("mode").and_then(|m| m.as_str()).unwrap_or("both").to_string(),
        settings,
        lifted: d.get("lifted").and_then(|l| l.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()),
        palette: d.get("palette").and_then(|p| p.as_str()).map(String::from),
        entry_notes: Some(notes),
        order: d.keys().cloned().collect(),
        extra: d.iter().filter(|(k, _)| !TOP_FIELDS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect(),
    }
}

/// `entriesReadable(data)`.
pub fn entries_readable(data: &Value) -> bool {
    settings_shape_ok(data) && data["settings"].as_array().unwrap().iter().all(|s| s.as_object().map(|o| o.get("thing").map(|t| t.is_string()).unwrap_or(false)).unwrap_or(false))
}

/// `parseSettings(text)`.
pub fn parse_settings(text: Option<&str>) -> Option<Value> {
    text.and_then(settings_json).filter(entries_readable)
}

/// `readFields(data, cwd, fixing, slug)` with no slug: a damaged mode or
/// base is put back to its default, with a note.
fn read_fields(data: &mut Value, cwd: &Path, fixing: Option<&str>) -> Vec<String> {
    let mut notes = vec![];
    let (mode_meant, like_meant) = super::damaged::fields_meant(data);
    let d = data.as_object_mut().unwrap();
    let modes = ["both", "light-only", "dark-only"];
    if fixing != Some("mode") && !d.get("mode").and_then(|m| m.as_str()).map(|m| modes.contains(&m)).unwrap_or(false) {
        if modes.contains(&mode_meant.as_str()) {
            notes.push(format!("mode was written \"{}\", so it is saved as {mode_meant}", js_str(d.get("mode"))));
            d.insert("mode".into(), Value::String(mode_meant));
        } else {
            d.insert("mode".into(), Value::String("both".into()));
            notes.push("mode was missing or damaged, so it is both again".into());
        }
    }
    if d.get("like").and_then(|l| l.as_str()).map(|l| like_meant_is_none(l)).unwrap_or(false) {
        d.shift_remove("like");
    }
    let like = tables::like();
    if fixing != Some("base") && d.get("like").map(|l| !l.is_null() && !l.as_str().map(|x| like.iter().any(|y| y == x)).unwrap_or(false)).unwrap_or(false) {
        if like.contains(&like_meant) && super::project::base_installed(cwd, &like_meant) {
            notes.push(format!("base was written \"{}\", so it is saved as {like_meant}", js_str(d.get("like"))));
            d.insert("like".into(), Value::String(like_meant));
        } else {
            d.shift_remove("like");
            notes.push("base was not a built-in theme, so it is none again".into());
        }
    }
    notes
}

fn like_meant_is_none(l: &str) -> bool {
    let mut v = Map::new();
    v.insert("like".into(), Value::String(l.to_string()));
    super::damaged::fields_meant(&Value::Object(v)).1 == "none"
}

/// `readAsMeant(data, cwd, fixing)`: a step or the settings before a change
/// read as a change reads the settings file; the notes, and the entries as
/// settings.
pub fn read_as_meant(data: &mut Value, cwd: &Path, fixing: Option<&str>) -> (Vec<String>, Vec<Setting>) {
    let (mut notes, settings) = read_entry_words_full(data, vec![]);
    notes.extend(read_fields(data, cwd, fixing));
    (notes, settings)
}

/// `loadTheme(cwd, slug, skip)` after a theme's settings file is found.
pub fn load_saved(cwd: &Path, slug: &str, skip: &Skip) -> R<ThemeData> {
    let f = theme_files(cwd, slug);
    super::commit::refuse_links(cwd, slug)?;
    refuse_unreadable_files(cwd, slug)?;
    let steps = read_history(cwd, &f.history)?.len();
    let text = std::fs::read_to_string(&f.settings).map_err(|e| super::files::io_fail(&e, &f.settings))?;
    let parsed = settings_json(&text);
    let mut data = parsed.clone().unwrap_or(Value::Null);
    let field_notes = if parsed.is_some() { top_field_names(&mut data) } else { vec![] };
    let recover = super::damaged::recover_of(cwd, slug, parsed.as_ref().map(|_| &data), steps);
    if parsed.is_none() {
        return Err(super::damaged::not_json(slug, &recover));
    }
    if !settings_shape_ok(&data) {
        return Err(super::damaged::bad_shape(slug, &data, &recover));
    }
    let (notes, settings) = read_entry_words_full(&mut data, field_notes);
    let d = data.as_object_mut().unwrap();
    if d.get("like").and_then(|l| l.as_str()).map(|l| super::new::base_word(l) == "none").unwrap_or(false) {
        d.shift_remove("like");
    }
    d.insert("name".into(), Value::String(slug.to_string()));
    if let Some(problem) = settings_problem(&data, skip) {
        if let Some(refusal) = super::damaged::problem_refusal(cwd, slug, &data, &problem, skip, &recover) {
            return Err(refusal);
        }
    }
    let out = theme_data_of(&data, settings, notes);
    // What its colors come from as saved, for a palette kept as saved.
    super::palette::note_saved_colors(cwd, slug, &data);
    Ok(out)
}

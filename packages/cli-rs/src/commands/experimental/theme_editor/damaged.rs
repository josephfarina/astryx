//! `loadTheme`'s refusals of a damaged settings file (`_settings.mjs`): a
//! file that is not JSON or not a settings object, an entry whose mode,
//! source, scope or `only` means nothing, values the editor no longer
//! accepts, a damaged mode or base, a setting listed twice. Each says what
//! to run: the undo or set that fixes it, a step back, or `new` again.

use super::compile::js::{js_str, json, sf, Obj};
use super::compile::saved::{key_of, value_problem};
use super::err::{aerr, Fail};
use super::jsr;
use super::load::{entry_damage, settings_problem, settings_shape_ok, Skip};
use super::settings::theme_files;
use super::tables::{self, P};
use crate::cli::command::Suggestion;
use crate::discovery::package_manager::quote_command_argument;
use crate::json::Value;
use std::path::Path;

const MODES: [&str; 3] = ["both", "light-only", "dark-only"];

fn sugg(name: String, reason: &str) -> Suggestion {
    Suggestion { name, reason: Some(reason.to_string()) }
}

fn typo_near(a: &str, b: &str) -> bool {
    crate::commands::experimental::theme::normal::typo_near(a, b)
}

/// `nearOne(t, list)`.
fn near_one(t: &str, list: &[String]) -> Option<String> {
    let hits: Vec<&String> = list.iter().filter(|x| typo_near(t, x)).collect();
    if hits.len() == 1 {
        Some(hits[0].clone())
    } else {
        None
    }
}

/// `String(v ?? '')`.
fn text_of(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    }
}

/// `modeMeant(data)`.
fn mode_meant(data: &Value) -> String {
    let typed = jsr::replace(r"[\s_]+", "g", &jsr::trim(&text_of(data.get("mode"))).to_lowercase(), "-");
    if MODES.contains(&typed.as_str()) {
        return typed;
    }
    if let Some(one) = super::normal::mode_word(&typed) {
        return format!("{one}-only");
    }
    let modes: Vec<String> = MODES.iter().map(|m| m.to_string()).collect();
    (if typed.is_empty() { None } else { near_one(&typed, &modes) }).unwrap_or(typed)
}

/// `likeMeant(data)`.
fn like_meant(data: &Value) -> String {
    let typed = super::new::base_word(&text_of(data.get("like")));
    let like = tables::like();
    if like.contains(&typed) || typed == "none" {
        return typed;
    }
    (if typed.is_empty() { None } else { near_one(&typed, like) }).unwrap_or(typed)
}

/// `fieldsMeant(data)`: the mode and the base a damaged file meant.
pub fn fields_meant(data: &Value) -> (String, String) {
    (mode_meant(data), like_meant(data))
}

/// `builtOnBase(cwd, slug)`.
pub fn built_on_base(cwd: &Path, slug: &str) -> Option<String> {
    let f = theme_files(cwd, slug);
    let like = tables::like();
    let header = std::fs::read_to_string(&f.settings_ts).ok().and_then(|t| jsr::exec(r"\/\/ Built on @astryxdesign\/theme-([a-z0-9-]+) ", "", &t)).and_then(|m| m[1].clone());
    let steps = super::load::read_history(cwd, &f.history).unwrap_or_default();
    let stepped = steps.last().and_then(|s| super::load::settings_json(s)).and_then(|d| d.get("like").and_then(|l| l.as_str()).map(String::from));
    [header, stepped].into_iter().flatten().find(|b| like.contains(b))
}

/// `remakeLines(cwd, slug)`: the base it is made again on, and the lines.
pub fn remake_lines(cwd: &Path, slug: &str) -> (Option<String>, Vec<String>) {
    let f = theme_files(cwd, slug);
    let saved = std::fs::read_to_string(&f.settings).ok().and_then(|t| super::load::settings_json(&t));
    let typed = saved.as_ref().filter(|d| d.get("like").map(|l| l.is_string()).unwrap_or(false)).map(like_meant);
    let like = tables::like();
    let base = [typed, built_on_base(cwd, slug)].into_iter().flatten().find(|b| like.contains(b));
    let lines = match &base {
        Some(b) => super::settings::on_built_in(cwd, b, &format!("{P} new {slug} --like {b}")),
        None => vec![format!("{P} new {slug}")],
    };
    (base, lines)
}

/// `settingsRemade(data)`: whether `new` makes the theme again over the
/// file (its entries are not all readable even read as every command reads
/// them).
fn settings_remade(data: Option<&Value>) -> bool {
    let Some(data) = data else { return true };
    let mut copy = data.clone();
    super::load::top_field_names_pub(&mut copy);
    super::load::read_typed_entries_pub(&mut copy, &mut vec![]);
    !settings_entries_ok(&copy)
}

/// `settingsEntriesOk(data)`.
fn settings_entries_ok(data: &Value) -> bool {
    settings_shape_ok(data)
        && data["settings"].as_array().unwrap().iter().all(|s| {
            s.as_object().map(|o| o.get("thing").map(|t| t.is_string()).unwrap_or(false) && o.contains_key("value") && matches!(sf(o, "source"), Some("dial") | Some("token") | Some("property"))).unwrap_or(false)
        })
}

/// `scopeFlags(x)`.
fn scope_flags(x: &Obj) -> Vec<String> {
    let mut out = vec![];
    let truthy = |k: &str| super::compile::js::truthy(x, k);
    if truthy("on") || sf(x, "on") == Some("") {
        out.push(format!("--on {}", quote_command_argument(&js_str(x.get("on")))));
    }
    for k in ["when", "state", "mode"] {
        if truthy(k) {
            out.push(format!("--{k} {}", quote_command_argument(&js_str(x.get(k)))));
        }
    }
    if truthy("only") {
        out.push("--only".into());
    }
    out
}

/// `undoArgs(x)`.
pub fn undo_args(x: &Obj) -> String {
    let mut out = vec![quote_command_argument(&js_str(x.get("thing")))];
    if sf(x, "thing") == Some("headings") && sf(x, "axis") == Some("tracking") {
        out.push("tracking".into());
    }
    out.extend(scope_flags(x));
    out.join(" ")
}

/// `setArgs(x, value)`.
pub fn set_args(x: &Obj, value: &str) -> String {
    let mut out = vec![quote_command_argument(&js_str(x.get("thing"))), quote_command_argument(value)];
    out.extend(scope_flags(x));
    out.join(" ")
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

fn entries(data: &Value) -> Vec<Value> {
    data.get("settings").and_then(|s| s.as_array()).cloned().unwrap_or_default()
}

fn is_entry(s: &Value) -> Option<&Obj> {
    s.as_object().filter(|o| o.get("thing").map(|t| t.is_string()).unwrap_or(false))
}

/// `badSettings(data)`.
fn bad_settings(data: &Value) -> Vec<Obj> {
    let list = entries(data);
    list.iter().filter_map(is_entry).filter(|s| entry_problem(s, &list).is_some()).cloned().collect()
}

/// `damagedUndo(s)`.
fn damaged_undo(s: &Obj) -> Obj {
    let damage = entry_damage(s);
    let mut out = s.clone();
    for (k, d) in [("mode", "mode"), ("only", "only"), ("when", "when"), ("state", "state")] {
        if damage == Some(d) {
            out.shift_remove(k);
        }
    }
    if damage == Some("on") {
        out.insert("on".into(), Value::String(String::new()));
    }
    out
}

/// `damagedEntry(data, problem)`.
fn damaged_entry(data: &Value, problem: &str) -> Option<Obj> {
    entries(data).iter().filter_map(|s| s.as_object()).find(|s| {
        let thing = js_str(s.get("thing"));
        let d = entry_damage(s);
        (d == Some("source")
            && ((matches!(s.get("source"), Some(Value::String(x)) if !x.is_empty()) && problem.starts_with(&format!("{thing} has source ")))
                || (matches!(s.get("source"), None | Some(Value::Null)) || sf(s, "source") == Some("")) && problem.starts_with(&format!("{thing} has no source "))))
            || (d == Some("mode") && problem.starts_with(&format!("{thing} has mode ")))
            || (matches!(d, Some("on") | Some("when") | Some("state")) && (problem.starts_with(&format!("{thing} has a {} that is not text", d.unwrap())) || problem.starts_with(&format!("{thing} is set on \"\""))))
            || (d == Some("only") && (problem.starts_with(&format!("{thing} has only ")) || problem.contains(" has only, which is for one member")))
    }).cloned()
}

/// `vibrancyMeant(dial, v)`.
fn vibrancy_meant(dial: &str, v: &str) -> String {
    if dial != "vibrancy" {
        return v.to_string();
    }
    let Some(m) = jsr::exec(r"^(\d*\.?\d+)\s*(%?)$", "", &super::gate::comma_numbers(jsr::trim(v), false)) else { return v.to_string() };
    let n: f64 = m[1].as_deref().unwrap_or("").parse().unwrap_or(f64::NAN);
    let scaled = if m[2].as_deref().unwrap_or("").is_empty() && n > 0.0 && n < 1.0 { n * 100.0 } else { n };
    if scaled <= 100.0 {
        crate::json::js_number_to_string((scaled + 0.5).floor())
    } else {
        v.to_string()
    }
}

/// `cleanDialValue(dial, value)`.
fn clean_dial_value(dial: &str, value: &str) -> String {
    let read = super::normal::normalize_entry(dial, Some(value)).value.unwrap_or_default();
    let s = jsr::trim(&read).to_string();
    let s = jsr::replace(&format!(r"^{}\s*[:=]\s*", dial.replace('-', r"\-")), "i", &s, "");
    let s = jsr::replace(r"\s*!\s*important\s*$", "i", &s, "");
    let s = jsr::replace(r";+\s*$", "", &s, "");
    let s = jsr::replace(r#"^(["'])(.*)\1$"#, "", &s, "$2");
    jsr::trim(&s).to_lowercase()
}

/// The dial value an entry holds, cleaned as typed input is, when the dial
/// takes it.
fn cleaned(s: &Obj) -> Option<String> {
    let thing = js_str(s.get("thing"));
    match (tables::dial(&thing), s.get("value")) {
        (Some(_), Some(Value::String(v))) => Some(vibrancy_meant(&thing, &clean_dial_value(&thing, v))),
        _ => None,
    }
}

/// What `savedFieldRepairs` gives.
struct FieldFix {
    values: Vec<String>,
    uninstalled: Option<String>,
    reads_as: Option<String>,
    run: Vec<Suggestion>,
}

/// `savedFieldRepairs(data, cwd, slug, field)`.
fn saved_field_repairs(data: &Value, cwd: &Path, slug: &str, field: &str) -> FieldFix {
    let like = tables::like();
    let (mode, base) = (mode_meant(data), like_meant(data));
    let values: Vec<String> = if field == "mode" {
        if MODES.contains(&mode.as_str()) {
            vec![mode.clone()]
        } else {
            MODES.iter().map(|m| m.to_string()).collect()
        }
    } else if like.contains(&base) {
        vec![base.clone()]
    } else {
        match built_on_base(cwd, slug) {
            Some(b) => vec![b],
            None => like.iter().filter(|x| super::project::base_installed(cwd, x)).cloned().collect(),
        }
    };
    let uninstalled = if field == "base" && values.len() == 1 && like.contains(&values[0]) && !super::project::base_installed(cwd, &values[0]) { Some(values[0].clone()) } else { None };
    let reads_as = if field == "mode" {
        if MODES.contains(&mode.as_str()) { Some(mode) } else { None }
    } else if like.contains(&base) {
        Some(base)
    } else {
        None
    };
    let run = if values.is_empty() {
        vec![sugg(format!("{P} how {field}"), "do this instead")]
    } else {
        values
            .iter()
            .flat_map(|v| {
                if field == "base" && like.contains(v) {
                    super::new::on_built_in_steps_pub(cwd, v, &format!("{P} set {slug} base {v}"))
                } else {
                    vec![sugg(format!("{P} set {slug} {field} {v}"), "do this instead")]
                }
            })
            .collect()
    };
    FieldFix { values, uninstalled, reads_as, run }
}

/// `savedFieldText(slug, data, field, fix)`.
fn saved_field_text(slug: &str, data: &Value, field: &str, fix: &FieldFix) -> String {
    let file = format!("themes/{slug}/{slug}.settings.json");
    let saved = js_str(data.get(if field == "mode" { "mode" } else { "like" }));
    if let Some(u) = &fix.uninstalled {
        format!("{file}: base \"{saved}\" reads as {u}, which this project has not installed. Install it, then set the base again. Nothing was changed.")
    } else if let Some(r) = &fix.reads_as {
        format!("{file}: {field} \"{saved}\" reads as {r}. Set it again, so the file says so. Nothing was changed.")
    } else {
        format!("{file}: {field} \"{saved}\" is no value the editor reads, and a change never drops it. Set it again. Nothing was changed.")
    }
}

/// `duplicated(data)`: the first setting listed more than once, with its
/// values in order.
fn duplicated(data: &Value) -> Option<(Obj, Vec<Value>)> {
    let mut by_key: Vec<(String, Vec<Obj>)> = vec![];
    for s in entries(data) {
        let Some(o) = is_entry(&s) else { continue };
        let k = key_of(o);
        match by_key.iter_mut().find(|(x, _)| *x == k) {
            Some((_, l)) => l.push(o.clone()),
            None => by_key.push((k, vec![o.clone()])),
        }
    }
    by_key.into_iter().find(|(_, l)| l.len() > 1).map(|(_, l)| {
        let mut values: Vec<Value> = vec![];
        for x in &l {
            let v = x.get("value").cloned().unwrap_or(Value::Null);
            if !values.contains(&v) {
                values.push(v);
            }
        }
        (l[0].clone(), values)
    })
}

/// How a damaged file is recovered: its text and lines.
pub struct Recover {
    pub steps: usize,
    pub remake_text: String,
    pub remake_run: Vec<Suggestion>,
    pub text: String,
    pub run: Vec<Suggestion>,
}

/// The step back or the `new` again a damaged file is offered.
pub fn recover_of(cwd: &Path, slug: &str, data: Option<&Value>, steps: usize) -> Recover {
    let (base, lines) = remake_lines(cwd, slug);
    let remake_text = format!(
        "make the theme again with {}, which keeps the damaged file beside it and every file of yours{}",
        lines.last().cloned().unwrap_or_default(),
        match &base {
            Some(b) => format!(", on {b}, the base it was built on"),
            None => ", on no base (the base it was built on cannot be read)".into(),
        }
    );
    let remake_run: Vec<Suggestion> = lines.iter().map(|n| sugg(n.clone(), "do this instead")).collect();
    let (text, run) = if steps > 0 {
        (format!(", or step back to the settings before the last change with {P} undo {slug} (the last change is then lost)"), vec![sugg(format!("{P} undo {slug}"), "do this instead")])
    } else if settings_remade(data) {
        (format!("; or {remake_text}"), remake_run.clone())
    } else {
        (String::new(), vec![])
    };
    Recover { steps, remake_text, remake_run, text, run }
}

/// The file is not JSON.
pub fn not_json(slug: &str, r: &Recover) -> Fail {
    aerr(format!("themes/{slug}/{slug}.settings.json is not valid JSON. Fix it by hand{}.", r.text), r.run.clone(), "ERR_THEME_INVALID")
}

/// The file is JSON of the wrong shape.
pub fn bad_shape(slug: &str, data: &Value, r: &Recover) -> Fail {
    let mut run: Vec<Suggestion> = r.run.iter().filter(|x| !jsr::test(" new ", "", &x.name)).cloned().collect();
    run.extend(r.remake_run.clone());
    aerr(
        format!(
            "themes/{slug}/{slug}.settings.json is damaged: {}. Fix it by hand{} or {}. Nothing was changed.",
            settings_problem(data, &Skip::None).unwrap_or_else(|| "it is not a settings object".into()),
            if r.steps > 0 { format!(", step back to the settings before the last change with {P} undo {slug},") } else { String::new() },
            r.remake_text
        ),
        run,
        "ERR_THEME_INVALID",
    )
}

/// The refusal of a file whose checks name a problem (`settingsProblem`),
/// after its entries are read: None when the command goes on anyway (a
/// change of the one bad setting).
pub fn problem_refusal(cwd: &Path, slug: &str, data: &Value, problem: &str, skip: &Skip, r: &Recover) -> Option<Fail> {
    let steps = r.steps;
    if let Some(d) = damaged_entry(data, problem) {
        let undo = damaged_undo(&d);
        let mut run = vec![sugg(format!("{P} undo {slug} {}", undo_args(&undo)), "do this instead: removes only that setting")];
        if sf(&d, "source") == Some("dial") && matches!(sf(&d, "mode"), Some("light") | Some("dark")) && matches!(d.get("value"), Some(Value::String(_)) | Some(Value::Number(_))) {
            let mut q = d.clone();
            q.shift_remove("mode");
            run.push(sugg(format!("{P} set {slug} {}", set_args(&q, &js_str(d.get("value")))), "then this, once the undo above has removed that setting: a dial is the same in light and dark"));
        }
        if steps > 0 {
            run.push(sugg(format!("{P} undo {slug}"), "or step back to the settings before the last change (the last change is then lost)"));
        }
        set_damaged(Some(d), false);
        return Some(aerr(
            format!(
                "themes/{slug}/{slug}.settings.json: {problem}. Remove that setting with {P} undo {slug} {}; nothing else needs to change{}. Nothing was changed.",
                undo_args(&undo),
                if steps > 0 { format!(", or step back to the settings before the last change with {P} undo {slug} (the last change is then lost)") } else { String::new() }
            ),
            run,
            "ERR_THEME_INVALID",
        ));
    }
    let listed_twice = problem.contains(" is listed twice (");
    let all = if !listed_twice { bad_settings(data) } else { vec![] };
    let without = |data: &Value| -> Value {
        let mut d = data.clone();
        let kept: Vec<Value> = entries(data).into_iter().filter(|s| !s.as_object().map(|o| all.contains(o)).unwrap_or(false)).collect();
        d.as_object_mut().unwrap().insert("settings".into(), Value::Array(kept));
        d
    };
    let clean_without = !all.is_empty() && settings_problem(&without(data), &Skip::None).is_none();
    if !matches!(skip, Skip::None) && all.iter().any(|s| super::load::skips(s, skip)) && settings_problem(&without(data), &Skip::None).is_none() {
        return None;
    }
    if clean_without && all.len() > 1 {
        let list = entries(data);
        let named: Vec<String> = all.iter().take(6).map(|s| entry_problem(s, &list).unwrap_or_default()).collect();
        return Some(aerr(
            format!(
                "themes/{slug}/{slug}.settings.json holds {} settings the editor no longer accepts: {}{}. Remove or change each; nothing else needs to change. Nothing was changed.",
                all.len(),
                named.join("; "),
                if all.len() > 6 { format!("; and {} more", all.len() - 6) } else { String::new() }
            ),
            all.iter().take(6).map(|s| sugg(format!("{P} undo {slug} {}", undo_args(s)), "do this instead")).collect(),
            "ERR_THEME_INVALID",
        ));
    }
    let like = tables::like();
    let mode_bad = jsr::test(r#"^(it has no mode|mode ")"#, "", problem) && !data.get("mode").and_then(|m| m.as_str()).map(|m| MODES.contains(&m)).unwrap_or(false);
    let base_bad = jsr::test(r#"^base ""#, "", problem) && data.get("like").map(|l| !l.is_null() && !l.as_str().map(|x| like.iter().any(|y| y == x)).unwrap_or(false)).unwrap_or(false);
    let field_broken = mode_bad || base_bad;
    let list = entries(data);
    let bad_setting = || list.iter().filter_map(is_entry).find(|s| entry_problem(s, &list).is_some()).cloned();
    let bad = if !field_broken && !listed_twice { bad_setting() } else { None };
    if let Some(bad) = bad.filter(|b| settings_problem(data, &Skip::Thing(&js_str(b.get("thing")))).as_deref() != Some(problem)) {
        let thing = js_str(bad.get("thing"));
        let vibrancy_acts = thing != "vibrancy" || list.iter().any(|x| x.as_object().map(|x| sf(x, "source") == Some("dial") && sf(x, "thing").map(|t| tables::palette_dials().iter().any(|d| d == t)).unwrap_or(false)).unwrap_or(false));
        let meant = cleaned(&bad).filter(|c| Some(&Value::String(c.clone())) != bad.get("value") && vibrancy_acts && {
            let mut q = bad.clone();
            q.insert("value".into(), Value::String(c.clone()));
            value_problem(&q).is_none()
        });
        // (The JS reads each entry's source here unguarded: an entry that is
        // null before a color dial ends that command with a TypeError.)
        if thing == "vibrancy" {
            for x in &list {
                match x.as_object() {
                    None if x.is_null() => return Some(Fail::NotCloned("experimental theme editor: a settings list with a null entry beside a lone vibrancy (the JS stops with a TypeError)".into())),
                    Some(o) if o != &bad && sf(o, "source") == Some("dial") && sf(o, "thing").map(|t| tables::palette_dials().iter().any(|d| d == t)).unwrap_or(false) => break,
                    _ => {}
                }
            }
        }
        let lone_vibrancy = thing == "vibrancy" && !list.iter().any(|x| x.as_object().map(|x| x != &bad && sf(x, "source") == Some("dial") && sf(x, "thing").map(|t| tables::palette_dials().iter().any(|d| d == t)).unwrap_or(false)).unwrap_or(false));
        let example = if lone_vibrancy { None } else { meant.clone() };
        let mut run = vec![sugg(format!("{P} undo {slug} {}", undo_args(&bad)), "do this instead")];
        if let Some(ex) = example.filter(|_| thing != "mode" && thing != "base") {
            run.push(sugg(format!("{P} set {slug} {}", set_args(&bad, &ex)), if meant.is_some() { "or set the value it holds, cleaned" } else { "or give it a value it takes" }));
        }
        set_damaged(Some(bad.clone()), true);
        return Some(aerr(
            format!(
                "themes/{slug}/{slug}.settings.json: {problem}{}. Remove or change that setting; nothing else needs to change. Nothing was changed.",
                if value_problem(&bad).is_some() { ", a value the editor no longer accepts" } else { "" }
            ),
            run,
            "ERR_THEME_INVALID",
        ));
    }
    let damaged_field = if jsr::test(r#"^(it has no mode|mode ")"#, "", problem) {
        Some("mode")
    } else if jsr::test(r#"^base ""#, "", problem) {
        Some("base")
    } else {
        None
    };
    let field_fix = damaged_field.map(|f| saved_field_repairs(data, cwd, slug, f));
    if let (Some(fix), Some(also)) = (field_fix.as_ref(), field_fix.as_ref().and_then(|_| bad_setting())) {
        let thing = js_str(also.get("thing"));
        let meant = cleaned(&also).filter(|c| Some(&Value::String(c.clone())) != also.get("value") && thing != "mode" && thing != "base" && {
            let mut q = also.clone();
            q.insert("value".into(), Value::String(c.clone()));
            value_problem(&q).is_none()
        });
        let field = damaged_field.unwrap();
        let field_value = if fix.values.len() == 1 { Some(fix.values[0].clone()) } else { None };
        let mut run = vec![];
        if let Some(m) = &meant {
            run.push(sugg(format!("{P} set {slug} {}", set_args(&also, m)), "do this instead: set the value it holds, cleaned"));
        }
        run.push(sugg(format!("{P} undo {slug} {}", undo_args(&also)), if meant.is_some() { "or remove that setting" } else { "do this instead" }));
        return Some(aerr(
            format!(
                "themes/{slug}/{slug}.settings.json: {problem}, and {}. Fix that setting first: {}{}. Nothing was changed.",
                settings_problem(data, &Skip::Thing(&thing)).unwrap_or_else(|| format!("{thing} \"{}\" is not a value it takes", js_str(also.get("value")))),
                if meant.is_some() { "either command below does" } else { "the command below does" },
                match field_value {
                    Some(v) => format!(", and saves the {field} as {v}"),
                    None => format!("; then set the {field} again"),
                }
            ),
            run,
            "ERR_THEME_INVALID",
        ));
    }
    let twice = if listed_twice { duplicated(data) } else { None };
    if let Some(fix) = field_fix.as_ref().filter(|f| f.uninstalled.is_some() || f.reads_as.is_some()) {
        return Some(aerr(saved_field_text(slug, data, damaged_field.unwrap(), fix), fix.run.clone(), "ERR_THEME_INVALID"));
    }
    let message = format!(
        "themes/{slug}/{slug}.settings.json: {problem}. {}. Nothing was changed.",
        if field_fix.is_some() {
            "Set it again".to_string()
        } else if twice.is_some() {
            format!("Set it to one of its values or undo it, or fix it by hand{}", r.text)
        } else {
            format!("Fix it by hand{}", r.text)
        }
    );
    let run = if let Some(fix) = field_fix {
        fix.run
    } else if let Some((setting, values)) = twice {
        let mut run: Vec<Suggestion> = values
            .iter()
            .filter_map(|v| v.as_str())
            .filter(|v| {
                let mut q = setting.clone();
                q.insert("value".into(), Value::String(v.to_string()));
                value_problem(&q).is_none()
            })
            .take(2)
            .map(|v| sugg(format!("{P} set {slug} {}", set_args(&setting, v)), &format!("keep {v}")))
            .collect();
        run.push(sugg(format!("{P} undo {slug} {}", undo_args(&setting)), "remove both"));
        run.extend(r.run.clone());
        run
    } else {
        r.run.clone()
    };
    Some(aerr(message, run, "ERR_THEME_INVALID"))
}

thread_local! {
    /// The entry a refusal of a damaged file names (`{damaged}` on the JS
    /// error), and whether the refusal is about its saved value
    /// (`aboutSaved`).
    static DAMAGED: std::cell::RefCell<Option<(Obj, bool)>> = const { std::cell::RefCell::new(None) };
}

fn set_damaged(entry: Option<Obj>, about_saved: bool) {
    DAMAGED.with(|d| *d.borrow_mut() = entry.map(|e| (e, about_saved)));
}

/// The entry the last refusal of a damaged file named, and whether it is
/// about its saved value.
pub fn last_damaged() -> Option<(Obj, bool)> {
    DAMAGED.with(|d| d.borrow().clone())
}

/// The entry the last refusal of a damaged file named (as
/// [`last_damaged`]), forgotten once read, so a later refusal of another
/// kind never carries it.
pub fn take_damaged() -> Option<(Obj, bool)> {
    DAMAGED.with(|d| d.borrow_mut().take())
}

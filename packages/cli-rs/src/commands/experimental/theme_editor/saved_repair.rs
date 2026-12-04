//! `savedDamageRefusal` (`_edit.mjs`): a refusal about what the settings
//! file holds, as every command gives it: its lines checked against the
//! file as written (`vetLoadRefusal`), and set's repair for a damaged saved
//! value beside the undo (`withSavedRepair`). The one path for saved damage.

use super::compile::js::{js_str, Obj};
use super::compile::saved::key_of;
use super::edit::{follow_change_line_skip, loaded_for_check, read_set_line, Scope};
use super::err::{not_cloned, Fail, R};
use super::gate::{covers_typed, reads_typed, Line, Reads};
use super::load::{entries_readable, entry_damage, settings_json, Skip};
use super::settings::theme_files;
use super::tables::P;
use crate::json::Value;
use std::path::Path;

/// `savedDamageRefusal(e, slug, cwd)` with no theme loaded: the refusal's
/// lines checked against the file as written, then set's repair for a
/// damaged saved value.
pub fn saved_damage_refusal(e: Fail, slug: &str, cwd: &Path) -> Fail {
    // (The entry the refusal names, read before anything loads the theme
    // again.)
    let damaged = super::damaged::take_damaged();
    let e = vet_load_refusal(e, cwd, slug);
    match with_saved_repair(e, damaged.map(|d| d.0), slug, cwd) {
        Ok(e) | Err(e) => e,
    }
}

/// `savedAsWritten(cwd, slug)`: the settings file as JSON, when its
/// entries can be read.
fn saved_as_written(cwd: &Path, slug: &str) -> Option<Value> {
    let text = std::fs::read_to_string(theme_files(cwd, slug).settings).ok()?;
    let data = settings_json(&text)?;
    entries_readable(&data).then_some(data)
}

/// `vetLoadRefusal(e, cwd, slug)`: a refusal of the settings file with
/// every `set` it suggests checked as set checks it, against the file as
/// written.
fn vet_load_refusal(e: Fail, cwd: &Path, slug: &str) -> Fail {
    if e.code() != Some("ERR_THEME_INVALID") {
        return e;
    }
    let Some(data) = saved_as_written(cwd, slug) else { return e };
    let like = data.get("like").and_then(|l| l.as_str()).map(String::from);
    let ctx = match super::context::context(cwd) {
        Ok(c) => c,
        Err(_) => return e,
    };
    if super::base::base_resolved(&ctx.project, like.as_deref()).is_err() {
        return e;
    }
    let check = super::check::Data {
        mode: js_str(data.get("mode")),
        dials: data.get("settings").and_then(|s| s.as_array()).map(|a| a.iter().map(|x| (js_str(x.get("thing")), js_str(x.get("value")))).collect()).unwrap_or_default(),
        project: Some(ctx.project.clone()),
    };
    match super::new::vet_suggestions(e.clone(), slug, &check) {
        Ok(v) => v,
        Err(Fail::NotCloned(w)) => Fail::NotCloned(w),
        Err(_) => e,
    }
}

/// `savedEntryRead(thing, value)`: a saved entry's thing and value as set
/// reads them typed, and the flags saved inside the value.
fn saved_entry_read(thing: &str, value: &str) -> (String, String, Vec<(String, String)>) {
    let entry = super::normal::normalize_entry(thing, Some(value));
    let mut t = entry.thing.clone();
    let mut v = entry.value.clone().unwrap_or_default();
    if super::jsr::trim(&v).is_empty() {
        if let Some(m) = super::jsr::exec(r"^\s*(\S+)\s+(.+?)\s*$", "", &t) {
            t = m[1].clone().unwrap_or_default();
            v = m[2].clone().unwrap_or_default();
        }
    }
    let mut scope: Vec<(String, String)> = vec![];
    v = super::jsr::trim(&super::jsr::replace_fn(r"\s+--(on|when|state|mode)(?:\s+|=)(\S+)", "g", &v, |g| {
        let flag = g[1].unwrap_or("").to_string();
        let word = g[2].unwrap_or("").to_string();
        match scope.iter_mut().find(|(k, _)| *k == flag) {
            Some(e) => e.1 = word,
            None => scope.push((flag, word)),
        }
        String::new()
    }))
    .to_string();
    (t, v, scope)
}

fn absent(v: Option<&Value>) -> bool {
    v.map(|x| x.is_null()).unwrap_or(true)
}

/// `withSavedRepair(e, slug, cwd)`: a refusal of a saved entry whose value
/// the editor no longer accepts, with the repair `set` offers for that
/// value as typed beside the undo.
fn with_saved_repair(e: Fail, bad: Option<Obj>, slug: &str, cwd: &Path) -> R<Fail> {
    let (Fail::A(a), Some(bad)) = (&e, bad) else { return Ok(e) };
    let saved = match bad.get("value") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) if n.as_f64().map(|f| f.is_finite()).unwrap_or(false) => crate::json::js_number_to_string(n.as_f64().unwrap()),
        _ => return Ok(e),
    };
    let bad_thing = js_str(bad.get("thing"));
    if ["mode", "base"].contains(&bad_thing.as_str()) {
        return Ok(e);
    }
    let (thing, saved, scope) = saved_entry_read(&bad_thing, &saved);
    let mut scoped = bad.clone();
    for (k, v) in scope {
        if absent(scoped.get(&k)) {
            scoped.insert(k, Value::String(v));
        }
    }
    // A scope saved empty names no scope; one that is not text is damage,
    // never read as a flag.
    let mut dropped_scope = false;
    for k in ["on", "when", "state", "mode"] {
        if let Some(v) = scoped.get(k).filter(|v| !v.is_null()) {
            let text = v.as_str();
            if text.map(|t| super::jsr::trim(t).is_empty()).unwrap_or(true) {
                dropped_scope |= text.is_none();
                scoped.shift_remove(k);
            }
        }
    }
    let mut with_thing = scoped.clone();
    with_thing.insert("thing".into(), Value::String(thing.clone()));
    let line = format!("{P} set {slug} {}", super::damaged::set_args(&with_thing, &saved));
    // An entry whose own mode, source or `only` means nothing stops the
    // theme from loading at all: it is read as removed while its value is
    // checked, as its undo removes it.
    let without = Skip::Entry(&bad, entry_damage(&bad).is_some());
    let Some((data, ctx)) = loaded_for_check(cwd, slug, &without)? else { return Ok(e) };
    // With a damaged scope left out, a line on the scope another saved
    // entry holds would replace that entry: only the undo is offered.
    let mut keyed = with_thing.clone();
    keyed.insert("value".into(), Value::String(saved.clone()));
    if dropped_scope && data.settings.iter().any(|x| key_of(&x.fields) == key_of(&keyed)) {
        return Ok(e);
    }
    let flags = Scope {
        on: scoped.get("on").and_then(|v| v.as_str()).map(String::from),
        when: scoped.get("when").and_then(|v| v.as_str()).map(String::from),
        state: scoped.get("state").and_then(|v| v.as_str()).map(String::from),
        mode: scoped.get("mode").and_then(|v| v.as_str()).map(String::from),
        only: false,
    };
    let lines: Vec<String> = match super::follow::check_line(&ctx, slug, &data, &thing, &saved, &flags, true, false) {
        Ok(_) => vec![line],
        Err(Fail::A(x)) => x.suggestions.iter().map(|y| y.name.clone()).filter(|n| n.starts_with(&format!("{P} set {slug} "))).collect(),
        Err(other) => return Err(other),
    };
    let mut working: Vec<String> = vec![];
    for l in &lines {
        let followed = follow_change_line_skip("set", slug, l, cwd, &without)?;
        if followed.why.is_none() {
            working.push(followed.line);
        }
    }
    let reads: Vec<Reads> = working
        .iter()
        .map(|l| match read_set_line(l, slug) {
            Some(r) => reads_typed(&Line { offered: &r.value, typed: &saved, thing: &r.thing, typed_thing: &thing, ..Default::default() }),
            None => Reads::No,
        })
        .collect();
    let covered = covers_typed(&reads, &saved, &thing, &[]);
    let kept: Vec<&String> = working.iter().zip(reads.iter()).filter(|(_, r)| r.is_whole() || (matches!(r, Reads::At(_) | Reads::OneOf(_)) && covered)).map(|(l, _)| l).collect();
    if kept.is_empty() {
        return Ok(e);
    }
    // A set line the refusal already offers (the value cleaned) stands.
    if a.suggestions.iter().any(|x| x.name.starts_with(&format!("{P} set {slug} "))) {
        return Ok(e);
    }
    let Fail::A(mut a) = e else { return Ok(e) };
    let list = a.suggestions.clone();
    let at = list.iter().position(|x| x.name.starts_with(&format!("{P} undo {slug} ")));
    let mut steps: Vec<crate::cli::command::Suggestion> = vec![];
    for name in kept {
        let read = read_set_line(name, slug);
        let target: Option<Obj> = read.as_ref().map(|r| {
            let mut t = Obj::new();
            t.insert("thing".into(), Value::String(r.thing.clone()));
            if r.thing == "headings" {
                let tracking = super::tables::data()["headingTracking"].get(r.value.to_lowercase().as_str()).is_some();
                t.insert("axis".into(), Value::String(if tracking { "tracking" } else { "weight" }.into()));
            }
            for (k, v) in [("on", &r.flags.on), ("when", &r.flags.when), ("state", &r.flags.state)] {
                if let Some(v) = v {
                    t.insert(k.into(), Value::String(v.clone()));
                }
            }
            if let Some(m) = r.flags.mode.as_ref().filter(|m| *m == "light" || *m == "dark") {
                t.insert("mode".into(), Value::String(m.clone()));
            }
            t
        });
        let (alone_ok, passes) = match &target {
            Some(t) => {
                let skip = Skip::Entry(t, false);
                let alone = follow_change_line_skip("set", slug, name, cwd, &skip)?;
                let passes = match loaded_for_check(cwd, slug, &skip)? {
                    Some((d, c)) => super::stored::stored_none(&c, slug, &d, super::stored::Skip::Scoped(&super::types::Setting::new(t.clone())))?,
                    None => false,
                };
                (alone.why.is_none() && alone.line == *name, passes)
            }
            None => (false, false),
        };
        let reason = if passes && alone_ok {
            "or set the value it holds, as set reads it"
        } else if at.is_some() {
            "then this, once the undo above has removed that setting"
        } else {
            "then this, once that setting is removed"
        };
        steps.push(crate::cli::command::Suggestion { name: name.clone(), reason: Some(reason.into()) });
    }
    let cut = at.map(|i| i + 1).unwrap_or(0);
    let mut out: Vec<crate::cli::command::Suggestion> = list[..cut].to_vec();
    out.extend(steps);
    out.extend(list[cut..].iter().cloned());
    a.suggestions = out;
    Ok(Fail::A(a))
}

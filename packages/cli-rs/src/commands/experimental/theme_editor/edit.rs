//! Port of the change commands in `_edit.mjs` (`themeEditSet`,
//! `themeEditUndo`, `themeEditShow`) and the checks every offered line
//! passes (`followChangeLine`, `checkedChangeLine`, `checkedShowLines`,
//! `_vet.mjs`, `_set-line.mjs`). The refusals before a theme loads are
//! cloned; a theme that loads is not yet.

use super::err::{not_cloned, refuse, sugg, Extra, Fail, R};
use super::jsr;
use super::names::*;
use super::normal::normalize_entry;
use super::project::require_project;
use super::settings::{edited_themes, exists, load_theme, theme_files};
use super::tables::{self, P};
use crate::cli::command::Suggestion;
use crate::discovery::package_manager::quote_command_argument;
use crate::json::Value;
use std::path::Path;

/// The scope flags of a change (`ChangeOptions`).
#[derive(Debug, Clone, Default)]
pub struct Scope {
    pub on: Option<String>,
    pub when: Option<String>,
    pub state: Option<String>,
    pub mode: Option<String>,
    pub only: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ChangeOptions {
    pub scope: Scope,
    pub png: bool,
}

fn flag_words(sc: &Scope) -> Vec<String> {
    let mut v = Vec::new();
    for (k, x) in [("on", &sc.on), ("when", &sc.when), ("state", &sc.state), ("mode", &sc.mode)] {
        if let Some(x) = x {
            v.push(format!("--{k}"));
            v.push(x.clone());
        }
    }
    v
}

/// `splitCommand(line)`: a printed command's arguments, as a POSIX shell
/// reads them; None when a quote does not close.
pub fn split_command(line: &str) -> Option<Vec<String>> {
    let c: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '\'' {
            let end = c[i + 1..].iter().position(|x| *x == '\'')? + i + 1;
            cur.extend(&c[i + 1..end]);
            has = true;
            i = end;
        } else if ch == '"' {
            let mut j = i + 1;
            while j < c.len() && c[j] != '"' {
                if c[j] == '\\' && j + 1 < c.len() {
                    j += 1;
                }
                cur.push(c[j]);
                j += 1;
            }
            if j >= c.len() {
                return None;
            }
            has = true;
            i = j;
        } else if ch == '\\' && i + 1 < c.len() {
            cur.push(c[i + 1]);
            has = true;
            i += 1;
        } else if jsr::is_ws(ch) {
            if has {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
            has = false;
        } else {
            cur.push(ch);
            has = true;
        }
        i += 1;
    }
    if has {
        out.push(cur);
    }
    Some(out)
}

/// A printed `set` line, read (`readSetLine`).
#[derive(Debug, Clone)]
pub struct SetLine {
    pub thing: String,
    pub value: String,
    pub flags: Scope,
}

/// `readSetLine(name, slug)`.
pub fn read_set_line(name: &str, slug: &str) -> Option<SetLine> {
    let prefix = format!("{P} set {slug} ");
    let rest = name.strip_prefix(&prefix)?;
    if jsr::test(r"<[^>]*>|…", "", rest) {
        return None;
    }
    let args = split_command(rest)?;
    if args.is_empty() {
        return None;
    }
    let mut pos: Vec<String> = Vec::new();
    let mut flags = Scope::default();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let m = jsr::exec(r"^--([a-z]+)(?:=(.*))?$", "", a);
        match m {
            Some(m) if !pos.is_empty() && matches!(m[1].as_deref(), Some("on" | "when" | "state" | "mode" | "only")) => {
                let k = m[1].clone().unwrap();
                if k == "only" {
                    flags.only = true;
                    i += 1;
                    continue;
                }
                let v = match &m[2] {
                    Some(v) => v.clone(),
                    None => {
                        i += 1;
                        args.get(i)?.clone()
                    }
                };
                match k.as_str() {
                    "on" => flags.on = Some(v),
                    "when" => flags.when = Some(v),
                    "state" => flags.state = Some(v),
                    _ => flags.mode = Some(v),
                }
            }
            Some(m) if !pos.is_empty() => {
                if m[1].as_deref() != Some("png") {
                    return None;
                }
            }
            _ => pos.push(a.clone()),
        }
        i += 1;
    }
    if pos.len() > 2 || pos.is_empty() {
        return None;
    }
    Some(SetLine { thing: pos[0].clone(), value: pos.get(1).cloned().unwrap_or_default(), flags })
}

/// What following a line found (`followLine`'s result).
pub struct Followed {
    pub line: String,
    pub why: Option<String>,
    pub next: Vec<Suggestion>,
}

/// `loadedForCheck(cwd, slug)`: the theme and its context with the base
/// read, or None when the theme does not load (a refusal).
pub(crate) fn loaded_for_check(cwd: &Path, slug: &str, skip: &super::load::Skip) -> R<Option<(super::types::ThemeData, super::context::Ctx)>> {
    let loaded = (|| -> R<(super::types::ThemeData, super::context::Ctx)> {
        let data = super::settings::load_theme_skip(cwd, slug, skip)?;
        let ctx = super::context::context(cwd)?;
        let base = super::base::base_resolved(&ctx.project, data.like.as_deref())?;
        ctx.run.borrow_mut().base = Some(base);
        Ok((data, ctx))
    })();
    match loaded {
        Ok(x) => Ok(Some(x)),
        Err(Fail::A(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// `followChangeLine(sub, slug, line, cwd)`.
pub fn follow_change_line(sub: &str, slug: &str, line: &str, cwd: &Path) -> R<Followed> {
    follow_change_line_skip(sub, slug, line, cwd, &super::load::Skip::None)
}

/// `followChangeLine(sub, slug, line, cwd, skip)`: with the setting `skip`
/// names left out as the theme is read.
pub fn follow_change_line_skip(sub: &str, slug: &str, line: &str, cwd: &Path, skip: &super::load::Skip) -> R<Followed> {
    match loaded_for_check(cwd, slug, skip)? {
        // A line for a theme this command never made cannot run; a theme
        // whose file does not read is checked by the command itself.
        None => Ok(Followed {
            line: line.to_string(),
            why: if slug_ok(slug) && exists(&theme_files(cwd, slug).settings) { None } else { Some(format!("there is no theme \"{slug}\" made by this command")) },
            next: vec![],
        }),
        Some((data, ctx)) => super::follow::follow_line(line, |now| super::follow::change_line_refusal(sub, slug, now, &ctx, &data, cwd), |name| super::follow::repair_gate(sub, slug, line, name)),
    }
}

/// `readyLines(followed, reason)`.
fn ready_lines(followed: &Followed, reason: &str) -> Vec<Suggestion> {
    if followed.why.is_none() {
        return vec![sugg(followed.line.clone(), reason)];
    }
    let at = followed.next.iter().position(|x| x.name == followed.line);
    match at {
        Some(at) if at > 0 => {
            let mut v: Vec<Suggestion> = followed.next[..at].to_vec();
            v.push(sugg(followed.line.clone(), format!("then {}", jsr::replace("^do this instead: ", "", reason, ""))));
            v
        }
        _ => vec![],
    }
}

/// `checkedChangeLine(sub, line, cwd)`.
pub fn checked_change_line(sub: &str, line: &str, cwd: &Path) -> R<Option<String>> {
    let head = format!("{P} {sub} ");
    let Some(rest) = line.strip_prefix(&head) else { return Ok(None) };
    let Some(slug) = split_command(rest).and_then(|w| w.into_iter().next()) else { return Ok(None) };
    let followed = follow_change_line(sub, &slug, line, cwd)?;
    if followed.why.is_none() {
        return Ok(Some(followed.line));
    }
    let read = if sub == "set" { read_set_line(line, &slug) } else { None };
    let Some(read) = read.filter(|r| !r.value.is_empty() && maybe_swapped(&r.thing, &r.value)) else { return Ok(None) };
    let swapped = swapped_lines(&slug, &read.thing, &read.value, &read.flags, cwd)?;
    Ok(match swapped {
        Some(s) if s.len() == 1 => Some(s[0].name.clone()),
        _ => None,
    })
}

/// `maybeSwapped(thing, value)`.
pub fn maybe_swapped(thing: &str, value: &str) -> bool {
    let t = jsr::trim(thing).to_lowercase();
    jsr::test(r"^(--)?[a-z][a-z0-9-]*(?: [a-z][a-z0-9-]*){0,2}$", "i", jsr::trim(value)) && !tables::is_dial(&t) && !t.starts_with("--")
}

/// `swappedLines(slug, thing, value, options)`.
fn swapped_lines(slug: &str, thing: &str, value: &str, sc: &Scope, cwd: &Path) -> R<Option<Vec<Suggestion>>> {
    if !slug_ok(slug) {
        return Ok(None);
    }
    let mut words = vec![value.to_string(), thing.to_string()];
    words.extend(flag_words(sc));
    let line = format!("{P} set {slug} {}{}", words.iter().map(|w| quote_command_argument(w)).collect::<Vec<_>>().join(" "), if sc.only { " --only" } else { "" });
    let followed = follow_change_line("set", slug, &line, cwd)?;
    let read = read_set_line(&followed.line, slug);
    let Some(read) = read else { return Ok(None) };
    let lines = ready_lines(&followed, &format!("do this instead: {} is the setting and {thing} its value", read.thing));
    // (The gate below only keeps or drops these lines: with none, there is
    // nothing to gate.)
    if lines.is_empty() {
        return Ok(None);
    }
    not_cloned("experimental theme editor: the swapped setting and value line's gate")
}

/// `checkedShowLines(line)`.
pub fn checked_show_lines(line: &str) -> Vec<Suggestion> {
    let head = format!("{P} show ");
    let Some(rest) = line.strip_prefix(&head) else { return vec![] };
    let Some(words) = split_command(rest).filter(|w| !w.is_empty()) else { return vec![] };
    let theme = &words[0];
    let rest = &words[1..];
    let at = rest.iter().position(|w| w == "--section");
    let section = at.and_then(|a| rest.get(a + 1).cloned());
    let others: Vec<String> = rest.iter().enumerate().filter(|(j, _)| at.map(|a| *j != a && *j != a + 1).unwrap_or(true)).map(|(_, w)| quote_command_argument(w)).collect();
    let others = others.join(" ");
    match check_section(section.as_deref(), theme, &if others.is_empty() { String::new() } else { format!(" {others}") }) {
        Ok(_) => vec![sugg(line, "do this instead")],
        Err(Fail::A(e)) => e.suggestions,
        Err(_) => vec![],
    }
}

/// `checkSection(section, theme, rest)`.
pub fn check_section(section: Option<&str>, theme: &str, rest: &str) -> R<Option<String>> {
    let groups = tables::showcase_groups();
    let eaten = match section {
        Some(sec) if jsr::test(r"^--[a-z][a-z-]*$", "", jsr::trim(sec)) => format!(" {}", jsr::trim(sec)),
        _ => String::new(),
    };
    let show = format!("{P} show {theme}{rest}{}", if rest.contains(&eaten) { "" } else { &eaten });
    if section == Some("") {
        return Err(refuse(
            "ERR_MISSING_ARGUMENT",
            &format!("--section was given no value; it takes {}, and show with no --section makes the whole sheet.", groups.join(", ")),
            Extra::run([show]),
        ));
    }
    let s = section.map(|x| x.to_lowercase());
    if let Some(sv) = &s {
        if !groups.contains(sv) {
            let near: Vec<String> = groups.iter().filter(|g| typo_near(sv, g)).cloned().collect();
            let run = if near.len() == 1 { format!("{show} --section {}", near[0]) } else { show.clone() };
            return Err(refuse(
                "ERR_INVALID_ARGUMENT",
                &format!("--section takes {}, not \"{}\"{}.", groups.join(", "), section.unwrap(), if near.is_empty() { "; show with no --section makes the whole sheet" } else { "" }),
                Extra { did_you_mean: near, ..Extra::run([run]) },
            ));
        }
    }
    Ok(s)
}

/// `themeEditSet(theme, thing, value, options)` at the project root.
pub fn theme_edit_set(cwd: &Path, theme: &str, thing: &str, value: &str, o: &ChangeOptions) -> R<Value> {
    match change("set", theme, thing, Some(value), o, cwd) {
        Ok(v) => Ok(v),
        Err(Fail::A(e)) => {
            let e = swapped_order(Fail::A(e), "set", &[theme, thing, value], &o.scope, cwd)?;
            let e = swapped_thing_value(e, theme, thing, Some(value), &o.scope, cwd)?;
            Err(theme_left_out(e, theme, thing, Some(value), &o.scope, cwd)?)
        }
        Err(e) => Err(e),
    }
}

/// `change(sub, slug, thing, value, options)`.
fn change(sub: &str, slug: &str, thing: &str, value: Option<&str>, o: &ChangeOptions, cwd: &Path) -> R<Value> {
    let blank = value.map(|v| v.is_empty()).unwrap_or(true);
    let object_text = if blank {
        if jsr::test(r"^\s*(\[\s*)?\{[\s\S]*\}(\s*\])?\s*$", "", thing) {
            Some(thing.to_string())
        } else if jsr::test(r#"^\s*(["'])[^"']+\1\s*:[\s\S]*,"#, "", thing) {
            Some(format!("{{{}}}", jsr::replace(",$", "", jsr::trim(thing), "")))
        } else {
            None
        }
    } else if jsr::test(r#"^\s*(\[\s*)?\{?\s*["']"#, "", thing) && jsr::test(r#"["']\s*:"#, "", value.unwrap_or("")) {
        Some(format!("{thing}:{}", value.unwrap_or("")))
    } else {
        None
    };
    let pasted_lines: Vec<String> = if object_text.is_none() && blank {
        jsr::split(r"\r?\n", "", thing).iter().map(|l| jsr::trim(&jsr::replace(";$", "", jsr::trim(l), "")).to_string()).filter(|l| !l.is_empty()).collect()
    } else {
        vec![]
    };
    if pasted_lines.len() > 1
        && pasted_lines.iter().all(|l| {
            let r = normalize_entry(l, None);
            r.pasted && !jsr::trim(r.value.as_deref().unwrap_or("")).is_empty()
        })
    {
        return not_cloned("experimental theme editor: several settings pasted one a line");
    }
    if let Some(ot) = &object_text {
        if jsr::test(r"^\s*[\[{][\s,;]*[\]}]\s*$", "", ot) {
            return Err(refuse(
                "ERR_MISSING_ARGUMENT",
                &format!("The pasted {} holds no setting: name the thing to change.", if jsr::trim(ot).starts_with('[') { "list" } else { "object" }),
                Extra::run([format!("{P} how --list dials"), format!("{P} {sub} --help")]),
            ));
        }
        return not_cloned("experimental theme editor: a pasted object of settings");
    }
    let typed_thing = thing.to_string();
    let typed_value: Option<String> = value.map(String::from);
    let mut thing = thing.to_string();
    let mut value: Option<String> = value.map(String::from);
    if sub == "undo" && blank && !jsr::test(r",|\s(?:and|&)\s", "i", &thing) && !normalize_entry(&thing, None).pasted {
        if let Some(pair) = jsr::exec(r"^\s*(\S+)\s+(\S.*?)\s*$", "", &thing) {
            if exists(&theme_files(cwd, slug).settings) {
                return not_cloned("experimental theme editor: an undo of a setting and its value in one word");
            }
            let first = pair[1].clone().unwrap_or_default().to_lowercase();
            if tables::is_dial(&first) || first.starts_with("--") || tables::css_properties().contains(&first) {
                thing = pair[1].clone().unwrap();
                value = pair[2].clone();
            }
        }
    }
    if let Some(v) = &value {
        if jsr::test(r"\s--(mode|state|on|when)\b", "", v) {
            return not_cloned("experimental theme editor: a flag typed inside the value");
        }
    }
    let entry = normalize_entry(&thing, value.as_deref());
    let read_from_text = entry.pasted && !jsr::trim(entry.value.as_deref().unwrap_or("")).is_empty();
    thing = entry.thing.clone();
    value = entry.value.clone();
    if entry.scope.is_some() {
        return not_cloned("experimental theme editor: the scope of a pasted printed line");
    }
    match change_once(sub, slug, &thing, value.as_deref(), o, cwd, &typed_thing) {
        Ok(v) => {
            super::set::take_seen();
            Ok(v)
        }
        Err(Fail::A(e)) => {
            let seen = super::set::take_seen();
            note_refused(cwd, slug, sub, &typed_thing, typed_value.as_deref(), &o.scope);
            let named = e.code == "ERR_UNKNOWN_THEME"
                || (e.code == "ERR_INVALID_ARGUMENT" && e.suggestions.iter().any(|x| x.reason.as_deref() == Some("did you mean") && slug_ok(&x.name) && x.name != slug && exists(&theme_files(cwd, &x.name).settings)));
            if named {
                let near = e.suggestions.iter().find(|x| x.reason.as_deref() == Some("did you mean"));
                if near.map(|n| slug_ok(&n.name)).unwrap_or(false) {
                    return not_cloned("experimental theme editor: the same change on a theme near the name typed");
                }
                return Err(Fail::A(e));
            }
            if exists(&theme_files(cwd, slug).settings) {
                // The refusal of a check, after the theme loaded: its lines
                // vetted against the settings it was checked with
                // (vetSuggestions; withSavedRepair passes it as it is), the
                // typed value carried, and no misplaced entry to lead with
                // in a theme of whole-theme dials.
                let Some((data, like, theme)) = seen else { return not_cloned("experimental theme editor: a refused change of a theme whose settings are saved") };
                let ctx = super::context::context(cwd)?;
                let e = super::new::vet_suggestions_by(Fail::A(e), slug, &|t, v, f| super::check::check_setting(&ctx, slug, &theme, t, Some(v), f, false))?;
                let sv = SavedValues { dials: data.dials.clone(), like, built_on: super::damaged::built_on_base(cwd, slug), mode: Some(data.mode.clone()) };
                return if read_from_text { carry_typed_with(e, sub, &thing, value.as_deref(), Some(&sv)) } else { carry_typed_with(e, sub, &typed_thing, typed_value.as_deref(), Some(&sv)) };
            }
            let e = saved_damage_refusal(Fail::A(e));
            if read_from_text {
                carry_typed(e, sub, &thing, value.as_deref())
            } else {
                carry_typed(e, sub, &typed_thing, typed_value.as_deref())
            }
        }
        Err(e) => Err(e),
    }
}

/// `noteRefused(cwd, slug, command)`: a refused change of a theme that
/// exists is noted, for a later undo to say so.
fn note_refused(cwd: &Path, slug: &str, sub: &str, thing: &str, value: Option<&str>, sc: &Scope) {
    if !slug_ok(slug) || !exists(&theme_files(cwd, slug).settings) {
        return;
    }
    let Some(root) = super::adapter::theme_cache_root(cwd) else { return };
    let mut words = vec![format!("{} {sub} {slug}", P.trim_start_matches("astryx "))];
    for w in [Some(thing), value].into_iter().flatten().filter(|w| !w.is_empty()) {
        words.push(quote_command_argument(w));
    }
    for (k, v) in [("on", &sc.on), ("when", &sc.when), ("state", &sc.state), ("mode", &sc.mode)] {
        if let Some(v) = v.as_ref().filter(|v| !v.is_empty()) {
            words.push(format!("--{k} {v}"));
        }
    }
    if sc.only {
        words.push("--only".into());
    }
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0);
    let mut m = crate::json::Map::new();
    m.insert("at".into(), crate::json::num(at));
    m.insert("command".into(), Value::String(words.join(" ")));
    let file = root.join("refused").join(format!("{slug}.json"));
    let _ = std::fs::create_dir_all(root.join("refused"));
    let _ = std::fs::write(file, crate::json::stringify(&Value::Object(m), 0));
}

/// `carryTyped(e, sub, slug, thing, typed, data)`: every set line a
/// refusal offers carries the value typed.
fn carry_typed(e: Fail, sub: &str, thing: &str, typed: Option<&str>) -> R<Value> {
    carry_typed_with(e, sub, thing, typed, None)
}

/// The saved values a refusal's set lines may carry (`carryTyped`'s
/// `saved`): each setting's values, the base (the file's and the one the
/// module was built on) and the mode.
pub struct SavedValues {
    pub dials: Vec<(String, String)>,
    pub like: Option<String>,
    pub built_on: Option<String>,
    pub mode: Option<String>,
}

/// `carryTyped(e, sub, slug, thing, typed, data, cwd)`: every set line a
/// refusal offers carries the value typed (or a saved one), through the
/// gate; the rest are dropped, and a refusal left with no line that works
/// offers how.
fn carry_typed_with(e: Fail, sub: &str, thing: &str, typed: Option<&str>, saved: Option<&SavedValues>) -> R<Value> {
    let Fail::A(mut a) = e else { return Err(e) };
    let Some(typed) = typed else { return Err(Fail::A(a)) };
    if sub != "set" || a.suggestions.is_empty() {
        return Err(Fail::A(a));
    }
    let head = r"^.* set \S+ (?:'([^']+)'|(\S+)) (?:'((?:[^']|'\\'')*)'|(\S+))";
    let typed_text = if !jsr::trim(typed).is_empty() { typed.to_string() } else { thing.to_string() };
    let mut map: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    if let Some(sv) = saved {
        for (k, v) in &sv.dials {
            map.entry(k.clone()).or_default().push(v.clone());
        }
        map.insert("base".into(), [sv.like.clone(), sv.built_on.clone()].into_iter().flatten().filter(|b| !b.is_empty()).collect());
        if let Some(m) = sv.mode.clone().filter(|m| !m.is_empty()) {
            map.insert("mode".into(), vec![m]);
        }
    } else {
        map.insert("base".into(), vec![]);
    }
    let unquote = |t: &str| jsr::replace(r"^'(.*)'$", "", t, "$1");
    let offered_of = |name: &str| -> Option<String> { jsr::exec(head, "", name).map(|m| m[3].clone().or(m[4].clone()).unwrap_or_default()) };
    let reads: Vec<Option<super::gate::Reads>> = a
        .suggestions
        .iter()
        .map(|x| {
            let m = jsr::exec(head, "", &x.name)?;
            let offered = m[3].clone().or(m[4].clone()).unwrap_or_default();
            let line_thing = unquote(&m[1].clone().or(m[2].clone()).unwrap_or_default());
            let mode = jsr::exec(r" --mode (light|dark)\b", "", &x.name).and_then(|m| m[1].clone()).unwrap_or_default();
            let on = jsr::exec(r" --on '?([a-z][a-z0-9-]*)", "", &x.name).and_then(|m| m[1].clone());
            let state = jsr::exec(r" --state '?([a-z][a-z0-9-]*)", "", &x.name).and_then(|m| m[1].clone());
            Some(super::gate::reads_typed(&super::gate::Line { offered: &offered, typed: &typed_text, thing: &line_thing, typed_thing: thing, saved: Some(&map), mode: &mode, on: on.as_deref(), state: state.as_deref() }))
        })
        .collect();
    let read_list: Vec<super::gate::Reads> = reads.iter().map(|r| r.clone().unwrap_or(super::gate::Reads::Whole)).collect();
    let offered: Vec<Option<String>> = a.suggestions.iter().map(|x| offered_of(&x.name)).collect();
    let covered = super::gate::covers_typed(&read_list, &typed_text, thing, &offered);
    let mut dropped: Vec<String> = vec![];
    let mut lines: Vec<Suggestion> = vec![];
    for (x, r) in a.suggestions.iter().zip(reads.iter()) {
        let keep = match r {
            None | Some(super::gate::Reads::Whole) => true,
            Some(super::gate::Reads::No) => false,
            Some(_) => covered,
        };
        if keep {
            lines.push(x.clone());
        } else if let Some(o) = offered_of(&x.name) {
            dropped.push(o.to_lowercase());
        }
    }
    let kept: Vec<Suggestion> = lines.into_iter().filter(|x| !(x.reason.as_deref() == Some("did you mean") && dropped.contains(&x.name.to_lowercase()))).collect();
    let runnable = kept.iter().any(|x| x.reason.as_deref() != Some("did you mean") && !jsr::test(r" --help$", "", &x.name));
    if kept.len() == a.suggestions.len() && runnable {
        return Err(Fail::A(a));
    }
    a.suggestions = if runnable {
        kept
    } else {
        let mut k: Vec<Suggestion> = kept.into_iter().filter(|x| !jsr::test(r" --help$", "", &x.name)).collect();
        k.push(if !jsr::trim(thing).is_empty() { sugg(format!("{P} how {}", quote_command_argument(thing)), "what it takes") } else { sugg(format!("{P} how --list dials"), "the settings it takes") });
        k
    };
    Err(Fail::A(a))
}

/// `changeOnce`, up to the theme's load.
fn change_once(sub: &str, slug: &str, thing: &str, value: Option<&str>, o: &ChangeOptions, cwd: &Path, _typed_thing: &str) -> R<Value> {
    require_project(cwd)?;
    let sc = &o.scope;
    let scoped = sc.on.is_some() || sc.when.is_some() || sc.state.is_some() || sc.mode.is_some() || sc.only;
    if super::set::takes(thing, scoped, cwd, slug) {
        return super::set::change_dial(sub, cwd, slug, thing, value, o.png);
    }
    if super::set::takes_part(thing, sc, cwd, slug) {
        return super::set::change_setting(sub, cwd, slug, thing, value, o.png, sc);
    }
    // A whole-theme setting given --mode (a color token for one mode) or
    // --only: the one change path, past the checks.
    if (sc.mode.is_some() || sc.only) && sc.on.is_none() && sc.when.is_none() && sc.state.is_none() && super::set::takes(thing, false, cwd, slug) {
        if sc.only && sub == "set" {
            return super::set::check_with_mode(cwd, slug, thing, value, sc);
        }
        return super::set::change_setting(sub, cwd, slug, thing, value, o.png, sc);
    }
    load_theme(cwd, slug)?;
    not_cloned("experimental theme editor: a change to a theme that loads")
}

/// `swappedOrder(e, sub, words, options)`.
fn swapped_order(e: Fail, sub: &str, words: &[&str], sc: &Scope, cwd: &Path) -> R<Fail> {
    let Fail::A(a) = &e else { return Ok(e) };
    if a.code != "ERR_INVALID_ARGUMENT" && a.code != "ERR_UNKNOWN_THEME" {
        return Ok(e);
    }
    let first = words.first().copied().unwrap_or("");
    if slug_ok(first) && exists(&theme_files(cwd, first).settings) {
        return Ok(e);
    }
    let mut rest: Vec<String> = words.iter().skip(1).map(|w| w.to_string()).collect();
    if let Some(m) = jsr::exec(r"^--?theme(?:=(.*))?$", "i", first) {
        if let Some(t) = m[1].clone().filter(|t| !t.is_empty()) {
            rest.insert(0, t);
        }
    }
    if !rest.iter().any(|w| slug_ok(w) && exists(&theme_files(cwd, w).settings)) {
        return Ok(e);
    }
    let _ = sub;
    let _ = sc;
    not_cloned("experimental theme editor: the theme typed after the setting")
}

/// `swappedThingValue(e, slug, thing, value, options)`.
fn swapped_thing_value(e: Fail, slug: &str, thing: &str, value: Option<&str>, sc: &Scope, cwd: &Path) -> R<Fail> {
    let mut thing = thing.to_string();
    let mut value: Option<String> = value.map(String::from);
    let mut sc = sc.clone();
    if value.as_deref().map(|v| jsr::trim(v).is_empty()).unwrap_or(true) {
        let entry = normalize_entry(&thing, value.as_deref());
        if entry.pasted || entry.thing != jsr::trim(&thing) {
            thing = entry.thing.clone();
            value = entry.value.clone();
            if let Some(s) = &entry.scope {
                if s.on.is_some() && sc.on.is_none() {
                    sc.on = s.on.clone();
                }
                if s.only && !sc.only {
                    sc.only = true;
                }
                if s.when.is_some() && sc.when.is_none() {
                    sc.when = s.when.clone();
                }
                if s.state.is_some() && sc.state.is_none() {
                    sc.state = s.state.clone();
                }
                if s.mode.is_some() && sc.mode.is_none() {
                    sc.mode = s.mode.clone();
                }
            }
        }
    }
    let Fail::A(a) = &e else { return Ok(e) };
    let Some(v) = value.as_deref().filter(|v| !v.is_empty()) else { return Ok(e) };
    if !(a.code == "ERR_THEME_UNKNOWN_THING" || (tables::is_dial(&jsr::trim(v).to_lowercase()) && a.code == "ERR_THEME_BAD_VALUE") || maybe_swapped(&thing, v)) {
        return Ok(e);
    }
    let swapped = swapped_lines(slug, &thing, v, &sc, cwd)?;
    if swapped.is_none() {
        return Ok(e);
    }
    not_cloned("experimental theme editor: a set with its setting and value in the other order")
}

/// `themeLeftOut(e, word, thing, value, options)`.
fn theme_left_out(e: Fail, word: &str, _thing: &str, _value: Option<&str>, _sc: &Scope, cwd: &Path) -> R<Fail> {
    let Fail::A(a) = &e else { return Ok(e) };
    if !(names_setting(word) || a.code == "ERR_UNKNOWN_THEME") {
        return Ok(e);
    }
    let themes = match edited_themes(cwd) {
        Ok(t) => t,
        Err(Fail::A(_)) => return Ok(e),
        Err(x) => return Err(x),
    };
    if themes.len() != 1 || themes.iter().any(|t| t == word) {
        return Ok(e);
    }
    not_cloned("experimental theme editor: the set on the one theme here")
}

/// `themeEditShow(theme, options)` at the project root (without --on).
pub fn theme_edit_show(cwd: &Path, theme: &str, png: bool, section: Option<&str>, read_only: bool) -> R<Value> {
    super::show::theme_edit_show(cwd, theme, png, section, read_only)
}

/// `savedDamageRefusal(e, slug, cwd)` for a refusal before the theme
/// loads: only a damaged saved entry gets more, which these refusals are not.
pub(crate) fn saved_damage_refusal(e: Fail) -> Fail {
    match &e {
        Fail::A(a) if a.code == "ERR_THEME_INVALID" => Fail::NotCloned("experimental theme editor: a damaged settings file's repair".into()),
        _ => e,
    }
}

/// `savedDamageRefusal(e, slug, cwd)` for a refusal of the theme's
/// settings file as it loads (`saved_repair`).
pub(crate) fn saved_damage_refusal_at(e: Fail, slug: &str, cwd: &Path) -> Fail {
    super::saved_repair::saved_damage_refusal(e, slug, cwd)
}

/// `themeEditShow` with `--on`: one part's resolved values.
pub fn theme_edit_show_on(cwd: &Path, theme: &str, on: &str, png: bool, section: Option<&str>) -> R<Value> {
    require_project(cwd)?;
    if png || section.is_some() {
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &format!(
                "--on looks up what one part shows and writes nothing; --png and --section are for the pages show writes, so drop {}.",
                if png && section.is_some() {
                    "them"
                } else if png {
                    "--png"
                } else {
                    "--section"
                }
            ),
            Extra::run([format!("{P} show {theme} --on {on}")]),
        ));
    }
    theme_part_values(cwd, theme, on)
}

/// `themePartValues(cwd, name, part)`: what one part of a theme shows.
fn theme_part_values(cwd: &Path, name: &str, part: &str) -> R<Value> {
    let ctx = super::context::context(cwd)?;
    let key = part.trim().to_lowercase();
    let families = super::tables::families();
    if let Some(members) = families.get(&key) {
        if ctx.project.target(&key).is_none() {
            return Err(super::err::aerr(
                format!("{key} is a group; --on takes one part of it: {}.", members.join(", ")),
                members.iter().take(3).map(|m| super::err::sugg(format!("{P} show {name} --on {m}"), "one part")).collect(),
                "ERR_INVALID_ARGUMENT",
            ));
        }
    }
    if ctx.project.target(&key).is_none() {
        return Err(super::err::aerr(
            format!("No part named \"{part}\". --on takes a part, as `{P} how --list parts` lists them."),
            vec![super::err::sugg(format!("{P} how --list parts"), "every part")],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    if let Some(why) = &ctx.unchecked {
        return Err(super::err::aerr(
            format!("What {key} reads cannot be worked out here: {why}"),
            vec![super::err::sugg("astryx doctor".to_string(), "see why")],
            "ERR_RENDER_FAILED",
        ));
    }
    super::partvalues::part_values_of(&ctx, cwd, name, &key)
}

/// The undo's options (`ThemeEditUndoOptions`).
#[derive(Debug, Clone, Default)]
pub struct UndoOptions {
    pub change: ChangeOptions,
    pub thing: Option<String>,
    pub value: Option<String>,
}

/// `themeEditUndo(theme, options)` at the project root.
pub fn theme_edit_undo(cwd: &Path, theme: &str, o: &UndoOptions) -> R<Value> {
    match undo_theme(cwd, theme, o) {
        Ok(v) => Ok(v),
        Err(Fail::A(mut e)) => {
            if e.code == "ERR_INVALID_ARGUMENT" || e.code == "ERR_UNKNOWN_THEME" {
                let show_of = |x: &Suggestion| -> Option<String> { x.name.strip_prefix(&format!("{P} show ")).filter(|r| !jsr::test(r"\s", "", r)).map(String::from) };
                let setting_name = names_setting_as_typed(theme);
                let shows: Vec<&Suggestion> = e.suggestions.iter().filter(|x| show_of(x).is_some()).collect();
                let listed = jsr::test(r"[,;|]", "", theme);
                let near = if shows.len() == 1 && !setting_name && !listed { shows.into_iter().find(|x| show_of(x).map(|n| n != theme && slug_ok(&n) && exists(&theme_files(cwd, &n).settings)).unwrap_or(false)) } else { None };
                if near.is_some() {
                    return not_cloned("experimental theme editor: the same undo on a theme near the name typed");
                }
                let first_word = jsr::split(r#"[\s:=,;|"]+"#, "", &jsr::replace(r#"^\{\s*"?"#, "", jsr::trim(theme), ""))[0].clone();
                let word = if first_word != jsr::trim(theme) && names_setting(&first_word) { first_word } else { theme.to_string() };
                let mut held = held_setting_undos(cwd, &word)?;
                let typed_all: String = [Some(theme.to_string()), o.thing.clone(), o.value.clone()].into_iter().flatten().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
                if held.is_empty() && typed_all != theme && jsr::test(",$", "", jsr::trim(theme)) {
                    held = held_setting_undos(cwd, &typed_all)?;
                }
                let as_setting = !held.is_empty() || setting_name;
                let mut next: Vec<Suggestion> = held.clone();
                for x in &e.suggestions {
                    let keep_new = !x.name.starts_with(&format!("{P} new ")) || (x.name == format!("{P} new {theme}") && slug_ok(theme) && theme_files(cwd, theme).dir.exists());
                    if !keep_new || (as_setting && x.name == format!("{P} show {theme}")) {
                        continue;
                    }
                    let mut x = x.clone();
                    if let Some(n) = show_of(&x) {
                        if setting_name && held.is_empty() {
                            x.reason = Some(format!("do this instead: no theme here holds {theme}; see what {n} sets"));
                        }
                    }
                    next.push(x);
                }
                e.suggestions = next;
                if e.suggestions.is_empty() {
                    if let Ok(themes) = edited_themes(cwd) {
                        e.suggestions = themes.iter().take(3).map(|n| sugg(format!("{P} show {n}"), format!("do this instead: see what {n} sets"))).collect();
                    }
                }
            }
            let words: Vec<&str> = [Some(theme), o.thing.as_deref(), o.value.as_deref()].into_iter().map(|w| w.unwrap_or("")).collect();
            Err(swapped_order(Fail::A(e), "undo", &words, &o.change.scope, cwd)?)
        }
        Err(e) => Err(e),
    }
}

/// `heldSettingUndos(cwd, word, options)`: none while no theme here loads.
fn held_setting_undos(cwd: &Path, _word: &str) -> R<Vec<Suggestion>> {
    let slugs = match edited_themes(cwd) {
        Ok(s) => s,
        Err(Fail::A(_)) => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    for slug in &slugs {
        match load_theme(cwd, slug) {
            Ok(_) => return not_cloned("experimental theme editor: the undo of a setting a theme here holds"),
            Err(Fail::A(_)) => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(vec![])
}

/// `undoTheme(theme, options)`, up to the theme's load.
fn undo_theme(cwd: &Path, theme: &str, o: &UndoOptions) -> R<Value> {
    let sc = &o.change.scope;
    let thing = o.thing.as_deref();
    if thing == Some("base") || thing == Some("mode") {
        let f = theme_files(cwd, theme);
        if slug_ok(theme) && exists(&f.settings) {
            return not_cloned("experimental theme editor: an undo of base or mode");
        }
        require_project(cwd)?;
        load_theme(cwd, theme)?;
        return not_cloned("experimental theme editor: an undo of base or mode");
    }
    if let Some(t) = thing {
        return change("undo", theme, t, o.value.as_deref(), &o.change, cwd);
    }
    require_project(cwd)?;
    let scoped = [("on", &sc.on), ("when", &sc.when), ("state", &sc.state), ("mode", &sc.mode)].into_iter().find(|(_, v)| v.is_some()).map(|(k, _)| k);
    if (scoped.is_some() || sc.only) && !exists(&theme_files(cwd, theme).settings) {
        load_theme(cwd, theme)?;
    }
    if scoped.is_some() || sc.only {
        return not_cloned("experimental theme editor: an undo scope with no setting");
    }
    super::undo::step_back(cwd, theme, o.change.png)
}

/// `themeEditNew(name, options)` at the project root.
pub fn theme_edit_new(cwd: &Path, name: &str, like: Option<&str>, settings: &[(String, Vec<String>)], png: bool) -> R<Value> {
    if require_project(cwd).is_ok() {
        let settings: super::new::Settings = settings.to_vec();
        return match super::new::new_theme(cwd, name, like, &settings, png, false, false) {
            Ok(v) => v.ok_or_else(|| super::err::Fail::NotCloned("experimental theme editor: a new theme with no answer".into())),
            Err(e) => {
                // Settings typed where the name goes are typed settings too.
                let mut typed: super::new::Settings = vec![];
                if !super::names::slug_ok(name) {
                    if let Some(found) = super::new::dial_settings_in_text(name) {
                        for (k, v) in found {
                            typed.push((k, vec![v]));
                        }
                    }
                }
                for (k, v) in &settings {
                    match typed.iter_mut().find(|(x, _)| x == k) {
                        Some(e) => e.1 = v.clone(),
                        None => typed.push((k.clone(), v.clone())),
                    }
                }
                Err(super::new::vet_new_lines(e, cwd, &typed, like)?)
            }
        };
    }
    match require_project(cwd) {
        // vetNewLines reads the project's context, which a folder with no
        // project has none of: the refusal stands as it is.
        Err(Fail::A(e)) => Err(Fail::A(e)),
        Err(e) => Err(e),
        Ok(()) => not_cloned("experimental theme editor: new in an app"),
    }
}

/// `setLine(slug, thing, value, s, unset)`: a `set` (or `undo`) command for
/// a setting, with its scope, to suggest.
pub fn set_line(slug: &str, thing: &str, value: &str, sc: &Scope, unset: bool) -> String {
    let q = crate::discovery::package_manager::quote_command_argument;
    let mut out = format!("{} {} {slug} {}", super::tables::P, if unset { "undo" } else { "set" }, q(thing));
    if !value.is_empty() {
        out.push_str(&format!(" {}", q(value)));
    }
    for (k, x) in [("on", &sc.on), ("when", &sc.when), ("state", &sc.state), ("mode", &sc.mode)] {
        if let Some(x) = x.as_ref().filter(|x| !x.is_empty()) {
            out.push_str(&format!(" --{k} {x}"));
        }
    }
    if sc.only {
        out.push_str(" --only");
    }
    out
}

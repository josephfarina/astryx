//! Port of `followLine` and `repairGate` (`_vet.mjs`), and of the check
//! `followChangeLine` (`_edit.mjs`) runs on each step of a line for a theme
//! that loads: every `set` or `undo` line a result offers is followed
//! through the repairs its refusals offer before it is shown.

use super::context::Ctx;
use super::edit::{read_set_line, Followed, Scope};
use super::err::{AErr, Fail, R};
use super::settings::theme_files;
use super::tables::P;
use super::types::ThemeData;
use crate::cli::command::Suggestion;
use std::path::Path;

/// `repairGate(sub, slug, line, name)`: whether a line a refusal offers is
/// a repair of the line refused, by the one input gate: the same command
/// and theme, no scope that was not typed, and a value in place of the one
/// typed only as an exact reading of it.
pub fn repair_gate(sub: &str, slug: &str, line: &str, name: &str) -> bool {
    if !name.starts_with(&format!("{P} {sub} {slug} ")) {
        return false;
    }
    let to_set = |l: &str| if sub == "undo" { l.replacen(&format!("{P} undo "), &format!("{P} set "), 1) } else { l.to_string() };
    let (Some(was), Some(next)) = (read_set_line(&to_set(line), slug), read_set_line(&to_set(name), slug)) else { return true };
    let scopes = [(&next.flags.on, &was.flags.on), (&next.flags.when, &was.flags.when), (&next.flags.state, &was.flags.state), (&next.flags.mode, &was.flags.mode)];
    if scopes.iter().any(|(n, w)| n.is_some() && w.is_none()) {
        return false;
    }
    sub == "undo" || next.value == was.value || super::gate::allowed_line(&super::gate::Line { offered: &next.value, typed: &was.value, thing: &next.thing, ..Default::default() })
}

/// `followLine(line, check, isRepair)`: `check` runs the line as its
/// command would (nothing written) and gives None when it runs, else the
/// refusal; the refusal's first repair not yet tried replaces the line,
/// until the line runs or none is offered.
pub fn follow_line(line: &str, mut check: impl FnMut(&str) -> R<Option<AErr>>, is_repair: impl Fn(&str) -> bool) -> R<Followed> {
    let mut tried: Vec<String> = vec![line.to_string()];
    let mut now = line.to_string();
    loop {
        let Some(refused) = check(&now)? else {
            return Ok(Followed { line: now, why: None, next: vec![] });
        };
        // A refusal that offers the line itself after another step (an
        // install) says the line works once that is done.
        let again = refused.suggestions.iter().any(|x| x.name == now);
        let next = if again { None } else { refused.suggestions.iter().find(|x| is_repair(&x.name) && !tried.contains(&x.name)).map(|x| x.name.clone()) };
        let Some(next) = next else {
            return Ok(Followed { line: now, why: Some(super::jsr::replace(r"\s*Nothing was changed\.$", "", &refused.message, "")), next: refused.suggestions.clone() });
        };
        now = next;
        tried.push(now.clone());
    }
}

/// The check `followChangeLine` runs on one step of a line for a theme that
/// loads: None when `set` (or `undo`) takes it, else the refusal.
pub fn change_line_refusal(sub: &str, slug: &str, now: &str, ctx: &Ctx, data: &ThemeData, cwd: &Path) -> R<Option<AErr>> {
    // A step back (`undo <theme>` naming no setting) works only with an
    // earlier change to go back to.
    if sub == "undo" && super::jsr::trim(now) == format!("{P} undo {slug}") {
        return Ok(if super::settings::history_steps(&theme_files(cwd, slug).history)? > 0 {
            None
        } else {
            Some(AErr::with(&format!("{slug} has no earlier change to undo"), vec![Suggestion { name: format!("{P} show {slug}"), reason: Some("see what it sets".into()) }], "ERR_UNKNOWN"))
        });
    }
    let as_set = if sub == "undo" { now.replacen(&format!("{P} undo "), &format!("{P} set "), 1) } else { now.to_string() };
    // A line set does not read fails when followed: never offered as working.
    let Some(read) = read_set_line(&as_set, slug) else {
        return Ok(Some(AErr::with("the line does not read as the command takes it", vec![], "ERR_UNKNOWN")));
    };
    let checked = match check_line(ctx, slug, data, &read.thing, &read.value, &read.flags, sub == "set", sub == "undo") {
        Ok(s) => s,
        Err(Fail::A(e)) => return Ok(Some(e)),
        Err(e) => return Err(e),
    };
    if sub == "undo" {
        let k = super::compile::saved::key_of(&checked);
        if !data.settings.iter().any(|x| super::compile::saved::key_of(&x.fields) == k) {
            let mut shown = checked.clone();
            shown.insert("value".into(), crate::json::Value::String("?".into()));
            let what = super::made::describe(&super::types::Setting::new(shown)).replacen(" = ?", "", 1);
            return Ok(Some(AErr::with(&format!("{slug} does not set {what}"), vec![Suggestion { name: format!("{P} show {slug}"), reason: Some("see what it sets".into()) }], "ERR_UNKNOWN")));
        }
    }
    Ok(None)
}

/// `checkSetting(ctx, slug, structuredClone(data), thing, value, flags,
/// unset)`, with a `set` line's typed box shorthand read as its sides.
pub(crate) fn check_line(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, value: &str, flags: &Scope, _sides: bool, unset: bool) -> R<crate::json::Map<String, crate::json::Value>> {
    let check_data = super::check::Data {
        mode: data.mode.clone(),
        dials: data.settings.iter().map(|x| (x.str("thing").unwrap_or("").to_string(), super::jsv::string(x.fields.get("value")))).collect(),
        project: Some(ctx.project.clone()),
    };
    let f = super::check::Flags { on: flags.on.clone(), when: flags.when.clone(), state: flags.state.clone(), mode: flags.mode.clone(), only: flags.only };
    super::check::check_setting(slug, &check_data, thing, Some(value), &f, unset)
}

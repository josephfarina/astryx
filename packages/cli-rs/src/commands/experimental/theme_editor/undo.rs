//! `undoTheme`'s step back (`_edit.mjs`): the settings before the last
//! change put back from the theme's history, built and saved, with what
//! the step took back.

use super::commit::{commit_theme, CommitOpts};
use super::compile::js::Obj;
use super::compile::saved::{describe, key_of};
use super::err::{not_cloned, refuse, Extra, Fail, R};
use super::settings::theme_files;
use super::tables::P;
use super::types::ThemeData;
use crate::json::{Map, Value};
use std::path::Path;

fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

/// `changeFocus(s)`: the preview page most about a setting.
pub fn change_focus(x: &Obj) -> &'static str {
    if super::compile::js::truthy(x, "on") {
        return "components";
    }
    let thing = super::compile::js::js_str(x.get("thing"));
    if super::tables::palette_dials().iter().any(|d| *d == thing) || thing == "vibrancy" || thing.starts_with("--color-") {
        return "colors";
    }
    "overview"
}

/// `stepTakesBack(after, before)`.
fn step_takes_back(after: &ThemeData, before: &ThemeData) -> Vec<String> {
    let now: Vec<(String, Obj)> = before.settings.iter().map(|x| (key_of(&x.fields), x.fields.clone())).collect();
    let was: Vec<(String, Obj)> = after.settings.iter().map(|x| (key_of(&x.fields), x.fields.clone())).collect();
    fn find<'a>(l: &'a [(String, Obj)], k: &str) -> Option<&'a Obj> {
        l.iter().rev().find(|(x, _)| x == k).map(|(_, o)| o)
    }
    let mut took = vec![];
    let mut seen: Vec<String> = vec![];
    for (k, x) in &was {
        if seen.contains(k) {
            continue;
        }
        seen.push(k.clone());
        let x = find(&was, k).unwrap();
        match find(&now, k) {
            None => took.push(describe(x)),
            Some(back) if back.get("value") != x.get("value") => took.push(format!("{} (back to {})", describe(x), super::compile::js::js_str(back.get("value")))),
            _ => {}
        }
        let _ = x;
    }
    let mut seen_now: Vec<String> = vec![];
    for (k, _) in &now {
        if seen_now.contains(k) {
            continue;
        }
        seen_now.push(k.clone());
        if find(&was, k).is_none() {
            took.push(format!("the removal of {}", describe(find(&now, k).unwrap())));
        }
    }
    let base = |d: &ThemeData| d.like.clone().unwrap_or_else(|| "none".into());
    if base(after) != base(before) {
        took.push(format!("base {} (back to {})", base(after), base(before)));
    }
    if after.mode != before.mode {
        took.push(format!("mode {} (back to {})", after.mode, before.mode));
    }
    took
}

/// Two settings texts that hold the same settings (`lifted` and `built`
/// aside).
fn same_step(a: &str, b: &str) -> bool {
    let (Some(x), Some(y)) = (super::load::settings_json(a), super::load::settings_json(b)) else { return false };
    let norm = |v: Value| -> String {
        let mut o = match v {
            Value::Object(o) => o,
            other => return crate::json::stringify(&other, 0),
        };
        o.insert("lifted".into(), Value::from(0));
        o.insert("built".into(), Value::from(0));
        crate::json::stringify(&Value::Object(o), 0)
    };
    norm(x) == norm(y)
}

/// The settings a step holds, as JSON text of the data.
fn data_text(d: &ThemeData) -> R<String> {
    Ok(crate::json::stringify(&super::writer::saved_form(d)?, 0))
}

/// `undoTheme(theme, options)` with no thing: one step back.
pub fn step_back(cwd: &Path, theme: &str, png: bool) -> R<Value> {
    let f = theme_files(cwd, theme);
    if super::names::slug_ok(theme) {
        super::load::refuse_unreadable_files_pub(cwd, theme)?;
        super::commit::refuse_links(cwd, theme)?;
    }
    let current = match super::settings::load_theme(cwd, theme) {
        Ok(c) => Some(c),
        Err(Fail::A(e)) if e.code == "ERR_THEME_INVALID" => return not_cloned("experimental theme editor: an undo of a damaged theme"),
        Err(e) => return Err(e),
    };
    let refused_since = refused_after(cwd, theme, &f.history);
    let (mut history, dropped) = super::load::read_history_dropped(cwd, &f.history)?;
    if history.is_empty() && dropped > 0 {
        return Err(refuse(
            "ERR_THEME_INVALID",
            &format!("{theme}.history.json is damaged, so there is no step to go back to."),
            Extra {
                fix: Some(format!("move {} out of the theme folder (it is kept as it is): the next change starts a new history, and your settings stay as they are", super::settings::shown(cwd, &f.history))),
                ..Extra::run([format!("{P} show {theme}")])
            },
        ));
    }
    if history.is_empty() {
        return Err(refuse("ERR_THEME_NOTHING_TO_UNDO", &format!("Nothing to undo: {theme} has no earlier change."), Extra::run([format!("{P} show {theme}")])));
    }
    let now_text = std::fs::read_to_string(&f.settings).unwrap_or_default();
    while history.last().map(|h| same_step(h, &now_text)).unwrap_or(false) {
        history.pop();
    }
    if history.is_empty() {
        return Err(refuse("ERR_THEME_NOTHING_TO_UNDO", &format!("Nothing to undo: {theme} has no earlier change (the last step equals the settings now)."), Extra::run([format!("{P} show {theme}")])));
    }
    let ctx = super::context::context(cwd)?;
    if png {
        return not_cloned("experimental theme editor: the pictures a --png takes");
    }
    let prev_text = history.pop().unwrap();
    let Some(mut prev_v) = super::load::settings_json(&prev_text) else { return not_cloned("experimental theme editor: an undo step that is not JSON") };
    let (notes, settings) = super::load::read_as_meant(&mut prev_v, cwd, None);
    if let Some(o) = prev_v.as_object_mut() {
        o.insert("name".into(), s(theme));
    }
    let built = prev_v.as_object_mut().and_then(|o| o.shift_remove("built"));
    let radii = built.as_ref().and_then(|b| b.get("radii")).and_then(|r| r.as_object()).map(|r| {
        let m: Map<String, Value> = r
            .iter()
            .filter(|(k, v)| super::jsr::test(r"^--radius-(element|inner|container|page)$", "", k) && v.as_str().map(|x| super::jsr::test(r"^\d+(\.\d+)?px$", "", x)).unwrap_or(false))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Value::Object(m)
    });
    if built.as_ref().and_then(|b| b.get("stops")).is_some() {
        return not_cloned("experimental theme editor: an undo step that restores the shades a palette kept as saved showed");
    }
    let mut prev = super::load::theme_data_of(&prev_v, settings, notes);
    prev.order.retain(|k| k != "built");
    if super::load::settings_problem(&prev_v, &super::load::Skip::None).is_some() {
        return not_cloned("experimental theme editor: an undo step holding a value the editor no longer accepts");
    }
    super::stored::stored_ok(&ctx, theme, &prev, super::stored::Skip::Thing(""))?;
    let mut steps_left = 0;
    {
        let mut at = data_text(&prev)?;
        for h in history.iter().rev() {
            if !same_step(h, &at) {
                steps_left += 1;
                at = h.clone();
            }
        }
    }
    let committed = commit_theme(&ctx, theme, &mut prev, CommitOpts { history: false, history_after: Some(history.clone()), radii, stops: None })?;
    let mut undone: Vec<String> = if current.is_some() { vec![] } else { vec![format!("the damaged {theme}.settings.json is replaced by the settings before the last change")] };
    let now: Vec<(String, Obj)> = prev.settings.iter().map(|x| (key_of(&x.fields), x.fields.clone())).collect();
    let was: Vec<(String, Obj)> = current.as_ref().map(|c| c.settings.iter().map(|x| (key_of(&x.fields), x.fields.clone())).collect()).unwrap_or_default();
    let last = |l: &Vec<(String, Obj)>, k: &str| l.iter().rev().find(|(x, _)| x == k).map(|(_, o)| o.clone());
    let uniq = |l: &Vec<(String, Obj)>| -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for (k, _) in l {
            if !out.contains(k) {
                out.push(k.clone());
            }
        }
        out
    };
    for k in uniq(&was) {
        let x = last(&was, &k).unwrap();
        match last(&now, &k) {
            None => undone.push(format!("removed {}", describe(&x))),
            Some(back) if back.get("value") != x.get("value") => undone.push(format!("{} is back to {}", describe(&x), super::compile::js::js_str(back.get("value")))),
            _ => {}
        }
    }
    if current.is_some() {
        for k in uniq(&now) {
            if last(&was, &k).is_none() {
                undone.push(format!("put back {}", describe(&last(&now, &k).unwrap())));
            }
        }
    }
    undone.extend(committed.notes.iter().cloned());
    if let Some(c) = &current {
        let base = |d: &ThemeData| d.like.clone().unwrap_or_else(|| "none".into());
        if base(c) != base(&prev) {
            undone.push(format!("base {} is back to {}", base(c), base(&prev)));
        }
        if c.mode != prev.mode {
            return not_cloned("experimental theme editor: an undo that changes the theme's mode (its wiring notes)");
        }
    }
    let mut touched: Vec<&'static str> = vec![];
    for k in uniq(&was) {
        let x = last(&was, &k).unwrap();
        if last(&now, &k).map(|b| b.get("value") != x.get("value")).unwrap_or(true) {
            touched.push(change_focus(&x));
        }
    }
    for k in uniq(&now) {
        if last(&was, &k).is_none() {
            touched.push(change_focus(&last(&now, &k).unwrap()));
        }
    }
    let focus = if touched.contains(&"colors") {
        "colors"
    } else if touched.contains(&"components") {
        "components"
    } else {
        "overview"
    };
    let p = super::made::preview_and_route_pub(&ctx, theme, &prev, png, focus)?;
    let took = match &current {
        Some(c) => step_takes_back(c, &prev),
        None => vec![],
    };
    let undid = match took.len() {
        0 => "the last change".to_string(),
        1 => took[0].clone(),
        n => format!("{n} changes: {}", took.join("; ")),
    };
    let mut next: Option<String> = None;
    {
        let at = data_text(&prev)?;
        for h in history.iter().rev() {
            if !same_step(h, &at) {
                let back = super::load::settings_json(h)
                    .filter(|b| b.get("settings").map(|x| x.is_array()).unwrap_or(false))
                    .map(|mut b| {
                        let (n, st) = super::load::read_entry_words_full(&mut b, vec![]);
                        step_takes_back(&prev, &super::load::theme_data_of(&b, st, n))
                    })
                    .unwrap_or_default();
                if !back.is_empty() {
                    next = Some(format!("the change before this, {}, is next; undo again to take it back too", back.join("; ")));
                }
                break;
            }
        }
    }
    let entries: Vec<Obj> = prev.settings.iter().map(|x| x.fields.clone()).collect();
    let (changed, _) = super::palette::look_collapsed(&committed.changed, &super::palette::derived_status_words(&entries), &super::palette::exact_tokens(&entries));
    let strs = |l: &[String]| Value::Array(l.iter().map(|x| s(x)).collect());
    let mut d = Map::new();
    d.insert("theme".into(), s(theme));
    d.insert("action".into(), s("step"));
    d.insert("undid".into(), s(&undid));
    if let Some(c) = &refused_since {
        d.insert("refusedBefore".into(), s(&format!("the last command ({c}) was refused and changed nothing, so this undid the change before it")));
    }
    d.insert("undone".into(), strs(&undone));
    if let Some(n) = next {
        d.insert("next".into(), s(&n));
    }
    d.insert("settings".into(), Value::from(prev.settings.len()));
    d.insert("stepsLeft".into(), Value::from(steps_left));
    d.insert("changedTokens".into(), strs(&changed));
    d.insert("changedPartTokens".into(), strs(&committed.changed_parts));
    d.insert("problems".into(), strs(&committed.problems));
    d.insert("newProblems".into(), Value::Array(committed.new_problems.iter().map(problem_line).collect()));
    for (k, v) in p {
        d.insert(k, v);
    }
    let mut top = Map::new();
    top.insert("type".into(), s("themeEdit.undo"));
    top.insert("data".into(), Value::Object(d));
    Ok(Value::Object(top))
}

/// `problemLines(list)`: `{problem, fix}`.
pub fn problem_line(x: &super::contrast::ThemeProblem) -> Value {
    let mut m = Map::new();
    m.insert("problem".into(), s(&x.text));
    m.insert("fix".into(), x.fix.clone().map(Value::String).unwrap_or(Value::Null));
    Value::Object(m)
}

/// `refusedAfter(cwd, slug, history)`: the command refused since the last
/// change, when one was.
fn refused_after(cwd: &Path, slug: &str, history: &Path) -> Option<String> {
    let root = super::adapter::theme_cache_root(cwd)?;
    let file = root.join("refused").join(format!("{slug}.json"));
    let note: Value = serde_json::from_str(&std::fs::read_to_string(&file).ok()?).ok()?;
    let at = note.get("at")?.as_f64()?;
    let mt = std::fs::metadata(history).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64() * 1000.0;
    let command = note.get("command")?.as_str()?.to_string();
    if at > mt {
        Some(command)
    } else {
        None
    }
}

/// `storedProblems(ctx, theme, prev)` for the step an undo goes back to:
/// a step of whole-theme dials holds none the checks refuse; any other
/// setting is checked by readers not cloned yet.
pub(crate) fn stored_problems_check(prev: &ThemeData) -> R<()> {
    for x in &prev.settings {
        let dial = x.str("source") == Some("dial") && !super::compile::js::truthy(&x.fields, "on") && !super::compile::js::truthy(&x.fields, "mode") && x.str("thing") != Some("font");
        let clean = x.str("value").map(|v| super::normal::normal_value_text(v) == v).unwrap_or(true);
        if !dial || !clean {
            return not_cloned("experimental theme editor: the checks of a saved token, part property, font or scoped setting (storedProblems)");
        }
    }
    Ok(())
}

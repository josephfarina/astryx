//! `missedParts` with its lines (`_edit.mjs`, `count` false): each part a
//! theme's own changes missed, with why and the one line of `set`s that
//! reaches it, each step followed as `set` checks it (`followChangeLine`)
//! and a status color made one its own contrast check passes
//! (`passingDialValue`). A part one step of which `set` refuses is left out.

use super::{missed_steps, MissedPart};
use crate::commands::experimental::theme_editor::compile::js::{js_str, Obj};
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::err::R;
use crate::commands::experimental::theme_editor::tables::P;
use crate::commands::experimental::theme_editor::types::{Resolved, Setting, ThemeData};
use crate::discovery::package_manager::quote_command_argument;
use crate::json::Value;

/// The color dials a missed line can set (the status colors).
const STATUS_DIALS: [&str; 4] = ["info", "success", "warning", "danger"];

fn field(st: &Obj, k: &str) -> Option<String> {
    st.get(k).filter(|v| crate::commands::experimental::theme_editor::jsv::truthy(Some(v))).map(|v| js_str(Some(v)))
}

/// `passingDialValue(ctx, slug, data, base, step)`: a status color a missed
/// line sets, as one its own contrast check passes: the color asked for,
/// else the nearest the check offers for the dial itself.
pub fn passing_dial_value(ctx: &Ctx, slug: &str, data: &ThemeData, base: &Value, st: &Obj) -> R<String> {
    let thing = js_str(st.get("thing"));
    let value = js_str(st.get("value"));
    if field(st, "on").is_some() || !STATUS_DIALS.contains(&thing.as_str()) {
        return Ok(value);
    }
    // (A palette a newer CLI made is kept as saved: this CLI cannot make it
    // again with another color to see which reads.)
    let cwd = &ctx.project.cwd;
    if crate::commands::experimental::theme_editor::palette::palette_recipe_unknown(cwd, slug) {
        return Ok(value);
    }
    let mut with = data.clone();
    with.settings.retain(|x| !(x.str("source") == Some("dial") && x.str("thing") == Some(thing.as_str()) && !crate::commands::experimental::theme_editor::jsv::truthy(x.fields.get("on"))));
    let mut dial = Obj::new();
    dial.insert("source".into(), Value::String("dial".into()));
    dial.insert("thing".into(), Value::String(thing.clone()));
    dial.insert("value".into(), Value::String(value.clone()));
    with.settings.push(Setting::new(dial));
    // (`{...data, settings}`: a new object, which the loader's notes are not
    // kept for.)
    with.entry_notes = None;
    let tokens = crate::commands::experimental::theme_editor::parts::token_defaults(&ctx.project);
    let pal = crate::commands::experimental::theme_editor::palette::palette_mapping(cwd, slug, &with, base, &tokens)?;
    // (The check's own fix for the dial itself, never one for one mode.)
    let better = crate::commands::experimental::theme_editor::palette::palette_failures(&pal, &thing, &data.modes()).into_iter().find_map(|f| {
        let fix = f.get("fix")?.as_object()?.clone();
        (js_str(fix.get("thing")) == thing && !crate::commands::experimental::theme_editor::jsv::truthy(fix.get("mode")) && fix.get("value").map(|v| v.is_string()).unwrap_or(false)).then(|| js_str(fix.get("value")))
    });
    Ok(better.unwrap_or(value))
}

/// `missedParts(ctx, slug, data, res, base)`: each miss with its line.
pub fn missed_lines(ctx: &Ctx, slug: &str, data: &ThemeData, res: &Resolved, base: &Value) -> R<Vec<MissedPart>> {
    let ordered = missed_steps(ctx, data, res, base)?;
    let mut out = vec![];
    let cwd = ctx.project.cwd.clone();
    for x in ordered {
        let mut lines: Vec<String> = vec![];
        let mut refused = false;
        for st in &x.steps {
            let value = passing_dial_value(ctx, slug, data, base, st)?;
            let opt = |k: &str, flag: &str| field(st, k).map(|v| format!(" --{flag} {v}")).unwrap_or_default();
            let typed = format!(
                "{P} set {slug} {} {}{}{}{}{}{}",
                js_str(st.get("thing")),
                quote_command_argument(&value),
                opt("on", "on"),
                opt("when", "when"),
                opt("state", "state"),
                opt("mode", "mode"),
                if crate::commands::experimental::theme_editor::jsv::truthy(st.get("only")) { " --only" } else { "" }
            );
            let followed = crate::commands::experimental::theme_editor::edit::follow_change_line("set", slug, &typed, &cwd)?;
            if followed.why.is_some() {
                refused = true;
            } else {
                lines.push(followed.line);
            }
        }
        // Only a line set takes: a part none reaches is left out, never
        // given a question that changes nothing.
        if refused || x.steps.is_empty() {
            continue;
        }
        out.push(MissedPart { part: x.part, state: x.state, when: None, why: x.why, line: lines.join(" && ") });
    }
    Ok(out)
}

//! Port of the end of `newTheme` (`_edit.mjs`): the theme built and saved
//! under its `new` marker, its preview made, and the answer.

use super::commit::{commit_new_theme, NEW_MARKER};
use super::context::Ctx;
use super::err::{not_cloned, R};
use super::files;
use super::settings::{shown, theme_files};
use super::types::{Setting, ThemeData};
use crate::json::{Map, Value};

/// `describe(s)`: a setting as one line.
pub fn describe(s: &Setting) -> String {
    let get = |k: &str| s.fields.get(k).filter(|v| super::jsv::truthy(Some(v))).map(|v| super::jsv::string(Some(v)));
    let mode = get("mode");
    let where_ = match get("on") {
        Some(on) => format!(
            " on {on}{}{}{}",
            if get("only").is_some() { " only" } else { "" },
            get("when").map(|w| format!(" when {w}")).unwrap_or_default(),
            get("state").map(|w| format!(" :{w}")).unwrap_or_default()
        ),
        None => match &mode {
            Some(m) => format!(" (whole theme, {m} mode only)"),
            None => " (whole theme)".to_string(),
        },
    };
    let value = match s.fields.get("value") {
        None => "(no value)".to_string(),
        Some(v) => super::jsv::string(Some(v)),
    };
    let tail = match (&mode, get("on")) {
        (Some(m), Some(_)) => format!(" [{m} only]"),
        _ => String::new(),
    };
    format!("{} = {value}{where_}{tail}", super::jsv::string(s.fields.get("thing")))
}

/// `previewAndRoute(ctx, slug, data, png, focus)`, for a change.
pub fn preview_and_route_pub(ctx: &Ctx, slug: &str, data: &ThemeData, png: bool, focus: &str) -> R<Map<String, Value>> {
    preview_and_route(ctx, slug, data, png, focus)
}

/// `previewAndRoute(ctx, slug, data, png, focus, kind)` without its
/// `cutShort`: the preview made after the change, and how to see it.
fn preview_and_route(ctx: &Ctx, slug: &str, data: &ThemeData, png: bool, focus: &str) -> R<Map<String, Value>> {
    let mut p = super::after::preview_after(ctx, slug, data, png)?;
    let cwd = &ctx.project.cwd;
    let wrote = super::writer::take_first_app_copy(cwd, slug)?;
    let stale = super::see::keep_preview_route(ctx, slug)?;
    let not_checked = p.get("notChecked").cloned().unwrap_or(Value::Null);
    let shown_nc = if p.get("preview").map(|v| v.is_null()).unwrap_or(true) {
        if not_checked.is_null() {
            let mut m = Map::new();
            m.insert("code".into(), Value::String("ERR_THEME_NOT_CHECKED".into()));
            m.insert("cause".into(), Value::String("no preview was rendered".into()));
            Some(Value::Object(m))
        } else {
            Some(not_checked)
        }
    } else {
        None
    };
    let pictures: Vec<String> = p.get("pictures").and_then(|x| x.as_array()).map(|a| a.iter().map(|x| super::jsv::string(Some(x))).collect()).unwrap_or_default();
    let picture_problem = if png && pictures.is_empty() { p.get("pictureProblem").and_then(|x| x.as_str()).map(String::from) } else { None };
    let see = super::see::see_line(cwd, slug, focus, shown_nc.as_ref(), picture_problem.as_deref(), &pictures, &stale);
    if p.shift_remove("cutShort").and_then(|c| c.as_array().map(|a| !a.is_empty())).unwrap_or(false) {
        return not_cloned("experimental theme editor: the note on pictures cut short");
    }
    p.insert("previewStale".into(), Value::Array(stale.into_iter().map(Value::String).collect()));
    p.insert("see".into(), Value::String(see));
    if let Some(w) = wrote {
        let mut m = Map::new();
        m.insert("wrote".into(), Value::Array(w.into_iter().map(Value::String).collect()));
        p.insert("appCopy".into(), Value::Object(m));
    }
    for (k, v) in super::writer::app_copy_stale(cwd, slug)? {
        p.insert(k, v);
    }
    Ok(p)
}

/// `newTheme`'s build and answer, every check passed.
pub fn made_theme(ctx: &Ctx, name: &str, data: &mut ThemeData, given: &super::new::Settings, png: bool) -> R<Value> {
    let cwd = ctx.project.cwd.clone();
    let f = theme_files(&cwd, name);
    let dir_made = !f.dir.exists();
    std::fs::create_dir_all(&f.dir).map_err(|e| files::io_fail(&e, &f.dir))?;
    let marker = f.dir.join(NEW_MARKER);
    let started = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    files::write_whole(&marker, format!("{{\"pid\":{},\"started\":{started}}}", crate::host::process::id()))?;
    let r = match commit_new_theme(ctx, name, data) {
        Ok(r) => r,
        Err(e) => {
            let _ = std::fs::remove_file(&marker);
            if dir_made {
                let _ = std::fs::remove_dir(&f.dir);
            }
            return Err(e);
        }
    };
    let _ = std::fs::remove_file(&marker);
    let p = preview_and_route(ctx, name, data, png, "overview")?;
    let notes: Vec<String> = if data.settings.iter().any(|s| s.str("thing") == Some("font")) { super::writer::font_notes::font_notes(ctx, data)? } else { vec![] };
    let s = |v: &str| Value::String(v.to_string());
    let mut out = Map::new();
    out.insert("theme".into(), s(name));
    out.insert("like".into(), data.like.as_deref().map(s).unwrap_or(Value::Null));
    let mut fm = Map::new();
    fm.insert("settings".into(), s(&shown(&cwd, &f.settings)));
    fm.insert("source".into(), s(&shown(&cwd, &f.ts)));
    fm.insert("css".into(), s(&shown(&cwd, &f.css)));
    fm.insert("module".into(), s(&shown(&cwd, &f.js)));
    out.insert("files".into(), Value::Object(fm));
    let mut settings: Vec<Value> = vec![];
    if given.iter().any(|(k, v)| k == "mode" && !v.is_empty()) {
        settings.push(s(&format!("mode = {} (whole theme)", data.mode)));
    }
    settings.extend(data.settings.iter().map(|x| s(&describe(x))));
    out.insert("settings".into(), Value::Array(settings));
    out.insert("notes".into(), Value::Array(notes.into_iter().map(Value::String).collect()));
    // Text it made unreadable, then the contrast checks its color dials
    // fail, as a change of that dial says them.
    let mut problems: Vec<Value> = r.problems.iter().map(|x| s(x)).collect();
    let mut dials: Vec<String> = vec![];
    for x in &data.settings {
        if let Some(t) = x.str("thing") {
            if super::tables::palette_dials().iter().any(|d| d == t) && !dials.iter().any(|d| d == t) {
                dials.push(t.to_string());
            }
        }
    }
    if !dials.is_empty() {
        let base = super::base::base_resolved(&ctx.project, data.like.as_deref())?;
        let pal = super::palette::palette_mapping(&cwd, name, data, &base, &super::parts::token_defaults(&ctx.project))?;
        let mut seen: Vec<String> = vec![];
        for d in &dials {
            for x in super::palette::palette_failures(&pal, d, &data.modes()) {
                let key = super::jsv::string(x.get("key"));
                if !seen.contains(&key) {
                    seen.push(key);
                    problems.push(x.get("text").cloned().unwrap_or(Value::Null));
                }
            }
        }
    }
    out.insert("problems".into(), Value::Array(problems));
    // What the colors and dials it started with did not reach, as a change
    // reports it.
    for (k, v) in super::missed::missed_summary(ctx, name, data, &r.res, None)? {
        out.insert(k, v);
    }
    for (k, v) in p {
        out.insert(k, v);
    }
    out.insert("wiring".into(), Value::Array(super::see::app_wiring(ctx, name, data)?.into_iter().map(Value::String).collect()));
    let mut top = Map::new();
    top.insert("type".into(), s("themeEdit.new"));
    top.insert("data".into(), Value::Object(out));
    Ok(Value::Object(top))
}

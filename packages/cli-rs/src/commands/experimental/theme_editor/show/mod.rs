//! `themeEditShow` without `--on` (`_edit.mjs`): a saved theme's settings,
//! built again first when the build does not match them, its key resolved
//! values, colors, problems and misses, the sample page and the sheet of
//! every component, and how to use it in the app.

pub mod colors;
pub mod notes;
pub mod part_values;
pub mod sheet;
pub mod text;
pub mod unreached;
#[cfg(test)]
mod tests;

use super::context::Ctx;
use super::err::{not_cloned, refuse, Extra, Fail, R};
use super::settings::{load_theme, shown, theme_files};
use super::tables::P;
use super::types::{Resolved, Setting, ThemeData};
use crate::json::{Map, Value};
use std::path::Path;

/// `KEY_TOKENS`: the tokens `show` gives the resolved value of.
const KEY_TOKENS: [&str; 13] = [
    "--color-accent",
    "--color-text-accent",
    "--color-on-accent",
    "--color-background-body",
    "--color-background-surface",
    "--color-background-card",
    "--color-text-primary",
    "--color-text-secondary",
    "--color-border",
    "--radius-element",
    "--radius-container",
    "--spacing-4",
    "--font-family-body",
];

/// The folder errors a write of a page names (`UNWRITABLE`).
const UNWRITABLE: [&str; 3] = ["EACCES", "EPERM", "EROFS"];

fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

fn strs(v: Vec<String>) -> Value {
    Value::Array(v.into_iter().map(Value::String).collect())
}

/// `reactMissing(cwd)`: the React modules a render needs that cannot be
/// required from the app.
fn react_missing(cwd: &Path) -> Vec<&'static str> {
    let from = cwd.join("package.json");
    ["react", "react-dom/server"].into_iter().filter(|m| crate::js::resolve::resolve(m, &from, crate::js::resolve::Mode::Cjs).is_err()).collect()
}

/// `renderFix(ctx, cwd)`: the command that fixes a render failure.
fn render_fix(ctx: &Ctx, cwd: &Path) -> R<Vec<String>> {
    match ctx.unchecked_code.as_deref() {
        Some("ERR_RENDER_MISSING_DEPENDENCY") => return Ok(vec![super::project::install_line(cwd, &["react".into(), "react-dom".into()])]),
        // A file too large to carry is named by the message, which says
        // the fix: no command leads to it.
        Some("ERR_RENDER_ASSET_TOO_LARGE") => return Ok(vec![]),
        _ => {}
    }
    if super::context::react_copies(&ctx.project).is_some() {
        return not_cloned("experimental theme editor: the line that makes Core resolve the app's React");
    }
    Ok(vec![format!("{} doctor", crate::cli::env::cli_invocation(cwd))])
}

/// `themeSourceProblem(cwd, slug)` and `refuseThemeParse(cwd, slug)` for
/// the theme's own source: none for no source of its own, or the module
/// the editor writes (it parses, imports and extends the settings, names
/// the theme and replaces none of their fields).
fn theme_source_unread(cwd: &Path, slug: &str) -> R<()> {
    let f = theme_files(cwd, slug);
    if !f.ts.exists() || std::fs::read_to_string(&f.ts).map(|t| t == super::writer::theme_module_source(slug)).unwrap_or(false) {
        return Ok(());
    }
    not_cloned("experimental theme editor: the checks of a theme's own source")
}

/// `clearNewMarker(dir)`: the settings loaded whole, so a `new` marker
/// beside them is stale.
fn clear_new_marker(dir: &Path) -> R<()> {
    super::files::refuse_if_lock_lost()?;
    let _ = std::fs::remove_file(dir.join(super::commit::NEW_MARKER));
    Ok(())
}

/// What a show's build wrote, put back when a later step refuses.
struct Kept {
    held: Option<(super::types::Wrote, super::files::DirSnapshot)>,
}

impl Kept {
    fn put_back(&self) {
        if let Some((wrote, was)) = &self.held {
            super::files::restore_written(was, wrote);
        }
    }
    fn any(&self) -> bool {
        self.held.as_ref().map(|(w, _)| !w.is_empty()).unwrap_or(false)
    }
}

/// `themeEditShow(theme, {cwd, png, section, readOnly})` without `--on`.
pub fn theme_edit_show(cwd: &Path, theme: &str, png: bool, section: Option<&str>, read_only: bool) -> R<Value> {
    super::project::require_project(cwd)?;
    let section = super::edit::check_section(section, theme, if png { " --png" } else { "" })?;
    let section = section.as_deref();
    let mut rebuilt_notes: Vec<String> = vec![];
    let mut data = load_theme(cwd, theme).map_err(|e| super::edit::saved_damage_refusal_at(e, theme, cwd))?;
    let ctx = super::context::context(cwd)?;
    {
        let mut run = ctx.run.borrow_mut();
        run.theme_settings = Some(data.settings.clone());
        // show --png takes its sheet too, after any build it makes.
        run.takes_pictures = png.then(|| section.map(|g| format!("sheet-{g}")));
    }
    // A saved value or scope set refuses gets set's lines.
    super::stored::stored_ok(&ctx, theme, &data, super::stored::Skip::Thing(""))?;
    super::commit::own_token_check(&ctx, theme, &data)?;
    // Without React, show still lists the settings and builds the theme;
    // only the pages, pictures and the checks that render are skipped.
    let no_react = !read_only && (!react_missing(cwd).is_empty() || ctx.unchecked_code.as_deref() == Some("ERR_RENDER_MISSING_DEPENDENCY"));
    let no_pages = read_only || no_react;
    // Any other render failure is refused, and nothing is written.
    if let Some(why) = ctx.unchecked.clone().filter(|_| !read_only && !no_react) {
        return Err(refuse("ERR_RENDER_FAILED", &format!("{theme} cannot be shown: {why} Nothing was written."), Extra { run: crate::commands::experimental::theme::context::lines(render_fix(&ctx, cwd)?), ..Default::default() }));
    }
    let f = theme_files(cwd, theme);
    // A build that does not match the settings is made again from them,
    // and said. An own source that does not parse is refused first.
    theme_source_unread(cwd, theme)?;
    let mut stale = super::stale::stale_build(cwd, theme, &data)?;
    if stale.as_deref() == Some(format!("{theme}.theme.ts or a module it imports changed since the last build").as_str()) {
        return not_cloned("experimental theme editor: a show of a theme whose own source changed since its build");
    }
    if stale.is_none() {
        stale = super::writer::outputs_drift(&ctx, theme, None);
    }
    let mut kept = Kept { held: None };
    if stale.is_some() && !read_only {
        match super::commit::build_theme_held(&ctx, theme, &mut data) {
            Ok((built, wrote, was)) => {
                rebuilt_notes.extend(built.notes);
                kept.held = Some((wrote, was));
            }
            Err(e) => {
                if e.code().is_some_and(|c| c != "ERR_THEME_LOAD") || matches!(e, Fail::NotCloned(_)) {
                    return Err(e);
                }
                return not_cloned("experimental theme editor: an own theme source that no longer builds");
            }
        }
    }
    if !read_only {
        clear_new_marker(&f.dir)?;
    }
    // A built module that cannot be read (damaged by hand) is built again.
    let mut unreadable: Option<String> = None;
    let res: Resolved = match super::resolved::resolved_tokens(&ctx, theme) {
        Ok(r) => r,
        Err(e) => {
            if e.code() == Some("ERR_THEME_INVALID") && kept.any() {
                kept.put_back();
                return Err(e);
            }
            let Fail::A(a) = &e else { return Err(e) };
            if !a.code.is_empty() || read_only {
                return Err(e);
            }
            unreadable = Some(format!("{theme}.js could not be read ({}), so it was built again from the settings", a.message.split('\n').next().unwrap_or("")));
            rebuilt_notes.extend(super::commit::build_theme(&ctx, theme, &mut data)?.notes);
            super::resolved::resolved_tokens(&ctx, theme)?
        }
    };
    let base = super::base::base_resolved(&ctx.project, data.like.as_deref())?;
    let own_over = notes::own_over_setting_notes(cwd, theme, &data);
    let own_masked: Vec<String> = own_over.iter().map(|n| n[..n.find(": ").unwrap_or(n.len())].to_string()).collect();
    let checked = super::contrast::contrast_problems_on(&ctx, &data, &res, &base)?;
    // What cannot be measured is a note, not a problem.
    let shown_checks: Vec<_> = checked.iter().filter(|x| !super::contrast::is_check_note(x)).cloned().collect();
    let problems: Vec<String> = shown_checks.iter().map(|x| x.text.clone()).collect();
    let pal = super::palette::palette_mapping(cwd, theme, &data, &base, &super::parts::token_defaults(&ctx.project))?;
    let own_tokens = super::compile::own_source::own_source_token_values(cwd, theme);
    let report = colors::colors_report(&pal, &data, Some(&res), theme, &own_tokens);
    // A render that fails here is refused: what this show built goes back,
    // and the result says so.
    let rendering = |e: Fail| -> Fail {
        let Fail::A(a) = &e else { return e };
        if !a.code.is_empty() && a.code != "ERR_RENDER_FAILED" && !UNWRITABLE.contains(&a.code.as_str()) {
            return e;
        }
        kept.put_back();
        if UNWRITABLE.contains(&a.code.as_str()) {
            return Fail::NotCloned("experimental theme editor: a show whose theme folder cannot be written".into());
        }
        let cause = super::context::render_cause(&ctx.project, &a.message);
        match render_fix(&ctx, cwd) {
            Ok(fix) => refuse(
                "ERR_RENDER_FAILED",
                &format!("{theme} cannot be shown: {cause} {}Nothing was written.", if kept.any() { "The build this show made again was put back as it was. " } else { "" }),
                Extra { run: crate::commands::experimental::theme::context::lines(fix), ..Default::default() },
            ),
            Err(e) => e,
        }
    };
    // Something of yours at a page's name is never written over: that page
    // is not made, and the result names it.
    let sheet_file = sheet::sheet_file(cwd, theme, section);
    let mut left_pages: Vec<(std::path::PathBuf, Option<std::path::PathBuf>, &'static str, String)> = vec![];
    if !no_pages {
        let pages = [
            (f.preview.clone(), Some(f.preview_png.clone()), "the sample page".to_string()),
            (sheet_file.clone(), section.map(|g| f.dir.join(format!("sheet-{g}.png"))), section.map(|g| format!("the {g} sheet")).unwrap_or_else(|| "the sheet".into())),
        ];
        for (html, png_file, page) in pages {
            if let Some(kind @ ("file" | "link" | "other")) = super::preview::page_in_the_way(&html) {
                left_pages.push((html, png_file, kind, page));
            }
        }
    }
    let left = |file: &Path| left_pages.iter().any(|x| x.0 == file);
    let preview = if no_pages || left(&f.preview) { shown(cwd, &f.preview) } else { super::preview::render_preview(&ctx, theme, &data).map_err(rendering)? };
    let preview_stale = if no_pages { vec![] } else { super::see::keep_preview_route(&ctx, theme).map_err(rendering)? };
    let sheet = if no_pages || left(&sheet_file) {
        sheet::Sheet { file: shown(cwd, &sheet_file), components: 0, skipped: vec![], notes: vec![] }
    } else {
        sheet::render_sheet(&ctx, theme, &data, section).map_err(rendering)?
    };
    // The full sheet records the build it shows.
    if !no_pages && !left(&sheet_file) {
        sheet::stamp_sheet(&sheet_file, theme, cwd)?;
    }
    if png && !no_pages {
        return not_cloned("experimental theme editor: the pictures a --png takes");
    }
    let left_words: Vec<String> = left_pages
        .iter()
        .map(|(html, png_file, kind, page)| {
            format!(
                "{}, so {page} was not made{}; move {}, then run {P} show {theme}{}{}",
                super::preview::in_the_way_phrase(&shown(cwd, html), kind, page),
                match png_file {
                    Some(p) if png => format!(" and {} was not taken", shown(cwd, p)),
                    _ => String::new(),
                },
                if *kind == "link" { "the link" } else { "it" },
                section.map(|g| format!(" --section {g}")).unwrap_or_default(),
                if png { " --png" } else { "" }
            )
        })
        .collect();
    let modes = data.modes();
    // Pictures asked for but not taken: said, never a quiet none.
    let mut picture_problem: Option<String> = png.then(|| {
        if read_only {
            "no picture was taken: show ran read-only (the project or its install cannot be written, so it could not hold the theme lock), and the pages the pictures are taken of were not made; run show --png where the project can be written".to_string()
        } else {
            "no picture was taken: React is not installed here, so the pages the pictures are taken of could not be made; install react and react-dom, then run show --png again".to_string()
        }
    });
    if png && !left_words.is_empty() {
        let mut all = left_words.clone();
        all.extend(picture_problem.take());
        picture_problem = Some(all.join("; "));
    }
    // The app copy follows the build there now.
    if !read_only {
        if let Err(e) = super::writer::app_copy::write_app_copy(&ctx, theme, &data) {
            if e.code() == Some("ERR_THEME_BUSY") {
                return Err(e);
            }
        }
    }
    let mut d = Map::new();
    d.insert("theme".into(), s(theme));
    d.insert("like".into(), data.like.as_deref().map(s).unwrap_or(Value::Null));
    d.insert("mode".into(), s(&data.mode));
    d.insert("settings".into(), Value::Array(settings_list(&ctx, &data, &base)?));
    let mut nl: Vec<String> = data.entry_notes.clone().unwrap_or_default();
    nl.extend(rebuilt_notes);
    if !png {
        nl.extend(left_words.iter().cloned());
    }
    nl.extend(sheet.notes.iter().cloned());
    nl.extend(notes::misplaced_notes(theme, &data));
    let whole_size = data.settings.iter().any(|x| {
        let t = x.str("thing").unwrap_or("");
        !super::jsv::truthy(x.fields.get("on")) && (["text-size", "type"].contains(&t) || super::jsr::test(r"^--(font-size-|text-[a-z0-9-]+-(size|leading)$)", "", t))
    });
    if whole_size {
        nl.push(format!("text sizes: {}", notes::PHONE_SIZES_NOTE));
    }
    if no_react {
        nl.push(format!(
            "react and react-dom cannot be found from this app, so the pages and pictures were not made again and the checks that render components were skipped; install them ({}), then run show again",
            super::project::install_line(cwd, &["react".into(), "react-dom".into()])
        ));
    }
    if read_only {
        nl.push(format!(
            "the theme lock could not be taken, so nothing was written: this is the last build as it is{}, and the pages were not made again",
            stale.as_ref().map(|x| format!(" (it does not match the settings: {x})")).unwrap_or_default()
        ));
    } else if let Some(x) = &stale {
        nl.push(format!("the build was not current ({x}), so it was built again from the settings"));
    }
    nl.extend(unreadable);
    // A setting the theme file wins over is not live: no contrast caveat
    // for it.
    nl.extend(checked.iter().filter(|x| super::contrast::is_check_note(x) && !own_masked.iter().any(|d| x.text.contains(&format!(" for {d},")))).map(|x| x.text.clone()));
    nl.extend(super::writer::font_notes::font_notes(&ctx, &data)?);
    nl.extend(notes::theme_image_notes(&ctx, theme));
    nl.extend(notes::own_source_mask_notes(cwd, theme, &data)?);
    nl.extend(own_over);
    nl.extend(notes::own_phone_notes(cwd, theme, &data)?);
    d.insert("notes".into(), strs(nl));
    // A size, number or font is the same in both modes: one value.
    let mut resolved = Map::new();
    let at = |m: &str, k: &str| -> Value {
        let map = if m == "light" { &res.light } else { &res.dark };
        map.get(k).map(|v| s(v)).unwrap_or(Value::Null)
    };
    for k in KEY_TOKENS {
        let modal = matches!(ctx.c.type_of(k), "color" | "shadow");
        resolved.insert(
            k.into(),
            if modal {
                Value::Object(modes.iter().map(|m| (m.to_string(), at(m, k))).collect())
            } else {
                at(modes[0], k)
            },
        );
    }
    d.insert("resolved".into(), Value::Object(resolved));
    ctx.run.borrow_mut().base = Some(base.clone());
    d.insert("partValues".into(), strs(part_values::part_values(&ctx, &data, &res, modes[0], &base)?));
    d.insert("vibrancy".into(), report.vibrancy.clone());
    d.insert("colors".into(), Value::Array(report.colors.clone()));
    d.insert("colorNotes".into(), strs(report.color_notes.clone()));
    d.insert("unreached".into(), strs(unreached::unreached_parts(&ctx, &data, &res, &base)?));
    let missed = super::missed::missed_parts(&ctx, theme, &data, &res, &base, false)?;
    d.insert(
        "missed".into(),
        Value::Array(
            missed
                .into_iter()
                .map(|m| {
                    let mut o = Map::new();
                    o.insert("part".into(), s(&m.part));
                    if let Some(st) = m.state {
                        o.insert("state".into(), s(&st));
                    }
                    o.insert("why".into(), s(&m.why));
                    o.insert("line".into(), s(&m.line));
                    Value::Object(o)
                })
                .collect(),
        ),
    );
    d.insert("problems".into(), strs(problems));
    // Every problem the theme has now, each with the command that fixes it
    // when one does.
    let mut open: Vec<Value> = shown_checks.iter().map(super::undo::problem_line).collect();
    open.extend(report.color_problems.iter().cloned());
    d.insert("openProblems".into(), Value::Array(open));
    d.insert("preview".into(), s(&preview));
    d.insert("previewStale".into(), strs(preview_stale));
    d.insert("sheet".into(), s(&sheet.file));
    d.insert("sheetComponents".into(), Value::from(sheet.components));
    d.insert("skipped".into(), strs(sheet.skipped));
    d.insert("pictures".into(), Value::Array(vec![]));
    d.insert("pictureProblem".into(), picture_problem.map(Value::String).unwrap_or(Value::Null));
    d.insert("wiring".into(), strs(super::see::app_wiring(&ctx, theme, &data)?));
    if let Some(wrote) = super::writer::take_first_app_copy(cwd, theme)? {
        let mut o = Map::new();
        o.insert("wrote".into(), strs(wrote));
        d.insert("appCopy".into(), Value::Object(o));
    }
    for (k, v) in super::writer::app_copy_stale(cwd, theme)? {
        d.insert(k, v);
    }
    d.insert("colorFiles".into(), if pal.is_null() { Value::Null } else { colors::color_files(theme) });
    let mut top = Map::new();
    top.insert("type".into(), s("themeEdit.show"));
    top.insert("data".into(), Value::Object(d));
    Ok(Value::Object(top))
}

/// Each setting of the theme but the misplaced ones, with its parts and
/// what a stronger setting hides of it.
fn settings_list(ctx: &Ctx, data: &ThemeData, base: &Value) -> R<Vec<Value>> {
    let masked = part_values::masked_settings(data, Some(ctx))?;
    let mut out = vec![];
    for (i, x) in data.settings.iter().enumerate() {
        if notes::misplaced(x) {
            continue;
        }
        let mut hidden = masked.get(&i).cloned();
        // A look dial under an exact property on a part it writes: named,
        // as corners under border-radius is.
        if hidden.is_none() && x.str("source") == Some("dial") && !super::jsv::truthy(x.fields.get("on")) {
            let writes = part_values::dial_writes(ctx, data, x, base);
            if !writes.is_empty() {
                let mut exact: Option<&Setting> = None;
                for y in &data.settings {
                    if y.str("source") != Some("property") || !super::jsv::truthy(y.fields.get("on")) || super::jsv::truthy(y.fields.get("when")) || super::jsv::truthy(y.fields.get("state")) {
                        continue;
                    }
                    let thing = super::jsv::string(y.fields.get("thing"));
                    let parts = super::compile::parts_of(ctx, y)?;
                    if parts.iter().any(|t| writes.contains(&format!("{t}\0{thing}"))) && !parts.iter().any(|t| writes.contains(&format!("{t}\0{thing}\0variant"))) {
                        exact = Some(y);
                        break;
                    }
                }
                if let Some(y) = exact {
                    hidden = Some(format!("{} is an exact property and wins over {} on {}", super::made::describe(y), super::jsv::string(x.fields.get("thing")), super::jsv::string(y.fields.get("on"))));
                }
            }
        }
        let mut o = x.fields.clone();
        o.insert("parts".into(), strs(super::compile::parts_of(ctx, x)?));
        if let Some(h) = hidden {
            o.insert("masked".into(), Value::String(h));
        }
        out.push(Value::Object(o));
    }
    Ok(out)
}

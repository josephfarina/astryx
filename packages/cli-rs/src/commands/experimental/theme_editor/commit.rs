//! Port of the build and save of a change (`commitTheme`, `buildTheme`,
//! `buildThemeSteps`, `refuseLinks` in `_settings.mjs`): the settings
//! built into the theme's files, step by step under a rollback, then saved,
//! measured and checked.

use super::context::Ctx;
use super::err::{aerr, not_cloned, Fail, R};
use super::files::{self, Wrote};
use super::jsr;
use super::settings::{shown, theme_files};
use super::tables::P;
use super::types::{Resolved, ThemeData};
use crate::cli::command::Suggestion;
use crate::discovery::package_manager::quote_command_argument;
use crate::json::Value;
use std::path::Path;

/// The marker a `new` leaves beside the files it writes until it is done.
pub const NEW_MARKER: &str = ".astryx-new.json";

/// `refuseLinks(cwd, slug)`: a link anywhere the editor reads or writes a
/// theme is refused.
pub fn refuse_links(cwd: &Path, slug: &str) -> R<()> {
    let f = theme_files(cwd, slug);
    let link = |p: &Path| -> R<()> {
        let Ok(st) = std::fs::symlink_metadata(p) else { return Ok(()) };
        if !st.file_type().is_symlink() {
            return Ok(());
        }
        let rel = {
            let r = shown(cwd, p);
            if r.is_empty() { p.to_string_lossy().to_string() } else { r }
        };
        let target = std::fs::read_link(p).map(|t| t.to_string_lossy().to_string()).unwrap_or_default();
        let gone = !p.exists();
        let what = if target.is_empty() { "another file".to_string() } else { target.clone() };
        Err(aerr(
            format!(
                "{rel} is a link to {what}{}; the editor reads and writes a theme's own files only, never through a link. {} a copy of it in place of the link. Nothing was changed.",
                if gone { ", which does not exist" } else { "" },
                if gone { format!("Put {} back, then put", if target.is_empty() { "that file" } else { &target }) } else { "Put".to_string() }
            ),
            vec![Suggestion { name: format!("ls -l {}", quote_command_argument(&shown(cwd, p))), reason: Some("shows where the link points".into()) }],
            "ERR_THEME_INVALID",
        ))
    };
    link(&f.root)?;
    link(&f.dir)?;
    let recorded = files::read_record_in(&f.dir, slug);
    let own = |n: &str| {
        (files::is_editor_file(slug, n, &recorded) && !n.ends_with(".png") && !files::is_editor_page(n, &recorded) && n != format!("{slug}.pictures.json")) || n == format!("{slug}.theme.ts") || n == "tokens"
    };
    let Ok(rd) = std::fs::read_dir(&f.dir) else { return Ok(()) };
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    for n in names.into_iter().filter(|n| own(n)) {
        let p = f.dir.join(&n);
        link(&p)?;
        if n == "tokens" {
            let mut inner: Vec<String> = std::fs::read_dir(&p).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
            inner.sort();
            for m in inner {
                link(&p.join(m))?;
            }
        }
    }
    Ok(())
}

/// `refuseThemeSource(cwd, slug)`: the theme's own source, refused when it
/// does not parse or does not define the theme.
fn refuse_theme_source(cwd: &Path, slug: &str) -> R<()> {
    if !theme_files(cwd, slug).ts.exists() || own_source_as_written(cwd, slug) {
        // No source of its own yet, or the module the editor writes: it
        // parses, imports and extends the settings, names the theme and
        // replaces none of their fields.
        return Ok(());
    }
    not_cloned("experimental theme editor: the checks of a theme's own source")
}

/// Whether the theme's own source is the module the editor writes for it,
/// with nothing of the user's in it.
fn own_source_as_written(cwd: &Path, slug: &str) -> bool {
    std::fs::read_to_string(theme_files(cwd, slug).ts).map(|t| t == super::writer::theme_module_source(slug)).unwrap_or(false)
}

/// `ownTokenCheck(ctx, slug, data)` (`refuseOwnTokenValues`): the theme's
/// own token values, judged before anything is written.
pub(crate) fn own_token_check(ctx: &Ctx, slug: &str) -> R<()> {
    if !theme_files(&ctx.project.cwd, slug).ts.exists() || own_source_as_written(&ctx.project.cwd, slug) {
        // A theme with no source of its own, or the editor's module, sets
        // no token of its own.
        return Ok(());
    }
    not_cloned("experimental theme editor: the checks of the token values a theme's own source gives")
}

/// `assertNoPlaceholder(file, text)`.
fn assert_no_placeholder(file: &str, text: &str) -> R<()> {
    const PLACEHOLDER: &str = "@@palette:";
    let Some(at) = text.find(PLACEHOLDER) else { return Ok(()) };
    let tail: String = text[at..].chars().take(60).collect();
    let what = jsr::split(r#"["\s,)]"#, "", &tail).into_iter().next().unwrap_or_default();
    Err(aerr(
        format!("{file} would hold {what}, a color reference that never resolved, so the change was not made. This is a bug in the editor; palette.config.json may hold a stop layout it cannot write. Nothing was changed."),
        vec![],
        "ERR_THEME_INVALID",
    ))
}

/// What `buildThemeSteps` gives.
pub struct Built {
    pub warnings: Vec<String>,
    pub lifted: Vec<String>,
    pub notes: Vec<String>,
    pub removed_pictures: Vec<String>,
}

/// `buildThemeSteps(ctx, slug, data)`: each write tracked in `wrote`.
fn build_theme_steps(ctx: &Ctx, slug: &str, data: &mut ThemeData, wrote: &mut Wrote) -> R<Built> {
    let cwd = ctx.project.cwd.clone();
    let f = theme_files(&cwd, slug);
    refuse_theme_source(&cwd, slug)?;
    own_token_check(ctx, slug)?;
    if let Some(l) = data.like.as_deref() {
        super::base::base_theme_file(&ctx.project, l)?;
    }
    let base = super::base::base_resolved(&ctx.project, data.like.as_deref())?;
    std::fs::create_dir_all(&f.dir).map_err(|e| files::io_fail(&e, &f.dir))?;
    // `paletteFiles(slug).palette`.
    let palette_file = cwd.join("themes").join(slug).join("tokens").join(format!("{slug}.palette.ts"));
    let palette_before = std::fs::read_to_string(&palette_file).ok();
    files::refuse_if_lock_lost()?;
    let notes = files::track(&f.dir, wrote, || super::palette::sync_palette(&cwd, slug, data, &base))?;
    if std::fs::read_to_string(&palette_file).ok() != palette_before {
        ctx.run.borrow_mut().keep_stops = None;
    }
    if ctx.run.borrow().keep_stops.is_none() && f.settings_ts.exists() && super::palette::palette_kept_as_saved(&cwd, slug, data, &base)? {
        return not_cloned("experimental theme editor: a palette kept as saved");
    }
    let theme = super::compile::compile_theme(ctx, data, &base)?;
    let kept = ctx.run.borrow().keep_stops.clone();
    let tokens = super::parts::token_defaults(&ctx.project);
    let pal = super::palette::keep_shades(super::palette::palette_mapping(&cwd, slug, data, &base, &tokens)?, kept.as_ref(), &base)?;
    // A settings module a newer CLI wrote for a palette kept as saved is
    // kept while it is current for these settings.
    if super::stale::module_kept_as_saved(&cwd, slug, data) && super::palette::palette_kept_as_saved(&cwd, slug, data, &base)? {
        return not_cloned("experimental theme editor: a settings module kept as saved");
    }
    let base_parts = base.get("components").filter(|v| !v.is_null()).cloned();
    files::refuse_if_lock_lost()?;
    files::track(&f.dir, wrote, || {
        if !f.ts.exists() {
            files::write_whole(&f.ts, super::writer::theme_module_source(slug))?;
        }
        let text = super::writer::settings_source(slug, data, &theme, &pal, &cwd, base_parts.as_ref())?;
        files::write_whole(&f.settings_ts, &text)?;
        super::palette::sync_palette_refs(&cwd, slug, &std::fs::read_to_string(&f.settings_ts).unwrap_or_default(), &pal)
    })?;
    // The pictures of an older look the editor recorded writing go.
    let recorded = files::read_record_in(&f.dir, slug);
    let mut names: Vec<String> = std::fs::read_dir(&f.dir).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
    names.sort();
    let pictures: Vec<String> = names
        .into_iter()
        .filter(|n| jsr::test(r"^(preview(-dark)?|sheet(-[a-z][a-z-]*)?(-\d+)?)\.png$", "", n) && recorded.get(n).map(|v| !v.is_null()).unwrap_or(false))
        .collect();
    if !pictures.is_empty() {
        return not_cloned("experimental theme editor: the pictures of an older look removed after a build");
    }
    files::refuse_if_lock_lost()?;
    files::track(&f.dir, wrote, || {
        let _ = std::fs::remove_file(f.dir.join(format!("{slug}.variants.d.ts")));
        Ok(())
    })?;
    files::refuse_if_lock_lost()?;
    let receipt = files::track(&f.dir, wrote, || super::writer::run_build(ctx, slug, data))?;
    // A plain part setting a more specific rule of the built stylesheet
    // beats is repeated on that rule, and the theme built again.
    let css_text = std::fs::read_to_string(&f.css).unwrap_or_default();
    if !super::overrides::overrides_to_repeat(&cwd, slug, &css_text, &theme, &base).is_empty() {
        return not_cloned("experimental theme editor: a part setting repeated on the variants that override it");
    }
    for out in [&f.css, &f.js] {
        if out.exists() {
            assert_no_placeholder(&shown(&cwd, out), &std::fs::read_to_string(out).unwrap_or_default())?;
        }
    }
    let list = |k: &str| receipt.get("data").and_then(|d| d.get(k)).and_then(|w| w.as_array()).cloned().unwrap_or_default();
    let mut warnings: Vec<String> = list("warnings").iter().chain(list("notices").iter()).map(|w| super::jsv::string(Some(w))).collect();
    warnings.retain(|w| !w.starts_with("Font \""));
    Ok(Built { warnings, lifted: vec![], notes, removed_pictures: vec![] })
}

/// `buildThemeHeld(ctx, slug, data)`: the theme built from its settings
/// and what it wrote, with the files as they were put back when the build
/// fails. A change around the build (commitTheme, with `ctx.wrote`) owns
/// the rollback itself.
pub fn build_theme_held(ctx: &Ctx, slug: &str, data: &mut ThemeData) -> R<(Built, Wrote, files::DirSnapshot)> {
    let dir = theme_files(&ctx.project.cwd, slug).dir;
    let was = files::snapshot_dir(&dir);
    let mut wrote = Wrote::new();
    match build_theme_steps(ctx, slug, data, &mut wrote) {
        Ok(b) => Ok((b, wrote, was)),
        Err(e) => {
            files::restore_written(&was, &wrote);
            Err(e)
        }
    }
}

/// `buildTheme(ctx, slug, data)`.
pub fn build_theme(ctx: &Ctx, slug: &str, data: &mut ThemeData) -> R<Built> {
    Ok(build_theme_held(ctx, slug, data)?.0)
}

/// What `commitTheme` gives.
#[derive(Default)]
pub struct Committed {
    pub changed: Vec<String>,
    pub changed_parts: Vec<String>,
    pub res: Resolved,
    pub problems: Vec<String>,
    pub problem_list: Vec<super::contrast::ThemeProblem>,
    pub new_problems: Vec<super::contrast::ThemeProblem>,
    pub left_problems: Vec<super::contrast::ThemeProblem>,
    pub warnings: Vec<String>,
    pub lifted: Vec<String>,
    pub notes: Vec<String>,
    pub unchanged: bool,
    /// The settings before the change, as the change read them, and their
    /// tokens.
    pub before: Option<ThemeData>,
    pub res_before: Option<Resolved>,
}

/// `commitTheme`'s options.
#[derive(Default)]
pub struct CommitOpts {
    /// Add an undo step of the settings before the change.
    pub history: bool,
    /// The history to write instead (an undo's, one step popped).
    pub history_after: Option<Vec<String>>,
    /// The radii and shades the step back restores.
    pub radii: Option<Value>,
    pub stops: Option<Value>,
}

/// `HISTORY_STEPS`.
const HISTORY_STEPS: usize = 80;

/// `MODAL`: the token types that differ by mode.
fn modal(ctx: &Ctx, token: &str) -> bool {
    matches!(ctx.c.type_of(token), "color" | "shadow")
}

/// The saved form of settings data, as JSON text with no `lifted`.
fn same_text(v: &Value) -> String {
    let mut o = v.as_object().cloned().unwrap_or_default();
    if let Some(Value::Array(list)) = o.get("settings").cloned() {
        let list: Vec<Value> = list
            .into_iter()
            .map(|s| match s {
                Value::Object(mut m) => {
                    m.shift_remove("note");
                    m.shift_remove("stateNote");
                    Value::Object(m)
                }
                x => x,
            })
            .collect();
        o.insert("settings".into(), Value::Array(list));
    }
    o.shift_remove("lifted");
    crate::json::stringify(&Value::Object(o), 0)
}

/// `partTokenValues(css)`: each custom property a part's rule sets.
fn part_token_values(css: Option<&str>) -> indexmap::IndexMap<String, String> {
    let mut out = indexmap::IndexMap::new();
    let Some(css) = css else { return out };
    let Ok(mut tree) = crate::commands::upgrade::css::postcss::parse(css, None) else { return out };
    use crate::commands::upgrade::css::postcss::Kind;
    tree.walk_kind(Kind::Rule, &mut |c, id| {
        let sel = c.nodes[id].selector.clone();
        if jsr::test(r"^(?::scope|:root|html\b)", "", jsr::trim(&sel)) {
            return;
        }
        for k in c.children(id) {
            let n = &c.nodes[k];
            if n.kind == Kind::Decl && n.prop.starts_with("--") {
                out.insert(format!("{sel}\u{0}{}", n.prop), n.value.clone());
            }
        }
    });
    out
}

/// `partTokenChanges(before, after, modes)`.
fn part_token_changes(before: Option<&str>, after: Option<&str>, modes: &[&str]) -> Vec<String> {
    let (Some(_), Some(_)) = (before, after) else { return vec![] };
    let was = part_token_values(before);
    let now = part_token_values(after);
    let halves = |v: Option<&String>| -> (Option<String>, Option<String>) {
        let t = v.map(|x| jsr::trim(x).to_string()).unwrap_or_default();
        if let Some(m) = jsr::exec(r"^light-dark\(([\s\S]*)\)$", "i", &t) {
            let parts: Vec<String> = super::css_color::split_top(m[1].as_deref().unwrap_or(""), ',').into_iter().map(|x| jsr::trim(&x).to_string()).collect();
            if parts.len() == 2 {
                return (Some(parts[0].clone()), Some(parts[1].clone()));
            }
        }
        (v.cloned(), v.cloned())
    };
    let order: Vec<&str> = if modes.contains(&"light") { vec!["light", "dark"] } else { vec!["dark", "light"] };
    let low = |v: &Option<String>| v.clone().unwrap_or_default().to_lowercase();
    let mut keys: Vec<String> = was.keys().cloned().collect();
    for k in now.keys() {
        if !keys.contains(k) {
            keys.push(k.clone());
        }
    }
    let mut out = vec![];
    for key in keys {
        let (a, b) = (was.get(&key), now.get(&key));
        if a.map(|x| x.to_lowercase()).unwrap_or_default() == b.map(|x| x.to_lowercase()).unwrap_or_default() {
            continue;
        }
        let mut it = key.splitn(2, '\u{0}');
        let selector = it.next().unwrap_or("");
        let prop = it.next().unwrap_or("");
        let where_ = jsr::replace(r"\s+", "g", &selector.replace(".astryx-", ""), " ");
        let (ha, hb) = (halves(a), halves(b));
        let side = |h: &(Option<String>, Option<String>), m: &str| if m == "light" { h.0.clone() } else { h.1.clone() };
        let sides: Vec<&str> = order.iter().copied().filter(|m| low(&side(&ha, m)) != low(&side(&hb, m))).collect();
        let one = sides.len() == 2 && ha.0 == ha.1 && hb.0 == hb.1;
        let list: Vec<&str> = if one { vec![order[0]] } else { sides };
        for m in list {
            out.push(format!(
                "{prop} on {where_}{}: {} -> {}",
                if one { String::new() } else { format!(" ({m})") },
                side(&ha, m).unwrap_or_else(|| "unset".into()),
                side(&hb, m).unwrap_or_else(|| "unset".into())
            ));
        }
    }
    out
}

/// The corners key a change keeps the radii by.
fn corners_key(d: &Value) -> String {
    let list: Vec<Value> = d.get("settings").and_then(|s| s.as_array()).cloned().unwrap_or_default();
    let mut m = crate::json::Map::new();
    m.insert("like".into(), d.get("like").cloned().unwrap_or(Value::Null));
    m.insert("corners".into(), Value::Array(list.iter().filter(|x| x.get("thing").and_then(|t| t.as_str()) == Some("corners") && !super::jsv::truthy(x.get("on"))).cloned().collect()));
    m.insert("tokens".into(), Value::Array(list.iter().filter(|x| x.get("source").and_then(|t| t.as_str()) == Some("token") && x.get("thing").and_then(|t| t.as_str()).map(|t| t.starts_with("--radius-")).unwrap_or(false)).cloned().collect()));
    crate::json::stringify(&Value::Object(m), 0)
}

fn data_value(d: &ThemeData) -> R<Value> {
    super::writer::saved_form(d)
}

/// `commitTheme(ctx, slug, data, {history, historyAfter, radii, stops})`:
/// the change built and saved under a rollback, then measured against the
/// build before it.
pub fn commit_theme(ctx: &Ctx, slug: &str, data: &mut ThemeData, opts: CommitOpts) -> R<Committed> {
    let cwd = ctx.project.cwd.clone();
    let f = theme_files(&cwd, slug);
    refuse_links(&cwd, slug)?;
    refuse_theme_source(&cwd, slug)?;
    for s in data.settings.iter_mut() {
        s.loaded_state = None;
    }
    let snap_before: Option<String> = if f.settings.exists() { std::fs::read_to_string(&f.settings).ok() } else { None };
    let mut notes: Vec<String> = vec![];
    let (past, dropped) = if opts.history { super::load::read_history_dropped(&cwd, &f.history)? } else { (vec![], 0) };
    let hist_name = f.history.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if dropped > 0 && past.is_empty() {
        notes.push(format!("{hist_name} was damaged, so a new undo history starts with this change (earlier steps cannot be undone)"));
    } else if dropped > 0 {
        notes.push(format!(
            "{dropped} damaged step{} in {hist_name} {} dropped; the {} after {} can still be undone",
            if dropped > 1 { "s" } else { "" },
            if dropped > 1 { "were" } else { "was" },
            past.len(),
            if dropped > 1 { "them" } else { "it" }
        ));
    }
    let data_now = same_text(&data_value(data)?);
    let noop = opts.history && super::load::parse_settings(snap_before.as_deref()).map(|a| same_text(&a) == data_now).unwrap_or(false);
    let stale = if noop && f.js.exists() { super::stale::stale_build(&cwd, slug, data)? } else { None };
    if let Some(st) = &stale {
        notes.push(format!("the build was not current ({st}), so it was built again from the settings"));
    }
    if noop && f.js.exists() && stale.is_none() {
        return Ok(Committed { notes, unchanged: true, ..Default::default() });
    }
    let saved = if !noop && snap_before.is_some() && f.js.exists() { super::settings::load_theme(&cwd, slug).ok() } else { None };
    let mut saved = saved;
    let stale_before = match &saved {
        Some(s) => super::stale::stale_build(&cwd, slug, s)?,
        None => None,
    };
    if let Some(st) = &stale_before {
        notes.push(format!("the build was not current ({st}), so the change is measured against the saved settings, built again"));
    }
    let js_name = f.js.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if snap_before.is_some() && !f.js.exists() {
        notes.push(format!("there was no last build ({js_name} is missing), so the token changes are not listed; the theme is built again"));
    }
    let css_now = || std::fs::read_to_string(&f.css).ok();
    // (Over a stale build, both are read once the saved settings are built
    // again, inside the rollback.)
    let mut css_before = if snap_before.is_some() && stale_before.is_none() { css_now() } else { None };
    let mut res_before: Option<Resolved> = if snap_before.is_some() && f.js.exists() && stale_before.is_none() {
        match super::resolved::resolved_tokens(ctx, slug) {
            Ok(r) => Some(r),
            Err(Fail::NotCloned(w)) => return Err(Fail::NotCloned(w)),
            Err(_) => {
                notes.push(format!("the last build ({js_name}) could not be read, so the token changes are not listed; the theme is built again"));
                None
            }
        }
    } else {
        None
    };
    // The settings before the change as the change read them.
    let before: Option<ThemeData> = super::load::parse_settings(snap_before.as_deref()).map(|mut b| {
        let (n, settings) = super::load::read_as_meant(&mut b, &cwd, None);
        super::load::theme_data_of(&b, settings, n)
    });
    let before_value = before.as_ref().map(data_value).transpose()?;
    let lifted_before: Vec<String> = before.as_ref().and_then(|b| b.lifted.clone()).unwrap_or_default();
    let module_now: Option<String> = if stale_before.is_none() && f.settings_ts.exists() { std::fs::read_to_string(&f.settings_ts).ok() } else { None };
    let kept_palette = super::palette::palette_recipe_unknown(&cwd, slug);
    if kept_palette && module_now.is_some() {
        return not_cloned("experimental theme editor: a change to a theme whose palette is kept as saved");
    }
    let unedited = module_now.as_deref().map(|m| super::stale::module_unedited(m) != Some(false)).unwrap_or(false);
    let data_v = data_value(data)?;
    let keep_stops: Option<Value> = opts.stops.clone().or_else(|| {
        let same_colors = before_value.is_some() && super::palette::palette_color_key(before_value.as_ref()) == super::palette::palette_color_key(Some(&data_v));
        if same_colors && unedited {
            let entries = before.as_ref().map(super::kept::entries_of);
            Some(super::kept::palette_stops_only(super::kept::stops_in(module_now.as_deref().unwrap(), kept_palette), entries.as_deref(), module_now.as_deref()))
        } else {
            None
        }
    });
    ctx.run.borrow_mut().keep_stops = keep_stops;
    let radii_now = if unedited { module_now.as_deref().and_then(super::kept::radii_in) } else { None };
    ctx.run.borrow_mut().keep_radii = opts.radii.clone().or_else(|| if before_value.as_ref().map(|b| corners_key(b) == corners_key(&data_v)).unwrap_or(false) { radii_now.clone() } else { None });
    let root_made = !f.root.exists();
    let dir_made = !f.dir.exists();
    let was = files::snapshot_dir(&f.dir);
    let mut wrote = Wrote::new();
    std::fs::create_dir_all(&f.dir).map_err(|e| files::io_fail(&e, &f.dir))?;
    let loops_before: Vec<String> = super::built::built_loops(&cwd, slug).into_iter().map(|l| l.key).collect();
    let result = (|| -> R<Built> {
        files::refuse_if_lock_lost()?;
        // The saved settings built first (inside the rollback), so the
        // change is measured against what they show.
        if let (Some(_), Some(sv)) = (&stale_before, saved.as_mut()) {
            match build_theme_steps(ctx, slug, sv, &mut wrote) {
                Ok(_) => {}
                Err(Fail::A(e)) if e.code == "ERR_PALETTE_GENERATION" && super::palette::palette_recipe_unknown(&cwd, slug) => {
                    return not_cloned("experimental theme editor: saved settings that do not build over a stale build (a palette kept as saved)");
                }
                Err(e) => return Err(e),
            }
            css_before = css_now();
            res_before = match super::resolved::resolved_tokens(ctx, slug) {
                Ok(r) => Some(r),
                Err(Fail::NotCloned(w)) => return Err(Fail::NotCloned(w)),
                Err(_) => {
                    notes.push(format!("the last build ({js_name}) could not be read, so the token changes are not listed; the theme is built again"));
                    None
                }
            };
        }
        let built = build_theme_steps(ctx, slug, data, &mut wrote);
        ctx.run.borrow_mut().keep_stops = None;
        let built = built?;
        files::refuse_if_lock_lost()?;
        if let Some(lp) = super::built::built_loops(&cwd, slug).into_iter().find(|l| !loops_before.contains(&l.key)) {
            return Err(aerr(
                format!(
                    "{}{}: the change makes these tokens read each other (with what {slug}.theme.ts or the base theme sets), so they would have no value at all. Nothing was changed.",
                    lp.path.join(" reads "),
                    lp.part.as_ref().map(|p| format!(" on {p}")).unwrap_or_default()
                ),
                vec![Suggestion { name: format!("{P} how {}", lp.path[0].trim_start_matches("--")), reason: Some("see what it takes".into()) }],
                "ERR_THEME_BAD_VALUE",
            ));
        }
        data.touch("lifted");
        data.lifted = Some(built.lifted.clone());
        let stops_now: Option<Value> = None;
        files::track(&f.dir, &mut wrote, || {
            let saved = super::writer::saved_form(data)?;
            files::write_whole(&f.settings, format!("{}\n", crate::json::stringify(&saved, 2)))?;
            let json_list = |l: &[String]| crate::json::stringify(&Value::Array(l.iter().map(|x| Value::String(x.clone())).collect()), 0);
            if let Some(after) = &opts.history_after {
                let from = after.len().saturating_sub(HISTORY_STEPS);
                files::write_whole(&f.history, json_list(&after[from..]))?;
            } else if let (Some(snap), true, false) = (&snap_before, opts.history, noop) {
                let mut steps = past.clone();
                steps.push(super::kept::step_text(snap, &cwd, radii_now.as_ref(), stops_now.as_ref()));
                let from = steps.len().saturating_sub(HISTORY_STEPS);
                files::write_whole(&f.history, json_list(&steps[from..]))?;
            }
            Ok(())
        })?;
        files::refuse_if_lock_lost()?;
        let _ = std::fs::remove_file(f.dir.join(NEW_MARKER));
        files::track(&f.dir, &mut wrote, || match super::writer::after_build(ctx, slug, data) {
            Err(Fail::NotCloned(w)) => Err(Fail::NotCloned(w)),
            Err(Fail::A(e)) if e.code == "ERR_THEME_BUSY" => Err(Fail::A(e)),
            _ => Ok(()),
        })?;
        Ok(built)
    })();
    let built = match result {
        Ok(b) => b,
        Err(e) => {
            ctx.run.borrow_mut().keep_stops = None;
            if e.code() == Some("ERR_THEME_BUSY") && !crate::commands::experimental::theme::lock::still_holds() {
                return Err(e);
            }
            let (failed, skipped) = files::restore_written(&was, &wrote);
            remove_empty(&f.dir.join("tokens"));
            if dir_made {
                remove_empty(&f.dir);
            }
            if root_made {
                remove_empty(&f.root);
            }
            if let Fail::NotCloned(w) = e {
                return Err(Fail::NotCloned(w));
            }
            if !failed.is_empty() || !skipped.is_empty() {
                return not_cloned("experimental theme editor: a failed change whose files could not all be put back");
            }
            let code = e.code().unwrap_or("").to_string();
            if ["ERR_UNKNOWN_THEME", "ERR_THEME_INVALID", "ERR_PALETTE_GENERATION", "ERR_WRITE_FAILED", "ERR_THEME_BUSY", "ERR_THEME_BAD_VALUE", "ERR_DEP_MISSING"].contains(&code.as_str()) {
                return Err(e);
            }
            return not_cloned("experimental theme editor: a build that failed for another cause");
        }
    };
    notes.extend(built.notes.iter().cloned());
    let mut out = Committed { warnings: built.warnings.clone(), lifted: built.lifted.iter().filter(|x| !lifted_before.contains(x)).cloned().collect(), ..Default::default() };
    let measured = (|| -> R<()> {
        let res = super::resolved::resolved_tokens(ctx, slug)?;
        let modes = data.modes();
        if let Some(rb) = &res_before {
            let same = |a: Option<&String>, b: Option<&String>| a.map(|x| x.to_lowercase()) == b.map(|x| x.to_lowercase()) || (a.is_none() && b.map(|x| x == "undefined").unwrap_or(false));
            let order: Vec<&str> = if modes.contains(&"light") { vec!["light", "dark"] } else { vec!["dark", "light"] };
            let side = |r: &Resolved, m: &str| if m == "light" { r.light.clone() } else { r.dark.clone() };
            for m in &order {
                let own = modes.contains(m);
                let (now_m, was_m) = (side(&res, m), side(rb, m));
                let (now_0, was_0) = (side(&res, modes[0]), side(rb, modes[0]));
                for (k, v) in &now_m {
                    if same(was_m.get(k), Some(v)) {
                        continue;
                    }
                    let is_modal = modal(ctx, k);
                    if !is_modal && *m == "dark" {
                        continue;
                    }
                    if is_modal && !own && same(was_m.get(k), was_0.get(k)) && same(Some(v), now_0.get(k)) {
                        continue;
                    }
                    out.changed.push(format!(
                        "{k}{}: {} -> {v}",
                        if is_modal && (modes.len() > 1 || !own) { format!(" ({m})") } else { String::new() },
                        was_m.get(k).cloned().unwrap_or_else(|| "undefined".into())
                    ));
                }
            }
            out.changed_parts.extend(part_token_changes(css_before.as_deref(), css_now().as_deref(), &modes));
        }
        let found = super::contrast::contrast_problems(ctx, data, &res)?;
        out.problem_list = found.iter().filter(|x| !super::contrast::is_check_note(x)).cloned().collect();
        out.problems = out.problem_list.iter().map(|x| x.text.clone()).collect();
        let before_list = match (&before, &res_before) {
            (Some(b), Some(rb)) => super::contrast::contrast_problems(ctx, b, rb)?,
            _ => vec![],
        };
        let had: Vec<String> = before_list.iter().map(|x| x.key.clone()).collect();
        out.new_problems = out.problem_list.iter().filter(|x| !had.contains(&x.key)).cloned().collect();
        out.left_problems = out
            .problem_list
            .iter()
            .filter(|x| had.contains(&x.key) && before_list.iter().find(|b| b.key == x.key).map(|b| b.text != x.text).unwrap_or(false))
            .map(|x| {
                let was_text = before_list.iter().find(|b| b.key == x.key).map(|b| b.text.clone()).unwrap_or_default();
                let was = jsr::exec(r"\bis ([\d.]+):1\b", "", &was_text).and_then(|m| m[1].clone());
                let mut y = x.clone();
                if let Some(w) = was {
                    y.text = format!("{} (it was {w}:1 before this change)", x.text);
                }
                y
            })
            .collect();
        notes.extend(found.iter().filter(|x| super::contrast::is_check_note(x) && (x.text.starts_with("not checked") || !had.contains(&x.key))).map(|x| x.text.clone()));
        out.res = res;
        Ok(())
    })();
    match measured {
        Ok(()) => {}
        Err(Fail::NotCloned(w)) => return Err(Fail::NotCloned(w)),
        Err(Fail::A(e)) => {
            let mut run = ctx.run.borrow_mut();
            if ctx.unchecked.is_none() && run.unchecked.is_none() {
                run.unchecked = Some(format!("checking it failed: {}", e.message));
            }
        }
    }
    out.notes = notes;
    out.before = before;
    out.res_before = res_before;
    Ok(out)
}

/// `commitTheme(ctx, slug, data, {history: false})` for a theme `new` makes.
pub fn commit_new_theme(ctx: &Ctx, slug: &str, data: &mut ThemeData) -> R<Committed> {
    if theme_files(&ctx.project.cwd, slug).settings.exists() {
        return not_cloned("experimental theme editor: a change over saved settings");
    }
    commit_theme(ctx, slug, data, CommitOpts::default())
}

/// `removeEmptyFolder(dir)`.
fn remove_empty(dir: &Path) {
    let _ = std::fs::remove_dir(dir);
}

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
    if !theme_files(cwd, slug).ts.exists() {
        // No source of its own yet: nothing to read.
        return Ok(());
    }
    not_cloned("experimental theme editor: the checks of a theme's own source")
}

/// `ownTokenCheck(ctx, slug, data)` (`refuseOwnTokenValues`): the theme's
/// own token values, judged before anything is written.
fn own_token_check(ctx: &Ctx, slug: &str) -> R<()> {
    if !theme_files(&ctx.project.cwd, slug).ts.exists() {
        // A theme with no source of its own sets no token of its own.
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
}

/// `commitTheme(ctx, slug, data, {history: false})`: a new theme built and
/// saved (the change with history is not ported yet).
pub fn commit_new_theme(ctx: &Ctx, slug: &str, data: &mut ThemeData) -> R<Committed> {
    let cwd = ctx.project.cwd.clone();
    let f = theme_files(&cwd, slug);
    refuse_links(&cwd, slug)?;
    refuse_theme_source(&cwd, slug)?;
    for s in data.settings.iter_mut() {
        s.loaded_state = None;
    }
    if f.settings.exists() {
        return not_cloned("experimental theme editor: a change over saved settings");
    }
    let notes: Vec<String> = vec![];
    let root_made = !f.root.exists();
    let dir_made = !f.dir.exists();
    let was = files::snapshot_dir(&f.dir);
    let mut wrote = Wrote::new();
    std::fs::create_dir_all(&f.dir).map_err(|e| files::io_fail(&e, &f.dir))?;
    let loops_before: Vec<String> = super::built::built_loops(&cwd, slug).into_iter().map(|l| l.key).collect();
    let result = (|| -> R<Built> {
        let built = build_theme_steps(ctx, slug, data, &mut wrote);
        ctx.run.borrow_mut().keep_stops = None;
        let built = built?;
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
        files::track(&f.dir, &mut wrote, || {
            let saved = super::writer::saved_form(data)?;
            files::write_whole(&f.settings, format!("{}\n", crate::json::stringify(&saved, 2)))
        })?;
        let _ = std::fs::remove_file(f.dir.join(NEW_MARKER));
        files::track(&f.dir, &mut wrote, || match super::writer::after_build(ctx, slug, data) {
            Err(Fail::NotCloned(w)) => Err(Fail::NotCloned(w)),
            _ => Ok(()),
        })?;
        Ok(built)
    })();
    let built = match result {
        Ok(b) => b,
        Err(Fail::NotCloned(w)) => {
            files::restore_written(&was, &wrote);
            remove_empty(&f.dir.join("tokens"));
            if dir_made {
                remove_empty(&f.dir);
            }
            if root_made {
                remove_empty(&f.root);
            }
            return Err(Fail::NotCloned(w));
        }
        Err(e) => {
            let (failed, skipped) = files::restore_written(&was, &wrote);
            remove_empty(&f.dir.join("tokens"));
            if dir_made {
                remove_empty(&f.dir);
            }
            if root_made {
                remove_empty(&f.root);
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
    let mut notes = notes;
    notes.extend(built.notes.iter().cloned());
    let mut res = Resolved::default();
    let mut problems: Vec<String> = vec![];
    let mut problem_list: Vec<super::contrast::ThemeProblem> = vec![];
    let mut new_problems: Vec<super::contrast::ThemeProblem> = vec![];
    match (|| -> R<()> {
        res = super::resolved::resolved_tokens(ctx, slug)?;
        let found = super::contrast::contrast_problems(ctx, data, &res)?;
        problem_list = found.iter().filter(|x| !super::contrast::is_check_note(x)).cloned().collect();
        problems = problem_list.iter().map(|x| x.text.clone()).collect();
        // (No settings before a new theme: every problem is the change's.)
        new_problems = problem_list.clone();
        notes.extend(found.iter().filter(|x| super::contrast::is_check_note(x)).map(|x| x.text.clone()));
        Ok(())
    })() {
        Ok(()) => {}
        Err(Fail::NotCloned(w)) => return Err(Fail::NotCloned(w)),
        Err(Fail::A(e)) => {
            let mut run = ctx.run.borrow_mut();
            if ctx.unchecked.is_none() && run.unchecked.is_none() {
                run.unchecked = Some(format!("checking it failed: {}", e.message));
            }
        }
    }
    Ok(Committed { changed: vec![], changed_parts: vec![], res, problems, problem_list, new_problems, left_problems: vec![], warnings: built.warnings, lifted: built.lifted, notes })
}

/// `removeEmptyFolder(dir)`.
fn remove_empty(dir: &Path) {
    let _ = std::fs::remove_dir(dir);
}

//! `renderSheet` (`_preview.mjs`) and `stampSheet` (`_context.mjs`): the
//! sheet of every component (or of one section) rendered with the theme,
//! and the stamp of the build the full sheet shows.

use crate::commands::experimental::theme_editor::catalog::{self, Binding};
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::err::R;
use crate::commands::experimental::theme_editor::preview::{self, refuse_over_irregular, render_key, rendered_from, with_render_key};
use crate::commands::experimental::theme_editor::settings::{shown, theme_files};
use crate::commands::experimental::theme_editor::types::ThemeData;
use crate::commands::experimental::theme_editor::{files, jsr, media, parts, writer};
use std::path::{Path, PathBuf};

/// What `renderSheet` gives: the file, as shown; how many components it
/// draws; the pages it left out; what a page in it cannot show.
pub struct Sheet {
    pub file: String,
    pub components: usize,
    pub skipped: Vec<String>,
    pub notes: Vec<String>,
}

/// `templateFiles(imports)`: each page template the sheet imports, as the
/// file the render folder holds for it.
fn template_files(imports: &[(String, Binding)]) -> R<Vec<(String, String)>> {
    let mut out = vec![];
    for (_, b) in imports {
        if let Some(t) = jsr::group(r"^\./templates/([a-z0-9-]+)\.tsx$", "", b.from(), 1) {
            out.push((format!("templates/{t}.tsx"), preview::template_page_source(&t)?));
        }
    }
    Ok(out)
}

/// The sheet page's source: `pageSource` of the showcase items, with the
/// theme, in the sheet layout. Also what the recording compares.
pub fn sheet_source(ctx: &Ctx, slug: &str, data: &ThemeData, group: Option<&str>) -> R<(String, preview::Showcase)> {
    let project = &ctx.project;
    let show = preview::showcase_items(project, group)?;
    let theme = writer::theme_imports(ctx, slug, data, &parts::render_dir(project))?;
    let title = format!("{slug}: every component{}", group.map(|g| format!(" ({g})")).unwrap_or_default());
    let source = catalog::page_source_of(&show.items, &show.imports, Some(&theme), "sheet", &title, group.unwrap_or(""));
    Ok((source, show))
}

/// The file a sheet goes to: one section to its own file, so the full
/// sheet stays whole.
pub fn sheet_file(cwd: &Path, slug: &str, group: Option<&str>) -> PathBuf {
    let full = theme_files(cwd, slug).sheet;
    match group {
        Some(g) => full.parent().unwrap().join(format!("sheet-{g}.html")),
        None => full,
    }
}

/// `renderSheet(ctx, slug, data, {group})`.
pub fn render_sheet(ctx: &Ctx, slug: &str, data: &ThemeData, group: Option<&str>) -> R<Sheet> {
    let project = &ctx.project;
    let (source, show) = sheet_source(ctx, slug, data, group)?;
    let out = sheet_file(&project.cwd, slug, group);
    let key = render_key(project, slug, &source, data.like.as_deref());
    let mut names: Vec<&str> = vec![];
    for it in &show.items {
        let n = it.get("name").and_then(|x| x.as_str()).unwrap_or("");
        if !names.contains(&n) {
            names.push(n);
        }
    }
    let result = Sheet { file: shown(&project.cwd, &out), components: names.len(), skipped: show.skipped.clone(), notes: show.notes.clone() };
    // Rendered from the same inputs before: the sheet is as it would be.
    if rendered_from(&out, &key) {
        return Ok(result);
    }
    let (html, _) = parts::render_generated_with(project, &format!("sheet-{slug}.mjs"), &source, &template_files(&show.imports)?, false)?;
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| files::io_fail(&e, dir))?;
    }
    refuse_over_irregular(&project.cwd, &out, "the sheet")?;
    // Written whole and renamed in, never through a link; an auto media
    // surface drawn on the side the app's measurement picks.
    let theme = writer::theme_imports(ctx, slug, data, &parts::render_dir(project))?;
    let sides = media::media_surface_sides(ctx, slug, data)?;
    files::write_whole(&out, with_render_key(&media::settle_media_sides(&html, &sides, &theme.mode), &key))?;
    Ok(result)
}

const SHEET_STAMP: &str = r"<!-- astryx: sheet of build ([0-9a-f]{16}) -->";

/// `stampSheet(file, slug, cwd)`: the full sheet records the build it
/// shows, so a later change tells a sheet that still matches (after an
/// undo) from one that does not.
pub fn stamp_sheet(file: &Path, slug: &str, cwd: &Path) -> R<()> {
    let Some(hash) = crate::commands::experimental::theme_editor::after::build_hash(cwd, slug) else { return Ok(()) };
    let Ok(text) = std::fs::read_to_string(file) else { return Ok(()) };
    let html = jsr::replace(SHEET_STAMP, "", &text, "");
    // At the end: a comment before the doctype would put the page in
    // quirks mode.
    match files::write_whole(file, format!("{}\n<!-- astryx: sheet of build {hash} -->\n", html.trim_end())) {
        Err(e) if e.code() == Some("ERR_THEME_BUSY") => Err(e),
        _ => Ok(()),
    }
}

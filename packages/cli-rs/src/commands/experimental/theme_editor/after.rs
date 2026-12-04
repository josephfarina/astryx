//! Port of `previewAfter(ctx, slug, data, png)` (`_context.mjs`): after a
//! change is saved, the sample page rendered again, the sheets marked out
//! of date, and (with --png) the pictures taken.

use super::context::{is_render_failure, render_cause, Ctx};
use super::err::{not_cloned, Fail, R};
use super::jsr;
use super::preview::{in_the_way_phrase, page_in_the_way, render_preview};
use super::settings::{shown, theme_files};
use super::tables::P;
use super::types::ThemeData;
use crate::json::{Map, Value};
use std::path::Path;

const STALE_MARK: &str = "<!-- astryx: sheet older than the theme -->";
const SHEET_STAMP: &str = r"<!-- astryx: sheet of build ([0-9a-f]{16}) -->";

/// `notChecked(cause)`: the "saved, not checked" report of a change.
pub fn not_checked(cause: Option<&str>) -> Value {
    match cause {
        Some(c) if !c.is_empty() => {
            let mut m = Map::new();
            m.insert("code".into(), Value::String("ERR_THEME_NOT_CHECKED".into()));
            m.insert("cause".into(), Value::String(c.to_string()));
            Value::Object(m)
        }
        _ => Value::Null,
    }
}

/// `buildHash(cwd, slug)`: a hash of the built stylesheet and module.
fn build_hash(cwd: &Path, slug: &str) -> Option<String> {
    use sha2::Digest;
    let f = theme_files(cwd, slug);
    let css = std::fs::read(&f.css).ok()?;
    let js = std::fs::read(&f.js).ok()?;
    let mut h = sha2::Sha256::new();
    h.update(&css);
    h.update(b"\0");
    h.update(&js);
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>()[..16].to_string())
}

/// `markSheetStale(file, slug, cwd)`: the notice at the top of a sheet the
/// last change made out of date; whether it is.
fn mark_sheet_stale(ctx: &Ctx, file: &Path, slug: &str, cwd: &Path) -> bool {
    if page_in_the_way(file).is_some() {
        return false;
    }
    let Ok(html) = std::fs::read_to_string(file) else { return false };
    let made = jsr::exec(SHEET_STAMP, "", &html).and_then(|m| m[1].clone());
    if made.is_some() && made == build_hash(cwd, slug) {
        if html.contains(STALE_MARK) {
            let clean = jsr::replace(&format!("{}<div[^>]*>[\\s\\S]*?</div>", jsr::escape(STALE_MARK)), "", &html, "");
            let _ = super::files::write_whole(ctx, file, &clean);
        }
        return false;
    }
    if html.contains(STALE_MARK) {
        return true;
    }
    let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let section = jsr::exec(r"^sheet-([a-z-]+)\.html$", "", &name).and_then(|m| m[1].clone());
    let again = format!("{P} show {slug}{}", section.map(|s| format!(" --section {s}")).unwrap_or_default());
    let banner = format!(
        "{STALE_MARK}<div style=\"position:sticky;top:0;z-index:9999;padding:8px 12px;background:#fff3cd;color:#3d2c00;font:14px system-ui,sans-serif;border-bottom:1px solid #e0c870\">This sheet shows {slug} as it was before the last change. Run {again} to make it again.</div>"
    );
    let next = if jsr::test(r"<body[^>]*>", "i", &html) {
        jsr::replace_fn(r"<body[^>]*>", "i", &html, |g| format!("{}{banner}", g[0].unwrap()))
    } else {
        format!("{banner}{html}")
    };
    let _ = super::files::write_whole(ctx, file, &next);
    true
}

/// `previewAfter(ctx, slug, data, png)`: `{preview, pictures, cutShort,
/// pictureProblem, notChecked, sheetStale?}` in the JS order.
pub fn preview_after(ctx: &Ctx, slug: &str, data: &ThemeData, png: bool) -> R<Map<String, Value>> {
    let cwd = &ctx.project.cwd;
    let mut preview: Option<String> = None;
    let mut cause = ctx.unchecked.clone();
    let f = theme_files(cwd, slug);
    let in_way = page_in_the_way(&f.preview).filter(|k| ["file", "link", "other"].contains(k));
    if let Some(k) = in_way {
        cause.get_or_insert_with(|| {
            format!(
                "{}, so the sample page was not made and the change was not rendered; move {}, then run {P} show {slug}",
                in_the_way_phrase(&shown(cwd, &f.preview), k, "the sample page"),
                if k == "link" { "the link" } else { "it" }
            )
        });
    } else {
        match render_preview(ctx, slug, data) {
            Ok(p) => preview = Some(p),
            Err(Fail::NotCloned(w)) => return Err(Fail::NotCloned(w)),
            Err(e) => {
                let code = e.code().map(String::from);
                let message = match &e {
                    Fail::A(a) => a.message.clone(),
                    Fail::NotCloned(_) => String::new(),
                };
                let st = std::fs::metadata(&f.preview).ok();
                cause.get_or_insert_with(|| {
                    if is_render_failure(&e) {
                        render_cause(&ctx.project, &message)
                    } else if let Some(c) = code.as_deref().filter(|c| ["ENOSPC", "EACCES", "EPERM", "EROFS", "EIO"].contains(c)) {
                        format!("preview.html could not be written ({}), so it still shows the theme as it was", if c == "ENOSPC" { "the disk is full" } else { c })
                    } else if code.as_deref() == Some("ERR_WRITE_FAILED") || st.as_ref().map(|s| !s.is_file()).unwrap_or(false) {
                        format!(
                            "preview.html could not be written ({} is {}; move it, then run {P} show {slug}), so it still shows the theme as it was",
                            shown(cwd, &f.preview),
                            if st.map(|s| s.is_dir()).unwrap_or(false) { "a folder" } else { "in the way" }
                        )
                    } else {
                        format!("checking it failed: {message}")
                    }
                });
            }
        }
    }
    if png && preview.is_some() {
        return not_cloned("experimental theme editor: the pictures a --png takes");
    }
    let sheet_stale = mark_sheet_stale(ctx, &f.sheet, slug, cwd);
    let mut names: Vec<String> = std::fs::read_dir(&f.dir).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
    // readdirSync's order: by name.
    names.sort();
    let sections_stale: Vec<String> = names.into_iter().filter(|n| jsr::test(r"^sheet-[a-z-]+\.html$", "", n) && mark_sheet_stale(ctx, &f.dir.join(n), slug, cwd)).collect();
    let mut out = Map::new();
    out.insert("preview".into(), preview.map(Value::String).unwrap_or(Value::Null));
    out.insert("pictures".into(), Value::Array(vec![]));
    out.insert("cutShort".into(), Value::Array(vec![]));
    out.insert("pictureProblem".into(), Value::Null);
    out.insert("notChecked".into(), not_checked(cause.as_deref()));
    if sheet_stale && sections_stale.is_empty() {
        out.insert("sheetStale".into(), Value::String(format!("sheet.html shows {slug} as it was before this change; {P} show {slug} makes it again")));
    } else if !sections_stale.is_empty() {
        let mut pages: Vec<String> = if sheet_stale { vec!["sheet.html".into()] } else { vec![] };
        pages.extend(sections_stale.iter().cloned());
        let mut again: Vec<String> = if sheet_stale { vec![format!("{P} show {slug} makes sheet.html again")] } else { vec![] };
        again.extend(sections_stale.iter().map(|n| format!("{P} show {slug} --section {} makes {n} again", jsr::replace(r"^sheet-|\.html$", "g", n, ""))));
        out.insert("sheetStale".into(), Value::String(format!("{} show {slug} as it was before this change; {}", pages.join(", "), again.join(", "))));
    }
    Ok(out)
}

//! Where an editor theme lives, and how its settings file is read: ports
//! from `_settings.mjs` (`themeFiles`, `loadTheme`, `editedThemes`, the
//! name helpers) and `foundation/fs/empty-folder.mjs`.

use super::err::{not_cloned, refuse, Extra, R};
use super::names::*;
use super::project::{base_installed, install_line};
use super::tables::{like, name_rule, P};
use super::jsr;
use std::path::{Path, PathBuf};

pub struct ThemeFiles {
    pub root: PathBuf,
    pub dir: PathBuf,
    pub settings: PathBuf,
    pub ts: PathBuf,
    pub settings_ts: PathBuf,
    pub js: PathBuf,
    pub css: PathBuf,
    pub history: PathBuf,
    pub preview: PathBuf,
    pub sheet: PathBuf,
    pub preview_png: PathBuf,
    pub pictures: PathBuf,
    pub sheet_png: PathBuf,
}

/// `themeFiles(cwd, slug)`.
pub fn theme_files(cwd: &Path, slug: &str) -> ThemeFiles {
    let dir = cwd.join("themes").join(slug);
    ThemeFiles {
        root: cwd.join("themes"),
        settings: dir.join(format!("{slug}.settings.json")),
        ts: dir.join(format!("{slug}.theme.ts")),
        settings_ts: dir.join(format!("{slug}.settings.ts")),
        js: dir.join(format!("{slug}.js")),
        css: dir.join(format!("{slug}.css")),
        history: dir.join(format!("{slug}.history.json")),
        preview: dir.join("preview.html"),
        sheet: dir.join("sheet.html"),
        preview_png: dir.join("preview.png"),
        pictures: dir.join(format!("{slug}.pictures.json")),
        sheet_png: dir.join("sheet.png"),
        dir,
    }
}

/// `fs.existsSync(p)`: true for a file, a folder, or a link to either.
pub fn exists(p: &Path) -> bool {
    std::fs::metadata(p).is_ok()
}

/// `isFolderOrLinkToOne(at)`.
pub fn is_folder_or_link_to_one(at: &Path) -> bool {
    match std::fs::symlink_metadata(at) {
        Ok(st) => st.is_dir() || (st.file_type().is_symlink() && std::fs::metadata(at).map(|m| m.is_dir()).unwrap_or(false)),
        Err(_) => false,
    }
}

pub const FOLDER_JUNK: [&str; 4] = [".DS_Store", ".gitkeep", "Thumbs.db", "desktop.ini"];

/// `folderIsEmpty(dir)`.
pub fn folder_is_empty(dir: &Path) -> bool {
    let Ok(st) = std::fs::symlink_metadata(dir) else { return true };
    if !st.is_dir() {
        return false;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    rd.flatten().all(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        FOLDER_JUNK.contains(&n.as_str()) || (std::fs::symlink_metadata(dir.join(&n)).map(|m| m.is_dir()).unwrap_or(false) && folder_is_empty(&dir.join(&n)))
    })
}

/// `refuseThemesNotFolder(cwd)`.
pub fn refuse_themes_not_folder(cwd: &Path) -> R<()> {
    let root = cwd.join("themes");
    let Ok(st) = std::fs::symlink_metadata(&root) else { return Ok(()) };
    if is_folder_or_link_to_one(&root) {
        return Ok(());
    }
    Err(refuse(
        "ERR_FILE_EXISTS",
        &format!(
            "themes in this app is {}, so no editor theme can be read or made: every theme goes in themes/<name>/. Rename or move it, then run the command again.",
            if st.file_type().is_symlink() { "a link that does not lead to a folder" } else { "a file, not a folder" }
        ),
        Extra::run(["ls -la themes"]),
    ))
}

/// The names in a folder, as `fs.readdirSync` lists them.
pub fn read_names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
    v.sort();
    v
}

/// `editedThemes(cwd)`, by name.
pub fn edited_themes(cwd: &Path) -> R<Vec<String>> {
    Ok(crate::commands::experimental::theme::context::edited_themes(&cwd.to_string_lossy())?)
}

/// `editedThemes(cwd, 'changed')`: the one changed last first (its history,
/// its built source or its settings, whichever it has), then by name.
pub fn edited_themes_changed(cwd: &Path) -> R<Vec<String>> {
    let names = edited_themes(cwd)?;
    let when = |d: &str| -> f64 {
        let f = theme_files(cwd, d);
        let t = [&f.history, &f.settings_ts, &f.settings].into_iter().find(|x| exists(x)).unwrap_or(&f.settings);
        std::fs::metadata(t).and_then(|m| m.modified()).ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
    };
    let mut timed: Vec<(String, f64)> = names.into_iter().map(|d| {
        let t = when(&d);
        (d, t)
    }).collect();
    timed.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then_with(|| crate::text::compare_text::compare_text(&a.0, &b.0)));
    Ok(timed.into_iter().map(|(d, _)| d).collect())
}

/// `usableNewName(cwd, name)`.
pub fn usable_new_name(cwd: &Path, name: &str) -> String {
    let base = if like().iter().any(|l| l == name) { format!("my-{name}") } else { name.to_string() };
    if slug_ok(&base) && !exists(&theme_files(cwd, &base).dir) {
        base
    } else {
        free_theme_name(cwd, &base)
    }
}

/// `freeThemeName(cwd, name)`.
pub fn free_theme_name(cwd: &Path, name: &str) -> String {
    for n in 2..1000 {
        let suffix = format!("-{n}");
        let head = jsr::slice16(name, 0, 64 - suffix.len());
        let candidate = format!("{}{suffix}", jsr::replace(r"-+$", "", &head, ""));
        if slug_ok(&candidate) && !exists(&theme_files(cwd, &candidate).dir) {
            return candidate;
        }
    }
    "<another name>".into()
}

/// `madeByEditor(file)`.
pub fn made_by_editor(file: &Path) -> bool {
    std::fs::read_to_string(file).map(|t| t.starts_with("// Generated by `astryx experimental theme editor")).unwrap_or(false)
}

/// `readHistory(file).steps.length`, for a history not there.
pub fn history_steps(file: &Path) -> R<usize> {
    let cwd = file.parent().and_then(|d| d.parent()).and_then(|d| d.parent()).unwrap_or(file);
    Ok(super::load::read_history(cwd, file)?.len())
}

pub const NEW_MARKER: &str = ".astryx-new.json";

/// `editorMadeFolder(cwd, slug)`.
pub fn editor_made_folder(cwd: &Path, slug: &str) -> R<bool> {
    let f = theme_files(cwd, slug);
    let first_line = std::fs::read_to_string(&f.ts).map(|t| t.split('\n').next().unwrap_or("").to_string()).unwrap_or_default();
    Ok(exists(&f.dir.join(NEW_MARKER)) || made_by_editor(&f.settings_ts) || history_steps(&f.history)? > 0 || first_line == format!("// The {slug} theme. `{P}` wrote this file once and never changes it again."))
}

/// `onBuiltIn(cwd, base, line)`.
pub fn on_built_in(cwd: &Path, base: &str, line: &str) -> Vec<String> {
    if base_installed(cwd, base) {
        vec![line.to_string()]
    } else {
        vec![install_line(cwd, &[format!("@astryxdesign/theme-{base}")]), line.to_string()]
    }
}

/// The editor themes in themes/ whose names are valid, by name.
fn themes_here(cwd: &Path, valid_only: bool) -> Vec<String> {
    let root = theme_files(cwd, "x").root;
    if !exists(&root) {
        return vec![];
    }
    read_names(&root).into_iter().filter(|d| (!valid_only || slug_ok(d)) && exists(&theme_files(cwd, d).settings)).collect()
}

fn quote_slice(s: &str, n: usize) -> String {
    jsr::slice16(s, 0, n)
}

/// `loadTheme(cwd, slug, skip)`: the settings of a theme, or a refusal
/// naming the command that makes it.
pub fn load_theme(cwd: &Path, slug: &str) -> R<super::types::ThemeData> {
    load_theme_skip(cwd, slug, &super::load::Skip::None)
}

/// `loadTheme(cwd, slug, skip)`.
pub fn load_theme_skip(cwd: &Path, slug: &str, skip: &super::load::Skip) -> R<super::types::ThemeData> {
    refuse_themes_not_folder(cwd)?;
    if !slug_ok(slug) {
        return Err(bad_name(cwd, slug));
    }
    let f = theme_files(cwd, slug);
    if !exists(&f.settings) {
        return Err(missing_theme(cwd, slug, &f)?);
    }
    super::load::load_saved(cwd, slug, skip)
}

/// The refusal of a name that is no theme name (`loadTheme`'s first branch).
fn bad_name(cwd: &Path, slug: &str) -> super::err::Fail {
    let whole = slug_for(&jsr::trim(slug).to_lowercase());
    let plain = typed_theme_name(slug);
    let named = slug_for(&plain);
    let camel_words = slug_for(&jsr::replace(r"([a-z0-9])([A-Z])", "g", &unlabeled_theme_name(slug), "$1-$2"));
    let exists_theme = |n: &str| !n.is_empty() && exists(&theme_files(cwd, n).settings);
    let readings = theme_name_readings(slug);
    let fixed = [named.clone(), whole, camel_words].into_iter().chain(readings.iter().cloned()).find(|n| exists_theme(n)).or_else(|| readings.first().cloned()).unwrap_or(named);
    let same = if exists(&theme_files(cwd, &fixed).settings) { Some(fixed.clone()) } else { None };
    let have = themes_here(cwd, true);
    let head = jsr::split(r"\s*[=:]\s*|\s+", "", slug)[0].clone();
    if same.is_none() && head != jsr::trim(slug) && slug_ok(&head) && exists(&theme_files(cwd, &head).settings) {
        return refuse(
            "ERR_INVALID_ARGUMENT",
            &format!("\"{}\" is not a theme name ({}); {head} is a theme here.", quote_slice(slug, 80), name_rule()),
            Extra { did_you_mean: vec![head.clone()], ..Extra::run([format!("{P} show {head}")]) },
        );
    }
    if same.is_none() && names_setting_as_typed(slug) {
        return refuse("ERR_INVALID_ARGUMENT", &format!("\"{}\" names a setting, not a theme; the theme comes first.", quote_slice(slug, 80)), Extra::run(have.iter().take(3).map(|h| format!("{P} show {h}"))));
    }
    let words: Vec<String> = jsr::split(r"\s*[,;|]\s*", "", slug).iter().map(|w| slug_for(jsr::trim(w))).filter(|w| !w.is_empty()).collect();
    if same.is_none() && words.len() > 1 {
        let existing: Vec<&String> = words.iter().filter(|w| slug_ok(w) && exists(&theme_files(cwd, w).settings)).collect();
        let run: Vec<String> = if !existing.is_empty() {
            existing.iter().map(|w| format!("{P} show {w}")).collect()
        } else if !have.is_empty() {
            have.iter().take(3).map(|h| format!("{P} show {h}")).collect()
        } else {
            vec![format!("{P} new {}", words[0])]
        };
        return refuse(
            "ERR_INVALID_ARGUMENT",
            &if !existing.is_empty() {
                format!("\"{}\" names more than one theme; a command takes one theme at a time.", quote_slice(slug, 80))
            } else {
                format!("\"{}\" names no theme here; the theme comes first.", quote_slice(slug, 80))
            },
            Extra::run(run),
        );
    }
    if same.is_none() && !jsr::test("[a-z0-9]", "i", slug) {
        let shown = if jsr::trim(slug).is_empty() { String::new() } else { format!(" (\"{}\" has no letter or digit)", quote_slice(slug, 20)) };
        let here = if have.is_empty() { String::new() } else { format!(" Themes here: {}.", have.iter().take(6).cloned().collect::<Vec<_>>().join(", ")) };
        return refuse(
            "ERR_INVALID_ARGUMENT",
            &format!("The theme name is empty{shown}.{here}"),
            Extra::run(if have.is_empty() { vec![format!("{P} new my-theme")] } else { have.iter().take(3).map(|t| format!("{P} show {t}")).collect() }),
        );
    }
    let message = format!("\"{}\" is not a theme name ({}).", quote_slice(slug, 80), name_rule());
    match same {
        Some(same) => refuse("ERR_INVALID_ARGUMENT", &message, Extra { did_you_mean: vec![same.clone()], ..Extra::run([format!("{P} show {same}")]) }),
        None if names_setting_as_typed(slug) => refuse("ERR_INVALID_ARGUMENT", &message, Extra::run(have.iter().take(3).map(|h| format!("{P} show {h}")))),
        None => refuse("ERR_INVALID_ARGUMENT", &message, Extra::run([format!("{P} new {fixed}")])),
    }
}

/// The refusal of a valid name with no settings file.
fn missing_theme(cwd: &Path, slug: &str, f: &ThemeFiles) -> R<super::err::Fail> {
    let have: Vec<String> = if exists(&f.root) { read_names(&f.root).into_iter().filter(|d| exists(&theme_files(cwd, d).settings)).collect() } else { vec![] };
    let plain = jsr::replace(r"^.*themes[\\/]", "", &slug.to_lowercase(), "");
    let plain = jsr::replace(r"[\\/].*$", "", &plain, "");
    let same = if have.contains(&plain) { Some(plain) } else { None };
    let src_dir = cwd.join("src").join("themes").join(slug);
    let other: Option<(PathBuf, String)> = [(f.dir.clone(), format!("themes/{slug}")), (src_dir, format!("src/themes/{slug}"))].into_iter().find(|(d, _)| exists(d));
    let is_like = like().iter().any(|l| l == slug);
    if same.is_none() && editor_made_folder(cwd, slug)? {
        return not_cloned("experimental theme editor: a theme folder that lost its settings");
    }
    let copied = if same.is_none() && exists(&f.dir) {
        read_names(&f.dir).into_iter().filter_map(|n| jsr::group(r"^(.+)\.settings\.json$", "", &n, 1)).find(|n| n != slug)
    } else {
        None
    };
    if copied.is_some() {
        return not_cloned("experimental theme editor: a theme folder copied from another theme");
    }
    if same.is_none() && other.as_ref().map(|(d, _)| d == &f.dir).unwrap_or(false) && !is_like && std::fs::symlink_metadata(&f.dir).map(|m| m.is_dir()).unwrap_or(false) && folder_is_empty(&f.dir) {
        return Ok(refuse("ERR_UNKNOWN_THEME", &format!("themes/{slug} is an empty folder: there is no theme {slug} yet. new makes it there."), Extra::run([format!("{P} new {slug}")])));
    }
    let copy_name = format!("{}Theme", camel(slug));
    if same.is_none() {
        if let Some((d, label)) = &other {
            if *label == format!("src/themes/{slug}")
                && !exists(&f.dir)
                && [format!("{copy_name}.ts"), format!("{copy_name}.doc.mjs"), format!("{slug}.fonts.css")].iter().any(|n| std::fs::read_to_string(d.join(n)).map(|t| t.contains("Written by `astryx experimental theme editor")).unwrap_or(false))
            {
                return Ok(refuse(
                    "ERR_UNKNOWN_THEME",
                    &format!("themes/{slug}/, the theme's source folder, is missing; src/themes/{slug}/ is the editor's app copy of it, left behind. `new {slug}` makes the theme again and writes the copy over (its settings are lost: restore themes/{slug}/ from version control to keep them)."),
                    Extra::run([format!("{P} new {slug}")]),
                ));
            }
        }
    }
    if same.is_none() && (other.is_some() || is_like) {
        let mut run: Vec<String> = Vec::new();
        if exists(&theme_files(cwd, &format!("my-{slug}")).settings) {
            run.push(format!("{P} show my-{slug}"));
        }
        if is_like {
            let name = usable_new_name(cwd, &format!("my-{slug}"));
            run.extend(on_built_in(cwd, slug, &format!("{P} new {name} --like {slug}")));
            if !base_installed(cwd, slug) {
                run.push(format!("{P} new {name}"));
            }
        } else {
            run.push(format!("{P} new {}", usable_new_name(cwd, &format!("my-{slug}"))));
        }
        let head = match &other {
            Some((_, label)) => format!("{label} is a theme the editor did not make (written by hand, or ejected)"),
            None => format!("{slug} is a built-in theme"),
        };
        return Ok(refuse(
            "ERR_UNKNOWN_THEME",
            &format!("{head}, so the editor does not change it. Make an editor theme with its own name instead{}.", if is_like { format!(", on top of {slug}") } else { String::new() }),
            Extra::run(run),
        ));
    }
    let cleaned = jsr::replace(r"^-+|-+$", "g", &jsr::replace(r"-{2,}", "g", slug, "-"), "");
    let cleaned_here = if cleaned != slug && slug_ok(&cleaned) && exists(&theme_files(cwd, &cleaned).settings) { Some(cleaned.clone()) } else { None };
    let near: Vec<String> = match (&same, &cleaned_here) {
        (Some(s), _) => vec![s.clone()],
        (None, Some(c)) => vec![c.clone()],
        _ => nearest(slug, &have, 3),
    };
    let new_name = usable_new_name(cwd, if cleaned.is_empty() { slug } else { &cleaned });
    let message = format!("There is no theme \"{slug}\" made by this command (no themes/{slug}/{slug}.settings.json).");
    if same.is_none() && names_setting(slug) {
        return Ok(refuse("ERR_UNKNOWN_THEME", &message, Extra::run(have.iter().take(3).map(|h| format!("{P} show {h}")))));
    }
    let run: Vec<String> = match &same {
        Some(s) => vec![format!("{P} show {s}")],
        None if !near.is_empty() => vec![format!("{P} show {}", near[0]), format!("{P} new {new_name}")],
        None => vec![format!("{P} new {new_name}")],
    };
    Ok(refuse("ERR_UNKNOWN_THEME", &message, Extra { did_you_mean: near, ..Extra::run(run) }))
}

/// `shown(cwd, f)`: a file as the results show it, relative to the project
/// with forward slashes.
pub fn shown(cwd: &Path, f: &Path) -> String {
    crate::commands::swizzle::jspath::relative(&cwd.to_string_lossy(), &f.to_string_lossy())
}

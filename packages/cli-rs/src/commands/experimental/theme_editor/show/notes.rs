//! The note readers `show` prints (`_edit.mjs`, `_context.mjs`): what the
//! settings list holds that does nothing there (`misplacedNotes`), what the
//! theme's own source sets over a setting (`ownOverSettingNotes`,
//! `ownSourceMaskNotes`), what phones show of it (`ownPhoneNotes`), and the
//! images and files of the theme the previews cannot show
//! (`themeImageNotes`).

use crate::commands::experimental::render::assets::{asset_ref, css_url_re, AssetRef};
use crate::commands::experimental::render::page::MAX_ASSET_BYTES;
use crate::commands::experimental::theme_editor::compile::js::js_str;
use crate::commands::experimental::theme_editor::compile::own_source::{own_part_tokens, own_tokens};
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::err::{not_cloned, R};
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::jsv::truthy;
use crate::commands::experimental::theme_editor::made::describe;
use crate::commands::experimental::theme_editor::settings::{shown, theme_files};
use crate::commands::experimental::theme_editor::tables::P;
use crate::commands::experimental::theme_editor::types::{Setting, ThemeData};
use indexmap::IndexMap;
use std::path::Path;

/// `PHONE_TYPE`: the type tokens the base theme's rule for phones sets
/// again.
pub const PHONE_TYPE: &str = r"^--font-family|^--(text-[a-z0-9-]+|font)-weight";
/// `PHONES`.
pub const PHONES: &str = "phones (touch screens below 1024px)";
/// `PHONE_SIZES_NOTE`.
pub const PHONE_SIZES_NOTE: &str = "phones (touch screens below 1024px wide) keep the base theme reading sizes; this applies on wider or mouse screens";

fn opt(s: &Setting, k: &str) -> Option<String> {
    s.fields.get(k).filter(|v| truthy(Some(v))).map(|v| js_str(Some(v)))
}

/// `misplaced(s)`: an entry of the theme's own fields, listed among its
/// settings.
pub fn misplaced(s: &Setting) -> bool {
    matches!(s.str("thing"), Some("mode" | "base"))
}

/// `misplacedNotes(slug, data)`.
pub fn misplaced_notes(slug: &str, data: &ThemeData) -> Vec<String> {
    data.settings
        .iter()
        .filter(|x| misplaced(x))
        .map(|x| {
            let thing = js_str(x.fields.get("thing"));
            let is = if thing == "mode" { data.mode.clone() } else { data.like.clone().unwrap_or_else(|| "none".into()) };
            format!(
                "misplaced: the settings list holds {thing} = {}, which does nothing there (the theme's {thing} is {is}); `{P} undo {slug} {thing}` removes it, and `{P} set {slug} {thing} <value>` sets the theme's {thing}",
                js_str(x.fields.get("value"))
            )
        })
        .collect()
}

/// `ownOverSettingNotes(cwd, slug, data)`: each token or property setting
/// the theme's own source sets itself, so the setting does not show.
pub fn own_over_setting_notes(cwd: &Path, slug: &str, data: &ThemeData) -> Vec<String> {
    let top = own_tokens(cwd, slug);
    let mut parts: IndexMap<String, IndexMap<String, Option<String>>> = IndexMap::new();
    let mut out = vec![];
    for x in &data.settings {
        let source = x.str("source").unwrap_or("");
        if source != "token" && source != "property" {
            continue;
        }
        let thing = js_str(x.fields.get("thing"));
        let Some(on) = opt(x, "on") else {
            if source == "token" && opt(x, "when").is_none() && top.contains_key(&thing) {
                let value = top.get(&thing).cloned().flatten();
                out.push(format!(
                    "{}: {slug}.theme.ts sets {thing} itself{}, so this setting does not show{}",
                    describe(x),
                    value.map(|v| format!(" ({v})")).unwrap_or_default(),
                    if jsr::test(PHONE_TYPE, "", &thing) { format!(" on wide screens (on {PHONES} it does: the editor repeats exact font settings there)") } else { String::new() }
                ));
            }
            continue;
        };
        let state = opt(x, "state").map(|s| format!(":{s}"));
        let when = opt(x, "when");
        let key = format!("{on}\0{}\0{}", when.clone().unwrap_or_else(|| "base".into()), state.clone().unwrap_or_default());
        let own = parts.entry(key).or_insert_with(|| own_part_tokens(cwd, slug, &on, when.as_deref().unwrap_or("base"), state.as_deref()));
        // A padding the own source sets on the rule wins over every padding
        // setting there, whichever sides each names.
        let shown_k = if own.contains_key(&thing) {
            Some(thing.clone())
        } else if jsr::test(r"^padding(-|$)", "", &thing) {
            own.keys().find(|k| jsr::test(r"^padding(-|$)", "", k)).cloned()
        } else {
            None
        };
        if let Some(k) = shown_k {
            out.push(format!(
                "{}: {slug}.theme.ts sets {k} on {on}{}{} itself{}, so this setting does not show there",
                describe(x),
                state.as_ref().map(|s| format!(" {s}")).unwrap_or_default(),
                when.as_ref().map(|w| format!(" when {w}")).unwrap_or_default(),
                own.get(&k).cloned().flatten().map(|v| format!(" ({v})")).unwrap_or_default()
            ));
        }
    }
    out
}

/// `ownSourceMaskNotes(ctx, cwd, slug, data, base)`: each whole-theme dial
/// whose tokens the theme's own source sets itself.
pub fn own_source_mask_notes(cwd: &Path, slug: &str, data: &ThemeData) -> R<Vec<String>> {
    if own_tokens(cwd, slug).is_empty() {
        return Ok(vec![]);
    }
    let dials = data.settings.iter().any(|s| s.str("source") == Some("dial") && opt(s, "on").is_none() && opt(s, "when").is_none() && opt(s, "state").is_none());
    if !dials {
        return Ok(vec![]);
    }
    not_cloned("experimental theme editor: the tokens a dial reaches that the theme's own source sets (dialTouched)")
}

/// `ownPhoneNotes(cwd, slug, data)`: the type tokens the theme's own source
/// sets as plain tokens, which the base theme's rule for phones sets again.
pub fn own_phone_notes(cwd: &Path, slug: &str, data: &ThemeData) -> R<Vec<String>> {
    if data.like.is_none() {
        return Ok(vec![]);
    }
    // Only a type token the source sets can be lost on phones.
    if !own_tokens(cwd, slug).keys().any(|k| jsr::test(PHONE_TYPE, "", k)) {
        return Ok(vec![]);
    }
    not_cloned("experimental theme editor: the type a theme's own source sets that phones lose (ownPhoneNotes)")
}

/// `themeImageNotes(ctx, slug)`: the images and files the theme's built
/// stylesheet names that the previews cannot show.
pub fn theme_image_notes(ctx: &Ctx, slug: &str) -> Vec<String> {
    let cwd = &ctx.project.cwd;
    let file = theme_files(cwd, slug).css;
    let Ok(css) = std::fs::read_to_string(&file) else { return vec![] };
    let dir = file.parent().unwrap().to_path_buf();
    let dir_s = dir.to_string_lossy().to_string();
    let root_s = cwd.to_string_lossy().to_string();
    let where_ = shown(cwd, &dir);
    let mut notes: IndexMap<String, String> = IndexMap::new();
    let re = css_url_re();
    for m in re.find_iter(&css) {
        let r = m.group(1).or(m.group(2)).or(m.group(3)).map(|g| &css[g]).unwrap_or("");
        let Some(named) = asset_ref(r, &dir_s, &root_s) else { continue };
        let key = match &named {
            AssetRef::Remote { clean, .. } | AssetRef::Missing { clean } | AssetRef::NotFile { clean, .. } | AssetRef::Unreadable { clean, .. } | AssetRef::File { clean, .. } => clean.clone(),
        };
        if notes.contains_key(&key) {
            continue;
        }
        let note = match &named {
            AssetRef::Remote { .. } => Some(format!("{key} is loaded from the network: the app loads it, but the previews (preview.html, sheet.html and their pictures) cannot, and show the theme without it.")),
            AssetRef::Missing { .. } => Some(if key.starts_with('/') {
                format!("{key} was not found in {}/, where a path from the site's root is read, so neither the previews nor the app show it.", shown(cwd, &cwd.join("public")))
            } else {
                format!("{key} was not found beside the theme ({where_}/), so neither the previews nor the app show it.")
            }),
            AssetRef::NotFile { .. } => Some(format!("{key} is not a regular file (a pipe, a device or a folder), so the previews do not read it and show the theme without it.")),
            AssetRef::Unreadable { file, .. } => Some(format!("{} cannot be read (no permission), so the previews show the theme without it; make it readable (chmod u+r) to show it.", shown(cwd, Path::new(file)))),
            AssetRef::File { file, .. } => {
                let bytes = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
                (bytes > MAX_ASSET_BYTES).then(|| {
                    format!(
                        "{} is {} MB, more than the {} MB a preview page carries per file; a smaller copy shows in the previews too.",
                        shown(cwd, Path::new(file)),
                        crate::commands::experimental::render::page::to_fixed1(bytes as f64 / 1048576.0),
                        MAX_ASSET_BYTES / 1048576
                    )
                })
            }
        };
        if let Some(n) = note {
            notes.insert(key, n);
        }
    }
    notes.into_values().collect()
}

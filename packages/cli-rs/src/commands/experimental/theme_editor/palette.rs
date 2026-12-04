//! Port of the palette sync and mapping in `_palette.mjs` (and
//! `keepShades` of `_settings.mjs`). Lane rust.29.

use super::err::{not_cloned, R};
use super::types::{Base, ThemeData};
use crate::json::{Map, Value};
use std::path::Path;

/// `syncPalette(cwd, slug, data, base)`: the palette files written for the
/// theme's colors; the notes it gives. Writes go through `super::files`.
pub fn sync_palette(_ctx: &super::context::Ctx, _cwd: &Path, _slug: &str, _data: &ThemeData, _base: &Base) -> R<Vec<String>> {
    not_cloned("experimental theme editor: syncPalette")
}

/// `paletteMapping(cwd, slug, data, base, tokenDefaults)`.
pub fn palette_mapping(_cwd: &Path, _slug: &str, _data: &ThemeData, _base: &Base, _token_defaults: &Map<String, Value>) -> R<Value> {
    not_cloned("experimental theme editor: paletteMapping")
}

/// `keepShades(pal, kept, base)`.
pub fn keep_shades(_pal: Value, _kept: Option<&Value>, _base: &Base) -> R<Value> {
    not_cloned("experimental theme editor: keepShades")
}

/// `syncPaletteRefs(cwd, slug, source, pal)`.
pub fn sync_palette_refs(_ctx: &super::context::Ctx, _cwd: &Path, _slug: &str, _source: &str, _pal: &Value) -> R<()> {
    not_cloned("experimental theme editor: syncPaletteRefs")
}

/// `paletteKeptAsSaved(cwd, slug, data, base)`.
pub fn palette_kept_as_saved(_cwd: &Path, _slug: &str, _data: &ThemeData, _base: &Base) -> R<bool> {
    not_cloned("experimental theme editor: paletteKeptAsSaved")
}

//! Port of `compileTheme(ctx, data, base)` (`_settings.mjs`): the settings
//! as a `defineTheme` object. Lane rust.28.

use super::context::Ctx;
use super::err::{not_cloned, R};
use super::types::{Base, ThemeData};
use crate::json::Value;

/// `compileTheme(ctx, data, base)`: the theme object (`{name, tokens,
/// components, …}`) as JSON; it sets `ctx.run` `theme_settings`,
/// `size_notes` and `compile_notes` as the JS sets them on `ctx`.
pub fn compile_theme(_ctx: &Ctx, _data: &mut ThemeData, _base: &Base) -> R<Value> {
    not_cloned("experimental theme editor: compileTheme")
}

/// `partsOf(ctx, s)`: the parts a setting lands on.
pub fn parts_of(_ctx: &Ctx, s: &super::types::Setting) -> R<Vec<String>> {
    if !super::jsv::truthy(s.fields.get("on")) {
        return Ok(vec![]);
    }
    not_cloned("experimental theme editor: partsOf")
}

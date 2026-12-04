//! Port of `compileTheme(ctx, data, base)` (`_settings.mjs`): the settings
//! as a `defineTheme` object, with the helpers it reads.

pub mod colors;
pub mod finish;
pub mod fonts;
pub mod js;
pub mod own_source;
pub mod parts;
pub mod reads;
pub mod saved;
pub mod sizes;
pub(crate) mod theme;

#[cfg(test)]
pub(crate) mod tests;

pub use finish::{background_color_layer, bar_reach, later_longhands_as_sides, role_reach, text_color_reaches_inside};
pub use fonts::{css_family, family_kind, family_spaces, font_of, fontsource_package_of};
pub use own_source::{local_module_file, own_part_tokens, own_source_files, own_source_token_values, own_tokens, theme_source_hash};
pub use parts::{
    bar_rows, block_sides, border_parts, census_states_of, control_of, corner_parts, drawn_value, fill_parts, focus_state_of, groups_of, grows_with_content, is_control_height, members_of, not_growing_whens, part_has_when, part_state, part_states, row_frame_of, sides_of, state_key,
    state_slot, wraps_one_control,
};
pub use reads::{badge_kept, badge_looks, base_component, color_on_whole_fill, color_prop_tokens, color_tokens_reached, column_line_tokens, field_edge_tokens, inner_prop_tokens, inner_text_tokens, main_text_size_token, names_token};
pub use saved::{describe, key_of, loaded_form, read_saved_states, saved_form, saved_setting, value_problem};
pub use sizes::{base_text_px, chat_radius_value, control_sizes, corner_px, corners_plain, length_px, pill_shapes, positional_corner_token, radio_circle, radius_at, radius_token_of, size_px, spacing_steps, text_px};

use super::context::Ctx;
use super::err::R;
use super::types::{Base, Setting, ThemeData};
use crate::json::Value;

/// `compileTheme(ctx, data, base)`: the theme object (`{name, tokens,
/// components, …}`) as JSON, in the JS object's key order; it sets
/// `ctx.run` `theme_settings`, `size_notes` and `compile_notes` as the JS
/// sets them on `ctx`, and reads each saved state in place as the JS does.
pub fn compile_theme(ctx: &Ctx, data: &mut ThemeData, base: &Base) -> R<Value> {
    theme::compile(ctx, data, base)
}

/// `partsOf(ctx, s)`: the parts a setting styles.
pub fn parts_of(ctx: &Ctx, s: &Setting) -> R<Vec<String>> {
    Ok(parts::parts_of(ctx, &s.fields, None))
}

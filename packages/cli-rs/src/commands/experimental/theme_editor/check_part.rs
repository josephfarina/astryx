//! `checkOne`'s checks of a setting on a part (`--on`, `--when`,
//! `--state`: the part, group, state and variant it names), its property
//! branch (a CSS property, checked over the css matcher), and the bits of
//! `checkTyped` that read a part (`_check.mjs`).

use super::check::Flags;
use super::context::Ctx;
use super::err::{not_cloned, R};
use super::types::ThemeData;
use crate::json::{Map, Value};

/// `checkSetting(...)` of a setting on a part, or of a part property (the
/// one check: see check_setting).
pub fn check_part(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, value: Option<&str>, flags: &Flags, unset: bool) -> R<Map<String, Value>> {
    super::checkone::check_typed(ctx, slug, data, thing, value, flags, unset)
}

/// The part-only bits of `checkTyped`, at their place: the light and dark
/// pair on a part's color property, a part typed in the setting's place,
/// a part read in a dial's value, and the label reads of a part property.
pub fn part_value_prelude(_ctx: &Ctx, _slug: &str, _data: &ThemeData, thing: &str, _value: &mut Option<String>, flags: &Flags, unset: bool) -> R<()> {
    if unset || (flags.on.is_none() && thing.starts_with("--")) {
        return Ok(());
    }
    not_cloned("experimental theme editor: the checks of a part's value as typed")
}

/// `checkOne`'s block for a setting on a part (`if (s.on && !isRole &&
/// !groupsOf(ctx)[s.on])` through the group's when and state).
pub fn check_part_scope(_ctx: &Ctx, _slug: &str, _data: &ThemeData, _s: &mut Map<String, Value>, _flags: &Flags, _v: &str, _unset: bool) -> R<()> {
    not_cloned("experimental theme editor: the checks of a setting with a scope")
}

/// `checkOne`'s property branch (`const prop = propertySpelling(thing)` to
/// the end, the unknown-thing refusal included).
#[allow(clippy::too_many_arguments)]
pub fn check_property(_ctx: &Ctx, _slug: &str, _data: &ThemeData, _thing: &str, _v: &str, _s: Map<String, Value>, _flags: &Flags, _unset: bool) -> R<Map<String, Value>> {
    not_cloned("experimental theme editor: the checks of a part's property")
}

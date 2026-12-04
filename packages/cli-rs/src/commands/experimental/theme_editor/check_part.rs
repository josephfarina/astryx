//! `checkOne`'s checks of a setting on a part (`--on`, `--when`,
//! `--state`: the part, group, state and variant it names) and its property
//! branch (a CSS property, checked over the css matcher) (`_check.mjs`).

use super::check::Flags;
use super::context::Ctx;
use super::err::{not_cloned, R};
use super::types::ThemeData;
use crate::json::{Map, Value};

/// `checkSetting(...)` of a setting on a part, or of a part property.
pub fn check_part(_ctx: &Ctx, _slug: &str, _data: &ThemeData, _thing: &str, _value: Option<&str>, _flags: &Flags, _unset: bool) -> R<Map<String, Value>> {
    not_cloned("experimental theme editor: the checks of a setting with a scope")
}

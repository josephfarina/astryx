//! `checkOne`'s token branch and `checkTypedValue` (`_check.mjs`): a design
//! token set for the whole theme, its value checked by the token's kind,
//! its loops, and what reads it.

use super::check::Flags;
use super::context::Ctx;
use super::err::{not_cloned, R};
use super::types::ThemeData;
use crate::json::{Map, Value};

/// `checkSetting(...)` of a token with no part scope.
pub fn check_token(_ctx: &Ctx, _slug: &str, _data: &ThemeData, _thing: &str, _value: Option<&str>, _flags: &Flags, _unset: bool) -> R<Map<String, Value>> {
    not_cloned("experimental theme editor: the checks of a token")
}

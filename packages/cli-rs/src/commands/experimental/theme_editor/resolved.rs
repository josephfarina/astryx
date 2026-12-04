//! Port of `resolvedTokens(ctx, slug)` (`_settings.mjs`): the built theme's
//! tokens in both modes, read through Core's own resolver.

use super::context::Ctx;
use super::err::{not_cloned, R};
use super::types::Resolved;

/// `resolvedTokens(ctx, slug)`.
pub fn resolved_tokens(_ctx: &Ctx, _slug: &str) -> R<Resolved> {
    not_cloned("experimental theme editor: the built theme's resolved tokens")
}

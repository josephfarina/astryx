//! `storedProblems(ctx, slug, data, skip)` (`_check.mjs`) for a theme of
//! whole-theme settings: every saved setting the editor no longer accepts.
//! A theme holding a setting on a part, or a part property, is checked by
//! readers not cloned yet.

use super::context::Ctx;
use super::err::{not_cloned, Fail, R};
use super::types::{Setting, ThemeData};
use super::typed_value as tv;

/// What a command changes or removes, which the checks pass over: a thing
/// (`skip` as a string) or a thing in one scope.
pub enum Skip<'a> {
    Thing(&'a str),
    Scoped(&'a Setting),
}

impl Skip<'_> {
    fn thing(&self) -> &str {
        match self {
            Skip::Thing(t) => t,
            Skip::Scoped(s) => s.str("thing").unwrap_or(""),
        }
    }
    fn replaced(&self, s: &Setting) -> bool {
        match self {
            Skip::Thing(t) => s.str("thing") == Some(*t),
            Skip::Scoped(x) => {
                let same = |k: &str| s.str(k).unwrap_or("") == x.str(k).unwrap_or("");
                s.str("thing") == x.str("thing") && same("on") && same("when") && same("state") && same("mode")
            }
        }
    }
}

/// Whether the theme's saved settings hold none the editor no longer
/// accepts. (A theme that holds one is refused, or built as an earlier
/// editor built it, by readers not cloned yet.)
pub fn stored_ok(ctx: &Ctx, slug: &str, data: &ThemeData, skip: Skip) -> R<()> {
    if data.settings.iter().any(|x| super::compile::js::truthy(&x.fields, "on") || x.str("source") == Some("property")) {
        return not_cloned("experimental theme editor: the checks of a saved setting on a part (storedProblems)");
    }
    let tokens = super::parts::token_defaults(&ctx.project);
    let found = || not_cloned("experimental theme editor: a saved setting the editor no longer accepts (storedProblems)");
    let palette = |t: &str| super::tables::palette_dials().iter().any(|d| *d == t);
    let skip_thing = skip.thing().to_string();
    for s in &data.settings {
        let thing = s.str("thing").unwrap_or("");
        if thing == skip_thing {
            continue;
        }
        let value = super::jsv::string(s.fields.get("value"));
        let mode = super::compile::js::truthy(&s.fields, "mode");
        if s.str("source") == Some("token") && !tokens.contains_key(thing) {
            return found();
        }
        if mode && s.str("source") == Some("dial") && !palette(thing) {
            return found();
        }
        if mode && super::jsr::test(r"^\s*light-dark\(", "i", &value) {
            return found();
        }
    }
    for (i, s) in data.settings.iter().enumerate() {
        if skip.replaced(s) || !(s.str("source") == Some("dial") && s.str("thing") == Some("font")) {
            continue;
        }
        let others = super::types::ThemeData { settings: data.settings.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, x)| x.clone()).collect(), ..data.clone() };
        match super::check::check_dial(slug, &super::check::dial_data(ctx, &others), "font", s.str("value"), &super::check::Flags::default(), false) {
            Ok(_) => {}
            Err(Fail::NotCloned(w)) => return Err(Fail::NotCloned(w)),
            Err(Fail::A(_)) => return found(),
        }
    }
    for s in &data.settings {
        let Some(v) = s.str("value") else { continue };
        if skip.replaced(s) {
            continue;
        }
        let plain = super::normal::normal_value_text(v);
        let clean = if super::jsr::test("font", "i", s.str("thing").unwrap_or("")) { super::normal::trim_inside_quotes(&plain) } else { plain };
        if clean != v {
            return found();
        }
    }
    let types_of = |t: &str| ctx.c.type_of(t).to_string();
    for s in &data.settings {
        let thing = s.str("thing").unwrap_or("");
        if s.str("source") != Some("token") || thing == skip_thing || !tokens.contains_key(thing) {
            continue;
        }
        let value = super::jsv::string(s.fields.get("value"));
        if tv::unknown_var_ref(&value, &tokens, thing, None).is_some() {
            return found();
        }
        let readers = super::check_token::props_reading(ctx, thing);
        let multiplied = super::check_token::multiplied_tokens(ctx).iter().any(|t| t == thing);
        let typed = tv::Typed { tokens: &tokens, type_of: &types_of, slug, readers: &readers, multiplied };
        match tv::check_typed_value(&typed, ctx.c.type_of(thing), &value, thing, true).and_then(|_| super::check_token::check_cycle(ctx, thing, &value, &tokens, data)) {
            Ok(()) => {}
            Err(Fail::NotCloned(w)) => return Err(Fail::NotCloned(w)),
            Err(Fail::A(_)) => return found(),
        }
    }
    Ok(())
}

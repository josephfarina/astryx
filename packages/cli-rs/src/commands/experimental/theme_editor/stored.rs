//! `storedProblems(ctx, slug, data, skip)` (`_check.mjs`) for a theme of
//! whole-theme settings: every saved setting the editor no longer accepts.
//! A setting on a part or a part property is checked where it applies
//! (its part, group, state and variant) and as `set` checks it typed.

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
    let tokens = super::parts::token_defaults(&ctx.project);
    let found = || not_cloned("experimental theme editor: a saved setting the editor no longer accepts (storedProblems)");
    if part_problem(ctx, slug, data, &skip, &tokens)? {
        return found();
    }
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
        match tv::check_typed_value(&typed, ctx.c.type_of(thing), &value, thing, true).and_then(|_| super::check_token::check_cycle(ctx, thing, &value, &tokens, data, None)) {
            Ok(()) => {}
            Err(Fail::NotCloned(w)) => return Err(Fail::NotCloned(w)),
            Err(Fail::A(_)) => return found(),
        }
    }
    Ok(())
}

/// The whole-theme dials that take no part.
const WHOLE_ONLY: [&str; 9] = ["surfaces", "buttons", "badges", "base", "mode", "vibrancy", "text-size", "headings", "type"];

/// Whether a saved setting on a part, or a part property, is one the
/// editor no longer accepts: where it applies names no part, group, state
/// or variant of this Core, or `set` refuses it as typed (storedProblems'
/// scope checks and its checkSetting of each part setting).
fn part_problem(ctx: &Ctx, slug: &str, data: &ThemeData, skip: &Skip, tokens: &crate::json::Map<String, crate::json::Value>) -> R<bool> {
    Ok(!part_problems(ctx, slug, data, skip, tokens)?.is_empty())
}

/// The saved settings of `data` the editor no longer accepts, as
/// storedProblems finds them with nothing skipped, less those refused only
/// for having no effect where they are saved (`noEffect`): each by its
/// place in `data.settings`.
pub fn refused_entries(ctx: &Ctx, slug: &str, data: &ThemeData) -> R<Vec<usize>> {
    let tokens = super::parts::token_defaults(&ctx.project);
    let mut out: Vec<usize> = part_problems(ctx, slug, data, &Skip::Thing(""), &tokens)?.into_iter().filter(|(_, no_effect)| !no_effect).map(|(i, _)| i).collect();
    for (i, s) in data.settings.iter().enumerate() {
        let Some(v) = s.str("value") else { continue };
        let plain = super::normal::normal_value_text(v);
        let clean = if super::jsr::test("font", "i", s.str("thing").unwrap_or("")) { super::normal::trim_inside_quotes(&plain) } else { plain };
        if clean != v && !out.contains(&i) {
            out.push(i);
        }
    }
    Ok(out)
}

/// storedProblems' checks of where each saved setting applies and of each
/// part setting as typed: the place of each setting refused, and whether
/// it is refused only for having no effect.
fn part_problems(ctx: &Ctx, slug: &str, data: &ThemeData, skip: &Skip, tokens: &crate::json::Map<String, crate::json::Value>) -> R<Vec<(usize, bool)>> {
    let mut found: Vec<(usize, bool)> = vec![];
    use super::compile::js::truthy;
    let skip_thing = skip.thing().to_string();
    let palette = |t: &str| super::tables::palette_dials().iter().any(|d| *d == t);
    let groups = super::compile::parts::groups_of(ctx);
    for (idx, s) in data.settings.iter().enumerate() {
        let thing = s.str("thing").unwrap_or("");
        if thing == skip_thing {
            continue;
        }
        let x = &s.fields;
        let on = super::compile::js::tf(x, "on");
        let t = on.and_then(|o| super::compile::parts::target(ctx, o));
        let source = s.str("source");
        let value = super::jsv::string(x.get("value")).replace("undefined", "");
        let problem = (|| {
            if let Some(o) = on {
                if t.is_none() && !groups.contains_key(o) && !(thing == "font" && ["body", "heading", "code"].contains(&o)) {
                    return true;
                }
            }
            if source == Some("token") && !tokens.contains_key(thing) {
                return true;
            }
            if source == Some("property") && on.is_none() {
                return true;
            }
            if source == Some("property") && !thing.starts_with("--") && !super::tables::css_properties().contains(thing) {
                return true;
            }
            if source == Some("property") && !thing.starts_with("--") && super::prop_problem::property_problem(thing, &value).is_some() {
                return true;
            }
            if source == Some("dial") && on.is_some() && (WHOLE_ONLY.contains(&thing) || palette(thing)) {
                return true;
            }
            if truthy(x, "mode") && source == Some("dial") && !palette(thing) {
                return true;
            }
            if truthy(x, "mode") && super::jsr::test(r"^\s*light-dark\(", "i", &value) {
                return true;
            }
            if let (Some(_), Some(st)) = (&t, super::compile::js::tf(x, "state")) {
                let read = super::compile::saved::saved_state_read(ctx, x).unwrap_or_else(|| st.to_string());
                if !super::part_scope::states_hold(&super::compile::parts::part_states(ctx, on.unwrap()), &read) {
                    return true;
                }
            }
            if let (Some(_), Some(w)) = (&t, super::compile::js::tf(x, "when")) {
                let values = super::compile::parts::variant_values(ctx, on.unwrap());
                for piece in w.split('+') {
                    let mut b = piece.split(':');
                    let (prop, v) = (b.next().unwrap_or(""), b.next().unwrap_or("undefined"));
                    match values.get(prop) {
                        None => return true,
                        Some(vals) if !vals.is_empty() && !vals.iter().any(|y| y == v) => return true,
                        _ => {}
                    }
                }
            }
            false
        })();
        if problem {
            found.push((idx, false));
        }
    }
    for (i, s) in data.settings.iter().enumerate() {
        if skip.replaced(s) || found.iter().any(|(j, _)| *j == i) {
            continue;
        }
        let source = s.str("source");
        if !(source == Some("property") || (source == Some("dial") && s.str("thing") == Some("font"))) {
            continue;
        }
        let x = &s.fields;
        let mut others = ThemeData { settings: data.settings.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, y)| y.clone()).collect(), ..data.clone() };
        if truthy(x, "mode") {
            others.mode = "both".into();
        }
        let get = |k: &str| super::compile::js::sf(x, k).map(String::from);
        let flags = super::check::Flags { on: get("on"), when: get("when"), state: get("state"), mode: get("mode"), only: truthy(x, "only"), saved: true, ..Default::default() };
        match super::check::check_setting(ctx, slug, &others, s.str("thing").unwrap_or(""), s.str("value"), &flags, false) {
            Ok(_) => {}
            Err(Fail::NotCloned(w)) => return Err(Fail::NotCloned(w)),
            Err(Fail::A(e)) => found.push((i, e.code == "ERR_THEME_NO_EFFECT")),
        }
    }
    Ok(found)
}

/// `storedProblems(ctx, slug, data, skip).length === 0`.
pub fn stored_none(ctx: &Ctx, slug: &str, data: &ThemeData, skip: Skip) -> R<bool> {
    match stored_ok(ctx, slug, data, skip) {
        Ok(()) => Ok(true),
        Err(Fail::NotCloned(w)) if w.contains("a saved setting the editor no longer accepts (storedProblems)") => Ok(false),
        Err(e) => Err(e),
    }
}

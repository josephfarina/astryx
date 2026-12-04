//! `checkOne`'s token branch (`_check.mjs`): a design token set for the
//! whole theme, refused when it is private, misspelt or a dial typed as a
//! flag, its value checked by the token's kind (`checkTypedValue`), its
//! loops (`checkCycle`), and the note on what reads it.

use super::check::Flags;
use super::checkone::{set_line, Scope};
use super::context::Ctx;
use super::err::{not_cloned, refuse, R};
use super::jsr;
use super::tables::{self, P};
use super::types::ThemeData;
use super::typed_value::{self as tv, CUSTOM_PROPERTY};
use crate::commands::experimental::theme::context::Extra;
use crate::discovery::package_manager::quote_command_argument as q;
use crate::json::{Map, Value};

/// `checkSetting(...)` of a token: the one check (see check_setting).
pub fn check_token(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, value: Option<&str>, flags: &Flags, unset: bool) -> R<Map<String, Value>> {
    super::checkone::check_typed(ctx, slug, data, thing, value, flags, unset)
}

/// `SOFT` (`_compiler.mjs`): tokens no rendered part need read.
const SOFT: &str = r"^--(color-data|color-syntax|syntax|duration|ease|z-|layer|breakpoint|text-display-\d|color-icon-[a-z]+$)";

/// The `dialWrites(token)` of `_check.mjs`: a token a dial writes.
fn dial_writes(token: &str) -> bool {
    super::palette::palette_tokens().iter().any(|t| t == token) || crate::commands::theme_build::palette::mapping::is_look_token(token) || jsr::test(r"^--(text-(heading|display)-\d-weight|radius-|spacing-|size-element-|font-size-)", "", token)
}

/// `multipliedTokens(project)`: the tokens Core's stylesheet multiplies by a
/// size inside calc().
pub fn multiplied_tokens(ctx: &Ctx) -> Vec<String> {
    let css = core_css(ctx);
    let mut out: Vec<String> = vec![];
    for m in jsr::match_all(r"var\((--[a-z0-9-]+)\)(?=\s*\*)", "gi", &css).into_iter().chain(jsr::match_all(r"\*\s*var\((--[a-z0-9-]+)\)", "gi", &css)) {
        let t = m[1].clone().unwrap_or_default().to_lowercase();
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// `@astryxdesign/core/astryx.css`, or none.
fn core_css(ctx: &Ctx) -> String {
    super::compile::parts::core_css(ctx).to_string()
}

/// `C.propsReading(tok)`: the CSS properties anything in the catalog reads
/// a token in.
pub fn props_reading(ctx: &Ctx, tok: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for t in ctx.c.map.values() {
        if let Some(own) = t.get("own").and_then(|o| o.as_object()) {
            for (prop, v) in own {
                if v.get("tokens").and_then(|x| x.as_object()).map(|x| x.contains_key(tok)).unwrap_or(false) && !out.contains(prop) {
                    out.push(prop.clone());
                }
            }
        }
        if let Some(inside) = t.get("inside").and_then(|o| o.as_object()) {
            for (k, v) in inside {
                if k == tok {
                    for p in v.as_array().into_iter().flatten().filter_map(|p| p.as_str()) {
                        if !out.iter().any(|x| x == p) {
                            out.push(p.to_string());
                        }
                    }
                }
            }
        }
    }
    out
}

/// `checkCycle(thing, value, TOKENS, data, cwd)` for a whole-theme token:
/// a value that reads, through the theme's tokens, the token it is set on.
pub fn check_cycle(ctx: &Ctx, thing: &str, value: &str, tokens: &Map<String, Value>, data: &ThemeData) -> R<()> {
    let cwd = &ctx.project.cwd;
    let own = super::compile::own_source::own_source_token_values(cwd, &data.name);
    let base_tokens = data.like.as_deref().and_then(|l| super::project::base_module(cwd, l)).map(|f| super::built::top_tokens_of(&f)).unwrap_or_default();
    let global_value = |t: &str| -> String {
        if let Some(v) = own.get(t) {
            if !v.is_null() {
                return super::jsv::string(Some(v));
            }
        }
        if let Some(s) = data.settings.iter().rev().find(|s| s.str("source") == Some("token") && s.str("thing") == Some(t) && !super::compile::js::truthy(&s.fields, "on")) {
            return super::jsv::string(s.fields.get("value"));
        }
        if let Some(Some(b)) = base_tokens.get(t) {
            return b.clone();
        }
        tokens.get(t).map(|v| super::jsv::string(Some(v))).unwrap_or_default()
    };
    let refs = |v: &str| -> Vec<String> { jsr::match_all(&format!(r"var\(\s*({CUSTOM_PROPERTY})"), "gi", v).into_iter().map(|m| m[1].clone().unwrap_or_default()).collect() };
    let mut path: Vec<String> = vec![];
    let mut seen: Vec<String> = vec![];
    fn reaches(t: &str, thing: &str, path: &mut Vec<String>, seen: &mut Vec<String>, own: &Map<String, Value>, slug: &str, global: &dyn Fn(&str) -> String, refs: &dyn Fn(&str) -> Vec<String>) -> bool {
        if t == thing {
            return true;
        }
        let key = format!("theme:{t}");
        if seen.contains(&key) {
            return false;
        }
        seen.push(key);
        path.push(if own.contains_key(t) { format!("{t} (set in {slug}.theme.ts)") } else { t.to_string() });
        if refs(&global(t)).iter().any(|r| reaches(r, thing, path, seen, own, slug, global, refs)) {
            return true;
        }
        path.pop();
        false
    }
    if refs(value).iter().any(|r| reaches(r, thing, &mut path, &mut seen, &own, &data.name, &global_value, &refs)) {
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("{thing} would read itself{}, so it would have no value at all.", if path.is_empty() { String::new() } else { format!(" through {}", path.join(", ")) }),
            Extra::run([format!("{P} set {} {thing} <a value that does not read {thing}>", data.name)]),
        ));
    }
    Ok(())
}

/// `baseReads(ctx, like, token)`: the base theme's own file reads the token.
fn base_reads(ctx: &Ctx, like: &str, token: &str) -> bool {
    super::base::base_theme_file(&ctx.project, like).ok().and_then(|f| std::fs::read_to_string(f).ok()).map(|t| jsr::test(&format!(r"var\({}[,)]", jsr::escape(token)), "", &t)).unwrap_or(false)
}

/// The token branch of `checkOne` (`thing.startsWith('--')`).
#[allow(clippy::too_many_arguments)]
pub fn token_branch(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, v: &str, mut s: Map<String, Value>, step: bool, unset: bool) -> R<Map<String, Value>> {
    let tokens = super::parts::token_defaults(&ctx.project);
    let how = format!("{P} how");
    let sc = Scope::of_setting(&s);
    if thing.starts_with("--_") {
        return Err(refuse("ERR_THEME_PRIVATE_TOKEN", &format!("\"{thing}\" is private to a component; themes cannot set it."), Extra::run([format!("{how} {}", q(thing))])));
    }
    let colonless = jsr::replace(r"\s*:+\s*$", "", thing, "");
    if !tokens.contains_key(thing) && colonless != thing && tokens.contains_key(&colonless) {
        return Err(refuse(
            "ERR_THEME_UNKNOWN_TOKEN",
            &format!("\"{thing}\" ends with a colon; the token is {colonless}."),
            Extra::run([format!("{P} set {slug} {colonless}{}", if v.is_empty() { String::new() } else { format!(" {}", q(&jsr::replace(r";+\s*$", "", v, ""))) })]),
        ));
    }
    let dial = jsr::replace("^-+", "", thing, "");
    if !tokens.contains_key(thing) && (tables::dial(&dial).is_some() || dial == "base" || dial == "mode") {
        return Err(refuse(
            "ERR_THEME_UNKNOWN_TOKEN",
            &format!("\"{thing}\" is not a design token; {dial} is a dial, typed without dashes."),
            Extra::run([set_line(slug, &dial, v, &sc.clone().without_mode(), unset)]),
        ));
    }
    if !tokens.contains_key(thing) {
        let role = jsr::replace(r"\b(brand|primary)\b", "", &jsr::replace(r"\bdanger\b", "", thing, "error"), "accent");
        let aliased = (role != thing && tokens.contains_key(&role)).then_some(role);
        let word = jsr::trim(jsr::replace("^-+(color-)?", "", thing, "").split('-').next().unwrap_or("")).to_string();
        let listed = if !word.is_empty() && tokens.keys().any(|k| k.contains(&word)) { format!("{how} --list tokens {word}") } else { format!("{how} --list tokens") };
        let styled = format!("--{}", jsr::replace(r"[_\s]+", "g", &jsr::replace(r"([a-z0-9])([A-Z])", "g", jsr::trim(&jsr::replace("^-+", "", thing, "")), "$1-$2"), "-").to_lowercase());
        let near = super::checkone::near_tokens(ctx, thing, &tokens);
        let meant = aliased.clone().or_else(|| if styled != thing && tokens.contains_key(&styled) { Some(styled.clone()) } else if near.len() == 1 { Some(near[0].clone()) } else { None });
        let extra = if let Some(a) = &aliased {
            format!(" The token for that role is {a}.")
        } else if meant.as_deref() == Some(styled.as_str()) {
            format!(" It reads as {styled}.")
        } else {
            String::new()
        };
        let mut run: Vec<String> = vec![];
        if let Some(m) = &meant {
            run.push(set_line(slug, m, v, &sc, unset));
        }
        run.push(listed);
        return Err(refuse("ERR_THEME_UNKNOWN_TOKEN", &format!("\"{thing}\" is not a design token.{extra}"), Extra { did_you_mean: meant.map(|m| vec![m]).unwrap_or(near), ..Extra::run(run) }));
    }
    let ty = ctx.c.type_of(thing).to_string();
    let on_flag = sc.on.as_ref().map(|o| format!(" --on {o}")).unwrap_or_default();
    if let (Some(mode), false) = (&sc.mode, unset) {
        if ty == "shadow" {
            return not_cloned("experimental theme editor: a shadow token for one mode");
        }
        let _ = mode;
        if ty != "color" {
            let a = if jsr::test("^[aeiou]", "", &ty) { "an" } else { "a" };
            let kind = if ty == "other" { "value of its own kind".to_string() } else { ty.clone() };
            return Err(refuse(
                "ERR_THEME_NO_MODE",
                &format!("{thing} is {a} {kind}, so it is the same in light and dark; drop --mode. Only colors differ by mode."),
                Extra::run([format!("{P} set {slug} {thing} {}{on_flag}", q(v))]),
            ));
        }
    }
    if sc.on.is_some() {
        return not_cloned("experimental theme editor: the checks of a token on a part");
    }
    s.insert("source".into(), Value::String("token".into()));
    if unset {
        return Ok(s);
    }
    if step {
        let dials: Vec<String> = tables::dials().keys().cloned().collect();
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("\"more\"/\"less\" work only on dials ({}). Give {thing} a {ty} value.", dials.join(", ")),
            Extra::run([set_line(slug, thing, &tv::example_of(&ty, thing), &sc, false)]),
        ));
    }
    let readers = props_reading(ctx, thing);
    let multiplied = multiplied_tokens(ctx).iter().any(|t| t == thing);
    let types_of = |t: &str| ctx.c.type_of(t).to_string();
    let typed = tv::Typed { tokens: &tokens, type_of: &types_of, slug, readers: &readers, multiplied };
    tv::check_typed_value(&typed, &ty, v, thing, data.settings.iter().any(|x| x.str("thing") == Some(thing)))?;
    if thing.starts_with("--size-element-") {
        return not_cloned("experimental theme editor: a control's size token checked as a control height");
    }
    check_cycle(ctx, thing, v, &tokens, data)?;
    if ctx.unchecked_now().is_some() {
        return Ok(s);
    }
    // No part scope: what reads the token in the whole theme.
    let reads = !ctx.c.any_reader(thing).is_empty() || jsr::test(SOFT, "", thing);
    if !reads {
        let fed: Vec<String> = tokens.iter().filter(|(k, val)| *k != thing && jsr::test(&format!(r"var\({}[,)]", jsr::escape(thing)), "", &super::jsv::string(Some(val)))).map(|(k, _)| k.clone()).collect();
        let note = if !fed.is_empty() {
            format!(
                "no part reads {thing} itself, but {} {} built from it, so the change shows wherever {} used{}",
                fed.iter().take(4).cloned().collect::<Vec<_>>().join(", "),
                if fed.len() > 1 { "are" } else { "is" },
                if fed.len() > 1 { "those are" } else { "that is" },
                if fed.iter().any(|k| k.starts_with("--color-syntax-")) { " (such as diff rows in code blocks)" } else { "" }
            )
        } else if data.like.as_deref().map(|l| base_reads(ctx, l, thing)).unwrap_or(false) {
            format!("the {} theme's own part styles read {thing}, so the change shows where they use it", data.like.as_deref().unwrap_or(""))
        } else if jsr::test(&format!(r"var\(\s*{}\s*[,)]", thing.replace('-', "\\-")), "", &core_css(ctx)) {
            format!("Core's stylesheet reads {thing} outside the parts the editor renders (such as the page behind them, the app shell), so the change shows where it is used")
        } else if dial_writes(thing) {
            format!("no part of this Core reads {thing}, and no token it feeds is read, so it changes nothing you see now; it is set as asked because a dial writes it too")
        } else {
            format!("no part the editor rendered reads {thing} (each part is rendered with its default props, each variant value and each look flag, so a state or a combination that reads it may be missed); it is set as asked, and reaches any part that reads it")
        };
        s.insert("note".into(), Value::String(note));
    }
    Ok(s)
}

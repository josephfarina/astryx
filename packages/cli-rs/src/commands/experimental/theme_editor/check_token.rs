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
pub fn check_cycle(ctx: &Ctx, thing: &str, value: &str, tokens: &Map<String, Value>, data: &ThemeData, element: Option<&Map<String, Value>>) -> R<()> {
    check_cycle_in(ctx, thing, value, tokens, data, &Scope::default(), element)
}

/// `globalValue(t)` on an element that sets custom properties of its own:
/// only what it sets can loop back there.
fn element_value(element: &Map<String, Value>, t: &str) -> String {
    match element.get(t) {
        None | Some(Value::Null) => String::new(),
        Some(v) if v.get("__js").is_some() => String::new(),
        v => super::jsv::string(v),
    }
}

/// `partRuleTokens(cwd, slug, like, part)`: the tokens a part's plain rule
/// holds as built (the base theme's, then the theme's own), CSS names.
fn part_rule_tokens(ctx: &Ctx, data: &ThemeData, part: &str) -> indexmap::IndexMap<String, Option<String>> {
    let cwd = &ctx.project.cwd;
    let built = super::built::block_of(&super::settings::theme_files(cwd, &data.name).js, &["components", part, "base"]);
    let base = data.like.as_deref().and_then(|l| super::project::base_module(cwd, l)).map(|f| super::built::block_of(&f, &["components", part, "base"])).unwrap_or_default();
    let mut out = indexmap::IndexMap::new();
    for (k, v) in base.into_iter().chain(built) {
        let key = if k.starts_with("--") { k } else { jsr::replace_with("[A-Z]", "g", &k, |m, _| format!("-{}", m[0].unwrap_or("").to_lowercase())) };
        out.insert(key, v);
    }
    out
}

/// `checkCycle(thing, value, TOKENS, data, cwd, scope)`: a value that reads,
/// in its own scope, the token it is set on.
pub fn check_cycle_in(ctx: &Ctx, thing: &str, value: &str, tokens: &Map<String, Value>, data: &ThemeData, scope: &Scope, element: Option<&Map<String, Value>>) -> R<()> {
    if scope.on.is_none() {
        return check_cycle_whole(ctx, thing, value, tokens, data, element);
    }
    let on = scope.on.clone().unwrap();
    let cwd = &ctx.project.cwd;
    let own = super::compile::own_source::own_source_token_values(cwd, &data.name);
    let base_tokens = data.like.as_deref().and_then(|l| super::project::base_module(cwd, l)).map(|f| super::built::top_tokens_of(&f)).unwrap_or_default();
    let settings: Vec<&super::types::Setting> = data.settings.iter().rev().collect();
    let rule = part_rule_tokens(ctx, data, &on);
    let part_value = |t: &str| -> Option<String> {
        let on_part: Vec<&&super::types::Setting> = settings.iter().filter(|s| s.str("source") == Some("token") && s.str("thing") == Some(t) && s.str("on") == Some(on.as_str())).collect();
        let same = on_part.iter().find(|s| s.str("state") == scope.state.as_deref() && s.str("when") == scope.when.as_deref());
        let set = same.or_else(|| on_part.iter().find(|s| s.str("state").is_none() && s.str("when").is_none()));
        if let Some(x) = set {
            if let Some(v) = x.fields.get("value") {
                return Some(super::jsv::string(Some(v)));
            }
        }
        rule.get(t).and_then(|v| v.clone())
    };
    let global_value = |t: &str| -> String {
        if let Some(e) = element {
            return element_value(e, t);
        }
        if let Some(v) = own.get(t).filter(|v| !v.is_null()) {
            return super::jsv::string(Some(v));
        }
        if let Some(s) = settings.iter().find(|s| s.str("source") == Some("token") && s.str("thing") == Some(t) && !super::compile::js::truthy(&s.fields, "on")) {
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
    #[allow(clippy::too_many_arguments)]
    fn reaches(t: &str, in_part: bool, thing: &str, on: &str, path: &mut Vec<String>, seen: &mut Vec<String>, own: &Map<String, Value>, slug: &str, part_value: &dyn Fn(&str) -> Option<String>, global: &dyn Fn(&str) -> String, refs: &dyn Fn(&str) -> Vec<String>) -> bool {
        if t == thing && in_part {
            return true;
        }
        let part = if in_part { part_value(t) } else { None };
        let local = part.is_some();
        let key = format!("{}:{t}", if local { "part" } else { "theme" });
        if seen.contains(&key) {
            return false;
        }
        seen.push(key);
        path.push(if local { format!("{t} (on {on})") } else if own.contains_key(t) { format!("{t} (set in {slug}.theme.ts)") } else { t.to_string() });
        let text = if local { part.unwrap() } else { global(t) };
        if refs(&text).iter().any(|r| reaches(r, local, thing, on, path, seen, own, slug, part_value, global, refs)) {
            return true;
        }
        path.pop();
        false
    }
    if refs(value).iter().any(|r| reaches(r, true, thing, &on, &mut path, &mut seen, &own, &data.name, &part_value, &global_value, &refs)) {
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("{thing} would read itself{}, so it would have no value at all.", if path.is_empty() { String::new() } else { format!(" through {}", path.join(", ")) }),
            Extra::run([format!("{P} set {} {thing} <a value that does not read {thing}> --on {on}", data.name)]),
        ));
    }
    Ok(())
}

/// `checkCycle` for a token with no part scope.
fn check_cycle_whole(ctx: &Ctx, thing: &str, value: &str, tokens: &Map<String, Value>, data: &ThemeData, element: Option<&Map<String, Value>>) -> R<()> {
    let cwd = &ctx.project.cwd;
    let own = super::compile::own_source::own_source_token_values(cwd, &data.name);
    let base_tokens = data.like.as_deref().and_then(|l| super::project::base_module(cwd, l)).map(|f| super::built::top_tokens_of(&f)).unwrap_or_default();
    let global_value = |t: &str| -> String {
        if let Some(e) = element {
            return element_value(e, t);
        }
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
pub fn token_branch(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, v: &str, mut s: Map<String, Value>, step: bool, unset: bool, element: Option<&Map<String, Value>>) -> R<Map<String, Value>> {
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
            return Err(shadow_for_one_mode(ctx, slug, data, thing, v, mode, &on_flag));
        }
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
    // The main or supporting text color on a part whose text sits on
    // Core's media surface inside it never reaches that text.
    if !unset && sc.on.is_some() && sc.state.is_none() && jsr::test(r"^--color-text-(primary|secondary)$", "", thing) {
        super::part_refusals::media_text_refusal(ctx, slug, &s, v)?;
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
    // A control's size token takes what a control's height takes: no
    // percentage. Only a typed value is refused.
    if !super::compile::js::truthy(&s, "saved") && thing.starts_with("--size-element-") && !super::missed::heights::control_height_value(v) {
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("{v} is not a size a control can take: {thing} is a control's height, which Core reads inside its own sums, so it takes a length and no percentage, as in {}.", set_line(slug, thing, "40px", &sc, false)),
            Extra::run([format!("{how} {thing}")]),
        ));
    }
    check_cycle_in(ctx, thing, v, &tokens, data, &sc, element)?;
    if ctx.unchecked_now().is_some() {
        return Ok(s);
    }
    if sc.on.is_some() {
        return on_parts(ctx, slug, data, thing, v, s, &sc);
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

/// `statusTwin(C, recorded, thing, when)`: a token named for one variant
/// value whose twin for another value the part reads.
fn status_twin(ctx: &Ctx, recorded: &[String], thing: &str, when: Option<&str>) -> bool {
    let w = when.unwrap_or("");
    let mut it = w.splitn(2, ':');
    let (wp, wv) = (it.next().filter(|x| !x.is_empty()), it.next());
    recorded.iter().any(|t| {
        ctx.c.variant_values(&ctx.project, t).iter().any(|(p, values)| {
            if wp.map(|x| x != p).unwrap_or(false) {
                return false;
            }
            values.iter().any(|v| {
                wv.map(|x| x == v).unwrap_or(true)
                    && jsr::test(&format!("-{}(-|$)", jsr::escape(v)), "", thing)
                    && values.iter().any(|o| o != v && ctx.c.all_reads(t).contains_key(&jsr::replace(&format!("-{}(-|$)", jsr::escape(v)), "", thing, &format!("-{o}$1"))))
            })
        })
    })
}

/// `C.fmtFeeds(list, target)`.
fn fmt_feeds(list: &[super::compiler::Feed], target: &str) -> String {
    let mut out: Vec<String> = vec![];
    for f in list {
        let t = format!(
            "{}{}{}",
            f.prop,
            if f.part.is_empty() { String::new() } else { format!(" on {}{}", f.part, if f.part != target { format!(" inside {target}") } else { String::new() }) },
            if f.when.is_empty() { String::new() } else { format!(" (when {})", f.when) }
        );
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out.into_iter().take(4).collect::<Vec<_>>().join(", ")
}

/// The token branch's checks of a token set on a part (`parts.length`).
fn on_parts(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, v: &str, mut s: Map<String, Value>, sc: &Scope) -> R<Map<String, Value>> {
    use super::check_token_on::check_token_on;
    let parts = super::compile::parts::parts_of(ctx, &s, None);
    if parts.is_empty() {
        return not_cloned("experimental theme editor: a token on a part that reaches no part");
    }
    let on = sc.on.clone().unwrap_or_default();
    let also = format!("{}{}", sc.state.as_ref().map(|x| format!(" --state {x}")).unwrap_or_default(), sc.mode.as_ref().map(|x| format!(" --mode {x}")).unwrap_or_default());
    let base_reads = |t: &str| super::compile::own_source::base_component_reads(&ctx.project.cwd, data.like.as_deref(), t).iter().any(|x| x == thing);
    let mut results: Vec<(String, Option<super::check_token_on::CheckFailure>)> = parts.iter().map(|t| (t.clone(), if base_reads(t) { None } else { check_token_on(ctx, slug, t, thing, v, P, sc.when.as_deref(), &also) })).collect();
    if results.len() == 1 {
        if let Some(r) = results[0].1.as_ref().filter(|r| !r.soft) {
            let held = super::compile::reads::held_size_token_for(ctx, sc.state.as_deref(), &results[0].0, thing, v, Some((r.soft, r.held.clone())));
            if let Some(h) = held {
                let said = format!("{} never reads {thing}: its text reads {h}, so the value goes into {h} on {}", results[0].0, results[0].0);
                let note = match s.get("note").and_then(|n| n.as_str()) {
                    Some(n) if !n.is_empty() => format!("{n}; {said}"),
                    _ => said,
                };
                s.insert("note".into(), Value::String(note));
                results[0].1 = None;
            }
        }
    }
    let recorded: Vec<&(String, Option<super::check_token_on::CheckFailure>)> = results.iter().filter(|(_, r)| !r.as_ref().map(|r| r.soft).unwrap_or(false)).collect();
    let hard: Vec<&&(String, Option<super::check_token_on::CheckFailure>)> = recorded.iter().filter(|(_, r)| r.is_some()).collect();
    let groups = super::compile::parts::groups_of(ctx);
    let fam = super::compile::js::family_of(&on);
    let spread = groups.contains_key(&on) || (fam.is_some() && parts.len() > 1);
    let has_note = |s: &Map<String, Value>| s.get("note").map(|n| super::jsv::truthy(Some(n))).unwrap_or(false);
    if recorded.is_empty() && fam.is_some() && !spread {
        let fam = fam.unwrap();
        let siblings: Vec<String> = groups.get(&fam).cloned().unwrap_or_default().into_iter().filter(|t| ctx.c.map.contains_key(t)).collect();
        let fam_results: Vec<(String, Option<super::check_token_on::CheckFailure>)> = siblings.iter().map(|t| (t.clone(), check_token_on(ctx, slug, t, thing, v, P, None, ""))).collect();
        if !fam_results.is_empty() && fam_results.iter().all(|(_, r)| r.is_some()) {
            let r = fam_results[0].1.clone().unwrap();
            let from = format!("--on {}", fam_results[0].0);
            return Err(refuse(
                "ERR_THEME_NO_EFFECT",
                &format!("No part of the {fam} group reads {thing}, so {on} cannot either. {}", r.message),
                Extra { also: r.also.clone(), ..Extra::run(r.run.iter().map(|x| x.replace(&from, &format!("--on {on}"))).collect::<Vec<_>>()) },
            ));
        }
        if !fam_results.is_empty() {
            let readers: Vec<String> = fam_results.iter().filter(|(_, r)| r.is_none()).map(|(t, _)| t.clone()).collect();
            s.insert("note".into(), Value::String(format!("{on} has no compiled record; checked against the {fam} group, where {} read {thing}", readers.join(", "))));
        }
    } else if !recorded.is_empty() && hard.len() == recorded.len() && !status_twin(ctx, &recorded.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>(), thing, sc.when.as_deref()) {
        let (t0, r0) = (&hard[0].0, hard[0].1.clone().unwrap());
        let from = format!("--on {t0}");
        return Err(refuse(
            "ERR_THEME_NO_EFFECT",
            &r0.message,
            Extra { also: r0.also.clone(), ..Extra::run(r0.run.iter().map(|x| if spread { x.replace(&from, &format!("--on {on}")) } else { x.clone() }).collect::<Vec<_>>()) },
        ));
    } else if !hard.is_empty() {
        let readers: Vec<String> = recorded.iter().filter(|(_, r)| r.is_none()).map(|(t, _)| t.clone()).collect();
        let msg = hard[0].1.as_ref().map(|r| r.message.clone()).unwrap_or_default();
        let instead = jsr::exec(r"reads: ([^.]+)\.", "", &msg).and_then(|m| m[1].clone());
        s.insert(
            "note".into(),
            Value::String(format!(
                "{}the editor's render of {} did not read it{}, so those stay as they were; each part is rendered with its default props, each variant value and each look flag, so a state or a combination that reads it may be missed",
                if readers.is_empty() { String::new() } else { format!("{} read {thing} and take this change; ", readers.join(", ")) },
                hard.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>().join(", "),
                instead.map(|i| format!(" ({} reads {i})", hard[0].0)).unwrap_or_default()
            )),
        );
    }
    if !has_note(&s) && !recorded.is_empty() {
        let fed = ctx.c.feeds(&recorded[0].0, thing);
        if !fed.is_empty() {
            s.insert("note".into(), Value::String(format!("feeds {}", fmt_feeds(&fed, &recorded[0].0))));
        }
    }
    let soft: Vec<&(String, Option<super::check_token_on::CheckFailure>)> = results.iter().filter(|(_, r)| r.as_ref().map(|r| r.soft).unwrap_or(false)).collect();
    if !has_note(&s) && !soft.is_empty() && soft.len() == results.len() {
        s.insert("note".into(), Value::String(soft[0].1.as_ref().unwrap().message.clone()));
    }
    Ok(s)
}

/// A shadow token given --mode: its colors can differ by mode inside the
/// value, as light-dark() per layer, the other mode's half kept from what
/// that mode shows now.
fn shadow_for_one_mode(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, v: &str, mode: &str, on_flag: &str) -> super::err::Fail {
    use super::css_color::{is_color_value, split_top};
    let other = if mode == "dark" { "light" } else { "dark" };
    let tokens = super::parts::token_defaults(&ctx.project);
    let saved = data.settings.iter().rev().find(|x| x.str("thing") == Some(thing) && !super::compile::js::truthy(&x.fields, "on") && (!x.fields.contains_key("mode") || x.str("mode") == Some(other))).and_then(|x| x.fields.get("value").map(|v| super::jsv::string(Some(v))));
    let base = ctx.run.borrow().base.clone();
    let now = saved.or_else(|| base.as_ref().and_then(|b| b.get(other)).and_then(|b| b.get(thing)).map(|x| super::jsv::string(Some(x)))).or_else(|| tokens.get(thing).map(|x| super::jsv::string(Some(x)))).unwrap_or_default();
    let color_of = |layer: &str| -> Option<String> { split_top(jsr::trim(layer), ' ').into_iter().find(|w| jsr::test(r"^light-dark\(", "i", w) || is_color_value(w)) };
    let half_of = |c: &str, m: &str| -> String {
        let inner = jsr::exec(r"^light-dark\((.*)\)$", "is", jsr::trim(c)).and_then(|x| x[1].clone());
        let halves: Vec<String> = inner.map(|i| split_top(&i, ',')).unwrap_or_default();
        if halves.len() == 2 { jsr::trim(&halves[if m == "light" { 0 } else { 1 }]).to_string() } else { c.to_string() }
    };
    let typed: Vec<String> = split_top(v, ',').into_iter().map(|x| jsr::trim(&x).to_string()).collect();
    let now_layers: Vec<String> = split_top(&now, ',').into_iter().map(|x| jsr::trim(&x).to_string()).collect();
    let paired = if typed.len() == now_layers.len() && typed.iter().all(|l| color_of(l).is_some()) && now_layers.iter().all(|l| color_of(l).is_some()) {
        Some(
            typed
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    let tc = color_of(l).unwrap();
                    let kept = half_of(&color_of(&now_layers[i]).unwrap(), other);
                    l.replacen(&tc, &if mode == "dark" { format!("light-dark({kept}, {tc})") } else { format!("light-dark({tc}, {kept})") }, 1)
                })
                .collect::<Vec<_>>()
                .join(", "),
        )
    } else {
        None
    };
    let n = now_layers.len();
    let message = format!(
        "--mode takes a plain color; {thing} mixes colors with sizes, so --mode cannot hold it. Its colors can still differ between light and dark: write each in the value as light-dark(<light>, <dark>).{}",
        if paired.is_some() { String::new() } else { format!(" Only the colors can differ: the {other} {thing} has {n} layer{} with their own sizes, so a value of {} changes the {other} mode too.", if n == 1 { "" } else { "s" }, typed.len()) }
    );
    let line = match &paired {
        Some(p) => format!("{P} set {slug} {thing} {}{on_flag}   # the colors in {mode} only, {other} kept", q(p)),
        None => format!("{P} set {slug} {thing} {}{on_flag}   # both modes", q(v)),
    };
    refuse("ERR_THEME_NO_MODE", &message, Extra::run([line]))
}

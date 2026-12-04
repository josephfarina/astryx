//! `checkOne`'s checks of a setting on a part (`_check.mjs`): the part or
//! group `--on` names (another case, a class name, a component, a plural, a
//! list, a typo, a state or variant or piece after the name), its variants
//! (`--when`) and states (`--state`), a paint an element inside the part
//! covers, a state that never applies there, and a group's variants and
//! states; with the state readers (`statesHold`, `paintedTogether`,
//! `sameState`, `stateSynonym`, `negatedState`, `stateMeant`,
//! `settableStates`) and `whenReading`.

use super::check::Flags;
use super::check_part::{add_note, set_line, with, BAD_VALUE};
use super::compile::js::{common_states, js_str, strs, tf, truthy, uniq, Obj};
use super::compile::parts::{focus_state_of, group, groups_of, has_target, own_of, part_component_docs, part_state, part_states, parts_of, rec, rec_field, target, target_keys, ARIA_STATES};
use super::compile::reads::{inner_prop_tokens, main_text_size_token, names_token};
use super::context::Ctx;
use super::err::{refuse, Extra, R};
use super::gate::typo_of;
use super::jsr;
use super::names::{closest_of, kebab, nearest};
use super::prop_problem::part_table;
use super::tables::{HOW, P};
use super::types::ThemeData;
use crate::discovery::package_manager::quote_command_argument as q;
use crate::json::{Map, Value};

const UNKNOWN_PART: &str = "ERR_THEME_UNKNOWN_PART";
const UNKNOWN_VARIANT: &str = "ERR_THEME_UNKNOWN_VARIANT";
const UNKNOWN_STATE: &str = "ERR_THEME_UNKNOWN_STATE";
const NO_EFFECT: &str = "ERR_THEME_NO_EFFECT";

fn is_group(ctx: &Ctx, name: &str) -> bool {
    groups_of(ctx).contains_key(name)
}

fn is_name(ctx: &Ctx, n: &str) -> bool {
    has_target(ctx, n) || is_group(ctx, n)
}

fn state_words() -> Vec<String> {
    strs(Some(part_table("stateWords")))
}

/// `STATE_SYNONYMS[word]`.
fn synonyms(word: &str) -> Option<Vec<String>> {
    part_table("stateSynonyms").get(word).map(|v| strs(Some(v)))
}

/// `statesHold(states, state)`: whether every `+` piece is one of them.
pub fn states_hold(states: &[String], state: &str) -> bool {
    state.split('+').all(|p| states.iter().any(|x| x == p))
}

/// `sameState(state, states)`.
pub fn same_state(state: &str, states: &[String]) -> Option<String> {
    let flat = |x: &str| jsr::replace(r"[-_\s]", "g", x, "").to_lowercase();
    states.iter().find(|x| flat(x) == flat(state)).cloned()
}

/// `stateSynonym(word, states)`.
pub fn state_synonym(word: &str, states: &[String]) -> Option<String> {
    synonyms(&word.to_lowercase()).unwrap_or_default().into_iter().find(|x| states.contains(x))
}

/// `negatedState(state, states)`.
pub fn negated_state(state: &str, states: &[String]) -> Option<String> {
    let w = state.to_lowercase();
    if synonyms(&w).is_some() {
        return None;
    }
    let denied = jsr::exec("^(?:un|non-?|not-?)([a-z][a-z-]*)$", "", &w)?[1].clone()?;
    same_state(&denied, states).or_else(|| synonyms(&denied).unwrap_or_default().into_iter().find(|x| states.contains(x)))
}

/// `stateMeant(state, states)`.
pub fn state_meant(state: &str, states: &[String]) -> Option<String> {
    synonyms(&state.to_lowercase()).unwrap_or_default().into_iter().find(|x| states.contains(x)).or_else(|| nearest(state, states, 3).into_iter().next())
}

/// `paintedTogether(ctx, part, pieces)`: whether Core paints a part in
/// every one of several states at once.
pub fn painted_together(ctx: &Ctx, part: &str, pieces: &[String]) -> bool {
    let kebab_of = |x: &str| jsr::replace_fn("[A-Z]", "g", x, |m| format!("-{}", m[0].unwrap_or("").to_lowercase()));
    let named = |cond: &str, p: &str| -> bool {
        if let Some((_, attr, _)) = ARIA_STATES.iter().find(|(n, _, _)| *n == p) {
            return cond.contains(&format!("{attr}="));
        }
        if let Some(a) = jsr::exec("^is([A-Z][a-z]+)$", "", p).and_then(|m| m[1].clone()) {
            if cond.contains(&format!("aria-{}=", a.to_lowercase())) {
                return true;
            }
        }
        jsr::test(&format!(r"(^|[\s,]){}=", jsr::escape(&kebab_of(p))), "", cond) || jsr::test(&format!(r":{}(?![\w-])", jsr::escape(p)), "", cond) || (p == "disabled" && cond.contains("disabled"))
    };
    let conds: Vec<String> = rec_field(ctx, part, "at").and_then(|a| a.as_object()).map(|a| a.values().flat_map(|by| by.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default()).collect()).unwrap_or_default();
    let interaction = |p: &str| common_states().iter().any(|x| x == p) && p != "disabled";
    let marked: Vec<&String> = pieces.iter().filter(|p| !interaction(p)).collect();
    let marked_ok = if marked.len() <= 1 { marked.iter().all(|p| conds.iter().any(|c| named(c, p))) } else { conds.iter().any(|c| marked.iter().all(|p| named(c, p))) };
    let interactive = strs(rec_field(ctx, part, "tags")).iter().any(|t| jsr::test("^(button|a|input|select|textarea|summary)$", "", t)) || conds.iter().any(|c| jsr::test(r":(hover|active|focus|focus-visible)\b", "", c));
    marked_ok && pieces.iter().filter(|p| interaction(p)).all(|p| interactive || conds.iter().any(|c| named(c, p)))
}

/// `settableStates(ctx, slug, data, part)`: the states `set` takes on a part.
pub fn settable_states(ctx: &Ctx, slug: &str, data: &ThemeData, part: &str) -> R<Vec<String>> {
    if target(ctx, part).is_none() {
        return Ok(vec![]);
    }
    let takes = |state: Option<&str>| -> R<bool> {
        let f = Flags { on: Some(part.to_string()), state: state.map(String::from), ..Default::default() };
        match super::check::check_setting(ctx, slug, data, "opacity", Some("1"), &f, false) {
            Ok(_) => Ok(true),
            Err(super::err::Fail::A(_)) => Ok(false),
            Err(e) => Err(e),
        }
    };
    let plain = takes(None)?;
    let mut out = vec![];
    for st in part_states(ctx, part) {
        if !plain || takes(Some(&st))? {
            out.push(st);
        }
    }
    Ok(out)
}

/// What `whenReading` gives: the same prop and value in other letters, and
/// a prop or value one typo from the one there.
pub struct WhenReading {
    pub written: Option<String>,
    pub meant: Option<String>,
}

/// `whenReading(when, props, variants)`.
pub fn when_reading(when: &str, props: &[String], variants: &indexmap::IndexMap<String, Vec<String>>) -> WhenReading {
    let conditions: Vec<String> = variants.keys().cloned().collect();
    let mut written = None;
    if let Some(m) = jsr::exec(r"^\s*([^:=\s]+)\s*[:=]\s*([^:=]+?)\s*$", "", when) {
        let (a, b) = (m[1].clone().unwrap_or_default(), m[2].clone().unwrap_or_default());
        let prop = props.iter().find(|x| x.to_lowercase() == a.to_lowercase()).cloned();
        let vals = prop.as_ref().and_then(|p| variants.get(p)).cloned().unwrap_or_default();
        let val = if vals.is_empty() { Some(b.clone()) } else { vals.iter().find(|x| x.to_lowercase() == b.to_lowercase()).cloned() };
        if let (Some(p), Some(v)) = (prop, val) {
            let read = format!("{p}:{v}");
            if read != when && !v.is_empty() {
                written = Some(read);
            }
        }
    }
    let parts: Vec<&str> = when.split(':').collect();
    let (p, wv) = (parts[0], parts.get(1).copied().unwrap_or(""));
    if wv.is_empty() || parts.len() > 2 {
        return WhenReading { written, meant: None };
    }
    let typo_in = |w: &str, list: &[String]| {
        let hits: Vec<&String> = list.iter().filter(|x| typo_of(w, x)).collect();
        (hits.len() == 1).then(|| hits[0].clone())
    };
    let all = uniq(props.iter().chain(conditions.iter()).cloned());
    let prop_meant = if all.iter().any(|x| x == p) { Some(p.to_string()) } else { typo_in(p, &all) };
    let vals = prop_meant.as_ref().and_then(|x| variants.get(x)).cloned().unwrap_or_default();
    let val_meant = if vals.is_empty() || vals.iter().any(|x| x == wv) { Some(wv.to_string()) } else { typo_in(wv, &vals) };
    WhenReading { written, meant: match (prop_meant, val_meant) {
        (Some(a), Some(b)) => Some(format!("{a}:{b}")),
        _ => None,
    } }
}

fn props_of(t: &Value) -> Vec<String> {
    strs(t.get("props"))
}

/// `checkOne`'s block for a setting on a part.
#[allow(clippy::too_many_arguments)]
pub fn check_part_scope(ctx: &Ctx, slug: &str, data: &ThemeData, s: &mut Obj, flags: &Flags, v: &str, unset: bool) -> R<()> {
    let thing = js_str(s.get("thing"));
    let tokens = super::parts::token_defaults(&ctx.project);
    let line = |s: &Obj| set_line(slug, &thing, v, s, unset);
    let on0 = js_str(s.get("on"));
    let is_role = thing == "font" && ["body", "heading", "code"].contains(&on0.as_str());
    if !is_role && !is_group(ctx, &on0) {
        let mut t = target(ctx, &on0);
        if t.is_none() {
            t = Some(unknown_part(ctx, slug, s, &thing, v, unset, &tokens)?);
        }
        let t = t.unwrap();
        let on = js_str(s.get("on"));
        if let Some(when) = tf(s, "when").map(String::from) {
            let variants = super::compile::parts::variant_values(ctx, &on);
            let conditions: Vec<String> = variants.keys().cloned().collect();
            let pieces: Vec<String> = when.split('+').map(String::from).collect();
            let with_piece = |i: usize, w: &str| pieces.iter().enumerate().map(|(j, x)| if j == i { w.to_string() } else { x.clone() }).collect::<Vec<_>>().join("+");
            let mut seen_props: Vec<String> = vec![];
            let tprops = props_of(&t);
            for (i, w) in pieces.iter().enumerate() {
                let reading = when_reading(w, &tprops, &variants);
                if let Some(written) = &reading.written {
                    let wp = with_piece(i, written);
                    return Err(refuse(UNKNOWN_VARIANT, &format!("--when \"{w}\" is written {written}."), Extra { did_you_mean: vec![wp.clone()], ..Extra::run([line(&with(s, &[("when", Some(&wp))]))]) }));
                }
                let bits: Vec<&str> = w.split(':').collect();
                let (p, wv) = (bits[0], bits.get(1).copied().unwrap_or(""));
                if wv.is_empty() || bits.len() > 2 {
                    return Err(refuse(BAD_VALUE, "--when takes <prop>:<value>, such as variant:primary.", Extra::run([format!("{HOW} {on}")])));
                }
                if seen_props.iter().any(|x| x == p) {
                    return Err(refuse(BAD_VALUE, &format!("--when names {p} twice ({when}); a part has one {p} at a time."), Extra::run([format!("{HOW} {on}")])));
                }
                seen_props.push(p.to_string());
                let when_run: Vec<String> = reading.meant.as_ref().map(|m| vec![line(&with(s, &[("when", Some(&with_piece(i, m)))]))]).unwrap_or_default();
                if !tprops.iter().any(|x| x == p) && !conditions.iter().any(|x| x == p) {
                    let mut run = when_run.clone();
                    run.push(format!("{HOW} {on}"));
                    return Err(refuse(
                        UNKNOWN_VARIANT,
                        &format!("{on} has no prop \"{p}\". It has: {}.", if tprops.is_empty() { "none".to_string() } else { tprops.join(", ") }),
                        Extra { did_you_mean: nearest(p, &tprops, 3), ..Extra::run(run) },
                    ));
                }
                let vals = variants.get(p).cloned().unwrap_or_default();
                if !vals.is_empty() && !vals.iter().any(|x| x == wv) {
                    let mut run = when_run.clone();
                    run.push(format!("{HOW} {on}"));
                    return Err(refuse(UNKNOWN_VARIANT, &format!("{on} has no {p} \"{wv}\". {p} is one of: {}.", vals.join(", ")), Extra { did_you_mean: nearest(wv, &vals, 3), ..Extra::run(run) }));
                }
            }
        }
        let states = part_states(ctx, &on);
        if let Some(st) = tf(s, "state").map(String::from) {
            s.insert("state".into(), Value::String(part_state(ctx, &on, &st)));
        }
        if let Some(st) = tf(s, "state").map(String::from) {
            if !st.contains('+') && !states_hold(&states, &st) {
                let same: Vec<String> = synonyms(&st.to_lowercase()).unwrap_or_default().into_iter().filter(|x| states.contains(x)).collect();
                if same.len() == 1 {
                    s.insert("stateNote".into(), Value::String(format!("read as --state {}: {on} marks the {st} moment as {}", same[0], same[0])));
                    s.insert("state".into(), Value::String(same[0].clone()));
                }
            }
        }
        let typed_states: Vec<String> = jsr::split(r"\s*(?:,|\/|&|\band\b)\s*|\s+", "", flags.state.as_deref().unwrap_or("")).into_iter().map(|x| jsr::trim(&x).to_lowercase()).filter(|x| !x.is_empty()).collect();
        let state_now = js_str(s.get("state"));
        if typed_states.len() > 1 && typed_states.iter().all(|x| states.contains(x)) && !states.contains(&state_now) {
            return Err(refuse(
                UNKNOWN_STATE,
                &format!("\"{}\" names {} states; --state takes one at a time.", flags.state.as_deref().unwrap_or(""), typed_states.len()),
                Extra { did_you_mean: typed_states.clone(), ..Extra::run(typed_states.iter().take(6).map(|st| line(&with(s, &[("state", Some(st))])))) },
            ));
        }
        let state = tf(s, "state").map(String::from);
        let meant = state.as_ref().and_then(|st| state_meant(st, &states));
        if let Some(st) = &state {
            let pieces: Vec<String> = st.split('+').map(String::from).collect();
            if st.contains('+') && states_hold(&states, st) && !painted_together(ctx, &on, &pieces) {
                return Err(refuse(
                    UNKNOWN_STATE,
                    &format!("Core never paints {on} {} at once, so a change there would match nothing. Name one state at a time.", pieces.join(" and ")),
                    Extra::run(pieces.iter().take(4).map(|x| line(&with(s, &[("state", Some(x))])))),
                ));
            }
            let denied = if !states_hold(&states, st) { negated_state(st, &states) } else { None };
            if let Some(denied) = denied {
                return Err(refuse(
                    UNKNOWN_STATE,
                    &format!("\"{st}\" is not a state of {on}: it names {on} when it is not {denied}, its rest look, which a setting with no --state gives."),
                    Extra::run([line(&with(s, &[("state", None)]))]),
                ));
            }
            if !states_hold(&states, st) {
                let holds = |k: &str| states_hold(&part_states(ctx, k), st);
                let inner: Vec<String> = if meant.is_some() {
                    vec![]
                } else {
                    let mut c: Vec<String> = target_keys(ctx).into_iter().filter(|k| k.starts_with(&format!("{on}-"))).collect();
                    c.extend(strs(rec_field(ctx, &on, "contains")));
                    uniq(c).into_iter().filter(|k| has_target(ctx, k) && holds(k)).take(3).collect()
                };
                let settable = settable_states(ctx, slug, data, &on)?;
                let mut run: Vec<String> = match &meant {
                    Some(m) => vec![line(&with(s, &[("state", Some(m))]))],
                    None => inner.iter().map(|k| line(&with(s, &[("on", Some(k))]))).collect(),
                };
                if meant.is_none() {
                    run.push(format!("{HOW} {}", q(&on)));
                }
                return Err(refuse(
                    UNKNOWN_STATE,
                    &format!(
                        "\"{st}\" is not a state of {on}. States: {}.{}",
                        if settable.is_empty() { "none".to_string() } else { settable.join(", ") },
                        if inner.is_empty() { String::new() } else { format!(" {} {} it.", inner.join(", "), if inner.len() > 1 { "have" } else { "has" }) }
                    ),
                    Extra { did_you_mean: meant.iter().cloned().collect(), ..Extra::run(run) },
                ));
            }
        }
    }
    let on = js_str(s.get("on"));
    // A fill or text color an element inside the part paints over.
    if !unset && !thing.starts_with("--") && !is_group(ctx, &on) && jsr::test("^(background(-color)?|color)$", "", &thing) {
        let prop = thing.clone();
        if let Some(r) = rec(ctx, &on) {
            let props: Vec<String> = if prop == "background" || prop == "background-color" { vec!["background".into(), "background-color".into()] } else { vec![prop.clone()] };
            let inner_toks: Vec<String> = r.get("inside").and_then(|x| x.as_object()).map(|o| o.iter().filter(|(_, ps)| strs(Some(ps)).iter().any(|x| props.contains(x))).map(|(t, _)| t.clone()).filter(|t| t.starts_with("--color-")).collect()).unwrap_or_default();
            let own = r.get("own").and_then(|o| o.as_object());
            if !super::jsv::truthy(r.get("media")) && !inner_toks.is_empty() && !props.iter().any(|x| own.and_then(|o| o.get(x)).map(|y| super::jsv::truthy(Some(y))).unwrap_or(false)) && !strs(r.get("line")).iter().any(|x| props.contains(x)) {
                let mut x = s.clone();
                x.shift_remove("only");
                return Err(refuse(
                    NO_EFFECT,
                    &format!("{on} draws no {prop} of its own: an element inside it paints it from {}, which paints over a {prop} set on {on}, so it would never show.", inner_toks.join(", ")),
                    Extra::run(inner_toks.iter().take(2).map(|t| set_line(slug, t, v, &x, unset))),
                ));
            }
        }
    }
    let state = tf(s, "state").map(String::from);
    if !unset && jsr::test("^(hover|active|focus|focus-visible|focus-within)$", "", state.as_deref().unwrap_or("undefined")) {
        let all = parts_of(ctx, s, None);
        let under: Vec<String> = all.iter().filter(|t| rec_field(ctx, t, "underInput").map(|x| !x.is_null()).unwrap_or(false)).cloned().collect();
        if !under.is_empty() && under.len() == all.len() {
            let holders = uniq(under.iter().filter_map(|t| rec_field(ctx, t, "underInput")).filter(|x| super::jsv::truthy(Some(x))).map(|x| js_str(Some(x))));
            let st = state.clone().unwrap();
            let mut run = vec![];
            if thing.starts_with("--") {
                run.push(line(&with(s, &[("state", None)])));
            }
            run.push(format!("{HOW} {}", q(&on)));
            return Err(refuse(
                NO_EFFECT,
                &format!(
                    "{} {} drawn under an invisible input that takes the pointer and the focus, so --state {st} on {} would never apply{}.",
                    under.join(", "),
                    if under.len() > 1 { "are" } else { "is" },
                    if under.len() > 1 { "them" } else { "it" },
                    if holders.is_empty() { String::new() } else { format!("; the input is inside {}, where {st} lands", holders.join(", ")) }
                ),
                Extra::run(run),
            ));
        }
    }
    if !unset && (state.as_deref() == Some("focus") || state.as_deref() == Some("focus-visible")) {
        let fparts: Vec<String> = parts_of(ctx, s, None).into_iter().filter(|t| focus_state_of(ctx, t).is_some()).collect();
        if !fparts.is_empty() && fparts.iter().all(|t| focus_state_of(ctx, t) == Some("focus-within")) {
            return Err(refuse(
                NO_EFFECT,
                &format!("{on} shows focus on its box, around the field itself, so {} never applies there; focus-within does (the box while the field inside has focus).", state.as_deref().unwrap()),
                Extra { did_you_mean: vec!["focus-within".into()], ..Extra::run([line(&with(s, &[("state", Some("focus-within"))]))]) },
            ));
        }
    }
    if !unset && ctx.unchecked_now().is_none() && matches!(state.as_deref(), Some("disabled" | "focus" | "focus-visible" | "focus-within" | "active")) {
        dead_state(ctx, slug, s, &thing, v, unset)?;
    }
    if !unset && state.is_some() && super::check_part::has_derived_pub(ctx) && thing == "spacing" {
        let expands = |t: &str| super::check_part::derived_of_pub(ctx, t).iter().any(|d| d["property"].as_str() == Some("padding") && d["expand"].as_str() == Some("container"));
        let named = target(ctx, &on).is_some().then(|| on.clone());
        let hit = match &named {
            Some(n) if expands(n) => Some(n.clone()),
            _ => parts_of(ctx, s, None).into_iter().find(|t| expands(t)),
        };
        if let Some(hit) = hit {
            let fixed = v.to_string();
            let run = if named.as_ref().map(|n| !expands(n)).unwrap_or(false) && !truthy(s, "only") {
                let mut x = s.clone();
                x.insert("only".into(), Value::Bool(true));
                set_line(slug, &thing, &fixed, &x, false)
            } else {
                set_line(slug, &thing, &fixed, &with(s, &[("state", None)]), false)
            };
            return Err(refuse(NO_EFFECT, &format!("Core sets {hit}'s inner padding (what sits edge to edge inside it) from a plain padding setting only, so with --state {} it would stay behind.", state.as_deref().unwrap()), Extra::run([run])));
        }
    }
    if is_group(ctx, &on) && (truthy(s, "when") || truthy(s, "state")) {
        group_scope(ctx, slug, s, &thing, v, unset)?;
    }
    Ok(())
}

/// The part `--on` names when it names no part as typed.
#[allow(clippy::too_many_arguments)]
fn unknown_part(ctx: &Ctx, slug: &str, s: &mut Obj, thing: &str, v: &str, unset: bool, tokens: &Map<String, Value>) -> R<Value> {
    let on = js_str(s.get("on"));
    let line = |s: &Obj| set_line(slug, thing, v, s, unset);
    let mut lower = jsr::replace(r"[\u2010-\u2015\u2212]", "g", &on, "-");
    lower = jsr::replace(r#"^[\s,;:.'"`]+|[\s,;:.'"`]+$"#, "g", &lower, "");
    lower = jsr::trim(&lower).to_string();
    lower = jsr::replace(r"^<\/?\s*|\s*\/?>$", "g", &lower, "");
    lower = jsr::replace(r"^\.", "", &lower, "");
    lower = jsr::replace("^astryx-", "", &lower, "");
    lower = jsr::replace("([a-z0-9])([A-Z])", "g", &lower, "$1-$2").to_lowercase();
    let dashed = jsr::replace(r"[\s_]+", "g", jsr::trim(&lower), "-");
    let by_word = if jsr::test("^[a-z]+$", "", &lower) { super::part_words::part_for_word(&lower).map(String::from) } else { None };
    let typo_parts: Vec<String> = {
        let words = super::part_words::part_words();
        let mut candidates: Vec<String> = target_keys(ctx);
        candidates.extend(groups_of(ctx).keys().cloned());
        candidates.extend(words.iter().filter(|(_, on)| is_name(ctx, on)).map(|(w, _)| w.clone()));
        let candidates: Vec<String> = candidates.into_iter().filter(|n| *n != lower && *n != dashed).collect();
        uniq(closest_of(&dashed, &candidates).into_iter().map(|n| if is_name(ctx, &n) { n } else { words.get(&n).map(|x| x.to_string()).unwrap_or(n) }))
    };
    let singular = [lower.clone(), dashed.clone()]
        .iter()
        .flat_map(|w| vec![jsr::replace("ies$", "", w, "y"), jsr::replace("(ch|sh|x|s)es$", "", w, "$1"), jsr::replace("s$", "", w, "")])
        .find(|x| *x != lower && is_name(ctx, x));
    let listed = jsr::test(r",|\/|&|\band\b", "", &lower);
    if !is_name(ctx, &dashed) && (listed || singular.is_none()) {
        let pieces: Vec<String> = jsr::split(r"\s*(?:,|\/|&|\band\b)\s*|\s+", "", &lower).into_iter().map(|x| jsr::trim(&x).to_string()).filter(|x| !x.is_empty()).collect();
        let part_of = |w: &str| -> Option<String> {
            if is_name(ctx, w) {
                return Some(w.to_string());
            }
            [jsr::replace("ies$", "", w, "y"), jsr::replace("s$", "", w, "")].into_iter().find(|x| x != w && is_name(ctx, x))
        };
        let found: Vec<Option<String>> = pieces.iter().map(|p| part_of(p)).collect();
        let parts = uniq(found.iter().flatten().cloned());
        let missing: Vec<&String> = pieces.iter().zip(found.iter()).filter(|(_, f)| f.is_none()).map(|(p, _)| p).collect();
        if pieces.len() > 1 && !parts.is_empty() && (missing.is_empty() || (listed && parts.len() > 1)) {
            return Err(refuse(
                UNKNOWN_PART,
                &format!(
                    "\"{on}\" names {} parts; --on takes one part at a time{}.",
                    pieces.len(),
                    if missing.is_empty() { String::new() } else { format!(" ({} is not a part you can style)", missing.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join(", ")) }
                ),
                Extra { did_you_mean: parts.clone(), ..Extra::run(parts.iter().take(6).map(|p| line(&with(s, &[("on", Some(p))])))) },
            ));
        }
    }
    let named = if is_name(ctx, &lower) {
        Some(lower.clone())
    } else if is_name(ctx, &dashed) {
        Some(dashed.clone())
    } else if singular.is_some() {
        singular.clone()
    } else if typo_parts.len() == 1 {
        Some(typo_parts[0].clone())
    } else {
        by_word.filter(|b| is_name(ctx, b))
    };
    if named.is_none() && jsr::test("^(page|body|app|background|page-background)$", "i", &on) && has_target(ctx, "app-shell") {
        return Err(refuse(
            UNKNOWN_PART,
            &format!("\"{on}\" is not a part name; the page behind your parts is app-shell (a background there shows in every AppShell variant)."),
            Extra { did_you_mean: vec!["app-shell".into()], ..Extra::run([line(&with(s, &[("on", Some("app-shell"))]))]) },
        ));
    }
    if let Some(n) = &named {
        return Err(refuse(UNKNOWN_PART, &format!("\"{on}\" is not a part name; the part is {n}."), Extra { did_you_mean: vec![n.clone()], ..Extra::run([line(&with(s, &[("on", Some(n))]))]) }));
    }
    let mut holders: Vec<String> = target_keys(ctx).into_iter().filter(|n| dashed.starts_with(&format!("{n}-"))).collect();
    holders.sort_by(|a, b| b.len().cmp(&a.len()));
    let holder = holders.into_iter().next();
    if let Some(holder) = &holder {
        let rest = dashed[holder.len() + 1..].to_string();
        let record = rec(ctx, holder);
        let variant = record.and_then(|r| r.get("attrs")).and_then(|a| a.as_object()).and_then(|a| a.iter().find(|(_, vals)| vals.as_array().map(|x| x.iter().any(|y| y.as_str() == Some(rest.as_str()))).unwrap_or(false)).map(|(k, _)| k.clone()));
        let tstates = target(ctx, holder).map(|t| strs(t.get("states"))).unwrap_or_default();
        if state_words().contains(&rest) || tstates.contains(&rest) {
            return Err(refuse(
                UNKNOWN_PART,
                &format!("\"{on}\" is not a part name; it is {holder} when {rest}, set on {holder} --state {rest}."),
                Extra { did_you_mean: vec![holder.clone()], ..Extra::run([line(&with(s, &[("on", Some(holder)), ("state", Some(&rest))]))]) },
            ));
        }
        if let Some(variant) = variant {
            let when = format!("{variant}:{rest}");
            return Err(refuse(
                UNKNOWN_PART,
                &format!("\"{on}\" is not a part name; it is {holder} with {variant} {rest}, set on {holder} --when {variant}:{rest}."),
                Extra { did_you_mean: vec![holder.clone()], ..Extra::run([line(&with(s, &[("on", Some(holder)), ("when", Some(&when))]))]) },
            ));
        }
        let held = strs(record.and_then(|r| r.get("contains")));
        let last = |x: &str| x.split('-').last().unwrap_or("").to_string();
        let names_piece = if !held.is_empty() { held.iter().any(|k| last(k) == last(&rest)) } else { record.and_then(|r| r.get("innerSets")).and_then(|x| x.as_object()).map(|o| !o.is_empty()).unwrap_or(false) };
        if names_piece {
            let kthing = kebab(thing);
            let toks = inner_prop_tokens(ctx, holder, &kthing);
            let main = if !truthy(s, "state") && kthing == "font-size" && jsr::test("^(?:title|heading)$", "", &rest) { main_text_size_token(ctx, holder, tokens) } else { None };
            if let Some(main) = main.filter(|m| unset || !names_token(v, m)) {
                let _ = main;
                add_note(s, &format!("\"{on}\" is drawn inside {holder}: {} {holder}", if unset { "undone from" } else { "set on" }));
                s.insert("on".into(), Value::String(holder.clone()));
                if truthy(s, "only") && !super::compile::saved::only_fits(s, None) {
                    s.shift_remove("only");
                    if !unset {
                        let n = js_str(s.get("note"));
                        s.insert("note".into(), Value::String(format!("{n}; {holder} is styled on its own already, so --only changes nothing: it is saved without it")));
                    }
                }
            } else {
                let x = with(s, &[("on", Some(holder))]);
                let run: Vec<String> = if toks.is_empty() { vec![line(&x)] } else { toks.iter().map(|tok| set_line(slug, tok, v, &x, unset)).collect() };
                return Err(refuse(
                    UNKNOWN_PART,
                    &format!("\"{on}\" is not a part name; what it names is drawn inside {holder}, the part to set it on{}.", if toks.is_empty() { String::new() } else { format!(", where its {kthing} comes from {}", toks.join(", ")) }),
                    Extra { did_you_mean: vec![holder.clone()], ..Extra::run(run) },
                ));
            }
        }
    }
    let mut all_names = target_keys(ctx);
    all_names.extend(groups_of(ctx).keys().cloned());
    let near = nearest(&jsr::replace("s$", "", &on.to_lowercase(), ""), &all_names, 3);
    let typo: Vec<String> = near.iter().filter(|n| typo_of(&lower, n)).cloned().collect();
    if let Some(moved) = target(ctx, &js_str(s.get("on"))) {
        return Ok(moved);
    }
    let mut run = vec![];
    if typo.len() == 1 {
        run.push(line(&with(s, &[("on", Some(&typo[0]))])));
    }
    let first = jsr::replace("s$", "", &lower, "").split('-').next().unwrap_or("").to_string();
    run.push(format!("{HOW} --list parts {}", q(if first.is_empty() { "button" } else { &first })));
    run.push(format!("{HOW} {}", q(&on)));
    Err(refuse(UNKNOWN_PART, &format!("\"{on}\" is not a part you can style."), Extra { did_you_mean: near, ..Extra::run(run) }))
}

/// A state that depends on the element, where it can never apply.
fn dead_state(ctx: &Ctx, slug: &str, s: &Obj, thing: &str, v: &str, unset: bool) -> R<()> {
    let state = js_str(s.get("state"));
    let on = js_str(s.get("on"));
    let all = parts_of(ctx, s, None);
    let own_json = |t: &str| own_of(ctx, t).map(|o| crate::json::stringify(&Value::Object(o.clone()), 0)).unwrap_or_else(|| "{}".into());
    let own_empty = |t: &str| own_of(ctx, t).map(|o| o.is_empty()).unwrap_or(true);
    let keys = |t: &str, st: &str| own_json(t).contains(&format!(":{st}"));
    let tstates = |t: &str| target(ctx, t).map(|x| strs(x.get("states"))).unwrap_or_default();
    let disables = |t: &str| -> bool {
        let marks = |n: &str, doc: &Value| -> bool {
            let at = doc.get("importPath").and_then(|x| x.as_str()).and_then(|p| p.split('/').last()).map(String::from);
            match at {
                Some(at) if !at.is_empty() => std::fs::read_to_string(ctx.project.core_dir.join("dist").join(&at).join(format!("{n}.js"))).map(|t| t.contains("aria-disabled")).unwrap_or(false),
                _ => false,
            }
        };
        part_component_docs(ctx, t).iter().any(|(name, doc)| doc.get("props").and_then(|p| p.as_object()).map(|p| p.keys().any(|k| jsr::test("disabled", "i", k))).unwrap_or(false) || marks(name, doc))
    };
    let holds_content = |t: &str| part_component_docs(ctx, t).iter().any(|(_, doc)| doc.get("props").and_then(|p| p.as_object()).map(|p| p.iter().any(|(k, x)| k == "children" || jsr::test(r"\bReact(Node|Element)\b", "", &js_str(x.get("type")).replace("undefined", "")))).unwrap_or(false));
    let focusable = |t: &str| jsr::test(":focus(?!-within)", "", &own_json(t));
    let dead: Vec<String> = all
        .iter()
        .filter(|t| {
            !tstates(t).contains(&state)
                && ((own_empty(t) && !(state == "focus-within" && holds_content(t)))
                    || ((state == "focus" || state == "focus-visible") && !focusable(t))
                    || (state == "disabled" && !keys(t, "disabled") && !own_json(t).contains("aria-disabled") && !disables(t))
                    || (state == "active" && !keys(t, "active"))
                    || (state == "focus-within" && !keys(t, "focus-within") && !focusable(t) && !holds_content(t)))
        })
        .cloned()
        .collect();
    if all.is_empty() || dead.len() != all.len() {
        return Ok(());
    }
    let bare = own_empty(&dead[0]);
    let within = keys(&dead[0], "focus-within");
    let inline_always = rec_field(ctx, &dead[0], "inline").and_then(|i| i.get("")).and_then(|x| x.as_object()).cloned().unwrap_or_default();
    let ring_token: Option<String> = if state.starts_with("focus") {
        inline_always.get(&kebab(thing)).filter(|x| super::jsv::truthy(Some(x))).map(|x| js_str(Some(x))).or_else(|| inline_always.values().any(|x| x.as_str() == Some(thing)).then(|| thing.to_string()))
    } else {
        None
    };
    let msg = if bare {
        format!("{on} has no styles of its own (its looks come from the parts inside it), so --state {state} never applies on it.")
    } else if state == "active" {
        format!("Core never styles {on} while it is pressed, so --state active never applies on it.")
    } else if state == "disabled" {
        format!("{on} is never marked disabled (its component takes no disabled prop, and Core never styles it disabled), so --state disabled never applies on it.")
    } else if state == "focus-within" {
        format!("nothing inside {on} takes focus (what takes focus sits beside it), so --state focus-within never applies on it.")
    } else {
        format!("{on} never takes focus itself (what takes focus is inside it or beside it), so --state {state} never applies on it.{}", if within { " focus-within does: the part while something inside it has focus." } else { "" })
    };
    let focus_within = within && !bare && state.starts_with("focus");
    let run = if let Some(rt) = &ring_token {
        format!("{P} set {slug} {rt} {} --on {on}{}", q(v), tf(s, "mode").map(|m| format!(" --mode {m}")).unwrap_or_default())
    } else if focus_within {
        set_line(slug, thing, v, &with(s, &[("state", Some("focus-within"))]), unset)
    } else if bare {
        format!("{HOW} --list parts {}", on.split('-').next().unwrap_or(""))
    } else {
        format!("{HOW} {}", q(&on))
    };
    let mut extra = Extra::run([run]);
    if focus_within {
        extra.did_you_mean = vec!["focus-within".into()];
    }
    if let Some(rt) = &ring_token {
        extra.also = vec![format!("Core draws {}'s focus ring at focus time from {rt}, set on the part with no state", dead[0])];
    }
    Err(refuse(NO_EFFECT, &msg, extra))
}

/// On a group, a variant or state must belong to at least one member.
fn group_scope(ctx: &Ctx, slug: &str, s: &mut Obj, thing: &str, v: &str, unset: bool) -> R<()> {
    let on = js_str(s.get("on"));
    let line = |s: &Obj| set_line(slug, thing, v, s, unset);
    let members: Vec<(String, Value)> = group(ctx, &on).unwrap_or_default().into_iter().filter_map(|m| target(ctx, &m).map(|t| (m, t))).collect();
    let props = uniq(members.iter().flat_map(|(_, t)| props_of(t)));
    let mut variants: indexmap::IndexMap<String, Vec<String>> = indexmap::IndexMap::new();
    for (m, _) in &members {
        for (k, vals) in super::compile::parts::variant_values(ctx, m) {
            let e = variants.entry(k).or_default();
            *e = uniq(e.iter().cloned().chain(vals));
        }
    }
    let states = uniq(members.iter().flat_map(|(m, _)| part_states(ctx, m)));
    if let Some(when) = tf(s, "when").map(String::from) {
        let fits = members.iter().any(|(m, t)| {
            let vv = super::compile::parts::variant_values(ctx, m);
            when.split('+').all(|w| {
                let bits: Vec<&str> = w.split(':').collect();
                let (p, wv) = (bits[0], bits.get(1).copied().unwrap_or(""));
                if wv.is_empty() || bits.len() > 2 || !(props_of(t).iter().any(|x| x == p) || vv.contains_key(p)) {
                    return false;
                }
                let vals = vv.get(p).cloned().unwrap_or_default();
                vals.is_empty() || vals.iter().any(|x| x == wv)
            })
        });
        if !fits {
            let reading = when_reading(&when, &props, &variants);
            let w = reading.written.or(reading.meant);
            let mut run: Vec<String> = w.iter().map(|w| line(&with(s, &[("when", Some(w))]))).collect();
            run.push(format!("{HOW} {on}"));
            return Err(refuse(UNKNOWN_VARIANT, &format!("No member of the {on} group has {when}."), Extra { did_you_mean: w.into_iter().collect(), ..Extra::run(run) }));
        }
    }
    if let Some(st) = tf(s, "state").map(String::from) {
        if !states.contains(&st) {
            let x = same_state(&st, &states).unwrap_or(st);
            s.insert("state".into(), Value::String(x));
        }
    }
    if let Some(state) = tf(s, "state").map(String::from) {
        if !members.iter().any(|(m, _)| states_hold(&part_states(ctx, m), &state)) {
            if let Some(denied) = negated_state(&state, &states) {
                return Err(refuse(
                    UNKNOWN_STATE,
                    &format!("\"{state}\" is not a state of the {on} group: it names its members when they are not {denied}, their rest look, which a setting with no --state gives."),
                    Extra::run([line(&with(s, &[("state", None)]))]),
                ));
            }
            let meant = state_meant(&state, &states);
            let mut run: Vec<String> = meant.iter().map(|m| line(&with(s, &[("state", Some(m))]))).collect();
            run.push(format!("{HOW} {on}"));
            return Err(refuse(UNKNOWN_STATE, &format!("\"{state}\" is not a state of any member of the {on} group."), Extra { did_you_mean: meant.into_iter().collect(), ..Extra::run(run) }));
        }
    }
    Ok(())
}

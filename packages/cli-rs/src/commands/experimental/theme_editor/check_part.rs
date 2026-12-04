//! `checkOne`'s checks of a setting on a part (`--on`, `--when`,
//! `--state`: the part, group, state and variant it names) and its property
//! branch (a CSS property, checked over the css matcher) (`_check.mjs`).

use super::check::Flags;
use super::compile::js::{has, sf, tf, truthy, uniq, Obj};
use super::compile::parts::{border_parts, parts_of, rec, rec_field};
use super::compile::reads::{color_prop_tokens, column_line_tokens, inner_prop_tokens, main_text_size_token, names_token};
use super::context::Ctx;
use super::css::match_value;
use super::css_color::{css_number, is_color_value, split_top, CSS_WIDE};
use super::err::{not_cloned, refuse, Extra, R};
use super::jsr;
use super::names::{camel, kebab, nearest, property_spelling};
use super::prop_problem::{box_sides, is_color_prop, nearest_color_name, one_length, part_table, property_problem, token_kind_mismatch};
use super::tables::{self, HOW, P};
use super::typed_value::{example_of, fallback_var_typo, inner_var_fallbacks, is_fixed_color, UNSAFE_VALUE};
use super::types::ThemeData;
use crate::discovery::package_manager::quote_command_argument as q;
use crate::json::{Map, Value};

pub(crate) const NO_EFFECT: &str = "ERR_THEME_NO_EFFECT";
pub(crate) const BAD_VALUE: &str = "ERR_THEME_BAD_VALUE";
pub(crate) const NO_MODE: &str = "ERR_THEME_NO_MODE";
pub(crate) const UNKNOWN_THING: &str = "ERR_THEME_UNKNOWN_THING";
pub(crate) const MISSING: &str = "ERR_MISSING_ARGUMENT";

/// `BORDER_TO_COLOR`: the border a border color brings to a part that
/// draws none.
pub const BORDER_TO_COLOR: &str = "var(--border-width) solid transparent";

/// `INHERITED_TEXT`.
use super::parts::INHERITED_TEXT;

/// `checkSetting(...)` of a setting on a part, or of a part property (the
/// one check: see check_setting).
pub fn check_part(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, value: Option<&str>, flags: &Flags, unset: bool) -> R<Map<String, Value>> {
    super::checkone::check_typed(ctx, slug, data, thing, value, flags, unset)
}

/// The part-only bits of `checkTyped`, at their place: the light and dark
/// pair on a part's color property, a part typed in the setting's place,
/// a part read in a dial's value, and the label reads of a part property.
pub fn part_value_prelude(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, value: &mut Option<String>, flags: &Flags, unset: bool) -> R<()> {
    if unset {
        return Ok(());
    }
    let Some(v) = value.clone() else { return Ok(()) };
    // A light and a dark color on a part's color property is that
    // property's light-dark() pair.
    if flags.on.is_some() && flags.mode.is_none() && jsr::test(r"^(color|background|(background|border|outline|text-decoration|caret|accent|fill|stroke)(-[a-z]+)?-color)$", "", &jsr::trim(thing).to_lowercase()) {
        if let Some((light, dark)) = super::gate::color_pair(&v) {
            if super::css_color::color_problem(&light).is_none() && super::css_color::color_problem(&dark).is_none() {
                if let Some(only) = super::checkone::one_mode_of_theme(data) {
                    let half = if only == "light" { &light } else { &dark };
                    let mut sc = super::checkone::Scope::of_flags(flags);
                    sc.mode = None;
                    return Err(refuse(BAD_VALUE, &format!("\"{v}\" is a light and a dark color; this theme is {only} only, so it shows the {only} one."), Extra::run([super::checkone::set_line(slug, thing, half, &sc, false)])));
                }
                *value = Some(format!("light-dark({light}, {dark})"));
            }
        }
    }
    let v = value.clone().unwrap_or_default();
    // A part typed in the setting's place, the setting and its value after it.
    if flags.on.is_none() {
        if let Some(on) = super::part_value::part_named(ctx, thing) {
            if let Some(m) = jsr::exec(r"^\s*([a-z-]+|--[a-z0-9-]+)\s*(?::\s*|\s+)(\S[\s\S]*?)\s*;?\s*$", "i", &v) {
                let next = m[1].clone().unwrap_or_default().to_lowercase();
                let rest = m[2].clone().unwrap_or_default();
                if (tables::dial(thing).is_none() || !super::dials::dial_value_fits(thing, &v)) && (tables::dial(&next).is_some() || tables::css_properties().contains(&next) || next.starts_with("--")) {
                    return Err(refuse(
                        BAD_VALUE,
                        &format!("\"{thing}\" is a part, typed in the setting's place; the setting is {next}, and a value for one part is given with --on {on}."),
                        Extra::run([format!(
                            "{P} set {slug} {next} {} --on {on}{}{}{}",
                            q(&rest),
                            flags.when.as_ref().filter(|x| !x.is_empty()).map(|x| format!(" --when {x}")).unwrap_or_default(),
                            flags.state.as_ref().filter(|x| !x.is_empty()).map(|x| format!(" --state {x}")).unwrap_or_default(),
                            flags.mode.as_ref().filter(|x| !x.is_empty()).map(|x| format!(" --mode {x}")).unwrap_or_default()
                        )]),
                    ));
                }
            }
        }
    }
    // A dial's value that names a part or group: the part is read first.
    if tables::dial(thing).is_some() && thing != "font" && flags.on.is_none() && !super::dials::dial_value_fits(thing, &v) {
        if let Some(named) = super::part_value::part_in_value(ctx, &v) {
            if super::dials::dial_value_fits(thing, &named.value) {
                return Err(refuse(
                    BAD_VALUE,
                    &format!("{} in \"{v}\" is a part; a value for one part is given with --on {}.", named.on, named.on),
                    Extra::run([format!(
                        "{P} set {slug} {thing} {} --on {}{}{}{}",
                        q(&named.value),
                        named.on,
                        named.state.as_ref().map(|x| format!(" --state {x}")).unwrap_or_default(),
                        flags.when.as_ref().filter(|x| !x.is_empty()).map(|x| format!(" --when {x}")).unwrap_or_default(),
                        flags.mode.as_ref().filter(|x| !x.is_empty()).map(|x| format!(" --mode {x}")).unwrap_or_default()
                    )]),
                ));
            }
        }
    }
    Ok(())
}

/// `checkOne`'s block for a setting on a part (`if (s.on && !isRole &&
/// !groupsOf(ctx)[s.on])` through the group's when and state).
pub fn check_part_scope(ctx: &Ctx, slug: &str, data: &ThemeData, s: &mut Map<String, Value>, flags: &Flags, v: &str, unset: bool) -> R<()> {
    super::part_scope::check_part_scope(ctx, slug, data, s, flags, v, unset)
}

/// `setLine(slug, thing, value, s, unset)`: a set (or undo) command for a
/// setting, with its scope.
pub fn set_line(slug: &str, thing: &str, value: &str, s: &Obj, unset: bool) -> String {
    let mut out = format!("{P} {} {slug} {}", if unset { "undo" } else { "set" }, q(thing));
    if !value.is_empty() {
        out.push_str(&format!(" {}", q(value)));
    }
    for k in ["on", "when", "state", "mode"] {
        if truthy(s, k) {
            out.push_str(&format!(" --{k} {}", super::compile::js::js_str(s.get(k))));
        }
    }
    if truthy(s, "only") {
        out.push_str(" --only");
    }
    out
}

/// `{...s, k: v}` for each pair, a None leaving the key undefined.
pub fn with(s: &Obj, pairs: &[(&str, Option<&str>)]) -> Obj {
    let mut o = s.clone();
    for (k, v) in pairs {
        match v {
            Some(v) => {
                o.insert(k.to_string(), Value::String(v.to_string()));
            }
            None => {
                o.shift_remove(*k);
            }
        }
    }
    o
}

/// `{...s, only: undefined}`.
fn without_only(s: &Obj) -> Obj {
    let mut o = s.clone();
    o.shift_remove("only");
    o
}

fn s_str(s: &Obj, k: &str) -> String {
    tf(s, k).unwrap_or("").to_string()
}

/// `s.note = s.note ? `${s.note}; ${said}` : said`.
pub fn add_note(s: &mut Obj, said: &str) {
    let note = match tf(s, "note") {
        Some(n) => format!("{n}; {said}"),
        None => said.to_string(),
    };
    s.insert("note".into(), Value::String(note));
}

/// `WHOLE_THEME_EQUIVALENT[prop]`.
fn whole_theme_equivalent(prop: &str) -> Option<String> {
    part_table("wholeThemeEquivalent").get(prop).and_then(|v| v.as_str()).map(String::from)
}

/// `WRAPPED_PARTS[part]?.box`.
fn wrapped_box(part: &str) -> Option<String> {
    super::compile::js::table("wrappedParts").get(part).and_then(|w| w.get("box")).and_then(|v| v.as_str()).map(String::from)
}

/// The parts a setting styles (`partsOf(ctx, s)`).
fn parts(ctx: &Ctx, s: &Obj) -> Vec<String> {
    parts_of(ctx, s, None)
}

/// `ctx.derived?.[t] ?? []`.
fn derived_of(ctx: &Ctx, t: &str) -> Vec<Value> {
    super::compile::theme::pad::derived(ctx).get(t).and_then(|v| v.as_array()).cloned().unwrap_or_default()
}

pub(crate) fn derived_of_pub(ctx: &Ctx, t: &str) -> Vec<Value> {
    derived_of(ctx, t)
}

pub(crate) fn has_derived_pub(ctx: &Ctx) -> bool {
    has_derived(ctx)
}

/// `ctx.derived`, which the context always reads (empty on a Core without
/// the registry, and so never absent).
fn has_derived(ctx: &Ctx) -> bool {
    super::compile::theme::pad::derived(ctx).is_object()
}

/// `coreFallback(project, name)`: the value Core falls back to where its
/// stylesheet reads a variable.
fn core_fallback(ctx: &Ctx, name: &str) -> Option<String> {
    let css = super::compile::parts::core_css(ctx);
    if css.is_empty() {
        return None;
    }
    let head = format!("var({name},");
    let at = css.find(&head)?;
    let from = at + head.len();
    let mut depth = 0i64;
    for (j, c) in css[from..].char_indices() {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            if depth == 0 {
                return Some(jsr::trim(&css[from..from + j]).to_string());
            }
            depth -= 1;
        }
    }
    None
}

/// `calcVars(project)`: the variables Core's stylesheet reads inside a
/// calc().
fn calc_vars(ctx: &Ctx) -> std::rc::Rc<std::collections::HashSet<String>> {
    thread_local! {
        static CACHE: std::cell::RefCell<Option<(usize, std::rc::Rc<std::collections::HashSet<String>>)>> = const { std::cell::RefCell::new(None) };
    }
    let css = super::compile::parts::core_css(ctx);
    let key = std::rc::Rc::as_ptr(&css) as usize;
    if let Some((k, v)) = CACHE.with(|c| c.borrow().clone()) {
        if k == key {
            return v;
        }
    }
    let mut out = std::collections::HashSet::new();
    let b = css.as_bytes();
    let mut i = css.find("calc(");
    while let Some(start) = i {
        let mut depth = 0i64;
        let mut j = start + 4;
        while j < b.len() {
            if b[j] == b'(' {
                depth += 1;
            } else if b[j] == b')' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            j += 1;
        }
        for m in jsr::match_all(r"var\((--[a-z0-9_-]+)", "gi", &css[start..j.min(b.len())]) {
            out.insert(m[1].clone().unwrap_or_default().to_lowercase());
        }
        i = css[start + 5..].find("calc(").map(|x| x + start + 5);
    }
    let v = std::rc::Rc::new(out);
    CACHE.with(|c| *c.borrow_mut() = Some((key, v.clone())));
    v
}

/// `paddedParts(ctx, part)`: the parts that take a part's padding.
fn padded_parts(ctx: &Ctx, part: &str) -> Vec<String> {
    const UNPADDED_BOXES: [&str; 6] = ["tr", "thead", "tbody", "tfoot", "col", "colgroup"];
    let Some(r) = rec(ctx, part) else { return vec![part.to_string()] };
    let tags = super::compile::js::strs(r.get("tags"));
    let own_display = r.get("own").and_then(|o| o.get("display")).map(|v| super::jsv::truthy(Some(v))).unwrap_or(false);
    if tags.is_empty() || !tags.iter().all(|t| UNPADDED_BOXES.contains(&t.as_str())) || own_display {
        return vec![part.to_string()];
    }
    let inner: Vec<String> = super::compile::js::strs(r.get("contains"))
        .into_iter()
        .filter(|t| super::compile::parts::has_target(ctx, t) && super::compile::parts::own_of(ctx, t).map(|o| o.keys().any(|k| k.starts_with("padding"))).unwrap_or(false))
        .collect();
    if inner.is_empty() {
        vec![part.to_string()]
    } else {
        inner
    }
}

/// `checkOne`'s property branch (`const prop = propertySpelling(thing)` to
/// the end): a CSS property on a part, or the refusal of a thing that is no
/// dial, token or property.
#[allow(clippy::too_many_arguments)]
pub fn check_property(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, v: &str, mut s: Obj, flags: &Flags, unset: bool) -> R<Obj> {
    let tokens = super::parts::token_defaults(&ctx.project);
    let on_flag = tf(&s, "on").map(|o| format!(" --on {o}")).unwrap_or_default();
    let step = v == "more" || v == "less";
    let prop = property_spelling(thing).unwrap_or_else(|| kebab(thing));
    let css_props = tables::css_properties();
    if !unset && !thing.starts_with('-') && tokens.contains_key(&format!("--{thing}")) && !css_props.contains(thing) {
        return Err(refuse(
            UNKNOWN_THING,
            &format!("\"{thing}\" is not a dial, a token, or a CSS property; the token is --{thing}."),
            Extra { did_you_mean: vec![format!("--{thing}")], ..Extra::run([format!("{P} set {slug} --{thing}{}", if v.is_empty() { String::new() } else { format!(" {}", q(v)) })]) },
        ));
    }
    let lower = thing.to_lowercase();
    if thing != lower && tables::dial(&lower).is_some() {
        let on = tf(&s, "on").map(|o| format!(" --on {o}")).unwrap_or_default();
        return Err(refuse(
            UNKNOWN_THING,
            &format!("\"{thing}\" is not a dial, a token, or a CSS property. The dial for that is {lower}."),
            Extra {
                did_you_mean: vec![lower.clone()],
                ..Extra::run([if unset { format!("{P} undo {slug} {lower}{on}") } else { format!("{P} set {slug} {lower} {}{on}", q(if v.is_empty() { "inter" } else { v })) }])
            },
        ));
    }
    if css_props.contains(&prop) {
        return property_on_part(ctx, slug, data, &prop, v, s, flags, unset, step, &on_flag, &tokens);
    }
    let meant = jsr::replace("-+", "g", &jsr::replace(r"[_\s]+", "g", &kebab(&jsr::replace(":$", "", jsr::trim(thing), "")), "-"), "-");
    if meant != prop && css_props.contains(&meant) {
        let ty = group_of_prop_type(&meant);
        return Err(refuse(
            UNKNOWN_THING,
            &format!("\"{thing}\" is not a dial, a token, or a CSS property; the property is {meant}."),
            Extra {
                did_you_mean: vec![meant.clone()],
                ..Extra::run([if unset { format!("{P} undo {slug} {meant}{on_flag}") } else { format!("{P} set {slug} {meant} {}{on_flag}", q(&if v.is_empty() { example_of(&ty, &meant) } else { v.to_string() })) }])
            },
        ));
    }
    if jsr::test("^(?:motion|tempo|character)$", "i", thing) {
        let tempo = jsr::exec(r"(\d*\.?\d+)", "", v).and_then(|m| m[1].clone()).map(|x| super::compile::js::number(&x));
        let asks = if tempo.map(|t| t.is_finite() && t > 1.0).unwrap_or(false) { ["slower", "faster"] } else { ["faster", "slower"] };
        return Err(refuse(
            UNKNOWN_THING,
            &format!("\"{thing}\" is not a dial, a token, or a CSS property. defineTheme's motion knobs (tempo, character) are not editor settings: the editor sets motion through the duration and ease tokens (--duration-*, --ease-*), and how answers for faster or slower motion with them."),
            Extra::run(asks.iter().map(|a| format!("{HOW} {}", q(&format!("{a} motion"))))),
        ));
    }
    let hint = thing_hint(&lower);
    if hint.is_none() && lower == "like" {
        return Err(refuse(
            UNKNOWN_THING,
            &format!("\"{thing}\" is not a dial, a token, or a CSS property. The base is set with base."),
            Extra { did_you_mean: vec!["base".into()], ..Extra::run([if unset { format!("{P} undo {slug} base") } else { format!("{P} set {slug} base {}", q(if v.is_empty() { "none" } else { v })) }]) },
        ));
    }
    let aliases = aliases_of(&lower);
    let as_dial_value = super::check_words::dial_value_of(&lower, v);
    if hint.is_none() && aliases.is_empty() {
        if let Some((dial, value)) = as_dial_value.filter(|(d, _)| tables::dial(d).is_some()) {
            return Err(refuse(
                UNKNOWN_THING,
                &format!("\"{thing}\" is not a dial, a token, or a CSS property. {dial} {value} does that."),
                Extra { did_you_mean: vec![dial.clone()], ..Extra::run([if unset { format!("{P} undo {slug} {dial}") } else { format!("{P} set {slug} {dial} {value}") }]) },
            ));
        }
    }
    if hint.is_none() && !aliases.is_empty() {
        let msg = if aliases.len() > 1 { format!("The dials {} mean that", aliases.join(" and ")) } else { format!("The dial for that is {}", aliases[0]) };
        let mut run = vec![];
        for d in &aliases {
            run.push(if unset { format!("{P} undo {slug} {d}{on_flag}") } else { format!("{P} set {slug} {d} {}{on_flag}", q(&super::check_words::value_for(d, v))) });
        }
        return Err(refuse(UNKNOWN_THING, &format!("\"{thing}\" is not a dial, a token, or a CSS property. {msg}."), Extra { did_you_mean: aliases.clone(), ..Extra::run(run) }));
    }
    let names: Vec<String> = tables::dials().keys().cloned().chain(css_props.iter().cloned()).collect();
    let near_names: Vec<String> = if hint.is_some() { vec![] } else { names.iter().filter(|n| super::check_words::typo_near(&prop, n)).cloned().collect() };
    let typo_line = (!unset && near_names.len() == 1 && !jsr::trim(v).is_empty()).then(|| {
        let mut x = s.clone();
        x.insert("thing".into(), Value::String(near_names[0].clone()));
        format!("{P} set {slug} {}", super::damaged::set_args(&x, v))
    });
    let run: Vec<String> = match &hint {
        Some(h) => {
            let corners_hint = h("", None).iter().any(|x| x.contains("corners"));
            let yes_no = jsr::test(r"^(true|yes|on|none|false|off|no)$", "i", jsr::trim(v));
            let read = super::check_words::corners_read(v);
            let lines = if corners_hint && !jsr::trim(v).is_empty() && !yes_no && read.is_none() {
                vec![format!("{HOW} corners")]
            } else {
                h(&if corners_hint && !yes_no { read.unwrap_or_default() } else { v.to_string() }, tf(&s, "on"))
            };
            lines
                .into_iter()
                .map(|x| {
                    let x = x.replace("<theme>", slug).replace("<part>", "card");
                    jsr::replace_fn(r#""([^"]*)""#, "g", &x, |m| q(m[1].unwrap_or("")))
                })
                .collect()
        }
        None => {
            let mut r: Vec<String> = typo_line.into_iter().collect();
            r.push(format!("{HOW} --list properties"));
            r.push(format!("{HOW} --list dials"));
            r
        }
    };
    let _ = &mut s;
    Err(refuse(UNKNOWN_THING, &format!("\"{thing}\" is not a dial, a token, or a CSS property."), Extra { did_you_mean: if hint.is_some() { vec![] } else { nearest(&prop, &names, 3) }, ..Extra::run(run) }))
}

/// `groupOfPropType(prop)`: the kind of value a property takes, for its
/// example.
fn group_of_prop_type(prop: &str) -> String {
    super::check_words::group_of_prop_type(prop)
}

/// `aliasesOf(w)`: the dials a word people write for one names.
fn aliases_of(w: &str) -> Vec<String> {
    let words = |x: &str| -> Option<Vec<String>> {
        part_table("colorDialWords").as_array()?.iter().find(|e| e[0].as_str() == Some(x)).map(|e| super::compile::js::strs(e.get(1)))
    };
    if tables::dial(w).is_some() {
        return vec![w.to_string()];
    }
    if let Some(f) = words(w) {
        return f;
    }
    let bare = jsr::replace("[-_ ]?colou?r$", "", w, "");
    if bare != w && (tables::dial(&bare).is_some() || words(&bare).is_some()) {
        return if tables::dial(&bare).is_some() { vec![bare] } else { words(&bare).unwrap_or_default() };
    }
    let singular = jsr::replace("e?s$", "", w, "");
    if singular != w && (tables::dial(&singular).is_some() || words(&singular).is_some()) {
        return if tables::dial(&singular).is_some() { vec![singular] } else { words(&singular).unwrap_or_default() };
    }
    vec![]
}

type Hint = Box<dyn Fn(&str, Option<&str>) -> Vec<String>>;

/// `THING_HINTS[word]`: the commands that do what a word for a thing that
/// is no dial, token or property means.
fn thing_hint(word: &str) -> Option<Hint> {
    let on_or = |on: Option<&str>| on.unwrap_or("<part>").to_string();
    let on_flag = |on: Option<&str>| on.map(|o| format!(" --on {o}")).unwrap_or_default();
    let no = r"^(none|false|off|no|0)$";
    Some(match word {
        "gradient" => Box::new(move |v, on| vec![format!("{P} set <theme> background \"linear-gradient({})\" --on {}", if v.is_empty() { "#ffffff, #dddddd" } else { v }, on_or(on))]),
        "bevel" => Box::new(move |_v, on| vec![format!("{P} set <theme> box-shadow \"inset 1px 1px 0 #ffffff, inset -1px -1px 0 #9ca3af\" --on {}", on_or(on))]),
        "shadow" => Box::new(move |v, on| {
            let t = jsr::trim(v);
            let value = if jsr::test(no, "i", t) {
                "none".to_string()
            } else if !t.is_empty() {
                crate::json::stringify(&Value::String(t.to_string()), 0)
            } else {
                "\"0 2px 6px rgb(0 0 0 / 0.3)\"".to_string()
            };
            vec![format!("{P} set <theme> box-shadow {value} --on {}", on_or(on))]
        }),
        "radius" => Box::new(move |v, on| vec![format!("{P} set <theme> corners {}{}", if v.is_empty() { "medium" } else { v }, on_flag(on))]),
        "rounded" => Box::new(move |v, on| {
            let t = jsr::trim(v);
            let value = if jsr::test(no, "i", t) {
                "square".to_string()
            } else if jsr::test(r"^(true|yes|on)?$", "i", t) {
                "round".to_string()
            } else {
                t.to_string()
            };
            vec![format!("{P} set <theme> corners {value}{}", on_flag(on))]
        }),
        "padding" => Box::new(move |_v, on| vec![format!("{P} set <theme> spacing roomy{}", on_flag(on)), format!("{P} set <theme> padding 12px --on {}", on_or(on))]),
        "density" => Box::new(move |v, on| {
            let w = jsr::trim(v).to_lowercase();
            let rung = super::check_words::density_rung(&w);
            vec![match rung {
                Some(r) => format!("{P} set <theme> spacing {r}{}", on_flag(on)),
                None => format!("{HOW} spacing"),
            }]
        }),
        "bold" => Box::new(move |v, on| vec![format!("{P} set <theme> font-weight {} --on {}", if jsr::test(r"^(none|false|off|no|normal)$", "i", jsr::trim(v)) { "normal" } else { "bold" }, on_or(on))]),
        "text-color" => Box::new(move |_v, on| vec![format!("{HOW} \"text color on {}\"", on_or(on))]),
        _ => return None,
    })
}

/// The property branch for a CSS property (`cssProperties().has(prop)`).
#[allow(clippy::too_many_arguments)]
fn property_on_part(ctx: &Ctx, slug: &str, data: &ThemeData, prop: &str, v: &str, mut s: Obj, flags: &Flags, unset: bool, step: bool, on_flag: &str, tokens: &Map<String, Value>) -> R<Obj> {
    let Some(on) = tf(&s, "on").map(String::from) else {
        let mut run: Vec<String> = vec![];
        if let Some(named) = super::part_value::part_in_value(ctx, v) {
            run.push(format!("{P} set {slug} {prop} {} --on {}{}", q(&named.value), named.on, named.state.map(|st| format!(" --state {st}")).unwrap_or_default()));
        }
        if !v.is_empty() {
            if let Some(token) = whole_theme_equivalent(prop) {
                let mode = super::part_value::mode_color_belongs(ctx, data, &token, v)?;
                let line = |m: &str| format!("{P} set {slug} {token} {}{}", q(v), if m.is_empty() { String::new() } else { format!(" --mode {m}") });
                match mode {
                    Some(m) => {
                        run.push(line(&m));
                        run.push(line(""));
                    }
                    None => run.push(line("")),
                }
            }
        }
        run.push(format!("{HOW} {}", q(prop)));
        return Err(refuse(MISSING, &format!("{prop} is a CSS property, so it needs --on <part|group>. For the whole theme use a dial or a token."), Extra::run(run)));
    };
    s.insert("source".into(), Value::String("property".into()));
    s.insert("thing".into(), Value::String(prop.to_string()));
    if unset {
        return Ok(s);
    }
    let mode_flag = |s: &Obj| tf(s, "mode").map(|m| format!(" --mode {m}")).unwrap_or_default();
    if let Some(mismatch) = token_kind_mismatch(ctx, prop, v) {
        let length = mismatch.takes == "a length";
        let like = if jsr::test("radius", "", prop) {
            Some("var(--radius-container)")
        } else if jsr::test("^(padding|margin|gap|row-gap|column-gap|inset)", "", prop) {
            Some("var(--spacing-4)")
        } else {
            None
        };
        let mut run = vec![];
        if let (true, Some(like)) = (length, like) {
            let fixed = jsr::replace(&format!(r"var\(\s*{}\s*(,[^)]*)?\)", mismatch.token), "i", v, like);
            run.push(format!(
                "{P} set {slug} {prop} {} --on {}{}{}{}",
                q(&fixed),
                q(&on),
                tf(&s, "state").map(|x| format!(" --state {x}")).unwrap_or_default(),
                tf(&s, "when").map(|x| format!(" --when {}", q(x))).unwrap_or_default(),
                mode_flag(&s)
            ));
        }
        let kind = if length {
            if jsr::test("radius", "", prop) {
                "radius"
            } else {
                "spacing"
            }
        } else if mismatch.takes == "a color" {
            "color"
        } else {
            ""
        };
        run.push(format!("{HOW} --list tokens {kind}").trim_end().to_string());
        return Err(refuse(BAD_VALUE, &format!("{}.", mismatch.message), Extra::run(run)));
    }
    if jsr::test("^padding", "", prop) && jsr::test("^(initial|unset|inherit|revert|revert-layer)$", "i", jsr::trim(v)) {
        let owner = if derived_of(ctx, &on).iter().any(|d| d["property"].as_str() == Some("padding") && super::jsv::truthy(d.get("expand"))) {
            Some(on.clone())
        } else if super::compile::js::card_like().contains(&on) {
            Some("card".to_string())
        } else {
            None
        };
        if let Some(fallback) = owner.and_then(|o| core_fallback(ctx, &format!("--astryx-{o}-padding"))) {
            let token = jsr::exec(r"^var\((--[a-z0-9-]+)\)$", "i", &fallback).and_then(|m| m[1].clone());
            let px = match &token {
                Some(t) => super::check::length_px(&super::compile::js::js_str(tokens.get(t)).replace("undefined", "")),
                None => super::check::length_px(&fallback),
            };
            let note = format!("{} means {on}'s own default padding from Core: {fallback}{}", jsr::trim(v), px.map(|p| format!(" ({}px)", crate::json::js_number_to_string(p))).unwrap_or_default());
            s.insert("note".into(), Value::String(note));
        }
    }
    if has_derived(ctx) && wrapped_box(&on).is_none() {
        let in_calc = calc_vars(ctx);
        let each_corner_one_length = !v.contains('/') && split_top(jsr::trim(v), ' ').iter().all(|x| one_length(x) || jsr::test(r"^[+-]?0+(?:\.0+)?$", "", jsr::trim(x)));
        let cprop = camel(prop);
        let hit = parts(ctx, &s).into_iter().find(|t| {
            derived_of(ctx, t).iter().any(|d| {
                d["property"].as_str() == Some(cprop.as_str())
                    && !(super::jsv::truthy(d.get("corners")) && each_corner_one_length)
                    && super::compile::js::strs(d.get("vars")).iter().any(|x| in_calc.contains(&x.to_lowercase()))
            })
        });
        let corners = prop == "border-radius"
            && split_top(jsr::trim(v), '/').iter().all(|half| {
                let w: Vec<String> = split_top(jsr::trim(half), ' ').into_iter().filter(|x| !x.is_empty()).collect();
                !w.is_empty() && w.len() <= 4 && w.iter().all(|x| one_length(x) || jsr::test(r"^0+(?:\.0+)?$", "", x))
            })
            && (split_top(jsr::trim(v), ' ').into_iter().filter(|x| !x.is_empty()).count() > 1 || v.contains('/'));
        let sides = if hit.is_some() && flags.sides { box_sides(prop, v) } else { None };
        if let Some(sides) = &sides {
            if sides.len() == 1 {
                s.insert("value".into(), Value::String(sides[0].1.clone()));
                let value = sides[0].1.clone();
                let said = format!("\"{}\" is {value} on every side, the one length {} takes there", jsr::trim(v), hit.as_deref().unwrap_or(""));
                let typo = fallback_var_typo(&value, tokens);
                let note: Vec<String> = [tf(&s, "note").map(String::from), Some(said), typo].into_iter().flatten().filter(|x| !x.is_empty()).collect();
                s.insert("note".into(), Value::String(note.join("; ")));
            } else {
                let mut out = s.clone();
                let mut list = vec![];
                for (side, x) in sides {
                    let f = Flags { on: tf(&s, "on").map(String::from), when: tf(&s, "when").map(String::from), state: tf(&s, "state").map(String::from), mode: tf(&s, "mode").map(String::from), only: truthy(&s, "only"), ..Default::default() };
                    list.push(Value::Object(super::check::check_setting(ctx, slug, data, &format!("{prop}-{side}"), Some(x), &f, false)?));
                }
                out.insert("sides".into(), Value::Array(list));
                return Ok(out);
            }
        }
        let value_now = super::compile::js::js_str(s.get("value"));
        if let Some(hit) = &hit {
            if jsr::test(r"^[+-]?0*\.?0+$", "", jsr::trim(v)) {
                s.insert("value".into(), Value::String("0px".into()));
                add_note(&mut s, &format!("{} is saved as 0px: {hit} reads {prop} inside calc(), where a bare 0 is not a length", jsr::trim(v)));
            } else if !one_length(&value_now) && !corners {
                let first = split_top(jsr::trim(v), ' ').into_iter().next().unwrap_or_default();
                let fix = if one_length(&first) {
                    first.clone()
                } else {
                    match css_number(&first) {
                        Some((n, u)) if u.is_empty() => format!("{}px", crate::json::js_number_to_string(n)),
                        _ => "12px".into(),
                    }
                };
                return Err(refuse(
                    BAD_VALUE,
                    &format!("{hit} reads {prop} inside calc() (its corners and inner rows follow it), where only one length works: a length, a variable, or calc(), min(), max() or clamp() giving one; not \"{}\".", jsr::trim(v)),
                    Extra::run([set_line(slug, prop, &fix, &s, false)]),
                ));
            }
        }
    }
    if let Some(wrapped) = wrapped_box(&on) {
        let surface = jsr::test("^(background|border|box-shadow|outline)(-|$)", "", prop) && !jsr::test("radius", "", prop);
        let side = jsr::test("^padding-", "", prop);
        let density = prop == "padding" && jsr::test("^density:", "", tf(&s, "when").unwrap_or(""));
        if prop == "padding" && !density {
            return Err(refuse(
                NO_EFFECT,
                &format!("{on}'s theme class is on a transparent wrapper; {wrapped} inside it reads its padding from a variable of Core's own, which a theme cannot set, and a padding on the wrapper would add a gap outside the box. Its padding follows the theme's spacing."),
                Extra::run([format!("{HOW} {on}")]),
            ));
        }
        if surface || side || density {
            let msg = if surface {
                format!("{on}'s theme class is on a transparent wrapper; Core draws {wrapped} inside it, and that box has no class of its own, so {prop} would paint the wrapper's square corners, not the box. Its colors come from the theme's popover tokens.")
            } else if side {
                format!("{on}'s theme class is on a transparent wrapper; {wrapped} inside it reads one padding for every side, so a side padding would add a strip outside the box. Set padding (every side).")
            } else {
                format!("{on} sets its own padding on {wrapped} for each density, which a theme padding for one density cannot reach. Set padding for every density.")
            };
            let run = if surface { vec![format!("{P} set {slug} --color-background-popover {}", q("#ffffff")), format!("{HOW} {on}")] } else { vec![format!("{HOW} {on}")] };
            return Err(refuse(BAD_VALUE, &msg, Extra::run(run)));
        }
    }
    // A property Core paints with an inline style from a token.
    {
        let family = if prop == "background" || prop == "background-color" { "background-color" } else { prop };
        let state = tf(&s, "state");
        let inline = parts(ctx, &s).into_iter().find_map(|t| {
            let at = rec_field(ctx, &t, "inline");
            let tok = state.and_then(|st| at.and_then(|a| a.get(st)).and_then(|x| x.get(family))).filter(|x| super::jsv::truthy(Some(x))).or_else(|| at.and_then(|a| a.get("")).and_then(|x| x.get(family))).filter(|x| super::jsv::truthy(Some(x)));
            tok.map(|tok| (t.clone(), super::compile::js::js_str(Some(tok))))
        });
        if let Some((part, token)) = inline {
            let always = rec_field(ctx, &part, "inline").and_then(|a| a.get("")).and_then(|x| x.get(family)).map(|x| super::jsv::truthy(Some(x))).unwrap_or(false);
            let st = state.unwrap_or("undefined");
            let msg = if always {
                format!("Core paints {part}'s {family} as an inline style from {token}, which no theme rule can replace; set {token} on {part} instead.")
            } else {
                format!("By default Core paints {part}'s {family} when {st} as an inline style from {token}, which no theme rule can replace, so set {token} on {part} when {st} instead; only where the component is set not to paint it (such as a table with its row highlight off) does a {st} {family} apply, and there {token} paints nothing.")
            };
            return Err(refuse(
                NO_EFFECT,
                &msg,
                Extra::run([format!("{P} set {slug} {token} {} --on {part}{}{}", q(v), if always || state.is_none() { String::new() } else { format!(" --state {}", state.unwrap()) }, mode_flag(&s))]),
            ));
        }
    }
    if jsr::test("^border(?!.*radius)(-|$)", "", prop) && parts(ctx, &s).len() == 1 {
        let part = parts(ctx, &s).remove(0);
        let inner: Vec<String> = border_parts(ctx, &part).into_iter().filter(|t| *t != part).collect();
        if !inner.is_empty() {
            return Err(refuse(
                NO_EFFECT,
                &format!("{part} draws no border of its own; its edges are the borders of {}, so set {prop} on {}.", inner.join(" and "), if inner.len() > 1 { "those parts" } else { "that part" }),
                Extra::run(inner.iter().map(|t| set_line(slug, prop, v, &without_only(&with(&s, &[("on", Some(t))])), false))),
            ));
        }
    }
    if jsr::test("^padding(-|$)", "", prop) && !truthy(&s, "state") && parts(ctx, &s).len() == 1 {
        let part = parts(ctx, &s).remove(0);
        let inner: Vec<String> = padded_parts(ctx, &part).into_iter().filter(|t| *t != part).collect();
        if !inner.is_empty() {
            return Err(refuse(
                NO_EFFECT,
                &format!("{part} is drawn as a table row, row group or column, which CSS draws no padding on; its space is the padding of {}, so set {prop} on {}.", inner.join(" and "), if inner.len() > 1 { "those parts" } else { "that part" }),
                Extra::run(inner.iter().map(|t| set_line(slug, prop, v, &without_only(&with(&s, &[("on", Some(t))])), false))),
            ));
        }
    }
    if !truthy(&s, "state") && prop == "color" {
        super::part_refusals::media_text_refusal(ctx, slug, &s, v)?;
    }
    super::part_refusals::line_refusal(ctx, slug, &s, prop, v)?;
    if jsr::test("^outline-(color|width|offset)$", "", prop) {
        super::part_refusals::no_outline_refusal(ctx, slug, data, &s, prop, v)?;
    }
    super::part_refusals::border_none_refusal(ctx, slug, data, &s, prop)?;
    if !truthy(&s, "state") && ["font-size", "font-weight", "line-height", "letter-spacing", "color"].contains(&prop) {
        let all = parts(ctx, &s);
        let inner: Vec<(String, Vec<String>)> = all.iter().map(|t| (t.clone(), inner_prop_tokens(ctx, t, prop))).filter(|(_, toks)| !toks.is_empty()).collect();
        let column = |t: &str, toks: &[String]| toks.len() > 1 && column_line_tokens(ctx, t, prop).join(",") == toks.join(",");
        let main = |t: &str| -> Option<String> {
            if prop != "font-size" || all.len() != 1 {
                return None;
            }
            main_text_size_token(ctx, t, tokens).filter(|m| !names_token(v, m))
        };
        let one_each = prop != "color" && inner.iter().all(|(t, toks)| toks.len() == 1 || column(t, toks) || main(t).is_some());
        if !inner.is_empty() && inner.len() == all.len() && one_each {
            let said = inner
                .iter()
                .map(|(part, toks)| {
                    if toks.len() == 1 {
                        format!("{part}'s text is drawn by elements inside it that set their own {prop} from {}, so the value goes into {} on {part}", toks[0], toks[0])
                    } else if column(part, toks) {
                        format!("{part}'s text is in parts inside it that set their own {prop} from {}, so the value goes into each: {}", toks.join(" and "), toks.iter().map(|tok| format!("{tok} on {part}")).collect::<Vec<_>>().join(", "))
                    } else {
                        format!("{part}'s text is drawn by elements inside it that set their own {prop} from {}, so the value goes into {} on {part}, the size of its main text", toks.join(" and "), main(part).unwrap_or_default())
                    }
                })
                .collect::<Vec<_>>()
                .join("; ");
            add_note(&mut s, &said);
        } else if !inner.is_empty() && inner.len() == all.len() {
            let (part, toks) = &inner[0];
            return Err(refuse(
                NO_EFFECT,
                &format!("{part}'s text is drawn by elements inside it that set their own {prop} from {}, so a {prop} on {part} never reaches it; set {} on {part} instead.", toks.join(", "), if toks.len() > 1 { "one of those tokens" } else { "that token" }),
                Extra::run(toks.iter().map(|tok| format!("{P} set {slug} {tok} {} --on {part}", q(v)))),
            ));
        }
    }
    if jsr::test(INHERITED_TEXT, "", prop) {
        let all = parts(ctx, &s);
        let held: Vec<(String, Vec<String>)> = all
            .iter()
            .filter_map(|t| {
                let vals = rec_field(ctx, t, "innerSets").and_then(|x| x.get(prop)).and_then(|x| x.as_array())?;
                let own = rec_field(ctx, t, "own").and_then(|o| o.get(prop)).map(|x| super::jsv::truthy(Some(x))).unwrap_or(false);
                (vals.len() > 1 && !own && inner_prop_tokens(ctx, t, prop).is_empty()).then(|| (t.clone(), vals.iter().map(|x| super::compile::js::js_str(Some(x))).collect()))
            })
            .collect();
        if !held.is_empty() && held.len() == all.len() {
            let (part, vals) = &held[0];
            return Err(refuse(
                NO_EFFECT,
                &format!("{part}'s text is laid out by an element inside it that sets its own {prop} ({}, as the component's props choose), so {prop} on {part} never shows; the app chooses it with that prop, never the theme.", vals.join(" or ")),
                Extra::run([format!("{HOW} {part}")]),
            ));
        }
    }
    if let Some(reach) = super::part_refusals::inherited_reach(ctx, &s, prop) {
        add_note(&mut s, &reach);
    }
    let text_parts = super::compile::js::color_prop_parts();
    let all = parts(ctx, &s);
    let when = tf(&s, "when").map(String::from);
    let prop_tokens: Vec<Vec<String>> = all.iter().map(|t| color_prop_tokens(ctx, t, when.as_deref())).collect();
    let prop_color = prop == "color" && is_color_value(v) && !prop_tokens.is_empty() && prop_tokens.iter().all(|k| !k.is_empty());
    if prop_color && all.iter().any(|t| t != "heading") {
        let toks = uniq(prop_tokens.iter().flatten().cloned());
        add_note(&mut s, &format!("the color goes into {} on {on}, the {} its color prop reads (Core sets that prop after part styles)", toks.join(" and "), if toks.len() > 1 { "tokens" } else { "token" }));
    }
    if !prop_color && (v.is_empty() || is_color_value(v)) && (prop == "color" || prop == "-webkit-text-fill-color") && all.iter().any(|t| text_parts.contains(t)) {
        if all.iter().all(|t| text_parts.contains(t)) {
            let named = jsr::exec(r"^color:([\w-]+)$", "", when.as_deref().unwrap_or("")).and_then(|m| m[1].clone());
            let color = if !v.is_empty() && is_color_value(v) && is_fixed_color(v) && !jsr::test(r"\bvar\(", "i", v) { v.to_string() } else { nearest_color_name(v).unwrap_or_else(|| "#1f2937".into()) };
            let colors: Vec<String> = color_prop_tokens(ctx, &on, when.as_deref()).into_iter().map(|t| jsr::replace("^--color-text-", "", &t, "")).collect();
            let scope = if named.is_some() { with(&s, &[("when", None)]) } else { s.clone() };
            return Err(refuse(
                NO_EFFECT,
                &format!(
                    "{on} takes its color from the color prop, which Core sets after part styles, so a color set on {on} never shows. Set the token its color prop reads ({}) on {on} instead.",
                    colors.iter().map(|c| format!("{c}: --color-text-{c}")).collect::<Vec<_>>().join("; ")
                ),
                Extra::run(colors.iter().map(|c| set_line(slug, &format!("--color-text-{c}"), &color, &scope, false))),
            ));
        }
        s.insert("note".into(), Value::String(format!("text, heading and link inside {on} keep the color their color prop gives; set --color-text-primary for those")));
    }
    if !super::compile::colors::is_safe_value(v) {
        let clean = super::gate::without_copy_debris(v);
        return Err(refuse(
            BAD_VALUE,
            &format!("\"{v}\" cannot be a CSS value: {UNSAFE_VALUE}."),
            Extra::run([if clean != v && super::compile::colors::is_safe_value(&clean) { set_line(slug, prop, &clean, &s, false) } else { format!("{HOW} {prop}") }]),
        ));
    }
    if jsr::test("radius$", "", prop) {
        super::part_refusals::refuse_invisible_corners(ctx, slug, &s, data)?;
    }
    if step {
        return Err(refuse(BAD_VALUE, &format!("\"more\"/\"less\" work only on dials. Give {prop} an exact CSS value."), Extra::run([format!("{HOW} {prop}")])));
    }
    if let Some(grammar) = property_problem(prop, v) {
        let mut extra = Extra::run([match &grammar.near {
            Some(n) => set_line(slug, prop, n, &s, false),
            None => format!("{HOW} {prop}"),
        }]);
        if let Some(n) = &grammar.near {
            if jsr::test("^[a-z-]+$", "i", v) {
                extra.did_you_mean = vec![n.clone()];
            }
        }
        return Err(refuse(BAD_VALUE, &format!("{prop} takes {}; \"{v}\" is not one.", grammar.takes), extra));
    }
    let sides = super::contrast::border::color_sides(prop, v);
    if let Some((colors, max)) = &sides {
        if colors.len() > *max {
            return Err(refuse(BAD_VALUE, &format!("{prop} takes 1 to {max} colors, one per side; \"{v}\" has {}.", colors.len()), Extra::run([format!("{HOW} {prop}")])));
        }
        if let Some((c, _)) = colors.iter().find(|(c, _)| !is_color_value(c) || !is_fixed_color(c)) {
            return Err(refuse(BAD_VALUE, &format!("{prop} takes a color for each side; \"{c}\" in \"{v}\" is not one."), Extra::run([format!("{HOW} {prop}")])));
        }
    }
    if sides.is_none() && is_color_prop(prop) && !CSS_WIDE.contains(&jsr::trim(v).to_lowercase().as_str()) && (!is_color_value(v) || !is_fixed_color(v)) {
        let gradient = jsr::test("gradient", "", v);
        let run = if gradient {
            format!("{P} set {slug} background {} --on {on}", q(v))
        } else {
            format!(
                "{P} set {slug} {prop} {} --on {on}{}{}{}",
                q(&nearest_color_name(v).unwrap_or_else(|| example_of("color", prop))),
                tf(&s, "when").map(|x| format!(" --when {x}")).unwrap_or_default(),
                tf(&s, "state").map(|x| format!(" --state {x}")).unwrap_or_default(),
                mode_flag(&s)
            )
        };
        return Err(refuse(BAD_VALUE, &format!("{prop} takes a color; \"{v}\" is not one.{}", if gradient { " Gradients go in background." } else { "" }), Extra::run([run])));
    }
    if is_color_prop(prop) || (prop == "background" && is_color_value(v)) {
        for (fallback, within) in inner_var_fallbacks(v) {
            if within.iter().any(|f| jsr::test("^(rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)$", "i", f)) || jsr::test(r"\bvar\(", "i", &fallback) {
                continue;
            }
            if fallback.is_empty() || !is_color_value(&fallback) {
                return Err(refuse(
                    BAD_VALUE,
                    &if fallback.is_empty() {
                        format!("{prop} takes a color; the var() in \"{v}\" has an empty fallback, which leaves it with no color when the variable is unset.")
                    } else {
                        format!("{prop} takes a color; \"{fallback}\", a var() fallback in \"{v}\", is not one, so the {prop} is lost when the variable is unset.")
                    },
                    Extra::run([set_line(slug, prop, &example_of("color", prop), &s, false)]),
                ));
            }
        }
    }
    if let Some(mode) = tf(&s, "mode").map(String::from) {
        if !is_color_prop(prop) && !(prop == "background" && is_color_value(v)) && !(prop == "border" && jsr::trim(v) == BORDER_TO_COLOR) && !(jsr::test("^background(-image)?$", "", prop) && jsr::test(r"gradient\(", "i", v) && !jsr::test(r"url\(", "i", v)) {
            return Err(super::part_refusals::mode_refusal(ctx, slug, &s, prop, v, &mode, on_flag));
        }
    }
    Ok(s)
}


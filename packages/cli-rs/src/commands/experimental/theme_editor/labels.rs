//! A value labeled with a word (`_check.mjs` `checkTyped`, 4749–5060): a
//! mode, a state, a device, a part, a flag's own name, another property's
//! or setting's name, or the setting's own name before the value, read by
//! `valueLabel`, `ownLabel`, `labelOwned` and `otherSettingLabel`.

use super::check::Flags;
use super::context::Ctx;
use super::err::{refuse, R};
use super::jsr;
use super::names::nearest;
use super::tables::{self, P};
use super::types::ThemeData;
use crate::commands::experimental::theme::context::Extra;
use crate::discovery::package_manager::quote_command_argument as q;
use crate::json::{Map, Value};

/// What `valueLabel(value)` reads: the label word, the rest, and the
/// variant named after the value.
#[derive(Debug, Clone)]
pub struct Label {
    pub word: String,
    pub rest: String,
    pub when: Option<String>,
}

const MODE_LABEL: &str = r#"^\s*\{?\s*["']?(?:(light|dark)[\s_-]*mode|mode[\s_-]*(light|dark))["']?\s*[:=]\s*(.+?)\s*;?\s*\}?\s*$"#;

/// `valueLabel(value)`.
pub fn value_label(value: &str) -> Option<Label> {
    if let Some(m) = jsr::exec(MODE_LABEL, "i", value) {
        return Some(Label { word: m[1].clone().or(m[2].clone()).unwrap_or_default().to_lowercase(), rest: jsr::trim(&m[3].clone().unwrap_or_default()).to_string(), when: None });
    }
    if let Some(t) = jsr::exec(r"^\s*(.+?)\s+(mode|theme|state|part|on|variant|size|when)\s*[:=]\s*([a-z][a-z0-9:-]*)\s*;?\s*$", "i", value) {
        let before = t[1].clone().unwrap_or_default();
        if !jsr::test("[:=]", "", &before) {
            let flag = t[2].clone().unwrap_or_default().to_lowercase();
            let word = t[3].clone().unwrap_or_default().to_lowercase();
            if jsr::test("^(variant|size|when)$", "", &flag) {
                return Some(Label { word: "when".into(), rest: jsr::trim(&before).to_string(), when: Some(if flag == "when" { word } else { format!("{flag}:{word}") }) });
            }
            return Some(Label { word, rest: jsr::trim(&before).to_string(), when: None });
        }
    }
    let m = jsr::exec(r#"^\s*\{?\s*["']?([a-zA-Z][a-zA-Z0-9 _-]*?|--[a-z0-9-]+)["']?\s*[:=]\s*(.+?)\s*;?\s*\}?\s*$"#, "", value)?;
    let raw = m[1].clone().unwrap_or_default();
    if jsr::test("^https?$", "i", &raw) {
        return None;
    }
    let word = jsr::replace(r"[\s_]+", "g", &jsr::replace(r"([a-z0-9])([A-Z])", "g", jsr::trim(&raw), "$1-$2"), "-").to_lowercase();
    let rest = jsr::replace(r#"^"(.*)"\s*,?$"#, "", jsr::trim(&m[2].clone().unwrap_or_default()), "$1");
    Some(Label { word, rest, when: None })
}

/// `ownLabel(thing, word)`.
pub fn own_label(thing: &str, word: &str) -> bool {
    word == thing || (thing == "font" && word == "font-family") || (thing.starts_with("--font-family") && (word == "font-family" || word == "font")) || (thing == "text-size" && word == "font-size")
}

/// `DIAL_PROPERTIES[dial](word)`.
fn dial_property(dial: &str, w: &str) -> Option<bool> {
    Some(match dial {
        "corners" => jsr::test(r"^border(-[a-z]+)*-radius$", "", w),
        "spacing" => jsr::test(r"^(padding|margin|gap|row-gap|column-gap)(-[a-z]+)*$", "", w),
        "text-size" => w == "font-size",
        "font" => w == "font" || w == "font-family",
        "headings" => w == "font-weight" || w == "letter-spacing",
        d if tables::palette_dials().iter().any(|p| *p == d) => w == "background" || super::prop_problem::is_color_prop(w),
        _ => return None,
    })
}

/// `labelOwned(ctx, thing, word, partProperty)`.
fn label_owned(ctx: &Ctx, thing: &str, word: &str, part_property: bool) -> bool {
    if word == thing || own_label(thing, word) {
        return true;
    }
    if part_property {
        return false;
    }
    if tables::dial(thing).is_some() {
        return dial_property(thing, word).unwrap_or(false);
    }
    if thing.starts_with("--") {
        let kebab = |p: &str| jsr::replace_with("[A-Z]", "g", p, |m, _| format!("-{}", m[0].unwrap_or("").to_lowercase()));
        return super::check_token::props_reading(ctx, thing).iter().any(|p| kebab(p) == word) || (super::compiler::is_color_token(thing) && (word == "background" || super::prop_problem::is_color_prop(word)));
    }
    false
}

/// `lettersBeyond(a, b)`.
fn letters_beyond(a: &str, b: &str) -> usize {
    let mut left: std::collections::HashMap<char, usize> = std::collections::HashMap::new();
    for c in b.chars() {
        *left.entry(c).or_default() += 1;
    }
    let mut more = 0;
    for c in a.chars() {
        match left.get_mut(&c) {
            Some(k) if *k > 0 => *k -= 1,
            _ => more += 1,
        }
    }
    more
}

/// `modeNear(text)`: light or dark, as a mode word reads, or a typo of one.
pub fn mode_near(text: &str) -> Option<&'static str> {
    if let Some(m) = super::normal::mode_word(text) {
        return Some(m);
    }
    let stem = jsr::replace(r"^mode-?", "", &jsr::replace(r"-?(?:only|mode)$", "", &jsr::replace(r"[\s_]+", "g", &jsr::trim(text).to_lowercase(), "-"), ""), "");
    let near: Vec<&'static str> = ["light", "dark"]
        .into_iter()
        .filter(|mode| {
            let (sl, ml) = (stem.chars().count(), mode.chars().count());
            if sl == ml {
                letters_beyond(&stem, mode) == 0
            } else {
                crate::commands::experimental::theme::normal::typo_near(&stem, mode) && letters_beyond(mode, &stem) <= usize::from(sl < ml) && letters_beyond(&stem, mode) <= usize::from(sl > ml)
            }
        })
        .collect();
    (near.len() == 1).then(|| near[0])
}

/// `otherSettingLabel(dial, value)`: a value labeled with another
/// setting's name: (thing, value).
pub fn other_setting_label(dial: &str, value: &str) -> Option<(String, String)> {
    let m = jsr::exec(r#"^\s*["']?([a-z][a-z0-9_-]*|--[a-z0-9-]+)["']?\s*[:=]\s*["']?(.+?)["']?\s*;?\s*$"#, "i", value)?;
    let label = jsr::replace("_", "g", &jsr::replace(r"([a-z0-9])([A-Z])", "g", &m[1].clone().unwrap_or_default(), "$1-$2"), "-").to_lowercase();
    if label == dial || (tables::dial(&label).is_none() && !label.starts_with("--")) {
        return None;
    }
    Some((label, m[2].clone().unwrap_or_default()))
}

fn str_table(key: &str) -> Vec<String> {
    super::compile::js::strs(Some(super::prop_problem::part_table(key)))
}

/// What the label reads leave: the value to check (the own label taken
/// off), or the check of the rest as it is (a one-mode theme's own mode).
pub enum Labeled {
    Value(String),
    Recheck(String),
}

/// The label reads of `checkTyped` (4749–5060) for a value typed.
pub fn label_checks(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, value: &str, flags: &Flags) -> R<Labeled> {
    let how = format!("{P} how");
    let dial = tables::dial(thing).is_some();
    let part_property = flags.on.is_some() && !dial && !thing.starts_with("--");
    let family_token = thing.starts_with("--font-family");
    let mut value = value.to_string();
    if !thing.contains("content") && (dial || part_property || thing.starts_with("--")) {
        let label = value_label(&value);
        if let Some(l) = &label {
            if l.word != thing && !label_owned(ctx, thing, &l.word, part_property) && tables::css_properties().contains(&l.word) && !jsr::trim(&l.rest).is_empty() {
                let sc = super::checkone::Scope::of_flags(flags);
                return Err(refuse(
                    "ERR_THEME_BAD_VALUE",
                    &format!("\"{value}\" is labeled {}, another property than {thing}; nothing is set from it.", l.word),
                    Extra { did_you_mean: vec![l.word.clone()], ..Extra::run([super::checkone::set_line(slug, &l.word, jsr::trim(&l.rest), &sc, false)]) },
                ));
            }
            if !own_label(thing, &l.word) && !tables::css_properties().contains(&l.word) {
                let rest = l.rest.clone();
                let scope = format!("{}{}", flags.on.as_ref().map(|o| format!(" --on {o}")).unwrap_or_default(), flags.when.as_ref().map(|o| format!(" --when {o}")).unwrap_or_default());
                if let Some(w) = &l.when {
                    let line = match &flags.on {
                        Some(on) => format!("{P} set {slug} {thing} {} --on {on} --when {w}", q(&rest)),
                        None => format!("{how} {}", q(&format!("{} {thing}", w.split(':').last().unwrap_or("")))),
                    };
                    return Err(refuse("ERR_THEME_BAD_VALUE", &format!("\"{value}\" names a variant after the value; a value for one variant is given with --on <part> --when {w}."), Extra { did_you_mean: vec!["--when".into()], ..Extra::run([line]) }));
                }
                let mode = mode_near(&l.word);
                let palette = tables::palette_dials().iter().any(|d| *d == thing);
                let colorful = palette || (thing.starts_with("--") && super::compiler::is_color_token(thing)) || (part_property && jsr::test("color|^background$|^fill$|^stroke$|shadow", "", thing));
                let groups = super::compile::parts::groups_of(ctx);
                let is_part = |w: &str| ctx.project.target(w).is_some() || groups.contains_key(w);
                let only = super::checkone::one_mode_of_theme(data);
                if let (Some(mode), Some(only)) = (mode, only) {
                    if mode == only {
                        return Ok(Labeled::Recheck(rest));
                    }
                    return Err(refuse(
                        "ERR_THEME_BAD_VALUE",
                        &format!("\"{}\" in \"{value}\" names the {mode} mode, which this {only}-only theme does not show.", l.word),
                        Extra::run([format!("{P} set {slug} mode both"), format!("{P} set {slug} {thing} {}{scope}", q(&rest))]),
                    ));
                }
                if let (Some(mode), true) = (mode, dial && palette) {
                    let mut run = vec![format!("{P} set {slug} {thing} {}{scope}", q(&rest))];
                    if thing == "accent" {
                        run.push(format!("{P} set {slug} --color-accent {}{scope} --mode {mode}", q(&rest)));
                    }
                    return Err(refuse("ERR_THEME_BAD_VALUE", &format!("\"{}\" in \"{value}\" names the {mode} mode; {thing} makes both modes from one color.", l.word), Extra::run(run)));
                }
                if let (Some(level), true) = (jsr::exec(r"^h([1-6])$", "", &l.word).and_then(|m| m[1].clone()), thing == "headings") {
                    let w = jsr::trim(&rest).to_lowercase();
                    let rung = |k: &str| tables::data()[k].get(w.as_str()).map(|v| super::jsv::string(Some(v)));
                    let run = if let Some(fw) = rung("headingWeights") {
                        vec![format!("{P} set {slug} font-weight {fw} --on heading --when level:{level}"), format!("{P} set {slug} headings {w}")]
                    } else if let Some(tr) = rung("headingTracking") {
                        vec![format!("{P} set {slug} letter-spacing {} --on heading --when level:{level}", q(&tr)), format!("{P} set {slug} headings {w}")]
                    } else {
                        vec![format!("{how} headings")]
                    };
                    return Err(refuse("ERR_THEME_BAD_VALUE", &format!("\"{}\" in \"{value}\" is one heading level; headings sets every level, and one level is set with --on heading --when level:{level}.", l.word), Extra::run(run)));
                }
                if let Some(mode) = mode {
                    return Err(refuse(
                        "ERR_THEME_BAD_VALUE",
                        &if colorful { format!("\"{}\" in \"{value}\" names the {mode} mode; a value for one mode is given with --mode {mode}.", l.word) } else { format!("\"{}\" in \"{value}\" names the {mode} mode, and {thing} is the same in light and dark.", l.word) },
                        Extra::run([format!("{P} set {slug} {thing} {}{scope}{}", q(&rest), if colorful { format!(" --mode {mode}") } else { String::new() })]),
                    ));
                }
                if str_table("stateWords").contains(&l.word) {
                    let (message, line) = match &flags.on {
                        Some(_) => (format!("\"{}\" in \"{value}\" is a state; a value for it is given with --state {}.", l.word, l.word), format!("{P} set {slug} {thing} {}{scope} --state {}", q(&rest), l.word)),
                        None => (format!("\"{}\" in \"{value}\" is a state; a state is set on a part, with --on <part> --state {}.", l.word, l.word), format!("{how} {}", q(&format!("{} {thing}", l.word)))),
                    };
                    return Err(refuse("ERR_THEME_BAD_VALUE", &message, Extra::run([line])));
                }
                if str_table("deviceWords").contains(&l.word) {
                    return Err(refuse(
                        "ERR_THEME_BAD_VALUE",
                        &format!("\"{}\" in \"{value}\" names a kind of screen; the editor sets {thing} for every screen, not for one kind.", l.word),
                        Extra::run([format!("{P} set {slug} {thing} {}{scope}", q(&rest))]),
                    ));
                }
                if let Some(on_part) = jsr::exec(r"^on-([a-z][a-z0-9-]*)$", "", &l.word).and_then(|m| m[1].clone()).filter(|p| is_part(p)) {
                    return Err(refuse("ERR_THEME_BAD_VALUE", &format!("\"{value}\" names the part {on_part}; a value for one part is given with --on {on_part}."), Extra::run([format!("{P} set {slug} {thing} {} --on {on_part}", q(&rest))])));
                }
                if is_part(&l.word) {
                    return Err(refuse(
                        "ERR_THEME_BAD_VALUE",
                        &format!("\"{}\" in \"{value}\" is a part; a value for one part is given with --on {}.", l.word, l.word),
                        Extra::run([format!("{P} set {slug} {thing} {} --on {}", q(&rest), l.word)]),
                    ));
                }
                let flag_word = match l.word.as_str() {
                    "state" | "states" => Some("state"),
                    "part" | "on" | "component" => Some("on"),
                    "variant" | "size" | "when" | "prop" => Some("when"),
                    "mode" | "theme" => Some("mode"),
                    _ => None,
                };
                if let Some(fw) = flag_word {
                    let takes = if fw == "mode" { mode_near(&rest).is_some() } else { other_setting_label(thing, &value).is_none() };
                    if takes {
                        let r = jsr::trim(&rest).to_lowercase();
                        let words = jsr::split(r"\s+", "", jsr::trim(&rest));
                        let (fv, more) = (words[0].clone(), words[1..].to_vec());
                        if fw != "mode" && !more.is_empty() {
                            let flagged = if fw == "on" {
                                Some(format!(" --on {fv}{}", flags.when.as_ref().map(|w| format!(" --when {w}")).unwrap_or_default()))
                            } else if flags.on.is_some() {
                                Some(format!("{scope} --{fw} {}", if fw == "when" && l.word != "when" && l.word != "prop" { format!("{}:{fv}", l.word) } else { fv.clone() }))
                            } else {
                                None
                            };
                            let line = match flagged {
                                Some(f) => format!("{P} set {slug} {thing} {}{f}", q(&more.join(" "))),
                                None => format!("{how} {}", q(&format!("{fv} {thing}"))),
                            };
                            return Err(refuse(
                                "ERR_THEME_BAD_VALUE",
                                &format!("\"{value}\" holds the {fw} {fv} and the value {}; the {fw} is given with --{fw}.", more.join(" ")),
                                Extra { did_you_mean: vec![format!("--{fw}")], ..Extra::run([line]) },
                            ));
                        }
                        let m = if fw == "mode" { mode_near(&r) } else { None };
                        let when = if fw == "when" { Some(if l.word == "when" || l.word == "prop" { r.clone() } else { format!("{}:{r}", l.word) }) } else { None };
                        let message = match fw {
                            "mode" => format!(
                                "\"{value}\" names {}, not a value for {thing}: {}.",
                                m.map(|m| format!("the {m} mode")).unwrap_or_else(|| "a mode".into()),
                                if colorful { format!("a value for one mode is given with --mode {}", m.unwrap_or("dark")) } else { format!("a theme for one mode is set with `set {slug} mode {}-only`", m.unwrap_or("dark")) }
                            ),
                            "state" => format!("\"{value}\" names a state, not a value for {thing}: a value for a state is given with --on <part> --state {r}."),
                            "on" => format!("\"{value}\" names a part, not a value for {thing}: a value for one part is given with --on {r}."),
                            _ => format!("\"{value}\" names a variant, not a value for {thing}: a value for one variant is given with --on <part> --when {}.", when.clone().unwrap_or_default()),
                        };
                        let line = if fw == "mode" && !colorful { format!("{P} set {slug} mode {}-only", m.unwrap_or("dark")) } else { format!("{how} {}", q(&format!("{r} {thing}"))) };
                        return Err(refuse("ERR_THEME_BAD_VALUE", &message, Extra { did_you_mean: vec![format!("--{fw}")], ..Extra::run([line]) }));
                    }
                }
                if (thing == "font" || family_token || thing == "font-family") && jsr::test(r"^(ital,)?wght@|^ital@", "i", &rest) {
                    let family = jsr::trim(&value.split(':').next().unwrap_or("").replace('+', " ")).to_string();
                    return Err(refuse(
                        "ERR_THEME_BAD_VALUE",
                        &format!("\"{value}\" is a Google Fonts family spec; {thing} takes the family ({family}). A weight is set with font-weight or a --font-weight-* token."),
                        Extra::run([format!("{P} set {slug} {thing} {}{scope}", q(&family))]),
                    ));
                }
                if !family_token && other_setting_label(thing, &value).is_none() {
                    let dials: Vec<String> = tables::dials().keys().cloned().collect();
                    return Err(refuse(
                        "ERR_THEME_BAD_VALUE",
                        &format!("\"{}\" in \"{value}\" is not a name the editor reads for {thing}; give the value alone.", l.word),
                        Extra { did_you_mean: nearest(&l.word, &dials, 3), ..Extra::run([format!("{how} {thing}")]) },
                    ));
                }
            }
            if own_label(thing, &l.word) && (l.word != "font" || !jsr::test(r"\d", "", &l.rest)) && !jsr::trim(&jsr::replace(r";+\s*$", "", &l.rest, "")).is_empty() {
                value = l.rest.clone();
            }
        }
    }
    if (dial || part_property || thing.starts_with("--")) && !thing.contains("content") {
        if let Some((other, ov)) = other_setting_label(thing, &value) {
            let on = flags.on.as_ref().map(|o| format!(" --on {o}")).unwrap_or_default();
            let mut run = vec![format!("{P} set {slug} {other} {}{on}", q(&ov))];
            if flags.on.is_some() && part_property {
                run.push(format!("{P} set {slug} {other} {}", q(&ov)));
            }
            if dial && thing != "font" {
                run.push(format!("{P} set {slug} {thing} {}{on}", q(&ov)));
            }
            return Err(refuse("ERR_THEME_BAD_VALUE", &format!("\"{value}\" is labeled {other}, another setting than {thing}; nothing is set from it."), Extra { did_you_mean: vec![other.clone()], ..Extra::run(run) }));
        }
    }
    if dial && thing != "font" {
        if let Some((_, v)) = super::check::pasted_declaration(&value) {
            if !v.is_empty() {
                value = v;
            }
        }
    }
    Ok(Labeled::Value(value))
}

#[allow(dead_code)]
fn unused(_: Map<String, Value>) {}

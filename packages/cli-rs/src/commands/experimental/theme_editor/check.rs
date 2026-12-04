//! Port of the setting checks in `_check.mjs` (`checkSetting`,
//! `checkTyped`, `checkOne`) and `valueProblem` (`_settings.mjs`), for a
//! dial given one plain word with no scope: the rest of the checks (a
//! value with a label, a pair, a part's name or several words; colors,
//! fonts and the scaled dials; tokens and part properties) are not cloned
//! yet, and say so.

use super::dials::dial_number;
use super::err::{not_cloned, refuse, Extra, Fail, R};
use super::jsr;
use super::css_color::color_problem;
use super::names::{closest_of, nearest};
use crate::discovery::package_manager::quote_command_argument;
use super::tables::{self, P};
use crate::json::{Map, Value};

/// The scope flags of a setting (`SetFlags`).
#[derive(Debug, Clone, Default)]
pub struct Flags {
    pub on: Option<String>,
    pub when: Option<String>,
    pub state: Option<String>,
    pub mode: Option<String>,
    pub only: bool,
    /// `sides`: set's own value, where a box shorthand that one length
    /// works for is written as its sides (never a saved entry).
    pub sides: bool,
    /// `{saved: true}`: a saved entry checked as storedProblems checks it.
    pub saved: bool,
    /// `{reads}`: the custom properties the theme sets where the value is
    /// read (a var() of one reads it).
    pub reads: Option<Vec<String>>,
    /// `{element}`: the custom properties set on the element the value is
    /// set on, when that is not the theme's root (a surface's own).
    pub element: Option<crate::json::Map<String, crate::json::Value>>,
}

fn how(thing: &str) -> String {
    format!("{P} how {thing}")
}

/// `dialWordOf(thing, value)`: a dial's own words in any case.
pub fn dial_word_of(thing: &str, value: &str) -> Option<String> {
    let d = tables::dial(thing)?;
    let words: Vec<&str> = d.values.split('|').filter(|w| jsr::test("^[a-z][a-z-]*$", "", w)).collect();
    let lower = jsr::trim(value).to_lowercase();
    if lower.is_empty() {
        return None;
    }
    let read: Vec<String> = if thing == "font" { vec![lower.clone()] } else { jsr::split(r"\s+", "", &lower) };
    read.iter().all(|w| words.contains(&w.as_str())).then_some(lower)
}

/// `normalValue(thing, value)` for a setting that is no font.
fn normal_value(value: &str) -> String {
    let one = jsr::replace(r"\s*[\r\n]+\s*", "g", value, " ");
    jsr::trim(&jsr::replace(r"\t+", "g", &one, " ")).to_string()
}

/// `DIAL_WORDS[thing][word]`.
fn dial_word(thing: &str, word: &str) -> Option<String> {
    tables::data()["dialWords"].get(thing).and_then(|m| m.get(word)).and_then(|v| v.as_str()).map(String::from)
}

/// The dials one plain word is checked for here.
const KEYWORD_DIALS: [&str; 4] = ["surfaces", "buttons", "badges", "type"];

/// What the checks read of the theme's data: its mode and the dial
/// settings it holds so far, as `{thing, value}`.
#[derive(Clone, Default)]
pub struct Data {
    pub mode: String,
    pub dials: Vec<(String, String)>,
    /// The project the checks read (the font packages it has).
    pub project: Option<std::rc::Rc<super::cache::ThemeProject>>,
}

/// `checkSetting(ctx, slug, data, thing, value, flags, unset)`: the one
/// check of a setting, as `set` and `undo` read it. A whole-theme dial is
/// checked here; a token by `check_token`; a setting on a part (`--on`,
/// `--when`, `--state`) and a part property by `check_part`.
pub fn check_setting(ctx: &super::context::Ctx, slug: &str, data: &super::types::ThemeData, thing: &str, value: Option<&str>, flags: &Flags, unset: bool) -> R<Map<String, Value>> {
    match check_typed_any(ctx, slug, data, thing, value, flags, unset) {
        Err(Fail::A(e)) => Err(keep_typed_scope(e, ctx, slug, data, flags)?),
        other => other,
    }
}

/// `keepTypedScope(e, ctx, slug, data, flags)`: every line a refusal
/// offers keeps the --state, --when (on the same part) and --mode typed,
/// where the command takes the line with them.
fn keep_typed_scope(mut e: super::err::AErr, ctx: &super::context::Ctx, slug: &str, data: &super::types::ThemeData, flags: &Flags) -> R<Fail> {
    let typed: Vec<&str> = [("state", &flags.state), ("when", &flags.when), ("mode", &flags.mode)].into_iter().filter(|(_, v)| v.as_ref().map(|v| !v.is_empty()).unwrap_or(false)).map(|(k, _)| k).collect();
    if e.suggestions.is_empty() || typed.is_empty() {
        return Ok(Fail::A(e));
    }
    let of = |f: &super::edit::Scope, k: &str| -> Option<String> {
        match k {
            "state" => f.state.clone(),
            "when" => f.when.clone(),
            _ => f.mode.clone(),
        }
    };
    let typed_of = |k: &str| -> Option<String> {
        match k {
            "state" => flags.state.clone(),
            "when" => flags.when.clone(),
            _ => flags.mode.clone(),
        }
    };
    let mut out = vec![];
    for x in e.suggestions.clone() {
        let undo_prefix = format!("{P} undo {slug} ");
        let set_prefix = format!("{P} set {slug} ");
        let sub = if x.name.starts_with(&undo_prefix) { Some("undo") } else if x.name.starts_with(&set_prefix) { Some("set") } else { None };
        let line = sub.and_then(|sub| super::edit::read_set_line(&if sub == "undo" { x.name.replacen(&format!("{P} undo "), &format!("{P} set "), 1) } else { x.name.clone() }, slug));
        let (Some(sub), Some(line)) = (sub, line) else {
            out.push(x);
            continue;
        };
        let missing: Vec<&str> = typed.iter().copied().filter(|k| of(&line.flags, k).is_none() && (*k == "mode" || line.flags.on == flags.on)).collect();
        if missing.is_empty() {
            out.push(x);
            continue;
        }
        let to_flags = |sc: &super::edit::Scope| Flags { on: sc.on.clone(), when: sc.when.clone(), state: sc.state.clone(), mode: sc.mode.clone(), only: sc.only, ..Default::default() };
        let with = |sc: &mut super::edit::Scope, k: &str| match k {
            "state" => sc.state = typed_of(k),
            "when" => sc.when = typed_of(k),
            _ => sc.mode = typed_of(k),
        };
        let takes = |sc: &super::edit::Scope| -> R<bool> {
            match check_typed_any(ctx, slug, data, &line.thing, Some(&line.value), &to_flags(sc), sub == "undo") {
                Ok(_) => Ok(true),
                Err(Fail::A(_)) => Ok(false),
                Err(n) => Err(n),
            }
        };
        let mut all = line.flags.clone();
        for k in &missing {
            with(&mut all, k);
        }
        let kept = if takes(&all)? {
            Some(all)
        } else {
            let mut found = None;
            for k in &missing {
                let mut one = line.flags.clone();
                with(&mut one, k);
                if takes(&one)? {
                    found = Some(one);
                    break;
                }
            }
            found
        };
        match kept {
            None => out.push(x),
            Some(k) => out.push(crate::cli::command::Suggestion { name: super::edit::set_line(slug, &line.thing, &line.value, &k, sub == "undo"), reason: x.reason.clone() }),
        }
    }
    e.suggestions = out;
    Ok(Fail::A(e))
}

/// `checkTyped` for any setting, with no scope pass on its refusals.
fn check_typed_any(ctx: &super::context::Ctx, slug: &str, data: &super::types::ThemeData, thing: &str, value: Option<&str>, flags: &Flags, unset: bool) -> R<Map<String, Value>> {
    // (A dial's value with a label, `dark: red` or `accent: red`, goes
    // through the label reads first; the font dial reads its own.)
    let labeled_dial = !unset && tables::dial(thing).is_some() && value.map(|v| jsr::test(r#"[:=/,;(){}<>\[\]"'`\\]|\S\s+\S|(^|\s)#(\s|$)"#, "", v) || (thing == "font" && v.contains('|'))).unwrap_or(false);
    let scoped = flags.on.is_some() || flags.when.is_some() || flags.state.is_some() || ((flags.mode.is_some() || flags.only) && tables::dial(thing).is_some()) || labeled_dial;
    if scoped || (!thing.starts_with("--") && tables::dial(thing).is_none()) {
        return super::check_part::check_part(ctx, slug, data, thing, value, flags, unset);
    }
    if thing.starts_with("--") {
        return super::check_token::check_token(ctx, slug, data, thing, value, flags, unset);
    }
    if unset && thing == "headings" && flags.mode.is_none() && !flags.only {
        // With no word, the one headings setting the theme has; a half or a
        // rung word names its half.
        let held: Vec<&super::types::Setting> = data.settings.iter().filter(|x| x.str("thing") == Some("headings")).collect();
        let w = jsr::trim(value.unwrap_or("")).to_lowercase();
        let has = |k: &str| tables::data()[k].get(w.as_str()).is_some();
        let axis = if has("headingTracking") || w == "tracking" {
            "tracking".to_string()
        } else if has("headingWeights") || w == "weight" {
            "weight".to_string()
        } else if held.len() == 1 {
            held[0].str("axis").unwrap_or("weight").to_string()
        } else {
            "weight".to_string()
        };
        let mut m = Map::new();
        m.insert("thing".into(), Value::String(thing.into()));
        m.insert("value".into(), Value::String(super::dials::dial_number(thing, &super::checkone::normal_value(thing, value.unwrap_or("")))));
        m.insert("source".into(), Value::String("dial".into()));
        m.insert("axis".into(), Value::String(axis));
        return Ok(m);
    }
    if unset && flags.mode.is_none() && !flags.only && thing != "headings" {
        // A whole-theme dial named as it is: the dial, with the value typed
        // (trimmed), or none.
        let mut m = Map::new();
        m.insert("thing".into(), Value::String(thing.into()));
        m.insert("value".into(), Value::String(jsr::trim(value.unwrap_or("")).to_string()));
        m.insert("source".into(), Value::String("dial".into()));
        return Ok(m);
    }
    check_dial(slug, &dial_data(ctx, data), thing, value, flags, unset)
}

/// The settings a dial is checked against (`Data`), from the theme's data.
pub fn dial_data(ctx: &super::context::Ctx, data: &super::types::ThemeData) -> Data {
    Data {
        mode: data.mode.clone(),
        dials: data.settings.iter().map(|x| (x.str("thing").unwrap_or("").to_string(), super::jsv::string(x.fields.get("value")))).collect(),
        project: Some(ctx.project.clone()),
    }
}

/// `checkSetting(...)` for a whole-theme dial, against the dials so far.
pub fn check_dial(slug: &str, data: &Data, thing: &str, value: Option<&str>, flags: &Flags, unset: bool) -> R<Map<String, Value>> {
    check_dial_read(slug, data, thing, value, flags, unset, false)
}

/// The DIALS branch of `checkOne`; `read`: the value has been through
/// `checkTyped` and `checkOne`'s prefix already (marks and words read).
pub fn check_dial_read(slug: &str, data: &Data, thing: &str, value: Option<&str>, flags: &Flags, unset: bool, read: bool) -> R<Map<String, Value>> {
    if unset {
        return not_cloned("experimental theme editor: the checks of an undo");
    }
    if flags.on.is_some() || flags.when.is_some() || flags.state.is_some() || flags.mode.is_some() || flags.only {
        return not_cloned("experimental theme editor: the checks of a setting with a scope");
    }
    if tables::dial(thing).is_none() {
        return not_cloned("experimental theme editor: the checks of a token or a part's property");
    }
    // (A font with no value reads as none through the family readers: it
    // is refused as a value not given, as any dial's is.)
    let value = value.map(|v| dial_word_of(thing, v).unwrap_or_else(|| v.to_string()));
    if let Some(v) = &value {
        // A value with a label, a pair, a function, quotes or several words
        // (or, for a font, a list split by `|`) takes the readers this port
        // does not have yet.
        if !read && (jsr::test(r#"[:=/,;(){}<>\[\]"'`\\]|\S\s+\S|(^|\s)#(\s|$)"#, "", v) || (thing == "font" && v.contains('|'))) {
            return not_cloned("experimental theme editor: the checks of a value with marks or several words");
        }
        if jsr::test(r"\b(?:NaN|undefined)\b", "", v) {
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &format!("\"{}\" holds {}, which is no CSS value: Core refuses a theme that resolves to it.", jsr::trim(v), if jsr::test(r"\bNaN\b", "", v) { "NaN" } else { "undefined" }),
                Extra::run([how(thing)]),
            ));
        }
    }
    if thing == "font" {
        if let Some(v) = value.as_deref().filter(|v| !jsr::trim(v).is_empty()) {
            let Some(project) = data.project.clone() else { return not_cloned("experimental theme editor: the font dial checked with no project") };
            font_list_refusal(slug, v, &project)?;
            let meant = jsr::trim(&jsr::replace(r"\s+", "g", &jsr::replace(r";+\s*$", "", &jsr::replace(r"\s*!\s*important\s*$", "i", &jsr::replace(r";+\s*$", "", &typed_plain(v), ""), ""), ""), " ")).to_string();
            if !meant.is_empty() && meant != jsr::trim(v) {
                return not_cloned("experimental theme editor: a font typed with marks to read away");
            }
        }
    }
    let mut s = check_one(slug, data, thing, value.as_deref())?;
    if let Some(why) = value_problem(&s) {
        return Err(refuse("ERR_THEME_BAD_VALUE", &format!("{why}."), Extra::run([how(thing)])));
    }
    if thing == "font" && !s.contains_key("note") {
        if let (Some(v), Some(project)) = (value.as_deref(), data.project.as_ref()) {
            if let Some(n) = font_note(slug, v, project) {
                s.insert("note".into(), Value::String(n));
            }
        }
    }
    Ok(s)
}

/// `checkOne(...)` for a dial with no scope.
fn check_one(slug: &str, data: &Data, thing: &str, value: Option<&str>) -> R<Map<String, Value>> {
    check_one_in(slug, data, thing, value, &Default::default())
}

/// The DIALS branch of `checkOne` for a value; `sc`: the part scope its
/// lines keep (a dial on a part: corners, spacing, a font role).
pub fn check_one_in(slug: &str, data: &Data, thing: &str, value: Option<&str>, sc: &super::edit::Scope) -> R<Map<String, Value>> {
    let Some(value) = value.filter(|v| !jsr::trim(v).is_empty()) else {
        return Err(refuse("ERR_MISSING_ARGUMENT", &format!("Give a value for {thing}."), Extra::run([format!("{P} set --help")])));
    };
    let v = dial_number(thing, &normal_value(value));
    let mut s = Map::new();
    s.insert("thing".into(), Value::String(thing.into()));
    s.insert("value".into(), Value::String(v.clone()));
    s.insert("source".into(), Value::String("dial".into()));
    if thing == "corners" || thing == "spacing" {
        let w = v.to_lowercase();
        let (more, less) = if thing == "corners" {
            (r"^(rounder|softer|bigger|larger|curvier|more rounded)$", r"^(sharper|squarer|smaller|tighter|harder|less rounded)$")
        } else {
            (r"^(roomier|looser|bigger|larger|wider|airier|more spacious)$", r"^(tighter|denser|smaller|narrower|more compact|closer)$")
        };
        if jsr::test(more, "", &w) {
            return check_one_in(slug, data, thing, Some("more"), sc);
        }
        if jsr::test(less, "", &w) {
            return check_one_in(slug, data, thing, Some("less"), sc);
        }
    }
    let d = tables::dial(thing).expect("a dial");
    if (v == "more" || v == "less") && !["corners", "spacing", "text-size", "vibrancy"].contains(&thing) {
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("\"{v}\" steps a dial with a scale (corners, spacing, text-size, vibrancy); {thing} takes one of {}.", d.values.replace('|', ", ")),
            Extra::run([how(thing)]),
        ));
    }
    if thing == "font" {
        check_font_on(slug, &v, false, &mut s, sc.on.as_deref())?;
        return Ok(s);
    }
    if KEYWORD_DIALS.contains(&thing) {
        let ok: Vec<String> = d.values.split('|').map(String::from).collect();
        let lower = v.to_lowercase();
        if !ok.contains(&v) {
            let meant = dial_word(thing, &lower);
            let near: Vec<String> = if ok.contains(&lower) {
                vec![lower.clone()]
            } else if let Some(m) = meant {
                vec![m]
            } else {
                closest_of(&lower, &ok)
            };
            let text_size_word = ["small", "medium", "large", "larger"].contains(&lower.as_str());
            let as_text_size = if thing == "type" && !text_size_word && jsr::test("[a-z%]$", "", &lower) { text_size_px(&lower) } else { None };
            let run: Vec<String> = if thing == "type" && (text_size_word || as_text_size.is_some()) {
                vec![format!("{P} set {slug} text-size {}", if text_size_word { lower.clone() } else { crate::json::js_number_to_string(as_text_size.unwrap()) })]
            } else if !near.is_empty() {
                near.iter().map(|x| format!("{P} set {slug} {thing} {x}")).collect()
            } else if thing == "type" && ratio_preset(&lower).is_some() {
                vec![format!("{P} set {slug} type {}", ratio_preset(&lower).unwrap())]
            } else if let Some(rung) = corner_rungs().into_iter().find(|n| *n == jsr::replace("s$", "", &lower, "")).or_else(|| (jsr::test("[a-z%]$", "", &lower) && length_px(&lower).is_some()).then(|| lower.clone())) {
                let on = match thing {
                    "buttons" => " --on button",
                    "badges" => " --on badge",
                    _ => "",
                };
                vec![format!("{P} set {slug} corners {}{on}", quote_command_argument(&rung))]
            } else {
                let mut r: Vec<String> = if jsr::test(r"^[+-]?\d*\.?\d+$", "", &lower) {
                    ok.iter().filter(|w| jsr::test("^[a-z-]+$", "", w)).take(4).map(|w| format!("{P} set {slug} {thing} {w}")).collect()
                } else {
                    vec![]
                };
                r.push(how(thing));
                r
            };
            return Err(refuse("ERR_THEME_BAD_VALUE", &format!("{thing} takes {}, not \"{v}\".", d.values), Extra { run: crate::commands::experimental::theme::context::lines(run), did_you_mean: near, ..Default::default() }));
        }
        return Ok(s);
    }
    if thing == "mode" {
        let modes = ["both", "light-only", "dark-only"];
        if !modes.contains(&v.as_str()) {
            let lower = jsr::replace(r"^mode\s*[=:]\s*", "", &v.to_lowercase(), "");
            let near: Vec<String> = match super::dials::mode_dial_value(&v) {
                Some(m) => vec![m],
                None => nearest(&lower, &modes.iter().map(|m| m.to_string()).collect::<Vec<_>>(), 3),
            };
            let run: Vec<String> = match near.first() {
                Some(n) => vec![format!("{P} set {slug} mode {n}")],
                None => modes.iter().map(|m| format!("{P} set {slug} mode {m}")).collect(),
            };
            return Err(refuse("ERR_THEME_BAD_VALUE", &format!("mode takes both, light-only, or dark-only, not \"{v}\"."), Extra { run: crate::commands::experimental::theme::context::lines(run), did_you_mean: near, ..Default::default() }));
        }
        return Ok(s);
    }
    if thing == "vibrancy" {
        let step = v == "more" || v == "less";
        if step {
            return not_cloned("experimental theme editor: a step of vibrancy");
        }
        // The colors a theme sets, each the seed it grows from (a theme
        // being made has no source of its own yet).
        let colors: Vec<(String, String)> = data.dials.iter().filter(|(k, _)| tables::palette_dials().contains(k)).cloned().collect();
        let mut in_effect: Vec<(String, String, String)> = vec![];
        for dial in tables::palette_dials() {
            if let Some((_, value)) = colors.iter().rev().find(|(k, _)| *k == dial) {
                if let Some(seed) = seed_of(value) {
                    in_effect.push((dial.clone(), seed, value.clone()));
                }
            }
        }
        let can_apply = in_effect.iter().any(|(dial, seed, _)| vibrancy_moves(dial, seed, 0.0, 100.0));
        let whole = jsr::test(r"^\d{1,3}$", "", &v);
        if can_apply && (!whole || super::catalog::js_number(&v) > 100.0) {
            let bare = jsr::trim(&jsr::replace(r#"^(["'])(.*)\1$"#, "", jsr::trim(&v), "$2")).to_string();
            let word = bare.to_lowercase();
            let n = super::css_color::css_number(&super::gate::comma_numbers(&bare, false));
            let scaled = n.as_ref().map(|(value, unit)| if unit.is_empty() && *value > 0.0 && *value < 1.0 { value * 100.0 } else { *value });
            let near = if word == "more" || word == "less" {
                Some(word.clone())
            } else {
                match (&n, scaled) {
                    (Some((_, unit)), Some(x)) if unit.is_empty() || unit == "%" => Some(crate::json::js_number_to_string(x.round().clamp(0.0, 100.0))),
                    _ => None,
                }
            };
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &format!("vibrancy takes a whole number from 0 (gray) to 100 (most vivid), or more or less, not \"{v}\"."),
                Extra::run([match near {
                    Some(n) => format!("{P} set {slug} vibrancy {n}"),
                    None => how("vibrancy"),
                }]),
            ));
        } else if whole {
            s.insert("value".into(), Value::String(crate::json::js_number_to_string(super::catalog::js_number(&v))));
        }
        if !can_apply {
            let message = if !colors.is_empty() {
                let shown: Vec<String> = if in_effect.is_empty() { colors.iter().map(|(k, x)| format!("{k} {x}")).collect() } else { in_effect.iter().map(|(d, _, x)| format!("{d} {x}")).collect() };
                format!("vibrancy sets how saturated the generated colors are, and every color this theme shows ({}) comes out the same at every vibrancy: a gray with no hue to change, so it would change nothing. Set a color first.", shown.join("; "))
            } else {
                "vibrancy sets how saturated the generated colors are, and this theme sets no color yet. Set one first.".to_string()
            };
            return Err(refuse("ERR_THEME_NO_EFFECT", &message, Extra::run([how("accent")])));
        }
        return Ok(s);
    }
    if thing == "headings" {
        let weights = rung_map("headingWeights");
        let tracking = rung_map("headingTracking");
        let known = |w: &str| weights.iter().any(|(k, _)| k == w) || tracking.iter().any(|(k, _)| k == w);
        let more_word = |w: &str| -> Option<&'static str> {
            match w {
                "lighter" | "thinner" => Some("light"),
                "bolder" => Some("bold"),
                "heavier" => Some("heavy"),
                "wider" | "looser" => Some("wide"),
                _ => None,
            }
        };
        let lower = jsr::trim(&v).to_lowercase();
        headings_words_refusal(slug, &v)?;
        if let Some((_, _)) = weights.iter().find(|(k, _)| *k == v) {
            s.insert("axis".into(), Value::String("weight".into()));
            return Ok(s);
        }
        if tracking.iter().any(|(k, _)| *k == v) {
            s.insert("axis".into(), Value::String("tracking".into()));
            return Ok(s);
        }
        let words: Vec<String> = weights.iter().chain(tracking.iter()).map(|(k, _)| k.clone()).collect();
        let weight_word = tables::data()["gate"]["weightWords"].get(jsr::replace(r"[\s-]+", "g", &lower, "").as_str()).and_then(|x| x.as_str()).map(|x| super::catalog::js_number(x));
        let weight = if jsr::test(r"^\d+(\.\d+)?$", "", &lower) { Some(super::catalog::js_number(&lower)) } else { weight_word };
        let readings: Vec<String> = if words.contains(&lower) {
            vec![lower.clone()]
        } else if let Some(w) = weight {
            let mut best = &weights[0];
            for b in &weights[1..] {
                if (super::catalog::js_number(&b.1) - w).abs() < (super::catalog::js_number(&best.1) - w).abs() {
                    best = b;
                }
            }
            vec![best.0.clone()]
        } else {
            closest_of(&lower, &words)
        };
        let d = tables::dial("headings").unwrap();
        let mut message = format!("headings takes {}, not \"{v}\".", d.values);
        if let (Some(_), Some(m)) = (weight, readings.first()) {
            if let Some((_, n)) = weights.iter().find(|(k, _)| k == m) {
                message.push_str(&format!(" {m} sets weight {n}."));
            }
        }
        if readings.len() > 1 {
            message.push_str(&format!(" \"{v}\" is as near {}.", readings.join(" as ")));
        }
        let run: Vec<String> = if readings.is_empty() { vec![how("headings")] } else { readings.iter().map(|x| set_line_in(slug, sc, "headings", x)).collect() };
        return Err(refuse("ERR_THEME_BAD_VALUE", &message, Extra { run: crate::commands::experimental::theme::context::lines(run), did_you_mean: readings, ..Default::default() }));
    }
    if (thing == "corners" || thing == "spacing" || thing == "text-size") && (v == "more" || v == "less") {
        return not_cloned(&format!("experimental theme editor: a step of {thing}, from the base theme's value"));
    }
    if thing == "corners" {
        let lower = v.to_lowercase();
        let debris = super::gate::without_copy_debris(&v);
        if debris != v && !debris.is_empty() {
            return Err(refuse("ERR_THEME_BAD_VALUE", &format!("\"{v}\" holds copy debris (a ;, a comment or !important); corners takes the value alone."), Extra::run([set_line_in(slug, sc, "corners", &debris)])));
        }
        if let Some(plain) = corners_plain(&v) {
            s.insert("value".into(), Value::String(plain));
            if lower.ends_with("rem") {
                s.insert("note".into(), Value::String(format!("corners {} is saved as {}", jsr::trim(&v), s["value"].as_str().unwrap())));
            }
            return Ok(s);
        }
        if word_list("noRounding").contains(&lower) {
            s.insert("value".into(), Value::String("square".into()));
            return Ok(s);
        }
        let calc_px = jsr::exec(r"^calc\(\s*(\d*\.?\d+)px\s*([*/+-])\s*(\d*\.?\d+)(px)?\s*\)$", "", &lower).map(|c| {
            let a = super::catalog::js_number(c[1].as_deref().unwrap());
            let b = super::catalog::js_number(c[3].as_deref().unwrap());
            match c[2].as_deref().unwrap() {
                "*" => a * b,
                "/" => a / b,
                "+" => a + b,
                _ => a - b,
            }
        });
        let bare_number = jsr::test(r"^[+-]?\d*\.?\d+$", "", &lower);
        let len = match calc_px {
            Some(c) if c.is_finite() => Some(c),
            _ if bare_number => None,
            _ => length_px(&super::gate::comma_numbers(&lower, false)),
        };
        let pct = jsr::group(r"^(\d+(?:\.\d+)?)%$", "", &lower, 1);
        let tw = jsr::group(r"^rounded-\[(.+)\]$", "", &lower, 1);
        let rungs = corner_rungs();
        let rung = rungs.iter().find(|n| lower == format!("{n}ed") || lower == format!("{n}d")).cloned();
        let tailwind = |w: &str| tables::data()["tailwindRadius"].get(w).and_then(|x| x.as_str()).map(String::from);
        let tailwind_too = rung.as_ref().and_then(|r| tailwind(&lower).filter(|t| t != r));
        let opposite = rung.clone().or_else(|| tailwind(&lower)).or_else(|| {
            if let Some(px) = tw.as_deref().and_then(length_px) {
                Some(format!("{}px", crate::json::js_number_to_string((px * 100.0).round() / 100.0)))
            } else if super::names::negates(&lower) && lower.contains("round") {
                Some("square".into())
            } else {
                None
            }
        });
        let meant = opposite.or_else(|| match len {
            Some(l) => Some(if l <= 0.0 { "square".into() } else { format!("{}px", crate::json::js_number_to_string((l * 100.0).round() / 100.0)) }),
            None => match &pct {
                Some(p) => (super::catalog::js_number(p) >= 50.0).then(|| "pill".to_string()),
                None if bare_number => None,
                None => nearest(&lower, &rungs, 3).into_iter().next(),
            },
        });
        let d = tables::dial("corners").unwrap();
        let message = format!(
            "corners takes {}, not \"{v}\"{}{}.",
            d.values,
            if bare_number { " (a number needs its unit: px or rem)" } else { "" },
            match (&tailwind_too, &rung) {
                (Some(t), Some(r)) => format!(" (\"{v}\" reads as {r}; Tailwind's {lower} class is {t})"),
                _ => String::new(),
            }
        );
        let run: Vec<String> = if bare_number && super::catalog::js_number(&lower) >= 1.0 {
            vec![set_line_in(slug, sc, "corners", &format!("{}px", crate::json::js_number_to_string(super::catalog::js_number(&lower)))), how("corners")]
        } else {
            let mut r = vec![match &meant {
                Some(m) => set_line_in(slug, sc, "corners", m),
                None => how("corners"),
            }];
            if let Some(t) = &tailwind_too {
                r.push(set_line_in(slug, sc, "corners", t));
            }
            r
        };
        return Err(refuse("ERR_THEME_BAD_VALUE", &message, Extra { run: crate::commands::experimental::theme::context::lines(run), did_you_mean: meant.into_iter().collect(), ..Default::default() }));
    }
    if thing == "spacing" {
        let rungs = scale("spacing");
        let names: Vec<String> = rungs.iter().map(|(n, _)| n.clone()).collect();
        let factor = jsr::exec(r"^x?(\d*\.?\d+)(%)?$", "i", &super::gate::comma_numbers(&v, false));
        let near_factor = factor.map(|f| {
            let want = super::catalog::js_number(f[1].as_deref().unwrap()) / if f[2].is_some() { 100.0 } else { 1.0 };
            let mut best = &rungs[0];
            for b in &rungs[1..] {
                if (b.1 - want).abs() < (best.1 - want).abs() {
                    best = b;
                }
            }
            best.clone()
        });
        let d = tables::dial("spacing").unwrap();
        if names.contains(&v) {
            return Ok(s);
        }
        if let Some((n, k)) = near_factor {
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &format!("spacing takes {}, not \"{v}\"; the rung nearest that scale is {n} (x{}).", d.values, crate::json::js_number_to_string(k)),
                Extra { run: crate::commands::experimental::theme::context::lines(vec![set_line_in(slug, sc, "spacing", &n)]), did_you_mean: vec![n], ..Default::default() },
            ));
        }
        if word_list("noSpace").contains(&v.to_lowercase()) {
            let first = names[0].clone();
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &format!("spacing scales the theme's space and never removes it; the tightest it goes is {first}. For no space on one part, set padding or gap 0 on it."),
                Extra { run: crate::commands::experimental::theme::context::lines(vec![set_line_in(slug, sc, "spacing", &first)]), did_you_mean: vec![first], ..Default::default() },
            ));
        }
        let near = nearest(&v, &names, 3);
        let run = match near.first() {
            Some(n) => set_line_in(slug, sc, "spacing", n),
            None => how("spacing"),
        };
        return Err(refuse("ERR_THEME_BAD_VALUE", &format!("spacing takes {}, not \"{v}\".", d.values), Extra { run: crate::commands::experimental::theme::context::lines(vec![run]), did_you_mean: near, ..Default::default() }));
    }
    if thing == "text-size" {
        let rungs = scale("textSize");
        let names: Vec<String> = rungs.iter().map(|(n, _)| n.clone()).collect();
        let t = jsr::trim(&v).to_string();
        let in_range = |x: &str| jsr::test(r"^\d+(\.\d+)?$", "", x) && (10.0..=32.0).contains(&super::catalog::js_number(x));
        if jsr::test(r"^\d+\.\d+$", "", &t) && in_range(&t) && super::catalog::js_number(&v).round() != super::catalog::js_number(&v) {
            let whole = crate::json::js_number_to_string(super::catalog::js_number(&v).round());
            s.insert("note".into(), Value::String(format!("text-size {t} is saved as {whole}: the type scale is built in whole pixels")));
            s.insert("value".into(), Value::String(whole));
            return Ok(s);
        }
        if !names.contains(&v) && !in_range(&t) {
            let d = tables::dial("text-size").unwrap();
            let message = format!("text-size takes {} (a number is the body size in pixels, 10 to 32), not \"{}\".", d.values, jsr::trim(value));
            let lower = t.to_lowercase();
            let keyword = tables::data()["cssSizeKeywords"].get(&lower).and_then(|k| k.as_f64());
            let extra = if let Some(k) = keyword.filter(|k| (10.0..=32.0).contains(k)) {
                Extra::run([format!("{P} set {slug} text-size {}", crate::json::js_number_to_string(k))])
            } else {
                let near: Vec<String> = match names.iter().find(|n| **n == lower) {
                    Some(e) => vec![e.clone()],
                    None => closest_of(&lower, &names),
                };
                if !near.is_empty() {
                    Extra { run: crate::commands::experimental::theme::context::lines(near.iter().map(|x| format!("{P} set {slug} text-size {x}")).collect()), did_you_mean: near, ..Default::default() }
                } else {
                    let plain = jsr::replace(r"\.$", "", &typed_plain(&v), "");
                    let size = if in_range(&plain) { Some(crate::json::js_number_to_string(super::catalog::js_number(&plain))) } else { text_size_px(value).map(crate::json::js_number_to_string) };
                    Extra::run([match size {
                        Some(x) => format!("{P} set {slug} text-size {x}"),
                        None => how("text-size"),
                    }])
                }
            };
            return Err(refuse("ERR_THEME_BAD_VALUE", &message, extra));
        }
        if !names.contains(&v) {
            s.insert("value".into(), Value::String(crate::json::js_number_to_string(super::catalog::js_number(&t))));
        }
        return Ok(s);
    }
    if tables::palette_dials().iter().any(|d| d == thing) {
        if v == "more" || v == "less" {
            return Err(refuse("ERR_THEME_BAD_VALUE", &format!("{thing} takes a color, not a step."), Extra::run([format!("{P} set {slug} {thing} {}", quote_command_argument("#7c3aed"))])));
        }
        if let Some(problem) = color_problem(&v) {
            let cleaned = typed_plain(&v);
            let cleaned = jsr::replace(r"^var\(\s*--[a-z0-9-]+\s*,\s*(.+)\)$", "i", &cleaned, "$1");
            let cleaned = jsr::replace(r#"^(["'])(.*)\1$"#, "", &cleaned, "$2");
            let cleaned = jsr::replace(r"\s*!important\s*$", "i", &cleaned, "");
            let cleaned = jsr::replace(r";+\s*$", "", &cleaned, "");
            let cleaned = jsr::trim(&cleaned).to_string();
            let cleaned = jsr::replace(r"^0x([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$", "i", &cleaned, "#$1");
            let cleaned = jsr::replace(r"^([0-9a-f]{3}|[0-9a-f]{6})$", "i", &cleaned, "#$1");
            let names: Vec<String> = super::css_color::NAMED.iter().map(|(n, _)| n.to_string()).collect();
            let is_name = |w: &str| names.iter().any(|n| n == w);
            let words: Vec<String> = jsr::split(r"[\s,-]+", "", &v.to_lowercase()).into_iter().filter(|w| !w.is_empty()).collect();
            let joined = words.concat();
            let scaled = words.iter().any(|w| w.chars().any(|c| c.is_ascii_digit())) || jsr::trim(&v).starts_with('{');
            let named: Vec<String> = if super::names::negates(&v) || scaled {
                vec![]
            } else if words.len() > 1 && is_name(&joined) {
                vec![joined]
            } else {
                jsr::split(r"[\s,-]+", "", &v.to_lowercase())
                    .into_iter()
                    .flat_map(|w| {
                        if is_name(&w) {
                            vec![w]
                        } else {
                            names.iter().filter(|n| n.len() >= 3 && w.starts_with(n.as_str()) && is_name(&w[n.len()..])).take(1).cloned().collect()
                        }
                    })
                    .collect()
            };
            let near: Vec<String> = if problem.kind == "unknown" {
                if jsr::test("^#?[0-9a-f]{4,8}$", "i", jsr::trim(&v)) {
                    vec![]
                } else if !named.is_empty() {
                    named[..1].to_vec()
                } else if scaled {
                    vec![]
                } else {
                    nearest(&v.to_lowercase(), &names, 3)
                }
            } else {
                vec![]
            };
            let light_half = jsr::group(r"^light-dark\(\s*([^,]+?)\s*,", "i", &cleaned, 1);
            let better: Option<String> = problem.opaque.clone().or_else(|| {
                if cleaned != v && color_problem(&cleaned).is_none() {
                    Some(cleaned.clone())
                } else if light_half.as_ref().map(|h| color_problem(h).is_none()).unwrap_or(false) {
                    light_half.clone()
                } else {
                    near.first().cloned()
                }
            });
            let tail = if problem.kind == "unknown" || problem.kind == "malformed" { " Give a hex, a color name, or an rgb(), hsl(), hwb(), lab(), lch(), oklab(), oklch() or color() color." } else { "" };
            let half = match (&better, &light_half) {
                (Some(b), Some(h)) if b == h => format!(" {thing} takes one color and makes both modes from it; the light one ({b}) is offered. For a dark value of your own, set --color-accent --mode dark after."),
                _ => String::new(),
            };
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &format!("\"{v}\" {}.{tail}{half}", problem.message),
                Extra {
                    run: crate::commands::experimental::theme::context::lines(vec![format!("{P} set {slug} {thing} {}", quote_command_argument(better.as_deref().unwrap_or("#7c3aed")))]),
                    did_you_mean: match &better { Some(b) => vec![b.clone()], None => near },
                    ..Default::default()
                },
            ));
        }
        return Ok(s);
    }
    not_cloned(&format!("experimental theme editor: the checks of the {thing} dial"))
}

/// `setLine(slug, thing, value, {})`.
fn set_line_in(slug: &str, sc: &super::edit::Scope, thing: &str, value: &str) -> String {
    super::edit::set_line(slug, thing, value, sc, false)
}

fn set_line(slug: &str, thing: &str, value: &str) -> String {
    super::edit::set_line(slug, thing, value, &Default::default(), false)
}

/// The rungs of corners (`CORNERS`), by name.
fn corner_rungs() -> Vec<String> {
    tables::data()["corners"].as_array().unwrap().iter().map(|c| c[0].as_str().unwrap().to_string()).collect()
}

/// `seedOf(value)`: the opaque color a color dial value grows from.
pub fn seed_of(value: &str) -> Option<String> {
    let rgb = super::css_color::parse_color(value)?;
    (super::css_color::alpha_of(value) >= 1.0).then(|| super::css_color::hex(&rgb))
}

/// `isGray(seed)`: below this OKLCH chroma a seed reads as gray.
pub fn is_gray(seed: &str) -> bool {
    crate::commands::theme_build::palette::color::hex_to_oklch(seed).c < 0.02
}

/// `vibrancyMoves(dial, seed, from, to)`: whether the ramp the generator
/// grows from a seed comes out different at two vibrancies.
fn vibrancy_moves(dial: &str, seed: &str, from: f64, to: f64) -> bool {
    if from == to {
        return false;
    }
    let neutral = dial == "neutral" || is_gray(seed);
    let ramp = |vibrancy: f64| -> Option<String> {
        let mut input = Map::new();
        input.insert("vibrancy".into(), Value::from(vibrancy));
        if neutral {
            input.insert("neutralProfile".into(), Value::String("custom".into()));
        }
        let mut fam = Map::new();
        fam.insert("id".into(), Value::String("seed".into()));
        fam.insert("seed".into(), Value::String(seed.into()));
        fam.insert("kind".into(), Value::String(if neutral { "neutral" } else { "chromatic" }.into()));
        input.insert("families".into(), Value::Array(vec![Value::Object(fam)]));
        let r = crate::commands::theme_build::palette::generator::generate_palette_set(&Value::Object(input)).ok()?;
        let f = r.families.into_iter().next()?;
        Some(format!("{}|{:?}|{:?}", f.name, f.light.map(|x| x.colors), f.dark.map(|x| x.colors)))
    };
    ramp(from) != ramp(to)
}

/// A word table of the tables, each word with its value (`HEADING_WEIGHTS`).
fn rung_map(key: &str) -> Vec<(String, String)> {
    tables::data()[key].as_object().unwrap().iter().map(|(k, v)| (k.clone(), super::jsv::string(Some(v)))).collect()
}

/// A word list of the tables.
fn word_list(key: &str) -> Vec<String> {
    tables::data()[key].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// A scale of the tables (`SPACING`, `TEXT_SIZE`): each rung and its number.
fn scale(key: &str) -> Vec<(String, f64)> {
    tables::data()[key].as_array().unwrap().iter().map(|r| (r[0].as_str().unwrap().to_string(), r[1].as_f64().unwrap())).collect()
}

/// `cornersPlain(v)`, for the settings loader.
pub fn corners_plain_pub(v: &str) -> Option<String> {
    corners_plain(v)
}

/// `cornersPlain(v)`: a rung, or a size in px.
fn corners_plain(v: &str) -> Option<String> {
    let lower = jsr::trim(v).to_lowercase();
    if corner_rungs().contains(&lower) {
        return Some(lower);
    }
    let px = if jsr::test(r"\d(px|rem)$", "", &lower) { length_px(&lower) } else { None }?;
    if px < 0.0 {
        return None;
    }
    Some(if px >= 1000.0 { "pill".into() } else { format!("{}px", crate::json::js_number_to_string((px * 10000.0).round() / 10000.0)) })
}

/// `textSizePx(v)`: the body size in px a size means, or None.
fn text_size_px(v: &str) -> Option<f64> {
    let bare = jsr::replace(r#"^\s*(["'])(.*)\1\s*$"#, "", v, "$2");
    let bare = jsr::replace(r"\s*!\s*important\s*", "i", &bare, "");
    let bare = super::normal::without_debris(&jsr::replace(r"[;,]+\s*$", "", &bare, ""));
    let plain = typed_plain(&bare);
    let plain = jsr::replace(r"(\d)\.(?=[a-z%]*$)", "i", &plain, "$1");
    let plain = jsr::replace(r"(\d)\s+(?=[a-z%])", "gi", &plain, "$1");
    let plain = jsr::replace(r"\s*([*/+()-])\s*", "g", &plain, "$1");
    let plain = jsr::replace(r"^(\d+),(\d+)", "", &plain, "$1.$2");
    if let Some(c) = jsr::exec(r"^calc\((\d*\.?\d+)(px|rem|em)?([*/+-])(\d*\.?\d+)(px|rem|em)?\)$", "i", &plain) {
        let px = |n: &str, u: Option<&str>| super::catalog::js_number(n) * if u.map(|u| jsr::test("r?em", "i", u)).unwrap_or(false) { 16.0 } else { 1.0 };
        let (a, b) = (px(c[1].as_deref().unwrap(), c[2].as_deref()), px(c[4].as_deref().unwrap(), c[5].as_deref()));
        let r = match c[3].as_deref().unwrap() {
            "+" | "-" if c[2].is_some() && c[5].is_some() => Some(if c[3].as_deref() == Some("+") { a + b } else { a - b }),
            "+" | "-" => None,
            "*" if c[2].is_some() && c[5].is_some() => None,
            "*" => Some(a * b),
            _ if c[5].is_some() => None,
            _ => Some(a / b),
        };
        return r.filter(|r| r.is_finite() && *r >= 10.0 && *r <= 32.0).map(|r| (r * 100.0).round() / 100.0);
    }
    let m = jsr::exec(r"^\+?(\d*\.?\d+(?:e[+-]?\d+)?)(px|rem|em|pt|%)?$", "i", &plain)?;
    let n0 = super::catalog::js_number(m[1].as_deref().unwrap());
    if m[2].is_none() && n0 < 4.0 {
        return None;
    }
    let unit = m[2].clone().unwrap_or_default().to_lowercase();
    let n = n0 * if jsr::test("r?em", "", &unit) { 16.0 } else if unit == "%" { 16.0 / 100.0 } else if unit == "pt" { 4.0 / 3.0 } else { 1.0 };
    let px = (n * 100.0).round() / 100.0;
    Some(px.clamp(10.0, 32.0))
}

/// `typedPlain(v)`: full-width forms and comments taken off.
pub fn typed_plain(v: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let t: String = v.nfkc().collect();
    let t = jsr::replace(r"\/\*[\s\S]*?\*\/", "g", &t, " ");
    jsr::trim(&jsr::replace(r"\s+", "g", &t, " ")).to_string()
}

/// `ratioPreset(v)`: the type preset nearest a scale ratio.
fn ratio_preset(v: &str) -> Option<String> {
    if !jsr::test(r"^\d+(\.\d+)?$", "", v) {
        return None;
    }
    let r = super::catalog::js_number(v);
    if !(r > 1.0 && r <= 2.0) {
        return None;
    }
    let styles = tables::data()["typeStyles"].as_object()?;
    let mut best: Option<(&String, f64)> = None;
    for (name, st) in styles {
        let ratio = st["ratio"].as_f64()?;
        match best {
            Some((_, b)) if (ratio - r).abs() >= (b - r).abs() => {}
            _ => best = Some((name, ratio)),
        }
    }
    best.map(|(n, _)| n.clone())
}

/// `lengthPx(v)`.
pub fn length_px(v: &str) -> Option<f64> {
    let m = jsr::exec(r"^\s*([+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?)\s*(px|rem|em)?\s*$", "i", v)?;
    let n = super::catalog::js_number(m[1].as_deref()?);
    Some(if m[2].as_deref().unwrap_or("px").eq_ignore_ascii_case("px") { n } else { n * 16.0 })
}

/// `valueProblem(s)` for a dial set with one plain word.
fn value_problem(s: &Map<String, Value>) -> Option<String> {
    let thing = s["thing"].as_str().unwrap_or("");
    let value = s["value"].as_str().unwrap_or("");
    let d = tables::dial(thing)?;
    if thing == "headings" {
        let half = if s.get("axis").and_then(|a| a.as_str()) == Some("tracking") { rung_map("headingTracking") } else { rung_map("headingWeights") };
        if !half.iter().any(|(k, _)| k == value) {
            let axis = s.get("axis").and_then(|a| a.as_str()).unwrap_or("weight");
            return Some(format!("{thing} \"{value}\" is not a {axis} headings takes ({})", half.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>().join("|")));
        }
    }
    let palette = tables::palette_dials().iter().any(|p| p == thing);
    if palette && super::css_color::is_color_value(value) {
        if let Some(seed) = color_problem(value) {
            return Some(format!("{thing} \"{value}\" {}", seed.message));
        }
    }
    let words: Vec<&str> = d.values.split('|').filter(|w| !w.starts_with('<')).collect();
    let ok = if thing == "corners" {
        words.contains(&value) || jsr::test(r"^\d+(\.\d+)?px$", "", value)
    } else if thing == "text-size" {
        words.contains(&value) || (jsr::test(r"^\d+(\.\d+)?$", "", value) && (10.0..=32.0).contains(&super::catalog::js_number(value)))
    } else if thing == "vibrancy" {
        jsr::test(r"^\d{1,3}$", "", value) && super::catalog::js_number(value) <= 100.0
    } else if palette {
        super::css_color::is_color_value(value)
    } else if thing == "font" {
        !jsr::trim(value).is_empty()
    } else {
        words.contains(&value)
    };
    if !ok || value == "more" || value == "less" {
        return Some(format!("{thing} \"{value}\" is not a value {thing} takes ({})", d.values.replace("|more|less", "")));
    }
    None
}

/// `pastedDeclaration(v)`: a value pasted with its property name.
pub fn pasted_declaration(v: &str) -> Option<(String, String)> {
    let plain = typed_plain(v);
    let m = jsr::exec(r"^(--[a-z0-9-]+|[a-z][a-z-]*)\s*:\s*(?!//)(.*)$", "i", &plain)?;
    let prop = m[1].clone().unwrap_or_default();
    if jsr::test("^(https?|data|file|blob)$", "i", &prop) {
        return None;
    }
    let value = jsr::replace(r";+\s*$", "", &m[2].clone().unwrap_or_default(), "");
    let value = jsr::replace(r"\s*!\s*important\s*$", "i", &value, "");
    let value = jsr::trim(&jsr::replace(r";+\s*$", "", &value, "")).to_string();
    Some((prop.to_lowercase(), value))
}

/// `pastedFont(v)`: the family list a font pasted with its property names.
pub fn pasted_font(v: &str) -> Option<String> {
    let (prop, rest) = pasted_declaration(v)?;
    if !jsr::test("^font(-family)?$", "", &prop) {
        return None;
    }
    if rest.is_empty() {
        return Some(String::new());
    }
    if prop == "font-family" {
        return Some(rest);
    }
    super::css::font_shorthand_parts(&rest).and_then(|p| p.get("font-family").cloned())
}

/// `textSizePx(v)` for the font readers.
pub fn text_size_px_of(v: &str) -> Option<f64> {
    text_size_px(v)
}

/// The font dial's own checks in `checkOne` (no part, state or condition):
/// a shorthand or keyword refused, a step refused, the preset meant, and
/// the family list's own refusals.
fn check_font(slug: &str, v: &str, step: bool, s: &mut Map<String, Value>) -> R<()> {
    check_font_on(slug, v, step, s, None)
}

/// `check_font` for the font dial on a role (`--on body|heading|code`).
pub fn check_font_on(slug: &str, v: &str, step: bool, s: &mut Map<String, Value>, on: Option<&str>) -> R<()> {
    let on_flag = on.map(|o| format!(" --on {o}")).unwrap_or_default();
    let parts = if step || jsr::test(r"\b(var|env)\(", "i", v) { None } else { super::css::font_shorthand_parts(v) };
    if let Some(fp) = parts.filter(|fp| fp.contains_key("repeat") || fp.contains_key("system") || fp.keys().any(|k| k != "font-family")) {
        let fam = fp.get("font-family").cloned();
        let mut runs = vec![format!("{P} set {slug} font {}{on_flag}", quote_command_argument(fam.as_deref().unwrap_or("inter")))];
        if let Some(size) = fp.get("font-size").filter(|_| on.map(|o| o == "body").unwrap_or(true)) {
            runs.push(format!("{P} set {slug} --font-size-base {}", quote_command_argument(size)));
        }
        if let Some(w) = fp.get("font-weight").filter(|_| on.map(|o| o == "heading").unwrap_or(true)) {
            let num = if w == "bold" { Some(700.0) } else if w == "normal" { Some(400.0) } else { Some(super::catalog::js_number(w)).filter(|n| *n != 0.0 && !n.is_nan()) };
            if let Some(num) = num {
                let rungs = rung_map("headingWeights");
                if let Some(mut best) = rungs.first().cloned() {
                    for r in rungs.iter().skip(1) {
                        if (super::catalog::js_number(&r.1) - num).abs() < (super::catalog::js_number(&best.1) - num).abs() {
                            best = r.clone();
                        }
                    }
                    runs.push(format!("{P} set {slug} headings {}", best.0));
                }
            }
        }
        let others: Vec<String> = fp.keys().filter(|k| !["font-family", "repeat", "system"].contains(&k.as_str())).cloned().collect();
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!(
                "font{on_flag} takes a family or a preset, and \"{v}\" {}: {} {}, and the text would fall back.",
                if fam.is_some() { "is a whole CSS font value" } else { "is no family" },
                if others.is_empty() { "a keyword".to_string() } else { others.join(", ") },
                if fam.is_some() { "would be read as part of the family name" } else { "would be read as a family name" }
            ),
            Extra::run(runs),
        ));
    }
    if step {
        let values = tables::dial("font").map(|d| d.values.clone()).unwrap_or_default();
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            "font takes a preset or a family name, not a step.",
            Extra { fix: Some(format!("the values are {values}")), run: crate::commands::experimental::theme::context::lines(vec![format!("{P} set {slug} font inter"), how("font")]), ..Default::default() },
        ));
    }
    let mut value = jsr::trim(v).to_string();
    if jsr::test(r"[a-z-]+\(", "i", &value) {
        return not_cloned("experimental theme editor: a function given to the font dial");
    }
    let from_package = jsr::exec(r"^@fontsource(?:-variable)?/([a-z0-9-]+)$", "i", &value).and_then(|m| m[1].clone());
    if let Some(p) = &from_package {
        if super::font::open_font(&p.to_lowercase()).is_some() {
            value = p.to_lowercase();
        }
    }
    let probe = from_package.clone().unwrap_or_else(|| value.clone()).to_lowercase();
    let open_keys: Vec<String> = super::compile::js::table("openFonts").as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    if let Some(k) = open_keys.iter().find(|k| super::font::open_font(k).map(|f| f.2.split('/').nth(1) == Some(probe.as_str())).unwrap_or(false)) {
        value = k.clone();
    }
    let key = jsr::replace(r"[\s_-]+", "g", &value.to_lowercase(), "");
    if let Some(preset) = super::font::presets().into_iter().find(|k| jsr::replace(r"[\s_-]+", "g", &k.to_lowercase(), "") == key) {
        value = preset;
    }
    let family = |f: &str| jsr::test(r#"^"[^"]+"$"#, "", f) || jsr::test(r"^'[^']+'$", "", f) || jsr::test(r#"^[^"',\s][^"]*$"#, "", f);
    let wide: Vec<String> = tables::data()["cssWideKeywords"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    if let Some(keyword) = value.split(',').map(|f| jsr::replace(r#"^["']|["']$"#, "g", jsr::trim(f), "").to_lowercase()).find(|f| wide.contains(f)) {
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("\"{keyword}\" is a CSS keyword, not a font: inside a font list it makes the browser drop the whole font. Give a preset or a family name; to go back to the base theme's font, undo the font setting."),
            Extra::run([format!("{P} set {slug} font system{on_flag}"), format!("{P} undo {slug} font{on_flag}")]),
        ));
    }
    if let Some(file) = super::font::font_file_reason(&value) {
        return Err(refuse("ERR_THEME_BAD_VALUE", &file, Extra::run([format!("{P} set {slug} font inter{on_flag}")])));
    }
    if value.split(',').any(|f| jsr::len16(jsr::trim(f)) > 100) {
        return Err(refuse("ERR_THEME_BAD_VALUE", "A font family name is at most 100 characters.", Extra::run([format!("{P} set {slug} font inter")])));
    }
    let unescaped = super::css_color::without_css_escapes(&value);
    if value.is_empty() || jsr::test(r"[;{}<>\\\n]", "", &unescaped) || !value.split(',').all(|f| family(jsr::trim(f))) {
        let values = tables::dial("font").map(|d| d.values.clone()).unwrap_or_default();
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("\"{v}\" is not a font: give a preset ({values}) or a family list such as \"Inter, sans-serif\"."),
            Extra::run([format!("{P} set {slug} font inter")]),
        ));
    }
    s.insert("value".into(), Value::String(value));
    Ok(())
}

/// The note a font setting keeps when a family kept as typed is near a
/// font a system ships, or ends in a weight or style word.
fn font_note(slug: &str, value: &str, project: &super::cache::ThemeProject) -> Option<String> {
    let mut near = vec![];
    super::font::font_list_problem(value, project, true, &mut near);
    if near.is_empty() {
        return None;
    }
    Some(
        near.iter()
            .map(|n| {
                format!(
                    "\"{}\" is kept as typed: the editor does not know that family, and {}; if {} meant: {P} set {slug} font {}{}",
                    n.name,
                    match &n.words {
                        Some(w) => format!("its last words ({w}) name a {}", if n.rung.is_some() { "weight" } else { "style" }),
                        None => "a font a system ships is spelled near it".to_string(),
                    },
                    match &n.words {
                        Some(w) => format!("{w} was"),
                        None => "that was".to_string(),
                    },
                    quote_command_argument(&value.replacen(&n.name, &n.near, 1)),
                    n.rung.as_ref().map(|r| format!(" and {P} set {slug} headings {r}")).unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("; "),
    )
}

/// `fontListProblem(value, ctx, true)` on the font dial: a weight or a size
/// in the list, alone or after a family, refused with the lines it means.
pub fn font_list_refusal(slug: &str, v: &str, project: &super::cache::ThemeProject) -> R<()> {
    if let Some(lp) = super::font::font_list_problem(v, &project, true, &mut vec![]) {
        let mut run: Vec<String> = vec![];
        if !lp.families.is_empty() {
            run.push(format!("{P} set {slug} font {}", quote_command_argument(&lp.families)));
        }
        if let Some(t) = &lp.as_typed {
            run.push(format!("{P} set {slug} font {}", quote_command_argument(t)));
        }
        if let Some(r) = &lp.rung {
            run.push(format!("{P} set {slug} headings {r}"));
        }
        if let Some(px) = lp.text_size {
            run.push(format!("{P} set {slug} text-size {}", crate::json::js_number_to_string(px)));
        }
        if lp.families.is_empty() {
            run.push(format!("{P} how {}", quote_command_argument("font")));
        }
        let extra = if lp.size {
            "; a size is set with text-size or a --font-size-* token"
        } else if lp.rung.is_some() {
            "; a weight is set with headings, font-weight or a --font-weight-* token"
        } else if lp.style.is_some() {
            "; a style is set with font-style on a part"
        } else {
            ""
        };
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("\"{}\" {}. font takes the families{}{extra}.", jsr::trim(v), lp.why, if lp.families.is_empty() { String::new() } else { format!(" ({})", lp.families) }),
            Extra::run(run),
        ));
    }    Ok(())
}

/// The headings dial's words that are a weight (`bolder`) or a weight and
/// a tracking (`bold tight`): one line each.
pub fn headings_words_refusal(slug: &str, v: &str) -> R<()> {
    let weights = rung_map("headingWeights");
    let tracking = rung_map("headingTracking");
    let known = |w: &str| weights.iter().any(|(k, _)| k == w) || tracking.iter().any(|(k, _)| k == w);
    let more_word = |w: &str| -> Option<&'static str> {
        match w {
            "lighter" | "thinner" => Some("light"),
            "bolder" => Some("bold"),
            "heavier" => Some("heavy"),
            "wider" | "looser" => Some("wide"),
            _ => None,
        }
    };
    let lower = jsr::trim(v).to_lowercase();
    // Two words (`bold tight`, `bold, tight`) are a weight and a
    // tracking, one line each; in a pair, a word one typo from exactly
    // one headings word is that word.
    let all_words: Vec<String> = weights.iter().chain(tracking.iter()).map(|(k, _)| k.clone()).collect();
    let typed: Vec<String> = jsr::split(r"[\s,]+", "", &lower).into_iter().filter(|w| !w.is_empty() && w != "and" && w != "&").map(|w| more_word(&w).map(String::from).unwrap_or(w)).collect();
    let words: Vec<String> = if typed.len() > 1 {
        typed
            .iter()
            .map(|w| {
                if known(w) {
                    return w.clone();
                }
                let hits: Vec<&String> = all_words.iter().filter(|x| crate::commands::experimental::theme::normal::typo_near(w, x)).collect();
                if hits.len() == 1 { hits[0].clone() } else { w.clone() }
            })
            .collect()
    } else {
        typed.clone()
    };
    if (words.len() > 1 || more_word(&lower).is_some()) && !words.is_empty() && words.iter().all(|w| known(w)) {
        let message = if words.len() > 1 { format!("\"{v}\" is {} headings values; headings takes one at a time (a weight and a tracking are two settings).", words.len()) } else { format!("\"{v}\" is the weight {}.", words[0]) };
        let run: Vec<crate::commands::experimental::theme::context::Run> = words
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let name = format!("{P} set {slug} headings {w}");
                if i == 0 { crate::commands::experimental::theme::context::Run::Line(name) } else { crate::commands::experimental::theme::context::Run::Sugg(crate::cli::command::Suggestion { name, reason: Some("then this: headings takes one value at a time".into()) }) }
            })
            .collect();
        return Err(refuse("ERR_THEME_BAD_VALUE", &message, Extra { run, ..Default::default() }));
    }
    Ok(())
}

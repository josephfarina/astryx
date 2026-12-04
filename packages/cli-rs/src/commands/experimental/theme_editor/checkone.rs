//! `checkTyped`, `checkSettingAsTyped` and `checkOne` (`_check.mjs`) for a
//! setting that is not a whole-theme dial: the value read as typed, the
//! scope flags, then the token branch here, the part checks and the
//! property branch in `check_part`. A value labeled with a word
//! (`dark: red`) and a dial with a scope are not cloned yet.

use super::check::Flags;
use super::check_part;
use super::compile::js::Obj;
use super::context::Ctx;
use super::err::{not_cloned, refuse, Fail, R};
use super::jsr;
use super::names::nearest;
use super::tables::{self, P};
use super::types::ThemeData;
use super::typed_value as tv;
use crate::commands::experimental::theme::context::Extra;
use crate::discovery::package_manager::quote_command_argument as q;
use crate::json::{Map, Value};

fn how() -> String {
    format!("{P} how")
}

/// `setLine(slug, thing, value, s, unset)`.
pub fn set_line(slug: &str, thing: &str, value: &str, s: &Scope, unset: bool) -> String {
    let mut out = format!("{P} {} {slug} {}", if unset { "undo" } else { "set" }, q(thing));
    if !value.is_empty() {
        out.push_str(&format!(" {}", q(value)));
    }
    for (k, x) in [("on", &s.on), ("when", &s.when), ("state", &s.state), ("mode", &s.mode)] {
        if let Some(x) = x.as_ref().filter(|x| !x.is_empty()) {
            out.push_str(&format!(" --{k} {x}"));
        }
    }
    if s.only {
        out.push_str(" --only");
    }
    out
}

/// A setting's scope, as `setLine` reads one.
#[derive(Debug, Clone, Default)]
pub struct Scope {
    pub on: Option<String>,
    pub when: Option<String>,
    pub state: Option<String>,
    pub mode: Option<String>,
    pub only: bool,
}

impl Scope {
    pub fn of_flags(f: &Flags) -> Scope {
        Scope { on: f.on.clone(), when: f.when.clone(), state: f.state.clone(), mode: f.mode.clone(), only: f.only }
    }
    pub fn of_setting(s: &Obj) -> Scope {
        let g = |k: &str| s.get(k).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(String::from);
        Scope { on: g("on"), when: g("when"), state: g("state"), mode: g("mode"), only: super::compile::js::truthy(s, "only") }
    }
    pub fn without_mode(mut self) -> Scope {
        self.mode = None;
        self
    }
}

/// `oneModeOfTheme(data)`.
pub fn one_mode_of_theme(data: &ThemeData) -> Option<&'static str> {
    match data.mode.as_str() {
        "light-only" => Some("light"),
        "dark-only" => Some("dark"),
        _ => None,
    }
}

/// `normalValue(thing, value)`.
pub fn normal_value(thing: &str, value: &str) -> String {
    let one = jsr::replace(r"\s*[\r\n]+\s*", "g", value, " ");
    let t = if thing == "font" || thing.starts_with("--font-family") { super::compile::fonts::family_spaces(&one) } else { jsr::replace(r"\t+", "g", &one, " ") };
    jsr::trim(&t).to_string()
}

/// `checkTyped(ctx, slug, data, thing, value, flags, unset)` for a setting
/// that is not a whole-theme dial.
pub fn check_typed(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, value: Option<&str>, flags: &Flags, unset: bool) -> R<Map<String, Value>> {
    let mut value: Option<String> = value.map(String::from);
    let dial = tables::dial(thing).is_some();
    if dial {
        return not_cloned("experimental theme editor: the checks of a dial with a scope");
    }
    if let (false, Some(v)) = (unset, value.clone()) {
        let v = super::check::dial_word_of(thing, &v).unwrap_or(v);
        if let Some(near) = jsr::exec(r"^\s*light-dark\(\s*([^,;/()]+?)\s*(?:\s\/\s|\/|;)\s*([^,;/()]+?)\s*\)\s*$", "i", &v) {
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &format!("\"{v}\" separates its two colors with something other than a comma; light-dark() takes \"light-dark(light, dark)\"."),
                Extra::run([set_line(slug, thing, &format!("light-dark({}, {})", near[1].clone().unwrap_or_default(), near[2].clone().unwrap_or_default()), &Scope::of_flags(flags).without_mode(), false)]),
            ));
        }
        if super::gate::color_opacities_as_css(&v).is_some() {
            return not_cloned("experimental theme editor: a color typed with a Tailwind opacity");
        }
        if jsr::test(r"\b(?:NaN|undefined)\b", "", &v) {
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &format!("\"{}\" holds {}, which is no CSS value: Core refuses a theme that resolves to it.", jsr::trim(&v), if jsr::test(r"\bNaN\b", "", &v) { "NaN" } else { "undefined" }),
                Extra::run([format!("{} {thing}", how())]),
            ));
        }
        if thing == "font-family" || thing.starts_with("--font-family") {
            if let Some(lp) = super::font::font_list_problem(&v, &ctx.project, false, &mut vec![]) {
                let on = flags.on.as_ref().map(|o| format!(" --on {o}")).unwrap_or_default();
                let mut run: Vec<String> = vec![];
                if !lp.families.is_empty() {
                    run.push(format!("{P} set {slug} {thing} {}{on}", q(&lp.families)));
                }
                if let Some(t) = &lp.as_typed {
                    run.push(format!("{P} set {slug} {thing} {}{on}", q(t)));
                }
                if thing == "font-family" && flags.on.is_some() {
                    if let Some(st) = &lp.style {
                        run.push(format!("{P} set {slug} font-style {st}{on}"));
                    }
                }
                if lp.families.is_empty() {
                    run.push(format!("{} {}", how(), q(thing)));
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
                    &format!("\"{}\" {}. {thing} takes the families{}{extra}.", jsr::trim(&v), lp.why, if lp.families.is_empty() { String::new() } else { format!(" ({})", lp.families) }),
                    Extra::run(run),
                ));
            }
            if thing == "font-family" {
                return not_cloned("experimental theme editor: the checks of a part's font-family as typed");
            }
        }
        value = Some(v);
    }
    check_part::part_value_prelude(ctx, slug, data, thing, &mut value, flags, unset)?;
    if let (false, Some(v)) = (unset, value.clone()) {
        if super::compiler::is_color_token(thing) {
            if let Some((light, dark)) = super::gate::color_pair(&v) {
                if super::css_color::color_problem(&light).is_none() && super::css_color::color_problem(&dark).is_none() {
                    let on = flags.on.as_ref().map(|o| format!(" --on {o}")).unwrap_or_default();
                    if let Some(only) = one_mode_of_theme(data) {
                        let half = if only == "light" { &light } else { &dark };
                        return Err(refuse(
                            "ERR_THEME_BAD_VALUE",
                            &format!("\"{v}\" is a light and a dark color; this theme is {only} only, so it shows the {only} one."),
                            Extra::run([format!("{P} set {slug} {thing} {}{on}", q(half))]),
                        ));
                    }
                    return Err(refuse(
                        "ERR_THEME_BAD_VALUE",
                        &format!("\"{v}\" is a light and a dark color; {thing} takes them as light-dark(), or one --mode at a time."),
                        Extra::run([
                            format!("{P} set {slug} {thing} {}{on}", q(&format!("light-dark({light}, {dark})"))),
                            format!("{P} set {slug} {thing} {}{on} --mode light", q(&light)),
                            format!("{P} set {slug} {thing} {}{on} --mode dark", q(&dark)),
                        ]),
                    ));
                }
            }
        }
        // A value labeled with a word (`dark: red`, `hover: 4px`, another
        // setting's name): its readings are not cloned yet. Every label
        // form holds a colon or an equals sign.
        if !thing.contains("content") && jsr::test("[:=]", "", &v) {
            return not_cloned("experimental theme editor: a value labeled with a word");
        }
    }
    let s = check_one(ctx, slug, data, thing, value.as_deref(), flags, unset)?;
    if !unset {
        if let Some(why) = super::compile::saved::value_problem(&s) {
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &if why.ends_with("cannot be a CSS value") { format!("{why}: it has a ; {{ }} < > or a newline, a comment, !important, or an unclosed bracket or quote, so the browser would drop it.") } else { format!("{why}.") },
                Extra::run([format!("{} {}", how(), super::jsv::string(s.get("thing")))]),
            ));
        }
    }
    let mut s = s;
    if let (false, Some(v)) = (unset, value.as_deref()) {
        if !super::compile::js::truthy(&s, "note") {
            if let Some(t) = tv::fallback_var_typo(v, &super::parts::token_defaults(&ctx.project)) {
                s.insert("note".into(), Value::String(t));
            }
        }
        // A family kept as typed that is near a font a system ships.
        if !super::compile::js::truthy(&s, "note") && (thing == "font-family" || thing.starts_with("--font-family")) {
            let mut near = vec![];
            super::font::font_list_problem(v, &ctx.project, false, &mut near);
            if !near.is_empty() {
                let on = flags.on.as_ref().map(|o| format!(" --on {o}")).unwrap_or_default();
                let text = near
                    .iter()
                    .map(|n| {
                        format!(
                            "\"{}\" is kept as typed: the editor does not know that family, and {}; if {} meant: {P} set {slug} {thing} {}{on}",
                            n.name,
                            match &n.words {
                                Some(w) => format!("its last words ({w}) name a {}", if n.rung.is_some() { "weight" } else { "style" }),
                                None => "a font a system ships is spelled near it".to_string(),
                            },
                            match &n.words {
                                Some(w) => format!("{w} was"),
                                None => "that was".to_string(),
                            },
                            q(&v.replacen(&n.name, &n.near, 1))
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                s.insert("note".into(), Value::String(text));
            }
        }
    }
    Ok(s)
}

/// `checkOne(...)` for a setting that is not a whole-theme dial.
fn check_one(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, value: Option<&str>, flags: &Flags, unset: bool) -> R<Map<String, Value>> {
    let tokens = super::parts::token_defaults(&ctx.project);
    let verb = if unset { "undo" } else { "set" };
    if thing.is_empty() {
        return Err(refuse("ERR_MISSING_ARGUMENT", "Name the thing to change.", Extra::run([format!("{P} {verb} --help")])));
    }
    if thing.starts_with("--") && thing.contains('=') {
        let mut it = thing.split('=');
        let name = it.next().unwrap_or("").to_string();
        let rest: Vec<&str> = it.collect();
        let rest = rest.join("=");
        return Err(refuse(
            "ERR_MISSING_ARGUMENT",
            &format!("Give the token and its value as two words: {name} {rest}."),
            Extra::run([format!("{P} {verb} {slug} {name}{}", if unset { String::new() } else { format!(" {}", q(&rest)) })]),
        ));
    }
    if !unset && value.map(|v| jsr::trim(v).is_empty()).unwrap_or(true) {
        return Err(refuse("ERR_MISSING_ARGUMENT", &format!("Give a value for {thing}."), Extra::run([format!("{P} set --help")])));
    }
    for (k, f) in [("on", &flags.on), ("when", &flags.when), ("state", &flags.state), ("mode", &flags.mode)] {
        if f.as_deref() == Some("") {
            return Err(refuse("ERR_MISSING_ARGUMENT", &format!("--{k} was given no value."), Extra::run([format!("{P} {verb} --help")])));
        }
    }
    let v = normal_value(thing, value.unwrap_or(""));
    if !unset {
        if let Some(bad) = tv::unknown_var_ref(&v, &tokens, thing, None) {
            let mut run: Vec<String> = vec![];
            if let Some(fixed) = &bad.fixed {
                let mut line = format!("{P} set {slug} {} {}", q(thing), q(fixed));
                for (k, f) in [("on", &flags.on), ("state", &flags.state), ("when", &flags.when), ("mode", &flags.mode)] {
                    if let Some(f) = f.as_ref().filter(|f| !f.is_empty()) {
                        line.push_str(&format!(" --{k} {}", q(f)));
                    }
                }
                run.push(line);
            }
            run.push(if bad.close {
                format!("{} --list tokens {}", how(), jsr::replace("^--", "", &bad.near[0], "").split('-').next().unwrap_or(""))
            } else {
                format!("{} --list tokens", how())
            });
            return Err(refuse("ERR_THEME_UNKNOWN_TOKEN", &bad.message, Extra { did_you_mean: bad.near.clone(), ..Extra::run(run) }));
        }
        if let Some(m) = jsr::exec(r"<[a-z][\w -]*>", "i", &v) {
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &format!("\"{v}\" is a placeholder: put a real value in place of {}.", m[0].clone().unwrap_or_default()),
                Extra::run([format!("{} {}", how(), jsr::replace("^--", "", thing, ""))]),
            ));
        }
    }
    let mut s = Map::new();
    s.insert("thing".into(), Value::String(thing.into()));
    s.insert("value".into(), Value::String(v.clone()));
    s.insert("source".into(), Value::String("dial".into()));
    for (k, f) in [("on", &flags.on), ("when", &flags.when), ("state", &flags.state), ("mode", &flags.mode)] {
        if let Some(f) = f.as_ref() {
            if jsr::trim(f).is_empty() {
                let line = if k == "mode" { format!("{P} set {slug} {thing} {}", q(if v.is_empty() { "#1f2937" } else { &v })) } else { format!("{} --list parts", how()) };
                return Err(refuse("ERR_MISSING_ARGUMENT", &format!("--{k} is empty."), Extra::run([line])));
            }
        }
    }
    if let Some(on) = &flags.on {
        s.insert("on".into(), Value::String(jsr::trim(on).to_string()));
    }
    if let Some(when) = &flags.when {
        let mut parts = jsr::split(r"\s*\+\s*", "", jsr::trim(when));
        parts.sort();
        s.insert("when".into(), Value::String(parts.join("+")));
    }
    if let Some(state) = &flags.state {
        s.insert("state".into(), Value::String(super::load::state_spelling(state)));
    }
    if flags.only {
        s.insert("only".into(), Value::Bool(true));
    }
    if let Some(mode) = &flags.mode {
        let m = jsr::replace(":+$", "", &jsr::replace(r#"^(["'])(.*)\1$"#, "", jsr::trim(&super::normal::without_debris(&super::normal::normal_value_text(mode))), "$2"), "");
        let m = jsr::trim(&m).to_lowercase();
        if m != "light" && m != "dark" {
            return not_cloned("experimental theme editor: a --mode word other than light or dark");
        }
        s.insert("mode".into(), Value::String(m));
    }
    let sv = |s: &Map<String, Value>, k: &str| s.get(k).and_then(|x| x.as_str()).map(String::from);
    let scope_of = |s: &Map<String, Value>| Scope::of_setting(s);
    if let (Some(mode), false) = (sv(&s, "mode"), unset) {
        let lower = jsr::trim(&v).to_lowercase();
        if super::css_color::CSS_WIDE.contains(&lower.as_str()) {
            let message = if thing.starts_with("--") {
                format!("\"{}\" is a CSS keyword, which applies in both modes, so it takes no --mode; and a token never takes one. Give the {mode} color.", jsr::trim(&v))
            } else {
                format!("\"{}\" is a CSS keyword, which applies in both modes, so it takes no --mode. Give the {mode} color, or set {thing} {} for both modes.", jsr::trim(&v), jsr::trim(&v))
            };
            let run = if thing.starts_with("--") {
                format!("{} {thing}", how())
            } else {
                let sc = scope_of(&s);
                format!("{P} set {slug} {thing} {}{}{}{}", jsr::trim(&v), sc.on.map(|o| format!(" --on {o}")).unwrap_or_default(), sc.when.map(|o| format!(" --when {o}")).unwrap_or_default(), sc.state.map(|o| format!(" --state {o}")).unwrap_or_default())
            };
            return Err(refuse("ERR_THEME_NO_MODE", &message, Extra::run([run])));
        }
        if jsr::test(r"^\s*light-dark\(", "i", &v) || (jsr::test(r"gradient\(", "i", &v) && jsr::test(r"light-dark\(", "i", &v)) {
            let sc = scope_of(&s);
            return Err(refuse(
                "ERR_THEME_NO_MODE",
                &format!("\"{v}\" already gives both modes, so it takes no --mode; drop --mode, or give the {mode} color alone."),
                Extra::run([format!("{P} set {slug} {thing} {}{}{}{}", q(&v), sc.on.map(|o| format!(" --on {o}")).unwrap_or_default(), sc.when.map(|o| format!(" --when {o}")).unwrap_or_default(), sc.state.map(|o| format!(" --state {o}")).unwrap_or_default())]),
            ));
        }
    }
    if let Some(mode) = sv(&s, "mode") {
        let same = |k: &str, x: &Obj| x.get(k).and_then(|v| v.as_str()) == s.get(k).and_then(|v| v.as_str());
        let same_mode_entry = data.mode == format!("{mode}-only") && data.settings.iter().any(|x| x.str("thing") == Some(thing) && x.str("mode") == Some(mode.as_str()) && same("on", &x.fields) && same("when", &x.fields) && same("state", &x.fields));
        let other_mode_of_one_mode = one_mode_of_theme(data).map(|o| o != mode).unwrap_or(false);
        if data.mode != "both" && !same_mode_entry && !other_mode_of_one_mode {
            if !unset {
                let mut both = data.clone();
                both.mode = "both".into();
                match super::check::check_setting(ctx, slug, &both, thing, Some(&v), flags, false) {
                    Err(Fail::A(e)) if e.code == "ERR_THEME_NO_MODE" => return Err(Fail::A(e)),
                    Err(Fail::NotCloned(w)) => return Err(Fail::NotCloned(w)),
                    _ => {}
                }
            }
            s.shift_remove("mode");
            if !unset {
                s.insert("note".into(), Value::String(format!("{slug} is {}: --mode {mode} is its own mode, the same as no --mode", data.mode)));
            }
        }
    }
    if (s.contains_key("when") || s.contains_key("state")) && !s.contains_key("on") {
        return Err(refuse("ERR_MISSING_ARGUMENT", "--when and --state need --on <part>.", Extra::run([format!("{} --list parts", how())])));
    }
    if s.contains_key("only") && !s.contains_key("on") {
        return not_cloned("experimental theme editor: --only with no part");
    }
    if s.contains_key("on") {
        check_part::check_part_scope(ctx, slug, data, &mut s, flags, &v, unset)?;
    }
    if !unset && (thing == "corners" || thing == "spacing") {
        return not_cloned("experimental theme editor: a dial step word with a scope");
    }
    let step = v == "more" || v == "less";
    if thing.starts_with("--") {
        return super::check_token::token_branch(ctx, slug, data, thing, &v, s, step, unset);
    }
    check_part::check_property(ctx, slug, data, thing, &v, s, flags, unset)
}

/// `nearest(thing, Object.keys(TOKENS))` with the typed words that name a
/// part kept: a word of the name that is a part, a group or a part word is
/// no typo of another token's word.
pub fn near_tokens(ctx: &Ctx, thing: &str, tokens: &Map<String, Value>) -> Vec<String> {
    let names: Vec<String> = tokens.keys().cloned().collect();
    let groups = super::compile::parts::groups_of(ctx);
    let words = super::part_words::part_words();
    let known = |w: &str| ctx.project.target(w).is_some() || groups.contains_key(w) || words.contains_key(w);
    let typed: Vec<String> = jsr::replace("^-+", "", &thing.to_lowercase(), "").split('-').map(String::from).collect();
    nearest(thing, &names, 3)
        .into_iter()
        .filter(|n| {
            let near_words: Vec<String> = jsr::replace("^-+", "", n, "").split('-').map(String::from).collect();
            !typed.iter().enumerate().any(|(i, w)| Some(w) != near_words.get(i) && known(&jsr::replace("s$", "", w, "")))
        })
        .collect()
}

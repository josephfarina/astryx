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

    if let (false, Some(v)) = (unset, value.clone()) {
        let v = super::check::dial_word_of(thing, &v).unwrap_or(v);
        if let Some(near) = jsr::exec(r"^\s*light-dark\(\s*([^,;/()]+?)\s*(?:\s\/\s|\/|;)\s*([^,;/()]+?)\s*\)\s*$", "i", &v) {
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &format!("\"{v}\" separates its two colors with something other than a comma; light-dark() takes \"light-dark(light, dark)\"."),
                Extra::run([set_line(slug, thing, &format!("light-dark({}, {})", near[1].clone().unwrap_or_default(), near[2].clone().unwrap_or_default()), &Scope::of_flags(flags).without_mode(), false)]),
            ));
        }
        if let Some((as_css, clear, unread)) = super::gate::color_opacities_as_css(&v) {
            let names = |l: &[super::gate::Opacity]| l.iter().map(|x| format!("\"{}\"", x.typed)).collect::<Vec<_>>().join(", ");
            let message = if !unread.is_empty() {
                format!("{} {} with an opacity after the slash, as Tailwind writes it; CSS writes a color at an opacity as rgb(r g b / alpha), such as rgb(59 130 246 / 0.2). Give the color written out at that opacity.", names(&unread), if unread.len() > 1 { "are colors" } else { "is a color" })
            } else {
                format!(
                    "{} {} with an opacity after the slash, as Tailwind writes it; CSS writes {} as {}.",
                    names(&clear),
                    if clear.len() > 1 { "are colors" } else { "is a color" },
                    if clear.len() > 1 { "them" } else { "it" },
                    clear.iter().map(|x| x.color.clone().unwrap_or_default()).collect::<Vec<_>>().join(", ")
                )
            };
            let run = if !unread.is_empty() { format!("{} {thing}", how()) } else { set_line(slug, thing, &as_css, &Scope::of_flags(flags), false) };
            return Err(refuse("ERR_THEME_BAD_VALUE", &message, Extra::run([run])));
        }
        if jsr::test(r"\b(?:NaN|undefined)\b", "", &v) {
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &format!("\"{}\" holds {}, which is no CSS value: Core refuses a theme that resolves to it.", jsr::trim(&v), if jsr::test(r"\bNaN\b", "", &v) { "NaN" } else { "undefined" }),
                Extra::run([format!("{} {thing}", how())]),
            ));
        }
        if thing == "font" {
            super::check::font_list_refusal(slug, &v, &ctx.project)?;
            if let Some((fixed, why)) = tv::font_list_meant(&v) {
                return Err(refuse("ERR_THEME_BAD_VALUE", &format!("\"{v}\" names a family that exists nowhere: {why}."), Extra::run([set_line(slug, thing, &fixed, &Scope::of_flags(flags), false)])));
            }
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
                // A list with a comma missing before its generic family, or a
                // generic written with a space: the list meant.
                if let Some((fixed, why)) = tv::font_list_meant(&v) {
                    return Err(refuse("ERR_THEME_BAD_VALUE", &format!("\"{v}\" names a family that exists nowhere: {why}."), Extra::run([set_line(slug, thing, &fixed, &Scope::of_flags(flags), false)])));
                }
                // A font dial word that names no family: a part's
                // font-family takes the stack it stands for.
                let word = jsr::trim(&v).to_lowercase();
                if let (Some(stack), Some((family, _))) = (super::font::font_stack(&word), super::font::font_preset(&word)) {
                    if family.to_lowercase() != word && !super::font::is_system_family(&word) {
                        return Err(refuse(
                            "ERR_THEME_BAD_VALUE",
                            &format!("\"{}\" is a font dial word, not a family: no font is named that. font-family takes the families it stands for ({stack}).", jsr::trim(&v)),
                            Extra::run([set_line(slug, thing, &stack, &Scope::of_flags(flags), false)]),
                        ));
                    }
                }
            }
        }
        value = Some(v);
    }
    check_part::part_value_prelude(ctx, slug, data, thing, &mut value, flags, unset)?;
    if let (false, Some(v)) = (unset, value.clone()) {
        let palette = tables::palette_dials().iter().any(|d| *d == thing);
        if palette || super::compiler::is_color_token(thing) {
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
                    if palette {
                        let mut run = vec![format!("{P} set {slug} {thing} {}{on}", q(&light))];
                        if thing == "accent" {
                            run.push(format!("{P} set {slug} --color-accent {}{on}", q(&format!("light-dark({light}, {dark})"))));
                        }
                        return Err(refuse("ERR_THEME_BAD_VALUE", &format!("\"{v}\" is a light and a dark color; {thing} takes one color and makes both modes from it."), Extra::run(run)));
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
        // setting's name, the setting's own).
        match super::labels::label_checks(ctx, slug, data, thing, &v, flags)? {
            super::labels::Labeled::Recheck(rest) => return super::check::check_setting(ctx, slug, data, thing, Some(&rest), flags, unset),
            super::labels::Labeled::Value(nv) => value = Some(nv),
        }
        // A font's value pasted with its property name.
        if thing == "font" || (thing.starts_with("--") && ctx.c.type_of(thing) == "font") {
            let v = value.clone().unwrap_or_default();
            match super::check::pasted_font(&v) {
                Some(p) if p.is_empty() => {
                    let on = flags.on.as_ref().map(|o| format!(" --on {}", q(o))).unwrap_or_default();
                    return Err(refuse(
                        "ERR_MISSING_ARGUMENT",
                        &format!("\"{}\" names a font property but gives no font. Give the family after the colon, or alone.", jsr::trim(&v)),
                        Extra::run([format!("{P} set {slug} {thing} {}{on}", q(if thing == "font" { "inter" } else { "Inter, sans-serif" }))]),
                    ));
                }
                Some(p) => value = Some(p),
                None => {}
            }
        }
        // The font dial's value as pasted from a stylesheet (`Georgia,
        // serif;`, a comment, !important): a refusal offers the font it
        // names, when set takes that.
        if thing == "font" {
            let typed = value.clone().unwrap_or_default();
            let meant = jsr::trim(&jsr::replace(r"\s+", "g", &jsr::replace(r";+\s*$", "", &jsr::replace(r"\s*!\s*important\s*$", "i", &jsr::replace(r";+\s*$", "", &super::check::typed_plain(&typed), ""), ""), ""), " ")).to_string();
            if !meant.is_empty() && meant != jsr::trim(&typed) {
                return match after_typed(ctx, slug, data, thing, Some(typed.clone()), flags, unset) {
                    Err(Fail::A(mut e)) => {
                        match after_typed(ctx, slug, data, thing, Some(meant.clone()), flags, unset) {
                            Ok(_) => {}
                            Err(Fail::A(_)) => return Err(Fail::A(e)),
                            Err(other) => return Err(other),
                        }
                        e.suggestions = vec![crate::cli::command::Suggestion { name: format!("{P} set {slug} font {}{}", q(&meant), flags.on.as_ref().map(|o| format!(" --on {}", q(o))).unwrap_or_default()), reason: Some("do this instead".into()) }];
                        Err(Fail::A(e))
                    }
                    other => other,
                };
            }
        }
    }
    after_typed(ctx, slug, data, thing, value, flags, unset)
}

/// `checkSettingAsTyped(...)` and what `checkTyped` reads after it: the
/// value's own problem, a var() fallback typo, a family near a known one.
fn after_typed(ctx: &Ctx, slug: &str, data: &ThemeData, thing: &str, value: Option<String>, flags: &Flags, unset: bool) -> R<Map<String, Value>> {
    let s = check_one(ctx, slug, data, thing, value.as_deref(), flags, unset)?;
    if !unset {
        if let Some(why) = super::compile::saved::value_problem(&s) {
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &if why.ends_with("cannot be a CSS value") { format!("{why}: it has a ; {{ }} < > or a newline, a comment, !important, or an unclosed bracket or quote, so the browser would drop it.") } else { format!("{why}.") },
                Extra::run([if s.get("thing").and_then(|t| t.as_str()) == Some("font") {
                    format!("{P} set {slug} font inter{}", s.get("on").and_then(|o| o.as_str()).map(|o| format!(" --on {o}")).unwrap_or_default())
                } else {
                    format!("{} {}", how(), super::jsv::string(s.get("thing")))
                }]),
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
    let v = if tables::dial(thing).is_some() { super::dials::dial_number(thing, &v) } else { v };
    if !unset {
        if let Some(bad) = tv::unknown_var_ref(&v, &tokens, thing, flags.reads.as_deref()) {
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
            let meant = super::labels::mode_near(&m);
            let near: Vec<String> = match meant {
                Some(x) => vec![x.to_string()],
                None => nearest(&m, &["light".to_string(), "dark".to_string()], 3),
            };
            let s_now = Scope { mode: None, ..Scope::of_setting(&s) };
            let mode_line = |md: &str| -> R<String> {
                if tables::dial(thing).is_some() && !unset {
                    match super::check::check_setting(ctx, slug, data, thing, Some(&v), &Flags { mode: Some(md.to_string()), ..flags.clone() }, false) {
                        Err(Fail::A(e)) => {
                            if let Some(first) = e.suggestions.iter().find(|x| jsr::test(r" --mode (light|dark)\b", "", &x.name)) {
                                return Ok(first.name.clone());
                            }
                        }
                        Err(Fail::NotCloned(w)) => return Err(Fail::NotCloned(w)),
                        Ok(_) => {}
                    }
                }
                Ok(set_line(slug, thing, &v, &Scope { mode: Some(md.to_string()), ..s_now.clone() }, unset))
            };
            let mut run: Vec<String> = vec![];
            if near.len() == 1 {
                run.push(mode_line(&near[0])?);
            }
            if meant.is_none() {
                run.push(set_line(slug, thing, &v, &s_now, unset));
            }
            return Err(refuse("ERR_THEME_BAD_VALUE", &format!("--mode takes light or dark, not \"{mode}\"."), Extra { did_you_mean: near, ..Extra::run(run) }));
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
    // --only keeps a change to one member of a group: on a group itself,
    // or with no part, it is refused; on a part styled on its own already,
    // the change is made without it, and said.
    if s.contains_key("only") {
        let on = sv(&s, "on");
        let groups = super::compile::parts::groups_of(ctx);
        if on.as_deref().map(|o| ctx.project.target(o).is_some() || groups.contains_key(o)).unwrap_or(true) {
            if super::compile::js::only_means(on.as_deref()) == "group" {
                return Err(refuse("ERR_INVALID_ARGUMENT", "--only is for one member of a group, such as text-input (how --list groups).", Extra::run([format!("{} --list groups", how())])));
            }
            if !super::compile::saved::only_fits(&s, Some(ctx)) {
                s.shift_remove("only");
                if !unset {
                    s.insert("note".into(), Value::String(format!("{} is styled on its own already (only the {} groups spread), so --only changes nothing: it is saved without it", on.unwrap_or_default(), super::compile::js::auto_spread().join(" and "))));
                }
            }
        }
    }
    // A control that grows with its content takes its top and bottom
    // padding from its size's height: those sides alone change nothing.
    if let Some(on) = sv(&s, "on") {
        if jsr::test(r"^padding-(top|bottom|block(-start|-end)?)$", "", &super::names::kebab(thing)) {
            let when = sv(&s, "when");
            let reached = super::compile::parts::parts_of(ctx, &s, None);
            if !reached.is_empty() && reached.iter().all(|t| super::compile::parts::grows_with_content(ctx, t, when.as_deref()) && super::compile::parts::not_growing_whens(ctx, t, when.as_deref()).is_empty()) {
                return Err(refuse(
                    "ERR_THEME_NO_EFFECT",
                    &format!("{on} keeps Core's top and bottom padding, so a theme's padding never makes it taller than the other controls at its size; {thing} changes nothing on it. Set its height instead: {P} set {slug} height <length> --on {on} (every control's height at that size; add --only for {on} alone)."),
                    Extra::run([format!("{} height", how())]),
                ));
            }
        }
    }
    // A control's height is the size every control shares: a word cannot
    // be one, and a value that reads the size token would read itself.
    if !unset && !flags.saved {
        if let Some((size, token, own, setting)) = shared_control_height(ctx, &s) {
            let on = sv(&s, "on").unwrap_or_default();
            let typed = value.unwrap_or("");
            if !super::missed::heights::control_height_value(typed) {
                return Err(refuse(
                    "ERR_THEME_BAD_VALUE",
                    &format!(
                        "{typed} is not a size, and a height on {on} {}: give a length, as in {P} set {slug} height <length> --on {on}{}.",
                        if own { format!("is written as its own size token ({token})") } else { "is the size every control takes (buttons, inputs, selectors, input groups)".to_string() },
                        if own { " --only" } else { "" }
                    ),
                    Extra::run([format!("{} height", how())]),
                ));
            }
            let _ = size;
            if let Some(path) = height_token_loop(data, &token, own, &setting, typed) {
                let shown = if path.len() > 1 { format!("{}, which reads ", path[..path.len() - 1].join(", which reads ")) } else { String::new() };
                return Err(refuse(
                    "ERR_THEME_BAD_VALUE",
                    &format!(
                        "{typed} reads {shown}{token}, which is the token this height is written as, so it would read itself: give a length, as in {P} set {slug} height <length> --on {on}{}{}.",
                        sv(&s, "when").map(|w| format!(" --when {w}")).unwrap_or_default(),
                        if own { " --only" } else { "" }
                    ),
                    Extra::run([format!("{} height", how())]),
                ));
            }
        }
    }
    if s.contains_key("on") {
        check_part::check_part_scope(ctx, slug, data, &mut s, flags, &v, unset)?;
    }
    if !unset && (thing == "corners" || thing == "spacing") && jsr::test(r"^(rounder|softer|bigger|larger|curvier|more rounded|sharper|squarer|smaller|tighter|harder|less rounded|roomier|looser|wider|airier|more spacious|denser|narrower|more compact|closer)$", "", &v.to_lowercase()) {
        return not_cloned("experimental theme editor: a dial step word with a scope");
    }
    if tables::dial(thing).is_some() {
        if s.get("on").map(|o| !o.is_null()).unwrap_or(false) {
            return super::dial_scope::check_dial_on(ctx, slug, data, thing, &v, s, flags, unset);
        }
        let has_mode = s.get("mode").map(|m| !m.is_null()).unwrap_or(false);
        if unset && (!has_mode || !["surfaces", "buttons", "badges", "type", "headings"].contains(&thing)) {
            if thing == "headings" {
                // (The half it names, as the whole-theme undo reads it.)
                let mut r = super::check::check_setting(ctx, slug, data, thing, value, &Flags::default(), true)?;
                if let Some(n) = s.get("note").cloned() {
                    r.insert("note".into(), n);
                }
                return Ok(r);
            }
            s.insert("source".into(), Value::String("dial".into()));
            return Ok(s);
        }
        if s.get("mode").map(|m| m.is_null()).unwrap_or(true) && s.get("on").is_none() {
            // (The dial reads its number from the value as typed.)
            let mut r = super::check::check_dial_read(slug, &super::check::dial_data(ctx, data), thing, value, &Flags::default(), false, true)?;
            // (A note the prefix gave, such as a one-mode theme's own mode.)
            if let (Some(n), false) = (s.get("note").cloned(), r.contains_key("note")) {
                r.insert("note".into(), n);
            }
            return Ok(r);
        }
        return dial_with_mode(slug, thing, &v, s, unset);
    }
    let step = v == "more" || v == "less";
    if thing.starts_with("--") {
        return super::check_token::token_branch(ctx, slug, data, thing, &v, s, step, unset, flags.element.as_ref());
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

/// The DIALS branch of `checkOne` for a whole-theme dial given --mode: a
/// dial is the same in both modes, and a color dial makes both from one
/// color, so --mode is refused with the line that takes it.
fn dial_with_mode(slug: &str, thing: &str, v: &str, mut s: Map<String, Value>, unset: bool) -> R<Map<String, Value>> {
    s.insert("source".into(), Value::String("dial".into()));
    let Some(mode) = s.get("mode").and_then(|m| m.as_str()).map(String::from) else {
        return not_cloned("experimental theme editor: the checks of a dial with a scope");
    };
    if thing == "headings" {
        if !unset {
            super::check::headings_words_refusal(slug, v)?;
        }
        return Err(refuse("ERR_THEME_NO_MODE", "headings is the same in light and dark; drop --mode.", Extra::run([format!("{P} {} {slug} headings{}", if unset { "undo" } else { "set" }, if v.is_empty() { String::new() } else { format!(" {}", q(v)) })])));
    }
    if ["surfaces", "buttons", "badges", "type"].contains(&thing) {
        return Err(refuse("ERR_THEME_NO_MODE", &format!("{thing} is the same in light and dark; drop --mode."), Extra::run([format!("{P} set {slug} {thing} {}", q(v))])));
    }
    if tables::palette_dials().iter().any(|d| *d == thing) {
        let token = crate::commands::theme_build::palette::mapping::palette_token(thing);
        let value = q(if v.is_empty() { "#7c3aed" } else { v });
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("{thing} generates the colors of the whole theme, light and dark from one color; drop --mode. For an exact color on one part or in one mode, set the token itself."),
            Extra::run([format!("{P} set {slug} {token} {value} --mode {mode}")]),
        ));
    }
    let sc = Scope::of_setting(&s).without_mode();
    Err(refuse("ERR_THEME_NO_MODE", &format!("{thing} is not a color, so it is the same in light and dark; drop --mode."), Extra::run([set_line(slug, thing, v, &sc, false)])))
}

/// `sharedControlHeight(ctx, {...s, source: 'property'})`: the size token a
/// height set on a control is written as: (size, token, own, setting).
pub(crate) fn shared_control_height(ctx: &Ctx, s: &Map<String, Value>) -> Option<(String, String, bool, Map<String, Value>)> {
    let on = s.get("on").and_then(|v| v.as_str())?;
    if s.contains_key("state") {
        return None;
    }
    let mut as_prop = s.clone();
    as_prop.insert("source".into(), Value::String("property".into()));
    if !super::compile::parts::is_control_height(ctx, &as_prop) || !super::missed::heights::names_controls(ctx, on) {
        return None;
    }
    let only = super::compile::js::truthy(s, "only");
    let groups = super::compile::parts::groups_of(ctx);
    if only && !groups.get("controls").map(|c| c.iter().any(|x| x == on)).unwrap_or(false) {
        return None;
    }
    let size = match s.get("when").and_then(|v| v.as_str()) {
        None => "md".to_string(),
        Some(w) => jsr::exec(r"^size:(sm|md|lg)$", "", w)?[1].clone()?,
    };
    let token = format!("--size-element-{size}");
    if !super::parts::token_defaults(&ctx.project).contains_key(&token) {
        return None;
    }
    let mut setting = Map::new();
    setting.insert("thing".into(), Value::String(token.clone()));
    setting.insert("value".into(), Value::String(super::jsv::string(s.get("value"))));
    setting.insert("source".into(), Value::String("token".into()));
    setting.insert("on".into(), Value::String(if only { on.to_string() } else { "controls".to_string() }));
    if only && super::compile::js::only_means(Some(on)) == "member" {
        setting.insert("only".into(), Value::Bool(true));
    }
    if let Some(m) = s.get("mode") {
        setting.insert("mode".into(), m.clone());
    }
    Some((size, token, only, setting))
}

/// `heightTokenLoop(data, asToken, value)`: the tokens a control height
/// written as a size token reads on its way back to that token.
fn height_token_loop(data: &ThemeData, token: &str, own: bool, setting: &Map<String, Value>, value: &str) -> Option<Vec<String>> {
    let on = setting.get("on").and_then(|v| v.as_str()).unwrap_or("");
    let scopes: Vec<&str> = if own { vec!["controls", on] } else { vec!["controls"] };
    let mut held: indexmap::IndexMap<String, String> = indexmap::IndexMap::new();
    for sc in &scopes {
        for x in &data.settings {
            if x.str("source") == Some("token") && x.str("on") == Some(*sc) && !super::compile::js::truthy(&x.fields, "when") && !super::compile::js::truthy(&x.fields, "state") && x.fields.get("mode").and_then(|m| m.as_str()) == setting.get("mode").and_then(|m| m.as_str()) {
                held.insert(x.str("thing").unwrap_or("").to_string(), super::jsv::string(x.fields.get("value")));
            }
        }
    }
    held.insert(token.to_string(), value.to_string());
    let refs = |v: &str| -> Vec<String> { jsr::match_all(&format!(r"var\(\s*({})", tv::CUSTOM_PROPERTY), "gi", v).into_iter().map(|m| m[1].clone().unwrap_or_default()).collect() };
    let mut seen: Vec<String> = vec![];
    fn walk(v: &str, path: Vec<String>, token: &str, held: &indexmap::IndexMap<String, String>, seen: &mut Vec<String>, refs: &dyn Fn(&str) -> Vec<String>) -> Option<Vec<String>> {
        for t in refs(v) {
            if t == token {
                let mut p = path.clone();
                p.push(t);
                return Some(p);
            }
            if seen.contains(&t) || !held.contains_key(&t) {
                continue;
            }
            seen.push(t.clone());
            let mut p = path.clone();
            p.push(t.clone());
            if let Some(found) = walk(&held[&t], p, token, held, seen, refs) {
                return Some(found);
            }
        }
        None
    }
    walk(value, vec![], token, &held, &mut seen, &refs)
}

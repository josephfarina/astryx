//! `newTheme`, `applyNewSettings` and `vetNewLines` (`_edit.mjs`): a
//! `new`'s refusals, through the base's and its dial settings' (as far as
//! the setting checks are cloned), with the lines they offer checked as
//! every offered `new` line is. The build that makes the theme is not
//! cloned yet.

use super::err::{aerr, not_cloned, sugg, Fail, R};
use super::jsr;
use super::names::{nearest, slug_ok};
use super::settings::{exists, free_theme_name, on_built_in, theme_files, usable_new_name};
use super::tables::{self, P};
use crate::cli::command::Suggestion;
use crate::discovery::package_manager::quote_command_argument;
use std::path::Path;

/// `baseWord(v)`: the base a word names.
pub fn base_word(v: &str) -> String {
    let s = v.trim();
    let s = jsr::replace(r"[\\/]+$", "", s, "");
    let s = jsr::replace(r"^.*[\\/]", "", &s, "");
    let s = jsr::replace(r"([a-z0-9])([A-Z])", "g", &s, "$1-$2").to_lowercase();
    let s = jsr::replace(r"[\s_]+", "g", &s, "-");
    jsr::replace(r"^(@astryxdesign\/)?theme-|-theme$", "g", &s, "")
}

/// `THEME_SLUG_RE`.
fn theme_slug(s: &str) -> bool {
    jsr::test(r"^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$", "u", s)
}

/// A `new`'s dial settings, in the order given: each dial with its values
/// (one, or several for a dial given more than once; none is undefined).
pub type Settings = Vec<(String, Vec<String>)>;

/// `{...settings, [k]: v}`: the dial keeps its place, a new one goes last.
fn with(settings: &Settings, k: &str, v: Vec<String>) -> Settings {
    let mut out = settings.clone();
    match out.iter_mut().find(|(x, _)| x == k) {
        Some(e) => e.1 = v,
        None => out.push((k.to_string(), v)),
    }
    out
}

fn get<'a>(settings: &'a Settings, k: &str) -> Option<&'a Vec<String>> {
    settings.iter().find(|(x, v)| x == k && !v.is_empty()).map(|(_, v)| v)
}

/// `newFlags(like, settings, png)`.
fn new_flags_with(like: Option<&str>, settings: &Settings, png: bool) -> String {
    let parts = super::new_flag_list(like, settings, png);
    if parts.is_empty() {
        String::new()
    } else {
        format!(" {}", parts.join(" "))
    }
}

/// `newFlags(like, {}, png)`.
fn new_flags(like: Option<&str>, png: bool) -> String {
    let parts = super::new_flag_list(like, &[], png);
    if parts.is_empty() {
        String::new()
    } else {
        format!(" {}", parts.join(" "))
    }
}

/// `onBuiltInSteps(cwd, base, line)`.
/// `onBuiltInSteps(cwd, base, line)`, for the damaged-file refusals.
pub fn on_built_in_steps_pub(cwd: &Path, base: &str, line: &str) -> Vec<Suggestion> {
    on_built_in_steps(cwd, base, line)
}

fn on_built_in_steps(cwd: &Path, base: &str, line: &str) -> Vec<Suggestion> {
    let installed = super::project::base_installed(cwd, base);
    on_built_in(cwd, base, line)
        .into_iter()
        .map(|name| {
            if name == line {
                let reason = if installed { "do this instead".to_string() } else { format!("then this, once @astryxdesign/theme-{base} is installed") };
                sugg(name, reason)
            } else {
                sugg(name, "install it")
            }
        })
        .collect()
}

fn dedupe(list: Vec<Suggestion>) -> Vec<Suggestion> {
    let mut out: Vec<Suggestion> = vec![];
    for s in list {
        if !out.iter().any(|x| x.name == s.name) {
            out.push(s);
        }
    }
    out
}

/// `newTheme(name, options, {check})` with no dial settings: Ok(true)
/// when its checks pass (the theme is then made, which is not cloned yet).
pub fn new_theme(cwd: &Path, name: &str, like_opt: Option<&str>, settings: &Settings, png: bool, check: bool, repairing: bool) -> R<Option<crate::json::Value>> {
    let like_list = tables::like();
    let like_word: Option<String> = like_opt.map(|l| {
        let w = base_word(l);
        if w.is_empty() {
            l.to_string()
        } else {
            w
        }
    });
    let like: Option<String> = like_word.clone().filter(|w| w != "none");
    super::project::require_project(cwd)?;
    let like_fixed: Option<Option<String>> = match &like {
        None => {
            if like_word.as_deref() == Some("none") {
                Some(Some("none".into()))
            } else {
                None
            }
        }
        Some(l) if like_list.contains(l) => Some(Some(l.clone())),
        Some(l) => Some(nearest(l, like_list, 3).into_iter().next().or_else(|| {
            jsr::split(r"[\s,|;]+", "", like_opt.unwrap_or(l)).into_iter().map(|w| w.to_lowercase()).find(|w| like_list.contains(w))
        })),
    };
    // `likeFixed`: undefined (None), null (Some(None)) or a base.
    let fixed_base: Option<&str> = like_fixed.as_ref().and_then(|x| x.as_deref());
    // A dial value the dial does not take is left out of a suggested `new`,
    // and the refusal says so.
    let bad_value: Vec<(String, String)> = settings
        .iter()
        .flat_map(|(k, vs)| vs.iter().map(move |x| (k.clone(), x.clone())))
        .filter(|(dial, x)| tables::is_dial(dial) && !super::dials::dial_value_fits(dial, x))
        .collect();
    // Refused for no effect as new refuses it: vibrancy with no color that
    // is not a gray (a new theme has no other color to saturate).
    let colors_given = settings.iter().any(|(k, v)| {
        tables::palette_dials().contains(k) && v.iter().any(|x| !bad_value.iter().any(|(a, b)| a == k && b == x) && !super::check::seed_of(x).map(|s| !super::check::is_gray(&s)).map(|chromatic| !chromatic).unwrap_or(true))
    });
    let no_effect: Vec<(String, String)> = match get(settings, "vibrancy") {
        Some(vs) if !colors_given => vs.iter().map(|x| ("vibrancy".to_string(), x.clone())).collect(),
        _ => vec![],
    };
    let mut unfit = bad_value.clone();
    unfit.extend(no_effect.iter().cloned());
    let name_refused = !slug_ok(name) || exists(&theme_files(cwd, name).settings);
    let readings: Option<Vec<Settings>> = if (!unfit.is_empty() || (get(settings, "font").is_some() && name_refused)) && !repairing {
        let base_like = match fixed_base {
            Some(b) if b != "none" && super::project::base_installed(cwd, b) => b.to_string(),
            _ => "none".to_string(),
        };
        repaired_new_settings(cwd, &base_like, settings, png)?
    } else {
        None
    };
    if get(settings, "font").is_some() && readings.is_some() {
        return not_cloned("experimental theme editor: new's font, read as new reads it");
    }
    let repaired = readings.as_ref().and_then(|r| r.first());
    let kept_as = |k: &str| repaired.and_then(|r| get(r, k));
    let lost_bad: Vec<(String, String)> = bad_value.iter().filter(|(k, _)| repaired.is_none() || kept_as(k).is_none()).cloned().collect();
    let lost_no_effect: Vec<(String, String)> = no_effect.iter().filter(|(k, _)| repaired.is_none() || kept_as(k).is_none()).cloned().collect();
    let is_unfit = |k: &str, x: &str| unfit.iter().any(|(a, b)| a == k && b == x);
    let fit_for = |reading: Option<&Settings>| -> Settings {
        settings
            .iter()
            .map(|(k, v)| {
                let vals = match reading {
                    Some(r) if unfit.iter().any(|(a, _)| a == k) => get(r, k).cloned().unwrap_or_default(),
                    _ => v.iter().filter(|x| !is_unfit(k, x)).cloned().collect(),
                };
                (k.clone(), vals)
            })
            .collect()
    };
    let fit_variants: Vec<Settings> = match &readings {
        Some(rs) => rs.iter().map(|r| fit_for(Some(r))).collect(),
        None => vec![fit_for(None)],
    };
    let fit_settings = fit_variants[0].clone();
    let flag = |(k, x): &(String, String)| format!("--{k} {}", quote_command_argument(x));
    let dropped_no_effect = if lost_no_effect.is_empty() {
        String::new()
    } else {
        format!(
            " The suggestion leaves out {}: vibrancy saturates the theme's colors, and no color that is not a gray is given, so it would change nothing.",
            lost_no_effect.iter().map(flag).collect::<Vec<_>>().join(", ")
        )
    };
    let dropped = if lost_bad.is_empty() {
        dropped_no_effect.clone()
    } else {
        let mut takes: Vec<String> = vec![];
        for (k, _) in &lost_bad {
            let t = format!("{k} takes {}", tables::dial(k).map(|d| d.values.clone()).unwrap_or_default());
            if !takes.contains(&t) {
                takes.push(t);
            }
        }
        format!(
            " The suggestion leaves out {}: not {} ({}).",
            lost_bad.iter().map(flag).collect::<Vec<_>>().join(", "),
            if lost_bad.len() == 1 { "a value its dial takes" } else { "values their dials take" },
            takes.join("; ")
        ) + &dropped_no_effect
    };
    let again = |new_name: &str, like_value: Option<&str>| format!("{P} new {new_name}{}", new_flags_with(like_value, &fit_settings, png));
    let again_lines = |new_name: &str, like_value: Option<&str>| -> Vec<Suggestion> {
        let lines: Vec<String> = fit_variants.iter().map(|fit| format!("{P} new {new_name}{}", new_flags_with(like_value, fit, png))).collect();
        match like_value.filter(|l| like_list.iter().any(|x| x == l)) {
            None => lines.into_iter().map(|l| sugg(l, "do this instead")).collect(),
            Some(l) => {
                let mut v: Vec<Suggestion> = lines.iter().flat_map(|line| on_built_in_steps(cwd, l, line)).collect();
                if !super::project::base_installed(cwd, l) {
                    for fit in &fit_variants {
                        v.push(sugg(format!("{P} new {new_name}{}", new_flags_with(None, fit, png)), "build on no theme"));
                    }
                }
                dedupe(v)
            }
        }
    };
    let mut name = name.to_string();
    let as_base = base_word(&name);
    if like_list.contains(&as_base) && name != as_base {
        name = as_base;
    }
    if !slug_ok(&name) {
        // A path, a file name, the app copy's export, camelCase or spaces
        // name the theme they read as; the name typed as an option is that
        // name.
        let as_option = jsr::group(r"^--?(?:theme|name)=(.+)$", "i", &name, 1);
        let typed = as_option.unwrap_or_else(|| name.clone());
        let is_path = jsr::test(r"[\\/]", "", &typed);
        let readings = super::names::theme_name_readings(&typed);
        let present = readings.iter().find(|n| exists(&theme_files(cwd, n).settings)).cloned();
        let fixed = present.clone().or_else(|| readings.first().cloned()).unwrap_or_else(|| super::names::slug_for(&if is_path { super::names::typed_theme_name(&typed) } else { typed.clone() }));
        let here = present.is_some();
        // A token's name typed for the theme's name is no theme to make.
        let as_token = !here
            && jsr::test("^[a-z][a-z0-9-]*$", "i", &typed)
            && match super::context::context(cwd) {
                Ok(ctx) => ctx.c.is_token(&format!("--{}", typed.to_lowercase())),
                Err(Fail::NotCloned(n)) => return Err(Fail::NotCloned(n)),
                Err(_) => false,
            };
        if !here && dial_settings_in_text(&typed).is_some() {
            return not_cloned("experimental theme editor: dial settings typed where new's name goes");
        }
        let shown: String = name.chars().take(80).collect();
        let message = format!(
            "\"{shown}\" is not a theme name ({}){}.{dropped}",
            tables::name_rule(),
            if here { format!("; {fixed} is a theme here already") } else { String::new() }
        );
        let run: Vec<Suggestion> = if here {
            vec![sugg(format!("{P} show {fixed}"), "do this instead")]
        } else {
            let free = usable_new_name(cwd, if super::names::names_setting_as_typed(&typed) || as_token { "my-theme" } else { &fixed });
            again_lines(&free, fixed_base)
        };
        return Err(super::err::refuse("ERR_INVALID_ARGUMENT", &message, super::err::Extra::run(run)));
    }
    if !theme_slug(&name) {
        let cleaned = jsr::replace("-+$", "", &jsr::replace("-{2,}", "g", &name, "-"), "");
        return Err(super::err::refuse(
            "ERR_INVALID_ARGUMENT",
            &format!("\"{name}\" is not a theme name the theme commands take: a dash only between letters or digits (no two in a row, none at the end), so its app copy in src/themes/ would be skipped by theme add, theme list and doctor.{dropped}"),
            super::err::Extra::run(again_lines(&usable_new_name(cwd, &cleaned), fixed_base)),
        ));
    }
    if like_list.contains(&name) {
        let mine = if exists(&theme_files(cwd, &format!("my-{name}")).dir) { free_theme_name(cwd, &format!("my-{name}")) } else { format!("my-{name}") };
        let run = if like_fixed.is_some() { again_lines(&mine, fixed_base) } else { again_lines(&mine, Some(&name)) };
        return Err(super::err::refuse("ERR_FILE_EXISTS", &format!("{name} is a built-in theme; an editor theme needs a name of its own. To start from {name}, build on it.{dropped}"), super::err::Extra::run(run)));
    }
    let f = theme_files(cwd, &name);
    if let Ok(st) = std::fs::symlink_metadata(&f.root) {
        if st.file_type().is_symlink() || !st.is_dir() {
            return not_cloned("experimental theme editor: new with themes/ in the way");
        }
    }
    if std::fs::symlink_metadata(&f.dir).is_ok() {
        return not_cloned("experimental theme editor: new where the theme's folder is there already");
    }
    if let Some(l) = &like {
        if !like_list.contains(l) {
            let typed = like_opt.unwrap_or("").trim();
            let made_here = exists(&theme_files(cwd, l).settings);
            let message = format!(
                "--like takes a built-in theme ({}), not \"{typed}\"{}. Nothing was changed.{dropped}",
                like_list.join(", "),
                if made_here { format!("; {l} is a theme made here, and a new theme builds only on a built-in one") } else { String::new() }
            );
            let mut s: Vec<Suggestion> = vec![];
            match fixed_base.filter(|b| *b != "none") {
                Some(b) => {
                    s.extend(on_built_in_steps(cwd, b, &again(&name, Some(b))));
                    if !super::project::base_installed(cwd, b) {
                        s.push(sugg(again(&name, None), "build on no theme"));
                    }
                    return not_cloned("experimental theme editor: --like read as a built-in theme near the word typed");
                }
                None => s.push(sugg(again(&name, fixed_base), if fixed_base.is_some() { "do this instead" } else { "build on no theme" })),
            }
            return Err(aerr(message, s, "ERR_THEME_BAD_VALUE"));
        }
    }
    let ctx = super::context::context(cwd)?;
    if let Err(e) = super::base::base_check(&ctx.project, like.as_deref()) {
        if let (Fail::A(mut a), Some(l)) = (e.clone(), like.as_deref()) {
            if a.code == "ERR_UNKNOWN_THEME" {
                let mut s = on_built_in_steps(cwd, l, &again(&name, Some(l)));
                s.push(sugg(again(&name, None), "build on no theme"));
                a.suggestions = s;
                return Err(Fail::A(a));
            }
        }
        return Err(e);
    }
    let mut data_mode = "both".to_string();
    let made = match apply_new_settings(&name, like.as_deref(), &mut data_mode, settings, png, fixed_base, Some(ctx.project.clone())) {
        Ok(m) => m,
        Err(e) => return Err(follow_new_line(e, &name, like.as_deref(), &data_mode, &ctx.project)?),
    };
    if check {
        return Ok(None);
    }
    ctx.run.borrow_mut().takes_pictures = if png { Some(None) } else { None };
    let mut data = super::types::ThemeData { name: name.clone(), like: like.clone(), mode: data_mode, settings: made, ..Default::default() };
    data.order = ["name", "like", "mode", "settings"].iter().filter(|k| **k != "like" || data.like.is_some()).map(|k| k.to_string()).collect();
    super::made::made_theme(&ctx, &name, &mut data, settings, png).map(Some)
}

/// `readNewLine(line)`: slug, like, png and the dial flags.
fn read_new_line(line: &str) -> Option<(String, Option<String>, bool, Vec<(String, String)>)> {
    let prefix = format!("{P} new ");
    let rest = line.strip_prefix(&prefix)?;
    let args = super::edit::split_command(rest)?;
    if args.is_empty() || args[0].starts_with('-') {
        return None;
    }
    let slug = args[0].clone();
    let mut flags = vec![];
    let mut like = None;
    let mut png = false;
    let mut j = 1;
    while j < args.len() {
        let m = jsr::group(r"^--([a-z-]+)$", "", &args[j], 1);
        if m.as_deref() == Some("png") {
            png = true;
        } else if let (Some(k), Some(v)) = (m.clone(), args.get(j + 1)) {
            j += 1;
            if k == "like" {
                like = Some(v.clone());
            } else {
                flags.push((k, v.clone()));
            }
        } else {
            return None;
        }
        j += 1;
    }
    Some((slug, like, png, flags))
}

/// `vetNewLines(e, cwd, typed, like)`: every `new` a refusal offers,
/// checked as `new` checks its options before it is offered.
pub fn vet_new_lines(e: Fail, cwd: &Path, typed: &Settings, like: Option<&str>) -> R<Fail> {
    let Fail::A(mut a) = e else { return Ok(e) };
    if a.suggestions.is_empty() {
        return Ok(Fail::A(a));
    }
    let ctx = match super::context::context(cwd) {
        Ok(c) => c,
        Err(Fail::A(_)) => return Ok(Fail::A(a)),
        Err(other) => return Err(other),
    };
    let prefix = format!("{P} new ");
    // The refusal `new` gives these flags, or none.
    let problem = |slug: &str, line_like: Option<&str>, flags: &[(String, String)], png: bool| -> R<Option<Fail>> {
        let mut settings: Settings = vec![];
        for (k, v) in flags {
            match settings.iter_mut().find(|(x, _)| x == k) {
                Some(e) => e.1.push(v.clone()),
                None => settings.push((k.clone(), vec![v.clone()])),
            }
        }
        let base = line_like.filter(|l| *l != "none");
        if super::base::base_check(&ctx.project, base).is_err() {
            super::base::base_check(&ctx.project, None)?;
        }
        let mut mode = "both".to_string();
        match apply_new_settings(slug, base, &mut mode, &settings, png, line_like, Some(ctx.project.clone())) {
            Ok(_) => Ok(None),
            Err(Fail::A(e)) => Ok(Some(Fail::A(e))),
            Err(other) => Err(other),
        }
    };
    let typed_values = |k: &str| -> R<Vec<String>> {
        let mut out = vec![];
        for v in get(typed, k).cloned().unwrap_or_default() {
            let parts: Vec<String> = if k == "headings" && jsr::test(r"[\s,]", "", jsr::trim(&v)) {
                jsr::split(r"\s*,\s*|\s+", "", jsr::trim(&v)).into_iter().filter(|x| !x.is_empty()).collect()
            } else {
                vec![v]
            };
            for v in parts {
                if !tables::palette_dials().iter().any(|d| d == k) {
                    out.push(v);
                    continue;
                }
                // A light and a dark color typed as one value is read as
                // that pair, when both halves are colors.
                let pair = super::gate::color_pair(&v).or_else(|| match mode_colors_of(&v) {
                    (Some(l), Some(d)) => Some((l, d)),
                    _ => None,
                });
                match pair {
                    Some((l, d)) if super::css_color::color_problem(&l).is_none() && super::css_color::color_problem(&d).is_none() => out.push(format!("light-dark({l}, {d})")),
                    _ => out.push(v),
                }
            }
        }
        Ok(out)
    };
    let mut out: Vec<(Suggestion, Option<LineMeta>)> = vec![];
    let mut later: Vec<Suggestion> = vec![];
    let typed_keys: Vec<String> = typed.iter().filter(|(_, v)| !v.is_empty()).map(|(k, _)| k.clone()).collect();
    let mut unread: Vec<String> = vec![];
    for x in a.suggestions.clone() {
        if x.reason.as_deref() == Some("did you mean") {
            let mut ok = like.map(|l| super::gate::allowed_line(&super::gate::Line { offered: &x.name, typed: l, thing: "base", ..Default::default() })).unwrap_or(false);
            if !ok {
                for k in &typed_keys {
                    for t in typed_values(k)? {
                        if super::gate::allowed_line(&super::gate::Line { offered: &x.name, typed: &t, thing: k, ..Default::default() }) {
                            ok = true;
                        }
                    }
                }
            }
            if ok {
                out.push((x, None));
            }
            continue;
        }
        let line = if x.name.starts_with(&prefix) { read_new_line(&x.name) } else { None };
        let Some((slug, line_like, line_png, line_flags)) = line else {
            let tail = x.name.strip_prefix(&format!("{P} ")).unwrap_or("");
            let made = if x.name.starts_with(P) { jsr::group(r"^(?:set|undo) ([a-z0-9-]+)\b", "", tail, 1) } else { None };
            if let Some(m) = made {
                if !exists(&theme_files(cwd, &m).settings) {
                    later.push(sugg(x.name.clone(), format!("then this, once a new line above has made {m}")));
                    continue;
                }
            }
            out.push((x, None));
            continue;
        };
        // The typed values the line's flags carry together.
        let mut covered: Vec<String> = vec![];
        for k in &typed_keys {
            for t in typed_values(k)? {
                let reads: Vec<super::gate::Reads> = line_flags
                    .iter()
                    .filter(|(fk, _)| fk == k || !typed_keys.contains(fk))
                    .map(|(fk, fv)| super::gate::reads_typed(&super::gate::Line { offered: fv, typed: &t, thing: fk, typed_thing: k, ..Default::default() }))
                    .collect();
                if reads.iter().all(|r| *r != super::gate::Reads::No) && super::gate::covers_typed(&reads, &t, k, &[]) {
                    covered.push(format!("{k}\n{t}"));
                }
            }
        }
        let extra = line_flags.iter().any(|(k, _)| !typed_keys.contains(k));
        if extra && covered.is_empty() {
            continue;
        }
        let mut untyped: Vec<(String, String)> = vec![];
        let mut refused: Vec<String> = vec![];
        let shown = |k: &str, v: &str| format!("--{k} {}", quote_command_argument(v));
        let line_mode = line_flags.iter().find(|(k, _)| k == "mode").map(|(_, v)| v.clone());
        let saved: Option<std::collections::HashMap<String, Vec<String>>> = line_mode.as_ref().map(|m| [("mode".to_string(), vec![m.clone()])].into_iter().collect());
        let mut typed_only: Vec<(String, String)> = vec![];
        for f in &line_flags {
            let was = typed_values(&f.0)?;
            let ok = was.is_empty()
                || was.contains(&f.1)
                || was.iter().any(|t| covered.contains(&format!("{}\n{t}", f.0)))
                || was.iter().any(|t| super::gate::allowed_line(&super::gate::Line { offered: &f.1, typed: t, thing: &f.0, saved: saved.as_ref(), ..Default::default() }));
            if !ok {
                untyped.push((f.0.clone(), shown(&f.0, &was[0])));
                if !unread.contains(&f.0) {
                    unread.push(f.0.clone());
                }
            } else {
                typed_only.push(f.clone());
            }
        }
        let mut flags: Vec<(String, String)> = vec![];
        for f in typed_only {
            let mut next = flags.clone();
            next.push(f.clone());
            if problem(&slug, line_like.as_deref(), &next, false)?.is_some() {
                refused.push(shown(&f.0, &f.1));
            } else {
                flags = next;
            }
        }
        if problem(&slug, line_like.as_deref(), &flags, line_png)?.is_some() {
            continue;
        }
        let mut grouped: Settings = vec![];
        for (k, v) in &flags {
            match grouped.iter_mut().find(|(x, _)| x == k) {
                Some(e) => e.1.push(v.clone()),
                None => grouped.push((k.clone(), vec![v.clone()])),
            }
        }
        let name = format!("{prefix}{slug}{}", new_flags_with(line_like.as_deref(), &grouped, line_png));
        if out.iter().any(|(y, _)| y.name == name) {
            continue;
        }
        let kept: Vec<String> = flags.iter().map(|(k, _)| k.clone()).collect();
        let unread_here: Vec<String> = untyped.iter().map(|(k, _)| k.clone()).collect();
        out.push((Suggestion { name, reason: x.reason.clone() }, Some((kept, untyped, refused).into_parts(unread_here))));
    }
    // A flag another line carries a reading of is no flag "no reading makes
    // work".
    let kept: Vec<String> = out.iter().flat_map(|(_, m)| m.as_ref().map(|m| m.0.clone()).unwrap_or_default()).collect();
    let mut i = out.len();
    while i > 0 {
        i -= 1;
        let unread_here = out[i].1.as_ref().map(|m| m.2.clone()).unwrap_or_default();
        if !unread_here.is_empty() && unread_here.iter().all(|k| kept.contains(k)) {
            out.remove(i);
        }
    }
    let mut result: Vec<Suggestion> = vec![];
    for (mut y, meta) in out {
        if let Some((_, untyped, refused)) = meta.map(|m| (m.0, m.1, m.3)) {
            let not_read: Vec<&(String, String)> = untyped.iter().filter(|(k, _)| !kept.contains(k)).collect();
            let mut dropped: Vec<String> = vec![];
            if !not_read.is_empty() {
                dropped.push(format!("{}, which no reading makes work", not_read.iter().map(|(_, t)| t.clone()).collect::<Vec<_>>().join(" and ")));
            }
            if !refused.is_empty() {
                dropped.push(format!("{}, which new refuses", refused.join(" and ")));
            }
            if !dropped.is_empty() {
                y.reason = Some(format!("do this instead, without {}", dropped.join("; and without ")));
            }
        }
        result.push(y);
    }
    for k in &unread {
        let how = format!("{P} how {k}");
        if !kept.contains(k) && !result.iter().any(|y| y.name == how) {
            result.push(sugg(how, "what it takes"));
        }
    }
    let any_new = result.iter().any(|y| y.name.starts_with(&prefix));
    a.suggestions = result;
    if any_new {
        a.suggestions.extend(later);
    }
    Ok(Fail::A(a))
}

/// What vetNewLines keeps beside a line it offers: the flags kept, the
/// flags no reading makes work (with their text), the settings those
/// name, and the flags new refuses.
type LineMeta = (Vec<String>, Vec<(String, String)>, Vec<String>, Vec<String>);

trait IntoParts {
    fn into_parts(self, unread_here: Vec<String>) -> LineMeta;
}

impl IntoParts for (Vec<String>, Vec<(String, String)>, Vec<String>) {
    fn into_parts(self, unread_here: Vec<String>) -> LineMeta {
        (self.0, self.1, unread_here, self.2)
    }
}

/// `repairedNewSettings(cwd, options)`: the dial settings a `new` keeps of
/// the ones given, as new itself repairs them for a free name; None when
/// new refuses them with no line.
fn repaired_new_settings(cwd: &Path, like: &str, settings: &Settings, png: bool) -> R<Option<Vec<Settings>>> {
    let probe = usable_new_name(cwd, "my-theme");
    match new_theme(cwd, &probe, Some(like), settings, png, true, true) {
        Ok(_) => Ok(Some(vec![settings.clone()])),
        Err(e) => {
            let vetted = vet_new_lines(e, cwd, settings, Some(like))?;
            let Fail::A(a) = vetted else { return Err(vetted) };
            let lines: Vec<_> = a.suggestions.iter().filter_map(|x| read_new_line(&x.name)).filter(|l| l.0 == probe).collect();
            if lines.is_empty() {
                return Ok(None);
            }
            Ok(Some(
                lines
                    .into_iter()
                    .map(|(_, _, _, flags)| {
                        let mut out: Settings = vec![];
                        for (k, v) in flags {
                            match out.iter_mut().find(|(x, _)| *x == k) {
                                Some(e) => e.1.push(v),
                                None => out.push((k, vec![v])),
                            }
                        }
                        out
                    })
                    .collect(),
            ))
        }
    }
}

/// `applyNewSettings(ctx, slug, data, settings, png, likeFlag)`: the dial
/// settings of `new`, checked one at a time in dial order (mode first).
fn apply_new_settings(slug: &str, _like: Option<&str>, mode: &mut String, settings: &Settings, png: bool, like_flag: Option<&str>, project: Option<std::rc::Rc<super::cache::ThemeProject>>) -> R<Vec<super::types::Setting>> {
    let mut made: Vec<super::types::Setting> = vec![];
    let dials: Vec<String> = tables::dials().keys().cloned().collect();
    for (thing, v) in settings {
        if v.is_empty() {
            continue;
        }
        if !tables::is_dial(thing) || thing == "base" {
            let message = if thing == "base" {
                "new takes the base theme as --like.".to_string()
            } else {
                format!("\"{thing}\" is not a setting new takes; it takes {}.", dials.iter().filter(|d| *d != "base").cloned().collect::<Vec<_>>().join(", "))
            };
            return Err(super::err::refuse("ERR_INVALID_ARGUMENT", &message, super::err::Extra { run: crate::commands::experimental::theme::context::lines(vec![format!("{P} new {slug} --help")]), did_you_mean: nearest(thing, &dials, 3), ..Default::default() }));
        }
    }
    let mut order = vec!["mode".to_string()];
    order.extend(dials.iter().filter(|d| *d != "mode").cloned());
    let mut seen: Vec<(String, String)> = vec![];
    let mut data = super::check::Data { mode: mode.clone(), dials: vec![], project };
    for thing in &order {
        let Some(values) = get(settings, thing) else { continue };
        for (index, value) in values.iter().enumerate() {
            let typed = super::normal::normalize_entry(thing, Some(value)).value;
            data.mode = mode.clone();
            let checked = super::check::check_setting(slug, &data, thing, Some(typed.as_deref().unwrap_or(value)), &super::check::Flags::default(), false);
            let s = match checked {
                Ok(s) => s,
                Err(Fail::A(e)) => {
                    let e = vet_suggestions(Fail::A(e), slug, &data)?;
                    let e = as_new_refusal(e, slug, settings, like_flag, png, Some((thing, index)));
                    return Err(new_color_pair(e, slug, settings, like_flag, png, thing, value)?);
                }
                Err(other) => return Err(other),
            };
            let v = s["value"].as_str().unwrap_or("").to_string();
            let key = format!("{thing}\0{}", if thing == "headings" { s.get("axis").and_then(|a| a.as_str()).unwrap_or("weight") } else { "" });
            if thing == "mode" {
                *mode = v;
            } else if let Some((_, had)) = seen.iter().find(|(k, _)| *k == key) {
                let line = format!("{P} new {slug}{}", new_flags_with(like_flag, &with(settings, thing, first_per_axis(values)), png));
                return Err(super::err::refuse(
                    "ERR_INVALID_ARGUMENT",
                    &format!("--{thing} was given two values for the same thing ({had}, {v}); give one."),
                    super::err::Extra::run([line]),
                ));
            } else {
                seen.push((key, v.clone()));
                data.dials.push((thing.clone(), v));
                made.push(super::types::Setting::new(s));
            }
        }
    }
    Ok(made)
}

/// `firstPerAxis(values)`: headings values with every later value for an
/// axis already given left out; a word of neither axis stays.
fn first_per_axis(values: &[String]) -> Vec<String> {
    let has = |key: &str, w: &str| tables::data()[key].get(w).is_some();
    let mut seen: Vec<&str> = vec![];
    values
        .iter()
        .filter(|v| {
            let w = jsr::trim(v).to_lowercase();
            let axis = if has("headingWeights", &w) {
                "weight"
            } else if has("headingTracking", &w) {
                "tracking"
            } else {
                return true;
            };
            if seen.contains(&axis) {
                return false;
            }
            seen.push(axis);
            true
        })
        .cloned()
        .collect()
}

/// `vetSuggestions(e, ctx, slug, data)`: each `set` suggestion of a refusal
/// that `set` itself would refuse is followed through its repairs or left
/// out.
pub fn vet_suggestions(e: Fail, slug: &str, data: &super::check::Data) -> R<Fail> {
    let Fail::A(mut a) = e else { return Ok(e) };
    let list = a.suggestions.clone();
    if list.is_empty() {
        return Ok(Fail::A(a));
    }
    let refusal = |name: &str| -> R<Option<super::err::AErr>> {
        let Some(line) = super::edit::read_set_line(name, slug) else { return Ok(None) };
        let flags = super::check::Flags { on: line.flags.on.clone(), when: line.flags.when.clone(), state: line.flags.state.clone(), mode: line.flags.mode.clone(), only: line.flags.only };
        match super::check::check_setting(slug, data, &line.thing, Some(&line.value), &flags, false) {
            Ok(_) => Ok(None),
            Err(Fail::A(e)) => Ok(Some(e)),
            Err(other) => Err(other),
        }
    };
    let mut kept: Vec<Suggestion> = vec![];
    for s in &list {
        if super::edit::read_set_line(&s.name, slug).is_none() {
            kept.push(s.clone());
            continue;
        }
        let mut tried = vec![s.name.clone()];
        let mut now = s.name.clone();
        loop {
            let Some(err) = refusal(&now)? else {
                if !kept.iter().any(|k| k.name == now) {
                    kept.push(Suggestion { name: now.clone(), reason: s.reason.clone() });
                }
                break;
            };
            if err.suggestions.iter().any(|x| x.name == now) {
                kept.push(Suggestion { name: now.clone(), reason: s.reason.clone() });
                break;
            }
            let next = err.suggestions.iter().find(|x| !tried.contains(&x.name) && repair_gate(slug, &s.name, &x.name)).map(|x| x.name.clone());
            let Some(next) = next else { break };
            now = next;
            tried.push(now.clone());
        }
    }
    if kept.len() == list.len() && kept.iter().zip(list.iter()).all(|(k, l)| k.name == l.name) {
        return Ok(Fail::A(a));
    }
    a.suggestions = if kept.is_empty() { vec![sugg(format!("{P} set --help"), "see what set takes")] } else { kept };
    Ok(Fail::A(a))
}

/// `repairGate('set', slug, line, name)`.
fn repair_gate(slug: &str, line: &str, name: &str) -> bool {
    if !name.starts_with(&format!("{P} set {slug} ")) {
        return false;
    }
    let (Some(was), Some(next)) = (super::edit::read_set_line(line, slug), super::edit::read_set_line(name, slug)) else { return true };
    let scopes = [(&next.flags.on, &was.flags.on), (&next.flags.when, &was.flags.when), (&next.flags.state, &was.flags.state), (&next.flags.mode, &was.flags.mode)];
    if scopes.iter().any(|(n, w)| n.is_some() && w.is_none()) {
        return false;
    }
    next.value == was.value || super::gate::allowed_line(&super::gate::Line { offered: &next.value, typed: &was.value, thing: &next.thing, ..Default::default() })
}

/// `asNewRefusal(e, slug, settings, like, png, at)`: a refusal from a
/// setting `new` was given, with its suggestions turned into `new` lines.
fn as_new_refusal(e: Fail, slug: &str, settings: &Settings, like: Option<&str>, png: bool, at: Option<(&str, usize)>) -> Fail {
    let Fail::A(mut a) = e else { return e };
    let set_prefix = format!("{P} set {slug} ");
    let mut after: Vec<String> = vec![];
    let mut mapped: Vec<Option<Suggestion>> = a
        .suggestions
        .iter()
        .map(|s| {
            if s.name == format!("{P} set --help") {
                return Some(Suggestion { name: format!("{P} new --help"), reason: s.reason.clone() });
            }
            let Some(rest) = s.name.strip_prefix(&set_prefix) else { return Some(s.clone()) };
            let words = super::edit::split_command(rest).unwrap_or_default();
            let mut sp = rest.split(' ');
            let thing = sp.next().unwrap_or("").to_string();
            let rest_words: Vec<&str> = sp.collect();
            if thing.starts_with("--") || !tables::is_dial(&thing) {
                return Some(s.clone());
            }
            if words.len() != 2 {
                after.push(s.name.clone());
                return None;
            }
            let fixed = super::edit::split_command(&rest_words.join(" ")).and_then(|w| w.into_iter().next()).unwrap_or_default();
            let given = get(settings, &thing).cloned().unwrap_or_default();
            let next = if given.len() > 1 && at.map(|(t, _)| t == thing).unwrap_or(false) {
                let i = at.unwrap().1;
                first_per_axis(&given.iter().enumerate().map(|(j, v)| if j == i { fixed.clone() } else { v.clone() }).collect::<Vec<_>>())
            } else {
                vec![fixed]
            };
            Some(Suggestion { name: format!("{P} new {slug}{}", new_flags_with(like, &with(settings, &thing, next), png)), reason: s.reason.clone() })
        })
        .collect();
    // (Lines that set one dial in steps, and a value read as several dials,
    // come from checks not cloned yet.)
    a.suggestions = mapped.drain(..).flatten().collect();
    if !after.is_empty() {
        a.message = jsr::replace(r"( Nothing was changed\.)?$", "", &a.message, &format!(" Once {slug} is made, {} does that.$1", after.iter().take(2).cloned().collect::<Vec<_>>().join(" or ")));
    }
    if let Some((thing, index)) = at {
        if !a.suggestions.iter().any(|x| x.name.starts_with(&format!("{P} new "))) {
            let given = get(settings, thing).cloned().unwrap_or_default();
            let rest: Vec<String> = if given.len() > 1 { given.iter().enumerate().filter(|(i, _)| *i != index).map(|(_, v)| v.clone()).collect() } else { vec![] };
            let value = given.get(index).cloned().unwrap_or_default();
            a.suggestions.push(sugg(format!("{P} new {slug}{}", new_flags_with(like, &with(settings, thing, rest), png)), format!("without --{thing} {}", quote_command_argument(&value))));
        }
    }
    Fail::A(a)
}

/// `modeColorsOf(typed)`: the color for each mode a value names in words
/// (`light #111111 dark #eeeeee`, `dark: navy`).
fn mode_colors_of(typed: &str) -> (Option<String>, Option<String>) {
    let mut light: Option<(String, bool)> = None;
    let mut dark: Option<(String, bool)> = None;
    for m in jsr::match_all(r"\b(light|dark)\b\s*(mode\s*)?([:=])?\s*(#[0-9a-f]{3,8}\b|[a-z]+\([^)]*\)|[a-z]+)", "gi", typed) {
        let mode = m[1].clone().unwrap_or_default().to_lowercase();
        let color = m[4].clone().unwrap_or_default();
        let marked = m[2].is_some() || m[3].is_some() || !jsr::test("^[a-z]+$", "i", &color);
        if mode == "light" {
            light = Some((color, marked));
        } else {
            dark = Some((color, marked));
        }
    }
    if light.is_some() && dark.is_some() {
        return (light.map(|x| x.0), dark.map(|x| x.0));
    }
    (light.filter(|x| x.1).map(|x| x.0), dark.filter(|x| x.1).map(|x| x.0))
}

/// `newColorPair(e, slug, settings, like, png, thing, typed)`: a color
/// dial on `new` given a light and a dark color offers the colors typed,
/// per mode.
fn new_color_pair(e: Fail, slug: &str, settings: &Settings, like: Option<&str>, png: bool, thing: &str, typed: &str) -> R<Fail> {
    let Fail::A(mut a) = e else { return Ok(e) };
    if !tables::palette_dials().iter().any(|d| d == thing) {
        return Ok(Fail::A(a));
    }
    if !a.suggestions.iter().any(|x| x.name.starts_with(&format!("{P} new "))) {
        a.suggestions.push(sugg(format!("{P} new {slug}{}", new_flags_with(like, &with(settings, thing, vec![]), png)), format!("without --{thing} {}", quote_command_argument(typed))));
    }
    let (light, dark) = mode_colors_of(typed);
    if light.is_none() && dark.is_none() {
        return Ok(Fail::A(a));
    }
    let mode = get(settings, "mode").and_then(|v| v.first().cloned()).unwrap_or_else(|| "both".into());
    let mut lines: Vec<Suggestion> = vec![];
    let line = |color: &str, reason: String, extra: Option<(&str, &str)>| {
        let mut st = settings.clone();
        if let Some((k, v)) = extra {
            st = with(&st, k, vec![v.to_string()]);
        }
        sugg(format!("{P} new {slug}{}", new_flags_with(like, &with(&st, thing, vec![color.to_string()]), png)), reason)
    };
    if mode == "dark-only" && dark.is_some() {
        lines.push(line(dark.as_deref().unwrap(), "do this instead: the dark color you gave".into(), None));
    } else if mode == "light-only" && light.is_some() {
        lines.push(line(light.as_deref().unwrap(), "do this instead: the light color you gave".into(), None));
    } else if mode == "both" {
        if let Some(l) = &light {
            lines.push(line(l, format!("the light color you gave; then set {slug} --color-{thing} {} --mode dark for the dark one", dark.as_deref().unwrap_or("…")), None));
        }
        if let Some(d) = &dark {
            lines.push(line(d, "or a dark-only theme with the dark color you gave".into(), Some(("mode", "dark-only"))));
        }
    }
    if lines.is_empty() {
        lines.push(sugg(format!("{P} how {thing}"), format!("no {} color was given for this {mode} theme", if mode == "light-only" { "light" } else { "dark" })));
    }
    let rest: Vec<Suggestion> = a.suggestions.iter().filter(|x| !lines.iter().any(|l| l.name == x.name)).cloned().collect();
    lines.extend(rest);
    a.suggestions = lines;
    Ok(Fail::A(a))
}

/// `followNewLine(e, ctx, slug, data)`: the first `new` line a refusal
/// offers, followed through its own refusals' repairs.
fn follow_new_line(e: Fail, slug: &str, like: Option<&str>, mode: &str, project: &std::rc::Rc<super::cache::ThemeProject>) -> R<Fail> {
    let Fail::A(mut a) = e else { return Ok(e) };
    let prefix = format!("{P} new {slug}");
    let is_new = |n: &str| n == prefix || n.starts_with(&format!("{prefix} "));
    let Some(first) = a.suggestions.iter().find(|x| is_new(&x.name)).cloned() else { return Ok(Fail::A(a)) };
    let check = |line: &str| -> R<Option<super::err::AErr>> {
        let Some(args) = super::edit::split_command(&line[prefix.len()..]) else { return Ok(None) };
        let mut settings: Settings = vec![];
        let mut line_like: Option<String> = None;
        let mut png = false;
        let mut j = 0;
        while j < args.len() {
            let m = jsr::group(r"^--([a-z-]+)$", "", &args[j], 1);
            if m.as_deref() == Some("png") {
                png = true;
            } else if let (Some(k), Some(v)) = (m, args.get(j + 1)) {
                j += 1;
                if k == "like" {
                    line_like = Some(v.clone());
                } else {
                    match settings.iter_mut().find(|(x, _)| *x == k) {
                        Some(e) => e.1.push(v.clone()),
                        None => settings.push((k, vec![v.clone()])),
                    }
                }
            } else {
                return Ok(None);
            }
            j += 1;
        }
        let mut m = mode.to_string();
        match apply_new_settings(slug, like, &mut m, &settings, png, line_like.as_deref().or(like), Some(project.clone())) {
            Ok(_) => Ok(None),
            Err(Fail::A(e)) => Ok(Some(e)),
            Err(other) => Err(other),
        }
    };
    // followLine: the line, or each repair its refusal offers in turn.
    let mut tried = vec![first.name.clone()];
    let mut now = first.name.clone();
    let mut why = false;
    loop {
        let Some(refused) = check(&now)? else { break };
        let again = refused.suggestions.iter().any(|x| x.name == now);
        let next = if again { None } else { refused.suggestions.iter().find(|x| is_new(&x.name) && !tried.contains(&x.name)).map(|x| x.name.clone()) };
        match next {
            Some(n) => {
                now = n;
                tried.push(now.clone());
            }
            None => {
                why = true;
                break;
            }
        }
    }
    if now == first.name || why {
        return Ok(Fail::A(a));
    }
    let mut list = vec![Suggestion { name: now.clone(), reason: Some("do this instead: every flag fixed".into()) }];
    list.extend(a.suggestions.iter().filter(|x| x.name != first.name && x.name != now).cloned());
    a.suggestions = list;
    Ok(Fail::A(a))
}

/// `dialSettingsInText(text)`: dial settings typed as text (`accent: red`,
/// `{"accent": "red"}`, `accent red, corners pill`), or None.
pub fn dial_settings_in_text(text: &str) -> Option<Vec<(String, String)>> {
    let t = jsr::trim(text).to_string();
    if t.is_empty() {
        return None;
    }
    let dial = |k: &str| -> Option<String> {
        let w = jsr::trim(k).to_lowercase();
        tables::dials().contains_key(&w).then_some(w)
    };
    if t.starts_with('{') {
        let v = crate::js::jsonparse::parse(&t).ok()?;
        let m = v.as_object()?;
        if m.is_empty() || !m.keys().all(|k| dial(k).is_some()) {
            return None;
        }
        return Some(m.iter().map(|(k, v)| (dial(k).unwrap(), super::jsv::string(Some(v)))).collect());
    }
    let pairs: Vec<Option<Vec<Option<String>>>> = jsr::split(r"\s*;\s*", "", &t).into_iter().filter(|x| !x.is_empty()).map(|x| jsr::exec(r"^([a-z-]+)\s*[=:]\s*(.+)$", "i", &x)).collect();
    if !pairs.is_empty() && pairs.iter().all(|m| m.as_ref().map(|m| dial(m[1].as_deref().unwrap_or("")).is_some()).unwrap_or(false)) {
        return Some(pairs.into_iter().map(|m| {
            let m = m.unwrap();
            (dial(m[1].as_deref().unwrap()).unwrap(), jsr::trim(m[2].as_deref().unwrap_or("")).to_string())
        }).collect());
    }
    let items: Vec<Vec<String>> = jsr::split(r"\s*[,;]\s*", "", &t)
        .into_iter()
        .map(|x| jsr::split(r"\s+", "", jsr::trim(&x)))
        .filter(|x| x.first().map(|w| !w.is_empty()).unwrap_or(false))
        .collect();
    if !items.is_empty() && items.iter().all(|x| x.len() > 1 && dial(&x[0]).is_some()) {
        return Some(items.into_iter().map(|x| (dial(&x[0]).unwrap(), x[1..].join(" "))).collect());
    }
    None
}

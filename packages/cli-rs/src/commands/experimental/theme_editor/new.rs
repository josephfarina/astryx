//! `newTheme` and `vetNewLines` (`_edit.mjs`) for a `new` given no dial
//! settings: its refusals, through the base's, with the lines they offer
//! checked as every offered `new` line is.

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
pub fn new_theme(cwd: &Path, name: &str, like_opt: Option<&str>, png: bool, check: bool) -> R<()> {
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
    let again = |new_name: &str, like_value: Option<&str>| format!("{P} new {new_name}{}", new_flags(like_value, png));
    let again_lines = |new_name: &str, like_value: Option<&str>| -> Vec<Suggestion> {
        let line = again(new_name, like_value);
        match like_value.filter(|l| like_list.iter().any(|x| x == l)) {
            None => vec![sugg(line, "do this instead")],
            Some(l) => {
                let mut v = on_built_in_steps(cwd, l, &line);
                if !super::project::base_installed(cwd, l) {
                    v.push(sugg(again(new_name, None), "build on no theme"));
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
            "\"{shown}\" is not a theme name ({}){}.",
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
            &format!("\"{name}\" is not a theme name the theme commands take: a dash only between letters or digits (no two in a row, none at the end), so its app copy in src/themes/ would be skipped by theme add, theme list and doctor."),
            super::err::Extra::run(again_lines(&usable_new_name(cwd, &cleaned), fixed_base)),
        ));
    }
    if like_list.contains(&name) {
        let mine = if exists(&theme_files(cwd, &format!("my-{name}")).dir) { free_theme_name(cwd, &format!("my-{name}")) } else { format!("my-{name}") };
        let run = if like_fixed.is_some() { again_lines(&mine, fixed_base) } else { again_lines(&mine, Some(&name)) };
        return Err(super::err::refuse("ERR_FILE_EXISTS", &format!("{name} is a built-in theme; an editor theme needs a name of its own. To start from {name}, build on it."), super::err::Extra::run(run)));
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
                "--like takes a built-in theme ({}), not \"{typed}\"{}. Nothing was changed.",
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
    if check {
        return Ok(());
    }
    not_cloned("experimental theme editor: the build of a new theme (commitTheme)")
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

/// `vetNewLines(e, cwd, {}, like)`: every `new` a refusal offers, checked
/// as `new` checks it.
pub fn vet_new_lines(e: Fail, cwd: &Path, like: Option<&str>) -> Fail {
    let Fail::A(mut a) = e else { return e };
    if a.suggestions.is_empty() {
        return Fail::A(a);
    }
    let ctx = match super::context::context(cwd) {
        Ok(c) => c,
        Err(Fail::A(_)) => return Fail::A(a),
        Err(other) => return other,
    };
    let prefix = format!("{P} new ");
    let mut out: Vec<Suggestion> = vec![];
    let mut later: Vec<Suggestion> = vec![];
    for x in a.suggestions.clone() {
        if x.reason.as_deref() == Some("did you mean") {
            let _ = like;
            return Fail::NotCloned("experimental theme editor: a did-you-mean of a new line, read against the base typed".into());
        }
        let line = if x.name.starts_with(&prefix) { read_new_line(&x.name) } else { None };
        let Some((slug, line_like, line_png, flags)) = line else {
            let tail = x.name.strip_prefix(&format!("{P} ")).unwrap_or("");
            let made = if x.name.starts_with(P) { jsr::group(r"^(?:set|undo) ([a-z0-9-]+)\b", "", tail, 1) } else { None };
            if let Some(m) = made {
                if !exists(&theme_files(cwd, &m).settings) {
                    later.push(sugg(x.name.clone(), format!("then this, once a new line above has made {m}")));
                    continue;
                }
            }
            out.push(x);
            continue;
        };
        // No setting was typed: a line that adds one is another command.
        if !flags.is_empty() {
            continue;
        }
        let base = line_like.as_deref().filter(|l| *l != "none");
        if let Err(err) = problem(&ctx, base) {
            return err;
        }
        let name = format!("{prefix}{slug}{}", new_flags(line_like.as_deref(), line_png));
        if out.iter().any(|y| y.name == name) {
            continue;
        }
        out.push(Suggestion { name, reason: x.reason.clone() });
    }
    let any_new = out.iter().any(|y| y.name.starts_with(&prefix));
    a.suggestions = out;
    if any_new {
        a.suggestions.extend(later);
    }
    Fail::A(a)
}

/// `problem(slug, like, [], png)` of vetNewLines: the base read (or none,
/// when it cannot be), and no setting to check.
fn problem(ctx: &super::context::Ctx, base: Option<&str>) -> R<()> {
    if super::base::base_check(&ctx.project, base).is_err() {
        super::base::base_check(&ctx.project, None)?;
    }
    Ok(())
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

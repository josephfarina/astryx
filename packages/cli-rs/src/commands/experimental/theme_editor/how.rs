//! Port of the front of `themeEditHow` (`_adapter.mjs`, `_how.mjs`): how
//! the subject is read (a picture and a count, a list, a question) and the
//! refusals before any part data is read.

use super::err::{aerr, not_cloned, refuse, sugg, Extra, Fail, R};
use super::jsr;
use super::names::nearest;
use super::project::require_project;
use super::settings::load_theme;
use super::tables::HOW;
use crate::discovery::package_manager::quote_command_argument;
use crate::json::{Map, Value};
use std::path::{Path, PathBuf};

pub const HOW_LISTS: [&str; 5] = ["dials", "tokens", "parts", "groups", "properties"];

#[derive(Default, Clone)]
pub struct HowOptions {
    pub list: Option<String>,
    pub at: Vec<String>,
    pub words: Option<Vec<String>>,
    pub theme: Option<String>,
    pub count: Option<f64>,
}

/// `isPicture(subject, cwd)`.
pub fn is_picture(subject: &str, cwd: &Path) -> bool {
    if subject.is_empty() {
        return false;
    }
    let p = cwd.join(jsr::trim(subject));
    if std::fs::metadata(&p).map(|m| m.is_file()).unwrap_or(false) {
        return true;
    }
    !jsr::test(r"\s", "", jsr::trim(subject)) && jsr::test(r"\.(png|jpe?g|gif|webp|bmp|avif|heic|tiff?|svg)$", "i", subject)
}

/// `themeEditHow(subject, options)` (the adapter's): run at the project
/// root, a picture named from a subfolder kept pointing where it was named.
pub fn theme_edit_how(from: &Path, subject: &str, options: &HowOptions) -> R<Value> {
    let root = super::project::project_root(from)?;
    let from_abs = crate::js::resolve::normalize(&std::env::current_dir().unwrap_or_default().join(from));
    let here = |name: &str| -> String {
        if !name.is_empty() && !name.starts_with('/') && from_abs != root {
            let p = from_abs.join(name);
            if std::fs::metadata(&p).map(|m| m.is_file()).unwrap_or(false) {
                return crate::js::resolve::normalize(&p).to_string_lossy().to_string();
            }
        }
        name.to_string()
    };
    let mut o = options.clone();
    if let Some(w) = &options.words {
        if !w.is_empty() {
            let mut v = vec![here(&w[0])];
            v.extend(w[1..].iter().cloned());
            o.words = Some(v);
        }
    }
    how_at(&root, &here(subject), o)
}

/// `themeEditHow` of `_how.mjs`.
fn how_at(cwd: &Path, subject: &str, options: HowOptions) -> R<Value> {
    require_project(cwd)?;
    let r = (|| -> R<Value> {
        let mut subject = subject.to_string();
        let mut options = options;
        if let Some(words) = options.words.clone() {
            let first = words.first().cloned().unwrap_or_default();
            let picture = is_picture(&first, cwd);
            let again = format!("{HOW} {} 5", quote_command_argument(&first));
            if picture && words.len() > 2 {
                return Err(aerr(format!("After a picture, give only how many colors to list, not \"{}\".", words[1..].join(" ")), vec![sugg(again, "do this instead")], "ERR_INVALID_ARGUMENT"));
            }
            if picture && words.len() == 2 && !jsr::test(r"^[1-9]\d*$", "", &words[1]) && cwd.join(&first).exists() {
                return Err(aerr(format!("The count after a picture must be a positive whole number, not \"{}\".", words[1]), vec![sugg(again, "do this instead")], "ERR_INVALID_ARGUMENT"));
            }
            subject = if picture { first.clone() } else { words.join(" ") };
            if picture && words.len() == 2 {
                options.count = words[1].parse::<f64>().ok();
            }
        }
        let data = answer(&subject, &options, cwd)?;
        let mut env = Map::new();
        env.insert("type".into(), Value::String("themeEdit.how".into()));
        env.insert("data".into(), with_prefix(data, cwd));
        Ok(Value::Object(env))
    })();
    r.map_err(|e| match e {
        Fail::A(mut a) => {
            for s in a.suggestions.iter_mut() {
                s.name = prefix_line(&s.name, cwd);
            }
            Fail::A(a)
        }
        other => other,
    })
}

fn prefix_line(s: &str, cwd: &Path) -> String {
    let cli = crate::cli::env::cli_invocation(cwd);
    if cli == "astryx" {
        return s.to_string();
    }
    jsr::replace(r"\bastryx (experimental theme|theme)\b", "g", s, &format!("{} $1", cli.replace('$', "$$")))
}

/// `withPrefix(value, cwd)`.
fn with_prefix(v: Value, cwd: &Path) -> Value {
    match v {
        Value::String(s) => Value::String(prefix_line(&s, cwd)),
        Value::Array(a) => Value::Array(a.into_iter().map(|x| with_prefix(x, cwd)).collect()),
        Value::Object(m) => Value::Object(m.into_iter().map(|(k, x)| (k, with_prefix(x, cwd))).collect()),
        other => other,
    }
}

/// `listKind(list)`.
fn list_kind(list: &str) -> R<String> {
    let k = jsr::trim(list).to_lowercase();
    if k.is_empty() || k == "kinds" || k == "kind" {
        return Ok("kinds".into());
    }
    let plural = if k.ends_with("ies") || k.ends_with('s') { k.clone() } else { format!("{}s", jsr::replace("y$", "", &k, "ie")) };
    if HOW_LISTS.contains(&plural.as_str()) {
        return Ok(plural);
    }
    let mut all: Vec<String> = HOW_LISTS.iter().map(|s| s.to_string()).collect();
    all.push("kinds".into());
    let near = nearest(&k, &all, 3);
    let mut run: Vec<String> = near.iter().map(|n| format!("{HOW} --list {n}")).collect();
    run.push(format!("{HOW} --list kinds"));
    Err(refuse("ERR_INVALID_ARGUMENT", &format!("--list takes {} or kinds, not \"{list}\".", HOW_LISTS.join(", ")), Extra { did_you_mean: near, ..Extra::run(run) }))
}

fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// `answer(subject, options, cwd)`, up to the part data.
fn answer(subject: &str, options: &HowOptions, cwd: &Path) -> R<Value> {
    let t = jsr::trim(subject).to_string();
    let t = jsr::replace(r"^([a-z][a-z -]*):\s*$", "i", &t, "$1");
    let t = jsr::replace(r"^var\(\s*(--[a-z0-9-]+)\s*\)$", "i", &t, "$1");
    if jsr::test("[½¼¾\u{2044}]", "", &t) {
        return not_cloned("experimental theme editor: how of a question with a fraction");
    }
    if jsr::test(r"^[a-z]+(?:[A-Z][a-z]+)+$", "", &t) {
        let kebab = jsr::replace_fn("[A-Z]", "g", &t, |g| format!("-{}", g[0].unwrap().to_lowercase()));
        if super::tables::css_properties().contains(&kebab) {
            return answer(&kebab, options, cwd);
        }
    }
    if let Some(m) = jsr::exec(r"^(?:explain|describe|tell me about)\s+(?:the |my )?([a-z][a-z -]*?)\s*$", "i", &t) {
        let named = m[1].clone().unwrap_or_default();
        if named != t {
            return answer(&named, options, cwd);
        }
    }
    if options.theme.as_deref() == Some("") {
        return Err(refuse("ERR_INVALID_ARGUMENT", "--theme was given no name.", Extra::run([format!("{HOW} {}", if t.is_empty() { "card".to_string() } else { json_str(&t) })])));
    }
    if let Some(theme) = &options.theme {
        match load_theme(cwd, theme) {
            Ok(_) => return not_cloned("experimental theme editor: how for a theme that loads"),
            Err(Fail::A(mut a)) => {
                for s in a.suggestions.iter_mut() {
                    if let Some(near) = jsr::group(r" show ([a-z][a-z0-9-]*)$", "", &s.name, 1) {
                        s.name = format!("{HOW} {} --theme {near}", quote_command_argument(if t.is_empty() { "card" } else { &t }));
                    }
                }
                return Err(Fail::A(a));
            }
            Err(e) => return Err(e),
        }
    }
    if let Some(list) = &options.list {
        if !options.at.is_empty() {
            return Err(refuse("ERR_INVALID_ARGUMENT", "--at reads a picture; --list lists names, so drop one of them.", Extra::run([format!("{HOW} --list {}", quote_command_argument(list))])));
        }
        let kind = list_kind(list)?;
        if kind == "kinds" {
            let items: Vec<Value> = HOW_LISTS
                .iter()
                .map(|name| {
                    let mut m = Map::new();
                    m.insert("name".into(), Value::String(name.to_string()));
                    m.insert("example".into(), Value::String(format!("{HOW} --list {name}")));
                    Value::Object(m)
                })
                .collect();
            let mut d = Map::new();
            d.insert("kind".into(), Value::String("list".into()));
            d.insert("subject".into(), Value::String(t.clone()));
            d.insert("list".into(), Value::String("kinds".into()));
            d.insert("items".into(), Value::Array(items));
            return Ok(Value::Object(d));
        }
        if kind == "dials" {
            let ctx = super::context::context(cwd)?;
            super::base::how_theme(&ctx, cwd, None)?;
            return not_cloned("experimental theme editor: how --list dials");
        }
        if kind == "tokens" {
            let ctx = super::context::context(cwd)?;
            let filter = t.to_lowercase();
            let items: Vec<Value> = super::parts::token_defaults(&ctx.project)
                .iter()
                .filter(|(k, _)| k.to_lowercase().contains(&filter))
                .map(|(k, v)| {
                    let mut m = Map::new();
                    m.insert("name".into(), Value::String(k.clone()));
                    m.insert("type".into(), Value::String(ctx.c.type_of(k).to_string()));
                    m.insert("default".into(), Value::String(super::jsv::string(Some(v))));
                    m.insert("readBy".into(), if ctx.unchecked.is_some() { Value::Null } else { Value::from(ctx.c.any_reader(k).len() as f64) });
                    Value::Object(m)
                })
                .collect();
            let mut d = Map::new();
            d.insert("kind".into(), Value::String("list".into()));
            d.insert("subject".into(), Value::String(t.clone()));
            d.insert("list".into(), Value::String(kind.to_string()));
            d.insert("items".into(), Value::Array(items));
            return Ok(Value::Object(d));
        }
        return not_cloned("experimental theme editor: how --list of names");
    }
    if is_picture(&t, cwd) {
        let abs = cwd.join(&t);
        if !std::fs::metadata(&abs).map(|m| m.is_file()).unwrap_or(false) {
            return Err(aerr(format!("{t} does not exist."), vec![sugg(format!("{HOW} --list parts"), "or ask in plain words")], "ERR_FILE_NOT_FOUND"));
        }
        return not_cloned("experimental theme editor: how of a picture");
    }
    let without = if t.is_empty() { format!("{HOW} --help") } else { format!("{HOW} {}", quote_command_argument(&t)) };
    if !options.at.is_empty() {
        return Err(refuse("ERR_INVALID_ARGUMENT", &format!("--at reads the color at points of a PNG picture; name your picture first ({HOW} <your .png file> --at x,y)."), Extra::run([without])));
    }
    if options.count.is_some() {
        return Err(refuse("ERR_INVALID_ARGUMENT", &format!("A count applies only to a picture ({HOW} <your .png file> 5)."), Extra::run([without])));
    }
    if t.is_empty() {
        return Err(refuse(
            "ERR_MISSING_ARGUMENT",
            "Name a part, a group, a setting, an aspect, a question in quotes, or a PNG picture.",
            Extra::run([format!("{HOW} card"), format!("{HOW} \"white text in the banner\""), format!("{HOW} --list dials")]),
        ));
    }
    if options.theme.is_none() {
        if let Some(argv) = &options.words {
            if argv.len() >= 2 && super::settings::edited_themes(cwd)?.contains(&argv[0]) {
                let mut o = options.clone();
                o.words = None;
                o.theme = Some(argv[0].clone());
                return answer(&argv[1..].join(" "), &o, cwd);
            }
        }
    }
    let ctx = super::context::context(cwd)?;
    super::base::how_theme(&ctx, cwd, options.theme.as_deref())?;
    let _: Option<PathBuf> = None;
    not_cloned("experimental theme editor: how of a part, setting or question")
}

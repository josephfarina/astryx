//! Port of `new`'s reading of the words typed after its name, and of a name
//! that is more of a dial's value (`clients/cli/commands/experimental/theme.mjs`):
//! each refused with the `new` line meant, checked as `new` checks it.

use super::err::{aerr, Fail, R};
use super::jsr;
use super::names::{names_setting, needs_part, slug_ok};
use super::tables::{self, Doc, P};
use crate::cli::command::{Invocation, Suggestion};
use crate::discovery::package_manager::quote_command_argument;
use std::path::Path;

const EDITOR: &str = super::tables::P;

/// The options a `new` was given (`o`, then `given`): the base, --png and
/// each dial's value (one, or several), by its option key.
#[derive(Debug, Clone, Default)]
pub struct Given {
    pub like: Option<String>,
    pub png: bool,
    pub dials: Vec<(String, Vec<String>)>,
}

impl Given {
    fn get(&self, key: &str) -> Option<&Vec<String>> {
        self.dials.iter().find(|(k, v)| k == key && !v.is_empty()).map(|(_, v)| v)
    }
    fn set(&mut self, key: &str, v: Vec<String>) {
        if key == "like" {
            self.like = v.into_iter().next();
            return;
        }
        match self.dials.iter_mut().find(|(k, _)| k == key) {
            Some(e) => e.1 = v,
            None => self.dials.push((key.to_string(), v)),
        }
    }
    fn has(&self, key: &str) -> bool {
        if key == "like" {
            return self.like.is_some();
        }
        if key == "png" {
            return self.png;
        }
        self.get(key).is_some()
    }
    /// `newSettingsGiven(o)`: the dial settings, in the doc's order.
    fn settings(&self, d: &Doc) -> super::new::Settings {
        let mut out = vec![];
        for (flag, key) in super::new_dial_flags(d) {
            if let Some(v) = self.get(&key) {
                out.push((flag, v.clone()));
            }
        }
        out
    }
    /// `newFlagLine(o)`.
    fn flag_line(&self, d: &Doc) -> String {
        let parts = super::new_flag_list(self.like.as_deref(), &self.settings(d), self.png);
        if parts.is_empty() {
            String::new()
        } else {
            format!(" {}", parts.join(" "))
        }
    }
}

/// `editorCheckedNewLines(line, name, options)`: the line when new takes it,
/// else what new's refusal of it offers, vetted.
pub fn checked_new_lines(cwd: &Path, line: &str, name: &str, like: Option<&str>, settings: &super::new::Settings, png: bool) -> R<Vec<Suggestion>> {
    let lines = match super::new::new_theme(cwd, name, like, settings, png, true, false) {
        Ok(()) => vec![Suggestion { name: line.to_string(), reason: Some("do this instead".into()) }],
        Err(e) => match super::new::vet_new_lines(e, cwd, settings, like)? {
            Fail::A(a) => a.suggestions,
            other => return Err(other),
        },
    };
    Ok(lines.into_iter().map(|x| Suggestion { name: super::cmd(cwd, &x.name), reason: Some(x.reason.unwrap_or_else(|| "do this instead".into())) }).collect())
}

fn camel(flag: &str) -> String {
    jsr::replace_fn("-([a-z])", "g", &flag[2..], |g| g[1].unwrap().to_uppercase())
}

/// `unquote(x)`: a word without the one pair of quotes around it.
fn unquote(x: &str) -> String {
    let t = jsr::trim(x).to_string();
    match jsr::exec(r#"^(["'])([\s\S]*)\1$"#, "", &t) {
        Some(m) if !m[2].as_deref().unwrap_or("").contains(m[1].as_deref().unwrap_or("")) => m[2].clone().unwrap_or_default(),
        _ => t,
    }
}

/// The name typed straight after a dial's value: more of that value, with
/// no name given (`new --font Open Sans`).
pub fn name_in_value(inv: &Invocation, d: &Doc, name: &str, given: &Given) -> R<()> {
    let argv = &inv.argv;
    let g = super::index_of(argv, "editor", 0).map(|i| i + 1).unwrap_or(0);
    let Some(from) = super::index_of(argv, "new", g) else { return Ok(()) };
    let Some(at) = super::index_of(argv, name, from + 1) else { return Ok(()) };
    if at < from + 3 {
        return Ok(());
    }
    let before = &argv[at - 2];
    let Some((flag, key)) = super::new_dial_flags(d).into_iter().find(|(f, _)| format!("--{f}") == *before) else { return Ok(()) };
    let value = given.get(&key).and_then(|v| v.last().cloned()).unwrap_or_default();
    if argv[from + 1..at].iter().any(|w| w == "--") || (slug_ok(name) && super::dials::dial_value_fits(&flag, &value)) {
        return Ok(());
    }
    let mut more = given.clone();
    more.set(&key, vec![format!("{value} {name}")]);
    let free = super::settings::usable_new_name(&inv.cwd, "my-theme");
    let lines = checked_new_lines(&inv.cwd, &format!("{EDITOR} new {free}{}", more.flag_line(d)), &free, more.like.as_deref(), &more.settings(d), more.png)?;
    Err(aerr(
        format!("new takes <theme>, and was given none: \"{name}\" is more of {before}'s value. A value of more than one word goes in quotes. Nothing was changed."),
        lines,
        "ERR_MISSING_ARGUMENT",
    ))
}

/// The words typed after `new`'s name (`extra`): each setting they hold is
/// its option, the rest part of the name, refused with the line meant.
pub fn words_after_name(inv: &Invocation, d: &Doc, name: &str, o: &Given, extra: &[String]) -> R<()> {
    let mut given = o.clone();
    let mut words: Vec<String> = vec![];
    let value_flags: Vec<String> = d.options.iter().filter(|(f, _)| f.contains('<')).map(|(f, _)| f.split(' ').next().unwrap_or("").to_string()).collect();
    let dial_flags: Vec<String> = d.options.iter().filter(|(_, p)| p.as_deref() == Some("options.settings")).map(|(f, _)| f.split(' ').next().unwrap_or("").to_string()).collect();
    let argv = &inv.argv;
    let g = super::index_of(argv, "editor", 0).map(|i| i + 1).unwrap_or(0);
    let from = super::index_of(argv, "new", g);
    let mut open: Option<String> = None;
    let mut named = false;
    let mut name_word: Option<String> = None;
    let mut into_values: Vec<String> = vec![];
    let word_left = |i: usize| -> bool {
        let mut j = i + 1;
        while j < argv.len() {
            let x = &argv[j];
            if x == "--" {
                return false;
            }
            if x.starts_with('-') {
                if value_flags.contains(&x.split('=').next().unwrap_or("").to_string()) && !x.contains('=') {
                    j += 1;
                }
                j += 1;
                continue;
            }
            return true;
        }
        false
    };
    let mut after_value: Vec<String> = vec![];
    let mut extended_from: Vec<(String, String)> = vec![];
    let mut name_option: Option<String> = None;
    let append = |given: &mut Given, key: &str, w: &str| {
        let had = if key == "like" { given.like.clone().map(|l| vec![l]).unwrap_or_default() } else { given.get(key).cloned().unwrap_or_default() };
        let next = if had.len() > 1 {
            let mut h = had.clone();
            let last = h.pop().unwrap_or_default();
            h.push(format!("{last} {w}"));
            h
        } else {
            vec![format!("{} {w}", had.first().cloned().unwrap_or_else(|| "undefined".into()))]
        };
        given.set(key, next);
    };
    if let Some(from) = from {
        let mut i = from + 1;
        while i < argv.len() {
            let w = argv[i].clone();
            if w == "--" {
                let mut j = i + 1;
                while j < argv.len() {
                    let x = &argv[j];
                    if x.starts_with("--") {
                        let k = camel(x);
                        if argv.get(j + 1).is_some() && !given.has(&k) {
                            j += 1;
                            given.set(&k, vec![argv[j].clone()]);
                        }
                    } else {
                        words.push(x.clone());
                    }
                    j += 1;
                }
                break;
            }
            if w.starts_with('-') {
                let flag = w.split('=').next().unwrap_or("").to_string();
                if jsr::test("^--?(theme|name)$", "i", &flag) {
                    name_option = Some(flag);
                    open = None;
                    i += 1;
                    continue;
                }
                if value_flags.contains(&flag) && !w.contains('=') {
                    i += 1;
                }
                open = if dial_flags.contains(&flag) { Some(camel(&flag)) } else { None };
                i += 1;
                continue;
            }
            if let Some(key) = open.clone() {
                if !named && word_left(i) {
                    append(&mut given, &key, &w);
                    into_values.push(w);
                    i += 1;
                    continue;
                }
            }
            if !named {
                named = true;
                if w != name {
                    name_word = Some(w);
                }
                open = None;
                i += 1;
                continue;
            }
            if let Some(key) = open.clone() {
                let bare = jsr::replace("[:=]+$", "", &w.to_lowercase(), "");
                let had = given.get(&key).and_then(|v| v.last().cloned()).unwrap_or_else(|| "undefined".into());
                let unfinished = had.matches('(').count() > had.matches(')').count() || jsr::test(r",\s*$", "", &had);
                if dial_flags.contains(&format!("--{bare}")) || jsr::test("^(like|base)$", "", &bare) || names_setting(&bare) {
                    open = None;
                    after_value.push(w.clone());
                } else if !(unfinished || key == "font" || key == "headings") {
                    if !extended_from.iter().any(|(k, _)| *k == key) {
                        extended_from.push((key.clone(), had.clone()));
                    }
                    after_value.push(w.clone());
                }
            }
            if let Some(key) = open.clone() {
                append(&mut given, &key, &w);
                into_values.push(w);
                i += 1;
                continue;
            }
            words.push(w);
            i += 1;
        }
    }
    let mut later: Vec<(String, String)> = vec![];
    {
        let dial_of = |w: &str| -> Option<String> {
            let word = jsr::replace(r#"^(["'])(.*)\1$"#, "", &jsr::replace("[:=]+$", "", &jsr::trim(w).to_lowercase(), ""), "$2");
            if !jsr::test("^[a-z][a-z-]*$", "", &word) {
                return None;
            }
            if word == "like" || word == "base" {
                return Some("like".into());
            }
            if dial_flags.contains(&format!("--{word}")) {
                return Some(camel(&format!("--{word}")));
            }
            let near: Vec<&String> = dial_flags.iter().filter(|f| super::gate::typo_of(&word, &f[2..])).collect();
            if near.len() == 1 {
                Some(camel(near[0]))
            } else {
                None
            }
        };
        let dial_name = |w: &str| jsr::replace_fn("[A-Z]", "g", &dial_of(w).unwrap_or_else(|| "null".into()), |g| format!("-{}", g[0].unwrap().to_lowercase()));
        let pairs_in = |raw: &str| -> Option<Vec<(String, String)>> {
            let w = unquote(raw);
            if jsr::test(r"^\s*\{", "", &w) {
                if let Ok(json) = crate::js::jsonparse::parse(&w) {
                    if let Some(m) = json.as_object() {
                        if !m.is_empty() {
                            return if m.keys().all(|k| dial_of(k).is_some() || names_setting(&unquote(k))) {
                                Some(m.iter().map(|(k, v)| (k.clone(), super::jsv::string(Some(v)))).collect())
                            } else {
                                None
                            };
                        }
                    }
                }
            }
            let by_colon: Vec<Option<Vec<Option<String>>>> = jsr::split(r#"\s*;\s*|\s*,\s*(?=["']?[a-z][a-z-]*["']?\s*[=:])"#, "i", &w)
                .into_iter()
                .map(|x| jsr::exec(r#"^((["'])[a-z-]+\2|[a-z0-9#(][^=:]*?)\s*[=:]\s*(.+)$"#, "i", jsr::trim(&x)))
                .collect();
            let mut read: Vec<(String, String)> = vec![];
            if by_colon.iter().any(|m| m.is_some()) {
                for m in &by_colon {
                    let m = m.as_ref()?;
                    let (k, v) = (unquote(m[1].as_deref().unwrap_or("")), unquote(m[3].as_deref().unwrap_or("")));
                    if dial_of(&v).as_deref() == Some("like") && !dial_of(&k).map(|d| d.starts_with("like")).unwrap_or(false) {
                        read.push((v, k));
                    } else if dial_of(&k).is_some() || names_setting(&k) {
                        read.push((k, v));
                    } else if dial_of(&v).is_some() && !jsr::test(r"\s", "", &v) {
                        read.push((v, k));
                    } else {
                        return None;
                    }
                }
            }
            if !read.is_empty() {
                return Some(read);
            }
            if !jsr::test(r"\s", "", jsr::trim(&w)) {
                return None;
            }
            let items: Vec<Vec<String>> = jsr::split(r"\s*[;,]\s*", "", &w).into_iter().map(|x| jsr::split(r"\s+", "", jsr::trim(&x))).filter(|x| x.first().map(|s| !s.is_empty()).unwrap_or(false)).collect();
            if !items.is_empty() && items.iter().all(|x| x.len() > 1 && (dial_of(&x[0]).is_some() || names_setting(&unquote(&x[0])))) {
                Some(items.into_iter().map(|x| (unquote(&x[0]), x[1..].join(" "))).collect())
            } else {
                None
            }
        };
        let mut kept: Vec<String> = vec![];
        let mut pairs: Vec<(String, String)> = vec![];
        let mut pasted: Option<usize> = None;
        for w in &words {
            if let Some(found) = pairs_in(w) {
                pairs.extend(found);
                pasted = if jsr::test(r"^\s*\{", "", w) { None } else { Some(pairs.len() - 1) };
                continue;
            }
            if let Some(p) = pasted {
                if dial_of(w).is_none() && !names_setting(w) {
                    pairs[p].1 = format!("{} {w}", pairs[p].1);
                    continue;
                }
            }
            pasted = None;
            kept.push(unquote(w));
        }
        let mut rest: Vec<String> = vec![];
        let mut bare: Vec<String> = vec![];
        let is_setting = |w: &str| dial_of(w).is_some() || names_setting(&jsr::replace("[:=]+$", "", w, ""));
        let built_in = |w: &str| tables::like().contains(&w.to_lowercase());
        let mut i = 0;
        while i < kept.len() {
            if dial_of(&kept[i]).as_deref() == Some("like") && kept.get(i + 1).is_some() {
                pairs.push((kept[i].clone(), kept[i + 1].clone()));
                i += 2;
                continue;
            }
            if built_in(&kept[i]) {
                rest.push(kept[i].clone());
                i += 1;
                continue;
            }
            if dial_of(&kept[i]).is_some() {
                let mut value: Vec<String> = vec![];
                let mut j = i + 1;
                while j < kept.len() && !is_setting(&kept[j]) && !built_in(&kept[j]) {
                    value.push(kept[j].clone());
                    j += 1;
                }
                if !value.is_empty() {
                    pairs.push((kept[i].clone(), value.join(" ")));
                } else {
                    bare.push(kept[i].clone());
                }
                i = j;
                continue;
            }
            if !is_setting(&kept[i]) && kept.get(i + 1).map(|n| dial_of(n).is_some() && !built_in(n)).unwrap_or(false) && kept.get(i + 2).map(|n| is_setting(n)).unwrap_or(true) {
                pairs.push((kept[i + 1].clone(), kept[i].clone()));
                i += 2;
                continue;
            }
            rest.push(kept[i].clone());
            i += 1;
        }
        for (k, v) in &pairs {
            match dial_of(k) {
                None => {
                    later.push((unquote(k), v.clone()));
                    into_values.push(format!("{} {v}", unquote(k)));
                }
                Some(key) => {
                    if !given.has(&key) {
                        given.set(&key, vec![v.clone()]);
                    }
                    into_values.push(format!("{} {v}", dial_name(k)));
                }
            }
        }
        into_values.extend(bare);
        let mut named_words: Vec<String> = vec![];
        let mut i = 0;
        while i < rest.len() {
            let thing = jsr::replace("[:=]+$", "", &rest[i], "");
            if names_setting(&thing) && !tables::like().contains(&thing.to_lowercase()) && rest.get(i + 1).is_some() {
                let mut value = vec![];
                let mut j = i + 1;
                while j < rest.len() && !is_setting(&rest[j]) {
                    value.push(rest[j].clone());
                    j += 1;
                }
                later.push((thing.clone(), value.join(" ")));
                into_values.push(format!("{thing} {}", value.join(" ")));
                i = j;
                continue;
            }
            if after_value.contains(&rest[i]) {
                into_values.push(rest[i].clone());
                i += 1;
                continue;
            }
            named_words.push(rest[i].clone());
            i += 1;
        }
        words = named_words;
    }
    let mut all: Vec<String> = vec![name_word.clone().unwrap_or_else(|| name.to_string())];
    all.extend(words.iter().cloned());
    let base_at = all.iter().enumerate().position(|(i, w)| tables::like().contains(&w.to_lowercase()) && (i > 0 || all.len() > 1));
    if let Some(b) = base_at {
        if !given.has("like") {
            given.like = Some(all[b].to_lowercase());
        }
    }
    let name_words: Vec<&String> = all
        .iter()
        .enumerate()
        .filter(|(i, w)| match base_at {
            Some(b) => *i != b && !(jsr::test("^(like|base|theme)[:=]?$", "i", w) && *i + 1 == b) && !(*i > b && tables::like().contains(&w.to_lowercase())),
            None => true,
        })
        .map(|(_, w)| w)
        .collect();
    let fixed = jsr::replace("[^a-z0-9-]+", "g", &name_words.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("-").to_lowercase(), "-");
    let read = given.like != o.like || given.png != o.png || given.dials.iter().any(|(k, v)| o.get(k) != Some(v));
    let lines_for = |given: &Given| checked_new_lines(&inv.cwd, &format!("{EDITOR} new {}{}", quote_command_argument(&fixed), given.flag_line(d)), &fixed, given.like.as_deref(), &given.settings(d), given.png);
    let mut lines = lines_for(&given)?;
    let lost: Vec<String> = extended_from
        .iter()
        .map(|(k, _)| k.clone())
        .filter(|k| {
            let flag = jsr::replace_fn("[A-Z]", "g", k, |g| format!("-{}", g[0].unwrap().to_lowercase()));
            !lines.iter().any(|x| x.name.contains(&format!(" --{flag} ")))
        })
        .collect();
    if !lost.is_empty() {
        for k in &lost {
            let v = extended_from.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone()).unwrap();
            given.set(k, vec![v]);
        }
        lines = lines_for(&given)?;
    }
    let extra_text = if name_word.is_some() {
        let mut v = into_values.clone();
        v.extend(words.iter().cloned());
        v
    } else {
        extra.to_vec()
    };
    let message = match &name_option {
        Some(opt) if extra_text.concat().is_empty() => format!("{opt} is no option of new: the theme name is new's first word. Nothing was changed."),
        _ => format!(
            "new takes one theme name; \"{}\" is extra.{} For a base theme, use --like. Nothing was changed.",
            extra_text.join(" "),
            if read { " A value of more than one word goes in quotes." } else { "" }
        ),
    };
    for (thing, value) in &later {
        lines.push(if needs_part(thing) {
            Suggestion { name: format!("{P} how {}", quote_command_argument(&format!("{value} {thing}"))), reason: Some(format!("then this: new takes no {thing}, and set writes it on a part (--on)")) }
        } else {
            Suggestion {
                name: format!("{EDITOR} set {} {} {}", quote_command_argument(&fixed), quote_command_argument(thing), quote_command_argument(value)),
                reason: Some(format!("then this: new takes no {thing}; set gives it")),
            }
        });
    }
    Err(aerr(message, lines, "ERR_INVALID_ARGUMENT"))
}

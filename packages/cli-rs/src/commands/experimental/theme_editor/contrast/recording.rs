//! The contrast checks against what the JS CLI answered: every call of
//! `contrastProblems` that scripts/record-contrast.mjs recorded (each
//! built-in theme and none, made and edited by the editor's own commands),
//! with the project, the base theme, the settings and the resolved tokens
//! it read, must give the same problems, in the same order.

use super::super::cache::ThemeProject;
use super::super::compiler::Compiler;
use super::super::context::Ctx;
use super::super::types::{Resolved, Setting, ThemeData};
use super::ThemeProblem;
use crate::json::Value;
use indexmap::IndexMap;
use std::rc::Rc;

const RECORDING: &[u8] = include_bytes!("testdata/recording.json.deflate");

fn string_map(v: &Value) -> IndexMap<String, String> {
    v.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), super::super::jsv::string(Some(v)))).collect()).unwrap_or_default()
}

/// A mode's tokens from the ones before them and the recorded change.
fn apply(was: &IndexMap<String, String>, d: &Value) -> IndexMap<String, String> {
    let mut now = was.clone();
    for g in d["gone"].as_array().into_iter().flatten() {
        now.shift_remove(g.as_str().unwrap());
    }
    for (k, v) in d["changed"].as_object().into_iter().flatten() {
        now.insert(k.clone(), super::super::jsv::string(Some(v)));
    }
    if let Some(order) = d["order"].as_array() {
        now = order.iter().map(|k| (k.as_str().unwrap().to_string(), now[k.as_str().unwrap()].clone())).collect();
    }
    now
}

fn project_of(p: &Value, cwd: &std::path::Path) -> Rc<ThemeProject> {
    let census_states: IndexMap<String, Vec<String>> = p["censusStates"].as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), super::strs(v))).collect()).unwrap_or_default();
    let project = ThemeProject {
        cwd: cwd.to_path_buf(),
        core_dir: cwd.to_path_buf(),
        core_version: String::new(),
        core_key: String::new(),
        cache_dir: None,
        theme_file: cwd.join("no-core-theme.js"),
        docs: p["docs"].clone(),
        targets: std::cell::RefCell::new(p["targets"].as_array().cloned().unwrap_or_default()),
        census_states: std::cell::RefCell::new(census_states),
        token_defaults: Default::default(),
    };
    let _ = project.token_defaults.set(p["tokenDefaults"].as_object().cloned().unwrap_or_default());
    Rc::new(project)
}

fn problem_of(v: &Value) -> ThemeProblem {
    ThemeProblem { key: super::super::jsv::string(v.get("key")), text: super::super::jsv::string(v.get("text")), fix: v.get("fix").and_then(|f| f.as_str()).map(String::from), note: super::super::jsv::truthy(v.get("note")) }
}

/// Replays the calls of some themes (each theme's calls in the order made)
/// in a fresh project: the number of problems that matched, and the calls
/// that differ.
fn replay(doc: &Value, dir: &std::path::Path, themes: &[&str]) -> (usize, Vec<String>) {
    let p = &doc["project"];
    let project = project_of(p, dir);
    let types: IndexMap<String, String> = string_map(&p["types"]);
    let ctx = Ctx { project: project.clone(), parts: p["parts"].clone(), unchecked: None, unchecked_code: None, c: Compiler::from_types(types, &project, &p["parts"]), run: Default::default() };
    let problems: Vec<ThemeProblem> = doc["problems"].as_array().unwrap().iter().map(problem_of).collect();
    let bases = &doc["bases"];
    let mut last: std::collections::HashMap<String, Resolved> = Default::default();
    let mut failures = vec![];
    let mut matched = 0;
    for (i, call) in doc["calls"].as_array().unwrap().iter().enumerate() {
        let d = &call["data"];
        let name = super::super::jsv::string(d.get("name"));
        if !themes.contains(&name.as_str()) {
            continue;
        }
        let like = d.get("like").and_then(|l| l.as_str()).map(String::from);
        let base = &bases[like.as_deref().unwrap_or("none")];
        let was = last.get(&name).cloned().unwrap_or_else(|| Resolved { light: string_map(&base["light"]), dark: string_map(&base["dark"]), parts: Default::default() });
        let res = Resolved {
            light: apply(&was.light, &call["light"]),
            dark: apply(&was.dark, &call["dark"]),
            parts: if call["parts"].as_str() == Some("same") { was.parts.clone() } else { call["parts"].as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), string_map(v))).collect()).unwrap_or_default() },
        };
        last.insert(name.clone(), res.clone());
        let theme_dir = dir.join("themes").join(&name);
        let config = theme_dir.join("palette.config.json");
        match call["palette"].as_str() {
            Some("same") => {}
            Some(t) => {
                std::fs::create_dir_all(&theme_dir).unwrap();
                std::fs::write(&config, t).unwrap();
            }
            None => {
                let _ = std::fs::remove_file(&config);
            }
        }
        let data = ThemeData {
            name: name.clone(),
            like,
            mode: super::super::jsv::string(d.get("mode")),
            settings: d["settings"].as_array().unwrap().iter().map(|s| Setting::new(s.as_object().unwrap().clone())).collect(),
            ..Default::default()
        };
        let want: Vec<ThemeProblem> = call["out"].as_array().unwrap().iter().map(|n| problems[n.as_u64().unwrap() as usize].clone()).collect();
        match super::contrast_problems_on(&ctx, &data, &res, base) {
            Ok(got) if got == want => matched += got.len(),
            Ok(got) => {
                let first = (0..want.len().max(got.len())).find(|k| want.get(*k) != got.get(*k)).unwrap();
                failures.push(format!("call {i} ({name}, {} settings): {} problems, want {}; first difference at {first}:\n  want {:?}\n  got  {:?}", data.settings.len(), got.len(), want.len(), want.get(first), got.get(first)));
            }
            Err(e) => failures.push(format!("call {i} ({name}): failed: {e:?}")),
        }
    }
    (matched, failures)
}

#[test]
fn contrast_matches_the_recording() {
    let text = crate::zlib::inflate_raw(RECORDING, 16 << 20).expect("the recording inflates");
    let doc = crate::js::jsonparse::parse(std::str::from_utf8(&text).unwrap()).expect("the recording parses");
    let dir = std::env::temp_dir().join(format!("contrast-recording-{}", crate::host::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let calls = doc["calls"].as_array().unwrap();
    let mut themes: Vec<String> = vec![];
    for c in calls {
        let n = super::super::jsv::string(c["data"].get("name"));
        if !themes.contains(&n) {
            themes.push(n);
        }
    }
    // (The themes are independent: each thread replays some, in its own
    // project, as one command would.)
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(themes.len()).max(1);
    let results: Vec<(usize, Vec<String>)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|k| {
                let mine: Vec<&str> = themes.iter().skip(k).step_by(threads).map(|t| t.as_str()).collect();
                let (doc, dir) = (&doc, &dir);
                std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, move || replay(doc, dir, &mine)).unwrap()
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let _ = std::fs::remove_dir_all(&dir);
    let matched: usize = results.iter().map(|r| r.0).sum();
    let failures: Vec<String> = results.into_iter().flat_map(|r| r.1).collect();
    eprintln!("{} calls, {} problems matched", calls.len(), matched);
    assert!(matched > 0, "no problem was compared");
    assert!(failures.is_empty(), "{} of {} calls differ from the JS CLI:\n{}", failures.len(), calls.len(), failures.iter().take(12).cloned().collect::<Vec<_>>().join("\n"));
}

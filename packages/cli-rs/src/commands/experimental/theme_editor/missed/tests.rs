//! The missed list against the JS CLI: every call the recording holds
//! (scripts/missed-oracle.mjs) runs again here on the same input, in a copy
//! of the conformance suite's fixture, and its result must hash the same.
//!
//! It needs the suite's fixtures (conformance/setup.mjs), and the icon
//! package the bases import from the repository's themes; without the
//! fixtures it says so and passes. MISSED_LIMIT=<n> runs the first n calls;
//! MISSED_SHOW=<n> prints the first n differences. Run it in a release
//! build (`cargo test --release`), as the compile test says.

use super::super::compile::own_source::hex_of;
use super::super::compile::tests::{fixtures, gunzip, theme_data};
use super::super::types::{Resolved, Setting};
use crate::json::Value;
use indexmap::IndexMap;
use sha2::{Digest, Sha256};
use std::path::Path;

fn tokens(v: &Value) -> IndexMap<String, String> {
    v.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), super::super::compile::js::js_str(Some(v)))).collect()).unwrap_or_default()
}

/// A corpus theme's tokens: its base's, with what differs written over them.
pub(crate) fn over_base(base: &Value, diff: &Value) -> Resolved {
    let mode = |m: &str| {
        let mut t = tokens(&base[m]);
        for (k, v) in tokens(&diff[m]) {
            t.insert(k, v);
        }
        t
    };
    Resolved { light: mode("light"), dark: mode("dark"), parts: IndexMap::new() }
}

/// The icon package the bases import, from this checkout's themes, or from
/// the main checkout's when this is a worktree with no install of its own.
pub(crate) fn icon_package() -> Option<std::path::PathBuf> {
    let rel = "packages/themes/neutral/node_modules/lucide-react";
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if let Ok(p) = here.join(rel).canonicalize() {
        return Some(p);
    }
    let out = std::process::Command::new("git").arg("-C").arg(&here).args(["rev-parse", "--path-format=absolute", "--git-common-dir"]).output().ok()?;
    let common = std::path::PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    common.parent()?.join(rel).canonicalize().ok()
}

fn result_json(r: Result<Value, String>) -> Value {
    match r {
        Ok(v) => serde_json::json!({"out": v}),
        Err(e) => serde_json::json!({"error": e}),
    }
}

fn err_text(e: super::super::err::Fail) -> String {
    match e.astryx() {
        Some(a) => a.message.clone(),
        None => format!("{e:?}"),
    }
}

#[test]
fn missed_matches_the_recording() {
    let _one = super::super::compile::tests::FIXTURE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/experimental/theme_editor/missed/testdata/recording.json.gz");
    let doc: Value = serde_json::from_slice(&gunzip(&std::fs::read(&file).unwrap())).unwrap();
    let Some(fx) = fixtures() else {
        eprintln!("missed_matches_the_recording: no conformance fixtures (run conformance/setup.mjs); skipped");
        return;
    };
    let fixture = doc["fixture"].as_str().unwrap();
    let scratch = std::env::temp_dir().join(format!("missed-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let cwd = scratch.join(fixture);
    let st = std::process::Command::new("cp").arg("-a").arg(fx.join(fixture)).arg(&cwd).status().unwrap();
    assert!(st.success());
    // (The bases import an icon package the fixture leaves out: the oracle's
    // copy has it too, from the repository's own themes.)
    let lucide = icon_package().expect("the icon package the bases import (packages/themes/neutral/node_modules/lucide-react, after pnpm install)");
    let st = std::process::Command::new("cp").arg("-a").arg(&lucide).arg(cwd.join("node_modules/lucide-react")).status().unwrap();
    assert!(st.success());
    let ctx = super::super::context::context(&cwd).expect("the fixture's context");
    let blobs = doc["blobs"].as_object().unwrap();
    let blob = |k: &Value| -> Value { serde_json::from_str(blobs[k.as_str().unwrap()].as_str().unwrap()).unwrap() };
    let entries = doc["entries"].as_array().unwrap();
    let limit: usize = std::env::var("MISSED_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let show: usize = std::env::var("MISSED_SHOW").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
    let set_theme_settings = |v: &Value| {
        ctx.run.borrow_mut().theme_settings = v.as_array().map(|a| a.iter().map(|s| Setting::new(s.as_object().cloned().unwrap_or_default())).collect());
    };
    let steps_json = |data: &super::super::types::ThemeData, res: &Resolved, base: &Value| result_json(super::missed_steps(&ctx, data, res, base).map(|l| Value::Array(l.iter().map(|m| m.to_json()).collect())).map_err(err_text));
    let summary_json = |slug: &str, data: &super::super::types::ThemeData, res: &Resolved, prior: Option<(&super::super::types::ThemeData, &Resolved)>| result_json(super::missed_summary(&ctx, slug, data, res, prior).map(Value::Object).map_err(err_text));
    // A corpus theme's tokens, for the theme after it that takes it as the
    // prior one.
    let mut corpus_res: Vec<Option<Resolved>> = vec![];
    let (mut bad, mut shown, mut ran) = (0usize, 0usize, 0usize);

    for (i, e) in entries.iter().enumerate().take(limit) {
        let data = theme_data(&e["data"]);
        let result = match e.get("fn").and_then(|f| f.as_str()) {
            None => {
                let base = blob(&e["base"]);
                let res = over_base(&base, &e["diff"]);
                set_theme_settings(&e["themeSettings"]);
                let steps = steps_json(&data, &res, &base);
                let empty;
                let prior_data;
                let prior = match e.get("prior") {
                    Some(p) if p.get("empty").is_some() => {
                        empty = super::super::types::ThemeData { settings: vec![], ..theme_data(&e["data"]) };
                        Some((&empty, &res))
                    }
                    Some(p) => {
                        let k = p["entry"].as_u64().unwrap() as usize;
                        prior_data = theme_data(&entries[k]["data"]);
                        Some((&prior_data, corpus_res[k].as_ref().unwrap()))
                    }
                    None => None,
                };
                set_theme_settings(&e["themeSettings"]);
                let summary = (e.get("summary") != Some(&Value::Bool(false))).then(|| summary_json("brand", &data, &res, prior));
                corpus_res.resize(i, None);
                corpus_res.push(Some(res));
                match summary {
                    Some(summary) => serde_json::json!({"steps": steps, "summary": summary}),
                    None => serde_json::json!({"steps": steps}),
                }
            }
            Some(f) => {
                corpus_res.resize(i + 1, None);
                let res = Resolved { light: tokens(&blob(&e["res"]["light"])), dark: tokens(&blob(&e["res"]["dark"])), parts: IndexMap::new() };
                set_theme_settings(&e["themeSettings"]);
                if f == "missedSteps" {
                    steps_json(&data, &res, &blob(&e["base"]))
                } else {
                    // (A prior with no settings or no tokens counts every miss
                    // as new, as one with no settings does.)
                    let none = super::super::types::ThemeData { settings: vec![], ..theme_data(&e["data"]) };
                    let pd;
                    let pr;
                    let prior = match e.get("prior") {
                        None => None,
                        Some(p) if p["data"].is_null() || p["res"].is_null() => Some((&none, &res)),
                        Some(p) => {
                            pd = theme_data(&p["data"]);
                            pr = Resolved { light: tokens(&blob(&p["res"]["light"])), dark: tokens(&blob(&p["res"]["dark"])), parts: IndexMap::new() };
                            Some((&pd, &pr))
                        }
                    };
                    summary_json(e["slug"].as_str().unwrap_or("brand"), &data, &res, prior)
                }
            }
        };
        let text = crate::json::stringify(&result, 0);
        ran += 1;
        if hex_of(&Sha256::digest(text.as_bytes())) != e["expect"].as_str().unwrap() {
            bad += 1;
            if shown < show {
                shown += 1;
                eprintln!("call {i}: {}\n  want: {}\n  got:  {}", crate::json::stringify(&e["data"], 0), e.get("result").map(|r| crate::json::stringify(r, 0)).unwrap_or_else(|| "(hash only)".into()), text);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!("missed: {ran} calls, {bad} differ");
    assert_eq!(bad, 0, "{bad} of {ran} calls differ from the recording");
}

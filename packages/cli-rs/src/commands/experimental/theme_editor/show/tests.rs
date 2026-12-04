//! `show`'s pure pieces against the JS CLI: every call the recording holds
//! (scripts/show-oracle.mjs) runs again here on the same input, in a copy
//! of the conformance suite's fixture, and each piece's result must hash
//! the same:
//! colorsReport and unreachedParts on each theme, missedParts with their
//! lines on one in `missedEvery`, and the sheet's source (whole and each
//! section) on one in `sheetEvery`.
//!
//! It needs the suite's fixtures (conformance/setup.mjs) and the icon
//! package the bases import; without the fixtures it says so and passes.
//! A piece that reaches a path the clone does not run yet (a check of a
//! scoped line, say) is counted apart and named, never compared.
//! SHOW_LIMIT=<n> runs the first n themes; SHOW_SHOW=<n> prints the first n
//! differences. Run it in a release build (`cargo test --release`).

use super::super::compile::own_source::{hex_of, own_source_token_values};
use super::super::compile::tests::{fixtures, gunzip, theme_data, FIXTURE_LOCK};
use super::super::missed::tests::{icon_package, over_base};
use crate::json::{Map, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

fn err_text(e: super::super::err::Fail) -> String {
    match e.astryx() {
        Some(a) => a.message.clone(),
        None => format!("{e:?}"),
    }
}

fn result_json(r: Result<Value, String>) -> Value {
    match r {
        Ok(v) => serde_json::json!({"out": v}),
        Err(e) => serde_json::json!({"error": e}),
    }
}

fn sha(text: &str) -> String {
    hex_of(&Sha256::digest(text.as_bytes()))
}

#[test]
fn show_pieces_match_the_recording() {
    let _one = FIXTURE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/experimental/theme_editor/show/testdata/recording.json.gz");
    let doc: Value = serde_json::from_slice(&gunzip(&std::fs::read(&file).unwrap())).unwrap();
    let Some(fx) = fixtures() else {
        eprintln!("show_pieces_match_the_recording: no conformance fixtures (run conformance/setup.mjs); skipped");
        return;
    };
    let fixture = doc["fixture"].as_str().unwrap();
    let scratch = std::env::temp_dir().join(format!("show-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let cwd = scratch.join(fixture);
    assert!(std::process::Command::new("cp").arg("-a").arg(fx.join(fixture)).arg(&cwd).status().unwrap().success());
    let lucide = icon_package().expect("the icon package the bases import (packages/themes/neutral/node_modules/lucide-react, after pnpm install)");
    assert!(std::process::Command::new("cp").arg("-a").arg(&lucide).arg(cwd.join("node_modules/lucide-react")).status().unwrap().success());
    let ctx = super::super::context::context(&cwd).expect("the fixture's context");
    let blobs = doc["blobs"].as_object().unwrap();
    let blob = |k: &Value| -> Value { serde_json::from_str(blobs[k.as_str().unwrap()].as_str().unwrap()).unwrap() };
    let entries = doc["entries"].as_array().unwrap();
    let missed_every = doc["missedEvery"].as_u64().unwrap() as usize;
    let sheet_every = doc["sheetEvery"].as_u64().unwrap() as usize;
    let limit: usize = std::env::var("SHOW_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let show: usize = std::env::var("SHOW_SHOW").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
    let dir = cwd.join("themes").join("brand");
    let tokens = super::super::parts::token_defaults(&ctx.project);
    let groups = super::super::tables::showcase_groups();
    let (mut bad, mut shown, mut ran) = (0usize, 0usize, 0usize);
    let mut counts = [0usize; 4];
    let mut by_piece: std::collections::BTreeMap<String, usize> = Default::default();
    let mut not_cloned: std::collections::BTreeMap<String, usize> = Default::default();
    for (n, e) in entries.iter().enumerate().take(limit) {
        let data = theme_data(&e["data"]);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (f, text) in e.get("own").and_then(|o| o.as_object()).into_iter().flatten() {
            std::fs::write(dir.join(f), text.as_str().unwrap()).unwrap();
        }
        std::fs::write(dir.join("brand.settings.json"), format!("{}\n", crate::json::stringify(&e["data"], 2))).unwrap();
        let base = blob(&e["base"]);
        let res = over_base(&base, &e["diff"]);
        {
            let mut run = ctx.run.borrow_mut();
            run.keep_stops = None;
            run.keep_radii = None;
        }
        // (The oracle compiles each theme first, as it reads its tokens.)
        let _ = super::super::compile::compile_theme(&ctx, &mut data.clone(), &base);
        let mut rec = Map::new();
        let colors = (|| -> Result<Value, String> {
            let pal = super::super::palette::palette_mapping(&cwd, "brand", &data, &base, &tokens).map_err(err_text)?;
            let own = own_source_token_values(&cwd, "brand");
            let r = super::colors::colors_report(&pal, &data, Some(&res), "brand", &own);
            Ok(serde_json::json!({"vibrancy": r.vibrancy, "colors": r.colors, "colorNotes": r.color_notes, "colorProblems": r.color_problems}))
        })();
        rec.insert("colors".into(), result_json(colors));
        counts[0] += 1;
        rec.insert("unreached".into(), result_json(super::unreached::unreached_parts(&ctx, &data, &res, &base).map(|l| serde_json::json!(l)).map_err(err_text)));
        counts[1] += 1;
        if n % missed_every == 0 {
            ctx.run.borrow_mut().base = Some(base.clone());
            let missed = super::super::missed::missed_parts(&ctx, "brand", &data, &res, &base, false).map_err(err_text).map(|l| {
                Value::Array(
                    l.into_iter()
                        .map(|m| {
                            let mut o = Map::new();
                            o.insert("part".into(), Value::String(m.part));
                            if let Some(s) = m.state {
                                o.insert("state".into(), Value::String(s));
                            }
                            o.insert("why".into(), Value::String(m.why));
                            o.insert("line".into(), Value::String(m.line));
                            Value::Object(o)
                        })
                        .collect(),
                )
            });
            rec.insert("missed".into(), result_json(missed));
            counts[2] += 1;
        }
        if n % sheet_every == 0 {
            let mut sheets = Map::new();
            for g in std::iter::once(None).chain(groups.iter().map(|g| Some(g.as_str()))) {
                let r = super::sheet::sheet_source(&ctx, "brand", &data, g).map(|(s, _)| Value::String(sha(&s))).map_err(err_text);
                sheets.insert(g.unwrap_or("").to_string(), result_json(r));
            }
            rec.insert("sheet".into(), Value::Object(sheets));
            counts[3] += 1;
        }
        ran += 1;
        // A piece that reaches a path this clone does not run yet answers
        // nothing to compare: it is counted apart, by name.
        let unrun: Vec<&String> = rec.iter().filter(|(_, v)| v.get("error").and_then(|x| x.as_str()).is_some_and(|x| x.starts_with("NotCloned("))).map(|(k, _)| k).collect();
        for k in &unrun {
            *not_cloned.entry(k.to_string()).or_insert(0) += 1;
        }
        let differ: Vec<&String> = rec.iter().filter(|(k, v)| !unrun.contains(k) && e["expect"][k.as_str()].as_str() != Some(sha(&crate::json::stringify(v, 0)).as_str())).map(|(k, _)| k).collect();
        if !differ.is_empty() {
            bad += 1;
            for k in &differ {
                *by_piece.entry(k.to_string()).or_insert(0) += 1;
            }
            if shown < show {
                shown += 1;
                for k in differ {
                    eprintln!("theme {n} {k}: {}\n  want: {}\n  got:  {}", crate::json::stringify(&e["data"], 0), e.get("result").map(|r| crate::json::stringify(&r[k.as_str()], 0)).unwrap_or_else(|| "(hash only)".into()), crate::json::stringify(&rec[k.as_str()], 0));
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!("show: {ran} themes (colorsReport {}, unreachedParts {}, missedParts {}, sheet sources {}), {bad} differ {by_piece:?}, not cloned yet {not_cloned:?}", counts[0], counts[1], counts[2], counts[3]);
    assert_eq!(bad, 0, "{bad} of {ran} themes differ from the recording");
}

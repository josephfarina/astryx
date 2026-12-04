//! The checks of a theme's own source against the JS CLI: every source the
//! recording holds (scripts/own-source-oracle.mjs) is written again here
//! into a copy of the conformance suite's `app` fixture, with the theme's
//! files as the editor made them, and the parse error, the settings
//! problem and the refusal of its values must be the JS's; so must the
//! answer for every part style key.
//!
//! It needs the suite's fixtures (conformance/setup.mjs); without them it
//! says so and passes. OWN_SOURCE_SHOW=<n> prints the first n differences.
//! Run it in a release build.

use super::compile::tests::{fixtures, gunzip};
use super::err::Fail;
use crate::json::Value;
use std::path::Path;

fn error_json(e: &Fail) -> Value {
    match e {
        Fail::A(a) => serde_json::json!({"message": a.message, "suggestions": a.suggestions.iter().map(|s| serde_json::json!({"name": s.name, "reason": s.reason})).collect::<Vec<_>>(), "code": a.code}),
        Fail::NotCloned(w) => serde_json::json!({"notCloned": w}),
    }
}

#[test]
fn own_source_matches_the_recording() {
    let _one = super::compile::tests::FIXTURE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/experimental/theme_editor/testdata/own-source.json.gz");
    let doc: Value = serde_json::from_slice(&gunzip(&std::fs::read(&file).unwrap())).unwrap();
    let show: usize = std::env::var("OWN_SOURCE_SHOW").ok().and_then(|v| v.parse().ok()).unwrap_or(5);
    let (mut bad, mut shown) = (0usize, 0usize);
    // The style keys need no project.
    for (i, k) in doc["keys"].as_array().unwrap().iter().enumerate() {
        let kind = match k["kind"].as_str().unwrap() {
            "style" => super::style_keys::PartBlock::Style,
            "mode" => super::style_keys::PartBlock::Mode,
            _ => super::style_keys::PartBlock::Pseudo,
        };
        let got = match super::style_keys::part_key_problem(k["key"].as_str().unwrap(), &k["value"], kind) {
            Ok(Some(s)) => Value::String(s),
            Ok(None) => Value::Null,
            Err(e) => error_json(&e),
        };
        if got != k["answer"] {
            bad += 1;
            if shown < show {
                shown += 1;
                eprintln!("key {i}: {:?} ({})\n  want: {}\n  got:  {}", k["key"], k["kind"], k["answer"], got);
            }
        }
    }
    let Some(fx) = fixtures() else {
        eprintln!("own_source_matches_the_recording: no conformance fixtures (run conformance/setup.mjs); keys only");
        assert_eq!(bad, 0, "{bad} keys differ from the recording");
        return;
    };
    let fixture = doc["fixture"].as_str().unwrap();
    let scratch = std::env::temp_dir().join(format!("own-source-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let cwd = scratch.join(fixture);
    assert!(std::process::Command::new("cp").arg("-a").arg(fx.join(fixture)).arg(&cwd).status().unwrap().success());
    let dir = cwd.join("themes/brand");
    let files = doc["files"].as_object().unwrap();
    for (f, text) in files {
        let p = dir.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text.as_str().unwrap()).unwrap();
    }
    let ctx = super::context::context(&cwd).expect("the fixture's context");
    let entries = doc["entries"].as_array().unwrap();
    for e in entries {
        for f in std::fs::read_dir(&dir).unwrap().flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            if f.path().is_file() && !files.contains_key(&name) {
                let _ = std::fs::remove_file(f.path());
            }
        }
        std::fs::write(dir.join("brand.theme.ts"), e["source"].as_str().unwrap()).unwrap();
        for (f, text) in e["beside"].as_object().cloned().unwrap_or_default() {
            std::fs::write(dir.join(f), text.as_str().unwrap()).unwrap();
        }
        let parse = super::own_check::theme_source_parse_error(&cwd, "brand");
        let problem = if parse.is_some() { None } else { super::own_check::theme_source_problem(&cwd, "brand") };
        let refusal = if parse.is_some() || problem.is_some() {
            Value::Null
        } else {
            let data = super::settings::load_theme(&cwd, "brand").expect("the theme's settings");
            match super::own_tokens::refuse_own_token_values(&ctx, "brand", &data) {
                Ok(()) => Value::Null,
                Err(x) => error_json(&x),
            }
        };
        let got = serde_json::json!({
            "parse": parse,
            "problem": problem.map(|(p, f)| serde_json::json!({"problem": p, "fix": f})),
            "refusal": refusal,
        });
        let want = serde_json::json!({"parse": e["parse"], "problem": e["problem"], "refusal": e["refusal"]});
        if got != want {
            bad += 1;
            if shown < show {
                shown += 1;
                eprintln!("source {:?}\n  want: {}\n  got:  {}", e["name"], crate::json::stringify(&want, 0), crate::json::stringify(&got, 0));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!("own_source: {} sources, {} keys, {bad} differ", entries.len(), doc["keys"].as_array().unwrap().len());
    assert_eq!(bad, 0, "{bad} answers differ from the recording");
}

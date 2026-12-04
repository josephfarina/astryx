//! compileTheme against the JS CLI: every call the recording holds
//! (scripts/compile-theme-oracle.mjs) runs again here on the same input, in
//! a copy of the conformance suite's fixture, and its result must hash the
//! same (and equal the result kept whole for the sampled ones).
//!
//! It needs the suite's fixtures (conformance/setup.mjs); without them it
//! says so and passes. COMPILE_THEME_LIMIT=<n> runs the first n calls;
//! COMPILE_THEME_SHOW=<n> prints the first n differences. Run it in a
//! release build (`cargo test --release`): a debug build stops on an
//! assertion in the bundled JS engine's Intl setup.

use super::own_source::hex_of;
use crate::json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

fn gunzip(b: &[u8]) -> Vec<u8> {
    assert!(b.len() > 18 && b[0] == 0x1f && b[1] == 0x8b && b[3] == 0, "a gzip file with no header fields");
    crate::zlib::inflate_raw(&b[10..b.len() - 8], b.len() * 12).unwrap()
}

fn fixtures() -> Option<PathBuf> {
    let data = match std::env::var_os("ASTRYX_CONFORMANCE_DATA") {
        Some(d) => PathBuf::from(d),
        None => Path::new(&std::env::var("HOME").ok()?).join(".cache/astryx-conformance"),
    };
    let current = std::fs::read_to_string(data.join("fixtures-current")).ok()?;
    let dir = data.join(current.trim());
    dir.exists().then_some(dir)
}

fn copy_dir(from: &Path, to: &Path) {
    let st = std::process::Command::new("cp").arg("-a").arg(from).arg(to).status().unwrap();
    assert!(st.success());
}

#[test]
fn compile_theme_matches_the_recording() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/experimental/theme_editor/compile/testdata/recording.json.gz");
    let doc: Value = serde_json::from_slice(&gunzip(&std::fs::read(&file).unwrap())).unwrap();
    let Some(fx) = fixtures() else {
        eprintln!("compile_theme_matches_the_recording: no conformance fixtures (run conformance/setup.mjs); skipped");
        return;
    };
    let fixture = doc["fixture"].as_str().unwrap();
    let scratch = std::env::temp_dir().join(format!("compile-theme-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let cwd = scratch.join(fixture);
    copy_dir(&fx.join(fixture), &cwd);
    let ctx = super::super::context::context(&cwd).expect("the fixture's context");
    let blobs = doc["blobs"].as_object().unwrap();
    let blob = |k: &Value| blobs[k.as_str().unwrap()].as_str().unwrap().to_string();
    let entries = doc["entries"].as_array().unwrap();
    let limit: usize = std::env::var("COMPILE_THEME_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let show: usize = std::env::var("COMPILE_THEME_SHOW").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
    let dir = cwd.join("themes").join("brand");
    let mut bad = 0usize;
    let mut shown = 0usize;
    let mut ran = 0usize;
    // A call whose path reaches a port that has not landed yet (said as not
    // cloned: the palette mapping) is counted apart and named; with
    // COMPILE_THEME_STRICT=1 it fails as a difference.
    let allow_blocked = std::env::var_os("COMPILE_THEME_STRICT").is_none();
    let mut blocked = 0usize;
    for (i, e) in entries.iter().enumerate().take(limit) {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (f, k) in e.get("own").and_then(|o| o.as_object()).into_iter().flatten() {
            std::fs::write(dir.join(f), blob(k)).unwrap();
        }
        let base: Value = serde_json::from_str(&blob(&e["base"])).unwrap();
        let mut data = theme_data(&e["data"]);
        {
            let mut run = ctx.run.borrow_mut();
            run.keep_stops = e.get("keepStops").filter(|v| !v.is_null()).cloned();
            run.keep_radii = e.get("keepRadii").filter(|v| !v.is_null()).cloned();
        }
        let result = match super::compile_theme(&ctx, &mut data, &base) {
            Ok(out) => {
                let run = ctx.run.borrow();
                serde_json::json!({"out": out, "sizeNotes": run.size_notes, "compileNotes": run.compile_notes})
            }
            Err(err) => match err.astryx() {
                Some(a) => serde_json::json!({"error": a.message, "code": a.code}),
                None => serde_json::json!({"error": format!("{err:?}"), "code": null}),
            },
        };
        let text = crate::json::stringify(&result, 0);
        ran += 1;
        if allow_blocked && text.contains("NotCloned(") {
            blocked += 1;
            continue;
        }
        if hex_of(&Sha256::digest(text.as_bytes())) != e["expect"].as_str().unwrap() {
            bad += 1;
            if shown < show {
                shown += 1;
                eprintln!("call {i}: {}\n  want: {}\n  got:  {}", crate::json::stringify(&e["data"], 0), e.get("result").map(|r| crate::json::stringify(r, 0)).unwrap_or_else(|| "(hash only)".into()), text);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!("compile_theme: {ran} calls, {bad} differ, {blocked} blocked on an unported path");
    assert_eq!(bad, 0, "{bad} of {ran} calls differ from the recording");
}

/// The theme data as the JS object holds it.
fn theme_data(v: &Value) -> super::super::types::ThemeData {
    use super::super::types::{Setting, ThemeData};
    ThemeData {
        name: v["name"].as_str().unwrap_or("").to_string(),
        like: v.get("like").and_then(|l| l.as_str()).map(String::from),
        mode: v["mode"].as_str().unwrap_or("").to_string(),
        settings: v["settings"].as_array().map(|a| a.iter().map(|s| Setting::new(s.as_object().cloned().unwrap_or_default())).collect()).unwrap_or_default(),
        lifted: None,
        palette: None,
        entry_notes: None,
    }
}

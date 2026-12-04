//! The checks of a part property and a part scope against the JS CLI: every
//! call the recording holds (scripts/check-part-oracle.mjs) runs again here
//! through `check_setting` on the same input, in a copy of the conformance
//! suite's `large` fixture, and its answer (the setting, or the refusal's
//! code, message and suggestions) must be the same.
//!
//! It needs the suite's fixtures (conformance/setup.mjs) and the icon
//! package the bases import; without the fixtures it says so and passes.
//! CHECK_PART_LIMIT=<n> runs the first n calls; CHECK_PART_SHOW=<n> prints
//! the first n differences. Run it in a release build.

use super::check::{check_setting, Flags};
use super::compile::tests::{fixtures, gunzip, theme_data};
use super::err::Fail;
use crate::json::Value;
use std::path::Path;

fn flags_of(v: &Value) -> Flags {
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(String::from);
    let b = |k: &str| v.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
    Flags { on: s("on"), when: s("when"), state: s("state"), mode: s("mode"), only: b("only"), sides: b("sides"), saved: b("saved") }
}

/// The icon package the bases import, from this checkout's themes, or from
/// the main checkout's when this is a worktree with no install of its own.
fn icon_package() -> Option<std::path::PathBuf> {
    let rel = "packages/themes/neutral/node_modules/lucide-react";
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if let Ok(p) = here.join(rel).canonicalize() {
        return Some(p);
    }
    let out = std::process::Command::new("git").arg("-C").arg(&here).args(["rev-parse", "--path-format=absolute", "--git-common-dir"]).output().ok()?;
    let common = std::path::PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    common.parent()?.join(rel).canonicalize().ok()
}

#[test]
fn check_part_matches_the_recording() {
    let _one = super::compile::tests::FIXTURE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/experimental/theme_editor/testdata/check-part.json.gz");
    let doc: Value = serde_json::from_slice(&gunzip(&std::fs::read(&file).unwrap())).unwrap();
    let Some(fx) = fixtures() else {
        eprintln!("check_part_matches_the_recording: no conformance fixtures (run conformance/setup.mjs); skipped");
        return;
    };
    let fixture = doc["fixture"].as_str().unwrap();
    let scratch = std::env::temp_dir().join(format!("check-part-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let cwd = scratch.join(fixture);
    assert!(std::process::Command::new("cp").arg("-a").arg(fx.join(fixture)).arg(&cwd).status().unwrap().success());
    let lucide = icon_package().expect("the icon package the bases import (packages/themes/neutral/node_modules/lucide-react, after pnpm install)");
    assert!(std::process::Command::new("cp").arg("-a").arg(&lucide).arg(cwd.join("node_modules/lucide-react")).status().unwrap().success());
    let ctx = super::context::context(&cwd).expect("the fixture's context");
    let limit: usize = std::env::var("CHECK_PART_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let show: usize = std::env::var("CHECK_PART_SHOW").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
    let (mut bad, mut shown, mut ran, mut not_cloned) = (0usize, 0usize, 0usize, 0usize);
    let mut why: std::collections::BTreeMap<String, usize> = Default::default();
    for (i, e) in doc["entries"].as_array().unwrap().iter().enumerate().take(limit) {
        let data = theme_data(&e["data"]);
        let got = match check_setting(&ctx, "brand", &data, e["thing"].as_str().unwrap(), e["value"].as_str(), &flags_of(&e["flags"]), e["unset"].as_bool().unwrap_or(false)) {
            Ok(m) => serde_json::json!({"out": Value::Object(m)}),
            Err(Fail::A(a)) => serde_json::json!({"error": {"code": a.code, "message": a.message, "suggestions": a.suggestions.iter().map(|s| serde_json::json!({"name": s.name, "reason": s.reason})).collect::<Vec<_>>()}}),
            Err(Fail::NotCloned(w)) => {
                not_cloned += 1;
                *why.entry(w.clone()).or_default() += 1;
                serde_json::json!({"notCloned": w})
            }
        };
        ran += 1;
        let (want, have) = (crate::json::stringify(&e["result"], 0), crate::json::stringify(&got, 0));
        if want != have {
            bad += 1;
            if shown < show && got.get("notCloned").is_none() {
                shown += 1;
                eprintln!("call {i}: {} {:?} {}\n  want: {want}\n  got:  {have}", e["thing"], e["value"], crate::json::stringify(&e["flags"], 0));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    for (w, n) in &why {
        eprintln!("  not cloned {n}: {w}");
    }
    eprintln!("check_part: {ran} calls, {bad} differ ({not_cloned} not cloned)");
    // A call that reaches a check not cloned yet is set aside, counted and
    // named above (as show's recording test sets them aside); every other
    // call must answer as the JS did.
    assert_eq!(bad - not_cloned, 0, "{} of {ran} calls differ from the recording", bad - not_cloned);
}

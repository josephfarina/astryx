//! The writers against the JS editor's own output: the recording that
//! scripts/record-theme-writer.mjs makes (testdata/writer.json.gz), each
//! call with the inputs the editor gave it and what it wrote.

use super::super::types::{Setting, ThemeData};
use crate::json::Value;
use std::path::{Path, PathBuf};

/// The recording, with each `@blob:<n>` read back as its text and each
/// `@json:<n>` as its value. A text is kept whole, or as `{b, d}`: the
/// edit `d` of text `b` (a number n > 0 keeps the next n lines, -n drops
/// them, a string is a new line).
pub struct Recording {
    pub v: Value,
}

fn gunzip(bytes: &[u8]) -> Vec<u8> {
    assert!(bytes.len() > 18 && bytes[0] == 0x1f && bytes[1] == 0x8b && bytes[2] == 8, "not a gzip file");
    assert_eq!(bytes[3], 0, "a gzip header with optional fields");
    crate::zlib::inflate_raw(&bytes[10..bytes.len() - 8], bytes.len() * 8).expect("inflate")
}

fn texts(blobs: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for b in blobs {
        match b {
            Value::String(s) => out.push(s.clone()),
            Value::Object(e) => {
                let prev = out[e["b"].as_u64().unwrap() as usize].clone();
                let ops = e["d"].as_array().unwrap();
                let base: Vec<&str> = prev.split('\n').collect();
                let mut lines: Vec<String> = vec![];
                let mut at = 0usize;
                for op in ops {
                    match op {
                        Value::String(l) => lines.push(l.clone()),
                        Value::Number(n) => {
                            let n = n.as_i64().unwrap();
                            if n > 0 {
                                lines.extend(base[at..at + n as usize].iter().map(|s| s.to_string()));
                                at += n as usize;
                            } else {
                                at += (-n) as usize;
                            }
                        }
                        _ => panic!("a bad edit"),
                    }
                }
                out.push(lines.join("\n"));
            }
            _ => panic!("a bad text"),
        }
    }
    out
}

fn resolve(v: &Value, texts: &[String]) -> Value {
    match v {
        Value::String(s) => {
            if let Some(n) = s.strip_prefix("@blob:") {
                Value::String(texts[n.parse::<usize>().unwrap()].clone())
            } else if let Some(n) = s.strip_prefix("@json:") {
                serde_json::from_str(&texts[n.parse::<usize>().unwrap()]).unwrap()
            } else {
                v.clone()
            }
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| resolve(x, texts)).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), resolve(x, texts))).collect()),
        _ => v.clone(),
    }
}

pub fn recording() -> Recording {
    let raw = gunzip(include_bytes!("testdata/writer.json.gz"));
    let v: Value = serde_json::from_slice(&raw).unwrap();
    let t = texts(v["blobs"].as_array().unwrap());
    let mut m = v.as_object().unwrap().clone();
    m.remove("blobs");
    Recording { v: resolve(&Value::Object(m), &t) }
}

/// A theme's settings as the recording holds them.
pub fn theme_data(d: &Value) -> ThemeData {
    ThemeData {
        name: d["name"].as_str().unwrap_or_default().to_string(),
        like: d.get("like").and_then(|v| v.as_str()).map(String::from),
        mode: d.get("mode").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
        settings: d["settings"].as_array().map(|a| a.iter().map(|s| Setting::new(s.as_object().cloned().unwrap_or_default())).collect()).unwrap_or_default(),
        lifted: d.get("lifted").and_then(|v| v.as_array()).map(|a| a.iter().map(|x| x.as_str().unwrap_or_default().to_string()).collect()),
        palette: d.get("palette").and_then(|v| v.as_str()).map(String::from),
        ..Default::default()
    }
}

/// A fresh, empty folder for one test.
pub fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("astryx-writer-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(&dir).unwrap()
}

/// Write `files` (path from `root` to text) under `root`.
pub fn write_files(root: &Path, files: &Value) {
    for (p, text) in files.as_object().into_iter().flatten() {
        let f = root.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, text.as_str().unwrap()).unwrap();
    }
}

/// The first line two texts differ on, for a failure's message.
pub fn first_difference(want: &str, got: &str) -> String {
    for (i, (a, b)) in want.split('\n').zip(got.split('\n')).enumerate() {
        if a != b {
            return format!("line {}:\n  want: {a}\n  got:  {b}", i + 1);
        }
    }
    format!("lengths differ: want {} lines, got {}", want.split('\n').count(), got.split('\n').count())
}

#[test]
fn settings_source_matches_the_editor() {
    let rec = recording();
    let cases = rec.v["settingsSource"].as_array().unwrap();
    assert!(cases.len() >= 10, "the recording holds {} modules", cases.len());
    let root = scratch("settings-source");
    let mut failures = vec![];
    for (i, c) in cases.iter().enumerate() {
        let slug = c["slug"].as_str().unwrap();
        let data = theme_data(&c["data"]);
        let cwd = root.join(format!("case-{i}"));
        if c["cwd"].as_bool() == Some(true) {
            std::fs::create_dir_all(&cwd).unwrap();
            std::fs::write(cwd.join("package.json"), "{}\n").unwrap();
            if let Some(ts) = c["themeTs"].as_str() {
                let f = cwd.join("themes").join(slug).join(format!("{slug}.theme.ts"));
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                std::fs::write(f, ts).unwrap();
            }
            if let (Some(like), Some(version)) = (data.like.as_deref(), c["baseVersion"].as_str()) {
                let pkg = cwd.join("node_modules/@astryxdesign").join(format!("theme-{like}"));
                std::fs::create_dir_all(&pkg).unwrap();
                let manifest = serde_json::json!({"name": format!("@astryxdesign/theme-{like}"), "version": version, "type": "module", "exports": {"./built": "./built.js"}});
                std::fs::write(pkg.join("package.json"), manifest.to_string()).unwrap();
                std::fs::write(pkg.join("built.js"), "export {};\n").unwrap();
            }
        }
        let at = if c["cwd"].as_bool() == Some(true) { cwd.clone() } else { PathBuf::new() };
        let base_parts = c.get("baseParts").filter(|v| !v.is_null());
        let want = c["out"].as_str().unwrap();
        match super::settings_source(slug, &data, &c["theme"], &c["pal"], &at, base_parts) {
            Ok(got) if got == want => {}
            Ok(got) => failures.push(format!("case {i} ({slug}): {}", first_difference(want, &got))),
            Err(e) => failures.push(format!("case {i} ({slug}): failed: {e:?}")),
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(failures.is_empty(), "{} of {} modules differ:\n{}", failures.len(), cases.len(), failures.iter().take(10).cloned().collect::<Vec<_>>().join("\n"));
}

/// A copy of the conformance app fixture, as the recorder makes it: its
/// packages linked, the base theme packages the recording holds beside it.
/// None when the fixtures are not built.
pub fn app_project(root: &Path, bases: &Value) -> Option<PathBuf> {
    let app = crate::recorded::current_fixtures()?.join("app");
    let cwd = root.join("project");
    std::fs::create_dir_all(cwd.join("node_modules")).unwrap();
    std::fs::copy(app.join("package.json"), cwd.join("package.json")).unwrap();
    for e in std::fs::read_dir(app.join("node_modules")).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if n.starts_with('.') {
            continue;
        }
        if n.starts_with('@') {
            std::fs::create_dir_all(cwd.join("node_modules").join(&n)).unwrap();
            for m in std::fs::read_dir(e.path()).unwrap().flatten() {
                std::os::unix::fs::symlink(m.path(), cwd.join("node_modules").join(&n).join(m.file_name())).unwrap();
            }
        } else {
            std::os::unix::fs::symlink(e.path(), cwd.join("node_modules").join(&n)).unwrap();
        }
    }
    write_files(&cwd, bases);
    Some(cwd)
}

/// Every file under `dir`, by its path from `cwd`, less what `skip` names.
pub fn files_under(cwd: &Path, dir: &Path, skip: &dyn Fn(&str) -> bool) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    fn walk(cwd: &Path, d: &Path, skip: &dyn Fn(&str) -> bool, out: &mut std::collections::BTreeMap<String, String>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(cwd, &p, skip, out);
            } else {
                let rel = p.strip_prefix(cwd).unwrap().to_string_lossy().to_string();
                if !skip(&rel) {
                    out.insert(rel, std::fs::read_to_string(&p).unwrap_or_default());
                }
            }
        }
    }
    walk(cwd, dir, skip, &mut out);
    out
}

fn as_map(v: &Value) -> std::collections::BTreeMap<String, String> {
    v.as_object().into_iter().flatten().map(|(k, x)| (k.clone(), x.as_str().unwrap_or_default().to_string())).collect()
}

/// What two folders' files differ in, for a failure's message.
pub fn folder_difference(want: &std::collections::BTreeMap<String, String>, got: &std::collections::BTreeMap<String, String>) -> Option<String> {
    for (p, w) in want {
        match got.get(p) {
            None => return Some(format!("{p} is missing")),
            Some(g) if g != w => return Some(format!("{p}: {}", first_difference(w, g))),
            _ => {}
        }
    }
    got.keys().find(|p| !want.contains_key(*p)).map(|p| format!("{p} was written, and the JS writes none"))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().map(|x| x.as_str().unwrap_or_default().to_string()).collect()
}

#[test]
fn run_build_matches_the_editor() {
    let rec = recording();
    let cases = rec.v["runBuild"].as_array().unwrap();
    assert!(cases.len() >= 10, "the recording holds {} builds", cases.len());
    let root = scratch("run-build");
    let Some(cwd) = app_project(&root, &rec.v["bases"]) else {
        eprintln!("skipped: the conformance fixtures are not built (conformance/setup.mjs)");
        return;
    };
    let skip = |p: &str| super::super::jsr::test(r"\.(png|html)$|\.(settings|history|pictures)\.json$|palette\.config\.json$|\.receipt\.json$", "", p);
    let mut failures = vec![];
    for (i, c) in cases.iter().enumerate() {
        let slug = c["slug"].as_str().unwrap();
        let _ = std::fs::remove_dir_all(cwd.join("themes"));
        write_files(&cwd, &c["before"]);
        let mode = c["mode"].as_str().unwrap_or_default();
        let result = super::build::build_theme_source(&cwd, slug, super::build::one_color_mode(mode));
        let got = files_under(&cwd, &cwd.join("themes").join(slug), &skip);
        let want = as_map(&c["after"]);
        let why = match (&result, c["error"].as_str()) {
            (Ok(r), None) => folder_difference(&want, &got).or_else(|| {
                let (w, n) = (strings(&r["data"]["warnings"]), strings(&r["data"]["notices"]));
                (w != strings(&c["warnings"]) || n != strings(&c["notices"])).then(|| format!("warnings {w:?} notices {n:?}, want {:?} {:?}", c["warnings"], c["notices"]))
            }),
            (Err(e), Some(m)) => {
                let got_m = e.astryx().map(|a| a.message.clone()).unwrap_or_else(|| format!("{e:?}"));
                (got_m != m).then(|| format!("refused with {got_m:?}, want {m:?}")).or_else(|| folder_difference(&want, &got))
            }
            (Ok(_), Some(m)) => Some(format!("built, and the JS refused: {m}")),
            (Err(e), None) => Some(format!("refused: {e:?}")),
        };
        if let Some(w) = why {
            failures.push(format!("case {i} ({slug}): {w}"));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(failures.is_empty(), "{} of {} builds differ:\n{}", failures.len(), cases.len(), failures.iter().take(10).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn app_copy_matches_the_editor() {
    let rec = recording();
    let cases = rec.v["appCopy"].as_array().unwrap();
    assert!(cases.len() >= 10, "the recording holds {} copies", cases.len());
    let root = scratch("app-copy");
    let Some(cwd) = app_project(&root, &rec.v["bases"]) else {
        eprintln!("skipped: the conformance fixtures are not built (conformance/setup.mjs)");
        return;
    };
    let mut failures = vec![];
    for (i, c) in cases.iter().enumerate() {
        let slug = c["slug"].as_str().unwrap();
        let _ = std::fs::remove_dir_all(cwd.join("themes"));
        let _ = std::fs::remove_dir_all(cwd.join("src"));
        write_files(&cwd, &c["inputs"]);
        let fonts: Option<Vec<String>> = c["fontsCss"].as_array().map(|a| a.iter().map(|x| x.as_str().unwrap_or_default().to_string()).collect());
        let got_dir = super::app_copy::write_app_copy_at(&cwd, slug, fonts.as_deref());
        let got_rel = got_dir.map(|d| d.strip_prefix(&cwd).unwrap().to_string_lossy().to_string());
        let got = files_under(&cwd, &cwd.join("src/themes").join(slug), &|_| false);
        let why = if got_rel.as_deref() != c["result"].as_str() {
            Some(format!("wrote to {got_rel:?}, want {:?}", c["result"]))
        } else {
            folder_difference(&as_map(&c["outputs"]), &got)
        };
        if let Some(w) = why {
            failures.push(format!("case {i} ({slug}): {w}"));
        }
        let _ = super::app_copy::take_first_app_copy(&cwd, slug);
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(failures.is_empty(), "{} of {} copies differ:\n{}", failures.len(), cases.len(), failures.iter().take(10).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn copy_fonts_css_matches_the_editor() {
    let rec = recording();
    let cases = rec.v["fonts"].as_array().cloned().unwrap_or_default();
    assert!(cases.len() >= 10, "the recording holds {} font lists", cases.len());
    let root = scratch("fonts");
    let Some(cwd) = app_project(&root, &rec.v["bases"]) else {
        eprintln!("skipped: the conformance fixtures are not built (conformance/setup.mjs)");
        return;
    };
    let mut failures = vec![];
    for (i, c) in cases.iter().enumerate() {
        let slug = c["slug"].as_str().unwrap();
        let data = theme_data(&c["data"]);
        let _ = std::fs::remove_dir_all(cwd.join("themes"));
        if let Some(css) = c["css"].as_str() {
            let f = cwd.join("themes").join(slug).join(format!("{slug}.css"));
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, css).unwrap();
        }
        let want = strings(&c["out"]);
        match super::fonts::copy_fonts_css_at(&cwd, slug, &data) {
            Ok(got) if got == want => {}
            Ok(got) => failures.push(format!("case {i} ({slug}): {got:?}, want {want:?}")),
            Err(e) => failures.push(format!("case {i} ({slug}): failed: {e:?}")),
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(failures.is_empty(), "{} of {} font lists differ:\n{}", failures.len(), cases.len(), failures.iter().take(10).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn font_notes_match_the_editor() {
    let rec = recording();
    let cases = rec.v["fontNotes"].as_array().cloned().unwrap_or_default();
    assert!(cases.len() >= 10, "the recording holds {} font notes", cases.len());
    let root = scratch("font-notes");
    let Some(cwd) = app_project(&root, &rec.v["bases"]) else {
        eprintln!("skipped: the conformance fixtures are not built (conformance/setup.mjs)");
        return;
    };
    let mut failures = vec![];
    for (i, c) in cases.iter().enumerate() {
        let data = theme_data(&c["data"]);
        let slug = data.name.clone();
        let _ = std::fs::remove_dir_all(cwd.join("themes"));
        let dir = cwd.join("themes").join(&slug);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(css) = c["css"].as_str() {
            std::fs::write(dir.join(format!("{slug}.css")), css).unwrap();
        }
        if let Some(ts) = c["themeTs"].as_str() {
            std::fs::write(dir.join(format!("{slug}.theme.ts")), ts).unwrap();
        }
        let want = strings(&c["out"]);
        match super::font_notes::font_notes_at(&cwd, &data) {
            Ok(got) if got == want => {}
            Ok(got) => failures.push(format!("case {i} ({slug}):\n  got  {got:?}\n  want {want:?}")),
            Err(e) => failures.push(format!("case {i} ({slug}): failed: {e:?}")),
        }
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(failures.is_empty(), "{} of {} font notes differ:\n{}", failures.len(), cases.len(), failures.iter().take(8).cloned().collect::<Vec<_>>().join("\n"));
}

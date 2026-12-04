//! Reading a recording of `scripts/palette-oracle.mjs`: raw DEFLATE JSON
//! lines, each `{f, in, out}` or `{f, in, err}`. A long value is kept as
//! `{sha256, length}` of its JSON; it matches a value whose JSON hashes so.

use crate::json::{self, Value};
use sha2::{Digest, Sha256};

/// The lines of a recording; `PALETTE_ORACLE_FULL=<dir>` reads the whole
/// values `palette-oracle.mjs --full <dir>` wrote there (`<name>.jsonl`)
/// instead, to show a difference in full.
pub fn lines(bytes: &[u8], name: &str) -> Vec<Value> {
    let text = match std::env::var("PALETTE_ORACLE_FULL") {
        Ok(dir) => std::fs::read_to_string(std::path::Path::new(&dir).join(format!("{name}.jsonl"))).expect("full recording reads"),
        Err(_) => String::from_utf8(crate::zlib::inflate_raw(bytes, bytes.len() * 12).expect("recording inflates")).expect("recording is UTF-8"),
    };
    text.lines().filter(|l| !l.is_empty()).map(|l| crate::js::jsonparse::parse(l).expect("recording line parses")).collect()
}

fn is_hash(v: &Value) -> Option<&str> {
    let m = v.as_object()?;
    if m.len() == 2 && m.contains_key("length") {
        m.get("sha256")?.as_str()
    } else {
        None
    }
}

/// Whether `got` is the recorded `want`, as `JSON.stringify` writes both;
/// a value kept as its hash, at any depth, matches what hashes so.
pub fn same(want: &Value, got: &Value) -> bool {
    if let Some(h) = is_hash(want) {
        let d = Sha256::digest(json::stringify(got, 0).as_bytes());
        return d.iter().map(|b| format!("{b:02x}")).collect::<String>() == h;
    }
    match (want, got) {
        (Value::Object(w), Value::Object(g)) => {
            let g = json::js_json_value(&Value::Object(g.clone())).unwrap_or(Value::Null);
            let g = g.as_object().cloned().unwrap_or_default();
            w.len() == g.len() && w.iter().zip(g.iter()).all(|((wk, wv), (gk, gv))| wk == gk && same(wv, gv))
        }
        (Value::Array(w), Value::Array(g)) => w.len() == g.len() && w.iter().zip(g).all(|(a, b)| same(a, b)),
        _ => json::stringify(want, 0) == json::stringify(got, 0),
    }
}

/// Checks every line `run` answers (None: not this test's function), and
/// panics naming the first few that differ.
pub fn check(lines: &[Value], run: impl Fn(&str, &[Value]) -> Option<Result<Value, Value>>) -> usize {
    let mut bad = Vec::new();
    let mut n = 0;
    for (i, line) in lines.iter().enumerate() {
        let f = line["f"].as_str().unwrap_or("");
        let input = line.get("in").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let Some(got) = run(f, &input) else { continue };
        n += 1;
        let ok = match (&got, line.get("out"), line.get("err")) {
            (Ok(v), Some(want), _) => same(want, v),
            (Err(e), _, Some(want)) => same(want, e),
            _ => false,
        };
        if !ok {
            bad.push(format!(
                "line {i} {f}({}):\n  want {}\n  got  {}",
                truncate(&json::stringify(&Value::Array(input.clone()), 0)),
                truncate(&json::stringify(line.get("out").or(line.get("err")).unwrap_or(&Value::Null), 0)),
                truncate(&match &got {
                    Ok(v) => json::stringify(v, 0),
                    Err(e) => format!("ERR {}", json::stringify(e, 0)),
                })
            ));
        }
    }
    if !bad.is_empty() {
        let shown: Vec<&String> = bad.iter().take(8).collect();
        let all: Vec<&str> = bad.iter().map(|s| s.as_str()).collect();
        if let Ok(out) = std::env::var("PALETTE_ORACLE_DIFFS") {
            let _ = std::fs::write(out, all.join("\n"));
        }
        panic!("{} of {n} recorded answers differ:\n{}", bad.len(), shown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"));
    }
    n
}

fn truncate(s: &str) -> String {
    if std::env::var("PALETTE_ORACLE_DIFFS").is_err() && s.chars().count() > 1500 {
        format!("{}…", s.chars().take(1500).collect::<String>())
    } else {
        s.to_string()
    }
}

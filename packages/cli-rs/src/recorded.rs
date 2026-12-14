//! The recordings test oracles write (`scripts/_oracle.mjs`): each is
//! `src/<module>/testdata/<name>.json`, with the files its oracle made and
//! machine paths written as placeholders. Test builds only.

use crate::discovery::nodepath as np;
use crate::json::Value;

/// `packages/cli` beside this crate: the JS CLI the oracles record.
pub fn cli_root() -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../cli");
    root.canonicalize().unwrap().to_string_lossy().into_owned()
}

/// This run's folders for the placeholders of a recording.
pub struct Places {
    scratch: String,
    fixtures: Option<String>,
    repo: String,
}

impl Places {
    /// `text` (JSON) with this run's folders written as placeholders, as
    /// `placeholders` in scripts/_oracle.mjs writes them.
    pub fn hide(&self, text: &str) -> String {
        let esc = |p: &str| serde_json::to_string(p).unwrap().trim_matches('"').to_string();
        let mut t = text.replace(&esc(&self.scratch), "<scratch>");
        if let Some(f) = &self.fixtures {
            t = t.replace(&esc(f), "<fixtures>");
        }
        t.replace(&esc(&self.repo), "<repo>")
    }
}

/// The first 16 hex digits of a text's SHA-256 (`sha256` in scripts/_oracle.mjs).
pub fn short_sha256(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Whether `got` matches a `digest` from scripts/_oracle.mjs; on a mismatch,
/// a note with the recorded sample when there is one.
pub fn check_digest(places: &Places, got: &Value, want: &Value) -> Result<(), String> {
    let text = places.hide(&crate::json::stringify(got, 0));
    if short_sha256(&text) == want["sha256"].as_str().unwrap() {
        return Ok(());
    }
    let shown = &text[..text.len().min(400)];
    Err(match want.get("value") {
        Some(v) => format!("rust {shown}\n  js   {}", &crate::json::stringify(v, 0)[..400.min(crate::json::stringify(v, 0).len())]),
        None => format!("rust {shown}\n  js   (a hash; rerun the oracle script to see the value)"),
    })
}

/// The recording `src/<module>/testdata/<name>.json`, its input files made
/// again in a fresh folder and its placeholders filled in for this run.
pub fn recording(module: &str, name: &str) -> (Value, Places) {
    let crate_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let file = crate_dir.join("src").join(module).join("testdata").join(format!("{name}.json"));
    let text = std::fs::read_to_string(&file)
        .unwrap_or_else(|e| panic!("{}: {e}; record it with scripts/{name}-oracle.mjs", file.display()));
    let rec: Value = serde_json::from_str(&text).unwrap();
    let scratch = std::env::temp_dir().join(format!("astryx-oracle-{name}-{}", crate::host::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let scratch = scratch.canonicalize().unwrap().to_string_lossy().into_owned();
    let repo = std::path::Path::new(&cli_root()).join("../..").canonicalize().unwrap().to_string_lossy().into_owned();
    // The recording names the fixtures folder it was made on; any fixture
    // change renames the folder, so read the one setup.mjs built last. A
    // fixture change that alters a value fails the comparison, which asks for
    // a new recording.
    let current = std::fs::read_to_string(conformance_data().join("fixtures-current")).ok();
    let fixtures = rec["fixtures"].as_str().map(|f| {
        let dir = conformance_data().join(current.as_deref().map(str::trim).filter(|c| !c.is_empty()).unwrap_or(f));
        assert!(
            dir.join(".complete").exists(),
            "{} is not built: run conformance/setup.mjs, or rerun scripts/{name}-oracle.mjs if setup changed",
            dir.display()
        );
        dir.to_string_lossy().into_owned()
    });
    let fill = |text: &str, escape: &dyn Fn(&str) -> String| {
        let mut t = text.replace("<scratch>", &escape(&scratch));
        if let Some(f) = &fixtures {
            t = t.replace("<fixtures>", &escape(f));
        }
        t.replace("<repo>", &escape(&repo))
    };
    let json_escaped = |p: &str| serde_json::to_string(p).unwrap().trim_matches('"').to_string();
    for (rel, body) in rec["inputs"]["files"].as_object().unwrap() {
        let f = std::path::Path::new(&scratch).join(rel);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, fill(body.as_str().unwrap(), &|p| p.to_string())).unwrap();
    }
    for rel in rec["inputs"]["dirs"].as_array().unwrap() {
        std::fs::create_dir_all(std::path::Path::new(&scratch).join(rel.as_str().unwrap())).unwrap();
    }
    let value = fill(&serde_json::to_string(&rec["value"]).unwrap(), &json_escaped);
    (serde_json::from_str(&value).unwrap(), Places { scratch, fixtures, repo })
}

/// The conformance fixtures folder setup.mjs built last, when it is built.
pub fn current_fixtures() -> Option<std::path::PathBuf> {
    let current = std::fs::read_to_string(conformance_data().join("fixtures-current")).ok()?;
    let dir = conformance_data().join(current.trim());
    dir.join(".complete").exists().then_some(dir)
}

/// The conformance harness's data folder (conformance/setup.mjs `DATA`).
fn conformance_data() -> std::path::PathBuf {
    match std::env::var_os("ASTRYX_CONFORMANCE_DATA") {
        Some(d) => d.into(),
        None => std::path::Path::new(&np::homedir()).join(".cache/astryx-conformance"),
    }
}

/// A module value as the oracles' `toJson` writes it: functions by name only
/// (the engine also gives each an id, which is per process).
pub fn without_function_ids(v: Value) -> Value {
    match v {
        Value::Object(mut m) => {
            if m.get("__js").and_then(|k| k.as_str()) == Some("function") {
                m.shift_remove("id");
                return Value::Object(m);
            }
            Value::Object(m.into_iter().map(|(k, v)| (k, without_function_ids(v))).collect())
        }
        Value::Array(a) => Value::Array(a.into_iter().map(without_function_ids).collect()),
        other => other,
    }
}


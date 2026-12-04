//! The one seam every doc reader loads a module through
//! (`foundation/doc-compiler/import.mjs`).
//!
//! The CLI's own doc modules (CommandDocs, `assets/docs`, template docs,
//! self-docs) come from the namespaces `scripts/gen-own-modules.mjs`
//! embedded at build time; anything else (the user's project,
//! `node_modules`) loads at run time through `crate::js`.

use super::nodepath as np;
use super::paths;
use crate::js::{ImportOptions, JsError, Namespace};
use crate::json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Which JS loader a read uses (`LOADERS` in read.mjs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loader {
    /// jiti for `.ts`, native otherwise (`importDocModule`).
    User,
    /// A plain `import()` (`importNativeModule`).
    Native,
    /// jiti with JSX for `.ts` (`importTemplateModule`).
    Template,
}

static OWN: &str = include_str!("generated/own-modules.json");

struct Own {
    hashes: &'static serde_json::value::RawValue,
    /// Each module's entry, parsed when first asked for: most runs read a
    /// few of them, and parsing the whole file cost every run several ms.
    modules: std::collections::HashMap<String, (&'static serde_json::value::RawValue, OnceLock<Value>)>,
}

fn own() -> &'static Own {
    static O: OnceLock<Own> = OnceLock::new();
    O.get_or_init(|| {
        #[derive(serde::Deserialize)]
        struct Raw {
            #[serde(borrow)]
            hashes: &'static serde_json::value::RawValue,
            #[serde(borrow)]
            modules: std::collections::HashMap<String, &'static serde_json::value::RawValue>,
        }
        let raw: Raw = serde_json::from_str(OWN).expect("embedded own-modules.json");
        Own {
            hashes: raw.hashes,
            modules: raw.modules.into_iter().map(|(k, v)| (k, (v, OnceLock::new()))).collect(),
        }
    })
}

/// The embedded entry of the CLI-owned module at `rel`.
fn own_module(rel: &str) -> Option<&'static Value> {
    let (raw, parsed) = own().modules.get(rel)?;
    Some(parsed.get_or_init(|| serde_json::from_str(raw.get()).expect("embedded own-modules.json entry")))
}

/// The path of `file` relative to the CLI root, when it lies inside it.
pub fn cli_relative(file: &str) -> Option<String> {
    let root = paths::cli_root();
    let abs = np::resolve1(file);
    let rel = np::relative(root, &abs);
    if rel.is_empty() || rel.starts_with("..") || np::is_absolute(&rel) {
        return None;
    }
    Some(rel)
}

/// The embedded namespace of a CLI-owned module, if one was embedded.
pub fn embedded(file: &str) -> Option<Result<Namespace, JsError>> {
    let rel = cli_relative(file)?;
    let entry = own_module(&rel)?;
    if let Some(Value::Object(ns)) = entry.get("ok") {
        return Some(Ok(ns.clone()));
    }
    let e = entry.get("error")?;
    Some(Err(JsError {
        name: e.get("name").and_then(|v| v.as_str()).unwrap_or("").into(),
        message: e.get("message").and_then(|v| v.as_str()).unwrap_or("").into(),
        code: e.get("code").and_then(|v| v.as_str()).map(String::from),
        file: PathBuf::from(file),
    }))
}

thread_local! {
    static FRESH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Namespaces a fresh import read, served in place of the engine's
    /// cached ones from then on.
    static REREAD: std::cell::RefCell<std::collections::HashMap<(String, bool), Namespace>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Run `f` with every user module it imports read fresh from disk (the JS
/// `{fresh: true}` loads). A module read this way replaces the cached
/// namespace for later imports of the same file.
pub fn with_fresh_imports<R>(f: impl FnOnce() -> R) -> R {
    let was = FRESH.with(|c| c.replace(true));
    let r = f();
    FRESH.with(|c| c.set(was));
    r
}

/// Import a doc module with the given loader.
pub fn import(file: &str, loader: Loader) -> Result<Namespace, JsError> {
    if let Some(r) = embedded(file) {
        return r;
    }
    let jsx = loader == Loader::Template && file.ends_with(".ts");
    let key = (np::resolve1(file), jsx);
    if FRESH.with(|c| c.get()) {
        let r = crate::js::import_module(Path::new(file), &ImportOptions { jsx, fresh: true, ..Default::default() });
        if let Ok(ns) = &r {
            REREAD.with(|m| m.borrow_mut().insert(key, ns.clone()));
        }
        return r;
    }
    if let Some(ns) = REREAD.with(|m| m.borrow().get(&key).cloned()) {
        return Ok(ns);
    }
    crate::js::import_module(Path::new(file), &ImportOptions { jsx, fresh: false, ..Default::default() })
}

/// Starts preparing doc modules the caller is about to `import` with
/// `loader` (see `crate::js::prefetch_modules`); embedded ones need none.
pub fn prefetch(files: &[String], loader: Loader) {
    let mut by_jsx: [Vec<std::path::PathBuf>; 2] = [Vec::new(), Vec::new()];
    for file in files {
        if cli_relative(file).is_some_and(|rel| own().modules.contains_key(&rel)) {
            continue;
        }
        let jsx = loader == Loader::Template && file.ends_with(".ts");
        by_jsx[usize::from(jsx)].push(std::path::PathBuf::from(file));
    }
    for (jsx, paths) in by_jsx.iter().enumerate() {
        if !paths.is_empty() {
            crate::js::prefetch_modules(paths, &ImportOptions { jsx: jsx == 1, fresh: false, ..Default::default() });
        }
    }
}

/// `importDocModule(file)`.
pub fn import_doc_module(file: &str) -> Result<Namespace, JsError> {
    import(file, Loader::User)
}

/// `importNativeModule(file)`.
pub fn import_native_module(file: &str) -> Result<Namespace, JsError> {
    import(file, Loader::Native)
}

/// `importTemplateModule(file)`.
pub fn import_template_module(file: &str) -> Result<Namespace, JsError> {
    import(file, Loader::Template)
}

/// A value is the JS `undefined` marker (or absent).
pub fn is_undefined(v: Option<&Value>) -> bool {
    match v {
        None => true,
        Some(Value::Object(m)) => m.len() == 1 && m.get("__js").and_then(|x| x.as_str()) == Some("undefined"),
        _ => false,
    }
}

/// `v == null` in JS: absent, `undefined` or `null`.
pub fn is_nullish(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::Null)) || is_undefined(v)
}

/// Whether `loader` hands `file` back through jiti's default interop (a
/// TypeScript module jiti loads).
pub fn interop(file: &str, loader: Loader) -> bool {
    loader != Loader::Native && crate::js::is_typescript(Path::new(file))
}

/// `a ?? b ?? ...` over a module's exports as its loader hands them back:
/// through jiti's interop, `default` of a module with no default export
/// reads as the module itself.
pub fn first_export_read(ns: &Namespace, names: &[&str], interop: bool) -> Option<Value> {
    let mut last = None;
    for n in names {
        let v = ns.get(*n);
        if interop && *n == "default" && is_nullish(v) {
            return Some(Value::Object(ns.clone()));
        }
        if !is_nullish(v) {
            return v.cloned();
        }
        last = v;
    }
    last.cloned()
}

/// `a ?? b ?? ...` over namespace exports.
pub fn first_export<'a>(ns: &'a Namespace, names: &[&str]) -> Option<&'a Value> {
    let mut last = None;
    for n in names {
        let v = ns.get(*n);
        if !is_nullish(v) {
            return v;
        }
        last = v;
    }
    last
}

/// Hashes of the sources the embedded namespaces came from.
pub fn embedded_hashes() -> Map<String, Value> {
    match serde_json::from_str(own().hashes.get()) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;

    /// The embedded namespaces were generated from the CLI sources as they
    /// are now: regenerate with `node scripts/gen-own-modules.mjs <cli>`.
    #[test]
    fn embedded_modules_are_fresh() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("cli");
        let mut stale = Vec::new();
        for (rel, want) in &embedded_hashes() {
            let got = std::fs::read(root.join(rel))
                .map(|b| sha2::Sha256::digest(&b).iter().map(|x| format!("{x:02x}")).collect::<String>())
                .unwrap_or_default();
            if Some(got.as_str()) != want.as_str() {
                stale.push(rel.clone());
            }
        }
        assert!(stale.is_empty(), "stale embedded modules (rerun scripts/gen-own-modules.mjs): {stale:?}");
    }
}

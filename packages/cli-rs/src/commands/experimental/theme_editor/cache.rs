//! Port of `openProject` (`api/theme-edit/_project.mjs`): the installed
//! Core the editor checks against (its folder, version and stylesheet key,
//! the cache folder) and the component docs it reads, cached in
//! `node_modules/.cache/astryx-theme/<coreKey>/docs.json`.

use super::adapter::{node_modules_root, theme_cache_root};
use super::err::{aerr, sugg, R};
use super::jsr;
use super::project::{install_line, plug_and_play_above, s};
use crate::json::{Map, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Bump when the shape of the cached component docs changes.
const DOCS_VERSION: i64 = 10;

pub struct ThemeProject {
    pub cwd: PathBuf,
    pub core_dir: PathBuf,
    pub core_version: String,
    pub core_key: String,
    pub cache_dir: Option<PathBuf>,
    pub theme_file: PathBuf,
    /// The docs as cached: `{version, targets, vars, components}`.
    pub docs: Value,
    /// Each target with the value Core writes for each of its states.
    pub targets: Vec<Value>,
}

impl ThemeProject {
    pub fn components(&self) -> &Map<String, Value> {
        self.docs["components"].as_object().expect("components")
    }
    pub fn target(&self, key: &str) -> Option<&Value> {
        self.targets.iter().find(|t| t["key"].as_str() == Some(key))
    }
}

thread_local! {
    static PROJECTS: RefCell<Vec<(PathBuf, Rc<ThemeProject>)>> = const { RefCell::new(Vec::new()) };
}

fn resolve_from(cwd: &Path, spec: &str) -> Option<PathBuf> {
    match crate::js::resolve::resolve(spec, &cwd.join("noop.js"), crate::js::resolve::Mode::Esm) {
        Ok(crate::js::resolve::Resolved::File(f)) => Some(f),
        _ => None,
    }
}

/// `literals(type)`.
pub fn literals(t: &str) -> Vec<String> {
    jsr::match_all(r"'([^']+)'", "g", t).into_iter().filter_map(|m| m[1].clone()).collect()
}

/// `moduleOfDoc(coreDir, docFile, name)`.
fn module_of_doc(core_dir: &Path, doc_file: &Path, name: &str) -> Option<String> {
    let rel = super::project::rel(&core_dir.join("src"), doc_file);
    let top = rel.split('/').next().unwrap_or("").to_string();
    if top.is_empty() || top.starts_with("..") {
        return None;
    }
    let pkg: Value = serde_json::from_str(&std::fs::read_to_string(core_dir.join("package.json")).ok()?).ok()?;
    let exports = pkg.get("exports")?.as_object()?;
    if !exports.contains_key(&format!("./{top}")) {
        return None;
    }
    let index = ["index.ts", "index.tsx"].iter().map(|f| core_dir.join("src").join(&top).join(f)).find(|f| f.exists())?;
    let text = std::fs::read_to_string(index).ok()?;
    let alias = format!(r"\bas\s+{name}$");
    let named = jsr::match_all(r"export\s*(?:type\s*)?\{([^}]*)\}", "g", &text).iter().any(|m| {
        m[1].as_deref().unwrap_or("").split(',').map(|x| jsr::replace(r"^type\s+", "", jsr::trim(x), "")).any(|x| x == name || jsr::test(&alias, "", &x))
    });
    if named {
        Some(format!("@astryxdesign/core/{top}"))
    } else {
        None
    }
}

fn obj(v: &Value) -> Option<&Map<String, Value>> {
    v.as_object()
}

fn is_str(v: Option<&Value>) -> Option<&str> {
    v.and_then(|x| x.as_str())
}

/// JSON's view of a doc value (`JSON.stringify` drops what it cannot hold).
fn json_of(v: Option<&Value>) -> Value {
    v.cloned().unwrap_or(Value::Null)
}

/// `readComponents(coreDir)`.
fn read_components(core_dir: &Path, docs: &[(PathBuf, Option<Value>)]) -> Map<String, Value> {
    let mut out = Map::new();
    for (full, doc) in docs {
        let Some(doc) = doc else { continue };
        let Some(name) = is_str(doc.get("name")) else { continue };
        let name = name.to_string();
        let comps: Vec<Value> = doc.get("components").and_then(|c| c.as_array()).cloned().unwrap_or_default();
        let mine = comps.iter().find(|c| c.get("name").and_then(|n| n.as_str()) == Some(name.as_str()));
        let own: Option<&Value> = match doc.get("props") {
            Some(Value::Array(_)) => doc.get("props"),
            _ => mine.and_then(|m| m.get("props")),
        };
        let pg: Option<&Value> = match doc.get("playground") {
            Some(v) if !v.is_null() => Some(v),
            _ => mine.and_then(|m| m.get("playground")).filter(|v| !v.is_null()),
        };
        let mut props: Map<String, Value> = Map::new();
        if let Some(Value::Array(list)) = own {
            for p in list {
                let key = crate::cli::format::js_string(p.get("name").unwrap_or(&Value::Null));
                let key = if p.get("name").is_none() { "undefined".to_string() } else { key };
                props.insert(key, p.clone());
            }
        }
        let import = {
            let r = crate::discovery::component_discovery::resolve_import_path(core_dir, &name);
            if r == "@astryxdesign/core" {
                module_of_doc(core_dir, full, &name).unwrap_or(r)
            } else {
                r
            }
        };
        let mut c = Map::new();
        c.insert("importPath".into(), Value::String(import));
        c.insert("category".into(), Value::String(is_str(doc.get("category")).unwrap_or("").to_string()));
        c.insert("description".into(), Value::String(is_str(doc.get("description")).unwrap_or("").to_string()));
        c.insert("defaults".into(), pg.and_then(|p| p.get("defaults")).filter(|v| !v.is_null()).cloned().unwrap_or(Value::Null));
        let mobile = pg.and_then(|p| p.get("mobile")).filter(|m| m.is_object()).cloned().unwrap_or(Value::Null);
        c.insert("mobile".into(), mobile);
        let wrapper = match pg.and_then(|p| p.get("wrapper")) {
            Some(w) if w.get("component").map(|x| x.is_string()).unwrap_or(false) => {
                let mut m = Map::new();
                m.insert("component".into(), w["component"].clone());
                m.insert("props".into(), w.get("props").filter(|x| !x.is_null()).cloned().unwrap_or_else(|| Value::Object(Map::new())));
                Value::Object(m)
            }
            _ => Value::Null,
        };
        c.insert("wrapper".into(), wrapper);
        let overlay = pg.and_then(|p| p.get("overlay")) == Some(&Value::Bool(true));
        c.insert("overlay".into(), Value::Bool(overlay));
        c.insert("deprecated".into(), Value::Bool(crate::discovery::paths::js_truthy(doc.get("deprecated"))));
        let has_is_open = |d: &Value| matches!(d.get("props"), Some(Value::Array(ps)) if ps.iter().any(|p| p.get("name").and_then(|n| n.as_str()) == Some("isOpen")));
        let opens = doc.get("category").and_then(|c| c.as_str()) == Some("Overlay") && !overlay && (has_is_open(doc) || comps.iter().any(|d| has_is_open(d)));
        c.insert("opens".into(), Value::Bool(opens));
        c.insert("subComponentOf".into(), match is_str(doc.get("subComponentOf")) {
            Some(x) => Value::String(x.to_string()),
            None => Value::Null,
        });
        c.insert("keywords".into(), match doc.get("keywords") {
            Some(Value::Array(k)) => Value::Array(k.iter().map(|x| Value::String(crate::cli::format::js_string(x))).collect()),
            _ => Value::Array(vec![]),
        });
        let mut pm = Map::new();
        for (n, p) in &props {
            let mut e = Map::new();
            let t = match p.get("type") {
                None | Some(Value::Null) => String::new(),
                Some(x) => crate::cli::format::js_string(x),
            };
            e.insert("type".into(), Value::String(t));
            e.insert("required".into(), Value::Bool(p.get("required") == Some(&Value::Bool(true))));
            e.insert("default".into(), match is_str(p.get("default")) {
                Some(x) => Value::String(x.to_string()),
                None => Value::Null,
            });
            e.insert("slots".into(), match p.get("slotElements") {
                Some(Value::Array(a)) => Value::Array(a.clone()),
                _ => Value::Array(vec![]),
            });
            e.insert("description".into(), Value::String(is_str(p.get("description")).unwrap_or("").to_string()));
            pm.insert(n.clone(), Value::Object(e));
        }
        c.insert("props".into(), Value::Object(pm));
        let targets: Vec<Value> = doc
            .get("theming")
            .and_then(|t| t.get("targets"))
            .and_then(|t| t.as_array())
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|t| {
                let mut m = Map::new();
                m.insert("className".into(), json_of(t.get("className")));
                m.insert("states".into(), match t.get("states") {
                    Some(Value::Array(a)) => Value::Array(a.iter().map(|x| Value::String(crate::cli::format::js_string(x))).collect()),
                    _ => Value::Array(vec![]),
                });
                let mut values = Map::new();
                for v in t.get("visualProps").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                    let key = crate::cli::format::js_string(&v);
                    let vals: Vec<String> = match props.get(&key) {
                        Some(p) => {
                            let ty = match p.get("type") {
                                None | Some(Value::Null) => String::new(),
                                Some(x) => crate::cli::format::js_string(x),
                            };
                            let lit = literals(&ty);
                            if !lit.is_empty() {
                                lit
                            } else if p.get("type").and_then(|x| x.as_str()) == Some("boolean") {
                                vec!["true".into(), "false".into()]
                            } else {
                                vec![]
                            }
                        }
                        None => vec![],
                    };
                    values.insert(key, Value::Array(vals.into_iter().map(Value::String).collect()));
                }
                m.insert("values".into(), Value::Object(values));
                Value::Object(m)
            })
            .collect();
        c.insert("targets".into(), Value::Array(targets));
        out.insert(name, Value::Object(c));
    }
    out
}

/// `collectThemingVars(coreSrc)` over docs already loaded.
fn theming_vars(docs: &[(PathBuf, Option<Value>)]) -> Vec<Value> {
    let mut vars: Vec<(String, Value)> = Vec::new();
    for (full, doc) in docs {
        let Some(doc) = doc else { continue };
        let dir = full.parent().map(s).unwrap_or_default();
        let component = match is_str(doc.get("name")) {
            Some(n) if !n.is_empty() => n.to_string(),
            _ => full.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        };
        for v in doc.get("theming").and_then(|t| t.get("vars")).and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            let Some(name) = is_str(v.get("name")) else { continue };
            if v.get("private") == Some(&Value::Bool(true)) || name.starts_with("--_") {
                continue;
            }
            if vars.iter().any(|(n, _)| n == name) {
                continue;
            }
            let mut m = Map::new();
            m.insert("name".into(), Value::String(name.to_string()));
            m.insert("component".into(), Value::String(component.clone()));
            m.insert("dir".into(), Value::String(dir.clone()));
            m.insert("default".into(), Value::String(is_str(v.get("default")).unwrap_or("").to_string()));
            vars.push((name.to_string(), Value::Object(m)));
        }
    }
    vars.sort_by(|a, b| crate::text::compare_text::compare_text(&a.0, &b.0));
    vars.into_iter().map(|(_, v)| v).collect()
}

/// A loaded doc value with each `undefined` left out, as reading a key that
/// holds one gives nothing.
fn without_undefined(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.iter().filter(|(_, x)| !is_undefined(x)).map(|(k, x)| (k.clone(), without_undefined(x))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(without_undefined).collect()),
        other => other.clone(),
    }
}

fn is_undefined(v: &Value) -> bool {
    v.as_object().map(|m| m.get("__js").and_then(|k| k.as_str()) == Some("undefined")).unwrap_or(false)
}

/// The docs `openProject` caches, built from Core's source.
fn build_docs(core_dir: &Path) -> Value {
    let src = core_dir.join("src");
    let docs: Vec<(PathBuf, Option<Value>)> = if src.exists() {
        crate::discovery::theming_targets::doc_files(&src).into_iter().map(|f| {
            let d = crate::discovery::theming_targets::load_doc(&f).map(|d| without_undefined(&d));
            (f, d)
        }).collect()
    } else {
        vec![]
    };
    let targets: Vec<Value> = crate::discovery::theming_targets::collect_from_docs(&docs)
        .into_iter()
        .map(|t| {
            let mut m = Map::new();
            m.insert("key".into(), Value::String(t.key.clone()));
            m.insert("className".into(), Value::String(t.class_name.clone()));
            m.insert("component".into(), Value::String(t.component.clone()));
            m.insert("props".into(), Value::Array(t.props.iter().cloned().map(Value::String).collect()));
            m.insert("states".into(), Value::Array(t.states.iter().cloned().map(Value::String).collect()));
            Value::Object(m)
        })
        .collect();
    let mut d = Map::new();
    d.insert("version".into(), Value::from(DOCS_VERSION));
    d.insert("targets".into(), Value::Array(targets));
    d.insert("vars".into(), Value::Array(theming_vars(&docs)));
    d.insert("components".into(), Value::Object(read_components(core_dir, &docs)));
    // As the cache holds them: what JSON cannot hold (a function) is left out.
    crate::json::js_json_value(&Value::Object(d)).unwrap_or(Value::Null)
}

/// `openProject(cwd)`.
pub fn open_project(cwd: &Path) -> R<Rc<ThemeProject>> {
    let key = crate::js::resolve::normalize(&std::env::current_dir().unwrap_or_default().join(cwd));
    if let Some(p) = PROJECTS.with(|ps| ps.borrow().iter().find(|(k, _)| *k == key).map(|(_, p)| p.clone())) {
        return Ok(p);
    }
    let Some(theme_file) = resolve_from(&key, "@astryxdesign/core/theme") else {
        return Err(aerr(
            "@astryxdesign/core is not installed here. astryx experimental theme writes a theme that imports it, and checks every change against it, so run it in an app that has Core installed.",
            vec![sugg(install_line(&key, &["@astryxdesign/core".to_string()]), "install Core")],
            "ERR_PROJECT_REQUIRED",
        ));
    };
    let mut core_dir = theme_file.parent().unwrap().to_path_buf();
    while !core_dir.join("package.json").exists() && core_dir.parent().map(|p| p != core_dir).unwrap_or(false) {
        core_dir = core_dir.parent().unwrap().to_path_buf();
    }
    let core_version = std::fs::read_to_string(core_dir.join("package.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v.get("version").and_then(|x| x.as_str()).map(String::from)).unwrap_or_else(|| "0.0.0".into());
    let fingerprint = resolve_from(&key, "@astryxdesign/core/astryx.css").and_then(|f| std::fs::read(f).ok()).map(|b| {
        use sha2::{Digest, Sha256};
        Sha256::digest(&b).iter().map(|x| format!("{x:02x}")).collect::<String>()[..12].to_string()
    });
    let core_key = format!("{core_version}-{}", fingerprint.unwrap_or_else(|| "nocss".into()));
    let cache_dir = if plug_and_play_above(&key) {
        None
    } else {
        let root = theme_cache_root(&key).unwrap_or_else(|| node_modules_root(&key).unwrap_or_else(|| key.clone()).join("node_modules").join(".cache").join("astryx-theme"));
        Some(root.join(&core_key))
    };
    let docs_file = cache_dir.as_ref().map(|d| d.join("docs.json"));
    let cached = docs_file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| crate::js::jsonparse::parse(&t).ok()).filter(|v| v.get("version").and_then(|x| x.as_f64()) == Some(DOCS_VERSION as f64));
    let docs = match cached {
        Some(d) => d,
        None => {
            let d = build_docs(&core_dir);
            if let (Some(dir), Some(file)) = (&cache_dir, &docs_file) {
                if std::fs::create_dir_all(dir).is_ok() {
                    let _ = std::fs::write(file, crate::json::stringify(&d, 0));
                }
            }
            d
        }
    };
    let components = docs["components"].clone();
    let targets: Vec<Value> = docs["targets"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|mut t| {
            let comp = t["component"].as_str().unwrap_or("").to_string();
            let mut sv = Map::new();
            for st in t["states"].as_array().cloned().unwrap_or_default() {
                let st = st.as_str().unwrap_or("").to_string();
                let boolean = components.get(&comp).and_then(|c| c.get("props")).and_then(|p| p.get(&st)).and_then(|p| p.get("type")).and_then(|x| x.as_str()) == Some("boolean");
                sv.insert(st.clone(), Value::String(if boolean { "true".into() } else { st }));
            }
            t.as_object_mut().unwrap().insert("stateValues".into(), Value::Object(sv));
            t
        })
        .collect();
    let project = Rc::new(ThemeProject { cwd: key.clone(), core_dir, core_version, core_key, cache_dir, theme_file, docs, targets });
    PROJECTS.with(|ps| ps.borrow_mut().push((key, project.clone())));
    Ok(project)
}

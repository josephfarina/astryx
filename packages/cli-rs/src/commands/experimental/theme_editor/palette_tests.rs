//! The theme editor's palette against what the JS CLI answers for the
//! corpus `scripts/palette-oracle.mjs` records: the mapping with its notes,
//! the sync step by step with every file it writes, keepShades, the stops
//! module and the small readers.

use super::palette::*;
use crate::commands::theme_build::palette::oracle;
use crate::json::{self, Map, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

const RECORDING: &[u8] = include_bytes!("testdata/palette-oracle.jsonl.zz");

thread_local! {
    static OWN: RefCell<Map<String, Value>> = RefCell::new(Map::new());
}

fn fail_json(e: &super::err::Fail) -> Value {
    let mut m = Map::new();
    match e {
        super::err::Fail::A(a) => {
            m.insert("message".into(), Value::String(a.message.clone()));
            if !a.code.is_empty() {
                m.insert("code".into(), Value::String(a.code.clone()));
                if !a.suggestions.is_empty() {
                    m.insert("suggestions".into(), Value::Array(a.suggestions.iter().map(|s| s.to_json()).collect()));
                }
            }
        }
        super::err::Fail::NotCloned(w) => {
            m.insert("message".into(), Value::String(format!("NOT CLONED: {w}")));
        }
    }
    Value::Object(m)
}

fn pdata(d: &Value) -> PData {
    PData {
        mode: d.get("mode").and_then(|m| m.as_str()).unwrap_or("").to_string(),
        settings: d.get("settings").and_then(|s| s.as_array()).map(|a| a.iter().map(|x| x.as_object().cloned().unwrap_or_default()).collect()).unwrap_or_default(),
        palette: d.get("palette").and_then(|p| p.as_str()).map(str::to_string),
    }
}

struct Dirs {
    root: PathBuf,
    n: RefCell<usize>,
}

impl Dirs {
    fn new() -> Dirs {
        let root = std::env::temp_dir().join(format!("palette-oracle-rs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Dirs { root, n: RefCell::new(0) }
    }
    fn fresh(&self) -> PathBuf {
        let mut n = self.n.borrow_mut();
        *n += 1;
        let d = self.root.join(format!("p{n}"));
        std::fs::create_dir_all(d.join("themes").join("x")).unwrap();
        d
    }
}

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn write_files(dir: &Path, files: Option<&Value>) {
    if let Some(Value::Object(m)) = files {
        for (rel, text) in m {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text.as_str().unwrap_or("")).unwrap();
        }
    }
}

/// Every file under `themes`, by path from the project, as the recorder lists them.
fn files_of(dir: &Path) -> Value {
    let mut out = Map::new();
    fn walk(dir: &Path, rel: &str, out: &mut Map<String, Value>) {
        let mut names: Vec<String> = std::fs::read_dir(dir.join(rel)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        for n in names {
            let r = format!("{rel}/{n}");
            if std::fs::symlink_metadata(dir.join(&r)).unwrap().is_dir() {
                walk(dir, &r, out);
            } else {
                out.insert(r.clone(), Value::String(String::from_utf8_lossy(&std::fs::read(dir.join(&r)).unwrap()).into_owned()));
            }
        }
    }
    if dir.join("themes").exists() {
        walk(dir, "themes", &mut out);
    }
    Value::Object(json::js_key_order(out))
}

fn strs(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_array()).map(|a| a.iter().map(|s| s.as_str().unwrap_or("").to_string()).collect()).unwrap_or_default()
}

fn str_list(v: Vec<String>) -> Value {
    Value::Array(v.into_iter().map(Value::String).collect())
}

#[test]
fn palette_matches_the_js_cli() {
    set_own_token_reader(|_, _| OWN.with(|o| o.borrow().clone()));
    let lines = oracle::lines(RECORDING, "editor");
    let bases = lines.iter().find(|l| l["f"] == "bases").unwrap()["out"].clone();
    let defaults = lines.iter().find(|l| l["f"] == "tokenDefaults").unwrap()["out"].as_object().cloned().unwrap();
    let dirs = Dirs::new();
    let maps: RefCell<Vec<Value>> = RefCell::new(Vec::new());
    let n = oracle::check(&lines, |f, input| {
        Some(match f {
            "paletteMapping" => {
                let i = &input[0];
                let base = &bases[i["like"].as_str().unwrap()];
                OWN.with(|o| *o.borrow_mut() = i["own"].as_object().cloned().unwrap_or_default());
                let dir = dirs.fresh();
                write_files(&dir, i.get("files"));
                let r = mapping_of(&dir, "x", &pdata(&i["data"]), base, &defaults);
                maps.borrow_mut().push(r.clone().unwrap_or(Value::Null));
                r.map_err(|e| fail_json(&e))
            }
            "paletteNotes" => {
                let idx = input[0].as_u64().unwrap() as usize;
                let runs = input[1].as_bool().unwrap_or(false);
                let pal = maps.borrow()[idx].clone();
                let modes = modes_of(pal_mode(&lines, idx).as_str());
                let mut notes = Map::new();
                for dial in PALETTE_DIALS {
                    let mut o = Map::new();
                    o.insert("notes".into(), str_list(palette_notes(&pal, dial, "x", &modes, runs)));
                    o.insert("failures".into(), Value::Array(palette_failures(&pal, dial, &modes)));
                    notes.insert(dial.into(), Value::Object(o));
                }
                let mut out = Map::new();
                out.insert("notes".into(), Value::Object(notes));
                out.insert("failed".into(), str_list(palette_failed_keys(&pal)));
                Ok(Value::Object(out))
            }
            "syncPalette" => Ok(replay_sync(&input[0], &bases, &dirs)),
            "keepShades" => {
                let i = &input[0];
                let base = &bases[i["like"].as_str().unwrap()];
                OWN.with(|o| *o.borrow_mut() = Map::new());
                let mut made = mapping_of(&dirs.fresh(), "x", &pdata(&i["data"]), base, &defaults).unwrap();
                if i["stored"].as_bool() == Some(true) {
                    made.as_object_mut().unwrap().insert("stored".into(), Value::Bool(true));
                }
                Ok(keep_shades_of(made, i.get("kept"), base))
            }
            "paletteRefsSource" => Ok(palette_refs_source(input[0].as_str().unwrap(), &input[1], input[2].as_str().unwrap()).map(Value::String).unwrap_or(Value::Null)),
            "mappingRows" => Ok(str_list(mapping_rows(input[0].as_str().unwrap()))),
            "paletteDialOf" => Ok(palette_dial_of(input[0].as_str().unwrap()).map(|d| Value::String(d.into())).unwrap_or(Value::Null)),
            "derivedStatusWords" => Ok(str_list(derived_status_words(&pdata(&input[0]).settings))),
            "paletteMadeFromKey" => Ok(palette_made_from_key(Some(&input[0])).map(Value::String).unwrap_or(Value::Null)),
            "paletteColorKey" => Ok(palette_color_key(Some(&input[0])).map(Value::String).unwrap_or(Value::Null)),
            "lookCollapsed" => {
                let (lines, look) = look_collapsed(&strs(Some(&input[0])), &strs(Some(&input[1])), &strs(Some(&input[2])));
                let mut o = Map::new();
                o.insert("lines".into(), str_list(lines));
                o.insert("look".into(), str_list(look));
                Ok(Value::Object(o))
            }
            _ => return None,
        })
    });
    assert!(n > 900, "the recording holds {n} answers");
}

/// The mode of the `idx`-th recorded mapping's data.
fn pal_mode(lines: &[Value], idx: usize) -> String {
    let l = lines.iter().filter(|l| l["f"] == "paletteMapping").nth(idx).unwrap();
    l["in"][0]["data"]["mode"].as_str().unwrap_or("").to_string()
}

/// One recorded sync, step by step, answered as the recorder writes it.
fn replay_sync(input: &Value, bases: &Value, dirs: &Dirs) -> Value {
    let base = &bases[input["like"].as_str().unwrap()];
    OWN.with(|o| *o.borrow_mut() = input["own"].as_object().cloned().unwrap_or_default());
    let dir = dirs.fresh();
    let steps = input["steps"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for step in steps {
        write_files(&dir, step.get("edit"));
        let mut data = pdata(&step["data"]);
        let mut o = Map::new();
        o.insert("data".into(), step["data"].clone());
        o.insert("edit".into(), step.get("edit").cloned().unwrap_or(Value::Null));
        match sync_with(&dir, "x", &mut data, base) {
            Ok(notes) => {
                o.insert("notes".into(), str_list(notes));
                o.insert("palette".into(), data.palette.clone().map(Value::String).unwrap_or(Value::Null));
                let mut saved = Map::new();
                saved.insert("name".into(), Value::String("x".into()));
                saved.insert("mode".into(), Value::String(data.mode.clone()));
                saved.insert("settings".into(), Value::Array(data.settings.iter().map(|s| Value::Object(s.clone())).collect()));
                if let Some(p) = &data.palette {
                    saved.insert("palette".into(), Value::String(p.clone()));
                }
                std::fs::write(dir.join("themes/x/x.settings.json"), format!("{}\n", json::stringify(&Value::Object(saved), 2))).unwrap();
            }
            Err(e) => {
                o.insert("err".into(), fail_json(&e));
            }
        }
        o.insert("files".into(), files_of(&dir));
        o.insert("kept".into(), Value::Bool(kept_as_saved(&dir, "x", &data, base)));
        out.push(Value::Object(o));
    }
    Value::Array(out)
}


//! Port of the palette sync and mapping in `_palette.mjs` (and
//! `keepShades` of `_settings.mjs`). The notes and small readers are in
//! `palette_notes.rs`.

use super::err::{aerr, not_cloned, plain, sugg, Fail, R};
use super::jsv;
use super::tables::P;
use super::types::{Base, Setting, ThemeData};
use crate::commands::theme_build::palette::editor_look;
use crate::commands::theme_build::palette::generator::{self as gen, generate_tonal_palette, PALETTE_RECIPE, PALETTE_RECIPES, PALETTE_RECIPE_V2};
use crate::commands::theme_build::palette::mapping::{self as mp, Context, Dial, Fill};
use crate::commands::theme_build::palette::shade::{js_keys, js_num, truthy};
use crate::json::{self, Map, Value};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub use mp::{palette_token, PALETTE_DIALS, STATUS_TOKEN, VIBRANCY_DEFAULT};
pub use mp::status_word as status_token;

pub type Obj = Map<String, Value>;

/// `String(v ?? '')`.
pub fn sval(v: Option<&Value>) -> String {
    match jsv::present(v) {
        None => String::new(),
        Some(x) => jsv::string(Some(x)),
    }
}

fn is(x: &Obj, key: &str, s: &str) -> bool {
    x.get(key).and_then(|v| v.as_str()) == Some(s)
}

fn has(x: &Obj, key: &str) -> bool {
    jsv::truthy(x.get(key))
}

/// The settings as the JS objects: each setting's fields.
pub fn fields(settings: &[Setting]) -> Vec<Obj> {
    settings.iter().map(|s| s.fields.clone()).collect()
}

/// A settings array read from a file: a non-object entry reads nothing.
fn objs(v: Option<&Value>) -> Vec<Obj> {
    match v {
        Some(Value::Array(a)) => a.iter().map(|x| x.as_object().cloned().unwrap_or_default()).collect(),
        _ => vec![],
    }
}

/// `seedOf(value)`.
pub fn seed_of(value: &str) -> Option<String> {
    let rgb = crate::commands::experimental::theme_editor::css_color::parse_color(value)?;
    (crate::commands::experimental::theme_editor::css_color::alpha_of(value) >= 1.0).then(|| crate::commands::experimental::theme_editor::css_color::hex(&rgb))
}

/// `isGraySeed(seed)`.
pub fn is_gray_seed(seed: Option<&str>) -> bool {
    match seed {
        None | Some("") => true,
        Some(s) => mp::is_gray(s).unwrap_or(false),
    }
}

/// `modesOf(data)`.
pub fn modes_of(mode: &str) -> Vec<&'static str> {
    match mode {
        "light-only" => vec!["light"],
        "dark-only" => vec!["dark"],
        _ => vec!["light", "dark"],
    }
}

/// `paletteFiles(slug)`.
pub struct PaletteFiles {
    pub config: String,
    pub palette: String,
    pub receipt: String,
    pub refs: String,
    pub import_path: String,
    pub refs_import_path: String,
}

pub fn palette_files(slug: &str) -> PaletteFiles {
    PaletteFiles {
        config: format!("themes/{slug}/palette.config.json"),
        palette: format!("themes/{slug}/tokens/{slug}.palette.ts"),
        receipt: format!("themes/{slug}/tokens/{slug}.palette.receipt.json"),
        refs: format!("themes/{slug}/tokens/{slug}.palette-refs.ts"),
        import_path: format!("./tokens/{slug}.palette"),
        refs_import_path: format!("./tokens/{slug}.palette-refs"),
    }
}

/// `refsName(slug)`.
pub fn refs_name(slug: &str) -> String {
    let r = crate::commands::experimental::theme_editor::jsr::replace_fn(r"-+([a-z0-9])?", "g", slug, |g| g.get(1).copied().flatten().map(|c| c.to_uppercase()).unwrap_or_default());
    format!("{r}PaletteRefs")
}

/// `paletteImport(slug)`.
pub fn palette_import(slug: &str) -> String {
    format!("import {{{} as palette}} from '{}';", refs_name(slug), palette_files(slug).refs_import_path)
}

fn lit(v: &str) -> Value {
    Value::String(v.into())
}

// --- the theme's own source ------------------------------------------------

thread_local! {
    static OWN_READER: RefCell<Option<Box<dyn Fn(&Path, &str) -> Obj>>> = const { RefCell::new(None) };
    static SAVED_COLORS: RefCell<IndexMap<PathBuf, Option<String>>> = RefCell::new(IndexMap::new());
    static LOADED_SETTINGS: RefCell<IndexMap<PathBuf, Value>> = RefCell::new(IndexMap::new());
    static KEPT_DAMAGED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static DAMAGED: RefCell<HashSet<PathBuf>> = RefCell::new(HashSet::new());
    static MAPPINGS: RefCell<IndexMap<String, Value>> = RefCell::new(IndexMap::new());
}

/// `setOwnTokenReader(read)`: how the page-wide tokens a theme's own source
/// sets are read (the settings module gives it).
pub fn set_own_token_reader(read: impl Fn(&Path, &str) -> Obj + 'static) {
    OWN_READER.with(|r| *r.borrow_mut() = Some(Box::new(read)));
}

fn own_source_token_values(cwd: &Path, slug: &str) -> Obj {
    OWN_READER.with(|r| r.borrow().as_ref().map(|f| f(cwd, slug)).unwrap_or_default())
}

/// `lightHalf(value)`.
fn light_half(value: Option<&str>) -> String {
    let v = crate::commands::experimental::theme_editor::jsr::trim(value.unwrap_or("")).to_string();
    match crate::commands::experimental::theme_editor::jsr::exec(r"^light-dark\((.*)\)$", "is", &v) {
        Some(m) => {
            let inner = m[1].clone().unwrap_or_default();
            crate::commands::experimental::theme_editor::jsr::trim(crate::commands::experimental::theme_editor::css_color::split_top(&inner, ',').first().map(|s| s.as_str()).unwrap_or("")).to_string()
        }
        None => v,
    }
}

/// One color dial's family (`DialFamily`).
#[derive(Debug, Clone, PartialEq)]
pub struct DialFamily {
    pub id: String,
    pub dial: String,
    pub seed: String,
    pub value: Value,
    pub source: Option<String>,
    pub only: Option<String>,
}

impl DialFamily {
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), lit(&self.id));
        m.insert("dial".into(), lit(&self.dial));
        m.insert("seed".into(), lit(&self.seed));
        m.insert("value".into(), self.value.clone());
        m.insert("source".into(), self.source.clone().map(Value::String).unwrap_or(Value::Null));
        if let Some(o) = &self.only {
            m.insert("only".into(), lit(o));
        }
        Value::Object(m)
    }
    pub fn as_dial(&self) -> Dial {
        Dial { id: self.id.clone(), seed: self.seed.clone() }
    }
}

/// `dialFamilies(data, own)`.
pub fn dial_families_of(settings: &[Obj], own: &Obj) -> Vec<DialFamily> {
    let mut out = Vec::new();
    for dial in PALETTE_DIALS {
        let s = settings.iter().rev().find(|x| is(x, "source", "dial") && is(x, "thing", dial) && !has(x, "on") && !has(x, "mode"));
        let in_effect = if dial == "neutral" {
            None
        } else {
            let v = own.get(&palette_token(dial)).map(|v| sval(Some(v)));
            seed_of(&light_half(v.as_deref()))
        };
        let seed = in_effect.clone().or_else(|| s.and_then(|s| seed_of(&sval(s.get("value")))));
        if let (Some(s), Some(seed)) = (s, seed) {
            out.push(DialFamily {
                id: dial.into(),
                dial: dial.into(),
                seed,
                value: s.get("value").cloned().unwrap_or(Value::Null),
                source: in_effect.map(|_| palette_token(dial)),
                only: None,
            });
        }
    }
    if !out.iter().any(|f| f.id == "accent") {
        let raws: Vec<&Obj> =
            settings.iter().filter(|x| is(x, "source", "token") && is(x, "thing", "--color-accent") && !has(x, "on") && !has(x, "when") && !has(x, "state")).collect();
        let last = |ok: &dyn Fn(Option<&Value>) -> bool| raws.iter().rev().find(|x| ok(x.get("mode"))).copied();
        let light = last(&|m| !jsv::truthy(m) || m.and_then(|v| v.as_str()) == Some("light")).or_else(|| last(&|m| m.and_then(|v| v.as_str()) == Some("dark")));
        let seed = light.and_then(|l| seed_of(&sval(l.get("value"))));
        let mut modes: Vec<String> = Vec::new();
        for x in &raws {
            let m = match jsv::present(x.get("mode")) {
                Some(m) => jsv::string(Some(m)),
                None => "both".into(),
            };
            if !modes.contains(&m) {
                modes.push(m);
            }
        }
        let only = (modes.len() == 1 && (modes[0] == "light" || modes[0] == "dark")).then(|| modes[0].clone());
        if let (Some(light), Some(seed)) = (light, seed) {
            out.insert(0, DialFamily { id: "accent".into(), dial: "accent".into(), seed, value: light.get("value").cloned().unwrap_or(Value::Null), source: None, only });
        }
    }
    out
}

pub fn dial_families(settings: &[Setting], own: &Obj) -> Vec<DialFamily> {
    dial_families_of(&fields(settings), own)
}

/// `seedsOfSettings(data, own)`.
pub fn seeds_of_settings(settings: &[Obj], own: &Obj) -> Vec<DialFamily> {
    dial_families_of(settings, own).into_iter().filter(|f| settings.iter().any(|x| is(x, "source", "dial") && is(x, "thing", &f.dial))).collect()
}

/// `seedsInEffect(cwd, slug, data)`.
pub fn seeds_in_effect(cwd: &Path, slug: &str, settings: &[Obj]) -> Vec<DialFamily> {
    seeds_of_settings(settings, &own_source_token_values(cwd, slug))
}

/// `vibrancyMoves(dial, seed, from, to)`.
pub fn vibrancy_moves(dial: &str, seed: Option<&str>, from: f64, to: f64) -> bool {
    let Some(seed) = seed.filter(|s| !s.is_empty()) else { return false };
    if from == to {
        return false;
    }
    let neutral = dial == "neutral" || mp::is_gray(seed).unwrap_or(false);
    let ramp = |v: f64| -> Option<String> {
        let mut c = Map::new();
        c.insert("vibrancy".into(), json::num(v));
        if neutral {
            c.insert("neutralProfile".into(), lit("custom"));
        }
        let mut f = Map::new();
        f.insert("id".into(), lit("seed"));
        f.insert("seed".into(), lit(seed));
        f.insert("kind".into(), lit(if neutral { "neutral" } else { "chromatic" }));
        c.insert("families".into(), Value::Array(vec![Value::Object(f)]));
        generate(&Value::Object(c), "palette.config.json", None).ok().map(|cand| json::stringify(&cand["palette"]["seed"], 0))
    };
    ramp(from) != ramp(to)
}

/// `vibrancyMovesAny(seeds)`.
pub fn vibrancy_moves_any(seeds: &[DialFamily]) -> bool {
    seeds.iter().any(|f| vibrancy_moves(&f.dial, Some(&f.seed), 0.0, 100.0))
}

/// `vibrancyTakes(data, own)`.
pub fn vibrancy_takes(settings: &[Obj], own: &Obj) -> bool {
    vibrancy_moves_any(&seeds_of_settings(settings, own))
}

/// `derivedStatusWords(data)`.
pub fn derived_status_words(settings: &[Obj]) -> Vec<String> {
    let fams = dial_families_of(settings, &Map::new());
    if fams.is_empty() {
        return vec![];
    }
    STATUS_TOKEN.iter().filter(|(d, _)| !fams.iter().any(|f| f.id == *d)).map(|(_, w)| w.to_string()).collect()
}

/// `exactTokens(data)`.
pub fn exact_tokens(settings: &[Obj]) -> Vec<String> {
    settings.iter().filter(|x| is(x, "source", "token") && !has(x, "on") && !has(x, "when") && !has(x, "state")).map(|x| sval(x.get("thing"))).collect()
}

// --- files ---------------------------------------------------------------------

/// `readRegularFile(file)`: a regular file's bytes, never through a link.
pub fn read_regular_file(file: &Path) -> Option<Vec<u8>> {
    let st = std::fs::symlink_metadata(file).ok()?;
    st.is_file().then(|| std::fs::read(file).ok()).flatten()
}

/// `isEditorTemp(name)`.
pub fn is_editor_temp(name: &str) -> bool {
    crate::commands::experimental::theme_editor::jsr::test(r"^\..+\.(astryx-\d+-[a-z0-9]+\.tmp|tmp-[\w-]+)$", "", name) || crate::commands::experimental::theme_editor::jsr::test(r"^\.[\w-]+\.part-\d+\.png$", "", name)
}

/// `writeWhole(file, text)`.
fn write(file: &Path, text: &str) -> R<()> {
    crate::commands::experimental::theme_editor::files::write_whole(file, text)
}

fn rm(p: &Path) {
    let _ = std::fs::remove_file(p);
}

fn read_text(file: &Path) -> Option<String> {
    std::fs::read(file).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{feff}').unwrap_or(s)
}

fn parse_json(text: &str) -> Option<Value> {
    crate::js::jsonparse::parse(text).ok()
}

/// `readConfig(file)`.
fn read_config(file: &Path) -> Option<Value> {
    if !file.exists() {
        return None;
    }
    match read_text(file).as_deref().map(strip_bom).and_then(parse_json) {
        Some(v) => Some(v),
        None => {
            DAMAGED.with(|d| d.borrow_mut().insert(file.to_path_buf()));
            None
        }
    }
}

/// `keepDamaged(file)`.
fn keep_damaged(file: &Path) {
    if !DAMAGED.with(|d| d.borrow().contains(file)) || !file.exists() {
        return;
    }
    DAMAGED.with(|d| d.borrow_mut().remove(file));
    let Ok(text) = std::fs::read(file) else { return };
    let name = |k: usize| format!("palette.config.damaged{}.json", if k > 1 { format!("-{k}") } else { String::new() });
    let at = |k: usize| file.with_file_name(name(k));
    let mut n = 1;
    while at(n).exists() && std::fs::read(at(n)).ok().as_deref() != Some(&text[..]) {
        n += 1;
    }
    if !at(n).exists() {
        let _ = std::fs::copy(file, at(n));
    }
    KEPT_DAMAGED.with(|k| k.borrow_mut().push(format!("palette.config.json was damaged, so it was made again from the settings; its text is kept in {}", name(n))));
}

fn theme_dir(cwd: &Path, slug: &str) -> PathBuf {
    cwd.join("themes").join(slug)
}

/// `savedTheme(cwd, slug)`.
fn saved_theme(cwd: &Path, slug: &str) -> Option<Value> {
    read_text(&theme_dir(cwd, slug).join(format!("{slug}.settings.json"))).and_then(|t| parse_json(&t))
}

fn strategy_of(modes: &[&str]) -> String {
    if modes.len() > 1 {
        "light-and-dark".into()
    } else {
        format!("{}-only", modes[0])
    }
}

/// Keys as `Object.keys` gives them, for an object or an array.
fn obj_keys(v: &Value) -> Vec<String> {
    match v {
        Value::Object(_) => js_keys(Some(v)),
        Value::Array(a) => (0..a.len()).map(|i| i.to_string()).collect(),
        _ => vec![],
    }
}

/// `deadKeys(config)`.
fn dead_keys(config: &Value) -> Vec<String> {
    let mut out: Vec<String> = obj_keys(config).into_iter().filter(|k| !gen::GENERATION_INPUT_KEYS.contains(&k.as_str())).collect();
    if let Some(Value::Array(fams)) = config.get("families") {
        for (i, f) in fams.iter().enumerate() {
            if !matches!(f, Value::Object(_) | Value::Array(_)) {
                continue;
            }
            for k in obj_keys(f) {
                if !gen::FAMILY_INPUT_KEYS.contains(&k.as_str()) {
                    out.push(format!("families[{i}].{k}"));
                }
            }
            if let Some(Value::Array(anchors)) = f.get("anchors") {
                for (j, a) in anchors.iter().enumerate() {
                    if matches!(a, Value::Object(_) | Value::Array(_)) {
                        for k in obj_keys(a) {
                            if !gen::ANCHOR_INPUT_KEYS.contains(&k.as_str()) {
                                out.push(format!("families[{i}].anchors[{j}].{k}"));
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// `usableStops(stops, slug)`.
fn usable_stops(stops: Option<&Value>, slug: &str) -> R<()> {
    let Some(stops) = jsv::present(stops) else { return Ok(()) };
    let list: Vec<Value> = stops.as_array().cloned().unwrap_or_default();
    let shown = match stops {
        Value::Array(a) => a.iter().map(|x| json::stringify(x, 0)).collect::<Vec<_>>().join(", "),
        v => json::stringify(v, 0),
    };
    let refuse = |why: String| -> Fail {
        aerr(
            format!("themes/{slug}/palette.config.json: its stops ({shown}) {why}. Remove \"stops\" from it to use the default 21 shades, or give 0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100. Nothing was changed."),
            vec![sugg(format!("{P} how colors"), "how the shades are made")],
            "ERR_THEME_INVALID",
        )
    };
    if !stops.is_array() || list.is_empty() {
        return Err(refuse("are not a list of numbers".into()));
    }
    let bad: Vec<&Value> = list.iter().filter(|x| !x.as_f64().map(|n| n.is_finite()).unwrap_or(false) || !x.is_number()).collect();
    if !bad.is_empty() {
        return Err(refuse(format!(
            "hold {}, which {}",
            bad.iter().map(|x| json::stringify(x, 0)).collect::<Vec<_>>().join(", "),
            if bad.len() > 1 { "are not numbers" } else { "is not a number" }
        )));
    }
    let nums: Vec<f64> = list.iter().map(|x| x.as_f64().unwrap()).collect();
    if !nums.contains(&0.0) || !nums.contains(&100.0) {
        return Err(refuse("need 0 (black) and 100 (white) at the ends".into()));
    }
    let inner = nums.iter().filter(|s| **s > 0.0 && **s < 100.0).count();
    if inner < 5 {
        return Err(refuse(format!("leave {inner} shades between black and white, and the color tokens need at least 5")));
    }
    let mut sorted = nums.clone();
    sorted.sort_by(|a, b| crate::commands::theme_build::palette::shade::js_cmp(a - b));
    let gap = mp::max_list(&sorted.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
    if gap > 25.0 {
        return Err(refuse(format!("leave a gap of {} between two shades, and the color tokens need one at least every 25", js_num(gap))));
    }
    Ok(())
}

#[path = "palette_plan.rs"]
mod plan;
pub use plan::*;
#[path = "palette_notes.rs"]
mod notes;
pub use notes::*;

//! The palette plan, sync and mapping of `_palette.mjs` (a part of
//! `palette.rs`).

use super::*;
use crate::commands::theme_build::palette::shade::{js_cmp, pcolor, Token};

/// The theme data the palette reads: its mode, its settings as the JS
/// objects, and the hash of the config the editor wrote.
#[derive(Debug, Clone, Default)]
pub struct PData {
    pub mode: String,
    pub settings: Vec<Obj>,
    pub palette: Option<String>,
}

impl PData {
    pub fn of(data: &ThemeData) -> PData {
        PData { mode: data.mode.clone(), settings: fields(&data.settings), palette: data.palette.clone() }
    }
    /// The data as JSON, for a key that names what a mapping read.
    fn key_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("mode".into(), lit(&self.mode));
        m.insert("settings".into(), Value::Array(self.settings.iter().map(|s| Value::Object(s.clone())).collect()));
        m.insert("palette".into(), self.palette.clone().map(Value::String).unwrap_or(Value::Null));
        Value::Object(m)
    }
}

fn token_setting<'a>(s: &'a Obj, token: &str) -> bool {
    is(s, "source", "token") && is(s, "thing", token) && !has(s, "on") && !has(s, "when") && !has(s, "state")
}

/// `dialVibrancy(settings)`.
fn dial_vibrancy(settings: &[Obj]) -> Option<f64> {
    let s = settings.iter().rev().find(|x| is(x, "source", "dial") && is(x, "thing", "vibrancy"))?;
    let v = jsv::string(s.get("value"));
    (crate::commands::experimental::theme_editor::jsr::test(r"^\d{1,3}$", "", &v) && v.parse::<f64>().ok()? <= 100.0).then(|| v.parse().unwrap())
}

/// `newerRecipe(recipe)`.
pub fn newer_recipe(recipe: Option<&Value>) -> Option<String> {
    let r = recipe?.as_str()?;
    if PALETTE_RECIPES.contains(&r) {
        return None;
    }
    let n: f64 = r.strip_prefix("astryx-oklch-v").filter(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()))?.parse().ok()?;
    (n > 2.0).then(|| r.to_string())
}

fn cli_version() -> String {
    crate::discovery::release::cli_version()
}

fn kept_palette_words(slug: &str, recipe: Option<&Value>) -> String {
    format!(
        "{slug}'s colors use the {} recipe, which this Astryx CLI ({}) does not make; its palette is kept as saved. Changes to what the palette is made from (the accent, neutral and status colors, the vibrancy) need a CLI that makes that recipe; other changes, including exact color tokens, a part's colors, the mode and the base, save as usual.",
        jsv::string(recipe),
        cli_version()
    )
}

/// `noteSavedColors(cwd, slug, data)`: what a theme's colors come from as
/// saved, read as the settings reader reads the file.
pub fn note_saved_colors(cwd: &Path, slug: &str, data: &Value) {
    let dir = theme_dir(cwd, slug);
    SAVED_COLORS.with(|m| m.borrow_mut().insert(dir.clone(), palette_made_from_key(Some(data))));
    LOADED_SETTINGS.with(|m| m.borrow_mut().insert(dir, data.clone()));
}

/// `settingsBeforeChange(cwd, slug)`.
pub fn settings_before_change(cwd: &Path, slug: &str) -> Option<Value> {
    let dir = theme_dir(cwd, slug);
    LOADED_SETTINGS.with(|m| m.borrow().get(&dir).cloned()).or_else(|| saved_theme(cwd, slug))
}

fn key_part(v: Option<&Value>) -> String {
    sval(v).to_lowercase()
}

/// `paletteMadeFromKey(d)`.
pub fn palette_made_from_key(d: Option<&Value>) -> Option<String> {
    let d = d.filter(|d| truthy(Some(d)))?;
    let settings = objs(d.get("settings"));
    let accent_dial = settings.iter().any(|x| is(x, "source", "dial") && is(x, "thing", "accent") && !has(x, "on") && !has(x, "mode"));
    let list: Vec<Value> = settings
        .iter()
        .filter(|x| {
            (is(x, "source", "dial") && !has(x, "on") && x.get("thing").and_then(|t| t.as_str()).map(|t| PALETTE_DIALS.contains(&t) || t == "vibrancy").unwrap_or(false))
                || (!accent_dial && token_setting(x, "--color-accent"))
        })
        .map(|x| lit(&[x.get("source"), x.get("thing"), x.get("value"), x.get("mode")].iter().map(|v| key_part(*v)).collect::<Vec<_>>().join("|")))
        .collect();
    Some(json::stringify(&Value::Array(list), 0))
}

/// `paletteColorKey(d)`.
pub fn palette_color_key(d: Option<&Value>) -> Option<String> {
    let d = d.filter(|d| truthy(Some(d)))?;
    let settings = objs(d.get("settings"));
    let colors: Vec<Value> = settings
        .iter()
        .filter(|x| {
            (is(x, "source", "dial") && x.get("thing").and_then(|t| t.as_str()).map(|t| PALETTE_DIALS.contains(&t) || t == "vibrancy").unwrap_or(false))
                || (is(x, "source", "token") && crate::commands::experimental::theme_editor::compiler::is_color_token(&sval(x.get("thing"))))
        })
        .map(|x| {
            lit(&["source", "thing", "value", "on", "when", "state", "mode"].iter().map(|k| key_part(x.get(*k))).collect::<Vec<_>>().join("|"))
        })
        .collect();
    let mut m = Map::new();
    m.insert("mode".into(), jsv::present(d.get("mode")).cloned().unwrap_or_else(|| lit("both")));
    m.insert("like".into(), jsv::present(d.get("like")).cloned().unwrap_or(Value::Null));
    m.insert("colors".into(), Value::Array(colors));
    Some(json::stringify(&Value::Object(m), 0))
}

/// `paletteRecipeUnknown(cwd, slug)`.
pub fn palette_recipe_unknown(cwd: &Path, slug: &str) -> bool {
    let config = read_config(&cwd.join(palette_files(slug).config));
    newer_recipe(config.as_ref().and_then(|c| c.get("recipe"))).is_some()
}

/// `generate(config, file, cwd)`: the candidate, or the editor's refusal.
pub fn generate(config: &Value, file: &str, _cwd: Option<&Path>) -> R<Value> {
    let recipe = config.get("recipe");
    if let Some(r) = jsv::present(recipe) {
        if !r.as_str().map(|s| PALETTE_RECIPES.contains(&s)).unwrap_or(false) {
            if newer_recipe(Some(r)).is_some() {
                return not_cloned("experimental theme editor: newerRecipeRefusal (cliUpdateStep)");
            }
            return Err(aerr(
                format!(
                    "{file}: this theme's colors name the palette recipe {}, which no Astryx CLI makes. Fix that part of the file by hand: set \"recipe\" to one of the recipes this CLI ({}) knows, {}. Nothing was changed.",
                    jsv::string(Some(r)),
                    cli_version(),
                    PALETTE_RECIPES.join(", ")
                ),
                vec![],
                "ERR_PALETTE_GENERATION",
            ));
        }
    }
    generate_tonal_palette(config).map_err(|e| {
        let e = e.strip_suffix('.').unwrap_or(&e).to_string();
        aerr(
            format!("{file}: the colors could not be generated: {e}. Fix that part of the file by hand, or remove it. Nothing was changed."),
            vec![sugg(format!("{P} how colors"), "how the colors are made")],
            "ERR_PALETTE_GENERATION",
        )
    })
}

/// What the config writer decided (`PalettePlan`).
pub struct Plan {
    pub config: Value,
    pub notes: Vec<String>,
    pub fills: IndexMap<String, Fill>,
    pub stored: bool,
}

/// `storedCandidate(cwd, slug, config)`.
fn stored_candidate(cwd: &Path, slug: &str, config: &Value) -> Option<Value> {
    let f = palette_files(slug);
    let data = palette_data(&read_text(&cwd.join(&f.palette))?)?;
    let pal = data.0;
    let first = pal.as_object().and_then(|m| json::js_key_order(m.clone()).into_iter().next().map(|(_, v)| v));
    let mut stops: Vec<f64> = match config.get("stops") {
        Some(Value::Array(a)) => a.iter().map(|v| mp::num_of(Some(v))).collect(),
        _ => {
            let ramp = first.as_ref().and_then(|f| jsv::present(f.get("light")).or_else(|| jsv::present(f.get("dark"))).cloned());
            js_keys(ramp.as_ref()).iter().map(|k| mp::js_to_number(k)).collect()
        }
    };
    stops.sort_by(|a, b| js_cmp(a - b));
    let mut m = Map::new();
    m.insert("schemaVersion".into(), Value::from(1));
    m.insert("status".into(), lit("candidate"));
    if let Some(r) = config.get("recipe") {
        m.insert("recipe".into(), r.clone());
    }
    m.insert("black".into(), lit(&data.1.unwrap_or_else(|| gen::PALETTE_BLACK.into())));
    m.insert("white".into(), lit(&data.2.unwrap_or_else(|| gen::PALETTE_WHITE.into())));
    m.insert("stops".into(), Value::Array(stops.into_iter().map(json::num).collect()));
    m.insert("palette".into(), pal);
    Some(Value::Object(m))
}

/// `paletteKeptAsSaved(cwd, slug, data, base)`.
pub fn kept_as_saved(cwd: &Path, slug: &str, data: &PData, base: &Value) -> bool {
    plan_palette(cwd, slug, data, base).map(|p| p.map(|p| p.stored).unwrap_or(false)).unwrap_or(false)
}

/// `candidateOf(cwd, slug, plan)`.
fn candidate_of(cwd: &Path, slug: &str, plan: &Plan) -> R<Value> {
    if plan.stored {
        return Ok(stored_candidate(cwd, slug, &plan.config).unwrap_or(Value::Null));
    }
    generate(&plan.config, &palette_files(slug).config, Some(cwd))
}

fn reader_rgb(v: &str) -> Option<[f64; 3]> {
    crate::commands::experimental::theme_editor::css_color::parse_color(v)
}

fn reader_alpha(v: &str) -> f64 {
    crate::commands::experimental::theme_editor::css_color::alpha_of(v)
}

/// What `paletteContext` gives the mapping, kept so the closures can borrow it.
pub struct Ctx {
    own: Obj,
    settings: Vec<Obj>,
    base: Value,
    token_defaults: Map<String, Value>,
    slug: String,
    shown: Vec<&'static str>,
}

impl Ctx {
    pub fn new(cwd: &Path, slug: &str, data: &PData, base: &Value, token_defaults: &Map<String, Value>) -> Ctx {
        Ctx { own: own_source_token_values(cwd, slug), settings: data.settings.clone(), base: base.clone(), token_defaults: token_defaults.clone(), slug: slug.into(), shown: modes_of(&data.mode) }
    }

    fn setting_of(&self, token: &str, m: &str) -> Option<Value> {
        jsv::present(self.own.get(token)).cloned().or_else(|| {
            self.settings
                .iter()
                .rev()
                .find(|s| token_setting(s, token) && (!has(s, "mode") || is(s, "mode", m)))
                .and_then(|s| s.get("value").cloned())
        }).filter(|v| !jsv::is_undef(Some(v)))
    }

    fn color_in(&self, value: Option<&Value>, m: &str, seen: &mut HashSet<String>) -> Option<String> {
        let v = crate::commands::experimental::theme_editor::jsr::trim(&sval(value)).to_string();
        if v.is_empty() {
            return None;
        }
        if reader_rgb(&v).is_some() {
            return Some(v);
        }
        let f = crate::commands::experimental::theme_editor::jsr::exec(r"^([a-z-]+)\((.*)\)$", "is", &v)?;
        let name = f[1].clone().unwrap_or_default().to_lowercase();
        let inner = f[2].clone().unwrap_or_default();
        if name == "light-dark" {
            let halves = crate::commands::experimental::theme_editor::css_color::split_top(&inner, ',');
            return if halves.len() == 2 { self.color_in(Some(&lit(&halves[if m == "dark" { 1 } else { 0 }])), m, seen) } else { None };
        }
        if name != "var" {
            let put = crate::commands::experimental::theme_editor::jsr::replace_fn(r"var\(\s*(--[a-z0-9-]+)\s*\)", "gi", &v, |g| {
                let t = g[1].unwrap_or("");
                let mut s2 = seen.clone();
                self.color_in(Some(&lit(&format!("var({t})"))), m, &mut s2).unwrap_or_else(|| g[0].unwrap_or("").to_string())
            });
            return (put != v && reader_rgb(&put).is_some()).then_some(put);
        }
        let parts = crate::commands::experimental::theme_editor::css_color::split_top(&inner, ',');
        let t = crate::commands::experimental::theme_editor::jsr::trim(parts.first().map(|s| s.as_str()).unwrap_or("")).to_string();
        if !crate::commands::experimental::theme_editor::jsr::test(r"^--[a-z0-9-]+$", "i", &t) || seen.contains(&t) {
            return None;
        }
        seen.insert(t.clone());
        let read = match self.setting_of(&t, m) {
            Some(set) => self.color_in(Some(&set), m, seen),
            None => {
                let b = self.base.get(m).and_then(|x| x.get(&t)).cloned();
                self.color_in(b.as_ref(), m, seen)
            }
        };
        read.or_else(|| if parts.len() > 1 { self.color_in(Some(&lit(&parts[1..].join(","))), m, seen) } else { None })
    }

    fn set_exactly(&self, token: &str) -> bool {
        self.settings.iter().any(|s| token_setting(s, token))
    }

    fn set_line(&self, thing: &str, value: &str, mode: Option<&str>) -> String {
        format!(
            "{P} set {} {thing} {}{}",
            self.slug,
            crate::discovery::package_manager::quote_command_argument(value),
            mode.map(|m| format!(" --mode {m}")).unwrap_or_default()
        )
    }

    /// Runs `f` with the mapping's context over this one.
    pub fn with<T>(&self, f: impl FnOnce(&Context) -> T) -> T {
        let has = |t: &str| self.token_defaults.contains_key(t);
        let setting_of = |t: &str, m: &str| self.setting_of(t, m);
        let color_in = |v: &Value, m: &str| self.color_in(Some(v), m, &mut HashSet::new());
        let set_exactly = |t: &str| self.set_exactly(t);
        let set_line = |a: &str, b: &str, c: Option<&str>| self.set_line(a, b, c);
        let ctx = Context {
            base: Some(&self.base),
            editor: true,
            has: &has,
            rgb: &reader_rgb,
            alpha: &reader_alpha,
            setting_of: Some(&setting_of),
            color_in: Some(&color_in),
            set_exactly: Some(&set_exactly),
            set_line: Some(&set_line),
            shown: Some(self.shown.clone()),
        };
        f(&ctx)
    }
}

fn sv(v: &Value) -> String {
    jsv::string(Some(v))
}

fn strict_num_eq(v: Option<&Value>, n: f64) -> bool {
    v.and_then(|v| if v.is_number() { v.as_f64() } else { None }) == Some(n)
}

#[path = "palette_sync.rs"]
mod sync;
pub use sync::*;

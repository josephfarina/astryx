//! Port of the palette sync and mapping in `_palette.mjs` (and
//! `keepShades` of `_settings.mjs`).

use super::err::{not_cloned, R};
use super::jsv;
use super::types::{Base, Setting, ThemeData};
use crate::json::{Map, Value};
use std::path::Path;

/// The color dials (`PALETTE_DIALS`).
pub const PALETTE_DIALS: [&str; 6] = ["accent", "neutral", "success", "warning", "danger", "info"];

/// `STATUS_TOKEN`: the Core token word of each status family, in order.
pub const STATUS_TOKEN: [(&str, &str); 4] = [("success", "success"), ("warning", "warning"), ("danger", "error"), ("info", "info")];

pub fn status_token(dial: &str) -> Option<&'static str> {
    STATUS_TOKEN.iter().find(|(d, _)| *d == dial).map(|(_, w)| *w)
}

/// `paletteToken(dial)`.
pub fn palette_token(dial: &str) -> String {
    match dial {
        "accent" => "--color-accent".into(),
        "neutral" => "--color-background-surface".into(),
        d => format!("--color-{}", status_token(d).map(str::to_string).unwrap_or_else(|| "undefined".into())),
    }
}

/// `String(v ?? '')`.
pub fn sval(v: Option<&Value>) -> String {
    match jsv::present(v) {
        None => String::new(),
        Some(x) => jsv::string(Some(x)),
    }
}

/// `x?.[key] === s`.
fn is(x: &Setting, key: &str, s: &str) -> bool {
    x.get(key).and_then(|v| v.as_str()) == Some(s)
}

/// `Boolean(x[key])`.
fn has(x: &Setting, key: &str) -> bool {
    jsv::truthy(x.get(key))
}

/// `seedOf(value)`: the opaque color a color dial value grows from.
pub fn seed_of(value: &str) -> Option<String> {
    let rgb = super::css_color::parse_color(value)?;
    (super::css_color::alpha_of(value) >= 1.0).then(|| super::css_color::hex(&rgb))
}

/// `modesOf(data)`.
pub fn modes_of(mode: &str) -> Vec<&'static str> {
    match mode {
        "light-only" => vec!["light"],
        "dark-only" => vec!["dark"],
        _ => vec!["light", "dark"],
    }
}

/// `lightHalf(value)`.
fn light_half(value: Option<&str>) -> String {
    let v = super::jsr::trim(value.unwrap_or("")).to_string();
    match super::jsr::exec(r"^light-dark\((.*)\)$", "is", &v) {
        Some(m) => {
            let inner = m[1].clone().unwrap_or_default();
            super::jsr::trim(super::css_color::split_top(&inner, ',').first().map(|s| s.as_str()).unwrap_or("")).to_string()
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
        m.insert("id".into(), Value::String(self.id.clone()));
        m.insert("dial".into(), Value::String(self.dial.clone()));
        m.insert("seed".into(), Value::String(self.seed.clone()));
        m.insert("value".into(), self.value.clone());
        m.insert("source".into(), self.source.clone().map(Value::String).unwrap_or(Value::Null));
        if let Some(o) = &self.only {
            m.insert("only".into(), Value::String(o.clone()));
        }
        Value::Object(m)
    }
}

/// `dialFamilies(data, own)`.
pub fn dial_families(settings: &[Setting], own: &Map<String, Value>) -> Vec<DialFamily> {
    let mut out = Vec::new();
    for dial in PALETTE_DIALS {
        let s = settings.iter().rev().find(|x| is(x, "source", "dial") && is(x, "thing", dial) && !has(x, "on") && !has(x, "mode"));
        let in_effect = if dial == "neutral" {
            None
        } else {
            let tok = palette_token(dial);
            let v = own.get(&tok).map(|v| sval(Some(v)));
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
        let raws: Vec<&Setting> = settings
            .iter()
            .filter(|x| is(x, "source", "token") && is(x, "thing", "--color-accent") && !has(x, "on") && !has(x, "when") && !has(x, "state"))
            .collect();
        let mode_of = |x: &Setting| -> Option<String> { jsv::present(x.get("mode")).map(|m| jsv::string(Some(m))) };
        let last = |ok: &dyn Fn(Option<&Value>) -> bool| raws.iter().rev().find(|x| ok(x.get("mode"))).copied();
        let light = last(&|m| !jsv::truthy(m) || m.and_then(|v| v.as_str()) == Some("light")).or_else(|| last(&|m| m.and_then(|v| v.as_str()) == Some("dark")));
        let seed = light.and_then(|l| seed_of(&sval(l.get("value"))));
        let mut modes: Vec<String> = Vec::new();
        for x in &raws {
            let m = mode_of(x).unwrap_or_else(|| "both".into());
            if !modes.contains(&m) {
                modes.push(m);
            }
        }
        let only = (modes.len() == 1 && (modes[0] == "light" || modes[0] == "dark")).then(|| modes[0].clone());
        if let (Some(light), Some(seed)) = (light, seed) {
            out.insert(
                0,
                DialFamily { id: "accent".into(), dial: "accent".into(), seed, value: light.get("value").cloned().unwrap_or(Value::Null), source: None, only },
            );
        }
    }
    out
}

/// `derivedStatusWords(data)`.
pub fn derived_status_words(settings: &[Setting]) -> Vec<String> {
    let fams = dial_families(settings, &Map::new());
    if fams.is_empty() {
        return vec![];
    }
    STATUS_TOKEN.iter().filter(|(d, _)| !fams.iter().any(|f| f.id == *d)).map(|(_, w)| w.to_string()).collect()
}

/// `syncPalette(cwd, slug, data, base)`: the palette files written for the
/// theme's colors; the notes it gives. Writes go through `super::files`.
pub fn sync_palette(_ctx: &super::context::Ctx, _cwd: &Path, _slug: &str, _data: &ThemeData, _base: &Base) -> R<Vec<String>> {
    not_cloned("experimental theme editor: syncPalette")
}

/// `paletteMapping(cwd, slug, data, base, tokenDefaults)`.
pub fn palette_mapping(_cwd: &Path, _slug: &str, data: &ThemeData, _base: &Base, _token_defaults: &Map<String, Value>) -> R<Value> {
    if dial_families(&data.settings, &Map::new()).is_empty() {
        return Ok(Value::Null);
    }
    not_cloned("experimental theme editor: paletteMapping")
}

/// `keepShades(pal, kept, base)`.
pub fn keep_shades(pal: Value, kept: Option<&Value>, _base: &Base) -> R<Value> {
    if pal.is_null() || jsv::present(kept).is_none() {
        return Ok(pal);
    }
    not_cloned("experimental theme editor: keepShades")
}

/// `syncPaletteRefs(cwd, slug, source, pal)`.
pub fn sync_palette_refs(_ctx: &super::context::Ctx, _cwd: &Path, _slug: &str, _source: &str, _pal: &Value) -> R<()> {
    not_cloned("experimental theme editor: syncPaletteRefs")
}

/// `paletteKeptAsSaved(cwd, slug, data, base)`.
pub fn palette_kept_as_saved(_cwd: &Path, _slug: &str, _data: &ThemeData, _base: &Base) -> R<bool> {
    not_cloned("experimental theme editor: paletteKeptAsSaved")
}

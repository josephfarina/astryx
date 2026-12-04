//! What a change keeps of the build before it (`_settings.mjs`): the
//! shades the settings module shows (`stopsIn`, `paletteStopsOnly`), its
//! whole-theme radii (`radiiIn`), and the undo step written with them
//! (`stepText`, `withBuilt`).

use super::compile::js::{js_str, sf, Obj};
use super::jsr;
use super::load::{entries_readable, settings_json, settings_shape_ok};
use super::types::ThemeData;
use crate::json::{Map, Value};
use std::path::Path;

const KEPT_PAIRS_LINE: &str = "// Palette kept as saved: a palette token a setting covers is written as a pair.";

fn half_of(text: &str) -> Value {
    let stop = r#"^palette(?:\.([a-z][\w]*)|\["([a-z][\w-]*)"\])\.(?:light|dark)\[(\d+(?:\.\d+)?)\](?: \+ '([0-9a-f]{2})')?$"#;
    let mut m = Map::new();
    let num = |s: &str| crate::json::num(s.parse::<f64>().unwrap_or(0.0));
    if let Some(g) = jsr::exec(stop, "", text) {
        m.insert("family".into(), Value::String(g[1].clone().or(g[2].clone()).unwrap_or_default()));
        m.insert("stop".into(), num(g[3].as_deref().unwrap_or("0")));
        if let Some(a) = g[4].clone() {
            m.insert("alpha".into(), Value::String(a));
        }
    } else if text == "palette.white" {
        m.insert("family".into(), Value::String("white".into()));
        m.insert("stop".into(), num("100"));
    } else if text == "palette.black" {
        m.insert("family".into(), Value::String("black".into()));
        m.insert("stop".into(), num("0"));
    } else if text.starts_with("baseIn(") {
        m.insert("family".into(), Value::String("literal".into()));
        m.insert("stop".into(), num("0"));
        m.insert("base".into(), Value::Bool(true));
    } else {
        m.insert("family".into(), Value::String("literal".into()));
        m.insert("stop".into(), num("0"));
        m.insert("color".into(), serde_json::from_str(text).unwrap_or(Value::Null));
    }
    Value::Object(m)
}

/// `stopsIn(source, literals)`: the shades a settings module shows, token
/// to its light and dark half.
pub fn stops_in(source: &str, literals: bool) -> Value {
    let half = r#"(palette(?:\.[a-z][\w]*|\["[a-z][\w-]*"\])\.(?:light|dark)\[\d+(?:\.\d+)?\](?: \+ '[0-9a-f]{2}')?|palette\.(?:white|black)|"[^"\\\n]*"|baseIn\("--[\w-]+", '(?:light|dark)'\))"#;
    let pair = format!(r#""(--[\w-]+)": \[\s*{half},\s*{half}\s*\]"#);
    let mut out = Map::new();
    out.insert("lifted parts".into(), Value::Bool(jsr::test(r#""components":[\s\S]*"--color-text-secondary""#, "", source)));
    for m in jsr::match_all(&pair, "g", source) {
        let light = half_of(m[2].as_deref().unwrap_or(""));
        let dark = half_of(m[3].as_deref().unwrap_or(""));
        if !literals && light["family"] == "literal" && dark["family"] == "literal" {
            continue;
        }
        let mut p = Map::new();
        p.insert("light".into(), light);
        p.insert("dark".into(), dark);
        out.insert(m[1].clone().unwrap_or_default(), Value::Object(p));
    }
    Value::Object(out)
}

/// `tokenWrites(d)`: the color tokens the whole-theme token settings write,
/// with the modes each writes.
fn token_writes(settings: &[Obj]) -> Vec<(String, Vec<&'static str>)> {
    let whole = |x: &Obj| sf(x, "source") == Some("token") && super::compiler::is_color_token(&js_str(x.get("thing"))) && !super::compile::js::truthy(x, "on") && !super::compile::js::truthy(x, "when") && !super::compile::js::truthy(x, "state");
    let own: Vec<String> = settings.iter().filter(|x| whole(x)).map(|x| js_str(x.get("thing"))).collect();
    let mut out = vec![];
    for x in settings.iter().filter(|x| whole(x)) {
        let modes: Vec<&'static str> = match sf(x, "mode") {
            Some("light") => vec!["light"],
            Some("dark") => vec!["dark"],
            _ => vec!["light", "dark"],
        };
        let thing = js_str(x.get("thing"));
        out.push((thing.clone(), modes.clone()));
        for (k, to) in super::writer::source::FOLLOWS {
            if *to == thing && !own.iter().any(|o| o == k) {
                out.push((k.to_string(), modes.clone()));
            }
        }
    }
    out
}

/// `paletteStopsOnly(kept, d, module)`: the kept shades less what the
/// token settings write themselves.
pub fn palette_stops_only(kept: Value, settings: Option<&[Obj]>, module: Option<&str>) -> Value {
    let pairs = module.unwrap_or("").contains(KEPT_PAIRS_LINE);
    let (Some(mut out), Some(settings)) = (kept.as_object().cloned(), settings) else { return kept };
    let mapped = || {
        let mut m = Map::new();
        m.insert("family".into(), Value::String("mapped".into()));
        m.insert("stop".into(), crate::json::num(0.0));
        Value::Object(m)
    };
    for (token, modes) in token_writes(settings) {
        if !out.contains_key(&token) && pairs {
            continue;
        }
        let mut next = match out.get(&token).and_then(|v| v.as_object()) {
            Some(o) => o.clone(),
            None => {
                let mut m = Map::new();
                m.insert("light".into(), mapped());
                m.insert("dark".into(), mapped());
                m
            }
        };
        for m in modes {
            next.insert(m.into(), mapped());
        }
        out.insert(token, Value::Object(next));
    }
    Value::Object(out)
}

/// The settings of a theme's data as JSON entries.
pub fn entries_of(d: &ThemeData) -> Vec<Obj> {
    d.settings.iter().map(|s| s.fields.clone()).collect()
}

/// `radiiIn(source)`: the whole-theme radii a settings module writes.
pub fn radii_in(source: &str) -> Option<Value> {
    let mut out = Map::new();
    for m in jsr::match_all(r#"^ {4}"(--radius-(?:element|inner|container|page))": "([^"]+)""#, "gm", source) {
        out.insert(m[1].clone().unwrap_or_default(), Value::String(m[2].clone().unwrap_or_default()));
    }
    if out.is_empty() {
        None
    } else {
        Some(Value::Object(out))
    }
}

/// `builtOf(radii, stops)`.
fn built_of(radii: Option<&Value>, stops: Option<&Value>) -> Option<Value> {
    if radii.is_none() && stops.is_none() {
        return None;
    }
    let mut m = Map::new();
    if let Some(r) = radii {
        m.insert("radii".into(), r.clone());
    }
    if let Some(s) = stops {
        m.insert("stops".into(), s.clone());
    }
    Some(Value::Object(m))
}

fn with_key(data: &Value, built: Value) -> Value {
    let mut d = data.as_object().cloned().unwrap_or_default();
    d.insert("built".into(), built);
    Value::Object(d)
}

/// `withBuilt(text, radii, stops)`.
fn with_built(text: &str, radii: Option<&Value>, stops: Option<&Value>) -> String {
    let Some(built) = built_of(radii, stops) else { return text.to_string() };
    let Some(data) = settings_json(text).filter(settings_shape_ok) else { return text.to_string() };
    format!("{}\n", crate::json::stringify(&with_key(&data, built), 2))
}

/// `stepText(text, cwd, radii, stops)`: the undo step of the settings
/// before a change, as a change reads them, with what their build showed.
pub fn step_text(text: &str, cwd: &Path, radii: Option<&Value>, stops: Option<&Value>) -> String {
    let Some(mut data) = settings_json(text).filter(entries_readable) else { return text.to_string() };
    let as_written = crate::json::stringify(&data, 0);
    super::load::read_as_meant(&mut data, cwd, None);
    if crate::json::stringify(&data, 0) != as_written {
        let out = match built_of(radii, stops) {
            Some(b) => with_key(&data, b),
            None => data,
        };
        format!("{}\n", crate::json::stringify(&out, 2))
    } else {
        with_built(text, radii, stops)
    }
}

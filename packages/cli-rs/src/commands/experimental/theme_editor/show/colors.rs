//! `colorsReport` and `colorFiles` (`_edit.mjs`): the colors part of
//! `show`: the vibrancy, each color with its seed and the shade each token
//! uses in each mode (an exact setting, the theme's own source or a token
//! it follows winning over the generated shade, and said so), the notes on
//! the shade choices, and the pairings that fail their contrast, each with
//! the line that passes it.

use crate::commands::experimental::theme_editor::compile::js::{js_str, Obj};
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::jsv::truthy;
use crate::commands::experimental::theme_editor::palette;
use crate::commands::experimental::theme_editor::tables::P;
use crate::commands::experimental::theme_editor::types::{Resolved, ThemeData};
use crate::commands::experimental::theme_editor::writer::source::FOLLOWS;
use crate::commands::theme_build::palette::mapping::is_look_token;
use crate::discovery::package_manager::quote_command_argument;
use crate::json::{Map, Value};
use indexmap::IndexMap;

/// What `colorsReport` gives.
pub struct ColorsReport {
    pub vibrancy: Value,
    pub colors: Vec<Value>,
    pub color_notes: Vec<String>,
    /// The pairings that fail their contrast, each `{problem, fix}`.
    pub color_problems: Vec<Value>,
}

type ByMode = IndexMap<String, (Option<String>, Option<String>)>;

fn set_mode(by: &mut ByMode, k: &str, m: &str, v: String) {
    let e = by.entry(k.to_string()).or_insert((None, None));
    if m == "light" {
        e.0 = Some(v);
    } else {
        e.1 = Some(v);
    }
}

fn get_mode<'a>(by: &'a ByMode, k: &str, m: &str) -> Option<&'a String> {
    by.get(k).and_then(|e| if m == "light" { e.0.as_ref() } else { e.1.as_ref() })
}

fn follows(k: &str) -> Option<&'static str> {
    FOLLOWS.iter().find(|(a, _)| *a == k).map(|(_, to)| *to)
}

fn built_of<'a>(built: Option<&'a Resolved>, m: &str, k: &str) -> Option<&'a String> {
    let b = built?;
    if m == "light" { b.light.get(k) } else { b.dark.get(k) }
}

/// `shade(r)`: a palette stop as the colors list names it.
fn shade(r: &Value) -> String {
    let family = js_str(r.get("family"));
    let color = js_str(r.get("color"));
    if family == "black" || family == "white" {
        return format!("{family} {color}");
    }
    format!(
        "{}{}{} {color}{}",
        if truthy(r.get("family")) { format!("{family} ") } else { String::new() },
        js_str(r.get("stop")),
        if truthy(r.get("alpha")) { format!(" at opacity {}", js_str(r.get("alpha"))) } else { String::new() },
        if truthy(r.get("exact")) { " (your exact color)" } else { "" }
    )
}

/// `new RegExp(`${k.replace(/[-]/g, '\\-')}(?![\\w-])`).test(n)`.
fn names_token(k: &str, n: &str) -> bool {
    jsr::test(&format!("{}(?![\\w-])", k.replace('-', "\\-")), "", n)
}

/// `colorsReport(pal, data, built, slug, own)`.
pub fn colors_report(pal: &Value, data: &ThemeData, built: Option<&Resolved>, slug: &str, own: &Map<String, Value>) -> ColorsReport {
    if pal.is_null() {
        return ColorsReport { vibrancy: Value::Null, colors: vec![], color_notes: vec![], color_problems: vec![] };
    }
    let modes = data.modes();
    let settings: Vec<Obj> = palette::fields(&data.settings);
    let tokens: Vec<(String, Value)> = pal.get("tokens").and_then(|t| t.as_object()).map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    let plain = |x: &Obj, k: &str| truthy(x.get(k));
    // What the user set for each token exactly, in each mode.
    let mut exact_by: ByMode = IndexMap::new();
    for s in &settings {
        if js_str(s.get("source")) == "token" && !plain(s, "on") && !plain(s, "when") && !plain(s, "state") {
            let ms: Vec<String> = if plain(s, "mode") { vec![js_str(s.get("mode"))] } else { vec!["light".into(), "dark".into()] };
            for m in ms {
                set_mode(&mut exact_by, &js_str(s.get("thing")), &m, js_str(s.get("value")));
            }
        }
    }
    // Tokens the theme's own source sets to another value than generated,
    // and tokens that follow another the theme sets exactly.
    let mut own_by: ByMode = IndexMap::new();
    let mut follow_by: ByMode = IndexMap::new();
    for (k, v) in &tokens {
        for m in ["light", "dark"] {
            let Some(now) = built_of(built, m, k).filter(|x| !x.is_empty()) else { continue };
            if get_mode(&exact_by, k, m).map(|x| !x.is_empty()).unwrap_or(false) {
                continue;
            }
            if jsr::trim(now).to_lowercase() == jsr::trim(&js_str(v[m].get("color"))).to_lowercase() {
                continue;
            }
            let to_follow = follows(k).map(|f| get_mode(&exact_by, f, m).is_some()).unwrap_or(false) && !own.contains_key(k);
            set_mode(if to_follow { &mut follow_by } else { &mut own_by }, k, m, now.clone());
        }
    }
    let shades = |v: &Value| modes.iter().map(|m| format!("{m} {}", shade(&v[*m]))).collect::<Vec<_>>().join(", ");
    // The pairings the color config checked, in the theme's modes; one the
    // theme's own source changed no longer holds.
    let pairings: Vec<Value> = pal
        .get("contrast")
        .and_then(|c| c.as_array())
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|c| modes.contains(&js_str(c.get("mode")).as_str()))
        .filter(|c| {
            let m = js_str(c.get("mode"));
            get_mode(&own_by, &js_str(c.get("token")), &m).is_none() && get_mode(&own_by, &js_str(c.get("against")), &m).is_none()
        })
        .collect();
    let pairing_note = |c: &Value| -> String {
        if truthy(c.get("note")) {
            return js_str(c.get("note"));
        }
        let (token, mode, against, stop) = (js_str(c.get("token")), js_str(c.get("mode")), js_str(c.get("against")), js_str(c.get("stop")));
        if truthy(c.get("pass")) {
            format!("{token} {mode}: shade {stop}, not {}, so it reads at {}:1 on {against}", js_str(c.get("preferred")), js_str(c.get("ratio")))
        } else {
            format!("{token} {mode}: only {}:1 on {against} at shade {stop} (needs {}:1)", js_str(c.get("ratio")), js_str(c.get("needs")))
        }
    };
    // The category colors, chart colors and status roles: what a themed look
    // gave up to write them, or that the build still shows the base theme's
    // where the palette now derives them.
    let look_note = || -> Vec<String> {
        let said = palette::category_notes(pal, "", slug, palette::vibrancy_takes(&settings, own));
        let c = &pal["categories"];
        if c.is_null() || js_str(c.get("badges")) != "derived" || js_str(c.get("chart")) != "derived" {
            return said;
        }
        let words = palette::derived_status_words(&settings);
        let status = format!("^--color-(?:(?:on|text|icon|border)-)?(?:{})(?:-muted)?$", if words.is_empty() { "(?!)".to_string() } else { words.join("|") });
        let behind = tokens
            .iter()
            .filter(|(k, v)| {
                (is_look_token(k) || jsr::test(&status, "", k))
                    && !own.contains_key(k.as_str())
                    && !settings.iter().any(|x| js_str(x.get("source")) == "token" && js_str(x.get("thing")) == **k && !plain(x, "on") && !plain(x, "when"))
                    && modes.iter().any(|m| built_of(built, m, k).filter(|b| !b.is_empty()).map(|b| jsr::trim(b).to_lowercase() != js_str(v[*m].get("color")).to_lowercase()).unwrap_or(false))
            })
            .count();
        if behind == 0 {
            return said;
        }
        let mut out = said;
        out.push(format!(
            "category, chart and status colors still show the base theme's in this build ({behind} values): your palette grows them from your look now, and the next change rebuilds them, for example {P} set {slug} vibrancy {}",
            js_str(pal.get("vibrancy"))
        ));
        out
    };
    let colors: Vec<Value> = pal
        .get("families")
        .and_then(|f| f.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|fam| {
            let mut toks = Map::new();
            for (k, v) in &tokens {
                if v.get("family") != fam.get("id") || is_look_token(k) {
                    continue;
                }
                let text = if exact_by.contains_key(k) || own_by.contains_key(k) || follow_by.contains_key(k) {
                    modes
                        .iter()
                        .map(|m| {
                            if let Some(x) = get_mode(&exact_by, k, m) {
                                format!("{m} {x} (your exact setting wins over the generated {})", shade(&v[*m]))
                            } else if let Some(x) = get_mode(&own_by, k, m) {
                                format!("{m} {x} (your change in {slug}.theme.ts wins over the generated {})", shade(&v[*m]))
                            } else if let Some(x) = get_mode(&follow_by, k, m) {
                                format!("{m} {x} (follows your {}, over the generated {})", follows(k).unwrap_or(""), shade(&v[*m]))
                            } else {
                                format!("{m} {}", shade(&v[*m]))
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                } else {
                    shades(v)
                };
                toks.insert(k.clone(), Value::String(text));
            }
            let mut o = Map::new();
            o.insert("color".into(), fam.get("id").cloned().unwrap_or(Value::Null));
            o.insert("seed".into(), fam.get("seed").cloned().unwrap_or(Value::Null));
            o.insert("tokens".into(), Value::Object(toks));
            Value::Object(o)
        })
        .collect();
    let own_keys: Vec<&String> = own_by.keys().collect();
    let dropped = |n: &str| own_keys.iter().any(|k| names_token(k, n));
    let mut notes: Vec<String> = pal.get("notes").and_then(|n| n.as_array()).map(|a| a.iter().map(|x| js_str(Some(x))).collect()).unwrap_or_default();
    // A note about a token the theme's own source changed is dropped: what
    // it says no longer holds.
    notes.retain(|n| !dropped(n));
    notes.extend(pairings.iter().filter(|c| truthy(c.get("note")) || !truthy(c.get("pass")) || js_str(c.get("stop")) != js_str(c.get("preferred"))).map(pairing_note));
    notes.extend(look_note());
    notes.retain(|n| !dropped(n));
    let color_problems = pairings
        .iter()
        .filter(|c| !truthy(c.get("pass")))
        .map(|c| {
            let fix = c.get("fix").filter(|f| truthy(Some(f))).map(|f| {
                Value::String(format!(
                    "{P} set {slug} {} {}{}",
                    js_str(f.get("thing")),
                    quote_command_argument(&js_str(f.get("value"))),
                    if truthy(f.get("mode")) && modes.len() > 1 { format!(" --mode {}", js_str(f.get("mode"))) } else { String::new() }
                ))
            });
            let mut o = Map::new();
            o.insert("problem".into(), Value::String(pairing_note(c)));
            o.insert("fix".into(), fix.unwrap_or(Value::Null));
            Value::Object(o)
        })
        .collect();
    ColorsReport { vibrancy: pal.get("vibrancy").cloned().unwrap_or(Value::Null), colors, color_notes: notes, color_problems }
}

/// `colorFiles(slug)`: the generated color files of a theme.
pub fn color_files(slug: &str) -> Value {
    let f = palette::palette_files(slug);
    let mut o = Map::new();
    o.insert("config".into(), Value::String(f.config));
    o.insert("module".into(), Value::String(f.palette));
    o.insert("receipt".into(), Value::String(f.receipt));
    Value::Object(o)
}

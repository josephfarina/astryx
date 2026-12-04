//! `changeOnce('set', …)` for a whole-theme dial on a theme whose settings
//! are saved (`_edit.mjs`): the dial checked as typed, written last in
//! place of its earlier value, built and saved with an undo step, and the
//! answer with what moved. Scoped settings, tokens, part properties, the
//! font, type and text-size dials, and themes holding any of those stay
//! not cloned.

use super::commit::{commit_theme, CommitOpts};
use super::compile::js::Obj;
use super::compile::saved::{describe, key_of, saved_setting};
use super::context::Ctx;
use super::err::{not_cloned, Fail, R};
use super::tables::{self, P};
use super::types::{Setting, ThemeData};
use crate::discovery::package_manager::quote_command_argument;
use crate::json::{Map, Value};
use std::path::Path;

fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

fn strs(l: &[String]) -> Value {
    Value::Array(l.iter().map(|x| s(x)).collect())
}

thread_local! {
    /// `seen`: the settings a refused set was checked against, once the
    /// theme loaded and its context was read.
    static SEEN: std::cell::RefCell<Option<(super::check::Data, Option<String>, ThemeData)>> = const { std::cell::RefCell::new(None) };
}

/// `seen.data`, taken: the settings a refusal was checked against.
pub fn take_seen() -> Option<(super::check::Data, Option<String>, ThemeData)> {
    SEEN.with(|x| x.borrow_mut().take())
}

/// A setting that applies to the whole theme: a dial with no scope, or a
/// token with no part scope (a color token may be saved for one mode).
fn whole_dial(x: &Obj) -> bool {
    let t = |k: &str| super::compile::js::truthy(x, k);
    let source = x.get("source").and_then(|v| v.as_str());
    !t("on") && !t("when") && !t("state") && !t("only") && (source == Some("dial") && !t("mode") || source == Some("token"))
}

/// The settings this port sets: the dials (base and mode aside) and the
/// tokens; the others' notes read what is not cloned.
fn dial_ported(thing: &str) -> bool {
    (tables::is_dial(thing) && !["base", "mode"].contains(&thing)) || thing.starts_with("--")
}

/// `styledChanges(before, after, base, drawn)`.
/// `coreAtRest(part, prop, false, everyState)`: what Core writes for a
/// part's property in every look it renders (at rest, or in every state),
/// as written, when they all agree.
pub(crate) fn core_at_rest(ctx: &Ctx, part: &str, prop: &str, every_state: bool) -> Option<String> {
    let at = ctx.c.map.get(part).and_then(|m| m.get("at")).and_then(|a| a.get(prop)).and_then(|a| a.as_object())?;
    let rests: Vec<String> = at
        .iter()
        .filter(|(k, _)| every_state || !super::jsr::test(r"[:\s]|state|open|pressed|checked|\b([\w-]+)=\1\b", "", k))
        .map(|(_, v)| super::jsr::trim(&super::jsv::string(Some(v))).to_string())
        .collect();
    let first = rests.first()?.clone();
    if rests.iter().all(|r| *r == first) && !first.is_empty() {
        Some(first)
    } else {
        None
    }
}

/// `drawnAtRest(part, prop)`.
pub(crate) fn drawn_at_rest(ctx: &Ctx, part: &str, prop: &str) -> Option<String> {
    let rest = core_at_rest(ctx, part, prop, false);
    let r#ref = core_at_rest(ctx, part, prop, true)?;
    if rest.as_deref() == Some(r#ref.as_str()) && r#ref.contains("var(") {
        Some(r#ref)
    } else {
        None
    }
}

pub(crate) fn styled_changes(ctx: &Ctx, before: &Value, after: &Value, base: &Value) -> R<Vec<String>> {
    styled_changes_with(ctx, before, after, base, true)
}

/// `coreAtRest(part, prop, true)`: what Core writes for a part's property
/// at rest, as drawn before the change (the theme's own token values
/// first, then the base theme's and Core's), when every rest look agrees.
pub(crate) fn core_at_rest_resolved(ctx: &Ctx, part: &str, prop: &str, compiled_before: &Value, base: &Value) -> Option<String> {
    let at = ctx.c.map.get(part).and_then(|m| m.get("at")).and_then(|a| a.get(prop)).and_then(|a| a.as_object())?;
    let rests: Vec<String> = at.iter().filter(|(k, _)| !super::jsr::test(r"[:\s]|state|open|pressed|checked|\b([\w-]+)=\1\b", "", k)).map(|(_, v)| super::jsv::string(Some(v))).collect();
    if rests.is_empty() {
        return None;
    }
    let empty = Map::new();
    let own = compiled_before.get("tokens").and_then(|t| t.as_object()).unwrap_or(&empty);
    let defaults = super::parts::token_defaults(&ctx.project);
    let own_value = |m: &str, t: &str| -> Option<String> {
        let v = own.get(t).filter(|v| !v.is_null())?;
        if let Value::Array(a) = v {
            return Some(super::jsv::string(a.get(if m == "dark" { 1 } else { 0 }).or(a.first())));
        }
        let text = super::jsv::string(Some(v));
        match super::jsr::exec(r"^light-dark\(\s*([^,]+?)\s*,\s*(.+?)\s*\)$", "", &text) {
            Some(p) => p[if m == "dark" { 2 } else { 1 }].clone(),
            None => Some(text),
        }
    };
    let resolve_one = |m: &str, rest: &str| -> String {
        let mut v = rest.to_string();
        for _ in 0..6 {
            if !v.contains("var(") {
                break;
            }
            v = super::jsr::replace_with(r"var\(\s*(--[a-z0-9-]+)\s*(?:,\s*([^()]*))?\)", "gi", &v, |g, _| {
                let t = g[1].unwrap_or("");
                own_value(m, t)
                    .or_else(|| base.get(m).and_then(|b| b.get(t)).map(|x| super::jsv::string(Some(x))))
                    .or_else(|| defaults.get(t).map(|x| super::jsv::string(Some(x))))
                    .or_else(|| g[2].map(String::from))
                    .unwrap_or_default()
            });
        }
        super::jsr::trim(&v).to_string()
    };
    let mut all: Vec<String> = vec![];
    for r in &rests {
        for m in ["light", "dark"] {
            let x = resolve_one(m, r);
            if !all.contains(&x) {
                all.push(x);
            }
        }
    }
    (all.len() == 1 && !all[0].is_empty()).then(|| all[0].clone())
}

/// `styledChanges(before, after, base, drawn?)`: with `drawn`, a part's
/// plain rule that only writes what Core draws there already is left out.
pub(crate) fn styled_changes_with(ctx: &Ctx, before: &Value, after: &Value, base: &Value, drawn: bool) -> R<Vec<String>> {
    let mut out: Vec<String> = vec![];
    let plain = |v: Option<&Value>| -> String {
        let t = match v {
            Some(Value::Array(a)) if a.len() == 2 => format!("light-dark({}, {})", super::jsv::string(a.first()), super::jsv::string(a.get(1))),
            Some(Value::Null) | None => String::new(),
            Some(x) => super::jsv::string(Some(x)),
        };
        super::jsr::trim(&super::jsr::replace(r"\s+", "g", &t, " ")).to_lowercase()
    };
    let empty = Map::new();
    let a = before.get("components").and_then(|c| c.as_object()).unwrap_or(&empty);
    let b = after.get("components").and_then(|c| c.as_object()).unwrap_or(&empty);
    let keys_of = |x: Option<&Map<String, Value>>, y: Option<&Map<String, Value>>| -> Vec<String> {
        let mut k: Vec<String> = x.map(|m| m.keys().cloned().collect()).unwrap_or_default();
        for key in y.map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default() {
            if !k.contains(&key) {
                k.push(key);
            }
        }
        k
    };
    let st = |v: Option<&Value>| v.map(|x| crate::json::stringify(x, 0)).unwrap_or_default();
    let css_name = |p: &str| if p.starts_with("--") { p.to_string() } else { super::jsr::replace_with(r"[A-Z]", "g", p, |m, _| format!("-{}", m[0].unwrap_or("").to_lowercase())) };
    let is_obj = |v: Option<&Value>| matches!(v, Some(Value::Object(_)) | Some(Value::Array(_)));
    for target in keys_of(Some(a), Some(b)) {
        let at = a.get(&target).and_then(|v| v.as_object());
        let bt = b.get(&target).and_then(|v| v.as_object());
        for key in keys_of(at, bt) {
            let x = at.and_then(|m| m.get(&key)).and_then(|v| v.as_object()).cloned().unwrap_or_default();
            let y = bt.and_then(|m| m.get(&key)).and_then(|v| v.as_object()).cloned().unwrap_or_default();
            for prop in keys_of(Some(&x), Some(&y)) {
                if st(x.get(&prop)) == st(y.get(&prop)) {
                    continue;
                }
                let shown = base.get("components").and_then(|c| c.get(&target)).and_then(|c| c.get(&key)).and_then(|c| c.get(&prop));
                let repeats_base = |was: Option<&Value>, now: Option<&Value>, base_value: Option<&Value>| was.is_none() && base_value.is_some() && !is_obj(base_value) && plain(base_value) == plain(now);
                let where_ = format!("{target}{}", if key == "base" { String::new() } else { format!(" {key}") });
                if is_obj(y.get(&prop)) || is_obj(x.get(&prop)) {
                    // A block (a state, a mode block, a state inside a mode
                    // block) lists each property it changes, under its path.
                    fn entries_of(v: Option<&Value>) -> Vec<(String, Value)> {
                        match v {
                            Some(Value::Object(m)) => m.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                            Some(Value::Array(a)) => a.iter().enumerate().map(|(i, v)| (i.to_string(), v.clone())).collect(),
                            _ => vec![],
                        }
                    }
                    fn get_in(v: Option<&Value>, k: &str) -> Option<Value> {
                        match v {
                            Some(Value::Object(m)) => m.get(k).cloned(),
                            Some(Value::Array(a)) => k.parse::<usize>().ok().and_then(|i| a.get(i).cloned()),
                            _ => None,
                        }
                    }
                    #[allow(clippy::too_many_arguments)]
                    fn block_lines(out: &mut Vec<String>, where_: &str, path: &str, xs: Option<&Value>, ys: Option<&Value>, shown_in: Option<&Value>, repeats: &dyn Fn(Option<&Value>, Option<&Value>, Option<&Value>) -> bool, css_name: &dyn Fn(&str) -> String) {
                        let mut keys: Vec<String> = entries_of(xs).into_iter().map(|(k, _)| k).collect();
                        for (k, _) in entries_of(ys) {
                            if !keys.contains(&k) {
                                keys.push(k);
                            }
                        }
                        for p in keys {
                            let was = get_in(xs, &p);
                            let now = get_in(ys, &p);
                            let st = |v: &Option<Value>| v.as_ref().map(|x| crate::json::stringify(x, 0));
                            if st(&was) == st(&now) {
                                continue;
                            }
                            let obj = |v: &Option<Value>| matches!(v, Some(Value::Object(_)) | Some(Value::Array(_)));
                            if obj(&now) || obj(&was) {
                                let empty = Value::Object(Map::new());
                                block_lines(out, where_, &format!("{path} {p}"), Some(was.as_ref().unwrap_or(&empty)), Some(now.as_ref().unwrap_or(&empty)), get_in(shown_in, &p).as_ref(), repeats, css_name);
                                continue;
                            }
                            if repeats(was.as_ref(), now.as_ref(), get_in(shown_in, &p).as_ref()) {
                                continue;
                            }
                            out.push(format!("{where_} {path}: {} {}", css_name(&p), match &now {
                                None => "(removed)".to_string(),
                                Some(v) => super::jsv::string(Some(v)),
                            }));
                        }
                    }
                    let empty = Value::Object(Map::new());
                    block_lines(&mut out, &where_, &prop, Some(x.get(&prop).unwrap_or(&empty)), Some(y.get(&prop).unwrap_or(&empty)), shown, &repeats_base, &css_name);
                    continue;
                }
                if repeats_base(x.get(&prop), y.get(&prop), shown) {
                    continue;
                }
                if drawn && key == "base" && x.get(&prop).is_none() && shown.is_none() && !is_obj(y.get(&prop)) {
                    let drawn = drawn_at_rest(ctx, &target, &css_name(&prop)).map(Value::String);
                    if repeats_base(None, y.get(&prop), drawn.as_ref()) {
                        continue;
                    }
                }
                let now = match y.get(&prop) {
                    None => "(removed)".to_string(),
                    Some(Value::String(v)) => v.clone(),
                    Some(v) => crate::json::stringify(v, 0),
                };
                out.push(format!("{where_}: {} {now}", css_name(&prop)));
            }
        }
    }
    let typo = |v: &Value| v.get("typography").cloned().unwrap_or_else(|| Value::Object(Map::new()));
    let (ta, tb) = (typo(before), typo(after));
    if st(Some(&ta)) != st(Some(&tb)) {
        let or_null = |v: Option<&Value>| crate::json::stringify(v.unwrap_or(&Value::Null), 0);
        for role in ["body", "heading", "code"] {
            let x = tb.get(role);
            if or_null(ta.get(role)) != or_null(x) {
                let text = match x.and_then(|x| x.as_object()).filter(|_| super::jsv::truthy(x)) {
                    Some(o) => o
                        .iter()
                        .map(|(k, v)| match v {
                            Value::Object(m) => format!("{k} {}", m.iter().map(|(a, b)| format!("{a}: {}", super::jsv::string(Some(b)))).collect::<Vec<_>>().join(", ")),
                            other => format!("{k} {}", super::jsv::string(Some(other))),
                        })
                        .collect::<Vec<_>>()
                        .join("; "),
                    None => "(removed)".to_string(),
                };
                out.push(format!("typography {role}: {text}"));
            }
        }
        if or_null(ta.get("scale")) != or_null(tb.get("scale")) {
            let b = tb.get("scale").and_then(|s| s.get("base")).filter(|v| !v.is_null()).map(|v| super::jsv::string(Some(v))).unwrap_or_else(|| "default".into());
            out.push(format!("typography scale: base {b}"));
        }
    }
    Ok(out)
}

/// `Math.round(x)`.
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// `unsetColorNotes(data, base, slug, derived)`: the status colors the
/// theme leaves to the base theme at any vibrancy.
fn unset_color_notes(data: &ThemeData, base: &Value, slug: &str, derived: &[String]) -> Vec<String> {
    let word = [("info", "--color-info"), ("success", "--color-success"), ("warning", "--color-warning"), ("danger", "--color-error")];
    let unset: Vec<(&str, &str)> = word.iter().copied().filter(|(d, _)| !derived.iter().any(|x| x == d) && !data.settings.iter().any(|x| x.str("source") == Some("dial") && x.str("thing") == Some(d))).collect();
    if unset.is_empty() {
        return vec![];
    }
    let many = unset.len() > 1;
    let names: Vec<&str> = unset.iter().map(|(d, _)| *d).collect();
    vec![format!(
        "{} {} not set by this theme, so {} the base theme's colors at any vibrancy{}. To include {}: {}",
        names.join(", "),
        if many { "are" } else { "is" },
        if many { "they keep" } else { "it keeps" },
        if names.contains(&"info") { ", and so do surfaces tinted with info, such as colored cards" } else { "" },
        if many { "them" } else { "it" },
        unset
            .iter()
            .map(|(d, t)| format!("{P} set {slug} {d} {}", quote_command_argument(&base.get("light").and_then(|l| l.get(*t)).and_then(|v| v.as_str()).unwrap_or("#1f2937").to_string())))
            .collect::<Vec<_>>()
            .join("; ")
    )]
}

/// `maskedSettings(data)` for a theme of whole-theme dials: the type
/// setting whose heading weight or tracking headings sets.
fn masked_type(data: &ThemeData) -> Vec<String> {
    let mut axes: Vec<String> = vec![];
    for x in data.settings.iter().filter(|x| x.str("thing") == Some("headings")) {
        let a = x.str("axis").unwrap_or("weight").to_string();
        if !axes.contains(&a) {
            axes.push(a);
        }
    }
    let mut out = vec![];
    if axes.is_empty() {
        return out;
    }
    for x in data.settings.iter().filter(|x| x.str("thing") == Some("type")) {
        let t = tables::data()["typeStyles"].get(super::jsv::string(x.fields.get("value")).as_str()).cloned().unwrap_or(Value::Null);
        let set = |k: &str| t.get(k).map(|v| super::jsv::truthy(Some(v))).unwrap_or(false);
        let mut hidden: Vec<&str> = vec![];
        if set("weight") && axes.iter().any(|a| a == "weight") {
            hidden.push("weight");
        }
        if set("tracking") && axes.iter().any(|a| a == "tracking") {
            hidden.push("tracking");
        }
        if !hidden.is_empty() {
            out.push(format!(
                "{}: type still sets the heading sizes and line heights; heading {} come{} from headings",
                describe(&x.fields),
                hidden.join(" and "),
                if hidden.len() > 1 { "" } else { "s" }
            ));
        }
    }
    out
}

/// `infoClashNotes(data, base, slug, accent)`.
fn info_clash_notes(data: &ThemeData, base: &Value, slug: &str, accent: &str) -> Vec<String> {
    use super::compile::colors::{hex_to_oklch, oklch_clamped_hex};
    use super::css_color::{hex, parse_color};
    if data.settings.iter().any(|x| x.str("source") == Some("dial") && x.str("thing") == Some("info")) {
        return vec![];
    }
    let info = parse_color(&super::jsv::string(base.get("light").and_then(|l| l.get("--color-info"))));
    let now = parse_color(accent);
    let (Some(info), Some(now)) = (info, now) else { return vec![] };
    let (il, ic, ih) = hex_to_oklch(&hex(&info));
    let (_, nc, nh) = hex_to_oklch(&hex(&now));
    let apart = |a: f64, b: f64| (((a - b + 540.0) % 360.0) - 180.0).abs();
    if ic < 0.08 || nc < 0.05 || apart(ih, nh) <= 60.0 {
        return vec![];
    }
    let neutral = data.settings.iter().rev().find(|x| x.str("source") == Some("dial") && x.str("thing") == Some("neutral") && !super::compile::js::truthy(&x.fields, "on"));
    if let Some(g) = neutral.and_then(|n| parse_color(&super::jsv::string(n.fields.get("value")))) {
        let (_, gc, gh) = hex_to_oklch(&hex(&g));
        if gc >= 0.02 && apart(ih, gh) <= 60.0 {
            return vec![];
        }
    }
    let turn = ((nh - ih + 540.0) % 360.0) - 180.0;
    let between = oklch_clamped_hex(il, ic * 0.85, (ih + turn / 2.0 + 360.0) % 360.0);
    vec![format!(
        "info (banners, info badges) keeps the base theme's {}, a hue your accent {accent} does not share; for an info that sits with your palette and stays apart from the accent: {P} set {slug} info {}",
        hex(&info),
        quote_command_argument(&between)
    )]
}

/// `leftOutParts(ctx, slug, data, 'set', s)` for a whole-theme dial.
fn left_out_parts(ctx: &Ctx, slug: &str, data: &ThemeData, x: &Obj) -> R<Vec<Value>> {
    let thing = super::compile::js::js_str(x.get("thing"));
    let entry = |note: String, run: Vec<String>| -> Value {
        let mut m = Map::new();
        m.insert("note".into(), s(&note));
        m.insert("run".into(), Value::Array(run.iter().map(|r| s(r)).collect()));
        Value::Object(m)
    };
    if x.get("source").and_then(|v| v.as_str()) == Some("token") && thing == "--border-width" {
        return Ok(border_width_left_out(ctx, slug, data, x, &entry));
    }
    if thing != "corners" {
        return Ok(vec![]);
    }
    let value = super::compile::js::js_str(x.get("value"));
    let plain = super::check::corners_plain_pub(&value);
    let sized = plain.as_deref().map(|p| super::jsr::test(r"^\d*\.?\d+px$", "", p) && super::compile::sizes::corner_px(p) < 9999.0).unwrap_or(false);
    let mut out = vec![];
    // Whole-theme corners never reach a part the theme gives corners of
    // its own: named as kept, with the lines that hand them back.
    let own: Vec<&Setting> = data
        .settings
        .iter()
        .filter(|y| super::compile::js::truthy(&y.fields, "on") && !super::compile::js::truthy(&y.fields, "state") && (y.str("thing") == Some("corners") || super::jsr::test(r"^border-(?:(?:top|bottom)-(?:left|right)-|(?:start|end)-(?:start|end)-)?radius$", "", y.str("thing").unwrap_or(""))))
        .collect();
    let mut parts: Vec<String> = vec![];
    for y in &own {
        let on = y.str("on").unwrap_or("").to_string();
        if !parts.contains(&on) {
            parts.push(on);
        }
    }
    if !parts.is_empty() {
        let many = parts.len() > 1;
        out.push(entry(
            format!(
                "{} {} own corners (set on {} in this theme), which the corners dial does not change; {} back to the dial:",
                parts.join(", "),
                if many { "keep their" } else { "keeps its" },
                if many { "them" } else { "it" },
                if own.len() > 1 { "these hand them" } else { "this hands it" }
            ),
            own.iter().map(|y| format!("{P} undo {slug} {}", super::damaged::undo_args(&y.fields))).collect(),
        ));
    }
    if let Some(p) = plain {
        let square = p == "square" || p == "0px";
        if (square || sized) && !data.settings.iter().any(|y| y.str("thing") == Some("--radius-full") && !super::compile::js::truthy(&y.fields, "on")) {
            let (_, circles) = super::compile::sizes::pill_shapes(ctx);
            let circles: Vec<String> = circles.into_iter().filter(|c| ctx.project.target(c).is_some()).collect();
            if !circles.is_empty() {
                let run: Vec<Value> = (if square { circles.iter().take(3).cloned().collect::<Vec<_>>() } else { circles.clone() })
                    .iter()
                    .map(|m| s(&format!("{P} set {slug} corners {} --on {m}", if square { "square" } else { &p })))
                    .collect();
                let mut m = Map::new();
                m.insert(
                    "note".into(),
                    s(&format!(
                        "the parts drawn as circles stay round ({}): a circle is their shape, not a corner choice; {}",
                        circles.join(", "),
                        if square { "to square one:".to_string() } else { format!("to give them these {p} corners too:") }
                    )),
                );
                m.insert("run".into(), Value::Array(run));
                out.push(Value::Object(m));
            }
        }
    }
    Ok(out)
}

/// `sayNextStepClears(ctx, slug, s, r)`.
fn say_next_step_clears(ctx: &Ctx, slug: &str, x: &Obj, r: &mut super::commit::Committed) -> R<()> {
    let (Some(before), Some(res_before)) = (&r.before, &r.res_before) else { return Ok(()) };
    if r.new_problems.is_empty() {
        return Ok(());
    }
    let base = super::base::base_resolved(&ctx.project, before.like.as_deref())?;
    let missed = super::missed::missed_steps(ctx, before, res_before, &base)?;
    let same = |a: Option<&Value>, b: Option<&Value>| super::jsr::trim(&super::jsv::string(a)).to_lowercase() == super::jsr::trim(&super::jsv::string(b)).to_lowercase();
    for m in &missed {
        let (Some(first), Some(next)) = (m.steps.first(), m.steps.get(1)) else { continue };
        if !["thing", "value", "on", "mode", "when", "state"].iter().all(|k| same(first.get(*k), x.get(*k))) {
            continue;
        }
        let opt = |k: &str, flag: &str| next.get(k).filter(|v| super::jsv::truthy(Some(v))).map(|v| format!(" --{flag} {}", super::jsv::string(Some(v)))).unwrap_or_default();
        let line = format!(
            "{P} set {slug} {} {}{}{}{}{}",
            super::jsv::string(next.get("thing")),
            quote_command_argument(&super::jsv::string(next.get("value"))),
            opt("on", "on"),
            opt("when", "when"),
            opt("state", "state"),
            opt("mode", "mode")
        );
        let head = format!(r"^text in {}\b", super::jsr::escape(&m.part));
        for p in r.new_problems.iter_mut() {
            if super::jsr::test(&head, "", &p.text) {
                p.text.push_str(&format!("; this was the first step of the line offered for {}, and its next step clears it: {line}", m.part));
            }
        }
    }
    Ok(())
}

/// `changeOnce('set', slug, thing, value, options)` for a whole-theme dial.
pub fn set_dial(cwd: &Path, slug: &str, thing: &str, value: Option<&str>, png: bool) -> R<Value> {
    change_dial("set", cwd, slug, thing, value, png)
}

/// `norm(x)` of changeOnce: a value as `set` reads it, for comparing.
fn norm(x: &str) -> String {
    let t = super::jsr::trim(x).to_lowercase();
    let t = super::jsr::replace(r"\s+", "g", &t, " ");
    let t = super::jsr::replace(r"\s*([,()/])\s*", "g", &t, "$1");
    let t = t.replace('\'', "\"");
    super::jsr::replace(r#"^"|"$"#, "g", &t, "")
}

/// `sameColor(a, b)`: the same color, however written.
fn same_color(a: &str, b: &str) -> bool {
    use super::css_color::{hex, parse_color};
    match (parse_color(super::jsr::trim(a)), parse_color(super::jsr::trim(b))) {
        (Some(x), Some(y)) => hex(&x) == hex(&y),
        _ => false,
    }
}

/// `changeOnce(sub, slug, thing, value, options)` for a whole-theme dial.
pub fn change_dial(sub: &str, cwd: &Path, slug: &str, thing: &str, value: Option<&str>, png: bool) -> R<Value> {
    change_setting(sub, cwd, slug, thing, value, png, &super::edit::Scope::default())
}

/// A saved setting on a part, or a part property: one this port builds
/// beside the whole-theme settings.
fn part_setting(x: &Obj) -> bool {
    let t = |k: &str| super::compile::js::truthy(x, k);
    (t("on") || x.get("source").and_then(|v| v.as_str()) == Some("property")) && !t("only")
}

/// Whether a set or undo names a setting on a part, or a part property.
fn part_change(thing: &str, sc: &super::edit::Scope) -> bool {
    sc.on.is_some() || sc.when.is_some() || sc.state.is_some() || (!tables::is_dial(thing) && !thing.starts_with("--"))
}

/// `changeOnce(sub, slug, thing, value, options)` for a whole-theme dial or
/// token, a setting on a part, or a part property.
pub fn change_setting(sub: &str, cwd: &Path, slug: &str, thing: &str, value: Option<&str>, png: bool, sc: &super::edit::Scope) -> R<Value> {
    let mut data = super::settings::load_theme(cwd, slug)?;
    let part = part_change(thing, sc);
    if !part && !dial_ported(thing) {
        return not_cloned(&format!("experimental theme editor: {sub} {thing} on a saved theme"));
    }
    if sc.only {
        return not_cloned("experimental theme editor: a setting kept to one part with --only on a saved theme");
    }
    if png {
        return not_cloned("experimental theme editor: the pictures a --png takes");
    }
    if data.settings.iter().any(|x| !(whole_dial(&x.fields) || part_setting(&x.fields)) || ["mode", "base"].contains(&x.str("thing").unwrap_or(""))) {
        return not_cloned("experimental theme editor: a change to a theme holding settings other than whole-theme dials");
    }
    // (A set checks every saved font as it checks a typed one, the one it
    // replaces aside: storedProblems.)
    if data.entry_notes.as_ref().map(|n| !n.is_empty()).unwrap_or(false) {
        return not_cloned("experimental theme editor: a change to a theme its loader read with notes");
    }
    let ctx = super::context::context(cwd)?;
    // A saved state in a spelling set reads is the part's own, noted.
    data.entry_notes = Some(vec![]);
    super::compile::saved::read_saved_states(&ctx, &mut data);
    if data.entry_notes.as_ref().map(|n| !n.is_empty()).unwrap_or(false) {
        return not_cloned("experimental theme editor: a change to a theme its loader read with notes");
    }
    data.entry_notes = None;
    let base = super::base::base_resolved(&ctx.project, data.like.as_deref())?;
    ctx.run.borrow_mut().base = Some(base.clone());
    let undo = sub == "undo";
    let scope_of = |m: &mut Map<String, Value>| {
        for (k, v) in [("on", &sc.on), ("when", &sc.when), ("state", &sc.state), ("mode", &sc.mode)] {
            if let Some(v) = v {
                m.insert(k.into(), s(v));
            }
        }
    };
    let check_data = super::check::Data {
        mode: data.mode.clone(),
        dials: data.settings.iter().map(|x| (x.str("thing").unwrap_or("").to_string(), super::jsv::string(x.fields.get("value")))).collect(),
        project: Some(ctx.project.clone()),
    };
    if !undo {
        // `leaveOutStored`: any other saved damage stops the command.
        let mut skip = Map::new();
        skip.insert("thing".into(), s(thing));
        scope_of(&mut skip);
        super::stored::stored_ok(&ctx, slug, &data, super::stored::Skip::Scoped(&Setting::new(skip)))?;
    }
    // (`seen.data`: a refusal from here on is vetted against it.)
    SEEN.with(|x| *x.borrow_mut() = Some((check_data.clone(), data.like.clone(), data.clone())));
    // `checkSetting(ctx, slug, data, thing, value, {...flags, sides: true}, undo)`.
    let flags = super::check::Flags { on: sc.on.clone(), when: sc.when.clone(), state: sc.state.clone(), mode: sc.mode.clone(), only: sc.only, sides: !undo, saved: false, ..Default::default() };
    if part {
        // The saved entry named exactly as written, when the editor would
        // read it as another setting or refuse it, is the one changed.
        let exact = data.settings.iter().find(|x| {
            let same = |k: &str| x.str(k) == match k {
                "on" => sc.on.as_deref(),
                "when" => sc.when.as_deref(),
                "state" => sc.state.as_deref(),
                _ => sc.mode.as_deref(),
            };
            x.str("thing") == Some(thing) && same("on") && same("when") && same("state") && same("mode") && !super::compile::js::truthy(&x.fields, "only")
        });
        if let Some(entry) = exact {
            let get = |k: &str| entry.str(k).map(String::from);
            let ef = super::check::Flags { on: get("on"), when: get("when"), state: get("state"), mode: get("mode"), ..Default::default() };
            let read = super::check::check_setting(&ctx, slug, &data, &super::normal::normalize_entry(thing, Some("")).thing, None, &ef, true);
            let same = match &read {
                Ok(r) => ["thing", "on", "state", "when"].iter().all(|k| r.get(*k).and_then(|v| v.as_str()) == entry.str(k)),
                Err(Fail::NotCloned(w)) => return Err(Fail::NotCloned(w.clone())),
                Err(_) => false,
            };
            if !same {
                return not_cloned("experimental theme editor: a saved entry the editor reads as another setting");
            }
        }
    }
    let mut new = match super::check::check_setting(&ctx, slug, &data, thing, value, &flags, undo) {
        Ok(x) => Setting::new(x),
        Err(Fail::A(_)) if undo && part => return not_cloned("experimental theme editor: the answer to an undo of a part setting its checks refuse"),
        Err(e) => return Err(e),
    };
    // A color set with no --mode in a one-mode theme is that mode's color,
    // saved with the mode; an undo with no --mode names that entry too.
    let own_mode = super::checkone::one_mode_of_theme(&data);
    if let (Some(m), false) = (own_mode, undo) {
        let v = new.str("value").unwrap_or("").to_string();
        if new.str("source") != Some("dial") && !new.fields.contains_key("mode") && super::css_color::parse_color(super::jsr::trim(&v)).is_some() && (new.str("source") == Some("property") || matches!(ctx.c.type_of(thing), "color" | "shadow")) {
            new.fields.insert("mode".into(), s(m));
        }
    }
    if let (Some(m), true) = (own_mode, undo) {
        let mut with = new.fields.clone();
        with.insert("mode".into(), s(m));
        if !new.fields.contains_key("mode") && !data.settings.iter().any(|x| key_of(&x.fields) == key_of(&new.fields)) && data.settings.iter().any(|x| key_of(&x.fields) == key_of(&with)) {
            new.fields = with;
        }
    }
    if part {
        if new.str("source") == Some("dial") {
            return not_cloned("experimental theme editor: a dial set on a part, on a saved theme");
        }
    } else if !whole_dial(&new.fields) || !dial_ported(new.str("thing").unwrap_or("")) {
        return not_cloned("experimental theme editor: a dial the checks read as another setting");
    }
    // A box shorthand written as its sides: the first side is this change's
    // setting, and the others are written beside it in the same change.
    let mut shorthand: Option<Setting> = None;
    let mut sides_beside: Vec<Setting> = vec![];
    if !undo {
        if let Some(Value::Array(sides)) = new.fields.get("sides").cloned() {
            if !sides.is_empty() {
                shorthand = Some(new.clone());
                let mut list = sides.into_iter().filter_map(|x| x.as_object().cloned()).map(Setting::new);
                if let Some(first) = list.next() {
                    new = first;
                }
                sides_beside = list.collect();
            }
        }
    }
    if !part && new.fields.contains_key("stateNote") {
        return not_cloned("experimental theme editor: a checked setting with a state note or sides");
    }
    // A height set on a control is written as the size token the controls
    // take at that size.
    let mut height_asked: Option<Obj> = None;
    let mut shared_height: Option<super::set_height::Shared> = None;
    if !undo {
        if let Some(sh) = super::set_height::shared(&ctx, &new.fields) {
            height_asked = Some(new.fields.clone());
            new = Setting::new(sh.setting.clone());
            shared_height = Some(sh);
        }
    }
    // An undo of a control height named as it was set removes the size
    // token set wrote for it.
    if undo && !data.settings.iter().any(|x| key_of(&x.fields) == key_of(&new.fields)) {
        let mut q = new.fields.clone();
        q.insert("value".into(), s(&new.fields.get("value").filter(|v| !v.is_null()).map(|v| super::jsv::string(Some(v))).unwrap_or_default()));
        if let Some(a) = super::set_height::shared(&ctx, &q) {
            if data.settings.iter().any(|x| key_of(&x.fields) == key_of(&a.setting)) {
                let mut t = a.setting.clone();
                match new.fields.get("value") {
                    Some(v) => {
                        t.insert("value".into(), v.clone());
                    }
                    None => {
                        t.shift_remove("value");
                    }
                }
                new = Setting::new(t);
            }
        }
    }
    let k = key_of(&new.fields);
    let prev_idx = data.settings.iter().rposition(|x| key_of(&x.fields) == k);
    let prev = prev_idx.map(|i| data.settings[i].clone());
    let things: Vec<String> = {
        let mut t: Vec<String> = vec![];
        for x in &data.settings {
            let l = x.str("thing").unwrap_or("").to_lowercase();
            if !t.contains(&l) {
                t.push(l);
            }
        }
        t
    };
    let names_saved = |w: &str| {
        let t = super::jsr::trim(w).to_lowercase();
        things.contains(&t) || !super::names::nearest(&t, &things, 3).is_empty()
    };
    let typed = value.filter(|v| !v.is_empty());
    if undo && prev.is_none() && !new.fields.contains_key("mode") && data.settings.iter().any(|x| x.str("thing") == Some(thing) && x.fields.contains_key("mode")) {
        return not_cloned("experimental theme editor: an undo of a setting saved for one mode, named with no --mode");
    }
    if undo {
        if let Some(v) = typed {
            // `headings weight|tracking` names a half, not a value; a
            // headings word with a typo reads as the half its reading names.
            let half = thing == "headings" && (norm(v) == "weight" || norm(v) == "tracking");
            if thing == "headings" && !half {
                let rungs = |k: &str| tables::data()[k].as_object().map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
                let mut words = rungs("headingWeights");
                words.extend(rungs("headingTracking"));
                let typed_word = norm(v);
                if !words.contains(&typed_word) {
                    let halves: Vec<&Setting> = data.settings.iter().filter(|x| x.str("thing") == Some("headings") && !super::compile::js::truthy(&x.fields, "on") && !super::compile::js::truthy(&x.fields, "when") && !super::compile::js::truthy(&x.fields, "state")).collect();
                    let readings = super::names::closest_of(&typed_word, &words);
                    let axis_of = |w: &str| if tables::data()["headingTracking"].get(w).is_some() { "tracking" } else { "weight" };
                    let meant = if readings.len() == 1 { halves.iter().find(|x| x.str("axis").unwrap_or("weight") == axis_of(&readings[0])).copied() } else { None };
                    let message = match meant {
                        Some(m) => format!("\"{v}\" is no headings word; it reads as {}, and the theme sets {}.", readings[0], describe(&m.fields)),
                        None => format!("The theme sets {}, not {v}.", if halves.is_empty() { "no headings".to_string() } else { halves.iter().map(|x| describe(&x.fields)).collect::<Vec<_>>().join(" and ") }),
                    };
                    let run: Vec<String> = match meant {
                        Some(m) => vec![m],
                        None => halves.clone(),
                    }
                    .iter()
                    .map(|x| format!("{P} undo {slug} {}", super::damaged::set_args(&x.fields, &super::jsv::string(x.fields.get("value")))))
                    .collect();
                    return Err(super::err::refuse("ERR_THEME_NOT_SET", &message, super::err::Extra::run(run)));
                }
            }
            // undo <thing> <value> removes the setting only when that is
            // its value.
            let held_all: Vec<&Setting> = if half { vec![] } else { data.settings.iter().filter(|x| key_of(&x.fields) == k).collect() };
            let holds = |held: &Setting| {
                let hv = super::jsv::string(held.fields.get("value"));
                norm(&hv) == norm(v) || norm(&hv) == norm(&super::jsv::string(new.fields.get("value"))) || same_color(&hv, v)
            };
            if let Some(held) = held_all.last() {
                if !held_all.iter().any(|x| holds(x)) {
                    if names_saved(v) {
                        return not_cloned("experimental theme editor: an undo of several settings named as a list");
                    }
                    return Err(super::err::refuse(
                        "ERR_THEME_NOT_SET",
                        &format!("The theme sets {}, not {v}.", describe(&held.fields)),
                        super::err::Extra::run([format!("{P} undo {slug} {}", super::damaged::undo_args(&held.fields))]),
                    ));
                }
            }
        }
        if prev.is_none() {
            if typed.map(|v| names_saved(v)).unwrap_or(false) {
                return not_cloned("experimental theme editor: an undo of several settings named as a list");
            }
            let mut q = new.fields.clone();
            q.insert("value".into(), s("?"));
            return Err(super::err::refuse("ERR_THEME_NOT_SET", &format!("The theme does not set {}.", describe(&q).replace(" = ?", "")), super::err::Extra::run([format!("{P} show {slug}")])));
        }
        if thing.contains("border") {
            return not_cloned("experimental theme editor: an undo of a border setting (the colors it hid)");
        }
    }
    let mut border_added: Option<Obj> = None;
    let mut sides_moved: Vec<String> = vec![];
    let had_page_color = data.settings.iter().any(|x| x.str("thing") == Some("--color-background-body") && !super::compile::js::truthy(&x.fields, "on"));
    let settings_before: Vec<Obj> = data.settings.iter().map(|x| x.fields.clone()).collect();
    let compiled_before = super::compile::compile_theme(&ctx, &mut data.clone(), &base)?;
    let notes_before: Vec<String> = ctx.run.borrow().compile_notes.clone();
    let tokens = super::parts::token_defaults(&ctx.project);
    let failed_before: Vec<String> = super::palette::palette_mapping(cwd, slug, &data, &base, &tokens).map(|p| super::palette::palette_failed_keys(&p)).unwrap_or_default();
    let mut vibrancy_gone: Option<String> = None;
    let mut also_replaced: Vec<Setting> = vec![];
    if undo {
        data.settings.remove(prev_idx.unwrap());
        // A setting listed twice by hand goes in full, and each entry
        // removed is named.
        also_replaced = data.settings.iter().filter(|x| key_of(&x.fields) == k).cloned().collect();
        data.settings.retain(|x| key_of(&x.fields) != k);
        // Vibrancy needs a color: undoing the last one takes it along.
        let palette = |t: &str| tables::palette_dials().iter().any(|d| *d == t);
        if palette(thing) && !data.settings.iter().any(|x| x.str("source") == Some("dial") && palette(x.str("thing").unwrap_or(""))) {
            if let Some(v) = data.settings.iter().position(|x| x.str("source") == Some("dial") && x.str("thing") == Some("vibrancy")) {
                vibrancy_gone = Some(super::jsv::string(data.settings.remove(v).fields.get("value")));
            }
        }
    } else {
        let covers_later = |settings: &[Setting], from: usize, x: &Setting| {
            let mine = super::compile::parts_of(&ctx, x).unwrap_or_default();
            settings[from..].iter().any(|y| y.str("thing") == x.str("thing") && super::compile::parts_of(&ctx, y).unwrap_or_default().iter().any(|t| mine.contains(t)))
        };
        let same_again = match (&prev, prev_idx) {
            (Some(p), Some(i)) => crate::json::stringify(&Value::Object(saved_setting(p).fields), 0) == crate::json::stringify(&Value::Object(saved_setting(&new).fields), 0) && !covers_later(&data.settings, i + 1, &new),
            _ => false,
        };
        if same_again {
            // The same setting again: nothing moves, unless it is a border
            // color that has lost the border it needs.
            if part {
                if let Some(edge) = super::set_part::border_for(&ctx, slug, &data, &new.fields)? {
                    let entries: Vec<Obj> = data.settings.iter().map(|x| x.fields.clone()).collect();
                    let at = super::set_part::brought_border_at(&ctx, &entries, &edge).min(prev_idx.unwrap());
                    data.settings.insert(at, Setting::new(edge.clone()));
                    border_added = Some(edge);
                }
            }
        } else {
            if let Some(i) = prev_idx {
                data.settings.remove(i);
            }
            // A border color on a part that draws no border brings the
            // border it needs, written before it in the same change.
            if part {
                if let Some(edge) = super::set_part::border_for(&ctx, slug, &data, &new.fields)? {
                    let entries: Vec<Obj> = data.settings.iter().map(|x| x.fields.clone()).collect();
                    let at = super::set_part::brought_border_at(&ctx, &entries, &edge);
                    data.settings.insert(at, Setting::new(edge.clone()));
                    border_added = Some(edge);
                }
            }
            data.settings.push(new.clone());
            sides_moved.push(key_of(&new.fields));
        }
        for side in &sides_beside {
            // An unchanged side stays where it is, unless a later setting
            // covers it.
            let sk = key_of(&side.fields);
            let at = data.settings.iter().rposition(|x| key_of(&x.fields) == sk);
            if let Some(at) = at {
                if crate::json::stringify(&Value::Object(saved_setting(&data.settings[at]).fields), 0) == crate::json::stringify(&Value::Object(saved_setting(side).fields), 0) && !covers_later(&data.settings, at + 1, side) {
                    data.settings[at] = side.clone();
                    continue;
                }
            }
            data.settings.retain(|x| key_of(&x.fields) != sk);
            data.settings.push(side.clone());
            sides_moved.push(sk);
        }
        // A setting listed twice by hand keeps only the entry this command left.
        let last = data.settings.iter().rposition(|x| key_of(&x.fields) == k);
        if data.settings.iter().enumerate().any(|(i, x)| key_of(&x.fields) == k && Some(i) != last) {
            return not_cloned("experimental theme editor: a set of a setting listed twice");
        }
        // The border brought for a color: the sheet drawn before and after
        // the change in a browser, to measure what the added width moves.
        if border_added.is_some() {
            return not_cloned("experimental theme editor: the size a border brought for a color adds, measured on the sheet in a browser");
        }
    }
    let heights_replaced = match &shared_height {
        Some(sh) if !undo => super::set_height::give_way(&ctx, slug, &mut data, sh, &new, &settings_before)?,
        _ => Default::default(),
    };
    // A setting for both modes replaces the ones made for one mode.
    let covered: Vec<Setting> = if !undo && !new.fields.contains_key("mode") && new.str("source") != Some("dial") {
        let bg = |t: &str| super::jsr::test("^background(-color)?$", "", &super::names::kebab(t));
        data.settings
            .iter()
            .filter(|x| **x != new && x.fields.contains_key("mode") && {
                let mut y = x.fields.clone();
                y.shift_remove("mode");
                key_of(&y) == k
                    || (new.str("source") == Some("property")
                        && x.str("source") == Some("property")
                        && x.fields.get("on") == new.fields.get("on")
                        && x.fields.get("when") == new.fields.get("when")
                        && x.fields.get("state") == new.fields.get("state")
                        && bg(x.str("thing").unwrap_or(""))
                        && bg(new.str("thing").unwrap_or(""))
                        && !super::jsr::test(r"gradient\(|url\(", "i", new.str("value").unwrap_or("")))
            })
            .cloned()
            .collect()
    } else {
        vec![]
    };
    data.settings.retain(|x| !covered.contains(x));
    // A shorthand set after its longhands on the same part replaces them
    // (each side a box shorthand is written as replaces its own).
    let mut written: Vec<Setting> = vec![new.clone()];
    written.extend(sides_beside.iter().cloned());
    // An earlier setting of the typed shorthand in the same place goes.
    let typed_before: Vec<Setting> = match &shorthand {
        Some(sh) => {
            let sk = key_of(&sh.fields);
            data.settings.iter().filter(|x| !written.contains(x) && key_of(&x.fields) == sk).cloned().collect()
        }
        None => vec![],
    };
    data.settings.retain(|x| !typed_before.contains(x));
    let sides_changed: Vec<Setting> = written.iter().filter(|w| sides_moved.contains(&key_of(&w.fields))).cloned().collect();
    let longhands: Vec<Setting> = if !undo {
        let groups = super::compile::parts::groups_of(&ctx);
        let logical = |p: &str| match p {
            "padding-left" => "padding-inline-start".to_string(),
            "padding-right" => "padding-inline-end".to_string(),
            "padding-top" => "padding-block-start".to_string(),
            "padding-bottom" => "padding-block-end".to_string(),
            _ => p.to_string(),
        };
        let mut out: Vec<Setting> = vec![];
        for wset in written.iter().filter(|w| w.str("source") == Some("property")) {
            let w = &wset.fields;
            let wt = wset.str("thing").unwrap_or("").to_string();
            for x in &data.settings {
                let xt = x.str("thing").unwrap_or("");
                if !written.contains(x)
                    && x.str("source") == Some("property")
                    && (x.fields.get("on") == w.get("on") || wset.str("on").and_then(|o| groups.get(o)).map(|m| x.str("on").map(|xo| m.iter().any(|y| y == xo)).unwrap_or(false)).unwrap_or(false))
                    && x.fields.get("when") == w.get("when")
                    && x.fields.get("state") == w.get("state")
                    && (!super::compile::js::truthy(w, "mode") || x.fields.get("mode") == w.get("mode"))
                    && (crate::commands::theme_build::css_data::covers_property(&wt, xt) || crate::commands::theme_build::css_data::covers_property(&logical(&wt), &logical(xt)))
                    && !out.contains(x)
                {
                    out.push(x.clone());
                }
            }
        }
        out
    } else {
        vec![]
    };
    data.settings.retain(|x| !longhands.contains(x));
    // A plain part setting that only writes what Core already draws there
    // at rest is not written.
    let drawn_already = if part && !undo && prev.is_none() && also_replaced.is_empty() && covered.is_empty() && longhands.is_empty() {
        super::set_part::drawn_already(&ctx, &mut data, &new, &compiled_before, &base)?
    } else {
        None
    };
    // Exact whole-theme tokens that win over what this dial writes.
    let exact_wins: Vec<Setting> = if !undo && new.str("source") == Some("dial") && data.settings.iter().any(|x| x.str("source") == Some("token")) {
        let touched = dial_touched(&ctx, &data, &new, &base)?;
        data.settings.iter().filter(|x| x.str("source") == Some("token") && touched.iter().any(|t| Some(t.as_str()) == x.str("thing"))).cloned().collect()
    } else {
        vec![]
    };
    let mut r = commit_theme(&ctx, slug, &mut data, CommitOpts { history: true, ..Default::default() })?;
    say_next_step_clears(&ctx, slug, &new.fields, &mut r)?;
    let compiled_after = super::compile::compile_theme(&ctx, &mut data.clone(), &base)?;
    let compile_notes: Vec<String> = ctx.run.borrow().compile_notes.iter().filter(|n| !notes_before.contains(n)).cloned().collect();
    let size_notes: Vec<String> = ctx.run.borrow().size_notes.clone();
    let styled = styled_changes(&ctx, &compiled_before, &compiled_after, &base)?;
    // The theme's own source setting a changed part property itself.
    let own_part_hits = if part && !undo { super::set_part::own_hits_of(&ctx, cwd, slug, &new.fields, &compiled_before, &compiled_after) } else { vec![] };
    let parts = super::compile::parts_of(&ctx, &new)?;
    let thing = new.str("thing").unwrap_or("").to_string();
    let value_now = super::jsv::string(new.fields.get("value"));
    let last_build_compared = !r.notes.iter().any(|n| n.contains("could not be read") || n.contains("there was no last build"));
    let mut notes: Vec<String> = vec![];
    // A sides change that moved no side and removed nothing adds no undo
    // step, so its note claims none.
    let sides_step = !sides_changed.is_empty() || !typed_before.is_empty() || !longhands.is_empty() || !also_replaced.is_empty();
    let shown_typed = |sh: &Setting| {
        let mut q = new.fields.clone();
        q.insert("thing".into(), sh.fields.get("thing").cloned().unwrap_or(Value::Null));
        q.insert("value".into(), s(&super::jsv::string(sh.fields.get("value"))));
        describe(&q)
    };
    let written_list = written.iter().map(|x| format!("{} {}", x.str("thing").unwrap_or(""), super::jsv::string(x.fields.get("value")))).collect::<Vec<_>>().join(", ");
    if let (Some(sh), false, true) = (&shorthand, r.unchanged, sides_step) {
        // The entries this change removed that undo puts back: undo leaves
        // out one the editor no longer accepts.
        let mut removed_before: Vec<Setting> = vec![];
        for x in typed_before.iter().chain(longhands.iter()).chain(also_replaced.iter()) {
            if !removed_before.contains(x) {
                removed_before.push(x.clone());
            }
        }
        let refused = if removed_before.is_empty() { vec![] } else { super::stored::refused_entries(&ctx, slug, &ThemeData { settings: removed_before.clone(), ..data.clone() })? };
        let brings_back: Vec<&Setting> = removed_before.iter().enumerate().filter(|(i, _)| !refused.contains(i)).map(|(_, x)| x).collect();
        let mut takes: Vec<String> = vec![];
        if sides_changed.len() == written.len() {
            takes.push(format!("takes back all {}", written.len()));
        } else if !sides_changed.is_empty() {
            takes.push(format!(
                "takes back {}, the {} this changes or moves",
                sides_changed.iter().map(|x| x.str("thing").unwrap_or("").to_string()).collect::<Vec<_>>().join(" and "),
                if sides_changed.len() == 1 { "side" } else { "sides" }
            ));
        }
        if !brings_back.is_empty() {
            takes.push(format!("brings back {}", brings_back.iter().map(|x| describe(&x.fields)).collect::<Vec<_>>().join(", ")));
        }
        let joined = if takes.is_empty() { "takes back this change".to_string() } else { takes.join(" and ") };
        notes.push(format!(
            "wrote {} {} as its sides, {written_list}: {} reads {} inside calc(), where one length works; undo {slug} {joined}",
            sh.str("thing").unwrap_or(""),
            quote_command_argument(&super::jsv::string(sh.fields.get("value"))),
            sh.str("on").unwrap_or(""),
            sh.str("thing").unwrap_or("")
        ));
    }
    if !typed_before.is_empty() {
        notes.push(format!("replaces {}", typed_before.iter().map(|x| describe(&x.fields)).collect::<Vec<_>>().join(", ")));
    }
    if let (Some(sh), Some(asked)) = (&shared_height, &height_asked) {
        notes.push(super::set_height::height_note(&ctx, slug, &data, &settings_before, sh, asked, &new, &heights_replaced));
    }
    if let (false, Some(p)) = (also_replaced.is_empty(), &prev) {
        let mut q = p.fields.clone();
        q.insert("value".into(), s("?"));
        let mut vals: Vec<String> = also_replaced.iter().map(|x| super::jsv::string(x.fields.get("value"))).collect();
        vals.push(super::jsv::string(p.fields.get("value")));
        notes.push(format!(
            "{} was listed {} ({}); each is {}",
            describe(&q).replace(" = ?", ""),
            if also_replaced.len() == 1 { "twice".to_string() } else { format!("{} times", also_replaced.len() + 1) },
            vals.join(", "),
            if undo { "removed" } else { "replaced" }
        ));
    }
    if !covered.is_empty() {
        notes.push(format!("replaces {}", covered.iter().map(|x| describe(&x.fields)).collect::<Vec<_>>().join(", ")));
    }
    if let Some(n) = super::set_part::own_hits_note(slug, &new.fields, &own_part_hits) {
        notes.push(n);
    }
    if !exact_wins.is_empty() {
        notes.push(format!(
            "keeps your exact {}: an exact setting wins over a dial, so {} not change; this shows after `{P} undo {slug} {}`",
            exact_wins.iter().map(|x| describe(&x.fields)).collect::<Vec<_>>().join(", "),
            if exact_wins.len() > 1 { "those do" } else { "that does" },
            exact_wins.iter().map(|x| super::damaged::undo_args(&x.fields)).collect::<Vec<_>>().join(&format!("` and `{P} undo {slug} "))
        ));
    }
    if thing == "spacing" && !undo {
        notes.extend(size_notes);
    }
    if !undo {
        notes.extend(compile_notes);
    }
    if part && !undo {
        notes.extend(super::set_part::state_derived_notes(&ctx, &new.fields, &parts));
    }
    if !undo && thing.starts_with("--") && super::jsr::test(r"^--(font-size-|text-[a-z0-9-]+-(size|leading)$)", "", &thing) {
        notes.push("phones (touch screens below 1024px wide) keep the base theme reading sizes; this applies on wider or mouse screens".to_string());
    }
    if !undo && thing == "--color-background-body" && !had_page_color {
        notes.push(page_color_note(&data.mode));
    }
    if !undo && (thing == "text-size" || thing == "type") {
        notes.push("phones (touch screens below 1024px wide) keep the base theme reading sizes; this applies on wider or mouse screens".to_string());
        // `extremeSteps(r.res.light)`.
        let out: Vec<String> = r
            .res
            .light
            .iter()
            .filter(|(k, _)| k.starts_with("--font-size-"))
            .filter_map(|(k, v)| {
                let n = super::compile::js::parse_float(v);
                let px = if v.ends_with("rem") { n * 16.0 } else { n };
                (px.is_finite() && (px < 9.0 || px > 200.0)).then(|| format!("{k} {}px", crate::json::js_number_to_string(js_round(px))))
            })
            .collect();
        if !out.is_empty() {
            notes.push(format!("some scale steps are outside reading sizes (9 to 200px): {}", out.iter().take(4).cloned().collect::<Vec<_>>().join(", ")));
        }
    }
    if !undo && own_part_hits.is_empty() && !r.unchanged && r.changed.is_empty() && styled.is_empty() && last_build_compared && ctx.unchecked_now().is_none() {
        notes.push(format!("this changes nothing you see: the theme already shows {} (it is saved, and stays when the base theme changes)", describe(&new.fields)));
    }
    if part && !undo {
        notes.extend(super::set_part::radius_corner_notes(&ctx, &new.fields));
        if !longhands.is_empty() {
            let named = match &shorthand {
                Some(sh) => format!("{} {}", sh.str("thing").unwrap_or(""), quote_command_argument(&super::jsv::string(sh.fields.get("value")))),
                None => thing.clone(),
            };
            notes.push(format!("{named} comes after {} on {}, so it replaces them there", longhands.iter().map(|x| x.str("thing").unwrap_or("").to_string()).collect::<Vec<_>>().join(", "), new.str("on").unwrap_or("")));
        }
        if let (Some(sh), false, false) = (&shorthand, r.unchanged, sides_step) {
            notes.push(format!("no change: {} ({written_list}) is already set; the theme was built again, and no undo step was added", shown_typed(sh)));
        }
    }
    if r.unchanged {
        notes.push(match &drawn_already {
            Some(raw) => format!(
                "no change: {} already draws {} at rest, so {} was not written; to change it, set another value",
                new.str("on").unwrap_or(""),
                raw.iter().map(|x| super::jsr::replace(r"^[^:]*:\s*", "", x, "")).collect::<Vec<_>>().join(", "),
                describe(&new.fields)
            ),
            None => format!(
                "no change: {} is already set, so nothing was built and no undo step was added",
                match &shorthand {
                    Some(sh) => format!("{} ({written_list})", shown_typed(sh)),
                    None => describe(&new.fields),
                }
            ),
        });
    }
    if part && !undo && !r.unchanged && new.fields.get("when").map_or(true, |w| w.is_null()) && new.fields.get("state").map_or(true, |w| w.is_null()) {
        notes.extend(super::set_part::own_value_notes(&ctx, &styled, &compiled_before, &base));
    }
    notes.extend(r.notes.iter().cloned());
    // Every side written carries its own check's note, and the typed
    // shorthand its note for the whole value.
    let mut own_notes: Vec<String> = vec![];
    for x in shorthand.iter().chain(written.iter()) {
        if let Some(n) = x.fields.get("note").filter(|n| super::jsv::truthy(Some(n))) {
            let n = super::jsv::string(Some(n));
            if !own_notes.contains(&n) {
                own_notes.push(n);
            }
        }
    }
    notes.extend(own_notes);
    let state_note = shorthand.as_ref().and_then(|sh| sh.fields.get("stateNote")).or_else(|| new.fields.get("stateNote")).filter(|n| super::jsv::truthy(Some(n)));
    if let Some(n) = state_note {
        notes.push(super::jsv::string(Some(n)));
    }
    if part {
        let after: Vec<Obj> = data.settings.iter().map(|x| x.fields.clone()).collect();
        notes.extend(super::set_part::part_notes(&ctx, slug, &super::set_part::PartNoteIn { sub, s: &new.fields, parts: &parts, after: &after, before: &settings_before, unchanged: r.unchanged, res: &r.res, mode: &data.mode }));
    } else if !undo && data.settings.iter().any(|x| super::compile::js::truthy(&x.fields, "on")) {
        // A color dial or token a plain part's own fill covers.
        let tokens_moved: Vec<String> = if new.str("source") == Some("token") { vec![thing.clone()] } else { dial_touched(&ctx, &data, &new, &base)? };
        notes.extend(super::set_part::dial_covered_notes(&ctx, &data, &new.fields, &tokens_moved));
    }
    let entries: Vec<Obj> = data.settings.iter().map(|x| x.fields.clone()).collect();
    let palette_dial = tables::palette_dials().iter().any(|d| *d == thing);
    let modes = data.modes();
    let mut color_fails: Vec<Value> = vec![];
    let own = super::compile::own_source::own_source_token_values(cwd, slug);
    let vib = super::palette::vibrancy_takes(&entries, &own);
    if palette_dial && !undo {
        let pal = super::palette::palette_mapping(cwd, slug, &data, &base, &tokens)?;
        for f in super::palette::palette_failures(&pal, &thing, &modes) {
            if failed_before.contains(&super::jsv::string(f.get("key"))) {
                continue;
            }
            let fix = f.get("fix").filter(|x| x.is_object()).map(|x| {
                format!(
                    "{P} set {slug} {} {}{}",
                    super::jsv::string(x.get("thing")),
                    quote_command_argument(&super::jsv::string(x.get("value"))),
                    x.get("mode").filter(|m| super::jsv::truthy(Some(m)) && modes.len() > 1).map(|m| format!(" --mode {}", super::jsv::string(Some(m)))).unwrap_or_default()
                )
            });
            let mut m = Map::new();
            m.insert("problem".into(), f.get("text").cloned().unwrap_or(Value::Null));
            m.insert("fix".into(), fix.map(Value::String).unwrap_or(Value::Null));
            color_fails.push(Value::Object(m));
        }
        notes.extend(super::palette::palette_notes(&pal, &thing, slug, &modes, vib));
    }
    // A value for the mode a one-mode theme does not show.
    if let Some(m) = new.str("mode") {
        if (data.mode == "light-only" || data.mode == "dark-only") && data.mode != format!("{m}-only") {
            notes.push(format!("a {} theme shows {m} mode only where Core draws a {m} region (a toast, a lightbox), so this value applies there", data.mode));
        }
    }
    if part {
        let after: Vec<Obj> = data.settings.iter().map(|x| x.fields.clone()).collect();
        notes.extend(super::set_part::part_size_notes(&ctx, &super::set_part::PartNoteIn { sub, s: &new.fields, parts: &parts, after: &after, before: &settings_before, unchanged: r.unchanged, res: &r.res, mode: &data.mode }));
    }
    let token_whole = new.str("source") == Some("token");
    if token_whole && !undo {
        // An exact color the mapping reads changes what it picks around it.
        if let Some(dial) = super::palette::palette_dial_of(&thing) {
            let pal = super::palette::palette_mapping(cwd, slug, &data, &base, &tokens)?;
            if pal.get("families").and_then(|f| f.as_array()).map(|f| f.iter().any(|x| x.get("dial").and_then(|d| d.as_str()) == Some(dial))).unwrap_or(false) {
                notes.extend(super::palette::palette_notes(&pal, dial, slug, &modes, vib).into_iter().filter(|n| !n.starts_with("the generated colors are in ")));
                color_fails.extend(palette_fail_lines(&pal, dial, &modes, &failed_before, slug));
            }
        }
        // A part the base theme draws past the token (its own rule sets the
        // property the token feeds there).
        if base_redraws_any(&ctx, &base, &thing) {
            return not_cloned("experimental theme editor: a token the base theme draws past on some parts (baseRedraws)");
        }
        // A token another one follows says what moved with it.
        let follow: Vec<String> = super::writer::source::FOLLOWS.iter().filter(|(k, to)| *to == thing && r.changed.iter().any(|c| super::jsr::split(r"[\s:]", "", c)[0] == *k)).map(|(k, _)| k.to_string()).collect();
        let groups: Vec<Vec<String>> = if thing == "--color-border" { follow.iter().map(|f| vec![f.clone()]).collect() } else if follow.is_empty() { vec![] } else { vec![follow.clone()] };
        for group in groups {
            let mut also: Vec<String> = vec![];
            for f in &group {
                for t in drawn_from(&base, f) {
                    if !also.contains(&t) {
                        also.push(t);
                    }
                }
            }
            let what = if thing != "--color-border" {
                "the fills made from the surface, at the base theme's step from it"
            } else if group[0] == "--color-border-control" {
                "the frames of inputs, selectors and checkbox and radio boxes, never fainter than the border"
            } else {
                "cards, dividers and the other stronger edges, never fainter than the border"
            };
            let one = group.len() == 1;
            notes.push(format!(
                "{} {} it ({what}){}; an exact setting of {} keeps its own color",
                group.join(", "),
                if one { "follows" } else { "follow" },
                if also.is_empty() { String::new() } else { format!(", and so do the parts the base theme draws from {}: {}", if one { "it" } else { "them" }, also.join(", ")) },
                if one { "it" } else { "one" }
            ));
        }
        if thing.starts_with("--font-family-") {
            let mut one = data.clone();
            one.settings = vec![new.clone()];
            let mut front = super::writer::font_notes::font_notes(&ctx, &one)?;
            front.extend(notes.drain(..));
            notes = front;
        }
    }
    if palette_dial && undo {
        notes.push(format!("the {thing} color is no longer generated, and the tokens it fed go back to the base theme's values"));
        if let Some(v) = &vibrancy_gone {
            notes.push(format!("vibrancy {v} is removed too: it sets how saturated the colors are, and the theme sets no color now"));
        }
    }
    if thing == "neutral" && !undo {
        const GRAYS_SHOWN: [&str; 6] = ["--color-background-body", "--color-background-surface", "--color-background-card", "--color-text-primary", "--color-text-secondary", "--color-border-emphasized"];
        let token_of = |c: &str| super::jsr::split(r"[\s:]", "", c)[0].clone();
        let moved: Vec<String> = r.changed.iter().map(|c| token_of(c)).filter(|k| !crate::commands::theme_build::palette::mapping::is_look_token(k)).collect();
        if !GRAYS_SHOWN.iter().any(|k| moved.iter().any(|m| m == k)) {
            let mut uniq: Vec<String> = vec![];
            for m in &moved {
                if !uniq.contains(m) {
                    uniq.push(m.clone());
                }
            }
            notes.push(format!(
                "neutral {value_now} grows the same grays the {} theme already shows, so its page, surfaces, text and borders keep their colors{}: a gray sets the tint of the grays, not how light or dark the surfaces are. For dark surfaces: {P} set {slug} mode dark-only, or set --color-background-surface and --color-background-body to the colors you want",
                data.like.as_deref().unwrap_or("base"),
                if moved.is_empty() { String::new() } else { format!(" (only {} changed)", uniq.join(", ")) }
            ));
        }
        // (No token setting is saved here, so the page color is never pinned.)
        notes.push(format!(
            "the page background follows it too, at the official theme's page shade of this gray{}",
            if modes.contains(&"light") {
                format!("; for a white or off-white page: {P} set {slug} --color-background-body {}{}", quote_command_argument("#ffffff"), if modes.len() > 1 { " --mode light" } else { "" })
            } else {
                format!("; for another page color: {P} set {slug} --color-background-body {}", quote_command_argument("#111111"))
            }
        ));
    }
    if thing == "accent" && !undo {
        let pal = super::palette::palette_mapping(cwd, slug, &data, &base, &tokens)?;
        let info_derived = pal.get("statuses").and_then(|x| x.get("roles")).and_then(|x| x.get("info")).and_then(|x| x.as_str()) == Some("derived");
        if !info_derived {
            notes.extend(info_clash_notes(&data, &base, slug, &value_now));
        }
    }
    if thing == "vibrancy" {
        let pal = super::palette::palette_mapping(cwd, slug, &data, &base, &tokens)?;
        let derived: Vec<String> = pal.get("statuses").and_then(|x| x.get("roles")).and_then(|x| x.as_object()).map(|m| m.iter().filter(|(_, how)| how.as_str() == Some("derived")).map(|(k, _)| k.clone()).collect()).unwrap_or_default();
        notes.push(if undo {
            format!("every color this theme sets is made again at the default vibrancy, {}", crate::json::js_number_to_string(super::palette::VIBRANCY_DEFAULT))
        } else {
            format!("every color this theme sets is made again at vibrancy {value_now} (0 is gray, 100 the most vivid, {} the default)", crate::json::js_number_to_string(super::palette::VIBRANCY_DEFAULT))
        });
        notes.extend(unset_color_notes(&data, &base, slug, &derived));
    }
    if thing == "font" && !undo {
        // (ownFamilyNotes: the editor's own module sets no family.)
        let mut one = data.clone();
        one.settings = vec![new.clone()];
        let mut front = super::writer::font_notes::font_notes(&ctx, &one)?;
        front.extend(notes.drain(..));
        notes = front;
    }
    if thing == "type" || thing == "headings" {
        notes.extend(masked_type(&data));
    }
    if thing == "type" && !undo && tables::data()["typeStyles"].get(value_now.as_str()).and_then(|t| t.get("ratio")).and_then(|r| r.as_f64()).map(|r| r > 1.2).unwrap_or(false) {
        notes.push("text below the base size keeps its standard sizes, so small text stays readable".to_string());
    }
    let (changed_lines, look) = super::palette::look_collapsed(&r.changed, &super::palette::derived_status_words(&entries), &super::palette::exact_tokens(&entries));
    if !look.is_empty() {
        let pal = super::palette::palette_mapping(cwd, slug, &data, &base, &tokens)?;
        for n in super::palette::category_notes(&pal, "", slug, vib) {
            if !notes.contains(&n) {
                notes.push(n);
            }
        }
    }
    let f0 = super::settings::theme_files(cwd, slug);
    if r.unchanged {
        let fonts = super::writer::fonts::copy_fonts_css(&ctx, slug, &data)?;
        if super::writer::app_copy::app_copy_behind(cwd, slug, Some(&fonts)).is_some() {
            super::writer::app_copy::write_app_copy(&ctx, slug, &data)?;
        }
    }
    let p = if r.unchanged && !png && f0.preview.exists() && super::preview::preview_is_current(&ctx, slug, &data) {
        let mut m = Map::new();
        m.insert("preview".into(), s(&super::settings::shown(cwd, &f0.preview)));
        m.insert("pictures".into(), Value::Array(vec![]));
        m.insert("pictureProblem".into(), Value::Null);
        m.insert("notChecked".into(), Value::Null);
        m.insert("previewStale".into(), Value::Array(vec![]));
        m.insert("see".into(), s(&super::see::see_line(cwd, slug, super::undo::change_focus(&new.fields), None, None, &[], &[])));
        for (k, v) in super::writer::app_copy_stale(cwd, slug)? {
            m.insert(k, v);
        }
        m
    } else {
        super::made::preview_and_route_pub(&ctx, slug, &data, png, super::undo::change_focus(&new.fields))?
    };
    let left_out = if undo {
        vec![]
    } else if part {
        if new.fields.get("when").map_or(true, |w| w.is_null()) {
            super::set_part::family_left_out(&ctx, slug, &data, &new.fields)
                .into_iter()
                .map(|(note, run)| {
                    let mut m = Map::new();
                    m.insert("note".into(), s(&note));
                    m.insert("run".into(), strs(&run));
                    Value::Object(m)
                })
                .collect()
        } else {
            vec![]
        }
    } else {
        left_out_parts(&ctx, slug, &data, &new.fields)?
    };
    let mut d = Map::new();
    d.insert("theme".into(), s(slug));
    d.insert("action".into(), s(sub));
    if undo {
        let removed = Value::Object(prev.as_ref().unwrap().fields.clone());
        d.insert("setting".into(), removed.clone());
        d.insert("removed".into(), removed);
        // `nowApplies`: a whole-theme dial gone leaves the base theme's
        // value, or the default vibrancy.
        let now = now_applies(&ctx, &data, prev.as_ref().unwrap(), &base)?;
        d.insert("now".into(), s(&now));
        if !also_replaced.is_empty() {
            d.insert("alsoRemoved".into(), Value::Array(also_replaced.iter().map(|x| Value::Object(x.fields.clone())).collect()));
        }
        d.insert("replaced".into(), Value::Null);
        d.insert("was".into(), Value::Null);
    } else {
        let mut setting = saved_setting(&new).fields;
        if let Some(n) = new.fields.get("note").filter(|n| !n.is_null()) {
            setting.insert("note".into(), n.clone());
        }
        d.insert("setting".into(), Value::Object(setting));
        if let Some(sh) = &shorthand {
            let mut a = Map::new();
            a.insert("thing".into(), sh.fields.get("thing").cloned().unwrap_or(Value::Null));
            a.insert("value".into(), s(&super::jsv::string(sh.fields.get("value"))));
            a.insert("sides".into(), Value::Array(written.iter().map(|x| Value::Object(x.fields.clone())).collect()));
            d.insert("asSides".into(), Value::Object(a));
        }
        d.insert(
            "replaced".into(),
            prev.as_ref().or(typed_before.first()).or(covered.first()).or(longhands.first()).map(|p| Value::Object(p.fields.clone())).unwrap_or(Value::Null),
        );
        d.insert("was".into(), prev.as_ref().filter(|p| p.str("source") == Some("dial") && !super::compile::js::truthy(&p.fields, "on")).map(|p| p.fields.get("value").cloned().unwrap_or(Value::Null)).unwrap_or(Value::Null));
    }
    d.insert("notes".into(), strs(&notes));
    d.insert("leftOut".into(), Value::Array(left_out));
    if (thing == "font" || thing.starts_with("--font-family-")) && !undo {
        // `fontsNotLoaded(ctx, {...data, settings: [s]})`.
        let mut one = data.clone();
        one.settings = vec![new.clone()];
        let missing: Vec<Value> = super::writer::fonts::font_packages(&ctx, &one, false)?
            .into_iter()
            .filter(|p| !p.installed)
            .map(|p| {
                let mut m = Map::new();
                m.insert("family".into(), s(&p.family));
                m.insert("run".into(), Value::Array(vec![s(&super::project::install_line(cwd, &[p.pkg.clone()]))]));
                Value::Object(m)
            })
            .collect();
        if !missing.is_empty() {
            d.insert("fontNotLoaded".into(), Value::Array(missing));
        }
    }
    d.insert("parts".into(), strs(&parts));
    let group = match new.str("on") {
        Some(o) if super::compile::parts::groups_of(&ctx).contains_key(o) => Some(o.to_string()),
        Some(o) if parts.len() > 1 => super::compile::js::family_of(o),
        _ => None,
    };
    d.insert("group".into(), match group {
        Some(name) => {
            let on = new.str("on");
            let mut g = Map::new();
            g.insert("name".into(), s(&name));
            g.insert("members".into(), strs(&parts));
            g.insert("onlyHint".into(), Value::Bool(!on.map(|o| super::compile::parts::groups_of(&ctx).contains_key(o)).unwrap_or(false) && super::compile::js::only_means(on) == "member"));
            Value::Object(g)
        }
        None => Value::Null,
    });
    d.insert("changedTokens".into(), strs(&changed_lines));
    d.insert("changedPartTokens".into(), strs(&r.changed_parts));
    d.insert("styled".into(), strs(&styled));
    // (A whole-theme dial keeps the same dial set on a part, and exact
    // tokens.)
    let whole_set = !undo && new.str("source") == Some("dial") && !super::compile::js::truthy(&new.fields, "on");
    d.insert(
        "kept".into(),
        Value::Array(if whole_set { data.settings.iter().filter(|x| x.str("thing") == new.str("thing") && super::compile::js::truthy(&x.fields, "on")).chain(exact_wins.iter()).map(|x| s(&describe(&x.fields))).collect() } else { vec![] }),
    );
    d.insert("lifted".into(), strs(&r.lifted));
    d.insert("problems".into(), strs(&r.problems));
    let mut new_problems: Vec<Value> = r.new_problems.iter().map(super::undo::problem_line).collect();
    new_problems.extend(color_fails);
    d.insert("newProblems".into(), Value::Array(new_problems));
    if !r.left_problems.is_empty() {
        d.insert("leftProblems".into(), Value::Array(r.left_problems.iter().map(super::undo::problem_line).collect()));
    }
    // (The JS prior is `{data: r.before, res: r.resBefore}`, given even
    // when both are missing, as after a change that changed nothing.)
    let (no_data, no_res) = (ThemeData::default(), super::types::Resolved::default());
    let prior = match (&r.before, &r.res_before) {
        (Some(b), Some(rb)) => (b, rb),
        _ => (&no_data, &no_res),
    };
    for (k, v) in super::missed::missed_summary(&ctx, slug, &data, &r.res, Some(prior))? {
        d.insert(k, v);
    }
    d.insert("warnings".into(), strs(&r.warnings));
    for (k, v) in p {
        d.insert(k, v);
    }
    let mut top = Map::new();
    top.insert("type".into(), s(if undo { "themeEdit.undo" } else { "themeEdit.set" }));
    top.insert("data".into(), Value::Object(d));
    Ok(Value::Object(top))
}

/// A set of a whole-theme setting given --mode, as far as its checks: the
/// refusal they give (noted and vetted as any), else not cloned yet.
pub fn check_with_mode(cwd: &Path, slug: &str, thing: &str, value: Option<&str>, sc: &super::edit::Scope) -> R<Value> {
    let data = super::settings::load_theme(cwd, slug)?;
    if data.settings.iter().any(|x| !whole_dial(&x.fields)) {
        return not_cloned("experimental theme editor: a change to a theme holding settings other than whole-theme dials");
    }
    let ctx = super::context::context(cwd)?;
    let check_data = super::check::dial_data(&ctx, &data);
    SEEN.with(|x| *x.borrow_mut() = Some((check_data, data.like.clone(), data.clone())));
    super::stored::stored_ok(&ctx, slug, &data, super::stored::Skip::Thing(thing))?;
    super::check::check_setting(&ctx, slug, &data, thing, value, &super::check::Flags { mode: sc.mode.clone(), only: sc.only, sides: true, ..Default::default() }, false)?;
    not_cloned("experimental theme editor: a set of a whole-theme setting with --only that its checks take")
}

/// Whether a set or undo on a saved theme comes here: a whole-theme dial
/// with no scope.
pub fn takes(thing: &str, scoped: bool, cwd: &Path, slug: &str) -> bool {
    !scoped && (tables::is_dial(thing) || thing.starts_with("--")) && super::names::slug_ok(slug) && super::settings::exists(&super::settings::theme_files(cwd, slug).settings)
}

/// Whether a set or undo on a saved theme of a setting on a part, or of a
/// part property, comes here.
pub fn takes_part(thing: &str, sc: &super::edit::Scope, cwd: &Path, slug: &str) -> bool {
    part_change(thing, sc) && super::names::slug_ok(slug) && super::settings::exists(&super::settings::theme_files(cwd, slug).settings)
}

#[allow(dead_code)]
fn unused(_: Fail) {}

/// `PAGE_COLOR_NOTE`.
const PAGE_COLOR_NOTE: &str = "Your theme's page color shows inside AppShell. Wrap the page in AppShell; if you can't, add `body { background: var(--color-background-body) }` to global CSS (doctor's purity check flags any stylesheet, so prefer AppShell). An Astryx area embedded in a page another app owns adds no body rule: that page is not its own.";

/// `pageColorNote(mode)`.
fn page_color_note(mode: &str) -> String {
    if mode == "dark-only" || mode == "light-only" {
        format!("{PAGE_COLOR_NOTE} This theme has one mode ({mode}): its text is drawn for its own page, so the page must take the theme's page color in every OS mode, or its text lands on the browser's own page color in the other OS mode.")
    } else {
        PAGE_COLOR_NOTE.to_string()
    }
}

/// The contrast checks a palette's colors fail that did not fail before,
/// each with the line that passes it (`newFailures(paletteFailures(…))`).
fn palette_fail_lines(pal: &Value, dial: &str, modes: &[&str], failed_before: &[String], slug: &str) -> Vec<Value> {
    super::palette::palette_failures(pal, dial, modes)
        .into_iter()
        .filter(|f| !failed_before.contains(&super::jsv::string(f.get("key"))))
        .map(|f| {
            let fix = f.get("fix").filter(|x| x.is_object()).map(|x| {
                format!(
                    "{P} set {slug} {} {}{}",
                    super::jsv::string(x.get("thing")),
                    quote_command_argument(&super::jsv::string(x.get("value"))),
                    x.get("mode").filter(|m| super::jsv::truthy(Some(m)) && modes.len() > 1).map(|m| format!(" --mode {}", super::jsv::string(Some(m)))).unwrap_or_default()
                )
            });
            let mut m = Map::new();
            m.insert("problem".into(), f.get("text").cloned().unwrap_or(Value::Null));
            m.insert("fix".into(), fix.map(Value::String).unwrap_or(Value::Null));
            Value::Object(m)
        })
        .collect()
}

/// Whether `baseRedraws(C, base, token)` names any part: a part whose
/// rest look Core draws from the token, where the base theme's own rule
/// sets that property itself.
fn base_redraws_any(ctx: &Ctx, base: &Value, token: &str) -> bool {
    let Some(blocks) = base.get("components").and_then(|c| c.as_object()) else { return false };
    let needle = format!("var({token})");
    ctx.c.map.iter().any(|(part, rec)| {
        blocks.contains_key(part)
            && rec.get("at").and_then(|a| a.as_object()).map(|at| at.values().any(|m| m.as_object().map(|m| m.iter().any(|(k, v)| !k.contains(' ') && super::jsv::string(Some(v)).contains(&needle))).unwrap_or(false))).unwrap_or(false)
    })
}

/// The parts the base theme draws from a token besides its own (`drawnFrom`).
fn drawn_from(base: &Value, token: &str) -> Vec<String> {
    let needle = format!("var({token})");
    base.get("components")
        .and_then(|c| c.as_object())
        .map(|c| {
            c.iter()
                .filter(|(_, keys)| keys.as_object().map(|k| k.values().any(|b| b.as_object().map(|b| b.values().any(|v| v.as_str().map(|s| s.contains(&needle)).unwrap_or(false))).unwrap_or(false))).unwrap_or(false))
                .map(|(t, _)| t.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// `dialTouched(ctx, data, s, base)`: the tokens a whole-theme dial changes.
fn dial_touched(ctx: &Ctx, data: &ThemeData, s: &Setting, base: &Value) -> R<Vec<String>> {
    if super::palette::palette_recipe_unknown(&ctx.project.cwd, &data.name) {
        return not_cloned("experimental theme editor: a dial's tokens in a palette kept as saved");
    }
    let dials_only = |list: Vec<Setting>| ThemeData { settings: list.into_iter().filter(|x| x.str("source") == Some("dial")).collect(), ..data.clone() };
    let with = super::compile::compile_theme(ctx, &mut dials_only(data.settings.clone()), base)?;
    let without = super::compile::compile_theme(ctx, &mut dials_only(data.settings.iter().filter(|x| *x != s).cloned().collect()), base)?;
    let st = |v: Option<&Value>| crate::json::stringify(v.unwrap_or(&Value::Null), 0);
    let empty = Map::new();
    let (wt, ot) = (with.get("tokens").and_then(|t| t.as_object()).unwrap_or(&empty), without.get("tokens").and_then(|t| t.as_object()).unwrap_or(&empty));
    let mut out: Vec<String> = vec![];
    for k in wt.keys().chain(ot.keys()) {
        if !out.contains(k) && st(wt.get(k)) != st(ot.get(k)) {
            out.push(k.clone());
        }
    }
    for r in ["body", "heading", "code"] {
        if st(with.get("typography").and_then(|t| t.get(r))) != st(without.get("typography").and_then(|t| t.get(r))) {
            let k = format!("--font-family-{r}");
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    if st(with.get("typography").and_then(|t| t.get("scale"))) != st(without.get("typography").and_then(|t| t.get("scale"))) {
        for k in super::parts::token_defaults(&ctx.project).keys() {
            if super::jsr::test(r"^--(font-size-|text-[a-z0-9-]+-size$)", "", k) && !out.contains(k) {
                out.push(k.clone());
            }
        }
    }
    Ok(out)
}

/// `nowApplies(ctx, data, removed, base)` for a whole-theme setting.
fn now_applies(ctx: &Ctx, data: &ThemeData, removed: &Setting, base: &Value) -> R<String> {
    let modes = if removed.fields.contains_key("mode") { vec![] } else { data.modes() };
    if modes.len() < 2 {
        return now_applies_in(ctx, data, removed, base);
    }
    let mut each = vec![];
    for m in &modes {
        let mut r = removed.clone();
        r.fields.insert("mode".into(), s(m));
        each.push((m.to_string(), now_applies_in(ctx, data, &r, base)?));
    }
    if each.iter().all(|(_, n)| *n == each[0].1) {
        now_applies_in(ctx, data, removed, base)
    } else {
        Ok(each.iter().map(|(m, n)| format!("{n} in {m} mode")).collect::<Vec<_>>().join(" and "))
    }
}

fn now_applies_in(ctx: &Ctx, data: &ThemeData, removed: &Setting, base: &Value) -> R<String> {
    let thing = removed.str("thing").unwrap_or("");
    if removed.str("source") == Some("dial") && thing == "vibrancy" {
        return Ok(format!("the default vibrancy, {}", crate::json::js_number_to_string(super::palette::VIBRANCY_DEFAULT)));
    }
    let on_part = super::compile::js::truthy(&removed.fields, "on");
    if removed.str("source") == Some("token") && !on_part && !super::compile::js::truthy(&removed.fields, "when") {
        let own = super::compile::own_source::own_source_token_values(&ctx.project.cwd, &data.name);
        if let Some(v) = own.get(thing).filter(|v| !v.is_null()) {
            return Ok(format!("{thing} = {} (set in {}.theme.ts)", super::jsv::string(Some(v)), data.name));
        }
    }
    if let Some(n) = super::set_part::now_applies_on_part(ctx, data, removed, base, true) {
        return Ok(n);
    }
    let rmode = removed.str("mode");
    let still = if on_part { None } else { data.settings.iter().rev().find(|x| *x != removed && !super::compile::js::truthy(&x.fields, "on") && !super::compile::js::truthy(&x.fields, "when") && !super::compile::js::truthy(&x.fields, "state") && x.str("thing") == Some(thing) && match rmode {
        Some(m) => !x.fields.contains_key("mode") || x.str("mode") == Some(m),
        None => x.fields.contains_key("mode") && super::compile::js::truthy(&x.fields, "mode"),
    }) };
    if let Some(x) = still {
        return Ok(describe(&x.fields));
    }
    if removed.str("source") == Some("token") && !on_part {
        let value = |d: &ThemeData| -> R<String> { Ok(crate::json::stringify(super::compile::compile_theme(ctx, &mut d.clone(), base)?.get("tokens").and_then(|t| t.get(thing)).unwrap_or(&Value::Null), 0)) };
        let now = value(data)?;
        if super::palette::palette_recipe_unknown(&ctx.project.cwd, &data.name) {
            return not_cloned("experimental theme editor: what applies after an undo in a palette kept as saved");
        }
        if now != "null" {
            for d in data.settings.iter().rev() {
                if d.str("source") != Some("dial") || super::compile::js::truthy(&d.fields, "on") {
                    continue;
                }
                let without = ThemeData { settings: data.settings.iter().filter(|x| *x != d).cloned().collect(), ..data.clone() };
                if value(&without)? != now {
                    let t = d.str("thing").unwrap_or("");
                    return Ok(if tables::palette_dials().iter().any(|p| *p == t) { format!("the generated {t} color ({})", describe(&d.fields)) } else { describe(&d.fields) });
                }
            }
        }
    }
    if let Some(n) = super::set_part::now_applies_on_part(ctx, data, removed, base, false) {
        return Ok(n);
    }
    let scoped = rmode.is_some() || on_part || super::compile::js::truthy(&removed.fields, "when") || super::compile::js::truthy(&removed.fields, "state");
    if scoped {
        let whole = data.settings.iter().rev().find(|x| x.str("thing") == Some(thing) && x.str("source") == removed.str("source") && !super::compile::js::truthy(&x.fields, "on") && !super::compile::js::truthy(&x.fields, "when") && !super::compile::js::truthy(&x.fields, "state") && (!x.fields.contains_key("mode") || x.str("mode") == rmode));
        if let Some(w) = whole {
            return Ok(describe(&w.fields));
        }
    }
    Ok("the base theme's value".to_string())
}

/// `leftOutParts` for --border-width: the surfaces that draw no border, the
/// dividers that draw their rules at it, the parts that draw a box only
/// when selected, and the indicator lines that keep their own thickness.
fn border_width_left_out(ctx: &Ctx, slug: &str, data: &ThemeData, x: &Obj, entry: &dyn Fn(String, Vec<String>) -> Value) -> Vec<Value> {
    use super::missed::census::{divider_parts, indicator_lines, selected_boxes};
    let value = super::compile::js::js_str(x.get("value"));
    let has = |p: &str| ctx.project.target(p).is_some();
    let mut out = vec![];
    let line = quote_command_argument(&format!("{value} solid var(--color-border)"));
    let zero = super::jsr::test(r"^0(?:px|rem|em)?$", "", super::jsr::trim(&value));
    let frames = if zero { vec![] } else { super::missed::border_frames(ctx, data, &format!("{value} solid var(--color-border)")) };
    let bare: Vec<String> = frames.iter().map(|f| f.part.clone()).collect();
    if !frames.is_empty() {
        let run: Vec<String> = frames
            .iter()
            .flat_map(|f| f.steps.iter().map(|st| format!("{P} set {slug} border {} --on {}{}", quote_command_argument(&super::jsv::string(st.get("value"))), super::jsv::string(st.get("on")), st.get("when").filter(|w| super::jsv::truthy(Some(w))).map(|w| format!(" --when {}", super::jsv::string(Some(w)))).unwrap_or_default())))
            .collect();
        out.push(entry(format!("--border-width does not reach the surfaces that draw no border or a fixed line of their own ({}); these give each one:", bare.join(", ")), run));
    }
    let own = super::parts::token_defaults(&ctx.project).get("--border-width").map(|v| super::jsv::string(Some(v))).unwrap_or_else(|| "1px".into());
    let pinned = |p: &str| data.settings.iter().any(|y| y.str("thing") == Some("--border-width") && y.str("on") == Some(p));
    let dividers: Vec<String> = divider_parts(ctx).into_iter().filter(|p| has(p) && !bare.contains(p) && !pinned(p)).collect();
    if !dividers.is_empty() && super::jsr::trim(&value) != own {
        out.push(entry(format!("the dividers draw their rules at --border-width too, so they are {value} now ({}); these keep each at {own}:", dividers.join(", ")), dividers.iter().map(|p| format!("{P} set {slug} --border-width {own} --on {p}")).collect()));
    }
    let boxed = |p: &str| data.settings.iter().any(|y| y.str("on") == Some(p) && y.str("state") == Some("selected") && y.str("thing").map(|t| t.starts_with("border")).unwrap_or(false));
    let selected: Vec<String> = if zero { vec![] } else { selected_boxes(ctx).into_iter().filter(|p| has(p) && !boxed(p)).collect() };
    if !selected.is_empty() {
        out.push(entry(format!("the parts that draw a box only when selected draw no border ({}); these give each one there:", selected.join(", ")), selected.iter().map(|p| format!("{P} set {slug} border {line} --on {p} --state selected")).collect()));
    }
    let lines: Vec<(String, &'static str)> = indicator_lines(ctx).into_iter().filter(|(p, side)| has(p) && !data.settings.iter().any(|y| y.str("on") == Some(p.as_str()) && y.str("thing") == Some(*side))).collect();
    if !lines.is_empty() && super::jsr::trim(&value) != own {
        out.push(entry(format!("the indicator lines keep their own thickness ({}); these draw each at {value}:", lines.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>().join(", ")), lines.iter().map(|(p, side)| format!("{P} set {slug} {side} {value} --on {p}")).collect()));
    }
    out
}

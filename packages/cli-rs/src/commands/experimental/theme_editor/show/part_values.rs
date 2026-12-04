//! What `show` says of each setting: `maskedSettings` (`_settings.mjs`),
//! the part properties a dial writes (`dialWrites`), and each corners or
//! spacing dial set on a part with what its parts get (`partValues`,
//! `_edit.mjs`).

use crate::commands::experimental::theme_editor::compile::js::{corners, js_str, spacing};
use crate::commands::experimental::theme_editor::compile::parts::groups_of;
use crate::commands::experimental::theme_editor::compile::sizes::{corner_px, radio_circle, radius_at, radius_token_of};
use crate::commands::experimental::theme_editor::compile::{compile_theme, parts_of};
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::err::R;
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::jsv::truthy;
use crate::commands::experimental::theme_editor::made::describe;
use crate::commands::experimental::theme_editor::names::kebab;
use crate::commands::experimental::theme_editor::tables;
use crate::commands::experimental::theme_editor::types::{Resolved, Setting, ThemeData};
use crate::json::Value;
use indexmap::{IndexMap, IndexSet};

fn opt(s: &Setting, k: &str) -> String {
    match s.fields.get(k) {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    }
}

fn on(s: &Setting) -> bool {
    truthy(s.fields.get("on"))
}

fn num(v: f64) -> String {
    crate::json::js_number_to_string(v)
}

/// `maskedSettings(data, ctx)`: each setting a later one hides, by its
/// index, with why.
pub fn masked_settings(data: &ThemeData, ctx: Option<&Ctx>) -> R<IndexMap<usize, String>> {
    let mut out: IndexMap<usize, String> = IndexMap::new();
    let groups = ctx.map(groups_of).unwrap_or_default();
    let group = |k: &str| groups.get(k);
    let axes: IndexSet<String> = data.settings.iter().filter(|x| x.str("thing") == Some("headings")).map(|x| if truthy(x.fields.get("axis")) { js_str(x.fields.get("axis")) } else { "weight".into() }).collect();
    let covers = |later: &Setting, s: &Setting| format!("{} comes later and covers {}, so {} shows {}; set {} again to make it win", describe(later), opt(s, "on"), opt(s, "on"), js_str(later.fields.get("value")), opt(s, "on"));
    // A part setting that a later setting on a group holding that part
    // covers: the later one is written after it, so it wins.
    for (i, s) in data.settings.iter().enumerate() {
        if s.str("source") != Some("dial") || !on(s) || group(&opt(s, "on")).is_some() {
            continue;
        }
        let later = data.settings[i + 1..].iter().find(|x| {
            x.fields.get("thing") == s.fields.get("thing") && on(x) && group(&opt(x, "on")).map(|g| g.contains(&opt(s, "on"))).unwrap_or(false) && opt(x, "when") == opt(s, "when") && opt(x, "state") == opt(s, "state")
        });
        if let Some(later) = later {
            out.insert(i, covers(later, s));
        }
    }
    // With the parts known: a later setting of the same thing that reaches
    // every part an earlier one styles covers it too.
    if let Some(ctx) = ctx {
        for (i, s) in data.settings.iter().enumerate() {
            if out.contains_key(&i) || !on(s) || !matches!(s.str("source"), Some("dial" | "property")) {
                continue;
            }
            let mine = parts_of(ctx, s)?;
            if mine.is_empty() {
                continue;
            }
            let mut later = None;
            for x in &data.settings[i + 1..] {
                if x.fields.get("thing") == s.fields.get("thing") && x.fields.get("source") == s.fields.get("source") && on(x) && opt(x, "when") == opt(s, "when") && opt(x, "state") == opt(s, "state") && opt(x, "mode") == opt(s, "mode") {
                    let theirs = parts_of(ctx, x)?;
                    if mine.iter().all(|t| theirs.contains(t)) {
                        later = Some(x);
                        break;
                    }
                }
            }
            if let Some(later) = later {
                out.insert(i, covers(later, s));
            }
        }
    }
    let styles = &tables::data()["typeStyles"];
    for (i, s) in data.settings.iter().enumerate() {
        if s.str("thing") != Some("type") || axes.is_empty() {
            continue;
        }
        let t = styles.get(js_str(s.fields.get("value")).as_str());
        let mut hidden: Vec<&str> = vec![];
        if t.map(|t| truthy(t.get("weight"))).unwrap_or(false) && axes.contains("weight") {
            hidden.push("weight");
        }
        if t.map(|t| truthy(t.get("tracking"))).unwrap_or(false) && axes.contains("tracking") {
            hidden.push("tracking");
        }
        if !hidden.is_empty() {
            out.insert(i, format!("type still sets the heading sizes and line heights; heading {} come{} from headings", hidden.join(" and "), if hidden.len() > 1 { "" } else { "s" }));
        }
    }
    Ok(out)
}

/// `dialWrites(ctx, data, dial, base)`: the part properties a dial writes,
/// read from what the build writes with it and without it, as
/// `target\0css-property` keys (and `target\0css-property\0variant` where
/// it writes a variant's own rule).
pub fn dial_writes(ctx: &Ctx, data: &ThemeData, dial: &Setting, base: &Value) -> IndexSet<String> {
    let mut out = IndexSet::new();
    let comps = |settings: Vec<Setting>| -> R<Value> {
        let mut d = data.clone();
        d.settings = settings;
        d.entry_notes = None;
        Ok(compile_theme(ctx, &mut d, base)?.get("components").cloned().unwrap_or(Value::Null))
    };
    let (Ok(plain), Ok(with_dial)) = (comps(vec![]), comps(vec![dial.clone()])) else { return out };
    let Some(targets) = with_dial.as_object() else { return out };
    for (target, keys) in targets {
        for (key, block) in keys.as_object().into_iter().flatten() {
            for (prop, value) in block.as_object().into_iter().flatten() {
                if value.is_string() && plain.get(target.as_str()).and_then(|t| t.get(key.as_str())).and_then(|b| b.get(prop.as_str())) != Some(value) {
                    out.insert(format!("{target}\0{}", kebab(prop)));
                    // (Written on a variant's own rule too: a rule more
                    // specific than the part's plain one.)
                    if key.starts_with("variant:") {
                        out.insert(format!("{target}\0{}\0variant", kebab(prop)));
                    }
                }
            }
        }
    }
    out
}

/// `partValues(ctx, data, res, mode)`: each corners or spacing dial set on
/// a part or group, with what its parts get, beside the whole-theme value.
pub fn part_values(ctx: &Ctx, data: &ThemeData, res: &Resolved, mode: &str, base: &Value) -> R<Vec<String>> {
    let masked = masked_settings(data, Some(ctx))?;
    let at = |t: &str| -> Option<&String> { if mode == "light" { res.light.get(t) } else { res.dark.get(t) } };
    let mut out = vec![];
    for (i, s) in data.settings.iter().enumerate() {
        let thing = s.str("thing").unwrap_or("");
        if s.str("source") != Some("dial") || !on(s) || !["corners", "spacing"].contains(&thing) {
            continue;
        }
        // A setting a later group setting covers shows that one's value.
        if let Some(hidden) = masked.get(&i) {
            out.push(format!("{} -> not shown: {hidden}", describe(s)));
            continue;
        }
        // An exact property on the part wins over the dial there.
        let parts = parts_of(ctx, s)?;
        let mut exact = None;
        for x in &data.settings {
            let xt = x.str("thing").unwrap_or("");
            if x.str("source") == Some("property") && on(x) && (if thing == "corners" { xt == "border-radius" } else { jsr::test(r"^(padding|gap)(-|$)", "", xt) }) && opt(x, "when") == opt(s, "when") && opt(x, "state") == opt(s, "state") && parts_of(ctx, x)?.iter().any(|t| parts.contains(t)) {
                exact = Some(x);
                break;
            }
        }
        if let Some(exact) = exact {
            out.push(format!("{} -> not shown: {} is an exact property and wins there", describe(s), describe(exact)));
            continue;
        }
        let listed = format!("{}{}", parts.iter().take(4).cloned().collect::<Vec<_>>().join(", "), if parts.len() > 4 { format!(", and {} more", parts.len() - 4) } else { String::new() });
        let value = js_str(s.fields.get("value"));
        if thing == "corners" {
            let px = corner_px(&value);
            // The radius token each part's resting corners read; a radio's
            // circle is no corner.
            let mut by_token: IndexMap<String, Vec<String>> = IndexMap::new();
            for t in &parts {
                let token = if radio_circle(ctx, t) { "circle".to_string() } else { radius_token_of(ctx, t, None) };
                by_token.entry(token).or_default().push(t.clone());
            }
            let many = by_token.len() > 1;
            let whole = by_token
                .iter()
                .map(|(token, ts)| {
                    let w = match token.as_str() {
                        "unknown" => "unknown".to_string(),
                        "circle" => "a radio's circle, 50%".to_string(),
                        _ => format!("{token} {}", at(token).cloned().unwrap_or_else(|| "unset".into())),
                    };
                    format!("{w}{}", if many { format!(" for {}", ts.join(", ")) } else { String::new() })
                })
                .collect::<Vec<_>>()
                .join("; ");
            // What the build writes on each part: a rung by the radius token
            // the part reads, an exact size as given.
            let rung = corners().iter().any(|(n, _)| *n == value) || px >= 1000.0;
            let built = by_token
                .iter()
                .map(|(token, ts)| {
                    if token == "circle" {
                        return format!("none (a radio's circle stays 50%){}", if many { format!(" on {}", ts.join(", ")) } else { String::new() });
                    }
                    let v = if rung && token != "unknown" && !base.is_null() { radius_at(base, &value, token) } else if px >= 1000.0 { 9999.0 } else { px };
                    format!("{}{}", if v >= 9999.0 { "fully round".to_string() } else { format!("{}px", num(v)) }, if many { format!(" on {}", ts.join(", ")) } else { String::new() })
                })
                .collect::<Vec<_>>()
                .join("; ");
            out.push(format!("{} -> border-radius {built}{} (whole theme: {whole})", describe(s), if many { String::new() } else { format!(" on {listed}") }));
            continue;
        }
        let f = spacing().iter().find(|(n, _)| *n == value).map(|x| x.1).unwrap_or(1.0);
        out.push(format!("{} -> spacing x{} inside {listed} (whole theme: --spacing-4 {})", describe(s), num(f), at("--spacing-4").cloned().unwrap_or_else(|| "unset".into())));
    }
    Ok(out)
}

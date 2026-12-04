//! `barFitProblems`: parts taller than the bar they sit in, for a part
//! given a height on its plain rule that holds one bar row.

use super::super::jsr;
use super::super::types::{Resolved, Setting, ThemeData};
use super::*;
use crate::json::Map;

/// The block-direction padding keys of a compiled rule block.
const BLOCK_PADDING_KEYS: [&str; 6] = ["padding", "paddingBlock", "paddingTop", "paddingBottom", "paddingBlockStart", "paddingBlockEnd"];

/// The block-direction properties a theme may set on a part.
const FAMILY_PROPS: [&str; 15] = ["padding", "padding-block", "padding-top", "padding-bottom", "padding-block-start", "padding-block-end", "border-width", "border-block-width", "border-top-width", "border-bottom-width", "height", "min-height", "block-size", "font-size", "line-height"];

/// `partHeightPx(map, part, own, tokens, pxOf)`: a part's measured height
/// as it is drawn, in px, or None when neither a height nor a line height
/// reads.
pub fn part_height_px(ctx: &Ctx, part: &str, own: &dyn Fn(&str) -> Option<String>, tokens: &Map<String, Value>, px_of: &dyn Fn(&str) -> Option<f64>) -> Option<f64> {
    let resolve = |v: &str| -> String {
        let mut out = v.to_string();
        let mut i = 0;
        while i < 6 && out.contains("var(") {
            out = jsr::replace_fn(r"var\(\s*(--[\w-]+)\s*(?:,\s*([^()]*))?\)", "g", &out, |g| {
                let name = g[1].unwrap_or("");
                let tv = tokens.get(name);
                let one = match tv {
                    Some(Value::Array(a)) => a.first(),
                    other => other,
                };
                match one {
                    Some(x) if !x.is_null() => super::super::jsv::string(Some(x)),
                    _ => g[2].unwrap_or("").to_string(),
                }
            });
            i += 1;
        }
        jsr::trim(&out).to_string()
    };
    let px = |v: &str| px_of(&resolve(v));
    let at_keys: Vec<String> = rec(ctx, part).and_then(|r| r.get("at")).and_then(|a| a.as_object()).map(|a| a.keys().cloned().collect()).unwrap_or_default();
    let reader = |family: &str| -> Box<dyn Fn(&str) -> Option<String> + '_> {
        let owns_family = at_keys.iter().map(|s| s.as_str()).chain(FAMILY_PROPS.iter().copied()).filter(|k| jsr::test(family, "", k)).any(|k| own(k).is_some());
        Box::new(move |prop: &str| if owns_family { own(prop) } else { drawn_value(ctx, part, prop) })
    };
    let len = |v: &Option<String>| v.as_deref().map(|v| px(v).unwrap_or(0.0)).unwrap_or(0.0);
    let pad = block_sides(&*reader("^padding"), "padding");
    let border = block_sides(&*reader("^border"), "border-width");
    let sizes = reader(r"^(min-)?height$|block-size$");
    let explicit: Vec<f64> = [sizes("height"), sizes("min-height"), sizes("block-size")].into_iter().filter_map(|v| v.and_then(|v| px(&v))).collect();
    let text = reader("^(font-size|line-height)$");
    let line_of = |size: Option<String>, leading: Option<String>| -> Option<f64> {
        let font_px = px(size.as_deref().unwrap_or("var(--text-body-size, 16px)")).unwrap_or(16.0);
        let lh = resolve(leading.as_deref().unwrap_or("var(--text-body-leading)"));
        if jsr::test(r"^[\d.]+$", "", &lh) {
            Some(super::super::catalog::js_number(&lh) * font_px)
        } else if lh == "normal" || lh.is_empty() {
            None
        } else {
            px(&lh)
        }
    };
    let inner: Vec<f64> = rec(ctx, part)
        .and_then(|r| r.get("inside"))
        .and_then(|i| i.as_object())
        .map(|i| {
            i.iter()
                .filter(|(tok, props)| strs(props).iter().any(|p| p == "line-height") && tok.ends_with("-leading"))
                .filter_map(|(tok, _)| line_of(Some(format!("var({})", jsr::replace("-leading$", "", tok, "-size"))), Some(format!("var({tok})"))))
                .collect()
        })
        .unwrap_or_default();
    let line = if text("line-height").is_none() && !inner.is_empty() { Some(inner.iter().cloned().fold(f64::NEG_INFINITY, f64::max)) } else { line_of(text("font-size"), text("line-height")) };
    let bx = line.map(|l| len(&pad[0]) + len(&pad[1]) + len(&border[0]) + len(&border[1]) + l);
    let all: Vec<f64> = explicit.into_iter().chain(bx).collect();
    if all.is_empty() {
        None
    } else {
        Some(all.into_iter().fold(f64::NEG_INFINITY, f64::max))
    }
}

pub fn bar_fit_problems(ctx: &Ctx, data: &ThemeData, res: &Resolved) -> Vec<ThemeProblem> {
    let map = &ctx.c.map;
    let mut tokens: Map<String, Value> = super::super::parts::token_defaults(&ctx.project);
    for (k, v) in &res.light {
        tokens.insert(k.clone(), Value::String(v.clone()));
    }
    let px_of = |v: &str| size_px(v, &tokens);
    // (The settings a part's plain rule takes, latest first, with the
    // property each spells: read once, as every part asks.)
    let plain: Vec<(String, &Setting)> = latest(data)
        .filter(|x| f(x, "source") == Some("property") && !has(x, "when") && !has(x, "state") && (!has(x, "mode") || f(x, "mode") == Some("light")))
        .map(|x| {
            let thing = super::super::jsv::string(x.fields.get("thing"));
            (super::super::names::property_spelling(&thing).unwrap_or(thing), x)
        })
        .collect();
    let own = |part: &str, prop: &str| -> Option<String> { plain.iter().find(|(spelled, x)| spelled == prop && parts_of(ctx, x).iter().any(|q| q == part)).map(|(_, x)| value_of(x)) };
    let len = |v: &Option<String>| v.as_deref().map(|v| px_of(v).unwrap_or(0.0)).unwrap_or(0.0);
    let pad_sum = |get: &dyn Fn(&str) -> Option<String>| block_sides(get, "padding").iter().map(len).sum::<f64>();
    let owns_padding = |part: &str| BLOCK_PADDING_KEYS.iter().any(|k| own(part, &jsr::replace_fn("[A-Z]", "g", k, |g| format!("-{}", g[0].unwrap().to_lowercase()))).is_some());
    let mut out = vec![];
    for holder in map.keys() {
        let height = own(holder, "height").or_else(|| own(holder, "block-size"));
        let Some(bar_px) = height.as_deref().and_then(|h| px_of(h)) else { continue };
        if bar_px <= 0.0 {
            continue;
        }
        let rows = bar_rows(ctx, holder);
        if rows.len() != 1 {
            continue;
        }
        let row = &rows[0];
        let holder_owns = owns_padding(holder);
        let holder_pad = pad_sum(&|prop| if holder_owns { own(holder, prop) } else { drawn_value(ctx, holder, prop) });
        let row_pad = if owns_padding(row) { pad_sum(&|prop| own(row, prop)) } else { 0.0 };
        let room = bar_px - holder_pad - row_pad;
        for child in contains(ctx, row) {
            let mut at = tokens.clone();
            for x in &data.settings {
                if f(x, "source") == Some("token") && has(x, "on") && !has(x, "when") && !has(x, "state") && parts_of(ctx, x).contains(&child) {
                    at.insert(super::super::jsv::string(x.fields.get("thing")), Value::String(value_of(x)));
                }
            }
            let px_at = |v: &str| size_px(v, &at);
            let tall = part_height_px(ctx, &child, &|p| own(&child, p), &at, &px_at);
            let bare = part_height_px(ctx, &child, &|p| if p.starts_with("padding") { Some("0".into()) } else { own(&child, p) }, &at, &px_at);
            let paints = rec(ctx, &child).and_then(|r| r.get("at")).and_then(|a| a.as_object()).map(|a| {
                a.iter().any(|(k, v)| {
                    let vals: Vec<String> = v.as_object().map(|o| o.values().map(|x| super::super::jsv::string(Some(x))).collect()).unwrap_or_default();
                    (jsr::test("^background(-color|-image)?$", "", k) && vals.iter().any(|x| !jsr::test("^(transparent|none|initial|inherit)$", "", x))) || (jsr::test("^border(-(top|bottom|block))?-width$", "", k) && vals.iter().any(|x| px_at(x).unwrap_or(0.0) > 0.0))
                })
            }).unwrap_or(false)
                || data.settings.iter().any(|x| f(x, "source") == Some("property") && jsr::test("^(background|background-color|border)$", "", &super::super::jsv::string(x.fields.get("thing"))) && parts_of(ctx, x).contains(&child));
            let shown = if paints { tall } else { bare };
            let (Some(tall), Some(shown)) = (tall, shown) else { continue };
            if shown <= room + 0.5 {
                continue;
            }
            let line = part_height_px(ctx, &child, &|p| if jsr::test(r"^padding|^(min-)?height$|block-size$", "", p) { Some("0".into()) } else { own(&child, p) }, &at, &px_at);
            let fix = match bare {
                Some(b) if b <= room => format!("{} set {} padding-block {}px --on {child}", super::super::tables::P, data.name, num(((room - line.unwrap_or(b)) / 2.0).floor())),
                _ => format!("{} set {} height {}px --on {holder}", super::super::tables::P, data.name, num((tall + holder_pad + row_pad).ceil())),
            };
            out.push(ThemeProblem::new(
                format!("bar|{holder}|{row}|{child}"),
                format!(
                    "{child} is {}px tall, taller than the {}px {holder} leaves for {row} (its height {}{}): it hangs out of the bar",
                    num(super::super::css_color::js_round(tall)),
                    num(super::super::css_color::js_round(room)),
                    height.as_deref().unwrap(),
                    if holder_pad + row_pad != 0.0 { " less the padding" } else { "" }
                ),
                Some(fix),
            ));
        }
    }
    out
}

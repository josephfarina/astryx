//! `scopedFillPairProblems`: a fill color and the text drawn on it, set
//! inside a part, measured as that part's scope resolves them.

use super::super::css_color::{alpha_of, hex, parse_color, ratio};
use super::super::jsr;
use super::super::types::{Resolved, Setting, ThemeData};
use super::*;
use std::collections::HashSet;

pub fn scoped_fill_pair_problems(ctx: &Ctx, data: &ThemeData, res: &Resolved) -> Vec<ThemeProblem> {
    let defaults = super::super::parts::token_defaults(&ctx.project);
    let pair_of = |tok: &str| -> Option<(String, String)> {
        if let Some(on) = jsr::group(r"^--color-on-([\w-]+)$", "", tok, 1) {
            if defaults.contains_key(&format!("--color-{on}")) {
                return Some((format!("--color-{on}"), tok.to_string()));
            }
        }
        if let Some(fill) = jsr::group(r"^--color-([\w-]+)$", "", tok, 1) {
            if defaults.contains_key(&format!("--color-on-{fill}")) {
                return Some((tok.to_string(), format!("--color-on-{fill}")));
            }
        }
        None
    };
    let modes = modes_of(data);
    let in_mode = |v: &str, m: &str| deep_in_mode(v, m, 4, false, |r| res_str(res, m, r));
    let mut out = vec![];
    let mut done: HashSet<String> = HashSet::new();
    let reads_itself = |t: &str, tok: &str| -> bool {
        rec(ctx, t).map(|r| r["own"].as_object().map(|o| o.values().any(|v| v["tokens"].as_object().map(|x| x.contains_key(tok)).unwrap_or(false))).unwrap_or(false) || r["inside"].as_object().map(|i| i.contains_key(tok)).unwrap_or(false)).unwrap_or(false)
    };
    for x in &data.settings {
        if f(x, "source") != Some("token") || !has(x, "on") || has(x, "state") || has(x, "when") {
            continue;
        }
        let Some((fill_tok, on_tok)) = pair_of(f(x, "thing").unwrap_or("undefined")) else { continue };
        let on = f(x, "on").unwrap();
        let readers: Vec<String> = contains(ctx, on).into_iter().filter(|c| reads_itself(c, &on_tok)).collect();
        let around = |q: &str| holds(ctx, q, on);
        let held = contains(ctx, on);
        let holds_reader = |q: &str| held.iter().any(|h| h == q) && contains(ctx, q).iter().any(|c| readers.contains(c));
        let touches = |y: &Setting| -> bool {
            if !y.fields.get("on").map(|v| !v.is_null()).unwrap_or(false) {
                return has(y, "when") || has(y, "state");
            }
            parts_of(ctx, y).iter().any(|q| around(q) || readers.contains(q) || holds_reader(q) || (q == on && (f(y, "on") != Some(on) || has(y, "when") || has(y, "state"))))
        };
        if reads_itself(on, &on_tok) || readers.is_empty() {
            continue;
        }
        let drawn_elsewhere: Vec<&Setting> = data.settings.iter().filter(|y| f(y, "source") == Some("token") && f(y, "thing") == Some(on_tok.as_str()) && touches(y)).collect();
        for m in &modes {
            let m = m.as_str();
            if has(x, "mode") && f(x, "mode") != Some(m) {
                continue;
            }
            if drawn_elsewhere.iter().any(|y| !has(y, "mode") || f(y, "mode") == Some(m)) {
                continue;
            }
            let key = format!("scoped-fill|{on}|{fill_tok}|{m}");
            if !done.insert(key.clone()) {
                continue;
            }
            let in_scope = |tok: &str| {
                let set = latest(data).find(|y| f(y, "source") == Some("token") && f(y, "thing") == Some(tok) && f(y, "on") == Some(on) && !has(y, "state") && !has(y, "when") && (!has(y, "mode") || f(y, "mode") == Some(m)));
                in_mode(&set.map(value_of).unwrap_or_else(|| format!("var({tok})")), m)
            };
            let fill_value = in_scope(&fill_tok);
            let on_value = in_scope(&on_tok);
            let page = page_or_plain(&in_mode("var(--color-background-body)", m), m);
            let (Some(fill_rgb), Some(on_rgb)) = (parse_color(&fill_value), parse_color(&on_value)) else { continue };
            if alpha_of(&fill_value) < 1.0 {
                continue;
            }
            let fill = over(&fill_rgb, alpha_of(&fill_value), &page);
            let text = over(&on_rgb, alpha_of(&on_value), &fill);
            let r = ratio(&text, &fill);
            if r >= 4.5 {
                continue;
            }
            out.push(ThemeProblem::new(
                key,
                format!("inside {on}, {on_tok} ({}) on {fill_tok} ({}) is {}:1 in {m}: what it holds filled with {fill_tok} ({}) draws its text at that; text needs 4.5:1", hex(&text), hex(&fill), ratio_words(r), readers.iter().take(2).cloned().collect::<Vec<_>>().join(", ")),
                Some(format!("{} set {} {on_tok} '{}' --on {on}{}", super::super::tables::P, data.name, nearest_reading(&text, &[fill], 4.5), mode_flag(data, m))),
            ));
        }
    }
    out
}

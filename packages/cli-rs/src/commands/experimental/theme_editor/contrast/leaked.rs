//! `leakedButtonProblems`: a button color the theme sets that also paints
//! the buttons Core draws inside a toast, measured on the toast's fill.

use super::super::css_color::{alpha_of, hex, parse_color, ratio, Rgb};
use super::super::jsr;
use super::super::types::{Resolved, ThemeData};
use super::*;

struct Fill {
    kind: String,
    mode: String,
    scheme: String,
    value: String,
    rgb: Rgb,
}

pub fn leaked_button_problems(ctx: &Ctx, data: &ThemeData, res: &Resolved) -> Vec<ThemeProblem> {
    let modes = modes_of(data);
    let in_mode = |v: &str, m: &str| deep_in_mode(v, m, 4, false, |r| res_str(res, m, r));
    let solid = |v: &str, under: &Rgb| parse_color(v).map(|c| over(&c, alpha_of(v), under));
    let mut out: indexmap::IndexMap<String, ThemeProblem> = indexmap::IndexMap::new();
    let p_ = super::super::tables::P;
    for m in ctx.c.map.keys().filter(|q| auto_media_part(ctx, q)) {
        let held = rec(ctx, m).map(|r| strs(&r["holdsVariants"]["button"])).unwrap_or_default();
        if held.is_empty() {
            continue;
        }
        let reads = ctx.c.part_reads(m, Some("background"));
        let types = attr_values(ctx, m, "type");
        let mut fills: Vec<Fill> = vec![];
        for mode in &modes {
            let mode = mode.as_str();
            let Some(page) = parse_color(&res_get(res, mode, "--color-background-body").js()) else { continue };
            for kind in std::iter::once(String::new()).chain(types.iter().cloned()) {
                let cond = if kind.is_empty() { String::new() } else { format!("type={kind}") };
                let fill_set = latest(data).find(|y| f(y, "source") == Some("property") && f(y, "thing").map(|th| jsr::test("^background(-color)?$", "", th)).unwrap_or(false) && !has(y, "state") && (!has(y, "mode") || f(y, "mode") == Some(mode)) && (!has(y, "when") || f(y, "when") == Some(format!("type:{kind}").as_str())) && has(y, "on") && parts_of(ctx, y).iter().any(|q| q == m));
                let read = reads.iter().find(|r| !cond.is_empty() && r.when.contains(&cond)).or_else(|| reads.iter().find(|r| r.when.iter().any(|w| w.is_empty())));
                let value = match (fill_set, read) {
                    (Some(s), _) => in_mode(&value_of(s), mode),
                    (None, Some(r)) => in_mode(&format!("var({})", r.token), mode),
                    _ => String::new(),
                };
                if jsr::test(r"gradient\(|url\(", "", &value) {
                    continue;
                }
                let Some(rgb) = solid(&value, &page) else { continue };
                let side = auto_media_side(Some(&value), res_mode(res, mode), mode, kind == "error");
                fills.push(Fill { kind: kind.clone(), mode: mode.to_string(), scheme: if side == "off" { mode.to_string() } else { side }, value, rgb });
            }
        }
        for scheme in ["light", "dark"] {
            let here: Vec<&Fill> = fills.iter().filter(|fl| fl.scheme == scheme).collect();
            if here.is_empty() {
                continue;
            }
            let x = latest(data).find(|y| f(y, "source") == Some("property") && f(y, "thing") == Some("color") && !has(y, "state") && (!has(y, "mode") || f(y, "mode") == Some(scheme)) && has(y, "on") && parts_of(ctx, y).iter().any(|q| q == "button") && (!has(y, "when") || held.iter().any(|v| f(y, "when") == Some(format!("variant:{v}").as_str()))));
            let Some(x) = x else { continue };
            let Some(page) = parse_color(res_get(res, scheme, "--color-background-body").or_empty()) else { continue };
            let Some(color) = solid(&in_mode(&value_of(x), scheme), &page) else { continue };
            let failing: Vec<&&Fill> = here.iter().filter(|fl| ratio(&color, &fl.rgb) < 3.0).collect();
            if failing.is_empty() {
                continue;
            }
            let surface = solid(res_get(res, scheme, "--color-background-surface").or_empty(), &page);
            let grounds: Vec<Rgb> = if modes.iter().any(|m| m == scheme) { std::iter::once(page).chain(surface).collect() } else { vec![] };
            let mut best: Option<String> = None;
            let mut steps = usize::MAX;
            for end in [[0.0, 0.0, 0.0], [255.0, 255.0, 255.0]] {
                let mut i = 0;
                while i <= 100 && i < steps {
                    let c: Rgb = std::array::from_fn(|k| super::super::css_color::js_round(color[k] + ((end[k] - color[k]) * i as f64) / 100.0));
                    if here.iter().all(|fl| ratio(&c, &fl.rgb) >= 3.0) && grounds.iter().all(|g| ratio(&c, g) >= 4.5) {
                        best = Some(hex(&c));
                        steps = i;
                        break;
                    }
                    i += 1;
                }
            }
            for fl in failing {
                let where_ = format!("{m}{}", if fl.kind.is_empty() { String::new() } else { format!(" (type {})", fl.kind) });
                let key = format!("leak|button|{m}|{}|{}", fl.kind, fl.mode);
                if out.contains_key(&key) {
                    continue;
                }
                let text = format!(
                    "your button color ({}) also paints the close button in {where_}: it is {}:1 on the {m}'s fill ({}) in {}, and an icon needs 3:1; no setting keeps the {m}'s buttons apart{}",
                    describe(x),
                    ratio_words(ratio(&color, &fl.rgb)),
                    fl.value,
                    fl.mode,
                    if best.is_some() { String::new() } else { format!(", and no one button color reads on every {m} and on the page") }
                );
                let fix = best.as_ref().map(|b| {
                    format!(
                        "{p_} set {} color '{b}' --on {}{}{}{}",
                        data.name,
                        super::super::jsv::string(x.fields.get("on")),
                        if has(x, "only") { " --only" } else { "" },
                        if has(x, "when") { format!(" --when {}", super::super::jsv::string(x.fields.get("when"))) } else { String::new() },
                        if has(x, "mode") || modes.len() > 1 { format!(" --mode {scheme}") } else { String::new() }
                    )
                });
                out.insert(key.clone(), ThemeProblem::new(key, text, fix));
            }
        }
    }
    out.into_values().collect()
}

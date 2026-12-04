//! `scopedTextProblems`: text contrast for a part in one state or
//! condition the theme styles on its own, which the census drew at rest.

use super::super::css_color::{alpha_of, hex, parse_color, ratio};
use super::super::jsr;
use super::super::types::{Resolved, Setting, ThemeData};
use super::*;

/// What the check found: the problems, and the settings (by their place in
/// the settings) whose text or fill cannot be read as one color.
pub struct Scoped {
    pub problems: Vec<ThemeProblem>,
    pub unmeasured: Vec<usize>,
}

fn scoped_color(x: &Setting) -> bool {
    let thing = super::super::jsv::string(x.fields.get("thing"));
    has(x, "on") && (has(x, "state") || (has(x, "when") && !jsr::test("^variant:", "", &super::super::jsv::string(x.fields.get("when"))))) && (jsr::test("^(color|background|background-color)$", "", &thing) || jsr::test("^--color-", "", &thing))
}

/// `(y.state ?? null)` as text.
fn or_null(x: &Setting, k: &str) -> Option<String> {
    match x.fields.get(k) {
        None | Some(Value::Null) => None,
        Some(v) => Some(super::super::jsv::string(Some(v))),
    }
}

pub fn scoped_text_problems(ctx: &Ctx, data: &ThemeData, res: &Resolved) -> Scoped {
    let modes = modes_of(data);
    let in_mode = |v: &str, m: &str| deep_in_mode(v, m, 4, false, |r| res_str(res, m, r));
    let mut out: indexmap::IndexMap<String, ThemeProblem> = indexmap::IndexMap::new();
    let mut unmeasured: Vec<usize> = vec![];
    let mut done: std::collections::HashSet<String> = Default::default();
    let p_ = super::super::tables::P;
    for (xi, x) in data.settings.iter().enumerate().filter(|(_, x)| scoped_color(x)) {
        let st = if has(x, "state") { Some(value_str(x, "state")) } else { None };
        let when = if has(x, "when") { Some(value_str(x, "when")) } else { None };
        for tp in parts_of(ctx, x).iter().cloned() {
            let scope_key = format!("{tp}|{}|{}", st.as_deref().unwrap_or(""), when.as_deref().unwrap_or(""));
            if !done.insert(scope_key) {
                continue;
            }
            let terms_of = |w: &str| -> Vec<String> { w.split(' ').next().unwrap_or("").split(',').map(String::from).collect() };
            let in_variant = |w: &str| {
                let terms = terms_of(w);
                when.as_deref().unwrap_or("null").split('+').all(|c| terms.contains(&c.replacen(':', "=", 1)))
            };
            let in_scope = |w: &str| st.as_deref().map(|s| jsr::test(&format!(r"(^|[\s,]){s}="), "", w)).unwrap_or(true) && (when.is_none() || in_variant(w));
            let here = |y: &Setting, m: &str, scoped: bool| -> bool {
                has(y, "on") && (!has(y, "mode") || f(y, "mode") == Some(m)) && if scoped { or_null(y, "state") == st && or_null(y, "when") == when } else { !has(y, "state") && !has(y, "when") } && parts_of(ctx, y).contains(&tp)
            };
            let latest_of = |test: &dyn Fn(&Setting) -> bool, m: &str| -> Option<&Setting> { latest(data).find(|y| test(y) && here(y, m, true)).or_else(|| latest(data).find(|y| test(y) && here(y, m, false))) };
            let token_value = |tok: &str, m: &str| match latest_of(&|y| f(y, "source") == Some("token") && f(y, "thing") == Some(tok), m) {
                Some(s) => in_mode(&value_of(s), m),
                None => in_mode(&format!("var({tok})"), m),
            };
            let read_of = |group: &str| {
                let reads = ctx.c.part_reads(&tp, Some(group));
                reads.iter().find(|r| r.when.iter().any(|w| in_scope(w))).or_else(|| if when.is_some() && st.is_some() { reads.iter().find(|r| r.when.iter().any(|w| in_variant(w))) } else { None }).or_else(|| reads.iter().find(|r| r.when.iter().any(|w| w.is_empty()))).cloned()
            };
            for m in &modes {
                let m = m.as_str();
                if !data.settings.iter().any(|y| scoped_color(y) && here(y, m, true)) {
                    continue;
                }
                let page_s = res_get(res, m, "--color-background-body").js();
                let Some(page) = parse_color(&page_s) else { continue };
                let fill_set = latest_of(&|y| f(y, "source") == Some("property") && jsr::test("^background(-color)?$", "", &super::super::jsv::string(y.fields.get("thing"))), m);
                let fill_read = read_of("background");
                let ground_value = match (fill_set, &fill_read) {
                    (Some(s), _) => in_mode(&value_of(s), m),
                    (None, Some(r)) => token_value(&r.token, m),
                    _ => page_s.clone(),
                };
                let color_set = latest_of(&|y| f(y, "source") == Some("property") && f(y, "thing") == Some("color"), m);
                let text_read = read_of("text");
                let draws_text = |q: &str| !ctx.c.part_reads(q, Some("text")).is_empty();
                if text_read.is_none() && color_set.is_none() && !contains(ctx, &tp).iter().any(|q| draws_text(q)) {
                    continue;
                }
                let text_token = text_read.as_ref().map(|r| r.token.clone()).unwrap_or_else(|| "--color-text-primary".into());
                let text_value = match color_set {
                    Some(s) => in_mode(&value_of(s), m),
                    None => token_value(&text_token, m),
                };
                if jsr::test(r"gradient\(|url\(", "", &format!("{ground_value}{text_value}")) {
                    unmeasured.push(xi);
                    continue;
                }
                let (Some(g0), Some(fg0)) = (parse_color(&ground_value), parse_color(&text_value)) else {
                    unmeasured.push(xi);
                    continue;
                };
                let ground = over(&g0, alpha_of(&ground_value), &page);
                let fg = over(&fg0, alpha_of(&text_value), &ground);
                let r = ratio(&fg, &ground);
                if r >= 4.5 {
                    continue;
                }
                let scope = when.iter().map(|w| format!("--when {w}")).chain(st.iter().map(|s| format!("--state {s}"))).collect::<Vec<_>>().join(" ");
                let label = when.iter().map(|w| w.replace(':', " ").replace('+', ", ")).chain(st.iter().cloned()).collect::<Vec<_>>().join(", ");
                let fix = nearest_reading(&fg, &[ground], 4.5);
                let thing = if color_set.is_some() || text_read.is_none() { "color".to_string() } else { text_token.clone() };
                let key = format!("scoped-text|{tp}|{}|{}|{m}", st.as_deref().unwrap_or(""), when.as_deref().unwrap_or(""));
                let accent = parse_color(res_get(res, m, "--color-accent").or_empty());
                let solid = match accent {
                    Some(a) if color_set.is_some() && st.is_some() && fill_set.is_none() && fill_read.as_ref().map(|r| r.token.starts_with("--color-overlay-")).unwrap_or(false) => Some(nearest_reading(&a, &[fg0], 4.5)),
                    _ => None,
                };
                let mf = mode_flag(data, m);
                let fix_line = match solid {
                    Some(sol) => {
                        let mut lines = vec![format!("{p_} set {} background-color '{sol}' --on {tp} {scope}{mf}", data.name)];
                        let mut toks: indexmap::IndexSet<String> = indexmap::IndexSet::new();
                        for q in ctx.parts.get("pairs").and_then(|p| p.as_array()).into_iter().flatten() {
                            let fg_t = q["fg"]["target"].as_str();
                            let tok = super::super::jsv::string(q["fg"]["tokens"].get(0));
                            if q["bg"]["target"].as_str() == Some(tp.as_str()) && fg_t != Some(tp.as_str()) && tok.starts_with("--color-text-") {
                                toks.insert(tok);
                            }
                        }
                        lines.extend(toks.into_iter().map(|tok| format!("{p_} set {} {tok} '{}' --on {tp} {scope}{mf}", data.name, hex(&fg0))));
                        lines.join(" && ")
                    }
                    None => format!("{p_} set {} {thing} '{fix}' --on {tp} {scope}{mf}", data.name),
                };
                out.insert(
                    key.clone(),
                    ThemeProblem::new(
                        key,
                        format!(
                            "text in {tp} ({label}) is {}:1 in {m} ({text_value} on {tp}'s {} there); text needs 4.5:1",
                            ratio_words(r),
                            if fill_set.is_some() { ground_value.clone() } else if let Some(fr) = &fill_read { fr.token.clone() } else { "page".to_string() }
                        ),
                        Some(fix_line),
                    ),
                );
            }
        }
    }
    Scoped { problems: out.into_values().collect(), unmeasured }
}

/// `String(x[k])`.
fn value_str(x: &Setting, k: &str) -> String {
    super::super::jsv::string(x.fields.get(k))
}

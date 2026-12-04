//! Port of `api/theme/palette/generate/editor-look.mjs`: the theme
//! editor's own rules over the mapping, the colors it grows beyond
//! `themePalette()`'s mapping.

use super::color::{composite_over, js_round};
use super::derive_look::*;
use super::mapping::{hex, is_look_token, ratio, round2, sval, split_top_comma, status_word, Context, Dial, Rgb, Tools, STATUS_TOKEN, TEXT, TEXT_PROPS};
use super::shade::{js_num, truthy, Shade, Token};
use crate::json::{self, Map, Value};
use indexmap::IndexMap;

/// What the editor's rules add to a mapping (`EditorLookResult`), as JSON.
pub struct EditorLook {
    pub categories: Value,
    pub statuses: Value,
    pub code: Vec<String>,
    pub cvd: Vec<Value>,
    pub kept: Vec<Value>,
}

fn categories_json(badges: &str, chart: &str, limits: &[String], moved: &[String], alike: bool, unread: bool) -> Value {
    let mut m = Map::new();
    m.insert("badges".into(), Value::String(badges.into()));
    m.insert("chart".into(), Value::String(chart.into()));
    m.insert("limits".into(), Value::Array(limits.iter().map(|s| Value::String(s.clone())).collect()));
    m.insert("moved".into(), Value::Array(moved.iter().map(|s| Value::String(s.clone())).collect()));
    m.insert("alike".into(), Value::Bool(alike));
    m.insert("unread".into(), Value::Bool(unread));
    Value::Object(m)
}

fn statuses_json(roles: &[String], why: &[String], short: &[String]) -> Value {
    let mut m = Map::new();
    m.insert("roles".into(), Value::Object(json::js_key_order(roles.iter().map(|r| (r.clone(), Value::String("derived".into()))).collect())));
    m.insert("why".into(), Value::Array(why.iter().map(|s| Value::String(s.clone())).collect()));
    m.insert("short".into(), Value::Array(short.iter().map(|s| Value::String(s.clone())).collect()));
    Value::Object(m)
}

impl EditorLook {
    pub fn none() -> EditorLook {
        EditorLook { categories: categories_json("none", "none", &[], &[], false, false), statuses: statuses_json(&[], &[], &[]), code: vec![], cvd: vec![], kept: vec![] }
    }
}

const HUE_FILL_PARTS: [&str; 4] = ["card", "clickable-card", "selectable-card", "token"];
const LOOK_TEXT: [&str; 3] = ["--color-text-primary", "--color-text-secondary", "--color-text-accent"];
const LOOK_GROUNDS: [&str; 3] = ["--color-background-body", "--color-background-surface", "--color-background-card"];

/// `Object.entries(v)` of an object or array value (strings and others
/// hold no entry the callers keep).
fn entries(v: Option<&Value>) -> Vec<(String, Value)> {
    match v {
        Some(Value::Object(m)) => json::js_key_order(m.clone()).into_iter().collect(),
        Some(Value::Array(a)) => a.iter().enumerate().map(|(i, x)| (i.to_string(), x.clone())).collect(),
        _ => vec![],
    }
}

/// `basePairs(base)`: `[pair, text, fill]`.
fn base_pairs(base: Option<&Value>) -> Vec<(Value, String, String)> {
    let mut out = Vec::new();
    let obj = |kv: Vec<(&str, Value)>| Value::Object(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
    for hue in CATEGORY_HUES {
        out.push((obj(vec![("kind", "category".into()), ("hue", hue.into())]), format!("var(--color-text-{hue})"), format!("var(--color-background-{hue})")));
    }
    for role in ["info", "success", "warning", "error"] {
        out.push((obj(vec![("kind", "status".into()), ("role", role.into()), ("tint", false.into())]), format!("var(--color-on-{role})"), format!("var(--color-{role})")));
        out.push((obj(vec![("kind", "status".into()), ("role", role.into()), ("tint", true.into())]), format!("var(--color-on-{role}-muted)"), format!("var(--color-{role}-muted)")));
    }
    for (part, rules) in entries(base.and_then(|b| b.get("components"))) {
        for (key, raw) in entries(Some(&rules)) {
            let Some(block) = raw.as_object() else { continue };
            let hue = key.strip_prefix("variant:").or_else(|| key.strip_prefix("color:")).filter(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_lowercase()));
            let fill = match block.get("backgroundColor") {
                Some(v) if !v.is_null() => Some(v.clone()),
                _ => match hue {
                    Some(h) if HUE_FILL_PARTS.contains(&part.as_str()) && CATEGORY_HUES.contains(&h) => Some(Value::String(format!("var(--color-background-{h})"))),
                    _ => None,
                },
            };
            let Some(Value::String(fill)) = fill else { continue };
            for prop in TEXT_PROPS {
                if let Some(Value::String(text)) = block.get(prop) {
                    out.push((obj(vec![("kind", "part".into()), ("part", part.clone().into()), ("block", key.clone().into()), ("prop", prop.into())]), text.clone(), fill.clone()));
                }
            }
        }
    }
    out
}

/// `/var\((--[\w-]+)\)/g` matches.
fn var_refs(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = v;
    while let Some(i) = rest.find("var(--") {
        let after = &rest[i + 4..];
        let n = 2 + after[2..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').map(|c| c.len_utf8()).sum::<usize>();
        if n > 2 && after[n..].starts_with(')') {
            out.push(after[..n].to_string());
            rest = &after[n + 1..];
        } else {
            rest = &rest[i + 4..];
        }
    }
    out
}

/// `/^var\((--[\w-]+)\)$/`.
fn lone_var(x: &str) -> Option<&str> {
    let inner = x.strip_prefix("var(")?.strip_suffix(')')?;
    (inner.len() > 2 && inner.starts_with("--") && inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')).then_some(inner)
}

/// `/^light-dark\((.*)\)$/is`.
fn light_dark_inner(x: &str) -> Option<&str> {
    if x.len() < 12 || !x.is_char_boundary(11) || !x[..11].eq_ignore_ascii_case("light-dark(") || !x.ends_with(')') {
        return None;
    }
    Some(&x[11..x.len() - 1])
}

/// `keepWhereBaseReads(tokens, base, modes, isLook, reader)`.
fn keep_where_base_reads(tokens: &mut IndexMap<String, Token>, ctx: &Context, modes: &[&str], is_look: &dyn Fn(&str) -> bool) -> Vec<Value> {
    let mut kept = Vec::new();
    let pairs = base_pairs(ctx.base);
    fn color_of(tokens: &IndexMap<String, Token>, ctx: &Context, v: &str, m: &str, now: bool, depth: usize) -> Option<Rgb> {
        if depth > 6 {
            return None;
        }
        let mut x = v.trim().to_string();
        if let Some(inner) = light_dark_inner(&x) {
            let halves = split_top_comma(inner);
            if halves.len() == 2 {
                x = halves[if m == "light" { 0 } else { 1 }].trim().to_string();
            }
        }
        if let Some(r) = lone_var(&x) {
            let own = if now { tokens.get(r).map(|t| t.mode(m).color.clone()) } else { None };
            let next = own.or_else(|| ctx.base_of(m, r).map(|v| sval(Some(v)))).unwrap_or_default();
            return color_of(tokens, ctx, &next, m, now, depth + 1);
        }
        let rgb = (ctx.rgb)(&x)?;
        let page_v = (if now { tokens.get("--color-background-body").map(|t| t.mode(m).color.clone()) } else { None })
            .or_else(|| ctx.base_of(m, "--color-background-body").map(|v| sval(Some(v))))
            .unwrap_or_else(|| if m == "light" { "#ffffff".into() } else { "#000000".into() });
        let page = (ctx.rgb)(&page_v);
        let a = (ctx.alpha)(&x);
        Some(match page {
            Some(p) if a < 1.0 => composite_over(rgb, a, p),
            _ => rgb,
        })
    }
    for _ in 0..6 {
        let mut changed = false;
        for &m in modes {
            for (pair, text, fill) in &pairs {
                let reads = |v: &str, tokens: &IndexMap<String, Token>| -> Vec<String> { var_refs(v).into_iter().filter(|k| is_look(k) && tokens.contains_key(k)).collect() };
                let mut involved = reads(text, tokens);
                involved.extend(reads(fill, tokens));
                involved.retain(|k| tokens.get(k).map(|t| t.mode(m).family.as_deref() != Some("literal")).unwrap_or(true));
                if involved.is_empty() {
                    continue;
                }
                let (ft, bt) = (color_of(tokens, ctx, text, m, true, 0), color_of(tokens, ctx, fill, m, true, 0));
                let (fb, bb) = (color_of(tokens, ctx, text, m, false, 0), color_of(tokens, ctx, fill, m, false, 0));
                let (Some(ft), Some(bt)) = (ft, bt) else { continue };
                let now = ratio(&ft, &bt);
                let was = match (fb, bb) {
                    (Some(a), Some(b)) => ratio(&a, &b),
                    _ => 0.0,
                };
                if now >= TEXT || now >= was - 0.01 {
                    continue;
                }
                for k in involved {
                    let Some(value) = ctx.base_of(m, &k) else { continue };
                    let value = sval(Some(value));
                    if let Some(tok) = tokens.get_mut(&k) {
                        *tok.mode_mut(m) = Shade::new(0.0, value).with_family("literal");
                    }
                    let mut e = Map::new();
                    e.insert("token".into(), Value::String(k.clone()));
                    e.insert("mode".into(), Value::String(m.into()));
                    e.insert("pair".into(), pair.clone());
                    e.insert("ratio".into(), json::num(round2(now)));
                    kept.push(Value::Object(e));
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    kept
}

/// `isLookOrStatus(k)`.
fn is_look_or_status(k: &str) -> bool {
    if is_look_token(k) {
        return true;
    }
    let Some(mut rest) = k.strip_prefix("--color-") else { return false };
    for p in ["on-", "text-", "icon-", "border-"] {
        if let Some(r) = rest.strip_prefix(p) {
            rest = r;
            break;
        }
    }
    let rest = rest.strip_suffix("-muted").unwrap_or(rest);
    ["info", "success", "warning", "error"].contains(&rest)
}

/// `^--color-(?:(?:on|text|icon|border)-)?<word>(?:-muted)?$`.
fn is_status_token_of(k: &str, word: &str) -> bool {
    let Some(rest) = k.strip_prefix("--color-") else { return false };
    let try_rest = |r: &str| r == word || r.strip_suffix("-muted") == Some(word);
    if try_rest(rest) {
        return true;
    }
    ["on-", "text-", "icon-", "border-"].iter().any(|p| rest.strip_prefix(p).map(try_rest).unwrap_or(false))
}

/// `grownFamilies(dials, context)`: `(id, name, seed)` in order.
pub fn grown_families(dials: &[Dial], base: Option<&Value>, rgb: &dyn Fn(&str) -> Option<Rgb>, alpha: &dyn Fn(&str) -> f64) -> Vec<(String, String, String)> {
    if dials.is_empty() {
        return vec![];
    }
    let named = |id: &str, seed: String| {
        let mut cs = id.chars();
        let name = cs.next().map(|c| format!("{}{}", c.to_uppercase(), cs.as_str())).unwrap_or_default();
        (id.to_string(), name, seed)
    };
    let accent = dials.iter().find(|d| d.id == "accent").map(|d| d.seed.as_str());
    let neutral = dials.iter().find(|d| d.id == "neutral").map(|d| d.seed.as_str());
    let mut out: Vec<(String, String, String)> = look_seeds(accent, neutral).into_iter().map(|(id, s)| named(&id, s)).collect();
    let mut base_colors = IndexMap::new();
    for (d, w) in STATUS_TOKEN {
        if dials.iter().any(|f| f.id == d) {
            continue;
        }
        let v = base.and_then(|b| b.get("light")).and_then(|l| l.get(format!("--color-{w}"))).filter(|v| !v.is_null()).map(|v| sval(Some(v)));
        if let Some(v) = v.filter(|v| !v.is_empty()) {
            if let Some(c) = rgb(&v) {
                if alpha(&v) >= 1.0 {
                    base_colors.insert(d.to_string(), hex(&c));
                }
            }
        }
    }
    for (id, seed) in status_seeds(&base_colors, accent) {
        if !out.iter().any(|f| f.0 == id) {
            out.push(named(&id, seed));
        }
    }
    out
}

/// `growLook(input)`: the colors written into `tokens`, and what they gave up.
pub fn grow_look(candidate: &Value, dials: &[Dial], ctx: &Context, tokens: &mut IndexMap<String, Token>, modes: &[&'static str], set_exactly: &dyn Fn(&str) -> bool, t: &Tools) -> EditorLook {
    let palette = &candidate["palette"];
    let stops = t.stops.clone();
    let has = ctx.has;
    let wanted = |k: &str| has(k) && !set_exactly(k);
    let shown: Vec<&'static str> = ctx.shown.clone().unwrap_or_else(|| modes.to_vec());
    let colorin = |v: &str, m: &str| t.color_in(Some(&Value::String(v.to_string())), m);
    let look_colors = |tokens: &IndexMap<String, Token>, ks: &[&str], m: &str| -> Vec<String> {
        ks.iter()
            .filter_map(|k| {
                let v = match tokens.get(*k) {
                    Some(tok) => Some(tok.mode(m).color.clone()),
                    None => colorin(&ctx.base_of(m, k).map(|v| sval(Some(v))).unwrap_or_default(), m),
                };
                v.filter(|v| !v.is_empty() && t.parse(v).is_some() && t.alpha(v) >= 1.0)
            })
            .collect()
    };
    // Categories.
    let categories = {
        let snapshot = tokens.clone();
        let text = |m: &str| look_colors(&snapshot, &LOOK_TEXT, m);
        let grounds = |m: &str| look_colors(&snapshot, &LOOK_GROUNDS, m);
        let input = LookInput {
            palette,
            accent: dials.iter().find(|f| f.id == "accent").map(|f| f.seed.clone()),
            stops: stops.clone(),
            modes: modes.to_vec(),
            text: &text,
            grounds: &grounds,
            wanted: &wanted,
            shown: shown.clone(),
        };
        let d = derive_look_colors(&input);
        for (k, v) in d.tokens {
            tokens.insert(k, v);
        }
        categories_json(d.badges, d.chart, &d.limits, &d.moved, d.alike, d.unread)
    };
    // Statuses.
    let statuses = {
        let roles: Vec<String> = STATUS_TOKEN.iter().map(|(d, _)| d.to_string()).filter(|d| !dials.iter().any(|f| f.id == *d) && truthy(palette.get(d.as_str()))).collect();
        if roles.is_empty() {
            statuses_json(&[], &[], &[])
        } else {
            let snapshot = tokens.clone();
            let grounds = |m: &str| look_colors(&snapshot, &LOOK_GROUNDS, m);
            let inks = |m: &str, id: &str| -> Vec<Shade> {
                t.on_choices(id, m)
                    .into_iter()
                    .map(|r| {
                        let fam = r.family.clone().unwrap_or_else(|| "neutral".into());
                        Shade::new(r.stop, r.color).with_family(&fam)
                    })
                    .collect()
            };
            let accent = |m: &str| snapshot.get("--color-accent").map(|tok| tok.mode(m).color.clone());
            let input = StatusInput { palette, stops: stops.clone(), modes: modes.to_vec(), roles, grounds: &grounds, inks: &inks, accent: &accent, wanted: &wanted, shown: shown.clone() };
            let d = derive_status_colors(&input);
            for (k, v) in d.tokens {
                tokens.insert(k, v);
            }
            statuses_json(&d.roles, &d.why, &d.short)
        }
    };
    // Code colors.
    let code = {
        let snapshot = tokens.clone();
        let grounds = |m: &str| look_colors(&snapshot, &LOOK_GROUNDS, m);
        let code_ground = |m: &str| -> Option<String> {
            let v = t.exact_of("--color-syntax-background", m)?;
            let rgb = t.parse(&v)?;
            (t.alpha(&v) >= 1.0).then(|| hex(&rgb))
        };
        let input = CodeInput { palette, stops: stops.clone(), modes: modes.to_vec(), grounds: &grounds, code_ground: &code_ground, wanted: &wanted };
        let (toks, unreadable) = derive_code_colors(&input);
        for (k, v) in toks {
            tokens.insert(k, v);
        }
        unreadable
    };
    // Status fills alike to color-blind readers.
    let cvd = {
        let words = ["info", "success", "warning", "error"];
        let page_of = |m: &str| -> String {
            let v = tokens
                .get("--color-background-body")
                .map(|tok| tok.mode(m).color.clone())
                .or_else(|| colorin(&ctx.base_of(m, "--color-background-body").map(|v| sval(Some(v))).unwrap_or_default(), m))
                .unwrap_or_else(|| if m == "light" { "#ffffff".into() } else { "#000000".into() });
            match t.parse(&v) {
                Some(c) => hex(&c),
                None => if m == "light" { "#ffffff".into() } else { "#000000".into() },
            }
        };
        let pages: Vec<Value> = modes.iter().map(|m| Value::String(page_of(m))).collect();
        let mut out = Vec::new();
        for &m in modes {
            let mut fills: IndexMap<String, String> = IndexMap::new();
            for w in words {
                let k = format!("--color-{w}");
                let v = t
                    .exact_of(&k, m)
                    .or_else(|| tokens.get(&k).map(|tok| tok.mode(m).color.clone()))
                    .or_else(|| colorin(&ctx.base_of(m, &k).map(|v| sval(Some(v))).unwrap_or_default(), m));
                if let Some(v) = v.filter(|v| !v.is_empty()) {
                    if let Some(rgb) = t.parse(&v) {
                        if t.alpha(&v) >= 1.0 {
                            fills.insert(w.to_string(), hex(&rgb));
                        }
                    }
                }
            }
            let changed = |w: &str| tokens.contains_key(&format!("--color-{w}")) || t.exact_of(&format!("--color-{w}"), m).is_some();
            let page = page_of(m);
            for (a, b, vision) in cvd_clashes(&fills) {
                if changed(&a) || changed(&b) {
                    let mut e = Map::new();
                    e.insert("a".into(), Value::String(a.clone()));
                    e.insert("b".into(), Value::String(b.clone()));
                    e.insert("vision".into(), Value::String(vision.into()));
                    e.insert("mode".into(), Value::String(m.into()));
                    e.insert("colors".into(), Value::Array(vec![Value::String(fills[&a].clone()), Value::String(fills[&b].clone())]));
                    e.insert("page".into(), Value::String(page.clone()));
                    e.insert("pages".into(), Value::Array(pages.clone()));
                    out.push(Value::Object(e));
                }
            }
        }
        out
    };
    let grown_status = |k: &str| STATUS_TOKEN.iter().any(|(d, w)| !dials.iter().any(|f| f.id == *d) && is_status_token_of(k, w));
    let kept = keep_where_base_reads(tokens, ctx, modes, &|k| is_look_token(k) || (is_look_or_status(k) && grown_status(k)));
    let _ = (js_round, js_num, status_word);
    EditorLook { categories, statuses, code, cvd, kept }
}

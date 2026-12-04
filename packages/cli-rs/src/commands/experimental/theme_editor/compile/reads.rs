//! What a setting on a part reaches (`_settings.mjs`): the text tokens a
//! color goes into, the tokens a text property goes into, the base theme's
//! own value for a part, the field edges, a held text size token, the
//! badges dial's looks, and whether a one-mode color sits on a whole fill.

use super::colors::{alpha_of, composite_over, parse_color, ratio};
use super::js::*;
use super::parts::*;
use super::sizes::size_px;
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::names::kebab;
use crate::commands::experimental::theme_editor::types::ThemeData;
use crate::json::{Map, Value};
use indexmap::IndexMap;

const TEXT_ROLES: [&str; 2] = ["--color-text-primary", "--color-text-secondary"];

/// `innerTextTokens(C, part, deep, keep)`.
pub fn inner_text_tokens(ctx: &Ctx, part: &str, deep: bool, keep: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let add = |reads: Option<&Value>, out: &mut Vec<String>| {
        for (tok, props) in entries(reads) {
            if TEXT_ROLES.contains(&tok.as_str()) && strs(Some(&props)).iter().any(|p| p == "color") && !out.contains(&tok) {
                out.push(tok);
            }
        }
    };
    add(rec_field(ctx, part, "inside"), &mut out);
    if deep {
        for inner in contains(ctx, part) {
            if !keep(&inner) {
                continue;
            }
            add(rec_field(ctx, &inner, "inside"), &mut out);
            for (tok, conds) in entries(own_of(ctx, &inner).and_then(|o| o.get("color")).and_then(|c| c.get("tokens"))) {
                if TEXT_ROLES.contains(&tok.as_str())
                    && strs(Some(&conds)).iter().any(|w| {
                        let t = jsr::trim(w);
                        t.is_empty() || t == "always" || (!jsr::test(r"\s", "", t) && !jsr::test(r"(?:^|,)(?:disabled|selected|checked|readonly|aria-[\w-]+|status)=", "", w))
                    })
                    && !out.contains(&tok)
                {
                    out.push(tok);
                }
            }
        }
    }
    out.sort();
    out
}

fn color_prop_defaults(prop: Option<&Value>, reads: Option<&Value>) -> Vec<String> {
    let Some(prop) = prop else { return vec![] };
    let default = match prop.get("default") {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    };
    if let Some(own) = jsr::group(r"^'([\w-]+)'$", "", jsr::trim(&default), 1) {
        return vec![own];
    }
    let ty = match prop.get("type") {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    };
    let r = reads.and_then(|r| r.as_object());
    jsr::match_all(r"'([\w-]+)'", "g", &ty).into_iter().map(|m| m[1].clone().unwrap()).filter(|v| r.map_or(false, |r| r.contains_key(&format!("--color-text-{v}")))).collect()
}

/// `colorPropTokens(ctx, part, when)`.
pub fn color_prop_tokens(ctx: &Ctx, part: &str, when: Option<&str>) -> Vec<String> {
    if !color_prop_parts().iter().any(|p| p == part) {
        return vec![];
    }
    if let Some(named) = jsr::group(r"^color:([\w-]+)$", "", when.unwrap_or(""), 1) {
        return vec![format!("--color-text-{named}")];
    }
    if part == "heading" {
        return TEXT_ROLES.iter().map(|s| s.to_string()).collect();
    }
    let prop = part_component_docs(ctx, part).into_iter().filter_map(|(_, d)| d.get("props").and_then(|p| p.get("color")).cloned()).find(|p| !matches!(p, Value::Null | Value::Bool(false)));
    let all = color_prop_defaults(prop.as_ref(), own_of(ctx, part).and_then(|o| o.get("color")).and_then(|c| c.get("tokens")));
    let default = prop.as_ref().and_then(|p| p.get("default")).map(|d| if d.is_null() { String::new() } else { js_str(Some(d)) }).unwrap_or_default();
    let list: Vec<String> = if jsr::test(r"^'[\w-]+'$", "", jsr::trim(&default)) { all } else { all.into_iter().filter(|c| c == "primary" || c == "secondary").collect() };
    list.into_iter().map(|c| format!("--color-text-{c}")).collect()
}

fn own_has(ctx: &Ctx, part: &str, prop: &str) -> bool {
    own_of(ctx, part).and_then(|o| o.get(prop)).map_or(false, |v| !v.is_null() && v != &Value::Bool(false))
}

/// `innerPropTokens(C, part, prop)`.
pub fn inner_prop_tokens(ctx: &Ctx, part: &str, prop: &str) -> Vec<String> {
    let Some(r) = rec(ctx, part) else { return vec![] };
    if own_has(ctx, part, prop) {
        return vec![];
    }
    let mut toks: Vec<String> = if prop == "color" { vec![] } else { entries(r.get("inside")).into_iter().filter(|(_, props)| strs(Some(props)).iter().any(|p| p == prop)).map(|(t, _)| t).collect() };
    let held = contains(ctx, part);
    if toks.is_empty() && keys(r.get("inside")).is_empty() && !held.is_empty() && held.iter().all(|x| own_has(ctx, x, prop)) {
        toks = uniq(held.iter().flat_map(|x| keys(own_of(ctx, x).and_then(|o| o.get(prop)).and_then(|p| p.get("tokens")))))
            .into_iter()
            .filter(|t| !jsr::test("disabled|placeholder|accent", "", t))
            .take(4)
            .collect();
    }
    if toks.is_empty() {
        toks = column_line_tokens(ctx, part, prop);
    }
    toks
}

/// `mainTextSizeToken(C, part, tokens)`.
pub fn main_text_size_token(ctx: &Ctx, part: &str, tokens: &Map<String, Value>) -> Option<String> {
    let r = rec(ctx, part)?;
    if own_has(ctx, part, "font-size") || !contains(ctx, part).is_empty() {
        return None;
    }
    let toks: Vec<String> = entries(r.get("inside")).into_iter().filter(|(_, p)| strs(Some(p)).iter().any(|x| x == "font-size")).map(|(t, _)| t).collect();
    if toks.len() < 2 || inner_prop_tokens(ctx, part, "font-size").join(",") != toks.join(",") || !toks.iter().all(|t| jsr::test(r"^--text-[a-z0-9-]*size$", "", t)) {
        return None;
    }
    let lines = column_line_tokens(ctx, part, "font-size");
    if !lines.is_empty() && lines.join(",") == toks.join(",") {
        return None;
    }
    let mut sized: Vec<(String, Option<f64>)> = toks.iter().map(|t| (t.clone(), size_px(&format!("var({t})"), tokens))).collect();
    sized.sort_by(|a, b| b.1.unwrap_or(-1.0).partial_cmp(&a.1.unwrap_or(-1.0)).unwrap_or(std::cmp::Ordering::Equal));
    if sized.iter().any(|(_, p)| p.is_none()) || sized[0].1 == sized[1].1 {
        return None;
    }
    Some(sized[0].0.clone())
}

/// `namesToken(value, token)`.
pub fn names_token(value: &str, token: &str) -> bool {
    jsr::test(&format!(r"var\(\s*{token}\s*[,)]"), "", value)
}

/// `heldSizeTokenFor(C, s, part, thing, value, refused)`: `refused` is the
/// token check's outcome, `(soft, held)`.
pub fn held_size_token_for(ctx: &Ctx, state: Option<&str>, part: &str, thing: &str, value: &str, refused: Option<(bool, Vec<String>)>) -> Option<String> {
    let held: Vec<String> = match refused {
        Some((false, h)) => h,
        _ => vec![],
    };
    if state.map_or(false, |s| !s.is_empty())
        || held.len() != 1
        || held[0] == thing
        || !jsr::test(r"^--text-[a-z0-9-]*size$", "", thing)
        || !jsr::test(r"^--text-[a-z0-9-]*size$", "", &held[0])
        || entries(rec_field(ctx, part, "inside")).iter().any(|(_, props)| strs(Some(props)).iter().any(|p| jsr::test(r"^(?:font-|line-height$|letter-spacing$)", "", p)))
    {
        return None;
    }
    if names_token(value, &held[0]) {
        None
    } else {
        Some(held[0].clone())
    }
}

/// The part of `C.checkTokenOn(theme, target, token, value, P)` (no
/// `--when`) a held text size reads: whether it refuses softly, and the
/// tokens the parts the target holds read in its place. None when the
/// target reads the token (no refusal).
pub fn check_token_on_held(ctx: &Ctx, target: &str, token: &str) -> Option<(bool, Vec<String>)> {
    let c = &ctx.c;
    if rec(ctx, target).is_none() {
        return Some((true, vec![]));
    }
    let g = crate::commands::experimental::theme_editor::compiler::Compiler::group_of_token(token);
    let all = c.all_reads(target);
    if all.contains_key(token) {
        if g == Some("text") || g == Some("background") {
            let conds: Vec<String> = own_of(ctx, target).map(|o| o.values().flat_map(|x| strs(x.get("tokens").and_then(|t| t.get(token)))).collect()).unwrap_or_default();
            let attrs_of = |c: &str| c.split(' ').next().unwrap_or("").to_string();
            let drawn: Vec<String> = uniq(
                c.pairs
                    .iter()
                    .filter(|p| if g == Some("text") { p.get("fg").and_then(|f| f.get("target")).and_then(|t| t.as_str()) == Some(target) } else { p.get("bg").and_then(|f| f.get("target")).and_then(|t| t.as_str()) == Some(target) })
                    .filter_map(|p| p.get(if g == Some("text") { "fg" } else { "bg" }).and_then(|s| s.get("tokens")).and_then(|t| t.get(0)).and_then(|t| t.as_str()).map(String::from))
                    .filter(|t| !t.is_empty()),
            );
            let inside = !strs(rec_field(ctx, target, "inside").and_then(|i| i.get(token))).is_empty();
            if !conds.is_empty() && conds.iter().all(|c| attrs_of(c).contains('=')) && !drawn.is_empty() && !drawn.contains(&token.to_string()) && !inside {
                return Some((true, vec![]));
            }
        }
        let fed = c.feeds(target, token);
        let wanted: Vec<&str> = match g {
            Some("text") => vec!["color", "fill"],
            Some("background") => vec!["background-color", "background", "background-image"],
            _ => vec![],
        };
        let clear = ["background-color", "background"].iter().any(|prop| {
            strs(own_of(ctx, target).and_then(|o| o.get(*prop)).and_then(|p| p.get("values"))).iter().any(|v| v == "transparent") && !at_of(ctx, target, prop).map_or(false, |m| m.values().any(|v| v.as_str() == Some("transparent")))
        });
        if g == Some("background") && clear && fed.iter().any(|f| f.part == target && wanted.contains(&f.prop.as_str())) {
            return Some((true, vec![]));
        }
        return None;
    }
    let kind_of = |t: &str| -> String {
        if t.contains("family") {
            "family".into()
        } else if t.contains("weight") {
            "weight".into()
        } else if jsr::test("leading|line-height", "", t) {
            "leading".into()
        } else if jsr::test("tracking|letter-spacing", "", t) {
            "tracking".into()
        } else {
            c.type_of(t).to_string()
        }
    };
    let reads: Vec<_> = match g {
        Some(g) => c.part_reads(target, Some(g)).into_iter().filter(|r| kind_of(&r.token) == kind_of(token)).collect(),
        None => vec![],
    };
    let kids: Vec<String> = match g {
        Some(g) => contains(ctx, target).into_iter().filter(|k| !c.part_reads(k, Some(g)).is_empty()).take(4).collect(),
        None => vec![],
    };
    let kid_tokens: Vec<String> = if !reads.is_empty() || g != Some("font") {
        vec![]
    } else {
        uniq(kids.iter().flat_map(|k| c.part_reads(k, g).into_iter().filter(|r| kind_of(&r.token) == kind_of(token)).map(|r| r.token).collect::<Vec<_>>())).into_iter().take(3).collect()
    };
    Some((false, kid_tokens))
}

/// `columnLineTokens(C, part, prop)`.
pub fn column_line_tokens(ctx: &Ctx, part: &str, prop: &str) -> Vec<String> {
    if rec(ctx, part).is_none() || own_has(ctx, part, prop) {
        return vec![];
    }
    let own = |y: &str| y.starts_with(&format!("{part}-"));
    let column: Vec<String> = contains(ctx, part)
        .into_iter()
        .filter(|c| {
            let Some(x) = rec(ctx, c) else { return false };
            let lines = strs(x.get("contains"));
            own(c) && !own_has(ctx, c, prop) && keys(x.get("inside")).is_empty() && !lines.is_empty() && lines.iter().all(|y| own(y) && own_has(ctx, y, prop) && contains(ctx, y).is_empty())
        })
        .collect();
    if column.len() != 1 {
        return vec![];
    }
    uniq(contains(ctx, &column[0]).iter().flat_map(|y| keys(own_of(ctx, y).and_then(|o| o.get(prop)).and_then(|p| p.get("tokens")))))
        .into_iter()
        .filter(|t| !jsr::test("disabled|placeholder|accent", "", t))
        .take(4)
        .collect()
}

fn draws_own_text(pairs: &[Value], part: &str) -> bool {
    pairs.iter().any(|x| x.get("text").and_then(|t| t.as_str()) == Some(part)) || !pairs.iter().any(|x| strs(x.get("within")).iter().any(|w| w == part))
}

/// `colorTokensReached(C, part, project, pairs)`, with the census's pairs.
pub fn color_tokens_reached(ctx: &Ctx, part: &str) -> Vec<String> {
    let inner = inner_text_tokens(ctx, part, false, &|_| true);
    if !inner.is_empty() {
        return inner;
    }
    if !own_has(ctx, part, "color") {
        return inner_text_tokens(ctx, part, true, &|_| true);
    }
    let own = component_of(ctx, part);
    let listed_row = ctx.c.map.values().any(|r| strs(r.get("listed")).iter().any(|x| x == part));
    let pairs: Vec<Value> = ctx.parts.get("pairs").and_then(|p| p.as_array()).cloned().unwrap_or_default();
    let has_pairs = ctx.parts.get("pairs").map_or(false, |p| p.is_array());
    if own.is_none() || !listed_row || !has_pairs || draws_own_text(&pairs, part) {
        return inner;
    }
    let own = own.unwrap();
    let own_parts: Vec<String> = contains(ctx, part).into_iter().filter(|q| component_of(ctx, q).as_deref() == Some(own.as_str())).collect();
    let drawn_with = |q: &str| own_parts.iter().any(|k| strs(rec_field(ctx, k, "drawnAs")).iter().any(|x| x == q)) || strs(rec_field(ctx, q, "drawnAs")).iter().any(|x| component_of(ctx, x).as_deref() == Some(own.as_str()));
    inner_text_tokens(ctx, part, true, &|q| component_of(ctx, q).as_deref() == Some(own.as_str()) || drawn_with(q))
}

/// `fieldEdgeTokens(ctx)`: token, fill.
pub fn field_edge_tokens(ctx: &Ctx) -> Vec<(String, String)> {
    let rest = |w: &[String]| w.iter().any(|w| w.is_empty() || !jsr::test(r"[:\[]|=", "", w) || w == "variant=input");
    let mut out: IndexMap<String, String> = IndexMap::new();
    for p in group(ctx, "inputs").unwrap_or_default() {
        let edges: Vec<_> = ctx.c.part_reads(&p, Some("border")).into_iter().filter(|r| r.token.starts_with("--color-") && r.props.iter().any(|x| x.contains("color")) && rest(&r.when)).collect();
        let fill = ctx.c.part_reads(&p, Some("background")).into_iter().find(|r| r.token.starts_with("--color-") && rest(&r.when)).map(|r| r.token);
        for e in edges {
            if !out.contains_key(&e.token) {
                out.insert(e.token, fill.clone().unwrap_or_else(|| "--color-background-surface".into()));
            }
        }
    }
    out.into_iter().collect()
}

/// `baseComponent(base, ctx, target, prop, s)`.
pub fn base_component(base: &Value, ctx: &Ctx, target: &str, prop: &str, when: Option<&str>, state: Option<&str>) -> Option<String> {
    let t = base.get("components").and_then(|c| c.get(target))?;
    if t.is_null() {
        return None;
    }
    let mut b = t.get(when.unwrap_or("base")).cloned();
    if let Some(state) = state.filter(|s| !s.is_empty()) {
        let states = target_states(ctx, target);
        let slot = slot_of(ctx, target, Some(state), when);
        b = match &slot.pseudo {
            Some(pseudo) => {
                let k = t.get(&slot.key);
                let plain = state_slot(&states, Some(state), when, &Control::default(), &Obj::new(), &[]);
                k.and_then(|k| k.get(pseudo)).filter(|v| !v.is_null()).or_else(|| k.and_then(|k| k.get(plain.pseudo.as_deref().unwrap_or(""))).filter(|v| !v.is_null())).or_else(|| k.and_then(|k| k.get(&format!(":{state}")))).cloned()
            }
            None => t.get(&slot.key).cloned(),
        };
    }
    b.and_then(|b| b.get(prop).and_then(|v| v.as_str()).map(String::from))
}

/// `colorOnWholeFill(ctx, data, x, target)`.
pub fn color_on_whole_fill(ctx: &Ctx, data: &ThemeData, x: &Obj, target: &str) -> bool {
    let own = match data.mode.as_str() {
        "light-only" => "light",
        "dark-only" => "dark",
        _ => return false,
    };
    if target.is_empty() || sf(x, "source") != Some("property") {
        return false;
    }
    if kebab(&js_str(x.get("thing"))) != "color" || tf(x, "mode").map_or(false, |m| m != own) {
        return false;
    }
    let nn = |o: &Obj, k: &str| match o.get(k) {
        None | Some(Value::Null) => None,
        v => v.cloned(),
    };
    data.settings.iter().enumerate().any(|(i, y)| {
        let y = &y.fields;
        sf(y, "source") == Some("property")
            && jsr::test(r"^background(-image)?$", "", &kebab(&js_str(y.get("thing"))))
            && !truthy(y, "mode")
            && parse_color(jsr::trim(&js_str(y.get("value")))).is_none()
            && nn(y, "when") == nn(x, "when")
            && nn(y, "state") == nn(x, "state")
            && parts_of(ctx, y, Some(i)).iter().any(|p| p == target)
    })
}

const BADGE_STATUS: [(&str, &str); 4] = [("info", "info"), ("success", "success"), ("warning", "warning"), ("error", "error")];
const BADGE_HUES: [&str; 9] = ["blue", "cyan", "green", "orange", "pink", "purple", "red", "teal", "yellow"];
pub const BADGE_IN_SECONDARY_BUTTON: &str = r#":is(.astryx-button[data-variant="secondary"] *)"#;
pub const BADGE_IN_BUTTON: [(&str, [(&str, &str); 2]); 2] = [
    (r#":is(.astryx-button[data-variant="primary"] *)"#, [("backgroundColor", "var(--color-on-accent)"), ("color", "var(--color-accent)")]),
    (r#":is(.astryx-button[data-variant="destructive"] *)"#, [("backgroundColor", "var(--color-on-error)"), ("color", "var(--color-error)")]),
];

#[derive(Clone, Debug)]
struct BadgePair {
    fill: Option<String>,
    text: String,
    line: bool,
    kept: bool,
}

fn bp(fill: Option<String>, text: String, line: bool, kept: bool) -> BadgePair {
    BadgePair { fill, text, line, kept }
}

fn badge_pairs(style: &str, variant: &str) -> Vec<BadgePair> {
    if let Some((_, role)) = BADGE_STATUS.iter().find(|(v, _)| *v == variant) {
        if style == "solid" {
            return vec![bp(Some(format!("--color-{role}")), format!("--color-on-{role}"), false, false)];
        }
        if style == "soft" {
            return vec![bp(Some(format!("--color-{role}-muted")), format!("--color-on-{role}-muted"), false, false)];
        }
        return vec![bp(None, format!("--color-text-{role}"), true, false), bp(None, format!("--color-icon-{role}"), true, false), bp(None, "--color-text-primary".into(), false, true)];
    }
    let h = variant;
    if style == "solid" {
        return vec![
            bp(Some(format!("--color-text-{h}")), "--color-background-body".into(), false, false),
            bp(Some(format!("--color-text-{h}")), "--color-text-primary".into(), false, false),
            bp(Some(format!("--color-icon-{h}")), "--color-background-body".into(), false, false),
            bp(Some(format!("--color-icon-{h}")), "--color-text-primary".into(), false, false),
            bp(Some(format!("--color-border-{h}")), "--color-text-primary".into(), false, false),
            bp(Some(format!("--color-background-{h}")), format!("--color-text-{h}"), false, true),
        ];
    }
    if style == "outline" {
        return vec![bp(None, format!("--color-text-{h}"), true, false), bp(None, format!("--color-icon-{h}"), true, false), bp(None, "--color-text-primary".into(), false, true)];
    }
    vec![]
}

fn badge_choices(style: &str, colors: Option<&Value>) -> IndexMap<String, BadgePair> {
    let value_of = |m: &str, token: &str| -> String {
        let mut x = format!("var({token})");
        for _ in 0..6 {
            let Some(r) = jsr::exec(r"^var\(\s*(--[\w-]+)\s*(?:,\s*(.*))?\)$", "s", jsr::trim(&x)) else { break };
            x = match colors.and_then(|c| c.get(m)).and_then(|c| c.get(r[1].as_deref().unwrap())).filter(|v| !v.is_null()) {
                Some(v) => js_str(Some(v)),
                None => r[2].clone().unwrap_or_default(),
            };
        }
        x
    };
    let reads = |pair: &BadgePair| -> bool {
        if colors.is_none() {
            return true;
        }
        ["light", "dark"].iter().all(|m| {
            let Some(page) = parse_color(&value_of(m, "--color-background-body")) else { return true };
            let surface = parse_color(&value_of(m, "--color-background-surface"));
            let fill_value = pair.fill.as_ref().map(|f| value_of(m, f)).unwrap_or_default();
            let fill = if fill_value.is_empty() { None } else { parse_color(&fill_value) };
            let a = if fill.is_some() { alpha_of(&fill_value) } else { 0.0 };
            let mut grounds = vec![page];
            if a < 1.0 {
                if let Some(s) = surface {
                    grounds.push(s);
                }
            }
            let grounds: Vec<_> = grounds.into_iter().map(|u| if fill.is_some() && a > 0.0 { composite_over(fill.as_ref().unwrap(), a, &u) } else { u }).collect();
            let text_value = value_of(m, &pair.text);
            let Some(text) = parse_color(&text_value) else { return true };
            grounds.iter().all(|g| ratio(&composite_over(&text, alpha_of(&text_value), g), g) >= 4.5)
        })
    };
    let mut out = IndexMap::new();
    for variant in BADGE_STATUS.iter().map(|(v, _)| *v).chain(BADGE_HUES.iter().copied()) {
        let pairs = badge_pairs(style, variant);
        let pair = pairs.iter().find(|p| reads(p)).or(pairs.first()).cloned();
        if let Some(p) = pair {
            out.insert(variant.to_string(), p);
        }
    }
    out
}

/// `badgeLooks(style, colors)`: each variant's look.
pub fn badge_looks(style: &str, colors: Option<&Value>) -> IndexMap<String, IndexMap<String, String>> {
    let mut out = IndexMap::new();
    for (variant, pair) in badge_choices(style, colors) {
        let mut look = IndexMap::new();
        look.insert("backgroundColor".to_string(), pair.fill.as_ref().map(|f| format!("var({f})")).unwrap_or_else(|| "transparent".into()));
        look.insert("color".to_string(), format!("var({})", pair.text));
        if style == "outline" {
            look.insert("borderStyle".into(), "solid".into());
            look.insert("borderWidth".into(), "1px".into());
            let role = BADGE_STATUS.iter().find(|(v, _)| *v == variant).map(|(_, r)| r.to_string()).unwrap_or_else(|| variant.clone());
            look.insert("borderColor".into(), if pair.line { "currentColor".into() } else { format!("var(--color-border-{role})") });
        }
        out.insert(variant, look);
    }
    out
}

/// `badgeKept(style, colors)`.
pub fn badge_kept(style: &str, colors: Option<&Value>) -> Vec<String> {
    badge_choices(style, colors).into_iter().filter(|(_, p)| p.kept).map(|(v, _)| v).collect()
}

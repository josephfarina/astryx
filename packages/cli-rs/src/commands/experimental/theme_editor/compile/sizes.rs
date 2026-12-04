//! Sizes and corners (`_settings.mjs`): a size in px (`sizePx`), the
//! spacing steps and control heights the spacing dial scales, the text
//! sizes, the corners dial's radii (`radiusAt`, `chatRadiusValue`), and the
//! parts it reads (pills, radios, the radius a part reads).

use super::js::*;
use super::parts::{at_of, own_of, rec_field};
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::css_color::split_top;
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::names::kebab;
use crate::json::{Map, Value};
use indexmap::IndexMap;

/// `PX_PER`.
fn px_per(u: &str) -> Option<f64> {
    Some(match u {
        "px" => 1.0,
        "rem" => 16.0,
        "em" => 16.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "q" => 96.0 / 101.6,
        _ => return None,
    })
}

/// `sizePx(v, vars)`.
pub fn size_px(v: &str, vars: &Map<String, Value>) -> Option<f64> {
    let mut t = jsr::trim(v).to_string();
    if let Some(m) = jsr::exec(r"^(var|clamp|min|max)\((.*)\)$", "is", &t) {
        let f = m[1].clone().unwrap().to_lowercase();
        let args: Vec<String> = split_top(m[2].as_deref().unwrap(), ',').iter().map(|x| jsr::trim(x).to_string()).collect();
        if f == "var" {
            if let Some(own) = vars.get(&args[0]).filter(|x| !x.is_null()) {
                return size_px(&js_str(Some(own)), vars);
            }
            return if args.len() > 1 { size_px(&args[1..].join(","), vars) } else { None };
        }
        let n: Vec<Option<f64>> = args.iter().map(|x| size_px(x, vars)).collect();
        if f == "clamp" {
            let lo = n.first().copied().flatten();
            let mid = n.get(1).copied().flatten();
            let hi = n.get(2).copied().flatten();
            let (Some(lo), Some(hi)) = (lo, hi) else { return None };
            return Some(match mid {
                None => hi,
                Some(mid) => min(hi, max(lo, mid)),
            });
        }
        let known: Vec<f64> = n.into_iter().flatten().collect();
        if known.is_empty() {
            return None;
        }
        return Some(if f == "min" { known.iter().copied().fold(f64::INFINITY, min) } else { known.iter().copied().fold(f64::NEG_INFINITY, max) });
    }
    let calc = jsr::exec(r"^calc\((.*)\)$", "is", &t);
    if let Some(c) = &calc {
        t = jsr::trim(c[1].as_deref().unwrap()).to_string();
    }
    let terms: Vec<String> = jsr::match_all(r"[+-]?\s*[\d.]+(?:px|rem|em|pt|pc|in|cm|mm|q)\b|\S+", "gi", &t).into_iter().map(|m| m[0].clone().unwrap()).collect();
    let mut sum = 0.0;
    let mut sign = 1.0;
    for raw in &terms {
        let x = jsr::replace(r"\s+", "g", raw, "");
        if x == "+" || x == "-" {
            if calc.is_none() {
                return None;
            }
            sign = if x == "-" { -1.0 } else { 1.0 };
            continue;
        }
        let m = jsr::exec(r"^([+-]?)([\d.]+)(px|rem|em|pt|pc|in|cm|mm|q)$", "i", &x);
        let Some(m) = m else { return None };
        if calc.is_none() && terms.len() > 1 {
            return None;
        }
        let n = parse_float(m[2].as_deref().unwrap()) * px_per(&m[3].as_deref().unwrap().to_lowercase()).unwrap_or(1.0);
        if !n.is_finite() {
            return None;
        }
        sum += if m[1].as_deref() == Some("-") { -1.0 } else { 1.0 } * sign * n;
        sign = 1.0;
    }
    if terms.is_empty() {
        None
    } else {
        Some(sum)
    }
}

/// `spacingSteps(steps, f, kept, noRoom)`.
pub fn spacing_steps(steps: &[(String, f64)], f: f64, kept: &IndexMap<String, f64>, no_room: &mut Vec<String>) -> Vec<(String, f64)> {
    let mut px: Vec<(String, f64)> = steps.to_vec();
    px.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut n: Vec<f64> = px.iter().map(|(k, v)| kept.get(k).copied().unwrap_or(v * f)).collect();
    let is_kept = |i: usize| kept.contains_key(&px[i].0);
    for k in 0..px.len() {
        if !is_kept(k) {
            continue;
        }
        let base = px[k].1;
        let mut j0 = k;
        while j0 > 0 && !is_kept(j0 - 1) && n[j0 - 1] >= n[k] && px[j0 - 1].1 < base {
            j0 -= 1;
        }
        if j0 < k {
            let lo = if j0 > 0 { n[j0 - 1] } else { 0.0 };
            if lo >= n[k] {
                for j in j0..k {
                    n[j] = lo;
                    no_room.push(px[j].0.clone());
                }
            } else {
                for j in j0..k {
                    n[j] = lo + ((n[k] - lo) * (j - j0 + 1) as f64) / (k - j0 + 1) as f64;
                }
            }
        }
        let mut j1 = k;
        while j1 < n.len() - 1 && !is_kept(j1 + 1) && n[j1 + 1] <= n[k] && px[j1 + 1].1 > base {
            j1 += 1;
        }
        if j1 > k {
            let hi = if j1 < n.len() - 1 { Some(n[j1 + 1]) } else { None };
            for j in k + 1..=j1 {
                n[j] = match hi {
                    None => n[k] + (px[j].1 - base) * f,
                    Some(hi) => n[k] + ((hi - n[k]) * (j - k) as f64) / (j1 - k + 1) as f64,
                };
            }
        }
    }
    px.into_iter().enumerate().map(|(i, (k, _))| (k, n[i])).collect()
}

/// `controlSizes(sizes, f, kept, noRoom)`.
pub fn control_sizes(sizes: &[(String, String)], f: f64, kept: &IndexMap<String, f64>, no_room: &mut Vec<String>) -> Vec<(String, String)> {
    let mut px: Vec<(String, f64)> = sizes.iter().filter(|(_, v)| jsr::test(r"^[\d.]+px$", "", jsr::trim(v))).map(|(k, v)| (k.clone(), parse_float(v))).collect();
    px.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut n: Vec<f64> = px.iter().map(|(k, v)| kept.get(k).copied().unwrap_or_else(|| max(min(24.0, *v), round(v * f)))).collect();
    let step = |i: usize| max(1.0, round((px[i].1 - px[i - 1].1) * f));
    for i in 1..n.len() {
        if !kept.contains_key(&px[i].0) && n[i] <= n[i - 1] {
            n[i] = n[i - 1] + step(i);
        }
    }
    if n.len() >= 2 {
        for i in (0..=n.len() - 2).rev() {
            if !kept.contains_key(&px[i].0) && n[i] >= n[i + 1] {
                n[i] = n[i + 1] - step(i + 1);
            }
        }
    }
    if n.len() >= 3 {
        for i in 1..n.len() - 1 {
            if !kept.contains_key(&px[i].0) && (n[i] <= n[i - 1] || n[i] >= n[i + 1]) {
                let mid = round(((n[i - 1] + n[i + 1]) / 2.0) * 2.0) / 2.0;
                if mid > n[i - 1] && mid < n[i + 1] {
                    n[i] = mid;
                } else {
                    n[i] = n[i - 1];
                    no_room.push(px[i].0.clone());
                }
            }
        }
    }
    px.into_iter().enumerate().filter(|(_, (k, _))| !kept.contains_key(k)).map(|(i, (k, _))| (k, format!("{}px", num(n[i])))).collect()
}

/// `lengthPx(v)`.
pub fn length_px(v: &str) -> Option<f64> {
    let m = jsr::exec(r"^\s*([+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?)\s*(px|rem|em)?\s*$", "i", v)?;
    let n = number(m[1].as_deref().unwrap());
    Some(if m[2].as_deref().unwrap_or("px").to_lowercase() == "px" { n } else { n * 16.0 })
}

/// `cornersPlain(v)`.
pub fn corners_plain(v: &str) -> Option<String> {
    let lower = jsr::trim(v).to_lowercase();
    if corners().iter().any(|(n, _)| *n == lower) {
        return Some(lower);
    }
    let px = if jsr::test(r"\d(px|rem)$", "", &lower) { length_px(&lower) } else { None };
    let px = px?;
    if px < 0.0 {
        return None;
    }
    Some(if px >= 1000.0 { "pill".into() } else { format!("{}px", num(round(px * 10000.0) / 10000.0)) })
}

/// `cornerPx(v)`.
pub fn corner_px(v: &str) -> f64 {
    corners().iter().find(|(n, _)| n == v).map(|x| x.1).unwrap_or_else(|| parse_float(v))
}

/// `baseTextPx(base)`.
pub fn base_text_px(base: &Value) -> f64 {
    let v = base.get("light").and_then(|l| l.get("--font-size-base")).map(|v| js_str(Some(v))).unwrap_or_default();
    if jsr::test(r"^[\d.]+rem$", "", &v) {
        round(parse_float(&v) * 16.0)
    } else {
        14.0
    }
}

/// `textPx(v)`.
pub fn text_px(v: &str) -> f64 {
    text_size().iter().find(|(n, _)| n == v).map(|x| x.1).unwrap_or_else(|| number(v))
}

fn light(base: &Value, k: &str) -> String {
    match base.get("light").and_then(|l| l.get(k)) {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    }
}

/// `radiusAt(base, value, token)`.
pub fn radius_at(base: &Value, value: &str, token: &str) -> f64 {
    let px = if corner_px(value) >= 1000.0 { 9999.0 } else { corner_px(value) };
    let pill = px >= 9999.0;
    let el = length_px(&light(base, "--radius-element"));
    let ratio = |t: &str, fallback: f64| -> f64 {
        let v = length_px(&light(base, t));
        match (el, v) {
            (Some(e), Some(v)) if e != 0.0 && !e.is_nan() => v / e,
            _ => fallback,
        }
    };
    let round_px = corners().iter().find(|(n, _)| n == "round").map(|x| x.1).unwrap_or(16.0);
    if token == "--radius-inner" {
        let inner = |x: f64| round(x * min(1.0, ratio(token, 0.6)));
        return min(inner(round_px), inner(if pill { round_px } else { px }));
    }
    if token == "--radius-container" {
        let at_pill = max(24.0, 1.5 * round_px * ratio(token, 1.25));
        return round(if pill { at_pill } else { min(at_pill, px * ratio(token, 1.25)) });
    }
    if token == "--radius-page" {
        let at_pill = max(32.0, 1.5 * round_px * ratio(token, 2.5));
        return round(if pill { at_pill } else { min(at_pill, px * ratio(token, 2.5)) });
    }
    if token == "--radius-chat" {
        let container = radius_at(base, value, "--radius-container");
        return match chat_ratio(base) {
            None => container,
            Some((chat, cont, cap)) => min(round((container * chat) / cont), cap),
        };
    }
    if pill {
        9999.0
    } else {
        px
    }
}

/// `chatRatio(base)`: chat, container, cap.
pub fn chat_ratio(base: &Value) -> Option<(f64, f64, f64)> {
    let chat = length_px(&light(base, "--radius-chat"))?;
    let container = length_px(&light(base, "--radius-container"))?;
    if container <= 0.0 || container.is_nan() {
        return None;
    }
    if chat == container {
        None
    } else {
        Some((chat, container, round(chat * 1.5)))
    }
}

/// `chatRadiusValue(base)` (no bound).
pub fn chat_radius_value(base: &Value) -> String {
    match chat_ratio(base) {
        None => "var(--radius-container)".into(),
        Some((chat, container, cap)) => format!("min(calc(var(--radius-container) * {} / {}), {}px)", num(chat), num(container), num(cap)),
    }
}

/// `baseRadii(base)`.
pub fn base_radii(base: &Value) -> Vec<(String, Option<String>, String)> {
    let mut out = vec![];
    for (t, rules) in entries(base.get("components")) {
        for (key, rule) in entries(Some(&rules)) {
            if key != "base" && !jsr::test(r"^[\w-]+:[\w-]+$", "", &key) {
                continue;
            }
            if let Some(r) = rule.get("borderRadius").and_then(|v| v.as_str()) {
                out.push((t.clone(), if key == "base" { None } else { Some(key.clone()) }, jsr::trim(r).to_string()));
            }
        }
    }
    out
}

/// `DIAL_RADII`.
pub const DIAL_RADII: [&str; 4] = ["--radius-element", "--radius-inner", "--radius-container", "--radius-page"];

/// `radioMark(C, part)`.
pub fn radio_mark(ctx: &Ctx, part: &str) -> bool {
    let fixed = |k: &str| -> Option<String> { at_of(ctx, part, k).and_then(|m| m.iter().find(|(sel, v)| !sel.contains(':') && jsr::test(r"^\s*\d*\.?\d+px\s*$", "", &js_str(Some(v)))).map(|(_, v)| js_str(Some(v)))) };
    let w = fixed("width");
    !strs(rec_field(ctx, part, "attrs").and_then(|a| a.get("checked"))).is_empty() && w.is_some() && jsr::trim(w.as_deref().unwrap()) == jsr::trim(&fixed("height").unwrap_or_default())
}

/// `radioCircle(C, part)`.
pub fn radio_circle(ctx: &Ctx, part: &str) -> bool {
    let radii = |t: &str| -> Vec<String> {
        entries(rec_field(ctx, t, "at")).into_iter().filter(|(p, _)| jsr::test("radius$", "", p)).flat_map(|(_, rules)| rules.as_object().map(|m| m.values().map(|v| js_str(Some(v))).collect::<Vec<_>>()).unwrap_or_default()).collect()
    };
    fn within(ctx: &Ctx, t: &str, seen: &mut Vec<String>, out: &mut Vec<String>) {
        if seen.iter().any(|x| x == t) {
            return;
        }
        seen.push(t.to_string());
        out.push(t.to_string());
        for k in super::parts::contains(ctx, t) {
            within(ctx, &k, seen, out);
        }
    }
    let own = radii(part);
    if !(radio_mark(ctx, part) && !own.is_empty() && own.iter().all(|v| jsr::trim(v) == "50%")) {
        return false;
    }
    let mut all = vec![];
    within(ctx, part, &mut vec![], &mut all);
    all.iter().all(|k| radii(k).iter().all(|v| !v.contains("var(")))
}

/// `pillShapes(C)`: pills, circles.
pub fn pill_shapes(ctx: &Ctx) -> (Vec<String>, Vec<String>) {
    let mut pills = vec![];
    let mut circles = vec![];
    for (part, r) in ctx.c.map.iter() {
        let radius = r.get("at").and_then(|a| a.get("border-radius")).and_then(|v| v.as_object()).cloned().unwrap_or_default();
        let full: Vec<&String> = radius.keys().filter(|c| !c.contains(':') && js_str(radius.get(*c)).contains("--radius-full")).collect();
        if full.is_empty() {
            continue;
        }
        let size = |prop: &str, cond: &str| -> Option<String> { r.get("at").and_then(|a| a.get(prop)).and_then(|p| p.get(cond)).filter(|v| !v.is_null()).map(|v| jsr::trim(&js_str(Some(v))).to_string()) };
        let circle = radio_mark(ctx, part)
            || full.iter().any(|cond| {
                if jsr::test(r"(?:^|,)shape=circle(?:,|$)", "", cond.split(' ').next().unwrap_or("")) {
                    return true;
                }
                let w = size("width", cond).or_else(|| size("min-width", cond));
                let h = size("height", cond).or_else(|| size("min-height", cond));
                w.is_some() && w == h && !jsr::test("%$|fit-content|auto", "", w.as_deref().unwrap())
            });
        if circle {
            circles.push(part.clone());
        } else {
            pills.push(part.clone());
        }
    }
    (pills, circles)
}

/// `positionalCornerToken(ctx, part)`.
pub fn positional_corner_token(ctx: &Ctx, part: &str) -> Option<String> {
    let own = own_of(ctx, part).cloned().unwrap_or_default();
    for prop in ["border-start-start-radius", "border-start-end-radius", "border-end-start-radius", "border-end-end-radius"] {
        let Some(e) = own.get(prop) else { continue };
        let token = keys(e.get("tokens")).into_iter().find(|t| t.starts_with("--radius-"));
        if let Some(t) = token {
            if strs(e.get("values")).iter().any(|v| v == "0") {
                return Some(t);
            }
        }
    }
    let inner = strs(rec_field(ctx, part, "innerCorners"));
    if inner.len() == 1 && !own.keys().any(|k| jsr::test(r"^border-.*radius$", "", k)) {
        return Some(inner[0].clone());
    }
    None
}

/// `partDefault(ctx, target, prop, when, state)`.
pub fn part_default(ctx: &Ctx, target: &str, prop: &str, when: Option<&str>, state: Option<&str>) -> Option<String> {
    let k = kebab(prop);
    let g = ctx.c.group_of_prop(if k == "background" { "background-color" } else { &k }).map(String::from);
    let want = |props: &[String]| props.iter().any(|p| *p == k || (k == "background" && p == "background-color"));
    let reads: Vec<_> = match &g {
        Some(g) => ctx.c.part_reads(target, Some(g)).into_iter().filter(|x| want(&x.props)).collect(),
        None => vec![],
    };
    let wv = when.filter(|w| !w.is_empty()).map(|w| w.replacen(':', "=", 1));
    if let Some(state) = state.filter(|s| !s.is_empty()) {
        if let Some(sr) = reads.iter().find(|x| x.when.iter().any(|w| w.contains(&format!(":{state}")) && wv.as_ref().map_or(true, |v| w.contains(v.as_str())))) {
            return Some(format!("var({})", sr.token));
        }
    }
    let r = wv
        .as_ref()
        .and_then(|v| reads.iter().find(|x| x.when.iter().any(|w| w == v)))
        .or_else(|| reads.iter().find(|x| x.when.iter().any(|w| w.is_empty())))
        .or_else(|| reads.iter().find(|x| x.when.iter().any(|w| jsr::test(r"=default\b", "", w) && !w.contains(':'))))
        .or_else(|| reads.iter().find(|x| x.when.iter().all(|w| !jsr::test(":|selected", "", w))));
    r.map(|r| format!("var({})", r.token))
}

/// `radiusTokenOf(ctx, part, when)`.
pub fn radius_token_of(ctx: &Ctx, part: &str, when: Option<&str>) -> String {
    if let Some(t) = jsr::group(r"var\((--radius-[\w-]+)\)", "", &part_default(ctx, part, "borderRadius", when, None).unwrap_or_default(), 1) {
        return t;
    }
    if let Some(r) = ctx.c.part_reads(part, Some("corners")).into_iter().find(|x| x.props.iter().any(|p| p == "border-radius") && x.token.starts_with("--radius-")) {
        return r.token;
    }
    if matches!(family_of(part).as_deref(), Some("containers") | Some("menus")) {
        "--radius-container".into()
    } else {
        "--radius-element".into()
    }
}

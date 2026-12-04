//! The checks of a value by its kind (`_check.mjs`, `_color.mjs`): the
//! validators a token's and a part property's value go through
//! (`isFixedColor`, `isSize`, `isNumber`, `isTime`, `isEasing`,
//! `isFamilyList`, `isShadow`), the math and variables inside a value
//! (`calcUnitProblem`, `innerVarFallbacks`, `unknownVarRef`,
//! `fallbackVarTypo`) and `exampleOf`.

use super::css::{match_type, match_value, numbers_in};
use super::css_color::{css_number, is_color_value, mix_side, parse_color, split_top, CSS_WIDE, SYSTEM};
use super::jsr;
use super::names::nearest;
use crate::commands::experimental::theme::normal::typo_near;
use crate::json::{Map, Value};

/// `CUSTOM_PROPERTY`: a custom property's name, as CSS reads one.
pub const CUSTOM_PROPERTY: &str = r"--(?:[\w-]|[^\x00-\x7F])+";

/// `LONE_VAR`.
pub const LONE_VAR: &str = r"^var\(\s*--[a-z0-9-]+\s*\)$";

/// `MATH_FUNCTION`: a CSS math function's opening.
pub fn math_function(v: &str) -> bool {
    jsr::test(&format!(r"\b({})\(", super::css::MATH.join("|")), "i", v)
}

/// `isSize(v, name)`.
pub fn is_size(v: &str, name: &str) -> bool {
    let s = jsr::trim(v);
    if s == "0" {
        return true;
    }
    if let Some((value, unit)) = css_number(s) {
        if !unit.is_empty() && match_type("length-percentage", s).is_some() {
            return value >= 0.0 || jsr::test("offset|tracking|letter-spacing|indent", "", name);
        }
    }
    if jsr::test(LONE_VAR, "i", s) || jsr::test(r"^env\([a-z-]+(,.*)?\)$", "i", s) {
        return true;
    }
    math_function(s) && match_type("length-percentage", s).is_some()
}

/// `isNumber(v, name)`.
pub fn is_number(v: &str, name: &str) -> bool {
    let s = jsr::trim(v);
    if jsr::test(LONE_VAR, "i", s) {
        return true;
    }
    let n = css_number(s);
    if jsr::test("weight", "", name) {
        return super::css::keywords_of("font-weight").contains(&s.to_lowercase())
            || n.as_ref().map(|(v, u)| u.is_empty() && *v >= 1.0 && *v <= 1000.0).unwrap_or(false)
            || (math_function(s) && match_type("number", s).is_some());
    }
    if jsr::test("leading|line-height", "", name) {
        return s == "normal"
            || n.as_ref().map(|(v, u)| ["", "px", "rem", "em", "%"].contains(&u.as_str()) && *v >= 0.0).unwrap_or(false)
            || (math_function(s) && match_type("length-percentage", s).is_some())
            || (math_function(s) && match_type("number", s).is_some());
    }
    n.map(|(_, u)| u.is_empty()).unwrap_or(false)
}

/// `isFixedColor(value)`: a color that works on its own and inside
/// light-dark().
pub fn is_fixed_color(value: &str) -> bool {
    let v = jsr::trim(value).to_lowercase();
    if CSS_WIDE.contains(&v.as_str()) {
        return false;
    }
    if v.starts_with("var(") {
        return true;
    }
    if SYSTEM.contains(&v.as_str()) {
        return true;
    }
    let inner = |f: &str| -> Vec<String> {
        let body: String = v.chars().skip(f.chars().count() + 1).collect();
        let body: String = body.chars().take(body.chars().count().saturating_sub(1)).collect();
        split_top(&body, ',').into_iter().map(|x| jsr::trim(&x).to_string()).collect()
    };
    if jsr::test(r"^light-dark\(.*\)$", "", &v) {
        let args = inner("light-dark");
        return args.len() == 2 && args.iter().all(|a| is_fixed_color(a));
    }
    if jsr::test(r"^color-mix\(.*\)$", "", &v) {
        let all = inner("color-mix");
        let Some((space, colors)) = all.split_first() else { return false };
        let pcts: Vec<Option<f64>> = colors.iter().map(|c| mix_side(c).1).collect();
        let zero_mix = pcts.iter().any(|p| p.map(|p| !(0.0..=100.0).contains(&p)).unwrap_or(false)) || (pcts.iter().all(|p| p.is_some()) && pcts.iter().all(|p| *p == Some(0.0)));
        return jsr::test(r"^in\s+[a-z-]+", "", space) && colors.len() == 2 && !zero_mix && colors.iter().all(|c| is_fixed_color(&mix_side(c).0));
    }
    if !is_color_value(&v) {
        return false;
    }
    if jsr::test(r"\bfrom\b", "", &v) {
        return true;
    }
    if math_function(&v) || jsr::test(r"\b(var|env)\(", "", &v) {
        return match_type("color", &v).is_some();
    }
    if jsr::test(r"^(rgb|rgba|hsl|hsla|hwb|lab|lch|oklab|oklch)\(", "", &v) {
        return parse_color(&v).is_some();
    }
    if v.starts_with("color(") {
        return jsr::test(r"^color\((srgb|srgb-linear|display-p3|a98-rgb|prophoto-rgb|rec2020|xyz|xyz-d50|xyz-d65)\s", "", &v);
    }
    true
}

/// `isTime(value)`: a time up to a minute, never negative.
pub fn is_time(value: &str) -> bool {
    let Some(ast) = match_type("time", jsr::trim(value)) else { return false };
    numbers_in(&ast).iter().all(|n| !["s", "ms"].contains(&n.unit.as_str()) || (n.value >= 0.0 && n.value * if n.unit == "s" { 1000.0 } else { 1.0 } <= 60_000.0))
}

/// `isEasing(value)`.
pub fn is_easing(value: &str) -> bool {
    let Some(ast) = match_type("easing-function", jsr::trim(value)) else { return false };
    match numbers_in(&ast).into_iter().find(|n| n.func.as_deref() == Some("steps")) {
        None => true,
        Some(c) => c.value >= if jsr::test("jump-none", "i", value) { 2.0 } else { 1.0 },
    }
}

/// `isFamilyList(value)`.
pub fn is_family_list(value: &str) -> bool {
    match_value("font-family", jsr::trim(value)).is_some()
}

/// `isShadow(value)`: a shadow list whose blurs are never negative.
pub fn is_shadow(value: &str) -> bool {
    if match_value("box-shadow", jsr::trim(value)).is_none() {
        return false;
    }
    split_top(jsr::trim(value), ',').iter().all(|layer| {
        let lengths: Vec<String> = split_top(jsr::trim(layer), ' ').into_iter().filter(|w| jsr::test(r"^[+-]?\d*\.?\d+[a-z]*$", "i", w)).collect();
        !lengths.get(2).map(|l| l.starts_with('-')).unwrap_or(false)
    })
}

/// `exampleOf(type, name)`.
pub fn example_of(ty: &str, name: &str) -> String {
    match ty {
        "color" => "#1f2937".into(),
        "size" => "6px".into(),
        "number" => (if jsr::test("weight", "", name) { "600" } else { "1.4" }).into(),
        "time" => "150ms".into(),
        "easing" => "cubic-bezier(0.2, 0, 0, 1)".into(),
        "font" => "Inter, sans-serif".into(),
        "shadow" => "0 2px 4px rgb(0 0 0 / 0.2)".into(),
        _ => (if jsr::test("style", "", name) { "solid" } else { "0" }).into(),
    }
}

/// `matchingParen(text, open)`: the (byte) index of the parenthesis
/// closing the one at `open`. (Parentheses are ASCII, so bytes index them
/// as the JS indexes them.)
fn matching_paren(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, c) in text.bytes().enumerate().skip(open) {
        if c == b'(' {
            depth += 1;
        } else if c == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// `enclosingFunctions(text, at)`: the functions open at `at`, innermost
/// first.
fn enclosing_functions(text: &str, at: usize) -> Vec<String> {
    let mut open: Vec<String> = vec![];
    for (i, c) in text.bytes().enumerate().take(at) {
        if c == b'(' {
            open.push(jsr::exec(r"([a-z-]*)$", "i", &text[..i]).and_then(|m| m[1].clone()).unwrap_or_default());
        } else if c == b')' {
            open.pop();
        }
    }
    open.reverse();
    open
}

/// `innerVarFallbacks(value)`: the fallbacks of the var() calls inside a
/// value that is not one var() alone, with the functions around each.
pub fn inner_var_fallbacks(value: &str) -> Vec<(String, Vec<String>)> {
    let text = jsr::trim(value);
    if jsr::test(r"^var\(", "i", text) && matching_paren(text, 3) == Some(text.len() - 1) {
        return vec![];
    }
    let mut out = vec![];
    for (start, m) in jsr::found_all(r"\bvar\(", "gi", text) {
        let open = start + m.len() - 1;
        let Some(close) = matching_paren(text, open) else { break };
        let inner = &text[open + 1..close];
        let mut depth = 0i64;
        for (i, c) in inner.bytes().enumerate() {
            match c {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b',' if depth == 0 => {
                    out.push((jsr::trim(&inner[i + 1..]).to_string(), enclosing_functions(text, start)));
                    break;
                }
                _ => {}
            }
        }
    }
    out
}

/// `calcUnitProblem(value)`: why the math in a value's calc() cannot work.
pub fn calc_unit_problem(value: &str) -> Option<String> {
    for (start, m) in jsr::found_all(r"\bcalc\(", "gi", value) {
        let open = start + m.len() - 1;
        let close = matching_paren(value, open)?;
        let mut expr = value[open + 1..close].to_string();
        for _ in 0..20 {
            if !jsr::test(r"\bvar\(", "i", &expr) {
                break;
            }
            let at = jsr::search(r"\bvar\((?:[^()]|\([^()]*\))*\)", "i", &expr)?;
            let m = jsr::exec(r"\bvar\(((?:[^()]|\([^()]*\))*)\)", "i", &expr[at..])?;
            let whole = m[0].clone().unwrap_or_default();
            let body = m[1].clone().unwrap_or_default();
            let comma = body.find(',')?;
            expr = format!("{}({}){}", &expr[..at], jsr::trim(&body[comma + 1..]), &expr[at + whole.len()..]);
        }
        if jsr::test(r"[a-z-]+\(", "i", &jsr::replace(r"\bcalc\(", "gi", &expr, "(")) {
            continue;
        }
        let tokens: Vec<String> = jsr::found_all(r"\d*\.?\d+(?:e[+-]?\d+)?[a-z%]*|[-+*/()]", "gi", &expr).into_iter().map(|(_, t)| t).collect();
        if tokens.is_empty() {
            continue;
        }
        let mut calc = Calc { tokens, pos: 0, why: None };
        calc.sum();
        if let Some(w) = calc.why {
            return Some(w);
        }
    }
    None
}

struct Calc {
    tokens: Vec<String>,
    pos: usize,
    why: Option<String>,
}

impl Calc {
    fn kind_of(t: &str) -> String {
        let u = jsr::exec(r"[a-z%]*$", "i", t).and_then(|m| m[0].clone()).unwrap_or_default().to_lowercase();
        if u.is_empty() {
            "number"
        } else if u == "%" {
            "percent"
        } else if jsr::test(r"^(m?s)$", "", &u) {
            "time"
        } else if jsr::test(r"^(deg|rad|grad|turn)$", "", &u) {
            "angle"
        } else {
            "length"
        }
        .to_string()
    }
    fn fail(&mut self, w: String) -> String {
        if self.why.is_none() {
            self.why = Some(w);
        }
        "number".into()
    }
    fn join(&mut self, a: String, b: String, op: &str) -> String {
        if op == "+" || op == "-" {
            if a == b {
                return a;
            }
            if (a == "length" && b == "percent") || (a == "percent" && b == "length") {
                return "length".into();
            }
            return self.fail(format!("{a} {op} {b} adds two kinds of value"));
        }
        if op == "*" {
            if a == "number" {
                return b;
            }
            if b == "number" {
                return a;
            }
            return self.fail(format!("{a} * {b} multiplies two values with units"));
        }
        if b == "number" {
            return a;
        }
        self.fail(format!("{a} / {b} divides by a value with a unit"))
    }
    fn factor(&mut self) -> String {
        let t = self.tokens.get(self.pos).cloned();
        self.pos += 1;
        match t.as_deref() {
            Some("(") => {
                let k = self.sum();
                self.pos += 1;
                k
            }
            Some("-") | Some("+") => self.factor(),
            None => "number".into(),
            Some(t) => Self::kind_of(t),
        }
    }
    fn product(&mut self) -> String {
        let mut k = self.factor();
        while matches!(self.tokens.get(self.pos).map(|s| s.as_str()), Some("*") | Some("/")) {
            let op = self.tokens[self.pos].clone();
            self.pos += 1;
            let f = self.factor();
            k = self.join(k, f, &op);
        }
        k
    }
    fn sum(&mut self) -> String {
        let mut k = self.product();
        while matches!(self.tokens.get(self.pos).map(|s| s.as_str()), Some("+") | Some("-")) {
            let op = self.tokens[self.pos].clone();
            self.pos += 1;
            let p = self.product();
            k = self.join(k, p, &op);
        }
        k
    }
}

/// What `unknownVarRef` finds.
pub struct BadRef {
    pub message: String,
    pub near: Vec<String>,
    pub close: bool,
    pub fixed: Option<String>,
}

/// `unknownVarRef(v, TOKENS, thing, reads)`: a var() that names no custom
/// property, or no design token with no fallback.
pub fn unknown_var_ref(v: &str, tokens: &Map<String, Value>, thing: &str, reads: Option<&[String]>) -> Option<BadRef> {
    let custom = format!("^{CUSTOM_PROPERTY}$");
    for m in jsr::match_all(r"var\(\s*([^,)]*?)\s*(?=[,)]|$)", "gi", v) {
        let raw = m[1].clone().unwrap_or_default();
        if jsr::test(&custom, "", &raw) && !raw.starts_with("---") {
            continue;
        }
        let bare = jsr::replace("^-+", "", &raw, "");
        let repaired = jsr::test(r"^[a-z0-9][a-z0-9_-]*$", "i", &bare).then(|| format!("--{bare}"));
        let whole = m[0].clone().unwrap_or_default();
        return Some(BadRef {
            message: format!(
                "var({raw}) is not a CSS variable reference: a variable's name starts with --{}, and the browser drops the whole value otherwise.",
                repaired.as_ref().map(|r| format!(", as in var({r})")).unwrap_or_default()
            ),
            near: repaired.iter().cloned().collect(),
            close: repaired.as_ref().map(|r| tokens.contains_key(r)).unwrap_or(false),
            fixed: repaired.as_ref().map(|r| v.replacen(&whole, &whole.replacen(&raw, r, 1), 1)),
        });
    }
    let names: Vec<String> = tokens.keys().cloned().collect();
    for m in jsr::match_all(&format!(r"var\(\s*({CUSTOM_PROPERTY})\s*(,)?"), "gi", v) {
        let r#ref = m[0].clone().unwrap_or_default();
        let name = m[1].clone().unwrap_or_default();
        let comma = m[2].is_some();
        if tokens.contains_key(&name) || name.starts_with("--_") || reads.map(|r| r.contains(&name)).unwrap_or(false) {
            continue;
        }
        if comma {
            continue;
        }
        let folded = names.iter().find(|k| k.to_lowercase() == name.to_lowercase()).cloned();
        let near: Vec<String> = match folded {
            Some(f) => vec![f],
            None => nearest(&name, &names, 3).into_iter().filter(|n| typo_near(&name, n)).collect(),
        };
        if !near.is_empty() {
            return Some(BadRef {
                message: format!("{name} is not a design token, so var({name}) would read nothing."),
                fixed: (near.len() == 1).then(|| v.replacen(&r#ref, &r#ref.replacen(&name, &near[0], 1), 1)),
                near,
                close: true,
            });
        }
        if super::tables::dial(thing).is_none() {
            return Some(BadRef {
                message: format!("{name} is not a design token, so var({name}) would read nothing. Give a fallback (var({name}, <value>)) for a variable your app sets, or use a design token."),
                near: nearest(&name, &names, 3).into_iter().take(3).collect(),
                close: false,
                fixed: None,
            });
        }
    }
    None
}

/// `fallbackVarTypo(v, TOKENS)`: a var() with a fallback whose name is one
/// typo from a design token.
pub fn fallback_var_typo(v: &str, tokens: &Map<String, Value>) -> Option<String> {
    let names: Vec<String> = tokens.keys().cloned().collect();
    for m in jsr::match_all(&format!(r"var\(\s*({CUSTOM_PROPERTY})\s*,"), "gi", v) {
        let name = m[1].clone().unwrap_or_default();
        if tokens.contains_key(&name) || name.starts_with("--_") {
            continue;
        }
        let near: Vec<String> = nearest(&name, &names, 3).into_iter().filter(|n| typo_near(&name, n)).collect();
        if let Some(n) = near.first() {
            return Some(format!("{name} is not a design token, so its fallback always shows; did you mean {n}?"));
        }
    }
    None
}

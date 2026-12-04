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

/// `UNSAFE_VALUE`: what a value isSafeValue refuses holds.
pub const UNSAFE_VALUE: &str = "it has a ; { } < > or a newline, a comment, !important, an unclosed bracket or quote, or an old browser hack (\\9, \\0) at its end";

/// `GENERIC_FAMILIES` (`_check.mjs`).
const GENERIC_FAMILIES: [&str; 10] = ["serif", "sans-serif", "monospace", "system-ui", "cursive", "fantasy", "ui-serif", "ui-sans-serif", "ui-monospace", "ui-rounded"];

/// `colorAsCssReads(value)`: a comma rgb() or hsl() CSS does not take as
/// written, in the syntax CSS reads.
pub fn color_as_css_reads(value: &str) -> Option<String> {
    let s = jsr::trim(value);
    let m = jsr::exec(r"^(rgba?|hsla?)\((.*)\)$", "i", s)?;
    let body = m[2].clone().unwrap_or_default();
    if !body.contains(',') || super::css_color::read_color(s).is_some() {
        return None;
    }
    let parts: Vec<String> = body.split(',').map(|x| jsr::trim(x).to_string()).collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let name = jsr::replace("a$", "", &m[1].clone().unwrap_or_default().to_lowercase(), "");
    let modern = format!("{name}({}{})", parts[..3].join(" "), parts.get(3).filter(|p| !p.is_empty()).map(|p| format!(" / {p}")).unwrap_or_default());
    super::css_color::read_color(&modern).is_some().then_some(modern)
}

/// `fontListMeant(value)`: the family list meant, and why the one typed is
/// none.
pub fn font_list_meant(value: &str) -> Option<(String, String)> {
    let v = jsr::trim(value);
    let wrapped = jsr::exec(r#"^(?:"([^"]*,[^"]*)"|'([^']*,[^']*)'|「([^」]*,[^」]*)」|『([^』]*,[^』]*)』|“([^”]*,[^”]*)”|‘([^’]*,[^’]*)’|«([^»]*,[^»]*)»)$"#, "", v);
    if let Some(w) = wrapped {
        let inside = w[1..].iter().find_map(|x| x.clone()).unwrap_or_default();
        return Some((jsr::trim(&font_list_meant(&inside).map(|x| x.0).unwrap_or(inside.clone())).to_string(), "quotes go around one family name, not the whole list".into()));
    }
    if jsr::test(r#"["']"#, "", v) {
        return None;
    }
    if !jsr::test(r":|\.(woff2?|ttf|otf)\b", "i", v) && jsr::test(r"\S\s*(?:\||;|\s\/\s)\s*\S", "", v) {
        let list = jsr::split(r"\s*(?:\||;|\s\/\s)\s*", "", v).into_iter().map(|x| jsr::trim(&x).to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
        if !list.is_empty() && list != v {
            return Some((font_list_meant(&list).map(|x| x.0).unwrap_or(list), "families are separated by commas".into()));
        }
    }
    if jsr::test(r"\bsans serif\b", "", v) && !jsr::test(r"\d", "", v) {
        return Some((jsr::replace(r"\bsans serif\b", "g", v, "sans-serif"), "the generic family is sans-serif, with a dash".into()));
    }
    let shorthand = r"^(\d+(\.\d+)?(px|rem|em|pt|%)?|bold|bolder|lighter|normal|italic|oblique|small-caps)$";
    let family_word = |w: &str, i: usize| (jsr::test(r"^[A-Za-z][A-Za-z0-9]*$", "", w) && !jsr::test(shorthand, "i", w)) || (i > 0 && jsr::test(r"^\d+$", "", w)) || GENERIC_FAMILIES.contains(&w);
    let pieces = jsr::split(r"\s*,\s*", "", v);
    let mut missing = false;
    let fixed: Vec<String> = pieces
        .iter()
        .map(|piece| {
            let ws = jsr::split(r"\s+", "", piece);
            let end = ws.last().cloned().unwrap_or_default();
            if ws.len() > 1 && GENERIC_FAMILIES.contains(&end.as_str()) && ws[..ws.len() - 1].iter().enumerate().all(|(i, w)| family_word(w, i)) {
                missing = true;
                format!("{}, {end}", ws[..ws.len() - 1].join(" "))
            } else {
                piece.clone()
            }
        })
        .collect();
    if missing && pieces.len() > 1 {
        return Some((fixed.join(", "), "a comma goes before each generic family".into()));
    }
    if v.contains(',') {
        return None;
    }
    let words = jsr::split(r"\s+", "", v);
    let last = words.last().cloned().unwrap_or_default();
    if words.len() > 1 && GENERIC_FAMILIES.contains(&last.as_str()) && words[..words.len() - 1].iter().enumerate().all(|(i, w)| family_word(w, i)) {
        return Some((format!("{}, {last}", words[..words.len() - 1].join(" ")), format!("a comma goes before the generic family {last}")));
    }
    None
}

/// `valueMeant(type, value)`: the value meant when what is wrong is how it
/// was typed; only values that differ from the one typed.
pub fn value_meant(ty: &str, value: &str) -> Vec<String> {
    let fontish = ty == "font" || ty == "font-family";
    let first = if fontish {
        super::check::pasted_font(value).filter(|x| !x.is_empty()).unwrap_or_else(|| value.to_string())
    } else {
        super::check::pasted_declaration(value).map(|x| x.1).filter(|x| !x.is_empty()).unwrap_or_else(|| super::check::typed_plain(value))
    };
    let mut p = super::gate::without_copy_debris(&first);
    p = jsr::trim(&super::normal::without_debris(&p)).to_string();
    if ty != "font" {
        if let Some(q) = jsr::exec(r#"^(["'])(.*)\1$"#, "", &p) {
            p = jsr::trim(&q[2].clone().unwrap_or_default()).to_string();
        }
    }
    let mut out = vec![p.clone()];
    if let Some(fb) = jsr::exec(r"^var\(\s*--[a-z0-9-]+\s*,\s*(.+)\)$", "i", &p) {
        out.push(jsr::trim(&fb[1].clone().unwrap_or_default()).to_string());
    }
    if fontish {
        let fams = super::font::families_of(&p);
        if let Some(f) = fams.as_ref().filter(|f| !f.is_empty() && !f.iter().any(|x| jsr::test(super::font::NUMBERISH, "i", x))) {
            out.push(f.iter().map(|x| super::compile::fonts::css_family(x, true)).collect::<Vec<_>>().join(", "));
        }
        if let Some(listed) = super::css::family_list_meant(&p) {
            if fams.map(|f| f.is_empty()).unwrap_or(true) {
                out.push(listed);
            }
        }
    }
    if ty == "color" {
        if let Some(a) = color_as_css_reads(&p) {
            out.push(a);
        }
    }
    let typed = jsr::trim(value);
    let mut seen: Vec<String> = vec![];
    for x in out {
        if !x.is_empty() && x != typed && !seen.contains(&x) {
            seen.push(x);
        }
    }
    seen
}

/// `mathSpaced(v)`.
fn math_spaced(v: &str) -> String {
    if !jsr::test(r"^(calc|min|max|clamp)\(", "i", v) || jsr::test(r"\bvar\(", "i", v) {
        return v.to_string();
    }
    jsr::replace(r"(\d(?<![\d.]e)|[%a-z)])([+-])(?=[\d.(])", "gi", v, "$1 $2 ")
}

/// `sizeMeant(v, ok)`: the size meant by a value one slip away from one.
fn size_meant(v: &str, ok: &dyn Fn(&str) -> bool) -> Option<String> {
    let t = jsr::trim(v);
    let n = super::check::typed_plain(t);
    let mut tries = vec![
        n.clone(),
        jsr::replace(r"(\d)\.(?=[a-z%]|$)", "gi", &n, "$1"),
        jsr::replace(r"(\d)\.(?=[a-z%]|$)", "gi", t, "$1"),
        jsr::replace(r"(\d)\s+(?=[a-z%])", "gi", t, "$1"),
        jsr::replace(r"(\d)\s+(?=[a-z%])", "gi", &super::gate::comma_numbers(t, false), "$1"),
        math_spaced(t),
    ];
    if let Some(m) = jsr::exec(r"^([+-]?\d*\.?\d+)\s*([a-z%]+)$", "i", &super::gate::comma_numbers(t, false)) {
        let mut units = ["px", "rem", "em", "%", "vh", "vw", "ch"].to_vec();
        units.sort_by(|a, b| b.len().cmp(&a.len()));
        let typed_unit = m[2].clone().unwrap_or_default().to_lowercase();
        if let Some(u) = units.iter().find(|u| typed_unit.starts_with(*u)) {
            tries.push(format!("{}{u}", m[1].clone().unwrap_or_default()));
        }
    }
    tries.into_iter().find(|x| x != t && ok(x))
}

/// `numberMeant(v, name, ok)`.
fn number_meant(v: &str, name: &str, ok: &dyn Fn(&str) -> bool) -> Option<String> {
    let t = jsr::trim(v);
    let plain = jsr::replace(r"(\d)\.$", "", &super::check::typed_plain(t), "$1");
    let comma = super::gate::comma_numbers(&plain, super::gate::thousands_setting(name));
    let mut tries = vec![
        if jsr::test(r"^[\doO.]+$", "", &plain) && jsr::test(r"\d", "", &plain) { jsr::replace("[oO]", "g", &plain, "0") } else { plain.clone() },
        jsr::replace(r"^([+-]?\d*\.?\d+)\s*[a-z]+$", "i", &comma, "$1"),
        comma.clone(),
        math_spaced(t),
    ];
    if jsr::test("weight", "", name) {
        let n = super::compile::js::number(&tries[1]);
        if n.is_finite() {
            tries.push(crate::json::js_number_to_string(n.max(1.0).min(1000.0)));
        }
    }
    tries.into_iter().find(|x| x != t && ok(x))
}

/// The checks of `checkTypedValue`, read once per call.
pub struct Typed<'a> {
    pub tokens: &'a Map<String, Value>,
    pub type_of: &'a dyn Fn(&str) -> String,
    pub slug: &'a str,
    /// The CSS properties that read the token.
    pub readers: &'a [String],
    /// Whether Core multiplies the token by a size.
    pub multiplied: bool,
}

/// `checkTypedValue(type, value, name, …, isSet)`: refuse a value that does
/// not parse as the token's type.
pub fn check_typed_value(t: &Typed, ty: &str, value: &str, name: &str, is_set: bool) -> super::err::R<()> {
    use super::err::refuse;
    use super::tables::P;
    use crate::commands::experimental::theme::context::Extra;
    use crate::discovery::package_manager::quote_command_argument as q;
    let how = format!("{P} how");
    let meant = || -> Option<String> { value_meant(ty, value).into_iter().find(|c| check_typed_value(t, ty, c, name, true).is_ok()) };
    let slug = t.slug;
    let bad = |what: &str, example: Option<String>| -> super::err::Fail {
        let line = match meant().or(example) {
            None => format!("{how} {name}"),
            Some(x) => format!("{P} set {slug} {name} {}", q(&x)),
        };
        refuse("ERR_THEME_BAD_VALUE", &format!("{name} is {what}; \"{value}\" is not one."), Extra::run([line]))
    };
    if ty == "font" {
        if let Some((fixed, why)) = font_list_meant(value) {
            return Err(refuse("ERR_THEME_BAD_VALUE", &format!("\"{value}\" names a family that exists nowhere: {why}."), Extra::run([format!("{P} set {slug} {name} {}", q(&fixed))])));
        }
        let pasted = super::check::pasted_font(value).filter(|x| !x.is_empty()).unwrap_or_else(|| value.to_string());
        if let Some(file) = super::font::font_file_reason(&pasted) {
            return Err(refuse("ERR_THEME_BAD_VALUE", &file, Extra::run([format!("{P} set {slug} {name} {}", q(&example_of(ty, name)))])));
        }
        if let Some(pieces) = super::font::family_pieces(value) {
            if pieces.iter().any(|f| f.name.is_empty()) || pieces.iter().any(|f| f.quoted && f.name.contains(',')) {
                return Err(bad("a font family list with a name for each family", Some(example_of(ty, name))));
            }
        }
    }
    if !super::compile::colors::is_safe_value(value) {
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("\"{value}\" cannot be a CSS value: {UNSAFE_VALUE}.{}", if jsr::test(r"!\s*important", "i", value) { " !important is not used: the theme places its own rules." } else { "" }),
            Extra::run([format!("{P} set {slug} {name} {}", q(&meant().unwrap_or_else(|| example_of(ty, name))))]),
        ));
    }
    if let Some(keyword) = value.split(',').map(|x| jsr::trim(x).to_lowercase()).find(|x| CSS_WIDE.contains(&x.as_str())) {
        let mut run = vec![format!("{how} {name}")];
        if is_set {
            run.push(format!("{P} undo {slug} {name}"));
        }
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!("\"{keyword}\" is a CSS keyword, not a value: on {name} it leaves the token empty, so what reads it drops its style. Give a {ty} value{}.", if is_set { format!(", or undo {name} to go back to the base theme's") } else { String::new() }),
            Extra::run(run),
        ));
    }
    if ty == "size" {
        if let Some(math) = calc_unit_problem(value) {
            return Err(refuse("ERR_THEME_BAD_VALUE", &format!("{name} is a {ty}; the calc() in \"{value}\" cannot be worked out: {math} (with each var() at its fallback, as when the variable is unset), so the browser drops the value."), Extra::run([format!("{how} {name}")])));
        }
    }
    if ty != "other" {
        for (fallback, within) in inner_var_fallbacks(value) {
            if ty == "color" && within.iter().any(|f| jsr::test(r"^(rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)$", "i", f)) {
                continue;
            }
            if ty == "size" && within.iter().any(|f| jsr::test(r"^(calc|min|max|clamp)$", "i", f)) && jsr::test(r"^[+-]?(\d+\.?\d*|\.\d+)$", "", jsr::trim(&fallback)) && (jsr::test(r"[*/]\s*var\(", "i", value) || jsr::test(r"var\([^()]*\)\s*[*/]", "i", value)) {
                continue;
            }
            if fallback.is_empty() {
                return Err(refuse("ERR_THEME_BAD_VALUE", &format!("{name} is a {ty}; the var() in \"{value}\" has an empty fallback, which leaves it with no value when the variable is unset."), Extra::run([format!("{P} set {slug} {name} {}", q(&example_of(ty, name)))])));
            }
            if !jsr::test(r"\bvar\(", "i", &fallback) && !jsr::test(r"^[a-z-]+\(", "i", &fallback) {
                check_typed_value(t, ty, &fallback, name, true)?;
            }
        }
    }
    if let Some(r) = jsr::exec(&format!(r"^var\(\s*({CUSTOM_PROPERTY})\s*(,.*)?\)$"), "i", jsr::trim(value)) {
        let token = r[1].clone().unwrap_or_default();
        if t.tokens.contains_key(&token) && (t.type_of)(&token) != ty && ty != "other" {
            return Err(refuse(
                "ERR_THEME_BAD_VALUE",
                &format!("{name} is a {ty}; {token} is a {}.", (t.type_of)(&token)),
                Extra::run([format!("{how} --list tokens {}", jsr::replace("^--", "", name, "").split('-').next().unwrap_or(""))]),
            ));
        }
        let fallback = r[2].clone().map(|f| jsr::trim(&f[1..]).to_string());
        if fallback.as_deref() == Some("") && ty != "other" {
            return Err(refuse("ERR_THEME_BAD_VALUE", &format!("{name} is a {ty}; \"{value}\" has an empty fallback, which leaves it with no value when the variable is unset."), Extra::run([format!("{P} set {slug} {name} {}", q(&example_of(ty, name)))])));
        }
        if let Some(f) = fallback.filter(|f| !f.is_empty()) {
            check_typed_value(t, ty, &f, name, true)?;
        }
        return Ok(());
    }
    if ty != "other" {
        let holds = |sample: &str| check_typed_value(t, ty, sample, name, true).is_ok();
        let mut of_kind: Vec<(String, String)> = vec![];
        for k in t.tokens.keys() {
            let kind = (t.type_of)(k);
            if kind != "other" && !of_kind.iter().any(|(x, _)| *x == kind) {
                of_kind.push((kind, k.clone()));
            }
        }
        for m in jsr::match_all(&format!(r"var\(\s*({CUSTOM_PROPERTY})\s*(?:,[^()]*)?\)"), "gi", value) {
            let token = m[1].clone().unwrap_or_default();
            let whole = m[0].clone().unwrap_or_default();
            if !t.tokens.contains_key(&token) {
                continue;
            }
            let kind = (t.type_of)(&token);
            if kind == "other" || kind == ty {
                continue;
            }
            if holds(&value.replacen(&whole, &example_of(&kind, &token), 1)) {
                continue;
            }
            if let Some((takes, _)) = of_kind.iter().find(|(k, tk)| *k != kind && holds(&value.replacen(&whole, &example_of(k, tk), 1))) {
                return Err(refuse(
                    "ERR_THEME_BAD_VALUE",
                    &format!("{name} is a {ty}; in \"{value}\", {token} sits where a {takes} goes, and {token} is a {kind}, so the browser would drop the value."),
                    Extra::run([format!("{how} --list tokens {takes}")]),
                ));
            }
        }
    }
    if ty == "color" && !is_fixed_color(value) {
        return Err(bad("a color", None));
    }
    if ty == "size" && !is_size(value, name) {
        let trimmed = jsr::trim(value);
        let meant_dot = jsr::replace(r"(\d)\.(?=[a-z%]|$)", "gi", trimmed, "$1");
        let px = if jsr::test(r"^[+]?\d*\.?\d+(e[+-]?\d+)?$", "i", trimmed) {
            let n = super::compile::js::number(trimmed);
            if n > 0.0 && n < 1.0 {
                None
            } else {
                Some(format!("{}px", crate::json::js_number_to_string(n)))
            }
        } else {
            None
        };
        let slip = size_meant(value, &|x| is_size(x, name));
        let example = if meant_dot != trimmed && is_size(&meant_dot, name) { Some(meant_dot) } else if px.as_deref().map(|p| is_size(p, name)).unwrap_or(false) { px } else { slip };
        return Err(bad("a size", example));
    }
    if ty == "size" && jsr::test("%", "", &jsr::replace(r"var\([^)]*\)", "g", value, "")) {
        let strict: Vec<&String> = t.readers.iter().filter(|p| !super::css::takes_percentage(p)).collect();
        if !strict.is_empty() {
            let one = strict.len() == 1;
            return Err(bad(
                &format!("a length with no percentage ({} read{} it, and take{} none)", strict.iter().take(3).map(|s| s.as_str()).collect::<Vec<_>>().join(", "), if one { "s" } else { "" }, if one { "s" } else { "" }),
                Some("1px".into()),
            ));
        }
    }
    if ty == "number" && !is_number(value, name) {
        let example = number_meant(value, name, &|x| is_number(x, name)).unwrap_or_else(|| (if jsr::test("weight", "", name) { "600" } else { "1.4" }).to_string());
        return Err(bad("a number", Some(example)));
    }
    let core_default = jsr::trim(&super::jsv::string(t.tokens.get(name))).to_string();
    let v0 = jsr::trim(value);
    let read = css_number(v0);
    if ty == "number" && t.multiplied && !jsr::test(LONE_VAR, "i", v0) && read.as_ref().map(|r| !r.1.is_empty()).unwrap_or(true) && !(math_function(v0) && match_type("number", v0).is_some()) {
        let unitless = match &read {
            Some((v, u)) if u == "em" => crate::json::js_number_to_string(*v),
            Some((v, u)) if u == "%" => crate::json::js_number_to_string(v / 100.0),
            _ => core_default.clone(),
        };
        return Err(refuse(
            "ERR_THEME_BAD_VALUE",
            &format!(
                "{name} takes a number with no unit: Core multiplies it by a text size inside calc() (field heights, dialog headers, code blocks), where \"{value}\" is invalid. {}",
                if unitless == core_default { format!("Core's own value is {core_default}.") } else { format!("{unitless} is the same line height as a number.") }
            ),
            Extra::run([format!("{P} set {slug} {name} {}", q(&unitless))]),
        ));
    }
    if ty == "time" && !is_time(value) {
        return Err(bad("a time up to 60s", Some("150ms".into())));
    }
    if ty == "easing" && !is_easing(value) {
        return Err(bad("an easing", Some("cubic-bezier(0.2, 0, 0, 1)".into())));
    }
    if ty == "font" && !is_family_list(value) {
        return Err(bad("a font family list", Some("Inter, sans-serif".into())));
    }
    if ty == "shadow" && !is_shadow(value) {
        return Err(bad("a shadow", Some("0 2px 4px rgb(0 0 0 / 0.2)".into())));
    }
    if name == "--focus-outline-style" && match_value("outline-style", jsr::trim(value)).is_none() {
        return Err(bad("an outline style", Some("solid".into())));
    }
    Ok(())
}

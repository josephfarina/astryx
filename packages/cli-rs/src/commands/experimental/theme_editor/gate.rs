//! Port of the value gate in `_normal.mjs` (`readsTyped`, `allowedLine`,
//! `coversTyped`): what a value a refusal offers reads of the value typed,
//! the one test every offered line passes. The documented readings and
//! tables it reads are the CLI's own registries, recorded in tables.json.

use super::css_color::{color_problem, hex, parse_color, split_top};
use super::jsr;
use super::names::typo_near;
use super::tables;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// What a suggested value reads of the typed value: the whole of it, the
/// tokens at these places, one of several places, or nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum Reads {
    Whole,
    At(Vec<usize>),
    OneOf(Vec<usize>),
    No,
}

impl Reads {
    pub fn is_whole(&self) -> bool {
        matches!(self, Reads::Whole)
    }
}

/// One line read against what was typed.
#[derive(Debug, Clone, Default)]
pub struct Line<'a> {
    pub offered: &'a str,
    pub typed: &'a str,
    pub thing: &'a str,
    pub typed_thing: &'a str,
    pub saved: Option<&'a HashMap<String, Vec<String>>>,
    pub mode: &'a str,
    /// The line's scope (`--on`, `--state`).
    pub on: Option<&'a str>,
    pub state: Option<&'a str>,
}

struct Gate {
    readings: HashMap<String, HashSet<String>>,
    numeric: Vec<(Vec<String>, Vec<(String, f64)>, (f64, f64))>,
    ranges: Vec<(Vec<String>, f64, f64)>,
    typo_words: HashSet<String>,
    declared: HashMap<String, Vec<String>>,
    weight_words: Vec<String>,
    units: HashSet<String>,
    whole_number: HashSet<String>,
}

fn gate() -> &'static Gate {
    static G: OnceLock<Gate> = OnceLock::new();
    G.get_or_init(|| {
        let g = &tables::data()["gate"];
        let strs = |v: &crate::json::Value| -> Vec<String> { v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
        Gate {
            readings: g["readings"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| (e[0].as_str().unwrap().to_string(), strs(&e[1]).into_iter().collect()))
                .collect(),
            numeric: g["numericTables"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| {
                    let table = t["table"].as_array().unwrap().iter().map(|r| (r[0].as_str().unwrap().to_string(), r[1].as_f64().unwrap())).collect();
                    let d = t["domain"].as_array().unwrap();
                    let end = |v: &crate::json::Value| v.as_f64().unwrap_or_else(|| super::catalog::js_number(v.as_str().unwrap_or("NaN")));
                    (strs(&t["things"]), table, (end(&d[0]), end(&d[1])))
                })
                .collect(),
            ranges: g["ranges"].as_array().unwrap().iter().map(|r| (strs(&r["things"]), r["min"].as_f64().unwrap(), r["max"].as_f64().unwrap())).collect(),
            typo_words: strs(&g["typoWords"]).into_iter().collect(),
            declared: g["declaredValues"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), strs(v))).collect(),
            weight_words: g["weightWords"].as_object().unwrap().keys().cloned().collect(),
            units: strs(&g["units"]).into_iter().collect(),
            whole_number: strs(&g["wholeNumberProperties"]).into_iter().collect(),
        }
    })
}

/// One match of a global regex: its byte offset, its text and its groups.
struct Found {
    index: usize,
    text: String,
    groups: Vec<Option<String>>,
}

fn found_all(pattern: &str, flags: &str, s: &str) -> Vec<Found> {
    jsr::re(pattern, flags)
        .find_iter(s)
        .map(|m| Found { index: m.range().start, text: s[m.range()].to_string(), groups: m.groups().map(|g| g.map(|rg| s[rg].to_string())).collect() })
        .collect()
}

fn reading_has(word: &str, o: &str) -> bool {
    gate().readings.get(word).map(|s| s.contains(o)).unwrap_or(false)
}

/// `withoutCopyDebris(v)`: a trailing `;`, a `!important`, a comment, an
/// old browser hack's escape at the end.
pub fn without_copy_debris(v: &str) -> String {
    let s = jsr::replace(r"\/\*[\s\S]*?\*\/", "g", v, "");
    let s = jsr::replace(r"\s*!\s*important\b", "gi", &s, "");
    let s = jsr::replace(r"[\s;]+$", "", &s, "");
    let s = jsr::replace(r"\s*\\[09]$", "", &s, "");
    jsr::trim(&s).to_string()
}

/// `colorPair(value)`: a light and a dark color typed as a pair.
pub fn color_pair(value: &str) -> Option<(String, String)> {
    let v = jsr::trim(value).to_string();
    let unq = |x: &str| jsr::trim(&jsr::replace(r#"^(["'])(.*)\1$"#, "", jsr::trim(x), "$2")).to_string();
    if let Some(m) = jsr::exec(
        r#"^\{?\s*["']?(light|dark)["']?\s*[:=]\s*(.+?)\s*(?:[;,]\s*|\s+)["']?(light|dark)["']?\s*[:=]\s*(.+?)\s*;?\s*\}?$"#,
        "i",
        &v,
    ) {
        let (k1, k3) = (m[1].clone().unwrap().to_lowercase(), m[3].clone().unwrap().to_lowercase());
        if k1 != k3 {
            let a = unq(m[2].as_deref().unwrap());
            let b = unq(m[4].as_deref().unwrap());
            return Some(if k1 == "light" { (a, b) } else { (b, a) });
        }
    }
    let two = jsr::exec(r"^([^\s,/()]+)\s*(?:\s\/\s|,)\s*([^\s,/()]+)$", "", &v)?;
    Some((unq(two[1].as_deref().unwrap()), unq(two[2].as_deref().unwrap())))
}

/// `opacitySuffixAt(text, at)`.
fn opacity_suffix_at(rest: &str) -> Option<(f64, usize)> {
    let m = jsr::exec(r"^\/(?:(\d{1,3}(?:\.\d+)?)|\[\s*(\d*\.?\d+)\s*(%?)\s*\])(?![\w.%\]])", "", rest)?;
    let n = match &m[1] {
        Some(a) => super::catalog::js_number(a) / 100.0,
        None => super::catalog::js_number(m[2].as_deref().unwrap()) / if m[3].as_deref().unwrap_or("").is_empty() { 1.0 } else { 100.0 },
    };
    if !n.is_finite() || !(0.0..=1.0).contains(&n) {
        return None;
    }
    Some((n, m[0].as_deref().unwrap().len()))
}

/// `colorAtOpacity(color, alpha)`.
fn color_at_opacity(color: &str, alpha: f64) -> Option<String> {
    let rgb = parse_color(color)?;
    let a = (super::css_color::alpha_of(color) * alpha * 1000.0).round() / 1000.0;
    Some(format!("rgb({} {} {} / {})", super::css_color::js_round(rgb[0]), super::css_color::js_round(rgb[1]), super::css_color::js_round(rgb[2]), crate::json::js_number_to_string(a)))
}

/// One Tailwind color/opacity shorthand found in a value.
#[derive(Debug, Clone)]
pub struct Opacity {
    pub index: usize,
    pub typed: String,
    pub color: Option<String>,
}

/// `colorOpacitiesIn(value)`.
pub fn color_opacities_in(text: &str) -> Vec<Opacity> {
    let mut out = vec![];
    let urls: Vec<(usize, usize)> = found_all(r#"\burl\(\s*(?:"[^"]*"|'[^']*'|[^)]*)\)|"[^"]*"|'[^']*'"#, "gi", text).into_iter().map(|m| (m.index, m.index + m.text.len())).collect();
    for m in found_all(r"(?<![\w#.])(#[0-9a-f]{3,8}|[a-z]+(?:-\d{2,3})?)(?=\/)", "gi", text) {
        if urls.iter().any(|(a, b)| m.index >= *a && m.index < *b) {
            continue;
        }
        let at = m.index + m.text.len();
        let Some((alpha, len)) = opacity_suffix_at(&text[at..]) else { continue };
        let word = m.groups[1].clone().unwrap_or_default().to_lowercase();
        let stop = jsr::test(r"-\d{2,3}$", "", &word);
        let base: Option<String> = if word.starts_with('#') {
            parse_color(&word).map(|_| m.groups[1].clone().unwrap())
        } else {
            super::css_color::named_color_hex(&word).map(String::from)
        };
        if base.is_none() && !stop {
            continue;
        }
        out.push(Opacity { index: m.index, typed: text[m.index..at + len].to_string(), color: base.and_then(|b| color_at_opacity(&b, alpha)) });
    }
    out
}

/// `colorOpacitiesAsCss(value)`: the value with each shorthand written as
/// CSS writes it, the shorthands found, and those it cannot read.
pub fn color_opacities_as_css(value: &str) -> Option<(String, Vec<Opacity>, Vec<Opacity>)> {
    let found = color_opacities_in(value);
    if found.is_empty() {
        return None;
    }
    let mut css = value.to_string();
    for x in found.iter().rev() {
        if let Some(c) = &x.color {
            css = format!("{}{}{}", &css[..x.index], c, &css[x.index + x.typed.len()..]);
        }
    }
    let unread = found.iter().filter(|x| x.color.is_none()).cloned().collect();
    Some((css, found, unread))
}

/// `unitsJoined(value)`: a unit split off its number by a space joins it.
pub fn units_joined(value: &str) -> String {
    jsr::replace_fn(r"(\d)\s+(%|[a-z]+)(?=$|[\s,/)])", "gi", value, |m| {
        let unit = m[2].unwrap_or_default().to_string();
        if unit == "%" || gate().units.contains(&unit.to_lowercase()) {
            format!("{}{}", m[1].unwrap_or_default().to_string(), unit)
        } else {
            m[0].unwrap_or_default().to_string()
        }
    })
}

/// `commaNumbers(text, thousands)`.
pub fn comma_numbers(text: &str, thousands: bool) -> String {
    let mut depth = 0usize;
    let mut out = String::new();
    let mut plain = String::new();
    let flush = |plain: &mut String, out: &mut String| {
        out.push_str(&jsr::replace_fn(r"(?<![\w#.])(\d+),(\d+)(?![\d.,])(?=([a-z]+)?)", "gi", plain, |m| {
            let a = m[1].unwrap_or_default().to_string();
            let b = m[2].unwrap_or_default().to_string();
            let unit = m[3].unwrap_or("undefined").to_string().to_lowercase();
            if (thousands || unit == "px" || unit == "ms") && b.chars().count() == 3 && !jsr::test("^0+$", "", &a) {
                format!("{a}{b}")
            } else {
                format!("{a}.{b}")
            }
        }));
        plain.clear();
    };
    for c in text.chars() {
        if c == '(' {
            if depth == 0 {
                flush(&mut plain, &mut out);
            }
            depth += 1;
        }
        if depth > 0 {
            out.push(c);
        } else {
            plain.push(c);
        }
        if c == ')' && depth > 0 {
            depth -= 1;
        }
    }
    flush(&mut plain, &mut out);
    out
}

/// `thousandsSetting(thing)`.
pub fn thousands_setting(thing: &str) -> bool {
    let t = thing.to_lowercase();
    jsr::test(r"^(font-weight|headings)$|^--font-weight", "", &t) || (jsr::test("^[a-z][a-z-]*$", "", &t) && gate().whole_number.contains(&t))
}

fn pair_of_colors(t: &str) -> Option<(String, String)> {
    color_pair(t).filter(|(l, d)| color_problem(l).is_none() && color_problem(d).is_none())
}

/// `typedReading(typed, {thousands, fallback})`: a typed value as the gate
/// reads it.
pub fn typed_reading(typed: &str, thousands: bool, fallback: bool) -> String {
    use unicode_normalization::UnicodeNormalization;
    let t = jsr::replace_fn(r"\\(?:u\{?([0-9a-f]{4,6})\}?|x([0-9a-f]{2}))", "gi", typed, |m| {
        let h = m[1].or(m[2]).unwrap_or_default().to_string();
        u32::from_str_radix(&h, 16).ok().and_then(char::from_u32).map(String::from).unwrap_or_default()
    });
    let t = jsr::replace(r#"\\(?=[#"' ])"#, "g", &t, "");
    let t: String = t.nfkc().collect();
    let t = jsr::trim(&t).to_string();
    let t = jsr::replace(r#"^\s*\{?\s*["']?(?:(?:light|dark)[\s_-]*mode|mode[\s_-]*(?:light|dark))["']?\s*[:=]\s*"#, "i", &t, "");
    let t = jsr::replace(r#"\s+--(mode|state|on|when)(?:\s*=\s*|\s+)("[^"]*"|'[^']*'|\S+)"#, "gi", &t, "");
    let t = jsr::replace(r"\s+(mode|theme|state|part|on|variant|size|when)\s*[:=]\s*[a-z][a-z0-9:-]*\s*;?\s*$", "i", &t, "");
    let t = jsr::replace(r"^(mode|theme|state|part|on|variant|size|when)\s*[:=]\s*[a-z][a-z0-9:-]*\s+(?=\S)", "i", &without_copy_debris(&t), "");
    let mut t = t;
    if let Some(spec) = jsr::group(r"^([a-z][a-z +]*):(?:ital,)?(?:wght|ital)@", "i", &t, 1) {
        t = spec.replace('+', " ");
    }
    if pair_of_colors(&t).is_none() {
        t = jsr::replace(r#"^\s*\{?\s*["']?(?:--)?[a-z][a-z0-9 _-]*["']?\s*[:=](?!\/\/)\s*"#, "i", &t, "");
    }
    let t = jsr::replace(r#"["']?\s*\}\s*$"#, "", &t, "");
    let t = jsr::replace("^([\"'`\u{201C}\u{2018}\u{300C}\u{300E}\u{00AB}])(.*?)([\"'`\u{201D}\u{2019}\u{300D}\u{300F}\u{00BB}])$", "", &t, "$2");
    let t = jsr::replace(r",\s*$", "", &t, "");
    let t = jsr::trim(&t).to_string();
    let t = jsr::replace_fn(r"(\d)([oO]+)(?![a-z])", "g", &t, |m| format!("{}{}", m[1].unwrap_or_default().to_string(), "0".repeat(m[2].unwrap_or("").len())));
    let t = jsr::replace(r"(\d)\.(?=[a-z%]|\s|$)", "gi", &t, "$1");
    let t = comma_numbers(&units_joined(&t), thousands);
    let mut t = jsr::replace(r"\b0x([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})\b", "gi", &t, "#$1").to_lowercase();
    if fallback {
        t = jsr::replace(r"^var\(\s*--[a-z0-9-]+\s*,\s*(.+)\)$", "", &t, "$1");
    }
    let t = jsr::replace(r"^[a-z]+(?:-[a-z]+)?-\[(.+)\]$", "", &t, "$1");
    match pair_of_colors(&t) {
        Some((l, d)) => format!("light-dark({l}, {d})"),
        None => t,
    }
}

/// `tokensOf(text)`: the value's tokens, a number with its sign one.
pub fn tokens_of(text: &str) -> Vec<String> {
    let t = jsr::replace(r"\b(?:light-dark|var|calc|(?:repeating-)?(?:linear|radial|conic)-gradient)\(", "g", &text.to_lowercase(), "(");
    found_all(r"(?<![a-z0-9.%)])-(?=\.?\d)\d*\.?\d+(?:e[+-]?\d+)?[a-z%]*|[a-z0-9.%]+", "g", &t).into_iter().map(|m| m.text).collect()
}

/// `numberOf(w)`.
pub fn number_of(w: &str) -> Option<(f64, String)> {
    let m = jsr::exec(r"^(-?\d*\.?\d+(?:e[+-]?\d+)?)(px|rem|em|pt|%)?$", "", w)?;
    Some((super::catalog::js_number(m[1].as_deref().unwrap()), m[2].clone().unwrap_or_default()))
}

/// `sameToken(a, b)`.
pub fn same_token(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (number_of(a), number_of(b)) {
        (Some(x), Some(y)) => x.0 == y.0 && (x.1.is_empty() || y.1.is_empty()),
        _ => false,
    }
}

fn r2(x: f64) -> String {
    crate::json::js_number_to_string((x * 100.0).round() / 100.0)
}

/// `numberReadings(w)`.
fn number_readings(w: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let Some((n, unit)) = number_of(w) else { return out };
    out.insert(r2(n));
    if unit == "rem" || unit == "em" {
        out.insert(r2(n * 16.0));
    }
    if unit == "pt" {
        out.insert(r2(n * 4.0 / 3.0));
    }
    if unit == "%" {
        out.insert(r2(n / 100.0));
        out.insert(r2(n * 16.0 / 100.0));
    }
    if unit.is_empty() && n > 0.0 && n < 1.0 {
        out.insert(r2(n * 100.0));
    }
    out
}

/// `numbersEqual(offered, t)`.
fn numbers_equal(offered: &str, t: &str) -> bool {
    const NUM: &str = r"(?<![a-z0-9.%)])[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?|(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?";
    let rest = jsr::replace(r"px|rem|em|%|[\s(),/*+-]|calc|var", "g", &jsr::replace(NUM, "gi", offered, ""), "");
    let want: Vec<f64> = found_all(NUM, "gi", offered).into_iter().map(|m| super::catalog::js_number(&m.text)).collect();
    if want.is_empty() || !rest.is_empty() {
        return false;
    }
    let typed: Vec<HashSet<String>> = found_all(r"(?<![a-z0-9.%)])-?\d*\.?\d+(?:e[+-]?\d+)?(?:px|rem|em|pt|%)?|\d*\.?\d+(?:e[+-]?\d+)?(?:px|rem|em|pt|%)?", "gi", t).into_iter().map(|m| number_readings(&m.text)).collect();
    if tokens_of(t).iter().all(|w| number_of(w).is_some()) && typed.len() == want.len() && want.iter().enumerate().all(|(i, w)| typed[i].contains(&r2(*w))) {
        return true;
    }
    if want.len() != 1 {
        return false;
    }
    let Some(inner) = jsr::group(r"^\s*calc\(([^()]*)\)\s*$", "i", t, 1) else { return false };
    if let Some(sc) = jsr::exec(r"^\s*(\d*\.?\d+)\s*(px|rem|em)?\s*([*/])\s*(\d*\.?\d+)\s*$", "i", &inner) {
        let a = super::catalog::js_number(sc[1].as_deref().unwrap()) * if jsr::test("r?em", "i", sc[2].as_deref().unwrap_or("")) { 16.0 } else { 1.0 };
        let b = super::catalog::js_number(sc[4].as_deref().unwrap());
        return r2(if sc[3].as_deref() == Some("*") { a * b } else { a / b }) == r2(want[0]);
    }
    if jsr::test(r"[*/]", "", &inner) {
        return false;
    }
    let mut total = 0.0;
    for m in found_all(r"([+-]?)\s*(\d*\.?\d+)\s*(px|rem|em)?", "gi", &inner) {
        let x = super::catalog::js_number(m.groups[2].as_deref().unwrap()) * if jsr::test("r?em", "i", m.groups[3].as_deref().unwrap_or("")) { 16.0 } else { 1.0 };
        total += if m.groups[1].as_deref() == Some("-") { -x } else { x };
    }
    r2(total) == r2(want[0])
}

/// `names(things, key)`.
fn names(things: &[String], key: &str) -> bool {
    things.iter().any(|t| match t.strip_suffix('*') {
        Some(p) => key.starts_with(p),
        None => t == key,
    })
}

/// `typoOf(typed, word)`.
pub fn typo_of(typed: &str, word: &str) -> bool {
    let t = jsr::trim(typed).to_lowercase();
    let w = jsr::trim(word).to_lowercase();
    jsr::test("^[a-z][a-z-]{3,}$", "", &t) && jsr::test("^[a-z][a-z-]{3,}$", "", &w) && typo_near(&t, &w)
}

/// `dialWords(key)`: the words a dial takes alone.
fn dial_words(key: &str) -> HashSet<String> {
    match tables::dial(key) {
        Some(d) => d.values.split('|').map(|w| jsr::trim(w).to_lowercase()).filter(|w| jsr::test("^[a-z][a-z-]*$", "", w)).collect(),
        None => HashSet::new(),
    }
}

/// `sameKindValues(v)`: several values of one kind.
fn same_kind_first(v: &str) -> Option<String> {
    let items = split_top(jsr::trim(v), ' ');
    let kind = |x: &str| -> Option<String> {
        if jsr::test(r"^var\(", "i", x) {
            return Some("var".into());
        }
        jsr::group(r"^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?([a-z%]*)$", "i", x, 1).map(|u| u.to_lowercase())
    };
    let first = kind(items.first().map(|s| s.as_str()).unwrap_or(""));
    if items.len() < 2 || first.is_none() || items.iter().any(|x| kind(x) != first) {
        return None;
    }
    Some(items[0].clone())
}

/// `listWords(thing, typed)`.
fn list_words(thing: &str, typed: &str) -> String {
    if thing == "headings" {
        jsr::replace(r"\s+(?:and|&)\s+", "gi", typed, ", ")
    } else {
        typed.to_string()
    }
}

fn esc(x: &str) -> String {
    jsr::replace(r"[.*+?^${}()|[\]\\]", "g", x, "\\$&")
}

/// `withoutScopeWords(typed, scope)`.
fn without_scope_words(typed: &str, on: Option<&str>, state: Option<&str>) -> Option<String> {
    let on = on.unwrap_or("").to_lowercase();
    if on.is_empty() {
        return None;
    }
    let words = on.split('-').map(esc).collect::<Vec<_>>().join(r"[\s-]+");
    let part = format!("(?:{words})(?:e?s)?");
    let st = state.map(|s| format!(r"(?::+\s*{})?", esc(s))).unwrap_or_default();
    let t = jsr::trim(typed).to_string();
    for re in [format!(r"^{part}{st}\s*[:=]\s*(\S.*)$"), format!(r"^(\S.*?)\s+on\s+(?:the\s+)?{part}$"), format!(r"^{part}\s+(\S.*)$"), format!(r"^(\S.*?)\s+{part}$")] {
        if let Some(m) = jsr::group(&re, "i", &t, 1) {
            return Some(jsr::trim(&m).to_string());
        }
    }
    None
}

/// `readsTyped(line)`.
pub fn reads_typed(line: &Line) -> Reads {
    let read = reads_typed_value(line);
    if read.is_whole() || line.on.is_none() {
        return read;
    }
    let typed = jsr::trim(line.typed).to_string();
    let on = line.on.unwrap_or("").to_lowercase();
    let typed_thing = line.typed_thing.to_lowercase();
    let part_first = if !typed_thing.is_empty()
        && [typed_thing.clone(), jsr::replace("e?s$", "", &typed_thing, ""), jsr::replace("s$", "", &typed_thing, "")].contains(&on)
        && !line.thing.is_empty()
    {
        Some(jsr::replace(&format!(r"^{}\s*(?:[:=]\s*|\s+)", esc(line.thing)), "i", &typed, ""))
    } else {
        None
    };
    for rest in [without_scope_words(&typed, line.on, line.state), part_first].into_iter().flatten() {
        if rest != typed && !jsr::trim(&rest).is_empty() {
            let r = jsr::replace(r"\s*;\s*$", "", &rest, "");
            let again = Line { typed: &r, typed_thing: line.thing, ..line.clone() };
            if reads_typed_value(&again).is_whole() {
                return Reads::Whole;
            }
        }
    }
    read
}

/// `allowedLine(line)`.
pub fn allowed_line(line: &Line) -> bool {
    reads_typed(line).is_whole()
}

fn unquote_lower(v: &str) -> String {
    jsr::replace(r#"^(["'])(.*)\1$"#, "", jsr::trim(v), "$2").to_lowercase()
}

fn nearest_rung(table: &[(String, f64)], n: f64) -> String {
    let mut best = &table[0];
    for b in &table[1..] {
        if (b.1 - n).abs() < (best.1 - n).abs() {
            best = b;
        }
    }
    best.0.clone()
}

/// `readsTypedValue(line)`.
fn reads_typed_value(line: &Line) -> Reads {
    let o = unquote_lower(line.offered);
    let key = line.thing.to_lowercase();
    let typed_key = if line.typed_thing.is_empty() { key.clone() } else { line.typed_thing.to_lowercase() };
    let words = list_words(&typed_key, line.typed);
    let thousands = thousands_setting(&typed_key);
    let t = typed_reading(&words, thousands, true);
    let tt = tokens_of(&t);
    let oo = tokens_of(&o);
    let as_typed = tokens_of(&typed_reading(&words, thousands, false));
    if !oo.is_empty() && [&tt, &as_typed].iter().any(|r| oo.len() == r.len() && oo.iter().zip(r.iter()).all(|(w, x)| same_token(w, x))) {
        return Reads::Whole;
    }
    for side in [0, 1] {
        let halves = jsr::replace_fn(r"light-dark\(\s*([^,()]+(?:\([^()]*\))?)\s*,\s*([^,()]+(?:\([^()]*\))?)\s*\)", "g", &o, |m| jsr::trim(m[if side == 0 { 1 } else { 2 }].unwrap_or("")).to_string());
        let h = if halves == o { vec![] } else { tokens_of(&halves) };
        if !h.is_empty() && h.len() == tt.len() && h.iter().zip(tt.iter()).all(|(w, x)| same_token(w, x)) {
            return Reads::Whole;
        }
    }
    if oo.len() == 1 && tt.len() > 1 && tt.iter().all(|w| jsr::test("^[a-z]+$", "", w)) && oo[0] == tt.concat() {
        return Reads::Whole;
    }
    if numbers_equal(&o, &t) {
        return Reads::Whole;
    }
    if let Some(p) = jsr::exec(r"^\s*(\d+(?:\.\d+)?)\s*,\s*(\d+(?:\.\d+)?)\s*$", "", &jsr::replace(r#"^(["'])(.*)\1$"#, "", line.typed, "$2")) {
        if jsr::replace(r"\s+", "g", &o, "") == format!("{}/{}", p[1].as_deref().unwrap(), p[2].as_deref().unwrap()) {
            return Reads::Whole;
        }
    }
    {
        let ti: Vec<String> = t.split(',').map(|x| jsr::trim(x).to_string()).collect();
        let oi: Vec<String> = o.split(',').map(|x| jsr::trim(x).to_string()).collect();
        let bare = |x: &str| jsr::replace(r"[\s_-]+", "g", x, "");
        let same = |a: &str, b: &str| {
            let (aa, bb) = (tokens_of(a), tokens_of(b));
            aa.len() == bb.len() && aa.iter().zip(bb.iter()).all(|(w, x)| same_token(w, x))
        };
        if ti.len() == oi.len()
            && oi.iter().enumerate().any(|(i, x)| !same(x, &ti[i]))
            && oi.iter().enumerate().all(|(i, x)| same(x, &ti[i]) || (gate().typo_words.contains(x) && (bare(x) == bare(&ti[i]) || typo_near(&ti[i], x) || typo_near(&bare(&ti[i]), &bare(x)))))
        {
            return Reads::Whole;
        }
    }
    {
        const VAR: &str = r"var\(\s*(--[a-z0-9-]+)";
        let tn: Vec<String> = found_all(VAR, "g", &t).into_iter().map(|m| m.groups[1].clone().unwrap_or_default()).collect();
        let on: Vec<String> = found_all(VAR, "g", &o).into_iter().map(|m| m.groups[1].clone().unwrap_or_default()).collect();
        if !tn.is_empty()
            && tn.len() == on.len()
            && jsr::replace(VAR, "g", &t, "var(") == jsr::replace(VAR, "g", &o, "var(")
            && tn.iter().zip(on.iter()).any(|(x, y)| x != y)
            && tn.iter().zip(on.iter()).all(|(x, y)| x == y || typo_near(x, y))
        {
            return Reads::Whole;
        }
    }
    if jsr::test("^#[0-9a-f]{3,8}$", "", &o) {
        let ok = match parse_color(&t) {
            Some(c) => hex(&c) == o,
            None => color_problem(&t).and_then(|p| p.opaque).as_deref() == Some(o.as_str()),
        };
        if ok {
            return Reads::Whole;
        }
    }
    if let Some((css, _, unread)) = color_opacities_as_css(&t) {
        if unread.is_empty() && jsr::trim(&css).to_lowercase() == o {
            return Reads::Whole;
        }
    }
    if let Some(h) = jsr::exec(r"^light-dark\(\s*([^,()]+?)\s*,\s*([^,()]+?)\s*\)$", "", &t) {
        let (light, dark) = (h[1].clone().unwrap(), h[2].clone().unwrap());
        let only = line.saved.and_then(|s| s.get("mode")).and_then(|v| v.first()).and_then(|m| jsr::group("^(light|dark)-only$", "", m, 1));
        let shown = if !line.mode.is_empty() { line.mode.to_string() } else { only.unwrap_or_default() };
        if (shown == "dark" && o == dark) || (shown == "light" && o == light) {
            return Reads::Whole;
        }
        if o == light && tables::is_dial(&key) && !key.starts_with("--") {
            return Reads::Whole;
        }
    }
    if key == "base" && [t.clone(), jsr::replace(r#"^(["'])(.*)\1$"#, "", jsr::trim(line.typed), "$2")].iter().any(|x| super::new::base_word(x) == o) {
        return Reads::Whole;
    }
    let whole = [t.clone(), jsr::replace(r"\s+", "g", &t, "-"), jsr::replace(r"[\s-]+", "g", &t, "")];
    if whole.iter().any(|k| reading_has(k, &o)) {
        return Reads::Whole;
    }
    let n = if tt.len() == 1 { number_of(&jsr::replace(r"^x(?=\.?\d)", "", &tt[0], "")) } else { None };
    if let Some((nn, unit)) = &n {
        for (things, table, (lo, hi)) in &gate().numeric {
            if names(things, &key) && *nn >= *lo && *nn <= *hi && nearest_rung(table, *nn) == o {
                return Reads::Whole;
            }
        }
        for (things, min, max) in &gate().ranges {
            if names(things, &key) && ((*nn > *max && o == crate::json::js_number_to_string(*max)) || (*nn < *min && *nn >= 0.0 && o == crate::json::js_number_to_string(*min))) {
                return Reads::Whole;
            }
        }
        let signed = jsr::group(r"^(-?\d*\.?\d+)", "", &t, 1).map(|x| super::catalog::js_number(&x)).unwrap_or(f64::NAN);
        if key == "corners" && o == "square" && signed <= 0.0 {
            return Reads::Whole;
        }
        if key == "corners" && o == "pill" && ((unit == "%" && *nn >= 50.0) || *nn >= 1000.0) {
            return Reads::Whole;
        }
    }
    if o == "square" && t.contains("round") && jsr::test(r"(^|[\s-])(not|no|non|without|never|less)([\s-]|$)|^un|-none$", "", &t) {
        return Reads::Whole;
    }
    if !key.is_empty() && key != typed_key {
        if let Some(vals) = line.saved.and_then(|s| s.get(&key)) {
            if vals.iter().any(|v| typed_reading(v, false, true) == o || reads_typed(&Line { offered: &o, typed: v, thing: &key, typed_thing: &key, ..Default::default() }).is_whole()) {
                return Reads::Whole;
            }
        }
    }
    if gate().declared.get(&key).map(|v| v.contains(&o)).unwrap_or(false) {
        return Reads::Whole;
    }
    if jsr::test("^(more|less)$", "", &t)
        && tables::dial(&typed_key).map(|d| d.values.split('|').any(|w| w == "more")).unwrap_or(false)
        && (key == typed_key || key.starts_with("--"))
    {
        return Reads::Whole;
    }
    if jsr::test(r"^font(-family)?$|^--font-family", "", &key) {
        if let Some(family) = jsr::group(r"(?:^|\s)\d*\.?\d+(?:px|rem|em|pt|%)(?:\/\S+)?\s+(.+)$", "", &t, 1) {
            let f = tokens_of(&family);
            if !f.is_empty() && f.len() == oo.len() && oo.iter().zip(f.iter()).all(|(w, x)| w == x) {
                return if key == typed_key { Reads::Whole } else { Reads::At((0..f.len()).map(|i| tt.len() - f.len() + i).collect()) };
            }
        }
    }
    if jsr::test("^[a-z][a-z-]*$", "", &t) && typo_of(&t, &o) {
        return Reads::Whole;
    }
    if let (Some(tu), Some(ou)) = (jsr::exec(r"^(\d*\.?\d+)([a-z]+)$", "", &t), jsr::exec(r"^(\d*\.?\d+)([a-z]+)$", "", &o)) {
        if tu[1] == ou[1] && crate::text::levenshtein::levenshtein_within(tu[2].as_deref().unwrap(), ou[2].as_deref().unwrap(), 1, true) <= 1 {
            return Reads::Whole;
        }
    }
    if let Some(first) = same_kind_first(&t) {
        let f = tokens_of(&first);
        if f.len() == oo.len() && oo.iter().zip(f.iter()).all(|(w, x)| same_token(w, x)) {
            return Reads::Whole;
        }
    }
    let part: Vec<&String> = oo.iter().filter(|w| *w != "currentcolor").collect();
    if !part.is_empty() && part.len() < tt.len() {
        for exact in [true, false] {
            let mut at: Vec<usize> = vec![];
            for w in &part {
                let from = at.last().map(|x| x + 1).unwrap_or(0);
                match tt.iter().enumerate().position(|(k, x)| k >= from && if exact { *w == x } else { same_token(w, x) }) {
                    Some(i) => at.push(i),
                    None => break,
                }
            }
            if at.len() == part.len() {
                return Reads::At(at);
            }
        }
    }
    if oo.len() == 1 && tt.len() > 1 && dial_words(&key).contains(&oo[0]) {
        let hits: Vec<usize> = tt.iter().enumerate().filter(|(_, w)| typo_of(w, &oo[0])).map(|(i, _)| i).collect();
        if hits.len() == 1 {
            return Reads::At(hits);
        }
    }
    if jsr::test(r"^font(-family)?$|^--font-family", "", &key) && gate().typo_words.contains(&o) {
        let bare = |x: &str| jsr::replace(r"[\s_-]+", "g", x, "");
        let mut k = tt.len();
        while k > 1 {
            k -= 1;
            let head = tt[..k].join(" ");
            if typo_near(&head, &o) || typo_near(&bare(&head), &bare(&o)) {
                return Reads::At((0..k).collect());
            }
        }
    }
    if tt.len() > 1 {
        let mut k = tt.len() - 1;
        while k >= 2 {
            for i in 0..=(tt.len() - k) {
                let run = tt[i..i + k].join(" ");
                if [run.clone(), jsr::replace(r"\s+", "g", &run, "-"), jsr::replace(r"\s+", "g", &run, "")].iter().any(|r| reading_has(r, &o)) {
                    return Reads::At((i..i + k).collect());
                }
            }
            k -= 1;
        }
    }
    let mut one_of: Vec<usize> = vec![];
    if tt.len() > 1 {
        for (i, w) in tt.iter().enumerate() {
            if reading_has(w, &o) {
                one_of.push(i);
                continue;
            }
            if i > 0
                && jsr::test(r"^font(-family)?$|^--font-family", "", &typed_key)
                && !gate().readings.contains_key(w)
                && gate().weight_words.iter().any(|x| typo_near(w, x) && (x == &o || reading_has(x, &o)))
            {
                one_of.push(i);
                continue;
            }
            if number_of(w).is_some() && numbers_equal(&o, w) {
                one_of.push(i);
                continue;
            }
            if let Some((m, _)) = number_of(w) {
                for (things, table, (lo, hi)) in &gate().numeric {
                    if names(things, &key) && m >= *lo && m <= *hi && nearest_rung(table, m) == o {
                        one_of.push(i);
                        break;
                    }
                }
            }
        }
    }
    match one_of.len() {
        0 => Reads::No,
        1 => Reads::At(one_of),
        _ => Reads::OneOf(one_of),
    }
}

/// `coversTyped(reads, typed, thing, offered)`: whether the lines of one
/// refusal, together, carry the whole typed value.
pub fn covers_typed(reads: &[Reads], typed: &str, thing: &str, offered: &[Option<String>]) -> bool {
    let tt = tokens_of(&typed_reading(&list_words(thing, typed), thousands_setting(thing), true));
    let mut carried: HashMap<String, usize> = HashMap::new();
    let mut typed_count: HashMap<String, usize> = HashMap::new();
    for w in &tt {
        *typed_count.entry(w.clone()).or_default() += 1;
    }
    for r in reads {
        if let Reads::At(at) = r {
            for i in at {
                *carried.entry(tt[*i].clone()).or_default() += 1;
            }
        }
    }
    for (i, r) in reads.iter().enumerate() {
        let Some(Some(off)) = offered.get(i) else { continue };
        if !r.is_whole() {
            continue;
        }
        let own = tokens_of(&jsr::replace(r#"^(["'])(.*)\1$"#, "", off, "$2"));
        if own.len() >= tt.len() {
            continue;
        }
        for w in own {
            let c = carried.get(&w).copied().unwrap_or(0);
            if c < typed_count.get(&w).copied().unwrap_or(0) {
                carried.insert(w, c + 1);
            }
        }
    }
    for r in reads {
        if let Reads::OneOf(one) = r {
            let left = one.iter().find(|i| carried.get(&tt[**i]).copied().unwrap_or(0) < typed_count.get(&tt[**i]).copied().unwrap_or(0)).copied();
            let i = left.unwrap_or(one[0]);
            *carried.entry(tt[i].clone()).or_default() += 1;
        }
    }
    typed_count.iter().all(|(w, n)| carried.get(w).copied().unwrap_or(0) >= *n)
}

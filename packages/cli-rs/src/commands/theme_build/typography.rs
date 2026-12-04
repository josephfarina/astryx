//! Typography values Core builds into something no browser uses, or of a
//! type the field does not take. Port of api/theme/build/typography-values.mjs.

use super::input_fields::Input;
use crate::json::Value;

const ROLES: &[&str] = &["body", "heading", "code"];
const CORE_WEIGHT_NAMES: &[&str] = &["normal", "medium", "semibold", "bold"];

/// One problem: the key path, why, and the value it names.
pub struct Problem {
    pub path: Vec<String>,
    pub why: String,
    pub value: Input,
}

fn is_block(v: &Input) -> bool {
    matches!(v, Input::Block(..))
}

fn partial(v: &Input) -> bool {
    matches!(v, Input::Block(_, true))
}

/// A block's entries in `Object.entries` order: array-index keys ascending,
/// then the rest as written.
fn entries(fields: &[(String, Input)]) -> Vec<&(String, Input)> {
    let index = |k: &str| -> Option<u32> {
        if k == "0" || (!k.is_empty() && !k.starts_with('0') && k.bytes().all(|b| b.is_ascii_digit())) {
            k.parse::<u32>().ok().filter(|n| *n != u32::MAX)
        } else {
            None
        }
    };
    let mut ints: Vec<&(String, Input)> = fields.iter().filter(|(k, _)| index(k).is_some()).collect();
    ints.sort_by_key(|(k, _)| index(k));
    ints.extend(fields.iter().filter(|(k, _)| index(k).is_none()));
    ints
}

fn get<'a>(fields: &'a [(String, Input)], key: &str) -> Option<&'a Input> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `describe(value)`.
fn describe(v: &Input) -> String {
    match v {
        Input::Unread => "Symbol(unread)".into(),
        Input::Function => "a function".into(),
        Input::Symbol(s) => s.clone(),
        Input::NonFinite(f) => crate::json::js_number_to_string(*f),
        Input::Value(Value::Number(n)) if n.as_f64().map_or(false, |f| !f.is_finite()) => crate::json::js_number_to_string(n.as_f64().unwrap()),
        other => other.to_json().map(|j| crate::json::stringify(&j, 0)).unwrap_or_else(|| "undefined".into()),
    }
}

fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| crate::cli::format::js_ws(c) || c == '\u{2028}' || c == '\u{2029}')
}

/// `scaleNumber(value)`.
fn scale_number(v: &Input) -> f64 {
    match v {
        Input::Value(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Input::NonFinite(f) => *f,
        Input::Value(Value::String(s)) if !js_trim(s).is_empty() => crate::commands::build::js_to_number(s),
        _ => f64::NAN,
    }
}

fn re(p: &str) -> regress::Regex {
    regress::Regex::with_flags(p, "i").unwrap()
}

/// `isFontWeight(value)`.
fn is_font_weight(value: &str) -> bool {
    let v = js_trim(value);
    if CORE_WEIGHT_NAMES.contains(&v) {
        return true;
    }
    if re(r"^(normal|bold|bolder|lighter|inherit|initial|unset|revert)$").find(v).is_some() {
        return true;
    }
    if re(r"^[a-z-]+\(.*\)$").find(v).is_some() {
        return true;
    }
    if re(r"^[-+]?(\d+(\.\d*)?|\.\d+)(e[-+]?\d+)?$").find(v).is_none() {
        return false;
    }
    let n = crate::commands::build::js_to_number(v);
    (1.0..=1000.0).contains(&n)
}

/// `nearWeightName(value)`.
fn near_weight_name(value: &str) -> Option<&'static str> {
    let flat: String = js_trim(value).to_lowercase().chars().filter(|c| !(c.is_whitespace() || *c == '_' || *c == '-')).collect();
    CORE_WEIGHT_NAMES.iter().copied().find(|n| *n == flat)
}

/// `weightTextProblem(value)`.
fn weight_text_problem(v: &Input) -> Option<String> {
    let Input::Value(Value::String(s)) = v else { return None };
    if s.is_empty() || is_font_weight(s) {
        return None;
    }
    let near = near_weight_name(s);
    Some(format!(
        "\"{}\" is no font weight, so the browser drops the weight Core writes from it and the text keeps the weight around it: write a number from 1 to 1000 in quotes, {} (Core's weight names), or a weight token, such as {}",
        js_trim(s),
        CORE_WEIGHT_NAMES.join(", "),
        near.map(|n| format!("'{n}'")).unwrap_or_else(|| "'600'".into())
    ))
}

/// `isHeadingLevel(key, levels)`.
pub fn is_heading_level(key: &str, levels: &[String]) -> bool {
    let t = js_trim(key);
    !t.is_empty() && levels.contains(&crate::json::js_number_to_string(crate::commands::build::js_to_number(t)))
}

fn js_typeof(v: &Input) -> &'static str {
    match v {
        Input::Unread | Input::Symbol(_) => "symbol",
        Input::Function => "function",
        Input::NonFinite(_) => "number",
        Input::Value(Value::String(_)) => "string",
        Input::Value(Value::Number(_)) => "number",
        Input::Value(Value::Bool(_)) => "boolean",
        Input::Value(Value::Null) => "object",
        _ => "object",
    }
}

/// `typographyValueProblem(key, value)`.
pub fn typography_value_problem(key: &str, value: &Input) -> Option<String> {
    let parts: Vec<&str> = key.split('.').collect();
    let field = *parts.last().unwrap_or(&"");
    let nullish = matches!(value, Input::Value(Value::Null));
    let truthy = match value {
        Input::Value(Value::Null) | Input::Value(Value::Bool(false)) => false,
        Input::Value(Value::String(s)) => !s.is_empty(),
        Input::Value(Value::Number(n)) => n.as_f64().map_or(false, |f| f != 0.0 && !f.is_nan()),
        _ => true,
    };
    if parts.len() == 1 && ROLES.contains(&field) && !nullish && !is_block(value) {
        return Some(format!(
            "typography.{field} is a block of fields, such as {field}: {{family: 'Inter'}}, and Core reads nothing from {}, so it builds nothing",
            describe(value)
        ));
    }
    if parts.len() == 1 && field == "scale" && truthy && !is_block(value) {
        return Some(format!(
            "typography.scale is a block of a base and a ratio, such as scale: {{base: 16, ratio: 1.2}}, and Core reads {} as one with neither, so it builds every font size as NaNrem, which no page can use",
            describe(value)
        ));
    }
    if field == "weights" && parts.len() == 2 {
        if is_block(value) {
            return None;
        }
        let reads = match value {
            Input::Value(Value::String(_)) => format!("reads {} by its letters as levels, which builds no weight you meant", describe(value)),
            Input::Value(Value::Array(_)) => format!("reads {} by its places as levels, which builds no weight you meant", describe(value)),
            _ => format!("finds no levels in {}, so it builds nothing", describe(value)),
        };
        return Some(format!(
            "typography.{key} takes a weight for each heading level, such as weights: {{1: '800'}}, and Core {reads}; for one weight for every heading, use {}.weight",
            parts[0]
        ));
    }
    if field == "weight" || parts.contains(&"weights") {
        let empty = match value {
            Input::Value(Value::String(s)) => s.is_empty(),
            Input::Value(Value::Number(n)) => n.as_f64() == Some(0.0),
            Input::Value(Value::Bool(false)) => true,
            _ => false,
        };
        if empty {
            return Some(format!(
                "typography.{key} is empty, and Core skips an empty weight and keeps its default, so it builds nothing: give a weight, such as '600', or take it out"
            ));
        }
        if let Input::Value(Value::Number(n)) = value {
            let f = n.as_f64().unwrap_or(f64::NAN);
            if (1.0..=1000.0).contains(&f) {
                let shown = crate::json::js_number_to_string(f);
                return Some(format!(
                    "a typography weight is text, and {shown} is a number: a type mismatch the theme's types refuse (Core still writes {shown}, which the browser reads as that weight); write '{shown}' (or a weight token, such as 'var(--font-weight-bold)')"
                ));
            }
        }
        if !matches!(value, Input::Value(Value::String(_))) {
            return Some(format!(
                "a typography weight is text, and {} is {}: a type mismatch the theme's types refuse, and no weight the browser reads; write '600' (or a weight token, such as 'var(--font-weight-bold)')",
                describe(value),
                if js_typeof(value) == "number" { "a number that is no weight (a weight is 1 to 1000)" } else { "not text" }
            ));
        }
    }
    if field == "family" {
        let Input::Value(Value::String(s)) = value else {
            return Some("a typography family is a family name in quotes, such as \"Inter\"".into());
        };
        let v = js_trim(s);
        if v.contains([';', '{', '}', '<', '>']) {
            return Some(format!(
                "\"{v}\" holds a ; {{ }} < or >, so the CSS writer drops the whole declaration; give the family name alone, such as \"Inter\""
            ));
        }
        if v.contains(' ') {
            let quoted = regress::Regex::new(r#"^(["'])(.*)\1$"#).unwrap();
            if let Some(m) = quoted.find(v) {
                let inner = &v[m.group(2).unwrap()];
                if !inner.contains(['"', '\'', ',']) {
                    let built = crate::json::stringify(&Value::String(format!("\"{v}\"")), 0);
                    return Some(format!(
                        "the family is written in quotes, and Core adds its own around a name with a space, so it builds {built}, a name no font has; write it without them: family: '{inner}'"
                    ));
                }
            }
            if v.contains(',') {
                let mut split = v.split(',');
                let first = js_trim(split.next().unwrap_or(""));
                let first = first.strip_prefix(['"', '\'']).unwrap_or(first);
                let first = first.strip_suffix(['"', '\'']).unwrap_or(first);
                let rest: Vec<&str> = split.collect();
                return Some(format!(
                    "a typography family with a space is one family name, which Core quotes whole (\"{v}\" is one family that exists nowhere); give the first as family and the rest as fallbacks, such as family: '{first}', fallbacks: '{}'",
                    js_trim(&rest.join(","))
                ));
            }
        }
        if v.is_empty() || regress::Regex::new(r"^[-+]?\d").unwrap().find(v).is_some() || re(r"^(inherit|initial|unset|revert)$").find(v).is_some() {
            return Some(format!("\"{v}\" is no font family name; give one such as \"Inter\""));
        }
        return None;
    }
    if field == "ratio" {
        let n = scale_number(value);
        if !n.is_finite() || n <= 1.0 || n > 4.0 {
            return Some(format!(
                "the type scale's ratio is how much each size grows over the last, a number above 1 and at most 4 (such as 1.2); {} makes {}",
                describe(value),
                if n <= 0.0 { "sizes that are not numbers" } else if n <= 1.0 { "every size the same or smaller" } else { "sizes no page can use" }
            ));
        }
        return None;
    }
    if field == "base" {
        let n = scale_number(value);
        if !n.is_finite() || n <= 0.0 {
            let text = match value {
                Input::Value(Value::String(s)) => s.clone(),
                Input::Value(Value::Number(n)) => crate::json::js_number_to_string(n.as_f64().unwrap_or(f64::NAN)),
                Input::Value(Value::Bool(b)) => b.to_string(),
                Input::Value(Value::Null) => "null".into(),
                Input::Unread => "Symbol(unread)".into(),
                Input::NonFinite(f) => crate::json::js_number_to_string(*f),
                _ => "[object Object]".into(),
            };
            let unit = re(r"^\s*([0-9.]+)\s*(px|rem|em)\s*$");
            let px = unit.find(&text).map(|m| {
                let num = crate::commands::build::js_to_number(&text[m.group(1).unwrap()]);
                let u = &text[m.group(2).unwrap()];
                (num * if re(r"^r?em$").find(u).is_some() { 16.0 } else { 1.0 }, true)
            });
            let shown_px = px.filter(|(p, _)| *p != 0.0 && !p.is_nan()).map(|(p, _)| crate::json::js_number_to_string(p));
            return Some(format!(
                "the type scale's base is the body size, a positive number of pixels{}; {} builds sizes no page can use{}",
                match &shown_px {
                    Some(p) => format!(", so {} is base: {p}", describe(value)),
                    None => " (such as 16)".into(),
                },
                describe(value),
                if px.is_some() { " (NaNrem)" } else { "" }
            ));
        }
        return None;
    }
    None
}

/// `missingScaleFieldWhy(field)`.
pub fn missing_scale_field_why(field: &str) -> String {
    format!(
        "the type scale is given no {field}, and Core reads the sizes from the base and the ratio together, so it builds every font size as NaNrem: add {}",
        if field == "base" { "the body size in pixels, such as scale: {base: 16, ratio: …}" } else { "the step between sizes, such as scale: {base: …, ratio: 1.2}" }
    )
}

/// `levelDuplicates(role, weights, levels)`: (key, why).
pub fn level_duplicates(role: &str, weights: &[(String, Input)], levels: &[String]) -> Vec<(String, String)> {
    let mut at: Vec<(String, String)> = Vec::new();
    let mut out = Vec::new();
    for (level, _) in entries(weights) {
        if !is_heading_level(level, levels) {
            continue;
        }
        let n = crate::json::js_number_to_string(crate::commands::build::js_to_number(js_trim(level)));
        if let Some((_, before)) = at.iter().find(|(k, _)| *k == n) {
            out.push((
                before.clone(),
                format!(
                    "{before} and {level} are both heading level {n}, and Core keeps the one it reads last ({level}), so typography.{role}.weights.{before} builds nothing: keep one"
                ),
            ));
        }
        match at.iter_mut().find(|(k, _)| *k == n) {
            Some(slot) => slot.1 = level.clone(),
            None => at.push((n, level.clone())),
        }
    }
    out
}

pub fn role_weight_tokens(role: &str) -> String {
    if role == "heading" { "--text-heading-1-weight … --text-heading-6-weight".into() } else { format!("--text-{role}-weight") }
}

fn path(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| p.to_string()).collect()
}

/// `typographyInputProblems(typography, levels)`.
pub fn typography_input_problems(typography: Option<&Input>, levels: &[String]) -> Vec<Problem> {
    let mut out = Vec::new();
    let Some(t) = typography else { return out };
    match t {
        Input::Unread | Input::Value(Value::Null) => return out,
        Input::Block(..) => {}
        other => {
            out.push(Problem {
                path: path(&["typography"]),
                why: format!(
                    "typography is a block of roles and a scale, such as typography: {{body: {{family: 'Inter'}}}}, and Core reads nothing from {}, so it builds nothing",
                    describe(other)
                ),
                value: other.clone(),
            });
            return out;
        }
    }
    let Input::Block(tf, _) = t else { return out };
    let scale_truthy = get(tf, "scale").map_or(false, |s| match s {
        Input::Value(Value::Null) | Input::Value(Value::Bool(false)) => false,
        Input::Value(Value::String(x)) => !x.is_empty(),
        Input::Value(Value::Number(n)) => n.as_f64().map_or(false, |f| f != 0.0 && !f.is_nan()),
        _ => true,
    });
    let no_scale = !scale_truthy && !partial(t);
    let mut shapeless: Vec<String> = Vec::new();
    for (block, fields) in entries(tf) {
        if matches!(fields, Input::Unread) {
            continue;
        }
        let Input::Block(ff, _) = fields else {
            if let Some(why) = typography_value_problem(block, fields) {
                out.push(Problem { path: path(&["typography", block]), why, value: fields.clone() });
            }
            continue;
        };
        if block == "scale" {
            if let Some(missing) = ["base", "ratio"].iter().find(|f| get(ff, f).is_none()) {
                if !partial(fields) {
                    out.push(Problem { path: path(&["typography", "scale"]), why: missing_scale_field_why(missing), value: fields.clone() });
                }
            }
        }
        for (field, value) in entries(ff) {
            if matches!(value, Input::Unread) {
                continue;
            }
            if field == "weights" && !is_block(value) {
                if let Some(why) = typography_value_problem(&format!("{block}.weights"), value) {
                    shapeless.push(block.clone());
                    out.push(Problem { path: path(&["typography", block, "weights"]), why, value: value.clone() });
                }
                continue;
            }
            if no_scale && (field == "weight" || field == "weights") {
                continue;
            }
            if field == "weights" {
                let Input::Block(wf, _) = value else { continue };
                for (level, w) in entries(wf) {
                    if matches!(w, Input::Unread) {
                        continue;
                    }
                    let key = format!("{block}.weights.{level}");
                    let why = if !levels.is_empty() && !is_heading_level(level, levels) {
                        Some(format!(
                            "{level} is no heading level: Core reads weights for levels {}, so typography.{key} builds nothing",
                            levels.join(", ")
                        ))
                    } else {
                        typography_value_problem(&key, w).or_else(|| weight_text_problem(w))
                    };
                    if let Some(why) = why {
                        out.push(Problem { path: path(&["typography", block, "weights", level]), why, value: w.clone() });
                    }
                }
                for (key, why) in level_duplicates(block, wf, levels) {
                    let v = get(wf, &key).cloned().unwrap_or(Input::Unread);
                    out.push(Problem { path: path(&["typography", block, "weights", &key]), why, value: v });
                }
                continue;
            }
            let why = typography_value_problem(&format!("{block}.{field}"), value)
                .or_else(|| if field == "weight" { weight_text_problem(value) } else { None });
            if let Some(why) = why {
                out.push(Problem { path: path(&["typography", block, field]), why, value: value.clone() });
            }
        }
    }
    if no_scale {
        for role in ROLES {
            let Some(Input::Block(rf, _)) = get(tf, role) else { continue };
            for field in ["weight", "weights"] {
                let Some(v) = get(rf, field) else { continue };
                if field == "weights" && shapeless.iter().any(|s| s == role) {
                    continue;
                }
                let key = format!("{role}.{field}");
                let instead = format!(
                    "give the weight as the {} token{} in tokens, which changes only that weight",
                    role_weight_tokens(role),
                    if *role == "heading" { "s" } else { "" }
                );
                out.push(Problem {
                    path: path(&["typography", role, field]),
                    value: v.clone(),
                    why: format!(
                        "Core writes a role's weight only from a type scale, and this typography has none, so {key} builds nothing. Take it out and {instead}; a type scale would also resize all text"
                    ),
                });
            }
        }
    }
    out
}

/// `describe(value)`, for the editor's judge of a theme's own source.
pub fn describe_input(v: &Input) -> String {
    describe(v)
}

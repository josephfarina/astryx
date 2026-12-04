//! Port of `foundation/render/picture-window.mjs` `desktopMatches`: whether
//! a media query matches in the window a picture is taken in (a desktop's,
//! 1280 by 900, with a mouse), read as Media Queries level 4 reads it.

use crate::commands::experimental::theme_editor::jsr;

/// `PICTURE_WINDOW`.
pub const PICTURE_WINDOW: (f64, f64) = (1280.0, 900.0);

/// CSS pixels in an em or a rem, at the browser's default font size.
const EM_PX: f64 = 16.0;

/// `DESKTOP_POINTER`.
fn desktop_pointer(name: &str) -> Option<&'static str> {
    match name {
        "pointer" | "any-pointer" => Some("fine"),
        "hover" | "any-hover" => Some("hover"),
        _ => None,
    }
}

/// `DESKTOP_DISPLAY`.
fn desktop_display(name: &str) -> Option<&'static str> {
    match name {
        "forced-colors" => Some("none"),
        "prefers-contrast" => Some("no-preference"),
        "inverted-colors" => Some("none"),
        "monochrome" => Some("0"),
        _ => None,
    }
}

/// `mediaLength(text)`.
fn media_length(text: &str) -> f64 {
    let Some(g) = jsr::exec(r"^\s*(-?[\d.]+)\s*(px|r?em)?\s*$", "i", text) else { return f64::NAN };
    let n = crate::commands::experimental::theme_editor::catalog::js_number(g[1].as_deref().unwrap_or(""));
    let em = g[2].as_deref().map(|u| jsr::test("em", "i", u)).unwrap_or(false);
    n * if em { EM_PX } else { 1.0 }
}

/// `featureHolds(feature)`.
fn feature_holds(feature: &str) -> Option<bool> {
    let (width, height) = PICTURE_WINDOW;
    let size = |d: &str| if d == "width" { width } else { height };
    if let Some(g) = jsr::exec(r"^\s*([a-z-]+)\s*(?::\s*(.*?))?\s*$", "i", feature) {
        let name = g[1].clone().unwrap_or_default();
        let value = g[2].clone();
        if let Some(p) = desktop_pointer(&name) {
            return Some(value.map(|v| jsr::trim(&v) == p).unwrap_or(true));
        }
        if let Some(d) = desktop_display(&name) {
            return Some(value.map(|v| jsr::trim(&v) == d).unwrap_or(false));
        }
        if name == "orientation" {
            return Some(value.map(|v| jsr::trim(&v) == if width >= height { "landscape" } else { "portrait" }).unwrap_or(true));
        }
        let dim = jsr::exec(r"^(min-|max-)?(width|height)$", "", &name)?;
        let Some(value) = value else { return Some(true) };
        let at = media_length(&value);
        if at.is_nan() {
            return None;
        }
        let own = size(dim[2].as_deref().unwrap_or(""));
        return Some(match dim[1].as_deref() {
            Some("min-") => own >= at,
            Some("max-") => own <= at,
            _ => own == at,
        });
    }
    // A range: `width < 640px`, `640px <= width`, `400px < width <= 700px`.
    let parts: Vec<String> = jsr::split("(<=|>=|<|>|=)", "", feature).into_iter().map(|x| jsr::trim(&x).to_string()).collect();
    let at = parts.iter().position(|x| x == "width" || x == "height")?;
    let own = size(&parts[at]);
    let holds = |a: f64, op: &str, b: f64| match op {
        "<" => a < b,
        "<=" => a <= b,
        ">" => a > b,
        ">=" => a >= b,
        _ => a == b,
    };
    let mut ok = true;
    if at >= 2 {
        let v = media_length(&parts[at - 2]);
        if !v.is_nan() {
            ok = ok && holds(v, &parts[at - 1], own);
        }
    }
    if at + 2 < parts.len() {
        let v = media_length(&parts[at + 2]);
        if !v.is_nan() {
            ok = ok && holds(own, &parts[at + 1], v);
        }
    }
    Some(ok)
}

type Answer = Option<bool>;

#[derive(Debug)]
enum QueryError {
    /// `INVALID_QUERY`: a query the browser reads as invalid.
    Invalid,
    /// Text the reader cannot parse.
    Syntax,
}

/// `conditionAnswer(text, sure, withoutOr)`.
fn condition_answer(text: &str, sure: bool, without_or: bool) -> Result<Answer, QueryError> {
    struct R<'a> {
        t: &'a str,
        at: usize,
        sure: bool,
        without_or: bool,
    }
    impl R<'_> {
        fn ch(&self, i: usize) -> Option<char> {
            self.t[i..].chars().next()
        }
        fn skip(&mut self) {
            while let Some(c) = self.ch(self.at) {
                if jsr::is_ws(c) {
                    self.at += c.len_utf8();
                } else {
                    break;
                }
            }
        }
        fn take(&mut self, word: &str) -> Result<bool, QueryError> {
            self.skip();
            let Some(found) = jsr::exec(&format!("^{word}(?![\\w-])"), "i", &self.t[self.at..]) else { return Ok(false) };
            let len = found[0].as_deref().unwrap_or("").len();
            if self.ch(self.at + len) == Some('(') {
                if word == "not" {
                    return Ok(false);
                }
                return Err(QueryError::Invalid);
            }
            self.at += len;
            Ok(true)
        }
        fn operand(&mut self) -> Result<Answer, QueryError> {
            self.skip();
            if !jsr::test(r"^not\(", "i", &self.t[self.at..]) {
                return self.in_parens();
            }
            let mut depth = 0;
            self.at += 3;
            while self.at < self.t.len() {
                let c = self.ch(self.at).unwrap();
                if c == '(' {
                    depth += 1;
                }
                if c == ')' {
                    depth -= 1;
                    if depth == 0 {
                        self.at += 1;
                        return Ok(None);
                    }
                }
                self.at += c.len_utf8();
            }
            Err(QueryError::Syntax)
        }
        fn in_parens(&mut self) -> Result<Answer, QueryError> {
            self.skip();
            if self.ch(self.at) != Some('(') {
                return Err(QueryError::Syntax);
            }
            self.at += 1;
            self.skip();
            if self.ch(self.at) == Some('(') || jsr::test(r"^not(?![\w-])", "i", &self.t[self.at..]) {
                let answer = self.condition(false)?;
                self.skip();
                if self.ch(self.at) != Some(')') {
                    return Err(QueryError::Syntax);
                }
                self.at += 1;
                return Ok(answer);
            }
            let Some(end) = self.t[self.at..].find(')').map(|e| e + self.at) else { return Err(QueryError::Syntax) };
            let feature = &self.t[self.at..end];
            if feature.contains('(') {
                return Err(QueryError::Syntax);
            }
            self.at = end + 1;
            Ok(feature_holds(feature).or(if self.sure { None } else { Some(true) }))
        }
        fn condition(&mut self, top: bool) -> Result<Answer, QueryError> {
            if self.take("not")? {
                let answer = self.in_parens()?.map(|a| !a);
                let rest = self.at;
                if top && self.without_or && self.take("or")? {
                    return Err(QueryError::Invalid);
                }
                self.at = rest;
                return Ok(answer);
            }
            let mut answers = vec![self.operand()?];
            let mut join = "";
            loop {
                let word = if self.take("and")? {
                    "and"
                } else if self.take("or")? {
                    "or"
                } else {
                    ""
                };
                if word.is_empty() {
                    break;
                }
                if word == "or" && top && self.without_or {
                    return Err(QueryError::Invalid);
                }
                if !join.is_empty() && word != join {
                    return Err(QueryError::Syntax);
                }
                join = word;
                answers.push(self.operand()?);
            }
            let decided = join == "or";
            if answers.contains(&Some(decided)) {
                return Ok(Some(decided));
            }
            if answers.contains(&None) {
                return Ok(None);
            }
            Ok(Some(!decided))
        }
    }
    let mut r = R { t: text, at: 0, sure, without_or };
    let answer = r.condition(true)?;
    r.skip();
    if r.at != text.len() {
        return Err(QueryError::Syntax);
    }
    Ok(answer)
}

/// `queryAnswer(part, sure)`.
fn query_answer(part: &str, sure: bool) -> Result<Answer, QueryError> {
    let text = jsr::trim(part);
    if jsr::test(r"^(\(|not\s*\()", "i", text) {
        return condition_answer(text, sure, false);
    }
    let head = jsr::exec(r"^(?:(not|only)\s+)?([a-z]+)(?:\s+and\s+([\s\S]+))?$", "i", text).ok_or(QueryError::Syntax)?;
    let screen = !jsr::test("^(print|speech)$", "i", head[2].as_deref().unwrap_or(""));
    let condition = match &head[3] {
        None => Some(true),
        Some(rest) => condition_answer(rest, sure, true)?,
    };
    let answer = if screen { condition } else { Some(false) };
    Ok(if head[1].as_deref().map(|m| m.to_lowercase()) == Some("not".into()) { answer.map(|a| !a) } else { answer })
}

/// `featuresMatch(part, sure)`.
fn features_match(part: &str, sure: bool) -> bool {
    let ty = jsr::exec(r"^\s*(?:not\s+|only\s+)?([a-z]+)\s*(?:and\b|$)", "i", part).and_then(|g| g[1].clone());
    let screen = ty.map(|t| !jsr::test("^(print|speech)$", "i", &t)).unwrap_or(true);
    let answers: Vec<Answer> = jsr::match_all(r"\(([^()]*)\)", "g", part).into_iter().map(|m| feature_holds(m[1].as_deref().unwrap_or(""))).collect();
    if sure && answers.contains(&None) {
        return false;
    }
    let all = screen && answers.iter().all(|a| *a != Some(false));
    if jsr::test(r"^\s*not\s", "", part) {
        !all
    } else {
        all
    }
}

/// `queryList(query)`.
fn query_list(query: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut depth = 0;
    for c in query.chars() {
        if c == '(' {
            depth += 1;
        }
        if c == ')' {
            depth -= 1;
        }
        if c == ',' && depth == 0 {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c);
        }
    }
    parts
}

/// `desktopMatches(query, {sure})`.
pub fn desktop_matches(query: &str, sure: bool) -> bool {
    query_list(query).iter().any(|part| match query_answer(part, sure) {
        Ok(a) => a == Some(true),
        Err(QueryError::Invalid) => false,
        Err(QueryError::Syntax) => features_match(part, sure),
    })
}

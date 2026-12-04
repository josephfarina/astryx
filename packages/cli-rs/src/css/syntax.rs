//! css-tree's value definition syntax (`definitionSyntax`): `parse` reads a
//! grammar such as `<length> | auto` into a tree, `generate` writes one
//! back, `walk` visits each node.

use std::rc::Rc;

/// The combinator of a group, weakest binding last: `' '`, `&&`, `||`, `|`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combinator {
    Juxtapose,
    All,
    Any,
    One,
}

impl Combinator {
    pub fn as_str(self) -> &'static str {
        match self {
            Combinator::Juxtapose => " ",
            Combinator::All => "&&",
            Combinator::Any => "||",
            Combinator::One => "|",
        }
    }

    fn precedence(self) -> u8 {
        match self {
            Combinator::Juxtapose => 1,
            Combinator::All => 2,
            Combinator::Any => 3,
            Combinator::One => 4,
        }
    }
}

/// A bound of a `Range`: a number, or a number with a unit (`90deg`), which
/// css-tree keeps as text.
#[derive(Clone, Debug, PartialEq)]
pub enum Bound {
    Number(f64),
    Text(String),
}

impl Bound {
    /// The bound as JavaScript writes it.
    pub fn to_js_string(&self) -> String {
        match self {
            Bound::Number(n) => crate::json::js_number_to_string(*n),
            Bound::Text(t) => t.clone(),
        }
    }
}

/// `<type [min,max]>`; `None` is an infinite end.
#[derive(Clone, Debug, PartialEq)]
pub struct Range {
    pub min: Option<Bound>,
    pub max: Option<Bound>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SyntaxNode {
    Group { terms: Vec<Rc<SyntaxNode>>, combinator: Combinator, disallow_empty: bool, explicit: bool },
    Multiplier { comma: bool, min: u32, max: u32, term: Rc<SyntaxNode> },
    Boolean { term: Rc<SyntaxNode> },
    Type { name: String, opts: Option<Range> },
    Property { name: String },
    Keyword { name: String },
    AtKeyword { name: String },
    Function { name: String },
    String { value: String },
    Token { value: String },
    Comma,
}

impl SyntaxNode {
    /// The node's `type`, as css-tree names it.
    pub fn type_name(&self) -> &'static str {
        match self {
            SyntaxNode::Group { .. } => "Group",
            SyntaxNode::Multiplier { .. } => "Multiplier",
            SyntaxNode::Boolean { .. } => "Boolean",
            SyntaxNode::Type { .. } => "Type",
            SyntaxNode::Property { .. } => "Property",
            SyntaxNode::Keyword { .. } => "Keyword",
            SyntaxNode::AtKeyword { .. } => "AtKeyword",
            SyntaxNode::Function { .. } => "Function",
            SyntaxNode::String { .. } => "String",
            SyntaxNode::Token { .. } => "Token",
            SyntaxNode::Comma => "Comma",
        }
    }

    /// The node's `name`, for the kinds that have one.
    pub fn name(&self) -> Option<&str> {
        match self {
            SyntaxNode::Type { name, .. }
            | SyntaxNode::Property { name }
            | SyntaxNode::Keyword { name }
            | SyntaxNode::AtKeyword { name }
            | SyntaxNode::Function { name } => Some(name),
            _ => None,
        }
    }
}

/// css-tree's definition `SyntaxError`: its message and where it stopped.
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxError {
    pub message: String,
    pub offset: usize,
}

const TAB: u32 = 9;
const N: u32 = 10;
const F: u32 = 12;
const R: u32 = 13;
const SPACE: u32 = 32;

struct Scanner<'a> {
    s: &'a [u16],
    pos: usize,
}

type Res<T> = Result<T, SyntaxError>;

impl<'a> Scanner<'a> {
    fn char_code_at(&self, pos: usize) -> u32 {
        self.s.get(pos).map_or(0, |&c| c as u32)
    }
    fn char_code(&self) -> u32 {
        self.char_code_at(self.pos)
    }
    fn is_name_char_code(code: u32) -> bool {
        code < 128 && (code as u8 as char == '-' || (code as u8 as char).is_ascii_alphanumeric())
    }
    fn next_char_code(&self) -> u32 {
        self.char_code_at(self.pos + 1)
    }
    fn find_ws_end(&self, mut pos: usize) -> usize {
        while pos < self.s.len() {
            let c = self.s[pos] as u32;
            if c != R && c != N && c != F && c != SPACE && c != TAB {
                break;
            }
            pos += 1;
        }
        pos
    }
    fn skip_ws(&mut self) {
        self.pos = self.find_ws_end(self.pos);
    }
    fn substring_to_pos(&mut self, end: usize) -> String {
        let end = end.min(self.s.len());
        let start = self.pos.min(end);
        let out = String::from_utf16_lossy(&self.s[start..end]);
        self.pos = end;
        out
    }
    fn error<T>(&self, message: &str) -> Res<T> {
        Err(SyntaxError { message: message.to_string(), offset: self.pos })
    }
    fn eat(&mut self, code: u32) -> Res<()> {
        if self.char_code() != code {
            return self.error(&format!("Expect `{}`", char::from_u32(code).unwrap_or('\u{FFFD}')));
        }
        self.pos += 1;
        Ok(())
    }
    /// `peek()`: the character at the cursor, as a string, and a step past it.
    fn peek(&mut self) -> String {
        if self.pos < self.s.len() {
            let c = String::from_utf16_lossy(&self.s[self.pos..self.pos + 1]);
            self.pos += 1;
            c
        } else {
            String::new()
        }
    }
    fn scan_spaces(&mut self) -> String {
        let end = self.find_ws_end(self.pos);
        self.substring_to_pos(end)
    }
    fn scan_word(&mut self) -> Res<String> {
        let mut end = self.pos;
        while end < self.s.len() && Self::is_name_char_code(self.s[end] as u32) {
            end += 1;
        }
        if self.pos == end {
            return self.error("Expect a keyword");
        }
        Ok(self.substring_to_pos(end))
    }
    fn scan_number(&mut self) -> Res<String> {
        let mut end = self.pos;
        while end < self.s.len() && (48..=57).contains(&(self.s[end] as u32)) {
            end += 1;
        }
        if self.pos == end {
            return self.error("Expect a number");
        }
        Ok(self.substring_to_pos(end))
    }
    fn scan_string(&mut self) -> Res<String> {
        let end = self.s[(self.pos + 1).min(self.s.len())..].iter().position(|&c| c == 0x27).map(|i| i + self.pos + 1);
        match end {
            Some(end) => Ok(self.substring_to_pos(end + 1)),
            None => {
                self.pos = self.s.len();
                self.error("Expect an apostrophe")
            }
        }
    }
}

/// A token of a group being read: a term, or what sits between terms.
enum Tok {
    Term(Rc<SyntaxNode>),
    Combinator(Combinator),
    Spaces,
}

fn read_multiplier_range(sc: &mut Scanner) -> Res<(u32, u32)> {
    sc.eat(0x7B)?;
    sc.skip_ws();
    let min = sc.scan_number()?;
    sc.skip_ws();
    let mut max: Option<String> = None;
    if sc.char_code() == 0x2C {
        sc.pos += 1;
        sc.skip_ws();
        if sc.char_code() != 0x7D {
            max = Some(sc.scan_number()?);
            sc.skip_ws();
        }
    } else {
        max = Some(min.clone());
    }
    sc.eat(0x7D)?;
    let num = |s: &str| s.parse::<f64>().unwrap_or(0.0) as u32;
    Ok((num(&min), max.map_or(0, |m| num(&m))))
}

fn read_multiplier(sc: &mut Scanner) -> Res<Option<(bool, u32, u32)>> {
    let mut comma = false;
    let range = match sc.char_code() {
        0x2A => {
            sc.pos += 1;
            (0, 0)
        }
        0x2B => {
            sc.pos += 1;
            (1, 0)
        }
        0x3F => {
            sc.pos += 1;
            (0, 1)
        }
        0x23 => {
            sc.pos += 1;
            comma = true;
            if sc.char_code() == 0x7B {
                read_multiplier_range(sc)?
            } else if sc.char_code() == 0x3F {
                sc.pos += 1;
                (0, 0)
            } else {
                (1, 0)
            }
        }
        0x7B => read_multiplier_range(sc)?,
        _ => return Ok(None),
    };
    Ok(Some((comma, range.0, range.1)))
}

fn maybe_multiplied(sc: &mut Scanner, node: Rc<SyntaxNode>) -> Res<Rc<SyntaxNode>> {
    let Some((comma, min, max)) = read_multiplier(sc)? else { return Ok(node) };
    let multiplier = Rc::new(SyntaxNode::Multiplier { comma, min, max, term: node });
    if sc.char_code() == 0x23 && sc.char_code_at(sc.pos.wrapping_sub(1)) == 0x2B {
        return maybe_multiplied(sc, multiplier);
    }
    if sc.char_code() == 0x3F && sc.char_code_at(sc.pos.wrapping_sub(1)) == 0x7D {
        return maybe_multiplied(sc, multiplier);
    }
    Ok(multiplier)
}

fn maybe_token(sc: &mut Scanner) -> Res<Option<Tok>> {
    let ch = sc.peek();
    if ch.is_empty() {
        return Ok(None);
    }
    Ok(Some(Tok::Term(maybe_multiplied(sc, Rc::new(SyntaxNode::Token { value: ch }))?)))
}

fn read_property(sc: &mut Scanner) -> Res<Tok> {
    sc.eat(0x3C)?;
    sc.eat(0x27)?;
    let name = sc.scan_word()?;
    sc.eat(0x27)?;
    sc.eat(0x3E)?;
    Ok(Tok::Term(maybe_multiplied(sc, Rc::new(SyntaxNode::Property { name }))?))
}

fn read_type_range(sc: &mut Scanner) -> Res<Range> {
    let mut min: Option<Bound> = None;
    let mut max: Option<Bound> = None;
    let mut sign = 1.0;
    sc.eat(0x5B)?;
    if sc.char_code() == 0x2D {
        sc.peek();
        sign = -1.0;
    }
    let bound = |sc: &mut Scanner, sign: f64| -> Res<Bound> {
        let n = sign * sc.scan_number()?.parse::<f64>().unwrap_or(0.0);
        if Scanner::is_name_char_code(sc.char_code()) {
            let word = sc.scan_word()?;
            return Ok(Bound::Text(format!("{}{word}", crate::json::js_number_to_string(n))));
        }
        Ok(Bound::Number(n))
    };
    if sign == -1.0 && sc.char_code() == 8734 {
        sc.peek();
    } else {
        min = Some(bound(sc, sign)?);
    }
    sc.skip_ws();
    sc.eat(0x2C)?;
    sc.skip_ws();
    if sc.char_code() == 8734 {
        sc.peek();
    } else {
        sign = 1.0;
        if sc.char_code() == 0x2D {
            sc.peek();
            sign = -1.0;
        }
        max = Some(bound(sc, sign)?);
    }
    sc.eat(0x5D)?;
    Ok(Range { min, max })
}

fn read_type(sc: &mut Scanner) -> Res<Tok> {
    sc.eat(0x3C)?;
    let mut name = sc.scan_word()?;
    if name == "boolean-expr" {
        sc.eat(0x5B)?;
        let group = read_implicit_group(sc, Some(0x5D))?;
        sc.eat(0x5D)?;
        sc.eat(0x3E)?;
        let term = match &*group {
            SyntaxNode::Group { terms, .. } if terms.len() == 1 => terms[0].clone(),
            _ => group,
        };
        return Ok(Tok::Term(maybe_multiplied(sc, Rc::new(SyntaxNode::Boolean { term }))?));
    }
    if sc.char_code() == 0x28 && sc.next_char_code() == 0x29 {
        sc.pos += 2;
        name.push_str("()");
    }
    let mut opts = None;
    if sc.char_code_at(sc.find_ws_end(sc.pos)) == 0x5B {
        sc.skip_ws();
        opts = Some(read_type_range(sc)?);
    }
    sc.eat(0x3E)?;
    Ok(Tok::Term(maybe_multiplied(sc, Rc::new(SyntaxNode::Type { name, opts }))?))
}

fn read_keyword_or_function(sc: &mut Scanner) -> Res<Tok> {
    let name = sc.scan_word()?;
    if sc.char_code() == 0x28 {
        sc.pos += 1;
        return Ok(Tok::Term(Rc::new(SyntaxNode::Function { name })));
    }
    Ok(Tok::Term(maybe_multiplied(sc, Rc::new(SyntaxNode::Keyword { name }))?))
}

fn group(terms: Vec<Rc<SyntaxNode>>, combinator: Combinator) -> Rc<SyntaxNode> {
    Rc::new(SyntaxNode::Group { terms, combinator, disallow_empty: false, explicit: false })
}

/// `regroupTerms`: groups the terms by combinator, tightest first; the
/// combinator of the outermost group, if any.
fn regroup_terms(terms: &mut Vec<Tok>, seen: &[Combinator]) -> Option<Combinator> {
    let mut combinators: Vec<Combinator> = seen.to_vec();
    combinators.sort_by_key(|c| c.precedence());
    let mut last = None;
    let mut queue = combinators.into_iter().peekable();
    while let Some(combinator) = queue.next() {
        last = Some(combinator);
        let mut i: usize = 0;
        let mut subgroup_start: isize = 0;
        while i < terms.len() {
            if let Tok::Combinator(value) = terms[i] {
                if value == combinator {
                    if subgroup_start == -1 {
                        subgroup_start = i as isize - 1;
                    }
                    terms.remove(i);
                    continue;
                } else {
                    if subgroup_start != -1 && i as isize - subgroup_start > 1 {
                        let start = subgroup_start as usize;
                        let parts: Vec<Tok> = terms.drain(start..i).collect();
                        terms.insert(start, Tok::Term(group(term_nodes(parts), combinator)));
                        i = start + 1;
                    }
                    subgroup_start = -1;
                }
            }
            i += 1;
        }
        if subgroup_start != -1 && queue.peek().is_some() {
            let start = subgroup_start as usize;
            let parts: Vec<Tok> = terms.drain(start..i).collect();
            terms.insert(start, Tok::Term(group(term_nodes(parts), combinator)));
        }
    }
    last
}

fn term_nodes(parts: Vec<Tok>) -> Vec<Rc<SyntaxNode>> {
    parts
        .into_iter()
        .filter_map(|t| match t {
            Tok::Term(n) => Some(n),
            _ => None,
        })
        .collect()
}

fn read_implicit_group(sc: &mut Scanner, stop: Option<u32>) -> Res<Rc<SyntaxNode>> {
    let mut seen: Vec<Combinator> = Vec::new();
    let mut terms: Vec<Tok> = Vec::new();
    // None: no token yet; Some(true): the last was a combinator.
    let mut prev_is_combinator: Option<bool> = None;
    let mut prev_token_pos = sc.pos;
    let mut prev_is_function = false;
    let see = |seen: &mut Vec<Combinator>, c: Combinator| {
        if !seen.contains(&c) {
            seen.push(c);
        }
    };
    while Some(sc.char_code()) != stop {
        let mut token = if prev_is_function {
            Some(Tok::Term(read_implicit_group(sc, Some(0x29))?))
        } else {
            peek(sc)?
        };
        let Some(tok) = token.take() else { break };
        if let Tok::Spaces = tok {
            continue;
        }
        let mut tok = tok;
        if prev_is_function {
            let Tok::Term(g) = &tok else { unreachable!() };
            let SyntaxNode::Group { terms: inner, combinator, .. } = &**g else { unreachable!() };
            if inner.is_empty() {
                prev_is_function = false;
                continue;
            }
            if *combinator == Combinator::Juxtapose {
                let mut inner = inner.clone();
                while inner.len() > 1 {
                    see(&mut seen, Combinator::Juxtapose);
                    terms.push(Tok::Combinator(Combinator::Juxtapose));
                    terms.push(Tok::Term(inner.remove(0)));
                }
                tok = Tok::Term(inner.remove(0));
            }
        }
        match &tok {
            Tok::Combinator(c) => {
                if prev_is_combinator != Some(false) {
                    sc.pos = prev_token_pos;
                    return sc.error("Unexpected combinator");
                }
                see(&mut seen, *c);
            }
            _ => {
                if prev_is_combinator == Some(false) {
                    see(&mut seen, Combinator::Juxtapose);
                    terms.push(Tok::Combinator(Combinator::Juxtapose));
                }
            }
        }
        prev_is_combinator = Some(matches!(tok, Tok::Combinator(_)));
        prev_is_function = matches!(&tok, Tok::Term(n) if matches!(**n, SyntaxNode::Function { .. }));
        terms.push(tok);
        prev_token_pos = sc.pos;
    }
    if prev_is_combinator == Some(true) {
        sc.pos = sc.pos.wrapping_sub(prev_token_pos);
        return sc.error("Unexpected combinator");
    }
    let combinator = regroup_terms(&mut terms, &seen).unwrap_or(Combinator::Juxtapose);
    Ok(group(term_nodes(terms), combinator))
}

fn read_group(sc: &mut Scanner) -> Res<Rc<SyntaxNode>> {
    sc.eat(0x5B)?;
    let g = read_implicit_group(sc, Some(0x5D))?;
    sc.eat(0x5D)?;
    let SyntaxNode::Group { terms, combinator, .. } = &*g else { unreachable!() };
    let mut disallow_empty = false;
    if sc.char_code() == 0x21 {
        sc.pos += 1;
        disallow_empty = true;
    }
    Ok(Rc::new(SyntaxNode::Group { terms: terms.clone(), combinator: *combinator, disallow_empty, explicit: true }))
}

fn peek(sc: &mut Scanner) -> Res<Option<Tok>> {
    let code = sc.char_code();
    Ok(match code {
        0x5D => None,
        0x5B => {
            let g = read_group(sc)?;
            Some(Tok::Term(maybe_multiplied(sc, g)?))
        }
        0x3C => Some(if sc.next_char_code() == 0x27 { read_property(sc)? } else { read_type(sc)? }),
        0x7C => {
            let two = sc.next_char_code() == 0x7C;
            sc.pos += if two { 2 } else { 1 };
            Some(Tok::Combinator(if two { Combinator::Any } else { Combinator::One }))
        }
        0x26 => {
            sc.pos += 1;
            sc.eat(0x26)?;
            Some(Tok::Combinator(Combinator::All))
        }
        0x2C => {
            sc.pos += 1;
            Some(Tok::Term(Rc::new(SyntaxNode::Comma)))
        }
        0x27 => {
            let value = sc.scan_string()?;
            Some(Tok::Term(maybe_multiplied(sc, Rc::new(SyntaxNode::String { value }))?))
        }
        SPACE | TAB | N | R | F => {
            sc.scan_spaces();
            Some(Tok::Spaces)
        }
        0x40 => {
            if Scanner::is_name_char_code(sc.next_char_code()) {
                sc.pos += 1;
                let name = sc.scan_word()?;
                Some(Tok::Term(Rc::new(SyntaxNode::AtKeyword { name })))
            } else {
                maybe_token(sc)?
            }
        }
        0x2A | 0x2B | 0x3F | 0x23 | 0x21 => None,
        0x7B => {
            let next = sc.next_char_code();
            if !(48..=57).contains(&next) {
                maybe_token(sc)?
            } else {
                None
            }
        }
        _ => {
            if Scanner::is_name_char_code(code) {
                Some(read_keyword_or_function(sc)?)
            } else {
                maybe_token(sc)?
            }
        }
    })
}

/// `definitionSyntax.parse(source)`.
pub fn parse(source: &str) -> Result<Rc<SyntaxNode>, SyntaxError> {
    let units: Vec<u16> = source.encode_utf16().collect();
    let mut sc = Scanner { s: &units, pos: 0 };
    let result = read_implicit_group(&mut sc, None)?;
    if sc.pos != units.len() {
        return sc.error("Unexpected input");
    }
    if let SyntaxNode::Group { terms, .. } = &*result {
        if terms.len() == 1 && matches!(*terms[0], SyntaxNode::Group { .. }) {
            return Ok(terms[0].clone());
        }
    }
    Ok(result)
}

fn generate_multiplier(comma: bool, min: u32, max: u32) -> String {
    match (min, max) {
        (0, 0) => return if comma { "#?" } else { "*" }.to_string(),
        (0, 1) => return "?".to_string(),
        (1, 0) => return if comma { "#" } else { "+" }.to_string(),
        (1, 1) => return String::new(),
        _ => {}
    }
    let range = if min == max {
        format!("{{{min}}}")
    } else {
        format!("{{{min},{}}}", if max != 0 { max.to_string() } else { String::new() })
    };
    format!("{}{range}", if comma { "#" } else { "" })
}

/// `definitionSyntax.generate(node, {forceBraces, compact})`.
pub fn generate_with(node: &SyntaxNode, force_braces: bool, compact: bool) -> String {
    match node {
        SyntaxNode::Group { terms, combinator, disallow_empty, explicit } => {
            let c = combinator.as_str();
            let joiner = if *combinator == Combinator::Juxtapose || compact { c.to_string() } else { format!(" {c} ") };
            let result: Vec<String> = terms.iter().map(|t| generate_with(t, force_braces, compact)).collect();
            let result = result.join(&joiner);
            let mut out = if *explicit || force_braces {
                format!("{}{result}{}", if compact || result.starts_with(',') { "[" } else { "[ " }, if compact { "]" } else { " ]" })
            } else {
                result
            };
            if *disallow_empty {
                out.push('!');
            }
            out
        }
        SyntaxNode::Multiplier { comma, min, max, term } => generate_with(term, force_braces, compact) + &generate_multiplier(*comma, *min, *max),
        SyntaxNode::Boolean { term } => format!("<boolean-expr[{}]>", generate_with(term, force_braces, compact)),
        SyntaxNode::Type { name, opts } => {
            let opts = opts.as_ref().map_or(String::new(), |r| {
                format!(
                    " [{},{}]",
                    r.min.as_ref().map_or("-∞".to_string(), |b| b.to_js_string()),
                    r.max.as_ref().map_or("∞".to_string(), |b| b.to_js_string())
                )
            });
            format!("<{name}{opts}>")
        }
        SyntaxNode::Property { name } => format!("<'{name}'>"),
        SyntaxNode::Keyword { name } => name.clone(),
        SyntaxNode::AtKeyword { name } => format!("@{name}"),
        SyntaxNode::Function { name } => format!("{name}("),
        SyntaxNode::String { value } | SyntaxNode::Token { value } => value.clone(),
        SyntaxNode::Comma => ",".to_string(),
    }
}

/// `definitionSyntax.generate(node)`.
pub fn generate(node: &SyntaxNode) -> String {
    generate_with(node, false, false)
}

/// `definitionSyntax.walk(node, enter)`: each node, parents first.
pub fn walk<'a>(node: &'a SyntaxNode, enter: &mut dyn FnMut(&'a SyntaxNode)) {
    enter(node);
    match node {
        SyntaxNode::Group { terms, .. } => {
            for t in terms {
                walk(t, enter);
            }
        }
        SyntaxNode::Multiplier { term, .. } | SyntaxNode::Boolean { term } => walk(term, enter),
        _ => {}
    }
}

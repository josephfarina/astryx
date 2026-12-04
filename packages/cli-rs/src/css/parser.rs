//! css-tree's parser (`lib/parser`, `lib/syntax/node`, `scope`, `atrule`,
//! `pseudo`), as `parse(css, {parseValue: false, parseCustomProperty:
//! false})` reads a stylesheet: the token stream, every node a stylesheet,
//! a selector or an at-rule prelude can hold, and the fallback to `Raw` a
//! parse error takes. Locations are not kept.

use super::tokenizer::{self as t, at, cmp_char, cmp_str};

/// Where a node sits in its source: `loc.start` and `loc.end`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pos {
    pub offset: usize,
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loc {
    pub start: Pos,
    pub end: Pos,
}

/// A css-tree AST node: its kind and, when parsed with positions, its `loc`.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    pub loc: Option<Loc>,
}

impl From<NodeKind> for Node {
    fn from(kind: NodeKind) -> Node {
        Node { kind, loc: None }
    }
}

impl std::ops::Deref for Node {
    type Target = NodeKind;
    fn deref(&self) -> &NodeKind {
        &self.kind
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    /// A value (`parse(css, {context: 'value'})`).
    Value(Vec<Node>),
    WhiteSpace(String),
    StyleSheet(Vec<Node>),
    Comment(String),
    Cdo,
    Cdc,
    Atrule { name: String, prelude: Option<Box<Node>>, block: Option<Box<Node>> },
    AtrulePrelude(Vec<Node>),
    Rule { prelude: Box<Node>, block: Box<Node> },
    SelectorList(Vec<Node>),
    Selector(Vec<Node>),
    Block(Vec<Node>),
    /// `important`: None for false, else the word after `!`.
    Declaration { important: Option<String>, property: String, value: Box<Node> },
    Raw(String),
    TypeSelector(String),
    IdSelector(String),
    ClassSelector(String),
    AttributeSelector { name: String, matcher: Option<String>, value: Option<Box<Node>>, flags: Option<String> },
    PseudoClassSelector { name: String, children: Option<Vec<Node>> },
    PseudoElementSelector { name: String, children: Option<Vec<Node>> },
    Combinator(String),
    NestingSelector,
    Percentage(String),
    Nth { nth: Box<Node>, selector: Option<Box<Node>> },
    AnPlusB { a: Option<String>, b: Option<String> },
    Identifier(String),
    Str(String),
    Operator(String),
    MediaQueryList(Vec<Node>),
    MediaQuery { modifier: Option<String>, media_type: Option<String>, condition: Option<Box<Node>> },
    Condition { kind: String, children: Vec<Node> },
    Feature { name: String, value: Option<Box<Node>> },
    FeatureRange { left: Box<Node>, left_comparison: String, middle: Box<Node>, right_comparison: Option<String>, right: Option<Box<Node>> },
    FeatureFunction { feature: String, value: Box<Node> },
    GeneralEnclosed { function: Option<String>, children: Vec<Node> },
    SupportsDeclaration(Box<Node>),
    Scope { root: Option<Box<Node>>, limit: Option<Box<Node>> },
    LayerList(Vec<Node>),
    Layer(String),
    Function { name: String, children: Vec<Node> },
    Parentheses(Vec<Node>),
    Brackets(Vec<Node>),
    Hash(String),
    Dimension { value: String, unit: String },
    Number(String),
    Url(String),
    UnicodeRange(String),
    Ratio { left: Box<Node>, right: Option<Box<Node>> },
}

impl NodeKind {
    pub fn children(&self) -> Option<&Vec<Node>> {
        match self {
            NodeKind::Value(c)
            | NodeKind::StyleSheet(c)
            | NodeKind::AtrulePrelude(c)
            | NodeKind::SelectorList(c)
            | NodeKind::Selector(c)
            | NodeKind::Block(c)
            | NodeKind::MediaQueryList(c)
            | NodeKind::LayerList(c)
            | NodeKind::Parentheses(c)
            | NodeKind::Brackets(c) => Some(c),
            NodeKind::Condition { children, .. } | NodeKind::GeneralEnclosed { children, .. } | NodeKind::Function { children, .. } => Some(children),
            NodeKind::PseudoClassSelector { children, .. } | NodeKind::PseudoElementSelector { children, .. } => children.as_ref(),
            _ => None,
        }
    }
}

/// A parse error: css-tree throws, and the nearest `parseWithFallback`
/// takes its fallback.
pub struct ParseError;
type R<T> = Result<T, ParseError>;

/// Where a `Raw` stops (`consumeUntil…`).
#[derive(Clone, Copy)]
enum Until {
    BalanceEnd,
    LeftCurlyBracket,
    LeftCurlyBracketOrSemicolon,
    ExclamationMarkOrSemicolon,
    SemicolonIncluded,
}

impl Until {
    fn stop(self, code: Option<u32>) -> u8 {
        let Some(c) = code else { return 0 };
        match self {
            Until::BalanceEnd => 0,
            Until::LeftCurlyBracket => (c == 0x7B) as u8,
            Until::LeftCurlyBracketOrSemicolon => (c == 0x7B || c == 0x3B) as u8,
            Until::ExclamationMarkOrSemicolon => (c == 0x21 || c == 0x3B) as u8,
            Until::SemicolonIncluded => {
                if c == 0x3B {
                    2
                } else {
                    0
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    Selector,
    Value,
    AtrulePrelude,
}

fn balance_pair(ty: u8) -> u8 {
    match ty {
        t::FUNCTION | t::LEFT_PARENTHESIS => t::RIGHT_PARENTHESIS,
        t::LEFT_SQUARE_BRACKET => t::RIGHT_SQUARE_BRACKET,
        t::LEFT_CURLY_BRACKET => t::RIGHT_CURLY_BRACKET,
        _ => 0,
    }
}

fn is_opener(ty: u8) -> bool {
    matches!(ty, t::FUNCTION | t::LEFT_PARENTHESIS | t::LEFT_SQUARE_BRACKET | t::LEFT_CURLY_BRACKET)
}

pub struct Parser {
    s: Vec<u16>,
    types: Vec<u8>,
    ends: Vec<usize>,
    balance: Vec<usize>,
    token_count: usize,
    first_char_offset: usize,
    eof: bool,
    token_index: isize,
    token_type: u8,
    token_start: usize,
    token_end: usize,
    /// `positions`: each node gets its `loc`, from these line and column
    /// tables (`OffsetToLocation`), one entry per offset and one past the end.
    positions: bool,
    lines: Vec<usize>,
    columns: Vec<usize>,
}

/// `cssTree.parse(css, {parseValue: false, parseCustomProperty: false})`.
pub fn parse_stylesheet(css: &str) -> Node {
    let mut p = Parser::new(css);
    p.style_sheet()
}

/// `cssTree.parse(css, {context: 'value', positions})`: a `Value` node, or
/// the error css-tree throws.
pub fn parse_value(css: &str, positions: bool) -> Result<Node, ParseError> {
    let mut p = Parser::new(css);
    if positions {
        p.positions = true;
        p.compute_lines_and_columns();
    }
    let start = p.token_start;
    let children = p.read_sequence(Scope::Value)?;
    let node = Node { kind: NodeKind::Value(children), loc: p.loc(start, p.token_start) };
    if !p.eof {
        return Err(ParseError);
    }
    Ok(node)
}

/// `cssTree.parse(css, {context: 'selectorList', positions})`: a
/// `SelectorList` node, or the error css-tree throws.
pub fn parse_selector_list(css: &str, positions: bool) -> Result<Node, ParseError> {
    let mut p = Parser::new(css);
    if positions {
        p.positions = true;
        p.compute_lines_and_columns();
    }
    let node = p.selector_list()?;
    if !p.eof {
        return Err(ParseError);
    }
    Ok(node)
}

impl Parser {
    fn new(css: &str) -> Parser {
        let s: Vec<u16> = css.encode_utf16().collect();
        let len = s.len();
        let mut types: Vec<u8> = Vec::new();
        let mut ends: Vec<usize> = Vec::new();
        let mut balance: Vec<usize> = vec![0; len + 2];
        let mut first: Option<usize> = None;
        let mut balance_close_type: u8 = 0;
        let mut balance_start: usize = len;
        // The type css-tree reads at a balance start past the last token
        // (`offsetAndType[source.length]`): an EOF token, or nothing.
        let type_at = |types: &Vec<u8>, i: usize| -> u8 { types.get(i).copied().unwrap_or(0) };
        t::tokenize(&s, |ty, start, end| {
            let index = types.len();
            types.push(ty);
            ends.push(end);
            if first.is_none() {
                first = Some(start);
            }
            balance[index] = balance_start;
            if ty == balance_close_type {
                let prev = balance[balance_start];
                balance[balance_start] = index;
                balance_start = prev;
                balance_close_type = balance_pair(type_at(&types, prev));
            } else if is_opener(ty) {
                balance_start = index;
                balance_close_type = balance_pair(ty);
            }
        });
        let count = types.len();
        balance[count] = count;
        for i in 0..count {
            let bs = balance[i];
            if bs <= i {
                let be = balance[bs];
                if be != i {
                    balance[i] = be;
                }
            } else if bs > count {
                balance[i] = count;
            }
        }
        let mut p = Parser {
            s,
            types,
            ends,
            balance,
            token_count: count,
            first_char_offset: first.unwrap_or(0),
            eof: false,
            token_index: -1,
            token_type: 0,
            token_start: 0,
            token_end: 0,
            positions: false,
            lines: Vec::new(),
            columns: Vec::new(),
        };
        p.token_start = p.first_char_offset;
        p.token_end = p.first_char_offset;
        p.next();
        p
    }

    /// `computeLinesAndColumns`: lines and columns count from 1; `\r\n`
    /// is one line break; a byte order mark has no place of its own.
    fn compute_lines_and_columns(&mut self) {
        let len = self.s.len();
        let start = if len > 0 && (self.s[0] == 0xFEFF || self.s[0] == 0xFFFE) { 1 } else { 0 };
        let mut lines = vec![1; len + 1];
        let mut columns = vec![1; len + 1];
        let (mut line, mut column) = (1, 1);
        let mut i = start;
        while i < len {
            let code = self.s[i];
            lines[i] = line;
            columns[i] = column;
            column += 1;
            if code == 0x0A || code == 0x0D || code == 0x0C {
                if code == 0x0D && i + 1 < len && self.s[i + 1] == 0x0A {
                    i += 1;
                    lines[i] = line;
                    columns[i] = column;
                }
                line += 1;
                column = 1;
            }
            i += 1;
        }
        lines[len] = line;
        columns[len] = column;
        self.lines = lines;
        self.columns = columns;
    }

    /// `getLocation(start, end)`: null unless positions are on.
    fn loc(&self, start: usize, end: usize) -> Option<Loc> {
        if !self.positions {
            return None;
        }
        let pos = |o: usize| Pos { offset: o, line: self.lines[o], column: self.columns[o] };
        Some(Loc { start: pos(start), end: pos(end) })
    }

    fn located(&self, kind: NodeKind, start: usize, end: usize) -> Node {
        Node { kind, loc: self.loc(start, end) }
    }

    // --- TokenStream ---

    fn end_of(&self, i: isize) -> usize {
        if i < 0 {
            0
        } else if (i as usize) < self.token_count {
            self.ends[i as usize]
        } else {
            self.s.len()
        }
    }

    fn type_of(&self, i: isize) -> u8 {
        if i < 0 || i as usize >= self.token_count {
            t::EOF
        } else {
            self.types[i as usize]
        }
    }

    fn lookup_type(&self, offset: isize) -> u8 {
        let i = offset + self.token_index;
        if i < self.token_count as isize {
            self.type_of(i)
        } else {
            t::EOF
        }
    }

    fn lookup_type_non_sc(&self, mut idx: usize) -> u8 {
        let mut o = self.token_index.max(0) as usize;
        while o < self.token_count {
            let ty = self.types[o];
            if ty != t::WHITE_SPACE && ty != t::COMMENT {
                if idx == 0 {
                    return ty;
                }
                idx -= 1;
            }
            o += 1;
        }
        t::EOF
    }

    fn lookup_offset(&self, offset: isize) -> usize {
        let i = offset + self.token_index;
        if i < self.token_count as isize {
            self.end_of(i - 1)
        } else {
            self.s.len()
        }
    }

    fn lookup_offset_non_sc(&self, mut idx: usize) -> isize {
        let mut o = self.token_index.max(0) as usize;
        while o < self.token_count {
            let ty = self.types[o];
            if ty != t::WHITE_SPACE && ty != t::COMMENT {
                if idx == 0 {
                    return o as isize - self.token_index;
                }
                idx -= 1;
            }
            o += 1;
        }
        0
    }

    fn lookup_value(&self, offset: isize, reference: &str) -> bool {
        let i = offset + self.token_index;
        if i < self.token_count as isize {
            cmp_str(&self.s, self.end_of(i - 1), self.end_of(i), reference)
        } else {
            false
        }
    }

    fn get_token_start(&self, i: isize) -> usize {
        if i == self.token_index {
            return self.token_start;
        }
        if i > 0 {
            return if (i as usize) < self.token_count { self.ends[i as usize - 1] } else { self.s.len() };
        }
        self.first_char_offset
    }

    fn is_balance_edge(&self, i: isize) -> bool {
        (self.balance[self.token_index.max(0) as usize] as isize) < i
    }

    fn is_delim(&self, code: u32) -> bool {
        self.token_type == t::DELIM && at(&self.s, self.token_start) == code
    }

    fn is_delim_at(&self, code: u32, offset: isize) -> bool {
        if offset == 0 {
            return self.is_delim(code);
        }
        self.lookup_type(offset) == t::DELIM && self.s.get(self.lookup_offset(offset)).map(|&c| c as u32) == Some(code)
    }

    fn skip(&mut self, n: isize) {
        let next = self.token_index + n;
        if next < self.token_count as isize {
            self.token_index = next;
            self.token_start = self.end_of(next - 1);
            self.token_type = self.types[next as usize];
            self.token_end = self.ends[next as usize];
        } else {
            self.token_index = self.token_count as isize;
            self.next();
        }
    }

    fn next(&mut self) {
        let next = self.token_index + 1;
        if next < self.token_count as isize {
            self.token_index = next;
            self.token_start = self.token_end;
            self.token_type = self.types[next as usize];
            self.token_end = self.ends[next as usize];
        } else {
            self.eof = true;
            self.token_index = self.token_count as isize;
            self.token_type = t::EOF;
            self.token_start = self.s.len();
            self.token_end = self.s.len();
        }
    }

    fn skip_sc(&mut self) {
        while self.token_type == t::WHITE_SPACE || self.token_type == t::COMMENT {
            self.next();
        }
    }

    fn skip_until_balanced(&mut self, start_token: isize, until: Until) {
        let mut cursor = start_token.max(0) as usize;
        while cursor < self.token_count {
            let balance_end = self.balance[cursor];
            if (balance_end as isize) < start_token {
                break;
            }
            let offset = if cursor > 0 { self.ends[cursor - 1] } else { self.first_char_offset };
            match until.stop(self.s.get(offset).map(|&c| c as u32)) {
                1 => break,
                2 => {
                    cursor += 1;
                    break;
                }
                _ => {
                    if is_opener(self.types[cursor]) {
                        cursor = balance_end;
                    }
                }
            }
            cursor += 1;
        }
        self.skip(cursor as isize - self.token_index);
    }

    // --- parser helpers ---

    fn text(&self, start: usize, end: usize) -> String {
        let end = end.min(self.s.len());
        if start >= end {
            return String::new();
        }
        String::from_utf16_lossy(&self.s[start..end])
    }

    fn substr_to_cursor(&self, start: usize) -> String {
        self.text(start, self.token_start)
    }

    fn char_code_at(&self, offset: usize) -> u32 {
        at(&self.s, offset)
    }

    fn lookup_non_ws_type(&self, mut offset: isize) -> u8 {
        loop {
            let ty = self.lookup_type(offset);
            offset += 1;
            if ty != t::WHITE_SPACE && ty != t::COMMENT {
                return ty;
            }
            if ty == t::EOF {
                return t::EOF;
            }
        }
    }

    fn eat(&mut self, ty: u8) -> R<()> {
        if self.token_type != ty {
            if ty == t::HASH && self.is_delim(0x23) {
                self.next();
            }
            return Err(ParseError);
        }
        self.next();
        Ok(())
    }

    fn eat_ident(&mut self, name: &str) -> R<()> {
        if self.token_type != t::IDENT || !self.lookup_value(0, name) {
            return Err(ParseError);
        }
        self.next();
        Ok(())
    }

    fn eat_delim(&mut self, code: u32) -> R<()> {
        if !self.is_delim(code) {
            return Err(ParseError);
        }
        self.next();
        Ok(())
    }

    fn consume(&mut self, ty: u8) -> R<String> {
        let start = self.token_start;
        self.eat(ty)?;
        Ok(self.substr_to_cursor(start))
    }

    fn consume_function_name(&mut self) -> R<String> {
        let name = self.text(self.token_start, self.token_end.saturating_sub(1));
        self.eat(t::FUNCTION)?;
        Ok(name)
    }

    fn consume_number(&mut self, ty: u8) -> R<String> {
        let number = self.text(self.token_start, t::consume_number(&self.s, self.token_start));
        self.eat(ty)?;
        Ok(number)
    }

    fn with_fallback<T>(&mut self, consumer: impl FnOnce(&mut Self) -> R<T>, fallback: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let start = self.token_index;
        match consumer(self) {
            Ok(n) => Ok(n),
            Err(_) => {
                let back = start - self.token_index;
                self.skip(back);
                fallback(self)
            }
        }
    }

    // --- nodes ---

    fn style_sheet(&mut self) -> Node {
        let mut children = Vec::new();
        while !self.eof {
            let child = match self.token_type {
                t::WHITE_SPACE => {
                    self.next();
                    continue;
                }
                t::COMMENT => {
                    if self.char_code_at(self.token_start + 2) != 0x21 {
                        self.next();
                        continue;
                    }
                    self.comment()
                }
                t::CDO => {
                    self.next();
                    Ok(NodeKind::Cdo.into())
                }
                t::CDC => {
                    self.next();
                    Ok(NodeKind::Cdc.into())
                }
                t::AT_KEYWORD => self.with_fallback(|p| p.atrule(false), |p| p.raw(Until::BalanceEnd, false)),
                _ => self.with_fallback(|p| p.rule(), |p| p.raw(Until::BalanceEnd, false)),
            };
            match child {
                Ok(c) => children.push(c),
                // A fallback that fails ends the parse; css-tree throws.
                Err(_) => break,
            }
        }
        Node::from(NodeKind::StyleSheet(children))
    }

    fn comment(&mut self) -> R<Node> {
        let start = self.token_start;
        let mut end = self.token_end;
        self.eat(t::COMMENT)?;
        if end - start + 2 >= 2 && self.char_code_at(end.wrapping_sub(2)) == 0x2A && self.char_code_at(end.wrapping_sub(1)) == 0x2F {
            end -= 2;
        }
        Ok(Node::from(NodeKind::Comment(self.text(start + 2, end))))
    }

    fn raw(&mut self, until: Until, exclude_white_space: bool) -> R<Node> {
        let start = self.get_token_start(self.token_index);
        self.skip_until_balanced(self.token_index, until);
        let end = if exclude_white_space && self.token_start > start {
            if self.token_index > 0 && self.lookup_type(-1) == t::WHITE_SPACE {
                if self.token_index > 1 {
                    self.get_token_start(self.token_index - 1)
                } else {
                    self.first_char_offset
                }
            } else {
                self.token_start
            }
        } else {
            self.token_start
        };
        Ok(self.located(NodeKind::Raw(self.text(start, end)), start, end))
    }

    fn atrule(&mut self, is_declaration: bool) -> R<Node> {
        let start = self.token_start;
        self.eat(t::AT_KEYWORD)?;
        let name = self.substr_to_cursor(start + 1);
        let lower = name.to_lowercase();
        let mut prelude = None;
        let mut block = None;
        self.skip_sc();
        if !self.eof && self.token_type != t::LEFT_CURLY_BRACKET && self.token_type != t::SEMICOLON {
            let n = name.clone();
            prelude = Some(Box::new(self.with_fallback(|p| p.atrule_prelude(&n, is_declaration), |p| p.raw(Until::LeftCurlyBracketOrSemicolon, true))?));
            self.skip_sc();
        }
        match self.token_type {
            t::SEMICOLON => self.next(),
            t::LEFT_CURLY_BRACKET => {
                block = Some(Box::new(match lower.as_str() {
                    "container" | "media" | "scope" | "starting-style" | "supports" => self.block(is_declaration)?,
                    "font-face" | "nest" | "page" => self.block(true)?,
                    "layer" => self.block(false)?,
                    _ => {
                        let decl = self.is_declaration_block_atrule();
                        self.block(decl)?
                    }
                }));
            }
            _ => {}
        }
        Ok(Node::from(NodeKind::Atrule { name, prelude, block }))
    }

    fn is_declaration_block_atrule(&self) -> bool {
        let mut offset = 1;
        loop {
            let ty = self.lookup_type(offset);
            if ty == t::EOF {
                return false;
            }
            if ty == t::RIGHT_CURLY_BRACKET {
                return true;
            }
            if ty == t::LEFT_CURLY_BRACKET || ty == t::AT_KEYWORD {
                return false;
            }
            offset += 1;
        }
    }

    fn atrule_prelude(&mut self, name: &str, _is_declaration: bool) -> R<Node> {
        let lower = name.to_lowercase();
        self.skip_sc();
        let children = match lower.as_str() {
            "container" => {
                let mut c = Vec::new();
                if self.token_type == t::IDENT {
                    let n = self.text(self.token_start, self.token_end).to_lowercase();
                    if !matches!(n.as_str(), "none" | "and" | "not" | "or") {
                        c.push(self.identifier()?);
                    }
                }
                c.push(self.condition("container")?);
                c
            }
            "import" => self.import_prelude()?,
            "layer" => vec![self.layer_list()?],
            "media" => vec![self.media_query_list()?],
            "nest" | "page" => vec![self.selector_list()?],
            "scope" => vec![self.scope()?],
            "supports" => vec![self.condition("supports")?],
            _ => self.read_sequence(Scope::AtrulePrelude)?,
        };
        self.skip_sc();
        if !self.eof && self.token_type != t::LEFT_CURLY_BRACKET && self.token_type != t::SEMICOLON {
            return Err(ParseError);
        }
        Ok(Node::from(NodeKind::AtrulePrelude(children)))
    }

    fn import_prelude(&mut self) -> R<Vec<Node>> {
        let mut c = Vec::new();
        match self.token_type {
            t::STRING => c.push(self.string()?),
            t::URL | t::FUNCTION => c.push(self.url()?),
            _ => return Err(ParseError),
        }
        self.skip_sc();
        if self.token_type == t::IDENT && cmp_str(&self.s, self.token_start, self.token_end, "layer") {
            c.push(self.identifier()?);
        } else if self.token_type == t::FUNCTION && cmp_str(&self.s, self.token_start, self.token_end, "layer(") {
            c.push(self.import_function()?);
        }
        self.skip_sc();
        if self.token_type == t::FUNCTION && cmp_str(&self.s, self.token_start, self.token_end, "supports(") {
            c.push(self.import_function()?);
        }
        if self.lookup_non_ws_type(0) == t::IDENT || self.lookup_non_ws_type(0) == t::LEFT_PARENTHESIS {
            c.push(self.media_query_list()?);
        }
        Ok(c)
    }

    /// `Function(null, parseFunctions)` of `@import`: `layer(…)` or `supports(…)`.
    fn import_function(&mut self) -> R<Node> {
        let name = self.consume_function_name()?;
        let lower = name.to_lowercase();
        // `try { parse } finally { skipSC; ")" must follow }`, else `Raw(null, true)`.
        fn guarded(p: &mut Parser, parse: impl FnOnce(&mut Parser) -> R<Node>, fallback: impl FnOnce(&mut Parser) -> R<Node>) -> R<Node> {
            p.with_fallback(
                |p| {
                    let r = parse(p);
                    p.skip_sc();
                    if p.lookup_non_ws_type(0) != t::RIGHT_PARENTHESIS {
                        return Err(ParseError);
                    }
                    r
                },
                fallback,
            )
        }
        let mut children = Vec::new();
        if lower == "layer" {
            self.skip_sc();
            let node = guarded(self, |p| p.layer(), |p| p.raw(Until::BalanceEnd, true))?;
            if !matches!(&node.kind, NodeKind::Raw(v) if v.is_empty()) {
                children.push(node);
            }
        } else {
            self.skip_sc();
            let node = guarded(
                self,
                |p| p.declaration(),
                |p| guarded(p, |p| p.condition("supports"), |p| p.raw(Until::BalanceEnd, true)),
            )?;
            if !matches!(&node.kind, NodeKind::Raw(v) if v.is_empty()) {
                children.push(node);
            }
        }
        if !self.eof {
            self.eat(t::RIGHT_PARENTHESIS)?;
        }
        Ok(Node::from(NodeKind::Function { name, children }))
    }

    fn rule(&mut self) -> R<Node> {
        let prelude = self.with_fallback(
            |p| {
                let prelude = p.selector_list()?;
                if !p.eof && p.token_type != t::LEFT_CURLY_BRACKET {
                    return Err(ParseError);
                }
                Ok(prelude)
            },
            |p| p.raw(Until::LeftCurlyBracket, true),
        )?;
        let block = self.block(true)?;
        Ok(Node::from(NodeKind::Rule { prelude: Box::new(prelude), block: Box::new(block) }))
    }

    fn block(&mut self, is_style_block: bool) -> R<Node> {
        let mut children = Vec::new();
        self.eat(t::LEFT_CURLY_BRACKET)?;
        while !self.eof {
            match self.token_type {
                t::RIGHT_CURLY_BRACKET => break,
                t::WHITE_SPACE | t::COMMENT => self.next(),
                t::AT_KEYWORD => {
                    let n = self.with_fallback(|p| p.atrule(is_style_block), |p| p.raw(Until::BalanceEnd, true))?;
                    children.push(n);
                }
                _ => {
                    if !is_style_block || self.is_delim(0x26) {
                        let n = self.with_fallback(|p| p.rule(), |p| p.raw(Until::BalanceEnd, true))?;
                        children.push(n);
                    } else if self.token_type == t::SEMICOLON {
                        children.push(self.raw(Until::SemicolonIncluded, true)?);
                    } else {
                        let n = self.with_fallback(|p| p.declaration(), |p| p.raw(Until::SemicolonIncluded, true))?;
                        if self.token_type == t::SEMICOLON {
                            self.next();
                        }
                        children.push(n);
                    }
                }
            }
        }
        if !self.eof {
            self.eat(t::RIGHT_CURLY_BRACKET)?;
        }
        Ok(Node::from(NodeKind::Block(children)))
    }

    fn declaration(&mut self) -> R<Node> {
        let start_token = self.token_index;
        let property = self.read_property()?;
        let custom = property.encode_utf16().count() >= 2 && property.starts_with("--");
        let mut important = None;
        self.skip_sc();
        self.eat(t::COLON)?;
        if !custom {
            self.skip_sc();
        }
        // parseValue and parseCustomProperty are off: every value is Raw.
        let value = self.raw(Until::ExclamationMarkOrSemicolon, !custom)?;
        if self.is_delim(0x21) {
            self.eat(t::DELIM)?;
            self.skip_sc();
            important = Some(self.consume(t::IDENT)?);
            self.skip_sc();
        }
        if !self.eof && self.token_type != t::SEMICOLON && !self.is_balance_edge(start_token) {
            return Err(ParseError);
        }
        Ok(Node::from(NodeKind::Declaration { important, property, value: Box::new(value) }))
    }

    fn read_property(&mut self) -> R<String> {
        let start = self.token_start;
        if self.token_type == t::DELIM {
            match self.char_code_at(self.token_start) {
                0x2A | 0x24 | 0x2B | 0x23 | 0x26 => self.next(),
                0x2F => {
                    self.next();
                    if self.is_delim(0x2F) {
                        self.next();
                    }
                }
                _ => {}
            }
        }
        if self.token_type == t::HASH {
            self.eat(t::HASH)?;
        } else {
            self.eat(t::IDENT)?;
        }
        Ok(self.substr_to_cursor(start))
    }

    // --- sequences ---

    fn read_sequence(&mut self, scope: Scope) -> R<Vec<Node>> {
        let mut children: Vec<Node> = Vec::new();
        let mut space = false;
        while !self.eof {
            match self.token_type {
                t::COMMENT => {
                    self.next();
                    continue;
                }
                t::WHITE_SPACE => {
                    space = true;
                    self.next();
                    continue;
                }
                _ => {}
            }
            let child = match scope {
                Scope::Selector => self.selector_node()?,
                Scope::Value | Scope::AtrulePrelude => self.default_node(scope)?,
            };
            let Some(mut child) = child else { break };
            if space {
                on_white_space(scope, Some(&mut child), &mut children);
                space = false;
            }
            children.push(child);
        }
        if space {
            on_white_space(scope, None, &mut children);
        }
        Ok(children)
    }

    fn selector_node(&mut self) -> R<Option<Node>> {
        Ok(Some(match self.token_type {
            t::LEFT_SQUARE_BRACKET => self.attribute_selector()?,
            t::HASH => self.id_selector()?,
            t::COLON => {
                if self.lookup_type(1) == t::COLON {
                    self.pseudo_selector(true)?
                } else {
                    self.pseudo_selector(false)?
                }
            }
            t::IDENT => self.type_selector()?,
            t::NUMBER | t::PERCENTAGE => Node::from(NodeKind::Percentage(self.consume_number(t::PERCENTAGE)?)),
            t::DIMENSION => {
                if self.char_code_at(self.token_start) == 0x2E {
                    return Err(ParseError);
                }
                return Ok(None);
            }
            t::DELIM => match self.char_code_at(self.token_start) {
                0x2B | 0x3E | 0x7E | 0x2F => self.combinator()?,
                0x2E => {
                    self.eat_delim(0x2E)?;
                    Node::from(NodeKind::ClassSelector(self.consume(t::IDENT)?))
                }
                0x2A | 0x7C => self.type_selector()?,
                0x23 => self.id_selector()?,
                0x26 => {
                    self.eat_delim(0x26)?;
                    Node::from(NodeKind::NestingSelector)
                }
                _ => return Ok(None),
            },
            _ => return Ok(None),
        }))
    }

    fn default_node(&mut self, scope: Scope) -> R<Option<Node>> {
        let start = self.token_start;
        let mut node = match self.default_node_at(scope)? {
            Some(n) => n,
            None => return Ok(None),
        };
        if node.loc.is_none() {
            node.loc = self.loc(start, self.token_start);
        }
        Ok(Some(node))
    }

    fn default_node_at(&mut self, scope: Scope) -> R<Option<Node>> {
        Ok(Some(match self.token_type {
            t::HASH => {
                let start = self.token_start;
                self.eat(t::HASH)?;
                Node::from(NodeKind::Hash(self.substr_to_cursor(start + 1)))
            }
            t::COMMA => self.operator(),
            t::LEFT_PARENTHESIS => {
                self.eat(t::LEFT_PARENTHESIS)?;
                let children = self.read_sequence(scope)?;
                if !self.eof {
                    self.eat(t::RIGHT_PARENTHESIS)?;
                }
                Node::from(NodeKind::Parentheses(children))
            }
            t::LEFT_SQUARE_BRACKET => {
                self.eat(t::LEFT_SQUARE_BRACKET)?;
                let children = self.read_sequence(scope)?;
                if !self.eof {
                    self.eat(t::RIGHT_SQUARE_BRACKET)?;
                }
                Node::from(NodeKind::Brackets(children))
            }
            t::STRING => self.string()?,
            t::DIMENSION => self.dimension()?,
            t::PERCENTAGE => Node::from(NodeKind::Percentage(self.consume_number(t::PERCENTAGE)?)),
            t::NUMBER => Node::from(NodeKind::Number(self.consume(t::NUMBER)?)),
            t::FUNCTION => {
                if cmp_str(&self.s, self.token_start, self.token_end, "url(") {
                    self.url()?
                } else {
                    self.function(scope)?
                }
            }
            t::URL => self.url()?,
            t::IDENT => {
                if cmp_char(&self.s, self.token_start, 0x75) && cmp_char(&self.s, self.token_start + 1, 0x2B) {
                    self.unicode_range()?
                } else {
                    self.identifier()?
                }
            }
            t::DELIM => {
                let code = self.char_code_at(self.token_start);
                if matches!(code, 0x2F | 0x2A | 0x2B | 0x2D) {
                    self.operator()
                } else if code == 0x23 {
                    return Err(ParseError);
                } else {
                    return Ok(None);
                }
            }
            _ => return Ok(None),
        }))
    }

    // --- selectors ---

    fn selector_list(&mut self) -> R<Node> {
        let mut children = Vec::new();
        while !self.eof {
            children.push(self.selector()?);
            if self.token_type == t::COMMA {
                self.next();
                continue;
            }
            break;
        }
        Ok(Node::from(NodeKind::SelectorList(children)))
    }

    fn selector(&mut self) -> R<Node> {
        let start = self.token_start;
        let children = self.read_sequence(Scope::Selector)?;
        if children.is_empty() {
            return Err(ParseError);
        }
        Ok(self.located(NodeKind::Selector(children), start, self.token_start))
    }

    fn eat_identifier_or_asterisk(&mut self) -> R<()> {
        if self.token_type != t::IDENT && !self.is_delim(0x2A) {
            return Err(ParseError);
        }
        self.next();
        Ok(())
    }

    fn type_selector(&mut self) -> R<Node> {
        let start = self.token_start;
        if self.is_delim(0x7C) {
            self.next();
            self.eat_identifier_or_asterisk()?;
        } else {
            self.eat_identifier_or_asterisk()?;
            if self.is_delim(0x7C) {
                self.next();
                self.eat_identifier_or_asterisk()?;
            }
        }
        Ok(Node::from(NodeKind::TypeSelector(self.substr_to_cursor(start))))
    }

    fn id_selector(&mut self) -> R<Node> {
        let start = self.token_start;
        self.eat(t::HASH)?;
        Ok(Node::from(NodeKind::IdSelector(self.substr_to_cursor(start + 1))))
    }

    fn attribute_selector(&mut self) -> R<Node> {
        self.eat(t::LEFT_SQUARE_BRACKET)?;
        self.skip_sc();
        // getAttributeName
        if self.eof {
            return Err(ParseError);
        }
        let start = self.token_start;
        let mut expect_ident = false;
        if self.is_delim(0x2A) {
            expect_ident = true;
            self.next();
        } else if !self.is_delim(0x7C) {
            self.eat(t::IDENT)?;
        }
        if self.is_delim(0x7C) {
            if self.char_code_at(self.token_start + 1) != 0x3D {
                self.next();
                self.eat(t::IDENT)?;
            } else if expect_ident {
                return Err(ParseError);
            }
        } else if expect_ident {
            return Err(ParseError);
        }
        let name = self.substr_to_cursor(start);
        self.skip_sc();
        let mut matcher = None;
        let mut value = None;
        let mut flags = None;
        if self.token_type != t::RIGHT_SQUARE_BRACKET {
            if self.token_type != t::IDENT {
                // getOperator
                let start = self.token_start;
                let code = self.char_code_at(start);
                if !matches!(code, 0x3D | 0x7E | 0x5E | 0x24 | 0x2A | 0x7C) {
                    return Err(ParseError);
                }
                self.next();
                if code != 0x3D {
                    if !self.is_delim(0x3D) {
                        return Err(ParseError);
                    }
                    self.next();
                }
                matcher = Some(self.substr_to_cursor(start));
                self.skip_sc();
                value = Some(Box::new(if self.token_type == t::STRING { self.string()? } else { self.identifier()? }));
                self.skip_sc();
            }
            if self.token_type == t::IDENT {
                flags = Some(self.consume(t::IDENT)?);
                self.skip_sc();
            }
        }
        self.eat(t::RIGHT_SQUARE_BRACKET)?;
        Ok(Node::from(NodeKind::AttributeSelector { name, matcher, value, flags }))
    }

    fn pseudo_selector(&mut self, element: bool) -> R<Node> {
        let start = self.token_start;
        self.eat(t::COLON)?;
        if element {
            self.eat(t::COLON)?;
        }
        let mut children = None;
        let name;
        if self.token_type == t::FUNCTION {
            name = self.consume_function_name()?;
            let lower = name.to_lowercase();
            if self.lookup_non_ws_type(0) == t::RIGHT_PARENTHESIS {
                children = Some(Vec::new());
            } else if let Some(kind) = pseudo_kind(&lower) {
                self.skip_sc();
                children = Some(match kind {
                    Pseudo::SelectorList => vec![self.selector_list()?],
                    Pseudo::Selector => vec![self.selector()?],
                    Pseudo::Ident => vec![self.identifier()?],
                    Pseudo::Nth => vec![self.nth()?],
                    Pseudo::Lang => self.language_range_list()?,
                });
                self.skip_sc();
            } else {
                children = Some(vec![self.raw(Until::BalanceEnd, false)?]);
            }
            self.eat(t::RIGHT_PARENTHESIS)?;
        } else {
            name = self.consume(t::IDENT)?;
        }
        let kind = if element { NodeKind::PseudoElementSelector { name, children } } else { NodeKind::PseudoClassSelector { name, children } };
        Ok(self.located(kind, start, self.token_start))
    }

    fn language_range_list(&mut self) -> R<Vec<Node>> {
        let mut children = Vec::new();
        self.skip_sc();
        while !self.eof {
            match self.token_type {
                t::IDENT => children.push(self.identifier()?),
                t::STRING => children.push(self.string()?),
                t::COMMA => children.push(self.operator()),
                t::RIGHT_PARENTHESIS => break,
                _ => return Err(ParseError),
            }
            self.skip_sc();
        }
        Ok(children)
    }

    fn combinator(&mut self) -> R<Node> {
        let start = self.token_start;
        match self.char_code_at(self.token_start) {
            0x3E | 0x2B | 0x7E => self.next(),
            0x2F => {
                self.next();
                self.eat_ident("deep")?;
                self.eat_delim(0x2F)?;
            }
            _ => return Err(ParseError),
        }
        Ok(Node::from(NodeKind::Combinator(self.substr_to_cursor(start))))
    }

    fn nth(&mut self) -> R<Node> {
        self.skip_sc();
        let nth = if self.lookup_value(0, "odd") || self.lookup_value(0, "even") { self.identifier()? } else { self.an_plus_b()? };
        self.skip_sc();
        let mut selector = None;
        if self.lookup_value(0, "of") {
            self.next();
            selector = Some(Box::new(self.selector_list()?));
        }
        Ok(Node::from(NodeKind::Nth { nth: Box::new(nth), selector }))
    }

    fn check_integer(&self, offset: usize, disallow_sign: bool) -> R<()> {
        let mut pos = self.token_start + offset;
        let code = self.char_code_at(pos);
        if code == 0x2B || code == 0x2D {
            if disallow_sign {
                return Err(ParseError);
            }
            pos += 1;
        }
        while pos < self.token_end {
            if !t::is_digit(self.char_code_at(pos)) {
                return Err(ParseError);
            }
            pos += 1;
        }
        Ok(())
    }

    fn expect_char_code(&self, offset: usize, code: u32) -> R<()> {
        if !cmp_char(&self.s, self.token_start + offset, code) {
            return Err(ParseError);
        }
        Ok(())
    }

    fn consume_b(&mut self) -> R<Option<String>> {
        let mut offset: isize = 0;
        let mut sign = 0u32;
        let mut ty = self.token_type;
        while ty == t::WHITE_SPACE || ty == t::COMMENT {
            offset += 1;
            ty = self.lookup_type(offset);
        }
        if ty != t::NUMBER {
            if self.is_delim_at(0x2B, offset) || self.is_delim_at(0x2D, offset) {
                sign = if self.is_delim_at(0x2B, offset) { 0x2B } else { 0x2D };
                loop {
                    offset += 1;
                    ty = self.lookup_type(offset);
                    if !(ty == t::WHITE_SPACE || ty == t::COMMENT) {
                        break;
                    }
                }
                if ty != t::NUMBER {
                    self.skip(offset);
                    self.check_integer(0, true)?;
                }
            } else {
                return Ok(None);
            }
        }
        if offset > 0 {
            self.skip(offset);
        }
        if sign == 0 {
            let c = self.char_code_at(self.token_start);
            if c != 0x2B && c != 0x2D {
                return Err(ParseError);
            }
        }
        self.check_integer(0, sign != 0)?;
        let n = self.consume(t::NUMBER)?;
        Ok(Some(if sign == 0x2D { format!("-{n}") } else { n }))
    }

    fn an_plus_b(&mut self) -> R<Node> {
        let start = self.token_start;
        let mut a: Option<String> = None;
        let b: Option<String>;
        if self.token_type == t::NUMBER {
            self.check_integer(0, false)?;
            b = Some(self.consume(t::NUMBER)?);
        } else if self.token_type == t::IDENT && cmp_char(&self.s, self.token_start, 0x2D) {
            a = Some("-1".into());
            self.expect_char_code(1, 0x6E)?;
            match self.token_end - self.token_start {
                2 => {
                    self.next();
                    b = self.consume_b()?;
                }
                3 => {
                    self.expect_char_code(2, 0x2D)?;
                    self.next();
                    self.skip_sc();
                    self.check_integer(0, true)?;
                    b = Some(format!("-{}", self.consume(t::NUMBER)?));
                }
                _ => {
                    self.expect_char_code(2, 0x2D)?;
                    self.check_integer(3, true)?;
                    self.next();
                    b = Some(self.substr_to_cursor(start + 2));
                }
            }
        } else if self.token_type == t::IDENT || (self.is_delim(0x2B) && self.lookup_type(1) == t::IDENT) {
            let mut sign = 0;
            a = Some("1".into());
            if self.is_delim(0x2B) {
                sign = 1;
                self.next();
            }
            self.expect_char_code(0, 0x6E)?;
            match self.token_end - self.token_start {
                1 => {
                    self.next();
                    b = self.consume_b()?;
                }
                2 => {
                    self.expect_char_code(1, 0x2D)?;
                    self.next();
                    self.skip_sc();
                    self.check_integer(0, true)?;
                    b = Some(format!("-{}", self.consume(t::NUMBER)?));
                }
                _ => {
                    self.expect_char_code(1, 0x2D)?;
                    self.check_integer(2, true)?;
                    self.next();
                    b = Some(self.substr_to_cursor(start + sign + 1));
                }
            }
        } else if self.token_type == t::DIMENSION {
            let code = self.char_code_at(self.token_start);
            let sign = (code == 0x2B || code == 0x2D) as usize;
            let mut i = self.token_start + sign;
            while i < self.token_end {
                if !t::is_digit(self.char_code_at(i)) {
                    break;
                }
                i += 1;
            }
            if i == self.token_start + sign {
                return Err(ParseError);
            }
            self.expect_char_code(i - self.token_start, 0x6E)?;
            a = Some(self.text(start, i));
            if i + 1 == self.token_end {
                self.next();
                b = self.consume_b()?;
            } else {
                self.expect_char_code(i - self.token_start + 1, 0x2D)?;
                if i + 2 == self.token_end {
                    self.next();
                    self.skip_sc();
                    self.check_integer(0, true)?;
                    b = Some(format!("-{}", self.consume(t::NUMBER)?));
                } else {
                    self.check_integer(i - self.token_start + 2, true)?;
                    self.next();
                    b = Some(self.substr_to_cursor(i + 1));
                }
            }
        } else {
            return Err(ParseError);
        }
        let strip = |v: Option<String>| v.map(|s| s.strip_prefix('+').map(String::from).unwrap_or(s));
        Ok(Node::from(NodeKind::AnPlusB { a: strip(a), b: strip(b) }))
    }

    // --- values ---

    fn identifier(&mut self) -> R<Node> {
        Ok(Node::from(NodeKind::Identifier(self.consume(t::IDENT)?)))
    }

    fn string(&mut self) -> R<Node> {
        let raw: Vec<u16> = self.consume(t::STRING)?.encode_utf16().collect();
        Ok(Node::from(NodeKind::Str(String::from_utf16_lossy(&decode_string(&raw)))))
    }

    fn operator(&mut self) -> Node {
        let start = self.token_start;
        self.next();
        Node::from(NodeKind::Operator(self.substr_to_cursor(start)))
    }

    fn dimension(&mut self) -> R<Node> {
        let start = self.token_start;
        let value = self.consume_number(t::DIMENSION)?;
        let unit = self.text(start + value.encode_utf16().count(), self.token_start);
        Ok(Node::from(NodeKind::Dimension { value, unit }))
    }

    fn url(&mut self) -> R<Node> {
        let value = match self.token_type {
            t::URL => {
                let raw: Vec<u16> = self.consume(t::URL)?.encode_utf16().collect();
                decode_url(&raw)
            }
            t::FUNCTION => {
                if !cmp_str(&self.s, self.token_start, self.token_end, "url(") {
                    return Err(ParseError);
                }
                self.eat(t::FUNCTION)?;
                self.skip_sc();
                let raw: Vec<u16> = self.consume(t::STRING)?.encode_utf16().collect();
                let v = decode_string(&raw);
                self.skip_sc();
                if !self.eof {
                    self.eat(t::RIGHT_PARENTHESIS)?;
                }
                v
            }
            _ => return Err(ParseError),
        };
        Ok(Node::from(NodeKind::Url(String::from_utf16_lossy(&value))))
    }

    fn function(&mut self, scope: Scope) -> R<Node> {
        let name = self.consume_function_name()?;
        let lower = name.to_lowercase();
        let children = if scope == Scope::Value && lower == "var" {
            let mut c = Vec::new();
            self.skip_sc();
            let at = self.token_start;
            let mut ident = self.identifier()?;
            ident.loc = self.loc(at, self.token_start);
            c.push(ident);
            self.skip_sc();
            if self.token_type == t::COMMA {
                let at = self.token_start;
                let mut comma = self.operator();
                comma.loc = self.loc(at, self.token_start);
                c.push(comma);
                // parseCustomProperty is off: the fallback is Raw.
                c.push(self.raw(Until::ExclamationMarkOrSemicolon, false)?);
            }
            c
        } else if scope == Scope::Value && lower == "expression" {
            vec![self.raw(Until::BalanceEnd, false)?]
        } else {
            self.read_sequence(scope)?
        };
        if !self.eof {
            self.eat(t::RIGHT_PARENTHESIS)?;
        }
        Ok(Node::from(NodeKind::Function { name, children }))
    }

    fn unicode_range(&mut self) -> R<Node> {
        let start = self.token_start;
        self.eat_ident("u")?;
        let hex_length: isize;
        match self.token_type {
            t::NUMBER => {
                hex_length = self.eat_hex_sequence(1, true)?;
                if self.is_delim(0x3F) {
                    self.eat_question_mark_sequence(6 - hex_length)?;
                } else if self.token_type == t::DIMENSION || self.token_type == t::NUMBER {
                    if self.char_code_at(self.token_start) != 0x2D {
                        return Err(ParseError);
                    }
                    self.eat_hex_sequence(1, false)?;
                }
            }
            t::DIMENSION => {
                hex_length = self.eat_hex_sequence(1, true)?;
                if hex_length > 0 {
                    self.eat_question_mark_sequence(6 - hex_length)?;
                }
            }
            _ => {
                self.eat_delim(0x2B)?;
                if self.token_type == t::IDENT {
                    hex_length = self.eat_hex_sequence(0, true)?;
                    if hex_length > 0 {
                        self.eat_question_mark_sequence(6 - hex_length)?;
                    }
                } else if self.is_delim(0x3F) {
                    self.next();
                    self.eat_question_mark_sequence(5)?;
                } else {
                    return Err(ParseError);
                }
            }
        }
        Ok(Node::from(NodeKind::UnicodeRange(self.substr_to_cursor(start))))
    }

    fn eat_hex_sequence(&mut self, offset: usize, allow_dash: bool) -> R<isize> {
        let mut len = 0usize;
        let mut pos = self.token_start + offset;
        while pos < self.token_end {
            let code = self.char_code_at(pos);
            if code == 0x2D && allow_dash && len != 0 {
                self.eat_hex_sequence(offset + len + 1, false)?;
                return Ok(-1);
            }
            if !t::is_hex_digit(code) {
                return Err(ParseError);
            }
            len += 1;
            if len > 6 {
                return Err(ParseError);
            }
            pos += 1;
        }
        self.next();
        Ok(len as isize)
    }

    fn eat_question_mark_sequence(&mut self, max: isize) -> R<()> {
        let mut count = 0;
        while self.is_delim(0x3F) {
            count += 1;
            if count > max {
                return Err(ParseError);
            }
            self.next();
        }
        Ok(())
    }

    // --- at-rule preludes ---

    fn media_query_list(&mut self) -> R<Node> {
        let mut children = Vec::new();
        self.skip_sc();
        while !self.eof {
            children.push(self.media_query()?);
            if self.token_type != t::COMMA {
                break;
            }
            self.next();
        }
        Ok(Node::from(NodeKind::MediaQueryList(children)))
    }

    fn media_query(&mut self) -> R<Node> {
        let mut modifier = None;
        let mut media_type = None;
        let mut condition = None;
        self.skip_sc();
        if self.token_type == t::IDENT && self.lookup_type_non_sc(1) != t::LEFT_PARENTHESIS {
            let ident = self.consume(t::IDENT)?;
            let lower = ident.to_lowercase();
            if lower == "not" || lower == "only" {
                self.skip_sc();
                modifier = Some(lower);
                media_type = Some(self.consume(t::IDENT)?);
            } else {
                media_type = Some(ident);
            }
            match self.lookup_type_non_sc(0) {
                t::IDENT => {
                    self.skip_sc();
                    self.eat_ident("and")?;
                    condition = Some(Box::new(self.condition("media")?));
                }
                t::LEFT_CURLY_BRACKET | t::SEMICOLON | t::COMMA | t::EOF => {}
                _ => return Err(ParseError),
            }
        } else {
            match self.token_type {
                t::IDENT | t::LEFT_PARENTHESIS | t::FUNCTION => condition = Some(Box::new(self.condition("media")?)),
                t::LEFT_CURLY_BRACKET | t::SEMICOLON | t::EOF => {}
                _ => return Err(ParseError),
            }
        }
        Ok(Node::from(NodeKind::MediaQuery { modifier, media_type, condition }))
    }

    fn condition(&mut self, kind: &str) -> R<Node> {
        let mut children = Vec::new();
        while !self.eof {
            match self.token_type {
                t::COMMENT | t::WHITE_SPACE => {
                    self.next();
                    continue;
                }
                t::IDENT => children.push(self.identifier()?),
                t::LEFT_PARENTHESIS => {
                    let k = kind.to_string();
                    let term = self.with_fallback(
                        |p| match k.as_str() {
                            "supports" => p.supports_declaration().map(Some),
                            "media" | "container" => p.feature_or_range().map(Some),
                            // `parentheses[kind]` is undefined: calling it throws.
                            _ => Err(ParseError),
                        },
                        |_| Ok(None),
                    )?;
                    let term = match term {
                        Some(t) => t,
                        None => {
                            let k2 = kind.to_string();
                            self.with_fallback(
                                |p| {
                                    p.eat(t::LEFT_PARENTHESIS)?;
                                    let res = p.condition(&k)?;
                                    p.eat(t::RIGHT_PARENTHESIS)?;
                                    Ok(res)
                                },
                                |p| p.general_enclosed(&k2),
                            )?
                        }
                    };
                    children.push(term);
                }
                t::FUNCTION => {
                    let k = kind.to_string();
                    let term = self.with_fallback(|p| p.feature_function(&k).map(Some), |_| Ok(None))?;
                    let term = match term {
                        Some(t) => t,
                        None => self.general_enclosed(kind)?,
                    };
                    children.push(term);
                }
                _ => break,
            }
        }
        if children.is_empty() {
            return Err(ParseError);
        }
        Ok(Node::from(NodeKind::Condition { kind: kind.to_string(), children }))
    }

    fn feature_or_range(&mut self) -> R<Node> {
        let likely = |ty: u8| matches!(ty, t::COLON | t::RIGHT_PARENTHESIS | t::EOF);
        if self.lookup_type_non_sc(1) == t::IDENT && likely(self.lookup_type_non_sc(2)) {
            return self.feature();
        }
        self.feature_range()
    }

    fn feature(&mut self) -> R<Node> {
        self.eat(t::LEFT_PARENTHESIS)?;
        self.skip_sc();
        let name = self.consume(t::IDENT)?;
        self.skip_sc();
        let mut value = None;
        if self.token_type != t::RIGHT_PARENTHESIS {
            self.eat(t::COLON)?;
            self.skip_sc();
            value = Some(Box::new(match self.token_type {
                t::NUMBER => {
                    if self.lookup_non_ws_type(1) == t::DELIM {
                        self.ratio()?
                    } else {
                        Node::from(NodeKind::Number(self.consume(t::NUMBER)?))
                    }
                }
                t::DIMENSION => self.dimension()?,
                t::IDENT => self.identifier()?,
                t::FUNCTION => self.with_fallback(
                    |p| {
                        let res = p.function(Scope::Value)?;
                        p.skip_sc();
                        if p.is_delim(0x2F) {
                            return Err(ParseError);
                        }
                        Ok(res)
                    },
                    |p| p.ratio(),
                )?,
                _ => return Err(ParseError),
            }));
            self.skip_sc();
        }
        if !self.eof {
            self.eat(t::RIGHT_PARENTHESIS)?;
        }
        Ok(Node::from(NodeKind::Feature { name, value }))
    }

    fn read_term(&mut self) -> R<Node> {
        self.skip_sc();
        match self.token_type {
            t::NUMBER => {
                let o = self.lookup_offset_non_sc(1);
                if self.is_delim_at(0x2F, o) {
                    self.ratio()
                } else {
                    Ok(Node::from(NodeKind::Number(self.consume(t::NUMBER)?)))
                }
            }
            t::DIMENSION => self.dimension(),
            t::IDENT => self.identifier(),
            t::FUNCTION => self.with_fallback(
                |p| {
                    let res = p.function(Scope::Value)?;
                    p.skip_sc();
                    if p.is_delim(0x2F) {
                        return Err(ParseError);
                    }
                    Ok(res)
                },
                |p| p.ratio(),
            ),
            _ => Err(ParseError),
        }
    }

    fn read_comparison(&mut self) -> R<String> {
        self.skip_sc();
        if self.is_delim(0x3C) || self.is_delim(0x3E) {
            let value = self.text(self.token_start, self.token_start + 1);
            self.next();
            if self.is_delim(0x3D) {
                self.next();
                return Ok(format!("{value}="));
            }
            return Ok(value);
        }
        if self.is_delim(0x3D) {
            return Ok("=".into());
        }
        Err(ParseError)
    }

    fn feature_range(&mut self) -> R<Node> {
        self.skip_sc();
        self.eat(t::LEFT_PARENTHESIS)?;
        let left = self.read_term()?;
        let left_comparison = self.read_comparison()?;
        let middle = self.read_term()?;
        let mut right_comparison = None;
        let mut right = None;
        if self.lookup_non_ws_type(0) != t::RIGHT_PARENTHESIS {
            right_comparison = Some(self.read_comparison()?);
            right = Some(Box::new(self.read_term()?));
        }
        self.skip_sc();
        self.eat(t::RIGHT_PARENTHESIS)?;
        Ok(Node::from(NodeKind::FeatureRange { left: Box::new(left), left_comparison, middle: Box::new(middle), right_comparison, right }))
    }

    fn feature_function(&mut self, kind: &str) -> R<Node> {
        let feature = self.consume_function_name()?;
        let lower = feature.to_lowercase();
        let selector = match (kind, lower.as_str()) {
            ("supports", "selector") => true,
            ("container", "style") => false,
            _ => return Err(ParseError),
        };
        self.skip_sc();
        let value = self.with_fallback(
            |p| {
                let start = p.token_index;
                let v = if selector { p.selector()? } else { p.declaration()? };
                if !p.eof && !p.is_balance_edge(start) {
                    return Err(ParseError);
                }
                Ok(v)
            },
            |p| p.raw(Until::BalanceEnd, false),
        )?;
        if !self.eof {
            self.eat(t::RIGHT_PARENTHESIS)?;
        }
        Ok(Node::from(NodeKind::FeatureFunction { feature, value: Box::new(value) }))
    }

    fn general_enclosed(&mut self, _kind: &str) -> R<Node> {
        let mut function = None;
        if self.token_type == t::FUNCTION {
            function = Some(self.consume_function_name()?);
        } else {
            self.eat(t::LEFT_PARENTHESIS)?;
        }
        let start = self.token_index;
        let children = match self.read_sequence(Scope::Value) {
            Ok(c) if self.eof || self.is_balance_edge(start) => c,
            _ => {
                let back = start - self.token_index;
                self.skip(back);
                vec![self.raw(Until::BalanceEnd, false)?]
            }
        };
        if !self.eof {
            self.eat(t::RIGHT_PARENTHESIS)?;
        }
        Ok(Node::from(NodeKind::GeneralEnclosed { function, children }))
    }

    fn supports_declaration(&mut self) -> R<Node> {
        self.eat(t::LEFT_PARENTHESIS)?;
        self.skip_sc();
        let d = self.declaration()?;
        if !self.eof {
            self.eat(t::RIGHT_PARENTHESIS)?;
        }
        Ok(Node::from(NodeKind::SupportsDeclaration(Box::new(d))))
    }

    fn ratio_term(&mut self) -> R<Node> {
        self.skip_sc();
        match self.token_type {
            t::NUMBER => Ok(Node::from(NodeKind::Number(self.consume(t::NUMBER)?))),
            t::FUNCTION => self.function(Scope::Value),
            _ => Err(ParseError),
        }
    }

    fn ratio(&mut self) -> R<Node> {
        let left = self.ratio_term()?;
        let mut right = None;
        self.skip_sc();
        if self.is_delim(0x2F) {
            self.eat_delim(0x2F)?;
            right = Some(Box::new(self.ratio_term()?));
        }
        Ok(Node::from(NodeKind::Ratio { left: Box::new(left), right }))
    }

    fn scope(&mut self) -> R<Node> {
        let mut root = None;
        let mut limit = None;
        self.skip_sc();
        if self.token_type == t::LEFT_PARENTHESIS {
            self.next();
            self.skip_sc();
            root = Some(Box::new(self.with_fallback(|p| p.selector_list(), |p| p.raw(Until::BalanceEnd, true))?));
            self.skip_sc();
            self.eat(t::RIGHT_PARENTHESIS)?;
        }
        if self.lookup_non_ws_type(0) == t::IDENT {
            self.skip_sc();
            self.eat_ident("to")?;
            self.skip_sc();
            self.eat(t::LEFT_PARENTHESIS)?;
            self.skip_sc();
            limit = Some(Box::new(self.with_fallback(|p| p.selector_list(), |p| p.raw(Until::BalanceEnd, true))?));
            self.skip_sc();
            self.eat(t::RIGHT_PARENTHESIS)?;
        }
        Ok(Node::from(NodeKind::Scope { root, limit }))
    }

    fn layer_list(&mut self) -> R<Node> {
        let mut children = Vec::new();
        self.skip_sc();
        while !self.eof {
            children.push(self.layer()?);
            if self.lookup_type_non_sc(0) != t::COMMA {
                break;
            }
            self.skip_sc();
            self.next();
            self.skip_sc();
        }
        Ok(Node::from(NodeKind::LayerList(children)))
    }

    fn layer(&mut self) -> R<Node> {
        let mut name = self.consume(t::IDENT)?;
        while self.is_delim(0x2E) {
            self.eat(t::DELIM)?;
            name.push('.');
            name.push_str(&self.consume(t::IDENT)?);
        }
        Ok(Node::from(NodeKind::Layer(name)))
    }
}

enum Pseudo {
    SelectorList,
    Selector,
    Ident,
    Nth,
    Lang,
}

fn pseudo_kind(name: &str) -> Option<Pseudo> {
    Some(match name {
        "dir" => Pseudo::Ident,
        "has" | "matches" | "is" | "-moz-any" | "-webkit-any" | "where" | "not" => Pseudo::SelectorList,
        "lang" => Pseudo::Lang,
        "nth-child" | "nth-last-child" | "nth-last-of-type" | "nth-of-type" => Pseudo::Nth,
        "slotted" | "host" | "host-context" => Pseudo::Selector,
        _ => return None,
    })
}

fn is_plus_minus_operator(n: Option<&Node>) -> bool {
    matches!(n.map(|n| &n.kind), Some(NodeKind::Operator(v)) if v.ends_with('-') || v.ends_with('+'))
}

fn on_white_space(scope: Scope, next: Option<&mut Node>, children: &mut Vec<Node>) {
    match scope {
        Scope::Selector => {
            let last_ok = children.last().map(|l| !matches!(l.kind, NodeKind::Combinator(_))).unwrap_or(false);
            let next_ok = next.as_ref().map(|n| !matches!(n.kind, NodeKind::Combinator(_))).unwrap_or(false);
            if last_ok && next_ok {
                children.push(Node::from(NodeKind::Combinator(" ".into())));
            }
        }
        Scope::Value => {
            if let Some(n) = next {
                if is_plus_minus_operator(Some(n)) {
                    if let NodeKind::Operator(v) = &mut n.kind {
                        *v = format!(" {v}");
                    }
                }
            }
            if is_plus_minus_operator(children.last()) {
                if let Some(NodeKind::Operator(v)) = children.last_mut().map(|n| &mut n.kind) {
                    v.push(' ');
                }
            }
        }
        Scope::AtrulePrelude => {}
    }
}

/// `utils/string.js` `decode`.
pub fn decode_string(s: &[u16]) -> Vec<u16> {
    let len = s.len();
    if len == 0 {
        return Vec::new();
    }
    let first = s[0] as u32;
    let start = if first == 0x22 || first == 0x27 { 1 } else { 0 };
    let end: isize = if start == 1 && len > 1 && s[len - 1] as u32 == first { len as isize - 2 } else { len as isize - 1 };
    let mut out: Vec<u16> = Vec::new();
    let mut i = start as isize;
    while i <= end {
        let code = s[i as usize] as u32;
        if code == 0x5C {
            if i == end {
                if i != len as isize - 1 {
                    out = s[i as usize + 1..].to_vec();
                }
                break;
            }
            i += 1;
            let code = s[i as usize] as u32;
            if t::is_valid_escape(0x5C, code) {
                let escape_start = (i - 1) as usize;
                let escape_end = t::consume_escaped(s, escape_start);
                i = escape_end as isize - 1;
                out.extend(t::decode_escaped(&s[escape_start + 1..escape_end.min(len)]));
            } else if code == 0x0D && at(s, i as usize + 1) == 0x0A {
                i += 1;
            }
        } else {
            out.push(s[i as usize]);
        }
        i += 1;
    }
    out
}

/// `utils/url.js` `decode`.
pub fn decode_url(s: &[u16]) -> Vec<u16> {
    let len = s.len() as isize;
    let mut start: isize = 4;
    let mut end: isize = if s.last().map(|&c| c as u32) == Some(0x29) { len - 2 } else { len - 1 };
    let ws = |i: isize| i >= 0 && i < len && t::is_white_space(s[i as usize] as u32);
    while start < end && ws(start) {
        start += 1;
    }
    while start < end && ws(end) {
        end -= 1;
    }
    let mut out: Vec<u16> = Vec::new();
    let mut i = start;
    while i <= end {
        let code = s[i as usize] as u32;
        if code == 0x5C {
            if i == end {
                if i != len - 1 {
                    out = s[i as usize + 1..].to_vec();
                }
                break;
            }
            i += 1;
            let code = s[i as usize] as u32;
            if t::is_valid_escape(0x5C, code) {
                let escape_start = (i - 1) as usize;
                let escape_end = t::consume_escaped(s, escape_start);
                i = escape_end as isize - 1;
                out.extend(t::decode_escaped(&s[escape_start + 1..escape_end.min(s.len())]));
            } else if code == 0x0D && at(s, i as usize + 1) == 0x0A {
                i += 1;
            }
        } else {
            out.push(s[i as usize]);
        }
        i += 1;
    }
    out
}

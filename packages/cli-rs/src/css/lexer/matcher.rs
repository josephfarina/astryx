//! css-tree's matcher (`lib/lexer/match.js`): walks a match graph over a
//! value's tokens, with backtracking, and gives the matched tree.

use super::graph::{GNode, MatchSyntax, DISALLOW_EMPTY, MATCH, MISMATCH};
use crate::css::parser::Node;
use crate::css::syntax::Range;
use crate::css::tokenizer as t;
use std::cell::RefCell;
use std::rc::Rc;

/// A token of the value being matched (`prepareTokens`): its type, its
/// text, and the node that wrote it.
#[derive(Clone, Debug)]
pub struct Token<'a> {
    pub ty: u8,
    pub value: String,
    /// `value` in UTF-16 code units, as css-tree indexes it.
    pub v: Vec<u16>,
    pub node: Option<&'a Node>,
}

impl<'a> Token<'a> {
    pub fn new(ty: u8, value: String, node: Option<&'a Node>) -> Token<'a> {
        let v = value.encode_utf16().collect();
        Token { ty, value, v, node }
    }
}

/// An error css-tree throws while matching (a grammar that names a type it
/// does not have, a generic type reading past the last token), with its
/// message.
#[derive(Clone, Debug, PartialEq)]
pub struct Thrown(pub String);

/// What the lexer looks up while matching.
pub trait Syntaxes {
    fn node(&self, i: usize) -> Rc<GNode>;
    /// The graph of a `<type>` or `<'property'>` reference
    /// (`matchRef || match`), None when there is none.
    fn reference(&self, is_type: bool, name: &str) -> Result<Option<usize>, Thrown>;
}

pub const EXIT_MATCH: &str = "Match";
pub const EXIT_MISMATCH: &str = "Mismatch";
pub const EXIT_ITERATION_LIMIT: &str = "Maximum iteration number exceeded (please fill an issue on https://github.com/csstree/csstree/issues)";
const ITERATION_LIMIT: usize = 15000;

const STUB: u8 = 0;
const TOKEN: u8 = 1;
const OPEN_SYNTAX: u8 = 2;
const CLOSE_SYNTAX: u8 = 3;

struct MItem {
    ty: u8,
    syntax: Option<MatchSyntax>,
    token: Option<usize>,
    prev: Option<Rc<MItem>>,
}

struct SyntaxFrame {
    syntax: MatchSyntax,
    opts: Option<Range>,
    prev: Option<Rc<SyntaxFrame>>,
}

struct ThenFrame {
    next: State,
    match_stack: Rc<MItem>,
    syntax_stack: Option<Rc<SyntaxFrame>>,
    prev: Option<Rc<ThenFrame>>,
}

struct ElseFrame {
    next: State,
    match_stack: Rc<MItem>,
    syntax_stack: Option<Rc<SyntaxFrame>>,
    then_stack: Option<Rc<ThenFrame>>,
    token_index: usize,
    prev: Option<Rc<ElseFrame>>,
}

struct Buffer {
    once: usize,
    index: usize,
    mask: u64,
}

#[derive(Clone)]
enum State {
    G(usize),
    Buffer(Rc<RefCell<Buffer>>),
    AddOnce { once: usize, mask: u64 },
}

enum Stash {
    Empty,
    Disabled,
    Some(Rc<ElseFrame>),
}

fn same<T>(a: &Option<Rc<T>>, b: &Option<Rc<T>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        _ => false,
    }
}

/// A node of the matched tree: a host (a type or a property the value went
/// through, `match` its children) or a token.
#[derive(Clone, Debug)]
pub struct MatchTree<'a> {
    pub syntax: Option<MatchSyntax>,
    /// The token's text, for a token.
    pub token: Option<String>,
    pub node: Option<&'a Node>,
    pub children: Vec<MatchTree<'a>>,
}

pub struct MatchOutcome<'a> {
    pub reason: &'static str,
    pub iterations: usize,
    pub matched: Option<MatchTree<'a>>,
    pub longest_match: usize,
}

fn eq_ci(test: &[u16], reference: &[u16]) -> bool {
    if test.len() != reference.len() {
        return false;
    }
    test.iter().zip(reference).all(|(&a, &b)| {
        let a = if (0x41..=0x5A).contains(&a) { a | 32 } else { a };
        a == b
    })
}

/// `name.replace(/\\[09].*$/, '')`: a keyword without an old browser
/// hack's escape and what follows it on its line, when nothing breaks the line.
fn drop_ie_hack(name: &str) -> String {
    let u: Vec<u16> = name.encode_utf16().collect();
    let line_break = |c: u16| matches!(c, 0x0A | 0x0D | 0x2028 | 0x2029);
    for i in 0..u.len().saturating_sub(1) {
        if u[i] == 0x5C && (u[i + 1] == 0x30 || u[i + 1] == 0x39) && !u[i + 2..].iter().any(|&c| line_break(c)) {
            return String::from_utf16_lossy(&u[..i]);
        }
    }
    name.to_string()
}

fn is_context_edge_delim(tok: &Token) -> bool {
    tok.ty == t::DELIM && tok.value != "?"
}

fn is_comma_context_start(tok: Option<&Token>) -> bool {
    match tok {
        None => true,
        Some(tok) => {
            matches!(tok.ty, t::COMMA | t::FUNCTION | t::LEFT_PARENTHESIS | t::LEFT_SQUARE_BRACKET | t::LEFT_CURLY_BRACKET) || is_context_edge_delim(tok)
        }
    }
}

fn is_comma_context_end(tok: Option<&Token>) -> bool {
    match tok {
        None => true,
        Some(tok) => {
            matches!(tok.ty, t::RIGHT_PARENTHESIS | t::RIGHT_SQUARE_BRACKET | t::RIGHT_CURLY_BRACKET) || (tok.ty == t::DELIM && tok.value == "/")
        }
    }
}

struct Run<'t, 'a> {
    tokens: &'t [Token<'a>],
    token_index: usize,
    longest_match: usize,
    match_stack: Rc<MItem>,
    syntax_stack: Option<Rc<SyntaxFrame>>,
    then_stack: Option<Rc<ThenFrame>>,
    else_stack: Option<Rc<ElseFrame>>,
    stash: Stash,
}

impl<'t, 'a> Run<'t, 'a> {
    fn token(&self) -> Option<&'t Token<'a>> {
        self.tokens.get(self.token_index)
    }

    fn move_to_next_token(&mut self) {
        loop {
            self.token_index = self.token_index.wrapping_add(1);
            match self.tokens.get(self.token_index) {
                Some(tok) if tok.ty == t::WHITE_SPACE || tok.ty == t::COMMENT => continue,
                _ => break,
            }
        }
    }

    fn snapshot(&self, next: State, prev: Option<Rc<ElseFrame>>) -> Rc<ElseFrame> {
        Rc::new(ElseFrame {
            next,
            match_stack: self.match_stack.clone(),
            syntax_stack: self.syntax_stack.clone(),
            then_stack: self.then_stack.clone(),
            token_index: self.token_index,
            prev,
        })
    }

    fn push_then(&mut self, next: State) {
        self.then_stack = Some(Rc::new(ThenFrame {
            next,
            match_stack: self.match_stack.clone(),
            syntax_stack: self.syntax_stack.clone(),
            prev: self.then_stack.take(),
        }));
    }

    fn push_else(&mut self, next: State) {
        let prev = self.else_stack.take();
        self.else_stack = Some(self.snapshot(next, prev));
    }

    fn add_token(&mut self, syntax: Option<MatchSyntax>) {
        self.match_stack = Rc::new(MItem {
            ty: TOKEN,
            syntax,
            token: if self.token_index < self.tokens.len() { Some(self.token_index) } else { None },
            prev: Some(self.match_stack.clone()),
        });
        self.move_to_next_token();
        self.stash = Stash::Empty;
        if self.token_index != usize::MAX && self.token_index > self.longest_match {
            self.longest_match = self.token_index;
        }
    }

    fn open_syntax(&mut self, syntax: &Rc<crate::css::syntax::SyntaxNode>) {
        let own = match &**syntax {
            crate::css::syntax::SyntaxNode::Type { opts, .. } => opts.clone(),
            _ => None,
        };
        let opts = own.or_else(|| self.syntax_stack.as_ref().and_then(|s| s.opts.clone()));
        self.syntax_stack = Some(Rc::new(SyntaxFrame { syntax: MatchSyntax::Node(syntax.clone()), opts, prev: self.syntax_stack.take() }));
        self.match_stack = Rc::new(MItem {
            ty: OPEN_SYNTAX,
            syntax: Some(MatchSyntax::Node(syntax.clone())),
            token: self.match_stack.token,
            prev: Some(self.match_stack.clone()),
        });
    }

    fn close_syntax(&mut self) {
        if self.match_stack.ty == OPEN_SYNTAX {
            self.match_stack = self.match_stack.prev.clone().expect("an open syntax has a previous item");
        } else {
            let syntax = self.syntax_stack.as_ref().map(|s| s.syntax.clone());
            self.match_stack = Rc::new(MItem { ty: CLOSE_SYNTAX, syntax, token: self.match_stack.token, prev: Some(self.match_stack.clone()) });
        }
        self.syntax_stack = self.syntax_stack.as_ref().and_then(|s| s.prev.clone());
    }
}

/// `matchAsTree(tokens, matchGraph, syntaxes)`.
pub fn match_as_tree<'a>(tokens: &[Token<'a>], graph: usize, syntaxes: &dyn Syntaxes) -> Result<MatchOutcome<'a>, Thrown> {
    let mut run = Run {
        tokens,
        token_index: usize::MAX,
        longest_match: 0,
        match_stack: Rc::new(MItem { ty: STUB, syntax: None, token: None, prev: None }),
        syntax_stack: None,
        then_stack: None,
        else_stack: None,
        stash: Stash::Empty,
    };
    run.move_to_next_token();
    let mut state = State::G(graph);
    let mut exit: Option<&'static str> = None;
    let mut iterations = 0;
    while exit.is_none() {
        iterations += 1;
        if iterations >= ITERATION_LIMIT {
            break;
        }
        let node_index = match &state {
            State::G(i) => *i,
            State::Buffer(buf) => {
                let once = buf.borrow().once;
                let GNode::MatchOnce { terms, all } = &*syntaxes.node(once) else { unreachable!() };
                let (index, mask) = {
                    let b = buf.borrow();
                    (b.index, b.mask)
                };
                if index == terms.len() {
                    state = State::G(if mask == 0 || *all { MISMATCH } else { MATCH });
                    continue;
                }
                if mask == (1u64 << terms.len()) - 1 {
                    state = State::G(MATCH);
                    continue;
                }
                let mut i = index;
                let mut next: Option<State> = None;
                while i < terms.len() {
                    let flag = 1u64 << i;
                    if mask & flag == 0 {
                        run.push_else(state.clone());
                        run.push_then(State::AddOnce { once, mask: mask | flag });
                        buf.borrow_mut().index = i + 1;
                        next = Some(State::G(terms[i]));
                        break;
                    }
                    i += 1;
                    buf.borrow_mut().index = i;
                }
                if let Some(n) = next {
                    state = n;
                }
                continue;
            }
            State::AddOnce { once, mask } => {
                state = State::Buffer(Rc::new(RefCell::new(Buffer { once: *once, index: 0, mask: *mask })));
                continue;
            }
        };
        let node = syntaxes.node(node_index);
        match &*node {
            GNode::Match => {
                let Some(then) = run.then_stack.clone() else {
                    if let Some(tok) = run.token() {
                        if run.token_index != tokens.len() - 1 || (tok.value != "\\0" && tok.value != "\\9") {
                            state = State::G(MISMATCH);
                            continue;
                        }
                    }
                    exit = Some(EXIT_MATCH);
                    break;
                };
                state = then.next.clone();
                if matches!(state, State::G(DISALLOW_EMPTY)) {
                    if Rc::ptr_eq(&then.match_stack, &run.match_stack) {
                        state = State::G(MISMATCH);
                        continue;
                    }
                    state = State::G(MATCH);
                }
                while !same(&then.syntax_stack, &run.syntax_stack) {
                    run.close_syntax();
                }
                run.then_stack = then.prev.clone();
            }
            GNode::Mismatch => {
                if let Stash::Some(stashed) = &run.stash {
                    let restore = match &run.else_stack {
                        None => true,
                        Some(e) => run.token_index.wrapping_add(1) > e.token_index.wrapping_add(1),
                    };
                    if restore {
                        run.else_stack = Some(stashed.clone());
                        run.stash = Stash::Disabled;
                    }
                } else if run.else_stack.is_none() {
                    exit = Some(EXIT_MISMATCH);
                    break;
                }
                let e = run.else_stack.clone().expect("an else branch");
                state = e.next.clone();
                run.then_stack = e.then_stack.clone();
                run.syntax_stack = e.syntax_stack.clone();
                run.match_stack = e.match_stack.clone();
                run.token_index = e.token_index;
                run.else_stack = e.prev.clone();
            }
            GNode::DisallowEmpty => return Err(Thrown("Unknown node type: DisallowEmpty".into())),
            GNode::MatchGraph { root, .. } => state = State::G(*root),
            GNode::If { cond, then, otherwise } => {
                if *otherwise != MISMATCH {
                    run.push_else(State::G(*otherwise));
                }
                if *then != MATCH {
                    run.push_then(State::G(*then));
                }
                state = State::G(*cond);
            }
            GNode::MatchOnce { .. } => {
                state = State::Buffer(Rc::new(RefCell::new(Buffer { once: node_index, index: 0, mask: 0 })));
            }
            GNode::Enum { map } => {
                state = State::G(MISMATCH);
                if let Some(tok) = run.token() {
                    let mut name = tok.value.to_lowercase();
                    if name.contains('\\') {
                        name = drop_ie_hack(&name);
                    }
                    if let Some(&term) = map.get(&name) {
                        state = State::G(term);
                    }
                }
            }
            GNode::Generic(generic) => {
                let opts = run.syntax_stack.as_ref().and_then(|s| s.opts.clone());
                let base = run.token_index;
                let next = |offset: usize| tokens.get(base.wrapping_add(offset));
                let n = generic.take(run.token(), &next, opts.as_ref())?;
                if n > 0 {
                    let last = run.token_index.wrapping_add(n);
                    while run.token_index.wrapping_add(1) < last.wrapping_add(1) {
                        run.add_token(None);
                    }
                    state = State::G(MATCH);
                } else {
                    state = State::G(MISMATCH);
                }
            }
            GNode::Type { name, syntax } | GNode::Property { name, syntax } => {
                let is_type = matches!(&*node, GNode::Type { .. });
                let Some(graph) = syntaxes.reference(is_type, name)? else {
                    return Err(Thrown(format!("Bad syntax reference: {}", if is_type { format!("<{name}>") } else { format!("<'{name}'>") })));
                };
                if !matches!(run.stash, Stash::Disabled) && is_type {
                    if let Some(tok) = run.token() {
                        let low_priority = (name == "custom-ident" && tok.ty == t::IDENT) || (name == "length" && tok.value == "0");
                        if low_priority {
                            if matches!(run.stash, Stash::Empty) {
                                let prev = run.else_stack.clone();
                                run.stash = Stash::Some(run.snapshot(state.clone(), prev));
                            }
                            state = State::G(MISMATCH);
                            continue;
                        }
                    }
                }
                run.open_syntax(syntax);
                state = State::G(graph);
            }
            GNode::Keyword { name, syntax } => {
                state = State::G(MISMATCH);
                if let Some(tok) = run.token() {
                    let mut keyword = tok.value.clone();
                    if keyword.contains('\\') {
                        keyword = drop_ie_hack(&keyword);
                    }
                    let k: Vec<u16> = keyword.encode_utf16().collect();
                    let n: Vec<u16> = name.encode_utf16().collect();
                    if eq_ci(&k, &n) {
                        run.add_token(Some(MatchSyntax::Node(syntax.clone())));
                        state = State::G(MATCH);
                    }
                }
            }
            GNode::AtKeyword { name, syntax } | GNode::Function { name, syntax } => {
                state = State::G(MISMATCH);
                if let Some(tok) = run.token() {
                    let n: Vec<u16> = name.encode_utf16().collect();
                    if eq_ci(&tok.v, &n) {
                        run.add_token(Some(MatchSyntax::Node(syntax.clone())));
                        state = State::G(MATCH);
                    }
                }
            }
            GNode::Token { value, syntax } => {
                state = State::G(MISMATCH);
                if let Some(tok) = run.token() {
                    if tok.value == *value {
                        run.add_token(Some(MatchSyntax::Node(syntax.clone())));
                        state = State::G(MATCH);
                    }
                }
            }
            GNode::Comma { syntax } => {
                let top = run.match_stack.token.and_then(|i| tokens.get(i));
                match run.token() {
                    Some(tok) if tok.ty == t::COMMA => {
                        if is_comma_context_start(top) {
                            state = State::G(MISMATCH);
                        } else {
                            run.add_token(Some(MatchSyntax::Node(syntax.clone())));
                            state = State::G(if is_comma_context_end(run.token()) { MISMATCH } else { MATCH });
                        }
                    }
                    other => {
                        state = State::G(if is_comma_context_start(top) || is_comma_context_end(other) { MATCH } else { MISMATCH });
                    }
                }
            }
            GNode::Str { value, syntax } => {
                let want: Vec<u16> = value.encode_utf16().collect();
                let mut string: Vec<u16> = Vec::new();
                let mut last = run.token_index;
                while last < tokens.len() && string.len() < want.len() {
                    string.extend_from_slice(&tokens[last].v);
                    last += 1;
                }
                if eq_ci(&string, &want) {
                    while run.token_index < last {
                        run.add_token(Some(MatchSyntax::Node(syntax.clone())));
                    }
                    state = State::G(MATCH);
                } else {
                    state = State::G(MISMATCH);
                }
            }
        }
    }
    if exit.is_none() {
        // css-tree's console.warn, on the process's stderr.
        eprintln!("[csstree-match] BREAK after {ITERATION_LIMIT} iterations");
    }
    let matched = match exit {
        Some(EXIT_MATCH) => {
            while run.syntax_stack.is_some() {
                run.close_syntax();
            }
            let graph_syntax = match &*syntaxes.node(graph) {
                GNode::MatchGraph { syntax, .. } => syntax.clone(),
                _ => None,
            };
            Some(build_tree(&run.match_stack, tokens, graph_syntax))
        }
        _ => None,
    };
    Ok(MatchOutcome { reason: exit.unwrap_or(EXIT_ITERATION_LIMIT), iterations, matched, longest_match: run.longest_match })
}

fn build_tree<'a>(top: &Rc<MItem>, tokens: &[Token<'a>], syntax: Option<MatchSyntax>) -> MatchTree<'a> {
    let mut items: Vec<&MItem> = Vec::new();
    let mut item: Option<&Rc<MItem>> = Some(top);
    while let Some(i) = item {
        items.push(i);
        item = i.prev.as_ref();
    }
    items.reverse();
    let host = |syntax: Option<MatchSyntax>| MatchTree { syntax, token: None, node: None, children: Vec::new() };
    let mut stack: Vec<MatchTree<'a>> = vec![host(syntax)];
    for item in items.into_iter().skip(1) {
        match item.ty {
            OPEN_SYNTAX => stack.push(host(item.syntax.clone())),
            CLOSE_SYNTAX => {
                let done = stack.pop().expect("an open host");
                stack.last_mut().expect("a parent host").children.push(done);
            }
            _ => {
                let tok = item.token.and_then(|i| tokens.get(i));
                stack.last_mut().expect("a host").children.push(MatchTree {
                    syntax: item.syntax.clone(),
                    token: tok.map(|t| t.value.clone()),
                    node: tok.and_then(|t| t.node),
                    children: Vec::new(),
                });
            }
        }
    }
    while stack.len() > 1 {
        let done = stack.pop().unwrap();
        stack.last_mut().unwrap().children.push(done);
    }
    stack.pop().unwrap()
}

//! css-tree's lexer (`lib/lexer/Lexer.js`) over the data it is built from
//! (`lib/data.js`: mdn-data with css-tree's patch), and its `fork` with
//! more grammar (`syntax/config/mix.js`). The data is compiled into
//! `lexer_data.json` by scripts/gen-css-lexer-data.mjs; a test fails when
//! it is stale.

pub mod generic;
pub mod graph;
pub mod matcher;

use crate::css::generate::generate_tokens;
use crate::css::parser::{Loc, Node, Pos};
use crate::css::syntax::{self, SyntaxError, SyntaxNode};
use crate::css::tokenizer as t;
use crate::json::Value;
use generic::Generic;
use graph::{Arena, GNode, MatchSyntax};
use indexmap::IndexMap;
pub use matcher::{MatchTree, Thrown, Token};
use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

/// A dictionary in JS key order: a name kept in place when set again.
pub type Dict<V> = IndexMap<String, V>;

/// Where a descriptor's grammar comes from: text, or code (a generic type).
enum Source {
    Text(String),
    Generic(Rc<Generic>),
}

/// A property's, a type's or an at-rule part's grammar (`createDescriptor`),
/// parsed and turned into a match graph on first use.
pub struct Descriptor {
    pub kind: &'static str,
    pub name: String,
    source: Source,
    syntax: OnceCell<Result<Option<Rc<SyntaxNode>>, SyntaxError>>,
    graph: OnceCell<Result<usize, SyntaxError>>,
    match_ref: OnceCell<Result<Option<usize>, SyntaxError>>,
}

impl Descriptor {
    fn new(kind: &'static str, name: &str, source: Source) -> Descriptor {
        Descriptor { kind, name: name.to_string(), source, syntax: OnceCell::new(), graph: OnceCell::new(), match_ref: OnceCell::new() }
    }

    /// `descriptor.syntax`: the grammar tree, None for a generic type; the
    /// error css-tree throws when the grammar does not parse.
    pub fn syntax(&self) -> Result<Option<Rc<SyntaxNode>>, SyntaxError> {
        self.syntax
            .get_or_init(|| match &self.source {
                Source::Text(s) => syntax::parse(s).map(Some),
                Source::Generic(_) => Ok(None),
            })
            .clone()
    }

    /// The grammar as text (`definitionSyntax.generate(descriptor.syntax)`).
    pub fn syntax_text(&self) -> Option<String> {
        self.syntax().ok().flatten().map(|s| syntax::generate(&s))
    }

    fn reference(&self) -> MatchSyntax {
        MatchSyntax::Ref { ty: self.kind, name: self.name.clone() }
    }

    fn graph(&self, arena: &RefCell<Arena>) -> Result<usize, SyntaxError> {
        if let Some(g) = self.graph.get() {
            return g.clone();
        }
        let built = match &self.source {
            Source::Generic(g) => Ok(arena.borrow_mut().build_generic(g.clone(), Some(self.reference()))),
            Source::Text(_) => self.syntax().map(|s| arena.borrow_mut().build_graph(&s.expect("a text grammar"), Some(self.reference()))),
        };
        self.graph.get_or_init(|| built).clone()
    }

    /// `matchRef`: a property's graph for one item of its top-level
    /// comma-separated list, when its grammar is one.
    fn match_ref(&self, arena: &RefCell<Arena>) -> Result<Option<usize>, SyntaxError> {
        if self.kind != "Property" {
            return Ok(None);
        }
        if let Some(g) = self.match_ref.get() {
            return g.clone();
        }
        let built = self.syntax().map(|s| {
            let s = s?;
            let SyntaxNode::Group { terms, combinator, disallow_empty, explicit } = &*s else { return None };
            if *explicit || terms.len() != 1 {
                return None;
            }
            let SyntaxNode::Multiplier { comma: true, term, .. } = &*terms[0] else { return None };
            let single = Rc::new(SyntaxNode::Group { terms: vec![term.clone()], combinator: *combinator, disallow_empty: *disallow_empty, explicit: *explicit });
            Some(arena.borrow_mut().build_graph(&single, Some(self.reference())))
        });
        self.match_ref.get_or_init(|| built).clone()
    }
}

pub struct Atrule {
    pub name: String,
    pub prelude: Option<Descriptor>,
    pub descriptors: Option<Dict<Descriptor>>,
}

/// An at-rule's grammar in a lexer config.
#[derive(Clone, Debug, PartialEq)]
pub struct AtruleConfig {
    pub prelude: Option<String>,
    pub descriptors: Option<Dict<Option<String>>>,
}

/// What a lexer is built from (`types`, `properties`, `atrules`, as
/// css-tree's syntax config holds them).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub types: Dict<Option<String>>,
    pub properties: Dict<Option<String>>,
    pub atrules: Dict<AtruleConfig>,
}

/// A matched value's error (`result.error`).
#[derive(Clone, Debug, PartialEq)]
pub enum MatchError {
    /// A plain `Error`.
    Error(String),
    /// `SyntaxReferenceError`: an unknown property or type.
    Reference { message: String, reference: Option<String> },
    /// `SyntaxMatchError`: the value does not match.
    Match(SyntaxMatchError),
}

impl MatchError {
    pub fn name(&self) -> &'static str {
        match self {
            MatchError::Error(_) => "Error",
            MatchError::Reference { .. } => "SyntaxReferenceError",
            MatchError::Match(_) => "SyntaxMatchError",
        }
    }

    pub fn message(&self) -> String {
        match self {
            MatchError::Error(m) | MatchError::Reference { message: m, .. } => m.clone(),
            MatchError::Match(e) => e.message(),
        }
    }
}

/// css-tree's `SyntaxMatchError`.
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxMatchError {
    pub raw_message: String,
    /// The grammar, as text (`<generic>` for a generic type).
    pub syntax: String,
    pub css: String,
    pub mismatch_offset: usize,
    pub mismatch_length: usize,
    pub start: Pos,
    pub end: Pos,
}

impl SyntaxMatchError {
    pub fn message(&self) -> String {
        format!(
            "{}\n  syntax: {}\n   value: {}\n  --------{}^",
            self.raw_message,
            self.syntax,
            if self.css.is_empty() { "<empty string>" } else { &self.css },
            "-".repeat(self.mismatch_offset)
        )
    }
}

/// `lexer.match…()`'s answer.
#[derive(Clone, Debug)]
pub struct MatchResult<'a> {
    pub matched: Option<MatchTree<'a>>,
    /// The matcher's steps; None when the value was never matched.
    pub iterations: Option<usize>,
    pub error: Option<MatchError>,
}

impl<'a> MatchResult<'a> {
    fn error(error: MatchError) -> MatchResult<'a> {
        MatchResult { matched: None, iterations: None, error: Some(error) }
    }
}

/// The value to match: a parsed value, or text the lexer tokenizes.
#[derive(Clone, Copy)]
pub enum Input<'a> {
    Ast(&'a Node),
    Text(&'a str),
}

impl<'a> From<&'a Node> for Input<'a> {
    fn from(n: &'a Node) -> Self {
        Input::Ast(n)
    }
}

/// `names.property(name)`.
pub struct PropertyName {
    pub basename: String,
    pub name: String,
    pub hack: String,
    pub vendor: String,
    pub prefix: String,
    pub custom: bool,
}

fn is_custom_property(s: &[u16], offset: usize) -> bool {
    s.len() >= offset + 2 && s[offset] == 0x2D && s[offset + 1] == 0x2D
}

fn vendor_prefix(s: &[u16], offset: usize) -> Vec<u16> {
    if s.len() >= offset + 3 && s[offset] == 0x2D && s[offset + 1] != 0x2D {
        if let Some(i) = s[offset + 2..].iter().position(|&c| c == 0x2D) {
            return s[offset..offset + 2 + i + 1].to_vec();
        }
    }
    Vec::new()
}

/// `names.property(property)`.
pub fn property_name(property: &str) -> PropertyName {
    let p: Vec<u16> = property.encode_utf16().collect();
    let mut hack: Vec<u16> = p.first().map(|&c| vec![c]).unwrap_or_default();
    match hack.first() {
        Some(0x2F) => {
            if p.get(1) == Some(&0x2F) {
                hack = vec![0x2F, 0x2F];
            }
        }
        Some(0x5F) | Some(0x2A) | Some(0x24) | Some(0x23) | Some(0x2B) | Some(0x26) => {}
        _ => hack.clear(),
    }
    let custom = is_custom_property(&p, hack.len());
    let name: Vec<u16> = if custom { p.clone() } else { property.to_lowercase().encode_utf16().collect() };
    let vendor = if custom { Vec::new() } else { vendor_prefix(&name, hack.len()) };
    let prefix_len = (hack.len() + vendor.len()).min(name.len());
    let s = |u: &[u16]| String::from_utf16_lossy(u);
    PropertyName {
        basename: s(&name[prefix_len..]),
        name: s(&name[hack.len().min(name.len())..]),
        hack: s(&hack),
        vendor: s(&vendor),
        prefix: s(&name[..prefix_len]),
        custom,
    }
}

/// `names.keyword(keyword)`: (name, basename, vendor).
pub fn keyword_name(keyword: &str) -> (String, String, String) {
    let name = keyword.to_lowercase();
    let u: Vec<u16> = name.encode_utf16().collect();
    let vendor = if is_custom_property(&u, 0) { Vec::new() } else { vendor_prefix(&u, 0) };
    let basename = String::from_utf16_lossy(&u[vendor.len()..]);
    (name, basename, String::from_utf16_lossy(&vendor))
}

pub struct Lexer {
    arena: RefCell<Arena>,
    pub css_wide_keywords: Vec<String>,
    pub types: Dict<Descriptor>,
    pub properties: Dict<Descriptor>,
    pub atrules: Dict<Atrule>,
    css_wide_graph: usize,
    config: Config,
}

impl matcher::Syntaxes for Lexer {
    fn node(&self, i: usize) -> Rc<GNode> {
        self.arena.borrow().nodes[i].clone()
    }

    fn reference(&self, is_type: bool, name: &str) -> Result<Option<usize>, Thrown> {
        let dict = if is_type { &self.types } else { &self.properties };
        let Some(d) = dict.get(name) else { return Ok(None) };
        let thrown = |e: SyntaxError| Thrown(e.message);
        if let Some(r) = d.match_ref(&self.arena).map_err(thrown)? {
            return Ok(Some(r));
        }
        d.graph(&self.arena).map(Some).map_err(thrown)
    }
}

fn truthy(s: &Option<String>) -> Option<String> {
    s.clone().filter(|s| !s.is_empty())
}

impl Lexer {
    /// `new Lexer({generic: true, cssWideKeywords, types, atrules, properties})`.
    pub fn new(config: Config) -> Lexer {
        let mut types: Dict<Descriptor> = Dict::new();
        for (name, s) in &config.types {
            if let Some(s) = truthy(s) {
                types.insert(name.clone(), Descriptor::new("Type", name, Source::Text(s)));
            }
        }
        for (name, g) in generic::generic_types() {
            types.insert(name.clone(), Descriptor::new("Type", &name, Source::Generic(Rc::new(g))));
        }
        let mut atrules: Dict<Atrule> = Dict::new();
        for (name, a) in &config.atrules {
            let prelude = truthy(&a.prelude).map(|p| Descriptor::new("AtrulePrelude", name, Source::Text(p)));
            let descriptors = a.descriptors.as_ref().map(|ds| {
                ds.iter().filter_map(|(d, s)| truthy(s).map(|s| (d.clone(), Descriptor::new("AtruleDescriptor", d, Source::Text(s))))).collect()
            });
            atrules.insert(name.clone(), Atrule { name: name.clone(), prelude, descriptors });
        }
        let mut properties: Dict<Descriptor> = Dict::new();
        for (name, s) in &config.properties {
            if let Some(s) = truthy(s) {
                properties.insert(name.clone(), Descriptor::new("Property", name, Source::Text(s)));
            }
        }
        let css_wide_keywords: Vec<String> = generic::CSS_WIDE_KEYWORDS.iter().map(|s| s.to_string()).collect();
        let mut arena = Arena::default();
        let css_wide_graph = arena.build_text(&css_wide_keywords.join(" |  ")).expect("the CSS-wide keywords parse");
        Lexer { arena: RefCell::new(arena), css_wide_keywords, types, properties, atrules, css_wide_graph, config }
    }

    /// The lexer css-tree builds from its own data (`cssTree.lexer`).
    pub fn base() -> Rc<Lexer> {
        thread_local! {
            static BASE: Rc<Lexer> = Rc::new(Lexer::new(data().config.clone()));
        }
        BASE.with(|l| l.clone())
    }

    /// css-tree's lexer forked with the current specifications' grammar
    /// (`cssTree.fork(require('@csstools/css-syntax-patches-for-csstree').next).lexer`).
    pub fn current() -> Rc<Lexer> {
        thread_local! {
            static CURRENT: Rc<Lexer> = Rc::new(Lexer::base().fork(&data().next));
        }
        CURRENT.with(|l| l.clone())
    }

    /// `fork(extension)`: this lexer's config mixed with `extension`.
    pub fn fork(&self, extension: &Config) -> Lexer {
        Lexer::new(mix(&self.config, extension))
    }

    /// `lexer.getProperty(name)`: by its lower-case name, or its name
    /// without a vendor prefix.
    pub fn get_property(&self, name: &str) -> Option<&Descriptor> {
        let p = property_name(name);
        if !p.vendor.is_empty() {
            return self.properties.get(&p.name).or_else(|| self.properties.get(&p.basename));
        }
        self.properties.get(&p.name)
    }

    /// `lexer.getType(name)`.
    pub fn get_type(&self, name: &str) -> Option<&Descriptor> {
        self.types.get(name)
    }

    /// `lexer.getAtrule(name)`.
    pub fn get_atrule(&self, name: &str) -> Option<&Atrule> {
        let (name, basename, vendor) = keyword_name(name);
        if !vendor.is_empty() {
            return self.atrules.get(&name).or_else(|| self.atrules.get(&basename));
        }
        self.atrules.get(&name)
    }

    /// `Object.keys(lexer.properties)`.
    pub fn property_names(&self) -> impl Iterator<Item = &str> {
        self.properties.keys().map(|k| k.as_str())
    }

    /// `lexer.matchProperty(propertyName, value)`.
    pub fn match_property<'a>(&self, property: &str, value: impl Into<Input<'a>>) -> Result<MatchResult<'a>, Thrown> {
        if property_name(property).custom {
            return Ok(MatchResult::error(MatchError::Error("Lexer matching doesn't applicable for custom properties".into())));
        }
        let Some(d) = self.get_property(property) else {
            return Ok(MatchResult::error(MatchError::Reference { message: format!("Unknown property `{property}`"), reference: Some(property.into()) }));
        };
        self.match_syntax(d, value.into(), true)
    }

    /// `lexer.matchType(typeName, value)`.
    pub fn match_type<'a>(&self, ty: &str, value: impl Into<Input<'a>>) -> Result<MatchResult<'a>, Thrown> {
        let Some(d) = self.get_type(ty) else {
            return Ok(MatchResult::error(MatchError::Reference { message: format!("Unknown type `{ty}`"), reference: Some(ty.into()) }));
        };
        self.match_syntax(d, value.into(), false)
    }

    /// `lexer.match(syntax, value)` for a grammar given as text.
    pub fn match_grammar<'a>(&self, grammar: &str, value: impl Into<Input<'a>>) -> Result<MatchResult<'a>, Thrown> {
        let d = Descriptor::new("Type", "anonymous", Source::Text(grammar.to_string()));
        self.match_syntax(&d, value.into(), false)
    }

    /// `lexer.matchAtrulePrelude(atruleName, prelude)`.
    pub fn match_atrule_prelude<'a>(&self, atrule: &str, prelude: Option<Input<'a>>) -> Result<MatchResult<'a>, Thrown> {
        let Some(a) = self.get_atrule(atrule) else {
            return Ok(MatchResult::error(MatchError::Reference { message: format!("Unknown at-rule `@{atrule}`"), reference: Some(format!("@{atrule}")) }));
        };
        match (&a.prelude, prelude) {
            (None, Some(_)) => Ok(MatchResult::error(MatchError::Error(format!("At-rule `@{atrule}` should not contain a prelude")))),
            (None, None) => Ok(MatchResult { matched: None, iterations: None, error: None }),
            (Some(p), None) => {
                let empty = self.match_syntax(p, Input::Text(""), false)?;
                if empty.matched.is_none() {
                    return Ok(MatchResult::error(MatchError::Error(format!("At-rule `@{atrule}` should contain a prelude"))));
                }
                Ok(empty)
            }
            (Some(p), Some(v)) => self.match_syntax(p, v, false),
        }
    }

    /// `lexer.matchAtruleDescriptor(atruleName, descriptorName, value)`.
    pub fn match_atrule_descriptor<'a>(&self, atrule: &str, descriptor: &str, value: impl Into<Input<'a>>) -> Result<MatchResult<'a>, Thrown> {
        let Some(a) = self.get_atrule(atrule) else {
            return Ok(MatchResult::error(MatchError::Reference { message: format!("Unknown at-rule `@{atrule}`"), reference: Some(format!("@{atrule}")) }));
        };
        let Some(ds) = &a.descriptors else {
            return Ok(MatchResult::error(MatchError::Error(format!("At-rule `@{atrule}` has no known descriptors"))));
        };
        let (name, basename, _) = keyword_name(descriptor);
        let Some(d) = ds.get(&name).or_else(|| ds.get(&basename)) else {
            return Ok(MatchResult::error(MatchError::Reference { message: format!("Unknown at-rule descriptor `{descriptor}`"), reference: Some(descriptor.into()) }));
        };
        self.match_syntax(d, value.into(), false)
    }

    /// `matchSyntax(lexer, syntax, value, useCssWideKeywords)`.
    fn match_syntax<'a>(&self, d: &Descriptor, value: Input<'a>, css_wide: bool) -> Result<MatchResult<'a>, Thrown> {
        let tokens = prepare_tokens(value)?;
        if tokens.iter().any(|t| t.value.to_lowercase() == "var(") {
            return Ok(MatchResult::error(MatchError::Error("Matching for a tree with var() is not supported".into())));
        }
        let mut outcome = None;
        if css_wide {
            let o = matcher::match_as_tree(&tokens, self.css_wide_graph, self)?;
            if o.matched.is_some() {
                outcome = Some(o);
            }
        }
        let o = match outcome {
            Some(o) => o,
            None => {
                let graph = d.graph(&self.arena).map_err(|e| Thrown(e.message))?;
                let o = matcher::match_as_tree(&tokens, graph, self)?;
                if o.matched.is_none() {
                    let syntax = d.syntax().map_err(|e| Thrown(e.message))?;
                    let node = match value {
                        Input::Ast(n) => Some(n),
                        Input::Text(_) => None,
                    };
                    let error = syntax_match_error(o.reason, syntax.as_deref(), node, &tokens, o.longest_match);
                    return Ok(MatchResult { matched: None, iterations: Some(o.iterations), error: Some(MatchError::Match(error)) });
                }
                o
            }
        };
        Ok(MatchResult { matched: o.matched, iterations: Some(o.iterations), error: None })
    }
}

/// `prepareTokens(value, syntax)`.
pub fn prepare_tokens(value: Input<'_>) -> Result<Vec<Token<'_>>, Thrown> {
    match value {
        Input::Text(s) => {
            let u: Vec<u16> = s.encode_utf16().collect();
            let mut out = Vec::new();
            t::tokenize(&u, |ty, a, b| out.push(Token::new(ty, String::from_utf16_lossy(&u[a..b]), None)));
            Ok(out)
        }
        Input::Ast(n) => Ok(generate_tokens(n).map_err(|e| Thrown(e.0))?.into_iter().map(|g| Token::new(g.ty, g.value, g.node)).collect()),
    }
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `buildLoc(loc, extra)`.
fn build_loc(at: Pos, extra: Option<&str>) -> Pos {
    let mut loc = at;
    if let Some(extra) = extra.filter(|e| !e.is_empty()) {
        let u: Vec<u16> = extra.encode_utf16().collect();
        let mut lines: Vec<Vec<u16>> = vec![Vec::new()];
        let mut i = 0;
        while i < u.len() {
            match u[i] {
                0x0A | 0x0C => lines.push(Vec::new()),
                0x0D => {
                    if u.get(i + 1) == Some(&0x0A) {
                        i += 1;
                    }
                    lines.push(Vec::new());
                }
                c => lines.last_mut().unwrap().push(c),
            }
            i += 1;
        }
        loc.offset += u.len();
        loc.line += lines.len() - 1;
        loc.column = if lines.len() == 1 { loc.column + u.len() } else { lines.last().unwrap().len() + 1 };
    }
    loc
}

fn from_loc(node: Option<&Node>, end: bool) -> Option<Pos> {
    node.and_then(|n| n.loc).map(|l: Loc| if end { l.end } else { l.start })
}

/// `new SyntaxMatchError(message, syntax, node, matchResult)`, with
/// `locateMismatch`.
fn syntax_match_error(reason: &str, syntax: Option<&SyntaxNode>, node: Option<&Node>, tokens: &[Token], longest: usize) -> SyntaxMatchError {
    let default = Pos { offset: 0, line: 1, column: 1 };
    let mismatch_node = if longest < tokens.len() { tokens[longest].node } else { None };
    let bad = mismatch_node.filter(|m| !node.map_or(false, |n| std::ptr::eq(*m, n)));
    let mut mismatch_offset = 0;
    let mut mismatch_length = 0;
    let mut entries = 0;
    let mut css = String::new();
    for (i, tok) in tokens.iter().enumerate() {
        if i == longest {
            mismatch_length = tok.v.len();
            mismatch_offset = utf16_len(&css);
        }
        if let Some(b) = bad {
            if tok.node.map_or(false, |n| std::ptr::eq(n, b)) {
                if i <= longest {
                    entries += 1;
                } else {
                    entries = 0;
                }
            }
        }
        css.push_str(&tok.value);
    }
    let (start, end);
    if longest == tokens.len() || entries > 1 {
        let s = from_loc(bad.or(node), true).unwrap_or_else(|| build_loc(default, Some(&css)));
        start = s;
        end = build_loc(s, None);
    } else {
        let css_u: Vec<u16> = css.encode_utf16().collect();
        let before = String::from_utf16_lossy(&css_u[..mismatch_offset.min(css_u.len())]);
        let s = from_loc(bad, false).unwrap_or_else(|| build_loc(from_loc(node, false).unwrap_or(default), Some(&before)));
        start = s;
        let span = String::from_utf16_lossy(&css_u[mismatch_offset.min(css_u.len())..(mismatch_offset + mismatch_length).min(css_u.len())]);
        end = from_loc(bad, true).unwrap_or_else(|| build_loc(s, Some(&span)));
    }
    SyntaxMatchError {
        raw_message: reason.to_string(),
        syntax: syntax.map_or("<generic>".to_string(), syntax::generate),
        css,
        mismatch_offset,
        mismatch_length,
        start,
        end,
    }
}

// --- data ---

/// The data css-tree's lexers are built from.
pub struct Data {
    pub config: Config,
    pub next: Config,
    /// mdn-data's property records (`mdn-data/css/properties.json`), with
    /// the fields the CLI reads: syntax, initial, computed, status.
    pub mdn_properties: crate::json::Map<String, Value>,
}

/// The embedded data, read once.
pub fn data() -> &'static Data {
    static D: std::sync::OnceLock<Data> = std::sync::OnceLock::new();
    D.get_or_init(|| {
        let v: Value = serde_json::from_str(include_str!("../lexer_data.json")).expect("lexer_data.json parses");
        build_data(&v)
    })
}

fn obj(v: Option<&Value>) -> crate::json::Map<String, Value> {
    v.and_then(|v| v.as_object()).cloned().unwrap_or_default()
}

fn js_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map_or(false, |f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn str_of(v: Option<&Value>) -> Option<String> {
    v.and_then(|v| v.as_str()).map(String::from)
}

/// `/^\s*\|/`.
fn extends(s: &str) -> bool {
    s.trim_start_matches(is_js_space).starts_with('|')
}

fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{FEFF}'
}

/// `s.replace(/^\s*\|\s*/, '')`.
fn strip_extends(s: &str) -> String {
    if !extends(s) {
        return s.to_string();
    }
    s.trim_start_matches(is_js_space)[1..].trim_start_matches(is_js_space).to_string()
}

/// `patchDictionary(dict, patchDict)` (lib/data.js).
fn patch_dictionary(dict: &crate::json::Map<String, Value>, patch: &crate::json::Map<String, Value>) -> Dict<Option<String>> {
    let mut result: Dict<Option<String>> = Dict::new();
    for (k, v) in dict {
        if js_truthy(v) {
            let s = match v.get("syntax") {
                Some(s) if js_truthy(s) => s.as_str().map(String::from),
                _ => v.as_str().map(String::from),
            };
            result.insert(k.clone(), s);
        }
    }
    for (k, p) in patch {
        let syntax = p.get("syntax").filter(|s| js_truthy(s)).and_then(|s| s.as_str());
        if dict.contains_key(k) {
            match syntax {
                Some(s) => {
                    let v = if extends(s) {
                        let base = result.get(k).cloned().flatten().unwrap_or_else(|| "undefined".into());
                        format!("{base} {}", s.trim_matches(is_js_space))
                    } else {
                        s.to_string()
                    };
                    result.insert(k.clone(), Some(v));
                }
                None => {
                    result.shift_remove(k);
                }
            }
        } else if let Some(s) = syntax {
            result.insert(k.clone(), Some(strip_extends(s)));
        }
    }
    result
}

/// An at-rule's prelude grammar from its mdn-data syntax (`preprocessAtrules`):
/// the text after the name, up to a `;` or `{`, with any block cut out.
fn atrule_prelude(syntax: &str) -> Option<String> {
    let s = syntax.trim_matches(is_js_space);
    let u: Vec<char> = s.chars().collect();
    let mut text: Vec<char> = u.clone();
    if let Some(open) = u.iter().position(|&c| c == '{') {
        if let Some(close) = u.iter().rposition(|&c| c == '}') {
            if close > open + 1 {
                text = u[..open].iter().chain(u[close + 1..].iter()).copied().collect();
            }
        }
    }
    if text.first() != Some(&'@') {
        return None;
    }
    let mut i = 1;
    let name_start = i;
    while i < text.len() && !is_js_space(text[i]) {
        i += 1;
    }
    if i == name_start || i >= text.len() {
        return None;
    }
    while i < text.len() && is_js_space(text[i]) {
        i += 1;
    }
    let rest: String = text[i..].iter().take_while(|&&c| c != ';' && c != '{').collect();
    let p = rest.trim_matches(is_js_space).to_string();
    if p.is_empty() {
        None
    } else {
        Some(p)
    }
}

/// `preprocessPatchAtrulesDescritors(declarations)`.
fn patch_descriptors(declarations: Option<&Value>) -> crate::json::Map<String, Value> {
    let mut out = crate::json::Map::new();
    for (k, v) in obj(declarations) {
        let v = if v.is_string() { serde_json::json!({ "syntax": v }) } else { v };
        out.insert(k, v);
    }
    out
}

/// `patchAtrules(dict, patchDict)` over `preprocessAtrules(mdnAtrules)`.
fn patch_atrules(mdn: &crate::json::Map<String, Value>, patch: &crate::json::Map<String, Value>) -> Dict<AtruleConfig> {
    // preprocessAtrules: name without `@`, prelude, descriptor syntaxes.
    let mut dict: Dict<(Option<String>, Option<crate::json::Map<String, Value>>)> = Dict::new();
    for (name, a) in mdn {
        let descriptors = a.get("descriptors").filter(|d| js_truthy(d)).map(|d| {
            obj(Some(d)).into_iter().map(|(k, r)| (k, r.get("syntax").cloned().unwrap_or(Value::Null))).collect::<crate::json::Map<String, Value>>()
        });
        let prelude = atrule_prelude(a.get("syntax").and_then(|s| s.as_str()).unwrap_or(""));
        dict.insert(name.chars().skip(1).collect(), (prelude, descriptors));
    }
    let mut result: Dict<AtruleConfig> = Dict::new();
    for (key, (prelude, descriptors)) in &dict {
        if patch.get(key).map_or(false, |p| p.is_null()) {
            continue;
        }
        let at_patch = patch.get(key).filter(|p| js_truthy(p)).cloned().unwrap_or(serde_json::json!({}));
        let prelude = if patch.contains_key(key) && at_patch.get("prelude").is_some() {
            str_of(at_patch.get("prelude"))
        } else {
            prelude.clone()
        };
        let descriptors = patch_dictionary(&descriptors.clone().unwrap_or_default(), &patch_descriptors(at_patch.get("descriptors")));
        result.insert(key.clone(), AtruleConfig { prelude, descriptors: Some(descriptors) });
    }
    for (key, p) in patch {
        if js_truthy(p) && !dict.contains_key(key) {
            let descriptors = p.get("descriptors").filter(|d| js_truthy(d)).map(|d| patch_dictionary(&crate::json::Map::new(), &patch_descriptors(Some(d))));
            result.insert(key.clone(), AtruleConfig { prelude: str_of(p.get("prelude")).filter(|s| !s.is_empty()), descriptors });
        }
    }
    result
}

/// `appendOrSet(a, b)` (syntax/config/mix.js).
fn append_or_set(a: Option<&String>, b: Option<&str>) -> Option<String> {
    if let Some(b) = b {
        if extends(b) {
            return Some(match a {
                Some(a) => format!("{a}{b}"),
                None => strip_extends(b),
            });
        }
    }
    b.filter(|b| !b.is_empty()).map(String::from)
}

/// `mix(dest, src)` for the parts a lexer reads.
pub fn mix(dest: &Config, src: &Config) -> Config {
    let mut out = dest.clone();
    for (name, s) in &src.types {
        let v = append_or_set(out.types.get(name).and_then(|v| v.as_ref()), s.as_deref());
        out.types.insert(name.clone(), v);
    }
    for (name, s) in &src.properties {
        let v = append_or_set(out.properties.get(name).and_then(|v| v.as_ref()), s.as_deref());
        out.properties.insert(name.clone(), v);
    }
    for (name, a) in &src.atrules {
        let exists = out.atrules.get(name).cloned();
        let mut current = AtruleConfig {
            prelude: exists.as_ref().and_then(|e| e.prelude.clone()).filter(|p| !p.is_empty()),
            descriptors: Some(exists.and_then(|e| e.descriptors).unwrap_or_default()),
        };
        current.prelude = match a.prelude.as_deref().filter(|p| !p.is_empty()) {
            Some(p) => append_or_set(current.prelude.as_ref(), Some(p)),
            None => current.prelude,
        };
        let ds = current.descriptors.get_or_insert_with(Dict::new);
        for (d, v) in a.descriptors.iter().flatten() {
            let nv = match v.as_deref().filter(|v| !v.is_empty()) {
                Some(v) => append_or_set(ds.get(d).and_then(|x| x.as_ref()), Some(v)),
                None => None,
            };
            ds.insert(d.clone(), nv);
        }
        if ds.is_empty() {
            current.descriptors = None;
        }
        out.atrules.insert(name.clone(), current);
    }
    out
}

fn config_of(v: &Value) -> Config {
    let dict = |k: &str| -> Dict<Option<String>> { obj(v.get(k)).into_iter().map(|(k, s)| (k, s.as_str().map(String::from))).collect() };
    let atrules = obj(v.get("atrules"))
        .into_iter()
        .map(|(k, a)| {
            let descriptors = a.get("descriptors").filter(|d| js_truthy(d)).map(|d| obj(Some(d)).into_iter().map(|(k, s)| (k, s.as_str().map(String::from))).collect());
            (k, AtruleConfig { prelude: str_of(a.get("prelude")), descriptors })
        })
        .collect();
    Config { types: dict("types"), properties: dict("properties"), atrules }
}

fn build_data(v: &Value) -> Data {
    let mdn = &v["mdn"];
    let patch = &v["patch"];
    let definitions = Config {
        types: patch_dictionary(&obj(mdn.get("syntaxes")), &obj(patch.get("types"))),
        properties: patch_dictionary(&obj(mdn.get("properties")), &obj(patch.get("properties"))),
        atrules: patch_atrules(&obj(mdn.get("atrules")), &obj(patch.get("atrules"))),
    };
    // createSyntax(mix({}, config)): the dictionaries as mix copies them.
    let config = mix(&Config::default(), &definitions);
    Data { config, next: config_of(&v["next"]), mdn_properties: obj(mdn.get("properties")) }
}

#[cfg(test)]
mod tests {
    use crate::json::{Map, Value};
    use std::path::{Path, PathBuf};

    fn read_json(p: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    fn resolve_from(spec: &str, from: &Path) -> Option<PathBuf> {
        match crate::js::resolve::resolve(spec, from, crate::js::resolve::Mode::Cjs).ok()? {
            crate::js::resolve::Resolved::File(p) => Some(p),
            _ => None,
        }
    }

    fn pick(record: &Value, fields: &[&str]) -> Value {
        let mut out = Map::new();
        for f in fields {
            if let Some(v) = record.get(*f) {
                out.insert(f.to_string(), v.clone());
            }
        }
        Value::Object(out)
    }

    /// lexer_data.json is what scripts/gen-css-lexer-data.mjs makes of the
    /// css-tree, mdn-data and syntax patches installed beside the CLI.
    #[test]
    fn lexer_data_is_current() {
        let cli = crate::cli::env::cli_root();
        let Some(pkg) = resolve_from("css-tree/package.json", &cli.join("package.json")) else { return };
        let Some(patches) = resolve_from("@csstools/css-syntax-patches-for-csstree/package.json", &cli.join("package.json")) else { return };
        let mdn = |name: &str| read_json(&resolve_from(&format!("mdn-data/css/{name}.json"), &pkg).unwrap());
        let map = |v: Value, f: &dyn Fn(&Value) -> Value| -> Value {
            Value::Object(v.as_object().unwrap().iter().map(|(k, r)| (k.clone(), f(r))).collect())
        };
        let atrule = |r: &Value| {
            let mut out = pick(r, &["syntax"]);
            if let Some(d) = r.get("descriptors").filter(|d| !d.is_null()) {
                let ds: Map<String, Value> = d.as_object().unwrap().iter().map(|(k, x)| (k.clone(), pick(x, &["syntax"]))).collect();
                out.as_object_mut().unwrap().insert("descriptors".into(), Value::Object(ds));
            }
            out
        };
        let mut want = Map::new();
        want.insert("cssTree".into(), read_json(&pkg)["version"].clone());
        want.insert("mdnData".into(), read_json(&resolve_from("mdn-data/package.json", &pkg).unwrap())["version"].clone());
        want.insert("syntaxPatches".into(), read_json(&patches)["version"].clone());
        let mut m = Map::new();
        m.insert("syntaxes".into(), map(mdn("syntaxes"), &|r| pick(r, &["syntax"])));
        m.insert("properties".into(), map(mdn("properties"), &|r| pick(r, &["syntax", "initial", "computed", "status"])));
        m.insert("atrules".into(), map(mdn("at-rules"), &atrule));
        want.insert("mdn".into(), Value::Object(m));
        want.insert("patch".into(), read_json(&pkg.parent().unwrap().join("data").join("patch.json")));
        want.insert("next".into(), read_json(&patches.parent().unwrap().join("dist").join("index.json"))["next"].clone());
        let embedded: Value = serde_json::from_str(include_str!("../lexer_data.json")).unwrap();
        assert!(embedded == Value::Object(want), "lexer_data.json is stale: run node scripts/gen-css-lexer-data.mjs");
    }
}

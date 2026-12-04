//! css-tree's match graph (`lib/lexer/match-graph.js`): a grammar turned
//! into a graph of conditions the matcher walks. The graph lives in an
//! arena; a node is its index, and `MATCH`, `MISMATCH` and `DISALLOW_EMPTY`
//! are the first three.

use super::generic::Generic;
use crate::css::syntax::{self, Combinator, SyntaxNode};
use std::collections::HashMap;
use std::rc::Rc;

pub const MATCH: usize = 0;
pub const MISMATCH: usize = 1;
pub const DISALLOW_EMPTY: usize = 2;
const UNSET: usize = usize::MAX;

/// What a matched tree node or a graph root names: a descriptor
/// (`{type: 'Property', name: 'font'}`) or a node of a grammar.
#[derive(Clone, Debug, PartialEq)]
pub enum MatchSyntax {
    Ref { ty: &'static str, name: String },
    Node(Rc<SyntaxNode>),
}

impl MatchSyntax {
    /// `syntax.type`.
    pub fn type_name(&self) -> &str {
        match self {
            MatchSyntax::Ref { ty, .. } => ty,
            MatchSyntax::Node(n) => n.type_name(),
        }
    }

    /// `syntax.name`.
    pub fn name(&self) -> Option<&str> {
        match self {
            MatchSyntax::Ref { name, .. } => Some(name),
            MatchSyntax::Node(n) => n.name(),
        }
    }

    /// The grammar node, when it is one.
    pub fn node(&self) -> Option<&Rc<SyntaxNode>> {
        match self {
            MatchSyntax::Node(n) => Some(n),
            MatchSyntax::Ref { .. } => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum GNode {
    Match,
    Mismatch,
    DisallowEmpty,
    MatchGraph { root: usize, syntax: Option<MatchSyntax> },
    If { cond: usize, then: usize, otherwise: usize },
    Enum { map: HashMap<String, usize> },
    MatchOnce { terms: Vec<usize>, all: bool },
    Generic(Rc<Generic>),
    Type { name: String, syntax: Rc<SyntaxNode> },
    Property { name: String, syntax: Rc<SyntaxNode> },
    Keyword { name: String, syntax: Rc<SyntaxNode> },
    AtKeyword { name: String, syntax: Rc<SyntaxNode> },
    Function { name: String, syntax: Rc<SyntaxNode> },
    Token { value: String, syntax: Rc<SyntaxNode> },
    Str { value: String, syntax: Rc<SyntaxNode> },
    Comma { syntax: Rc<SyntaxNode> },
}

pub struct Arena {
    pub nodes: Vec<Rc<GNode>>,
}

impl Default for Arena {
    fn default() -> Self {
        Arena { nodes: vec![Rc::new(GNode::Match), Rc::new(GNode::Mismatch), Rc::new(GNode::DisallowEmpty)] }
    }
}

fn is_function_type(name: &str) -> bool {
    let u: Vec<u16> = name.encode_utf16().collect();
    u.len() > 2 && u[u.len() - 2] == 0x28 && u[u.len() - 1] == 0x29
}

impl Arena {
    fn push(&mut self, n: GNode) -> usize {
        self.nodes.push(Rc::new(n));
        self.nodes.len() - 1
    }

    fn create_condition(&mut self, mut cond: usize, mut then: usize, otherwise: usize) -> usize {
        if then == MATCH && otherwise == MISMATCH {
            return cond;
        }
        if cond == MATCH && then == MATCH && otherwise == MATCH {
            return cond;
        }
        if let GNode::If { cond: c, then: t, otherwise: o } = *self.nodes[cond] {
            if o == MISMATCH && then == MATCH {
                then = t;
                cond = c;
            }
        }
        self.push(GNode::If { cond, then, otherwise })
    }

    fn is_enum_capable(&self, i: usize) -> Option<String> {
        match &*self.nodes[i] {
            GNode::Keyword { name, .. } | GNode::AtKeyword { name, .. } | GNode::Function { name, .. } => Some(name.clone()),
            GNode::Type { name, .. } if is_function_type(name) => Some(name.clone()),
            _ => None,
        }
    }

    fn build_group(&mut self, combinator: Combinator, terms: &[usize], at_least_one: bool) -> usize {
        match combinator {
            Combinator::Juxtapose => {
                let mut result = MATCH;
                for &term in terms.iter().rev() {
                    result = self.create_condition(term, result, MISMATCH);
                }
                result
            }
            Combinator::One => {
                let mut result = MISMATCH;
                let mut map: Option<usize> = None;
                for i in (0..terms.len()).rev() {
                    let term = terms[i];
                    if let Some(name) = self.is_enum_capable(term) {
                        if map.is_none() && i > 0 && self.is_enum_capable(terms[i - 1]).is_some() {
                            let e = self.push(GNode::Enum { map: HashMap::new() });
                            map = Some(e);
                            result = self.create_condition(e, MATCH, result);
                        }
                        if let Some(e) = map {
                            let key = if is_function_type(&name) { name[..name.len() - 1].to_string() } else { name }.to_lowercase();
                            if let GNode::Enum { map } = Rc::make_mut(&mut self.nodes[e]) {
                                if !map.contains_key(&key) {
                                    map.insert(key, term);
                                    continue;
                                }
                            }
                        }
                    }
                    map = None;
                    result = self.create_condition(term, MATCH, result);
                }
                result
            }
            Combinator::All | Combinator::Any => {
                if terms.len() > 5 {
                    return self.push(GNode::MatchOnce { terms: terms.to_vec(), all: combinator == Combinator::All });
                }
                let mut result = if combinator == Combinator::Any && at_least_one { MATCH } else { MISMATCH };
                for &term in terms.iter().rev() {
                    let then = if terms.len() > 1 {
                        let rest: Vec<usize> = terms.iter().copied().filter(|&t| t != term).collect();
                        self.build_group(combinator, &rest, combinator == Combinator::Any)
                    } else {
                        MATCH
                    };
                    result = self.create_condition(term, then, result);
                }
                result
            }
        }
    }

    fn build_multiplier(&mut self, node: &Rc<SyntaxNode>, comma: bool, min: u32, max: u32, term: &Rc<SyntaxNode>) -> usize {
        let mut result = MATCH;
        let mut match_term = self.build(term);
        if max == 0 {
            match_term = self.create_condition(match_term, DISALLOW_EMPTY, MISMATCH);
            result = self.create_condition(match_term, UNSET, MISMATCH);
            let then = self.create_condition(MATCH, MATCH, result);
            if let GNode::If { then: t, .. } = Rc::make_mut(&mut self.nodes[result]) {
                *t = then;
            }
            if comma {
                let c = self.push(GNode::Comma { syntax: node.clone() });
                let other = self.create_condition(c, result, MISMATCH);
                if let GNode::If { otherwise, .. } = Rc::make_mut(&mut self.nodes[then]) {
                    *otherwise = other;
                }
            }
        } else {
            let mut i = if min == 0 { 1 } else { min };
            while i <= max {
                if comma && result != MATCH {
                    let c = self.push(GNode::Comma { syntax: node.clone() });
                    result = self.create_condition(c, result, MISMATCH);
                }
                let inner = self.create_condition(MATCH, MATCH, result);
                result = self.create_condition(match_term, inner, MISMATCH);
                i += 1;
            }
        }
        if min == 0 {
            result = self.create_condition(MATCH, MATCH, result);
        } else {
            for _ in 0..min.saturating_sub(1) {
                if comma && result != MATCH {
                    let c = self.push(GNode::Comma { syntax: node.clone() });
                    result = self.create_condition(c, result, MISMATCH);
                }
                result = self.create_condition(match_term, result, MISMATCH);
            }
        }
        result
    }

    /// `replaceTypeInGraph`.
    fn replace_types(&mut self, node: usize, with: &HashMap<&str, usize>, visited: &mut Vec<bool>) -> usize {
        if visited.len() < self.nodes.len() {
            visited.resize(self.nodes.len(), false);
        }
        if !visited[node] {
            visited[node] = true;
            match (*self.nodes[node]).clone() {
                GNode::If { cond, then, otherwise } => {
                    let c = self.replace_types(cond, with, visited);
                    let t = self.replace_types(then, with, visited);
                    let o = self.replace_types(otherwise, with, visited);
                    *Rc::make_mut(&mut self.nodes[node]) = GNode::If { cond: c, then: t, otherwise: o };
                }
                GNode::Type { name, .. } => {
                    if let Some(&r) = with.get(name.as_str()) {
                        return r;
                    }
                }
                _ => {}
            }
        }
        node
    }

    /// `buildMatchGraphInternal` for a grammar node.
    pub fn build(&mut self, node: &Rc<SyntaxNode>) -> usize {
        match &**node {
            SyntaxNode::Group { terms, combinator, disallow_empty, .. } => {
                let built: Vec<usize> = terms.iter().map(|t| self.build(t)).collect();
                let mut result = self.build_group(*combinator, &built, false);
                if *disallow_empty {
                    result = self.create_condition(result, DISALLOW_EMPTY, MISMATCH);
                }
                result
            }
            SyntaxNode::Multiplier { comma, min, max, term } => self.build_multiplier(node, *comma, *min, *max, term),
            SyntaxNode::Boolean { term } => {
                let term = self.build(term);
                let kw = |n: &str| Rc::new(SyntaxNode::Keyword { name: n.into() });
                let ty = |n: &str| Rc::new(SyntaxNode::Type { name: n.into(), opts: None });
                let g = |terms: Vec<Rc<SyntaxNode>>, c: Combinator| Rc::new(SyntaxNode::Group { terms, combinator: c, disallow_empty: false, explicit: false });
                let star = |term: Rc<SyntaxNode>| Rc::new(SyntaxNode::Multiplier { comma: false, min: 0, max: 0, term });
                let j = Combinator::Juxtapose;
                let match_syntax = g(
                    vec![
                        g(vec![kw("not"), ty("!boolean-group")], j),
                        g(
                            vec![
                                ty("!boolean-group"),
                                g(vec![star(g(vec![kw("and"), ty("!boolean-group")], j)), star(g(vec![kw("or"), ty("!boolean-group")], j))], Combinator::One),
                            ],
                            j,
                        ),
                    ],
                    Combinator::One,
                );
                let match_node = self.build(&match_syntax);
                let group_syntax = g(
                    vec![
                        ty("!term"),
                        g(vec![Rc::new(SyntaxNode::Token { value: "(".into() }), ty("!self"), Rc::new(SyntaxNode::Token { value: ")".into() })], j),
                        ty("general-enclosed"),
                    ],
                    Combinator::One,
                );
                let boolean_group = self.build(&group_syntax);
                let mut visited = Vec::new();
                let with: HashMap<&str, usize> = [("!term", term), ("!self", match_node)].into_iter().collect();
                self.replace_types(boolean_group, &with, &mut visited);
                let mut visited = Vec::new();
                let with: HashMap<&str, usize> = [("!boolean-group", boolean_group)].into_iter().collect();
                self.replace_types(match_node, &with, &mut visited);
                match_node
            }
            SyntaxNode::Type { name, .. } => self.push(GNode::Type { name: name.clone(), syntax: node.clone() }),
            SyntaxNode::Property { name } => self.push(GNode::Property { name: name.clone(), syntax: node.clone() }),
            SyntaxNode::Keyword { name } => self.push(GNode::Keyword { name: name.to_lowercase(), syntax: node.clone() }),
            SyntaxNode::AtKeyword { name } => self.push(GNode::AtKeyword { name: format!("@{}", name.to_lowercase()), syntax: node.clone() }),
            SyntaxNode::Function { name } => self.push(GNode::Function { name: format!("{}(", name.to_lowercase()), syntax: node.clone() }),
            SyntaxNode::String { value } => {
                let u: Vec<u16> = value.encode_utf16().collect();
                if u.len() == 3 {
                    return self.push(GNode::Token { value: String::from_utf16_lossy(&u[1..2]), syntax: node.clone() });
                }
                let inner = if u.len() >= 2 { String::from_utf16_lossy(&u[1..u.len() - 1]) } else { String::new() };
                self.push(GNode::Str { value: inner.replace("\\'", "'"), syntax: node.clone() })
            }
            SyntaxNode::Token { value } => self.push(GNode::Token { value: value.clone(), syntax: node.clone() }),
            SyntaxNode::Comma => self.push(GNode::Comma { syntax: node.clone() }),
        }
    }

    /// `buildMatchGraph(syntaxTree, ref)`.
    pub fn build_graph(&mut self, tree: &Rc<SyntaxNode>, syntax: Option<MatchSyntax>) -> usize {
        let root = self.build(tree);
        self.push(GNode::MatchGraph { root, syntax })
    }

    /// `buildMatchGraph(fn, ref)` for a generic type.
    pub fn build_generic(&mut self, generic: Rc<Generic>, syntax: Option<MatchSyntax>) -> usize {
        let root = self.push(GNode::Generic(generic));
        self.push(GNode::MatchGraph { root, syntax })
    }

    /// `buildMatchGraph(source)` for a grammar given as text.
    pub fn build_text(&mut self, source: &str) -> Result<usize, syntax::SyntaxError> {
        let tree = syntax::parse(source)?;
        Ok(self.build_graph(&tree, None))
    }
}

//! A Babel-shaped syntax tree: nodes of Babel's types with Babel's field
//! names, in an arena, so the ported transform and generator code reads as
//! the JavaScript it ports. Each node keeps its source span and lines, its
//! comments (leading, trailing, inner) and Babel's `extra` (raw text,
//! parenthesized).

use std::rc::Rc;

pub type Id = usize;

/// A field value.
#[derive(Clone, Debug)]
pub enum V {
    N(Id),
    L(Vec<Option<Id>>),
    S(String),
    B(bool),
    F(f64),
    Null,
}

/// A position: line (1-based) and column (UTF-16 units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pos {
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Loc {
    pub start: Pos,
    pub end: Pos,
}

/// A comment, shared by every node it is attached to (Babel attaches one
/// comment object to two nodes; the generator prints it once).
#[derive(Debug)]
pub struct CommentData {
    pub id: usize,
    /// Source offsets, for attaching it (none for a comment a transform adds).
    pub start: u32,
    pub end: u32,
    pub block: bool,
    pub value: String,
    pub loc: Option<Loc>,
}

pub type Comment = Rc<CommentData>;

#[derive(Clone, Debug, Default)]
pub struct Extra {
    /// `extra.raw` with `extra.rawValue` equal to the node's value.
    pub raw: Option<String>,
    pub parenthesized: bool,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub ty: &'static str,
    pub start: Option<u32>,
    pub end: Option<u32>,
    pub loc: Option<Loc>,
    pub fields: Vec<(&'static str, V)>,
    pub leading: Option<Vec<Comment>>,
    pub trailing: Option<Vec<Comment>>,
    pub inner: Option<Vec<Comment>>,
    pub extra: Extra,
}

#[derive(Default)]
pub struct Ast {
    pub nodes: Vec<Node>,
    pub comments: Vec<Comment>,
}

impl Ast {
    /// A new node with no position.
    pub fn add(&mut self, ty: &'static str, fields: Vec<(&'static str, V)>) -> Id {
        self.nodes.push(Node { ty, start: None, end: None, loc: None, fields, leading: None, trailing: None, inner: None, extra: Extra::default() });
        self.nodes.len() - 1
    }

    pub fn ty(&self, id: Id) -> &'static str {
        self.nodes[id].ty
    }

    pub fn is(&self, id: Option<Id>, ty: &str) -> bool {
        id.map_or(false, |i| self.nodes[i].ty == ty)
    }

    pub fn field(&self, id: Id, key: &str) -> Option<&V> {
        self.nodes[id].fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    /// `node[key]` as a node.
    pub fn get(&self, id: Id, key: &str) -> Option<Id> {
        match self.field(id, key) {
            Some(V::N(n)) => Some(*n),
            _ => None,
        }
    }

    /// `node[key]` as a list.
    pub fn list(&self, id: Id, key: &str) -> Vec<Option<Id>> {
        match self.field(id, key) {
            Some(V::L(l)) => l.clone(),
            _ => Vec::new(),
        }
    }

    /// `node[key]` as a list, holes dropped.
    pub fn nodes(&self, id: Id, key: &str) -> Vec<Id> {
        self.list(id, key).into_iter().flatten().collect()
    }

    pub fn str(&self, id: Id, key: &str) -> Option<&str> {
        match self.field(id, key) {
            Some(V::S(s)) => Some(s),
            _ => None,
        }
    }

    pub fn flag(&self, id: Id, key: &str) -> bool {
        matches!(self.field(id, key), Some(V::B(true)))
    }

    pub fn num(&self, id: Id, key: &str) -> Option<f64> {
        match self.field(id, key) {
            Some(V::F(f)) => Some(*f),
            _ => None,
        }
    }

    pub fn set(&mut self, id: Id, key: &'static str, v: V) {
        let fields = &mut self.nodes[id].fields;
        match fields.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = v,
            None => fields.push((key, v)),
        }
    }

    /// The child nodes, in field order (Babel's visitor keys).
    pub fn children(&self, id: Id) -> Vec<Id> {
        let mut out = Vec::new();
        for (_, v) in &self.nodes[id].fields {
            match v {
                V::N(n) => out.push(*n),
                V::L(l) => out.extend(l.iter().flatten().copied()),
                _ => {}
            }
        }
        out
    }

    /// `t.cloneNode(node, true)`: a deep copy keeping positions and comments.
    pub fn clone_node(&mut self, id: Id) -> Id {
        let mut node = self.nodes[id].clone();
        let mut fields = Vec::new();
        for (k, v) in std::mem::take(&mut node.fields) {
            let v = match v {
                V::N(n) => V::N(self.clone_node(n)),
                V::L(l) => V::L(l.into_iter().map(|c| c.map(|c| self.clone_node(c))).collect()),
                other => other,
            };
            fields.push((k, v));
        }
        node.fields = fields;
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// `t.inherits(child, parent)`: positions, and the parent's comments
    /// after the child's own.
    pub fn inherits(&mut self, child: Id, parent: Id) {
        let p = self.nodes[parent].clone();
        let c = &mut self.nodes[child];
        c.start = p.start;
        c.end = p.end;
        c.loc = p.loc;
        self.inherits_comments(child, parent);
    }

    /// `t.inheritsComments(child, parent)`.
    pub fn inherits_comments(&mut self, child: Id, parent: Id) {
        let p = self.nodes[parent].clone();
        let c = &mut self.nodes[child];
        fn merge(into: &mut Option<Vec<Comment>>, from: &Option<Vec<Comment>>) {
            let mut all: Vec<Comment> = into.take().unwrap_or_default();
            all.extend(from.iter().flatten().cloned());
            let mut out: Vec<Comment> = Vec::new();
            for c in all {
                if !out.iter().any(|o| Rc::ptr_eq(o, &c)) {
                    out.push(c);
                }
            }
            *into = Some(out);
        }
        merge(&mut c.trailing, &p.trailing);
        merge(&mut c.leading, &p.leading);
        merge(&mut c.inner, &p.inner);
    }

    /// `t.removeComments(node)`.
    pub fn remove_comments(&mut self, id: Id) {
        let n = &mut self.nodes[id];
        n.leading = None;
        n.trailing = None;
        n.inner = None;
    }

    /// `t.addComments(node, type, comments)`.
    pub fn add_comments(&mut self, id: Id, leading: bool, comments: Vec<Comment>) {
        let n = &mut self.nodes[id];
        let slot = if leading { &mut n.leading } else { &mut n.trailing };
        match slot {
            Some(existing) => {
                if leading {
                    let mut c = comments;
                    c.extend(existing.drain(..));
                    *existing = c;
                } else {
                    existing.extend(comments);
                }
            }
            None => *slot = Some(comments),
        }
    }

    pub fn ident(&mut self, name: &str) -> Id {
        self.add("Identifier", vec![("name", V::S(name.to_string()))])
    }

    pub fn string_lit(&mut self, value: &str) -> Id {
        self.add("StringLiteral", vec![("value", V::S(value.to_string()))])
    }
}

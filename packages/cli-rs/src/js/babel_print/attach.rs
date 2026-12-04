//! @babel/parser's comment attachment (`CommentsParser`): each run of
//! comments between two tokens becomes the trailing comments of the node
//! that ends where the run starts, the leading comments of the node that
//! starts where it ends, or else the inner comments of the node that holds
//! it. A node here is the outermost one at that edge inside the smallest
//! node that holds the run, as the parser's finish order makes it.

use super::ast::{Ast, Comment, Id};
use std::collections::HashMap;

/// Babel's `isWhitespace` and line terminators.
fn is_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

struct Run {
    start: u32,
    end: u32,
    comments: Vec<Comment>,
}

fn runs(ast: &Ast, src: &str) -> Vec<Run> {
    let mut comments: Vec<Comment> = ast.comments.clone();
    comments.sort_by_key(|c| c.start);
    let mut out: Vec<Run> = Vec::new();
    for c in comments {
        let joined = match out.last() {
            Some(last) => {
                let prev_end = last.comments.last().map_or(0, |p| p.end) as usize;
                src.get(prev_end..c.start as usize).map_or(false, |gap| gap.chars().all(is_ws))
            }
            None => false,
        };
        if joined {
            out.last_mut().unwrap().comments.push(c);
        } else {
            let before = &src[..c.start as usize];
            let start = before.trim_end_matches(is_ws).len() as u32;
            out.push(Run { start, end: 0, comments: vec![c] });
        }
    }
    for r in &mut out {
        let last = r.comments.last().unwrap().end as usize;
        let after = &src[last..];
        r.end = (last + (after.len() - after.trim_start_matches(is_ws).len())) as u32;
    }
    out
}

/// The list of elements a node's inner comment after a comma follows
/// (`adjustInnerComments`).
fn elements_key(ty: &str) -> Option<&'static str> {
    Some(match ty {
        "ObjectExpression" | "ObjectPattern" => "properties",
        "CallExpression" | "NewExpression" | "OptionalCallExpression" => "arguments",
        "FunctionDeclaration" | "FunctionExpression" | "ArrowFunctionExpression" | "ObjectMethod" | "ClassMethod" | "ClassPrivateMethod" => "params",
        "ArrayExpression" | "ArrayPattern" => "elements",
        "ExportNamedDeclaration" | "ImportDeclaration" => "specifiers",
        "TSEnumDeclaration" => "members",
        _ => return None,
    })
}

fn prepend(slot: &mut Option<Vec<Comment>>, comments: &[Comment]) {
    let mut all = comments.to_vec();
    all.extend(slot.take().unwrap_or_default());
    *slot = Some(all);
}

/// Attach every comment of the source to the tree under `root`.
pub fn attach(ast: &mut Ast, root: Id, src: &str, parens: &HashMap<Id, (u32, u32)>) {
    let span = |ast: &Ast, id: Id| (ast.nodes[id].start.unwrap_or(0), ast.nodes[id].end.unwrap_or(0));
    let mut all = runs(ast, src);
    // Later runs first, each prepended: every list ends in source order.
    all.reverse();
    for run in all {
        let mut container = root;
        loop {
            let next = ast.children(container).into_iter().find(|&c| {
                let (s, e) = span(ast, c);
                s <= run.start && e >= run.end && e != run.start && s != run.end
            });
            match next {
                Some(c) => container = c,
                None => break,
            }
        }
        let children = ast.children(container);
        let ends_at = |ast: &Ast, c: Id| span(ast, c).1 == run.start || parens.get(&c).map_or(false, |p| p.1 == run.start);
        let starts_at = |ast: &Ast, c: Id| span(ast, c).0 == run.end || parens.get(&c).map_or(false, |p| p.0 == run.end);
        let leading_node = children.iter().copied().find(|&c| ends_at(ast, c));
        let trailing_node = children.iter().copied().find(|&c| starts_at(ast, c));
        if leading_node.is_some() || trailing_node.is_some() {
            if let Some(n) = leading_node {
                prepend(&mut ast.nodes[n].trailing, &run.comments);
            }
            if let Some(n) = trailing_node {
                prepend(&mut ast.nodes[n].leading, &run.comments);
            }
            continue;
        }
        let after_comma = src[..run.start as usize].ends_with(',');
        let key = elements_key(ast.ty(container));
        match (after_comma, key) {
            (true, Some(key)) => {
                let last = ast.list(container, key).into_iter().rev().flatten().next();
                match last {
                    Some(l) if ast.nodes[l].start.unwrap_or(0) <= run.start => prepend(&mut ast.nodes[l].trailing, &run.comments),
                    _ => prepend(&mut ast.nodes[container].inner, &run.comments),
                }
            }
            _ => prepend(&mut ast.nodes[container].inner, &run.comments),
        }
    }
}

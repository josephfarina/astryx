//! Port of the readers of a theme's built module (`blockOf`, `blockKeys`,
//! `topTokensOf`, `builtLoops` in `_settings.mjs`): the token blocks the
//! build writes, read from the module's syntax as the JS reads its Babel
//! tree.

use super::jsr;
use super::settings::theme_files;
use indexmap::IndexMap;
use oxc::allocator::Allocator;
use oxc::ast::ast::{ArrayExpressionElement, Declaration, Expression, ObjectPropertyKind, PropertyKey, Statement};
use oxc::parser::Parser;
use oxc::span::SourceType;
use std::path::Path;

fn js(s: oxc::str::JSStr) -> String {
    s.as_str().unwrap_or("").to_string()
}

/// A property key as Babel names it: an identifier's name or a string
/// literal's value (a number or a computed key is none).
fn key_name(k: &PropertyKey) -> Option<String> {
    match k {
        PropertyKey::StaticIdentifier(i) => Some(i.name.to_string()),
        PropertyKey::StringLiteral(s) => Some(js(s.value)),
        _ => None,
    }
}

fn unparen<'a, 'b>(e: &'b Expression<'a>) -> &'b Expression<'a> {
    // Babel keeps no parentheses node: `(x)` is `x`.
    match e {
        Expression::ParenthesizedExpression(p) => unparen(&p.expression),
        _ => e,
    }
}

/// `blockOf(file, keys)`: the entries of the object at `keys` in the first
/// exported declaration that has one, each a string, a [light, dark] pair
/// as `light-dark()`, or None for any other value.
pub fn block_of(file: &Path, keys: &[&str]) -> IndexMap<String, Option<String>> {
    let mut out = IndexMap::new();
    let Ok(source) = std::fs::read_to_string(file) else { return out };
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, &source, SourceType::ts().with_module(true)).parse();
    if !ret.diagnostics.is_empty() {
        return out;
    }
    for st in &ret.program.body {
        let Statement::ExportDeclaration(ex) = st else { continue };
        let Declaration::VariableDeclaration(vd) = &ex.declaration else { continue };
        let Some(decl) = vd.declarations.first() else { continue };
        let Some(init) = &decl.init else { continue };
        let mut obj: Option<&Expression> = Some(unparen(init));
        if let Some(Expression::CallExpression(c)) = obj {
            obj = c.arguments.first().and_then(|a| a.as_expression()).map(unparen);
        }
        for key in keys {
            obj = match obj {
                Some(Expression::ObjectExpression(o)) => o.properties.iter().find_map(|p| match p {
                    ObjectPropertyKind::ObjectProperty(p) if key_name(&p.key).as_deref() == Some(key) => Some(unparen(&p.value)),
                    _ => None,
                }),
                _ => None,
            };
        }
        let Some(Expression::ObjectExpression(o)) = obj else { continue };
        for p in &o.properties {
            let ObjectPropertyKind::ObjectProperty(p) = p else { continue };
            let Some(k) = key_name(&p.key) else { continue };
            let v = match unparen(&p.value) {
                Expression::StringLiteral(s) => Some(js(s.value)),
                Expression::ArrayExpression(a) if a.elements.len() == 2 => {
                    let strs: Vec<String> = a
                        .elements
                        .iter()
                        .filter_map(|e| match e {
                            ArrayExpressionElement::StringLiteral(s) => Some(js(s.value)),
                            _ => None,
                        })
                        .collect();
                    (strs.len() == 2).then(|| format!("light-dark({})", strs.join(", ")))
                }
                _ => None,
            };
            out.insert(k, v);
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

/// `blockKeys(file, keys)`.
pub fn block_keys(file: &Path, keys: &[&str]) -> Vec<String> {
    block_of(file, keys).into_keys().collect()
}

/// `topTokensOf(file)`: the whole-theme tokens of a built module.
pub fn top_tokens_of(file: &Path) -> IndexMap<String, Option<String>> {
    block_of(file, &["tokens"]).into_iter().filter(|(k, _)| k.starts_with("--")).collect()
}

/// One loop of tokens that read each other.
#[derive(Debug, Clone)]
pub struct Loop {
    pub key: String,
    pub path: Vec<String>,
    pub part: Option<String>,
}

fn var_refs(v: &str) -> Vec<String> {
    jsr::match_all(r"var\(\s*(--[a-z0-9-]+)", "gi", v).into_iter().filter_map(|m| m[1].clone()).collect()
}

/// `walk` of `builtLoops`: a loop from `t` through `block`, recorded once.
fn walk(t: &str, path: &mut Vec<String>, block: &IndexMap<String, Option<String>>, seen: &mut Vec<String>, loops: &mut Vec<Loop>, part: Option<&str>) -> bool {
    if let Some(at) = path.iter().position(|x| x == t) {
        let cycle: Vec<String> = path[at..].to_vec();
        let mut sorted = cycle.clone();
        sorted.sort();
        let key = match part {
            Some(w) => format!("{w}: {}", sorted.join(" ")),
            None => sorted.join(" "),
        };
        if !seen.contains(&key) {
            seen.push(key.clone());
            let mut p = cycle;
            p.push(t.to_string());
            loops.push(Loop { key, path: p, part: part.map(String::from) });
        }
        return true;
    }
    if !block.contains_key(t) || path.len() > 50 {
        return false;
    }
    path.push(t.to_string());
    let value = block.get(t).cloned().flatten().unwrap_or_default();
    for r in var_refs(&value) {
        if walk(&r, path, block, seen, loops, part) {
            return true;
        }
    }
    path.pop();
    false
}

/// `builtLoops(cwd, slug)`: the token loops the built theme holds.
pub fn built_loops(cwd: &Path, slug: &str) -> Vec<Loop> {
    let js = theme_files(cwd, slug).js;
    let tokens = top_tokens_of(&js);
    let mut loops = vec![];
    let mut seen = vec![];
    for start in tokens.keys() {
        let mut path = vec![];
        walk(start, &mut path, &tokens, &mut seen, &mut loops, None);
    }
    for part in block_keys(&js, &["components"]) {
        let plain = block_of(&js, &["components", &part, "base"]);
        for scope in block_keys(&js, &["components", &part]) {
            let own = if scope == "base" { plain.clone() } else { block_of(&js, &["components", &part, &scope]) };
            let mut block = plain.clone();
            for (k, v) in &own {
                block.insert(k.clone(), v.clone());
            }
            let where_ = if scope == "base" { part.clone() } else { format!("{part} {scope}") };
            for start in own.keys() {
                if !start.starts_with("--") {
                    continue;
                }
                let mut path = vec![];
                walk(start, &mut path, &block, &mut seen, &mut loops, Some(&where_));
            }
        }
    }
    loops
}

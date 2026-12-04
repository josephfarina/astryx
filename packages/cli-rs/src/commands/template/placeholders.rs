//! Template icon placeholders (`foundation/discovery/template-placeholders.mjs`):
//! a bundled template imports each icon by meaning from
//! `@astryxdesign/template-icons`; one table, assets/icons/template-icons.json,
//! names the library icon that draws each meaning in each look. A copy of the
//! template imports the library icons instead.

use crate::json::Value;
use oxc::allocator::Allocator;
use oxc::ast::ast::*;
use oxc::parser::Parser;
use oxc::span::{GetSpan, SourceType};
use std::sync::OnceLock;

/// The package template sources import icon placeholders from.
pub const PLACEHOLDER_MODULE: &str = "@astryxdesign/template-icons";

/// The look the package root draws.
pub const DEFAULT_PLACEHOLDER_LOOK: &str = "24/outline";

/// The meaning -> library icon table.
pub fn placeholder_table() -> &'static Value {
    static T: OnceLock<Value> = OnceLock::new();
    T.get_or_init(|| {
        let file = crate::cli::env::cli_root().join("assets/icons/template-icons.json");
        std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
    })
}

/// The look an import path names, or None when the path is not the
/// placeholder package or one of its looks.
pub fn placeholder_look(module: &str, table: &Value) -> Option<String> {
    if module == PLACEHOLDER_MODULE {
        return Some(DEFAULT_PLACEHOLDER_LOOK.into());
    }
    let look = module.strip_prefix(PLACEHOLDER_MODULE)?.strip_prefix('/')?;
    let known = table.get("looks").and_then(|l| l.as_object()).map(|l| l.contains_key(look)).unwrap_or(false);
    (known && look != DEFAULT_PLACEHOLDER_LOOK).then(|| look.to_string())
}

/// The meaning an export name says: `DeleteIcon` -> `delete`.
pub fn placeholder_meaning(export_name: &str) -> Option<String> {
    let stem = export_name.strip_suffix("Icon")?;
    let mut chars = stem.chars();
    let first = chars.next()?;
    if !first.is_ascii_uppercase() || !chars.clone().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(format!("{}{}", first.to_ascii_lowercase(), chars.as_str()))
}

/// The library import that draws a meaning in a look: `(module, export)`.
pub fn placeholder_source(meaning: &str, look: &str, table: &Value) -> Option<(String, String)> {
    let entry = table.get("meanings")?.as_object()?.get(meaning)?;
    let library = table.get("looks")?.as_object()?.get(look)?.as_str()?;
    let icon = if look == "lucide" { entry.get("lucide") } else { entry.get("heroicons") };
    let icon = icon?.as_str().filter(|s| !s.is_empty())?;
    Some((library.to_string(), icon.to_string()))
}

fn print_import(module: &str, specifiers: &[String]) -> String {
    let line = format!("import {{{}}} from '{module}';", specifiers.join(", "));
    if line.encode_utf16().count() <= 80 {
        return line;
    }
    format!("import {{\n{}}} from '{module}';", specifiers.iter().map(|s| format!("  {s},\n")).collect::<String>())
}

/// A filled source and the meaning each filled import draws, by its local
/// name, in fill order.
#[derive(Debug, Clone, Default)]
pub struct Filled {
    pub source: String,
    pub meanings: indexmap::IndexMap<String, String>,
}

/// `fillTemplatePlaceholders(source)`: each placeholder import replaced with
/// the library import that draws it. A source without placeholder imports
/// comes back unchanged.
pub fn fill_template_placeholders(source: &str) -> Filled {
    if !source.contains(PLACEHOLDER_MODULE) {
        return Filled { source: source.to_string(), meanings: Default::default() };
    }
    fill_plain_imports(source).unwrap_or_else(|| fill_parsed(source))
}

/// `placeholderDrawnNames(placeholder)`: the library exports that may draw a
/// placeholder name, over every look.
pub fn placeholder_drawn_names(placeholder: &str) -> Vec<String> {
    let Some(meaning) = placeholder_meaning(placeholder) else { return Vec::new() };
    let table = placeholder_table();
    let Some(looks) = table.get("looks").and_then(|l| l.as_object()) else { return Vec::new() };
    looks.keys().filter_map(|look| placeholder_source(&meaning, look, table)).map(|(_, e)| e).collect()
}

/// `drawsPlaceholder(placeholder, exportName)`.
pub fn draws_placeholder(placeholder: &str, export_name: &str) -> bool {
    placeholder_drawn_names(placeholder).iter().any(|n| n == export_name)
}

/// The fill without a parse, for whole named imports on their own lines.
fn fill_plain_imports(source: &str) -> Option<Filled> {
    let table = placeholder_table();
    let references = source.matches(PLACEHOLDER_MODULE).count();
    let re = regress::Regex::with_flags(r"^import \{([\w\s,]*)\} from '(@astryxdesign\/template-icons(?:\/[\w/]+)?)';$", "mu")
        .ok()?;
    let mut out = String::new();
    let mut last = 0;
    let mut plain = 0;
    let mut meanings = indexmap::IndexMap::new();
    for m in re.find_iter(source) {
        plain += 1;
        let list = &source[m.group(1)?];
        let module = &source[m.group(2)?];
        let look = placeholder_look(module, table)?;
        let mut filled: Vec<String> = Vec::new();
        let mut drawn_module: Option<String> = None;
        for part in list.split(',').map(|p| p.trim_matches(|c: char| crate::cli::format::js_ws(c))).filter(|p| !p.is_empty()) {
            let words = regress::Regex::new(r"\s+as\s+").ok()?;
            let (name, local) = match words.find(part) {
                Some(a) => (&part[..a.start()], part[a.end()..].split(|c: char| c.is_whitespace()).next().unwrap_or("")),
                None => (part, part),
            };
            let meaning = placeholder_meaning(name)?;
            let drawn = placeholder_source(&meaning, &look, table)?;
            if drawn_module.as_ref().is_some_and(|d| d != &drawn.0) {
                return None;
            }
            drawn_module = Some(drawn.0.clone());
            filled.push(if drawn.1 == local { local.to_string() } else { format!("{} as {local}", drawn.1) });
            meanings.insert(local.to_string(), meaning);
        }
        out.push_str(&source[last..m.start()]);
        match &drawn_module {
            Some(dm) => out.push_str(&print_import(dm, &filled)),
            None => out.push_str(&source[m.start()..m.end()]),
        }
        last = m.end();
    }
    out.push_str(&source[last..]);
    (plain == references).then_some(Filled { source: out, meanings })
}

/// `meaningWithFallbacks(meaning)`: the meanings an icon set tries for a
/// meaning, in order: the meaning, then each fallback the table names.
pub fn meaning_with_fallbacks(meaning: &str) -> Vec<String> {
    let table = placeholder_table();
    let mut chain = vec![meaning.to_string()];
    loop {
        let current = chain.last().expect("never empty");
        let next = table
            .get("meanings")
            .and_then(|m| m.get(current.as_str()))
            .and_then(|e| e.get("fallback"))
            .and_then(|f| f.as_str())
            .filter(|f| !f.is_empty())
            .map(String::from);
        match next {
            Some(n) if !chain.contains(&n) => chain.push(n),
            _ => return chain,
        }
    }
}

/// What `rewriteKeptImport` gives: the comments the kept specifiers do not
/// carry, as lines above, those comments, and the kept import (None when
/// none is kept).
pub struct KeptImport {
    pub above: String,
    pub moved: Vec<String>,
    pub kept_import: Option<String>,
}

/// `rewriteKeptImport(source, comments, node, keep)`: `keep` holds each kept
/// specifier as (start, end, named).
pub fn rewrite_kept_import(source: &str, comments: &[(u32, u32)], node: (u32, u32), keep: &[(u32, u32, bool)]) -> KeptImport {
    let ws = |a: u32, b: u32| source[a as usize..b as usize].chars().all(|c| crate::cli::format::js_ws(c));
    let inside: Vec<(u32, u32)> = comments.iter().copied().filter(|c| c.0 >= node.0 && c.1 <= node.1).collect();
    let ranges: Vec<(u32, u32)> = keep
        .iter()
        .map(|&(mut a, mut b, _)| {
            for c in &inside {
                if c.0 >= b && ws(b, c.0) {
                    b = c.1;
                }
            }
            for c in inside.iter().rev() {
                if c.1 <= a && ws(c.1, a) {
                    a = c.0;
                }
            }
            (a, b)
        })
        .collect();
    let moved: Vec<String> = inside
        .iter()
        .filter(|c| !ranges.iter().any(|(a, b)| c.0 >= *a && c.1 <= *b))
        .map(|c| source[c.0 as usize..c.1 as usize].to_string())
        .collect();
    let above: String = moved.iter().map(|c| format!("{c}\n")).collect();
    if keep.is_empty() {
        return KeptImport { above, moved, kept_import: None };
    }
    let text = |i: usize| source[ranges[i].0 as usize..ranges[i].1 as usize].to_string();
    let mut parts: Vec<String> = (0..keep.len()).filter(|&i| !keep[i].2).map(text).collect();
    let named: Vec<String> = (0..keep.len()).filter(|&i| keep[i].2).map(text).collect();
    if !named.is_empty() {
        parts.push(format!("{{{}}}", named.join(", ")));
    }
    let src = &source[node_source_span(source, node)];
    KeptImport { above, moved, kept_import: Some(format!("import {} from {src};", parts.join(", "))) }
}

/// The span of an import declaration's source string, found by re-parsing
/// the declaration alone.
fn node_source_span(source: &str, node: (u32, u32)) -> std::ops::Range<usize> {
    let text = &source[node.0 as usize..node.1 as usize];
    let alloc = Allocator::default();
    let parsed = Parser::new(&alloc, text, SourceType::tsx()).parse();
    for stmt in &parsed.program.body {
        if let Statement::ImportDeclaration(d) = stmt {
            let s = d.source.span;
            return node.0 as usize + s.start as usize..node.0 as usize + s.end as usize;
        }
    }
    node.0 as usize..node.0 as usize
}

/// `placeholderMeaningsIn(source)`: the meanings a template's placeholder
/// imports name, in import order, each once; empty when the source does not
/// parse.
pub fn placeholder_meanings_in(source: &str) -> Vec<String> {
    if !source.contains(PLACEHOLDER_MODULE) {
        return Vec::new();
    }
    let alloc = Allocator::default();
    let parsed = Parser::new(&alloc, source, SourceType::tsx()).parse();
    if parsed.fatal_error || parsed.diagnostics.has_errors() {
        return Vec::new();
    }
    let table = placeholder_table();
    let mut meanings: Vec<String> = Vec::new();
    for stmt in &parsed.program.body {
        let Statement::ImportDeclaration(node) = stmt else { continue };
        if placeholder_look(&String::from_utf16_lossy(&node.source.value.encode_utf16().collect::<Vec<u16>>()), table).is_none() {
            continue;
        }
        for spec in node.specifiers.iter().flatten() {
            let ImportDeclarationSpecifier::ImportSpecifier(s) = spec else { continue };
            if let Some(meaning) = placeholder_meaning(s.imported.name().as_str()) {
                if !meanings.contains(&meaning) {
                    meanings.push(meaning);
                }
            }
        }
    }
    meanings
}

/// `fillParsed(source)`: the fill read from a parse of the source.
fn fill_parsed(source: &str) -> Filled {
    let alloc = Allocator::default();
    let parsed = Parser::new(&alloc, source, SourceType::tsx()).parse();
    if parsed.fatal_error || parsed.diagnostics.has_errors() {
        return Filled { source: source.to_string(), meanings: Default::default() };
    }
    let mut meanings = indexmap::IndexMap::new();
    let table = placeholder_table();
    let comments: Vec<(u32, u32)> = parsed.program.comments.iter().map(|c| (c.span.start, c.span.end)).collect();
    let mut edits: Vec<(u32, u32, String)> = Vec::new();
    for stmt in &parsed.program.body {
        let Statement::ImportDeclaration(node) = stmt else { continue };
        if node.import_kind.is_type() {
            continue;
        }
        let Some(look) = placeholder_look(&String::from_utf16_lossy(&node.source.value.encode_utf16().collect::<Vec<u16>>()), table) else { continue };
        let mut filled: Vec<String> = Vec::new();
        let mut kept: Vec<(u32, u32, bool)> = Vec::new();
        let mut module: Option<String> = None;
        for spec in node.specifiers.iter().flatten() {
            let span = spec.span();
            match spec {
                ImportDeclarationSpecifier::ImportSpecifier(s) => {
                    let name = s.imported.name().to_string();
                    let meaning = placeholder_meaning(&name);
                    let drawn = meaning.as_ref().and_then(|m| placeholder_source(m, &look, table));
                    match drawn {
                        Some(d) if !s.import_kind.is_type() => {
                            module = Some(d.0.clone());
                            let local = s.local.name.to_string();
                            filled.push(if d.1 == local { local.clone() } else { format!("{} as {local}", d.1) });
                            meanings.insert(local, meaning.unwrap_or_default());
                        }
                        _ => kept.push((span.start, span.end, true)),
                    }
                }
                _ => kept.push((span.start, span.end, false)),
            }
        }
        let Some(module) = module else { continue };
        let kept_import = rewrite_kept_import(source, &comments, (node.span.start, node.span.end), &kept);
        let mut lines = vec![print_import(&module, &filled)];
        if let Some(k) = kept_import.kept_import {
            lines.push(k);
        }
        edits.push((node.span.start, node.span.end, kept_import.above + &lines.join("\n")));
    }
    let mut out = source.to_string();
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    for (start, end, text) in edits {
        out = format!("{}{}{}", &out[..start as usize], text, &out[end as usize..]);
    }
    Filled { source: out, meanings }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn meanings() {
        assert_eq!(placeholder_meaning("DeleteIcon").as_deref(), Some("delete"));
        assert_eq!(placeholder_meaning("Icon"), None);
        assert_eq!(placeholder_meaning("deleteIcon"), None);
    }
}

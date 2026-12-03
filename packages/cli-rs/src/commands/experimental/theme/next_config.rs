//! What next.config sets (`readNextConfig` in
//! api/theme-edit/_preview-app.mjs), read from its syntax tree: each of
//! `pageExtensions`, `basePath` and `distDir` is a literal value, unset, or
//! known only by running the config. The tree is oxc's ESTree form, read
//! where Babel's and ESTree's node names differ by what both say
//! (a string literal, a property).

use crate::discovery::nodepath as np;
use serde_json::Value as J;
use std::collections::{HashMap, HashSet};

/// One setting: unset, known only by running the config, or its value.
#[derive(Debug, Clone, PartialEq)]
pub enum Setting<T> {
    Unset,
    Unknown,
    Known(T),
}

impl<T> Setting<T> {
    fn from_option(v: Option<T>) -> Self {
        match v {
            Some(v) => Setting::Known(v),
            None => Setting::Unknown,
        }
    }
}

pub struct NextConfig {
    pub file: Option<String>,
    pub page_extensions: Setting<Vec<String>>,
    pub base_path: Setting<String>,
    pub dist_dir: Setting<String>,
}

fn none() -> NextConfig {
    NextConfig { file: None, page_extensions: Setting::Unset, base_path: Setting::Unset, dist_dir: Setting::Unset }
}

fn unknown(name: &str) -> NextConfig {
    NextConfig { file: Some(name.to_string()), page_extensions: Setting::Unknown, base_path: Setting::Unknown, dist_dir: Setting::Unknown }
}

fn ty(n: &J) -> &str {
    n.get("type").and_then(|t| t.as_str()).unwrap_or("")
}

/// A string literal's value (Babel `StringLiteral`, ESTree `Literal`).
fn string_literal(n: &J) -> Option<String> {
    match ty(n) {
        "StringLiteral" => n["value"].as_str().map(String::from),
        "Literal" => n["value"].as_str().map(String::from),
        _ => None,
    }
}

struct Tree<'a> {
    consts: HashMap<String, &'a J>,
}

impl<'a> Tree<'a> {
    /// `resolve(n)`: through casts, parentheses and constants (four deep).
    fn resolve(&self, mut n: Option<&'a J>, depth: usize) -> Option<&'a J> {
        while let Some(x) = n {
            if matches!(ty(x), "TSAsExpression" | "TSSatisfiesExpression" | "TSNonNullExpression" | "ParenthesizedExpression") {
                n = x.get("expression");
            } else {
                break;
            }
        }
        if let Some(x) = n {
            if ty(x) == "Identifier" && depth < 4 {
                if let Some(init) = x["name"].as_str().and_then(|name| self.consts.get(name)) {
                    return self.resolve(Some(init), depth + 1);
                }
            }
        }
        n
    }

    /// `configOf(n)`: the config object, exported or passed to a wrapper.
    fn config_of(&self, n: Option<&'a J>) -> Option<&'a J> {
        let n = self.resolve(n, 0)?;
        match ty(n) {
            "ObjectExpression" => Some(n),
            "CallExpression" => n["arguments"].as_array()?.iter().find_map(|a| self.config_of(Some(a))),
            _ => None,
        }
    }

    fn str_of(&self, n: Option<&'a J>) -> Option<String> {
        let n = self.resolve(n, 0)?;
        if let Some(s) = string_literal(n) {
            return Some(s);
        }
        if ty(n) == "TemplateLiteral" && n["expressions"].as_array().map_or(false, |e| e.is_empty()) {
            return n["quasis"][0]["value"]["cooked"].as_str().map(String::from);
        }
        None
    }
}

/// A later write to a key: its value, or unsure.
enum Later<'a> {
    Value(&'a J),
    Unsure,
}

/// `readNextConfig(cwd)`.
pub fn read_next_config(cwd: &str) -> NextConfig {
    for name in ["next.config.js", "next.config.mjs", "next.config.ts", "next.config.mts"] {
        let Ok(text) = std::fs::read_to_string(np::join2(cwd, name)) else { continue };
        let alloc = oxc_allocator::Allocator::default();
        let ret = oxc_parser::Parser::new(&alloc, &text, oxc_span::SourceType::ts().with_module(true)).parse();
        if ret.fatal_error {
            return unknown(name);
        }
        let Ok(file) = serde_json::from_str::<J>(&ret.program.to_estree_json(true, false)) else { return unknown(name) };
        return read_tree(name, &file);
    }
    none()
}

fn read_tree(name: &str, file: &J) -> NextConfig {
    let empty = Vec::new();
    let body = file["body"].as_array().unwrap_or(&empty);
    let mut consts: HashMap<String, &J> = HashMap::new();
    let mut const_order: Vec<(String, &J)> = Vec::new();
    for st in body {
        if ty(st) == "VariableDeclaration" && st["kind"] == "const" {
            for d in st["declarations"].as_array().unwrap_or(&empty) {
                if ty(&d["id"]) == "Identifier" && !d["init"].is_null() {
                    let n = d["id"]["name"].as_str().unwrap_or("").to_string();
                    consts.insert(n.clone(), &d["init"]);
                    const_order.push((n, &d["init"]));
                }
            }
        }
    }
    let tree = Tree { consts };
    let mut exported: Option<&J> = None;
    for st in body {
        if ty(st) == "ExportDefaultDeclaration" {
            exported = st.get("declaration");
        }
        if ty(st) == "ExportNamedDeclaration" && st["source"].is_null() {
            for sp in st["specifiers"].as_array().unwrap_or(&empty) {
                let e = &sp["exported"];
                let ename = e["name"].as_str().or_else(|| e["value"].as_str());
                if ename == Some("default") {
                    exported = sp.get("local");
                }
            }
        }
        if ty(st) == "ExpressionStatement" {
            let ex = &st["expression"];
            if ty(ex) == "AssignmentExpression" && ty(&ex["left"]) == "MemberExpression" && ex["left"]["object"]["name"] == "module" && ex["left"]["property"]["name"] == "exports" {
                exported = ex.get("right");
            }
        }
    }
    let Some(config) = exported.and_then(|e| tree.config_of(Some(e))) else {
        return if exported.is_some() { unknown(name) } else { none() };
    };
    let wrapped = tree.resolve(exported, 0).map_or(false, |n| ty(n) == "CallExpression");
    let names: HashSet<String> =
        const_order.iter().filter(|(_, init)| tree.resolve(Some(init), 0).map_or(false, |r| std::ptr::eq(r, config))).map(|(n, _)| n.clone()).collect();
    let top_level: Vec<&J> = body.iter().filter(|st| ty(st) == "ExpressionStatement").map(|st| &st["expression"]).collect();
    let mut later: HashMap<String, Later> = HashMap::new();
    let mut changed = false;
    let named = |n: &J| n["name"].as_str().map_or(false, |s| names.contains(s));
    fn visit<'a>(n: &'a J, f: &mut dyn FnMut(&'a J)) {
        match n {
            J::Array(a) => a.iter().for_each(|x| visit(x, f)),
            J::Object(m) => {
                f(n);
                for (k, v) in m {
                    if k != "loc" && k != "start" && k != "end" {
                        visit(v, f);
                    }
                }
            }
            _ => {}
        }
    }
    visit(file.get("body").unwrap_or(&J::Null), &mut |n: &J| {
        if ty(n) == "AssignmentExpression" && ty(&n["left"]) == "MemberExpression" && named(&n["left"]["object"]) {
            if n["left"]["computed"] == true {
                changed = true;
            } else {
                let key = n["left"]["property"]["name"].as_str().unwrap_or("").to_string();
                let sure = top_level.iter().any(|t| std::ptr::eq(*t, n)) && n["operator"] == "=";
                later.insert(key, if sure { Later::Value(&n["right"]) } else { Later::Unsure });
            }
        }
        if ty(n) == "UnaryExpression" && n["operator"] == "delete" && ty(&n["argument"]) == "MemberExpression" && named(&n["argument"]["object"]) {
            if n["argument"]["computed"] == true {
                changed = true;
            } else {
                later.insert(n["argument"]["property"]["name"].as_str().unwrap_or("").to_string(), Later::Unsure);
            }
        }
        if ty(n) == "CallExpression"
            && n["arguments"].as_array().map_or(false, |a| a.iter().any(|a| ty(a) == "Identifier" && named(a)))
            && ty(&n["callee"]) == "MemberExpression"
            && n["callee"]["object"]["name"] == "Object"
        {
            changed = true;
        }
    });
    if changed {
        return unknown(name);
    }
    let mut entries: Vec<Option<(String, &J)>> = Vec::new();
    fn flatten<'a>(tree: &Tree<'a>, obj: &'a J, depth: usize, entries: &mut Vec<Option<(String, &'a J)>>) {
        for x in obj["properties"].as_array().map(|v| v.as_slice()).unwrap_or(&[]) {
            match ty(x) {
                "SpreadElement" => match tree.resolve(x.get("argument"), 0) {
                    Some(inner) if ty(inner) == "ObjectExpression" && depth < 4 => flatten(tree, inner, depth + 1, entries),
                    _ => entries.push(None),
                },
                "Property" | "ObjectProperty" | "ObjectMethod" if x["computed"] != true => {
                    let key = x["key"]["name"].as_str().map(String::from).or_else(|| x["key"]["value"].as_str().map(String::from)).unwrap_or_default();
                    entries.push(Some((key, &x["value"])));
                }
                _ => entries.push(None),
            }
        }
    }
    flatten(&tree, config, 0, &mut entries);
    // The node that sets a key last: Known, Unknown (an unreadable spread or
    // an unsure write may), or Unset.
    let prop = |key: &str| -> Setting<&J> {
        if let Some(l) = later.get(key) {
            return match l {
                Later::Unsure => Setting::Unknown,
                Later::Value(v) => Setting::Known(*v),
            };
        }
        for e in entries.iter().rev() {
            match e {
                None => return Setting::Unknown,
                Some((k, v)) if k == key => return Setting::Known(*v),
                _ => {}
            }
        }
        Setting::Unset
    };
    let value = |key: &str, read: &dyn Fn(&J) -> Option<String>| -> Setting<String> {
        match prop(key) {
            Setting::Known(v) => Setting::from_option(read(v)),
            Setting::Unknown => Setting::Unknown,
            Setting::Unset => Setting::Unset,
        }
    };
    let page_extensions = match prop("pageExtensions") {
        Setting::Known(v) => Setting::from_option(tree.resolve(Some(v), 0).filter(|n| ty(n) == "ArrayExpression").and_then(|n| {
            n["elements"].as_array()?.iter().map(|e| tree.str_of(Some(e))).collect::<Option<Vec<String>>>()
        })),
        Setting::Unknown => Setting::Unknown,
        Setting::Unset => Setting::Unset,
    };
    let base_path = if wrapped {
        Setting::Unknown
    } else {
        value("basePath", &|n| tree.str_of(Some(n)).map(|v| v.trim_end_matches('/').to_string()))
    };
    let dist_dir = value("distDir", &|n| {
        tree.str_of(Some(n)).and_then(|v| {
            let mut s = v.as_str();
            while let Some(r) = s.strip_prefix("./") {
                s = r;
            }
            let s = s.trim_end_matches('/');
            (!s.is_empty()).then(|| s.to_string())
        })
    });
    NextConfig { file: Some(name.to_string()), page_extensions, base_path, dist_dir }
}

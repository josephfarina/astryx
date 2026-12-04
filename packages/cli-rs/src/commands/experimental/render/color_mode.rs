//! The one color mode a page's root theme draws in (`oneColorModeOf`,
//! `rootThemeColorModes` and `sheetsWithImports` of
//! `foundation/render/render-page.mjs`).

use super::css::{self, Kind};
use super::page::Served;
use crate::discovery::nodepath as np;
use crate::text::css_color::{alpha_of, parse_color, relative_luminance};

/// A stylesheet the page imports: its file, its text, and for a package's
/// stylesheet the package name and the file that imports it.
#[derive(Clone)]
pub struct ThemeSheet {
    pub file: String,
    pub css: String,
    pub pkg: Option<String>,
    pub from: Option<String>,
}

/// `specPackageOf(spec)`: the package a bare specifier names.
pub fn spec_package_of(spec: &str) -> String {
    let parts: Vec<&str> = spec.split('/').collect();
    if spec.starts_with('@') { parts.iter().take(2).cloned().collect::<Vec<_>>().join("/") } else { parts[0].to_string() }
}

/// `underImportConditions(parsed, css)`.
fn under_import_conditions(parsed: &super::page::ImportParams, text: &str) -> String {
    let mut inner = text.to_string();
    if let Some(s) = &parsed.supports {
        let unwrapped = regress::Regex::with_flags(r"^\((.*)\)$", "s").unwrap().find(s).map(|m| s[m.group(1).unwrap()].to_string()).unwrap_or(s.clone());
        inner = format!("@supports ({unwrapped}){{{inner}}}");
    }
    if !parsed.media.is_empty() {
        inner = format!("@media {}{{{inner}}}", parsed.media);
    }
    if let Some(layer) = &parsed.layer {
        inner = format!("@layer{}{{{inner}}}", if layer.is_empty() { String::new() } else { format!(" {layer}") });
    }
    inner
}

/// `sheetsWithImports(sheets, served)`: the stylesheets a page brings in,
/// with every stylesheet their `@import`s reach, each scoped by the
/// conditions of the chain that brought it in.
pub fn sheets_with_imports(sheets: &[ThemeSheet], served: Option<&Served>) -> Vec<ThemeSheet> {
    let mut out: Vec<ThemeSheet> = vec![];
    let mut seen: Vec<String> = vec![];
    fn visit(sheet: ThemeSheet, scope: &dyn Fn(&str) -> String, served: Option<&Served>, out: &mut Vec<ThemeSheet>, seen: &mut Vec<String>) {
        if seen.contains(&sheet.file) {
            return;
        }
        seen.push(sheet.file.clone());
        out.push(ThemeSheet { css: scope(&sheet.css), ..sheet.clone() });
        if !sheet.css.to_lowercase().contains("@import") {
            return;
        }
        let Ok(tree) = css::parse(&sheet.css) else { return };
        for id in tree.walk() {
            let Kind::AtRule { name, params, .. } = &tree.nodes[id].kind else { continue };
            if !name.eq_ignore_ascii_case("import") {
                continue;
            }
            let Some(parsed) = super::page::import_params(params) else { continue };
            let url = parsed.url.clone();
            if url.is_empty() || regress::Regex::with_flags(r"^([a-z]+:)?\/\/", "i").unwrap().find(&url).is_some() {
                continue;
            }
            let lower = url.to_lowercase();
            if lower.ends_with(".scss") || lower.ends_with(".sass") || lower.ends_with(".less") {
                continue;
            }
            let relative = np::resolve(&[&np::dirname(&sheet.file), &url]);
            let (target, from_package) = if url.starts_with("./") || url.starts_with("../") || np::exists(&relative) {
                (Some(relative).filter(|r| np::exists(r)), false)
            } else {
                let t = super::page::resolve_served(url.trim_start_matches('~'), &sheet.file, served);
                let found = t.is_some();
                (t, found)
            };
            let Some(target) = target else { continue };
            let Ok(text) = std::fs::read_to_string(&target) else { continue };
            let inner = |t: &str| scope(&under_import_conditions(&parsed, t));
            let next = if from_package {
                ThemeSheet { file: target, css: text, pkg: Some(spec_package_of(url.trim_start_matches('~'))), from: Some(sheet.file.clone()) }
            } else {
                ThemeSheet { file: target, css: text, pkg: None, from: None }
            };
            visit(next, &inner, served, out, seen);
        }
    }
    for sheet in sheets {
        visit(sheet.clone(), &|t: &str| t.to_string(), served, &mut out, &mut seen);
    }
    out
}

/// `installedPackageOf(file)`: the installed package folder that holds a file.
fn installed_package_of(file: &str) -> Option<String> {
    let marker = "/node_modules/";
    let at = file.rfind(marker)?;
    let rest = &file[at + marker.len()..];
    let parts: Vec<&str> = rest.split('/').collect();
    let depth = if parts[0].starts_with('@') { 2 } else { 1 };
    if parts.len() <= depth {
        return None;
    }
    Some(format!("{}{}", &file[..at + marker.len()], parts[..depth].join("/")))
}

/// `rootThemeColorModes(markup, sheets, resolve)`: the `colorModes` the
/// module of the page's root theme declares, read without running it.
pub fn root_theme_color_modes(theme_name: Option<&str>, sheets: &[ThemeSheet], served: Option<&Served>) -> Option<&'static str> {
    let name = theme_name?;
    let resolve = |specifier: &str, from: &str| -> Option<String> {
        super::page::resolve_served(specifier, from, served).or_else(|| match crate::js::resolve::resolve(specifier, std::path::Path::new(from), crate::js::resolve::Mode::Esm) {
            Ok(crate::js::resolve::Resolved::File(f)) => Some(f.to_string_lossy().to_string()),
            _ => None,
        })
    };
    let mut candidates: Vec<String> = vec![];
    let mut add = |c: String, candidates: &mut Vec<String>| {
        if !candidates.contains(&c) {
            candidates.push(c);
        }
    };
    let css_ext = regress::Regex::with_flags(r"\.css$", "i").unwrap();
    for sheet in sheets {
        let base = match css_ext.find(&sheet.file) {
            Some(m) => sheet.file[..m.start()].to_string(),
            None => sheet.file.clone(),
        };
        for ext in [".js", ".mjs", ".ts", ".tsx"] {
            add(format!("{base}{ext}"), &mut candidates);
        }
        let (pkg_name, at) = match &sheet.pkg {
            Some(p) => (Some(p.clone()), sheet.from.clone().unwrap_or(sheet.file.clone())),
            None => {
                let Some(dir) = installed_package_of(&sheet.file) else { continue };
                let Ok(text) = std::fs::read_to_string(np::join2(&dir, "package.json")) else { continue };
                let Ok(pkg) = serde_json::from_str::<crate::json::Value>(&text) else { continue };
                (pkg.get("name").and_then(|n| n.as_str()).map(String::from), sheet.file.clone())
            }
        };
        let Some(pkg_name) = pkg_name else { continue };
        if pkg_name == "@astryxdesign/core" {
            continue;
        }
        for specifier in [format!("{pkg_name}/built"), pkg_name.clone()] {
            if let Some(target) = resolve(&specifier, &at) {
                add(target, &mut candidates);
            }
        }
    }
    let escaped = regress::Regex::new(r"[.*+?^${}()|\[\]\\]").unwrap();
    let mut quoted = String::new();
    let mut last = 0;
    for m in escaped.find_iter(name) {
        quoted.push_str(&name[last..m.start()]);
        quoted.push('\\');
        quoted.push_str(&name[m.range()]);
        last = m.end();
    }
    quoted.push_str(&name[last..]);
    let named = regress::Regex::new(&format!(r#"name:\s*["']{quoted}["']"#)).ok()?;
    for file in &candidates {
        if !std::path::Path::new(file).is_file() {
            continue;
        }
        let source = crate::discovery::module_exports::module_export_source(std::path::Path::new(file), "colorModes").map(|p| p.to_string_lossy().to_string());
        let holds = [Some(file.clone()), source].into_iter().flatten().any(|f| std::fs::read_to_string(&f).map_or(false, |t| named.find(&t).is_some()));
        if !holds {
            continue;
        }
        if let Some(declared) = crate::commands::theme::imports::declared_color_modes(Some(file), None) {
            return Some(declared);
        }
    }
    None
}

/// `withQuotedAttributes(text)`: every `data-*` attribute selector written
/// one way.
fn with_quoted_attributes(text: &str) -> String {
    let re = regress::Regex::new(r#"\[\s*(data-[\w-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s\]'"]+))\s*(?:([iIsS])\s*)?\]"#).unwrap();
    let mut out = String::new();
    let mut at = 0;
    for m in re.find_iter(text) {
        out.push_str(&text[at..m.start()]);
        let g = |i: usize| m.group(i).map(|r| &text[r]);
        let value = g(2).or(g(3)).or(g(4)).unwrap_or("");
        let insensitive = matches!(g(5), Some("i") | Some("I"));
        out.push_str(&format!("[{}=\"{}\"]", g(1).unwrap_or(""), if insensitive { value.to_lowercase() } else { value.to_string() }));
        at = m.end();
    }
    out.push_str(&text[at..]);
    out
}

/// `withoutNegations(text)`.
fn without_negations(text: &str) -> String {
    let re = regress::Regex::new(r":not\((?:[^()]|\([^()]*\))*\)").unwrap();
    let mut out = String::new();
    let mut at = 0;
    for m in re.find_iter(text) {
        out.push_str(&text[at..m.start()]);
        at = m.end();
    }
    out.push_str(&text[at..]);
    out
}

/// `oneColorModeOf(markup, declared, sheets)`.
pub fn one_color_mode_of(theme_name: Option<&str>, declared: Option<&'static str>, sheets: &[String]) -> Option<&'static str> {
    match declared {
        Some("light") => return Some("light"),
        Some("dark") => return Some("dark"),
        Some("both") => return None,
        _ => {}
    }
    let name = theme_name.filter(|n| !n.is_empty())?;
    let root = format!("[data-astryx-theme=\"{name}\"]");
    let page_color = regress::Regex::new(r"^--color-(background-(body|surface)|text-primary)$").unwrap();
    let mode_condition = regress::Regex::new(r#"prefers-color-scheme|\[data-(?:theme|astryx-scheme)="(?:light|dark)"\]|\.(?:light|dark)(?![\w-])"#).unwrap();
    let mut colors: Vec<(bool, String)> = vec![];
    let mut conditional = false;
    for sheet in sheets {
        let text = with_quoted_attributes(sheet);
        if !text.contains(&root) {
            continue;
        }
        let Ok(tree) = css::parse(&text) else { return None };
        for id in tree.walk() {
            let Kind::Decl { prop, value, .. } = &tree.nodes[id].kind else { continue };
            if page_color.find(prop).is_none() {
                continue;
            }
            let mut contexts: Vec<(bool, String)> = vec![];
            let mut at = tree.nodes[id].parent;
            while let Some(p) = at {
                match &tree.nodes[p].kind {
                    Kind::Root => break,
                    Kind::Rule { selector, .. } => contexts.push((false, selector.clone())),
                    Kind::AtRule { name, params, .. } => contexts.push((true, format!("@{name} {params}"))),
                    _ => {}
                }
                at = tree.nodes[p].parent;
            }
            if contexts.iter().any(|(_, c)| without_negations(c).contains("data-astryx-media")) {
                continue;
            }
            if contexts.iter().any(|(_, c)| mode_condition.find(c).is_some()) {
                conditional = true;
                continue;
            }
            let Some(parent) = tree.nodes[id].parent else { continue };
            let Kind::Rule { selector, .. } = &tree.nodes[parent].kind else { continue };
            if contexts.iter().skip(1).any(|(at_rule, c)| !at_rule || !c.starts_with('@')) {
                continue;
            }
            let selector = crate::commands::gap_report::api::js_trim(selector);
            let scope = tree.nodes[parent].parent.and_then(|gp| match &tree.nodes[gp].kind {
                Kind::AtRule { name, params, .. } if name == "scope" => {
                    let first = regress::Regex::new(r"\)\s*to\s*\(").unwrap().split_first(params);
                    let stripped = regress::Regex::new(r"^\s*\(\s*|\s*\)\s*$").unwrap().replace_every(&first, "");
                    Some(stripped)
                }
                _ => None,
            });
            if selector == root || (selector == ":scope" && scope.as_deref() == Some(root.as_str())) {
                colors.push((prop.starts_with("--color-background-"), value.clone()));
            }
        }
    }
    if conditional || colors.is_empty() {
        return None;
    }
    let mut modes: Vec<&'static str> = vec![];
    for (background, value) in &colors {
        let rgb = parse_color(value)?;
        if *background && alpha_of(value) < 1.0 {
            return None;
        }
        let light_color = relative_luminance(rgb) > 0.18;
        let mode = if *background == light_color { "light" } else { "dark" };
        if !modes.contains(&mode) {
            modes.push(mode);
        }
    }
    if modes.len() == 1 { Some(modes[0]) } else { None }
}

trait RegexText {
    fn split_first(&self, text: &str) -> String;
    fn replace_every(&self, text: &str, with: &str) -> String;
}

impl RegexText for regress::Regex {
    fn split_first(&self, text: &str) -> String {
        match self.find(text) {
            Some(m) => text[..m.start()].to_string(),
            None => text.to_string(),
        }
    }
    fn replace_every(&self, text: &str, with: &str) -> String {
        let mut out = String::new();
        let mut at = 0;
        for m in self.find_iter(text) {
            out.push_str(&text[at..m.start()]);
            out.push_str(with);
            at = m.end();
        }
        out.push_str(&text[at..]);
        out
    }
}

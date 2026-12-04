//! How doctor proves a theme's fonts load: the families a font stylesheet
//! loads (following its local imports), the font service links in the app's
//! page head, and whether the app loads its fonts with next/font. Ports of
//! `fontStylesheetEvidence` and `pageFontLinks` (api/doctor/theme-checks.mjs),
//! `fontServiceFamilies` and `fontKey` (foundation/fonts/font-stylesheet.mjs),
//! and `rootLayoutImportsNextFont` and `nextFontFix`
//! (foundation/fonts/next-font.mjs).

use super::css;
use crate::discovery::nodepath as np;
use std::collections::BTreeSet;

/// `cssUnescape(text)`: a CSS name as CSS reads it.
pub fn css_unescape(text: &str) -> String {
    let re = crate::doctor_re!(r"\\(?:([0-9a-fA-F]{1,6})(?:\r\n|[ \t\n\r\f])?|(\r\n|[\n\r\f])|([\s\S])|$)", "g");
    let mut out = String::new();
    let mut last = 0;
    for m in re.find_iter(text) {
        out.push_str(&text[last..m.start()]);
        last = m.end();
        if let Some(hex) = m.group(1) {
            let code = u32::from_str_radix(&text[hex], 16).unwrap_or(0);
            out.push(if code == 0 || code > 0x10ffff || (0xd800..=0xdfff).contains(&code) { '\u{FFFD}' } else { char::from_u32(code).unwrap_or('\u{FFFD}') });
        } else if m.group(2).is_some() {
        } else if let Some(c) = m.group(3) {
            out.push_str(&text[c]);
        } else {
            out.push('\u{FFFD}');
        }
    }
    out.push_str(&text[last..]);
    out
}

/// `fontKey(family)`: a family name as CSS reads it, lower-cased.
pub fn font_key(family: &str) -> String {
    let unquoted: String = family.chars().filter(|c| *c != '"' && *c != '\'').collect();
    let unescaped = css_unescape(&unquoted);
    let trimmed = unescaped.trim_matches(crate::discovery::paths::js_ws);
    super::util::replace_all(crate::doctor_re!(r"\s+", "g"), trimmed, " ").to_lowercase()
}

/// JavaScript's `decodeURIComponent`; None where it throws.
pub fn decode_uri_component(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `fontServiceFamilies(url)`: the families a font service URL's `family=`
/// parameters name.
pub fn font_service_families(url: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for m in crate::doctor_re!(r#"family=([^&'")]+)"#, "g").find_iter(url) {
        let raw = url[m.group(1).unwrap()].replace('+', " ");
        let Some(value) = decode_uri_component(&raw) else { continue };
        for family in value.split('|') {
            let name = family.split(':').next().unwrap_or("");
            if !name.trim_matches(crate::discovery::paths::js_ws).is_empty() {
                out.insert(font_key(name));
            }
        }
    }
    out
}

/// `doctorStylesheetImportFile(specifier, fromFile)`: the file a stylesheet
/// `@import` names, beside the stylesheet first, then as a package resolved
/// from where the stylesheet really is.
pub fn stylesheet_import_file(specifier: &str, from_file: &str) -> Option<String> {
    if crate::doctor_re!(r"^(?:[a-z][a-z0-9+.-]*:|\/\/)", "i").find(specifier).is_some() {
        return None;
    }
    let beside = np::resolve(&[&np::dirname(from_file), specifier]);
    if np::is_file(&beside) {
        return Some(beside);
    }
    if crate::doctor_re!(r"^\.{1,2}\/").find(specifier).is_some() {
        return None;
    }
    let real = np::realpath(from_file).unwrap_or_else(|| from_file.to_string());
    use crate::js::resolve::{resolve, Mode, Resolved};
    match resolve(specifier, std::path::Path::new(&real), Mode::Cjs) {
        Ok(Resolved::File(f)) => {
            let f = f.to_string_lossy().into_owned();
            np::is_file(&f).then_some(f)
        }
        _ => None,
    }
}

/// What a font stylesheet proves (`fontStylesheetEvidence`).
#[derive(Default)]
pub struct Evidence {
    pub loaded: BTreeSet<String>,
    /// It imports a URL that names no families doctor can read.
    pub external: bool,
    /// It imports a local file doctor could not follow.
    pub unread: bool,
    /// It imports a font service URL that names its families.
    pub serviced: bool,
}

/// `fontStylesheetEvidence(css, file, seen)`. Err when the stylesheet does
/// not parse.
pub fn font_stylesheet_evidence(css_text: &str, file: Option<&str>, seen: &mut Vec<String>) -> Result<Evidence, String> {
    let nodes = css::parse(css_text)?;
    let mut ats = Vec::new();
    css::walk_at_rules(&nodes, &mut ats);
    let mut ev = Evidence::default();
    for a in ats {
        let css::Node::AtRule { name, params, children } = a else { continue };
        let lower = name.to_lowercase();
        if lower == "import" {
            let spec = super::core_styles::css_imports(&format!("@import {params};")).into_iter().next();
            let remote = spec.as_deref().map(|s| crate::doctor_re!(r"^(?:https?:)?\/\/", "i").find(s).is_some()).unwrap_or(true);
            if remote {
                let named = font_service_families(spec.as_deref().unwrap_or(""));
                if named.is_empty() {
                    ev.external = true;
                } else {
                    ev.serviced = true;
                }
                ev.loaded.extend(named);
                continue;
            }
            let spec = spec.unwrap_or_default();
            let Some(target) = file.and_then(|f| stylesheet_import_file(&spec, f)) else {
                ev.unread = true;
                continue;
            };
            if seen.contains(&target) {
                continue;
            }
            if seen.len() > 20 {
                ev.unread = true;
                continue;
            }
            seen.push(target.clone());
            match np::read_text(&target).ok_or_else(String::new).and_then(|t| font_stylesheet_evidence(&t, Some(&target), seen)) {
                Ok(inner) => {
                    ev.loaded.extend(inner.loaded);
                    ev.external |= inner.external;
                    ev.serviced |= inner.serviced;
                    ev.unread |= inner.unread;
                }
                Err(_) => ev.unread = true,
            }
            continue;
        }
        if lower != "font-face" {
            continue;
        }
        let mut ds = Vec::new();
        css::walk_decls(children, &mut ds);
        for d in ds {
            if d.prop.eq_ignore_ascii_case("font-family") {
                ev.loaded.insert(normalize_font_name(&d.value).to_lowercase());
            }
        }
    }
    Ok(ev)
}

/// `normalizeFontName(value)`.
pub fn normalize_font_name(v: &str) -> String {
    let t = v.trim_matches(crate::discovery::paths::js_ws);
    let unquoted = crate::doctor_re!(r#"^(['"])(.*)\1$"#, "u").find(t).map(|m| t[m.group(2).unwrap()].to_string()).unwrap_or_else(|| t.to_string());
    super::util::replace_all(crate::doctor_re!(r"\s+", "gu"), &unquoted, " ")
}

const APP_MODULE_EXTENSIONS: &[&str] = &[".tsx", ".jsx", ".js", ".mjs", ".ts"];

fn with_extensions(stems: &[&str]) -> Vec<String> {
    stems.iter().flat_map(|s| APP_MODULE_EXTENSIONS.iter().map(move |e| format!("{s}{e}"))).collect()
}

/// `APP_ROOT_LAYOUT_FILES`.
fn app_root_layout_files() -> Vec<String> {
    with_extensions(&["app/layout", "src/app/layout"])
}

/// `PAGES_APP_FILES`.
fn pages_app_files() -> Vec<String> {
    with_extensions(&["pages/_app", "src/pages/_app"])
}

/// `PAGE_HEAD_FILES`: the page files a font `<link>` goes in.
fn page_head_files() -> Vec<String> {
    let mut out: Vec<String> = ["index.html", "public/index.html", "src/index.html"].iter().map(|s| s.to_string()).collect();
    out.extend(app_root_layout_files());
    for stem in ["pages/_document", "src/pages/_document"] {
        for ext in [".tsx", ".jsx", ".js", ".mjs", ".ts"] {
            out.push(format!("{stem}{ext}"));
        }
    }
    out
}

/// `pageFontLinks(projectDir)`: the families the page head loads through a
/// font service `<link>`, and the first page file that exists.
pub fn page_font_links(project_dir: &str) -> (BTreeSet<String>, Option<String>) {
    let mut families = BTreeSet::new();
    let mut head: Option<String> = None;
    for name in page_head_files() {
        let Some(source) = np::read_text(&np::join2(project_dir, &name)) else { continue };
        if head.is_none() {
            head = Some(name.clone());
        }
        let hrefs = if crate::doctor_re!(r"\.html?$", "i").find(&name).is_some() {
            super::core_styles::stylesheet_link_hrefs(&source)
        } else {
            jsx_stylesheet_hrefs(&source)
        };
        for href in hrefs {
            if crate::doctor_re!(r"^(?:https?:)?\/\/fonts\.(?:googleapis\.com|bunny\.net)\/css2?\?", "iu").find(&href).is_none() {
                continue;
            }
            families.extend(font_service_families(&href));
        }
    }
    (families, head)
}

fn parse_app_module<R>(source: &str, f: impl FnOnce(&oxc::ast::ast::Program<'_>) -> R) -> Option<R> {
    use oxc::allocator::Allocator;
    use oxc::parser::Parser;
    use oxc::span::SourceType;
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, source, SourceType::unambiguous().with_typescript(true).with_jsx(true)).parse();
    if ret.fatal_error || !ret.diagnostics.is_empty() {
        return None;
    }
    Some(f(&ret.program))
}

/// `jsxStylesheetHrefs(source)`: the `href` of each stylesheet `<link>` a
/// layout module renders.
fn jsx_stylesheet_hrefs(source: &str) -> Vec<String> {
    use oxc::ast::ast::*;
    use oxc_ast_visit::{walk, Visit};
    struct V {
        out: Vec<String>,
    }
    fn text(attr: &JSXAttribute<'_>) -> Option<String> {
        match attr.value.as_ref()? {
            JSXAttributeValue::StringLiteral(s) => Some(s.value.display().to_string()),
            JSXAttributeValue::ExpressionContainer(c) => match &c.expression {
                JSXExpression::StringLiteral(s) => Some(s.value.display().to_string()),
                JSXExpression::TemplateLiteral(t) if t.expressions.is_empty() => t.quasis.first().and_then(|q| q.value.cooked.as_ref()).map(|c| c.display().to_string()),
                _ => None,
            },
            _ => None,
        }
    }
    impl<'a> Visit<'a> for V {
        fn visit_jsx_opening_element(&mut self, it: &JSXOpeningElement<'a>) {
            if let JSXElementName::Identifier(id) = &it.name {
                if id.name == "link" {
                    let attr = |name: &str| {
                        it.attributes.iter().find_map(|a| match a {
                            JSXAttributeItem::Attribute(at) if matches!(&at.name, JSXAttributeName::Identifier(n) if n.name == name) => Some(text(at)),
                            _ => None,
                        })
                        .flatten()
                    };
                    if let (Some(rel), Some(href)) = (attr("rel"), attr("href")) {
                        if !href.is_empty() && !rel.is_empty() && rel.split(char::is_whitespace).any(|w| w.eq_ignore_ascii_case("stylesheet")) {
                            self.out.push(href);
                        }
                    }
                }
            }
            walk::walk_jsx_opening_element(self, it);
        }
    }
    parse_app_module(source, |program| {
        let mut v = V { out: Vec::new() };
        v.visit_program(program);
        v.out
    })
    .unwrap_or_default()
}

/// `moduleImports(file)`: the specifiers a module imports or re-exports
/// from; None when it cannot be read or parsed.
fn module_imports(file: &str) -> Option<Vec<String>> {
    use oxc::ast::ast::*;
    let source = np::read_text(file)?;
    parse_app_module(&source, |program| {
        program
            .body
            .iter()
            .filter_map(|node| match node {
                Statement::ImportDeclaration(d) => Some(d.source.value.display().to_string()),
                Statement::ExportFromDeclaration(d) => Some(d.source.value.display().to_string()),
                Statement::ExportAllDeclaration(d) => Some(d.source.value.display().to_string()),
                _ => None,
            })
            .collect()
    })
}

fn is_next_font_import(spec: &str) -> bool {
    spec == "next/font/google" || spec == "next/font/local" || spec == "geist/font" || spec.starts_with("geist/font/")
}

/// `resolveLocalModule(specifier, fromFile, {bundler: true})`.
fn resolve_bundler_module(specifier: &str, from_file: &str) -> Option<String> {
    const EXTENSIONS: &[&str] = &[".mjs", ".js", ".cjs", ".mts", ".ts", ".cts", ".tsx", ".jsx", ".json"];
    if !specifier.starts_with('.') {
        return None;
    }
    let written = super::util::replace_all(crate::doctor_re!(r"[?#].*$", "su"), specifier, "");
    let base = np::resolve(&[&np::dirname(from_file), &written]);
    let mut candidates = vec![base.clone()];
    let ext = np::extname(&base);
    let typed: &[&str] = match ext.as_str() {
        ".js" => &[".ts", ".tsx"],
        ".jsx" => &[".tsx", ".ts"],
        ".mjs" => &[".mts"],
        ".cjs" => &[".cts"],
        _ => &[],
    };
    for t in typed {
        candidates.push(format!("{}{t}", &base[..base.len() - ext.len()]));
    }
    candidates.extend(EXTENSIONS.iter().map(|e| format!("{base}{e}")));
    let pkg_file = np::join2(&base, "package.json");
    if np::is_file(&pkg_file) {
        if let Some(pkg) = np::read_json(&pkg_file) {
            for field in ["module", "main"] {
                if let Some(entry) = pkg.get(field).and_then(|v| v.as_str()) {
                    let entry = np::resolve(&[&base, entry]);
                    candidates.push(entry.clone());
                    candidates.extend(EXTENSIONS.iter().map(|e| format!("{entry}{e}")));
                }
            }
        }
    }
    candidates.extend(EXTENSIONS.iter().map(|e| np::join2(&base, &format!("index{e}"))));
    candidates.into_iter().find(|c| np::is_file(c))
}

/// `resolveAppImport(specifier, fromFile)`.
fn resolve_app_import(specifier: &str, from_file: &str) -> Option<String> {
    if specifier.starts_with('.') {
        return resolve_bundler_module(specifier, from_file);
    }
    super::ts_paths::resolve_path(&super::ts_paths::paths_for(from_file), specifier)
}

fn loads_next_font(file: &str, imports: &[String]) -> bool {
    if imports.iter().any(|s| is_next_font_import(s)) {
        return true;
    }
    imports.iter().any(|spec| resolve_app_import(spec, file).and_then(|t| module_imports(&t)).map(|nested| nested.iter().any(|s| is_next_font_import(s))).unwrap_or(false))
}

/// `rootLayoutImportsNextFont(dir)`: whether the App Router root layout or
/// the Pages Router custom App loads a next/font family, itself or through
/// one module of the app's own.
pub fn root_layout_imports_next_font(dir: &str) -> bool {
    let project_dir = crate::commands::theme::state::find_theme_project(dir).map(|p| p.0).unwrap_or_else(|_| dir.to_string());
    for files in [app_root_layout_files(), pages_app_files()] {
        for name in files {
            let file = np::join2(&project_dir, &name);
            let Some(imports) = module_imports(&file) else { continue };
            if loads_next_font(&file, &imports) {
                return true;
            }
            break;
        }
    }
    false
}

/// `nextFontFix(recipe)`.
pub fn next_font_fix(recipe: &str) -> String {
    format!(
        "This app loads fonts with next/font, which loads each family under a name of its own: set the theme's font family to the font's CSS variable, for example family: 'var(--font-geist-sans)' (recipe: {recipe})"
    )
}

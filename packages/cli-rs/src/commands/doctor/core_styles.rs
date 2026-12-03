//! Whether the app loads Core's component styles (`checkCoreStylesheets` and
//! `sourceBuildSetup` in `api/doctor/doctor.mjs`), and the stylesheet and page
//! readers they use.

use super::css;
use super::source_files::{list_project_source_files, ListOptions};
use super::themes_app::module_specifiers;
use super::{Check, Status};
use crate::discovery::nodepath as np;
use crate::json::Value;
use std::collections::BTreeSet;

/// Core's component styles, the stylesheet an Astryx app imports once.
pub const CORE_STYLESHEET: &str = "@astryxdesign/core/astryx.css";

/// Config files a build that compiles Core from source names its plugin in.
const SOURCE_BUILD_CONFIGS: &[(&str, &str)] = &[("next.config", "withAstryx()"), ("vite.config", "astryxStylex()")];

const CONFIG_EXTENSIONS: &[&str] = &[".js", ".mjs", ".cjs", ".ts", ".mts", ".cts"];

/// The PostCSS config files PostCSS reads in JSON.
const POSTCSS_JSON_CONFIGS: &[&str] = &[".postcssrc", ".postcssrc.json"];

fn read_text(file: &str) -> Option<String> {
    std::fs::read_to_string(file).ok()
}

fn names_build_package(name: &str) -> bool {
    name == "@astryxdesign/build" || name.starts_with("@astryxdesign/build/")
}

/// `cssImports(css)`: what a stylesheet's `@import` rules load.
pub fn css_imports(css_text: &str) -> Vec<String> {
    let Ok(nodes) = css::parse(css_text) else { return vec![] };
    let mut ats = Vec::new();
    css::walk_at_rules(&nodes, &mut ats);
    let re = crate::doctor_re!(r#"^\s*(?:url\(\s*(['"]?)([\s\S]*?)\1\s*\)|(['"])([\s\S]*?)\3)"#);
    let mut out = Vec::new();
    for a in ats {
        if let css::Node::AtRule { name, params, .. } = a {
            if !name.eq_ignore_ascii_case("import") {
                continue;
            }
            if let Some(m) = re.find(params) {
                let url = m.group(2).or(m.group(4)).map(|r| params[r].to_string()).unwrap_or_default();
                if !url.is_empty() {
                    out.push(url);
                }
            }
        }
    }
    out
}

/// `doctorStylesheetAtRules(css)`: the names of a stylesheet's at-rules,
/// lowercased; empty for CSS that does not parse.
pub fn stylesheet_at_rules(css_text: &str) -> BTreeSet<String> {
    let Ok(nodes) = css::parse(css_text) else { return BTreeSet::new() };
    let mut ats = Vec::new();
    css::walk_at_rules(&nodes, &mut ats);
    ats.iter()
        .filter_map(|a| match a {
            css::Node::AtRule { name, .. } => Some(name.to_lowercase()),
            _ => None,
        })
        .collect()
}

/// `stylesheetLinkHrefs(page)`: the `href` of every stylesheet `<link>`.
pub fn stylesheet_link_hrefs(page: &str) -> Vec<String> {
    let text = super::util::replace_all(crate::doctor_re!(r"<!--[\s\S]*?-->", "u"), page, " ");
    let text = super::util::replace_all(crate::doctor_re!(r"\/\*[\s\S]*?\*\/", "u"), &text, " ");
    let mut out = Vec::new();
    for tag in crate::doctor_re!(r"<link\b[^>]*>", "iu").find_iter(&text) {
        let attributes = &text[tag.range()];
        let rel = crate::doctor_re!(r#"\brel\s*=\s*(?:\{?\s*(["'`])([^"'`]*)\1|([^\s"'`>]+))"#, "iu")
            .find(attributes)
            .and_then(|m| m.group(2).or(m.group(3)).map(|r| attributes[r].to_string()));
        let Some(rel) = rel else { continue };
        if rel.is_empty() || !rel.split_whitespace().any(|w| w.eq_ignore_ascii_case("stylesheet")) {
            continue;
        }
        if let Some(m) = crate::doctor_re!(r#"\bhref\s*=\s*\{?\s*(["'`])([^"'`]*)\1"#, "iu").find(attributes) {
            if let Some(r) = m.group(2) {
                out.push(attributes[r].to_string());
            }
        }
    }
    out
}

/// `linksCoreStylesheet(html)`.
pub fn links_core_stylesheet(html: &str) -> bool {
    let re = crate::doctor_re!(r#"@astryxdesign\/core(?:@[^/"'\s]+)?\/(?:dist\/)?astryx\.css(?:[?#"'\s]|$)"#, "u");
    stylesheet_link_hrefs(html).iter().any(|h| re.find(h).is_some())
}

/// `stringValues(source)`: the string values a source holds, object keys
/// included, read from its syntax tree; Err when it does not parse.
pub fn string_values(source: &str) -> Result<BTreeSet<String>, ()> {
    use oxc::allocator::Allocator;
    use oxc::ast::ast::*;
    use oxc::parser::Parser;
    use oxc::span::SourceType;
    use oxc_ast_visit::{walk, Visit};
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, source, SourceType::unambiguous().with_typescript(true).with_jsx(true)).parse();
    if ret.fatal_error || !ret.diagnostics.is_empty() {
        return Err(());
    }
    struct V {
        out: BTreeSet<String>,
    }
    impl<'a> Visit<'a> for V {
        fn visit_directive(&mut self, _it: &Directive<'a>) {}
        fn visit_string_literal(&mut self, it: &StringLiteral<'a>) {
            self.out.insert(it.value.display().to_string());
        }
        fn visit_template_literal(&mut self, it: &TemplateLiteral<'a>) {
            if it.expressions.is_empty() {
                if let Some(cooked) = it.quasis.first().and_then(|q| q.value.cooked.as_ref()) {
                    self.out.insert(cooked.display().to_string());
                }
            }
            walk::walk_template_literal(self, it);
        }
        fn visit_jsx_attribute_value(&mut self, it: &JSXAttributeValue<'a>) {
            if let JSXAttributeValue::StringLiteral(s) = it {
                self.out.insert(s.value.display().to_string());
            }
            walk::walk_jsx_attribute_value(self, it);
        }
    }
    let mut v = V { out: BTreeSet::new() };
    v.visit_program(&ret.program);
    Ok(v.out)
}

/// Every string in a JSON value, object keys included.
fn json_strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|v| json_strings(v, out)),
        Value::Object(m) => {
            for (k, v) in m {
                out.push(k.clone());
                json_strings(v, out);
            }
        }
        _ => {}
    }
}

/// `postcssConfigLoadingBuild(root)`: the PostCSS config file that loads a
/// plugin of `@astryxdesign/build`, or None.
fn postcss_config_loading_build(root: &str) -> Option<String> {
    for ext in CONFIG_EXTENSIONS {
        for config in [format!("postcss.config{ext}"), format!(".postcssrc{ext}")] {
            let Some(source) = read_text(&np::join2(root, &config)) else { continue };
            if !source.contains("@astryxdesign/build") {
                continue;
            }
            if let Ok(values) = string_values(&source) {
                if values.iter().any(|v| names_build_package(v)) {
                    return Some(config);
                }
            }
        }
    }
    for config in POSTCSS_JSON_CONFIGS.iter().copied().chain(["package.json"]) {
        let Some(text) = read_text(&np::join2(root, config)) else { continue };
        let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
        let postcss = if config == "package.json" { value.get("postcss").cloned().unwrap_or(Value::Null) } else { value };
        let mut strings = Vec::new();
        json_strings(&postcss, &mut strings);
        if strings.iter().any(|s| names_build_package(s)) {
            return Some(config.to_string());
        }
    }
    None
}

fn relative_or_self(root: &str, file: &str) -> String {
    let r = np::relative(root, file);
    if r.is_empty() {
        file.to_string()
    } else {
        r
    }
}

/// `sourceBuildSetup(root)`: how an app compiles Core's styles from its source
/// with `@astryxdesign/build`, or None.
pub fn source_build_setup(root: &str) -> Option<String> {
    for (stem, plugin) in SOURCE_BUILD_CONFIGS {
        for ext in CONFIG_EXTENSIONS {
            let Some(source) = read_text(&np::join2(root, &format!("{stem}{ext}"))) else { continue };
            if !source.contains("@astryxdesign/build") {
                continue;
            }
            if let Ok(specs) = module_specifiers(&source, false) {
                if specs.iter().any(|s| names_build_package(s)) {
                    return Some(format!("{plugin} in {stem}{ext}"));
                }
            }
        }
    }
    let rule = crate::doctor_re!(r"@(?:astryx|stylex)\s*;", "iu");
    for file in list_project_source_files(root, "", ListOptions { stylesheets: true, ..Default::default() }) {
        if !file.ends_with(".css") {
            continue;
        }
        let Some(css_text) = read_text(&file) else { continue };
        if rule.find(&css_text).is_none() {
            continue;
        }
        let rules = stylesheet_at_rules(&css_text);
        let place = relative_or_self(root, &file);
        if rules.contains("astryx") {
            return Some(format!("the `@astryx;` rule in {place}"));
        }
        if rules.contains("stylex") {
            if let Some(config) = postcss_config_loading_build(root) {
                return Some(format!("the `@stylex;` rule in {place}, with @astryxdesign/build in {config}"));
            }
        }
    }
    None
}

/// `coreStylesheetLoad(root)`: the first project file that loads Core's
/// component styles, and how many source files that name it did not parse.
fn core_stylesheet_load(root: &str) -> (Option<String>, usize) {
    let mut unparsed = 0;
    let page = crate::doctor_re!(r"\.html?$", "u");
    for file in list_project_source_files(root, "", ListOptions { stylesheets: true, pages: true, ..Default::default() }) {
        let Some(source) = read_text(&file) else { continue };
        if !source.contains("astryx.css") {
            continue;
        }
        if file.ends_with(".css") {
            if css_imports(&source).iter().any(|s| s == CORE_STYLESHEET) {
                return (Some(file), unparsed);
            }
            continue;
        }
        if page.find(&file).is_some() {
            if links_core_stylesheet(&source) {
                return (Some(file), unparsed);
            }
            continue;
        }
        match module_specifiers(&source, false) {
            Ok(specs) if specs.contains(CORE_STYLESHEET) => return (Some(file), unparsed),
            Ok(_) => {}
            Err(()) => unparsed += 1,
        }
    }
    (None, unparsed)
}

/// `checkCoreStylesheets(ctx)`: None without Core.
pub fn check_core_stylesheets(core_dir: Option<&str>, root: &str) -> Option<Check> {
    core_dir?;
    let id = "core-stylesheets";
    let label = "Core's component styles loaded";
    let (file, unparsed) = core_stylesheet_load(root);
    if let Some(file) = file {
        return Some(Check::new(
            id,
            label,
            Status::Pass,
            format!("{} loads {CORE_STYLESHEET}, Core's component styles.", relative_or_self(root, &file)),
        ));
    }
    if let Some(setup) = source_build_setup(root) {
        return Some(Check::new(
            id,
            label,
            Status::Info,
            format!("Not checked: this app compiles Core's styles from source ({setup}), so it does not need {CORE_STYLESHEET}."),
        ));
    }
    let note = if unparsed > 0 { format!(" {unparsed} source file(s) that name it could not be parsed.") } else { String::new() };
    Some(
        Check::new(
            id,
            label,
            Status::Warn,
            format!("Found nothing in project source, stylesheets or pages that imports or links {CORE_STYLESHEET}, Core's component styles. Without them, Astryx components render unstyled.{note}"),
        )
        .fix("Import Core's stylesheets once, in the app's global stylesheet: `@import '@astryxdesign/core/reset.css';` then `@import '@astryxdesign/core/astryx.css';`. Or import both in the app's entry module, reset.css first."),
    )
}

/// `doctorStylesheetOnlyLoads(css)`: the `@import` specifiers of a sheet whose
/// only rules are `@import` rules and `@layer` order statements; None when it
/// holds any other rule, a `@layer` block, or does not parse.
pub fn stylesheet_only_loads(css_text: &str) -> Option<Vec<String>> {
    use crate::commands::experimental::render::css as pc;
    let tree = pc::parse(css_text).ok()?;
    let mut specs = Vec::new();
    for &id in tree.nodes[0].nodes.as_deref().unwrap_or(&[]) {
        let n = &tree.nodes[id];
        if n.removed {
            continue;
        }
        match &n.kind {
            pc::Kind::AtRule { name, params, .. } => {
                let name = name.to_lowercase();
                if name == "layer" && n.nodes.is_none() {
                    continue;
                }
                if name != "import" {
                    return None;
                }
                let spec = css_imports(&format!("@import {params};")).into_iter().next()?;
                specs.push(spec);
            }
            pc::Kind::Rule { .. } | pc::Kind::Decl { .. } => return None,
            _ => {}
        }
    }
    Some(specs)
}

/// `builtProjectRoot(target, cwd)`: the nearest folder at or above the path
/// that holds a package.json.
pub fn built_project_root(target: &str, cwd: &str) -> Option<String> {
    let mut dir = np::resolve(&[cwd, target]);
    match std::fs::metadata(&dir) {
        Ok(m) if !m.is_dir() => dir = np::dirname(&dir),
        Ok(_) => {}
        Err(_) => dir = np::resolve1(cwd),
    }
    loop {
        if np::exists(&np::join2(&dir, "package.json")) {
            return Some(dir);
        }
        let parent = np::dirname(&dir);
        if parent == dir {
            return None;
        }
        dir = parent;
    }
}

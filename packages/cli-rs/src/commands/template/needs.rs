//! What a copied template needs that the project lacks.
//! Port of foundation/discovery/template-needs.mjs.

use super::{fsutil, ApiError};
use crate::cli::command::Invocation;
use crate::json::Value;
use std::path::Path;

pub struct Needs {
    pub notes: Vec<String>,
    pub missing: Vec<String>,
    pub install_command: Option<String>,
}

const NODE_BUILTINS: &[&str] = &[
    "_http_agent", "_http_client", "_http_common", "_http_incoming", "_http_outgoing", "_http_server", "_stream_duplex",
    "_stream_passthrough", "_stream_readable", "_stream_transform", "_stream_wrap", "_stream_writable", "_tls_common",
    "_tls_wrap", "assert", "assert/strict", "async_hooks", "buffer", "child_process", "cluster", "console", "constants",
    "crypto", "dgram", "diagnostics_channel", "dns", "dns/promises", "domain", "events", "fs", "fs/promises", "http",
    "http2", "https", "inspector", "inspector/promises", "module", "net", "os", "path", "path/posix", "path/win32",
    "perf_hooks", "process", "punycode", "querystring", "readline", "readline/promises", "repl", "stream",
    "stream/consumers", "stream/promises", "stream/web", "string_decoder", "sys", "timers", "timers/promises", "tls",
    "trace_events", "tty", "url", "util", "util/types", "v8", "vm", "wasi", "worker_threads", "zlib",
];

/// `extractImportedPackages`: the npm packages a source's real module
/// specifiers name (imports, re-exports, dynamic imports, `require`, type
/// imports), in the order it first names them.
pub fn imported_packages(source: &str) -> Vec<String> {
    let npm_name = regress::Regex::new(r"^(?:@[\w.-]+\/[\w-][\w.-]*|[A-Za-z0-9][\w.-]*)$").expect("regex");
    let mut out: Vec<String> = Vec::new();
    for spec in module_specifiers(source) {
        if spec.starts_with("node:") || spec.starts_with('.') || spec.starts_with('/') {
            continue;
        }
        let name = if spec.starts_with('@') {
            spec.split('/').take(2).collect::<Vec<_>>().join("/")
        } else {
            spec.split('/').next().unwrap_or("").to_string()
        };
        if NODE_BUILTINS.contains(&name.as_str()) || npm_name.find(&name).is_none() {
            continue;
        }
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// `moduleSpecifiers(source)`: the module specifiers a source imports or
/// re-exports. The store a published CLI carries is absent from a checkout,
/// so every source is parsed.
fn module_specifiers(source: &str) -> Vec<String> {
    parsed_specifiers(source)
}

/// `parsedSpecifiers(source)`: read from the source's syntax tree; a source
/// the parser cannot read is scanned line by line instead.
pub fn parsed_specifiers(source: &str) -> Vec<String> {
    use oxc::allocator::Allocator;
    use oxc::ast::ast::*;
    use oxc::parser::Parser;
    use oxc::span::SourceType;
    use oxc_ast_visit::{walk, Visit};
    let alloc = Allocator::default();
    let parsed = Parser::new(&alloc, source, SourceType::tsx()).parse();
    if parsed.fatal_error {
        return scanned_specifiers(source);
    }
    fn written(e: &Expression) -> Option<String> {
        match e {
            Expression::StringLiteral(s) => Some(js_str(s.value)),
            Expression::TemplateLiteral(t) if t.expressions.is_empty() => {
                t.quasis.first().and_then(|q| q.value.cooked).map(js_str)
            }
            _ => None,
        }
    }
    struct Specs(Vec<String>);
    impl<'a> Visit<'a> for Specs {
        fn visit_import_declaration(&mut self, it: &ImportDeclaration<'a>) {
            self.0.push(js_str(it.source.value));
            walk::walk_import_declaration(self, it);
        }
        fn visit_export_from_declaration(&mut self, it: &ExportFromDeclaration<'a>) {
            self.0.push(js_str(it.source.value));
            walk::walk_export_from_declaration(self, it);
        }
        fn visit_export_all_declaration(&mut self, it: &ExportAllDeclaration<'a>) {
            self.0.push(js_str(it.source.value));
            walk::walk_export_all_declaration(self, it);
        }
        fn visit_import_expression(&mut self, it: &ImportExpression<'a>) {
            if let Some(s) = written(&it.source) {
                self.0.push(s);
            }
            walk::walk_import_expression(self, it);
        }
        fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
            if let Expression::Identifier(id) = &it.callee {
                if id.name == "require" {
                    if let Some(s) = it.arguments.first().and_then(|a| a.as_expression()).and_then(written) {
                        self.0.push(s);
                    }
                }
            }
            walk::walk_call_expression(self, it);
        }
        fn visit_ts_external_module_reference(&mut self, it: &TSExternalModuleReference<'a>) {
            self.0.push(js_str(it.expression.value));
            walk::walk_ts_external_module_reference(self, it);
        }
        fn visit_ts_import_type(&mut self, it: &TSImportType<'a>) {
            self.0.push(js_str(it.source.value));
            walk::walk_ts_import_type(self, it);
        }
    }
    let mut v = Specs(Vec::new());
    v.visit_program(&parsed.program);
    v.0
}

/// A JS string's text (a lone surrogate reads as U+FFFD).
fn js_str(v: oxc::str::JSStr) -> String {
    String::from_utf16_lossy(&v.encode_utf16().collect::<Vec<u16>>())
}

/// A source with its comments removed; strings and template literals stay
/// whole (`withoutComments`).
fn without_comments(source: &str) -> String {
    let s: Vec<char> = source.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        let ch = s[i];
        let next = s.get(i + 1).copied();
        if ch == '/' && next == Some('/') {
            while i < s.len() && s[i] != '\n' {
                i += 1;
            }
            out.push('\n');
        } else if ch == '/' && next == Some('*') {
            let mut end = None;
            let mut k = i + 2;
            while k + 1 < s.len() {
                if s[k] == '*' && s[k + 1] == '/' {
                    end = Some(k);
                    break;
                }
                k += 1;
            }
            i = match end {
                None => s.len(),
                Some(e) => e + 1,
            };
        } else if ch == '\'' || ch == '"' || ch == '`' {
            let mut j = i + 1;
            while j < s.len() && s[j] != ch {
                if s[j] == '\\' {
                    j += 1;
                } else if ch != '`' && s[j] == '\n' {
                    break;
                }
                j += 1;
            }
            out.extend(&s[i..(j + 1).min(s.len())]);
            i = j;
        } else {
            out.push(ch);
        }
        i += 1;
    }
    out
}

/// `scannedSpecifiers(source)`: statements that start a line.
fn scanned_specifiers(source: &str) -> Vec<String> {
    let code = without_comments(source);
    let re = regress::Regex::with_flags(
        r#"^\s*import\s*['"]([^'"\n]+)['"]|^\s*(?:import|export)\b[^'";]*?\bfrom\s*['"]([^'"\n]+)['"]|\bimport\(\s*['"]([^'"\n]+)['"]\s*\)"#,
        "m",
    )
    .expect("regex");
    re.find_iter(&code)
        .filter_map(|m| m.group(1).or(m.group(2)).or(m.group(3)).map(|g| code[g].to_string()))
        .collect()
}

fn read_json(p: &str) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

fn deps_of(pkg: &Value) -> Vec<String> {
    let mut v = Vec::new();
    for k in ["dependencies", "devDependencies"] {
        if let Some(Value::Object(m)) = pkg.get(k) {
            v.extend(m.keys().cloned());
        }
    }
    v
}

fn workspace_root(start: &str) -> String {
    crate::discovery::paths::find_workspace_root(start)
}

/// `decidePackageManagerIn(dir)`: (pm, or None when the lockfiles tie and
/// nothing decides; the lockfiles in the order the JS lists them).
fn decide_in(dir: &str) -> Option<(Option<String>, Vec<String>)> {
    let d = crate::discovery::package_manager::decide_package_manager_in(dir)?;
    let locks = d.lockfiles.iter().map(|l| l.file.to_string()).collect();
    Some((if d.ambiguous { None } else { Some(d.pm.clone()) }, locks))
}

fn add_verb(pm: &str) -> &'static str {
    match pm {
        "pnpm" => "pnpm add",
        "yarn" => "yarn add",
        "bun" => "bun add",
        _ => "npm install",
    }
}

fn detect_stylex(cwd: &str) -> bool {
    let Some(pkg) = read_json(&fsutil::join(cwd, "package.json")) else { return false };
    let deps = deps_of(&pkg);
    [
        "@stylexjs/babel-plugin", "@stylexjs/rollup-plugin", "@stylexjs/webpack-plugin", "@stylexjs/nextjs-plugin",
        "@stylexjs/unplugin", "vite-plugin-stylex", "unplugin-stylex", "@stylexswc/unplugin", "@stylexswc/nextjs-plugin",
        "stylex-webpack",
    ]
    .iter()
    .any(|d| deps.iter().any(|x| x == d))
}

/// `installSpecs(packages, cwd).specs`: each package at the CLI workspace's
/// range; a `*` range pins nothing, so the bare name says the same.
// TEMP: replace with the release lane's `coreMatchedAdd` once the official
// package list is ported: only Core, the CLI and packages released with Core
// take the project's Core release, and template needs never name those.
fn install_specs(inv: &Invocation, packages: &[String]) -> Vec<String> {
    let ranges = read_json(&fsutil::path_str(&inv.cli_root.join("package.json")))
        .and_then(|p| p.get("devDependencies").cloned())
        .unwrap_or(Value::Null);
    packages
        .iter()
        .map(|p| match ranges.get(p).and_then(|v| v.as_str()) {
            Some(r) if !r.is_empty() && r != "*" => format!("{p}@\"{r}\""),
            _ => p.clone(),
        })
        .collect()
}

/// `analyzeTemplateNeeds`.
pub fn analyze(inv: &Invocation, source: &str, cwd: &str) -> Needs {
    let imported = imported_packages(source);
    let external: Vec<String> = imported
        .iter()
        .filter(|n| *n != "react" && *n != "react-dom" && !n.starts_with("@astryxdesign/") && *n != "@stylexjs/stylex")
        .cloned()
        .collect();
    let project_deps = read_json(&fsutil::join(cwd, "package.json")).map(|p| deps_of(&p)).unwrap_or_default();
    // Outside a project, a page takes what the hosted run's package set
    // provides; a CLI run outside `render` hosts no page, so it provides none.
    let missing: Vec<String> = external.into_iter().filter(|p| !project_deps.contains(p)).collect();
    // In a folder that no package.json holds, an install would make the
    // folder a project, so the missing packages are named for the project
    // that uses the page instead.
    let unpackaged = crate::discovery::paths::find_package_root(cwd).is_none();
    let mut install = None;
    let mut no_cmd = None;
    if !missing.is_empty() && !unpackaged {
        let specs = install_specs(inv, &missing);
        let root = workspace_root(cwd);
        let mut dir = fsutil::normalize(cwd);
        let mut verb: Option<String> = Some("npm install".into());
        loop {
            if let Some((pm, locks)) = decide_in(&dir) {
                match pm {
                    Some(pm) => verb = Some(add_verb(&pm).to_string()),
                    None => {
                        verb = None;
                        let r = fsutil::relative(cwd, &dir);
                        let where_ = if r.is_empty() { ".".to_string() } else { r };
                        no_cmd = Some(format!(
                            "Install missing dependencies: {}. No install command: {where_} has {}, and nothing there says which package manager to use.",
                            specs.join(" "),
                            locks.join(" and ")
                        ));
                    }
                }
                break;
            }
            let p = fsutil::dirname(&dir);
            if dir == root || p == dir {
                break;
            }
            dir = p;
        }
        if let Some(v) = verb {
            install = Some(format!("{v} {}", specs.join(" ")));
        }
    }
    // TEMP: the install guidance an integration declares (`installGuidanceFor`)
    // replaces the command once the shell lane reads declared CLI settings.
    let uses_stylex = imported.iter().any(|x| x == "@stylexjs/stylex");
    let mut notes = Vec::new();
    if !missing.is_empty() {
        notes.push(if unpackaged {
            format!("Missing dependencies: {}. Install them in the project that uses this page.", missing.join(", "))
        } else {
            match &install {
                Some(c) => format!("Install missing dependencies: {c}"),
                None => no_cmd.unwrap_or_default(),
            }
        });
    }
    if uses_stylex && !detect_stylex(cwd) {
        notes.push(format!(
            "This template uses StyleX. Your project needs a StyleX compiler plugin \u{2014} see `{}` for setup steps.",
            crate::cli::env::format_cli_command("docs styling-overview stylex-own-code")
        ));
    }
    Needs { notes, missing, install_command: install }
}

/// `writeFailed(path, cwd, err)`.
pub fn write_failed(path: &str, cwd: &str, e: &std::io::Error) -> ApiError {
    let rel = {
        let r = fsutil::relative(cwd, path);
        if r.is_empty() { path.to_string() } else { r }
    };
    let msg = super::node_err(e, "open", path);
    let errno = msg.split(':').next().unwrap_or("").to_string();
    write_failed_code(path, cwd, &errno)
}

/// `writeFailed` for an error whose code is known.
pub fn write_failed_code(path: &str, cwd: &str, errno: &str) -> ApiError {
    let rel = {
        let r = fsutil::relative(cwd, path);
        if r.is_empty() { path.to_string() } else { r }
    };
    let why = if errno == "EACCES" || errno == "EPERM" { " (no permission)" } else { "" };
    ApiError::new(&format!("Could not write {rel}: {errno}{why}. Nothing was written."), "ERR_WRITE_FAILED")
}

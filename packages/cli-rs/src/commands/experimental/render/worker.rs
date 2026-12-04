//! Port of `foundation/render/page-worker.mjs`: load the page through the
//! module loader and render its default export with React's own static
//! renderer (React and the page are npm/user modules, run in-process).
//!
//! The page's local module graph is read first (oxc): each bare import is
//! resolved here, so outside a project React, React DOM and StyleX come from
//! the CLI's package set and Astryx packages fall back to it; stylesheet and
//! asset imports are recorded and replaced with small modules.

use super::page::{asset_data_uri, is_asset_path, package_of, rerr, PageText, RenderError, Served, WorkerOut};
use crate::discovery::nodepath as np;
use crate::js::resolve::{resolve, Mode, Resolved};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const SINGLE_COPY: [&str; 3] = ["react", "react-dom", "@stylexjs/stylex"];

fn is_local(file: &str, entry: &str, root: &str) -> bool {
    let root_prefix = if root.ends_with('/') { root.to_string() } else { format!("{root}/") };
    !file.contains("/node_modules/") && (file == entry || file.starts_with(&root_prefix))
}

fn resolve_file(spec: &str, from: &str) -> Option<String> {
    match resolve(spec, Path::new(from), Mode::Jiti) {
        Ok(Resolved::File(f)) => Some(f.to_string_lossy().to_string()),
        _ => None,
    }
}

/// Every module specifier one source imports or re-exports, in order.
fn imports_of(source: &str, file: &str) -> Result<Vec<String>, String> {
    use oxc::allocator::Allocator;
    use oxc::ast::ast::{Expression, Statement};
    use oxc::parser::Parser;
    use oxc::span::SourceType;
    let alloc = Allocator::default();
    let st = SourceType::from_path(file).unwrap_or_else(|_| SourceType::tsx()).with_jsx(true);
    let ret = Parser::new(&alloc, source, st).parse();
    if let Some(e) = ret.diagnostics.first() {
        return Err(e.message.to_string());
    }
    let mut out = Vec::new();
    for s in &ret.program.body {
        match s {
            Statement::ImportDeclaration(d) => out.push(d.source.value.as_str().unwrap_or("").to_string()),
            Statement::ExportAllDeclaration(d) => out.push(d.source.value.as_str().unwrap_or("").to_string()),
            Statement::ExportFromDeclaration(d) => out.push(d.source.value.as_str().unwrap_or("").to_string()),
            _ => {}
        }
    }
    // Dynamic import('x') with a literal anywhere in the source.
    let _ = Expression::is_literal;
    let re = regress::Regex::new(r#"\bimport\(\s*(['"])([^'"]+)\1\s*\)"#).unwrap();
    for m in re.find_iter(source) {
        out.push(source[m.group(2).unwrap()].to_string());
    }
    Ok(out)
}

pub struct Plan {
    pub aliases: Vec<(String, PathBuf)>,
    pub local_files: Vec<String>,
    pub packages: Vec<String>,
    pub imported_css: Vec<(String, String)>,
    pub package_css: Vec<(String, String)>,
    pub skipped_css: Vec<String>,
    pub assets: Vec<String>,
    pub from_set: Vec<(String, String)>,
    pub texts: Vec<PageText>,
    pub fn_texts: Vec<(String, Vec<String>)>,
    /// Per module, the stylesheets, JSON and images it imports.
    pub side_files: Vec<(String, Vec<String>)>,
    /// Modules whose StyleX calls were compiled, with their new text.
    pub overrides: Vec<(PathBuf, String)>,
    /// Whether a module of the page imports a recharts chart.
    pub has_charts: bool,
    pub stylex_rules: Vec<super::stylex::Rule>,
    /// Each StyleX constant the page's modules declare.
    pub stylex_consts: Vec<(String, String)>,
    /// Each media query the page's own code asks in JavaScript.
    pub screen_queries: Vec<String>,
    /// Each prop the page's own files give a Core component by name, with
    /// where its element opens.
    pub prop_names: Vec<(crate::commands::doctor::core_props::PropUse, (usize, usize))>,
    pub prop_values: Vec<super::prop_values::PropValue>,
    pub literals: super::remote_literals::Literals,
    /// Every path-alias import a local module makes, with the file it names.
    pub alias_imports: Vec<(String, String)>,
    /// The files the page reaches that a render does not carry.
    pub uncarried: Vec<String>,
}

fn push_side(p: &mut Plan, owner: &str, f: String) {
    if !p.local_files.contains(&f) {
        p.local_files.push(f.clone());
    }
    match p.side_files.iter_mut().find(|(o, _)| o == owner) {
        Some((_, l)) => {
            if !l.contains(&f) {
                l.push(f)
            }
        }
        None => p.side_files.push((owner.to_string(), vec![f])),
    }
}

fn stub_dir() -> PathBuf {
    let base = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into());
    let d = Path::new(&base).join(format!("astryx-render-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&d);
    d
}

fn package_dir_of(file: &str, name: &str) -> String {
    let mut d = np::dirname(file);
    while np::dirname(&d) != d {
        if np::read_json(&np::join2(&d, "package.json")).and_then(|p| p.get("name").and_then(|v| v.as_str()).map(String::from)).as_deref() == Some(name) {
            return d;
        }
        d = np::dirname(&d);
    }
    np::dirname(file)
}

/// Read the page's local graph and decide how every import resolves.
pub fn plan(entry: &str, root: &str, served: Option<&Served>) -> Result<Plan, RenderError> {
    let served_parent = served.map(|s| np::join2(&s.dir, "package.json"));
    let mut p = Plan {
        aliases: vec![],
        local_files: vec![],
        packages: vec![],
        imported_css: vec![],
        package_css: vec![],
        skipped_css: vec![],
        assets: vec![],
        from_set: vec![],
        texts: vec![],
        fn_texts: vec![],
        side_files: vec![],
        overrides: vec![],
        has_charts: false,
        stylex_rules: vec![],
        stylex_consts: vec![],
        screen_queries: vec![],
        prop_names: vec![],
        prop_values: vec![],
        literals: Default::default(),
        alias_imports: vec![],
        uncarried: vec![],
    };
    let paths = super::ts_paths::read_paths_in(root).unwrap_or_default();
    let stubs = stub_dir();
    let empty = stubs.join("empty.mjs");
    let _ = std::fs::write(&empty, "export default {};\n");
    let mut aliased: HashSet<String> = HashSet::new();
    let mut queue = vec![entry.to_string()];
    let mut seen: HashSet<String> = HashSet::new();
    let mut add_alias = |p: &mut Plan, spec: &str, target: PathBuf| {
        if aliased.insert(spec.to_string()) {
            p.aliases.push((spec.to_string(), target));
        }
    };
    // React's automatic JSX runtime is imported by every JSX module.
    let mut runtime_specs: Vec<String> = vec!["react".into(), "react/jsx-runtime".into(), "react/jsx-dev-runtime".into()];
    while let Some(file) = queue.pop() {
        if !seen.insert(file.clone()) {
            continue;
        }
        if !p.local_files.contains(&file) {
            p.local_files.push(file.clone());
        }
        let Ok(source) = std::fs::read_to_string(&file) else { continue };
        if file.ends_with(".json") {
            continue;
        }
        let specs = match imports_of(&source, &file) {
            Ok(s) => s,
            Err(m) => {
                let ts = [".ts", ".tsx", ".mts", ".cts"].iter().any(|e| file.ends_with(e));
                return Err(match crate::js::syntax::babel_error(&source, ts, true) {
                    Some((msg, line, col)) => rerr("ERR_RENDER_COMPILE", format!("The page does not compile ({}, line {line}): {msg} ({line}:{col})", site_file(&file, root))),
                    None => rerr("ERR_RENDER_COMPILE", format!("The page does not compile: {m}")),
                });
            }
        };
        super::texts::collect(&source, &file, &mut p.texts, &mut p.fn_texts);
        p.screen_queries.extend(super::imports::screen_queries(&source, &file));
        p.prop_values.extend(super::prop_values::written_prop_values(&source, &file));
        super::remote_literals::remote_literals(&source, &file, &mut p.literals);
        let other_runtime = regress::Regex::with_flags(r"@jsxImportSource\s+(?!react(?:\s|\*|$))\S|@jsx\s+(?!React\.createElement\b)[A-Za-z_$]", "m").unwrap();
        if other_runtime.find(&source).is_none() {
            for (component, from, prop, line, column, (el_line, el_column)) in crate::commands::doctor::core_props::scan_core_prop_uses(&source).unwrap_or_default() {
                let used = crate::commands::doctor::core_props::PropUse { component, source: from, prop, line, column, file: file.clone(), path: file.clone() };
                p.prop_names.push((used, (el_line, el_column + 1)));
            }
        }
        let charted = super::charts::set_charts_aside(&source, &file);
        if charted.is_some() {
            p.has_charts = true;
        }
        let module_source = charted.clone().unwrap_or_else(|| source.clone());
        match super::stylex::compile::compile_module(&module_source, &file, root) {
            Ok(Some(c)) => {
                p.overrides.push((PathBuf::from(&file), c.source));
                p.stylex_rules.extend(c.rules);
                p.stylex_consts.extend(c.consts);
            }
            Ok(None) => {
                if let Some(text) = charted {
                    p.overrides.push((PathBuf::from(&file), text));
                }
            }
            Err(e) => match e.0.strip_prefix("compile:") {
                Some(reason) => return Err(rerr("ERR_RENDER_COMPILE", format!("The page does not compile: {reason}"))),
                None => return Err(rerr("ERR_RENDER_FAILED", format!("The page threw while rendering: {}", e.0))),
            },
        }
        let dir = np::dirname(&file);
        let mut children: Vec<String> = vec![];
        for spec in specs {
            let written = spec.split('?').next().unwrap_or("").to_string();
            let aliased = super::ts_paths::resolve_path(&paths, &written);
            // `?raw` gives the file's text and `?inline` a stylesheet's text
            // (not added to the page), as Vite does by itself; any other
            // query loads the file as it loads without one.
            if let Some(f) = &aliased {
                if !written.starts_with('.') && !p.alias_imports.iter().any(|(s, t)| *s == written && t == f) {
                    p.alias_imports.push((written.clone(), f.clone()));
                }
            }
            let query = spec.find('?').map(|i| &spec[i + 1..]).unwrap_or("");
            let target = aliased.clone().unwrap_or_else(|| written.clone());
            if !query.is_empty() && (target.starts_with('.') || np::is_absolute(&target)) && (query == "raw" || (query == "inline" && target.to_lowercase().ends_with(".css"))) {
                let f = np::resolve(&[&dir, &target]);
                if !np::exists(&f) {
                    return Err(rerr("ERR_FILE_NOT_FOUND", format!("{} imports {spec}, which does not exist.", np::basename(&file))));
                }
                if !p.local_files.contains(&f) {
                    push_side(&mut p, &file, f.clone());
                }
                let mut lit = String::new();
                crate::json::quote(&mut lit, &std::fs::read_to_string(&f).unwrap_or_default());
                let stub = stubs.join(format!("text-{}.mjs", p.aliases.len()));
                let _ = std::fs::write(&stub, format!("export default {lit};\n"));
                add_alias(&mut p, &spec, stub);
                continue;
            }
            let lower_w = written.to_lowercase();
            let content_import = [".css", ".scss", ".sass", ".less", ".json"].iter().any(|e| lower_w.ends_with(e)) || is_asset_path(&written);
            let raw = match &aliased {
                Some(f) if content_import => f.clone(),
                _ => written.clone(),
            };
            let relative = raw.starts_with('.') || raw.starts_with('/');
            if !content_import {
                if let Some(f) = &aliased {
                    // A module through a project alias: the file it places.
                    add_alias(&mut p, &spec, PathBuf::from(f));
                    if is_local(f, entry, root) {
                        children.push(f.clone());
                    }
                    continue;
                }
            }
            if !relative && aliased.is_none() {
                let pkg = package_of(&raw);
                if !p.packages.contains(&pkg) {
                    p.packages.push(pkg.clone());
                }
            }
            let lower = raw.to_lowercase();
            if lower.ends_with(".json") && relative {
                if let Some(f) = &aliased {
                    add_alias(&mut p, &spec, PathBuf::from(f));
                }
                let f = np::resolve(&[&dir, &raw]);
                if np::exists(&f) && !p.local_files.contains(&f) {
                    push_side(&mut p, &file, f);
                }
                continue;
            }
            if lower.ends_with(".scss") || lower.ends_with(".sass") || lower.ends_with(".less") {
                p.skipped_css.push(raw.clone());
                if relative {
                    let f = np::resolve(&[&dir, &raw]);
                    if !p.uncarried.contains(&f) {
                        p.uncarried.push(f);
                    }
                }
                add_alias(&mut p, &spec, empty.clone());
                continue;
            }
            if lower.ends_with(".css") && raw == written && super::ts_paths::names_alias(&paths, &raw) && resolve(&raw, Path::new(&file), Mode::Cjs).is_err() {
                return Err(rerr("ERR_FILE_NOT_FOUND", format!("{} imports {spec} through a path alias that does not lead to a file.", np::basename(&file))));
            }
            if lower.ends_with(".css") {
                if relative {
                    let f = np::resolve(&[&dir, &raw]);
                    if !np::exists(&f) {
                        return Err(rerr("ERR_FILE_NOT_FOUND", format!("{} imports {spec}, which does not exist.", np::basename(&file))));
                    }
                    if !p.imported_css.iter().any(|(x, _)| *x == f) {
                        p.imported_css.push((f.clone(), std::fs::read_to_string(&f).unwrap_or_default()));
                        if !p.local_files.contains(&f) {
                            push_side(&mut p, &file, f);
                        }
                    }
                } else {
                    p.package_css.push((raw.clone(), file.clone()));
                }
                add_alias(&mut p, &spec, empty.clone());
                continue;
            }
            if is_asset_path(&raw) && relative {
                let f = np::resolve(&[&dir, &raw]);
                let uri = asset_data_uri(&f)?;
                if !p.assets.contains(&f) {
                    p.assets.push(f.clone());
                }
                if !p.local_files.contains(&f) {
                    push_side(&mut p, &file, f.clone());
                }
                let stub = stubs.join(format!("asset-{}.mjs", p.assets.len()));
                let mut lit = String::new();
                crate::json::quote(&mut lit, &uri);
                let _ = std::fs::write(&stub, format!("export default {lit};\n"));
                add_alias(&mut p, &spec, stub);
                continue;
            }
            if relative {
                if let Some(f) = resolve_file(&raw, &file) {
                    if is_local(&f, entry, root) {
                        children.push(f);
                    }
                }
                continue;
            }
            runtime_specs.push(raw.clone());
        }
        // Depth first, in import order: the order the loader runs them.
        for c in children.into_iter().rev() {
            queue.push(c);
        }
    }
    // Bare specifiers: React, React DOM and StyleX from the set when there is
    // one; a served package the page's folder lacks, from the set.
    // The render's own modules import React DOM's server and client (the
    // client draws the layers), so they resolve as the page's imports do:
    // from the set outside a project, else from the page's folder.
    let mut extra = vec!["react-dom/server.browser".to_string(), "react-dom/client".to_string(), "react-dom".to_string()];
    extra.extend(runtime_specs.iter().cloned());
    for spec in extra {
        let pkg = package_of(&spec);
        if let Some(sp) = &served_parent {
            if SINGLE_COPY.contains(&pkg.as_str()) {
                if let Some(f) = resolve_file(&spec, sp) {
                    add_alias(&mut p, &spec, PathBuf::from(&f));
                    continue;
                }
            }
        }
        if resolve_file(&spec, entry).is_some() {
            continue;
        }
        if let (Some(s), Some(sp)) = (served, &served_parent) {
            if super::page::is_served_package(&pkg, &s.integrations) {
                if let Some(f) = resolve_file(&spec, sp) {
                    if !p.from_set.iter().any(|(n, _)| *n == pkg) {
                        p.from_set.push((pkg.clone(), package_dir_of(&f, &pkg)));
                    }
                    add_alias(&mut p, &spec, PathBuf::from(&f));
                }
            }
        }
    }
    Ok(p)
}

const GLUE: &str = r#"const logs = [];
const msg = e => String(e && e.message !== undefined ? e.message : e);
export async function run(entry, reactSpec, serverSpec, openLayers) {
  let mod;
  try { mod = await import(entry); } catch (e) { return {stage: 'import', error: msg(e), name: e && e.name, code: e && e.code, logs}; }
  const Page = mod && mod.default !== undefined ? mod.default : (typeof mod === 'function' ? mod : undefined);
  if (typeof Page !== 'function' && typeof (Page && Page.$$typeof) !== 'symbol') return {noDefault: true, logs};
  let React, server;
  try { const r = await import(reactSpec); React = r.default || r; const s = await import(serverSpec); server = s.default || s; }
  catch (e) { return {stage: 'react', error: msg(e), name: e && e.name, code: e && e.code, logs}; }
  let markup;
  try { markup = server.renderToStaticMarkup(React.createElement(Page)); }
  catch (e) { return {stage: 'render', error: msg(e), name: e && e.name, code: e && e.code, logs}; }
  try { markup = await drawAllLayers(markup, {mod, React, server, client: layerClient, flushSync: layerFlushSync, openLayers}); }
  catch (e) { return {stage: 'render', error: msg(e), name: e && e.name, code: e && e.code, logs}; }
  return {markup, logs};
}
"#;

fn classify(message: &str, name: &str, paths: &[super::ts_paths::PathPattern]) -> RenderError {
    let message = regress::Regex::new(r"^\/[^:\n]*: ").unwrap().find(message).map(|m| message[m.end()..].to_string()).unwrap_or_else(|| message.to_string());
    if message.contains("suspended while responding to synchronous input") || message.contains("A component suspended") {
        return rerr("ERR_RENDER_FAILED", "The page waits for data while rendering (a component suspended), and a static render cannot wait. Load the data first, or render a version of the page that has it.");
    }
    let missing = regress::Regex::new(r#"Cannot find (?:module|package) ['"]([^'"]+)['"]"#)
        .unwrap()
        .find(&message)
        .map(|m| message[m.group(1).unwrap()].to_string());
    if let Some(spec) = missing {
        if super::ts_paths::names_alias(paths, &spec) || regress::Regex::new(r"^[@~#]\/|^#").unwrap().find(&spec).is_some() {
            return rerr(
                "ERR_FILE_NOT_FOUND",
                format!("The page imports {spec} through a path alias that does not lead to a file. Check `compilerOptions.paths` in the project's tsconfig.json, or import it by a relative path."),
            );
        }
        if !spec.starts_with('.') && !spec.starts_with('/') {
            let pkg = package_of(&spec);
            return RenderError {
                code: "ERR_RENDER_MISSING_DEPENDENCY".into(),
                message: format!("The page imports {pkg}, which is not installed"),
                package: Some(pkg),
                packages: vec![],
            };
        }
        return rerr("ERR_FILE_NOT_FOUND", format!("The page imports {spec}, which does not exist"));
    }
    if name == "SyntaxError" || message.contains("Unexpected token") {
        return rerr("ERR_RENDER_COMPILE", format!("The page does not compile: {}", message.split('\n').next().unwrap_or("")));
    }
    let browser = regress::Regex::new(r"\b(window|document|localStorage|sessionStorage|navigator|location|matchMedia|requestAnimationFrame|IntersectionObserver|ResizeObserver|HTMLElement|customElements) is not defined").unwrap();
    if let Some(m) = browser.find(&message) {
        let api = &message[m.group(1).unwrap()];
        return rerr(
            "ERR_RENDER_BROWSER_API",
            format!("The page uses `{api}` while rendering, and a rendered page has no browser yet. Read it inside useEffect, or guard it with typeof {api} !== 'undefined'."),
        );
    }
    rerr("ERR_RENDER_FAILED", format!("The page threw while rendering: {}", message.split('\n').next().unwrap_or("")))
}

/// Run the page and answer what the JS worker posts.
/// What the page's script build needs: the esbuild package to build with,
/// the folder whose modules the page carries, and the working folder.
pub struct ScriptBuild<'a> {
    pub esbuild_dir: &'a str,
    pub scope: &'a str,
    pub cwd: &'a str,
}

pub fn run_worker(entry: &str, root: &str, served: Option<&Served>, timeout_ms: u64, build: Option<&ScriptBuild>) -> Result<WorkerOut, RenderError> {
    run_worker_with(entry, root, served, timeout_ms, build, false)
}

/// `run_worker`, drawing the overlays the page's parts show or open after
/// its markup when `open_layers` (render-page's `openLayers`).
pub fn run_worker_with(entry: &str, root: &str, served: Option<&Served>, timeout_ms: u64, build: Option<&ScriptBuild>, open_layers: bool) -> Result<WorkerOut, RenderError> {
    let served = served.filter(|_| crate::discovery::paths::find_node_modules_package(&np::dirname(entry), "@astryxdesign/core").is_none());
    {
        // Every package the page's modules import that is not installed, in
        // one refusal, before the page loads.
        let paths = super::ts_paths::read_paths_in(root).unwrap_or_default();
        let scope = build.map_or(root, |b| b.scope);
        let single_copy: Vec<String> = match served {
            None => vec![],
            Some(s) => {
                let sp = np::join2(&s.dir, "package.json");
                SINGLE_COPY.iter().filter(|n| resolve_file(&format!("{n}/package.json"), &sp).is_some()).map(|n| n.to_string()).collect()
            }
        };
        let local = |f: &str| {
            let prefix = if scope.ends_with('/') { scope.to_string() } else { format!("{scope}/") };
            !f.contains("/node_modules/") && (f == entry || f.starts_with(&prefix))
        };
        let missing = super::imports::missing_packages(entry, &local, &paths, served, &single_copy);
        if !missing.is_empty() {
            let names = if missing.len() == 1 {
                missing[0].clone()
            } else {
                format!("{} and {}", missing[..missing.len() - 1].join(", "), missing[missing.len() - 1])
            };
            return Err(RenderError {
                code: "ERR_RENDER_MISSING_DEPENDENCY".into(),
                message: format!("The page imports {names}, which {} not installed", if missing.len() == 1 { "is" } else { "are" }),
                package: Some(missing[0].clone()),
                packages: missing,
            });
        }
    }
    let plan = plan(entry, root, served)?;
    let paths = super::ts_paths::read_paths_in(root).unwrap_or_default();
    let stubs = stub_dir();
    let glue = stubs.join(if plan.has_charts { "glue.ts" } else { "glue.mjs" });
    // Source overrides apply to the graph a call loads, not to a later
    // dynamic import: a page with compiled StyleX is imported statically.
    let q = |p: &str| {
        let mut o = String::new();
        crate::json::quote(&mut o, p);
        o
    };
    let spec_of = |name: &str| plan.aliases.iter().find(|(s, _)| s == name).map(|(_, f)| f.to_string_lossy().to_string()).or_else(|| resolve_file(name, entry)).unwrap_or_else(|| name.to_string());
    let pre = stubs.join("layer-pre.mjs");
    std::fs::write(&pre, super::layers::LAYER_PRE).map_err(|e| rerr("ERR_RENDER_FAILED", format!("The page could not be rendered: {e}")))?;
    // React DOM's client loads first, in a document of its own (layer-pre,
    // run before the page); the overlays are drawn with it after the render.
    let preamble = format!(
        "import * as layerClient from {};\nimport {{flushSync as layerFlushSync}} from {};\n",
        q(&spec_of("react-dom/client")),
        q(&spec_of("react-dom")),
    );
    let layer_code = format!("{}\n{}\n", if plan.has_charts { "" } else { super::charts::CHART_DRAW }, super::layers::LAYER_DRAW);
    let glue_text = if plan.overrides.is_empty() {
        format!("{preamble}{layer_code}{GLUE}")
    } else {
        let react = plan.aliases.iter().find(|(s, _)| s == "react").map(|(_, f)| f.to_string_lossy().to_string()).or_else(|| resolve_file("react", entry)).unwrap_or_else(|| "react".into());
        let server = plan.aliases.iter().find(|(s, _)| s == "react-dom/server.browser").map(|(_, f)| f.to_string_lossy().to_string()).or_else(|| resolve_file("react-dom/server.browser", entry)).unwrap_or_else(|| "react-dom/server.browser".into());
        if plan.has_charts {
            let setup = stubs.join("chart-setup.mjs");
            std::fs::write(&setup, super::charts::CHART_SETUP).map_err(|e| rerr("ERR_RENDER_FAILED", format!("The page could not be rendered: {e}")))?;
            let spec = |name: &str| plan.aliases.iter().find(|(s, _)| s == name).map(|(_, f)| f.to_string_lossy().to_string()).or_else(|| resolve_file(name, entry)).unwrap_or_else(|| name.to_string());
            format!(
                "{preamble}{layer_code}import {};\nimport * as mod from {};\nimport * as r from {};\nimport * as s from {};\nimport {{flushSync as chartFlushSync}} from {};\nconst logs = [];\nconst msg = e => String(e && e.message !== undefined ? e.message : e);\n{}\nexport async function run(_entry, _react, _server, openLayers) {{\n  const Page = mod && mod.default !== undefined ? mod.default : undefined;\n  if (typeof Page !== 'function' && typeof (Page && Page.$$typeof) !== 'symbol') return {{noDefault: true, logs}};\n  const React = r.default || r; const server = s.default || s;\n  const st = globalThis.__astryxChartState; st.React = React; st.InChart = React.createContext(false);\n  let markup, chartsFailed = 0, chartsAlone = false;\n  try {{\n    markup = server.renderToStaticMarkup(React.createElement(Page));\n    if (st.charts.length > 0) {{\n      const c = globalThis.console; const keys = ['log', 'info', 'warn', 'error', 'debug', 'trace', 'dir', 'table']; const saved = keys.map(k => c[k]);\n      for (const k of keys) c[k] = () => {{}};\n      try {{ ({{markup, failed: chartsFailed, alone: chartsAlone}} = await drawCharts(markup, Page, {{client: {}, flushSync: chartFlushSync}})); }}\n      finally {{ keys.forEach((k, i) => {{ c[k] = saved[i]; }}); }}\n    }}\n    markup = await drawAllLayers(markup, {{mod, React, server, client: layerClient, flushSync: layerFlushSync, openLayers}});\n  }} catch (e) {{ return {{stage: 'render', error: msg(e), name: e && e.name, code: e && e.code, logs}}; }}\n  return {{markup, logs, chartsFailed, chartsAlone}};\n}}\n",
                q(&setup.to_string_lossy()),
                q(entry),
                q(&react),
                q(&server),
                q(&spec("react-dom")),
                super::charts::CHART_DRAW,
                q(&spec("react-dom/client")),
            )
        } else {
        format!(
            "{preamble}{layer_code}import * as mod from {};\nimport * as r from {};\nimport * as s from {};\nconst logs = [];\nconst msg = e => String(e && e.message !== undefined ? e.message : e);\nexport async function run(_entry, _react, _server, openLayers) {{\n  const Page = mod && mod.default !== undefined ? mod.default : undefined;\n  if (typeof Page !== 'function' && typeof (Page && Page.$$typeof) !== 'symbol') return {{noDefault: true, logs}};\n  const React = r.default || r; const server = s.default || s;\n  try {{ let markup = server.renderToStaticMarkup(React.createElement(Page)); markup = await drawAllLayers(markup, {{mod, React, server, client: layerClient, flushSync: layerFlushSync, openLayers}}); return {{markup, logs}}; }}\n  catch (e) {{ return {{stage: 'render', error: msg(e), name: e && e.name, code: e && e.code, logs}}; }}\n}}\n",
            q(entry),
            q(&react),
            q(&server)
        )
        }
    };
    std::fs::write(&glue, glue_text).map_err(|e| rerr("ERR_RENDER_FAILED", format!("The page could not be rendered: {e}")))?;
    let opts = crate::js::CallOptions {
        timeout_ms: Some(timeout_ms),
        capture_output: true,
        jiti: crate::js::JitiOptions { force: true, aliases: plan.aliases.clone(), jsx_automatic: true, source_overrides: plan.overrides.clone(), ..Default::default() },
        ..Default::default()
    };
    let target_of = |spec: &str| -> String {
        plan.aliases
            .iter()
            .find(|(s, _)| s == spec)
            .map(|(_, f)| f.to_string_lossy().to_string())
            .or_else(|| resolve_file(spec, entry))
            .unwrap_or_else(|| spec.to_string())
    };
    let args = [
        crate::json::Value::String(entry.to_string()),
        crate::json::Value::String(target_of("react")),
        crate::json::Value::String(target_of("react-dom/server.browser")),
        crate::json::Value::Bool(open_layers),
    ];
    // Each render runs as the JS CLI's render worker does: on a thread of
    // its own, in an engine of its own, so no module state (React's id
    // counter, a module's caches) carries from one render to the next.
    let client_spec = spec_of("react-dom/client");
    let (r, loads, console) = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn_scoped(scope, || {
                super::dom::install_hooks();
                crate::js::capture_console(true);
                crate::js::record_loads(true);
                let _ = crate::js::call_export(&pre, &["run"], &[crate::json::Value::String(client_spec)], &opts);
                let r = crate::js::call_export(&glue, &["run"], &args, &opts);
                let loads = crate::js::record_loads(false);
                let console = crate::js::capture_console(false);
                (r, loads, console)
            })
            .expect("render thread")
            .join()
            .expect("render thread")
    });
    let _ = std::fs::remove_dir_all(&stubs);
    let v = match r {
        Ok(r) => r.value,
        Err(crate::js::CallError::Timeout { .. }) => {
            return Err(rerr(
                "ERR_RENDER_TIMEOUT",
                format!("The page did not finish rendering within {} seconds, so it was stopped. Look for a loop that never ends or a promise the page waits on.", timeout_ms / 1000),
            ))
        }
        Err(crate::js::CallError::Thrown { error, .. }) => return Err(classify(&error.message, &error.name, &paths)),
        Err(crate::js::CallError::Load(e)) => return Err(classify(&e.message, &e.name, &paths)),
        Err(e) => return Err(rerr("ERR_RENDER_FAILED", format!("The page could not be rendered: {e:?}"))),
    };
    let logs: Vec<(String, String)> = console
        .into_iter()
        .filter(|(l, t)| l != "trace" && !t.starts_with("[BABEL]"))
        .collect();
    // Local files in load order, each followed by the files it imports
    // for their content (stylesheets, JSON, images).
    let mut files: Vec<String> = vec![];
    for f in loads {
        let f = f.to_string_lossy().to_string();
        if !is_local(&f, entry, root) || f == glue.to_string_lossy() || f.starts_with(&*stubs.to_string_lossy()) {
            continue;
        }
        if !files.contains(&f) {
            files.push(f.clone());
        }
        for (owner, side) in &plan.side_files {
            if *owner == f {
                for x in side {
                    if !files.contains(x) {
                        files.push(x.clone());
                    }
                }
            }
        }
    }
    if files.is_empty() {
        files = plan.local_files.clone();
    }
    // Some local modules never load on the server (a lazy import), so the
    // imports of every local module are followed, and the file carries each
    // module the page reaches; the modules outside the folder it carries from
    // are followed too, so each file they import is named.
    let mut uncarried = plan.uncarried.clone();
    let mut followed: Vec<String> = vec![];
    loop {
        let next = files.iter().find(|f| !followed.contains(f)).or_else(|| uncarried.iter().find(|f| !followed.contains(f))).cloned();
        let Some(file) = next else { break };
        followed.push(file.clone());
        if regress::Regex::new(r"\.[cm]?[jt]sx?$").unwrap().find(&file).is_none() {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&file) else { continue };
        for spec in super::reverse::scan_module(&source, &file).0 {
            let raw = spec.split('?').next().unwrap_or("").to_string();
            let target = if raw.starts_with('.') {
                super::ts_paths::existing_file_with(&np::resolve(&[&np::dirname(&file), &raw]), &super::ts_paths::LOAD_EXTENSIONS)
            } else {
                super::ts_paths::resolve_path(&paths, &raw)
            };
            let Some(target) = target else { continue };
            let module_or_json = regress::Regex::with_flags(r"\.([cm]?[jt]sx?|json)$", "i").unwrap().find(&target).is_some();
            if module_or_json && is_local(&target, entry, root) {
                if !files.contains(&target) {
                    files.push(target);
                }
            } else if !target.contains("/node_modules/") && !is_local(&target, entry, root) && !uncarried.contains(&target) {
                uncarried.push(target);
            }
        }
    }
    if v.get("noDefault").and_then(|x| x.as_bool()) == Some(true) {
        return Err(rerr(
            "ERR_RENDER_NO_DEFAULT_EXPORT",
            "The page has no default export to render. Export the page component: export default function Page() { … }",
        ));
    }
    if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
        return Err(classify(err, v.get("name").and_then(|n| n.as_str()).unwrap_or(""), &paths));
    }
    let mut from_set = plan.from_set.clone();
    // The render always runs on React; StyleX only when the page uses it.
    if let Some(s) = served {
        let sp = np::join2(&s.dir, "package.json");
        for name in SINGLE_COPY {
            if name == "@stylexjs/stylex" && !plan.packages.iter().any(|p| p == name) {
                continue;
            }
            if let Some(f) = resolve_file(&format!("{name}/package.json"), &sp) {
                if !from_set.iter().any(|(n, _)| n == name) {
                    from_set.push((name.to_string(), np::dirname(&f)));
                }
            }
        }
    }
    let script = match build {
        None => None,
        Some(b) => Some(build_script(entry, root, served, b, &from_set, &paths)?),
    };
    Ok(WorkerOut {
        script_modules: script.as_ref().map_or(0, |s| s.modules),
        astryx: script.as_ref().map(|s| s.astryx),
        script_is_module: script.as_ref().map_or(false, |s| s.module),
        script: script.map(|s| s.code),
        markup: v.get("markup").and_then(|m| m.as_str()).unwrap_or("").to_string(),
        css: super::stylex::process_rules(&plan.stylex_rules, &plan.stylex_consts),
        imported_css: plan.imported_css,
        packages: plan.packages,
        package_css: plan.package_css,
        skipped_css: plan.skipped_css,
        from_set,
        charts_failed: v.get("chartsFailed").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
        charts_alone: v.get("chartsAlone").and_then(|x| x.as_str()).map(String::from),
        assets: plan.assets,
        files,
        uncarried,
        screen_queries: plan.screen_queries,
        prop_names: plan.prop_names,
        prop_values: plan.prop_values,
        literals: plan.literals,
        alias_imports: plan.alias_imports,
        texts: plan.texts,
        fn_texts: plan.fn_texts,
        logs,
    })
}

/// The page's script (page-worker.mjs, "building the page's script").
fn build_script(
    entry: &str,
    root: &str,
    served: Option<&Served>,
    b: &ScriptBuild,
    from_set: &[(String, String)],
    paths: &[super::ts_paths::PathPattern],
) -> Result<super::script::Bundle, RenderError> {
    use super::browser::{browser_package_dir, browser_source, PageScope};
    use super::script::{bundle_for_browser, BundleError, BundleOptions, BUILTIN_MODULES};
    use std::sync::Arc;
    let page = Arc::new(PageScope { entry: entry.to_string(), scope: b.scope.to_string(), root: root.to_string(), paths: paths.to_vec() });
    // The packages every module takes from the one copy the set holds.
    let single_copy: Vec<String> = match served {
        None => vec![],
        Some(s) => {
            let sp = np::join2(&s.dir, "package.json");
            SINGLE_COPY.iter().filter(|n| resolve_file(&format!("{n}/package.json"), &sp).is_some()).map(|n| n.to_string()).collect()
        }
    };
    let _ = from_set;
    let served_owned = served.cloned();
    let opts = BundleOptions {
        esbuild_dir: b.esbuild_dir.to_string(),
        working_dir: b.cwd.to_string(),
        entry: entry.to_string(),
        source: {
            let page = Arc::clone(&page);
            Arc::new(move |f: &str| browser_source(f, &page))
        },
        is_page_file: {
            let page = Arc::clone(&page);
            Arc::new(move |f: &str| page.is_page_file(f))
        },
        resolve_file: Arc::new(|name: &str, dir: &str| PageScope::resolve_file(name, dir)),
        package_dir: {
            let single = single_copy.clone();
            Arc::new(move |name: &str, dir: &str| browser_package_dir(name, dir, served_owned.as_ref(), &single))
        },
        builtin: Arc::new(|name: &str| name.starts_with("node:") || BUILTIN_MODULES.contains(&package_of(name).as_str())),
        describe: {
            let page = Arc::clone(&page);
            Arc::new(move |f: &str| page.describe(f))
        },
        one_copy: single_copy,
        stylex_files: vec![],
        package_source: Arc::new(|_: &str| None),
    };
    bundle_for_browser(opts).map_err(|e| match e {
        BundleError::Compile(err) => err,
        BundleError::MissingExport { source, line, names, module } => missing_export_error(root, &source, line, &names, module.as_deref()),
        BundleError::Message { message, module } => {
            let _ = module;
            rerr("ERR_RENDER_SCRIPT", message)
        }
    })
}

/// `failMissingExport(absent)`: refuse a page that imports a name its
/// module does not export, as a build refuses it.
fn missing_export_error(root: &str, source: &str, line: i32, names: &[String], module: Option<&str>) -> RenderError {
    let file = site_file(source, root);
    let module = module.map(String::from).or_else(|| imported_from(source, line)).unwrap_or_else(|| "its module".into());
    rerr("ERR_RENDER_COMPILE", format!("The page does not compile ({file}, line {line}): {module} has no export {}", names.join(", ")))
}

/// `importedFrom(file, line)`: the module an import declaration names, read
/// from the line of one of its names onward.
fn imported_from(file: &str, line: i32) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let from = regress::Regex::new(r#"\bfrom\s*(['"])([^'"]+)\1"#).unwrap();
    let start = (line - 1).max(0) as usize;
    for l in text.split('\n').skip(start).take(41) {
        if let Some(m) = from.find(l) {
            return Some(l[m.group(2).unwrap()].to_string());
        }
    }
    None
}

/// `siteFile(named)`: a file as a compile error names it: a path from the
/// project, or its name when it lies outside the project.
pub fn site_file(named: &str, root: &str) -> String {
    let from_root = np::relative(root, named);
    if from_root.starts_with("..") || np::is_absolute(&from_root) {
        np::basename(named)
    } else {
        from_root
    }
}


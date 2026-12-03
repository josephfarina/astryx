//! Port of `foundation/render/client-bundle.mjs`: the page's script in a
//! rendered file. The page's modules and the modules they use are bundled
//! by esbuild (the CLI's dependency, through `esbuild.rs`) into one script
//! that draws the page in the browser over its server markup.

use super::esbuild::{self, BuildCtx, LoadArgs, LoadResult, Plugin, PluginMessage, ResolveArgs, ResolveOptions, ResolveResult};
use super::script_text::{IN_A_VIEWER, VIEWER_CLIPBOARD, VIEWER_MOVES, VIEWER_STORAGE};
use crate::discovery::nodepath as np;
use std::sync::{Arc, Mutex};

/// The id of the element that holds the page's markup in a rendered file.
pub const ROOT_ID: &str = "astryx-render-root";

/// The module the page's script reads a carried file from.
pub const CARRIED_MODULE: &str = "astryx:carried";

const VIEWER: &str = "astryx-viewer";
const PAGE: &str = "astryx-page";
const MOUNT: &str = "astryx-mount";

/// Node's own modules (`builtinModules` of the pinned Node, without the
/// `_`-prefixed internals).
pub const BUILTIN_MODULES: &[&str] = &[
    "assert", "assert/strict", "async_hooks", "buffer", "child_process", "cluster", "console", "constants", "crypto",
    "dgram", "diagnostics_channel", "dns", "dns/promises", "domain", "events", "fs", "fs/promises", "http", "http2",
    "https", "inspector", "inspector/promises", "module", "net", "os", "path", "path/posix", "path/win32",
    "perf_hooks", "process", "punycode", "querystring", "readline", "readline/promises", "repl", "stream",
    "stream/consumers", "stream/promises", "stream/web", "string_decoder", "sys", "timers", "timers/promises", "tls",
    "trace_events", "tty", "url", "util", "util/types", "v8", "vm", "wasi", "worker_threads", "zlib", "node:sea",
    "node:sqlite", "node:test", "node:test/reporters",
];

/// `escapeRegExp(text)`.
fn escape_regexp(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if ".*+?^${}()|[]\\/".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `NODE_MODULE`: an import of a module that is part of Node, as the RegExp
/// source esbuild reads.
fn node_module_filter() -> String {
    let names: Vec<String> = BUILTIN_MODULES.iter().map(|n| escape_regexp(n)).collect();
    format!("^(node:.*|({})(\\/.*)?)$", names.join("|"))
}

/// `packageFilter(names)`.
fn package_filter(names: &[String]) -> String {
    let names: Vec<String> = names.iter().map(|n| escape_regexp(n)).collect();
    format!("^({})(\\/.*)?$", names.join("|"))
}

/// Reads a carried file from the page's embedded source, once, by its
/// SHA-256, as a data: URI with the prefix it needs.
fn carried_source() -> String {
    format!(
        "let files;\nexport function carried(sha256, prefix) {{\n  if (files === undefined) {{\n    files = new Map();\n    // The CLI writes its source block last, as readSourceBlock reads it.\n    const blocks = document.querySelectorAll('script[type=\"{}\"]');\n    const block = blocks[blocks.length - 1];\n    for (const file of block ? JSON.parse(block.textContent).files : []) files.set(file.sha256, file.base64);\n  }}\n  return prefix + ',' + (files.get(sha256) ?? '');\n}}\n",
        super::page::SOURCE_TYPE
    )
}

/// Files a package may import for their address.
const ASSET_LOADERS: [&str; 15] =
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".svg", ".ico", ".woff", ".woff2", ".ttf", ".otf", ".mp3", ".mp4", ".webm"];

/// `loaderFor(file)`.
fn loader_for(file: &str) -> &'static str {
    let re_tsx = regress::Regex::new(r"\.[cm]?tsx$").unwrap();
    let re_ts = regress::Regex::new(r"\.[cm]?ts$").unwrap();
    if re_tsx.find(file).is_some() {
        "tsx"
    } else if re_ts.find(file).is_some() {
        "ts"
    } else {
        "jsx"
    }
}

/// `scriptSafe(code)`: text that runs the same as `code` and cannot end its
/// `<script>` element or be read as the render's embedded source.
pub fn script_safe(code: &str) -> String {
    let lt = regress::Regex::with_flags("<(?=\\/script)", "gi").unwrap();
    let mut out = String::with_capacity(code.len());
    let mut last = 0;
    for m in lt.find_iter(code) {
        out.push_str(&code[last..m.start()]);
        out.push_str("\\x3C");
        last = m.end();
    }
    out.push_str(&code[last..]);
    out.replace("<!--", "\\x3C!--").replace("x-astryx-source", "x-astryx\\x2dsource")
}

/// A compiled module for esbuild: its text and loader.
pub struct Compiled {
    pub contents: String,
    pub loader: &'static str,
}

/// What the page's script needs from the render (`bundleForBrowser`'s
/// options). `E` is the error a page file that does not compile gives.
pub struct BundleOptions<E: Send + 'static> {
    pub esbuild_dir: String,
    pub working_dir: String,
    pub entry: String,
    pub source: Arc<dyn Fn(&str) -> Result<Option<Compiled>, E> + Send + Sync>,
    pub is_page_file: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    pub resolve_file: Arc<dyn Fn(&str, &str) -> Option<String> + Send + Sync>,
    pub package_dir: Arc<dyn Fn(&str, &str) -> Option<String> + Send + Sync>,
    pub builtin: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    pub describe: Arc<dyn Fn(&str) -> String + Send + Sync>,
    pub one_copy: Vec<String>,
    pub stylex_files: Vec<String>,
    pub package_source: Arc<dyn Fn(&str) -> Option<Compiled> + Send + Sync>,
}

/// The built script.
#[derive(Debug, Clone)]
pub struct Bundle {
    pub code: String,
    pub modules: usize,
    /// The build's module graph holds a module an Astryx package owns.
    pub astryx: bool,
    /// The script runs the same as a module script.
    pub module: bool,
    /// The files on disk the script holds code of.
    pub files: Vec<String>,
}

/// `BundleError`: why the page's script cannot run in one file.
pub enum BundleError<E> {
    /// A page file that does not compile, which the render reports as a
    /// static import's.
    Compile(E),
    /// A named import or a package subpath its module does not export.
    MissingExport { source: String, line: i32, names: Vec<String>, module: Option<String> },
    Message { message: String, module: Option<(String, i32)> },
}

fn message<E>(text: impl Into<String>) -> BundleError<E> {
    BundleError::Message { message: text.into(), module: None }
}

/// `locatedFile(file)`.
fn located_file(file: &str, cwd: &str) -> Option<String> {
    if file.starts_with(&format!("{MOUNT}:")) {
        return None;
    }
    if let Some(rest) = file.strip_prefix(&format!("{PAGE}:")) {
        return Some(rest.to_string());
    }
    Some(np::resolve(&[cwd, file]))
}

/// `inputFile(key)`: the file a metafile input names.
fn input_file(key: &str, cwd: &str) -> Option<String> {
    let b = key.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
        return Some(np::resolve(&[cwd, key]));
    }
    if let Some(colon) = key.find(':') {
        let prefix = &key[..colon];
        if !prefix.is_empty() && !prefix.contains('\\') && !prefix.contains('/') && colon + 1 < key.len() {
            return if prefix == PAGE { Some(key[colon + 1..].to_string()) } else { None };
        }
    }
    Some(np::resolve(&[cwd, key]))
}

/// `graphHoldsAstryx(inputs, entry)`.
pub fn graph_holds_astryx(inputs: &[String], entry: &str, cwd: &str) -> bool {
    let page = np::resolve(&[cwd, entry]);
    inputs.iter().any(|key| match input_file(key, cwd) {
        None => false,
        Some(file) => np::resolve(&[cwd, &file]) != page && crate::discovery::doc_read::package_of(&file).starts_with("@astryxdesign/"),
    })
}

/// The flags `pushLogFlags` gives a call with a log level: color when the
/// process's stderr is a terminal, as esbuild's API decides.
fn log_flags(level: &str) -> Vec<String> {
    let mut flags = vec![];
    if std::io::IsTerminal::is_terminal(&std::io::stderr()) {
        flags.push("--color=true".to_string());
    }
    flags.extend(esbuild::log_flags(level));
    flags
}

/// The mount module: the page drawn over its first paint, which it keeps
/// when the page's script throws.
fn mount_source(entry: &str) -> String {
    let q = |s: &str| crate::json::stringify(&crate::json::Value::String(s.to_string()), 0);
    format!(
        "import 'astryx:viewer';import {{Component, createElement}} from 'react';import {{createRoot}} from 'react-dom/client';import Page from {};{IN_A_VIEWER}const root = document.getElementById({});const painted = root.innerHTML;class FirstPaint extends Component {{constructor(props) {{super(props);this.state = {{failed: false}};}}static getDerivedStateFromError() {{return {{failed: true}};}}render() {{return this.state.failed ? createElement('div', {{style: {{display: 'contents'}}, dangerouslySetInnerHTML: {{__html: painted}}}}) : this.props.children;}}}}createRoot(root).render(createElement(FirstPaint, null, createElement(Page)));",
        q(entry),
        q(ROOT_ID)
    )
}

fn page_messages(errors: &[esbuild::Message]) -> Vec<PluginMessage> {
    errors
        .iter()
        .map(|e| PluginMessage { text: e.text.clone(), location: e.location.clone(), notes: e.notes.clone(), detail: None })
        .collect()
}

/// `bundleForBrowser(options)`.
pub fn bundle_for_browser<E: Send + 'static>(o: BundleOptions<E>) -> Result<Bundle, BundleError<E>> {
    let binary = esbuild::binary_path(&o.esbuild_dir).ok_or_else(|| message::<E>("The page's script cannot be built for the browser: esbuild's executable is not installed"))?;
    let mut service = esbuild::Service::start(&binary, &o.working_dir)
        .map_err(|e| message::<E>(format!("The page's script cannot be built for the browser: {}", e.split('\n').next().unwrap_or(""))))?;
    let entry = o.entry.clone();
    let mount = mount_source(&entry);
    // Compile errors of page files, kept here: esbuild carries only their place.
    let compile_errors: Arc<Mutex<Vec<E>>> = Arc::new(Mutex::new(vec![]));

    let resolve_import = {
        let resolve_file = Arc::clone(&o.resolve_file);
        let is_page_file = Arc::clone(&o.is_page_file);
        let package_dir = Arc::clone(&o.package_dir);
        let builtin = Arc::clone(&o.builtin);
        let describe = Arc::clone(&o.describe);
        let entry = entry.clone();
        Arc::new(move |a: &ResolveArgs, ctx: &BuildCtx| -> Option<ResolveResult> {
            if a.plugin_data {
                return None;
            }
            let name = a.path.split('?').next().unwrap_or("").to_string();
            if name.starts_with('.') || np::is_absolute(&name) {
                let file = resolve_file(&name, &a.resolve_dir)?;
                let page = is_page_file(&file);
                return Some(ResolveResult {
                    path: Some(file),
                    namespace: if page { Some(PAGE.into()) } else { None },
                    ..Default::default()
                });
            }
            let resolve_dir = package_dir(&name, &a.resolve_dir).unwrap_or_else(|| a.resolve_dir.clone());
            let found = match ctx.resolve(
                &name,
                &ResolveOptions {
                    kind: a.kind.clone(),
                    resolve_dir: Some(resolve_dir),
                    importer: Some(a.importer.clone()),
                    namespace: None,
                    plugin_data: true,
                },
            ) {
                Ok(f) => f,
                Err(e) => return Some(ResolveResult { errors: Some(vec![PluginMessage { text: e, ..Default::default() }]), ..Default::default() }),
            };
            if found.errors.is_empty() {
                if found.namespace.is_empty() {
                    return None;
                }
                let namespace = if found.namespace == "file" && is_page_file(&found.path) { PAGE.to_string() } else { found.namespace.clone() };
                return Some(ResolveResult {
                    path: Some(found.path),
                    namespace: Some(namespace),
                    suffix: Some(found.suffix),
                    external: Some(found.external),
                    side_effects: Some(found.side_effects),
                    errors: Some(vec![]),
                    warnings: Some(page_messages(&found.warnings)),
                });
            }
            if builtin(&name) {
                let who = if !a.importer.is_empty() && a.namespace != MOUNT { a.importer.clone() } else { entry.clone() };
                return Some(ResolveResult {
                    errors: Some(vec![PluginMessage {
                        text: format!("{} loads {name}, which is part of Node and not of a browser.", describe(&who)),
                        ..Default::default()
                    }]),
                    ..Default::default()
                });
            }
            Some(ResolveResult { errors: Some(page_messages(&found.errors)), ..Default::default() })
        })
    };

    let mut on_resolve: Vec<(String, String, esbuild::OnResolve)> = vec![];
    let mut on_load: Vec<(String, String, esbuild::OnLoad)> = vec![];
    on_resolve.push((
        "^astryx:carried$".into(),
        String::new(),
        Box::new(|_, _| Some(ResolveResult { path: Some("carried".into()), namespace: Some("astryx-carried".into()), ..Default::default() })),
    ));
    let carried = carried_source();
    on_load.push((
        ".*".into(),
        "astryx-carried".into(),
        Box::new(move |_, _| Some(LoadResult { contents: Some(carried.clone().into_bytes()), loader: Some("js".into()), ..Default::default() })),
    ));
    on_resolve.push((
        "^astryx:mount$".into(),
        String::new(),
        Box::new(|_, _| Some(ResolveResult { path: Some("mount".into()), namespace: Some(MOUNT.into()), ..Default::default() })),
    ));
    on_resolve.push((
        "^astryx:viewer$".into(),
        MOUNT.into(),
        Box::new(|_, _| Some(ResolveResult { path: Some("viewer".into()), namespace: Some(VIEWER.into()), ..Default::default() })),
    ));
    let viewer = format!("{VIEWER_STORAGE}\n{VIEWER_CLIPBOARD}\n{VIEWER_MOVES}");
    on_load.push((
        ".*".into(),
        VIEWER.into(),
        Box::new(move |_, _| Some(LoadResult { contents: Some(viewer.clone().into_bytes()), loader: Some("js".into()), ..Default::default() })),
    ));
    let entry_dir = np::dirname(&entry);
    on_load.push((
        ".*".into(),
        MOUNT.into(),
        Box::new(move |_, _| {
            Some(LoadResult { contents: Some(mount.clone().into_bytes()), loader: Some("js".into()), resolve_dir: Some(entry_dir.clone()), ..Default::default() })
        }),
    ));
    for namespace in [MOUNT, PAGE] {
        let r = Arc::clone(&resolve_import);
        on_resolve.push((".*".into(), namespace.into(), Box::new(move |a, c| r(a, c))));
    }
    if !o.one_copy.is_empty() {
        let r = Arc::clone(&resolve_import);
        on_resolve.push((package_filter(&o.one_copy), String::new(), Box::new(move |a, c| r(a, c))));
    }
    {
        let r = Arc::clone(&resolve_import);
        on_resolve.push((node_module_filter(), String::new(), Box::new(move |a, c| r(a, c))));
    }
    {
        let source = Arc::clone(&o.source);
        let describe = Arc::clone(&o.describe);
        let compile_errors = Arc::clone(&compile_errors);
        on_load.push((
            ".*".into(),
            PAGE.into(),
            Box::new(move |a: &LoadArgs, _| {
                let resolve_dir = np::dirname(&a.path);
                let lower = a.path.to_lowercase();
                if [".css", ".scss", ".sass", ".less"].iter().any(|e| lower.ends_with(e)) {
                    return Some(LoadResult { contents: Some(vec![]), loader: Some("js".into()), ..Default::default() });
                }
                let read = || std::fs::read(&a.path).ok();
                if lower.ends_with(".json") {
                    return Some(LoadResult { contents: read(), loader: Some("json".into()), resolve_dir: Some(resolve_dir), ..Default::default() });
                }
                if ASSET_LOADERS.contains(&np::extname(&a.path).to_lowercase().as_str()) {
                    return Some(LoadResult { contents: read(), loader: Some("dataurl".into()), resolve_dir: Some(resolve_dir), ..Default::default() });
                }
                match source(&a.path) {
                    Ok(Some(c)) => Some(LoadResult {
                        contents: Some(c.contents.into_bytes()),
                        loader: Some(c.loader.into()),
                        resolve_dir: Some(resolve_dir),
                        ..Default::default()
                    }),
                    Ok(None) => Some(LoadResult { contents: read(), loader: Some(loader_for(&a.path).into()), resolve_dir: Some(resolve_dir), ..Default::default() }),
                    Err(e) => {
                        let mut errors = compile_errors.lock().unwrap();
                        errors.push(e);
                        Some(LoadResult {
                            errors: Some(vec![PluginMessage { text: describe(&a.path), detail: Some((errors.len() - 1).to_string()), ..Default::default() }]),
                            ..Default::default()
                        })
                    }
                }
            }),
        ));
    }
    if !o.stylex_files.is_empty() {
        let names: Vec<String> = o.stylex_files.iter().map(|f| escape_regexp(f)).collect();
        let package_source = Arc::clone(&o.package_source);
        on_load.push((
            format!("^(?:{})$", names.join("|")),
            "file".into(),
            Box::new(move |a: &LoadArgs, _| {
                package_source(&a.path).map(|c| LoadResult {
                    contents: Some(c.contents.into_bytes()),
                    loader: Some(c.loader.into()),
                    resolve_dir: Some(np::dirname(&a.path)),
                    ..Default::default()
                })
            }),
        ));
    }
    on_load.push((
        esbuild::go_regexp("\\.(css|scss|sass|less)$", "i"),
        String::new(),
        Box::new(|_, _| Some(LoadResult { contents: Some(vec![]), loader: Some("js".into()), ..Default::default() })),
    ));
    let plugin = Plugin { name: "astryx-page".into(), on_resolve, on_load };

    let mut flags = log_flags("silent");
    for f in [
        "--legal-comments=eof",
        "--target=es2022",
        "--format=iife",
        "--platform=browser",
        "--minify",
        "--charset=ascii",
        "--jsx=automatic",
        "--define:process.env.NODE_ENV=\"production\"",
        "--bundle",
        "--metafile",
    ] {
        flags.push(f.to_string());
    }
    for ext in ASSET_LOADERS {
        flags.push(format!("--loader:{ext}=dataurl"));
    }
    let cwd = o.working_dir.clone();
    let result = service
        .build(flags, vec![(String::new(), "astryx:mount".into())], &cwd, vec![plugin])
        .map_err(|e| message::<E>(format!("The page's script cannot be built for the browser: {}", e.split('\n').next().unwrap_or(""))))?;
    if let Some(first) = result.errors.first() {
        let detail = result.details.get(&first.detail).and_then(|d| d.parse::<usize>().ok());
        if let Some(i) = detail {
            let mut errors = compile_errors.lock().unwrap();
            if i < errors.len() {
                return Err(BundleError::Compile(errors.swap_remove(i)));
            }
        }
        let located = first.location.as_ref().filter(|l| !l.file.is_empty()).and_then(|l| located_file(&l.file, &cwd));
        let line = first.location.as_ref().map_or(0, |l| l.line);
        let no_export = regress::Regex::new(r#"^No matching export in "[^"]+" for import "([^"]+)"$"#).unwrap();
        if let (Some(m), Some(file)) = (no_export.find(&first.text), &located) {
            if (o.is_page_file)(file) {
                return Err(BundleError::MissingExport {
                    source: file.clone(),
                    line,
                    names: vec![first.text[m.group(1).unwrap()].to_string()],
                    module: None,
                });
            }
        }
        let notes = first.notes.iter().map(|n| n.text.clone()).collect::<Vec<_>>().join("\n");
        let could_not = regress::Regex::new(r#"^Could not resolve "[^"]+"$"#).unwrap();
        if could_not.find(&first.text).is_some() {
            let unexported = regress::Regex::new(r#"The path "([^"]+)" is not exported by package "([^"]+)""#).unwrap();
            if let (Some(m), Some(file)) = (unexported.find(&notes), &located) {
                if (o.is_page_file)(file) {
                    return Err(BundleError::MissingExport {
                        source: file.clone(),
                        line,
                        names: vec![notes[m.group(1).unwrap()].to_string()],
                        module: Some(notes[m.group(2).unwrap()].to_string()),
                    });
                }
            }
        }
        let where_ = located.as_ref().map(|f| format!("{}:{line}: ", (o.describe)(f))).unwrap_or_default();
        let plain = strip_vt_control_characters(&first.text);
        let lead = regress::Regex::new(r"^(\S+): ").unwrap();
        let text = match lead.find(&plain) {
            Some(m) => {
                let file = &plain[m.group(1).unwrap()];
                if np::is_absolute(file) {
                    format!("{}: {}", (o.describe)(file), &plain[m.end()..])
                } else {
                    plain.clone()
                }
            }
            None => plain.clone(),
        };
        return Err(BundleError::Message {
            message: format!("The page's script cannot be built for the browser: {where_}{text}"),
            module: located.map(|f| ((o.describe)(&f), line)),
        });
    }
    let output = result.output_files.first().map(|(_, b)| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    let metafile: crate::json::Value =
        result.metafile.as_deref().and_then(|m| serde_json::from_str(m).ok()).unwrap_or(crate::json::Value::Null);
    let code = script_safe(&output);
    let module = runs_as_module(&mut service, &code, &metafile, &cwd);
    drop(service);
    if let Some(e) = syntax_error(&code) {
        return Err(message(format!("The page's script could not be written safely into the file: {e}")));
    }
    let kept: Vec<(String, crate::json::Value)> = metafile
        .get("outputs")
        .and_then(|o| o.as_object())
        .and_then(|o| o.values().next())
        .and_then(|o| o.get("inputs"))
        .and_then(|i| i.as_object())
        .map(|i| i.iter().filter(|(_, v)| v["bytesInOutput"].as_f64().unwrap_or(0.0) > 0.0).map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let inputs: Vec<String> = metafile.get("inputs").and_then(|i| i.as_object()).map(|i| i.keys().cloned().collect()).unwrap_or_default();
    let astryx = graph_holds_astryx(&inputs, &entry, &cwd);
    let files = kept.iter().filter_map(|(name, _)| input_file(name, &cwd)).collect();
    Ok(Bundle { code, modules: kept.len(), astryx, module, files })
}

/// `stripVTControlCharacters(text)` (Node's util).
fn strip_vt_control_characters(text: &str) -> String {
    let re = regress::Regex::new(
        "[\\u001B\\u009B][[\\]()#;?]*(?:(?:(?:(?:;[-a-zA-Z\\d\\/\\#&.:=?%@~_]+)*|[a-zA-Z\\d]+(?:;[-a-zA-Z\\d\\/\\#&.:=?%@~_]*)*)?(?:\\u0007|\\u001B\\u005C|\\u009C))|(?:(?:\\d{1,4}(?:;\\d{0,4})*)?[\\dA-PR-TZcf-ntqry=><~]))",
    )
    .unwrap();
    let mut out = String::new();
    let mut last = 0;
    for m in re.find_iter(text) {
        out.push_str(&text[last..m.start()]);
        last = m.end();
    }
    out.push_str(&text[last..]);
    out
}

/// `new vm.Script(code)`: the message of the syntax error a classic script
/// parse finds, if any.
fn syntax_error(code: &str) -> Option<String> {
    let allocator = oxc::allocator::Allocator::default();
    let parsed = oxc::parser::Parser::new(&allocator, code, oxc::span::SourceType::cjs()).parse();
    parsed.diagnostics.first().map(|e| e.message.to_string())
}

/// A script's own strict-mode directive, after any comments.
const STRICT_DIRECTIVE: &str = r#"^(?:\s|\/\/[^\n]*\n|\/\*[\s\S]*?\*\/)*(['"])use strict\1"#;

/// `runsAsModule(esbuild, code, metafile)`: whether the bundled script runs
/// the same as a module script.
fn runs_as_module(service: &mut esbuild::Service, code: &str, metafile: &crate::json::Value, cwd: &str) -> bool {
    if regress::Regex::new(r"\bcurrentScript\b").unwrap().find(code).is_some() {
        return false;
    }
    let script_file = regress::Regex::with_flags(r"\.(?:js|cjs|jsx|ts|cts|tsx)$", "i").unwrap();
    let strict = regress::Regex::new(STRICT_DIRECTIVE).unwrap();
    let kept = metafile.get("outputs").and_then(|o| o.as_object()).and_then(|o| o.values().next()).and_then(|o| o.get("inputs")).and_then(|i| i.as_object());
    if let Some(kept) = kept {
        for (name, in_output) in kept {
            if !(in_output["bytesInOutput"].as_f64().unwrap_or(0.0) > 0.0) || script_file.find(name).is_none() {
                continue;
            }
            if metafile["inputs"][name]["format"].as_str() == Some("esm") {
                continue;
            }
            let Some(file) = located_file(name, cwd) else { continue };
            let Ok(bytes) = std::fs::read(&file) else { return false };
            let text = String::from_utf8_lossy(&bytes);
            let head = crate::text::js_slice(&text, 0, 4096);
            if strict.find(&head).is_none() {
                return false;
            }
        }
    }
    let mut flags = log_flags("silent");
    flags.push("--format=esm".into());
    flags.push("--loader=js".into());
    matches!(service.transform(code, flags), Ok(r) if r.errors.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn script_safe_escapes() {
        assert_eq!(script_safe("a</SCRIPT>b<!--c x-astryx-source"), "a\\x3C/SCRIPT>b\\x3C!--c x-astryx\\x2dsource");
    }
    #[test]
    fn input_files() {
        assert_eq!(input_file("astryx-page:/a/b.tsx", "/w").as_deref(), Some("/a/b.tsx"));
        assert_eq!(input_file("astryx-viewer:viewer", "/w"), None);
        assert_eq!(input_file("../x/y.js", "/w/z").as_deref(), Some("/w/x/y.js"));
    }
}

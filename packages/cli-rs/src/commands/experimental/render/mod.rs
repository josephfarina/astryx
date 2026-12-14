//! `astryx experimental render`: port of `clients/cli/commands/experimental/
//! render.mjs`, `api/render/render.mjs` and `foundation/render/`: the page
//! runs in-process (StyleX compiled natively, charts drawn in a native DOM),
//! and `--reverse` restores or rebuilds the source.

pub mod assets;
pub mod browser;
pub mod carry_script;
pub mod charts;
pub mod class_alias;
pub mod core_types;
pub mod color_mode;
pub mod css;
pub mod dom;
pub mod esbuild;
pub mod layers;
pub mod media;
pub mod page;
pub mod prop_values;
pub mod file_header;
pub mod html_reader;
pub mod imports;
pub mod rebuild;
pub mod script;
pub mod script_text;
pub mod share_checks;
pub mod srcset;
pub mod render_page;
pub mod remote;
pub mod remote_literals;
pub mod selector;
pub mod reverse;
pub mod stylex;
pub mod texts;
pub mod ts_paths;
pub mod worker;

use crate::cli::command::Suggestion;
use crate::discovery::nodepath as np;

pub const PAGE_EXTENSIONS: [&str; 5] = [".tsx", ".jsx", ".ts", ".js", ".mjs"];

const ASSET_EXTS: [&str; 17] = [
    "png", "jpg", "jpeg", "gif", "webp", "avif", "svg", "ico", "bmp", "woff", "woff2", "ttf", "otf", "mp4", "webm",
    "mp3", "wav",
];

pub struct RenderError {
    pub message: String,
    pub suggestions: Vec<Suggestion>,
    pub code: &'static str,
}

pub(crate) fn err(message: impl Into<String>, suggestions: Vec<Suggestion>, code: &'static str) -> RenderError {
    RenderError { message: message.into(), suggestions, code }
}

pub struct RenderOptions {
    pub out: Option<String>,
    pub reverse: bool,
    pub title: Option<String>,
    pub overwrite: bool,
    pub pictures: bool,
}

fn is_html(p: &str) -> bool {
    let l = p.to_ascii_lowercase();
    l.ends_with(".html") || l.ends_with(".htm")
}

fn page_ext(p: &str) -> bool {
    PAGE_EXTENSIONS.contains(&np::extname(p).to_lowercase().as_str())
}

/// `shown(cwd, file)`: relative and `/`-joined inside cwd, else absolute.
pub fn shown(cwd: &str, file: &str) -> String {
    let rel = np::relative(cwd, file);
    if !rel.is_empty() && !rel.starts_with("..") && !np::is_absolute(&rel) {
        rel
    } else {
        file.to_string()
    }
}

/// `render(file, options)` (api/render/render.mjs): a page module to one
/// HTML file, or with `reverse` a rendered file back to its page.
pub fn render(file: &str, cwd: &str, o: &RenderOptions) -> Result<(&'static str, crate::json::Value), RenderError> {
    if file.trim().is_empty() {
        return Err(if o.reverse {
            err(
                "A rendered HTML file is required",
                vec![Suggestion::new("astryx experimental import page.html", "turn a rendered file back into a page")],
                "ERR_MISSING_ARGUMENT",
            )
        } else {
            err(
                "A page file is required",
                vec![Suggestion::new("astryx experimental export page.tsx", "export a page as one HTML file")],
                "ERR_MISSING_ARGUMENT",
            )
        });
    }
    let input = np::resolve(&[cwd, file]);
    let output = o.out.as_deref().filter(|s| !s.is_empty()).map(|s| np::resolve(&[cwd, s]));
    if output.as_deref() == Some(input.as_str()) {
        return Err(err("--out names the input file itself; choose another file", vec![], "ERR_INVALID_ARGUMENT"));
    }
    if o.reverse {
        if o.title.is_some() {
            return Err(err("--title applies only to rendering, not to --reverse", vec![], "ERR_INVALID_ARGUMENT"));
        }
        if o.pictures {
            return Err(err("--pictures applies only to exporting, not to --reverse", vec![], "ERR_INVALID_ARGUMENT"));
        }
        if !is_html(&input) {
            return Err(err(
                format!("Turning a file back into a page reads a rendered .html file; {file} is not one"),
                vec![Suggestion::new(format!("astryx experimental export {file}"), "export the page instead")],
                "ERR_INVALID_ARGUMENT",
            ));
        }
        if let Some(out) = &output {
            if !page_ext(out) {
                return Err(err(
                    format!("When turning a file back into a page, --out must be a page module ({})", PAGE_EXTENSIONS.join(", ")),
                    vec![],
                    "ERR_INVALID_ARGUMENT",
                ));
            }
            let base = np::basename(out);
            if let Some(reason) = embedded_path_problem(&base, true).or_else(|| embedded_path_problem(&base, false)) {
                return Err(err(
                    format!("When turning a file back into a page, --out must name a page module, not {reason}"),
                    vec![],
                    "ERR_INVALID_ARGUMENT",
                ));
            }
        }
        return reverse::reverse_to_file(cwd, &input, output.as_deref(), o.overwrite).map(|d| ("render.reverse", d));
    }
    if !page_ext(&input) {
        return Err(if is_html(&input) {
            err(
                format!("{file} is already HTML; turn it back into a page with experimental import"),
                vec![Suggestion::new(format!("astryx experimental import {file}"), "turn it back into a page")],
                "ERR_INVALID_ARGUMENT",
            )
        } else {
            err(
                format!("render reads a page module ({}); {file} is not one", PAGE_EXTENSIONS.join(", ")),
                vec![],
                "ERR_INVALID_ARGUMENT",
            )
        });
    }
    if o.overwrite {
        return Err(err(
            "--overwrite applies only to turning a file back into a page (experimental import); rendering replaces an existing HTML file only when a render wrote it",
            vec![],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    if let Some(out) = &output {
        if !is_html(out) {
            return Err(err("--out must be an .html file", vec![], "ERR_INVALID_ARGUMENT"));
        }
    }
    let target = output.clone().unwrap_or_else(|| {
        let base_start = input.rfind('/').map_or(0, |i| i + 1);
        match input[base_start..].rfind('.') {
            Some(dot) => format!("{}.html", &input[..base_start + dot]),
            None => format!("{input}.html"),
        }
    });
    let absolute = o.out.as_deref().map_or(false, |s| !s.is_empty() && np::is_absolute(s));
    render_to_file(cwd, &input, &target, o.title.as_deref(), absolute).map(|d| ("render.page", d))
}

/// `freeRestoreFolder(dir, file)` (restore-folder.mjs): the first
/// `<name>-restored`, `<name>-restored-2`, ... that `dir` does not hold.
pub fn free_restore_folder(dir: &str, file: &str) -> String {
    let stem = match file.rfind('.') {
        Some(i) => &file[..i],
        None => file,
    };
    let mut folder = np::join2(dir, &format!("{stem}-restored"));
    let mut n = 2;
    while std::path::Path::new(&folder).exists() {
        folder = np::join2(dir, &format!("{stem}-restored-{n}"));
        n += 1;
    }
    folder
}

/// Why a render has no esbuild to build the page's script with.
const ESBUILD_MISSING: &str =
    "esbuild, which the CLI uses to build the page\u{2019}s script, is not installed beside the CLI; install the CLI again, with its dependencies";

/// `findEsbuild()`: the esbuild package the CLI depends on.
fn find_esbuild() -> Option<String> {
    crate::discovery::paths::find_installed_package(crate::discovery::paths::cli_root(), "esbuild", crate::discovery::paths::INSTALLED_REACH)
}

/// `renderToFile({cwd, input, output, title, absolute})`.
fn render_to_file(cwd: &str, input: &str, output: &str, title: Option<&str>, absolute: bool) -> Result<crate::json::Value, RenderError> {
    use crate::json::{Map, Value};
    read_input(input, cwd)?;
    // An absolute --out is the caller's choice of place, also outside the
    // current folder. The file there is still never one a render did not
    // write.
    let elsewhere = absolute && !is_inside(output, cwd);
    if !elsewhere {
        confined_with(output, cwd, "The output", "Write inside the folder you run the command from, or name an absolute path.")?;
    }
    let dir = np::dirname(input);
    let served = if crate::discovery::release::run_choice(&dir).in_project {
        None
    } else {
        crate::discovery::paths::require_core_dir(&dir).ok().map(|d| page::Served { dir: d, integrations: vec![] })
    };
    let root = render_page::project_of(&dir).unwrap_or_else(|| dir.clone());
    let scope = render_page::carry_scope_of(&dir, cwd);
    let as_err = |e: page::RenderError| as_astryx_error(e, &dir, cwd);
    let esbuild_dir = find_esbuild().ok_or_else(|| {
        as_err(page::rerr("ERR_RENDER_MISSING_DEPENDENCY", format!("The render builds the page's script, but {ESBUILD_MISSING}; nothing was written.")))
    })?;
    let build = worker::ScriptBuild { esbuild_dir: &esbuild_dir, scope: &scope, cwd };
    let msg = worker::run_worker(input, &root, served.as_ref(), 60_000, Some(&build)).map_err(as_err)?;
    let version = crate::cli::env::cli_version();
    let opts = render_page::Options {
        title,
        version: Some(&version),
        served: served.as_ref(),
        output: Some(output),
        cwd,
        cut_font_faces: true,
        keep_class_names: false,
        markup_only: false,
    };
    let mut rendered = render_page::render_page(input, &opts, msg).map_err(as_err)?;
    // The prop checks only warn: a project whose types cannot be read still
    // exports.
    let named = prop_name_warnings(&rendered.prop_names, input, cwd);
    // React's own console line for a prop the warning names says less, so it
    // goes, before the page output is capped.
    let react_unknown = regress::Regex::new("React does not recognize the `([^`]+)` prop|Unknown event handler property `([^`]+)`").unwrap();
    let kept: Vec<(String, String)> = rendered
        .logs
        .iter()
        .filter(|(_, text)| match react_unknown.find(text) {
            Some(m) => {
                let prop = m.group(1).or(m.group(2)).map(|r| &text[r]).unwrap_or("");
                !named.1.iter().any(|p| p == prop)
            }
            None => true,
        })
        .cloned()
        .collect();
    let at = rendered.warnings.iter().position(|w| w.code == "page-output");
    rendered.warnings.retain(|w| w.code != "page-output");
    let output_warnings = render_page::page_output_warnings(&kept);
    let at = at.unwrap_or(rendered.warnings.len());
    for (i, w) in output_warnings.into_iter().enumerate() {
        rendered.warnings.insert(at + i, w);
    }
    let values = prop_value_warnings(&rendered.prop_values, input);
    rendered.warnings.extend(values);
    rendered.warnings.extend(named.0);
    if !elsewhere {
        refuse_protected(&[output.to_string()], cwd)?;
    }
    if elsewhere && std::fs::symlink_metadata(output).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
        return Err(err(
            format!("{} is a symbolic link, so it is not replaced; nothing was written. Name the file itself.", shown(cwd, output)),
            vec![],
            "ERR_PATH_TRAVERSAL",
        ));
    }
    if let Ok(m) = std::fs::metadata(output) {
        if m.is_file() {
            let bytes = std::fs::read(output).unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes);
            let head = crate::text::js_slice(&text, 0, 4096);
            let ok = regress::Regex::new(r#"<meta name="generator" content="Astryx[ "]"#).unwrap().find(&head).is_some();
            if !ok {
                return Err(err(
                    format!("{} already exists and was not written by a render, so it is not replaced; nothing was written. Choose another --out.", shown(cwd, output)),
                    vec![],
                    "ERR_FILE_EXISTS",
                ));
            }
        }
    }
    let existing_mode = std::fs::metadata(output).ok().and_then(|m| crate::host::fs::mode(&m));
    write_output(output, rendered.html.as_bytes(), cwd, existing_mode)?;
    let written = std::fs::read_to_string(output).unwrap_or_default();
    let mut d = Map::new();
    d.insert("input".into(), Value::String(shown(cwd, input)));
    d.insert("output".into(), Value::String(shown(cwd, output)));
    d.insert("bytes".into(), Value::from(rendered.html.len()));
    d.insert("files".into(), Value::Array(rendered.files.iter().cloned().map(Value::String).collect()));
    d.insert("stylesheets".into(), Value::Array(rendered.stylesheets.iter().cloned().map(Value::String).collect()));
    d.insert("classes".into(), Value::from(rendered.classes));
    d.insert("cssBytes".into(), Value::from(rendered.css_bytes));
    d.insert("markupBytes".into(), Value::from(rendered.markup_bytes));
    d.insert("sourceBytes".into(), Value::from(rendered.source_bytes));
    d.insert("images".into(), Value::from(rendered.images));
    d.insert(
        "warnings".into(),
        Value::Array(
            rendered
                .warnings
                .iter()
                .map(|w| {
                    let mut m = Map::new();
                    m.insert("code".into(), Value::String(w.code.into()));
                    m.insert("message".into(), Value::String(w.message.clone()));
                    Value::Object(m)
                })
                .collect(),
        ),
    );
    if !rendered.not_carried.is_empty() {
        d.insert("notCarried".into(), Value::Array(rendered.not_carried.iter().cloned().map(Value::String).collect()));
    }
    d.insert("scriptBytes".into(), Value::from(rendered.script_bytes.unwrap_or(0)));
    d.insert("scriptModules".into(), Value::from(rendered.script_modules));
    let mut checks = Map::new();
    checks.insert("outside".into(), Value::Array(share_checks::outside_requests(&written).into_iter().map(Value::String).collect()));
    checks.insert("roundTrip".into(), share_checks::round_trip(&written, input, &rendered.files));
    d.insert("checks".into(), Value::Object(checks));
    if let Some((fetched, failed)) = &rendered.remote_images {
        let mut r = Map::new();
        r.insert("fetched".into(), Value::Array(fetched.iter().cloned().map(Value::String).collect()));
        r.insert(
            "failed".into(),
            Value::Array(
                failed
                    .iter()
                    .map(|(url, reason)| {
                        let mut f = Map::new();
                        f.insert("url".into(), Value::String(url.clone()));
                        f.insert("reason".into(), Value::String(reason.clone()));
                        Value::Object(f)
                    })
                    .collect(),
            ),
        );
        d.insert("remoteImages".into(), Value::Object(r));
    }
    Ok(Value::Object(d))
}

/// The documented props of each Core component, as `astryx component
/// <Name> --package @astryxdesign/core --props` reads them from the Core of a
/// folder (`coreDocsReader`).
fn core_docs(names: &[String], dir: &str) -> std::collections::HashMap<String, Vec<crate::json::Value>> {
    use crate::commands::component::api;
    let mut documented = std::collections::HashMap::new();
    for batch in names.chunks(api::COMPONENT_BATCH_SELECTOR_LIMIT) {
        let options = api::Options {
            cwd: std::path::PathBuf::from(dir),
            cli_root: crate::cli::env::cli_root(),
            package: Some("@astryxdesign/core".to_string()),
            props: true,
            ..Default::default()
        };
        let Ok(read) = api::component(&api::Name::Many(batch.to_vec()), &options) else { continue };
        let read = read.to_json();
        for each in read.get("data").and_then(|d| d.get("results")).and_then(|r| r.as_array()).cloned().unwrap_or_default() {
            if each.get("status").and_then(|s| s.as_str()) != Some("found") {
                continue;
            }
            let (Some(crate::json::Value::Array(props)), Some(selector)) = (each.get("result").and_then(|r| r.get("data")), each.get("selector").and_then(|s| s.as_str())) else { continue };
            documented.insert(selector.to_string(), props.clone());
        }
    }
    documented
}

/// How a warning names each kind of value.
fn kind_words(kind: &str) -> &'static str {
    match kind {
        "string" => "a string",
        "number" => "a number",
        "boolean" => "true or false",
        "object" => "an object",
        "array" => "an array",
        "Date" => "a Date",
        _ => "a function",
    }
}

/// `docTypeTakes(docType, kinds)`.
fn doc_type_takes(doc_type: Option<&str>, kinds: &[&str]) -> bool {
    let Some(t) = doc_type else { return false };
    let t = crate::commands::gap_report::api::js_trim(t);
    let string_type = regress::Regex::new(r"^\s*(?:string|'[^']*'(?:\s*\|\s*'[^']*')*)\s*$").unwrap();
    kinds.iter().all(|k| match *k {
        "string" => string_type.find(t).is_some(),
        "number" => t == "number",
        "boolean" => t == "boolean",
        _ => false,
    })
}

/// `propValueWarnings(values, page, docsOf)`: a warning for each value a
/// page certainly gives a Core component's prop that the prop does not take.
fn prop_value_warnings(values: &[prop_values::PropValue], page: &str) -> Vec<page::Warning> {
    if values.is_empty() {
        return vec![];
    }
    let dir = np::dirname(page);
    let mut names: Vec<String> = vec![];
    for v in values {
        if !names.contains(&v.component) {
            names.push(v.component.clone());
        }
    }
    let docs = core_docs(&names, &dir);
    let prop_doc = |component: &str, prop: &str| -> Option<crate::json::Value> { docs.get(component)?.iter().find(|p| p.get("name").and_then(|n| n.as_str()) == Some(prop)).cloned() };
    let core_dir = crate::discovery::paths::find_core_dir(&dir).map(|d| np::realpath(&d).unwrap_or(d));
    let mut warnings: Vec<page::Warning> = vec![];
    let mut seen: Vec<String> = vec![];
    let mut added: Option<crate::commands::doctor::core_augmentation::Augmentations> = None;
    let mut declared_kinds: std::collections::HashMap<String, Option<core_types::PropKinds>> = std::collections::HashMap::new();
    // The same wrong kind for one prop on several lines of a file is one
    // warning that names every line.
    let mut kind_groups: Vec<(String, String, String, Vec<usize>, usize)> = vec![];
    let file_of = |v: &prop_values::PropValue| np::relative(&dir, &v.file);
    let closed_union = regress::Regex::new(r"^\s*'[^']*'(?:\s*\|\s*'[^']*')*\s*$").unwrap();
    for v in values {
        let file = file_of(v);
        let doc = prop_doc(&v.component, &v.prop);
        let doc_type = doc.as_ref().and_then(|d| d.get("type")).and_then(|t| t.as_str()).map(String::from);
        let kind_key = format!("{}.{}", v.component, v.prop);
        if !declared_kinds.contains_key(&kind_key) && !doc_type_takes(doc_type.as_deref(), &v.kinds) {
            declared_kinds.insert(kind_key.clone(), core_types::prop_value_kinds(core_dir.as_deref(), &v.component, &v.prop));
        }
        let declared = declared_kinds.get(&kind_key).cloned().flatten();
        let wrong = declared.as_ref().and_then(|d| core_types::unaccepted_kind(&v.kinds, d));
        if let (Some(declared), Some(wrong)) = (&declared, wrong) {
            let fields = declared.named_fields().map(|f| format!(" {{{}}}", f.join(", "))).unwrap_or_default();
            let numbers = if !declared.any_number && !declared.numbers.is_empty() {
                Some(format!("one of {}", declared.numbers.iter().map(|n| crate::json::js_number_to_string(*n)).collect::<Vec<_>>().join(", ")))
            } else {
                None
            };
            let expected: Vec<String> = declared
                .kinds
                .iter()
                .map(|k| match (*k, &numbers) {
                    ("object", _) => format!("{}{fields}", kind_words("object")),
                    ("number", Some(n)) => n.clone(),
                    (other, _) => kind_words(other).to_string(),
                })
                .collect();
            let said = format!("{} {} expects {}; got {}", v.component, v.prop, expected.join(" or "), kind_words(wrong));
            let key = format!("{file}\0{said}");
            match kind_groups.iter_mut().find(|g| g.0 == key) {
                Some(g) => {
                    if !g.3.contains(&v.line) {
                        g.3.push(v.line);
                    }
                }
                None => {
                    kind_groups.push((key, file.clone(), said, vec![v.line], warnings.len()));
                    warnings.push(page::Warning { code: "unknown-prop-value", message: String::new() });
                }
            }
            continue;
        }
        let Some(strings) = v.strings.as_ref().filter(|s| !s.is_empty()) else { continue };
        let Some(t) = doc_type.as_deref().filter(|t| closed_union.find(t).is_some()) else { continue };
        let quoted = regress::Regex::new("'([^']*)'").unwrap();
        let mut allowed: Vec<String> = quoted.find_iter(t).map(|m| t[m.group(1).unwrap()].to_string()).collect();
        let unknown: Vec<&String> = strings.iter().filter(|s| !allowed.contains(s)).collect();
        if unknown.is_empty() {
            continue;
        }
        let Some(widening) = core_types::prop_widening_interfaces(core_dir.as_deref(), &v.component, &v.prop) else { continue };
        if !widening.is_empty() {
            if added.is_none() {
                let project = crate::discovery::paths::find_package_root(&dir).unwrap_or_else(|| dir.clone());
                added = Some(crate::commands::doctor::core_augmentation::project_augmentations(&project, page));
            }
            let read = added.as_ref().unwrap();
            if !read.complete {
                continue;
            }
            for name in &widening {
                for key in read.keys.get(name).cloned().unwrap_or_default() {
                    if !allowed.contains(&key) {
                        allowed.push(key);
                    }
                }
            }
        }
        let kinds = if v.prop.ends_with('s') { format!("{} values", v.prop) } else { format!("{}s", v.prop) };
        for value in unknown {
            if allowed.contains(value) {
                continue;
            }
            let key = format!("{file}:{}:{}:{}:{value}", v.line, v.component, v.prop);
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            warnings.push(page::Warning {
                code: "unknown-prop-value",
                message: format!("{file}:{}: {} has no {} \"{value}\"; its {kinds} are {}.", v.line, v.component, v.prop, allowed.join(", ")),
            });
        }
    }
    for (_, file, said, lines, at) in kind_groups {
        warnings[at].message = if lines.len() == 1 {
            format!("{file}:{}: {said}.", lines[0])
        } else {
            format!("{file}: {said} on {} lines ({}).", lines.len(), lines.iter().map(|l| l.to_string()).collect::<Vec<_>>().join(", "))
        };
    }
    warnings
}

/// `propNameWarnings(names, page, docsOf)`: a warning for each Core
/// component element a page's file gives props it does not take, and the
/// props they name; or the reason the check could not run.
fn prop_name_warnings(names: &[(crate::commands::doctor::core_props::PropUse, (usize, usize))], page: &str, cwd: &str) -> (Vec<page::Warning>, Vec<String>) {
    let _ = cwd;
    if names.is_empty() {
        return (vec![], vec![]);
    }
    let dir = np::dirname(page);
    let in_project = crate::discovery::release::run_choice(&dir).in_project;
    let project_dir = if in_project { crate::discovery::paths::find_package_root(&dir).unwrap_or_else(|| dir.clone()) } else { dir.clone() };
    let uses: Vec<crate::commands::doctor::core_props::PropUse> = names
        .iter()
        .map(|(u, _)| crate::commands::doctor::core_props::PropUse { file: np::relative(&dir, &u.path), ..u.clone() })
        .collect();
    let mut pages: Vec<String> = vec![];
    for (u, _) in names {
        if !pages.contains(&u.path) {
            pages.push(u.path.clone());
        }
    }
    let Some(judged) = crate::commands::doctor::core_props::judge_core_props_for_render(&project_dir, &uses, &pages) else { return (vec![], vec![]) };
    let mut warnings = vec![];
    // One warning per element.
    let mut by_element: Vec<((String, usize, usize), Vec<&crate::commands::doctor::core_props::UnknownCoreProp>)> = vec![];
    for found in &judged.found {
        let element = names
            .iter()
            .find(|(u, _)| np::relative(&dir, &u.path) == found.file && u.line == found.line && u.column == found.column)
            .map(|(_, e)| *e)
            .unwrap_or((0, 0));
        let key = (found.file.clone(), element.0, element.1);
        match by_element.iter_mut().find(|(k, _)| *k == key) {
            Some((_, list)) => list.push(found),
            None => by_element.push((key, vec![found])),
        }
    }
    for (_, uses) in &by_element {
        let first = uses[0];
        let mut props: Vec<(String, Option<String>)> = vec![];
        for u in uses {
            match props.iter_mut().find(|(p, _)| *p == u.prop) {
                Some(slot) => slot.1 = u.suggestion.clone(),
                None => props.push((u.prop.clone(), u.suggestion.clone())),
            }
        }
        let named: Vec<String> = props.iter().map(|(p, s)| match s { Some(s) => format!("{p} (did you mean {s}?)"), None => p.clone() }).collect();
        let mut message = format!("{}:{}: {} has no {}", first.file, first.line, first.component, named.join(", "));
        if props.iter().any(|(_, s)| s.is_none()) {
            // How many of a component's props a warning names before it
            // counts the rest.
            const PROPS_LISTED: usize = 12;
            let takes: Vec<String> = crate::commands::doctor::core_props::read_core_docs(&[first.component.clone()], &dir)
                .and_then(|d| d.get(&first.component).cloned())
                .unwrap_or_default();
            let shown: Vec<&str> = takes.iter().take(PROPS_LISTED).map(|s| s.as_str()).collect();
            let rest = takes.len() as i64 - PROPS_LISTED as i64;
            message.push_str(&format!("; it takes {}", shown.join(", ")));
            if rest > 0 {
                message.push_str(&format!(
                    ", and {rest} more (`{} component {} --package @astryxdesign/core` lists them)",
                    crate::cli::env::cli_invocation(std::path::Path::new(&dir)),
                    first.component
                ));
            }
        }
        warnings.push(page::Warning { code: "unknown-prop", message: format!("{message}.") });
    }
    let why = if in_project { judged.skipped.clone() } else { judged.reason.clone().or(judged.skipped.clone()) };
    if let Some(why) = why {
        warnings.push(page::Warning { code: "props-not-checked", message: format!("Core prop names: {why}") });
    }
    (warnings, judged.found.iter().map(|f| f.prop.clone()).collect())
}

/// `asAstryxError(e, pageDir, cwd)`: a render error as the command reports
/// it, with the install step a missing package needs.
fn as_astryx_error(e: page::RenderError, page_dir: &str, cwd: &str) -> RenderError {
    let mut message = e.message.clone();
    let mut suggestions = vec![];
    if e.code == "ERR_RENDER_MISSING_DEPENDENCY" {
        if let Some(pkg) = &e.package {
            let packages = if e.packages.is_empty() { vec![pkg.clone()] } else { e.packages.clone() };
            let needs = format!("install {}, which this render needs", packages.join(", "));
            let what = if packages.len() == 1 { "install the package the page imports" } else { "install the packages the page imports" };
            let page_root = crate::discovery::paths::find_package_root(page_dir);
            let run_root = crate::discovery::paths::find_package_root(cwd);
            let same_package = matches!((&page_root, &run_root), (Some(a), Some(b)) if np::resolve1(a) == np::resolve1(b));
            let it = if packages.len() == 1 { "it" } else { "them" };
            match &page_root {
                None => message = format!("{message}. Install {it} in the project that uses this page."),
                Some(root) => {
                    let step = crate::discovery::install_step::install_command_for(&packages, page_dir, cwd);
                    let _ = &what;
                    let guidance = if same_package { step.guidance.clone() } else { None };
                    if let Some(g) = guidance {
                        suggestions.push(Suggestion::new(g, needs));
                    } else {
                        let line = step.guidance.clone().or(step.command.clone());
                        match line {
                            Some(l) if same_package => suggestions.push(Suggestion::new(l, what)),
                            Some(l) => {
                                let rel = np::relative(cwd, root);
                                let where_ = if rel.is_empty() { ".".to_string() } else { rel };
                                message = format!("{message}. Install {it} in {where_}, the package that holds this page: from there, run {l}");
                            }
                            None => {}
                        }
                    }
                }
            }
        }
    }
    RenderError { message, suggestions, code: leak(&e.code) }
}

/// `writeOutput(file, content, cwd, {replace: true, mode})`: the bytes go to
/// a temporary file beside the file, which then takes its name.
fn write_output(file: &str, content: &[u8], cwd: &str, mode: Option<u32>) -> Result<(), RenderError> {
    let fail = |why: String| err(format!("Could not write {}: {why}; nothing was written.", shown(cwd, file)), vec![], "ERR_WRITE_FAILED");
    let parent = np::dirname(file);
    std::fs::create_dir_all(&parent).map_err(|e| fail(e.to_string()))?;
    if std::fs::metadata(file).map(|m| m.is_dir()).unwrap_or(false) {
        return Err(fail(format!("EISDIR: illegal operation on a directory, open '{file}'")));
    }
    let temporary = np::join2(&parent, &format!(".{}.tmp-{}", np::basename(file), crate::host::process::id()));
    let result = (|| -> std::io::Result<()> {
        std::fs::write(&temporary, content)?;
        if let Some(m) = mode {
            crate::host::fs::set_mode(&temporary, m)?;
        }
        std::fs::rename(&temporary, file)
    })();
    let _ = std::fs::remove_file(&temporary);
    result.map_err(|e| fail(e.to_string()))
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

/// `refuseProtected(files, cwd)`.
pub(crate) fn refuse_protected(files: &[String], cwd: &str) -> Result<(), RenderError> {
    for f in files {
        refuse_symlinks(f, cwd)?;
    }
    let existing: Vec<&String> = files.iter().filter(|f| np::exists(f)).collect();
    if existing.is_empty() {
        return Ok(());
    }
    let resolver = crate::discovery::file_protection::FileProtectionResolver::new(cwd, &[]).map_err(|e| {
        err(
            format!("Could not read this project's file protection ({}), so no existing file is replaced; nothing was written.", e.message),
            vec![],
            "ERR_FILE_EXISTS",
        )
    })?;
    let mut blocked = vec![];
    for f in existing {
        let classes = resolver.classify(f).map_err(|e| {
            err(
                format!("Could not read this project's file protection ({}), so no existing file is replaced; nothing was written.", e.message),
                vec![],
                "ERR_FILE_EXISTS",
            )
        })?;
        if let Some(p) = classes.first() {
            blocked.push(format!("{} ({})", shown(cwd, f), p.declaration));
        }
    }
    if !blocked.is_empty() {
        return Err(err(
            format!(
                "{} {} protected, so never replaced, even with --overwrite; nothing was written. Choose another --out.",
                blocked.join(", "),
                if blocked.len() == 1 { "is" } else { "are" }
            ),
            vec![],
            "ERR_FILE_EXISTS",
        ));
    }
    Ok(())
}

/// The symbolic-link half of `refuseProtected([output], cwd)`.
pub(crate) fn refuse_symlinks(file: &str, cwd: &str) -> Result<(), RenderError> {
    let mut current = cwd.to_string();
    for part in np::relative(cwd, file).split('/') {
        current = np::join2(&current, part);
        match std::fs::symlink_metadata(&current) {
            Err(_) => break,
            Ok(m) if m.file_type().is_symlink() => {
                return Err(err(
                    format!("{} is reached through a symbolic link ({}); nothing was written.", shown(cwd, file), shown(cwd, &current)),
                    vec![],
                    "ERR_PATH_TRAVERSAL",
                ))
            }
            _ => {}
        }
    }
    Ok(())
}


/// `climbsOut(rel)` (foundation/fs/paths.mjs).
fn climbs_out(rel: &str) -> bool {
    rel == ".." || rel.starts_with("../")
}

/// `isInside(child, parent)` (foundation/fs/paths.mjs): inside, not the
/// folder itself.
pub(crate) fn is_inside(child: &str, parent: &str) -> bool {
    let rel = np::relative(parent, child);
    !rel.is_empty() && !climbs_out(&rel) && !np::is_absolute(&rel)
}

/// The errno name Node gives an error's `code`, for the errors a read meets.
fn errno_name(e: &std::io::Error) -> Option<String> {
    let name = match e.raw_os_error()? {
        libc::EPERM => "EPERM",
        libc::ENOENT => "ENOENT",
        libc::EIO => "EIO",
        libc::EACCES => "EACCES",
        libc::ENOTDIR => "ENOTDIR",
        libc::EISDIR => "EISDIR",
        libc::ENFILE => "ENFILE",
        libc::EMFILE => "EMFILE",
        libc::ENAMETOOLONG => "ENAMETOOLONG",
        libc::ELOOP => "ELOOP",
        _ => return None,
    };
    Some(name.to_string())
}

/// The error for an input the file system would not give (`inputFailure`).
fn input_failure(file: &str, cwd: &str, e: &std::io::Error) -> RenderError {
    if e.kind() == std::io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ENOTDIR) {
        return err(format!("{} does not exist", shown(cwd, file)), vec![], "ERR_FILE_NOT_FOUND");
    }
    let errno = errno_name(e);
    let why = match errno.as_deref() {
        Some("EACCES") | Some("EPERM") => Some("no permission"),
        Some("EISDIR") => Some("it is a folder"),
        _ => None,
    };
    let detail = match &errno {
        Some(code) => format!(" ({code}{})", why.map(|w| format!(": {w}")).unwrap_or_default()),
        None => String::new(),
    };
    err(format!("{} cannot be read{detail}; nothing was written.", shown(cwd, file)), vec![], "ERR_READ_FAILED")
}

/// `readInput(file, cwd)`: a file the caller named; anything that is not a
/// regular file is refused before it is opened.
pub(crate) fn read_input(file: &str, cwd: &str) -> Result<Vec<u8>, RenderError> {
    let meta = std::fs::metadata(file).map_err(|e| input_failure(file, cwd, &e))?;
    if !meta.is_file() {
        return Err(err(
            format!(
                "{} cannot be read ({}); nothing was written.",
                shown(cwd, file),
                if meta.is_dir() { "it is a folder" } else { "it is not a regular file" }
            ),
            vec![],
            "ERR_READ_FAILED",
        ));
    }
    std::fs::read(file).map_err(|e| input_failure(file, cwd, &e))
}

/// `assertWithin(file, cwd, {allowAbsolute: true})`, symlinks followed.
pub(crate) fn confined(file: &str, cwd: &str, what: &str) -> Result<String, RenderError> {
    confined_with(file, cwd, what, "Write inside the folder you run the command from.")
}

/// `confined(file, cwd, what, fix)`.
pub(crate) fn confined_with(file: &str, cwd: &str, what: &str, fix: &str) -> Result<String, RenderError> {
    let outside = || {
        err(
            format!("{what} {} is outside the current folder; nothing was written. {fix}", shown(cwd, file)),
            vec![],
            "ERR_PATH_TRAVERSAL",
        )
    };
    let root = np::resolve1(cwd);
    let resolved = np::resolve(&[&root, file]);
    let inside = |r: &str, t: &str| t == r || t.starts_with(&if r.ends_with('/') { r.to_string() } else { format!("{r}/") });
    if !inside(&root, &resolved) {
        return Err(outside());
    }
    let real_root = canonical(&root);
    let real_target = canonical(&resolved);
    if !inside(&real_root, &real_target) {
        return Err(outside());
    }
    Ok(resolved)
}

/// Resolve every symlink on the path, dangling ones included: the longest
/// existing prefix is canonicalized and the rest appended.
fn canonical(p: &str) -> String {
    let path = std::path::Path::new(p);
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = path.to_path_buf();
    for _ in 0..64 {
        if let Ok(meta) = std::fs::symlink_metadata(&cur) {
            if meta.file_type().is_symlink() {
                if let Ok(target) = std::fs::read_link(&cur) {
                    let parent = cur.parent().map(|x| x.to_path_buf()).unwrap_or_default();
                    cur = np::p(&np::resolve(&[&parent.to_string_lossy(), &target.to_string_lossy()])).to_path_buf();
                    continue;
                }
            }
            let base = std::fs::canonicalize(&cur).unwrap_or(cur.clone());
            let mut out = base;
            for seg in rest.iter().rev() {
                out.push(seg);
            }
            return out.to_string_lossy().to_string();
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                cur = parent.to_path_buf();
            }
            _ => break,
        }
    }
    p.to_string()
}

pub(crate) fn runner_picks_up_pub(segments: &[&str]) -> bool {
    runner_picks_up(segments)
}

fn runner_picks_up(segments: &[&str]) -> bool {
    let base = segments[segments.len() - 1];
    let lower = base.to_ascii_lowercase();
    let script_ext = |l: &str, jsx: bool| {
        let exts: &[&str] = if jsx {
            &[".js", ".jsx", ".ts", ".tsx", ".cjs", ".cjsx", ".cts", ".ctsx", ".mjs", ".mjsx", ".mts", ".mtsx"]
        } else {
            &[".js", ".ts", ".cjs", ".cts", ".mjs", ".mts"]
        };
        exts.iter().any(|e| l.ends_with(e))
    };
    if !script_ext(&lower, true) {
        return false;
    }
    let stem = match base.rfind('.') {
        Some(i) => base[..i].to_lowercase(),
        None => base.to_lowercase(),
    };
    // (^|[._-])(test|spec)+$
    let mut s = stem.as_str();
    let mut stripped = false;
    loop {
        if let Some(r) = s.strip_suffix("test").or_else(|| s.strip_suffix("spec")) {
            s = r;
            stripped = true;
        } else {
            break;
        }
    }
    if stripped && (s.is_empty() || s.ends_with(['.', '_', '-'])) {
        return true;
    }
    for suf in [".bench", ".benchmark", ".stories", ".story", ".cy"] {
        if stem.ends_with(suf) {
            return true;
        }
    }
    if segments[..segments.len() - 1].iter().any(|s| {
        let l = s.to_lowercase();
        l == "__tests__" || l == "test" || l == "tests"
    }) {
        return true;
    }
    if script_ext(&lower, false) && (stem.starts_with("test-") || stem.starts_with("test_")) {
        return true;
    }
    false
}

fn ext_of(p: &str) -> String {
    let base = &p[p.rfind('/').map(|i| i + 1).unwrap_or(0)..];
    match base.rfind('.') {
        Some(d) if d > 0 => base[d..].to_lowercase(),
        _ => String::new(),
    }
}

fn config_json(base: &str) -> bool {
    let l = base.to_lowercase();
    let names = [
        "package", "package-lock", "composer", "deno", "turbo", "vercel", "nx", "lerna", "app", "bower", "now",
        "netlify", "firebase", "renovate", "project", "workspace", "angular", "biome", "components",
    ];
    for n in names {
        if l == format!("{n}.json") || l == format!("{n}.jsonc") {
            return true;
        }
    }
    if l.contains("config") {
        return true;
    }
    for key in ["rc", "lock"] {
        for ext in [".json", ".jsonc"] {
            let suf = format!("{key}{ext}");
            if let Some(pre) = l.strip_suffix(&suf) {
                if pre.is_empty() || pre.ends_with(['.', '_', '-']) {
                    return true;
                }
            }
        }
    }
    false
}

fn config_module(base: &str) -> bool {
    let l = base.to_lowercase();
    let exts = [
        "js", "jsx", "ts", "tsx", "cjs", "cjsx", "cts", "ctsx", "mjs", "mjsx", "mts", "mtsx",
    ];
    for e in exts {
        if let Some(pre) = l.strip_suffix(&format!("config.{e}")) {
            if pre.is_empty() || pre.ends_with('.') {
                return true;
            }
        }
    }
    for e in ["js", "ts", "cjs", "cts", "mjs", "mts"] {
        if let Some(pre) = l.strip_suffix(&format!("rc.{e}")) {
            if !pre.is_empty() && pre.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return true;
            }
        }
    }
    false
}

/// `embeddedPathProblem(p, {page})`: the reason, or `None`.
pub fn embedded_path_problem(p: &str, page: bool) -> Option<String> {
    if p.is_empty() || p.contains('\0') {
        return Some("an empty or invalid path".into());
    }
    let b = p.as_bytes();
    if p.starts_with('/') || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':') || p.contains('\\') {
        return Some(format!("an absolute path ({p})"));
    }
    let segments: Vec<&str> = p.split('/').collect();
    if segments.iter().any(|s| *s == ".." || *s == "." || s.is_empty()) {
        return Some(format!("a path outside its own tree ({p})"));
    }
    if segments.iter().any(|s| s.starts_with('.')) {
        return Some(format!("a dotfile or dot-folder ({p})"));
    }
    if segments.contains(&"node_modules") {
        return Some(format!("a file inside node_modules ({p})"));
    }
    let base = segments[segments.len() - 1];
    let ext = ext_of(p);
    if page {
        if !PAGE_EXTENSIONS.contains(&ext.as_str()) {
            return Some(format!("a page that is not a page module ({p})"));
        }
        return None;
    }
    if runner_picks_up(&segments) {
        return Some(format!("a test, spec, story or benchmark file ({p})"));
    }
    if ((ext == ".json" || ext == ".jsonc") && config_json(base)) || config_module(base) {
        return Some(format!("a project or tool configuration file ({p})"));
    }
    let asset = {
        let e = np::extname(p);
        let e = e.strip_prefix('.').unwrap_or("").to_lowercase();
        ASSET_EXTS.contains(&e.as_str())
    };
    if PAGE_EXTENSIONS.contains(&ext.as_str()) || ext == ".css" || ext == ".json" || asset {
        return None;
    }
    Some(format!("a kind of file a render never embeds ({p})"))
}

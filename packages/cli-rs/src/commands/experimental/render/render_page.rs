//! Port of `renderPage` (foundation/render/render-page.mjs) after the page's
//! worker answered: the stylesheets cut to what the page and its script can
//! use, its local assets, its warnings, the embedded source and the notes,
//! and the one HTML file.

use super::css;
use super::file_header::{end_note, header_note, FileFacts};
use super::html_reader::{scan_html, text_runs, Token};
use super::page::{
    base64, decode_attr, escape_html, expand_imports, inline_assets, is_asset_bytes, is_asset_path, is_served_package, regex_replace, resolve_served,
    rerr, sha256_hex, Ctx, Imports, RenderError, Served, Warning, WorkerOut, MAX_ASSET_BYTES, SOURCE_TYPE,
};
use super::script::ROOT_ID;
use crate::discovery::nodepath as np;
use crate::json::{Map, Value};
use indexmap::IndexMap;
use std::collections::HashSet;

/// The light and dark switch every rendered page carries.
const SCHEME_CSS: &str =
    ":root{color-scheme:light dark}:root[data-theme=\"light\"]{color-scheme:light}:root[data-theme=\"dark\"]{color-scheme:dark}";

/// What `renderPage` takes besides the page.
pub struct Options<'a> {
    pub title: Option<&'a str>,
    pub version: Option<&'a str>,
    pub served: Option<&'a Served>,
    pub output: Option<&'a str>,
    pub cwd: &'a str,
    pub cut_font_faces: bool,
    pub keep_class_names: bool,
    /// `markupOnly`: the theme editor's pages, which show each mode
    /// themselves, keep both color schemes.
    pub markup_only: bool,
}

/// `RenderedPage`.
#[derive(Debug, Clone, Default)]
pub struct Rendered {
    pub html: String,
    pub files: Vec<String>,
    pub stylesheets: Vec<String>,
    pub classes: usize,
    pub css_bytes: usize,
    pub markup_bytes: usize,
    pub source_bytes: usize,
    pub images: usize,
    pub warnings: Vec<Warning>,
    pub not_carried: Vec<String>,
    /// The https images fetched, and those not fetched with why.
    pub remote_images: Option<(Vec<String>, Vec<(String, String)>)>,
    pub from_set: Vec<(String, String)>,
    pub logs: Vec<(String, String)>,
    pub script_bytes: Option<usize>,
    pub script_modules: usize,
    pub prop_names: Vec<(crate::commands::doctor::core_props::PropUse, (usize, usize))>,
    pub prop_values: Vec<super::prop_values::PropValue>,
    pub literals: super::remote_literals::Literals,
}

/// `projectOf(dir)`: the nearest folder at or above `dir` with a
/// package.json.
pub fn project_of(dir: &str) -> Option<String> {
    let mut d = dir.to_string();
    loop {
        if np::exists(&np::join2(&d, "package.json")) {
            return Some(d);
        }
        let up = np::dirname(&d);
        if up == d {
            return None;
        }
        d = up;
    }
}

/// `isInside(file, folder)`.
fn is_inside(file: &str, folder: &str) -> bool {
    super::is_inside(file, folder)
}

/// `carryScopeOf(dir, cwd)`: the folder whose modules the page carries.
pub fn carry_scope_of(dir: &str, cwd: &str) -> String {
    if let Some(p) = project_of(dir) {
        return p;
    }
    if dir == cwd || is_inside(dir, cwd) {
        cwd.to_string()
    } else {
        dir.to_string()
    }
}

/// `siteRootOf(dir, scope)`: the folder whose `public/` holds the files a
/// `/` path names.
fn site_root_of(dir: &str, scope: &str) -> String {
    let holds_public = |d: &str| std::fs::metadata(np::join2(d, "public")).map(|m| m.is_dir()).unwrap_or(false);
    let project = project_of(dir);
    if let Some(p) = &project {
        if holds_public(p) {
            return p.clone();
        }
    }
    let mut d = dir.to_string();
    while d == scope || is_inside(&d, scope) {
        if holds_public(&d) {
            return d;
        }
        if d == scope || np::dirname(&d) == d {
            break;
        }
        d = np::dirname(&d);
    }
    project.unwrap_or_else(|| dir.to_string())
}

/// `rootThemeElement(markup)`: the attributes of the outermost element a
/// theme marks.
fn root_theme_element(markup: &str) -> Option<Vec<(String, String)>> {
    for t in scan_html(markup) {
        if let Token::Start { attrs, .. } = t {
            let pairs: Vec<(String, String)> = attrs.into_iter().map(|(n, v, ..)| (n, v)).collect();
            if pairs.iter().any(|(n, _)| n == "data-astryx-theme") {
                return Some(pairs);
            }
        }
    }
    None
}

fn attr_of<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    // A Map keeps the last value of a repeated name.
    attrs.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

/// `rootThemeAttrs(markup)`.
fn root_theme_attrs(markup: &str) -> String {
    let Some(attrs) = root_theme_element(markup) else { return String::new() };
    ["data-astryx-theme", "data-theme"]
        .iter()
        .filter_map(|a| attr_of(&attrs, a).map(|v| format!(" {a}=\"{}\"", escape_html(v).replace('"', "&quot;"))))
        .collect()
}

/// `schemeCssFor(mode)`.
fn scheme_css_for(mode: Option<&str>) -> String {
    match mode {
        Some(m) => format!(":where(:root){{color-scheme:{m};background-color:var(--color-background-body)}}"),
        None => SCHEME_CSS.to_string(),
    }
}

/// `linksOpenNewTabs(markup)`.
pub fn links_open_new_tabs(markup: &str) -> String {
    let link_out = regress::Regex::with_flags(r"^(https?:|mailto:|tel:|\/\/)", "i").unwrap();
    let href_re = regress::Regex::new(r#"\shref="([^"]*)""#).unwrap();
    let target_re = regress::Regex::new(r#"\starget=""#).unwrap();
    let rel_re = regress::Regex::new(r#"\srel="([^"]*)""#).unwrap();
    regex_replace(r"<a\b([^>]*)>", "g", markup, |m, t| {
        let tag = &t[m.range()];
        let attrs = &t[m.group(1).unwrap()];
        let Some(h) = href_re.find(attrs) else { return Ok(tag.to_string()) };
        let href = &attrs[h.group(1).unwrap()];
        if target_re.find(attrs).is_some() || link_out.find(super::html_reader::js_trim(href)).is_none() {
            return Ok(tag.to_string());
        }
        let rel = rel_re.find(attrs);
        let mut rels: Vec<String> = vec![];
        if let Some(r) = &rel {
            for x in attrs[r.group(1).unwrap()].split(super::html_reader::js_space).filter(|s| !s.is_empty()) {
                if !rels.iter().any(|y| y == x) {
                    rels.push(x.to_string());
                }
            }
        }
        for x in ["noopener", "noreferrer"] {
            if !rels.iter().any(|y| y == x) {
                rels.push(x.to_string());
            }
        }
        let attrs_out = match &rel {
            Some(r) => attrs.replacen(&attrs[r.range()], "", 1),
            None => attrs.to_string(),
        };
        Ok(format!("<a{attrs_out} target=\"_blank\" rel=\"{}\">", rels.join(" ")))
    })
    .unwrap_or_else(|_| markup.to_string())
}

/// `withoutAutofocus(markup)`.
pub fn without_autofocus(markup: &str) -> String {
    let b = markup.as_bytes();
    let mut out = String::new();
    let mut at = 0usize;
    for token in scan_html(markup) {
        let Token::Start { attrs, start: tstart, .. } = token else { continue };
        for (name, _, start, end) in attrs {
            if name != "autofocus" {
                continue;
            }
            let mut from = start;
            if b.get(end) != Some(&b'/') {
                while from > tstart && matches!(b[from - 1], b'\t' | b'\n' | 0x0c | b'\r' | b' ') {
                    from -= 1;
                }
            }
            out.push_str(&markup[at..from]);
            at = end;
        }
    }
    if at == 0 {
        markup.to_string()
    } else {
        out.push_str(&markup[at..]);
        out
    }
}

/// `pageOutputWarnings(logs)`.
pub fn page_output_warnings(logs: &[(String, String)]) -> Vec<Warning> {
    logs.iter()
        .take(5)
        .map(|(level, text)| {
            let first = text.split('\n').next().unwrap_or("");
            Warning { code: "page-output", message: format!("The page printed while rendering ({level}): {}", crate::text::js_slice(first, 0, 200)) }
        })
        .collect()
}

/// `installedVersion(name, dir, setDirs)`.
fn installed_version(name: &str, dir: &str, set_dirs: &[(String, String)]) -> Option<String> {
    let package_dir = set_dirs
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, d)| d.clone())
        .or_else(|| crate::discovery::paths::find_node_modules_package(dir, name).map(|(p, _)| p))?;
    let pkg = np::read_json(&np::join2(&package_dir, "package.json"))?;
    if pkg.get("name").and_then(|v| v.as_str()) == Some(name) {
        pkg.get("version").and_then(|v| v.as_str()).map(String::from)
    } else {
        None
    }
}

/// `coreClassNamer(entry, served)`: Core's `stableClassName`, applied to
/// each name, or `None` when Core's naming module does not load.
fn core_class_names(entry: &str, served: Option<&Served>, names: &[String]) -> Option<Vec<String>> {
    let file = resolve_served("@astryxdesign/core/naming", entry, served)?;
    crate::js::live::with_live(|s| {
        let ns = s.import(std::path::Path::new(&file), &crate::js::ImportOptions::default()).ok()?;
        let f = s.get(&ns, "stableClassName");
        if !f.as_object().map_or(false, |o| o.is_callable()) {
            return None;
        }
        let mut out = Vec::with_capacity(names.len());
        for n in names {
            let v = s.call(&f, &[boa_engine::JsValue::from(boa_engine::JsString::from(n.as_str()))]).ok()?;
            let text = v.to_string(s.ctx()).ok()?.to_std_string_escaped();
            out.push(text);
        }
        Some(out)
    })
}

/// `sha256(bytes)` of `asParsed(text)`: line ends as an HTML parser reads them.
fn parsed_sha(text: &str) -> String {
    sha256_hex(text.replace("\r\n", "\n").replace('\r', "\n").as_bytes())
}

/// `formatFor(files)` (source-block.mjs): the render format a set of
/// embedded files needs.
pub fn format_for(files: &[(String, Vec<u8>)]) -> u32 {
    if imports_typescript_by_js_name(files) {
        return 3;
    }
    if files.iter().skip(1).any(|(p, _)| format1_refuses(p)) {
        2
    } else {
        1
    }
}

fn format1_refuses(p: &str) -> bool {
    let name = &p[p.rfind('/').map_or(0, |i| i + 1)..];
    let t = |re: &str| regress::Regex::with_flags(re, "i").unwrap().find(name).is_some();
    t(r"\.(?:mts|cts|cjs)$")
        || (t(r"\.jsonc?$")
            && t(r"^(package|package-lock|composer|deno|turbo|vercel|nx|lerna|app|bower|now|netlify|firebase|renovate|project|workspace|angular|biome|components)\.jsonc?$|config|(^|[._-])rc\.jsonc?$|(^|[._-])lock\.jsonc?$"))
        || t(r"(^|\.)config\.[cm]?[jt]sx?$|^[a-z0-9-]+rc\.[cm]?[jt]s$")
}

fn imports_typescript_by_js_name(files: &[(String, Vec<u8>)]) -> bool {
    let paths: HashSet<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    let module = regress::Regex::with_flags(r"\.[cm]?[jt]sx?$", "i").unwrap();
    for (p, bytes) in files {
        if module.find(p).is_none() {
            continue;
        }
        let dir = super::reverse::posix_normalize(&np::dirname(p));
        let (imports, _) = super::reverse::scan_module(&String::from_utf8_lossy(bytes), p);
        for spec in imports {
            let raw = spec.split('?').next().unwrap_or("");
            if !raw.starts_with('.') {
                continue;
            }
            let named = super::reverse::posix_normalize(&format!("{dir}/{raw}"));
            if paths.contains(named.as_str()) {
                continue;
            }
            if super::ts_paths::typescript_sources_of(&named).iter().any(|s| paths.contains(s.as_str())) {
                return true;
            }
        }
    }
    false
}

/// `sourceBlock(entry, files, record)`.
fn source_block(entry: &str, files: &[(String, Vec<u8>)], record: Option<Map<String, Value>>) -> String {
    let mut payload = Map::new();
    payload.insert("version".into(), Value::from(format_for(files)));
    payload.insert("entry".into(), Value::String(entry.into()));
    let record = record.unwrap_or_default();
    for key in ["cli", "page", "title", "packages", "aliases", "notCarried", "publicDir"] {
        if let Some(v) = record.get(key) {
            payload.insert(key.into(), v.clone());
        }
    }
    payload.insert(
        "files".into(),
        Value::Array(
            files
                .iter()
                .map(|(p, b)| {
                    let mut m = Map::new();
                    m.insert("path".into(), Value::String(p.clone()));
                    m.insert("sha256".into(), Value::String(sha256_hex(b)));
                    m.insert("base64".into(), Value::String(base64(b)));
                    Value::Object(m)
                })
                .collect(),
        ),
    );
    if let Some(v) = record.get("markup") {
        payload.insert("markup".into(), v.clone());
    }
    let json = crate::json::stringify(&Value::Object(payload), 0).replace('<', "\\u003c").replace('>', "\\u003e").replace('&', "\\u0026");
    format!("<script type=\"{SOURCE_TYPE}\">{json}</script>")
}

/// `embeddedLoads(markup)`'s tags whose loads a sandboxed page cannot reach.
fn embedded_loads(markup: &str) -> Vec<(String, String)> {
    let not_a_load = regress::Regex::with_flags(r"^(data:|blob:|#|about:|mailto:|tel:|javascript:)", "i").unwrap();
    let fetching = ["stylesheet", "icon", "apple-touch-icon", "manifest", "preload", "prefetch", "modulepreload", "preconnect", "dns-prefetch", "prerender", "mask-icon"];
    let mut loads: Vec<(String, String)> = vec![];
    let mut add = |tag: &str, r: &str| {
        if r.is_empty() || not_a_load.find(super::html_reader::js_trim(r)).is_some() {
            return;
        }
        if !loads.iter().any(|(t, x)| t == tag && x == r) {
            loads.push((tag.to_string(), r.to_string()));
        }
    };
    for token in scan_html(markup) {
        let Token::Start { tag, attrs, .. } = token else { continue };
        let get = |n: &str| attrs.iter().rev().find(|(a, ..)| a == n).map(|(_, v, ..)| decode_attr(v));
        match tag.as_str() {
            "link" => {
                let rels = get("rel").unwrap_or_default().to_lowercase();
                if rels.split(super::html_reader::js_space).any(|r| fetching.contains(&r)) {
                    add("link", &get("href").unwrap_or_default());
                }
            }
            "iframe" | "embed" => add(&tag, &get("src").unwrap_or_default()),
            "object" => add(&tag, &get("data").unwrap_or_default()),
            "image" | "use" | "feimage" => add(&tag, &get("href").or_else(|| get("xlink:href")).unwrap_or_default()),
            _ => {}
        }
    }
    loads
}

/// `renderPage(entry, options)` after the worker answered.
pub fn render_page(entry: &str, o: &Options, message: WorkerOut) -> Result<Rendered, RenderError> {
    let dir = np::dirname(entry);
    let root = project_of(&dir).unwrap_or_else(|| dir.clone());
    let scope = carry_scope_of(&dir, o.cwd);
    let site = site_root_of(&dir, &scope);
    let served = o.served;
    let mut warnings: Vec<Warning> = vec![];
    let mut markup = without_autofocus(&links_open_new_tabs(&message.markup));

    let mut sheets: Vec<String> = vec![];
    let mut sheet_text: Vec<String> = vec![];
    let mut sheet_files: Vec<String> = vec![];
    let mut sheet_is_astryx: Vec<bool> = vec![];
    let add_sheet = |spec: &str, sheets: &mut Vec<String>, text: &mut Vec<String>, files: &mut Vec<String>, astryx: &mut Vec<bool>| -> bool {
        let Some(file) = resolve_served(spec, entry, served) else { return false };
        let Ok(t) = std::fs::read_to_string(&file) else { return false };
        sheets.push(spec.to_string());
        text.push(t);
        files.push(file);
        astryx.push(true);
        true
    };
    let has_core = add_sheet("@astryxdesign/core/reset.css", &mut sheets, &mut sheet_text, &mut sheet_files, &mut sheet_is_astryx);
    if has_core {
        add_sheet("@astryxdesign/core/astryx.css", &mut sheets, &mut sheet_text, &mut sheet_files, &mut sheet_is_astryx);
    }
    let mut script_sheets: Vec<String> = vec![];
    let mut script_names_astryx = false;
    // The package stylesheets the page imports itself, such as a theme's.
    let mut theme_sheets: Vec<super::color_mode::ThemeSheet> = vec![];
    for (spec, from) in &message.package_css {
        let file = resolve_served(spec, from, served);
        match &file {
            Some(f) => script_sheets.push(f.clone()),
            None if spec.starts_with("@astryxdesign/") => script_names_astryx = true,
            None => {}
        }
        if sheets.contains(spec) {
            continue;
        }
        match file.and_then(|f| std::fs::read_to_string(&f).ok().map(|t| (f, t))) {
            Some((f, t)) => {
                sheets.push(spec.clone());
                theme_sheets.push(super::color_mode::ThemeSheet { file: f.clone(), css: t.clone(), pkg: Some(super::color_mode::spec_package_of(spec)), from: Some(from.clone()) });
                sheet_text.push(t);
                sheet_files.push(f);
                sheet_is_astryx.push(spec.starts_with("@astryxdesign/"));
            }
            None => warnings.push(Warning {
                code: "missing-asset",
                message: format!("The page imports the stylesheet {spec}, which could not be found, so its styles are missing."),
            }),
        }
    }
    for pkg in &message.packages {
        if let Some(name) = pkg.strip_prefix("@astryxdesign/") {
            if name != "core" && !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
                add_sheet(&format!("{pkg}/{name}.css"), &mut sheets, &mut sheet_text, &mut sheet_files, &mut sheet_is_astryx);
            }
        }
    }
    if !has_core {
        warnings.push(Warning {
            code: "no-astryx-styles",
            message: if served.is_some() {
                "@astryxdesign/core is not installed where the page is, and the CLI runs without one, so the page has no Astryx styles; install it, or render from inside the project.".into()
            } else {
                "@astryxdesign/core is not installed where the page is, so the page has no Astryx styles; install it, or render from inside the project.".into()
            },
        });
    }
    // A page that uses nothing from Astryx is not what the command makes.
    let own_sheets: Vec<String> = message.imported_css.iter().map(|(f, _)| f.clone()).collect();
    let mut reach: Vec<String> = own_sheets.clone();
    reach.extend(script_sheets.iter().cloned());
    if message.astryx == Some(false) && !script_names_astryx && !reaches_astryx_sheet(&reach, served) {
        return Err(rerr(
            "ERR_RENDER_NOT_ASTRYX",
            format!(
                "{} uses no Astryx components or styles; `astryx experimental export` only writes pages built with Astryx. Don't add Astryx to this app to export it: share the page with the app's own build instead (for a Vite app, a single-file build); nothing was written.",
                np::basename(entry)
            ),
        ));
    }

    let mut ctx = super::assets::AssetCtx {
        dir: dir.clone(),
        page_dir: dir.clone(),
        root: site.clone(),
        warnings,
        counted: vec![],
        local_assets: vec![],
        leave_large_style_assets: false,
        rewrites: indexmap::IndexMap::new(),
        carried: Some(indexmap::IndexMap::new()),
        srcsets: vec![],
        remote: None,
    };
    // The https images the page names, fetched once so the file carries
    // them; the markup's and the page's own CSS's are asked for together.
    let mut remote = super::remote::RemoteImages::new();
    let mut first = super::assets::remote_refs_in(&markup, super::assets::Kind::Html, &dir, &site);
    if !message.css.is_empty() {
        first.extend(super::assets::remote_refs_in(&message.css, super::assets::Kind::Css, &dir, &site));
    }
    if message.script.is_some() {
        first.extend(message.literals.remote.iter().cloned());
    }
    remote.get(&first);
    ctx.remote = Some(remote.results.clone());
    markup = super::assets::inline_assets(&markup, super::assets::Kind::Html, &mut ctx)?;
    markup = regex_replace(r#"<link rel="preload"[^>]*\/?>"#, "g", &markup, |_, _| Ok(String::new()))?;
    if regress::Regex::with_flags(r"<script\b", "i").unwrap().find(&markup).is_some() {
        ctx.warnings.push(Warning {
            code: "page-script",
            message: "The page renders a <script> element. A sandboxed viewer blocks it, and anywhere else it runs when the file is opened; remove it from the page.".into(),
        });
    }
    for (tag, r) in embedded_loads(&markup) {
        ctx.warnings.push(Warning {
            code: "remote-asset",
            message: format!("The page renders a <{tag}> that loads {r}, which a sandboxed page cannot reach and which loads from outside the file; remove it from the page."),
        });
    }
    // https images the page's files name as literals that the first paint
    // may not show: the script draws them from the same carried data.
    if message.script.is_some() {
        let literals = &message.literals;
        remote.get(&literals.remote);
        ctx.remote = Some(remote.results.clone());
        for url in &literals.remote {
            let Some(super::assets::Fetched::Failed { reason, answered }) = remote.results.get(url) else { continue };
            // An address that counts only by a name can be an API's or a
            // player's: one whose server answers with another type is listed
            // with no warning.
            let named_only = literals.named_only.contains(url) && !literals.placed.contains(url);
            if *answered && named_only {
                continue;
            }
            let key = format!("remote:{url}");
            if ctx.counted.contains(&key) {
                continue;
            }
            ctx.counted.push(key);
            ctx.warnings.push(Warning {
                code: "remote-asset",
                message: format!("{url}, which the page's code names as an image, is loaded from the network when the script draws it, which a sandboxed page cannot reach; save it beside the page and import it instead. The render could not fetch it: {reason}."),
            });
        }
    }
    let mut built_named: Vec<String> = vec![];
    for (text, file, line) in &message.literals.built {
        let where_ = format!("{}:{line}", np::relative(&dir, file));
        let key = format!("{where_} {text}");
        if built_named.contains(&key) {
            continue;
        }
        built_named.push(key);
        ctx.warnings.push(Warning {
            code: "remote-asset",
            message: format!("{text} ({where_}) builds an image address in code, so the render cannot carry it: the file asks the network for it when the script draws it. Write the address whole, or save the image beside the page and import it."),
        });
    }
    let used_list = css::classes_in(&markup);
    let used: HashSet<String> = used_list.iter().cloned().collect();
    let script = message.script.clone();
    let script_is_module = script.is_some() && message.script_is_module;
    // The rules every class name the script holds needs stay too, and the
    // class Core's naming module makes from each name.
    let tokens: Vec<String> = match &script {
        Some(s) => regress::Regex::new(r"[A-Za-z_][\w-]*").unwrap().find_iter(s).map(|m| s[m.range()].to_string()).collect(),
        None => vec![],
    };
    let mut kept: HashSet<String> = used.clone();
    if script.is_some() {
        let mut distinct: Vec<String> = vec![];
        let mut seen: HashSet<&str> = HashSet::new();
        for t in &tokens {
            if seen.insert(t.as_str()) {
                distinct.push(t.clone());
            }
        }
        kept.extend(distinct.iter().cloned());
        if let Some(named) = core_class_names(entry, served, &distinct) {
            kept.extend(named);
        }
    }
    // A page that draws elements in a state (hovered, focused, pressed)
    // marks them; its stylesheet then applies those states' rules to them
    // too.
    let states = markup.contains(" data-astryx-state=\"");
    let layer_order = sheet_text.iter().map(|t| css::layer_order_of(t)).find(|s| !s.is_empty()).unwrap_or_default();
    let mut css_out = layer_order;
    let mut package_classes: HashSet<String> = HashSet::new();
    let mut imp = Imports { carried: vec![], included: sheet_files.clone(), package_sheets: vec![] };
    let mut parts: Vec<(String, String)> = vec![];
    let all: Vec<(String, String, bool)> = sheet_files
        .iter()
        .cloned()
        .zip(sheet_text.iter().cloned())
        .zip(sheet_is_astryx.iter().cloned())
        .map(|((f, t), a)| (f, t, a))
        .chain(message.imported_css.iter().map(|(f, t)| (f.clone(), t.clone(), false)))
        .collect();
    let class_re = regress::Regex::new(r"\.(-?[_a-zA-Z][\w-]*)").unwrap();
    for (file, text, astryx) in &all {
        let own = expand_imports(file, text, &mut imp, &mut ctx.warnings, served, &mut vec![file.clone()])?;
        let cut = css::cut_css_with(&own, &kept, states).map_err(|reason| rerr("ERR_RENDER_COMPILE", format!("{} is not valid CSS: {reason}", np::relative(&dir, file))))?;
        if *astryx {
            for m in class_re.find_iter(&cut) {
                package_classes.insert(cut[m.group(1).unwrap()].to_string());
            }
        }
        parts.push((file.clone(), cut));
    }
    // The font faces the page draws with are known from the whole
    // stylesheet, the markup and the script.
    let whole_sheet = parts.iter().map(|(_, c)| c.as_str()).chain(std::iter::once(message.css.as_str())).collect::<Vec<_>>().join("\n");
    let drawn_text = format!("{markup}{}", script.as_deref().unwrap_or(""));
    for (file, cut) in &parts {
        let text = if o.cut_font_faces {
            super::css::cut_font_faces(cut, &drawn_text, &whole_sheet).map_err(|reason| rerr("ERR_RENDER_COMPILE", format!("{} is not valid CSS: {reason}", np::relative(&dir, file))))?
        } else {
            cut.clone()
        };
        let saved = std::mem::replace(&mut ctx.dir, np::dirname(file));
        remote.get(&super::assets::remote_refs_in(&text, super::assets::Kind::Css, &ctx.dir, &ctx.root));
        ctx.remote = Some(remote.results.clone());
        let inlined = super::assets::inline_assets(&text, super::assets::Kind::Css, &mut ctx);
        ctx.dir = saved;
        css_out.push_str(&inlined.map_err(|e| e)?);
    }
    for spec in &imp.package_sheets {
        if !sheets.contains(spec) {
            sheets.push(spec.clone());
        }
    }
    if !message.css.is_empty() {
        css_out.push_str(&super::assets::inline_assets(&message.css, super::assets::Kind::Css, &mut ctx)?);
    }
    css_out = regex_replace(r"<\/style", "gi", &css_out, |_, _| Ok("<\\/style".into()))?;

    // A component that dropped the text it was given.
    let plain = {
        let no_tags = regex_replace(r"<[^>]*>", "g", &markup, |_, _| Ok(" ".into()))?;
        let s = no_tags.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"");
        let s = regex_replace("&#x27;|&#39;", "g", &s, |_, _| Ok("'".into()))?.replace("&nbsp;", " ");
        super::html_reader::collapse_space(&s)
    };
    for t in &message.texts {
        if t.hidden || crate::text::js_len(&t.text) < 2 || plain.contains(&t.text) {
            continue;
        }
        let around: Vec<&String> = message.fn_texts.iter().find(|(k, _)| *k == t.fn_key).map(|(_, v)| v.iter().filter(|x| **x != t.text).collect()).unwrap_or_default();
        if !around.iter().any(|x| plain.contains(x.as_str())) {
            continue;
        }
        let shown = if crate::text::js_len(&t.text) > 60 { format!("{}...", crate::text::js_slice(&t.text, 0, 57)) } else { t.text.clone() };
        ctx.warnings.push(Warning {
            code: "dropped-children",
            message: format!("<{}> on line {} did not render the text \"{shown}\" it was given; it takes that text through a prop (often label=), so check its props.", t.component, t.line),
        });
    }
    let mut screen: Vec<String> = vec![];
    for q in &message.screen_queries {
        if !screen.contains(q) {
            screen.push(q.clone());
        }
    }
    if !screen.is_empty() {
        let calls = screen.join(", ");
        ctx.warnings.push(Warning {
            code: "screen-query",
            message: if script.is_some() {
                format!("The page asks {calls} in JavaScript: this file paints the server answer first and asks again when its script runs, and a viewer that blocks scripts keeps the server answer. To fit every screen from the first paint, fold the layout with CSS: Grid columns={{{{minWidth}}}}, or a StyleX @media or @container style.")
            } else {
                format!("The page asks {calls} in JavaScript, which this file never runs: readers on every screen get its server answer, so fold the layout with CSS: Grid columns={{{{minWidth}}}}, or a StyleX @media or @container style.")
            },
        });
    }
    let count = |re: &str| regress::Regex::new(re).unwrap().find_iter(&markup).count();
    let blank = count(r#"<div class="recharts-responsive-container[" ][^>]*><div[^>]*><\/div><\/div>"#)
        + count(r#"<div\b[^>]*\bclass="recharts-wrapper"[^>]*><\/div>"#)
        + message.charts_failed;
    if blank > 0 {
        let one = blank == 1;
        let what = if one { "A chart".to_string() } else { format!("{blank} charts") };
        ctx.warnings.push(Warning {
            code: "chart-size",
            message: if script.is_some() {
                format!(
                    "{what} could not be drawn without a browser, so the file paints {} empty and its script draws {} when it runs; a viewer that blocks scripts keeps {} empty. The render draws a chart into the markup only when a module of the page (not an installed package) imports the chart, and its ResponsiveContainer, from recharts by name (`import {{LineChart}} from 'recharts'`).",
                    if one { "it" } else { "them" },
                    if one { "it" } else { "them" },
                    if one { "it" } else { "them" }
                )
            } else {
                format!(
                    "{what} could not be drawn without a browser, so {} empty here: the render draws a chart only when a module of the page (not an installed package) imports the chart, and its ResponsiveContainer, from recharts by name (`import {{LineChart}} from 'recharts'`).",
                    if one { "it is" } else { "they are" }
                )
            },
        });
    }
    if let Some(alone) = &message.charts_alone {
        let why = match alone.as_str() {
            "changed" => "The page changed its charts once its effects ran (their data or props, or which charts it shows)",
            "rerendered" => "A component that makes a chart rendered again once the page's effects ran",
            _ => "The page could not be drawn again without a browser",
        };
        ctx.warnings.push(Warning {
            code: "chart-size",
            message: if script.is_some() {
                format!("{why}, so each chart was drawn by itself for the first paint, as the first render gave it: until the file's script draws the page again, a custom tick, label or shape in a chart sees React context defaults, not the values the page provides.")
            } else {
                format!("{why}, so each chart was drawn by itself, as the first render gave it: a custom tick, label or shape in a chart sees React context defaults, not the values the page provides.")
            },
        });
    }
    for s in &message.skipped_css {
        ctx.warnings.push(Warning {
            code: "missing-asset",
            message: format!("The page imports {s}, a Sass or Less stylesheet, which a render does not compile, so its styles are missing."),
        });
    }
    ctx.warnings.extend(page_output_warnings(&message.logs));

    let mut files: Vec<String> = if message.files.is_empty() { vec![entry.to_string()] } else { message.files.clone() };
    if !files.iter().any(|f| f == entry) {
        files.insert(0, entry.to_string());
    }
    let mut uncarried: Vec<String> = message.uncarried.clone();
    for sheet in &imp.carried {
        if np::relative(&scope, sheet).split('/').any(|s| s == "node_modules") {
            continue;
        }
        if !is_inside(sheet, &scope) {
            if !uncarried.contains(sheet) {
                uncarried.push(sheet.clone());
            }
            continue;
        }
        if !files.contains(sheet) {
            files.push(sheet.clone());
        }
    }
    let mut not_carried_set: Vec<String> = vec![];
    let local_assets = ctx.local_assets.clone();
    for asset in local_assets {
        carry_asset(&asset, "shown inline", &scope, &dir, &mut files, &mut uncarried, &mut not_carried_set, &mut ctx.warnings);
    }
    // The page's files are relative to the folder that holds every file.
    let mut base = dir.clone();
    for f in &files {
        while !is_inside(f, &base) {
            let up = np::dirname(&base);
            if up == base || super::embedded_path_problem(&np::relative(&up, entry), true).is_some() {
                break;
            }
            base = up;
        }
    }
    let mut ordered = vec![entry.to_string()];
    ordered.extend(files.iter().filter(|f| *f != entry).cloned());
    let mut embedded: Vec<(String, Vec<u8>)> = vec![];
    let mut carried_at: Vec<(String, String)> = vec![];
    let mut left_out: Vec<String> = vec![];
    for f in &ordered {
        let rel = np::relative(&base, f);
        let problem = if f == entry { None } else { super::embedded_path_problem(&rel, false) };
        if problem.is_some() {
            left_out.push(rel.clone());
            ctx.warnings.push(Warning {
                code: "not-embedded",
                message: format!("{rel} is not carried in the file (a rendered page carries the page and the local modules, stylesheets, JSON files and images it imports, but never project or tool configuration, or a file a test, story or benchmark runner would run), so experimental import cannot give it back."),
            });
            continue;
        }
        carried_at.push((np::resolve(&[f]), rel.clone()));
        embedded.push((rel, std::fs::read(f).unwrap_or_default()));
    }
    for asset in &not_carried_set {
        left_out.push(np::relative(&base, asset));
    }
    let in_project = project_of(&dir).is_some();
    for f in &uncarried {
        if files.contains(f) {
            continue;
        }
        let rel = np::relative(&base, f);
        if left_out.contains(&rel) {
            continue;
        }
        left_out.push(rel.clone());
        let lower = f.to_lowercase();
        if lower.ends_with(".scss") || lower.ends_with(".sass") || lower.ends_with(".less") {
            continue;
        }
        ctx.warnings.push(Warning {
            code: "not-embedded",
            message: if in_project {
                format!("{rel} is not carried: it is outside the project's folder, which a render carries from, and experimental import writes nothing outside it. The page shows it, but experimental import cannot give it back. Move it inside the project's folder.")
            } else {
                format!("{rel} is not carried: it is outside the folder the render carries from, and experimental import writes nothing outside it. The page shows it, but experimental import cannot give it back. Render from a folder that holds it, or move it into the page's folder.")
            },
        });
    }
    let heading = regress::Regex::with_flags(r"<h1\b[^>]*>([\s\S]*?)<\/h1>", "i").unwrap().find(&markup).map(|m| {
        let inner = markup[m.group(1).unwrap()].to_string();
        let stripped = regex_replace(r"<[^>]*>", "g", &inner, |_, _| Ok(String::new())).unwrap_or_default();
        super::html_reader::js_trim(&stripped).to_string()
    });
    let title = match o.title {
        Some(t) => t.to_string(),
        None => match heading.filter(|h| !h.is_empty()) {
            Some(h) => decode_attr(&h),
            None => {
                let b = np::basename(entry);
                match b.rfind('.') {
                    Some(i) => b[..i].to_string(),
                    None => b,
                }
            }
        },
    };
    let generator = format!("<meta name=\"generator\" content=\"Astryx{}\">", o.version.map(|v| format!(" {}", escape_html(v))).unwrap_or_default());
    // A written file shows the theme's one mode; the theme's stylesheet may
    // come through the page's own CSS, by an `@import` the file inlines.
    let mut mode_input = theme_sheets.clone();
    mode_input.extend(message.imported_css.iter().map(|(f, t)| super::color_mode::ThemeSheet { file: f.clone(), css: t.clone(), pkg: None, from: None }));
    let mode_sheets = super::color_mode::sheets_with_imports(&mode_input, served);
    let theme_name = root_theme_element(&markup).and_then(|a| attr_of(&a, "data-astryx-theme").map(String::from));
    let mode: Option<&str> = if o.markup_only { None } else { super::color_mode::one_color_mode_of(
        theme_name.as_deref(),
        super::color_mode::root_theme_color_modes(theme_name.as_deref(), &mode_sheets, served),
        &mode_sheets.iter().map(|s| s.css.clone()).collect::<Vec<_>>(),
    ) };
    let draws_charts = markup.contains("class=\"recharts-responsive-container\"");
    if script.is_some() && !o.keep_class_names {
        let token_set: HashSet<String> = tokens.iter().cloned().collect();
        let (m, c) = super::class_alias::alias_classes(&markup, &css_out, &package_classes, &token_set);
        markup = m;
        css_out = c;
    }
    let style = format!(
        "<style>{}{}{}{css_out}</style>",
        scheme_css_for(mode),
        if script.is_some() { format!("#{ROOT_ID}{{display:contents}}") } else { String::new() },
        if draws_charts { super::charts::CHART_CSS } else { "" }
    );
    let body = if script.is_some() { format!("<div id=\"{ROOT_ID}\">{markup}</div>") } else { markup.clone() };
    let carried_sha: HashSet<String> = embedded.iter().map(|(_, b)| sha256_hex(b)).collect();
    let mut image_bytes: Vec<(String, Vec<u8>)> = vec![];
    for f in &files {
        if !is_asset_path(f) {
            continue;
        }
        if let Ok(bytes) = std::fs::read(f) {
            image_bytes.push((sha256_hex(&bytes), bytes));
        }
    }
    // The script draws the page again with the paths the page wrote: a
    // local path becomes its data, read from the first paint where it
    // carries it.
    let carried_marks = ctx.carried.clone().unwrap_or_default();
    let local = super::carry_script::local_rewrites(&ctx.rewrites);
    let mut sinks: Vec<(String, String)> = vec![];
    let mut reads: Vec<super::carry_script::Read> = vec![];
    let listed = super::carry_script::listed_candidates(&carried_marks, &ctx.srcsets, &ctx.rewrites);
    for (url, fetched) in ctx.remote.iter().flatten() {
        let super::assets::Fetched::Uri(uri) = fetched else { continue };
        match super::carry_script::first_paint_read(url, &carried_marks, &listed) {
            Some(read) => reads.push(read),
            None => sinks.push((url.clone(), uri.clone())),
        }
    }
    let drawn = script.as_ref().map(|s| {
        let mut text = super::carry_script::with_carried_paths(s, &local, &carried_marks, &ctx.srcsets, &ctx.rewrites, script_is_module);
        let prelude_text = super::carry_script::carried_prelude();
        let mut prelude = if reads.is_empty() { String::new() } else { prelude_text.clone() };
        if let Some(rest) = text.strip_prefix(prelude_text.as_str()) {
            prelude = prelude_text.clone();
            text = rest.to_string();
        }
        let sink_text = if sinks.len() + reads.len() > 0 { super::carry_script::image_sinks(&sinks, &reads) } else { String::new() };
        format!("{prelude}{sink_text}{text}")
    });
    let page_script = drawn.as_ref().map(|s| {
        with_uncarried_images(s, &carried_sha, |sha, prefix| image_bytes.iter().find(|(h, _)| h == sha).map(|(_, b)| format!("{prefix},{}", base64(b))))
    });
    let script_tag = match &page_script {
        Some(p) if !p.is_empty() => format!("<script{}>{p}</script>\n", if script_is_module { " type=\"module\"" } else { "" }),
        _ => String::new(),
    };
    let block;
    let html;
    if let Some(output) = o.output {
        let set_dirs = &message.from_set;
        let mut names: Vec<String> = message.packages.clone();
        for (n, _) in set_dirs {
            if !names.contains(n) {
                names.push(n.clone());
            }
        }
        for n in ["react", "react-dom"] {
            if !names.iter().any(|x| x == n) {
                names.push(n.into());
            }
        }
        if has_core && !names.iter().any(|x| x == "@astryxdesign/core") {
            names.push("@astryxdesign/core".into());
        }
        names.sort_by(|a, b| crate::text::code_unit_cmp(a, b));
        let mut packages: IndexMap<String, String> = IndexMap::new();
        for name in &names {
            if name.starts_with("node:") || super::script::BUILTIN_MODULES.contains(&name.as_str()) {
                continue;
            }
            if let Some(v) = installed_version(name, &dir, set_dirs) {
                packages.insert(name.clone(), v);
            }
        }
        let file = np::basename(output);
        let stem = match file.rfind('.') {
            Some(i) => file[..i].to_string(),
            None => file.clone(),
        };
        let first = embedded.first().map(|(p, _)| p.clone()).unwrap_or_default();
        let format = format_for(&embedded);
        let page_path = if project_of(&dir).is_some() { np::relative(&root, entry) } else { first.clone() };
        let facts = FileFacts {
            cli: o.version.map(String::from),
            format,
            file: file.clone(),
            page: page_path.clone(),
            restored: format!("{stem}-restored/{first}"),
            files: embedded.iter().map(|(p, _)| p.clone()).collect(),
            not_carried: left_out.clone(),
            packages: packages.clone(),
            install: packages.iter().filter(|(n, _)| !is_served_package(n, &[])).map(|(n, v)| format!("{n}@{v}")).collect(),
            title: o.title.map(String::from),
        };
        let mut record = Map::new();
        if let Some(v) = o.version {
            record.insert("cli".into(), Value::String(v.into()));
        }
        record.insert("page".into(), Value::String(page_path));
        if let Some(t) = o.title {
            record.insert("title".into(), Value::String(t.into()));
        }
        let mut pk = Map::new();
        for (n, v) in &packages {
            pk.insert(n.clone(), Value::String(v.clone()));
        }
        record.insert("packages".into(), Value::Object(pk));
        // The carried file each path-alias import names, so a reverse in a
        // project without the alias still finds it.
        let mut alias_imports = message.alias_imports.clone();
        alias_imports.sort_by(|a, b| crate::text::code_unit_cmp(&a.0, &b.0));
        let mut aliases = Map::new();
        for (spec, named) in &alias_imports {
            let Some((_, rel)) = carried_at.iter().find(|(abs, _)| *abs == np::resolve(&[named])) else { continue };
            if super::reverse::alias_only(spec) {
                aliases.insert(spec.clone(), Value::String(rel.clone()));
            }
        }
        if !aliases.is_empty() {
            record.insert("aliases".into(), Value::Object(aliases));
        }
        if !left_out.is_empty() {
            record.insert("notCarried".into(), Value::Array(left_out.iter().cloned().map(Value::String).collect()));
        }
        // The public/ folder the render read `/` paths from, when the file
        // carries files from it.
        let public_rel = np::relative(&base, &np::join2(&site, "public"));
        if !public_rel.is_empty() && !public_rel.starts_with("..") && !np::is_absolute(&public_rel) && embedded.iter().any(|(p, _)| p.starts_with(&format!("{public_rel}/"))) {
            record.insert("publicDir".into(), Value::String(public_rel));
        }
        let mut text = Map::new();
        text.insert("title".into(), Value::String(title.clone()));
        text.insert("runs".into(), Value::Array(text_runs(&body).into_iter().map(Value::String).collect()));
        let mut m = Map::new();
        m.insert("sha256".into(), Value::String(parsed_sha(&body)));
        m.insert("style".into(), Value::String(parsed_sha(&style)));
        m.insert("text".into(), Value::String(base64(crate::json::stringify(&Value::Object(text), 0).as_bytes())));
        record.insert("markup".into(), Value::Object(m));
        block = source_block(&np::basename(entry), &embedded, Some(record));
        html = format!(
            "<!doctype html><html lang=\"en\"{}><head><meta charset=\"utf-8\">{generator}\n{}\n<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"color-scheme\" content=\"{}\"><title>{}</title>{style}</head><body>{body}{block}\n{}\n{script_tag}</body></html>\n",
            root_theme_attrs(&markup),
            header_note(&facts),
            mode.unwrap_or("light dark"),
            escape_html(&title),
            end_note(o.version, format, &file)
        );
    } else {
        block = source_block(&np::basename(entry), &embedded, None);
        html = format!(
            "<!doctype html><html lang=\"en\"{}><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"color-scheme\" content=\"{}\">{generator}<title>{}</title>{style}</head><body>{body}{block}{script_tag}</body></html>\n",
            root_theme_attrs(&markup),
            mode.unwrap_or("light dark"),
            escape_html(&title)
        );
    }
    let mut images: Vec<String> = ctx.counted.iter().filter_map(|k| k.strip_prefix("file:").map(String::from)).collect();
    for a in &message.assets {
        if !images.contains(a) {
            images.push(a.clone());
        }
    }
    images.dedup();
    let images_count = images.iter().collect::<HashSet<_>>().len();
    Ok(Rendered {
        html,
        files: embedded.iter().map(|(p, _)| p.clone()).collect(),
        stylesheets: sheets,
        classes: used.len(),
        css_bytes: css_out.len(),
        markup_bytes: markup.len(),
        source_bytes: block.len(),
        images: images_count,
        warnings: ctx.warnings,
        not_carried: left_out,
        from_set: message.from_set.clone(),
        logs: message.logs.clone(),
        script_bytes: page_script.as_ref().filter(|p| !p.is_empty()).map(|p| p.len()),
        script_modules: message.script_modules,
        prop_names: message.prop_names.clone(),
        prop_values: message.prop_values.clone(),
        literals: message.literals.clone(),
        remote_images: Some(remote.summary()).filter(|(f, x)| f.len() + x.len() > 0),
    })
}

/// The `carryAsset` step: carry an image, font or media file of the
/// project's own when its bytes are a known format.
#[allow(clippy::too_many_arguments)]
fn carry_asset(asset: &str, how: &str, scope: &str, dir: &str, files: &mut Vec<String>, uncarried: &mut Vec<String>, not_carried: &mut Vec<String>, warnings: &mut Vec<Warning>) {
    if np::relative(scope, asset).split('/').any(|s| s == "node_modules") {
        return;
    }
    if !is_inside(asset, scope) {
        let is_file = std::fs::metadata(asset).map(|m| m.is_file()).unwrap_or(false);
        if is_file && !uncarried.iter().any(|u| u == asset) {
            uncarried.push(asset.to_string());
        }
        return;
    }
    if files.iter().any(|f| f == asset) || not_carried.iter().any(|f| f == asset) {
        return;
    }
    let mut leave_out = |why: String| {
        not_carried.push(asset.to_string());
        warnings.push(Warning {
            code: "not-embedded",
            message: format!("{} is {how} but not carried in the file: {why}, so experimental import cannot give it back.", np::relative(dir, asset)),
        });
    };
    match std::fs::metadata(asset) {
        Ok(m) if m.len() > MAX_ASSET_BYTES => {
            leave_out(format!("it is larger than {} MB, the most a rendered page carries of one file", MAX_ASSET_BYTES / 1048576));
            return;
        }
        Ok(_) => {}
        Err(_) => {
            leave_out("it cannot be read (an error from the file system)".into());
            return;
        }
    }
    let head: Vec<u8> = std::fs::read(asset).map(|b| b[..b.len().min(4096)].to_vec()).unwrap_or_default();
    if !is_asset_bytes(&head) {
        leave_out("its bytes are not a known image, font or media format".into());
        return;
    }
    files.push(asset.to_string());
}

/// `reachesAstryxSheet(files, served)`: whether one of the stylesheets a page
/// brings in is an Astryx package's, or reaches one through its `@import`s.
fn reaches_astryx_sheet(files: &[String], served: Option<&Served>) -> bool {
    fn visit(file: &str, served: Option<&Served>, seen: &mut HashSet<String>) -> bool {
        if !seen.insert(file.to_string()) {
            return false;
        }
        if crate::discovery::doc_read::package_of(file).starts_with("@astryxdesign/") {
            return true;
        }
        let Ok(text) = std::fs::read_to_string(file) else { return false };
        if !text.to_lowercase().contains("@import") {
            return false;
        }
        let Ok(tree) = css::parse(&text) else { return false };
        for id in tree.walk() {
            if let css::Kind::AtRule { name, params, .. } = &tree.nodes[id].kind {
                if name.to_lowercase() != "import" {
                    continue;
                }
                let Some(url) = super::page::import_params(params).map(|p| p.url).filter(|u| !u.is_empty()) else { continue };
                if regress::Regex::with_flags(r"^([a-z]+:)?\/\/", "i").unwrap().find(&url).is_some() {
                    continue;
                }
                let lower = url.to_lowercase();
                if lower.ends_with(".scss") || lower.ends_with(".sass") || lower.ends_with(".less") {
                    continue;
                }
                let relative = np::resolve(&[&np::dirname(file), &url]);
                let rel_form = url.starts_with("./") || url.starts_with("../");
                if rel_form || np::exists(&relative) {
                    if np::exists(&relative) && visit(&relative, served, seen) {
                        return true;
                    }
                    continue;
                }
                let bare = url.trim_start_matches('~');
                match resolve_served(bare, file, served) {
                    Some(t) => {
                        if visit(&t, served, seen) {
                            return true;
                        }
                    }
                    None => {
                        if bare.starts_with("@astryxdesign/") {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
    let mut seen = HashSet::new();
    files.iter().any(|f| visit(f, served, &mut seen))
}

/// `withUncarriedImages(script, carried, uriOf)`.
fn with_uncarried_images(script: &str, carried: &HashSet<String>, uri_of: impl Fn(&str, &str) -> Option<String>) -> String {
    let re = regress::Regex::new(r#"(?<![\w$])[A-Za-z_$][\w$]*\((["'])([0-9a-f]{64})\1,\s*(["'])(data:[^"']*;base64)\3\)"#).unwrap();
    let mut out = String::with_capacity(script.len());
    let mut last = 0;
    for m in re.find_iter(script) {
        let sha = &script[m.group(2).unwrap()];
        let prefix = &script[m.group(4).unwrap()];
        out.push_str(&script[last..m.start()]);
        match (carried.contains(sha), uri_of(sha, prefix)) {
            (false, Some(uri)) => out.push_str(&crate::json::stringify(&Value::String(uri), 0)),
            _ => out.push_str(&script[m.range()]),
        }
        last = m.end();
    }
    out.push_str(&script[last..]);
    out
}


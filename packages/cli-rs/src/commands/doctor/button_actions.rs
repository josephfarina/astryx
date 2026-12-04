//! The Core buttons in the project's own source that do nothing when pressed
//! (`findButtonsWithoutAction` in `api/doctor/_adapter.mjs`,
//! `foundation/discovery/button-actions.mjs`, and `checkButtonActions`).

use super::button_scan::{self, scan_button_actions, specifier_stem, ModuleScan, ScanOptions};
use super::source_files::{is_markup_page, list_project_source_files, ListOptions, SOURCE_FILE_LIMIT};
use super::{Check, Status};
use crate::discovery::nodepath as np;
use crate::json::Value;

#[derive(Debug, Clone)]
pub struct ButtonFinding {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub component: String,
    pub label: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ButtonScan {
    pub found: Vec<ButtonFinding>,
    pub files: usize,
    pub incomplete: bool,
    pub dom_listener: Option<String>,
}

/// Test, story and fixture files.
fn is_test_file(rel: &str) -> bool {
    crate::doctor_re!(r"(^|\/)(__tests__|__mocks__|__fixtures__|__stories__)\/|\.(test|spec|cy|fixture|stories|story)\.(?:[cm]?[jt]sx?|mdx)$").find(rel).is_some()
}

/// Folders that usually hold tests, stories or fixtures.
fn in_test_folder(rel: &str) -> bool {
    crate::doctor_re!(r"(^|\/)(tests?|stories|fixtures|e2e)\/").find(rel).is_some()
}

/// A press listener a script may add through the DOM.
fn has_dom_press_listener(text: &str) -> bool {
    crate::doctor_re!(r#"\baddEventListener\s*(?:\?\.\s*)?(?:\.(?:call|apply)\s*\(|\(\s*(?:['"`](?:click|auxclick|dblclick|pointerdown|pointerup|mousedown|mouseup|touchstart|touchend)['"`]|`[^`]*\$\{|[^'"`\s]))|\.on\(\s*['"`](?:click|auxclick|dblclick|pointerdown|pointerup|mousedown|mouseup|touchstart|touchend)\b|\.on(?:click|auxclick|dblclick|pointerdown|pointerup|mousedown|mouseup|touchstart|touchend)\s*=(?!=)"#)
        .find(text)
        .is_some()
}

/// The non-relative module paths a module imports, re-exports or loads.
fn non_relative_modules(text: &str) -> Vec<String> {
    let re = crate::doctor_re!(r#"(?:\bfrom\s*|\bimport\s*\(\s*|\bimport\s+|\brequire\s*\(\s*)['"]([^'"./][^'"]*)['"]"#);
    re.find_iter(text).filter_map(|m| m.group(1).map(|r| text[r].to_string())).collect()
}

fn read_package_json(file: &str) -> Option<Value> {
    np::read_json(file)
}

fn declared_packages(project_dir: &str) -> Vec<String> {
    let pkg = read_package_json(&np::join2(project_dir, "package.json")).unwrap_or(Value::Null);
    let mut out = Vec::new();
    for f in ["dependencies", "devDependencies", "peerDependencies", "optionalDependencies"] {
        if let Some(Value::Object(m)) = pkg.get(f) {
            for k in m.keys() {
                if !out.contains(k) {
                    out.push(k.clone());
                }
            }
        }
    }
    out
}

fn is_inside(child: &str, parent: &str) -> bool {
    let rel = np::relative(parent, child);
    !rel.is_empty() && rel != ".." && !rel.starts_with("../") && !np::is_absolute(&rel)
}

/// `splitSpecifier(specifier).name`.
fn package_name_of(specifier: &str) -> String {
    let parts: Vec<&str> = specifier.split('/').collect();
    let n = if specifier.starts_with('@') { 2 } else { 1 };
    parts[..n.min(parts.len())].join("/")
}

const BUNDLER_CONDITIONS: &[&str] = &["types", "import", "module", "browser", "require", "node"];

/// `ownImportTarget(specifier, file)`.
fn own_import_target(specifier: &str, file: &str) -> Option<String> {
    if specifier.starts_with('#') {
        let root = crate::discovery::paths::find_package_root(&np::dirname(file))?;
        let imports = read_package_json(&np::join2(&root, "package.json")).and_then(|p| p.get("imports").cloned());
        let target = crate::discovery::package_exports::package_import_target(imports.as_ref(), specifier, BUNDLER_CONDITIONS)?;
        if !target.starts_with("./") {
            return None;
        }
        let joined = np::join2(&root, &target);
        return Some(super::ts_paths::existing_file(&joined).unwrap_or(joined));
    }
    super::ts_paths::resolve_path(&super::ts_paths::paths_for(file), specifier)
}

fn is_builtin_module(name: &str) -> bool {
    const BUILTINS: &[&str] = &[
        "assert", "assert/strict", "async_hooks", "buffer", "child_process", "cluster", "console", "constants", "crypto", "dgram",
        "diagnostics_channel", "dns", "dns/promises", "domain", "events", "fs", "fs/promises", "http", "http2", "https", "inspector",
        "inspector/promises", "module", "net", "os", "path", "path/posix", "path/win32", "perf_hooks", "process", "punycode",
        "querystring", "readline", "readline/promises", "repl", "stream", "stream/consumers", "stream/promises", "stream/web",
        "string_decoder", "sys", "timers", "timers/promises", "tls", "trace_events", "tty", "url", "util", "util/types", "v8", "vm",
        "wasi", "worker_threads", "zlib", "_http_agent", "_http_client", "_http_common", "_http_incoming", "_http_outgoing",
        "_http_server", "_stream_duplex", "_stream_passthrough", "_stream_readable", "_stream_transform", "_stream_wrap",
        "_stream_writable", "_tls_common", "_tls_wrap",
    ];
    BUILTINS.contains(&name)
}

#[derive(Clone)]
struct Installed {
    member: bool,
    installed: bool,
    dir: Option<String>,
}

/// `findButtonsWithoutAction(projectDir)`.
pub fn find_buttons_without_action(project_dir: &str) -> Option<ButtonScan> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;
    let mut skipped_links: Vec<String> = Vec::new();
    let listed = list_project_source_files(
        project_dir,
        "",
        ListOptions { markup: true, output_at_roots_only: true, skipped_links: Some(&mut skipped_links), ..Default::default() },
    );
    let relative = |file: &str| np::relative(project_dir, file);
    let kept: Vec<String> = listed.iter().filter(|f| !is_test_file(&relative(f))).cloned().collect();
    let markup: Vec<String> = kept.iter().filter(|f| is_markup_page(f)).cloned().collect();
    let files: Vec<String> = kept.iter().filter(|f| !is_markup_page(f)).cloned().collect();
    if listed.len() >= SOURCE_FILE_LIMIT {
        return Some(ButtonScan { found: vec![], files: files.len(), incomplete: true, dom_listener: None });
    }
    let texts: RefCell<HashMap<String, Option<Rc<String>>>> = RefCell::new(HashMap::new());
    let text_of = |file: &str| -> Option<Rc<String>> {
        if let Some(t) = texts.borrow().get(file) {
            return t.clone();
        }
        let t = std::fs::read(file).ok().map(|b| Rc::new(String::from_utf8_lossy(&b).into_owned()));
        texts.borrow_mut().insert(file.to_string(), t.clone());
        t
    };
    let button_re = crate::doctor_re!(r"\b(?:Icon)?Button\b");
    let candidates: Vec<String> = files
        .iter()
        .filter(|f| {
            if in_test_folder(&relative(f)) {
                return false;
            }
            match text_of(f) {
                Some(t) => t.contains("@astryxdesign/core") && button_re.find(&t).is_some(),
                None => false,
            }
        })
        .cloned()
        .collect();
    if candidates.is_empty() {
        return Some(ButtonScan { found: vec![], files: files.len(), incomplete: false, dom_listener: None });
    }
    if let Some(listener) = files.iter().find(|f| !in_test_folder(&relative(f)) && has_dom_press_listener(text_of(f).as_deref().map(|s| s.as_str()).unwrap_or(""))) {
        return Some(ButtonScan { found: vec![], files: files.len(), incomplete: false, dom_listener: Some(relative(listener)) });
    }
    let declared = declared_packages(project_dir);
    let own_name = read_package_json(&np::join2(project_dir, "package.json")).and_then(|p| p.get("name").and_then(|n| n.as_str()).map(String::from));
    let mut local_packages: indexmap::IndexMap<String, String> = indexmap::IndexMap::new();
    let mut walked: std::collections::HashSet<String> = std::collections::HashSet::new();
    for file in &files {
        let mut dir = np::dirname(file);
        while is_inside(&dir, project_dir) && !walked.contains(&dir) {
            walked.insert(dir.clone());
            if let Some(Value::String(name)) = read_package_json(&np::join2(&dir, "package.json")).and_then(|p| p.get("name").cloned()) {
                local_packages.entry(name).or_insert(dir.clone());
            }
            dir = np::dirname(&dir);
        }
    }
    let installed_cache: RefCell<HashMap<String, Installed>> = RefCell::new(HashMap::new());
    let installed_as = |name: &str, file: &str| -> Installed {
        let key = format!("{}\0{name}", np::dirname(file));
        if let Some(i) = installed_cache.borrow().get(&key) {
            return i.clone();
        }
        let package_dir = local_packages
            .get(name)
            .cloned()
            .or_else(|| crate::discovery::paths::find_installed_package(&np::dirname(file), name, usize::MAX));
        let mut found = Installed { member: false, installed: package_dir.is_some(), dir: None };
        if let Some(pd) = &package_dir {
            if let Some(dir) = np::realpath(pd) {
                if is_inside(&dir, project_dir) && !np::relative(project_dir, &dir).split('/').any(|s| s == "node_modules") {
                    found = Installed { member: true, installed: true, dir: Some(dir) };
                }
            }
        }
        installed_cache.borrow_mut().insert(key, found.clone());
        found
    };
    let known_package = |specifier: &str, file: &str| -> bool {
        let bare = specifier.strip_prefix("node:").unwrap_or(specifier);
        let name = package_name_of(bare);
        if Some(&name) == own_name.as_ref() {
            return false;
        }
        if specifier.starts_with("node:") || is_builtin_module(&name) {
            return true;
        }
        let i = installed_as(&name, file);
        if i.member {
            return false;
        }
        declared.contains(&name) || i.installed
    };
    let mut imported_members: Vec<String> = Vec::new();
    for file in files.iter().chain(markup.iter()) {
        for specifier in non_relative_modules(text_of(file).as_deref().map(|s| s.as_str()).unwrap_or("")) {
            if specifier.starts_with('#') {
                continue;
            }
            let i = installed_as(&package_name_of(&specifier), file);
            if i.member {
                if let Some(d) = i.dir {
                    if !imported_members.contains(&d) {
                        imported_members.push(d);
                    }
                }
            }
        }
    }
    let in_imported_member = |file: &str| -> bool {
        if imported_members.is_empty() {
            return false;
        }
        let real = np::realpath(file).unwrap_or_else(|| file.to_string());
        imported_members.iter().any(|d| is_inside(&real, d))
    };
    let is_ts = |f: &str| crate::doctor_re!(r"\.[cm]?ts$").find(f).is_some();
    let hash_routing = files.iter().any(|f| button_scan::routes_by_hash(text_of(f).as_deref().map(|s| s.as_str()).unwrap_or(""), !is_ts(f)));
    let scans: RefCell<HashMap<String, Option<Rc<ModuleScan>>>> = RefCell::new(HashMap::new());
    let scan = |file: &str| -> Option<Rc<ModuleScan>> {
        if let Some(s) = scans.borrow().get(file) {
            return s.clone();
        }
        let text = if is_markup_page(file) { None } else { text_of(file) };
        let result = text.and_then(|text| {
            let file_owned = file.to_string();
            let is_own = |spec: &str| super::ts_paths::project_maps_import(spec, &file_owned);
            let known = |spec: &str| known_package(spec, &file_owned);
            let stem_of = |spec: &str| {
                let target = if spec == "." || spec == ".." || spec.starts_with("./") || spec.starts_with("../") {
                    Some(np::resolve(&[&np::dirname(&file_owned), spec]))
                } else {
                    own_import_target(spec, &file_owned)
                };
                specifier_stem(&target.unwrap_or_else(|| spec.to_string()))
            };
            let opts = ScanOptions {
                is_own_code: &is_own,
                stem: specifier_stem(&file_owned),
                hash_routing,
                known_package: &known,
                jsx: !is_ts(&file_owned),
                stem_of: &stem_of,
            };
            scan_button_actions(&text, &opts).map(Rc::new)
        });
        scans.borrow_mut().insert(file.to_string(), result.clone());
        result
    };
    let with_buttons: Vec<String> = candidates.iter().filter(|f| !in_imported_member(f)).cloned().collect();
    let mut alias_importers: std::collections::HashSet<String> = std::collections::HashSet::new();
    for file in &files {
        for specifier in non_relative_modules(text_of(file).as_deref().map(|s| s.as_str()).unwrap_or("")) {
            if specifier.starts_with('#') || super::ts_paths::project_maps_import(&specifier, file) {
                alias_importers.insert(file.clone());
                break;
            }
        }
    }
    let folder_path = crate::doctor_re!(r#"['"`](?:\.{1,2}\/)*\.{1,2}(?:\/(?:index(?:\.[cm]?[jt]sx?)?)?)?['"`]"#);
    let modules_naming = |names: &[String]| -> Vec<String> {
        let alternatives = names.iter().map(|n| escape_regexp(n)).collect::<Vec<_>>().join("|");
        let pattern = regress::Regex::new(&format!(r"\b(?:{alternatives})\b")).ok();
        files
            .iter()
            .chain(markup.iter())
            .filter(|f| {
                let text = text_of(f);
                let t = text.as_deref().map(|s| s.as_str()).unwrap_or("");
                pattern.as_ref().map(|p| p.find(t).is_some()).unwrap_or(false) || folder_path.find(t).is_some() || alias_importers.contains(*f)
            })
            .cloned()
            .collect()
    };
    let text_load = crate::doctor_re!(r#"(?:\bimport\s*\(|\brequire(?:\.context)?\s*\(|\bimport\.meta\.glob(?:Eager)?\s*\(\s*\[?)\s*(?:(['"`])([^'"`$*?{[]*))?"#);
    let config_file = crate::doctor_re!(r"\.config\.[cm]?[jt]s$");
    let loads_re = crate::doctor_re!(r"\bimport\s*\(|\brequire\b|import\.meta\.glob");
    let mut loaded_dirs: Vec<String> = Vec::new();
    let mut loads_anything = false;
    for file in files.iter().chain(markup.iter()) {
        if config_file.find(file).is_some() && np::exists(&np::join2(&np::dirname(file), "package.json")) {
            continue;
        }
        let text = text_of(file);
        let t = text.as_deref().map(|s| s.as_str()).unwrap_or("");
        if loads_re.find(t).is_none() {
            continue;
        }
        let folders: Vec<String> = match scan(file) {
            Some(read) => read.loads.clone(),
            None => text_load
                .find_iter(t)
                .filter_map(|m| {
                    let quote = m.group(1).map(|r| &t[r]);
                    let written = m.group(2).map(|r| &t[r]).unwrap_or("");
                    let keep = quote.is_none() || written.is_empty() || written.starts_with("./") || written.starts_with("../") || !known_package(written, file);
                    if keep {
                        Some(button_scan::load_folder(if quote.is_some() { written } else { "" }))
                    } else {
                        None
                    }
                })
                .collect(),
        };
        for folder in folders {
            if folder == "*" {
                loads_anything = true;
            } else if folder.starts_with('/') {
                loaded_dirs.push(np::join2(project_dir, &folder));
                if let Some(pd) = crate::discovery::paths::find_package_root(&np::dirname(file)) {
                    loaded_dirs.push(np::join2(&pd, &folder));
                }
            } else {
                loaded_dirs.push(np::resolve(&[&np::dirname(file), &folder]));
            }
        }
    }
    let loaded = |file: &str| loads_anything || loaded_dirs.iter().any(|d| is_inside(file, d));
    let complete = skipped_links.is_empty();
    let mut found: Vec<ButtonFinding> = button_scan::buttons_without_action(&with_buttons, &scan, &modules_naming, complete, &loaded)
        .into_iter()
        .map(|f| ButtonFinding { file: relative(&f.file), line: f.line, column: f.column, component: f.component, label: f.label, note: f.note })
        .collect();
    found.sort_by(|a, b| {
        super::util::compare_text(&a.file, &b.file).then(a.line.cmp(&b.line)).then(a.column.cmp(&b.column))
    });
    Some(ButtonScan { found, files: files.len(), incomplete: false, dom_listener: None })
}

fn escape_regexp(text: &str) -> String {
    let mut o = String::new();
    for c in text.chars() {
        if ".*+?^${}()|[]\\".contains(c) {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// The most buttons a warning names before it counts the rest.
const BUTTONS_NAMED: usize = 8;

/// `checkButtonActions(ctx)`.
pub fn check_button_actions(scan: &ButtonScan) -> Check {
    let id = "button-actions";
    let label = "Button actions";
    let count = scan.found.len();
    if scan.incomplete {
        return Check::new(
            id,
            label,
            Status::Info,
            format!("Not checked: the project has more source files than doctor reads ({} read), so it cannot tell where each component is rendered.", scan.files),
        );
    }
    if let Some(listener) = &scan.dom_listener {
        return Check::new(
            id,
            label,
            Status::Info,
            format!("Not checked: `{listener}` may listen for a press through the DOM, so a script may act on a button in a way doctor cannot read."),
        );
    }
    if count == 0 {
        return Check::new(
            id,
            label,
            Status::Pass,
            format!("No Astryx button that does nothing when pressed ({} source file{} read).", scan.files, if scan.files == 1 { "" } else { "s" }),
        );
    }
    let named: Vec<String> = scan
        .found
        .iter()
        .take(BUTTONS_NAMED)
        .map(|b| {
            format!(
                "{}:{} {}{}",
                b.file,
                b.line,
                match &b.label {
                    None => b.component.clone(),
                    Some(l) => format!("\"{l}\""),
                },
                b.note.as_ref().map(|n| format!(" ({n})")).unwrap_or_default()
            )
        })
        .collect();
    let rest = count - named.len();
    Check::new(
        id,
        label,
        Status::Warn,
        format!(
            "{count} button{} {} nothing when pressed: {}{}.",
            if count == 1 { "" } else { "s" },
            if count == 1 { "does" } else { "do" },
            named.join(", "),
            if rest > 0 { format!(", and {rest} more") } else { String::new() }
        ),
    )
    .fix("Give each one an action: `onClick` (or `clickAction` for async work), a real `href` in place of a placeholder, or `type=\"submit\"` inside a form. If it has no action yet, disable it with `isDisabled` or remove it: an empty handler still does nothing.")
}

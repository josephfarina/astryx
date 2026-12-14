//! Port of the theme editor's sample pages (`_preview.mjs`): the component
//! items of the theme-building page and their cache (items.json), and the
//! theme's preview.html (the sample page with a strip of open overlays).

use super::cache::ThemeProject;
use super::catalog::{self, Binding, PageTheme};
use super::context::Ctx;
use super::err::{aerr, R};
use super::jsr;
use super::jsv::as_obj;
use super::tables;
use super::types::ThemeData;
use crate::json::{Map, Value};
use std::path::{Path, PathBuf};

/// Real template pages the theme-building page shows in full.
const PAGE_TEMPLATES: [&str; 3] = ["dashboard", "contact-form", "settings"];
/// Packages whose output is drawn in the browser once the page runs.
const DRAWN_IN_BROWSER: [&str; 1] = ["recharts"];
const SELECTION: &str = "Select|Checkbox|Radio|Switch|Segmented|Toggle|Slider|Typeahead|Tokenizer";
/// The overlays the preview's strip draws open, in its order.
const PREVIEW_OVERLAYS: [&str; 4] = ["Tooltip", "Popover", "DropdownMenu", "Selector"];
/// Props a doc names that open a part's own menu or list.
const OPENERS: [&str; 2] = ["isMenuOpen", "isDefaultOpen"];
/// Wrapper props that open a layer.
const OPEN_PROPS: [&str; 4] = ["isOpen", "isMenuOpen", "defaultOpen", "defaultIsOpen"];

fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

fn obj(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    Value::Object(m)
}

fn truthy(v: Option<&Value>) -> bool {
    super::jsv::truthy(v)
}

/// `TEMPLATES_DIR`.
fn templates_dir() -> PathBuf {
    crate::cli::env::cli_root().join("assets/templates/pages")
}

/// `templatePageSource(template)`.
pub fn template_page_source(template: &str) -> R<String> {
    let text = std::fs::read_to_string(templates_dir().join(template).join("page.tsx")).map_err(|e| super::err::plain(e.to_string()))?;
    Ok(crate::commands::template::placeholders::fill_template_placeholders(&text).source)
}

/// `groupOf(name, category)`.
fn group_of(name: &str, category: &str) -> Option<&'static str> {
    if jsr::test(SELECTION, "", name) {
        return Some("selection");
    }
    match category.to_lowercase().as_str() {
        "action" => Some("actions"),
        "form controls" => Some("inputs"),
        "navigation" => Some("navigation"),
        "feedback & status" => Some("feedback"),
        "content" | "table & list" | "text" | "media" => Some("data"),
        "container" | "layout" => Some("containers"),
        "overlay" => Some("overlays"),
        _ => None,
    }
}

/// `familyOf(project, name)`.
pub fn family_of(project: &ThemeProject, name: &str) -> Option<&'static str> {
    let comps = project.components();
    let info = comps.get(name);
    let parent = info.and_then(|i| i.get("subComponentOf")).and_then(|p| p.as_str()).filter(|p| !p.is_empty()).and_then(|p| comps.get(p));
    let own = info.and_then(|i| i.get("category")).and_then(|c| c.as_str()).filter(|c| !c.is_empty());
    let cat = own.or_else(|| parent.and_then(|p| p.get("category")).and_then(|c| c.as_str()).filter(|c| !c.is_empty())).unwrap_or("");
    group_of(name, cat)
}

/// `shownOnSection(project, name, group)`.
pub fn shown_on_section(project: &ThemeProject, name: &str, group: Option<&str>) -> bool {
    !(group == Some("overlays") && family_of(project, name) == Some("overlays") && truthy(project.components().get(name).and_then(|i| i.get("subComponentOf"))))
}

/// `withSampleContent(project, name, props)`.
fn with_sample_content(project: &ThemeProject, name: &str, props: Map<String, Value>) -> Map<String, Value> {
    let comps = project.components();
    let info = comps.get(name);
    let kids = info.and_then(|i| i.get("props")).and_then(|p| p.get("children"));
    let slots = kids.and_then(|k| k.get("slots")).and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
    let ty = kids.and_then(|k| k.get("type")).map(|t| super::jsv::string(Some(t))).unwrap_or_default();
    let cat = info.and_then(|i| i.get("category")).map(|c| super::jsv::string(Some(c))).unwrap_or_else(|| "undefined".into());
    if props.contains_key("children") || !truthy(kids) || slots || !ty.contains("ReactNode") || !jsr::test("^(container|layout)$", "i", &cat) || !comps.contains_key("Text") {
        return props;
    }
    let mut out = props;
    out.insert("children".into(), Value::Array(vec![obj(vec![("__element", s("Text")), ("props", Value::Object(Map::new())), ("children", Value::Array(vec![s("Sample content")]))])]));
    out
}

/// `isElement(v)`.
fn is_element(v: &Value) -> bool {
    matches!(v, Value::Object(m) if m.get("__element").map(|e| e.is_string()).unwrap_or(false))
}

/// `withAstryxControls(project, v)`: each plain HTML text control drawn as
/// the Astryx control for it.
fn with_astryx_controls(project: &ThemeProject, v: &Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.iter().map(|x| with_astryx_controls(project, x)).collect()),
        Value::Object(m) if is_element(v) => {
            let el = m["__element"].as_str().unwrap_or("");
            let own = match el {
                "input" => Some("TextInput"),
                "textarea" => Some("TextArea"),
                _ => None,
            };
            let empty = Map::new();
            let p = as_obj(m.get("props")).unwrap_or(&empty);
            let text_type = {
                let t = p.get("type").map(|t| super::jsv::string(Some(t))).unwrap_or_default();
                ["", "text", "email", "search", "url", "tel", "password"].contains(&t.as_str())
            };
            if let Some(own) = own {
                if project.components().contains_key(own) && (el != "input" || text_type) {
                    let label = p.get("aria-label").filter(|x| !x.is_null()).or_else(|| p.get("placeholder").filter(|x| !x.is_null())).map(|x| super::jsv::string(Some(x))).unwrap_or_else(|| "Text".into());
                    let mut props = Map::new();
                    props.insert("label".into(), s(&label));
                    props.insert("isLabelHidden".into(), Value::Bool(true));
                    if let Some(ph) = p.get("placeholder").filter(|x| !x.is_null()) {
                        props.insert("placeholder".into(), ph.clone());
                    }
                    if let Some(id) = p.get("id").filter(|x| !x.is_null()) {
                        props.insert("id".into(), id.clone());
                    }
                    return obj(vec![("__element", s(own)), ("props", Value::Object(props))]);
                }
            }
            let mut out = m.clone();
            if let Some(x) = m.get("props") {
                out.insert("props".into(), with_astryx_controls(project, x));
            }
            if let Some(x) = m.get("children") {
                out.insert("children".into(), with_astryx_controls(project, x));
            }
            Value::Object(out)
        }
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), with_astryx_controls(project, x))).collect()),
        _ => v.clone(),
    }
}

/// `coreName(project, name)`.
fn core_name(project: &ThemeProject, name: &str) -> Option<String> {
    if catalog::import_path_of(project, name).is_some() {
        return Some(name.to_string());
    }
    let bare = jsr::replace("^XDS(?=[A-Z])", "", name, "");
    (bare != name && catalog::import_path_of(project, &bare).is_some()).then_some(bare)
}

/// `withCoreAliases(project, v)`: each element named as Core exports it.
fn with_core_aliases(project: &ThemeProject, v: &Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.iter().map(|x| with_core_aliases(project, x)).collect()),
        Value::Object(m) if is_element(v) => {
            let el = m["__element"].as_str().unwrap_or("").to_string();
            let mut out = m.clone();
            out.insert("__element".into(), s(&core_name(project, &el).unwrap_or(el)));
            if let Some(x) = m.get("props") {
                out.insert("props".into(), with_core_aliases(project, x));
            }
            if let Some(x) = m.get("children") {
                out.insert("children".into(), with_core_aliases(project, x));
            }
            Value::Object(out)
        }
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), with_core_aliases(project, x))).collect()),
        _ => v.clone(),
    }
}

/// `inParentOf(project, name)`: how a component renders on its own, or
/// None for a part with no parent to show it in.
fn in_parent_of(project: &ThemeProject, name: &str) -> Option<Box<dyn Fn(Value) -> Value>> {
    let comps = project.components();
    let info = comps.get(name);
    let Some(of) = info.and_then(|i| i.get("subComponentOf")).filter(|x| truthy(Some(x))).map(|x| super::jsv::string(Some(x))) else {
        return Some(Box::new(|t| t));
    };
    let wrapper = info.and_then(|i| i.get("wrapper")).filter(|w| truthy(Some(w))).cloned();
    let parent = comps.get(&of);
    let pprops = parent.and_then(|p| p.get("props"));
    if wrapper.is_none() && truthy(pprops.and_then(|p| p.get("isInline"))) && truthy(pprops.and_then(|p| p.get("isOpen"))) {
        let mut props: Map<String, Value> = catalog::demo_props(project, &of).unwrap_or_default().into_iter().filter(|(k, _)| k != "children").collect();
        props.insert("isOpen".into(), Value::Bool(true));
        props.insert("isInline".into(), Value::Bool(true));
        return Some(Box::new(move |t| obj(vec![("__element", s(&of)), ("props", Value::Object(props.clone())), ("children", Value::Array(vec![t]))])));
    }
    let Some(wrapper) = wrapper else {
        return if catalog::needs_parent(project, name) { None } else { Some(Box::new(|t| t)) };
    };
    let wc = super::jsv::string(wrapper.get("component"));
    if truthy(comps.get(&wc).and_then(|c| c.get("wrapper"))) {
        return None;
    }
    let props: Map<String, Value> = as_obj(wrapper.get("props")).cloned().unwrap_or_default().into_iter().filter(|(k, _)| !OPEN_PROPS.contains(&k.as_str())).collect();
    Some(Box::new(move |t| obj(vec![("__element", s(&wc)), ("props", Value::Object(props.clone())), ("children", Value::Array(vec![t]))])))
}

fn element_names(v: &Value) -> Vec<String> {
    let mut out = vec![];
    catalog::element_names(v, &mut out);
    out
}

/// `componentItems(project, group)`.
fn component_items(project: &ThemeProject, group: Option<&str>) -> Vec<Value> {
    let mut items: Vec<Value> = vec![];
    let comps = project.components();
    let cat = &tables::data()["catalog"];
    let scenes = cat["openScenes"].as_array().cloned().unwrap_or_default();
    for name in comps.keys() {
        let Some(g) = family_of(project, name) else { continue };
        let Some(in_parent) = in_parent_of(project, name) else { continue };
        if catalog::import_path_of(project, name).is_none() {
            continue;
        }
        let info = comps.get(name);
        if !shown_on_section(project, name, group) {
            continue;
        }
        if truthy(info.and_then(|i| i.get("deprecated"))) {
            continue;
        }
        if truthy(info.and_then(|i| i.get("overlay"))) && scenes.iter().any(|sc| sc["name"].as_str() == Some(name)) {
            continue;
        }
        let iprops = info.and_then(|i| i.get("props"));
        for (i, (label, vprops)) in catalog::catalog_variants(project, name, 12, true).into_iter().enumerate() {
            let props = with_astryx_controls(project, &with_core_aliases(project, &Value::Object(with_sample_content(project, name, vprops.clone()))));
            let mut item = Map::new();
            item.insert("group".into(), s(g));
            item.insert("name".into(), s(name));
            item.insert("label".into(), s(&label));
            item.insert("tree".into(), in_parent(obj(vec![("__element", s(name)), ("props", props)])));
            if truthy(info.and_then(|x| x.get("opens"))) {
                item.insert("open".into(), Value::Bool(true));
                if truthy(iprops.and_then(|p| p.get("placement"))) {
                    item.insert("anchored".into(), Value::Bool(true));
                }
            } else if i == 0 && g != "overlays" {
                item.insert("openable".into(), Value::Bool(true));
                let opener = OPENERS.iter().find(|p| truthy(iprops.and_then(|x| x.get(**p))));
                let debounce = truthy(iprops.and_then(|x| x.get("debounceMs")));
                if opener.is_some() || debounce {
                    let mut p = vprops.clone();
                    if let Some(o) = opener {
                        p.insert((*o).to_string(), Value::Bool(true));
                    }
                    if debounce {
                        p.insert("debounceMs".into(), Value::from(0));
                    }
                    item.insert("openTree".into(), in_parent(obj(vec![("__element", s(name)), ("props", Value::Object(p))])));
                }
            }
            items.push(Value::Object(item));
        }
    }
    if group.is_none() || group == Some("overlays") {
        for scene in &scenes {
            if element_names(&scene["tree"]).iter().all(|n| catalog::import_path_of(project, n).is_some()) {
                let mut m = scene.as_object().cloned().unwrap_or_default();
                let name = format!("{} {}", super::jsv::string(scene.get("name")), super::jsv::string(scene.get("label")));
                m.insert("name".into(), s(&name));
                m.insert("group".into(), s("overlays"));
                if truthy(scene.get("openable")) {
                    m.insert("onlyOpen".into(), Value::Bool(true));
                }
                items.push(Value::Object(m));
            }
        }
        for c in cat["sampleControls"].as_array().cloned().unwrap_or_default() {
            let names = element_names(&c["tree"]);
            if names.iter().all(|n| catalog::import_path_of(project, n).is_some()) {
                items.push(obj(vec![
                    ("group", s("overlays")),
                    ("name", s(names.last().map(|x| x.as_str()).unwrap_or(""))),
                    ("label", c["label"].clone()),
                    ("tree", c["tree"].clone()),
                    ("states", Value::Bool(true)),
                ]));
            }
        }
    }
    items
}

thread_local! {
    static ITEMS_KEY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static ITEMS_BY_FILE: std::cell::RefCell<std::collections::HashMap<PathBuf, indexmap::IndexMap<String, String>>> = std::cell::RefCell::new(Default::default());
}

/// `cachedComponentItems(project, group)`: the component items for a group,
/// from items.json or made now.
fn cached_component_items(project: &ThemeProject, group: Option<&str>) -> Vec<Value> {
    let items_key = ITEMS_KEY.with(|k| k.borrow_mut().get_or_insert_with(|| super::parts::code_fingerprint(&crate::cli::env::cli_root().join("api/theme-edit/_preview.mjs"))).clone());
    let Some(cache) = project.cache_dir.clone() else { return component_items(project, group) };
    let file = cache.join("items.json");
    ITEMS_BY_FILE.with(|byf| {
        let mut byf = byf.borrow_mut();
        let kept = byf.entry(file.clone()).or_insert_with(|| {
            let mut kept = indexmap::IndexMap::new();
            if let Some(cached) = std::fs::read_to_string(&file).ok().and_then(|t| crate::js::jsonparse::parse(&t).ok()) {
                if cached.get("itemsKey").and_then(|x| x.as_str()) == Some(items_key.as_str()) && cached.get("coreKey").and_then(|x| x.as_str()) == Some(project.core_key.as_str()) {
                    if let Some(groups) = cached.get("groups").and_then(|g| g.as_object()) {
                        for (g, items) in groups {
                            if items.is_array() {
                                kept.insert(g.clone(), crate::json::stringify(items, 0));
                            }
                        }
                    }
                }
            }
            kept
        });
        let at = group.unwrap_or("").to_string();
        if !kept.contains_key(&at) {
            let made = crate::json::stringify(&super::jsv::json_view(&Value::Array(component_items(project, group))), 0);
            kept.insert(at.clone(), made);
            let _ = std::fs::create_dir_all(&cache);
            let part = PathBuf::from(format!("{}.{}-{}", file.display(), crate::host::process::id(), super::parts::random_suffix()));
            let body = format!(
                "{{\"itemsKey\":{},\"coreKey\":{},\"groups\":{{{}}}}}",
                crate::json::stringify(&s(&items_key), 0),
                crate::json::stringify(&s(&project.core_key), 0),
                kept.iter().map(|(g, j)| format!("{}:{j}", crate::json::stringify(&s(g), 0))).collect::<Vec<_>>().join(",")
            );
            if std::fs::write(&part, body).is_ok() {
                let _ = std::fs::rename(&part, &file);
            }
        }
        crate::js::jsonparse::parse(&kept[&at]).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default()
    })
}

/// What `showcaseItems` gives.
pub struct Showcase {
    pub items: Vec<Value>,
    pub imports: Vec<(String, Binding)>,
    pub skipped: Vec<String>,
    pub notes: Vec<String>,
}

/// `showcaseItems(project, group)`.
pub fn showcase_items(project: &ThemeProject, group: Option<&str>) -> R<Showcase> {
    with_pages(project, group, cached_component_items(project, group))
}

/// `withPages(project, group, items)`.
fn with_pages(project: &ThemeProject, group: Option<&str>, mut items: Vec<Value>) -> R<Showcase> {
    items.push(obj(vec![("group", s("pages")), ("name", s("Sample app")), ("label", s("")), ("tree", catalog::sample_page())]));
    let mut skipped = vec![];
    let mut notes = vec![];
    let mut template_imports: Vec<(String, Binding)> = vec![];
    let cwd = project.cwd.to_string_lossy().to_string();
    for t in PAGE_TEMPLATES {
        if !templates_dir().join(t).join("page.tsx").exists() {
            continue;
        }
        let src = template_page_source(t)?;
        let pkgs = crate::commands::template::needs::imported_packages(&src);
        let missing: Vec<String> = pkgs.iter().filter(|p| crate::discovery::paths::find_node_modules_package(&cwd, p).is_none()).cloned().collect();
        if !missing.is_empty() {
            skipped.push(format!("the {t} page needs {} ({})", missing.join(", "), super::project::install_line(&project.cwd, &missing)));
            continue;
        }
        let drawn: Vec<String> = pkgs.iter().filter(|p| DRAWN_IN_BROWSER.contains(&p.as_str())).cloned().collect();
        if !drawn.is_empty() && (group.is_none() || group == Some("pages")) {
            notes.push(format!(
                "the {t} page's charts are drawn in the browser ({}), so sheet.html and its pictures show the page with their space empty; the in-app preview draws them (astryx experimental theme preview add --template {t})",
                drawn.join(", ")
            ));
        }
        let local = format!("Template_{}", t.replace('-', "_"));
        template_imports.push((local.clone(), Binding::Export { from: format!("./templates/{t}.tsx"), export: "default".into() }));
        items.push(obj(vec![("group", s("pages")), ("name", s(&format!("{t} template"))), ("label", s("")), ("tree", obj(vec![("__element", s(&local)), ("props", Value::Object(Map::new()))]))]));
    }
    let groups: Vec<String> = tables::data()["showcaseGroups"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let order_list: Vec<String> = tables::data()["catalog"]["sheetOrder"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let order = |it: &Value| -> i64 {
        let name = it.get("name").and_then(|x| x.as_str()).unwrap_or("");
        let i = order_list.iter().position(|x| x == name).map(|i| i as i64).unwrap_or(-1);
        let g = groups.iter().position(|x| Some(x.as_str()) == it.get("group").and_then(|x| x.as_str())).map(|i| i as i64).unwrap_or(-1);
        g * 1000 + if i < 0 { 500 } else { i }
    };
    let mut chosen: Vec<Value> = items
        .into_iter()
        .flat_map(|it| {
            if group.is_none() || it.get("group").and_then(|x| x.as_str()) == group {
                vec![it]
            } else if group == Some("overlays") && truthy(it.get("openable")) {
                let mut m = it.as_object().cloned().unwrap_or_default();
                m.insert("onlyOpen".into(), Value::Bool(true));
                vec![Value::Object(m)]
            } else {
                vec![]
            }
        })
        .collect();
    chosen.sort_by(|a, b| {
        order(a).cmp(&order(b)).then_with(|| crate::text::compare_text::compare_text(a.get("name").and_then(|x| x.as_str()).unwrap_or(""), b.get("name").and_then(|x| x.as_str()).unwrap_or("")))
    });
    let mut imports: Vec<(String, Binding)> = vec![];
    let trees = Value::Array(chosen.iter().map(|i| i.get("tree").cloned().unwrap_or(Value::Null)).collect());
    for n in element_names(&trees) {
        if let Some((_, b)) = template_imports.iter().find(|(k, _)| *k == n) {
            imports.push((n, b.clone()));
            continue;
        }
        if let Some(spec) = catalog::import_path_of(project, &n) {
            imports.push((n, Binding::Spec(spec)));
        }
    }
    let shows_pages = group.is_none() || group == Some("pages");
    Ok(Showcase { items: chosen, imports, skipped: if shows_pages { skipped } else { vec![] }, notes })
}

thread_local! {
    static TREE_KEYS: std::cell::RefCell<std::collections::HashMap<PathBuf, String>> = std::cell::RefCell::new(Default::default());
}

/// `treeKey(dir)`: each file's path, size and modification time under a
/// package folder, hashed.
fn tree_key(dir: Option<&Path>) -> String {
    use sha2::Digest;
    let Some(dir) = dir else { return "none".into() };
    if let Some(k) = TREE_KEYS.with(|t| t.borrow().get(dir).cloned()) {
        return k;
    }
    let mut h = sha2::Sha256::new();
    fn walk(root: &Path, d: &Path, h: &mut sha2::Sha256) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            if name == "node_modules" || name.starts_with('.') {
                continue;
            }
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            // Dirent kinds: a link is neither a directory nor a file.
            if ft.is_dir() {
                walk(root, &p, h);
            } else if ft.is_file() {
                if let Ok(st) = std::fs::metadata(&p) {
                    let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().to_string();
                    h.update(format!("{rel}\0{}\0{}\0", st.len(), super::jsv::mtime_ms_text(&st)).as_bytes());
                }
            }
        }
    }
    walk(dir, dir, &mut h);
    let key = to_hex(&h.finalize())[..16].to_string();
    TREE_KEYS.with(|t| t.borrow_mut().insert(dir.to_path_buf(), key.clone()));
    key
}

/// `packageDirOf(cwd, name)`.
fn package_dir_of(cwd: &Path, name: &str) -> Option<PathBuf> {
    crate::discovery::paths::find_node_modules_package(&cwd.to_string_lossy(), name).map(|(d, _)| PathBuf::from(d))
}

/// `bodyHash(text)`.
fn body_hash(text: &str) -> String {
    use sha2::Digest;
    to_hex(&sha2::Sha256::digest(text.as_bytes()))[..16].to_string()
}

/// `renderKey(project, slug, source, like)`.
pub(crate) fn render_key(project: &ThemeProject, slug: &str, source: &str, like: Option<&str>) -> String {
    use sha2::Digest;
    let f = super::settings::theme_files(&project.cwd, slug);
    let mut h = sha2::Sha256::new();
    h.update(crate::cli::env::cli_version().as_bytes());
    h.update(b"\0");
    h.update(project.core_key.as_bytes());
    h.update(b"\0");
    h.update(tree_key(Some(&project.core_dir.join("dist"))).as_bytes());
    h.update(b"\0");
    h.update(match like {
        Some(l) => tree_key(package_dir_of(&project.cwd, &format!("@astryxdesign/theme-{l}")).as_deref()),
        None => "none".into(),
    }.as_bytes());
    h.update(b"\0");
    h.update(source.as_bytes());
    for file in [&f.css, &f.js] {
        h.update(b"\0");
        match std::fs::read(file) {
            Ok(b) => h.update(&b),
            Err(_) => h.update(b"missing"),
        }
    }
    to_hex(&h.finalize())[..24].to_string()
}

const RENDER_STAMP: &str = r"<!-- astryx: render of ([0-9a-f]{24}) ([0-9a-f]{16}) -->";
const EDITOR_PAGE_STAMP: &str = r"<!-- astryx: (?:render of [0-9a-f]{24} [0-9a-f]{16}|sheet of build [0-9a-f]{16}) -->";

/// `pageInTheWay(file)`: `link`, `folder`, `other` or `file`, or None.
pub fn page_in_the_way(file: &Path) -> Option<&'static str> {
    let st = std::fs::symlink_metadata(file).ok()?;
    if st.file_type().is_symlink() {
        return Some("link");
    }
    if st.is_dir() {
        return Some("folder");
    }
    if !st.is_file() {
        return Some("other");
    }
    match std::fs::read(file) {
        Ok(b) if jsr::test(EDITOR_PAGE_STAMP, "", &String::from_utf8_lossy(&b)) => None,
        _ => Some("file"),
    }
}

/// `inTheWayPhrase(shownFile, kind, page)`.
pub fn in_the_way_phrase(shown_file: &str, kind: &str, page: &str) -> String {
    match kind {
        "link" => format!("{shown_file} is a link, and the editor writes nothing through a link"),
        "file" => format!("{shown_file} is a file the editor did not write, and it is left as it is"),
        _ => format!("{shown_file} is {}, where {page} goes", if kind == "folder" { "a folder" } else { "not a plain file" }),
    }
}

/// `refuseOverIrregular(cwd, file, page)`.
pub(crate) fn refuse_over_irregular(cwd: &Path, file: &Path, page: &str) -> R<()> {
    if page_in_the_way(file) != Some("other") {
        return Ok(());
    }
    Err(aerr(
        format!("{}; it is left as it is. Move it, then run the command again.", in_the_way_phrase(&super::settings::shown(cwd, file), "other", page)),
        vec![],
        "ERR_WRITE_FAILED",
    ))
}

/// `renderedFrom(out, key)`.
pub(crate) fn rendered_from(out: &Path, key: &str) -> bool {
    let Ok(st) = std::fs::symlink_metadata(out) else { return false };
    if !st.is_file() {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(out) else { return false };
    let Some(m) = jsr::exec_at(RENDER_STAMP, "", &text) else { return false };
    let (at, whole, k, hash) = m;
    let after = jsr::replace(r"<!-- astryx: sheet of build [0-9a-f]{16} -->", "", &text[at + whole.len()..], "");
    k == key && jsr::trim(&after).is_empty() && hash == body_hash(text[..at].trim_end())
}

/// `withRenderKey(html, key)`.
pub(crate) fn with_render_key(html: &str, key: &str) -> String {
    let body = jsr::replace(RENDER_STAMP, "", html, "").trim_end().to_string();
    let hash = body_hash(&body);
    format!("{body}\n<!-- astryx: render of {key} {hash} -->\n")
}

/// `previewInputs(ctx, slug, data)`: the sample page source of a theme's
/// preview.html, its file, and the key of the inputs it is rendered from.
fn preview_inputs(ctx: &Ctx, slug: &str, data: &ThemeData) -> R<(String, PathBuf, String)> {
    let project = &ctx.project;
    let mut imports: Vec<(String, Binding)> = vec![];
    let add = |imports: &mut Vec<(String, Binding)>, n: String, b: Binding| match imports.iter_mut().find(|(k, _)| *k == n) {
        Some(e) => e.1 = b,
        None => imports.push((n, b)),
    };
    for n in element_names(&catalog::sample_page()) {
        if let Some(spec) = catalog::import_path_of(project, &n) {
            add(&mut imports, n, Binding::Spec(spec));
        }
    }
    let overlays = showcase_items(project, Some("overlays"))?;
    let mut strip: Vec<Value> = vec![];
    for name in PREVIEW_OVERLAYS {
        let Some(it) = overlays.items.iter().find(|x| x.get("name").and_then(|n| n.as_str()) == Some(name) && (truthy(x.get("open")) || truthy(x.get("openable")))) else { continue };
        let mut m = it.as_object().cloned().unwrap_or_default();
        m.insert("label".into(), s(""));
        m.insert("strip".into(), Value::Bool(true));
        if truthy(it.get("openable")) {
            m.insert("onlyOpen".into(), Value::Bool(true));
        }
        strip.push(Value::Object(m));
        let tree = it.get("tree").cloned().unwrap_or(Value::Null);
        let open_tree = it.get("openTree").filter(|x| !x.is_null()).cloned().unwrap_or_else(|| tree.clone());
        for n in element_names(&Value::Array(vec![tree, open_tree])) {
            if let Some((_, b)) = overlays.imports.iter().find(|(k, _)| *k == n) {
                add(&mut imports, n, b.clone());
            }
        }
    }
    let theme: PageTheme = super::writer::theme_imports(ctx, slug, data, &super::parts::render_dir(project))?;
    let mut items = vec![obj(vec![("name", s("page")), ("label", s("")), ("tree", catalog::sample_page())])];
    items.extend(strip);
    let source = catalog::page_source_of(&items, &imports, Some(&theme), "page", &format!("{slug}: sample page"), "");
    let out = super::settings::theme_files(&project.cwd, slug).preview;
    let key = render_key(project, slug, &source, data.like.as_deref());
    Ok((source, out, key))
}

/// `previewIsCurrent(ctx, slug, data)`.
pub fn preview_is_current(ctx: &Ctx, slug: &str, data: &ThemeData) -> bool {
    match preview_inputs(ctx, slug, data) {
        Ok((_, out, key)) => rendered_from(&out, &key),
        Err(_) => false,
    }
}

/// `renderPreview(ctx, slug, data)`: the sample app page rendered with the
/// theme to themes/<slug>/preview.html; the file, as shown.
pub fn render_preview(ctx: &Ctx, slug: &str, data: &ThemeData) -> R<String> {
    let project = &ctx.project;
    let (source, out, key) = preview_inputs(ctx, slug, data)?;
    if rendered_from(&out, &key) {
        return Ok(super::settings::shown(&project.cwd, &out));
    }
    let (html, _) = super::parts::render_generated(project, &format!("preview-{slug}.mjs"), &source, false)?;
    refuse_over_irregular(&project.cwd, &out, "the sample page")?;
    let theme = super::writer::theme_imports(ctx, slug, data, &super::parts::render_dir(project))?;
    let sides = super::media::media_surface_sides(ctx, slug, data)?;
    let page = with_render_key(&super::media::settle_media_sides(&html, &sides, &theme.mode), &key);
    super::files::write_whole(&out, &page)?;
    Ok(super::settings::shown(&project.cwd, &out))
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

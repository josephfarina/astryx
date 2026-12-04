//! The sources of the in-app theme preview: its Components, Overview and
//! Colors pages and its route. Ports of `componentsPageSource`,
//! `overviewPageSource`, `colorsPageSource`, `previewRouteSource` and their
//! helpers in api/theme-edit/_preview.mjs, and of `OVERVIEW_SECTIONS`
//! (api/theme-edit/_overview.mjs). The component items come from the
//! editor's catalog (`showcaseItems`), the part reads from its compiler.

use crate::commands::experimental::theme_editor::cache::ThemeProject;
use crate::commands::experimental::theme_editor::catalog::{element_names, import_path_of};
use crate::commands::experimental::theme_editor::compiler::Compiler;
use crate::commands::experimental::theme_editor::err::R;
use crate::json::{Map, Value};

const P: &str = "astryx experimental theme editor";

fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

/// `JSON.stringify(v)`.
fn js(v: &Value) -> String {
    crate::json::stringify(v, 0)
}

/// `JSON.stringify(text)`.
fn jss(text: &str) -> String {
    js(&s(text))
}

/// `isElement(v)`.
fn is_element(v: &Value) -> bool {
    matches!(v, Value::Object(m) if m.get("__element").map_or(false, |e| e.is_string()))
}

/// `{__code: text}`: a prop value that is source code.
fn code(text: &str) -> Value {
    let mut m = Map::new();
    m.insert("__code".into(), s(text));
    Value::Object(m)
}

/// `isCode(v)`.
fn code_of(v: &Value) -> Option<&str> {
    match v {
        Value::Object(m) => m.get("__code").and_then(|c| c.as_str()),
        _ => None,
    }
}

/// `h(name, props, ...children)`.
fn h(name: &str, props: Value, children: Vec<Value>) -> Value {
    let mut m = Map::new();
    m.insert("__element".into(), s(name));
    m.insert("props".into(), props);
    if !children.is_empty() {
        m.insert("children".into(), Value::Array(children));
    }
    Value::Object(m)
}

/// Props from JSON source text, keys in the order written.
fn p(json: &str) -> Value {
    serde_json::from_str(json).expect("props")
}

/// `coreName(project, name)`: the Core name an element stands for (the old
/// `XDS` prefix dropped), or none.
fn core_name(project: &ThemeProject, name: &str) -> Option<String> {
    if import_path_of(project, name).is_some() {
        return Some(name.to_string());
    }
    let bare = name.strip_prefix("XDS").filter(|b| b.chars().next().map_or(false, |c| c.is_ascii_uppercase()))?;
    import_path_of(project, bare).is_some().then(|| bare.to_string())
}

/// `withCoreNames(project, v)`: a copy of a tree with Core names only; an
/// element Core has no module for is left out (none).
fn with_core_names(project: &ThemeProject, v: &Value) -> Option<Value> {
    match v {
        Value::Array(a) => Some(Value::Array(a.iter().filter_map(|x| with_core_names(project, x)).collect())),
        Value::Object(m) if is_element(v) => {
            let name = core_name(project, m["__element"].as_str().unwrap_or(""))?;
            let mut props = Map::new();
            for (k, x) in m.get("props").and_then(|p| p.as_object()).into_iter().flatten() {
                if let Some(y) = with_core_names(project, x) {
                    props.insert(k.clone(), y);
                }
            }
            let mut out = Map::new();
            out.insert("__element".into(), s(&name));
            out.insert("props".into(), Value::Object(props));
            if let Some(c) = m.get("children") {
                // An undefined result keeps the key, which JSON leaves out.
                if let Some(y) = with_core_names(project, c) {
                    out.insert("children".into(), y);
                }
            }
            Some(Value::Object(out))
        }
        Value::Object(m) => Some(Value::Object(m.iter().filter_map(|(k, x)| with_core_names(project, x).map(|y| (k.clone(), y))).collect())),
        other => Some(other.clone()),
    }
}

/// `holdsElement(v)`.
fn holds_element(v: &Value) -> bool {
    is_element(v) || matches!(v, Value::Array(a) if a.iter().any(holds_element))
}

/// `jsxValue(v, depth)`.
fn jsx_value(v: &Value, depth: usize) -> String {
    if is_element(v) {
        return jsx(v, depth);
    }
    if let Some(c) = code_of(v) {
        return c.to_string();
    }
    if let Value::Array(a) = v {
        if a.iter().any(holds_element) {
            let parts: Vec<String> = a
                .iter()
                .enumerate()
                .map(|(i, x)| {
                    if is_element(x) {
                        let mut keyed = x.as_object().cloned().unwrap_or_default();
                        let mut props = Map::new();
                        props.insert("key".into(), s(&i.to_string()));
                        for (k, y) in x.get("props").and_then(|p| p.as_object()).into_iter().flatten() {
                            props.insert(k.clone(), y.clone());
                        }
                        keyed.insert("props".into(), Value::Object(props));
                        jsx(&Value::Object(keyed), depth)
                    } else {
                        jsx_value(x, depth)
                    }
                })
                .collect();
            return format!("[{}]", parts.join(", "));
        }
    }
    js(v)
}

/// `jsx(tree, depth)`: JSX source for a tree of Core names, each element
/// rendered through the page's table `C`.
fn jsx(tree: &Value, depth: usize) -> String {
    let pad = "  ".repeat(depth);
    let empty = Map::new();
    let props_in = tree.get("props").and_then(|p| p.as_object()).unwrap_or(&empty);
    let child_prop = props_in.get("children");
    let props: Vec<String> = props_in
        .iter()
        .filter(|(k, _)| k.as_str() != "children")
        .map(|(k, v)| match v {
            Value::String(t) if !t.contains(['{', '}', '"', '<', '>', '&', '\n']) => format!("{k}=\"{t}\""),
            Value::Bool(true) => k.clone(),
            other => format!("{k}={{{}}}", jsx_value(other, depth + 1)),
        })
        .collect();
    let kids_v = match tree.get("children").filter(|c| !c.is_null()).or(child_prop.filter(|c| !c.is_null())) {
        Some(Value::Array(a)) => a.clone(),
        Some(other) => vec![other.clone()],
        None => vec![],
    };
    let tag = format!("C.{}", tree["__element"].as_str().unwrap_or(""));
    let open = format!("<{tag}{}", if props.is_empty() { String::new() } else { format!(" {}", props.join(" ")) });
    if kids_v.is_empty() {
        return format!("{open} />");
    }
    let inner: Vec<String> = kids_v
        .iter()
        .map(|k| if is_element(k) { format!("{pad}  {}", jsx(k, depth + 1)) } else { format!("{pad}  {{{}}}", jsx_value(k, depth + 1)) })
        .collect();
    format!("{open}>\n{}\n{pad}</{tag}>", inner.join("\n"))
}

/// `componentTable(project, trees)`: the page's imports and its table `C`.
fn component_table(project: &ThemeProject, trees: &Value) -> Vec<String> {
    let mut names = Vec::new();
    element_names(trees, &mut names);
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let mut by_module: Vec<(String, Vec<String>)> = Vec::new();
    for name in names {
        let spec = import_path_of(project, &name).unwrap_or_default();
        match by_module.iter_mut().find(|(sp, _)| *sp == spec) {
            Some((_, list)) => list.push(name),
            None => by_module.push((spec, vec![name])),
        }
    }
    let all: Vec<&String> = by_module.iter().flat_map(|(_, l)| l.iter()).collect();
    let mut out: Vec<String> = by_module.iter().map(|(spec, list)| format!("import {{{}}} from {};", list.join(", "), jss(spec))).collect();
    out.push(String::new());
    out.push("type Part = React.ComponentType<{children?: React.ReactNode} & Record<string, unknown>>;".into());
    out.push(format!("const C = {{{}}};", all.iter().map(|n| format!("{n}: {n} as unknown as Part")).collect::<Vec<_>>().join(", ")));
    out
}

const SAFE: [&str; 10] = [
    "/** Shows a short note for a component that throws, so the rest of the page renders. */",
    "class Safe extends React.Component<{name: string, children: React.ReactNode}, {failed: boolean}> {",
    "  override state = {failed: false};",
    "  static getDerivedStateFromError() {",
    "    return {failed: true};",
    "  }",
    "  override render() {",
    "    return this.state.failed ? <div className=\"tp-note\">{this.props.name} could not render here</div> : this.props.children;",
    "  }",
    "}",
];

/// `SAMPLE_SEARCH_ITEMS` (api/theme-edit/_catalog.mjs).
const SAMPLE_SEARCH_ITEMS: [(&str, &str); 4] = [("design", "Design"), ("engineering", "Engineering"), ("research", "Research"), ("marketing", "Marketing")];

/// `SAMPLE_SOURCE_LINES`: the search source the page hands a part that
/// needs one.
fn sample_source_lines() -> Vec<String> {
    let mut out = vec!["const SAMPLE_ITEMS = [".to_string()];
    out.extend(SAMPLE_SEARCH_ITEMS.iter().map(|(id, label)| format!("  {{id: {}, label: {}}},", jss(id), jss(label))));
    out.extend(
        [
            "];",
            "const SAMPLE_SOURCE = {",
            "  search: (query: string) => SAMPLE_ITEMS.filter(item => item.label.toLowerCase().includes(query.toLowerCase())),",
            "  bootstrap: () => SAMPLE_ITEMS,",
            "  cancel: () => {},",
            "};",
        ]
        .iter()
        .map(|x| x.to_string()),
    );
    out
}

/// The doc props of a component (`project.components[name].props`).
fn doc_props<'a>(project: &'a ThemeProject, name: &str) -> Option<&'a Map<String, Value>> {
    project.components().get(name).and_then(|c| c.get("props")).and_then(|p| p.as_object())
}

/// A tree with its element's props and children mapped by `f`.
fn map_element(v: &Value, f: &dyn Fn(&Value) -> Value, add: &dyn Fn(&str, &mut Map<String, Value>)) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.iter().map(|x| map_element(x, f, add)).collect()),
        Value::Object(m) if is_element(v) => {
            let mut props: Map<String, Value> = m.get("props").and_then(|p| p.as_object()).into_iter().flatten().map(|(k, x)| (k.clone(), f(x))).collect();
            add(m["__element"].as_str().unwrap_or(""), &mut props);
            let mut out = m.clone();
            out.insert("props".into(), Value::Object(props));
            if let Some(c) = m.get("children") {
                out.insert("children".into(), f(c));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// `withSources(project, v)`: every part that requires a search source and
/// has none gets the page's sample source.
fn with_sources(project: &ThemeProject, v: &Value) -> Value {
    map_element(v, &|x| with_sources(project, x), &|name, props| {
        for (k, d) in doc_props(project, name).into_iter().flatten() {
            let required = d.get("required") == Some(&Value::Bool(true));
            let search = d.get("type").and_then(|t| t.as_str()).map_or(false, |t| t.starts_with("SearchSource"));
            if required && search && !props.contains_key(k) {
                props.insert(k.clone(), code("SAMPLE_SOURCE"));
            }
        }
    })
}

/// `CONTROLLED`: parts a sample gives a value, which call onChange on a click.
const CONTROLLED: [&str; 9] = ["TabList", "SegmentedControl", "RadioList", "Switch", "CheckboxInput", "Selector", "TextInput", "TextArea", "NumberInput"];

/// `withHandlers(v, project)`: a controlled part with a value and no
/// onChange gets one that does nothing, and so does a callback its doc
/// requires.
pub fn with_handlers(v: &Value, project: Option<&ThemeProject>) -> Value {
    map_element(v, &|x| with_handlers(x, project), &|name, props| {
        let falsy = |x: Option<&Value>| match x {
            None | Some(Value::Null) | Some(Value::Bool(false)) => true,
            Some(Value::String(t)) => t.is_empty(),
            Some(Value::Number(n)) => n.as_f64().map_or(false, |f| f == 0.0 || f.is_nan()),
            _ => false,
        };
        if CONTROLLED.contains(&name) && props.contains_key("value") && falsy(props.get("onChange")) {
            props.insert("onChange".into(), code("() => {}"));
        }
        for (k, d) in project.and_then(|pr| doc_props(pr, name)).into_iter().flatten() {
            let on = k.strip_prefix("on").and_then(|r| r.chars().next()).map_or(false, |c| c.is_ascii_uppercase());
            if on && d.get("required") == Some(&Value::Bool(true)) && !props.contains_key(k) {
                props.insert(k.clone(), code("function () {}"));
            }
        }
    })
}

/// `usesSource(v)`: a tree uses the page's sample search source.
fn uses_source(v: &Value) -> bool {
    if let Some(c) = code_of(v) {
        return c == "SAMPLE_SOURCE";
    }
    match v {
        Value::Array(a) => a.iter().any(uses_source),
        Value::Object(m) => m.values().any(uses_source),
        _ => false,
    }
}

const CELL: [&str; 20] = [
    "function Cell({name, children}: {name: string, children: React.ReactNode}) {",
    "  const ref = React.useRef<HTMLDivElement>(null);",
    "  const [empty, setEmpty] = React.useState(false);",
    "  React.useEffect(() => {",
    "    const row = ref.current?.querySelector('.tp-row');",
    "    if (!row) return;",
    "    const shown = Array.from(row.querySelectorAll('.tp-item > :not(.tp-label)')).some(el => {",
    "      const box = el.getBoundingClientRect();",
    "      return (box.width > 0 && box.height > 0 && (box.width > 2 || box.height > 2)) || (el.textContent ?? '').trim() !== '';",
    "    });",
    "    setEmpty(!shown);",
    "  }, []);",
    "  return (",
    "    <div ref={ref} className=\"tp-cell\">",
    "      <div className=\"tp-name\">{name}</div>",
    "      {children}",
    "      {empty ? <div className=\"tp-note\">{name} shows nothing on its own here: it needs content or a trigger</div> : null}",
    "    </div>",
    "  );",
    "}",
];

/// `C.showsCorners(target)`: whether a part shows an edge whose corners a
/// radius rounds.
fn shows_corners(c: &Compiler, target: &str) -> bool {
    let Some(own) = c.map.get(target).and_then(|m| m.get("own")).and_then(|o| o.as_object()) else { return true };
    let corners = crate::commands::experimental::theme_editor::tables::groups().get("corners").cloned().unwrap_or_default();
    let border = regress::Regex::new(r"^border(-(top|right|bottom|left|block|inline))?(-width)?$").expect("pattern");
    let strs = |v: &Value, k: &str| -> Vec<String> { v.get(k).and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
    for (prop, v) in own {
        if corners.contains(prop) || prop == "box-shadow" {
            return true;
        }
        if border.find(prop).is_some() && strs(v, "values").iter().any(|x| !matches!(x.as_str(), "0" | "0px" | "none")) {
            return true;
        }
        if matches!(prop.as_str(), "background-color" | "background" | "background-image") {
            let always = v.get("tokens").and_then(|t| t.as_object()).into_iter().flatten().any(|(tok, conds)| {
                tok != "--color-background-body" && conds.as_array().map_or(false, |a| a.iter().any(|c| c.as_str() == Some("always")))
            });
            let raw = strs(v, "values").iter().any(|x| !(x.contains("var(") || x.contains("transparent") || x.contains("inherit") || x.contains("none")));
            if always || raw {
                return true;
            }
        }
    }
    false
}

/// `COLOR_PROP_PARTS`.
const COLOR_PROP_PARTS: [&str; 3] = ["text", "heading", "link"];

/// `changeLine(project, C, name, theme)`: the command that changes a
/// component most, from what its main part reads.
fn change_line(project: &ThemeProject, c: &Compiler, name: &str, theme: Option<&str>) -> Option<String> {
    let keys: Vec<String> = project.targets.borrow().iter().filter(|t| t["component"].as_str() == Some(name)).filter_map(|t| t["key"].as_str().map(String::from)).collect();
    let mut kebab = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (i, ch) in chars.iter().enumerate() {
        if i > 0 && ch.is_ascii_uppercase() && (chars[i - 1].is_ascii_lowercase() || chars[i - 1].is_ascii_digit()) {
            kebab.push('-');
        }
        kebab.push(*ch);
    }
    let kebab = kebab.to_lowercase();
    let part = if keys.contains(&kebab) { kebab } else { keys.first()?.clone() };
    let t = theme.unwrap_or("<theme>");
    for (aspect, value) in [("background", "\"<color>\""), ("border", "\"1px solid <color>\""), ("text", "\"<color>\"")] {
        if c.part_reads(&part, Some(aspect)).is_empty() {
            continue;
        }
        let entry = c.map.get(&part);
        let line_token = if aspect == "background"
            && entry.and_then(|m| m.get("line")).and_then(|l| l.as_array()).map_or(false, |l| l.iter().any(|x| x.as_str() == Some("background-color")))
        {
            entry.and_then(|m| m["own"]["background-color"]["tokens"].as_object()).and_then(|t| t.keys().next().cloned())
        } else {
            None
        };
        if let Some(tok) = line_token {
            return Some(format!("{P} set {t} {tok} {value} --on {part}"));
        }
        let direct = match aspect {
            "background" => "background",
            "border" => "border",
            _ => "color",
        };
        return Some(if aspect == "text" && COLOR_PROP_PARTS.contains(&part.as_str()) {
            format!("{P} set {t} --color-text-primary {value}")
        } else {
            format!("{P} set {t} {direct} {value} --on {part}")
        });
    }
    if shows_corners(c, &part) {
        return Some(format!("{P} set {t} corners round --on {part}"));
    }
    Some(format!("{P} how {part}"))
}

/// `PAGE_SKIP`: layers closed until opened, and a frame with no content.
const PAGE_SKIP: [&str; 5] = ["AspectRatio", "BottomSheet", "BottomSheetSwitcher", "Drawer", "Lightbox"];

/// `GROUP_TITLES`.
fn group_title(g: &str) -> &str {
    match g {
        "data" => "data display",
        "overlays" => "overlays (shown open)",
        other => other,
    }
}

/// `componentsPageSource(project, {theme, C})`: every component grouped,
/// each variant side by side, overlays open.
pub fn components_page_source(project: &ThemeProject, theme: Option<&str>, c: Option<&Compiler>) -> R<String> {
    let comps = project.components();
    let showcase = crate::commands::experimental::theme_editor::preview::showcase_items(project, None)?;
    let truthy = |v: Option<&Value>| crate::commands::experimental::theme_editor::jsv::truthy(v);
    let mut items: Vec<Value> = Vec::new();
    for it in showcase.items {
        let name = it["name"].as_str().unwrap_or("").to_string();
        let comp = comps.get(&name);
        if it["group"].as_str() == Some("pages") || truthy(it.get("states")) || comp.is_none() || PAGE_SKIP.contains(&name.as_str()) || truthy(comp.and_then(|c| c.get("overlay"))) {
            continue;
        }
        let Some(named) = with_core_names(project, it.get("tree").unwrap_or(&Value::Null)) else { continue };
        let tree = with_handlers(&with_sources(project, &named), Some(project));
        let mut m = it.as_object().cloned().unwrap_or_default();
        m.insert("tree".into(), tree);
        items.push(Value::Object(m));
    }
    let mut groups: Vec<(String, Vec<(String, Vec<Value>)>)> = Vec::new();
    for it in &items {
        let g = it.get("group").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let name = it["name"].as_str().unwrap_or("").to_string();
        let gi = match groups.iter().position(|(k, _)| *k == g) {
            Some(i) => i,
            None => {
                groups.push((g, Vec::new()));
                groups.len() - 1
            }
        };
        let cells = &mut groups[gi].1;
        let ci = match cells.iter().position(|(k, _)| *k == name) {
            Some(i) => i,
            None => {
                cells.push((name, Vec::new()));
                cells.len() - 1
            }
        };
        let list = &mut cells[ci].1;
        if !list.iter().any(|x| x.get("label") == it.get("label")) {
            list.push(it.clone());
        }
    }
    let sections: Vec<String> = groups
        .iter()
        .map(|(g, cells)| {
            let cells: Vec<String> = cells
                .iter()
                .map(|(name, list)| {
                    let layout = comps.get(name).and_then(|c| c.get("category")).and_then(|c| c.as_str()) == Some("Layout");
                    let body: Vec<String> = list
                        .iter()
                        .map(|it| {
                            let label = it.get("label").and_then(|l| l.as_str()).unwrap_or("");
                            format!(
                                "          <div className=\"{}\">{}\n            <Safe name={}>\n              {}\n            </Safe>\n          </div>",
                                if layout { "tp-item tp-fill" } else { "tp-item" },
                                if label.is_empty() { String::new() } else { format!("\n            <div className=\"tp-label\">{label}</div>") },
                                jss(name),
                                jsx(&it["tree"], 7)
                            )
                        })
                        .collect();
                    let line = c.and_then(|c| change_line(project, c, name, theme));
                    format!(
                        "        <Cell name={}>\n          <div className=\"tp-row\">\n{}\n          </div>{}\n        </Cell>",
                        jss(name),
                        body.join("\n"),
                        line.map(|l| format!("\n          <code className=\"tp-cmd\">{{{}}}</code>", jss(&l))).unwrap_or_default()
                    )
                })
                .collect();
            format!(
                "      <section>\n        <h2 className=\"tp-group\">{}</h2>\n        <div className=\"tp-grid\">\n{}\n        </div>\n      </section>",
                group_title(g),
                cells.join("\n")
            )
        })
        .collect();
    let css = ".tp-group{font:600 14px ui-monospace,monospace;margin:16px 14px 0;opacity:.75}.tp-grid{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:14px;padding:14px;align-items:start}.tp-cell{border:1px dashed #8885;padding:10px;overflow:hidden}.tp-name{font:600 12px ui-monospace,monospace;opacity:.6;margin-bottom:8px}.tp-row{display:flex;flex-wrap:wrap;gap:10px;align-items:flex-start}.tp-fill{flex:1 1 100%;max-height:300px;overflow:auto}.tp-label{font:10px ui-monospace,monospace;opacity:.5}.tp-cmd{display:block;margin-top:10px;font:10px ui-monospace,monospace;opacity:.75;overflow-wrap:break-word}.tp-note{font:11px ui-monospace,monospace;opacity:.6;padding:6px 8px;border:1px dashed #8886}";
    let trees = Value::Array(items.iter().map(|it| it["tree"].clone()).collect());
    let mut lines: Vec<String> = vec![
        "// Written by `astryx experimental theme preview add`: every component grouped, each variant side by side, overlays open.".into(),
        "'use client';".into(),
        String::new(),
        "import * as React from 'react';".into(),
    ];
    lines.extend(component_table(project, &trees));
    lines.push(String::new());
    lines.extend(SAFE.iter().map(|x| x.to_string()));
    lines.push(String::new());
    lines.extend(CELL.iter().map(|x| x.to_string()));
    lines.push(String::new());
    if uses_source(&Value::Array(items.clone())) {
        lines.extend(sample_source_lines());
        lines.push(String::new());
    }
    lines.extend(["export default function ComponentsPage() {".to_string(), "  return (".into(), "    <div>".into(), format!("      <style>{{{}}}</style>", jss(css))]);
    lines.push(sections.join("\n"));
    lines.extend(["    </div>".to_string(), "  );".into(), "}".into(), String::new()]);
    Ok(lines.join("\n"))
}

/// `surface(props, name)` of _overview.mjs.
fn surface(props: Value, name: &str) -> Value {
    let mut pr = props.as_object().cloned().unwrap_or_default();
    pr.insert("minHeight".into(), Value::from(120));
    h(
        "Card",
        Value::Object(pr),
        vec![h(
            "VStack",
            p(r#"{"gap":1}"#),
            vec![
                h("Text", p(r#"{"type":"label"}"#), vec![s(name)]),
                h("Text", p(r#"{"type":"body"}"#), vec![s("Body text reads on this surface.")]),
                h("Text", p(r#"{"type":"supporting"}"#), vec![s("Supporting text, the smallest level.")]),
                h("Link", p(r##"{"href":"#"}"##), vec![s("A link")]),
            ],
        )],
    )
}

/// `OVERVIEW_SECTIONS`: the Overview page's sections, each built to show
/// what themes most often break.
fn overview_sections() -> Vec<(&'static str, Value)> {
    let noop = || code("() => {}");
    let with = |json: &str, extra: Vec<(&str, Value)>| {
        let mut m = p(json).as_object().cloned().unwrap_or_default();
        for (k, v) in extra {
            m.insert(k.into(), v);
        }
        Value::Object(m)
    };
    const LONG: &str = "A long heading that has to wrap onto a second line on most screens, so line height and wrapping show";
    const STATUSES: [&str; 4] = ["info", "success", "warning", "error"];
    let cap = |w: &str| format!("{}{}", w[..1].to_uppercase(), &w[1..]);
    vec![
        (
            "Open layers",
            h(
                "Card",
                p(r#"{"variant":"transparent"}"#),
                vec![h(
                    "Grid",
                    p(r#"{"columns":{"minWidth":280,"repeat":"fit"},"gap":4}"#),
                    vec![
                        h(
                            "Card",
                            p(r#"{"variant":"transparent","minHeight":150}"#),
                            vec![h(
                                "Popover",
                                with(
                                    r#"{"isOpen":true,"hasAutoFocus":false,"label":"Menu","placement":"below"}"#,
                                    vec![(
                                        "content",
                                        h(
                                            "VStack",
                                            p(r#"{"gap":1}"#),
                                            vec![
                                                h("Text", p(r#"{"type":"label"}"#), vec![s("A popover shown open")]),
                                                h("Button", p(r#"{"label":"Rename","variant":"ghost","size":"sm"}"#), vec![]),
                                                h("Button", p(r#"{"label":"Delete","variant":"ghost","size":"sm"}"#), vec![]),
                                            ],
                                        ),
                                    )],
                                ),
                                vec![h("Button", p(r#"{"label":"Anchor","variant":"secondary"}"#), vec![])],
                            )],
                        ),
                        h(
                            "Card",
                            p(r#"{"variant":"transparent","minHeight":150}"#),
                            vec![h(
                                "Tooltip",
                                p(r#"{"isOpen":true,"placement":"below","content":"A tooltip shown open"}"#),
                                vec![h("Button", p(r#"{"label":"Tooltip anchor","variant":"secondary"}"#), vec![])],
                            )],
                        ),
                    ],
                )],
            ),
        ),
        (
            "Type",
            h(
                "VStack",
                p(r#"{"gap":2}"#),
                vec![
                    h("Heading", p(r#"{"level":1,"type":"display-1"}"#), vec![s("Display")]),
                    h("Heading", p(r#"{"level":1}"#), vec![s(LONG)]),
                    h("Heading", p(r#"{"level":2}"#), vec![s("Heading 2")]),
                    h("Heading", p(r#"{"level":3}"#), vec![s("Heading 3")]),
                    h("Text", p(r#"{"type":"large"}"#), vec![s("Large text for introductions.")]),
                    h("Text", p(r#"{"type":"body"}"#), vec![s("Body text: the quick brown fox jumps over the lazy dog. Numbers 0123456789.")]),
                    h("Text", p(r#"{"type":"label"}"#), vec![s("Label text")]),
                    h("Text", p(r#"{"type":"supporting"}"#), vec![s("Supporting text, the smallest size")]),
                    h("Text", p(r#"{"type":"code"}"#), vec![s("const code = true;")]),
                ],
            ),
        ),
        (
            "Surfaces",
            h(
                "Grid",
                p(r#"{"columns":{"minWidth":200,"repeat":"fit"},"gap":3}"#),
                vec![
                    surface(p("{}"), "Card"),
                    surface(p(r#"{"variant":"muted"}"#), "Muted card"),
                    surface(p(r#"{"variant":"blue"}"#), "Colored card"),
                    surface(p(r#"{"variant":"transparent"}"#), "Page surface"),
                ],
            ),
        ),
        ("Buttons", {
            let mut rows: Vec<Value> = ["sm", "md", "lg"]
                .iter()
                .map(|size| {
                    h(
                        "HStack",
                        p(r#"{"gap":2,"align":"center","wrap":"wrap"}"#),
                        ["primary", "secondary", "ghost", "destructive"]
                            .iter()
                            .map(|variant| {
                                let mut m = Map::new();
                                m.insert("label".into(), s(&format!("{variant} {size}")));
                                m.insert("variant".into(), s(variant));
                                m.insert("size".into(), s(size));
                                h("Button", Value::Object(m), vec![])
                            })
                            .collect(),
                    )
                })
                .collect();
            rows.push(h(
                "HStack",
                p(r#"{"gap":2,"align":"center","wrap":"wrap"}"#),
                vec![
                    h("Button", p(r#"{"label":"Disabled","variant":"primary","isDisabled":true}"#), vec![]),
                    h("Button", p(r#"{"label":"Disabled","variant":"secondary","isDisabled":true}"#), vec![]),
                    h("Button", p(r#"{"label":"Loading","variant":"primary","isLoading":true}"#), vec![]),
                    h("Button", p(r#"{"label":"A very long button label that must truncate","variant":"secondary","width":180}"#), vec![]),
                ],
            ));
            h("VStack", p(r#"{"gap":2}"#), rows)
        }),
        (
            "Inputs",
            h(
                "Grid",
                p(r#"{"columns":{"minWidth":220,"repeat":"fit"},"gap":3}"#),
                vec![
                    h("TextInput", p(r#"{"label":"Default","value":"Jordan Lee"}"#), vec![]),
                    h("TextInput", p(r#"{"label":"Placeholder","value":"","placeholder":"Type to search"}"#), vec![]),
                    h("TextInput", p(r#"{"label":"Error","value":"not-an-email","status":{"type":"error","message":"Enter a valid email address"}}"#), vec![]),
                    h("TextInput", p(r#"{"label":"Disabled","value":"Read only","isDisabled":true}"#), vec![]),
                    h(
                        "Selector",
                        with(r#"{"label":"Selector","value":"week","options":[{"value":"day","label":"Day"},{"value":"week","label":"Week"},{"value":"month","label":"Month"}]}"#, vec![("onChange", noop())]),
                        vec![],
                    ),
                    h(
                        "VStack",
                        p(r#"{"gap":2}"#),
                        vec![
                            h("CheckboxInput", with(r#"{"label":"Checked","value":true}"#, vec![("onChange", noop())]), vec![]),
                            h("CheckboxInput", with(r#"{"label":"Unchecked","value":false}"#, vec![("onChange", noop())]), vec![]),
                            h("Switch", with(r#"{"label":"On","value":true}"#, vec![("onChange", noop())]), vec![]),
                            h("Switch", with(r#"{"label":"Off","value":false}"#, vec![("onChange", noop())]), vec![]),
                        ],
                    ),
                    h(
                        "RadioList",
                        with(r#"{"label":"Radio","value":"a"}"#, vec![("onChange", noop())]),
                        vec![
                            h("RadioListItem", p(r#"{"value":"a","label":"Selected"}"#), vec![]),
                            h("RadioListItem", p(r#"{"value":"b","label":"Other"}"#), vec![]),
                            h("RadioListItem", p(r#"{"value":"c","label":"Disabled","isDisabled":true}"#), vec![]),
                        ],
                    ),
                ],
            ),
        ),
        (
            "Navigation",
            h(
                "VStack",
                p(r#"{"gap":3}"#),
                vec![
                    h(
                        "TopNav",
                        p(r#"{"label":"Top","heading":"App"}"#),
                        vec![
                            h("TopNavItem", p(r##"{"label":"Selected","href":"#","isSelected":true}"##), vec![]),
                            h("TopNavItem", p(r##"{"label":"Other","href":"#"}"##), vec![]),
                            h("TopNavItem", p(r##"{"label":"Another","href":"#"}"##), vec![]),
                        ],
                    ),
                    h(
                        "TabList",
                        p(r#"{"value":"a"}"#),
                        vec![
                            h("Tab", p(r#"{"value":"a","label":"Selected tab"}"#), vec![]),
                            h("Tab", p(r#"{"value":"b","label":"Other tab"}"#), vec![]),
                            h("Tab", p(r#"{"value":"c","label":"Third tab"}"#), vec![]),
                        ],
                    ),
                    h(
                        "SegmentedControl",
                        with(r#"{"label":"Range","value":"b"}"#, vec![("onChange", noop())]),
                        vec![
                            h("SegmentedControlItem", p(r#"{"value":"a","label":"Day"}"#), vec![]),
                            h("SegmentedControlItem", p(r#"{"value":"b","label":"Week"}"#), vec![]),
                            h("SegmentedControlItem", p(r#"{"value":"c","label":"Month"}"#), vec![]),
                        ],
                    ),
                    h(
                        "SideNav",
                        p(r#"{"label":"Side"}"#),
                        vec![
                            h("SideNavItem", p(r##"{"label":"Selected item","href":"#","isSelected":true}"##), vec![]),
                            h("SideNavItem", p(r##"{"label":"Other item","href":"#"}"##), vec![]),
                        ],
                    ),
                ],
            ),
        ),
        ("Status", {
            let mut badges = vec![h("Badge", p(r#"{"variant":"neutral","label":"Neutral"}"#), vec![])];
            badges.extend(STATUSES.iter().map(|st| {
                let mut m = Map::new();
                m.insert("variant".into(), s(st));
                m.insert("label".into(), s(&cap(st)));
                h("Badge", Value::Object(m), vec![])
            }));
            let dots: Vec<Value> = ["success", "warning", "error", "accent", "neutral"]
                .iter()
                .map(|v| {
                    let mut m = Map::new();
                    m.insert("variant".into(), s(v));
                    m.insert("label".into(), s(v));
                    h("StatusDot", Value::Object(m), vec![])
                })
                .collect();
            let mut kids = vec![h("HStack", p(r#"{"gap":2,"align":"center","wrap":"wrap"}"#), badges), h("HStack", p(r#"{"gap":3,"align":"center","wrap":"wrap"}"#), dots)];
            kids.extend(STATUSES.iter().map(|st| {
                let mut m = Map::new();
                m.insert("status".into(), s(st));
                m.insert("title".into(), s(&format!("A {st} banner")));
                m.insert("description".into(), s("Its text must read on its tinted fill."));
                m.insert("collapsible".into(), Value::Bool(false));
                h("Banner", Value::Object(m), vec![])
            }));
            let mut bars: Vec<Value> = ["accent", "success", "warning", "error"]
                .iter()
                .map(|v| {
                    let mut m = Map::new();
                    m.insert("label".into(), s(v));
                    m.insert("variant".into(), s(v));
                    m.insert("value".into(), Value::from(60));
                    m.insert("width".into(), Value::from(120));
                    h("ProgressBar", Value::Object(m), vec![])
                })
                .collect();
            bars.push(h("Spinner", p(r#"{"size":"md"}"#), vec![]));
            kids.push(h("HStack", p(r#"{"gap":3,"align":"center"}"#), bars));
            h("VStack", p(r#"{"gap":3}"#), kids)
        }),
        (
            "Table",
            h(
                "Table",
                p(r#"{"data":[{"id":1,"task":"Review the quarterly roadmap with every team lead before the planning offsite next week","owner":"Alex","status":"In progress"},{"id":2,"task":"Ship onboarding","owner":"Sam","status":"Done"},{"id":3,"task":"Fix login timeout","owner":"Riley","status":"Blocked"},{"id":4,"task":"Audit color contrast","owner":"Jordan","status":"Planned"}],"idKey":"id","dividers":"rows","textOverflow":"truncate","columns":[{"key":"task","header":"Task (truncates)"},{"key":"owner","header":"Owner"},{"key":"status","header":"Status"}]}"#),
                vec![],
            ),
        ),
    ]
}

/// `overviewPageSource(project, {theme, colors})`: the theme at a glance.
pub fn overview_page_source(project: &ThemeProject, theme: Option<&str>, colors: bool) -> String {
    let sections: Vec<(&str, Value)> = overview_sections()
        .into_iter()
        .filter_map(|(title, tree)| with_core_names(project, &tree).map(|t| (title, with_handlers(&t, Some(project)))))
        .collect();
    let body: Vec<String> = sections
        .iter()
        .map(|(title, tree)| {
            format!(
                "      <section className=\"tp-section\">\n        <h2 className=\"tp-group\">{title}</h2>\n        <Safe name={}>\n          {}\n        </Safe>\n      </section>",
                jss(title),
                jsx(tree, 5)
            )
        })
        .collect();
    let css = concat!(
        ".tp-page{display:grid;gap:20px;padding:24px 24px 160px;color:var(--color-text-primary)}",
        ".tp-group{font:600 13px ui-monospace,monospace;margin:0 0 10px;opacity:.7;text-transform:uppercase;letter-spacing:.04em}",
        ".tp-head{display:flex;flex-wrap:wrap;gap:16px;align-items:end;justify-content:space-between}",
        ".tp-swatches{display:flex;flex-wrap:wrap;gap:8px}",
        ".tp-swatch{display:grid;gap:4px;font:11px ui-monospace,monospace;color:var(--color-text-secondary)}",
        ".tp-chip{width:56px;height:36px;border-radius:var(--radius-element);border:1px solid var(--color-border)}",
        ".tp-note{font:11px ui-monospace,monospace;opacity:.6;padding:6px 8px;border:1px dashed #8886}"
    );
    let trees = Value::Array(sections.iter().map(|(_, t)| t.clone()).collect());
    let mut lines: Vec<String> = vec![
        "// Written by `astryx experimental theme preview add`: the theme at a glance, built to show what themes most often break.".into(),
        "'use client';".into(),
        String::new(),
        "import * as React from 'react';".into(),
    ];
    lines.extend(component_table(project, &trees));
    lines.push(String::new());
    lines.extend(SAFE.iter().map(|x| x.to_string()));
    lines.push(String::new());
    lines.push("/** The main colors, as the theme resolves them. */".into());
    lines.push("const SWATCHES = [".into());
    for (n, t) in [
        ("accent", "--color-accent"),
        ("neutral", "--color-background-surface"),
        ("text", "--color-text-primary"),
        ("info", "--color-info"),
        ("success", "--color-success"),
        ("warning", "--color-warning"),
        ("danger", "--color-error"),
    ] {
        lines.push(format!("  {{name: {}, token: {}}},", jss(n), jss(t)));
    }
    lines.push("];".into());
    lines.push(String::new());
    lines.extend(OVERVIEW_FONT_NAMES.iter().map(|x| x.to_string()));
    lines.extend(
        [
            "export default function OverviewPage() {",
            "  return (",
            "    <div className=\"tp-page\">",
        ]
        .iter()
        .map(|x| x.to_string()),
    );
    lines.push(format!("      <style>{{{}}}</style>", jss(css)));
    lines.extend(["      <header className=\"tp-head\">".to_string(), "        <div>".into()]);
    let heading = match theme {
        Some(t) => format!("{t} at a glance"),
        None => "The theme at a glance".into(),
    };
    lines.push(format!("          <h1 style={{{{margin: 0, fontSize: 28}}}}>{{{}}}</h1>", jss(&heading)));
    lines.extend(
        [
            "          <FontNames />",
            "        </div>",
            "        <div className=\"tp-swatches\">",
            "          {SWATCHES.map(s => (",
            "            <div key={s.name} className=\"tp-swatch\" title={s.token}>",
            "              <div className=\"tp-chip\" style={{background: `var(${s.token})`}} />",
            "              {s.name}",
            "            </div>",
            "          ))}",
        ]
        .iter()
        .map(|x| x.to_string()),
    );
    if colors {
        lines.push("          <div className=\"tp-swatch\" style={{alignSelf: 'center'}}>Every shade: the Colors page</div>".into());
    }
    lines.extend(["        </div>".to_string(), "      </header>".into()]);
    lines.push(body.join("\n"));
    lines.extend(["    </div>".to_string(), "  );".into(), "}".into(), String::new()]);
    lines.join("\n")
}

/// The Overview page's font names component, as the page writes it.
const OVERVIEW_FONT_NAMES: &[&str] = &[
    "/** The first family of the body and heading fonts, read from the theme. */",
    "function FontNames() {",
    "  const ref = React.useRef<HTMLDivElement>(null);",
    "  const [fonts, setFonts] = React.useState('');",
    "  React.useEffect(() => {",
    "    if (!ref.current) return;",
    "    const style = getComputedStyle(ref.current);",
    "    const first = (token: string) => (style.getPropertyValue(token).split(',')[0] ?? '').replace(/[\"']/g, '').trim() || 'default';",
    "    // A family the browser does not have measures as its fallback does.",
    "    const GENERIC = /^(default|serif|sans-serif|monospace|cursive|fantasy|system-ui|ui-[a-z-]+|math|emoji|fangsong)$/i;",
    "    const missing = (family: string) => {",
    "      if (GENERIC.test(family)) return false;",
    "      const ctx = document.createElement('canvas').getContext('2d');",
    "      if (!ctx) return false;",
    "      const sample = 'mmmmmmmmmwwwwwww1234567890';",
    "      return ['monospace', 'serif'].every(fallback => {",
    "        ctx.font = `48px ${fallback}`;",
    "        const plain = ctx.measureText(sample).width;",
    "        ctx.font = `48px \"${family}\", ${fallback}`;",
    "        return ctx.measureText(sample).width === plain;",
    "      });",
    "    };",
    "    const shown = (token: string) => { const f = first(token); return missing(f) ? `${f} (not installed here)` : f; };",
    "    const write = () => setFonts(`Body: ${shown('--font-family-body')}. Headings: ${shown('--font-family-heading')}.`);",
    "    write();",
    "    // Read again when the theme changes live (a stylesheet or theme",
    "    // update while the page is open) and when a font finishes loading.",
    "    document.fonts?.ready.then(write);",
    "    document.fonts?.addEventListener?.('loadingdone', write);",
    "    let queued = 0;",
    "    const soon = () => { if (!queued) queued = requestAnimationFrame(() => { queued = 0; write(); }); };",
    "    const watch = new MutationObserver(soon);",
    "    watch.observe(document.head, {childList: true, subtree: true, characterData: true});",
    "    watch.observe(document.documentElement, {attributes: true, subtree: true, attributeFilter: ['style', 'class', 'data-theme']});",
    "    return () => {",
    "      watch.disconnect();",
    "      cancelAnimationFrame(queued);",
    "      document.fonts?.removeEventListener?.('loadingdone', write);",
    "    };",
    "  }, []);",
    "  return (",
    "    <div ref={ref} style={{color: 'var(--color-text-secondary)', fontSize: 13}}>",
    "      {fonts}",
    "    </div>",
    "  );",
    "}",
    "",
];

/// The theme a preview route wears.
pub struct RouteTheme {
    pub name: String,
    pub module: String,
    pub css: Vec<String>,
    /// `system`, `light` or `dark`.
    pub mode: Option<String>,
}

/// `previewRouteSource({pages, theme, by})`: the route, an app shell with a
/// side nav item per page.
pub fn preview_route_source(pages: &[(String, String, String)], theme: Option<&RouteTheme>, by: &str) -> String {
    let name = theme.map(|t| t.name.as_str()).unwrap_or("app theme");
    let one_mode = theme.and_then(|t| t.mode.as_deref()).filter(|m| *m != "system");
    let mode: Vec<String> = if theme.is_some() && one_mode.is_none() {
        [
            "          <SegmentedControl label=\"Color mode\" size=\"sm\" value={mode} onChange={v => setMode(v as Mode)}>",
            "            <SegmentedControlItem value=\"light\" label=\"Light\" />",
            "            <SegmentedControlItem value=\"dark\" label=\"Dark\" />",
            "            <SegmentedControlItem value=\"system\" label=\"System\" />",
            "          </SegmentedControl>",
        ]
        .iter()
        .map(|x| x.to_string())
        .collect()
    } else {
        Vec::new()
    };
    let mut shell: Vec<String> = vec![
        "      <div style={FRAME}>".into(),
        "      <AppShell".into(),
        "        height=\"fill\"".into(),
        "        topNav={".into(),
        format!("          <TopNav label=\"Theme preview\" heading={{<TopNavHeading heading={{{}}} />}} endContent={{", jss(name)),
    ];
    if mode.is_empty() {
        shell.push("          null".into());
    } else {
        shell.extend(mode.iter().cloned());
    }
    shell.extend(
        [
            "          } />",
            "        }",
            "        sideNav={",
            "          <SideNav>",
            "            {PAGES.map(p => (",
            "              <SideNavItem key={p.id} label={p.label} isSelected={p.id === current.id} href={`?page=${p.id}`} onClick={e => { if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return; e.preventDefault(); go(p.id); }} />",
            "            ))}",
            "          </SideNav>",
            "        }>",
            "        {ready ? <current.Page /> : null}",
            "      </AppShell>",
            "      </div>",
        ]
        .iter()
        .map(|x| x.to_string()),
    );
    let mut lines: Vec<String> = vec![
        format!("// Written by `{by}`. `preview add`, `preview remove` and"),
        "// theme-preview.json keep it: edit the list with those commands, not by hand.".into(),
        "'use client';".into(),
        String::new(),
        "import * as React from 'react';".into(),
        "import {AppShell} from '@astryxdesign/core/AppShell';".into(),
        "import {SideNav, SideNavItem} from '@astryxdesign/core/SideNav';".into(),
        "import {TopNav, TopNavHeading} from '@astryxdesign/core/TopNav';".into(),
    ];
    if let Some(t) = theme {
        if !mode.is_empty() {
            lines.push("import {SegmentedControl, SegmentedControlItem} from '@astryxdesign/core/SegmentedControl';".into());
        }
        lines.push("import {Theme} from '@astryxdesign/core/theme';".into());
        let module = t.module.strip_suffix(".js").unwrap_or(&t.module);
        lines.push(format!("import {{{}Theme as theme}} from {};", crate::commands::experimental::theme::compile::camel(&t.name), jss(module)));
        lines.extend(t.css.iter().map(|c| format!("import {};", jss(c))));
    }
    for (i, (_, _, file)) in pages.iter().enumerate() {
        lines.push(format!("import Page{i} from {};", jss(&format!("./{file}"))));
    }
    lines.push(String::new());
    if theme.is_some() {
        lines.push("type Mode = 'light' | 'dark' | 'system';".into());
        lines.push(String::new());
    }
    lines.extend(
        [
            "const FRAME: React.CSSProperties = {",
            "  position: 'fixed',",
            "  inset: 0,",
            "  overflow: 'auto',",
            "  overscrollBehavior: 'none',",
            "  background: 'var(--color-background-body)',",
            "  color: 'var(--color-text-primary)',",
            "};",
            "",
            "const PAGES = [",
        ]
        .iter()
        .map(|x| x.to_string()),
    );
    for (i, (id, label, _)) in pages.iter().enumerate() {
        lines.push(format!("  {{id: {}, label: {}, Page: Page{i}}},", jss(id), jss(label)));
    }
    lines.extend(
        [
            "];",
            "",
            "export default function ThemePreviewPage() {",
            "  const [page, setPage] = React.useState(PAGES[0]?.id);",
            "  const fromUrl = () => new URLSearchParams(window.location.search).get('page');",
            "  React.useEffect(() => {",
            "    const sync = () => { const id = fromUrl(); setPage(id && PAGES.some(p => p.id === id) ? id : PAGES[0]?.id); };",
            "    sync();",
            "    window.addEventListener('popstate', sync);",
            "    return () => window.removeEventListener('popstate', sync);",
            "  }, []);",
            "  const go = (id: string) => {",
            "    setPage(id);",
            "    const url = new URL(window.location.href);",
            "    url.searchParams.set('page', id);",
            "    window.history.pushState(null, '', url);",
            "  };",
            "  const [ready, setReady] = React.useState(false);",
            "  React.useEffect(() => setReady(true), []);",
        ]
        .iter()
        .map(|x| x.to_string()),
    );
    if theme.is_some() {
        lines.push(match one_mode {
            Some(m) => format!("  const mode: Mode = {};", jss(m)),
            None => "  const [mode, setMode] = React.useState<Mode>('system');".into(),
        });
    }
    lines.push("  const current = (PAGES.find(p => p.id === page) ?? PAGES[0]) as (typeof PAGES)[number];".into());
    lines.push("  return (".into());
    if theme.is_some() {
        lines.push("    <Theme theme={theme} mode={mode}>".into());
        lines.extend(shell);
        lines.push("    </Theme>".into());
    } else {
        lines.push("    <>".into());
        lines.extend(shell);
        lines.push("    </>".into());
    }
    lines.extend(["  );".to_string(), "}".into(), String::new()]);
    lines.join("\n")
}

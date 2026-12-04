//! Port of `clients/cli/lib/component-format.mjs`: render component docs as
//! the terminal text views (full, compact, brief, props, brief-all).

use super::jsv::{arr, at, has_key, has_len, or_str, s, str_or_empty, tpl, truthy};
use crate::json::Value;
use crate::text::string_utils::first_sentence;
use crate::text::{js_len, js_slice};

fn target_key(target: &Value) -> String {
    let cn = tpl(target.get("className"));
    cn.strip_prefix("astryx-").map(String::from).unwrap_or(cn)
}

/// `data-${name.replace(/([a-z0-9])([A-Z])/g, '$1-$2').toLowerCase()}`.
fn data_attr_for_name(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        out.push(c);
        if (c.is_ascii_lowercase() || c.is_ascii_digit()) && i + 1 < chars.len() && chars[i + 1].is_ascii_uppercase() {
            out.push('-');
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        i += 1;
    }
    format!("data-{}", out.to_lowercase())
}

fn str_list(v: Option<&Value>) -> Vec<String> {
    arr(v).iter().map(|x| tpl(Some(x))).collect()
}

fn target_data_attributes(target: &Value) -> Vec<String> {
    let mut out: Vec<String> = str_list(target.get("visualProps")).iter().map(|n| data_attr_for_name(n)).collect();
    out.extend(str_list(target.get("states")).iter().map(|n| data_attr_for_name(n)));
    out
}

/// `mdCell(value)`: `String(value ?? '')` with `|` escaped.
pub fn md_cell(v: Option<&Value>) -> String {
    str_or_empty(v).replace('|', "\\|")
}

/// `formatExample(ex, hashes)`: an optional heading and a code block. A setup
/// example says so in its heading, because it does not run on its own.
fn format_example(ex: &Value, hashes: &str) -> Vec<String> {
    let mut lines = Vec::new();
    if s(ex.get("kind")) == Some("setup") {
        let label = match ex.get("label") {
            None | Some(Value::Null) => "Setup".to_string(),
            Some(v) if super::jsv::is_undef(v) => "Setup".to_string(),
            Some(v) => tpl(Some(v)),
        };
        lines.push(format!("{hashes} {label} (setup, code only)\n"));
    } else if truthy(ex.get("label")) {
        lines.push(format!("{hashes} {}\n", tpl(ex.get("label"))));
    }
    lines.push(format!("```tsx\n{}\n```\n", tpl(ex.get("code"))));
    lines
}

/// `formatPropsList(props, {whole})`: one prop per line, with its type,
/// default, markers and description (whole, or its first sentence).
fn format_props_list(props: Option<&Value>, whole: bool) -> String {
    let list = match props {
        Some(Value::Array(a)) if !a.is_empty() => a,
        _ => return String::new(),
    };
    list.iter()
        .map(|p| {
            let def = if truthy(p.get("default")) { format!(" = `{}`", tpl(p.get("default"))) } else { String::new() };
            let req = if truthy(p.get("required")) { " **(required)**" } else { "" };
            let stab = if s(p.get("stability")) == Some("experimental") { " **(experimental)**" } else { "" };
            let full = str_or_empty(p.get("description"));
            let description = if whole { full } else { first_sentence(&full) };
            let tail = if description.is_empty() { String::new() } else { format!(" - {description}") };
            format!("- `{}`: `{}`{def}{req}{stab}{tail}", tpl(p.get("name")), str_or_empty(p.get("type")))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// JS `a === b` for two doc fields that hold strings (or are missing).
fn same_field(a: Option<&Value>, b: Option<&Value>) -> bool {
    let undef = |v: Option<&Value>| v.is_none_or(super::jsv::is_undef);
    match (a, b) {
        _ if undef(a) && undef(b) => true,
        (Some(x), Some(y)) if !x.is_object() && !x.is_array() => x == y,
        _ => false,
    }
}

/// `isOwnEntry(docs, comp)`: the family entry is the read's own component.
fn is_own_entry(docs: &Value, comp: &Value) -> bool {
    has_key(docs, "props") && same_field(comp.get("name"), docs.get("name"))
}

/// `propsPlan(docs, propsCommand)`: whether a read prints prop descriptions
/// whole, and the pointer line it prints when it cuts them.
fn props_plan(docs: &Value, props_command: Option<&str>, run: &str) -> (bool, Vec<String>) {
    let Some(cmd) = props_command else { return (true, Vec::new()) };
    let mut props: Vec<&Value> = arr(docs.get("props")).iter().collect();
    for c in arr(docs.get("components")) {
        if !is_own_entry(docs, c) {
            props.extend(arr(c.get("props")).iter());
        }
    }
    let mut saved: i64 = 0;
    for p in props {
        let flat = collapse_ws(&str_or_empty(p.get("description")));
        saved += js_len(&flat) as i64 - js_len(&first_sentence(&flat)) as i64;
    }
    let pointer = format!("Each prop description's first sentence; `{run} {cmd}` prints them whole.\n");
    if saved > js_len(&pointer) as i64 { (false, vec![pointer]) } else { (true, Vec::new()) }
}

/// `text.replace(/\s+/g, ' ').trim()`.
fn collapse_ws(text: &str) -> String {
    let mut out = String::new();
    let mut in_ws = false;
    for c in text.chars() {
        if crate::discovery::paths::js_ws(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out.trim_matches(' ').to_string()
}

/// `formatBestPractices(practices)`: runs of Do and Don't items, each run
/// under its label line.
pub fn format_best_practices(practices: Option<&Value>) -> Vec<String> {
    if !has_len(practices) {
        return Vec::new();
    }
    let mut lines = vec!["## Best Practices\n".to_string()];
    let mut label = "";
    for bp in arr(practices) {
        let next = if truthy(bp.get("guidance")) { "Do:" } else { "Don't:" };
        if next != label {
            if !label.is_empty() {
                lines.push(String::new());
            }
            lines.push(next.to_string());
            label = next;
        }
        lines.push(format!("- {}", tpl(bp.get("description"))));
    }
    lines.push(String::new());
    lines
}

/// `formatAccessibility(accessibility, heading)`.
pub fn format_accessibility(acc: Option<&Value>, heading: &str) -> Vec<String> {
    let items = match acc {
        Some(Value::Array(a)) if !a.is_empty() => a,
        _ => return Vec::new(),
    };
    let mut out = vec![format!("{heading} Accessibility\n")];
    for item in items {
        out.push(format!("- **{}:** {}", tpl(item.get("name")), tpl(item.get("description"))));
    }
    out.push(String::new());
    out
}

/// `formatSubComponent(comp, whole, ownProps)`.
fn format_sub_component(comp: &Value, whole: bool, own_props: bool, run: &str) -> Vec<String> {
    let mut out = vec![format!("### {}\n", tpl(comp.get("name")))];
    if truthy(comp.get("description")) {
        out.push(format!("{}\n", tpl(comp.get("description"))));
    }
    out.extend(format_accessibility(at(comp, &["usage", "accessibility"]), "####"));
    if own_props {
        return out;
    }
    let list = format_props_list(comp.get("props"), whole);
    if !list.is_empty() {
        out.push(format!("{list}\n"));
    } else {
        out.push(format!("See `{run} component {}` for props and usage.\n", tpl(comp.get("name"))));
    }
    out
}

/// `isBareReference(comp)`: the entry is only a name.
fn is_bare_reference(comp: &Value) -> bool {
    !truthy(comp.get("description"))
        && !has_len(comp.get("props"))
        && !has_len(at(comp, &["usage", "accessibility"]))
        && !has_len(comp.get("examples"))
}

/// `formatSubComponents(components, exampleHashes, whole, docs)`.
fn format_sub_components(components: &[Value], example_hashes: Option<&str>, whole: bool, docs: Option<&Value>, run: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let flush = |out: &mut Vec<String>, names: &mut Vec<String>| {
        if names.len() == 1 {
            out.push(format!("See `{run} component {}` for its props and usage.\n", names[0]));
        } else if names.len() > 1 {
            out.push(format!("Read each with `{run} component <Name>`: {}.\n", names.join(", ")));
        }
        names.clear();
    };
    for comp in components {
        if is_bare_reference(comp) {
            names.push(tpl(comp.get("name")));
            continue;
        }
        flush(&mut out, &mut names);
        out.extend(format_sub_component(comp, whole, docs.is_some_and(|d| is_own_entry(d, comp)), run));
        if let Some(h) = example_hashes {
            for ex in arr(comp.get("examples")) {
                out.extend(format_example(ex, h));
            }
        }
    }
    flush(&mut out, &mut names);
    out
}

fn split_union(t: &str) -> Vec<String> {
    t.replace(['\'', '"'], "").split('|').map(|v| v.trim().to_string()).collect()
}

fn target_variants(target: &Value, docs: &Value) -> Vec<String> {
    if !has_len(target.get("visualProps")) {
        return Vec::new();
    }
    let vps = str_list(target.get("visualProps"));
    if vps.iter().any(|v| v == "variant") {
        let props = if truthy(docs.get("props")) {
            docs.get("props")
        } else {
            at(docs, &["components"]).and_then(|c| c.get(0)).and_then(|c| c.get("props"))
        };
        let variant = arr(props).iter().find(|p| s(p.get("name")) == Some("variant"));
        if let Some(vp) = variant {
            let t = tpl(vp.get("type"));
            if t.contains('|') {
                return split_union(&t).into_iter().filter(|v| !v.is_empty()).collect();
            }
        }
    }
    vps
}

fn component_icon_slots(slots: &[Value]) -> String {
    let mut lines = vec![
        "**Component icon slots** - set in `defineTheme({componentIcons})` to a shared icon name, `null`, a partial `{icon, variant, size}` request, or a function of the slot state.\n".to_string(),
        "| Slot | State | Fallback | Role | `null` |".to_string(),
        "|---|---|---|---|---|".to_string(),
    ];
    for slot in slots {
        let state = if has_len(slot.get("state")) {
            arr(slot.get("state"))
                .iter()
                .map(|f| format!("`{}: {}` {}", md_cell(f.get("name")), md_cell(f.get("type")), md_cell(f.get("description"))))
                .collect::<Vec<_>>()
                .join("<br>")
        } else {
            "none".into()
        };
        lines.push(format!(
            "| `{}` | {state} | {} | {} | {} |",
            md_cell(slot.get("slot")),
            md_cell(slot.get("fallback")),
            md_cell(slot.get("description")),
            md_cell(slot.get("whenNull"))
        ));
    }
    lines.join("\n") + "\n"
}

fn theme_variants(theme: Option<&Value>, key: &str) -> Vec<String> {
    let v = theme.and_then(|t| t.get("variants")).and_then(|v| v.get(key));
    if truthy(v) { str_list(v) } else { Vec::new() }
}

fn targets_table(docs: &Value, theme: Option<&Value>) -> String {
    let targets = arr(at(docs, &["theming", "targets"]));
    if targets.is_empty() {
        return String::new();
    }
    let mut lines = vec![
        "| Component class | Preferred data attributes | Props | States |".to_string(),
        "|---|---|---|---|".to_string(),
    ];
    for t in targets {
        let core = target_variants(t, docs);
        let states = str_list(t.get("states"));
        let tv = theme_variants(theme, &target_key(t));
        let mut parts = core;
        parts.extend(tv.iter().map(|v| format!("{v}*")));
        let variants = if parts.is_empty() { "-".into() } else { parts.join(", ") };
        let states_s = if states.is_empty() { "-".into() } else { states.join(", ") };
        let attrs = target_data_attributes(t);
        let attrs_s = if attrs.is_empty() { "-".into() } else { attrs.iter().map(|a| format!("`{a}`")).collect::<Vec<_>>().join(", ") };
        lines.push(format!("| `{}` | {attrs_s} | {variants} | {states_s} |", tpl(t.get("className"))));
    }
    lines.join("\n")
}

/// `formatFull(docs, {themeData, importHint})`, with no `propsCommand`.
pub fn format_full(docs: &Value, theme: Option<&Value>, import_hint: Option<&str>, run: &str) -> String {
    format_full_with(docs, theme, import_hint, None, run)
}

/// `formatFull(docs, {themeData, importHint, propsCommand})`.
pub fn format_full_with(docs: &Value, theme: Option<&Value>, import_hint: Option<&str>, props_command: Option<&str>, run: &str) -> String {
    let mut sections: Vec<String> = Vec::new();
    sections.push(format!("# {}\n", tpl(docs.get("name"))));
    let desc = or_str(&[at(docs, &["usage", "description"]), docs.get("description")]);
    sections.push(format!("{desc}\n"));
    if let Some(hint) = import_hint.filter(|h| !h.is_empty()) {
        sections.push(format!("**Import:** `import {{{}}} from '{hint}';`\n", tpl(docs.get("name"))));
    }
    let anatomy = at(docs, &["usage", "anatomy"]);
    if has_len(anatomy) {
        sections.push("## Anatomy\n".into());
        sections.push("| Element | Required | Description |".into());
        sections.push("|---|---|---|".into());
        for el in arr(anatomy) {
            let req = if truthy(el.get("required")) { "Yes" } else { "No" };
            sections.push(format!("| {} | {req} | {} |", md_cell(el.get("name")), md_cell(el.get("description"))));
        }
        sections.push(String::new());
    }
    sections.extend(format_best_practices(at(docs, &["usage", "bestPractices"])));
    sections.extend(format_accessibility(at(docs, &["usage", "accessibility"]), "##"));
    let (whole, mut pointer) = props_plan(docs, props_command, run);
    if has_key(docs, "props") {
        sections.push("## Props\n".into());
        sections.append(&mut pointer);
        sections.push(format_props_list(docs.get("props"), whole) + "\n");
    }
    if has_key(docs, "components") {
        sections.push("## Components\n".into());
        let comps = arr(docs.get("components"));
        if comps.iter().any(|c| has_len(c.get("props")) && !is_own_entry(docs, c)) {
            sections.append(&mut pointer);
        }
        sections.extend(format_sub_components(comps, Some("####"), whole, Some(docs), run));
    }
    sections.extend(crate::commands::hook::format::format_hook_parameters(docs));
    sections.extend(crate::commands::hook::format::format_hook_returns(docs));
    if has_len(docs.get("examples")) {
        sections.push("## Examples\n".into());
        for ex in arr(docs.get("examples")) {
            sections.extend(format_example(ex, "###"));
        }
    }
    if truthy(docs.get("theming")) {
        let theming = docs.get("theming").unwrap();
        sections.push("## Theming\n".into());
        let targets = arr(theming.get("targets"));
        if !targets.is_empty() {
            sections.push(targets_table(docs, theme) + "\n");
            if let Some(t) = theme.filter(|t| truthy(t.get("variants"))) {
                let has = targets.iter().any(|tg| has_len(t.get("variants").and_then(|v| v.get(target_key(tg).as_str()))));
                if has {
                    let name = if truthy(t.get("name")) { tpl(t.get("name")) } else { "active".into() };
                    sections.push(format!("_\\* = custom variant from {name} theme_\n"));
                }
            }
            let entry = |target: &Value, with_variant: bool| -> String {
                let mut keys = vec!["base: {/* CSS properties */}".to_string()];
                if with_variant && has_len(target.get("visualProps")) {
                    keys.push(format!("'{}:value': {{/* variant-specific */}}", tpl(target.get("visualProps").and_then(|v| v.get(0)))));
                }
                if has_len(target.get("states")) {
                    keys.push(format!("'{}': {{/* state-specific */}}", tpl(target.get("states").and_then(|v| v.get(0)))));
                }
                format!("'{}': {{{}}}", target_key(target), keys.join(", "))
            };
            let mut entries = vec![entry(&targets[0], true)];
            if targets.len() > 1 {
                entries.push(entry(&targets[1], false));
            }
            sections.push(format!("Override in defineTheme: `components: {{{}}}`\n", entries.join(", ")));
        }
        if has_len(theming.get("componentIcons")) {
            sections.push(component_icon_slots(arr(theming.get("componentIcons"))));
        }
        if truthy(theming.get("componentKey")) {
            sections.push(format!("Component key: `{}`\n", tpl(theming.get("componentKey"))));
        }
        if has_len(theming.get("vars")) {
            let public: Vec<&Value> = arr(theming.get("vars")).iter().filter(|v| !truthy(v.get("private")) && !truthy(v.get("derived"))).collect();
            if !public.is_empty() {
                sections.push("**Themeable CSS variables** - additional properties that can be overridden in `defineTheme` component overrides.\n".into());
                let mut vl = vec!["| CSS Variable | Default | Description |".to_string(), "|---|---|---|".to_string()];
                for v in public {
                    vl.push(format!("| `{}` | `{}` | {} |", md_cell(v.get("name")), md_cell(v.get("default")), md_cell(v.get("description"))));
                }
                sections.push(vl.join("\n") + "\n");
            }
            if has_len(theming.get("derived")) {
                let canonical = arr(theming.get("targets"));
                let vars_key = if !canonical.is_empty() {
                    target_key(&canonical[0])
                } else if truthy(theming.get("componentKey")) {
                    tpl(theming.get("componentKey"))
                } else {
                    String::new()
                };
                let derived = arr(theming.get("derived"));
                let mut all: Vec<String> = derived.iter().filter(|d| has_len(d.get("vars"))).map(|d| format!("{}: '...'", tpl(d.get("property")))).collect();
                all.extend(
                    derived
                        .iter()
                        .filter(|d| s(d.get("expand")) == Some("container"))
                        .map(|d| format!("{}: '...' /* expands to container layout tokens */", tpl(d.get("property")))),
                );
                if !all.is_empty() {
                    sections.push(format!(
                        "Some properties are set via standard CSS in component overrides: `components: {{{vars_key}: {{base: {{{}}}}}}}`\n",
                        all.join(", ")
                    ));
                }
            }
        }
    }
    sections.join("\n")
}

fn display_name(name: &str) -> &str {
    name.strip_prefix("XDS").unwrap_or(name)
}

/// Longest doc example the short answer prints; a longer one stays in `--detail full`.
const SHORT_EXAMPLE_MAX_LINES: usize = 20;

/// `String#trim` with JS whitespace.
fn js_trim(text: &str) -> &str {
    text.trim_matches(crate::discovery::paths::js_ws)
}

/// `shortUsage(docs, name)`: the common-use code for the short answer.
pub fn short_usage(docs: &Value, name: &str) -> Option<String> {
    let example = arr(docs.get("examples")).iter().find(|ex| s(ex.get("kind")) != Some("setup") && ex.get("code").is_some_and(|c| c.is_string()));
    if let Some(ex) = example {
        let code = js_trim(s(ex.get("code")).unwrap_or(""));
        if code.split('\n').count() <= SHORT_EXAMPLE_MAX_LINES {
            return Some(code.to_string());
        }
    }
    let props = match docs.get("props") {
        Some(Value::Array(a)) if name.starts_with(|c: char| c.is_ascii_uppercase()) => a,
        _ => return None,
    };
    let mut attrs: Vec<String> = Vec::new();
    let mut has_children = false;
    for p in props {
        if !truthy(p.get("required")) {
            continue;
        }
        if s(p.get("name")) == Some("children") {
            has_children = true;
            continue;
        }
        let ty = str_or_empty(p.get("type"));
        let ty = js_trim(&ty);
        let text_value = ty.starts_with('\'') || ty == "string";
        attrs.push(if text_value { format!("{}=\"...\"", tpl(p.get("name"))) } else { format!("{}={{...}}", tpl(p.get("name"))) });
    }
    if attrs.is_empty() && !has_children {
        return None;
    }
    let mut open = vec![name.to_string()];
    open.extend(attrs);
    let open = open.join(" ");
    Some(if has_children { format!("<{open}>...</{name}>") } else { format!("<{open} />") })
}

/// `desc.split(/\n\s*\n/)[0]`: the text before the first blank line.
fn first_paragraph(desc: &str) -> &str {
    for (i, c) in desc.char_indices() {
        if c != '\n' {
            continue;
        }
        for (j, d) in desc[i + 1..].char_indices() {
            if d == '\n' {
                let _ = j;
                return &desc[..i];
            }
            if !crate::discovery::paths::js_ws(d) {
                break;
            }
        }
    }
    desc
}

/// `formatCompact(docs, componentName, importHint)`, with no commands to name.
pub fn format_compact(docs: &Value, component_name: &str, import_hint: Option<&str>, run: &str) -> String {
    format_compact_with(docs, component_name, import_hint, None, None, run)
}

/// `formatCompact(docs, componentName, importHint, {propsCommand, fullCommand})`:
/// the short answer a component read prints by default.
pub fn format_compact_with(docs: &Value, component_name: &str, import_hint: Option<&str>, props_command: Option<&str>, full_command: Option<&str>, run: &str) -> String {
    let name = match docs.get("name") {
        None | Some(Value::Null) => component_name.to_string(),
        Some(v) if super::jsv::is_undef(v) => component_name.to_string(),
        Some(v) => tpl(Some(v)),
    };
    let mut sections: Vec<String> = Vec::new();
    sections.push(format!("# {name}\n"));
    let desc = or_str(&[at(docs, &["usage", "description"]), docs.get("description")]);
    let para = js_trim(first_paragraph(&desc));
    if !para.is_empty() {
        sections.push(format!("{para}\n"));
    }
    let dn = display_name(component_name);
    if let Some(hint) = import_hint.filter(|h| !h.is_empty()) {
        sections.push(format!("**Import:** `import {{ {dn} }} from '{hint}';`\n"));
    }
    let setup: Vec<&Value> = arr(docs.get("examples"))
        .iter()
        .filter(|ex| s(ex.get("kind")) == Some("setup") && s(ex.get("code")).is_some_and(|c| js_trim(c).split('\n').count() <= SHORT_EXAMPLE_MAX_LINES))
        .collect();
    let usage = short_usage(docs, dn);
    if !setup.is_empty() || usage.is_some() {
        sections.push("## Usage\n".into());
        for ex in &setup {
            sections.extend(format_example(ex, "###"));
        }
        if let Some(u) = &usage {
            sections.push(format!("```tsx\n{u}\n```\n"));
        }
    }
    sections.extend(format_accessibility(at(docs, &["usage", "accessibility"]), "##"));
    let (whole, _) = props_plan(docs, props_command, run);
    if has_key(docs, "props") && has_len(docs.get("props")) {
        sections.push("## Props\n".into());
        sections.push(format_props_list(docs.get("props"), whole) + "\n");
    }
    if has_key(docs, "components") && has_len(docs.get("components")) {
        let mut pieces: Vec<String> = Vec::new();
        let mut bare: Vec<String> = Vec::new();
        for comp in arr(docs.get("components")) {
            if is_own_entry(docs, comp) {
                continue;
            }
            if has_len(comp.get("props")) {
                pieces.push(format!("### {}\n", tpl(comp.get("name"))));
                pieces.push(format_props_list(comp.get("props"), whole) + "\n");
            } else {
                bare.push(tpl(comp.get("name")));
            }
        }
        if !pieces.is_empty() || !bare.is_empty() {
            sections.push("## Components\n".into());
        }
        sections.extend(pieces);
        if !bare.is_empty() {
            sections.push(format!(
                "{}: read {} with `{run} component {}`.\n",
                bare.join(", "),
                if bare.len() == 1 { "it" } else { "them in one call" },
                bare.join(" ")
            ));
        }
    }
    if has_len(docs.get("params")) {
        sections.push("## Parameters\n".into());
        sections.push(format_props_list(docs.get("params"), false) + "\n");
    }
    sections.extend(crate::commands::hook::format::format_hook_returns(docs));
    let icons = at(docs, &["theming", "componentIcons"]);
    if has_len(icons) {
        sections.push("## Component Icon Slots\n".into());
        sections.push(component_icon_slots(arr(icons)));
    }
    if let Some(cmd) = props_command.filter(|_| !whole) {
        sections.push(format!("Each prop's whole description: `{run} {cmd}`\n"));
    }
    if let Some(cmd) = full_command {
        sections.push(format!(
            "Full output, with anatomy, best practices, examples and theming (classes, data attributes, CSS variables): `{run} {cmd}`\n"
        ));
    }
    sections.join("\n")
}

const SIGNATURE_UNION_MAX_MEMBERS: usize = 8;

/// `formatBrief(docs, componentName, importHint, {themeData})`.
/// A JS exception a formatter throws: `(name, message)`.
pub type Thrown = (String, String);

fn type_error(message: &str) -> Thrown {
    ("TypeError".into(), message.into())
}

/// `for (const x of <name>)` over a value: the items, or the TypeError JS
/// throws for a value that is not iterable.
fn iterate<'a>(v: Option<&'a Value>, name: &str) -> Result<&'a [Value], Thrown> {
    match v {
        Some(Value::Array(a)) => Ok(a.as_slice()),
        _ => Err(type_error(&format!("{name} is not iterable"))),
    }
}

/// `<what>.includes` on a prop's type.
fn type_string(prop: &Value) -> Result<String, Thrown> {
    match prop.get("type") {
        Some(Value::String(t)) => Ok(t.clone()),
        Some(Value::Array(a)) => Ok(crate::cli::format::js_string(&Value::Array(a.clone()))),
        None => Err(type_error("Cannot read properties of undefined (reading 'includes')")),
        Some(v) if super::jsv::is_undef(v) => Err(type_error("Cannot read properties of undefined (reading 'includes')")),
        Some(Value::Null) => Err(type_error("Cannot read properties of null (reading 'includes')")),
        Some(_) => Err(type_error("prop.type.includes is not a function")),
    }
}

/// `formatBrief`, for callers that never see the JS exception: a doc that
/// would throw renders as empty text.
pub fn format_brief(docs: &Value, component_name: &str, import_hint: Option<&str>, theme: Option<&Value>) -> String {
    try_format_brief(docs, component_name, import_hint, theme).unwrap_or_default()
}

/// `formatBrief(docs, componentName, importHint, {themeData})`, with the
/// TypeError JS throws for props it cannot iterate.
pub fn try_format_brief(docs: &Value, component_name: &str, import_hint: Option<&str>, theme: Option<&Value>) -> Result<String, Thrown> {
    let dn = display_name(component_name);
    let mut props: Vec<Value> = Vec::new();
    let mut description = or_str(&[at(docs, &["usage", "description"]), docs.get("description")]);
    let mut examples: Vec<Value> = arr(docs.get("examples")).to_vec();
    let mut examples_truthy = truthy(docs.get("examples"));
    if has_key(docs, "props") {
        props = iterate(docs.get("props"), "props")?.to_vec();
    } else if has_key(docs, "components") {
        if let Some(entry) = arr(docs.get("components")).iter().find(|c| s(c.get("name")) == Some(dn)) {
            props = iterate(entry.get("props"), "props")?.to_vec();
            description = str_or_empty(entry.get("description"));
            if truthy(entry.get("examples")) {
                examples = arr(entry.get("examples")).to_vec();
                examples_truthy = true;
            }
        }
    }
    let _ = examples_truthy;
    let mut sig_props: Vec<String> = Vec::new();
    let mut other: Vec<String> = Vec::new();
    for prop in &props {
        let ty = type_string(prop)?;
        let name = tpl(prop.get("name"));
        let values = if ty.contains('|') && !ty.contains("ReactNode") { Some(split_union(&ty)) } else { None };
        match values {
            Some(v) if v.len() <= SIGNATURE_UNION_MAX_MEMBERS => sig_props.push(format!("{name}: {}", v.join("|"))),
            _ => {
                if truthy(prop.get("required")) {
                    other.insert(0, format!("{name}: {}", ty.split('|').next().unwrap_or("").trim()));
                } else {
                    other.push(name);
                }
            }
        }
    }
    let mut output: Vec<String> = Vec::new();
    // A hook's signature names what it returns, as `hook <name>` prints it.
    let sig = if docs.get("returns").is_some_and(|r| r.is_array()) {
        crate::commands::hook::format::build_signature_named(docs, dn)
    } else if sig_props.is_empty() {
        dn.to_string()
    } else {
        format!("{dn}({})", sig_props.join(", "))
    };
    output.push(match import_hint.filter(|h| !h.is_empty()) {
        Some(h) => format!("{sig}  <- from '{h}'"),
        None => sig,
    });
    if !description.is_empty() {
        let short = if js_len(&description) > 80 { js_slice(&description, 0, 77) + "..." } else { description.clone() };
        output.push(format!("  {short}"));
    }
    let theming = docs.get("theming");
    let vars = theming.and_then(|t| t.get("vars"));
    if has_len(vars) {
        let names = arr(vars)
            .iter()
            .filter(|v| !truthy(v.get("derived")) && !truthy(v.get("private")))
            .map(|v| format!("{} ({})", tpl(v.get("name")), tpl(v.get("default"))))
            .collect::<Vec<_>>()
            .join(", ");
        if !names.is_empty() {
            output.push(format!("  Vars: {names}"));
        }
    }
    let derived = theming.and_then(|t| t.get("derived"));
    if has_len(derived) {
        let names = arr(derived)
            .iter()
            .map(|d| {
                if s(d.get("expand")) == Some("container") {
                    format!("{} -> container tokens", tpl(d.get("property")))
                } else {
                    format!("{} -> {}", tpl(d.get("property")), str_list(d.get("vars")).join(", "))
                }
            })
            .collect::<Vec<_>>()
            .join("; ");
        output.push(format!("  Derived: {names}"));
    }
    let icons = theming.and_then(|t| t.get("componentIcons"));
    if has_len(icons) {
        let slots = arr(icons)
            .iter()
            .map(|slot| {
                if has_len(slot.get("state")) {
                    format!(
                        "{} {{{}}}",
                        tpl(slot.get("slot")),
                        arr(slot.get("state")).iter().map(|f| format!("{}: {}", tpl(f.get("name")), tpl(f.get("type")))).collect::<Vec<_>>().join(", ")
                    )
                } else {
                    tpl(slot.get("slot"))
                }
            })
            .collect::<Vec<_>>()
            .join("; ");
        output.push(format!("  Icon slots: {slots}"));
    }
    let targets = theming.and_then(|t| t.get("targets"));
    if has_len(targets) {
        let parts = arr(targets)
            .iter()
            .map(|t| {
                let mut p = vec![tpl(t.get("className"))];
                let attrs = target_data_attributes(t);
                if !attrs.is_empty() {
                    p.push(format!("preferred attrs: {}", attrs.join(", ")));
                }
                if has_len(t.get("visualProps")) {
                    p.push(format!("variants: {}", str_list(t.get("visualProps")).join(", ")));
                }
                if has_len(t.get("states")) {
                    p.push(format!("states: {}", str_list(t.get("states")).join(", ")));
                }
                let tv = theme.and_then(|th| th.get("variants")).and_then(|v| v.get(target_key(t).as_str()));
                if has_len(tv) {
                    p.push(format!("theme: {}", str_list(tv).iter().map(|v| format!("{v}*")).collect::<Vec<_>>().join(", ")));
                }
                p.join(" ")
            })
            .collect::<Vec<_>>()
            .join(" | ");
        output.push(format!("  Targets: {parts}"));
    }
    if !other.is_empty() {
        output.push(format!("  {}", other.join(", ")));
    }
    // A setup example does not show the component in use.
    let usage_example = examples.iter().find(|ex| s(ex.get("kind")) != Some("setup")).or(examples.first());
    if let Some(ex) = usage_example {
        let code = tpl(ex.get("code"));
        let line = code
            .split('\n')
            .find(|l| l.trim().starts_with("<XDS"))
            .unwrap_or_else(|| code.split('\n').next().unwrap_or(""));
        output.push(format!("  {}", line.trim()));
    }
    Ok(output.join("\n") + "\n")
}

/// `formatProps(docs, componentName)`.
pub fn format_props(docs: &Value, component_name: &str) -> String {
    if has_key(docs, "props") {
        return format!("## Props\n\n{}\n", format_props_list(docs.get("props"), true));
    }
    if has_key(docs, "components") {
        let mut sections = Vec::new();
        for comp in arr(docs.get("components")) {
            sections.push(format!("### {} Props\n", tpl(comp.get("name"))));
            sections.push(format_props_list(comp.get("props"), true) + "\n");
        }
        return sections.join("\n");
    }
    format!("No props documentation found for {component_name}.\n")
}

//! TEMP: replace with the template owner's port of
//! `foundation/discovery/template-placeholders.mjs` (`fillTemplatePlaceholders`).
//! This port covers the plain-import fill that bundled templates use; a
//! source the plain fill cannot read needs the parsed fill, which is not
//! ported here, so it comes back unchanged.

use crate::json::Value;
use std::path::Path;

/// The package template sources import icon placeholders from.
const PLACEHOLDER_MODULE: &str = "@astryxdesign/template-icons";
/// The look the package root draws.
const DEFAULT_PLACEHOLDER_LOOK: &str = "24/outline";

fn placeholder_table(cli_root: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(cli_root.join("assets/icons/template-icons.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// `placeholderLook(module, table)`.
fn placeholder_look(module: &str, table: &Value) -> Option<String> {
    if module == PLACEHOLDER_MODULE {
        return Some(DEFAULT_PLACEHOLDER_LOOK.into());
    }
    let look = module.strip_prefix(PLACEHOLDER_MODULE)?.strip_prefix('/')?;
    let known = table.get("looks").and_then(|l| l.as_object()).is_some_and(|l| l.contains_key(look));
    (known && look != DEFAULT_PLACEHOLDER_LOOK).then(|| look.to_string())
}

/// `placeholderMeaning(exportName)`: `DeleteIcon` → `delete`.
fn placeholder_meaning(export_name: &str) -> Option<String> {
    let stem = export_name.strip_suffix("Icon")?;
    let mut chars = stem.chars();
    let first = chars.next().filter(|c| c.is_ascii_uppercase())?;
    if !chars.clone().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(format!("{}{}", first.to_ascii_lowercase(), chars.as_str()))
}

/// `placeholderSource(meaning, look, table)`: the library module and export.
fn placeholder_source(meaning: &str, look: &str, table: &Value) -> Option<(String, String)> {
    let entry = table.get("meanings")?.as_object()?.get(meaning)?;
    let library = table.get("looks")?.as_object()?.get(look)?.as_str()?;
    let icon = if look == "lucide" { entry.get("lucide") } else { entry.get("heroicons") };
    let icon = icon?.as_str().filter(|i| !i.is_empty())?;
    Some((library.to_string(), icon.to_string()))
}

/// `printImport(module, specifiers)`: one line when it fits in 80
/// characters, else one specifier per line.
fn print_import(module: &str, specifiers: &[String]) -> String {
    let line = format!("import {{{}}} from '{module}';", specifiers.join(", "));
    if crate::text::js_len(&line) <= 80 {
        return line;
    }
    let body: String = specifiers.iter().map(|s| format!("  {s},\n")).collect();
    format!("import {{\n{body}}} from '{module}';")
}

/// `fillTemplatePlaceholders(source).source`: each placeholder import
/// replaced by the library import that draws it.
pub fn fill_template_placeholders(source: &str, cli_root: &Path) -> String {
    if !source.contains(PLACEHOLDER_MODULE) {
        return source.to_string();
    }
    match placeholder_table(cli_root) {
        Some(table) => fill_plain_imports(source, &table).unwrap_or_else(|| source.to_string()),
        None => source.to_string(),
    }
}

/// `fillPlainImports(source)`: the fill without a parse, or none when a
/// reference to the package is not a plain named import of drawn names.
fn fill_plain_imports(source: &str, table: &Value) -> Option<String> {
    let plain_import = regress::Regex::with_flags(r"^import \{([\w\s,]*)\} from '(@astryxdesign\/template-icons(?:\/[\w/]+)?)';$", "gmu").ok()?;
    let as_split = regress::Regex::with_flags(r"\s+as\s+", "u").ok()?;
    let references = source.matches(PLACEHOLDER_MODULE).count();
    let mut plain = 0;
    let mut out = String::new();
    let mut last = 0;
    for m in plain_import.find_iter(source) {
        plain += 1;
        let list = &source[m.group(1)?];
        let module = &source[m.group(2)?];
        let look = placeholder_look(module, table)?;
        let mut filled: Vec<String> = Vec::new();
        let mut drawn_module: Option<String> = None;
        for part in list.split(',').map(|p| p.trim_matches(crate::discovery::paths::js_ws)).filter(|p| !p.is_empty()) {
            let (name, local) = match as_split.find(part) {
                Some(sep) => (&part[..sep.start()], &part[sep.end()..]),
                None => (part, part),
            };
            let meaning = placeholder_meaning(name);
            let drawn = meaning.as_deref().and_then(|mn| placeholder_source(mn, &look, table))?;
            if drawn_module.as_deref().is_some_and(|d| d != drawn.0) {
                return None;
            }
            filled.push(if drawn.1 == local { local.to_string() } else { format!("{} as {local}", drawn.1) });
            drawn_module = Some(drawn.0);
        }
        out.push_str(&source[last..m.start()]);
        match drawn_module {
            Some(dm) => out.push_str(&print_import(&dm, &filled)),
            None => out.push_str(&source[m.start()..m.end()]),
        }
        last = m.end();
    }
    out.push_str(&source[last..]);
    (plain == references).then_some(out)
}

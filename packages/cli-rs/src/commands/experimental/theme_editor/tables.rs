//! Port of the data in `api/theme-edit/_tables.mjs` the editor reads: the
//! dials and their rungs, the part groups, and the built-in themes. The
//! fixed tables are compiled by `scripts/gen-editor-tables.mjs` into
//! `tables.json`; the built-in themes come from the CLI's bundled themes.

use crate::json::Value;
use indexmap::IndexMap;
use std::sync::OnceLock;

/// The command prefix every suggested command starts with.
pub const P: &str = "astryx experimental theme editor";
/// The lookup command.
pub const HOW: &str = "astryx experimental theme editor how";

pub fn data() -> &'static Value {
    static D: OnceLock<Value> = OnceLock::new();
    D.get_or_init(|| serde_json::from_str(include_str!("tables.json")).expect("tables.json"))
}

#[derive(Debug, Clone)]
pub struct Dial {
    pub help: String,
    pub values: String,
    pub unit: Option<String>,
    pub examples: Vec<String>,
    pub words: String,
}

/// The built-in themes a theme can build on, neutral first.
pub fn like() -> &'static Vec<String> {
    static L: OnceLock<Vec<String>> = OnceLock::new();
    L.get_or_init(|| {
        let mut slugs: Vec<String> = crate::commands::theme::discovery::bundled(&crate::cli::env::cli_root()).into_iter().map(|t| t.slug).collect();
        // Stable: neutral first, the rest as found.
        slugs.sort_by_key(|s| if s == "neutral" { 0 } else { 1 });
        slugs
    })
}

/// `DIALS`, in table order, with the base dial's words.
pub fn dials() -> &'static IndexMap<String, Dial> {
    static T: OnceLock<IndexMap<String, Dial>> = OnceLock::new();
    T.get_or_init(|| {
        let mut out = IndexMap::new();
        let strs = |v: &Value| -> Vec<String> { v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
        for (name, d) in data()["dials"].as_object().unwrap() {
            let (help, values) = if name == "base" {
                let names = like();
                let mut vals = names.clone();
                vals.push("none".into());
                (format!("The built-in theme this theme builds on: {}, or none. Changing it keeps all your settings.", names.join(", ")), vals.join("|"))
            } else {
                (d["help"].as_str().unwrap_or("").to_string(), d["values"].as_str().unwrap_or("").to_string())
            };
            out.insert(
                name.clone(),
                Dial {
                    help,
                    values,
                    unit: d.get("unit").and_then(|u| u.as_str()).map(String::from),
                    examples: strs(&d["examples"]),
                    words: d["words"].as_str().unwrap_or("").to_string(),
                },
            );
        }
        out
    })
}

/// `Object.hasOwn(DIALS, w)`.
pub fn is_dial(w: &str) -> bool {
    dials().contains_key(w)
}

/// `DIALS[w]` (a word table: any own key).
pub fn dial(w: &str) -> Option<&'static Dial> {
    dials().get(w)
}

/// `SHOWCASE_GROUPS`.
pub fn showcase_groups() -> Vec<String> {
    data()["showcaseGroups"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
}

/// `FAMILIES`.
pub fn families() -> IndexMap<String, Vec<String>> {
    data()["families"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()))
        .collect()
}

/// `PALETTE_DIALS`: the color dials.
pub fn palette_dials() -> Vec<String> {
    data()["paletteDials"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
}

/// `GROUPS`: the properties of each aspect, in order.
pub fn groups() -> IndexMap<String, Vec<String>> {
    data()["groups"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()))
        .collect()
}

/// `cssProperties()`.
pub fn css_properties() -> &'static std::collections::HashSet<String> {
    static S: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    S.get_or_init(|| data()["cssProperties"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect())
}

/// `NAME_RULE`.
pub fn name_rule() -> &'static str {
    data()["nameRule"].as_str().unwrap()
}

/// One editor command's doc, as the client reads it: its options (flag and
/// the API parameter it feeds) and examples.
pub struct Doc {
    pub name: String,
    pub options: Vec<(String, Option<String>)>,
    pub examples: Vec<(String, String)>,
}

pub fn doc(key: &str) -> Doc {
    let d = &data()["docs"][key];
    Doc {
        name: d["name"].as_str().unwrap_or("").to_string(),
        options: d["options"]
            .as_array()
            .map(|a| a.iter().map(|o| (o["flag"].as_str().unwrap_or("").to_string(), o.get("param").and_then(|p| p.as_str()).map(String::from))).collect())
            .unwrap_or_default(),
        examples: d["examples"]
            .as_array()
            .map(|a| a.iter().map(|e| (e["label"].as_str().unwrap_or("").to_string(), e["cli"].as_str().unwrap_or("").to_string())).collect())
            .unwrap_or_default(),
    }
}

impl Doc {
    pub fn flags(&self) -> Vec<String> {
        self.options.iter().map(|(f, _)| f.clone()).collect()
    }
}

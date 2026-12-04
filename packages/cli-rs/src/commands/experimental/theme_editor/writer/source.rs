//! The generated settings module (`settingsSource`), the theme module the
//! editor writes once (`themeModuleSource`) and the stamps a settings module
//! carries (`sealModule`, `settingsStamp`, `colorsStamp`), in
//! `_settings.mjs`.

use super::super::compiler::is_color_token;
use super::super::err::{plain, R};
use super::super::jsr;
use super::super::jsv;
use super::super::names::camel;
use super::super::tables::P;
use super::super::types::{Setting, ThemeData};
use crate::json::{Map, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

/// `createHash('sha256').update(text).digest('hex').slice(0, 16)`.
pub fn hash16(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// The line a settings module written for a palette kept as saved carries
/// (`KEPT_PAIRS_LINE`).
pub const KEPT_PAIRS_LINE: &str = "// Palette kept as saved: a palette token a setting covers is written as a pair.";

/// The tokens that follow another where the theme does not set them itself
/// (`FOLLOWS`).
pub const FOLLOWS: &[(&str, &str)] = &[
    ("--color-background-card", "--color-background-surface"),
    ("--color-background-popover", "--color-background-surface"),
    ("--color-background-muted", "--color-background-surface"),
    ("--color-syntax-background", "--color-background-surface"),
    ("--color-skeleton", "--color-background-surface"),
    ("--color-border-emphasized", "--color-border"),
    ("--color-border-control", "--color-border"),
];

// TEMP: replace with the palette lane's LIFT_PARTS (mapping.mjs).
/// The parts whose secondary text the official Neutral theme lifts, the
/// block it lifts it in and what the text sits on (`LIFT_PARTS`).
pub fn lift_parts() -> Vec<(&'static str, String, String)> {
    let lifted: &[(&str, &str)] = &[
        ("item", "selected"),
        ("tree-list-item", "selected"),
        ("file-input", "mode:dropzone"),
        ("citation", "variant:number"),
        ("segmented-control-item", "base"),
        ("card", "variant:blue"),
        ("card", "variant:cyan"),
        ("card", "variant:green"),
        ("card", "variant:orange"),
        ("card", "variant:pink"),
        ("card", "variant:purple"),
        ("card", "variant:red"),
        ("card", "variant:teal"),
        ("card", "variant:yellow"),
    ];
    lifted
        .iter()
        .map(|(part, block)| {
            let ground = if *part == "segmented-control-item" {
                "--color-neutral".to_string()
            } else {
                match (*part == "card").then(|| jsr::group(r"^variant:([\w-]+)$", "", block, 1)).flatten() {
                    Some(color) => format!("--color-background-{color}"),
                    None => "--color-accent-muted".to_string(),
                }
            };
            (*part, block.to_string(), ground)
        })
        .collect()
}

/// `String(v)` of a value read with optional chaining (`a?.b`): undefined
/// when absent.
fn tpl(v: Option<&Value>) -> String {
    jsv::string(v)
}

/// A whole-theme color-token setting (`wholeTheme` in `tokenWrites`).
fn whole_theme_color(x: &Map<String, Value>) -> bool {
    x.get("source").and_then(|v| v.as_str()) == Some("token")
        && is_color_token(&tpl(x.get("thing")))
        && !jsv::truthy(x.get("on"))
        && !jsv::truthy(x.get("when"))
        && !jsv::truthy(x.get("state"))
}

/// One token a whole-theme color-token setting writes, with its modes.
#[derive(Debug, Clone, PartialEq)]
pub struct TokenWrite {
    pub token: String,
    pub modes: Vec<&'static str>,
}

/// `tokenWrites(d)`.
pub fn token_writes(settings: &[Setting]) -> Vec<TokenWrite> {
    let own: std::collections::HashSet<String> = settings.iter().map(|x| &x.fields).filter(|x| whole_theme_color(x)).map(|x| tpl(x.get("thing"))).collect();
    let mut out = vec![];
    for x in settings.iter().map(|x| &x.fields).filter(|x| whole_theme_color(x)) {
        let modes: Vec<&'static str> = match x.get("mode").and_then(|v| v.as_str()) {
            Some("light") => vec!["light"],
            Some("dark") => vec!["dark"],
            _ => vec!["light", "dark"],
        };
        let thing = tpl(x.get("thing"));
        let mut tokens = vec![thing.clone()];
        tokens.extend(FOLLOWS.iter().filter(|(k, to)| *to == thing && !own.contains(*k)).map(|(k, _)| k.to_string()));
        out.extend(tokens.into_iter().map(|token| TokenWrite { token, modes: modes.clone() }));
    }
    out
}

/// `savedSetting(s)`: a setting less its `note` and `stateNote`.
pub fn saved_setting(s: &Map<String, Value>) -> Map<String, Value> {
    s.iter().filter(|(k, _)| k.as_str() != "note" && k.as_str() != "stateNote").map(|(k, v)| (k.clone(), v.clone())).collect()
}

// TEMP: replace with compile::loaded_form and compile::saved_form (the
// compile lane).
/// `savedForm(loadedForm(data)).settings`: each state readSavedStates read
/// put back as loaded, less each setting's notes.
fn saved_settings(data: &ThemeData) -> Vec<Value> {
    data.settings
        .iter()
        .map(|s: &Setting| {
            let mut f = s.fields.clone();
            if let Some(state) = &s.loaded_state {
                f.insert("state".into(), Value::String(state.clone()));
            }
            Value::Object(saved_setting(&f))
        })
        .collect()
}

/// `settingsStamp(data)`: the hash of the settings as the file keeps them,
/// and the CLI that built them.
pub fn settings_stamp(data: &ThemeData) -> String {
    let mut m = Map::new();
    m.insert("like".into(), data.like.clone().map(Value::String).unwrap_or(Value::Null));
    m.insert("mode".into(), Value::String(data.mode.clone()));
    m.insert("settings".into(), Value::Array(saved_settings(data)));
    let text = crate::json::stringify(&jsv::json_view(&Value::Object(m)), 0);
    format!("{} (CLI {})", hash16(text.as_bytes()), crate::cli::env::cli_version())
}

/// `colorsStamp(data)`: the hash of the whole-theme color-token settings.
pub fn colors_stamp(data: &ThemeData) -> String {
    let list: Vec<Value> = saved_settings(data)
        .into_iter()
        .filter(|x| x.as_object().is_some_and(whole_theme_color))
        .collect();
    hash16(crate::json::stringify(&jsv::json_view(&Value::Array(list)), 0).as_bytes())
}

/// `sealModule(text)`: the module with its own hash after its header.
pub fn seal_module(text: &str) -> String {
    let hash = hash16(text.as_bytes());
    jsr::replace_fn(r"^(\/\/ Built from settings [^\n]*\n)", "m", text, |g| format!("{}// Module {hash}.\n", g[1].unwrap_or("")))
}

/// `settingsThemeName(slug)`.
pub fn settings_theme_name(slug: &str) -> String {
    format!("{slug}-settings")
}

/// `paletteImport(slug)`.
pub fn palette_import(slug: &str) -> String {
    format!("import {{{}PaletteRefs as palette}} from './tokens/{slug}.palette-refs';", camel(slug))
}

/// `themeModuleSource(slug)`: the theme module, written once.
pub fn theme_module_source(slug: &str) -> String {
    let c = camel(slug);
    [
        format!("// The {slug} theme. `{P}` wrote this file once and never changes it again."),
        format!("// The checked settings live in {slug}.settings.json and the generated {slug}.settings.ts;"),
        format!("// change them with `{P} set {slug} ...`. Add your own changes below: they win over the settings."),
        "import {defineTheme} from '@astryxdesign/core/theme';".to_string(),
        format!("import {{{c}Settings}} from './{slug}.settings';"),
        String::new(),
        format!("export const {c}Theme = defineTheme({{"),
        format!("  extends: {c}Settings,"),
        format!("  name: '{slug}',"),
        "});".to_string(),
        String::new(),
    ]
    .join("\n")
}

/// `baseVersionOf(cwd, like)`: the installed version of a base theme
/// package, found above its built module.
pub fn base_version_of(cwd: &Path, like: &str) -> Option<String> {
    use crate::js::resolve::{resolve, Mode, Resolved};
    let pkg = format!("@astryxdesign/theme-{like}");
    let Ok(Resolved::File(file)) = resolve(&format!("{pkg}/built"), &cwd.join("package.json"), Mode::Cjs) else {
        return None;
    };
    let mut dir = file.parent()?.to_path_buf();
    for _ in 0..6 {
        let f = dir.join("package.json");
        if f.exists() {
            let json: Value = serde_json::from_str(&std::fs::read_to_string(&f).ok()?).ok()?;
            if json.get("name").and_then(|v| v.as_str()) == Some(pkg.as_str()) {
                let v = json.get("version").map(|v| if v.is_null() { String::new() } else { crate::cli::format::js_string(v) }).unwrap_or_default();
                return (!v.is_empty()).then_some(v);
            }
        }
        dir = match dir.parent() {
            Some(p) => p.to_path_buf(),
            None => dir,
        };
    }
    None
}

/// A palette family as a property read (`.neutral` or `["my-color"]`).
fn family_read(family: &str) -> String {
    if jsr::test(r"^[a-z]\w*$", "", family) {
        format!(".{family}")
    } else {
        format!("[{}]", crate::json::stringify(&Value::String(family.to_string()), 0))
    }
}

const REF: &str = "@@palette:";
const BASE_REF: &str = "@@base:";

/// `refOf(family, m, r)`: a palette stop as a reference.
fn ref_of(family: &str, m: &str, r: &Value) -> String {
    let fam = r.get("family");
    let f = fam.and_then(|v| v.as_str());
    if f == Some("black") || f == Some("white") {
        return format!("{REF}{}", f.unwrap());
    }
    let fam = jsv::present(fam).map(|v| tpl(Some(v))).unwrap_or_else(|| family.to_string());
    let alpha = if jsv::truthy(r.get("alpha")) { format!("+{}", tpl(r.get("alpha"))) } else { String::new() };
    format!("{REF}{fam}.{m}.{}{alpha}", tpl(r.get("stop")))
}

/// `a === b` for two values read from JSON (absent is undefined).
fn strict_eq(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a.filter(|v| !jsv::is_undef(Some(v))), b.filter(|v| !jsv::is_undef(Some(v)))) {
        (None, None) => true,
        (Some(Value::Number(x)), Some(Value::Number(y))) => x.as_f64() == y.as_f64(),
        (Some(x @ (Value::String(_) | Value::Bool(_) | Value::Null)), Some(y)) => x == y,
        _ => false,
    }
}

/// `TypeError` as the JS throws it reading a field of undefined.
fn type_error(what: &str) -> super::super::err::Fail {
    plain(format!("Cannot read properties of undefined (reading '{what}')"))
}

/// `settingsSource(slug, data, theme, pal, cwd, baseParts)`: the generated
/// settings module. `pal` is null without a palette mapping; `cwd` empty
/// leaves out the lines that read the project.
pub fn settings_source(slug: &str, data: &ThemeData, theme: &Value, pal: &Value, cwd: &Path, base_parts: Option<&Value>) -> R<String> {
    let mut pairs_written = false;
    let mut theme = theme.clone();
    if let (Some(base_parts), Some(t)) = (base_parts.filter(|b| jsv::truthy(Some(b))), theme.as_object_mut()) {
        let comps = jsv::as_obj(t.get("components")).cloned().unwrap_or_default();
        let mut next_comps = Map::new();
        for (target, keys) in comps {
            let mut next = Map::new();
            for (key, rule) in jsv::as_obj(Some(&keys)).cloned().unwrap_or_default() {
                let Some(rule_obj) = rule.as_object().filter(|_| jsv::truthy(Some(&rule))) else {
                    next.insert(key, rule);
                    continue;
                };
                let mut r = rule_obj.clone();
                for (k, v) in rule_obj {
                    let own = base_parts.get(&target).and_then(|t| t.get(&key)).and_then(|t| t.get(k));
                    if k.starts_with(':') {
                        if let (Some(v), Some(own)) = (v.as_object(), own.and_then(|o| o.as_object())) {
                            let mut merged = own.clone();
                            for (a, b) in v {
                                merged.insert(a.clone(), b.clone());
                            }
                            r.insert(k.clone(), Value::Object(merged));
                        }
                    }
                }
                next.insert(key, Value::Object(r));
            }
            next_comps.insert(target, Value::Object(next));
        }
        t.insert("components".into(), Value::Object(next_comps));
    }
    let like = data.like.as_deref().filter(|l| !l.is_empty());
    let mut out = theme.as_object().cloned().unwrap_or_default();
    out.insert("name".into(), Value::String(settings_theme_name(slug)));
    let pal_on = jsv::truthy(Some(pal));
    let stored = pal_on && jsv::truthy(pal.get("stored"));
    if pal_on && jsv::truthy(theme.get("tokens")) {
        let theme_tokens = theme.get("tokens").and_then(|t| t.as_object()).cloned().unwrap_or_default();
        let mut tokens = theme_tokens.clone();
        for (k, v) in jsv::as_obj(pal.get("tokens")).cloned().unwrap_or_default() {
            let now = theme_tokens.get(&k);
            let (l, d) = match now {
                Some(Value::Array(a)) => (a.first(), a.get(1)),
                _ => (now, now),
            };
            let light = v.get("light").ok_or_else(|| type_error("color"))?;
            let dark = v.get("dark").ok_or_else(|| type_error("color"))?;
            let l_is = strict_eq(l, light.get("color"));
            let d_is = strict_eq(d, dark.get("color"));
            if !l_is && !d_is {
                if stored && jsv::present(now).is_some() {
                    tokens.insert(k.clone(), Value::Array(vec![l.cloned().unwrap_or(Value::Null), d.cloned().unwrap_or(Value::Null)]));
                    pairs_written = true;
                }
                continue;
            }
            let family = tpl(v.get("family"));
            let half = |m: &str, h: &Value| -> Value {
                if jsv::truthy(h.get("base")) && like.is_some() {
                    Value::String(format!("{BASE_REF}{k}@{m}"))
                } else if h.get("family").and_then(|f| f.as_str()) == Some("literal") {
                    h.get("color").cloned().unwrap_or(Value::Null)
                } else {
                    Value::String(ref_of(&family, m, h))
                }
            };
            let lv = if l_is { half("light", light) } else { l.cloned().unwrap_or(Value::Null) };
            let dv = if d_is { half("dark", dark) } else { d.cloned().unwrap_or(Value::Null) };
            tokens.insert(k.clone(), Value::Array(vec![lv, dv]));
        }
        out.insert("tokens".into(), Value::Object(tokens));
    }
    if pal_on && jsv::truthy(pal.get("lift")) && jsv::truthy(out.get("components")) {
        let mut comps = out.get("components").and_then(|c| c.as_object()).cloned().unwrap_or_default();
        for (target, key, ground) in lift_parts() {
            let Some(lift) = pal.get("lift").and_then(|l| l.get(&ground)).filter(|l| jsv::truthy(Some(l))) else { continue };
            let literal = format!("light-dark({}, {})", tpl(lift.get("light").and_then(|x| x.get("color"))), tpl(lift.get("dark").and_then(|x| x.get("color"))));
            let one = |m: &str| -> R<String> {
                let r = lift.get(m).filter(|r| !jsv::is_undef(Some(r))).ok_or_else(|| type_error("family"))?;
                Ok(if r.get("family").and_then(|f| f.as_str()) == Some("literal") { tpl(r.get("color")) } else { ref_of("neutral", m, r) })
            };
            let refs = format!("light-dark({}, {})", one("light")?, one("dark")?);
            let Some(block) = comps.get(target).and_then(|t| t.get(&key)).cloned() else { continue };
            if !strict_eq(block.get("--color-text-secondary"), Some(&Value::String(literal))) {
                continue;
            }
            let mut t = comps.get(target).and_then(|t| t.as_object()).cloned().unwrap_or_default();
            let mut b = block.as_object().cloned().unwrap_or_default();
            b.insert("--color-text-secondary".into(), Value::String(refs));
            t.insert(key.clone(), Value::Object(b));
            comps.insert(target.to_string(), Value::Object(t));
        }
        out.insert("components".into(), Value::Object(comps));
    }
    let mut uses_palette = false;
    let mut base_modes: Vec<String> = vec![];
    let body = crate::json::stringify(&jsv::json_view(&Value::Object(out)), 2);
    let body = jsr::replace_fn(r#""@@base:(--[a-z0-9-]+)@(light|dark)""#, "g", &body, |g| {
        let (token, m) = (g[1].unwrap(), g[2].unwrap());
        if !base_modes.iter().any(|x| x == m) {
            base_modes.push(m.to_string());
        }
        format!("baseIn({}, '{m}')", crate::json::stringify(&Value::String(token.into()), 0))
    });
    let body = jsr::replace_fn(
        r#""@@palette:(?:(black|white)|([a-z][a-z0-9-]*)\.(light|dark)\.(\d+(?:\.\d+)?)(?:\+([0-9a-f]{2}))?)""#,
        "g",
        &body,
        |g| {
            uses_palette = true;
            if let Some(end) = g[1] {
                return format!("palette.{end}");
            }
            let alpha = g[5].map(|a| format!(" + '{a}'")).unwrap_or_default();
            format!("palette{}.{}[{}]{alpha}", family_read(g[2].unwrap()), g[3].unwrap(), g[4].unwrap())
        },
    );
    let body = jsr::replace_fn(r#""([^"\n]*@@palette:[^"\n]*)""#, "g", &body, |g| {
        uses_palette = true;
        let inner = jsr::replace_fn(r"@@palette:([a-z][a-z0-9-]*)\.(light|dark)\.(\d+(?:\.\d+)?)", "g", g[1].unwrap(), |h| {
            format!("${{palette{}.{}[{}]}}", family_read(h[1].unwrap()), h[2].unwrap(), h[3].unwrap())
        });
        format!("`{inner}`")
    });
    let cwd_on = !cwd.as_os_str().is_empty();
    let mut lines: Vec<String> = vec![
        format!("// Generated by `{P}` from {slug}.settings.json on every change: do not edit."),
        format!("// Built from settings {}.", settings_stamp(data)),
        format!("// Colors from settings {}.", colors_stamp(data)),
    ];
    if pairs_written || (stored && token_writes(&data.settings).iter().any(|w| w.modes.len() > 1)) {
        lines.push(KEPT_PAIRS_LINE.to_string());
    }
    if cwd_on {
        lines.push(format!("// Built with {slug}.theme.ts {}.", theme_source_hash(cwd, slug)));
    }
    if let (Some(like), true) = (like, cwd_on) {
        lines.push(format!("// Built on @astryxdesign/theme-{like} {}.", base_version_of(cwd, like).unwrap_or_else(|| "unknown".into())));
    }
    lines.push(format!("// Change it with `{P} set {slug} ...`; your own changes go in {slug}.theme.ts."));
    lines.push(if base_modes.is_empty() { "import {defineTheme} from '@astryxdesign/core/theme';" } else { "import {defineTheme, tokenDefaults} from '@astryxdesign/core/theme';" }.to_string());
    if let Some(like) = like {
        lines.push(format!("import {{{like}Theme as base}} from '@astryxdesign/theme-{like}/built';"));
    }
    if uses_palette {
        lines.push(palette_import(slug));
    }
    if !base_modes.is_empty() {
        lines.push(String::new());
        lines.extend(BASE_IN_SOURCE.iter().map(|s| s.to_string()));
    }
    lines.push(String::new());
    lines.push(format!("export const {}Settings = defineTheme({{", camel(slug)));
    if like.is_some() {
        lines.push("  extends: base,".into());
    }
    let body_lines: Vec<&str> = body.split('\n').collect();
    if body_lines.len() > 2 {
        lines.extend(body_lines[1..body_lines.len() - 1].iter().map(|s| s.to_string()));
    }
    lines.push("});".into());
    lines.push(String::new());
    Ok(seal_module(&lines.join("\n")))
}

/// `BASE_IN_SOURCE`: the generated module's reader of the base theme's own
/// value of a token in one mode.
const BASE_IN_SOURCE: &[&str] = &[
    "// A mode the theme leaves to its base theme reads the base's value as it is now.",
    "const baseIn = (token: string, mode: 'light' | 'dark'): string => {",
    "  const value = String(",
    "    (base.tokens as Record<string, unknown> | undefined)?.[token] ??",
    "      tokenDefaults[token] ??",
    "      '',",
    "  ).trim();",
    "  const pair = /^light-dark\\(([\\s\\S]*)\\)$/.exec(value);",
    "  if (!pair) return value;",
    "  let depth = 0;",
    "  for (let i = 0; i < pair[1].length; i++) {",
    "    const ch = pair[1][i];",
    "    if (ch === '(') depth++;",
    "    else if (ch === ')') depth--;",
    "    else if (ch === ',' && depth === 0)",
    "      return (mode === 'light' ? pair[1].slice(0, i) : pair[1].slice(i + 1)).trim();",
    "  }",
    "  return value;",
    "};",
];

// TEMP: replace with compile::theme_source_hash (the compile lane), which
// follows every local module the source imports.
fn theme_source_hash(cwd: &Path, slug: &str) -> String {
    let f = super::super::settings::theme_files(cwd, slug);
    let mut h = Sha256::new();
    let name = format!("{slug}.theme.ts");
    match std::fs::read(&f.ts) {
        Err(_) => {
            h.update(format!("{name}\0").as_bytes());
            h.update(theme_module_source(slug).as_bytes());
        }
        Ok(bytes) => {
            h.update(format!("{name}\0").as_bytes());
            h.update(&bytes);
        }
    }
    h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect()
}

//! `ownTokenProblems(ctx, slug, data)` (`_edit.mjs`): the values a theme's
//! own source gives `defineTheme()` that `set` refuses, each with why and
//! the line of the file that writes it, judged with the rules `set` uses.
//! The input is read as a build evaluates it ([`super::own_values::J`]);
//! the source's syntax names the file and line of each value.

use super::compile::own_source::{own_token_entries, OwnTokenEntry};
use super::context::Ctx;
use super::err::{Fail, R};
use super::own_values::{as_written, describe_value, vars_in, J};
use super::tables::P;
use super::types::ThemeData;
use crate::json::{Map, Value};
use std::path::Path;

/// One value refused.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnProblem {
    pub token: String,
    pub key: Option<String>,
    pub value: String,
    pub why: String,
    pub run: Vec<String>,
    pub line: Option<u32>,
    /// The file, as the project names it; None for the theme's own file.
    pub file: Option<String>,
}

/// Where a value is written: its line, and its file when not the theme's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct At {
    pub line: Option<u32>,
    pub file: Option<String>,
}

/// What `ownThemeInput` and Core give the judge, read in the engine once.
pub struct Loaded {
    pub input: J,
    pub theme_tokens: J,
    pub error: Option<String>,
    pub chain: Vec<J>,
    /// The base theme's own top tokens (`topTokensOf(baseModule)`).
    pub base: indexmap::IndexMap<String, Option<String>>,
    /// Core's own tokens on each surface (`coreSurfaceTokens`).
    pub on_dark: J,
    pub on_light: J,
}

const CORE_READS: &str = r#"(defineTheme) => {
  let bare = null;
  try { bare = defineTheme({name: 'astryx-defaults'}); } catch {}
  return {onDark: bare?.__onDark?.tokens ?? {}, onLight: bare?.__onLight?.tokens ?? {}};
}"#;

/// `derivedPrivateCopies(tokens, defineTheme)`, as the engine runs Core.
const DERIVED: &str = r#"(defineTheme, tokens) => {
  const names = Object.keys(tokens).filter(name => name.startsWith('--_'));
  if (names.length === 0 || typeof defineTheme !== 'function') return [];
  let derived;
  try {
    derived = defineTheme({name: 'derived-private-copies', tokens: Object.fromEntries(Object.entries(tokens).filter(([name]) => !name.startsWith('--_')))})?.tokens ?? {};
  } catch { return []; }
  let unset = {};
  try { unset = defineTheme({name: 'derived-private-copies'})?.tokens ?? {}; } catch {}
  return names.filter(name => [derived[name], unset[name]].includes(String(tokens[name])));
}"#;

fn eval(s: &mut crate::js::live::LiveSession, src: &str) -> Option<boa_engine::JsValue> {
    s.ctx().eval(boa_engine::Source::from_bytes(src)).ok()
}

/// `ownThemeInput(ctx, slug, like)` with what Core sets on its surfaces
/// and the private copies Core derives in each tokens map the judge reads.
pub fn load(ctx: &Ctx, slug: &str, data: &ThemeData) -> Option<(Loaded, Vec<(Vec<String>, Vec<String>)>)> {
    let cwd = ctx.project.cwd.to_string_lossy().to_string();
    let cli_root = crate::cli::env::cli_root().to_string_lossy().to_string();
    let file = super::settings::theme_files(&ctx.project.cwd, slug).ts.to_string_lossy().to_string();
    let base = data.like.as_deref().filter(|l| !l.is_empty()).and_then(|l| super::project::base_module(&ctx.project.cwd, l)).map(|f| super::compile::own_source::top_tokens_of(&f)).unwrap_or_default();
    crate::js::live::with_live(|s| {
        let (input_js, theme_js, error, chain_js) = crate::commands::theme_build::build_impl::load_theme_input_full(s, &cwd, &cli_root, &file, Some(slug))?;
        let ser = eval(s, super::own_values::SERIALIZE)?;
        let typed = |s: &mut crate::js::live::LiveSession, v: &boa_engine::JsValue| -> J { s.call(&ser, &[v.clone()]).ok().and_then(|t| s.to_value(&t).ok()).map(|t| J::from_tagged(&t)).unwrap_or(J::Undef) };
        let input = typed(s, &input_js);
        let theme_tokens = match &theme_js {
            Some(t) => {
                let tok = s.get(t, "tokens");
                typed(s, &tok)
            }
            None => J::Undef,
        };
        let chain: Vec<J> = chain_js.iter().map(|c| typed(s, c)).collect();
        let define = crate::commands::theme_build::build_impl::core_define_theme(s, &cwd, &cli_root);
        let (on_dark, on_light) = match (&define, eval(s, CORE_READS)) {
            (Some(d), Some(f)) => match s.call(&f, &[d.clone().into()]) {
                Ok(r) => {
                    let o = r.as_object().map(|o| o.clone());
                    let dark = o.as_ref().map(|o| s.get(o, "onDark")).unwrap_or_default();
                    let light = o.as_ref().map(|o| s.get(o, "onLight")).unwrap_or_default();
                    (typed(s, &dark), typed(s, &light))
                }
                Err(_) => (J::Obj(vec![]), J::Obj(vec![])),
            },
            _ => (J::Obj(vec![]), J::Obj(vec![])),
        };
        // The private copies Core derives for each tokens map the judge
        // reads, by the path of its block.
        let mut copies: Vec<(Vec<String>, Vec<String>)> = vec![];
        if let (Some(d), Some(f)) = (&define, eval(s, DERIVED)) {
            let mut blocks: Vec<(Vec<String>, boa_engine::JsValue)> = vec![];
            fn gather(s: &mut crate::js::live::LiveSession, block: &boa_engine::JsValue, path: Vec<String>, out: &mut Vec<(Vec<String>, boa_engine::JsValue)>) {
                let Some(o) = block.as_object().map(|o| o.clone()) else { return };
                if path.len() > 24 {
                    return;
                }
                let tokens = s.get(&o, "tokens");
                if tokens.is_object() {
                    out.push((path.clone(), tokens));
                }
                for surface in ["onDark", "onLight"] {
                    let b = s.get(&o, surface);
                    let mut p = path.clone();
                    p.push(surface.into());
                    gather(s, &b, p, out);
                }
                let ad = s.get(&o, "adaptations");
                if let Some(ad) = ad.as_object().map(|a| a.clone()) {
                    let rules = s.get(&ad, "rules");
                    if let Some(r) = rules.as_object().filter(|r| r.is_array()).map(|r| r.clone()) {
                        let n = s.get(&r, "length").as_number().unwrap_or(0.0) as usize;
                        for i in 0..n {
                            let rule = s.get(&r, &i.to_string());
                            let value = rule.as_object().map(|x| s.get(&x.clone(), "value")).unwrap_or_default();
                            let mut p = path.clone();
                            p.extend(["adaptations".to_string(), "rules".to_string(), i.to_string(), "value".to_string()]);
                            gather(s, &value, p, out);
                        }
                    }
                }
            }
            gather(s, &input_js, vec![], &mut blocks);
            for (i, c) in chain_js.iter().enumerate() {
                gather(s, c, vec![format!("\u{0}chain{i}")], &mut blocks);
            }
            for (path, tokens) in blocks {
                if let Ok(r) = s.call(&f, &[d.clone().into(), tokens]) {
                    let names = s.string_items(&r);
                    if !names.is_empty() {
                        copies.push((path, names));
                    }
                }
            }
        }
        Some((Loaded { input, theme_tokens, error, chain, base, on_dark, on_light }, copies))
    })
}

/// The file an entry is in, as the project names it.
pub fn file_of(cwd: &Path, e: &OwnTokenEntry) -> Option<String> {
    e.file.as_ref().map(|f| crate::discovery::nodepath::relative(&cwd.to_string_lossy(), &f.to_string_lossy()))
}

pub fn at_of(cwd: &Path, e: &OwnTokenEntry) -> At {
    At { line: e.line, file: file_of(cwd, e) }
}

/// `labelOf(path)`: a scope path as the file writes it.
pub fn label_of(path: &[String]) -> String {
    super::jsr::replace(r"\.(\d+)(?=\.|$)", "g", &path.join("."), "[$1]")
}

/// The entries the judge reads, with where each is written.
pub struct Places<'a> {
    pub cwd: &'a Path,
    pub entries: Vec<OwnTokenEntry>,
    pub tokens_line: Option<u32>,
}

impl<'a> Places<'a> {
    pub fn new(cwd: &'a Path, slug: &str) -> Places<'a> {
        let entries: Vec<OwnTokenEntry> = own_token_entries(cwd, slug).into_iter().filter(|e| !e.overridden).collect();
        let tokens_line = entries.iter().find(|e| e.kind == "unresolved").and_then(|e| e.line);
        Places { cwd, entries, tokens_line }
    }
    /// `whereOf(token)`.
    pub fn where_of(&self, token: &str) -> At {
        match self.entries.iter().find(|x| x.token.as_deref() == Some(token) && x.kind != "scoped" && x.kind != "chain") {
            Some(e) => at_of(self.cwd, e),
            None => At { line: self.tokens_line, file: None },
        }
    }
    /// `whereKey(scope, key)`.
    pub fn where_key(&self, scope: &str, key: &str) -> Option<At> {
        self.entries.iter().find(|x| (x.kind == "field" || x.kind == "key") && x.scope.as_deref().unwrap_or("") == scope && x.key == key).map(|e| at_of(self.cwd, e))
    }
    /// `whereIn(scope, token)`.
    pub fn where_in(&self, scope: &str, token: &str) -> At {
        let first = scope.split('.').next().unwrap_or("");
        self.entries
            .iter()
            .find(|x| x.kind == "scoped" && x.scope.as_deref() == Some(scope) && x.token.as_deref() == Some(token))
            .or_else(|| self.entries.iter().find(|x| x.kind == "scope" && x.key == first))
            .map(|e| at_of(self.cwd, e))
            .unwrap_or_default()
    }
}

/// `nonTextMessage(ctx, slug, [name, value, kind])`.
pub fn non_text_message(ctx: &Ctx, slug: &str, name: &str, value: &J, kind: &str) -> String {
    let ty = ctx.c.type_of(name);
    if kind == "object" {
        return format!("{slug}.theme.ts gives {name} an object ({}); a token value is a CSS value in quotes, such as '8px' (only a color takes a [light, dark] pair).", describe_value(value));
    }
    if kind == "unit" {
        let list = match value {
            J::Arr(a) => a.clone(),
            _ => vec![],
        };
        let n = list.iter().find_map(|x| match x {
            J::Num(n) if n.is_finite() && *n != 0.0 => Some(*n),
            _ => None,
        });
        return format!(
            "{slug}.theme.ts gives {name}, a size, a [light, dark] pair with a number without a unit ({}); a size needs one, and is the same in light and dark, so give one value{}.",
            list.iter().map(|x| if matches!(x, J::Undef | J::Null) { String::new() } else { x.string() }).collect::<Vec<_>>().join(", "),
            n.map(|n| format!(", such as '{}px'", crate::json::js_number_to_string(n))).unwrap_or_default()
        );
    }
    let one = match value {
        J::Arr(a) => a.iter().find(|x| !matches!(x, J::Str(_))).cloned().unwrap_or(J::Undef),
        other => other.clone(),
    };
    let example = match one {
        J::Num(n) if n.is_finite() => Some(if ty == "size" { format!("'{}px'", crate::json::js_number_to_string(n)) } else { format!("'{}'", crate::json::js_number_to_string(n)) }),
        _ => None,
    };
    let pair = matches!(value, J::Arr(_));
    let shape = if pair { "a [light, dark] pair of two CSS values in quotes" } else { "a CSS value in quotes" };
    format!(
        "{slug}.theme.ts gives {name} the value {}, which is not text: a token value is {shape}{}.",
        describe_value(value),
        example.map(|e| format!(" (such as {})", if pair { format!("[{e}, {e}]") } else { e })).unwrap_or_default()
    )
}

/// `refused(token, value, reads, flags, element)`: set's own check of a
/// value, its refusal less "Nothing was changed.".
pub fn refused(ctx: &Ctx, slug: &str, data: &ThemeData, token: &str, value: &str, reads: &[String], on: Option<&str>, element: Option<&Map<String, Value>>) -> R<Option<String>> {
    let empty = ThemeData { settings: vec![], ..data.clone() };
    let flags = super::check::Flags { on: on.map(String::from), reads: Some(reads.to_vec()), element: element.cloned(), ..Default::default() };
    match super::check::check_setting(ctx, slug, &empty, token, Some(value), &flags, false) {
        Ok(_) => Ok(None),
        Err(Fail::A(e)) => Ok(Some(super::jsr::replace(r" Nothing was changed\.$", "", &e.message, ""))),
        Err(e) => Err(e),
    }
}

/// A value of a block of custom properties as text, for `element`.
pub fn element_map(entries: &[(String, J)]) -> Map<String, Value> {
    entries.iter().map(|(k, v)| (k.clone(), super::own_values::to_value(v))).collect()
}

/// `vars_in`, re-exported for the judge.
pub fn vars(node: &J) -> Vec<String> {
    vars_in(node)
}

/// `as_written`, re-exported for the judge.
pub fn written(v: &J) -> String {
    as_written(v)
}

/// The suggestion line a heading weight's refusal offers.
pub fn headings_line(slug: &str, given: &str) -> String {
    format!("{P} set {slug} headings {}", crate::discovery::package_manager::quote_command_argument(given))
}

/// `ownTokenRefusal(ctx, slug, data)` as `refuseOwnTokenValues` throws it.
pub fn refuse_own_token_values(ctx: &Ctx, slug: &str, data: &ThemeData) -> R<()> {
    use crate::discovery::package_manager::quote_command_argument as q;
    let bad = super::own_judge::own_token_problems(ctx, slug, data)?;
    if bad.is_empty() {
        return Ok(());
    }
    let own = format!("themes/{slug}/{slug}.theme.ts");
    let file = bad[0].file.clone().unwrap_or_else(|| own.clone());
    let mut items: Vec<String> = bad
        .iter()
        .take(3)
        .map(|b| {
            let where_ = match (&b.file, b.line) {
                (Some(f), Some(l)) => format!(" (in {f}, line {l})"),
                (Some(f), None) => format!(" (in {f})"),
                (None, Some(l)) => format!(" (line {l})"),
                (None, None) => String::new(),
            };
            format!("{}{}{where_}: {}", b.token, if b.value.is_empty() { String::new() } else { format!(": \"{}\"", b.value) }, super::jsr::replace(r"\.+$", "", &b.why, ""))
        })
        .collect();
    let mut list = items.join("; ");
    if bad.len() > 3 {
        list.push_str(&format!("; and {} more", bad.len() - 3));
    }
    items.clear();
    let stop = if super::jsr::test(r"[?!]$", "", &list) { "" } else { "." };
    let message = format!(
        "{own} gives {} the editor refuses, since the build would not apply {} as written: {list}{stop} Change it in {file}. Nothing was changed.",
        if bad.len() == 1 { "a value".to_string() } else { format!("{} values", bad.len()) },
        if bad.len() == 1 { "it" } else { "them" }
    );
    let mut suggestions = vec![match bad[0].line {
        Some(l) => crate::cli::command::Suggestion { name: format!("sed -n {l}p {}", q(&file)), reason: Some("see the line that sets it".into()) },
        None => crate::cli::command::Suggestion { name: format!("grep -n -- {} {}", q(bad[0].key.as_deref().unwrap_or(&bad[0].token)), q(&file)), reason: Some("see the line".into()) },
    }];
    for b in &bad {
        for name in &b.run {
            suggestions.push(crate::cli::command::Suggestion { name: name.clone(), reason: Some(format!("then this, once {} is taken out of {}", b.token, b.file.clone().unwrap_or_else(|| own.clone()))) });
        }
    }
    Err(super::err::aerr(message, suggestions, "ERR_THEME_INVALID"))
}

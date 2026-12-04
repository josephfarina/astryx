//! The body of `compileTheme`: one `Compile` per call, holding the theme as
//! it is written, its tokens per mode and the notes, with the JS closures
//! as methods (blocks and writes here; padding, states, the settings loop
//! and the finishing passes in the files beside).

mod end;
pub(crate) mod pad;
mod run;
mod states;

use super::js::*;
use super::parts::{has_target, parts_of, slot_of};
use crate::commands::experimental::theme_editor::compiler::is_color_token;
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::err::R;
use crate::commands::experimental::theme_editor::types::ThemeData;
use crate::json::{Map, Value};
use indexmap::IndexMap;

/// A setting as compileTheme passes it around: its fields, and its place in
/// the theme's settings (none for one made for a single write, `{...s}`).
#[derive(Clone, Debug)]
pub(super) struct Sx {
    pub id: Option<usize>,
    pub f: Obj,
}

impl Sx {
    pub fn get(&self, k: &str) -> Option<&str> {
        tf(&self.f, k)
    }
    /// `{...s, k: v}`: a new object (no identity).
    pub fn with(&self, k: &str, v: Option<&str>) -> Sx {
        let mut f = self.f.clone();
        match v {
            Some(v) => {
                f.insert(k.to_string(), Value::String(v.to_string()));
            }
            None => {
                // `{...s, k: undefined}`: unset, as every read takes it.
                f.shift_remove(k);
            }
        }
        Sx { id: None, f }
    }
    pub fn thing(&self) -> String {
        js_str(self.f.get("thing"))
    }
    pub fn value(&self) -> String {
        js_str(self.f.get("value"))
    }
}

/// A token's halves as the theme writes them.
#[derive(Clone, Debug, Default)]
pub(super) struct Halves {
    pub light: Option<String>,
    pub dark: Option<String>,
}

pub(super) struct Compile<'a> {
    pub ctx: &'a Ctx,
    pub data: ThemeData,
    /// The settings, each with its place in the theme's settings.
    pub settings: Vec<Sx>,
    pub base: &'a Value,
    pub theme: Obj,
    pub tok: IndexMap<String, Halves>,
    pub mode_only: Option<&'static str>,
    pub own_tok: Option<Map<String, Value>>,
    pub tokens: Map<String, Value>,
    pub size_notes: Vec<String>,
    pub compile_notes: Vec<String>,
    pub pad_queue: IndexMap<String, (String, Sx, Vec<Sx>)>,
}

/// `compileTheme(ctx, data, base)`.
pub(super) fn compile(ctx: &Ctx, data: &mut ThemeData, base: &Value) -> R<Value> {
    {
        let mut run = ctx.run.borrow_mut();
        run.theme_settings = Some(data.settings.clone());
        run.size_notes = vec![];
        run.compile_notes = vec![];
    }
    super::saved::read_saved_states(ctx, data);
    // The settings a part's reach reads are the ones as read.
    ctx.run.borrow_mut().theme_settings = Some(data.settings.clone());
    let settings: Vec<Sx> = data.settings.iter().enumerate().filter(|(_, s)| super::saved::value_problem(&s.fields).is_none()).map(|(i, s)| Sx { id: Some(i), f: s.fields.clone() }).collect();
    let mut filtered = data.clone();
    filtered.entry_notes = None;
    filtered.settings = data.settings.iter().filter(|s| super::saved::value_problem(&s.fields).is_none()).cloned().collect();
    let mode_only = match data.mode.as_str() {
        "light-only" => Some("light"),
        "dark-only" => Some("dark"),
        _ => None,
    };
    let mut theme = Obj::new();
    theme.insert("name".into(), Value::String(data.name.clone()));
    theme.insert("tokens".into(), Value::Object(Map::new()));
    theme.insert("components".into(), Value::Object(Map::new()));
    let mut c = Compile {
        ctx,
        data: filtered,
        settings,
        base,
        theme,
        tok: IndexMap::new(),
        mode_only,
        own_tok: None,
        tokens: crate::commands::experimental::theme_editor::parts::token_defaults(&ctx.project),
        size_notes: vec![],
        compile_notes: vec![],
        pad_queue: IndexMap::new(),
    };
    c.run()?;
    let theme = c.finish()?;
    let mut run = ctx.run.borrow_mut();
    run.size_notes = c.size_notes;
    run.compile_notes = c.compile_notes;
    Ok(Value::Object(theme))
}

impl<'a> Compile<'a> {
    /// `base.<mode>[k]`.
    pub fn base_tok(&self, m: &str, k: &str) -> Option<String> {
        self.base.get(m).and_then(|b| b.get(k)).filter(|v| !v.is_null()).map(|v| js_str(Some(v)))
    }

    /// `ownTokenValues()`.
    pub fn own_token_values(&mut self) -> Map<String, Value> {
        if self.own_tok.is_none() {
            self.own_tok = Some(super::own_source::own_source_token_values(&self.ctx.project.cwd, &self.data.name));
        }
        self.own_tok.clone().unwrap()
    }

    /// `partsOf(ctx, s)`.
    pub fn parts(&self, s: &Sx) -> Vec<String> {
        parts_of(self.ctx, &s.f, s.id)
    }

    /// `keptTokens(t)`.
    pub fn kept_tokens(&mut self, t: Option<&str>) -> IndexMap<String, String> {
        let mut out = IndexMap::new();
        for x in self.settings.clone() {
            let f = &x.f;
            if sf(f, "source") == Some("token")
                && !truthy(f, "when")
                && !truthy(f, "state")
                && !(self.mode_only.is_some() && truthy(f, "mode") && sf(f, "mode") != self.mode_only)
                && (!truthy(f, "on") || t.map_or(false, |t| self.parts(&x).iter().any(|p| p == t)))
            {
                out.insert(x.thing(), x.value());
            }
        }
        for (k, v) in self.own_token_values() {
            out.insert(k, js_str(Some(&v)));
        }
        out
    }

    /// `keptSizes(t)`.
    pub fn kept_sizes(&mut self, t: Option<&str>) -> Vec<(String, String)> {
        self.kept_tokens(t).into_iter().filter(|(k, _)| k.starts_with("--size-element-")).collect()
    }

    /// `putTok(name, v, mode)` with one value.
    pub fn put_tok(&mut self, name: &str, v: &str, mode: Option<&str>) {
        let modal = matches!(self.ctx.c.type_of(name), "color" | "shadow");
        let half = mode.or(self.mode_only);
        let t = self.tok.entry(name.to_string()).or_default();
        if !modal || half.map_or(true, |h| h.is_empty()) || (mode.is_none() && super::colors::parse_color(crate::commands::experimental::theme_editor::jsr::trim(v)).is_none()) {
            t.light = Some(v.to_string());
            t.dark = Some(v.to_string());
            return;
        }
        match half {
            Some("light") => t.light = Some(v.to_string()),
            Some("dark") => t.dark = Some(v.to_string()),
            _ => {}
        }
    }

    /// `putTok(name, [light, dark], mode)`.
    pub fn put_tok_pair(&mut self, name: &str, light: &str, dark: &str) {
        let t = self.tok.entry(name.to_string()).or_default();
        t.light = Some(light.to_string());
        t.dark = Some(dark.to_string());
    }

    /// The components object.
    pub fn comps(&mut self) -> &mut Obj {
        obj(&mut self.theme, "components")
    }

    /// The path of a setting's block: its style key and its pseudo-class.
    pub fn slot(&self, s: &Sx, target: &str) -> (String, Option<String>) {
        let sl = slot_of(self.ctx, target, s.get("state"), s.get("when"));
        (sl.key, sl.pseudo)
    }

    /// The object at a path under `components`, each step `??= {}`.
    pub fn at(&mut self, path: &[String]) -> &mut Obj {
        let mut o = self.comps();
        for k in path {
            o = obj(o, k);
        }
        o
    }

    /// `block(s, target)`'s path.
    pub fn block_path(&self, s: &Sx, target: &str) -> Vec<String> {
        let (key, pseudo) = self.slot(s, target);
        let mut p = vec![target.to_string(), key];
        if let Some(ps) = pseudo {
            p.push(ps);
        }
        p
    }

    /// `block(s, target)`.
    pub fn block(&mut self, s: &Sx, target: &str) -> &mut Obj {
        let p = self.block_path(s, target);
        self.at(&p)
    }

    /// `modeBlock(s, target, mode)`'s path.
    pub fn mode_block_path(&self, s: &Sx, target: &str, mode: &str) -> Vec<String> {
        let (key, pseudo) = self.slot(s, target);
        let mut p = vec![target.to_string(), key, format!("@{mode}")];
        if let Some(ps) = pseudo {
            p.push(ps);
        }
        p
    }

    /// `modeBlock(s, target, mode)`.
    pub fn mode_block(&mut self, s: &Sx, target: &str, mode: &str) -> &mut Obj {
        let p = self.mode_block_path(s, target, mode);
        self.at(&p)
    }

    /// `dirBlock(s, target, dir)`: the block's path and the key in it.
    pub fn dir_block(&self, s: &Sx, target: &str, dir: &str) -> (Vec<String>, String) {
        if s.get("state").is_none() && s.get("when").is_none() {
            return (self.block_path(s, target), format!(":where({dir})"));
        }
        let (key, pseudo) = self.slot(s, target);
        match pseudo {
            None => (self.block_path(s, target), dir.to_string()),
            Some(ps) => (vec![target.to_string(), key], format!("{ps}{dir}")),
        }
    }

    /// `b[key] = {...(b[key] ?? {}), ...rule}` at a dir block.
    pub fn merge_dir(&mut self, s: &Sx, target: &str, dir: &str, rule: &Obj) {
        let (path, key) = self.dir_block(s, target, dir);
        let b = self.at(&path);
        let r = obj(b, &key);
        for (k, v) in rule {
            r.insert(k.clone(), v.clone());
        }
    }

    pub fn note(&mut self, n: String) {
        self.compile_notes.push(n);
    }

    pub fn has_target(&self, t: &str) -> bool {
        has_target(self.ctx, t)
    }

    /// Whether a token is a color by its type or its name.
    pub fn is_color(&self, k: &str) -> bool {
        self.ctx.c.type_of(k) == "color" || is_color_token(k)
    }
}

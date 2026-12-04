//! The judge of `ownTokenProblems` (`_edit.mjs`): each block of what a
//! theme's own source gives (its tokens and local tokens, its parts, its
//! surfaces and adaptation rules), every theme between it and the editor's
//! settings, its typography and its radius scale, and the typography
//! tokens Core builds from it.

use super::compile::own_source::OwnTokenEntry;
use super::context::Ctx;
use super::err::R;
use super::names::nearest;
use super::own_tokens::{at_of, label_of, non_text_message, refused, At, Loaded, OwnProblem, Places};
use super::own_values::{describe_value, J};
use super::types::ThemeData;
use crate::json::{Map, Value};

pub(crate) struct Judge<'a> {
    pub(crate) ctx: &'a Ctx,
    pub(crate) slug: &'a str,
    pub(crate) data: &'a ThemeData,
    pub(crate) known: Map<String, Value>,
    pub(crate) places: Places<'a>,
    pub(crate) out: Vec<OwnProblem>,
    pub(crate) named: Vec<String>,
    pub(crate) read_vars: Vec<String>,
    pub(crate) own_text: Vec<(String, String)>,
    pub(crate) copies: Vec<(Vec<String>, Vec<String>)>,
    pub(crate) loaded: &'a Loaded,
    pub(crate) vars: Vec<Value>,
    pub(crate) element_vars: Vec<String>,
}

pub(crate) type Where<'w> = &'w dyn Fn(&Places, &str, &str) -> At;

impl Judge<'_> {
    pub(crate) fn file_name(&self, at: &At) -> String {
        at.file.clone().unwrap_or_else(|| format!("{}.theme.ts", self.slug))
    }

    pub(crate) fn push(&mut self, token: String, key: Option<String>, value: String, why: String, at: At) {
        self.out.push(OwnProblem { token, key, value, why, run: vec![], line: at.line, file: at.file });
    }

    /// `judge(token, value, file, reads, element)`.
    pub(crate) fn judge(&self, token: &str, value: &J, file: &str, reads: &[String], element: Option<&Map<String, Value>>) -> R<Option<String>> {
        if matches!(value, J::Null) {
            return Ok(None);
        }
        let value = value.as_primitive();
        let custom = !self.known.contains_key(token);
        if let J::Arr(a) = &value {
            if a.len() != 2 || a.iter().any(|h| !matches!(h, J::Str(_))) {
                return Ok(Some(non_text_message(self.ctx, self.slug, token, &value, "value")));
            }
            if custom {
                return Ok(None);
            }
            if !super::compiler::is_color_token(token) {
                let unitless = self.ctx.c.type_of(token) == "size" && a.iter().all(|h| super::jsr::test(r"^\d*\.?\d+$", "", super::jsr::trim(&h.string())));
                return Ok(Some(if unitless {
                    let nums = J::Arr(a.iter().map(|h| J::Num(crate::commands::build::js_to_number(&h.string()))).collect());
                    non_text_message(self.ctx, self.slug, token, &nums, "unit")
                } else {
                    format!("{file} gives {token} a [light, dark] pair, but only colors differ by mode: the build would write light-dark(), which browsers take only for colors; give it one value")
                }));
            }
            for (i, h) in a.iter().enumerate() {
                if let Some(why) = refused(self.ctx, self.slug, self.data, token, &h.string(), reads, None, element)? {
                    return Ok(Some(format!("its {} half: {why}", if i == 0 { "light" } else { "dark" })));
                }
            }
            return Ok(None);
        }
        let J::Str(text) = &value else {
            let kind = if value.is_object() { "object" } else { "value" };
            return Ok(Some(non_text_message(self.ctx, self.slug, token, &value, kind)));
        };
        if custom {
            return Ok(super::typed_value::unknown_var_ref(text, &self.known, token, Some(reads)).map(|r| format!("{token} passes its value on to what reads it: {}", r.message)));
        }
        if super::jsr::test(r"^light-dark\(", "i", text) && !super::compiler::is_color_token(token) {
            return Ok(Some(format!("{file} gives {token} a [light, dark] pair, but only colors differ by mode: the build would write light-dark(), which browsers take only for colors; give it one value")));
        }
        refused(self.ctx, self.slug, self.data, token, text, reads, None, element)
    }

    /// `judgeProperty(prop, value, file, reads, component)`.
    pub(crate) fn judge_property(&self, prop: &str, value: &J, file: &str, reads: &[String], component: Option<&str>) -> R<Option<String>> {
        let value = value.as_primitive();
        if let (J::Str(v), Some(c)) = (&value, component) {
            if (prop == "font-family" || prop == "font") && self.ctx.project.target(c).is_some() {
                let families = if prop == "font" { crate::commands::theme_build::fonts::font_shorthand_family_list(v) } else { v.clone() };
                let why = if families.is_empty() { None } else { refused(self.ctx, self.slug, self.data, "font-family", &families, reads, Some(c), None)? };
                if let Some(why) = why {
                    return Ok(Some(if prop == "font" { format!("font names the families \"{families}\" last, read as font-family: {why}") } else { why }));
                }
            }
        }
        if let J::Str(v) = &value {
            for m in super::jsr::match_all(&format!(r"var\(\s*({})\s*\)", super::typed_value::CUSTOM_PROPERTY), "gi", v) {
                let name = m[1].clone().unwrap_or_default();
                let Some(text) = self.own_text.iter().find(|(k, _)| *k == name).map(|(_, t)| t.clone()) else { continue };
                let whole = m[0].clone().unwrap_or_default();
                if super::jsr::test(r"\bvar\(", "i", &text) || super::css::match_value(prop, &v.replacen(&whole, &text, 1)).is_some() {
                    continue;
                }
                return Ok(Some(format!("{prop} does not take {}, which {name} holds ({file} sets it), so the browser would drop it", crate::json::stringify(&Value::String(text), 0))));
            }
            return Ok(super::prop_problem::property_value_problem(self.ctx, prop, v, &self.known, Some(reads)));
        }
        if let J::Num(n) = value {
            let shown = crate::json::js_number_to_string(n);
            if !n.is_finite() {
                return Ok(Some(format!("{file} gives {prop} {shown}, a number no CSS value holds (a computed value gone wrong, such as a division by zero), which the build writes as it is and the browser drops: give a CSS value in quotes")));
            }
            return Ok(if super::css::match_value(prop, &shown).is_some() {
                None
            } else {
                Some(format!("{file} gives {prop} the number {shown}, which the build writes as it is ({prop}: {shown}) and {prop} does not take, so the browser drops it; write it with a unit, such as '{shown}px'"))
            });
        }
        Ok(Some(format!("{file} gives {prop} the value {}, which is not text: a part's property is a CSS value in quotes, such as '4px'", describe_value(&value))))
    }

    /// `shadowedPartVar(k, near)`: (name, component).
    pub(crate) fn shadowed_part_var(&self, k: &str, near: bool) -> Option<(String, String)> {
        let shadowed: Vec<(String, String)> = self
            .vars
            .iter()
            .filter_map(|x| Some((x.get("name")?.as_str()?.to_string(), x.get("component")?.as_str()?.to_string())))
            .filter(|(n, _)| self.element_vars.contains(n))
            .collect();
        if let Some(x) = shadowed.iter().find(|(n, _)| n == k) {
            return Some(x.clone());
        }
        if !near {
            return None;
        }
        let names: Vec<String> = shadowed.iter().map(|(n, _)| n.clone()).collect();
        let closest = nearest(k, &names, 3).into_iter().next()?;
        shadowed.into_iter().find(|(n, _)| *n == closest)
    }

    pub(crate) fn part_key_of(&self, component: &str) -> String {
        self.ctx.project.targets.borrow().iter().find(|t| t["component"].as_str() == Some(component)).and_then(|t| t["key"].as_str().map(String::from)).unwrap_or_else(|| component.to_lowercase())
    }
}

/// `ownTokenProblems(ctx, slug, data)`.
pub fn own_token_problems(ctx: &Ctx, slug: &str, data: &ThemeData) -> R<Vec<OwnProblem>> {
    let cwd = ctx.project.cwd.clone();
    let places = Places::new(&cwd, slug);
    let known = super::parts::token_defaults(&ctx.project);
    let mut out: Vec<OwnProblem> = vec![];
    for e in &places.entries {
        let at = at_of(&cwd, e);
        if e.kind == "duplicate" {
            let lines = e.lines.clone().unwrap_or_default().iter().map(|l| l.map(|n| n.to_string()).unwrap_or_else(|| "undefined".into())).collect::<Vec<_>>().join(" and ");
            out.push(OwnProblem { token: "tokens".into(), key: None, value: String::new(), why: format!("defineTheme is given tokens twice (lines {lines}); the build keeps only the last, so the first does nothing: merge them into one"), run: vec![], line: at.line, file: at.file });
        } else if e.not_token {
            let key = super::jsr::replace(r#"^(["'`])(.*)\1$"#, "", &e.key, "$2");
            out.push(OwnProblem { token: key.clone(), key: None, value: String::new(), why: format!("{key} is no token: a token name starts with -- (such as --color-accent), and the build writes any other key as a CSS declaration on the theme's root, which styles every element; for one part, set it as a property on that part (`{} set {slug} {key} <value> --on <part>`)", super::tables::P), run: vec![], line: at.line, file: at.file });
        } else if e.token.as_deref().map_or(false, |t| t.starts_with("--_")) && e.kind != "scoped" && e.kind != "chain" {
            let t = e.token.clone().unwrap();
            out.push(OwnProblem { token: t.clone(), key: None, value: String::new(), why: format!("{t} is a private variable (--_*), which Core sets itself, so the build refuses a theme that sets one: remove it"), run: vec![], line: at.line, file: at.file });
        } else if e.kind == "pair" && e.token.as_ref().map_or(false, |t| known.contains_key(t)) && e.halves.as_ref().map_or(0, |h| h.len()) != 2 {
            let halves = e.halves.clone().unwrap_or_default();
            let shown = halves.iter().map(|h| h.as_ref().map(|v| crate::json::stringify(v, 0)).unwrap_or_else(|| "…".into())).collect::<Vec<_>>().join(", ");
            out.push(OwnProblem {
                token: e.token.clone().unwrap(),
                key: None,
                value: format!("[{shown}]"),
                why: format!("a [light, dark] pair holds exactly two values in quotes, and this holds {}; the build would write {}", halves.len(), if halves.len() < 2 { "light-dark() with an undefined half" } else { "the first two and drop the rest" }),
                run: vec![],
                line: at.line,
                file: at.file,
            });
        }
    }
    if out.iter().any(|b| b.token.starts_with("--_")) {
        return Ok(out);
    }
    let Some((loaded, copies)) = super::own_tokens::load(ctx, slug, data) else { return Ok(out) };
    let input = loaded.input.clone();
    if !input.is_object() {
        return Ok(out);
    }
    let named: Vec<String> = out.iter().map(|b| b.token.clone()).collect();
    let mut j = Judge {
        ctx,
        slug,
        data,
        known,
        places,
        out,
        named,
        read_vars: vec![],
        own_text: vec![],
        copies,
        loaded: &loaded,
        vars: ctx.project.docs.get("vars").and_then(|v| v.as_array()).cloned().unwrap_or_default(),
        element_vars: core_element_vars(ctx),
    };
    core_refusal(&mut j, &input);
    fn collect_reads(node: &J, depth: usize, out: &mut Vec<String>) {
        match node {
            J::Str(s) => {
                for m in super::jsr::match_all(&format!(r"var\(\s*({})", super::typed_value::CUSTOM_PROPERTY), "g", s) {
                    let n = m[1].clone().unwrap_or_default();
                    if !out.contains(&n) {
                        out.push(n);
                    }
                }
            }
            x if x.is_object() && depth < 24 => {
                for (_, v) in x.entries() {
                    collect_reads(&v, depth + 1, out);
                }
            }
            _ => {}
        }
    }
    collect_reads(&input, 0, &mut j.read_vars);
    let mut own_text: Vec<(String, String)> = vec![];
    for (k, v) in input.get("tokens").entries().into_iter().chain(input.get("localTokens").entries()) {
        if let (J::Str(t), false) = (&v, j.known.contains_key(&k)) {
            own_text.retain(|(x, _)| *x != k);
            own_text.push((k, t.clone()));
        }
    }
    j.own_text = own_text;
    let where_in = |p: &Places, scope: &str, key: &str| p.where_in(scope, key);
    super::own_block::judge_block(&mut j, &input, &[], &[], &where_in, "")?;
    super::own_typography::judge_rest(&mut j, &input)?;
    Ok(j.out)
}

/// Core refuses the input itself, naming the path of what it refuses: its
/// message, at the line that writes that path.
fn core_refusal(j: &mut Judge, input: &J) {
    let core_error = j.loaded.error.clone().unwrap_or_default();
    let path = super::jsr::exec(r#"defineTheme\("[^"]*"\)((?:\.[A-Za-z_$][\w$]*|\[\d+\]|\["[^"]*"\])+) ([^\n]*)"#, "", &core_error);
    let local = super::jsr::exec(r#"defineTheme\("[^"]*"\): local token "([^"]*)" ([^\n]*)"#, "", &core_error);
    let says: Option<(Vec<String>, String)> = if let Some(m) = path {
        let steps = super::jsr::match_all(r#"\.([A-Za-z_$][\w$]*)|\[(\d+)\]|\["([^"]*)"\]"#, "g", m[1].as_deref().unwrap_or("")).into_iter().map(|x| x[1].clone().or(x[2].clone()).or(x[3].clone()).unwrap_or_default()).collect();
        Some((steps, m[2].clone().unwrap_or_default()))
    } else {
        local.map(|m| (vec!["localTokens".to_string(), m[1].clone().unwrap_or_default()], format!("(a local token) {}", m[2].clone().unwrap_or_default())))
    };
    let Some((steps, said)) = says else { return };
    let mut node = input.clone();
    for step in &steps {
        if !node.is_object() || !node.has(step) {
            return;
        }
        node = node.get(step);
    }
    let key = steps.last().cloned().unwrap_or_default();
    let scope = steps[..steps.len() - 1].join(".");
    let at = j.places.where_key(&scope, &key).or_else(|| if scope.is_empty() { None } else { Some(j.places.where_in(&scope, &key)) }).or_else(|| j.places.where_key("", &steps[0])).unwrap_or_default();
    let label = label_of(&steps);
    let said = super::jsr::replace(r"\.+$", "", &said, "");
    j.push(label.clone(), Some(key), String::new(), format!("Core refuses the theme: {label} {said}"), at);
}

/// `coreElementVars(ctx)`: the custom properties Core's stylesheet sets on
/// a component's own element, not on the page root.
pub fn core_element_vars(ctx: &Ctx) -> Vec<String> {
    use crate::css::parser::NodeKind;
    let css = super::compile::parts::core_css(ctx);
    let mut out: Vec<String> = vec![];
    let root = |x: &str| super::jsr::test(r"(?:^|[\s,(>+~]):root\b|(?:^|[\s,(>+~])html\b|^\s*\*\s*$", "", x);
    fn walk(n: &crate::css::parser::Node, f: &mut dyn FnMut(&crate::css::parser::Node)) {
        f(n);
        match &n.kind {
            NodeKind::Rule { block, .. } => walk(block, f),
            NodeKind::Atrule { block: Some(b), .. } => walk(b, f),
            k => {
                if let Some(c) = k.children() {
                    for x in c {
                        walk(x, f);
                    }
                }
            }
        }
    }
    let sheet = crate::css::parser::parse_stylesheet(&css);
    walk(&sheet, &mut |n| {
        let NodeKind::Rule { prelude, block } = &n.kind else { return };
        let selector = crate::css::generate::generate(prelude).unwrap_or_default();
        if !selector.split(',').any(|x| !root(x)) {
            return;
        }
        if let NodeKind::Block(items) = &block.kind {
            for d in items {
                if let NodeKind::Declaration { property, .. } = &d.kind {
                    if property.starts_with("--") && !out.contains(property) {
                        out.push(property.clone());
                    }
                }
            }
        }
    });
    out
}

pub(crate) use Judge as OwnJudge;

/// The entries the judge's places hold (for the typography part).
pub(crate) fn typo_entries(j: &OwnJudge) -> Vec<OwnTokenEntry> {
    j.places.entries.iter().filter(|e| e.kind == "typography").cloned().collect()
}


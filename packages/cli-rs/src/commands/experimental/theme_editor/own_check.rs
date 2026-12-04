//! The checks of a theme's own source before a build (`_settings.mjs`):
//! that it parses (`themeSourceParseError`, `refuseThemeParse`) and that it
//! carries the settings (`themeSourceProblem`, `themeSourceRefusal`): it
//! imports and extends the settings module's own export, names the theme,
//! and keeps every token and part style the settings set.

use super::err::{aerr, R};
use super::names::camel;
use super::settings::theme_files;
use super::tables::P;
use crate::cli::command::Suggestion;
use crate::js::babel_print::ast::{Ast, Id};
use crate::json::Value;
use std::path::Path;

/// `parseModule(code, {sourceType: 'module', plugins: ['typescript']})`.
fn parse(code: &str) -> Option<(Ast, Id)> {
    let p = crate::js::babel_print::convert::parse(code, "x.ts", true, false).ok()?;
    Some((p.ast, p.program))
}

/// `themeSourceParseError(cwd, slug)`.
pub fn theme_source_parse_error(cwd: &Path, slug: &str) -> Option<String> {
    let code = std::fs::read_to_string(theme_files(cwd, slug).ts).ok()?;
    let (message, line, _) = crate::js::syntax::babel_error(&code, true, false)?;
    Some(format!("{slug}.theme.ts does not parse (line {line}): {message}"))
}

/// `refuseThemeParse(cwd, slug)`.
pub fn refuse_theme_parse(cwd: &Path, slug: &str) -> R<()> {
    match theme_source_parse_error(cwd, slug) {
        Some(why) => Err(aerr(
            format!("{why}, so the theme cannot build. It is your own file: fix it, then run the command again. Nothing was changed."),
            vec![Suggestion { name: format!("cat themes/{slug}/{slug}.theme.ts"), reason: Some("see the file".into()) }],
            "ERR_THEME_INVALID",
        )),
        None => Ok(()),
    }
}

/// `themeSourceRefusal(cwd, slug)` as `refuseThemeSource` throws it.
pub fn refuse_theme_source(cwd: &Path, slug: &str) -> R<()> {
    refuse_theme_parse(cwd, slug)?;
    match theme_source_problem(cwd, slug) {
        Some((problem, fix)) => Err(aerr(
            format!("{problem}, so settings cannot take effect. {fix} Nothing was changed."),
            vec![Suggestion { name: format!("{P} show {slug}"), reason: Some("see the theme as it is".into()) }],
            "ERR_THEME_INVALID",
        )),
        None => Ok(()),
    }
}

/// A module's top-level const bindings, by name (`topConsts`).
fn top_consts(a: &Ast, program: Id) -> Vec<(String, Option<Id>)> {
    let mut out: Vec<(String, Option<Id>)> = vec![];
    for node in a.nodes(program, "body") {
        let decl = if a.ty(node) == "ExportNamedDeclaration" { a.get(node, "declaration") } else { Some(node) };
        let Some(decl) = decl.filter(|d| a.ty(*d) == "VariableDeclaration") else { continue };
        for d in a.nodes(decl, "declarations") {
            if let Some(id) = a.get(d, "id").filter(|i| a.ty(*i) == "Identifier") {
                let name = a.str(id, "name").unwrap_or("").to_string();
                out.retain(|(n, _)| *n != name);
                out.push((name, a.get(d, "init")));
            }
        }
    }
    out
}

/// `unwrapConst(ast, node)`.
fn unwrap_const(a: &Ast, program: Id, node: Option<Id>) -> Option<Id> {
    let consts = top_consts(a, program);
    let mut node = node;
    for _ in 0..20 {
        let n = node?;
        if ["TSAsExpression", "TSSatisfiesExpression", "TSNonNullExpression", "TSTypeAssertion", "ParenthesizedExpression"].contains(&a.ty(n)) {
            node = a.get(n, "expression");
        } else if a.ty(n) == "Identifier" {
            match consts.iter().find(|(k, _)| Some(k.as_str()) == a.str(n, "name")).and_then(|(_, v)| *v) {
                Some(v) => node = Some(v),
                None => return Some(n),
            }
        } else {
            return Some(n);
        }
    }
    node
}

/// `plainText(node)`.
fn plain_text(a: &Ast, node: Option<Id>) -> Option<String> {
    let n = node?;
    match a.ty(n) {
        "StringLiteral" => a.str(n, "value").map(String::from),
        "TemplateLiteral" if a.nodes(n, "expressions").is_empty() => Some(a.nodes(n, "quasis").iter().map(|q| a.str(*q, "cooked").unwrap_or("").to_string()).collect()),
        _ => None,
    }
}

fn exported_of(a: &Ast, spec: Id) -> Option<String> {
    let e = a.get(spec, "exported")?;
    a.str(e, "name").or_else(|| a.str(e, "value")).map(String::from)
}

/// `exportedNames(ast)`.
fn exported_names(a: &Ast, program: Id) -> Vec<String> {
    let mut names: Vec<String> = vec![];
    for node in a.nodes(program, "body") {
        if a.ty(node) == "ExportDefaultDeclaration" {
            names.push("default".into());
        }
        if a.ty(node) != "ExportNamedDeclaration" || a.get(node, "source").is_some() {
            continue;
        }
        if let Some(decl) = a.get(node, "declaration").filter(|d| a.ty(*d) == "VariableDeclaration") {
            for d in a.nodes(decl, "declarations") {
                if let Some(id) = a.get(d, "id").filter(|i| a.ty(*i) == "Identifier") {
                    names.push(a.str(id, "name").unwrap_or("").to_string());
                }
            }
        }
        for spec in a.nodes(node, "specifiers") {
            if let Some(n) = exported_of(a, spec) {
                names.push(n);
            }
        }
    }
    names
}

/// `exportedDefinition(ast, exportName)`.
fn exported_definition(a: &Ast, program: Id, export_name: &str) -> Option<Id> {
    let mut value: Option<Id> = None;
    for node in a.nodes(program, "body") {
        if a.ty(node) == "ExportDefaultDeclaration" && export_name == "default" {
            value = a.get(node, "declaration");
        }
        if a.ty(node) != "ExportNamedDeclaration" {
            continue;
        }
        if let Some(decl) = a.get(node, "declaration").filter(|d| a.ty(*d) == "VariableDeclaration") {
            for d in a.nodes(decl, "declarations") {
                if let Some(id) = a.get(d, "id").filter(|i| a.ty(*i) == "Identifier" && a.str(*i, "name") == Some(export_name)) {
                    let _ = id;
                    value = a.get(d, "init");
                }
            }
        }
        for spec in a.nodes(node, "specifiers") {
            if a.get(node, "source").is_none() && exported_of(a, spec).as_deref() == Some(export_name) {
                value = a.get(spec, "local");
            }
        }
    }
    let mut value = unwrap_const(a, program, value);
    if let Some(v) = value.filter(|v| a.ty(*v) == "CallExpression") {
        value = unwrap_const(a, program, a.list(v, "arguments").first().copied().flatten());
    }
    value.filter(|v| a.ty(*v) == "ObjectExpression")
}

/// A field of an export's definition, as written.
fn field(a: &Ast, def: Option<Id>, key: &str) -> Option<Id> {
    let def = def?;
    a.nodes(def, "properties")
        .into_iter()
        .find(|p| {
            a.ty(*p) == "ObjectProperty"
                && a.get(*p, "key").map(|k| a.str(k, "name").or_else(|| a.str(k, "value")) == Some(key)).unwrap_or(false)
        })
        .and_then(|p| a.get(p, "value"))
}

/// `themeSourceProblem(cwd, slug)`: why the theme's source cannot carry its
/// settings, with the step that puts it right.
pub fn theme_source_problem(cwd: &Path, slug: &str) -> Option<(String, String)> {
    let f = theme_files(cwd, slug);
    let code = std::fs::read_to_string(&f.ts).ok()?;
    let (a, program) = parse(&code)?;
    let settings = format!("{}Settings", camel(slug));
    let put_back = format!("Put back the import of {settings} from './{slug}.settings', extends: {settings} and name: '{slug}' in themes/{slug}/{slug}.theme.ts (your own changes stay below them).");
    let from_settings = format!(r"^\./{}\.settings(\.[jt]s)?$", super::jsr::escape(slug));
    let imports_settings = a.nodes(program, "body").into_iter().any(|node| {
        a.ty(node) == "ImportDeclaration" && a.get(node, "source").and_then(|s| a.str(s, "value")).map(|v| super::jsr::test(&from_settings, "", v)).unwrap_or(false)
    });
    let not_imported = (format!("{slug}.theme.ts does not import ./{slug}.settings"), put_back.clone());
    let cwd_s = cwd.to_string_lossy().to_string();
    let cli_root = crate::cli::env::cli_root().to_string_lossy().to_string();
    let settings_file = f.dir.join(format!("{slug}.settings.ts")).to_string_lossy().to_string();
    let specifiers: Vec<String> = ["", ".ts", ".js"].iter().map(|x| format!("./{slug}.settings{x}")).collect();
    let ts_file = f.ts.to_string_lossy().to_string();
    let read = crate::js::live::with_live(|s| -> Result<(Value, String, bool, Value), String> {
        let base = crate::commands::theme_build::build_impl::ExportBase { file: &settings_file, export_name: &settings, specifiers: &specifiers };
        let (theme, export_name, extends_base) = crate::commands::theme_build::build_impl::load_theme_export(s, &cwd_s, &cli_root, &ts_file, Some(&base))?;
        let theme_v = s.to_value(&theme.into()).unwrap_or(Value::Null);
        let settings_theme = match crate::commands::theme_build::build_impl::load_theme_export(s, &cwd_s, &cli_root, &settings_file, None) {
            Ok((t, _, _)) => s.to_value(&t.into()).unwrap_or(Value::Null),
            Err(_) => Value::Null,
        };
        Ok((theme_v, export_name, extends_base.unwrap_or(false), settings_theme))
    });
    let (theme, export_name, extends_base, settings_theme) = match read {
        Ok(r) => r,
        Err(_) => return if imports_settings { None } else { Some(not_imported) },
    };
    let theme_name = theme.get("name").and_then(|n| n.as_str()).map(String::from);
    let names_theme = |def: Option<Id>| plain_text(&a, unwrap_const(&a, program, field(&a, def, "name"))).as_deref() == Some(slug);
    let extends_settings = |def: Option<Id>| field(&a, def, "extends").map(|b| a.ty(b) == "Identifier" && a.str(b, "name") == Some(settings.as_str())).unwrap_or(false);
    let other_export = |test: &dyn Fn(Option<Id>) -> bool| exported_names(&a, program).into_iter().find(|n| *n != export_name && test(exported_definition(&a, program, n)));
    let reads_other = |other: &str, what: &str| {
        (
            format!(
                "a build of {slug}.theme.ts reads its export {export_name} (the theme '{}'), not {other}, {what}",
                theme_name.clone().unwrap_or_else(|| "undefined".into())
            ),
            format!("Make {other} the theme a build reads: export it as the default (export default {other}), or move the other theme to a file of its own."),
        )
    };
    if theme_name.as_deref() != Some(slug) {
        return Some(match other_export(&names_theme) {
            Some(other) => reads_other(&other, &format!("the theme named '{slug}'")),
            None => (format!("{slug}.theme.ts no longer names the theme '{slug}'"), put_back),
        });
    }
    if !extends_base {
        if let Some(other) = other_export(&|d| names_theme(d) && extends_settings(d)) {
            return Some(reads_other(&other, &format!("the theme that extends {settings}")));
        }
        return Some(if imports_settings { (format!("{slug}.theme.ts no longer extends {settings}"), put_back) } else { not_imported });
    }
    fn leaves(v: &Value, at: Vec<String>, out: &mut Vec<Vec<String>>) {
        match v {
            Value::Object(m) if !m.contains_key("__js") => {
                for (k, x) in m {
                    if x.is_null() || super::style_keys::is_undefined(Some(x)) {
                        continue;
                    }
                    let mut p = at.clone();
                    p.push(k.clone());
                    leaves(x, p, out);
                }
            }
            _ => out.push(at),
        }
    }
    let reaches = |root: Option<&Value>, p: &[String]| {
        let mut at = root;
        for k in p {
            match at {
                Some(Value::Object(m)) if !m.contains_key("__js") && m.contains_key(k) => at = m.get(k),
                _ => return false,
            }
        }
        true
    };
    for fld in ["tokens", "components"] {
        let Some(value) = settings_theme.get(fld).filter(|v| super::style_keys::is_block(v)) else { continue };
        let mut all: Vec<Vec<String>> = vec![];
        leaves(value, vec![], &mut all);
        let mut theirs: Vec<String> = vec![];
        for p in &all {
            if let Some(k) = p.first().filter(|k| !k.is_empty()) {
                if !theirs.contains(k) {
                    theirs.push(k.clone());
                }
            }
        }
        let mut lost: Vec<String> = vec![];
        for p in all.iter().filter(|p| !reaches(theme.get(fld), p)) {
            let k = p.first().cloned().unwrap_or_else(|| "undefined".into());
            if !lost.contains(&k) {
                lost.push(k);
            }
        }
        if !lost.is_empty() {
            return Some((
                format!(
                    "{slug}.theme.ts replaces the {fld} of {settings}: {} of the {} {fld} the settings set ({}{}) do not reach the theme it exports",
                    lost.len(),
                    theirs.len(),
                    lost.iter().take(3).cloned().collect::<Vec<_>>().join(", "),
                    if lost.len() > 3 { ", …" } else { "" }
                ),
                format!("Give your own {fld} inside defineTheme({{extends: {settings}, name: '{slug}', {fld}: {{…}}}}) in themes/{slug}/{slug}.theme.ts, where they are added to the settings' {fld}, instead of replacing the {fld} of its result."),
            ));
        }
    }
    None
}

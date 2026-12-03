//! Port of `foundation/discovery/core-prop-types.mjs`: which props Core's own
//! types let a component take, read with the project's TypeScript.

use super::prop_drift::{fl, some, tf};
use super::prop_types::{holders, indexes_for};
use super::Ts;
use crate::discovery::nodepath as np;
use crate::json::{Map, Value};
use boa_engine::{JsString, JsValue};
use indexmap::{IndexMap, IndexSet};
use std::collections::HashSet;

const CORE_PACKAGE: &str = "@astryxdesign/core";

/// `queryText(components, sources)`: the in-memory module that names Core,
/// each component, React's elements and what JSX gives every component.
fn query_text(components: &[String], sources: &IndexMap<String, String>) -> String {
    let mut lines = vec![format!("import type * as CoreModule from '{CORE_PACKAGE}';"), "export type Core = typeof CoreModule;".to_string()];
    for (i, name) in components.iter().enumerate() {
        let from = sources.get(name).map(String::as_str).unwrap_or(CORE_PACKAGE);
        lines.push(format!("import type {{{name} as Component{i}Value}} from '{from}';"));
    }
    lines.extend(
        [
            "import type * as React from 'react';",
            "export type Elements = React.JSX.IntrinsicElements;",
            "export type GlobalElements = JSX.IntrinsicElements;",
            "export type Everywhere = React.JSX.IntrinsicAttributes & React.JSX.IntrinsicClassAttributes<unknown>;",
            "export type GlobalEverywhere = JSX.IntrinsicAttributes & JSX.IntrinsicClassAttributes<unknown>;",
        ]
        .map(String::from),
    );
    for i in 0..components.len() {
        lines.push(format!("export type Component{i} = typeof Component{i}Value;"));
        lines.push(format!("export type Props{i} = React.ComponentProps<typeof Component{i}Value>;"));
    }
    lines.push(String::new());
    lines.join("\n")
}

fn unreadable(t: &mut Ts, ty: &JsValue) -> bool {
    fl(t, ty, "flags") & tf(t, "Any") != 0
}

/// `readConfig(ts, configFile)`: the config as TypeScript's own reader gives
/// it to a program, `(options, fileNames)`.
fn read_config(t: &mut Ts, config_file: Option<&str>) -> Option<(JsValue, Vec<String>)> {
    let config_file = config_file?;
    let ts: JsValue = t.ts.clone().into();
    let sys = t.get(&ts, "sys");
    let quiet = t.func((), |_, _, _, _| Ok(JsValue::undefined()));
    let quiet_part = t.obj(vec![("onUnRecoverableConfigFileDiagnostic", quiet)]);
    let host = t.assign(vec![sys, quiet_part]);
    let file = t.str(config_file);
    let empty = t.obj(vec![]);
    let parsed = t.call(&ts, "getParsedCommandLineOfConfigFile", &[file, empty, host]).ok()?;
    if !t.truthy(&parsed) {
        return None;
    }
    let options = t.get(&parsed, "options");
    let names = t.get(&parsed, "fileNames");
    let names: Vec<String> = t.items(&names).iter().map(|n| n.as_string().map(|s| s.to_std_string_lossy()).unwrap_or_default()).collect();
    Some((options, names))
}

/// `isGeneric(ts, checker, type)`.
fn is_generic(t: &mut Ts, checker: &JsValue, ty: &JsValue) -> bool {
    for kind in ["Call", "Construct"] {
        let k = t.enum_value("SignatureKind", kind);
        let k = t.num(k);
        let signatures = t.m(checker, "getSignaturesOfType", &[ty.clone(), k]);
        for signature in t.items(&signatures) {
            let params = t.get(&signature, "typeParameters");
            let len = t.get(&params, "length");
            if t.n(&len) > 0.0 {
                return true;
            }
        }
    }
    false
}

/// `propsTypeTakes(ts, checker, type, name)`.
fn props_type_takes(t: &mut Ts, checker: &JsValue, ty: &JsValue, name: &str) -> bool {
    let members = holders(t, checker, ty, 0);
    for member in &members {
        let n = t.str(name);
        let found = t.m(checker, "getPropertyOfType", &[member.clone(), n]);
        if !found.is_undefined() {
            return true;
        }
    }
    !indexes_for(t, checker, &members, name).is_empty()
}

/// What `readCorePropTypes` gives.
pub struct CorePropTypes {
    pub takes: IndexMap<String, IndexMap<String, bool>>,
    pub attributes: HashSet<String>,
    pub unread: Option<String>,
    pub unread_fix: Option<String>,
}

pub struct Input<'a> {
    pub project_dir: &'a str,
    pub config_dir: &'a str,
    pub options: &'a Map<String, Value>,
    pub augmentations: &'a [String],
    pub props: &'a IndexMap<String, IndexSet<String>>,
    pub sources: &'a IndexMap<String, String>,
    pub config_file: Option<&'a str>,
}

/// The strings of a config list, as JS values; `undefined` when it is not a list.
fn strings(t: &mut Ts, list: Option<&Value>) -> JsValue {
    match list {
        Some(Value::Array(items)) => {
            let items: Vec<JsValue> = items.iter().filter_map(|v| v.as_str()).map(|s| t.str(s)).collect();
            t.arr(items)
        }
        _ => JsValue::undefined(),
    }
}

/// `readCorePropTypes(input)`.
pub fn read_core_prop_types(t: &mut Ts, input: &Input) -> CorePropTypes {
    let components: Vec<String> = input.props.keys().cloned().collect();
    let file = np::join2(input.project_dir, "__astryx_core_props__.ts");
    let text = query_text(&components, input.sources);
    let config = read_config(t, input.config_file);
    let module_esnext = t.enum_value("ModuleKind", "ESNext");
    let bundler = t.enum_value("ModuleResolutionKind", "Bundler");
    let options = match &config {
        Some((from_config, _)) => {
            let module = t.get(from_config, "module");
            let resolution = t.get(from_config, "moduleResolution");
            let mut parts = vec![from_config.clone(), t.obj(vec![("noEmit", JsValue::from(true)), ("skipLibCheck", JsValue::from(true))])];
            if (module.is_undefined() || module.is_null()) && (resolution.is_undefined() || resolution.is_null()) {
                parts.push(t.obj(vec![("module", JsValue::from(module_esnext)), ("moduleResolution", JsValue::from(bundler))]));
            }
            t.assign(parts)
        }
        None => {
            let es2022 = t.enum_value("ScriptTarget", "ES2022");
            let types = strings(t, input.options.get("types"));
            let type_roots = strings(t, input.options.get("typeRoots"));
            t.obj(vec![
                ("strict", JsValue::from(true)),
                ("noEmit", JsValue::from(true)),
                ("skipLibCheck", JsValue::from(true)),
                ("module", JsValue::from(module_esnext)),
                ("moduleResolution", JsValue::from(bundler)),
                ("target", JsValue::from(es2022)),
                ("types", types),
                ("typeRoots", type_roots),
            ])
        }
    };
    let host = t.f("createCompilerHost", &[options.clone(), JsValue::from(true)]);
    let file_js = t.str(&file);
    let text_js = t.str(&text);
    let ts: JsValue = t.ts.clone().into();
    // The default type roots are the `node_modules/@types` folders above the
    // config, as TypeScript finds them for the project.
    let config_dir = t.str(input.config_dir);
    let current = t.func(config_dir, |_, _, dir, _| Ok(dir.clone()));
    t.set(&host, "getCurrentDirectory", current);
    let orig_get = t.get(&host, "getSourceFile");
    let get = t.func((file_js.clone(), text_js.clone(), orig_get, host.clone(), ts.clone()), |_, args, (file, text, orig, host, ts), ctx| {
        let name = args.first().cloned().unwrap_or_default().to_string(ctx)?.to_std_string_lossy();
        if np::resolve1(&name) == file.to_string(ctx)?.to_std_string_lossy() {
            let language = args.get(1).cloned().unwrap_or_default();
            let create = ts.as_object().unwrap().get(JsString::from("createSourceFile"), ctx)?;
            return create.as_object().unwrap().call(ts, &[file.clone(), text.clone(), language, JsValue::from(true)], ctx);
        }
        orig.as_object().unwrap().call(host, args, ctx)
    });
    t.set(&host, "getSourceFile", get);
    let orig_exists = t.get(&host, "fileExists");
    let exists = t.func((file_js.clone(), orig_exists, host.clone()), |_, args, (file, orig, host), ctx| {
        let name = args.first().cloned().unwrap_or_default().to_string(ctx)?.to_std_string_lossy();
        if np::resolve1(&name) == file.to_string(ctx)?.to_std_string_lossy() {
            return Ok(JsValue::from(true));
        }
        orig.as_object().unwrap().call(host, args, ctx)
    });
    t.set(&host, "fileExists", exists);
    let orig_read = t.get(&host, "readFile");
    let read = t.func((file_js.clone(), text_js, orig_read, host.clone()), |_, args, (file, text, orig, host), ctx| {
        let name = args.first().cloned().unwrap_or_default().to_string(ctx)?.to_std_string_lossy();
        if np::resolve1(&name) == file.to_string(ctx)?.to_std_string_lossy() {
            return Ok(text.clone());
        }
        orig.as_object().unwrap().call(host, args, ctx)
    });
    t.set(&host, "readFile", read);

    let mut roots: IndexSet<String> = IndexSet::new();
    roots.insert(file.clone());
    roots.extend(input.augmentations.iter().cloned());
    if let Some((_, names)) = &config {
        roots.extend(names.iter().cloned());
    }
    let roots: Vec<JsValue> = roots.iter().map(|r| t.str(r)).collect();
    let root_names = t.arr(roots);
    let args = t.obj(vec![("rootNames", root_names), ("options", options), ("host", host)]);
    let program = t.f("createProgram", &[args]);
    let checker = t.m(&program, "getTypeChecker", &[]);
    let mut aliases: IndexMap<String, JsValue> = IndexMap::new();
    let source = t.m(&program, "getSourceFile", &[file_js]);
    let statements = t.get(&source, "statements");
    for statement in t.items(&statements) {
        if t.is("isTypeAliasDeclaration", &statement) {
            let name = t.get(&statement, "name");
            let text = t.get(&name, "text");
            let text = t.s(&text);
            let ty = t.m(&checker, "getTypeAtLocation", &[name]);
            aliases.insert(text, ty);
        }
    }
    let readable = |t: &mut Ts, names: [&str; 2]| -> Option<JsValue> {
        names.iter().filter_map(|n| aliases.get(*n).cloned()).find(|ty| some(ty) && !unreadable(t, ty))
    };
    let takes = IndexMap::new();
    // Named members only: an element the project declares with `any` props,
    // or a catch-all index entry, names no attribute and must not hide the rest.
    let mut attributes: HashSet<String> = HashSet::new();
    if let Some(elements) = readable(t, ["Elements", "GlobalElements"]) {
        let props = t.m(&checker, "getPropertiesOfType", &[elements]);
        for element in t.items(&props) {
            let ty = t.m(&checker, "getTypeOfSymbolAtLocation", &[element, source.clone()]);
            if unreadable(t, &ty) {
                continue;
            }
            let inner = t.m(&checker, "getPropertiesOfType", &[ty]);
            for attribute in t.items(&inner) {
                let n = t.m(&attribute, "getName", &[]);
                attributes.insert(t.s(&n));
            }
        }
    }
    let everywhere = readable(t, ["Everywhere", "GlobalEverywhere"]);
    if let Some(everywhere) = &everywhere {
        let props = t.m(&checker, "getPropertiesOfType", &[everywhere.clone()]);
        for each in t.items(&props) {
            let n = t.m(&each, "getName", &[]);
            attributes.insert(t.s(&n));
        }
    }
    // A string index on what JSX gives every component takes every name.
    let takes_every_name = match &everywhere {
        Some(everywhere) => {
            let kind = t.enum_value("IndexKind", "String");
            let kind = t.num(kind);
            let info = t.m(&checker, "getIndexInfoOfType", &[everywhere.clone(), kind]);
            some(&info)
        }
        None => false,
    };
    if attributes.is_empty() {
        return CorePropTypes {
            takes,
            attributes,
            unread: Some("TypeScript could not read React's types from this project".into()),
            unread_fix: Some("Install React's types (`npm install -D @types/react`).".into()),
        };
    }
    // Core's types are unread only when its main module does not load; a
    // component whose own type TypeScript cannot read is not judged.
    let core_unread = match aliases.get("Core").cloned() {
        Some(core) => !some(&core) || unreadable(t, &core),
        None => true,
    };
    if core_unread {
        return CorePropTypes { takes, attributes, unread: Some(format!("TypeScript could not read {CORE_PACKAGE}'s types from this project")), unread_fix: None };
    }
    let mut takes = takes;
    for (i, name) in components.iter().enumerate() {
        let (Some(own), Some(props_type)) = (aliases.get(&format!("Component{i}")).cloned(), aliases.get(&format!("Props{i}")).cloned()) else { continue };
        if !some(&own) || !some(&props_type) || unreadable(t, &own) || unreadable(t, &props_type) {
            continue;
        }
        if is_generic(t, &checker, &own) {
            continue;
        }
        let mut verdicts = IndexMap::new();
        for prop in input.props.get(name).into_iter().flatten() {
            let takes_it = takes_every_name || props_type_takes(t, &checker, &props_type, prop);
            verdicts.insert(prop.clone(), takes_it);
        }
        takes.insert(name.clone(), verdicts);
    }
    CorePropTypes { takes, attributes, unread: None, unread_fix: None }
}

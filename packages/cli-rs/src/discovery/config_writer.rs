//! Port of `foundation/config/config-writer.mjs`: `setConfigString`, which
//! sets one string key (a dotted path into nested objects) in the project's
//! `astryx.config.*` with recast's output, through the integration
//! manifest writer's recast reproduction.

use super::nodepath as np;
use crate::commands::integration::manifest_writer::{self as mw, NewNode, Target, ValInfo};

/// What `setConfigString` did.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigWrite {
    pub file: String,
    pub created: bool,
    pub previous: Option<String>,
    pub changed: bool,
}

/// An error with its JS `code` (`ERR_CODEMOD_PROTECTED` for a protected file).
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigWriteError {
    pub message: String,
    pub code: Option<String>,
}

fn plain(message: String) -> ConfigWriteError {
    ConfigWriteError { message, code: None }
}

fn assert_writable(project_dir: &str, file: &str) -> Result<(), ConfigWriteError> {
    let resolver = super::file_protection::FileProtectionResolver::new(project_dir, &[]).map_err(|e| plain(e.message.clone()))?;
    let protections = resolver.classify(file).map_err(|e| plain(e.message.clone()))?;
    if protections.is_empty() {
        return Ok(());
    }
    let declarations = protections.iter().map(|p| p.declaration.clone()).collect::<Vec<_>>().join("; ");
    Err(ConfigWriteError {
        message: format!("Could not update {}: it is protected by {declarations}. Set the value at its source yourself.", np::basename(file)),
        code: Some("ERR_CODEMOD_PROTECTED".into()),
    })
}

fn write_atomically(file: &str, text: &str) -> Result<(), ConfigWriteError> {
    let tmp = np::join2(&np::dirname(file), &format!(".{}.tmp-{}", np::basename(file), std::process::id()));
    if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, file)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(plain(e.to_string()));
    }
    Ok(())
}

/// The span of the value of the object property that starts at `start`.
fn property_value_span(source: &str, start: u32) -> Option<(u32, u32)> {
    use oxc::allocator::Allocator;
    use oxc::ast::ast::ObjectProperty;
    use oxc::ast_visit::{walk, Visit};
    use oxc::parser::{ParseOptions, Parser};
    use oxc::span::{GetSpan, SourceType};
    struct V {
        start: u32,
        found: Option<(u32, u32)>,
    }
    impl<'a> Visit<'a> for V {
        fn visit_object_property(&mut self, p: &ObjectProperty<'a>) {
            if p.span.start == self.start && self.found.is_none() {
                let s = p.value.span();
                self.found = Some((s.start, s.end));
            }
            walk::walk_object_property(self, p);
        }
    }
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, source, SourceType::tsx()).with_options(ParseOptions { preserve_parens: false, ..ParseOptions::default() }).parse();
    let mut v = V { start, found: None };
    v.visit_program(&ret.program);
    v.found
}

/// `setConfigString(projectDir, key, value)`.
pub fn set_config_string(project_dir: &str, key: &str, value: &str) -> Result<ConfigWrite, ConfigWriteError> {
    let keys: Vec<&str> = key.split('.').collect();
    let leaf = *keys.last().unwrap();
    let existing = super::project::CONFIG_BASENAMES.iter().map(|n| np::join2(project_dir, n)).find(|f| np::exists(f));
    let Some(existing) = existing else {
        let file = np::join2(project_dir, "astryx.config.mjs");
        assert_writable(project_dir, &file)?;
        let quoted = format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"));
        let parents = &keys[..keys.len() - 1];
        let open: String = parents.iter().enumerate().map(|(d, k)| format!("{}{k}: {{\n", "  ".repeat(d + 1))).collect();
        let close: String = (0..parents.len()).rev().map(|d| format!("{}}},\n", "  ".repeat(d + 1))).collect();
        write_atomically(&file, &format!("export default {{\n{open}{}{leaf}: {quoted},\n{close}}};\n", "  ".repeat(keys.len())))?;
        return Ok(ConfigWrite { file, created: true, previous: None, changed: true });
    };
    assert_writable(project_dir, &existing)?;
    let base = np::basename(&existing);
    let source = np::read_text(&existing).ok_or_else(|| plain(format!("ENOENT: no such file or directory, open '{existing}'")))?;
    let refuse = || plain(format!("Could not update {base} safely: its default export is not a static object literal. Set \"{key}: '{value}'\" in it yourself."));
    let an = mw::analyze(&source).map_err(|e| plain(e))?;
    let Some(root) = an.root.clone() else { return Err(refuse()) };
    let no_spread = |o: &mw::ObjInfo, where_: &str| -> Result<(), ConfigWriteError> {
        if o.props.iter().any(|p| p.spread) {
            return Err(plain(format!(
                "Could not update {base} safely: {where_} spreads another object (`...`), whose keys a written \"{key}\" could replace. Set \"{key}: '{value}'\" in it yourself."
            )));
        }
        Ok(())
    };
    no_spread(&root, "its default export")?;
    let mut object = root;
    for (i, each) in keys[..keys.len() - 1].iter().enumerate() {
        let holder = object.props.iter().find(|p| p.named(each)).cloned();
        match holder {
            None => {
                // Every key from here on opens a new object holding the next.
                let mut node = NewNode::Str(value.to_string());
                let mut name = leaf.to_string();
                for k in keys[i + 1..keys.len() - 1].iter().rev() {
                    node = NewNode::Object(vec![(name, node)]);
                    name = k.to_string();
                }
                let next = mw::append_member(&an, Target::Object(&object), NewNode::Object(vec![(each.to_string(), NewNode::Object(vec![(name, node)]))]));
                write_atomically(&existing, &next)?;
                return Ok(ConfigWrite { file: existing, created: false, previous: None, changed: true });
            }
            Some(h) => match h.value.as_deref() {
                Some(ValInfo::Object(o)) => {
                    no_spread(o, &format!("its \"{each}\" object"))?;
                    object = o.clone();
                }
                _ => return Err(refuse()),
            },
        }
    }
    let property = object.props.iter().find(|p| p.named(leaf)).cloned();
    let Some(property) = property else {
        let next = mw::append_member(&an, Target::Object(&object), NewNode::Object(vec![(leaf.to_string(), NewNode::Str(value.to_string()))]));
        write_atomically(&existing, &next)?;
        return Ok(ConfigWrite { file: existing, created: false, previous: None, changed: true });
    };
    let previous = property.string_value.clone();
    if previous.as_deref() == Some(value) {
        return Ok(ConfigWrite { file: existing, created: false, previous, changed: false });
    }
    let (vs, ve) = property_value_span(&source, property.start).ok_or_else(refuse)?;
    let mut next = format!("{}{}{}", &source[..vs as usize], mw::single_quote(value), &source[ve as usize..]);
    if source.ends_with('\n') && !next.ends_with('\n') {
        next.push('\n');
    }
    write_atomically(&existing, &next)?;
    Ok(ConfigWrite { file: existing, created: false, previous, changed: true })
}

/// `quote(text)`.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// `written(value)`: a string, or a list of strings, as the config shows it.
fn written(value: &crate::json::Value) -> String {
    match value {
        crate::json::Value::Array(a) => format!("[{}]", a.iter().map(|v| quote(v.as_str().unwrap_or(""))).collect::<Vec<_>>().join(", ")),
        v => quote(v.as_str().unwrap_or("")),
    }
}

/// `byHand(fields)`.
fn by_hand(fields: &[(String, Option<crate::json::Value>)]) -> String {
    let edits = fields
        .iter()
        .map(|(k, v)| match v {
            None => format!("remove \"{k}\""),
            Some(v) => format!("set \"{k}: {}\"", written(v)),
        })
        .collect::<Vec<_>>()
        .join(" and ");
    let mut c = edits.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => edits,
    }
}

fn node_of(value: &crate::json::Value) -> NewNode {
    match value {
        crate::json::Value::Array(a) => NewNode::Array(a.iter().map(|v| NewNode::Str(v.as_str().unwrap_or("").to_string())).collect()),
        v => NewNode::Str(v.as_str().unwrap_or("").to_string()),
    }
}

/// `newConfigText(fields)`.
fn new_config_text(fields: &[(String, crate::json::Value)]) -> String {
    enum Tree {
        Leaf(crate::json::Value),
        Node(Vec<(String, Tree)>),
    }
    let mut tree: Vec<(String, Tree)> = Vec::new();
    for (key, value) in fields {
        let keys: Vec<&str> = key.split('.').collect();
        let mut node = &mut tree;
        for each in &keys[..keys.len() - 1] {
            let at = node.iter().position(|(k, t)| k == each && matches!(t, Tree::Node(_)));
            let at = match at {
                Some(i) => i,
                None => {
                    node.retain(|(k, _)| k != each);
                    node.push((each.to_string(), Tree::Node(vec![])));
                    node.len() - 1
                }
            };
            node = match &mut node[at].1 {
                Tree::Node(n) => n,
                Tree::Leaf(_) => unreachable!(),
            };
        }
        let leaf = keys[keys.len() - 1].to_string();
        match node.iter().position(|(k, _)| *k == leaf) {
            Some(i) => node[i].1 = Tree::Leaf(value.clone()),
            None => node.push((leaf, Tree::Leaf(value.clone()))),
        }
    }
    fn render(node: &[(String, Tree)], depth: usize) -> String {
        node.iter()
            .map(|(name, t)| match t {
                Tree::Node(n) => format!("{}{name}: {{\n{}{}}},\n", "  ".repeat(depth), render(n, depth + 1), "  ".repeat(depth)),
                Tree::Leaf(v) => format!("{}{name}: {},\n", "  ".repeat(depth), written(v)),
            })
            .collect()
    }
    format!("export default {{\n{}}};\n", render(&tree, 1))
}

/// What `setConfigValues` did: the file, whether it was created, each
/// field's value before, and whether anything changed.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigValuesWrite {
    pub file: String,
    pub created: bool,
    pub previous: Vec<Option<crate::json::Value>>,
    pub changed: bool,
}

/// `literalValue(node)` from what the analysis keeps: a string, or a list
/// of strings.
fn literal_value(p: &mw::PropInfo) -> Option<crate::json::Value> {
    if let Some(s) = &p.string_value {
        return Some(crate::json::Value::String(s.clone()));
    }
    match p.value.as_deref() {
        Some(ValInfo::Array(a)) if a.strings.iter().all(|s| s.is_some()) => {
            Some(crate::json::Value::Array(a.strings.iter().map(|s| crate::json::Value::String(s.clone().unwrap())).collect()))
        }
        _ => None,
    }
}

/// `setConfigValues(projectDir, fields, {check})`: each value a string, a
/// list of strings, or None to remove the field; every field is written or
/// none is.
pub fn set_config_values(project_dir: &str, fields: &[(String, Option<crate::json::Value>)], check: bool) -> Result<ConfigValuesWrite, ConfigWriteError> {
    let existing = super::project::CONFIG_BASENAMES.iter().map(|n| np::join2(project_dir, n)).find(|f| np::exists(f));
    let set: Vec<(String, crate::json::Value)> = fields.iter().filter_map(|(k, v)| v.clone().map(|v| (k.clone(), v))).collect();
    let Some(existing) = existing else {
        let file = np::join2(project_dir, "astryx.config.mjs");
        let previous = fields.iter().map(|_| None).collect();
        if set.is_empty() {
            return Ok(ConfigValuesWrite { file, created: false, previous, changed: false });
        }
        assert_writable(project_dir, &file)?;
        if !check {
            write_atomically(&file, &new_config_text(&set))?;
        }
        return Ok(ConfigValuesWrite { file, created: true, previous, changed: true });
    };
    assert_writable(project_dir, &existing)?;
    let base = np::basename(&existing);
    let original = np::read_text(&existing).ok_or_else(|| plain(format!("ENOENT: no such file or directory, open '{existing}'")))?;
    let refuse = || plain(format!("Could not update {base} safely: its default export is not a static object literal. {} in it yourself.", by_hand(fields)));
    let names = fields.iter().map(|(k, _)| format!("\"{k}\"")).collect::<Vec<_>>().join(" or ");
    let no_spread = |o: &mw::ObjInfo, where_: &str| -> Result<(), ConfigWriteError> {
        if o.props.iter().any(|p| p.spread) {
            return Err(plain(format!(
                "Could not update {base} safely: {where_} spreads another object (`...`), whose keys a written {names} could replace. {} in it yourself.",
                by_hand(fields)
            )));
        }
        Ok(())
    };
    let mut source = original.clone();
    let mut previous = Vec::new();
    let mut changed = false;
    for (key, value) in fields {
        let an = mw::analyze(&source).map_err(plain)?;
        let Some(root) = an.root.clone() else { return Err(refuse()) };
        let keys: Vec<&str> = key.split('.').collect();
        let leaf = *keys.last().unwrap();
        no_spread(&root, "its default export")?;
        let mut object = root;
        // Each opened object with the index of the property that holds the next.
        let mut opened: Vec<(mw::ObjInfo, usize)> = Vec::new();
        let mut appended = false;
        for (i, each) in keys[..keys.len() - 1].iter().enumerate() {
            match object.props.iter().position(|p| p.named(each)) {
                None => {
                    let Some(value) = value else { break };
                    let mut node = node_of(value);
                    let mut name = leaf.to_string();
                    for k in keys[i + 1..keys.len() - 1].iter().rev() {
                        node = NewNode::Object(vec![(name, node)]);
                        name = k.to_string();
                    }
                    source = mw::append_member(&an, Target::Object(&object), NewNode::Object(vec![(each.to_string(), NewNode::Object(vec![(name, node)]))]));
                    appended = true;
                    break;
                }
                Some(at) => match object.props[at].value.as_deref() {
                    Some(ValInfo::Object(o)) => {
                        no_spread(o, &format!("its \"{each}\" object"))?;
                        opened.push((object.clone(), at));
                        object = o.clone();
                    }
                    _ => return Err(refuse()),
                },
            }
        }
        if appended {
            previous.push(None);
            changed = true;
            continue;
        }
        if opened.len() < keys.len() - 1 {
            // A removal whose path is not there.
            previous.push(None);
            continue;
        }
        let at = object.props.iter().position(|p| p.named(leaf));
        let before = at.and_then(|i| literal_value(&object.props[i]));
        previous.push(before.clone());
        match (value, at) {
            (None, None) => {}
            (None, Some(i)) => {
                // The outermost object the removal empties loses the holder.
                let mut target = (object.clone(), i);
                for (parent, holder) in opened.iter().rev() {
                    if target.0.props.len() > 1 {
                        break;
                    }
                    target = (parent.clone(), *holder);
                }
                source = mw::remove_member(&an, &target.0, target.1);
                changed = true;
            }
            (Some(v), Some(i)) => {
                if before.as_ref() == Some(v) {
                    continue;
                }
                let prop = &object.props[i];
                let (vs, ve) = property_value_span(&source, prop.start).ok_or_else(refuse)?;
                source = format!("{}{}{}", &source[..vs as usize], mw::print_value(&source, &node_of(v)), &source[ve as usize..]);
                changed = true;
            }
            (Some(v), None) => {
                source = mw::append_member(&an, Target::Object(&object), NewNode::Object(vec![(leaf.to_string(), node_of(v))]));
                changed = true;
            }
        }
    }
    if !changed {
        return Ok(ConfigValuesWrite { file: existing, created: false, previous, changed: false });
    }
    if original.ends_with('\n') && !source.ends_with('\n') {
        source.push('\n');
    }
    if !check {
        write_atomically(&existing, &source)?;
    }
    Ok(ConfigValuesWrite { file: existing, created: false, previous, changed: true })
}

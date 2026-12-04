//! Where a problem a theme's values have is written: `placed`,
//! `extendedThemeSources` and `nullLine` (api/theme/build/build.mjs).

use super::nodepath;

/// One theme file a source extends, as `extendedThemeSources` finds it.
pub struct BaseSource {
    pub file: String,
    pub source: String,
    /// The export of that module the theme is built from (the name it is
    /// imported by).
    pub export_name: String,
}

/// `extendedThemeSources(filePath, source)`: the files of the themes this
/// source extends, nearest first, by the relative import that names the
/// `extends` value, up to four hops.
pub fn extended_theme_sources(file_path: &str, source: &str) -> Vec<BaseSource> {
    use oxc::ast::ast::*;
    use oxc_ast_visit::{walk, Visit};
    let mut chain = Vec::new();
    let mut file = file_path.to_string();
    let mut text = source.to_string();
    for _ in 0..4 {
        let lower = file.to_ascii_lowercase();
        let st = if lower.ends_with(".ts") || lower.ends_with(".mts") || lower.ends_with(".cts") {
            oxc::span::SourceType::ts()
        } else {
            oxc::span::SourceType::tsx()
        };
        let alloc = oxc::allocator::Allocator::default();
        let ret = oxc::parser::Parser::new(&alloc, &text, st.with_module(true)).parse();
        if !ret.diagnostics.is_empty() {
            return chain;
        }
        struct Find(Option<String>);
        impl<'a> Visit<'a> for Find {
            fn visit_object_property(&mut self, p: &ObjectProperty<'a>) {
                if self.0.is_some() {
                    return;
                }
                let key = match &p.key {
                    PropertyKey::StaticIdentifier(id) => Some(id.name.to_string()),
                    PropertyKey::StringLiteral(s) => Some(s.value.display().to_string()),
                    _ => None,
                };
                if !p.computed && key.as_deref() == Some("extends") {
                    if let Expression::Identifier(id) = &p.value {
                        self.0 = Some(id.name.to_string());
                        return;
                    }
                }
                walk::walk_object_property(self, p);
            }
        }
        let mut f = Find(None);
        f.visit_program(&ret.program);
        let Some(base) = f.0 else { return chain };
        let mut found: Option<(String, String)> = None;
        for stmt in &ret.program.body {
            let Statement::ImportDeclaration(d) = stmt else { continue };
            let spec = d.source.value.display().to_string();
            if !spec.starts_with('.') {
                continue;
            }
            let named = d.specifiers.as_ref().and_then(|ss| {
                ss.iter().find_map(|s| match s {
                    ImportDeclarationSpecifier::ImportSpecifier(x) if x.local.name == base.as_str() => Some(x.imported.name().to_string()),
                    ImportDeclarationSpecifier::ImportDefaultSpecifier(x) if x.local.name == base.as_str() => Some("default".to_string()),
                    ImportDeclarationSpecifier::ImportNamespaceSpecifier(x) if x.local.name == base.as_str() => Some("default".to_string()),
                    _ => None,
                })
            });
            if let Some(export_name) = named {
                found = Some((spec, export_name));
                break;
            }
        }
        let Some((spec, export_name)) = found else { return chain };
        let Some(next) = super::icon_imports::resolve_module(&spec, &file) else { return chain };
        let Ok(next_text) = std::fs::read_to_string(&next) else { return chain };
        file = next;
        text = next_text;
        chain.push(BaseSource { file: file.clone(), source: text.clone(), export_name });
    }
    chain
}

/// A problem placed at the line that writes it.
pub struct Placed {
    pub path: Vec<String>,
    pub why: String,
    pub line: Option<usize>,
    pub inherited: bool,
    pub elsewhere: bool,
    pub from: Option<(String, usize)>,
}

/// `placed(items)` for one item: its line in the source, else the base
/// file and line that write it; `same_in_parent` says the theme it extends
/// holds this very value. None for an inherited value a family member
/// leaves to that theme's own member.
pub fn place(
    path: Vec<String>,
    why: String,
    source: &str,
    file_path: &str,
    bases: &[BaseSource],
    cwd: &str,
    same_in_parent: bool,
    family_member: bool,
) -> Option<Placed> {
    let line = super::keypath::key_path_line(source, &path, file_path);
    let mut from = None;
    if line.is_none() {
        for b in bases {
            if let Some(at) = super::keypath::key_path_line(&b.source, &path, &b.file) {
                let r = nodepath::relative(cwd, cwd, &b.file);
                from = Some((if r.is_empty() { b.file.clone() } else { r }, at));
                break;
            }
        }
    }
    let inherited = line.is_none() && (from.is_some() || same_in_parent);
    if inherited && family_member {
        return None;
    }
    Some(Placed { path, why, elsewhere: line.is_none(), line, inherited, from })
}

/// `nullLine(n)`: the path, where it is written, and why.
pub fn null_line(p: &Placed, has_parent: bool) -> String {
    let at = if let Some(l) = p.line {
        format!(" (line {l})")
    } else if let Some((f, l)) = &p.from {
        format!(" (in {f}, line {l}, the theme it extends)")
    } else if p.inherited {
        " (from the theme it extends)".to_string()
    } else if p.elsewhere {
        format!(
            " (not written in this file as it is: computed in it, or from {}a module it imports)",
            if has_parent { "" } else { "the theme it extends or " }
        )
    } else {
        String::new()
    };
    format!("{}{at}: {}", p.path.join("."), p.why)
}

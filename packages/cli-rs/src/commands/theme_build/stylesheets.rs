//! The stylesheets a theme source imports: `carriedStylesheets` and
//! `refuseMissingStylesheets` (api/theme/build/build.mjs), with the import
//! scan they read (foundation/render/embedded-imports.mjs `moduleImports`).

use super::build_impl::{err, ApiError};
use super::nodepath;
use crate::cli::command::Suggestion;
use crate::js::bundler_files::is_stylesheet;
use std::path::Path;

/// `moduleImports(source, file)`: each string specifier the module imports,
/// re-exports, imports dynamically or requires, with whether it brings in
/// types only. None when the module does not parse.
pub fn module_imports(source: &str, file: &str) -> Option<Vec<(String, bool)>> {
    use oxc::ast::ast::*;
    use oxc_ast_visit::{walk, Visit};
    let lower = file.to_ascii_lowercase();
    let st = if lower.ends_with(".ts") || lower.ends_with(".mts") || lower.ends_with(".cts") {
        oxc::span::SourceType::ts()
    } else if lower.ends_with(".tsx") {
        oxc::span::SourceType::tsx()
    } else {
        oxc::span::SourceType::jsx()
    };
    let alloc = oxc::allocator::Allocator::default();
    let ret = oxc::parser::Parser::new(&alloc, source, st.with_module(true)).parse();
    #[derive(Default)]
    struct V(Vec<(String, bool)>);
    fn written(e: &Expression) -> Option<String> {
        match e {
            Expression::StringLiteral(s) => Some(s.value.display().to_string()),
            Expression::TemplateLiteral(t) if t.expressions.is_empty() => t.quasis.first().and_then(|q| q.value.cooked.as_ref()).map(|c| c.display().to_string()),
            _ => None,
        }
    }
    impl<'a> Visit<'a> for V {
        fn visit_import_declaration(&mut self, it: &ImportDeclaration<'a>) {
            let specifiers = it.specifiers.as_ref().map(|s| s.len()).unwrap_or(0);
            let all_types = specifiers > 0
                && it.specifiers.as_ref().unwrap().iter().all(|s| matches!(s, ImportDeclarationSpecifier::ImportSpecifier(x) if x.import_kind.is_type()));
            self.0.push((it.source.value.display().to_string(), it.import_kind.is_type() || all_types));
            walk::walk_import_declaration(self, it);
        }
        fn visit_export_from_declaration(&mut self, it: &ExportFromDeclaration<'a>) {
            let all_types = !it.specifiers.is_empty() && it.specifiers.iter().all(|s| s.export_kind.is_type());
            self.0.push((it.source.value.display().to_string(), it.export_kind.is_type() || all_types));
            walk::walk_export_from_declaration(self, it);
        }
        fn visit_export_all_declaration(&mut self, it: &ExportAllDeclaration<'a>) {
            self.0.push((it.source.value.display().to_string(), it.export_kind.is_type()));
            walk::walk_export_all_declaration(self, it);
        }
        fn visit_import_expression(&mut self, it: &ImportExpression<'a>) {
            if let Some(s) = written(&it.source) {
                self.0.push((s, false));
            }
            walk::walk_import_expression(self, it);
        }
        fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
            if matches!(&it.callee, Expression::Identifier(id) if id.name == "require") {
                if let Some(s) = it.arguments.first().and_then(|a| a.as_expression()).and_then(written) {
                    self.0.push((s, false));
                }
            }
            walk::walk_call_expression(self, it);
        }
    }
    let mut v = V::default();
    v.visit_program(&ret.program);
    Some(v.0)
}

fn real(file: &str) -> String {
    std::fs::canonicalize(file).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| nodepath::resolve(file, &[]))
}

/// The import with its query (`?inline`) left out.
fn bare(specifier: &str) -> &str {
    match (specifier.rfind('?'), specifier.rfind('/')) {
        (Some(q), Some(s)) if q > s => &specifier[..q],
        (Some(q), None) => &specifier[..q],
        _ => specifier,
    }
}

/// `carriedStylesheets(filePath, source, loaded, outPath, cwd)`: the
/// stylesheets the source imports for their side effect, which the outputs do
/// not carry, each named as an app writes its import.
pub fn carried_stylesheets(file_path: &str, source: &str, loaded: &[std::path::PathBuf], out_path: &str, cwd: &str) -> Vec<String> {
    let own = real(out_path);
    let mut named: Vec<(String, String)> = Vec::new();
    for (specifier, type_only) in module_imports(source, file_path).unwrap_or_default() {
        let b = bare(&specifier);
        if type_only || !is_stylesheet(b) {
            continue;
        }
        let relative = b.starts_with("./") || b.starts_with("../");
        let file = if relative {
            nodepath::resolve(&nodepath::dirname(file_path), &[b])
        } else {
            match crate::js::resolve::resolve(b, Path::new(file_path), crate::js::resolve::Mode::Cjs) {
                Ok(crate::js::resolve::Resolved::File(p)) => p.to_string_lossy().into_owned(),
                _ => continue,
            }
        };
        if !Path::new(&file).exists() {
            continue;
        }
        let key = real(&file);
        if key == own || named.iter().any(|(k, _)| *k == key) {
            continue;
        }
        let shown = if relative {
            let r = nodepath::relative(cwd, cwd, &file);
            if r.is_empty() { file.clone() } else { r }
        } else {
            format!("'{specifier}'")
        };
        named.push((key, shown));
    }
    for file in loaded {
        let file = file.to_string_lossy();
        let key = real(&file);
        if key == own || named.iter().any(|(k, _)| *k == key) {
            continue;
        }
        let shown = nodepath::relative(cwd, cwd, &file);
        if shown.is_empty() || shown.starts_with("..") || shown.split('/').any(|p| p == "node_modules") {
            continue;
        }
        named.push((key, shown));
    }
    named.into_iter().map(|(_, s)| s).collect()
}

/// `refuseMissingStylesheets(filePath, unbuilt, outPath, cwd, options)`: a
/// stylesheet the source imports that is not there, unless it is the one this
/// build writes.
pub fn refuse_missing_stylesheets(file_path: &str, unbuilt: &[std::path::PathBuf], out_path: &str, cwd: &str) -> Result<(), ApiError> {
    let out = nodepath::resolve(cwd, &[out_path]);
    let missing: Vec<String> = unbuilt
        .iter()
        .map(|f| f.to_string_lossy().into_owned())
        .filter(|f| nodepath::resolve(cwd, &[f]) != out)
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let rel = |f: &str| {
        let r = nodepath::relative(cwd, cwd, f);
        if r.is_empty() { f.to_string() } else { r }
    };
    let shown = rel(file_path);
    Err(err(
        format!(
            "Failed to load theme from {shown}: it imports {}, which is not there and is not the stylesheet this build writes ({}). Create the file, correct the import, or build what writes it first. Nothing was written.",
            missing.iter().map(|f| rel(f)).collect::<Vec<_>>().join(", "),
            rel(out_path)
        ),
        "ERR_THEME_LOAD",
    )
    .with(vec![Suggestion::new(
        crate::discovery::package_manager::format_cli_command("theme template theme.template.ts", Some(cwd)),
        "an annotated theme source that loads, to compare with",
    )]))
}

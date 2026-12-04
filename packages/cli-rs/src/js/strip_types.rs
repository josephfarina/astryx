//! Node's type stripping (strip-only mode), for a TypeScript file Node's own
//! loader imports: the file must parse as TypeScript, with the wording of
//! the parser Node strips with (ERR_INVALID_TYPESCRIPT_SYNTAX), and must use
//! only syntax that erases to JavaScript (ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX).
//! The reference answers live in `testdata/strip_types.json`
//! (`testdata/strip-types-oracle.mjs` records them).

use oxc::allocator::Allocator;
use oxc::ast::ast::*;
use oxc::parser::Parser;
use oxc::span::SourceType;
use oxc_ast_visit::{walk, Visit};

/// Why Node refuses a TypeScript file: the error's `code` and `message`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub message: String,
}

pub const INVALID: &str = "ERR_INVALID_TYPESCRIPT_SYNTAX";
pub const UNSUPPORTED: &str = "ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX";

/// Node's answer to stripping `source`: `None` when it strips.
pub fn check(source: &str) -> Option<Refusal> {
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, source, SourceType::ts()).parse();
    let swc = super::swc_parse::first_error_with(source);
    if ret.diagnostics.is_empty() {
        if let Some((message, true)) = swc {
            return Some(Refusal { code: INVALID, message });
        }
    }
    if let Some(d) = ret.diagnostics.first() {
        // The reading of swc's own parser decides the wording.
        let _ = d;
        if let Some((message, _)) = swc {
            return Some(Refusal { code: INVALID, message });
        }
        // swc reads what oxc refuses (a check of oxc's own): it strips.
        return None;
    }
    let mut finder = Unerasable(Vec::new());
    finder.visit_program(&ret.program);
    finder.0.sort_by_key(|f| f.0);
    finder.0.into_iter().next().map(|(_, message)| Refusal { code: UNSUPPORTED, message: message.into() })
}

const ENUM: &str = "TypeScript enum is not supported in strip-only mode";
const NAMESPACE: &str = "TypeScript namespace declaration is not supported in strip-only mode";
const MODULE_KEYWORD: &str = "`module` keyword is not supported. Use `namespace` instead.";
const PARAMETER_PROPERTY: &str = "TypeScript parameter property is not supported in strip-only mode";
const IMPORT_EQUALS: &str = "TypeScript import equals declaration is not supported in strip-only mode";
const EXPORT_ASSIGNMENT: &str = "TypeScript export assignment is not supported in strip-only mode";
const ANGLE_ASSERTION: &str = "The angle-bracket syntax for type assertions, `<T>expr`, is not supported in type strip mode. Instead, use the 'as' syntax: `expr as T`.";

/// The syntax that does not erase, by where it starts.
struct Unerasable(Vec<(u32, &'static str)>);

impl<'a> Visit<'a> for Unerasable {
    fn visit_ts_enum_declaration(&mut self, it: &TSEnumDeclaration<'a>) {
        if !it.declare {
            self.0.push((it.span.start, ENUM));
        }
    }
    fn visit_ts_namespace_declaration(&mut self, it: &TSNamespaceDeclaration<'a>) {
        if it.declare {
            return;
        }
        if it.kind == TSNamespaceDeclarationKind::Module {
            self.0.push((it.span.start, MODULE_KEYWORD));
            return;
        }
        if instantiated(&it.body) {
            self.0.push((it.span.start, NAMESPACE));
            return;
        }
        walk::walk_ts_namespace_declaration(self, it);
    }
    fn visit_formal_parameter(&mut self, it: &FormalParameter<'a>) {
        if it.accessibility.is_some() || it.readonly || it.r#override {
            self.0.push((it.span.start, PARAMETER_PROPERTY));
        }
        walk::walk_formal_parameter(self, it);
    }
    fn visit_ts_import_equals_declaration(&mut self, it: &TSImportEqualsDeclaration<'a>) {
        self.0.push((it.span.start, IMPORT_EQUALS));
    }
    fn visit_ts_export_assignment(&mut self, it: &TSExportAssignment<'a>) {
        self.0.push((it.span.start, EXPORT_ASSIGNMENT));
    }
    fn visit_ts_type_assertion(&mut self, it: &TSTypeAssertion<'a>) {
        self.0.push((it.span.start, ANGLE_ASSERTION));
        walk::walk_ts_type_assertion(self, it);
    }
}

/// Whether a namespace body holds anything that exists at run time.
fn instantiated(body: &TSNamespaceDeclarationBody) -> bool {
    match body {
        TSNamespaceDeclarationBody::TSNamespaceDeclaration(inner) => !inner.declare && instantiated(&inner.body),
        TSNamespaceDeclarationBody::TSModuleBlock(block) => block.body.iter().any(statement_exists),
    }
}

fn statement_exists(s: &Statement) -> bool {
    match s {
        Statement::TSTypeAliasDeclaration(_) | Statement::TSInterfaceDeclaration(_) => false,
        Statement::TSNamespaceDeclaration(n) => !n.declare && instantiated(&n.body),
        Statement::TSEnumDeclaration(e) => !e.declare,
        Statement::VariableDeclaration(v) => !v.declare,
        Statement::FunctionDeclaration(f) => !f.declare && f.body.is_some(),
        Statement::ClassDeclaration(c) => !c.declare,
        Statement::ExportDeclaration(e) => declaration_exists(&e.declaration),
        Statement::ExportNamedDeclaration(e) => e.export_kind != ImportOrExportKind::Type,
        Statement::EmptyStatement(_) => false,
        _ => true,
    }
}

fn declaration_exists(d: &Declaration) -> bool {
    match d {
        Declaration::TSTypeAliasDeclaration(_) | Declaration::TSInterfaceDeclaration(_) => false,
        Declaration::TSNamespaceDeclaration(n) => !n.declare && instantiated(&n.body),
        Declaration::TSEnumDeclaration(e) => !e.declare,
        Declaration::VariableDeclaration(v) => !v.declare,
        Declaration::FunctionDeclaration(f) => !f.declare && f.body.is_some(),
        Declaration::ClassDeclaration(c) => !c.declare,
        _ => true,
    }
}


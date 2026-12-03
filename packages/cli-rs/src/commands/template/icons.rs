//! Rewrite a template's icon imports to the project's icon set (AST-084
//! FR9, FR10). Port of foundation/discovery/template-icons.mjs and
//! loadTemplateIconSets (api/template/_adapter.mjs).
//!
//! An icon maps to the first set in the project's list that has a match: a
//! reviewed `exact` or `strong` match, else the icon the set's `map` names
//! for an Astryx definition the icon draws. An icon with a meaning that no
//! set in the list has renders a placeholder component the file declares
//! once. Every declared key ends up mapped, a placeholder, or kept with the
//! reason.

use super::placeholders::{fill_template_placeholders, meaning_with_fallbacks, rewrite_kept_import};
use crate::discovery::icon_set_discovery::{
    self as isd, icon_look_export, icon_use_command, missing_icon_look, DiscoveredIconSet, IconSetChoice,
};
use crate::json::{Map, Value};
use oxc::allocator::Allocator;
use oxc::ast::ast::*;
use oxc::parser::Parser;
use oxc::span::{GetSpan, SourceType};
use oxc_ast_visit::{walk, Visit};
use std::collections::{HashMap, HashSet};

pub struct IconSets {
    pub sets: Vec<DiscoveredIconSet>,
    pub choice: Option<IconSetChoice>,
}

/// `loadTemplateIconSets(cwd)`: only a project that opts in with
/// `experimental.iconSet` maps icons; anything else leaves them unchanged.
pub fn load(cwd: &str) -> IconSets {
    let none = IconSets { sets: Vec::new(), choice: None };
    let Ok(project) = crate::discovery::project::Project::load(cwd) else { return none };
    if !crate::discovery::paths::js_truthy(project.config.get("experimental").and_then(|e| e.get("iconSet"))) {
        return none;
    }
    let (sets, _w, choice) = isd::project_icon_sets(&project);
    if choice.configured.as_deref().map_or(true, |c| c.is_empty()) {
        return none;
    }
    IconSets { sets, choice: Some(choice) }
}

fn vs(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(String::from)
}
fn arr<'a>(v: &'a Value, k: &str) -> Vec<&'a Value> {
    v.get(k).and_then(|x| x.as_array()).map(|a| a.iter().collect()).unwrap_or_default()
}
fn sv(s: &str) -> Value {
    Value::String(s.to_string())
}

/// A source icon: what an imported icon means.
#[derive(Clone)]
pub(crate) struct SourceIcon {
    /// The installed set it comes from; None for an icon only the template
    /// declares.
    pub(crate) set_name: Option<String>,
    pub(crate) set: Option<usize>,
    pub(crate) id: String,
    pub(crate) export: String,
    pub(crate) variant: Option<String>,
    pub(crate) definitions: Vec<String>,
}

/// `indexSets(sets)`: every installed set's exports, `<module>\0<export>`.
pub(crate) fn index_sets(sets: &[DiscoveredIconSet]) -> HashMap<String, SourceIcon> {
    let astryx: HashSet<String> =
        crate::discovery::icon_definition_discovery::astryx_definitions_by_name().into_iter().map(|(n, _)| n).collect();
    let mut index: HashMap<String, SourceIcon> = HashMap::new();
    for (si, set) in sets.iter().enumerate() {
        let by_icon = isd::definitions_by_icon(&set.data);
        let set_module = vs(&set.data, "module").unwrap_or_default();
        for icon in arr(&set.data, "icons") {
            let module = vs(icon, "module").unwrap_or_else(|| set_module.clone());
            let id = vs(icon, "id").unwrap_or_default();
            let definitions: Vec<String> = by_icon
                .iter()
                .find(|(i, _)| *i == id)
                .map(|(_, l)| l.iter().filter(|n| astryx.contains(*n)).cloned().collect())
                .unwrap_or_default();
            let base = |export: String, variant: Option<String>| SourceIcon {
                set_name: Some(set.name.clone()),
                set: Some(si),
                id: id.clone(),
                export,
                variant,
                definitions: definitions.clone(),
            };
            let export = vs(icon, "export").unwrap_or_default();
            index.entry(format!("{module}\0{export}")).or_insert_with(|| {
                base(export.clone(), set.data.get("default").and_then(|d| vs(d, "variant")).filter(|v| !v.is_empty()))
            });
            for entry in arr(icon, "variants") {
                let vm = vs(entry, "module").unwrap_or_else(|| module.clone());
                let ve = vs(entry, "export").unwrap_or_default();
                index.entry(format!("{vm}\0{ve}")).or_insert_with(|| base(ve.clone(), vs(entry, "variant")));
            }
        }
    }
    index
}

/// `reviewedMatch(source, target, confidences)`.
fn reviewed_match<'a>(source: &SourceIcon, target: &'a DiscoveredIconSet, confidences: &[&str]) -> Option<&'a Value> {
    let mut best: Option<(&Value, usize)> = None;
    for icon in arr(&target.data, "icons") {
        for m in arr(icon, "matches") {
            let conf = vs(m, "confidence").unwrap_or_default();
            let Some(rank) = confidences.iter().position(|c| *c == conf) else { continue };
            if vs(m, "set") != source.set_name || vs(m, "export").as_deref() != Some(source.export.as_str()) {
                continue;
            }
            if let Some(v) = m.get("variant").filter(|v| !v.is_null()) {
                if v.as_str() != source.variant.as_deref() {
                    continue;
                }
            }
            let better = match best {
                None => true,
                Some((bi, br)) => {
                    rank < br
                        || (rank == br
                            && vs(icon, "id").unwrap_or_default().encode_utf16().lt(vs(bi, "id").unwrap_or_default().encode_utf16()))
                }
            };
            if better {
                best = Some((icon, rank));
            }
        }
    }
    best.map(|b| b.0)
}

/// `matchIcon(source, target)`: a reviewed `exact` or `strong` match, then the
/// icon the set's `map` names for a definition the source draws.
pub(crate) fn match_icon<'a>(source: &SourceIcon, target: &'a DiscoveredIconSet) -> Option<(&'a Value, &'static str)> {
    if source.set_name.is_some() {
        if let Some(r) = reviewed_match(source, target, &["exact", "strong"]) {
            return Some((r, "match"));
        }
    }
    for name in &source.definitions {
        let Some(id) = target.data.get("map").and_then(|m| m.get(name)).filter(|v| !v.is_null()) else { continue };
        if let Some(icon) = arr(&target.data, "icons").into_iter().find(|i| i.get("id") == Some(id)) {
            return Some((icon, "definition"));
        }
    }
    None
}

/// `hasLook(icon, set, variant)`.
fn has_look(icon: &Value, set: &DiscoveredIconSet, variant: &str) -> bool {
    set.data.get("default").and_then(|d| vs(d, "variant")).as_deref() == Some(variant)
        || arr(icon, "variants").iter().any(|e| vs(e, "variant").as_deref() == Some(variant))
}

/// `wrappedIcon(set, module, imported, read)`: the icon of a set whose export
/// re-exports a library export, read from the set's generated module.
pub(crate) fn wrapped_icon<'a>(
    set: &'a DiscoveredIconSet,
    set_idx: usize,
    module: &str,
    imported: &str,
    read: &mut HashMap<usize, HashMap<String, String>>,
) -> Option<&'a Value> {
    let by_origin = read.entry(set_idx).or_insert_with(|| {
        let mut by_origin = HashMap::new();
        if let (Some(dir), Some(generated)) = (&set.package_dir, vs(&set.data, "generated")) {
            for (exported, origin_module, source, adapt) in
                crate::commands::experimental::icon::generated::generated_origins_adapted(dir, &generated)
            {
                if !adapt {
                    by_origin.insert(format!("{origin_module}\0{source}"), exported);
                }
            }
        }
        by_origin
    });
    let exported = by_origin.get(&format!("{module}\0{imported}"))?;
    arr(&set.data, "icons").into_iter().find(|icon| {
        vs(icon, "export").as_deref() == Some(exported.as_str())
            || arr(icon, "variants").iter().any(|e| vs(e, "export").as_deref() == Some(exported.as_str()))
    })
}

/// `isAstryxModule(module)`.
pub(crate) fn is_astryx_module(module: &str) -> bool {
    module.starts_with("@astryxdesign/")
}

/// `wrapsModule(set, module)`: the module is the library the set wraps, or a
/// subpath of it.
pub(crate) fn wraps_module(set: &DiscoveredIconSet, module: &str) -> bool {
    match set.data.get("source").and_then(|s| vs(s, "package")) {
        Some(library) => module == library || module.starts_with(&format!("{library}/")),
        None => false,
    }
}

/// The name of the placeholder component, when the file does not use it.
pub const PLACEHOLDER_NAME: &str = "MissingIcon";

/// `placeholderDeclaration(name)`: the placeholder component the CLI declares
/// once in a copied file.
pub fn placeholder_declaration(name: &str) -> String {
    format!(
        r#"/** Stands in for an icon that no icon set in this project has. Replace each use with a real icon. */
function {name}(props: React.SVGProps<SVGSVGElement>) {{
  const labelled =
    props['aria-label'] != null || props['aria-labelledby'] != null;
  return (
    <svg
      viewBox="0 0 24 24"
      width="1em"
      height="1em"
      fill="none"
      stroke="currentColor"
      strokeWidth={{1.5}}
      aria-hidden={{labelled ? undefined : true}}
      role={{labelled ? 'img' : undefined}}
      {{...props}}>
      <rect x="4" y="4" width="16" height="16" rx="2" strokeDasharray="3 2.33" />
    </svg>
  );
}}"#
    )
}

/// `placeholderNote(definitions)`: the comment beside each use.
pub fn placeholder_note(definitions: &[String]) -> String {
    format!("/* missing icon: {} */", definitions.join(", "))
}

/// `placeholderFixes(definitions, main, backups, variant)`.
pub(crate) fn placeholder_fixes(definitions: &[String], main: &str, backups: &[String], variant: Option<&str>) -> Vec<String> {
    let mut with_new: Vec<String> = backups.to_vec();
    with_new.push("<set>".into());
    vec![
        format!(
            "astryx experimental icon map {} <icon> --set {main}",
            definitions.first().map(String::as_str).unwrap_or("<definition>")
        ),
        icon_use_command(main, &with_new, variant),
    ]
}

/// One import specifier of the template.
struct Spec {
    /// 0 named, 1 default, 2 namespace.
    kind: u8,
    type_only: bool,
    imported: String,
    local: String,
    start: u32,
    end: u32,
}

impl Spec {
    /// `declaredKey`: the name a named import reads, or the local name.
    fn key(&self) -> String {
        if self.kind == 0 { self.imported.clone() } else { self.local.clone() }
    }
}

struct Import {
    start: u32,
    end: u32,
    type_only: bool,
    module: String,
    specs: Vec<Spec>,
}

/// One binding a declared key can name (`iconBindings`).
struct Binding {
    key: String,
    module: String,
    export: String,
    form: &'static str,
}

fn module_name_str(n: &ModuleExportName) -> String {
    match n {
        ModuleExportName::IdentifierName(i) => i.name.to_string(),
        ModuleExportName::IdentifierReference(i) => i.name.to_string(),
        ModuleExportName::StringLiteral(s) => s.value.as_str().unwrap_or("").to_string(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum RefKind {
    Plain,
    /// The value of a shorthand property, `{Name}`.
    Shorthand,
    /// The name of a closing JSX tag.
    Closing,
}

/// What renames and the sizing-prop drop read from the tree: every name the
/// file writes, each reference (as `isReference` reads one), and each JSX
/// opening element with its attributes.
struct Walk {
    refs: Vec<(String, u32, u32, RefKind)>,
    written: HashSet<String>,
    openings: Vec<(String, Vec<(String, u32, u32)>)>,
    closing: bool,
}

impl Walk {
    fn reference(&mut self, name: &str, start: u32, end: u32, kind: RefKind) {
        self.written.insert(name.to_string());
        self.refs.push((name.to_string(), start, end, kind));
    }
}

impl<'a> Visit<'a> for Walk {
    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        let kind = if self.closing { RefKind::Closing } else { RefKind::Plain };
        self.reference(&it.name, it.span.start, it.span.end, kind);
    }
    fn visit_binding_identifier(&mut self, it: &BindingIdentifier<'a>) {
        self.reference(&it.name, it.span.start, it.span.end, RefKind::Plain);
    }
    fn visit_label_identifier(&mut self, it: &LabelIdentifier<'a>) {
        self.reference(&it.name, it.span.start, it.span.end, RefKind::Plain);
    }
    fn visit_identifier_name(&mut self, it: &IdentifierName<'a>) {
        self.written.insert(it.name.to_string());
    }
    fn visit_private_identifier(&mut self, it: &PrivateIdentifier<'a>) {
        self.written.insert(it.name.to_string());
    }
    fn visit_jsx_identifier(&mut self, it: &JSXIdentifier<'a>) {
        let kind = if self.closing { RefKind::Closing } else { RefKind::Plain };
        self.reference(&it.name, it.span.start, it.span.end, kind);
    }
    fn visit_jsx_attribute_name(&mut self, it: &JSXAttributeName<'a>) {
        // An attribute's name is never a reference.
        match it {
            JSXAttributeName::Identifier(i) => {
                self.written.insert(i.name.to_string());
            }
            JSXAttributeName::NamespacedName(n) => {
                self.written.insert(n.namespace.name.to_string());
                self.written.insert(n.name.name.to_string());
            }
        }
    }
    fn visit_jsx_member_expression(&mut self, it: &JSXMemberExpression<'a>) {
        // Only the object of `<a.b>` is a reference.
        self.visit_jsx_member_expression_object(&it.object);
        self.written.insert(it.property.name.to_string());
    }
    fn visit_jsx_closing_element(&mut self, it: &JSXClosingElement<'a>) {
        self.closing = true;
        walk::walk_jsx_closing_element(self, it);
        self.closing = false;
    }
    fn visit_import_declaration(&mut self, it: &ImportDeclaration<'a>) {
        // An import binds names; it never references one. The imported name
        // of a named import is not a name the file writes.
        for spec in it.specifiers.iter().flatten() {
            self.written.insert(spec.local().name.to_string());
        }
    }
    fn visit_object_property(&mut self, it: &ObjectProperty<'a>) {
        if it.shorthand {
            if let Expression::Identifier(id) = &it.value {
                self.reference(&id.name, id.span.start, id.span.end, RefKind::Shorthand);
                return;
            }
        }
        walk::walk_object_property(self, it);
    }
    fn visit_binding_property(&mut self, it: &BindingProperty<'a>) {
        if it.shorthand {
            if let BindingPattern::BindingIdentifier(id) = &it.value {
                self.reference(&id.name, id.span.start, id.span.end, RefKind::Shorthand);
                return;
            }
        }
        walk::walk_binding_property(self, it);
    }
    fn visit_export_specifier(&mut self, it: &ExportSpecifier<'a>) {
        // Both names of an export specifier are references.
        for name in [&it.local, &it.exported] {
            match name {
                ModuleExportName::IdentifierName(i) => self.reference(&i.name, i.span.start, i.span.end, RefKind::Plain),
                ModuleExportName::IdentifierReference(i) => self.reference(&i.name, i.span.start, i.span.end, RefKind::Plain),
                ModuleExportName::StringLiteral(_) => {}
            }
        }
    }
    fn visit_ts_qualified_name(&mut self, it: &TSQualifiedName<'a>) {
        self.visit_ts_type_name(&it.left);
        self.reference(&it.right.name, it.right.span.start, it.right.span.end, RefKind::Plain);
    }
    fn visit_jsx_opening_element(&mut self, it: &JSXOpeningElement<'a>) {
        let name = match &it.name {
            JSXElementName::IdentifierReference(i) => Some(i.name.to_string()),
            JSXElementName::Identifier(i) => Some(i.name.to_string()),
            _ => None,
        };
        if let Some(n) = name {
            let attrs = it
                .attributes
                .iter()
                .filter_map(|a| match a {
                    JSXAttributeItem::Attribute(at) => match &at.name {
                        JSXAttributeName::Identifier(i) => Some((i.name.to_string(), at.span.start, at.span.end)),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            self.openings.push((n, attrs));
        }
        walk::walk_jsx_opening_element(self, it);
    }
}

/// The 1-based line of a byte offset, as Babel counts lines.
fn line_of(source: &str, at: usize) -> usize {
    let mut line = 1;
    let mut chars = source[..at].chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                line += 1;
            }
            '\n' | '\u{2028}' | '\u{2029}' => line += 1,
            _ => {}
        }
    }
    line
}

/// What one specifier's plan says: its source icon, the set it maps to, and
/// the match (None when no set in the list has one).
struct Plan<'a> {
    record: SourceIcon,
    set: usize,
    found: Option<(&'a Value, &'static str)>,
}

/// `mapTemplateIcons(source, iconSets, declared)`: the rewritten source and
/// the icon report (`None` when the project uses no icon set).
pub fn map_template_icons(source: &str, iconsets: &IconSets, declared: Option<&Value>) -> (String, Option<Value>) {
    // A placeholder import becomes the library icon that draws it, with or
    // without a project set, and then maps like any declared icon. Each
    // filled import carries its placeholder's meaning by its local name.
    let filled = fill_template_placeholders(source);
    let source = filled.source.as_str();
    let filled_meanings = &filled.meanings;
    let Some(choice) = &iconsets.choice else { return (source.to_string(), None) };
    let sets = &iconsets.sets;
    let target_idx = choice.set;
    // The sets an icon is looked up in, in order: the main set first.
    let targets: Vec<usize> = match target_idx {
        Some(t) if !choice.order.is_empty() => choice.order.clone(),
        Some(t) => vec![t],
        None => Vec::new(),
    };
    let set_label = target_idx.map(|t| format!("{}/{}", sets[t].package, sets[t].name));
    let label = set_label.clone().unwrap_or_else(|| "null".into());
    let mut icons = Map::new();
    icons.insert("status".into(), sv(choice.status));
    icons.insert("set".into(), set_label.clone().map(Value::String).unwrap_or(Value::Null));
    if targets.len() > 1 {
        icons.insert(
            "order".into(),
            Value::Array(targets.iter().map(|&t| sv(&format!("{}/{}", sets[t].package, sets[t].name))).collect()),
        );
    }
    if let Some(v) = &choice.variant {
        icons.insert("variant".into(), sv(v));
    }
    icons.insert("reason".into(), sv(&choice.reason));
    let mut mapped: Vec<Value> = Vec::new();
    let mut placeholder: Vec<Value> = Vec::new();
    let mut kept: Vec<Value> = Vec::new();
    let mut used_sets: Vec<Value> = Vec::new();
    let finish = |mut icons: Map<String, Value>, mapped: Vec<Value>, placeholder: Vec<Value>, kept: Vec<Value>, used: Vec<Value>| {
        icons.insert("mapped".into(), Value::Array(mapped));
        icons.insert("placeholder".into(), Value::Array(placeholder));
        icons.insert("kept".into(), Value::Array(kept));
        icons.insert("sets".into(), Value::Array(used));
        Some(Value::Object(icons))
    };
    let Some(target_i) = target_idx else {
        return (source.to_string(), finish(icons, mapped, placeholder, kept, used_sets));
    };
    let target = &sets[target_i];
    let main = choice.configured.clone().unwrap_or_else(|| target.name.clone());
    // The look every icon draws, when the project names one.
    let look_variant = choice.variant.as_deref();
    let listed_backups: Vec<String> = choice.backups.iter().map(|b| b.selector.clone()).collect();
    let asked_look = |record: &SourceIcon| -> Option<String> { look_variant.map(String::from).or_else(|| record.variant.clone()) };

    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, source, SourceType::tsx()).parse();
    if ret.fatal_error || ret.diagnostics.has_errors() {
        return (source.to_string(), finish(icons, mapped, placeholder, kept, used_sets));
    }
    let program = &ret.program;
    let declared: Vec<(String, String)> = declared
        .and_then(|d| d.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect())
        .unwrap_or_default();
    let index = index_sets(sets);
    let mut target_modules: HashSet<String> = HashSet::new();
    for &t in &targets {
        let set_module = vs(&sets[t].data, "module").unwrap_or_default();
        for icon in arr(&sets[t].data, "icons") {
            let im = vs(icon, "module").unwrap_or_else(|| set_module.clone());
            target_modules.insert(im.clone());
            for v in arr(icon, "variants") {
                target_modules.insert(vs(v, "module").unwrap_or_else(|| im.clone()));
            }
        }
    }
    let mut w = Walk { refs: Vec::new(), written: HashSet::new(), openings: Vec::new(), closing: false };
    w.visit_program(program);
    // Every name the file writes, to keep aliases collision-free.
    let written = w.written.clone();

    // Imports and re-exports.
    let mut imports: Vec<Import> = Vec::new();
    let mut bindings: Vec<Binding> = Vec::new();
    for st in &program.body {
        match st {
            Statement::ImportDeclaration(imp) => {
                let module = imp.source.value.as_str().unwrap_or("").to_string();
                let mut specs = Vec::new();
                for sp in imp.specifiers.iter().flatten() {
                    let s = match sp {
                        ImportDeclarationSpecifier::ImportSpecifier(x) => Spec {
                            kind: 0,
                            type_only: x.import_kind.is_type(),
                            imported: module_name_str(&x.imported),
                            local: x.local.name.to_string(),
                            start: x.span.start,
                            end: x.span.end,
                        },
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(x) => Spec {
                            kind: 1,
                            type_only: false,
                            imported: "default".into(),
                            local: x.local.name.to_string(),
                            start: x.span.start,
                            end: x.span.end,
                        },
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(x) => Spec {
                            kind: 2,
                            type_only: false,
                            imported: "*".into(),
                            local: x.local.name.to_string(),
                            start: x.span.start,
                            end: x.span.end,
                        },
                    };
                    let form = if imp.import_kind.is_type() || s.type_only { "type" } else { ["named", "default", "namespace"][s.kind as usize] };
                    bindings.push(Binding { key: s.key(), module: module.clone(), export: s.imported.clone(), form });
                    specs.push(s);
                }
                imports.push(Import { start: imp.span.start, end: imp.span.end, type_only: imp.import_kind.is_type(), module, specs });
            }
            Statement::ExportFromDeclaration(e) => {
                let module = e.source.value.as_str().unwrap_or("").to_string();
                for sp in &e.specifiers {
                    let local = module_name_str(&sp.local);
                    let exported = module_name_str(&sp.exported);
                    let mut keys = vec![local.clone()];
                    if exported != local {
                        keys.push(exported);
                    }
                    for k in keys {
                        bindings.push(Binding { key: k.clone(), module: module.clone(), export: k, form: "re-export" });
                    }
                }
            }
            _ => {}
        }
    }

    // Plan each import.
    let mut planned: HashMap<(usize, usize), Plan> = HashMap::new();
    // Each specifier kept because it comes from the library a listed set
    // wraps, and that set.
    let mut wrapped: HashMap<(usize, usize), usize> = HashMap::new();
    // Every local name whose import maps away, so a mapped name may reuse it.
    let mut freed: HashSet<String> = HashSet::new();
    let mut wrapped_read: HashMap<usize, HashMap<String, String>> = HashMap::new();
    for (ii, imp) in imports.iter().enumerate() {
        if imp.type_only {
            continue;
        }
        if target_modules.contains(&imp.module) {
            // An icon from a set in the list in another look than the
            // project's moves to that icon's export for the look.
            let Some(look) = look_variant else { continue };
            for (si, sp) in imp.specs.iter().enumerate() {
                if sp.kind == 2 || sp.type_only {
                    continue;
                }
                let Some(record) = index.get(&format!("{}\0{}", imp.module, sp.imported)) else { continue };
                let Some(set) = record.set.filter(|s| targets.contains(s)) else { continue };
                if record.variant.as_deref() == Some(look) {
                    continue;
                }
                let Some(icon) = arr(&sets[set].data, "icons").into_iter().find(|i| vs(i, "id").as_deref() == Some(record.id.as_str()))
                else {
                    continue;
                };
                if !has_look(icon, &sets[set], look) {
                    continue;
                }
                planned.insert((ii, si), Plan { record: record.clone(), set, found: Some((icon, "variant")) });
                freed.insert(sp.local.clone());
            }
            continue;
        }
        for (si, sp) in imp.specs.iter().enumerate() {
            if sp.kind == 2 || sp.type_only {
                continue;
            }
            let key = sp.key();
            let from_set = index.get(&format!("{}\0{}", imp.module, sp.imported));
            // Astryx's own packages ship components, not icons, so a
            // declaration never matches an import from one.
            let named = if is_astryx_module(&imp.module) {
                None
            } else {
                filled_meanings.get(&sp.local).cloned().or_else(|| declared.iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone()))
            };
            // A declared definition that another one replaced means its successor.
            let meant = named.map(|n| crate::discovery::icon_definition_discovery::current_definition_name(&n).unwrap_or(n));
            let record = match (from_set, &meant) {
                (Some(r), _) => {
                    let mut defs: Vec<String> = Vec::new();
                    for d in meant.iter().flat_map(|m| meaning_with_fallbacks(m)).chain(r.definitions.iter().cloned()) {
                        if !defs.contains(&d) {
                            defs.push(d);
                        }
                    }
                    let mut r = r.clone();
                    r.definitions = defs;
                    Some(r)
                }
                (None, Some(m)) => Some(SourceIcon {
                    set_name: None,
                    set: None,
                    id: key.clone(),
                    export: sp.imported.clone(),
                    variant: None,
                    definitions: meaning_with_fallbacks(m),
                }),
                _ => None,
            };
            let Some(record) = record else { continue };
            if record.set.is_some_and(|s| targets.contains(&s)) {
                continue;
            }
            // An import from the library a listed set wraps is already an
            // icon the project chose.
            let wrapper = targets.iter().copied().find(|&t| wraps_module(&sets[t], &imp.module));
            if wrapper == Some(target_i) && look_variant.is_none() {
                wrapped.insert((ii, si), target_i);
                continue;
            }
            let mut found: (usize, Option<(&Value, &'static str)>) = (target_i, None);
            let lookup: Vec<usize> = if wrapper == Some(target_i) { vec![target_i] } else { targets.clone() };
            for each in lookup {
                if let Some(m) = match_icon(&record, &sets[each]) {
                    found = (each, Some(m));
                    break;
                }
            }
            if found.1.is_none() && wrapper == Some(target_i) {
                if let Some(look) = look_variant {
                    if let Some(icon) = wrapped_icon(target, target_i, &imp.module, &record.export, &mut wrapped_read) {
                        if has_look(icon, target, look) {
                            found = (target_i, Some((icon, "variant")));
                        }
                    }
                }
            }
            if found.1.is_none() {
                if let Some(wr) = wrapper {
                    wrapped.insert((ii, si), wr);
                    continue;
                }
            }
            if found.1.is_some() || !record.definitions.is_empty() {
                freed.insert(sp.local.clone());
            }
            planned.insert((ii, si), Plan { record, set: found.0, found: found.1 });
        }
    }

    let comments: Vec<(u32, u32)> = program.comments.iter().map(|c| (c.span.start, c.span.end)).collect();
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    // Old local name -> new local name.
    let mut renames: HashMap<String, String> = HashMap::new();
    // A placeholder's old local name -> the comment each use carries.
    let mut notes: HashMap<String, String> = HashMap::new();
    // key -> (module, imported, local)
    let mut added: indexmap::IndexMap<String, (String, String, String)> = indexmap::IndexMap::new();
    let mut placeholder_name = String::new();
    let mut insert_at: Option<usize> = None;
    let mut accounted: HashSet<String> = HashSet::new();
    let mut mapped_locals: HashSet<String> = HashSet::new();
    // Each mapped (false) or placeholder (true) entry by its index, with its local name.
    let mut mapped_entries: Vec<(bool, usize, String)> = Vec::new();
    let suggestion = |likely: &Value, record: &SourceIcon| -> Value {
        let (m, e) = icon_look_export(likely, target, asked_look(record).as_deref());
        let mut s = Map::new();
        s.insert("set".into(), sv(&target.name));
        s.insert("id".into(), sv(&vs(likely, "id").unwrap_or_default()));
        s.insert("module".into(), sv(&m));
        s.insert("export".into(), sv(&e));
        s.insert("confidence".into(), sv("likely"));
        Value::Object(s)
    };

    for (ii, imp) in imports.iter().enumerate() {
        if imp.type_only {
            continue;
        }
        if !(0..imp.specs.len()).any(|si| planned.contains_key(&(ii, si))) {
            continue;
        }
        let mut keep: Vec<usize> = Vec::new();
        for (si, sp) in imp.specs.iter().enumerate() {
            let Some(plan) = planned.get(&(ii, si)) else {
                keep.push(si);
                continue;
            };
            let record = &plan.record;
            accounted.insert(sp.key());
            let Some((icon, by)) = plan.found else {
                if !record.definitions.is_empty() {
                    // No set in the list has this meaning: each use renders
                    // the local placeholder, so the file imports nothing new.
                    let likely = reviewed_match(record, target, &["likely"]);
                    if placeholder_name.is_empty() {
                        let mut name = PLACEHOLDER_NAME.to_string();
                        let mut n = 2;
                        while written.contains(&name) || added.values().any(|e| e.2 == name) {
                            name = format!("{PLACEHOLDER_NAME}{n}");
                            n += 1;
                        }
                        placeholder_name = name;
                    }
                    renames.insert(sp.local.clone(), placeholder_name.clone());
                    notes.insert(sp.local.clone(), placeholder_note(&record.definitions));
                    mapped_locals.insert(sp.local.clone());
                    let mut src = Map::new();
                    src.insert("module".into(), sv(&imp.module));
                    src.insert("export".into(), sv(&sp.imported));
                    let mut tg = Map::new();
                    tg.insert("local".into(), sv(&placeholder_name));
                    let mut p = Map::new();
                    p.insert("source".into(), Value::Object(src));
                    p.insert("target".into(), Value::Object(tg));
                    p.insert("definitions".into(), Value::Array(record.definitions.iter().map(|d| sv(d)).collect()));
                    p.insert(
                        "fixes".into(),
                        Value::Array(
                            placeholder_fixes(&record.definitions, &main, &listed_backups, look_variant).iter().map(|f| sv(f)).collect(),
                        ),
                    );
                    if let Some(l) = likely {
                        p.insert("suggestion".into(), suggestion(l, record));
                    }
                    placeholder.push(Value::Object(p));
                    mapped_entries.push((true, placeholder.len() - 1, sp.local.clone()));
                    continue;
                }
                keep.push(si);
                let likely = reviewed_match(record, target, &["likely"]);
                let reason = if !record.definitions.is_empty() {
                    format!(
                        "{label} maps no icon to the icon meaning \"{}\"{}",
                        record.definitions.join("\", \""),
                        if record.set_name.is_some() { ", and none is a reviewed match for it" } else { "" }
                    )
                } else {
                    format!(
                        "no icon in {} is a reviewed match for it",
                        if targets.len() > 1 { "any set in your list".to_string() } else { label.clone() }
                    )
                };
                let mut k = Map::new();
                k.insert("module".into(), sv(&imp.module));
                k.insert("export".into(), sv(&sp.imported));
                k.insert("reason".into(), sv(&reason));
                if let Some(l) = likely {
                    k.insert("suggestion".into(), suggestion(l, record));
                }
                kept.push(Value::Object(k));
                continue;
            };
            let set = &sets[plan.set];
            let asked = asked_look(record);
            let (cm, ce) = icon_look_export(icon, set, asked.as_deref());
            let look = missing_icon_look(icon, set, asked.as_deref());
            let key = format!("{cm}\0{ce}");
            if !added.contains_key(&key) {
                // A default import keeps its local name: it becomes the set's
                // named import under that alias.
                let base = if sp.kind == 1 { sp.local.clone() } else { ce.clone() };
                let mut name = base.clone();
                let mut n = 2;
                while (written.contains(&name) && !freed.contains(&name)) || name == placeholder_name || added.values().any(|e| e.2 == name) {
                    name = format!("{base}{n}");
                    n += 1;
                }
                added.insert(key.clone(), (cm.clone(), ce.clone(), name));
            }
            let entry_local = added[&key].2.clone();
            if sp.local != entry_local {
                renames.insert(sp.local.clone(), entry_local);
            }
            mapped_locals.insert(sp.local.clone());
            let mut src = Map::new();
            src.insert("module".into(), sv(&imp.module));
            src.insert("export".into(), sv(&sp.imported));
            let mut tg = Map::new();
            tg.insert("set".into(), sv(&set.name));
            tg.insert("package".into(), sv(&set.package));
            tg.insert("id".into(), sv(&vs(icon, "id").unwrap_or_default()));
            tg.insert("module".into(), sv(&cm));
            tg.insert("export".into(), sv(&ce));
            let mut mi = Map::new();
            mi.insert("source".into(), Value::Object(src));
            mi.insert("target".into(), Value::Object(tg));
            mi.insert("by".into(), sv(by));
            if let Some((asked, used)) = look {
                let mut v = Map::new();
                v.insert("asked".into(), sv(&asked));
                v.insert("used".into(), used.map(Value::String).unwrap_or(Value::Null));
                mi.insert("variant".into(), Value::Object(v));
            }
            mapped.push(Value::Object(mi));
            mapped_entries.push((false, mapped.len() - 1, sp.local.clone()));
        }
        if keep.len() == imp.specs.len() {
            continue;
        }
        if insert_at.is_none() {
            insert_at = Some(imp.start as usize);
        }
        // Comments inside the statement, and one that trails it on its
        // line, survive the rewrite.
        let kept_specs: Vec<(u32, u32, bool)> = keep.iter().map(|&si| (imp.specs[si].start, imp.specs[si].end, imp.specs[si].kind == 0)).collect();
        let rewritten = rewrite_kept_import(source, &comments, (imp.start, imp.end), &kept_specs);
        match rewritten.kept_import {
            None => {
                let mut moved = rewritten.moved;
                let mut end = imp.end as usize;
                let trailing = regress::Regex::with_flags(r"^[ \t]*(\/\/[^\n]*|\/\*[^\n]*?\*\/)[ \t]*(?=\n|$)", "u").unwrap();
                let rest = &source[end..];
                if let Some(m) = trailing.find(rest) {
                    moved.push(rest[m.group(1).unwrap()].to_string());
                    end += m.end();
                }
                if source.as_bytes().get(end) == Some(&b'\n') {
                    end += 1;
                }
                edits.push((imp.start as usize, end, moved.iter().map(|c| format!("{c}\n")).collect()));
            }
            Some(k) => edits.push((imp.start as usize, imp.end as usize, rewritten.above + &k)),
        }
    }

    for (ii, imp) in imports.iter().enumerate() {
        for (si, sp) in imp.specs.iter().enumerate() {
            let Some(&wrapper) = wrapped.get(&(ii, si)) else { continue };
            accounted.insert(sp.key());
            // A set wraps a library package, not one subpath of it.
            let wset = &sets[wrapper];
            let library = wset.data.get("source").and_then(|s| vs(s, "package"));
            let from = match &library {
                Some(l) if imp.module != *l => format!("{}, part of {l}", imp.module),
                _ => imp.module.clone(),
            };
            let reason = if wrapper == target_i {
                format!("it already comes from {from}, which {label} wraps")
            } else {
                format!(
                    "no set in your list maps its icon meaning, and it already comes from {from}, which {}/{} wraps",
                    wset.package, wset.name
                )
            };
            let mut k = Map::new();
            k.insert("module".into(), sv(&imp.module));
            k.insert("export".into(), sv(&sp.imported));
            k.insert("reason".into(), sv(&reason));
            kept.push(Value::Object(k));
        }
    }

    // Every other declared key is kept, with why it was not mapped (FR10).
    for (key, _) in &declared {
        if accounted.contains(key) {
            continue;
        }
        let forms: Vec<&Binding> = bindings.iter().filter(|b| b.key == *key).collect();
        let pick = |f: &dyn Fn(&Binding) -> bool| forms.iter().find(|b| f(b)).copied();
        let from_target = pick(&|b| target_modules.contains(&b.module));
        let from_astryx = pick(&|b| is_astryx_module(&b.module));
        let namespace = pick(&|b| b.form == "namespace");
        let type_only = pick(&|b| b.form == "type");
        let re_export = pick(&|b| b.form == "re-export");
        let (binding, reason) = if let Some(b) = from_target {
            (Some(b), format!("it is already imported from {}", if targets.len() > 1 { "a set in your list".to_string() } else { label.clone() }))
        } else if let Some(b) = namespace {
            (Some(b), "it is a namespace import, which is not mapped: import the icon by name".into())
        } else if let Some(b) = re_export {
            (Some(b), "the template re-exports it rather than importing it, so it is not mapped".into())
        } else if let Some(b) = type_only {
            (Some(b), "it is a type-only import, which draws no icon".into())
        } else if let Some(b) = from_astryx {
            (Some(b), "it is imported from an Astryx package, which ships components, not icons".into())
        } else {
            (None, "the template does not import it".to_string())
        };
        let mut k = Map::new();
        k.insert("module".into(), binding.map(|b| sv(&b.module)).unwrap_or(Value::Null));
        k.insert("export".into(), sv(&binding.map(|b| b.export.clone()).unwrap_or_else(|| key.clone())));
        k.insert("reason".into(), sv(&reason));
        kept.push(Value::Object(k));
    }

    let mut used: HashMap<usize, usize> = HashMap::new();
    for plan in planned.values() {
        if plan.found.is_some() {
            *used.entry(plan.set).or_default() += 1;
        }
    }
    for &t in &targets {
        let Some(&count) = used.get(&t) else { continue };
        let mut u = Map::new();
        u.insert("set".into(), sv(&format!("{}/{}", sets[t].package, sets[t].name)));
        u.insert("license".into(), sv(&sets[t].license));
        u.insert("icons".into(), Value::from(count));
        used_sets.push(Value::Object(u));
    }

    if added.is_empty() && placeholder_name.is_empty() {
        return (source.to_string(), finish(icons, mapped, placeholder, kept, used_sets));
    }

    // Every reference to a renamed binding uses the mapped name. A use of
    // the placeholder carries a comment that names its meaning.
    for (name, s, e, kind) in &w.refs {
        let Some(renamed) = renames.get(name) else { continue };
        let next = match notes.get(name) {
            Some(note) if *kind != RefKind::Closing => format!("{renamed} {note}"),
            _ => renamed.clone(),
        };
        let text = if *kind == RefKind::Shorthand { format!("{name}: {next}") } else { next };
        edits.push((*s as usize, *e as usize, text));
    }
    // Size comes from CSS in every icon set, so a library's own sizing props
    // on a mapped icon are dropped and reported.
    let mut dropped: HashMap<String, Vec<String>> = HashMap::new();
    for (local, attrs) in &w.openings {
        if !mapped_locals.contains(local) {
            continue;
        }
        for (an, s, e) in attrs {
            if !["size", "strokeWidth", "absoluteStrokeWidth"].contains(&an.as_str()) {
                continue;
            }
            let mut start = *s as usize;
            while let Some(prev) = source[..start].chars().last() {
                if !super::source::js_space(prev) {
                    break;
                }
                start -= prev.len_utf8();
            }
            edits.push((start, *e as usize, String::new()));
            let l = dropped.entry(local.clone()).or_default();
            if !l.contains(an) {
                l.push(an.clone());
            }
        }
    }
    for (is_placeholder, i, local) in &mapped_entries {
        let Some(props) = dropped.get(local) else { continue };
        let mut p = props.clone();
        p.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        let list = if *is_placeholder { &mut placeholder } else { &mut mapped };
        if let Some(Value::Object(m)) = list.get_mut(*i) {
            m.insert("dropped".into(), Value::Array(p.into_iter().map(Value::String).collect()));
        }
    }
    // A shorthand property is visited as both key and value; keep one edit.
    let mut unique: indexmap::IndexMap<String, (usize, usize, String)> = indexmap::IndexMap::new();
    for (s, e, t) in edits {
        let at = format!("{s}:{e}");
        match unique.get(&at) {
            Some(p) if t.encode_utf16().count() <= p.2.encode_utf16().count() => {}
            _ => {
                unique.insert(at, (s, e, t));
            }
        }
    }

    // The placeholder is declared once, above the file's first statement
    // that is not an import, and after any comment that leads it.
    if !placeholder_name.is_empty() {
        let declaration = placeholder_declaration(&placeholder_name);
        let first = program.body.iter().position(|st| !matches!(st, Statement::ImportDeclaration(_)));
        match first {
            Some(fi) => {
                let first_start = program.body[fi].span().start as usize;
                let previous_end = if fi > 0 { Some(program.body[fi - 1].span().end as usize) } else { None };
                // The comments that lead the statement sit after the node
                // before it (a statement, else a directive).
                let gap_start = previous_end
                    .or_else(|| program.directives.last().map(|d| d.span.end as usize))
                    .unwrap_or(0);
                let after = previous_end.map(|e| line_of(source, e)).unwrap_or(0);
                let at = comments
                    .iter()
                    .filter(|c| c.0 as usize >= gap_start && c.1 as usize <= first_start)
                    .filter(|c| line_of(source, c.0 as usize) > after)
                    .map(|c| c.0 as usize)
                    .fold(first_start, usize::min);
                unique.insert("placeholder".into(), (at, at, format!("{declaration}\n\n")));
            }
            None => {
                let at = source.len();
                unique.insert(
                    "placeholder".into(),
                    (at, at, format!("{}\n{declaration}\n", if source.ends_with('\n') { "" } else { "\n" })),
                );
            }
        }
    }

    let mut by_module: indexmap::IndexMap<String, Vec<String>> = indexmap::IndexMap::new();
    for (m, imported, local) in added.values() {
        by_module.entry(m.clone()).or_default().push(if local == imported { imported.clone() } else { format!("{imported} as {local}") });
    }
    let lines: Vec<String> = by_module.iter().map(|(m, n)| format!("import {{{}}} from '{m}';", n.join(", "))).collect();
    if !lines.is_empty() {
        let ia = insert_at.unwrap_or(0);
        unique.insert("insert".into(), (ia, ia, format!("{}\n", lines.join("\n"))));
    }
    let mut all: Vec<(usize, usize, String)> = unique.into_values().collect();
    all.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out = source.to_string();
    for (s, e, t) in all {
        out = format!("{}{}{}", &out[..s], t, &out[e..]);
    }
    (out, finish(icons, mapped, placeholder, kept, used_sets))
}

/// `iconLines(icons)`: the icon report as text lines, one per mapped,
/// placeholder, or kept icon, or one saying why nothing was mapped.
pub fn icon_lines(icons: Option<&Value>) -> Vec<String> {
    let Some(icons) = icons else { return Vec::new() };
    let status = vs(icons, "status").unwrap_or_default();
    if status != "selected" {
        if status == "none" {
            return Vec::new();
        }
        return vec![format!("icons: unchanged ({status}): {}", vs(icons, "reason").unwrap_or_default())];
    }
    let ordered = icons.get("order").is_some_and(|o| !o.is_null());
    let mut out = Vec::new();
    for m in arr(icons, "mapped") {
        let s = m.get("source").cloned().unwrap_or(Value::Null);
        let t = m.get("target").cloned().unwrap_or(Value::Null);
        let mut line = format!(
            "icons: mapped {} ({}) -> {} ({}) by {}",
            vs(&s, "export").unwrap_or_default(),
            vs(&s, "module").unwrap_or_default(),
            vs(&t, "export").unwrap_or_default(),
            vs(&t, "module").unwrap_or_default(),
            vs(m, "by").unwrap_or_default()
        );
        if ordered {
            line.push_str(&format!(" from {}/{}", vs(&t, "package").unwrap_or_default(), vs(&t, "set").unwrap_or_default()));
        }
        if let Some(v) = m.get("variant").filter(|v| v.is_object()) {
            line.push_str(&format!(
                "; {} look not in the set, drew {}",
                vs(v, "asked").unwrap_or_default(),
                vs(v, "used").unwrap_or_else(|| "its default look".into())
            ));
        }
        let d: Vec<String> = arr(m, "dropped").iter().filter_map(|x| x.as_str().map(String::from)).collect();
        if !d.is_empty() {
            line.push_str(&format!("; dropped {} (size comes from CSS)", d.join(", ")));
        }
        out.push(line);
    }
    for p in arr(icons, "placeholder") {
        let s = p.get("source").cloned().unwrap_or(Value::Null);
        let defs: Vec<String> = arr(p, "definitions").iter().filter_map(|x| x.as_str().map(String::from)).collect();
        let fixes: Vec<String> = arr(p, "fixes").iter().filter_map(|x| x.as_str().map(String::from)).collect();
        out.push(format!(
            "icons: placeholder {} ({}) -> {}: no set in your list has \"{}\", so the file draws a placeholder it declares. Fix: add a backup set that has it, `{}`; or, if you author your main set, map it there, `{}`.",
            vs(&s, "export").unwrap_or_default(),
            vs(&s, "module").unwrap_or_default(),
            p.get("target").and_then(|t| vs(t, "local")).unwrap_or_default(),
            defs.join("\", \""),
            fixes.get(1).cloned().unwrap_or_else(|| "undefined".into()),
            fixes.first().cloned().unwrap_or_else(|| "undefined".into()),
        ));
    }
    for k in arr(icons, "kept") {
        let mut line = format!("icons: kept {}", vs(k, "export").unwrap_or_default());
        if let Some(m) = vs(k, "module") {
            line.push_str(&format!(" ({m})"));
        }
        line.push_str(&format!(": {}", vs(k, "reason").unwrap_or_default()));
        if let Some(s) = k.get("suggestion").filter(|s| s.is_object()) {
            line.push_str(&format!("; likely match: {} ({})", vs(s, "export").unwrap_or_default(), vs(s, "module").unwrap_or_default()));
        }
        out.push(line);
    }
    out
}

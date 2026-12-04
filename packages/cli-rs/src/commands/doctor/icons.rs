//! Doctor's icon checks: the project's icon sets (`checkIconSets`), the
//! placeholder for a missing icon still in its own source
//! (`checkIconPlaceholders`, `findIconPlaceholders`, `placeholderUses`), and
//! icon imports that do not come from the set its list picks
//! (`checkIconImports`, `findIconImports`, `iconImportFindings`). Ports of
//! api/doctor/doctor.mjs, api/doctor/_adapter.mjs,
//! foundation/discovery/template-icons.mjs and
//! foundation/discovery/icon-imports.mjs.

use super::source_files::{list_project_source_files, ListOptions};
use super::{Check, Status};
use crate::commands::template::icons::{
    index_sets, is_astryx_module, match_icon, placeholder_declaration, placeholder_fixes, wrapped_icon, wraps_module, SourceIcon, PLACEHOLDER_NAME,
};
use crate::discovery::icon_set_discovery::{
    self as isd, icon_look_export, icon_use_command, split_specifier, DiscoveredIconSet, IconSetChoice, WithdrawnIconSet,
};
use crate::discovery::nodepath as np;
use crate::json::Value;
use std::collections::{HashMap, HashSet};

/// `project.iconSets()` where the icon feature gate is on.
#[derive(Debug, Clone)]
pub struct IconState {
    pub sets: Vec<DiscoveredIconSet>,
    pub withdrawn: Vec<WithdrawnIconSet>,
    pub choice: IconSetChoice,
}

impl IconState {
    pub fn read(p: &crate::discovery::project::Project) -> Self {
        let (sets, withdrawn, choice) = isd::project_icon_sets(p);
        IconState { sets, withdrawn, choice }
    }
}

/// `iconSetName(set, installed)`: by its name when no other installed set has
/// that name, else as `<package>/<set>`.
fn icon_set_name(set: &DiscoveredIconSet, installed: &[DiscoveredIconSet]) -> String {
    if installed.iter().filter(|each| each.name == set.name).count() > 1 {
        set.key()
    } else {
        set.name.clone()
    }
}

/// `unlistedIconSets(installed, main, backups, unlisted, variant)`: the
/// problem and the fix that adds the left-out sets as backups.
fn unlisted_icon_sets(
    installed: &[DiscoveredIconSet],
    main: &DiscoveredIconSet,
    backups: &[&DiscoveredIconSet],
    unlisted: &[&DiscoveredIconSet],
    variant: Option<&str>,
) -> (String, String) {
    let left: Vec<String> = unlisted.iter().map(|s| icon_set_name(s, installed)).collect();
    let them = if left.len() == 1 { "it" } else { "them" };
    let mut all: Vec<String> = backups.iter().map(|s| icon_set_name(s, installed)).collect();
    all.extend(left.iter().cloned());
    let command = icon_use_command(&icon_set_name(main, installed), &all, variant);
    (
        format!("{} icon sets are installed and {} {} not in your list", installed.len(), left.join(", "), if left.len() == 1 { "is" } else { "are" }),
        format!("Add {them} as backup with `{command}`, or uninstall {them}."),
    )
}

/// `iconUseCommandOf(choice, variant)`.
fn icon_use_command_of(state: &IconState, variant: Option<&str>) -> String {
    let choice = &state.choice;
    let main = choice.configured.clone().or_else(|| choice.set.map(|i| state.sets[i].name.clone())).unwrap_or_default();
    icon_use_command(&main, &choice.backups.iter().map(|b| b.selector.clone()).collect::<Vec<_>>(), variant)
}

/// `checkIconSets(ctx)`.
pub fn check_icon_sets(state: Option<&IconState>) -> Option<Check> {
    let state = state?;
    let (id, label) = ("icon-sets", "Icon sets");
    let choice = &state.choice;
    let mut list: Vec<(&str, String)> = Vec::new();
    if choice.configured.is_some() {
        list.push((choice.status, choice.reason.clone()));
        list.extend(choice.backups.iter().map(|b| (b.status, b.reason.clone())));
    }
    let with = |status: &str| list.iter().filter(|(s, _)| *s == status).map(|(_, r)| r.clone()).collect::<Vec<_>>();
    let missing = with("missing");
    if !missing.is_empty() {
        return Some(Check::new(id, label, Status::Fail, missing.join(" | ")).fix("Install the package that ships the set, or remove it from experimental.iconSet in astryx.config (`astryx experimental icon --list` names the installed sets)."));
    }
    let gone = with("withdrawn");
    if !gone.is_empty() {
        return Some(Check::new(id, label, Status::Fail, gone.join(" | ")).fix("Run `astryx integration check` in the package that ships the set, or install the module its data names; or remove it from experimental.iconSet in astryx.config (`astryx experimental icon --list` names the valid installed sets)."));
    }
    let shared = with("ambiguous");
    if !shared.is_empty() {
        return Some(Check::new(id, label, Status::Fail, shared.join(" | ")).fix("Write each name in experimental.iconSet as \"<package>/<set>\" (`astryx experimental icon --list` names them)."));
    }
    // The look a project picks is one of its main set's variants.
    if let (Some(main), Some(variant)) = (choice.set.map(|i| &state.sets[i]), choice.variant.as_deref()) {
        let declared: Vec<String> = main.data.get("variants").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        if !declared.iter().any(|d| d == variant) {
            let shown = choice.configured.clone().unwrap_or_else(|| main.name.clone());
            return Some(if declared.is_empty() {
                Check::new(id, label, Status::Fail, format!("experimental.iconVariant names \"{variant}\", but the main set {shown} declares no variants: it draws one look."))
                    .fix(format!("Remove experimental.iconVariant: run `{}`.", icon_use_command_of(state, None)))
            } else {
                Check::new(id, label, Status::Fail, format!("experimental.iconVariant names \"{variant}\", but the main set {shown} declares no such variant. Its variants: {}.", declared.join(", ")))
                    .fix(format!("Pick one of its variants: `{}`.", icon_use_command_of(state, Some("<variant>"))))
            });
        }
    }
    let unlisted: Vec<&DiscoveredIconSet> = (0..state.sets.len()).filter(|i| !choice.order.contains(i)).map(|i| &state.sets[i]).collect();
    if state.sets.len() > 1 && !unlisted.is_empty() && !choice.order.is_empty() {
        let main = &state.sets[choice.order[0]];
        let backups: Vec<&DiscoveredIconSet> = choice.order[1..].iter().map(|&i| &state.sets[i]).collect();
        let (problem, fix) = unlisted_icon_sets(&state.sets, main, &backups, &unlisted, choice.variant.as_deref());
        return Some(Check::new(id, label, Status::Fail, format!("{problem} (experimental.iconSet), so which set a copied template uses is not decided.")).fix(fix));
    }
    if !state.withdrawn.is_empty() {
        return Some(
            Check::new(id, label, Status::Warn, state.withdrawn.iter().map(|w| w.reason.clone()).collect::<Vec<_>>().join(" | "))
                .fix("Run `astryx integration check` in the package that ships the set, or install its module."),
        );
    }
    // A `map` key that names a replaced definition still maps its successor.
    let renamed: Vec<String> = state
        .sets
        .iter()
        .flat_map(|set| set.replaced_keys.iter().map(move |(key, definition)| format!("{}/{} maps \"{key}\", which \"{definition}\" replaced", set.package, set.name)))
        .collect();
    if !renamed.is_empty() {
        return Some(
            Check::new(id, label, Status::Warn, format!("{}. Each entry maps the meaning that replaced it.", renamed.join(" | ")))
                .fix("In the package that ships the set, rename each map key to the meaning that replaced it (any `astryx experimental icon map` run there writes it), or install a release of the package that has."),
        );
    }
    let n = state.sets.len();
    Some(Check::new(
        id,
        label,
        Status::Pass,
        format!(
            "{n} icon set{} installed. {}{}",
            if n == 1 { "" } else { "s" },
            choice.reason,
            choice.variant.as_ref().map(|v| format!(" Each icon draws its \"{v}\" look where its set has one.")).unwrap_or_default()
        ),
    ))
}

/// `placeholderMainSet(iconSets)`: the main set the placeholder fixes name.
pub fn placeholder_main_set(state: Option<&IconState>) -> Option<String> {
    let state = state?;
    state.choice.configured.clone().or_else(|| state.choice.set.map(|i| state.sets[i].name.clone()))
}

/* ── placeholders ── */

/// `placeholderMeanings(comment)`: the meanings a placeholder use's comment
/// names; None for a comment that is not one.
pub fn placeholder_meanings(comment: &str) -> Option<Vec<String>> {
    let t = comment.trim_matches(crate::discovery::paths::js_ws);
    let m = crate::doctor_re!(r"^(?:\/\*)?\s*missing icon:\s*([^*]*?)\s*(?:\*\/)?$", "u").find(t)?;
    Some(t[m.group(1).unwrap()].split(',').map(|e| e.trim_matches(crate::discovery::paths::js_ws).to_string()).filter(|e| !e.is_empty()).collect())
}

fn parse_tsx<R>(source: &str, f: impl FnOnce(&oxc::ast::ast::Program<'_>) -> R) -> Option<R> {
    use oxc::allocator::Allocator;
    use oxc::parser::Parser;
    use oxc::span::SourceType;
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, source, SourceType::tsx()).parse();
    if ret.fatal_error || !ret.diagnostics.is_empty() {
        return None;
    }
    Some(f(&ret.program))
}

/// `declarationShape(node)` over ESTree JSON: the tree without positions,
/// comments, quote style, whitespace-only JSX text, or its own name.
fn declaration_shape(node: &Value, name: &str) -> Value {
    match node {
        Value::Object(m) => {
            let mut out = crate::json::Map::new();
            for (k, v) in m {
                if matches!(k.as_str(), "start" | "end" | "range" | "loc" | "raw" | "extra" | "leadingComments" | "trailingComments" | "innerComments") {
                    continue;
                }
                if k == "id" && v.get("name").and_then(|n| n.as_str()) == Some(name) {
                    out.insert(k.clone(), Value::String("<name>".into()));
                    continue;
                }
                if k == "children" {
                    if let Value::Array(a) = v {
                        let kept: Vec<Value> = a
                            .iter()
                            .filter(|c| !(c.get("type").and_then(|t| t.as_str()) == Some("JSXText") && c.get("value").and_then(|t| t.as_str()).map(|t| t.trim().is_empty()).unwrap_or(false)))
                            .map(|c| declaration_shape(c, name))
                            .collect();
                        out.insert(k.clone(), Value::Array(kept));
                        continue;
                    }
                }
                out.insert(k.clone(), declaration_shape(v, name));
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(|v| declaration_shape(v, name)).collect()),
        other => other.clone(),
    }
}

/// The top-level statements of a module as ESTree JSON.
fn estree_body(source: &str) -> Option<Vec<Value>> {
    use oxc::allocator::Allocator;
    use oxc::parser::Parser;
    use oxc::span::SourceType;
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, source, SourceType::tsx()).parse();
    if ret.fatal_error || !ret.diagnostics.is_empty() {
        return None;
    }
    let json: Value = serde_json::from_str(&ret.program.to_estree_json(true, false)).ok()?;
    json.get("body").and_then(|b| b.as_array()).cloned()
}

/// `placeholderDeclared(statement)`: the name a top-level statement declares
/// the placeholder component under, exactly as the CLI writes it.
fn placeholder_declared(statement: &Value) -> Option<String> {
    thread_local! {
        static SHAPE: Value = estree_body(&placeholder_declaration(PLACEHOLDER_NAME))
            .and_then(|b| b.into_iter().next())
            .map(|d| declaration_shape(&d, PLACEHOLDER_NAME))
            .unwrap_or(Value::Null);
    }
    let node = if statement.get("type").and_then(|t| t.as_str()) == Some("ExportNamedDeclaration") { statement.get("declaration")? } else { statement };
    if node.get("type").and_then(|t| t.as_str()) != Some("FunctionDeclaration") {
        return None;
    }
    let name = node.get("id")?.get("name")?.as_str()?.to_string();
    SHAPE.with(|shape| (declaration_shape(node, &name) == *shape).then_some(name))
}

/// `placeholderUses(source)`: each use of the placeholder component, with
/// the name it is declared under and the meanings its comment names. None
/// when the source does not parse.
pub fn placeholder_uses(source: &str) -> Option<Vec<(String, Option<Vec<String>>)>> {
    let body = estree_body(source)?;
    let names: HashSet<String> = body.iter().filter_map(placeholder_declared).collect();
    if names.is_empty() {
        return Some(Vec::new());
    }
    use oxc::ast::ast::*;
    use oxc_ast_visit::{walk, Visit};
    struct V<'n> {
        names: &'n HashSet<String>,
        /// (name, end offset) of each use, in source order.
        uses: Vec<(String, u32)>,
        in_closing: bool,
        declared_ids: Vec<(u32, u32)>,
    }
    impl<'a, 'n> Visit<'a> for V<'n> {
        fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
            if !self.in_closing && self.names.contains(it.name.as_str()) {
                self.uses.push((it.name.to_string(), it.span.end));
            }
        }
        fn visit_binding_identifier(&mut self, it: &BindingIdentifier<'a>) {
            if self.names.contains(it.name.as_str()) && !self.declared_ids.contains(&(it.span.start, it.span.end)) {
                self.uses.push((it.name.to_string(), it.span.end));
            }
        }
        fn visit_label_identifier(&mut self, it: &LabelIdentifier<'a>) {
            if self.names.contains(it.name.as_str()) {
                self.uses.push((it.name.to_string(), it.span.end));
            }
        }
        fn visit_import_declaration(&mut self, _it: &ImportDeclaration<'a>) {}
        fn visit_export_specifier(&mut self, it: &ExportSpecifier<'a>) {
            walk::walk_export_specifier(self, it);
            if let ModuleExportName::IdentifierName(n) = &it.exported {
                if self.names.contains(n.name.as_str()) {
                    self.uses.push((n.name.to_string(), n.span.end));
                }
            }
        }
        fn visit_jsx_closing_element(&mut self, it: &JSXClosingElement<'a>) {
            self.in_closing = true;
            walk::walk_jsx_closing_element(self, it);
            self.in_closing = false;
        }
    }
    parse_tsx(source, |program| {
        let mut declared_ids = Vec::new();
        for stmt in &program.body {
            let func = match stmt {
                Statement::ExportDeclaration(e) => match &e.declaration {
                    Declaration::FunctionDeclaration(f) => Some(f),
                    _ => None,
                },
                _ => match stmt.as_declaration() {
                    Some(Declaration::FunctionDeclaration(f)) => Some(f),
                    _ => None,
                },
            };
            if let Some(id) = func.and_then(|f| f.id.as_ref()) {
                if names.contains(id.name.as_str()) {
                    declared_ids.push((id.span.start, id.span.end));
                }
            }
        }
        let mut v = V { names: &names, uses: Vec::new(), in_closing: false, declared_ids };
        v.visit_program(program);
        let mut uses = v.uses;
        uses.sort_by_key(|u| u.1);
        let comments: Vec<(u32, u32)> = program.comments.iter().map(|c| (c.span.start, c.span.end)).collect();
        uses.into_iter()
            .map(|(local, end)| {
                let note = comments.iter().find(|(start, _)| *start >= end && source[end as usize..*start as usize].trim().is_empty());
                (local, note.and_then(|(s, e)| placeholder_meanings(&source[*s as usize..*e as usize])))
            })
            .collect()
    })
}

/// A placeholder found in one file (`findIconPlaceholders`).
pub struct PlaceholderFile {
    pub file: String,
    pub local: String,
    pub meanings: Option<Vec<String>>,
    pub uses: usize,
}

/// `findIconPlaceholders(projectDir)`.
pub fn find_icon_placeholders(project_dir: &str) -> Vec<PlaceholderFile> {
    let mut found = Vec::new();
    for file in list_project_source_files(project_dir, "", ListOptions::default()) {
        let Some(source) = np::read_text(&file) else { continue };
        // Only a file with the placeholder's dash pattern is parsed.
        if !source.contains("3 2.33") {
            continue;
        }
        let Some(uses) = placeholder_uses(&source) else { continue };
        if uses.is_empty() {
            continue;
        }
        let mut meanings: Vec<String> = uses.iter().flat_map(|u| u.1.clone().unwrap_or_default()).collect();
        meanings.sort();
        meanings.dedup();
        found.push(PlaceholderFile {
            file: np::relative(project_dir, &file),
            local: uses[0].0.clone(),
            meanings: (!meanings.is_empty()).then_some(meanings),
            uses: uses.len(),
        });
    }
    found.sort_by(|a, b| super::util::compare_text(&a.file, &b.file));
    found
}

/// `checkIconPlaceholders(ctx)`.
pub fn check_icon_placeholders(state: Option<&IconState>, found: Option<&[PlaceholderFile]>) -> Option<Check> {
    let main = placeholder_main_set(state)?;
    let state = state?;
    let found = found?;
    let (id, label) = ("icon-placeholders", "Placeholder icons");
    if found.is_empty() {
        return Some(Check::new(id, label, Status::Pass, "No copied code uses the placeholder for a missing icon."));
    }
    let mut meanings: Vec<String> = found.iter().flat_map(|f| f.meanings.clone().unwrap_or_default()).collect();
    meanings.sort();
    meanings.dedup();
    let where_ = found
        .iter()
        .map(|f| format!("{} ({})", f.file, f.meanings.as_ref().map(|m| m.join(", ")).unwrap_or_else(|| "meaning not recorded".into())))
        .collect::<Vec<_>>()
        .join(", ");
    let uses: usize = found.iter().map(|f| f.uses).sum();
    let fixes = placeholder_fixes(&meanings, &main, &state.choice.backups.iter().map(|b| b.selector.clone()).collect::<Vec<_>>(), state.choice.variant.as_deref());
    Some(
        Check::new(
            id,
            label,
            Status::Warn,
            format!(
                "{uses} placeholder icon{} in copied code: no set in your list has {}. {where_}.",
                if uses == 1 { "" } else { "s" },
                if meanings.is_empty() { "these icons".to_string() } else { format!("\"{}\"", meanings.join("\", \"")) }
            ),
        )
        .fix(format!(
            "Add a backup set that has each meaning (`astryx discover --type icon-set` lists sets and the meanings they map): `{}`; or, if you author your main set, map it there: `{}`. Then copy the template again, or replace each use of the placeholder (`{}`) with the icon `astryx experimental icon <meaning>` prints, and delete its declaration. A built-in meaning (`astryx experimental icon --definitions` marks them) also renders from the theme by name: `<Icon icon=\"<name>\" />`. Otherwise, use your own icon component (`astryx docs icons custom-icons`).",
            fixes[1], fixes[0], found[0].local
        )),
    )
}

/* ── icon imports ── */

/// One icon import that does not match the project's sets.
#[derive(Clone)]
pub struct IconImportFinding {
    pub line: usize,
    pub module: String,
    pub export: String,
    /// `unresolved`, `unlisted` or `earlier`.
    pub why: &'static str,
    pub set: Option<String>,
    pub definitions: Vec<String>,
    /// (set, module, export).
    pub replacement: Option<(String, String, String)>,
}

/// `isPackageModule(module)`.
fn is_package_module(module: &str) -> bool {
    !(module.starts_with('.') || module.starts_with('/') || module.starts_with("node:"))
}

/// `packageReads(ast)`: each value import or re-export of a package that is
/// not Astryx's, with the names it reads.
fn package_reads(source: &str) -> Option<Vec<(usize, String, Vec<(String, bool)>)>> {
    use oxc::ast::ast::*;
    parse_tsx(source, |program| {
        let mut reads = Vec::new();
        for node in &program.body {
            let (module, names, start) = match node {
                Statement::ImportDeclaration(d) => {
                    if d.import_kind.is_type() {
                        continue;
                    }
                    let names: Vec<(String, bool)> = d
                        .specifiers
                        .as_ref()
                        .map(|specs| {
                            specs
                                .iter()
                                .filter_map(|s| match s {
                                    ImportDeclarationSpecifier::ImportSpecifier(sp) if !sp.import_kind.is_type() => Some((sp.imported.name().to_string(), true)),
                                    ImportDeclarationSpecifier::ImportDefaultSpecifier(_) => Some(("default".to_string(), false)),
                                    _ => None,
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    (d.source.value.display().to_string(), names, d.span.start)
                }
                Statement::ExportFromDeclaration(d) => {
                    if d.export_kind.is_type() {
                        continue;
                    }
                    let names: Vec<(String, bool)> =
                        d.specifiers.iter().filter(|s| !s.export_kind.is_type()).map(|s| (s.local.name().to_string(), true)).collect();
                    (d.source.value.display().to_string(), names, d.span.start)
                }
                _ => continue,
            };
            if !is_package_module(&module) || is_astryx_module(&module) || names.is_empty() {
                continue;
            }
            let line = source[..start as usize].matches('\n').count() + 1;
            reads.push((line, module, names));
        }
        reads
    })
}

/// `iconImportFindings(source, iconSets, broken, wrappedRead)`. None when the
/// source does not parse.
pub fn icon_import_findings(
    source: &str,
    state: &IconState,
    broken: &dyn Fn(&str) -> bool,
    wrapped_read: &mut HashMap<usize, HashMap<String, String>>,
) -> Option<Vec<IconImportFinding>> {
    let choice = &state.choice;
    let sets = &state.sets;
    let main = choice.set;
    let order: Vec<usize> = match main {
        Some(_) if !choice.order.is_empty() => choice.order.clone(),
        Some(m) => vec![m],
        None => Vec::new(),
    };
    let reads = package_reads(source)?;
    let index = index_sets(sets);
    let astryx: HashSet<String> = crate::discovery::icon_definition_discovery::astryx_definitions_by_name().into_iter().map(|(n, _)| n).collect();
    let mut findings = Vec::new();
    for (line, module, names) in reads {
        let wrapper = (0..sets.len()).find(|&i| wraps_module(&sets[i], &module));
        let from_set = names.iter().any(|(n, _)| index.contains_key(&format!("{module}\0{n}")));
        if !from_set && wrapper.is_none() {
            let icon_named = names.iter().all(|(n, named)| *named && crate::doctor_re!(r"^[A-Z][A-Za-z0-9]*Icon$", "u").find(n).is_some());
            if icon_named && crate::discovery::integrations::is_package_name(&split_specifier(&module).0) && broken(&module) {
                for (n, _) in &names {
                    findings.push(IconImportFinding { line, module: module.clone(), export: n.clone(), why: "unresolved", set: None, definitions: vec![], replacement: None });
                }
            }
            continue;
        }
        // Which set an icon should come from is decided only by a main set.
        let Some(main) = main else { continue };
        for (imported, _) in &names {
            let indexed = index.get(&format!("{module}\0{imported}")).cloned();
            let mut set = indexed.as_ref().and_then(|r| r.set);
            let mut record: Option<SourceIcon> = indexed;
            if record.is_none() {
                if let Some(w) = wrapper {
                    // The main set's own library is the icon the project chose.
                    if w == main {
                        continue;
                    }
                    set = Some(w);
                    record = wrapped_icon(&sets[w], w, &module, imported, wrapped_read).map(|icon| {
                        let id = icon.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        SourceIcon {
                            set_name: Some(sets[w].name.clone()),
                            set: Some(w),
                            export: icon.get("export").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                            definitions: isd::definitions_by_icon(&sets[w].data)
                                .into_iter()
                                .find(|(i, _)| *i == id)
                                .map(|(_, l)| l.into_iter().filter(|n| astryx.contains(n)).collect())
                                .unwrap_or_default(),
                            id,
                            variant: None,
                        }
                    });
                }
            }
            let Some(set) = set else { continue };
            if set == main {
                continue;
            }
            let listed = order.iter().position(|&i| i == set);
            // A set later in the list supplies only what the sets before it lack.
            let earlier: &[usize] = match listed {
                Some(at) => &order[..at],
                None => &order,
            };
            let mut replacement = None;
            if let Some(rec) = &record {
                for &target in earlier {
                    if let Some((icon, _)) = match_icon(rec, &sets[target]) {
                        let (m, e) = icon_look_export(icon, &sets[target], choice.variant.as_deref().or(rec.variant.as_deref()));
                        replacement = Some((sets[target].key(), m, e));
                        break;
                    }
                }
            }
            if listed.is_some() && replacement.is_none() {
                continue;
            }
            findings.push(IconImportFinding {
                line,
                module: module.clone(),
                export: imported.clone(),
                why: if listed.is_none() { "unlisted" } else { "earlier" },
                set: Some(sets[set].key()),
                definitions: record.map(|r| r.definitions).unwrap_or_default(),
                replacement,
            });
        }
    }
    Some(findings)
}

/// `declaredPackages(projectDir, {ownName: true})`.
fn declared_packages(project_dir: &str) -> HashSet<String> {
    let pkg = np::read_json(&np::join2(project_dir, "package.json")).unwrap_or(Value::Null);
    let mut out: HashSet<String> = ["dependencies", "devDependencies", "peerDependencies", "optionalDependencies"]
        .iter()
        .filter_map(|f| pkg.get(*f).and_then(|v| v.as_object()))
        .flat_map(|m| m.keys().cloned())
        .collect();
    if let Some(name) = pkg.get("name").and_then(|v| v.as_str()) {
        out.insert(name.to_string());
    }
    out
}

/// `findIconImports(projectDir, iconSets)`: each file's findings.
pub fn find_icon_imports(project_dir: &str, state: &IconState) -> Vec<(String, Vec<IconImportFinding>)> {
    let declared = declared_packages(project_dir);
    // Only a file that names a set's module, a wrapped library, or an
    // icon-named export is parsed.
    let mut needles: Vec<String> = Vec::new();
    for set in &state.sets {
        let mut add = |s: Option<&str>| {
            if let Some(s) = s {
                if !needles.iter().any(|n| n == s) {
                    needles.push(s.to_string());
                }
            }
        };
        add(set.data.get("module").and_then(|v| v.as_str()));
        for icon in set.data.get("icons").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]) {
            add(icon.get("module").and_then(|v| v.as_str()));
        }
        add(set.data.get("source").and_then(|s| s.get("package")).and_then(|v| v.as_str()));
    }
    let mut wrapped_read = HashMap::new();
    let mut found = Vec::new();
    for file in list_project_source_files(project_dir, "", ListOptions::default()) {
        let Some(source) = np::read_text(&file) else { continue };
        if crate::doctor_re!(r"Icon\b", "u").find(&source).is_none() && !needles.iter().any(|n| source.contains(n.as_str())) {
            continue;
        }
        let from_dir = np::dirname(&file);
        let broken = |module: &str| {
            !declared.contains(&split_specifier(module).0)
                && isd::resolve_icon_module(module, &from_dir, None, None).is_none()
                && !super::ts_paths::project_maps_import(module, &file)
        };
        let Some(imports) = icon_import_findings(&source, state, &broken, &mut wrapped_read) else { continue };
        if imports.is_empty() {
            continue;
        }
        found.push((np::relative(project_dir, &file), imports));
    }
    found.sort_by(|a, b| super::util::compare_text(&a.0, &b.0));
    found
}

/// `checkIconImports(ctx)`.
pub fn check_icon_imports(state: Option<&IconState>, found: Option<&[(String, Vec<IconImportFinding>)]>) -> Option<Check> {
    let state = state?;
    let choice = &state.choice;
    let main = choice.configured.clone().or_else(|| choice.set.map(|i| state.sets[i].name.clone()))?;
    let found = found?;
    let (id, label) = ("icon-imports", "Icon imports");
    if found.is_empty() {
        return Some(Check::new(id, label, Status::Pass, "Every icon import in your code comes from the set your list picks for it."));
    }
    let rows = |unresolved: bool| -> Vec<(String, IconImportFinding)> {
        found.iter().flat_map(|(file, imports)| imports.iter().filter(move |i| (i.why == "unresolved") == unresolved).map(move |i| (file.clone(), i.clone()))).collect()
    };
    let missing = rows(true);
    let other = rows(false);
    let by_file = |rows: &[(String, IconImportFinding)]| -> String {
        let mut files: Vec<(String, Vec<(String, Vec<String>)>)> = Vec::new();
        for (file, row) in rows {
            let group = match &row.replacement {
                Some((_, m, _)) => format!("{} \u{2192} {m}", row.module),
                None => row.module.clone(),
            };
            let name = match &row.replacement {
                Some((_, _, e)) => format!("{} \u{2192} {e}", row.export),
                None if row.why == "unresolved" => row.export.clone(),
                None => format!(
                    "{} ({})",
                    row.export,
                    if row.definitions.is_empty() { "its set maps it to no Astryx meaning".to_string() } else { format!("no set in your list has \"{}\"", row.definitions.join("\", \"")) }
                ),
            };
            let at = match files.iter().position(|(f, _)| f == file) {
                Some(i) => i,
                None => {
                    files.push((file.clone(), Vec::new()));
                    files.len() - 1
                }
            };
            let groups = &mut files[at].1;
            let g = match groups.iter().position(|(g, _)| *g == group) {
                Some(i) => i,
                None => {
                    groups.push((group, Vec::new()));
                    groups.len() - 1
                }
            };
            if !groups[g].1.contains(&name) {
                groups[g].1.push(name);
            }
        }
        files
            .iter()
            .map(|(file, groups)| format!("{file} ({})", groups.iter().map(|(g, n)| format!("{g}: {}", n.join(", "))).collect::<Vec<_>>().join("; ")))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    let file_count = |rows: &[(String, IconImportFinding)]| rows.iter().map(|r| r.0.as_str()).collect::<HashSet<_>>().len();
    let mut parts = Vec::new();
    if !missing.is_empty() {
        parts.push(format!(
            "{} in {} name a package that is not installed, so the build fails: {}.",
            count(missing.len(), "icon import"),
            count(file_count(&missing), "file"),
            by_file(&missing)
        ));
    }
    if !other.is_empty() {
        let mut sets: Vec<String> = Vec::new();
        for (_, r) in &other {
            if let Some(s) = &r.set {
                if !sets.contains(s) {
                    sets.push(s.clone());
                }
            }
        }
        parts.push(format!(
            "{} in {} come from {}, not the set your list (experimental.iconSet) picks for that meaning: {}.",
            count(other.len(), "icon import"),
            count(file_count(&other), "file"),
            sets.join(", "),
            by_file(&other)
        ));
    }
    let mut fixes = Vec::new();
    if !missing.is_empty() {
        fixes.push("Replace each import of a package that is not installed with the icon `astryx experimental icon <meaning>` prints; or install that package again, and doctor names the icon of your list that draws the same meaning.".to_string());
    }
    if !other.is_empty() {
        let mut backups: Vec<String> = choice.backups.iter().map(|b| b.selector.clone()).collect();
        backups.push("<set>".into());
        fixes.push(format!(
            "Import each icon named after \u{2192} from the module named after \u{2192}. An icon with no \u{2192} needs a set in your list that has its meaning, or your own choice of icon: `{}`.",
            icon_use_command(&main, &backups, choice.variant.as_deref())
        ));
    }
    Some(Check::new(id, label, if missing.is_empty() { Status::Warn } else { Status::Fail }, parts.join(" ")).fix(fixes.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each use of the placeholder the CLI writes is found, with the meanings
    /// its comment names; a declaration someone edited is not the placeholder.
    #[test]
    fn finds_placeholder_uses() {
        let declaration = placeholder_declaration("Gap");
        let source = format!("export const a = <Gap /* missing icon: calendar, clock */ />;\nexport const b = <Gap></Gap>;\n\n{declaration}\n");
        let uses = placeholder_uses(&source).unwrap();
        assert_eq!(uses, vec![("Gap".to_string(), Some(vec!["calendar".to_string(), "clock".to_string()])), ("Gap".to_string(), None)]);
        let edited = source.replace("strokeWidth={1.5}", "strokeWidth={2}");
        assert!(placeholder_uses(&edited).unwrap().is_empty());
        assert!(placeholder_uses("export const = ;").is_none());
    }
}

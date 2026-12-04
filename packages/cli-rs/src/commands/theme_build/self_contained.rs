//! `api/theme/build/self-contained.mjs`: the built module's carried imports
//! (an icon registry, a slot value) as a bundler and plain Node load them.
//! A relative import of a plain JavaScript module names its file with its
//! extension.

use super::icon_imports::IconImports;
use super::nodepath;

/// The extensions a local import may leave out, as a bundler resolves them.
const LOCAL_EXTENSIONS: [&str; 9] = [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".json"];

fn is_relative(s: &str) -> bool {
    s.starts_with("./") || s.starts_with("../")
}

fn is_plain_source(file: &str) -> bool {
    let l = file.to_ascii_lowercase();
    l.ends_with(".js") || l.ends_with(".mjs") || l.ends_with(".cjs")
}

/// `localFile(files, specifier, fromFile)`: the file a local import names,
/// as an app's bundler resolves it; None for a package, a missing file or a
/// file in node_modules.
fn local_file(specifier: &str, from_file: &str) -> Option<String> {
    if !is_relative(specifier) {
        return None;
    }
    let written = match specifier.find(['?', '#']) {
        Some(i) => &specifier[..i],
        None => specifier,
    };
    let base = nodepath::resolve(&nodepath::dirname(from_file), &[written]);
    let mut candidates = vec![base.clone()];
    let ext = nodepath::extname(&base);
    let typed: &[&str] = match ext.as_str() {
        ".js" => &[".ts", ".tsx"],
        ".jsx" => &[".tsx", ".ts"],
        ".mjs" => &[".mts"],
        ".cjs" => &[".cts"],
        _ => &[],
    };
    for t in typed {
        candidates.push(format!("{}{t}", &base[..base.len() - ext.len()]));
    }
    candidates.extend(LOCAL_EXTENSIONS.iter().map(|e| format!("{base}{e}")));
    let pj = nodepath::join(&[&base, "package.json"]);
    if std::path::Path::new(&pj).is_file() {
        if let Some(pkg) = std::fs::read_to_string(&pj).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
            for field in ["module", "main"] {
                let Some(f) = pkg.get(field).and_then(|v| v.as_str()) else { continue };
                let entry = nodepath::resolve(&base, &[f]);
                candidates.push(entry.clone());
                candidates.extend(LOCAL_EXTENSIONS.iter().map(|e| format!("{entry}{e}")));
            }
        }
    }
    candidates.extend(LOCAL_EXTENSIONS.iter().map(|e| nodepath::join(&[&base, &format!("index{e}")])));
    let found = candidates.into_iter().find(|c| std::path::Path::new(c).is_file())?;
    (!found.split('/').any(|p| p == "node_modules")).then_some(found)
}

/// `importOf(fromDir, file)`.
fn import_of(from_dir: &str, file: &str) -> String {
    let rel = nodepath::relative(from_dir, from_dir, file);
    if is_relative(&rel) {
        rel
    } else {
        format!("./{rel}")
    }
}

fn is_compiled_source(file: &str) -> bool {
    let l = file.to_ascii_lowercase();
    [".ts", ".tsx", ".mts", ".cts", ".jsx"].iter().any(|e| l.ends_with(e))
}

/// `codeImportsOf(source, file)`: the relative specifiers the module's code
/// imports (type-only imports left out).
fn code_imports_of(source: &str, file: &str) -> Vec<String> {
    super::stylesheets::module_imports(source, file).unwrap_or_default().into_iter().filter(|(spec, type_only)| !type_only && is_relative(spec)).map(|(s, _)| s).collect()
}

/// `commonFolder(dirs)`.
fn common_folder(dirs: &[String]) -> String {
    let mut common = nodepath::resolve(&dirs[0], &[]);
    for dir in &dirs[1..] {
        let resolved = nodepath::resolve(dir, &[]);
        loop {
            let prefix = if common.ends_with('/') { common.clone() } else { format!("{common}/") };
            if resolved == common || resolved.starts_with(&prefix) {
                break;
            }
            let up = nodepath::dirname(&common);
            if up == common {
                break;
            }
            common = up;
        }
    }
    common
}

/// One import a built module carries: (import path, imported, local).
pub type Binding = (String, String, String);

/// A compiled local module to write.
pub struct ModuleWrite {
    pub dest: String,
    pub content: String,
    pub source: String,
}

/// What `selfContainedImports` plans.
pub struct Plan {
    /// Each entry's bindings, and the imports renamed (as written → now).
    pub entries: Vec<(Vec<Binding>, Vec<(String, String)>)>,
    pub writes: Vec<ModuleWrite>,
    /// Modules left uncompiled: (source, dest) where a file of the user's
    /// own holds the compiled path.
    pub kept: Vec<(String, String)>,
}

/// `selfContainedImports(entries, options)`: every TypeScript or JSX module
/// the entries' bindings reach, compiled to `modules_dir` (as Babel compiles
/// it), with each local import naming the file it loads.
pub fn self_contained_imports(entries: &[(String, Vec<Binding>)], out_dir: &str, modules_dir: &str, header: &dyn Fn(&str) -> String, keep: &dyn Fn(&Binding) -> bool) -> Result<Plan, String> {
    let marker = super::source::GENERATED_MARKER;
    let mut graph: Vec<(String, String, Vec<(String, String)>)> = Vec::new();
    fn visit(file: &str, graph: &mut Vec<(String, String, Vec<(String, String)>)>) {
        if graph.iter().any(|(f, _, _)| f == file) {
            return;
        }
        let Ok(source) = std::fs::read_to_string(file) else { return };
        let idx = graph.len();
        graph.push((file.to_string(), source.clone(), Vec::new()));
        for value in code_imports_of(&source, file) {
            let Some(target) = local_file(&value, file) else { continue };
            graph[idx].2.push((value.clone(), target.clone()));
            if is_compiled_source(&target) {
                visit(&target, graph);
            }
        }
    }
    for (source_file, bindings) in entries {
        for b in bindings {
            if keep(b) {
                continue;
            }
            if let Some(target) = local_file(&b.0, source_file) {
                if is_compiled_source(&target) {
                    visit(&target, &mut graph);
                }
            }
        }
    }
    let mut dirs: Vec<String> = entries.iter().map(|(f, _)| nodepath::dirname(f)).collect();
    dirs.extend(graph.iter().map(|(f, _, _)| nodepath::dirname(f)));
    let root = common_folder(&dirs);
    let mut dest_of: Vec<(String, String)> = Vec::new();
    let mut kept = Vec::new();
    for (file, _, _) in &graph {
        let dest = nodepath::join(&[modules_dir, &format!("{}.js", nodepath::relative(&root, &root, file))]);
        let holds_other = std::fs::read_to_string(&dest).ok().map_or(false, |t| {
            let head = String::from_utf16_lossy(&t.encode_utf16().take(400).collect::<Vec<u16>>());
            !head.contains(marker)
        });
        if holds_other {
            kept.push((file.clone(), dest));
        } else {
            dest_of.push((file.clone(), dest));
        }
    }
    let dest_for = |f: &str| dest_of.iter().find(|(s, _)| s == f).map(|(_, d)| d.clone());
    let mut writes = Vec::new();
    for (file, source, imports) in &graph {
        let Some(dest) = dest_for(file) else { continue };
        let mut rewrite: Vec<(String, String)> = Vec::new();
        for (value, target) in imports {
            let to = if is_compiled_source(target) { dest_for(target) } else { Some(target.clone()) };
            if let Some(to) = to {
                let r = import_of(&nodepath::dirname(&dest), &to);
                match rewrite.iter_mut().find(|(v, _)| v == value) {
                    Some(slot) => slot.1 = r,
                    None => rewrite.push((value.clone(), r)),
                }
            }
        }
        let js = crate::js::babel_print::compile(source, file, &rewrite)?;
        writes.push(ModuleWrite { dest: dest.clone(), content: format!("{}{js}\n", header(file)), source: file.clone() });
    }
    let mut out_entries = Vec::new();
    for (source_file, bindings) in entries {
        let source_dir = nodepath::dirname(source_file);
        let mut renamed: Vec<(String, String)> = Vec::new();
        let mut out = Vec::new();
        for b in bindings {
            if keep(b) {
                out.push(b.clone());
                continue;
            }
            let Some(target) = local_file(&b.0, source_file) else {
                out.push(b.clone());
                continue;
            };
            if is_plain_source(&target) {
                if nodepath::resolve(&source_dir, &[&b.0]) == target {
                    out.push(b.clone());
                    continue;
                }
                let p = import_of(&source_dir, &target);
                renamed.push((b.0.clone(), p.clone()));
                out.push((p, b.1.clone(), b.2.clone()));
                continue;
            }
            let Some(to) = dest_for(&target) else {
                out.push(b.clone());
                continue;
            };
            let p = import_of(out_dir, &to);
            renamed.push((b.0.clone(), p.clone()));
            out.push((p, b.1.clone(), b.2.clone()));
        }
        out_entries.push((out, renamed));
    }
    Ok(Plan { entries: out_entries, writes, kept })
}

/// `keptWarnings(kept, cwd)`.
pub fn kept_warnings(kept: &[(String, String)], cwd: &str) -> Vec<String> {
    let rel = |f: &str| {
        let r = nodepath::relative(cwd, cwd, f);
        if r.is_empty() { f.to_string() } else { r }
    };
    kept.iter()
        .map(|(source, dest)| format!("{} is a file this build did not write, so {} is not compiled there and the built module keeps importing that TypeScript or JSX source, which an app whose bundler does not compile TypeScript from node_modules cannot load. Move that file, or build to another --out.", rel(dest), rel(source)))
        .collect()
}

/// What `selfContainedInfos` gives a single build.
pub struct Local {
    pub icons: Option<IconImports>,
    pub slots: Option<IconImports>,
    pub writes: Vec<ModuleWrite>,
    pub warnings: Vec<String>,
}

/// `selfContainedInfos(iconInfo, componentIconInfo, options)` for a single
/// build: the carried imports made to load anywhere, with the compiled
/// modules to write. An import --icons-specifier names is written as given.
pub fn self_contained_infos(icon_info: Option<&IconImports>, component_icon_info: Option<&IconImports>, source_file: &str, out_dir: &str, modules_dir: &str, cwd: &str, header: &dyn Fn(&str) -> String, icons_specifier: Option<&str>) -> Result<Local, String> {
    let icons: Vec<Binding> = icon_info.map(|i| i.imports.clone()).unwrap_or_default();
    let slots: Vec<Binding> = component_icon_info.map(|c| c.imports.clone()).unwrap_or_default();
    let keep = |b: &Binding| icons_specifier.is_some() && icon_info.is_some_and(|i| i.icons_specifier_import_path.as_deref() == Some(b.0.as_str()) && i.icons_specifier_local_name.as_deref() == Some(b.2.as_str()));
    let mut all = icons.clone();
    all.extend(slots.iter().cloned());
    let plan = self_contained_imports(&[(source_file.to_string(), all)], out_dir, modules_dir, header, &keep)?;
    let (bindings, renamed) = plan.entries.into_iter().next().unwrap_or_default();
    let icons_out = icon_info.map(|i| {
        let mut out = i.clone();
        out.imports = bindings[..icons.len()].to_vec();
        if icons_specifier.is_none() {
            if let Some(p) = &i.icons_specifier_import_path {
                if let Some((_, to)) = renamed.iter().find(|(from, _)| from == p) {
                    out.icons_specifier_import_path = Some(to.clone());
                }
            }
        }
        out
    });
    let slots_out = component_icon_info.map(|c| {
        let mut out = c.clone();
        out.imports = bindings[icons.len()..].to_vec();
        out
    });
    Ok(Local { icons: icons_out, slots: slots_out, writes: plan.writes, warnings: kept_warnings(&plan.kept, cwd) })
}

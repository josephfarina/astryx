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

/// `selfContainedInfos(iconInfo, componentIconInfo, options)` for a single
/// build: each carried import of a plain JavaScript module written with its
/// file's extension. An import --icons-specifier names is written as given.
/// TEMP: a TypeScript or JSX module is compiled to `<name>.modules/` by the
/// JS CLI through Babel; that compile is not ported yet, so such an import
/// is kept as the source writes it.
pub fn self_contained_infos(icon_info: Option<&IconImports>, component_icon_info: Option<&IconImports>, source_file: &str, icons_specifier: Option<&str>) -> (Option<IconImports>, Option<IconImports>) {
    let source_dir = nodepath::dirname(source_file);
    let kept = |path: &str, local: &str| {
        icons_specifier.is_some()
            && icon_info.is_some_and(|i| i.icons_specifier_import_path.as_deref() == Some(path) && i.icons_specifier_local_name.as_deref() == Some(local))
    };
    let mut renamed: Vec<(String, String)> = Vec::new();
    let mut rename = |imports: &[(String, String, String)], renamed: &mut Vec<(String, String)>| -> Vec<(String, String, String)> {
        imports
            .iter()
            .map(|(path, imported, local)| {
                if kept(path, local) {
                    return (path.clone(), imported.clone(), local.clone());
                }
                let Some(target) = local_file(path, source_file) else { return (path.clone(), imported.clone(), local.clone()) };
                if !is_plain_source(&target) || nodepath::resolve(&source_dir, &[path]) == target {
                    return (path.clone(), imported.clone(), local.clone());
                }
                let to = import_of(&source_dir, &target);
                renamed.push((path.clone(), to.clone()));
                (to, imported.clone(), local.clone())
            })
            .collect()
    };
    let icons = icon_info.map(|i| {
        let mut out = i.clone();
        out.imports = rename(&i.imports, &mut renamed);
        if icons_specifier.is_none() {
            if let Some(p) = &i.icons_specifier_import_path {
                if let Some((_, to)) = renamed.iter().find(|(from, _)| from == p) {
                    out.icons_specifier_import_path = Some(to.clone());
                }
            }
        }
        out
    });
    let slots = component_icon_info.map(|c| {
        let mut out = c.clone();
        out.imports = rename(&c.imports, &mut renamed);
        out
    });
    (icons, slots)
}

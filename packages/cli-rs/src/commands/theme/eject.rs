//! `theme eject`: fork a theme's source into the project.
//! Port of api/theme/eject/eject.mjs, the eject half of api/theme/_adapter.mjs
//! (`ejectThemeFiles`, `forkNeeds`), api/theme/_fork.mjs and printThemeEject
//! in clients/cli/commands/theme.mjs.

use super::discovery::{self, Theme, LOCAL_THEME_ROOT};
use crate::cli::command::{CmdResult, Invocation, Out, Suggestion};
use crate::cli::format::{self, section, text, Field};
use crate::commands::template::{fsutil, ApiError};
use crate::json::{Map, Value};
use std::path::Path;

fn sv(s: &str) -> Value {
    Value::String(s.to_string())
}

fn fmt_at(cmd: &str, dir: &str) -> String {
    crate::cli::env::format_cli_command_at(Path::new(dir), cmd)
}

fn quote_arg(v: &str) -> String {
    crate::discovery::package_manager::quote_command_argument(v)
}

/// `defaultEjectTarget(slug)`.
fn default_target(slug: &str) -> String {
    format!("src/themes/{slug}")
}

fn fork_into(slug: &str, cwd: &str) -> Suggestion {
    Suggestion::new(fmt_at(&format!("theme eject {slug}"), cwd), format!("fork into {}", default_target(slug)))
}

/// `scaffoldContents(bytes)`: UTF-8 text loses its copyright header.
fn scaffold_contents(bytes: Vec<u8>) -> Vec<u8> {
    match String::from_utf8(bytes) {
        Ok(t) => fsutil::strip_copyright_header(&t).into_bytes(),
        Err(e) => e.into_bytes(),
    }
}

fn json_str(s: &str) -> String {
    let mut o = String::new();
    crate::json::quote(&mut o, s);
    o
}

/// `localThemeDescriptor(theme, name)`.
fn local_descriptor(t: &Theme, name: &str) -> String {
    format!(
        "/** @type {{import('@astryxdesign/cli/authoring').ThemeDoc}} */\nexport default {{\n  type: 'theme',\n  name: {},\n  displayName: {},\n  description: {},\n  maintained: false,\n}};\n",
        json_str(name),
        json_str(&t.display_name),
        json_str(&t.description)
    )
}

/// `themeIdentifier(name)`: `-x` to `X`.
fn theme_identifier(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '-' {
            let mut j = i;
            while j < chars.len() && chars[j] == '-' {
                j += 1;
            }
            if j < chars.len() && (chars[j].is_ascii_lowercase() || chars[j].is_ascii_digit()) {
                out.push(chars[j].to_ascii_uppercase());
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `themeBinding(name)`.
fn theme_binding(name: &str) -> String {
    format!("{}Theme", theme_identifier(name))
}

/// `forkFileNames(theme, forkName)`.
fn fork_file_names(t: &Theme, fork_name: &str) -> Vec<String> {
    if fork_name == t.slug {
        return t.files.clone();
    }
    let doc_name = fsutil::basename(&t.doc_path);
    let stem = &doc_name[..doc_name.len() - ".doc.mjs".len()];
    let binding = theme_binding(fork_name);
    t.files
        .iter()
        .map(|name| {
            if *name == doc_name {
                format!("{binding}.doc.mjs")
            } else if Some(name) == t.files.first() && fsutil::basename(name).starts_with(&format!("{stem}.")) {
                let dir = fsutil::dirname(name);
                let file = format!("{binding}{}", fsutil::extname(name));
                if dir == "." { file } else { fsutil::join(&dir, &file) }
            } else {
                name.clone()
            }
        })
        .collect()
}

/// `renameDefinedTheme(source, to)`: the `name` of the first
/// `defineTheme({name: '...'})` call, renamed.
fn rename_defined_theme(source: &str, to: &str) -> Option<String> {
    use oxc::allocator::Allocator;
    use oxc::ast::ast::*;
    use oxc::parser::Parser;
    use oxc::span::SourceType;
    use oxc_ast_visit::{walk, Visit};
    struct Finder {
        hit: Option<(usize, usize)>,
    }
    impl<'a> Visit<'a> for Finder {
        fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
            if self.hit.is_some() {
                return;
            }
            let is_define = matches!(&call.callee, Expression::Identifier(id) if id.name == "defineTheme");
            if let (true, Some(Argument::ObjectExpression(obj))) = (is_define, call.arguments.first()) {
                for p in &obj.properties {
                    let ObjectPropertyKind::ObjectProperty(p) = p else { continue };
                    if p.computed || p.kind != PropertyKind::Init {
                        continue;
                    }
                    let named = match &p.key {
                        PropertyKey::StaticIdentifier(id) => id.name == "name",
                        PropertyKey::StringLiteral(s) => s.value == "name",
                        _ => false,
                    };
                    if let (true, Expression::StringLiteral(v)) = (named, &p.value) {
                        self.hit = Some((v.span.start as usize, v.span.end as usize));
                        return;
                    }
                }
                return;
            }
            walk::walk_call_expression(self, call);
        }
    }
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, source, SourceType::mjs().with_typescript(true).with_jsx(true)).parse();
    if !ret.diagnostics.is_empty() {
        return None;
    }
    let mut f = Finder { hit: None };
    f.visit_program(&ret.program);
    let (start, end) = f.hit?;
    let quote = &source[start..start + 1];
    Some(format!("{}{quote}{to}{quote}{}", &source[..start], &source[end..]))
}

/// `renamedEntry(contents, theme, to)`.
fn renamed_entry(contents: &str, t: &Theme, to: &str) -> Result<String, ApiError> {
    let doc = fsutil::basename(&t.doc_path);
    let stem = &doc[..doc.len() - ".doc.mjs".len()];
    let Some(named) = rename_defined_theme(contents, to) else {
        return Err(ApiError::new(
            &format!(
                "The entry of theme \"{}\" names no theme in a defineTheme({{name: ...}}) call, so a fork named \"{to}\" would still build as \"{}\". Fork it under its own name.",
                t.slug, t.slug
            ),
            "ERR_INVALID_ARGUMENT",
        ));
    };
    let mut esc = String::new();
    for c in stem.chars() {
        if ".*+?^${}()|[]\\".contains(c) {
            esc.push('\\');
        }
        esc.push(c);
    }
    let re = regress::Regex::with_flags(&format!(r"\b{esc}\b"), "u").unwrap();
    let binding = theme_binding(to);
    let mut out = String::new();
    let mut last = 0;
    for m in re.find_iter(&named) {
        out.push_str(&named[last..m.start()]);
        out.push_str(&binding);
        last = m.end();
    }
    out.push_str(&named[last..]);
    Ok(out)
}

/// `editorThemeRecord(dir)`.
fn editor_theme_record(dir: &str) -> Option<String> {
    let record = format!("{}.settings.json", fsutil::basename(&fsutil::resolve("/", dir)));
    Path::new(&fsutil::join(dir, &record)).is_file().then_some(record)
}

/// `themeDescriptorName(file)`.
fn theme_descriptor_name(file: &str) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    if regress::Regex::new(r#"type:\s*['"]theme['"]"#).unwrap().find(&text).is_none() {
        return None;
    }
    let re = regress::Regex::new(r#"\bname:\s*['"]([^'"]+)['"]"#).unwrap();
    let m = re.find(&text)?;
    Some(text[m.group(1)?].to_string())
}

/// `holdsForkOf(dir, theme)`.
fn holds_fork_of(dir: &str, t: &Theme) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return true };
    let re = regress::Regex::new(r#"\bdisplayName:\s*(['"])(.*?)\1"#).unwrap();
    rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".doc.mjs")).all(|file| {
        std::fs::read_to_string(fsutil::join(dir, &file))
            .ok()
            .and_then(|text| re.find(&text).and_then(|m| m.group(2).map(|g| text[g].to_string())))
            .map_or(false, |name| name == t.display_name)
    })
}

fn rel_or_dot(cwd: &str, p: &str) -> String {
    let r = fsutil::relative(cwd, p);
    if r.is_empty() { ".".into() } else { r }
}

/// `assertEjectTargetFree(theme, dir, cwd, projectDir, forkNames)`.
fn assert_target_free(t: &Theme, dir: &str, cwd: &str, project_dir: &str, fork_names: &[String]) -> Result<(), ApiError> {
    if !Path::new(dir).is_dir() {
        return Ok(());
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(()) };
    let entries: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let rel = rel_or_dot(cwd, dir);
    let is_default = fsutil::resolve(project_dir, &default_target(&t.slug)) == fsutil::resolve("/", dir);
    let suggestion = if is_default { Vec::new() } else { vec![fork_into(&t.slug, cwd)] };
    if let Some(record) = editor_theme_record(dir) {
        return Err(ApiError::with(
            &format!("{rel} holds a theme made by the theme editor ({record}). Eject does not write into it, even with --overwrite."),
            suggestion,
            "ERR_FILE_EXISTS",
        ));
    }
    let own: std::collections::HashSet<String> = t.files.iter().chain(fork_names).map(|n| fsutil::basename(n)).collect();
    let entry_re = regress::Regex::new(r"Theme\.(?:ts|tsx|mts)$").unwrap();
    let base = fsutil::basename(dir);
    for name in &entries {
        let other_descriptor =
            if name.ends_with(".doc.mjs") && !own.contains(name) { theme_descriptor_name(&fsutil::join(dir, name)) } else { None };
        let other_entry = entry_re.find(name).is_some() && !own.contains(name);
        if other_descriptor.as_ref().map_or(false, |d| *d != t.slug && *d != base) || other_entry {
            return Err(ApiError::with(
                &format!("{rel} holds another theme ({name}). Eject does not mix two themes in one folder, even with --overwrite."),
                suggestion,
                "ERR_FILE_EXISTS",
            ));
        }
    }
    Ok(())
}

/// `assertEjectTargetPlace(slug, dir, projectDir, cwd, takenSlugs, sameFork)`.
fn assert_target_place(
    slug: &str,
    dir: &str,
    project_dir: &str,
    cwd: &str,
    taken: &std::collections::HashSet<String>,
    same_fork: bool,
) -> Result<(), ApiError> {
    let themes_root = fsutil::resolve(project_dir, LOCAL_THEME_ROOT);
    let resolved = fsutil::resolve("/", dir);
    let own = default_target(slug);
    if resolved == themes_root {
        return Err(ApiError::with(
            &format!("{} is the folder that holds the local themes, each in its own folder. Fork {slug} into {own}.", rel_or_dot(cwd, dir)),
            vec![fork_into(slug, cwd)],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    let name = fsutil::basename(&resolved);
    let own_folder = || {
        std::fs::read_dir(&resolved).map_or(false, |rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .any(|f| f.ends_with(".doc.mjs") && theme_descriptor_name(&fsutil::join(&resolved, &f)).as_deref() == Some(name.as_str()))
        })
    };
    if fsutil::dirname(&resolved) == themes_root && name != slug && taken.contains(&name) && !(same_fork && own_folder()) {
        return Err(ApiError::with(
            &format!(
                "{} is named after the theme {name}, and a local theme's folder carries its name. Fork {slug} into {own}, or into a folder with a new name.",
                fsutil::relative(cwd, dir)
            ),
            vec![fork_into(slug, cwd)],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    Ok(())
}

/// `fsErrorMessage(err, relative)`.
fn fs_error_message(code: &str, relative: &str) -> Option<String> {
    Some(match code {
        "EISDIR" => format!("{relative} is a folder; give a file path."),
        "ENOTDIR" => format!("A part of {relative} is a file, not a folder; give another path."),
        "EEXIST" => format!("A file is in the way at {relative}, where a folder is needed; give another path."),
        "ENAMETOOLONG" => "The path is too long for this file system; give a shorter name.".into(),
        "EACCES" | "EPERM" | "EROFS" => format!("No permission to write {relative}."),
        _ => return None,
    })
}

struct Ejected {
    output_dir: String,
    files: Vec<String>,
    editor_folder: Option<String>,
}

/// `enclosingEditorFolder(dir, projectDir)`.
fn enclosing_editor_folder(dir: &str, project_dir: &str) -> Option<String> {
    let root = fsutil::resolve("/", project_dir);
    let mut current = fsutil::resolve("/", dir);
    while current != root {
        let parent = fsutil::dirname(&current);
        if parent == current {
            return None;
        }
        current = parent;
        if editor_theme_record(&current).is_some() {
            return Some(current);
        }
    }
    None
}

/// `ejectThemeFiles(theme, {cwd, targetPath, overwrite, takenSlugs})`.
fn eject_files(t: &Theme, cwd: &str, typed: Option<&str>, overwrite: bool, taken: &std::collections::HashSet<String>) -> Result<Ejected, ApiError> {
    // projectWritePath(cwd, typed, fallback)
    let project_dir = crate::discovery::paths::find_package_root(cwd).unwrap_or_else(|| fsutil::resolve("/", cwd));
    let given = typed.map(|t| t.replace('\\', "/"));
    let absolute = match &given {
        None => fsutil::join(&project_dir, &default_target(&t.slug)),
        Some(g) => fsutil::resolve(cwd, g),
    };
    let target = match &given {
        Some(g) if g.starts_with('/') => g.clone(),
        _ => rel_or_dot(&project_dir, &absolute),
    };
    let resolved_dir = fsutil::assert_within(&target, &project_dir, "theme target path").map_err(|e| {
        let message = match &given {
            Some(g) => e.message.replacen(&format!("\"{target}\""), &format!("\"{g}\""), 1),
            None => e.message,
        };
        ApiError::with(&message, vec![fork_into(&t.slug, cwd)], "ERR_PATH_TRAVERSAL")
    })?;
    let themes_root = fsutil::resolve(&project_dir, LOCAL_THEME_ROOT);
    let in_root = fsutil::dirname(&fsutil::resolve("/", &resolved_dir)) == themes_root;
    let fork_name = if in_root { fsutil::basename(&resolved_dir) } else { t.slug.clone() };
    if in_root && !super::state::is_slug(&fork_name) {
        return Err(ApiError::with(
            &format!("A local theme's folder is its name, which is lowercase kebab-case starting with a letter; {fork_name} is not."),
            vec![fork_into(&t.slug, cwd)],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    let names = fork_file_names(t, &fork_name);
    let mut writes = Vec::new();
    for (src, name) in t.files.iter().zip(&names) {
        let dest = fsutil::assert_within(name, &resolved_dir, &format!("theme destination for {name}"))
            .map_err(|e| ApiError::new(&e.message, "ERR_PATH_TRAVERSAL"))?;
        writes.push((name.clone(), fsutil::join(&t.source_dir, src), dest));
    }
    for (name, src, _) in &writes {
        if !Path::new(src).exists() {
            return Err(ApiError::new(
                &format!("Theme \"{}\" is missing bundled file \"{name}\". Re-run `node scripts/generate-cli-themes.mjs` to rebuild the bundle.", t.slug),
                "ERR_NO_SOURCE",
            ));
        }
    }
    let same_fork = holds_fork_of(&resolved_dir, t);
    assert_target_free(t, &resolved_dir, cwd, &project_dir, if same_fork { &names } else { &[] })?;
    assert_target_place(&t.slug, &resolved_dir, &project_dir, cwd, taken, same_fork)?;
    if !overwrite {
        if let Some((_, _, dest)) = writes.iter().find(|(_, _, d)| Path::new(d).exists()) {
            let r = fsutil::relative(cwd, dest);
            let rel = if r.is_empty() { dest.clone() } else { r };
            let mut cmd = vec!["theme eject".to_string(), t.slug.clone()];
            if let Some(g) = &given {
                cmd.push(quote_arg(g));
            }
            if t.source != "bundled" {
                cmd.push("--package".into());
                cmd.push(quote_arg(&t.package));
            }
            cmd.push("--overwrite".into());
            return Err(ApiError::with(
                &format!("Refusing to overwrite existing file {rel}. Re-run with --overwrite (or -f) to replace it."),
                vec![Suggestion::new(fmt_at(&cmd.join(" "), cwd), "replace the earlier fork of this theme")],
                "ERR_FILE_EXISTS",
            ));
        }
    }
    let entry_src = fsutil::resolve(&t.source_dir, &t.files[0]);
    let renamed = if fork_name != t.slug {
        let text = String::from_utf8_lossy(&scaffold_contents(std::fs::read(&entry_src).unwrap_or_default())).into_owned();
        Some(renamed_entry(&text, t, &fork_name)?)
    } else {
        None
    };
    let failed = |code: &str, message: String| {
        let m = fs_error_message(code, &rel_or_dot(cwd, &resolved_dir)).unwrap_or_else(|| format!("Failed to write theme files: {message}"));
        ApiError::new(&m, "ERR_WRITE_FAILED")
    };
    crate::commands::template::mkdir_p(&resolved_dir).map_err(|(c, m)| failed(&c, m))?;
    let doc_path = fsutil::resolve("/", &t.doc_path);
    let mut plans = Vec::new();
    for (_, src, dest) in &writes {
        crate::commands::template::mkdir_p(&fsutil::dirname(dest)).map_err(|(c, m)| failed(&c, m))?;
        let src = fsutil::resolve("/", src);
        let contents = if src == doc_path {
            local_descriptor(t, &fork_name).into_bytes()
        } else if let (Some(r), true) = (&renamed, src == entry_src) {
            r.clone().into_bytes()
        } else {
            scaffold_contents(std::fs::read(&src).unwrap_or_default())
        };
        plans.push(crate::commands::integration::add_helpers::WritePlan {
            path: dest.into(),
            contents,
            create_only: !overwrite,
            expected_original: None,
        });
    }
    if let Err(e) = crate::commands::integration::add_helpers::apply_writes(&plans) {
        return Err(match e.code {
            Some(c) => ApiError::new(&e.message, &c),
            None => ApiError::new(&format!("Failed to write theme files: {}", e.message), "ERR_WRITE_FAILED"),
        });
    }
    Ok(Ejected {
        output_dir: rel_or_dot(cwd, &resolved_dir),
        files: names,
        editor_folder: enclosing_editor_folder(&resolved_dir, &project_dir).map(|d| rel_or_dot(cwd, &d)),
    })
}

/// `forkNeeds(outputDir, files, cwd)`: (missingPackages, installCommand, installGuidance).
fn fork_needs(inv: &Invocation, output_dir: &str, files: &[String], cwd: &str) -> (Vec<String>, Option<String>, Option<String>) {
    let module = regress::Regex::new(r"\.(?:[cm]?[jt]sx?)$").unwrap();
    let dts = regress::Regex::new(r"\.d\.[cm]?ts$").unwrap();
    let source = files
        .iter()
        .filter(|n| module.find(n).is_some() && dts.find(n).is_none())
        .map(|n| std::fs::read_to_string(fsutil::resolve(cwd, &fsutil::join(output_dir, n))).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    let project_dir = crate::discovery::paths::find_package_root(cwd).unwrap_or_else(|| fsutil::resolve("/", cwd));
    let needs = crate::commands::template::needs::analyze(inv, &source, &project_dir);
    let guidance = if needs.missing.is_empty() { None } else { crate::discovery::package_manager::install_guidance_for(&needs.missing, &project_dir) };
    (needs.missing, needs.install_command, guidance)
}

/// The base the theme editor can start an ejected theme from (`editorBaseIn`):
/// the theme's slug when it is a built-in theme whose package is installed
/// here, else neutral.
fn editor_base(inv: &Invocation, slug: &str, cwd: &str) -> String {
    let built_in = discovery::bundled(&inv.cli_root).iter().any(|t| t.slug == slug);
    if built_in && base_installed(cwd, slug) { slug.to_string() } else { "neutral".into() }
}

/// `baseInstalled(from, like)`: the theme package's `built` export resolves
/// inside the installed package.
fn base_installed(cwd: &str, like: &str) -> bool {
    let name = format!("@astryxdesign/theme-{like}");
    let Some(pkg) = crate::discovery::paths::find_installed_package(&fsutil::resolve("/", cwd), &name, usize::MAX) else { return false };
    let Ok(crate::js::resolve::Resolved::File(file)) =
        crate::js::resolve::resolve(&format!("{name}/built"), &Path::new(&pkg).join("package.json"), crate::js::resolve::Mode::Cjs)
    else {
        return false;
    };
    let (Ok(root), Ok(real)) = (std::fs::canonicalize(&pkg), std::fs::canonicalize(&file)) else { return false };
    real.starts_with(&root)
}

/// `buildStep(invocation, words, file)`.
fn build_step(run: &str, cwd: &str, file: &str) -> String {
    let abs = fsutil::resolve(cwd, file);
    let rel = fsutil::relative(cwd, &abs);
    if !rel.starts_with("..") {
        return format!("{run} theme build {}", quote_arg(&rel));
    }
    let dir = fsutil::dirname(&abs);
    let root = crate::discovery::paths::find_package_root(&dir).unwrap_or(dir);
    crate::discovery::package_manager::command_in_folder(
        &fsutil::relative(cwd, &root),
        &format!("{run} theme build {}", quote_arg(&fsutil::relative(&root, &abs))),
    )
}

pub fn eject_cmd(inv: &Invocation, out: &mut Out) -> CmdResult {
    let slug = inv.arg(0).unwrap_or("").to_string();
    let target = inv.arg(1).map(String::from);
    let overwrite = inv.flag("overwrite");
    let package = inv.opt_str("package").map(String::from);
    let cwd = fsutil::path_str(&inv.cwd);
    let fallback = || Suggestion::new(format!("{} theme list", crate::cli::env::cli_invocation(&inv.cwd)), "the themes you can fork");
    let data = match eject_api(inv, &cwd, &slug, target.as_deref(), overwrite, package.as_deref(), out) {
        Ok(d) => d,
        Err(mut e) => {
            if e.suggestions.is_empty() {
                e.suggestions = vec![fallback()];
            }
            return super::fail(out, e);
        }
    };
    super::warn_theme_integration_issues(inv, out);
    if inv.json() {
        out.json_out("theme.eject", None, Value::Object(data), None);
        return Ok(());
    }
    let get = |k: &str| data.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let list = |k: &str| -> Vec<String> { data.get(k).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
    let missing = list("missingPackages");
    let run = crate::cli::env::cli_invocation(&inv.cwd);
    let mut blocks = vec![
        section("Ejected theme", None),
        format::records(&[vec![
            ("slug".into(), Field::from(get("slug").as_str())),
            ("displayName".into(), Field::from(get("displayName").as_str())),
            ("maintained".into(), Field::from(if data.get("maintained") == Some(&Value::Bool(true)) { "true" } else { "false" })),
            ("package".into(), Field::from(get("package").as_str())),
            ("outputDir".into(), Field::from(get("outputDir").as_str())),
            ("entry".into(), Field::from(get("entry").as_str())),
            ("exportName".into(), Field::from(get("exportName").as_str())),
            ("files".into(), Field::from(list("files"))),
            ("missingPackages".into(), Field::from(missing.clone())),
        ]]),
    ];
    if !missing.is_empty() {
        let install = data.get("installGuidance").or(data.get("installCommand")).and_then(|v| v.as_str());
        blocks.push(text(&match install {
            Some(i) => format!("The fork imports packages this app lacks. Install them first: {i}"),
            None => format!("The fork imports packages this app lacks: {}. Install them first.", missing.join(", ")),
        }));
    }
    blocks.push(text(&format!("This is a local fork. Build it with {}.", build_step(&run, &cwd, &fsutil::join(&get("outputDir"), &get("entry"))))));
    blocks.push(text(&format!(
        "To make or change a theme: the experimental theme editor, {run} experimental theme editor new <name> --like {}.",
        editor_base(inv, &get("slug"), &cwd)
    )));
    out.emit(&blocks);
    Ok(())
}

/// `themeEject(slug, {targetPath, overwrite, cwd, package})`.
fn eject_api(
    inv: &Invocation,
    cwd: &str,
    slug: &str,
    target: Option<&str>,
    overwrite: bool,
    package: Option<&str>,
    out: &mut Out,
) -> Result<Map<String, Value>, ApiError> {
    let m = match super::app::find_theme_for(inv, cwd, slug, package, false, "theme eject")? {
        Some(m) => m,
        None => {
            let available = discovery::available(&inv.cli_root, cwd, false);
            return Err(ApiError::with(
                &format!("Unknown theme \"{slug}\"{}", package.filter(|p| !p.is_empty()).map(|p| format!(" in package \"{p}\"")).unwrap_or_default()),
                super::app::theme_commands(inv, "theme eject", slug, &available, cwd)
                    .into_iter()
                    .map(|(t, name)| Suggestion::new(name, if t.bundled { "bundled theme".into() } else { format!("provided by {}", t.package) }))
                    .collect(),
                "ERR_UNKNOWN_THEME",
            ));
        }
    };
    let taken: std::collections::HashSet<String> = discovery::available(&inv.cli_root, cwd, true).into_iter().map(|t| t.slug).collect();
    let ejected = eject_files(&m, cwd, target.filter(|t| !t.is_empty()), overwrite, &taken)?;
    if let Some(editor) = &ejected.editor_folder {
        let mut cmd = vec!["theme eject".to_string(), m.slug.clone()];
        if let Some(p) = package.filter(|p| !p.is_empty()) {
            cmd.push("--package".into());
            cmd.push(quote_arg(p));
        }
        let fork = fmt_at(&cmd.join(" "), cwd);
        if !inv.json() {
            out.warn(&format!(
                "Warning: {editor} is a folder the theme editor made, and the fork in {} is inside it; eject writes there anyway. Fork into the project's local themes folder ({fork}), or pick a path outside {editor}, to keep the editor's folder to its own theme.",
                ejected.output_dir
            ));
        }
    }
    let (missing, install, guidance) = fork_needs(inv, &ejected.output_dir, &ejected.files, cwd);
    let mut d = Map::new();
    d.insert("slug".into(), sv(&m.slug));
    d.insert("displayName".into(), sv(&m.display_name));
    d.insert("maintained".into(), Value::Bool(m.maintained));
    d.insert("package".into(), sv(&m.package));
    d.insert("outputDir".into(), sv(&ejected.output_dir));
    if ejected.files.first() == m.files.first() {
        d.insert("entry".into(), sv(&m.entry));
        d.insert("exportName".into(), sv(&m.export_name));
    } else {
        let first = ejected.files[0].clone();
        let base = fsutil::basename(&first);
        let stem = match base.rfind('.') {
            Some(i) => base[..i].to_string(),
            None => base.clone(),
        };
        d.insert("entry".into(), sv(&first));
        d.insert("exportName".into(), sv(&stem));
    }
    d.insert("files".into(), Value::Array(ejected.files.iter().map(|f| sv(f)).collect()));
    d.insert("missingPackages".into(), Value::Array(missing.iter().map(|f| sv(f)).collect()));
    d.insert("installCommand".into(), install.map_or(Value::Null, |i| sv(&i)));
    if let Some(g) = guidance {
        d.insert("installGuidance".into(), sv(&g));
    }
    Ok(d)
}

//! What the experimental theme group adds to `compile` and the other theme
//! commands: ports of the hooks in api/theme-edit/_adapter.mjs.

use super::context::{edited_themes, project_root, theme_files};
use crate::cli::command::{Invocation, Suggestion};
use crate::commands::template::ApiError;
use crate::commands::theme::words::{BuildError, RunMode};
use crate::commands::theme_build::build_impl::{err, real_location_pub as real_location, refused_output};
use crate::commands::theme_build::source::{build_input_problem, build_suggestion_in, irregular_file_kind, BuildMode, Shape, APP_COPY_MARK};
use crate::discovery::nodepath as np;
use crate::discovery::package_manager::quote_command_argument;

/// `camel(s)`: `brand-dark` is `brandDark`.
pub fn camel(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '-' {
            while chars.peek() == Some(&'-') {
                chars.next();
            }
            if let Some(n) = chars.peek().copied().filter(|n| n.is_ascii_lowercase() || n.is_ascii_digit()) {
                chars.next();
                out.extend(n.to_uppercase());
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `/^[a-z][a-z0-9-]*$/`.
fn slug_word(w: &str) -> bool {
    let mut c = w.chars();
    c.next().map_or(false, |f| f.is_ascii_lowercase()) && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '-')
}

/// `appCopyTheme(root, file)`: the editor theme whose app copy module a
/// file is (`src/themes/<theme>/<theme>Theme.ts`).
fn app_copy_theme(root: &str, file: &str) -> Option<String> {
    let rel = np::relative(root, file);
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() != 4 || parts[0] != "src" || parts[1] != "themes" {
        return None;
    }
    let slug = parts[2];
    if parts[3] != format!("{}Theme.ts", camel(slug)) {
        return None;
    }
    np::exists(&theme_files(root, slug).settings).then(|| slug.to_string())
}

/// `editorThemeAt(root, word)`: the editor theme a path or a name names,
/// with its project.
fn editor_theme_at(root: &str, word: &str) -> Option<(String, String)> {
    editor_theme_at_made(root, word, false)
}

/// `editorThemeAt(root, word, {made})`: with `made`, a folder the editor
/// made that lost its settings counts too.
fn editor_theme_at_made(root: &str, word: &str, made: bool) -> Option<(String, String)> {
    let has = |r: &str, slug: &str| {
        np::exists(&theme_files(r, slug).settings)
            || (made && crate::commands::experimental::theme_editor::settings::editor_made_folder(std::path::Path::new(r), slug).unwrap_or(false))
    };
    if slug_word(word) {
        return has(root, word).then(|| (root.to_string(), word.to_string()));
    }
    let mut abs = np::resolve(&[root, word]);
    match np::realpath(&abs) {
        Some(r) => abs = r,
        None => {
            if let Some(d) = np::realpath(&np::dirname(&abs)) {
                abs = np::join2(&d, &np::basename(&abs));
            }
        }
    }
    let re = regress::Regex::new(r"^(.*)[\\/]themes[\\/]([a-z][a-z0-9-]*)(?:[\\/]|$)").expect("pattern");
    let m = re.find(&abs)?;
    let (top_dir, slug) = (abs[m.group(1)?].to_string(), abs[m.group(2)?].to_string());
    if !has(&top_dir, &slug) {
        return None;
    }
    let top = project_root(&top_dir).unwrap_or_else(|_| top_dir.clone());
    (np::resolve1(&top) == np::resolve1(&top_dir)).then_some((top_dir, slug))
}

fn run_line(cwd: &str, rest: &str) -> String {
    format!("{} {rest}", crate::cli::env::cli_invocation(std::path::Path::new(cwd)))
}

/// `editorMissingSource(file, cwd)`: for a source file that is not there,
/// the command that writes it again when it is an editor theme's own.
pub fn missing_source(file: &str, cwd: &str) -> Option<Suggestion> {
    let root = project_root(cwd).ok()?;
    if let Some(slug) = app_copy_theme(&root, &np::resolve(&[cwd, &file.replace('\\', "/")])) {
        return Some(if np::exists(&np::join(&[&root, "src", "themes", &slug])) {
            let rel = np::relative(cwd, &np::join(&[&root, "themes", &slug, &format!("{slug}.theme.ts")]));
            let rel = if rel.is_empty() { format!("themes/{slug}/{slug}.theme.ts") } else { rel };
            Suggestion::new(run_line(cwd, &format!("experimental theme compile {rel}")), format!("{slug}'s app copy follows every compile of the theme"))
        } else {
            Suggestion::new(run_line(cwd, &format!("experimental theme editor show {slug}")), format!("the editor writes {slug}'s app copy in src/themes/{slug}/ again"))
        });
    }
    let (_, slug) = editor_theme_at(&root, &np::resolve(&[cwd, file]))?;
    if np::basename(file) != format!("{slug}.theme.ts") {
        return None;
    }
    Some(Suggestion::new(run_line(cwd, &format!("experimental theme editor show {slug}")), format!("the editor writes {slug}.theme.ts again from its settings")))
}

/// The words of the group's own compile lines (`COMPILE`).
const COMPILE: &crate::commands::theme::words::ThemeWords = &super::WORDS;

/// `slashed(p)`: a path as typed, with Windows separators read as `/`.
fn slashed(p: &str) -> String {
    p.replace('\\', "/")
}

/// A value JS reads as true: a string that is not empty.
fn truthy(v: &Option<String>) -> Option<String> {
    v.clone().filter(|s| !s.is_empty())
}

/// `buildSuggestion(source, mode, cwd, COMPILE)`, with the mode as given.
fn compile_suggestion(sources: &[String], check: bool, out: &Option<String>, icons: &Option<String>, cwd: &str) -> String {
    let mode = BuildMode { check, out: truthy(out), icons_specifier: truthy(icons) };
    build_suggestion_in(COMPILE, sources, &mode, cwd, &Shape::default())
}

/// `editorOwnFile(slug, file)`: the theme source or settings of an editor
/// theme, which the editor guards.
fn editor_own_file(slug: &str, file: &str) -> bool {
    let base = np::basename(file);
    [format!("{slug}.theme.ts"), format!("{slug}.settings.ts"), format!("{slug}.settings.json")].contains(&base)
}

/// `blankOptionProblem(flag, value, instead, without)`.
fn blank_option_problem(flag: &str, value: &Option<String>, instead: &str, without: String) -> Option<BuildError> {
    let v = value.as_ref()?;
    if !crate::commands::experimental::theme_editor::jsr::trim(v).is_empty() {
        return None;
    }
    Some(
        err(format!("{flag} is {}; {instead}. Nothing was written.", if v.is_empty() { "empty" } else { "blank" }), "ERR_INVALID_ARGUMENT")
            .with(vec![Suggestion::new(without, "do this instead")]),
    )
}

/// `sameFile(a, b)`: the same file on disk when both are there, else the
/// same real path.
fn same_file(a: &str, b: &str) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
        _ => real_location(a) == real_location(b),
    }
}

/// `outIsDefault(root, slug, cwd, out)`: --out names an editor theme's
/// default output (its folder, or its stylesheet there); no --out counts.
fn out_is_default(root: &str, slug: &str, cwd: &str, out: &Option<String>) -> bool {
    let Some(out) = truthy(out) else { return true };
    let typed = slashed(&out);
    let at = np::resolve(&[cwd, &typed]);
    let f = theme_files(root, slug);
    if same_file(&at, &f.dir) {
        return true;
    }
    !typed.ends_with('/') && same_file(&at, &np::join(&[&f.dir, &format!("{slug}.css")]))
}

/// `isCopyFile(file)`: a file of an app copy folder that is the editor's
/// (its mark, or the build's header); a missing file counts.
fn is_copy_file(file: &str) -> bool {
    if irregular_file_kind(file).is_some() {
        return true;
    }
    match std::fs::read_to_string(file) {
        Ok(text) => {
            let head = String::from_utf16_lossy(&text.encode_utf16().take(600).collect::<Vec<u16>>());
            head.contains(APP_COPY_MARK) || head.contains("@generated by `astryx theme build`")
        }
        Err(_) => true,
    }
}

/// `path.relative(a, b).split(path.sep)` of two paths as the disk names them.
fn real_parts(from: &str, to: &str) -> Vec<String> {
    np::relative(&real_location(from), &real_location(to)).split('/').map(String::from).collect()
}

/// `editorCompileProblem(files, options)`: a refusal before `compile` runs,
/// or none. A blank --out or --icons-specifier names nothing; an editor
/// theme's app copy and generated settings are no theme sources.
pub fn compile_problem(files: &[String], run: &RunMode, cwd: &str) -> Result<Option<BuildError>, ApiError> {
    let cwd_root = project_root(cwd)?;
    let RunMode { check, family, icons_specifier: icons, out } = run.clone();
    let all: Vec<String> = if files.len() == 1 { vec![files[0].clone()] } else { files.to_vec() };
    let blank = blank_option_problem(
        "--out",
        &out,
        "name a file or folder, or leave out --out to write beside the source",
        compile_suggestion(&all, check, &None, &icons, cwd),
    )
    .or_else(|| {
        blank_option_problem(
            "--icons-specifier",
            &icons,
            "name the registry module, or leave out --icons-specifier to keep the theme source's own import",
            compile_suggestion(&all, check, &out, &None, cwd),
        )
    });
    if blank.is_some() {
        return Ok(blank);
    }
    // The compile of `source` from `from`, in the caller's mode: --out names
    // the same file from there.
    let compile_line = |source: &str, from: &str| {
        let rebased = truthy(&out).map(|o| {
            let r = np::relative(from, &np::resolve(&[cwd, &o]));
            if r.is_empty() {
                o
            } else {
                r
            }
        });
        compile_suggestion(&[source.to_string()], check, &rebased, &icons, from)
    };
    // The compile of `source` from the app root, after a cd there; an --out
    // outside the root is left off, and `why` says so.
    let from_root_line = |source: &str, root: &str| -> (String, String) {
        let rebased = truthy(&out).map(|o| np::relative(root, &np::resolve(&[cwd, &slashed(&o)]))).unwrap_or_default();
        let escapes = !check && !rebased.is_empty() && (rebased.starts_with("..") || np::is_absolute(&rebased));
        let rel = np::relative(cwd, root);
        let line = if escapes { compile_suggestion(&[source.to_string()], check, &None, &icons, root) } else { compile_line(source, root) };
        let why = if escapes {
            format!(" --out {} is outside the app root, where a build may not write, so the compile below writes beside the source.", out.clone().unwrap_or_default())
        } else {
            String::new()
        };
        (format!("cd {} && {line}", quote_command_argument(if rel.is_empty() { "." } else { &rel })), why)
    };
    let has_settings = |root: &str, slug: &str| np::exists(&theme_files(root, slug).settings);
    let at_root = np::resolve1(cwd) == np::resolve1(&cwd_root);
    let rel_root = || {
        let r = np::relative(cwd, &cwd_root);
        if r.is_empty() {
            ".".to_string()
        } else {
            r
        }
    };
    if let Some(o) = truthy(&out) {
        let rel: Vec<String> = real_parts(&cwd_root, &np::resolve(&[cwd, &slashed(&o)])).into_iter().filter(|p| !p.is_empty()).collect();
        let in_copy = rel.len() >= 3 && rel[0] == "src" && rel[1] == "themes" && has_settings(&cwd_root, &rel[2]);
        let in_editor = !in_copy
            && rel.len() >= 3
            && rel[0] == "themes"
            && has_settings(&cwd_root, &rel[1])
            && files.iter().any(|f| editor_theme_at(&cwd_root, &np::resolve(&[cwd, f])).map(|(_, slug)| slug) == Some(rel[1].clone()))
            && !out_is_default(&cwd_root, &rel[1], cwd, &out);
        if in_copy || in_editor {
            let t = if in_copy { rel[2].clone() } else { rel[1].clone() };
            let message = if in_copy {
                format!("--out {o} is in {t}'s app copy (src/themes/{t}/), which the editor writes after every build of themes/{t}/; write the build somewhere else.")
            } else {
                format!("--out {o} is in {t}'s own folder (themes/{t}/), where the theme's build writes its module and stylesheet together; compile without --out to build there, or write the build outside themes/{t}/.")
            };
            let own = format!("themes/{t}/{t}.theme.ts");
            let name = if at_root {
                compile_suggestion(&[if files.len() == 1 { files[0].clone() } else { own }], check, &None, &icons, cwd)
            } else {
                let source = if files.len() == 1 {
                    let r = np::relative(&cwd_root, &np::resolve(&[cwd, &files[0]]));
                    if r.is_empty() {
                        files[0].clone()
                    } else {
                        r
                    }
                } else {
                    own
                };
                format!("cd {} && {}", quote_command_argument(&rel_root()), compile_suggestion(&[source], check, &None, &icons, &cwd_root))
            };
            return Ok(Some(err(message, "ERR_INVALID_ARGUMENT").with(vec![Suggestion::new(name, "do this instead")])));
        }
    }
    for file in files {
        let abs = np::resolve(&[cwd, file]);
        let rel_parts = real_parts(&cwd_root, &np::resolve(&[cwd, &slashed(file)]));
        // The app's theme module `theme add` writes: not a theme source.
        if rel_parts.join("/") == "src/astryx-themes.ts" {
            let themes = edited_themes(&cwd_root)?;
            return Ok(Some(
                err(format!("{file} is the app's theme module (`theme add` writes it), not a theme source; compile the editor theme instead."), "ERR_INVALID_ARGUMENT").with(
                    themes.iter().take(3).map(|t| Suggestion::new(compile_line(&format!("themes/{t}/{t}.theme.ts"), &cwd_root), "do this instead")).collect(),
                ),
            ));
        }
        // A file of an editor theme's app copy (src/themes/<t>/): the copy
        // is written from themes/<t>/, so that is what compiles.
        if rel_parts.len() >= 3
            && rel_parts.len() <= 4
            && rel_parts[0] == "src"
            && rel_parts[1] == "themes"
            && has_settings(&cwd_root, &rel_parts[2])
            && (rel_parts.len() == 3 || is_copy_file(&np::join(&[&cwd_root, &rel_parts.join("/")])) || rel_parts[3] == format!("{}Theme.ts", camel(&rel_parts[2])))
        {
            let t = &rel_parts[2];
            let own = format!("themes/{t}/{t}.theme.ts");
            if !at_root {
                let (name, why) = from_root_line(&own, &cwd_root);
                return Ok(Some(
                    err(format!("{t} is a theme the editor made; compile it from the app root ({}), where the editor builds it.{why}", rel_root()), "ERR_INVALID_ARGUMENT")
                        .with(vec![Suggestion::new(name, "do this instead")]),
                ));
            }
            let own_refused = compile_problem(&[own.clone()], run, cwd)?;
            let mut suggestions = match own_refused {
                Some(r) if !r.suggestions.is_empty() => r.suggestions,
                _ => vec![Suggestion::new(compile_line(&own, cwd), "do this instead")],
            };
            suggestions.push(Suggestion::new(run_line(&cwd_root, &format!("experimental theme editor show {t}")), "writes the app copy again from the theme"));
            return Ok(Some(
                err(
                    format!("{file} is {}{t}'s app copy, which the editor writes from themes/{t}/ after every build; compile the theme itself.", if rel_parts.len() == 3 { "" } else { "part of " }),
                    "ERR_INVALID_ARGUMENT",
                )
                .with(suggestions),
            ));
        }
        let Some((root, slug)) = editor_theme_at_made(&cwd_root, &abs, true) else { continue };
        if !editor_own_file(&slug, file) {
            continue;
        }
        // TEMP: replace with the editor's ports of loadTheme, themeSourceRefusal,
        // editorStale and editorOwnTokenRefusal, which refuse an editor theme
        // whose settings are gone, damaged or not built.
        let source = format!("themes/{slug}/{slug}.theme.ts");
        if np::resolve1(cwd) != np::resolve1(&root) {
            let (name, why) = from_root_line(&source, &root);
            let rel = np::relative(cwd, &root);
            return Ok(Some(
                err(
                    format!("{slug} is a theme the editor made; compile it from the app root ({}), where the editor builds it.{why}", if rel.is_empty() { "." } else { &rel }),
                    "ERR_INVALID_ARGUMENT",
                )
                .with(vec![Suggestion::new(name, "do this instead")]),
            ));
        }
        let own_line = || {
            let r = np::relative(cwd, &np::join(&[&root, &source]));
            compile_line(if r.is_empty() { &source } else { &r }, cwd)
        };
        if regress::Regex::new(r"\.settings\.(ts|json)$").expect("regex").find(file).is_some() {
            return Ok(Some(
                err(format!("{file} is the editor's own settings for {slug}, not a theme source; compile the theme source."), "ERR_INVALID_ARGUMENT")
                    .with(vec![Suggestion::new(own_line(), "do this instead")]),
            ));
        }
        if family {
            return Ok(Some(
                err(format!("{slug} is a theme the editor made; --family builds package theme families, not editor themes. Compile it on its own."), "ERR_INVALID_ARGUMENT")
                    .with(vec![Suggestion::new(own_line(), "do this instead")]),
            ));
        }
    }
    Ok(None)
}

/// A compile line, read back: its source and mode (`read` in
/// `editorFollowCompile`); none for a line that is not one compile.
struct ReadLine {
    source: String,
    out: Option<String>,
    icons: Option<String>,
    check: bool,
}

/// The words a printed build line runs its build with.
fn words_in(line: &str) -> Option<&'static str> {
    [" experimental theme compile ", " theme build "].into_iter().find(|w| line.contains(w))
}

fn read_line(line: &str) -> Option<ReadLine> {
    let words = words_in(line)?;
    let at = line.find(words)? + words.len();
    let args = crate::commands::experimental::theme_editor::edit::split_command(&line[at..])?;
    let mut r = ReadLine { source: String::new(), out: None, icons: None, check: false };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--check" {
            r.check = true;
        } else if a == "--out" {
            i += 1;
            r.out = args.get(i).cloned();
        } else if a == "--icons-specifier" {
            i += 1;
            r.icons = args.get(i).cloned();
        } else if a.starts_with('-') || !r.source.is_empty() {
            return None;
        } else {
            r.source = a.clone();
        }
        i += 1;
    }
    (!r.source.is_empty()).then_some(r)
}

/// `editorFollowCompile(err, cwd)`: a refused compile whose first suggestion
/// is another compile: that compile is run through compile's own checks
/// before it is offered, and each repair a refusal of it offers is folded
/// into the one line. An --out outside the working folder is dropped, and
/// the reason says why; when the rest cannot be repaired, the reason says so.
pub fn follow_compile(mut e: BuildError, cwd: &str) -> Result<BuildError, ApiError> {
    let Some(first) = e.suggestions.first().cloned() else { return Ok(e) };
    if first.name.starts_with("cd ") || words_in(&first.name).is_none() {
        return Ok(e);
    }
    let is_compile = |line: &str| line.starts_with("cd ") || words_in(line).is_some();
    let mut out_dropped: Option<String> = None;
    let mut check = |line: &str| -> Result<Option<BuildError>, ApiError> {
        if line.starts_with("cd ") {
            return Ok(None);
        }
        let Some(r) = read_line(line) else { return Ok(None) };
        let run = RunMode { check: r.check, family: false, icons_specifier: r.icons.clone(), out: r.out.clone() };
        let mode = BuildMode { check: r.check, out: truthy(&r.out), icons_specifier: truthy(&r.icons) };
        if let Some(refused) = compile_problem(&[r.source.clone()], &run, cwd)?.or_else(|| build_input_problem(&r.source, &mode, cwd)) {
            return Ok(Some(refused));
        }
        if let Some(o) = truthy(&r.out) {
            if refused_output(&np::resolve(&[cwd, &o]), cwd) {
                out_dropped = Some(o.clone());
                return Ok(Some(
                    err(format!("--out {o} is outside the working folder"), "")
                        .with(vec![Suggestion::new(compile_suggestion(&[r.source.clone()], r.check, &None, &r.icons, cwd), "do this instead")]),
                ));
            }
        }
        Ok(None)
    };
    // `followLine(line, check, isRepair)`.
    let mut tried = vec![first.name.clone()];
    let mut now = first.name.clone();
    let why = loop {
        let Some(refused) = check(&now)? else { break None };
        let again = refused.suggestions.iter().any(|x| x.name == now);
        let next = if again { None } else { refused.suggestions.iter().find(|x| is_compile(&x.name) && !tried.contains(&x.name)).map(|x| x.name.clone()) };
        match next {
            Some(n) => {
                now = n;
                tried.push(now.clone());
            }
            None => break Some(regress::Regex::new(r"\s*Nothing was changed\.$").expect("regex").find(&refused.message).map_or(refused.message.clone(), |m| refused.message[..m.start()].to_string())),
        }
    };
    if now == first.name {
        return Ok(e);
    }
    let lead = match &out_dropped {
        Some(o) if !now.contains(" --out ") => {
            format!("do this instead, without --out: {o} is outside the working folder, where a build may not write, so the outputs go beside the source")
        }
        _ => first.reason.clone().unwrap_or_default(),
    };
    let mut reason = vec![lead];
    if let Some(w) = why {
        reason.push(format!("it is still refused: {w}"));
    }
    let rest: Vec<Suggestion> = e.suggestions.drain(1..).filter(|x| x.name != now).collect();
    e.suggestions = std::iter::once(Suggestion { name: now, reason: Some(reason.join("; ")) }).chain(rest).collect();
    Ok(e)
}

/// `editorThemeHold(files, options)`: the locks of the editor themes among
/// the files, held while `compile` builds or checks them. Outside an app
/// the command is refused before anything runs.
pub fn hold(_files: &[String], cwd: &str, _check: bool, _out: Option<&str>) -> Result<(), ApiError> {
    project_root(cwd)?;
    // TEMP: replace with the editor's lock and app copy writer: an editor
    // theme among the files is built under its theme lock, and its app copy
    // is written after the build.
    Ok(())
}

/// `editorThemeRefusal(err, cwd)`: a clearer refusal for a theme the
/// editor made, named to list, add, use, remove or eject; none for any
/// other refusal.
pub fn theme_refusal(e: &ApiError, inv: &Invocation) -> Result<Option<ApiError>, ApiError> {
    let unknown = regress::Regex::with_flags("unknown theme|is not added|not a theme package", "i").expect("regex");
    if e.code != "ERR_UNKNOWN_THEME" && unknown.find(&e.message).is_none() {
        return Ok(None);
    }
    let cwd = inv.cwd.to_string_lossy().into_owned();
    let root = project_root(&cwd)?;
    let named = regress::Regex::new(r#""([^"]+)"|'([^']+)'"#).expect("regex");
    let typed = named.find(&e.message).and_then(|m| m.group(1).or(m.group(2)).map(|g| e.message[g].to_string()));
    let word = typed.as_deref().map(crate::commands::experimental::theme_editor::names::typed_theme_name).unwrap_or_default();
    let slug = if word.is_empty() { None } else { editor_theme_at(&root, &word).map(|(_, slug)| slug) };
    let Some(slug) = slug else { return Ok(None) };
    let verb = inv.argv.iter().find(|a| ["list", "add", "use", "remove", "eject"].contains(&a.as_str())).cloned();
    if verb.as_deref() == Some("eject") {
        return Ok(Some(ApiError::with(
            &format!("{slug} is a theme the editor made: its source is yours already, themes/{slug}/{slug}.theme.ts (your edits there survive every change), and the editor changes the rest. eject copies a theme package's source into the app, so it has nothing to do for {slug}."),
            vec![Suggestion::new(run_line(&cwd, &format!("experimental theme editor show {slug}")), "the theme as it is now")],
            "ERR_UNKNOWN_THEME",
        )));
    }
    let copy_there = !crate::commands::experimental::theme_editor::settings::folder_is_empty(std::path::Path::new(&np::join(&[&root, "src", "themes", &slug])));
    let typed = typed.unwrap_or_default();
    if let (true, Some(verb)) = (copy_there, &verb) {
        if typed != slug {
            let path_like = regress::Regex::with_flags(r"[\\/]|\.[a-z]+$", "i").expect("regex").find(&typed).is_some();
            return Ok(Some(ApiError::with(
                &format!("\"{typed}\" is {}; the theme commands take the theme's name: {slug}.", if path_like { "a path" } else { "not the theme's name" }),
                vec![Suggestion::new(run_line(&cwd, &format!("theme {verb} {slug}")), "the same, by name")],
                "ERR_UNKNOWN_THEME",
            )));
        }
    }
    // TEMP: replace with the port of preview's addWiring: an editor theme
    // with no app copy yet is refused with the steps that wire it in.
    Ok(None)
}

/// `outSkipsCopy(root, slug, cwd, {check, out})`: why an editor theme's app
/// copy was not written, or checked, by a build with --out elsewhere.
fn out_skips_copy(root: &str, slug: &str, cwd: &str, check: bool, out: &Option<String>) -> Option<String> {
    if out_is_default(root, slug, cwd, out) {
        return None;
    }
    Some(if check {
        format!("--check with --out checks only the files --out names: themes/{slug}/ and {slug}'s app copy in src/themes/{slug}/ are not checked. Check without --out to check them.")
    } else {
        format!("--out builds only the files it names: themes/{slug}/ and {slug}'s app copy in src/themes/{slug}/ were not written. Compile without --out to write them.")
    })
}

/// `editorBuildExtra(file, cwd, opts)`: for `compile` of an editor theme,
/// what its result adds about the app copy; none for any other file.
pub fn build_extra(file: &str, cwd: &str, extra: &crate::commands::theme::words::ExtraOptions) -> Result<Option<crate::json::Map<String, crate::json::Value>>, ApiError> {
    let root = project_root(cwd)?;
    let abs = np::resolve(&[cwd, file]);
    let slug = app_copy_theme(&root, &abs).or_else(|| editor_theme_at(&root, &abs).map(|(_, slug)| slug).filter(|slug| editor_own_file(slug, file)));
    let Some(slug) = slug else { return Ok(None) };
    if let Some(skipped) = out_skips_copy(&root, &slug, cwd, extra.check, &extra.out) {
        let mut m = crate::json::Map::new();
        m.insert("appCopySkipped".into(), crate::json::Value::String(skipped));
        return Ok(Some(m));
    }
    // TEMP: replace with the editor's app copy reports: the --icons-specifier
    // warning, its phone and font notes, and a check of the app copy.
    Ok(None)
}

//! What the experimental theme group adds to `compile`: ports of the
//! compile hooks in api/theme-edit/_adapter.mjs.

use super::context::{project_root, theme_files};
use crate::cli::command::Suggestion;
use crate::discovery::nodepath as np;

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
    let has = |r: &str, slug: &str| np::exists(&theme_files(r, slug).settings);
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

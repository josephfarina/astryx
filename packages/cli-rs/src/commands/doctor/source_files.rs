//! The project's own source files, as doctor's scans list them (port of
//! `foundation/fs/project-source-files.mjs`).

use crate::discovery::nodepath as np;

pub const SOURCE_EXTENSIONS: &[&str] = &[".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts"];

/// Output folders a build writes beside a package's own package.json.
const ROOT_OUTPUT_DIRS: &[&str] = &["build", "coverage", "dist"];

const SKIP_DIRS: &[&str] = &[".git", ".next", "build", "coverage", "dist", "node_modules"];

/// The most files a listing returns before it stops reading folders.
pub const SOURCE_FILE_LIMIT: usize = 5000;

/// `MARKUP_PAGE`: an MDX or Astro page.
pub fn is_markup_page(file: &str) -> bool {
    file.ends_with(".mdx") || file.ends_with(".astro")
}

#[derive(Default)]
pub struct ListOptions<'a> {
    pub stylesheets: bool,
    pub pages: bool,
    pub markup: bool,
    pub output_at_roots_only: bool,
    /// Collects the links the walk does not follow, when given.
    pub skipped_links: Option<&'a mut Vec<String>>,
}

fn is_page_ext(ext: &str) -> bool {
    ext == ".html" || ext == ".htm"
}

/// `listProjectSourceFiles(root, generatedModule, options)`.
pub fn list_project_source_files(root: &str, generated: &str, mut options: ListOptions) -> Vec<String> {
    let mut files = Vec::new();
    let mut queue = std::collections::VecDeque::from([root.to_string()]);
    while files.len() < SOURCE_FILE_LIMIT {
        let Some(dir) = queue.pop_front() else { break };
        let Some(entries) = super::support::read_dir_sorted(&dir) else { continue };
        for e in entries {
            let file = np::join2(&dir, &e.name);
            if e.is_symlink {
                if let Some(links) = options.skipped_links.as_deref_mut() {
                    if !SKIP_DIRS.contains(&e.name.as_str()) {
                        let linked_folder = std::fs::metadata(&file).map(|m| m.is_dir()).unwrap_or(false);
                        let ext = np::extname(&e.name);
                        if linked_folder || SOURCE_EXTENSIONS.contains(&ext.as_str()) || is_markup_page(&e.name) {
                            links.push(file);
                        }
                    }
                }
                continue;
            }
            if e.is_dir {
                let skipped = SKIP_DIRS.contains(&e.name.as_str())
                    && !(options.output_at_roots_only
                        && ROOT_OUTPUT_DIRS.contains(&e.name.as_str())
                        && !np::exists(&np::join2(&dir, "package.json")));
                if !skipped && !e.name.starts_with(".astryx-") {
                    queue.push_back(file);
                }
            } else if e.is_file && file != generated {
                let ext = np::extname(&e.name);
                if SOURCE_EXTENSIONS.contains(&ext.as_str())
                    || (options.stylesheets && ext == ".css")
                    || (options.pages && is_page_ext(&ext))
                    || (options.markup && is_markup_page(&e.name))
                {
                    files.push(file);
                }
            }
        }
    }
    files
}

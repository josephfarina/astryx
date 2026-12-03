//! How Next reads a project's folders (`foundation/discovery/next-routes.mjs`):
//! whether a folder is a Next app, which folders hold its routes, and which
//! page already serves a URL.

use std::path::{Path, PathBuf};

/// `nextAppAt(dir)`: its package.json depends on `next`.
pub fn next_app_at(dir: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(dir.join("package.json")) else { return false };
    let Ok(pkg) = serde_json::from_str::<serde_json::Value>(&text) else { return false };
    ["dependencies", "devDependencies"].iter().any(|k| pkg.get(*k).and_then(|d| d.get("next")).map(truthy).unwrap_or(false))
}

fn truthy(v: &serde_json::Value) -> bool {
    use serde_json::Value::*;
    match v {
        Null => false,
        Bool(b) => *b,
        Number(n) => n.as_f64().map(|x| x != 0.0 && !x.is_nan()).unwrap_or(true),
        String(s) => !s.is_empty(),
        _ => true,
    }
}

/// The folders a Next app reads its routes from (`nextRouteFolders`).
#[derive(Debug, Clone, Default)]
pub struct RouteFolders {
    pub app: Option<&'static str>,
    pub pages: Option<&'static str>,
}

pub fn next_route_folders(dir: &Path) -> RouteFolders {
    let is_dir = |rel: &str| std::fs::metadata(dir.join(rel)).map(|m| m.is_dir()).unwrap_or(false);
    let app = if is_dir("app") {
        Some("app")
    } else if is_dir("src/app") {
        Some("src/app")
    } else {
        None
    };
    let pages = if is_dir("pages") {
        Some("pages")
    } else if is_dir("src/pages") {
        Some("src/pages")
    } else {
        None
    };
    RouteFolders { app, pages }
}

fn is_group(seg: &str) -> bool {
    seg.len() >= 2 && seg.starts_with('(') && seg.ends_with(')')
}

/// `urlSegments(app, dir)`: the URL a folder is served at, route groups dropped.
pub fn url_segments(app: &Path, dir: &Path) -> Vec<String> {
    let rel = crate::discovery::nodepath::relative(&app.to_string_lossy(), &dir.to_string_lossy());
    rel.split('/').filter(|s| !s.is_empty() && !is_group(s)).map(str::to_string).collect()
}

/// `[[...slug]]`.
fn catch_all(seg: &str) -> bool {
    let Some(inner) = seg.strip_prefix("[[...").and_then(|s| s.strip_suffix("]]")) else { return false };
    !inner.is_empty() && !inner.contains(']')
}

/// `page.(tsx|ts|jsx|js|mdx)` or `route.(tsx|ts|jsx|js)`.
fn route_file(name: &str) -> bool {
    if let Some(ext) = name.strip_prefix("page.") {
        return matches!(ext, "tsx" | "ts" | "jsx" | "js" | "mdx");
    }
    if let Some(ext) = name.strip_prefix("route.") {
        return matches!(ext, "tsx" | "ts" | "jsx" | "js");
    }
    false
}

/// `pagesRouterPage(cwd, url)`.
pub fn pages_router_page(cwd: &Path, url: &str) -> Option<PathBuf> {
    if url.is_empty() {
        return None;
    }
    for pages in [cwd.join("pages"), cwd.join("src").join("pages")] {
        for ext in ["tsx", "ts", "jsx", "js"] {
            for f in [format!("{url}.{ext}"), format!("{url}/index.{ext}")] {
                let full = join(&pages, &f);
                if full.exists() {
                    return Some(full);
                }
            }
        }
    }
    None
}

/// `path.join` for a relative tail, normalized as Node does.
fn join(base: &Path, rel: &str) -> PathBuf {
    PathBuf::from(crate::discovery::nodepath::join2(&base.to_string_lossy(), rel))
}

/// Directory entries in the order the OS lists them, as `readdirSync`.
fn entries(dir: &Path) -> Option<Vec<(String, bool)>> {
    let rd = std::fs::read_dir(dir).ok()?;
    Some(
        rd.filter_map(|e| e.ok())
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.file_type().map(|t| t.is_dir()).unwrap_or(false)))
            .collect(),
    )
}

/// `sameUrlPage(cwd, app, dir)`: a page or route handler Next serves at the
/// same URL as `dir`.
pub fn same_url_page(cwd: &Path, app: &Path, dir: &Path) -> Option<PathBuf> {
    let target = url_segments(app, dir);
    let url = target.join("/");
    let on_the_way = |folder: &Path| {
        let segs = url_segments(app, folder);
        let head: &[String] =
            if segs.last().map(|s| catch_all(s)).unwrap_or(false) { &segs[..segs.len() - 1] } else { &segs };
        head.len() <= target.len() && head.iter().zip(&target).all(|(a, b)| a == b)
    };
    let serves_url = |folder: &Path| {
        let segs = url_segments(app, folder);
        segs.join("/") == url || (segs.last().map(|s| catch_all(s)).unwrap_or(false) && segs[..segs.len() - 1].join("/") == url)
    };
    fn walk(
        folder: &Path,
        dir: &Path,
        on_the_way: &dyn Fn(&Path) -> bool,
        serves_url: &dyn Fn(&Path) -> bool,
    ) -> Option<PathBuf> {
        for (name, is_dir) in entries(folder)? {
            let full = folder.join(&name);
            if is_dir {
                if name.starts_with('_') || name.starts_with('@') || name == "node_modules" || full == dir || !on_the_way(&full) {
                    continue;
                }
                if let Some(hit) = walk(&full, dir, on_the_way, serves_url) {
                    return Some(hit);
                }
            } else if route_file(&name) && serves_url(folder) {
                return Some(full);
            }
        }
        None
    }
    if let Some(list) = entries(dir) {
        for (name, is_dir) in list {
            if !is_dir {
                if route_file(&name) && name != "page.tsx" {
                    return Some(dir.join(&name));
                }
            } else if catch_all(&name) {
                match entries(&dir.join(&name)) {
                    Some(inner) => {
                        for (n, _) in inner {
                            if route_file(&n) {
                                return Some(dir.join(&name).join(n));
                            }
                        }
                    }
                    // A read failure ends the folder's own check, as the JS try block does.
                    None => break,
                }
            }
        }
    }
    walk(app, dir, &on_the_way, &serves_url).or_else(|| pages_router_page(cwd, &url))
}

fn has_layout(dir: &Path) -> bool {
    entries(dir).unwrap_or_default().iter().any(|(f, _)| {
        f.strip_prefix("layout.").map(|e| matches!(e, "tsx" | "ts" | "jsx" | "js")).unwrap_or(false)
    })
}

/// `nestedRootLayouts(app)`: the folders that hold a root layout when the
/// routes folder has none of its own.
pub fn nested_root_layouts(app: &Path) -> Vec<PathBuf> {
    if has_layout(app) {
        return Vec::new();
    }
    let mut out: Vec<PathBuf> = Vec::new();
    fn look(dir: &Path, top: bool, out: &mut Vec<PathBuf>) {
        for (name, is_dir) in entries(dir).unwrap_or_default() {
            if !is_dir {
                continue;
            }
            let sub = dir.join(&name);
            let group = name.len() > 2 && name.starts_with('(') && name.ends_with(')');
            if !top && !group {
                continue;
            }
            if has_layout(&sub) {
                out.push(sub);
            } else if group {
                look(&sub, false, out);
            }
        }
    }
    look(app, true, &mut out);
    // `Array#sort`: UTF-16 code unit order.
    out.sort_by(|a, b| {
        let a: Vec<u16> = a.to_string_lossy().encode_utf16().collect();
        let b: Vec<u16> = b.to_string_lossy().encode_utf16().collect();
        a.cmp(&b)
    });
    out
}

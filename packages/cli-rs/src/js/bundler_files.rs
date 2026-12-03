//! A theme module load's bundler files (foundation/fs/module-loader.mjs
//! `withEmptyStylesheets`, on a Node with module hooks): inside the load, a
//! module that resolves to a stylesheet loads as an empty module, one that
//! resolves to an asset as a module whose default export is the file's URL,
//! and, when the caller asks, a stylesheet import that names no file yet
//! loads empty and is recorded. Loads outside the call do not change.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[derive(Default)]
struct Load {
    unbuilt: Option<Vec<PathBuf>>,
    imported: Vec<PathBuf>,
}

thread_local! {
    static LOAD: RefCell<Option<Load>> = const { RefCell::new(None) };
}

/// What one load met: the stylesheets it imports that are not there yet
/// (when asked for), and the stylesheets that are there and loaded empty.
#[derive(Debug, Default, Clone)]
pub struct BundlerFiles {
    pub unbuilt: Vec<PathBuf>,
    pub imported: Vec<PathBuf>,
}

/// Run `f` as a theme module load. With `unbuilt`, a stylesheet import that
/// names no file yet loads empty and is recorded.
pub fn with_empty_stylesheets<R>(unbuilt: bool, f: impl FnOnce() -> R) -> (R, BundlerFiles) {
    let prev = LOAD.with(|l| l.borrow_mut().replace(Load { unbuilt: unbuilt.then(Vec::new), imported: Vec::new() }));
    let r = f();
    let load = LOAD.with(|l| std::mem::replace(&mut *l.borrow_mut(), prev)).unwrap_or_default();
    (r, BundlerFiles { unbuilt: load.unbuilt.unwrap_or_default(), imported: load.imported })
}

pub(crate) fn active() -> bool {
    LOAD.with(|l| l.borrow().is_some())
}

fn ext_of(p: &str) -> String {
    let base = p.rsplit(['/', '\\']).next().unwrap_or(p);
    base.rfind('.').map(|i| base[i + 1..].to_ascii_lowercase()).unwrap_or_default()
}

/// `STYLESHEET_FILE`: a stylesheet an app's bundler compiles.
pub fn is_stylesheet(p: &str) -> bool {
    matches!(ext_of(p).as_str(), "css" | "scss" | "sass" | "less" | "styl" | "stylus" | "pcss" | "postcss" | "sss")
}

/// `ASSET_FILE`: a file an app's bundler emits and gives a module its URL for.
pub fn is_asset(p: &str) -> bool {
    matches!(
        ext_of(p).as_str(),
        "svg" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "ico" | "bmp" | "woff" | "woff2" | "ttf" | "otf" | "eot"
    )
}

/// The module source a resolved file loads as inside a load, or None to load
/// it as usual. A stylesheet is recorded as imported.
pub(crate) fn load_source(path: &Path) -> Option<String> {
    if !active() {
        return None;
    }
    let s = path.to_string_lossy();
    if is_stylesheet(&s) {
        LOAD.with(|l| {
            if let Some(load) = l.borrow_mut().as_mut() {
                if !load.imported.contains(&path.to_path_buf()) {
                    load.imported.push(path.to_path_buf());
                }
            }
        });
        return Some(String::new());
    }
    if is_asset(&s) {
        let mut url = String::new();
        crate::json::quote(&mut url, &super::resolve::path_to_file_url(path));
        return Some(format!("export default {url};"));
    }
    None
}

/// `resolveUnbuiltStylesheet`: for an import Node cannot find inside a load,
/// the file it loads instead, or None to fail as before. `Ok(file)` loads that
/// file; `Err(file)` is an unbuilt stylesheet, recorded, that loads empty.
pub(crate) fn unresolved(spec: &str, from: &Path) -> Option<Result<PathBuf, PathBuf>> {
    if !active() {
        return None;
    }
    let is_file = |p: &Path| p.is_file();
    if Path::new(spec).is_absolute() && is_file(Path::new(spec)) {
        return Some(Ok(PathBuf::from(spec)));
    }
    let query = spec.rfind('?');
    let slash = spec.rfind('/');
    let bare = match (query, slash) {
        (Some(q), Some(s)) if q > s => &spec[..q],
        (Some(q), None) => &spec[..q],
        _ => spec,
    };
    let records = LOAD.with(|l| l.borrow().as_ref().map_or(false, |x| x.unbuilt.is_some()));
    if !records || !is_stylesheet(bare) {
        return None;
    }
    let file = if Path::new(bare).is_absolute() {
        PathBuf::from(bare)
    } else {
        let dir = from.parent()?;
        PathBuf::from(crate::discovery::nodepath::resolve(&[&dir.to_string_lossy(), bare]))
    };
    if is_file(&file) {
        return Some(Ok(file));
    }
    LOAD.with(|l| {
        if let Some(Some(list)) = l.borrow_mut().as_mut().map(|x| x.unbuilt.as_mut()) {
            if !list.contains(&file) {
                list.push(file.clone());
            }
        }
    });
    Some(Err(file))
}

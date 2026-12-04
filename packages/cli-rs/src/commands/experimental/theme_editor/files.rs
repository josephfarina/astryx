//! The writes a build makes and their rollback (`writeWhole` of
//! `_palette.mjs`; `track`, `hashDir`, `ownFiles`, `isEditorFile`,
//! `snapshotDir` and `restoreWritten` of `_settings.mjs`). A step is
//! tracked by hashing the editor's own files of the theme folder before and
//! after it: what changed is what the run wrote, and a failed change puts
//! back exactly that.

use super::err::{aerr, R};
use super::jsr;
use crate::cli::command::Suggestion;
use crate::discovery::package_manager::quote_command_argument;
use indexmap::IndexMap;
use std::path::{Path, PathBuf};

/// What a run wrote: each file and the hash it left (None: it removed it).
pub type Wrote = IndexMap<PathBuf, Option<String>>;

fn sha256_hex(b: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
}

fn mtime_ms(st: &std::fs::Metadata) -> f64 {
    use std::os::unix::fs::MetadataExt;
    st.mtime() as f64 * 1e3 + st.mtime_nsec() as f64 / 1e6
}

thread_local! {
    /// `STARTED_AT`: when this process started.
    static STARTED_AT: f64 = now_ms();
}

fn is_alive(pid: i64) -> bool {
    // `process.kill(pid, 0)` succeeds, or fails with EPERM.
    unsafe { libc::kill(pid as i32, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
}

/// `sweepTemps(dir)`: the editor's own temp files a stopped command left.
fn sweep_temps(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    for n in names {
        let p = dir.join(&n);
        if jsr::test(r"^\..+\.tmp-[\w-]+$", "", &n) {
            if let Ok(st) = std::fs::symlink_metadata(&p) {
                if st.is_file() && now_ms() - mtime_ms(&st) >= 10.0 * 60_000.0 {
                    let _ = std::fs::remove_file(&p);
                }
            }
            continue;
        }
        let m = jsr::exec(r"^\..+\.astryx-(\d+)-[a-z0-9]+\.tmp$", "", &n).or_else(|| jsr::exec(r"^\.[\w-]+\.part-(\d+)\.png$", "", &n));
        let Some(m) = m else { continue };
        let Ok(st) = std::fs::symlink_metadata(&p) else { continue };
        if !st.is_file() {
            continue;
        }
        let pid: i64 = m[1].as_deref().unwrap_or("0").parse().unwrap_or(0);
        let own = pid == std::process::id() as i64;
        let young = now_ms() - mtime_ms(&st) < 10.0 * 60_000.0;
        let started = STARTED_AT.with(|s| *s);
        if if own { mtime_ms(&st) >= started && young } else { is_alive(pid) && young } {
            continue;
        }
        let _ = std::fs::remove_file(&p);
    }
}

/// `tempFor(file)`.
fn temp_for(file: &Path) -> PathBuf {
    let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tag = format!("{}{}", super::parts::random_suffix(), &super::parts::random_suffix()[..2]);
    file.with_file_name(format!(".{name}.astryx-{}-{tag}.tmp", std::process::id()))
}

/// The last three parts of a path, as the refusals name it.
fn short(file: &Path) -> String {
    let base = |p: Option<&Path>| p.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let dir = file.parent();
    [base(dir.and_then(|d| d.parent())), base(dir), base(Some(file))].join("/")
}

/// `writeWhole(file, text)`: written beside the file and renamed in; the
/// same bytes already there are not written again.
pub fn write_whole(file: &Path, text: impl AsRef<[u8]>) -> R<()> {
    let text = text.as_ref();
    if std::fs::symlink_metadata(file).map(|s| s.is_dir()).unwrap_or(false) {
        return Err(aerr(
            format!("{} is a folder, so the editor cannot write that file there. Rename or move the folder, then run the command again.", short(file)),
            vec![Suggestion {
                name: format!("ls -la {}", quote_command_argument(&file.to_string_lossy())),
                reason: Some("see what is in the folder; move or rename it, then run the same command again".into()),
            }],
            "ERR_WRITE_FAILED",
        ));
    }
    if let Some(kind) = crate::commands::theme_build::source::irregular_file_kind(&file.to_string_lossy()).filter(|k| *k != "a folder") {
        return Err(aerr(format!("{} is {kind}, not a file, so the editor writes nothing over it. Move it, then run the command again.", short(file)), vec![], "ERR_WRITE_FAILED"));
    }
    if let Ok(st) = std::fs::symlink_metadata(file) {
        if st.is_file() && st.len() == text.len() as u64 && std::fs::read(file).map(|b| b == text).unwrap_or(false) {
            return Ok(());
        }
    }
    if let Some(dir) = file.parent() {
        sweep_temps(dir);
    }
    let tmp = temp_for(file);
    let r = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, file));
    let _ = std::fs::remove_file(&tmp);
    r.map_err(|e| io_fail(&e, file))
}

/// A write that failed, with the error code Node gives it (`ENOSPC`, …).
pub fn io_fail(e: &std::io::Error, file: &Path) -> super::err::Fail {
    let code = match e.raw_os_error() {
        Some(libc::ENOSPC) => "ENOSPC",
        Some(libc::EACCES) => "EACCES",
        Some(libc::EPERM) => "EPERM",
        Some(libc::EROFS) => "EROFS",
        Some(libc::EIO) => "EIO",
        Some(libc::EISDIR) => "EISDIR",
        _ => "",
    };
    aerr(format!("{}, open '{}'", e, file.display()), vec![], code)
}

/// `EDITOR_SUFFIXES`.
const EDITOR_SUFFIXES: [&str; 9] = ["settings.ts", "settings.json", "css", "css.d.ts", "js", "d.ts", "variants.d.ts", "history.json", "pictures.json"];

/// `isEditorPage(n, recorded)`.
pub fn is_editor_page(n: &str, recorded: &crate::json::Value) -> bool {
    let groups: Vec<String> = super::tables::data()["showcaseGroups"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let mut pages: Vec<String> = vec!["preview.html".into(), "sheet.html".into()];
    pages.extend(groups.iter().map(|g| format!("sheet-{g}.html")));
    let mut bases: Vec<String> = vec!["preview".into(), "sheet".into()];
    bases.extend(groups.iter().map(|g| format!("sheet-{g}")));
    for b in bases {
        pages.push(format!("{b}.png"));
        pages.push(format!("{b}-dark.png"));
    }
    pages.iter().any(|p| p == n) || recorded.as_object().map(|m| m.contains_key(n)).unwrap_or(false)
}

/// `isEditorFile(slug, n, recorded)`.
pub fn is_editor_file(slug: &str, n: &str, recorded: &crate::json::Value) -> bool {
    EDITOR_SUFFIXES.iter().any(|x| n == format!("{slug}.{x}")) || is_editor_page(n, recorded) || jsr::test(r"^palette\.config(\.damaged(-\d+)?)?\.json$", "", n)
}

/// `readRecordIn(dir, slug)`: the theme's pictures record.
pub fn read_record_in(dir: &Path, slug: &str) -> crate::json::Value {
    let file = dir.join(format!("{slug}.pictures.json"));
    match crate::commands::experimental::theme::preview::read_regular_file(&file.to_string_lossy()).ok().and_then(|t| crate::js::jsonparse::parse(&t).ok()) {
        Some(v) if v.is_object() => v,
        _ => crate::json::Value::Object(Default::default()),
    }
}

/// `ownFiles(dir)`: the files of a theme folder the editor writes.
pub fn own_files(dir: &Path) -> Vec<PathBuf> {
    if !std::fs::symlink_metadata(dir).map(|s| s.is_dir()).unwrap_or(false) {
        return vec![];
    }
    let slug = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let recorded = read_record_in(dir, &slug);
    let mut out = vec![];
    let list = |d: &Path| -> Vec<(String, bool)> {
        let mut v: Vec<(String, bool)> = std::fs::read_dir(d).map(|rd| rd.flatten().map(|e| (e.file_name().to_string_lossy().to_string(), e.file_type().map(|t| t.is_file()).unwrap_or(false))).collect()).unwrap_or_default();
        v.sort();
        v
    };
    for (n, file) in list(dir) {
        if file && is_editor_file(&slug, &n, &recorded) {
            out.push(dir.join(n));
        }
    }
    let tokens = dir.join("tokens");
    if std::fs::symlink_metadata(&tokens).map(|s| s.is_dir()).unwrap_or(false) {
        for (n, file) in list(&tokens) {
            if file && n.starts_with(&format!("{slug}.palette")) {
                out.push(tokens.join(n));
            }
        }
    }
    out
}

/// `hashDir(dir)`.
fn hash_dir(dir: &Path) -> IndexMap<PathBuf, String> {
    own_files(dir).into_iter().filter_map(|p| std::fs::read(&p).ok().map(|b| (p, sha256_hex(&b)))).collect()
}

/// `track(dir, wrote, fn)`: a step, with what it wrote recorded.
pub fn track<T>(dir: &Path, wrote: &mut Wrote, f: impl FnOnce() -> R<T>) -> R<T> {
    let before = hash_dir(dir);
    let slug = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let theme = dir.join(format!("{slug}.theme.ts"));
    let theme_was_there = theme.exists();
    let r = f();
    let mut after = hash_dir(dir);
    if !theme_was_there && theme.exists() {
        if let Ok(b) = std::fs::read(&theme) {
            after.insert(theme, sha256_hex(&b));
        }
    }
    for (p, h) in &after {
        if before.get(p) != Some(h) {
            wrote.insert(p.clone(), Some(h.clone()));
        }
    }
    for p in before.keys() {
        if !after.contains_key(p) {
            wrote.insert(p.clone(), None);
        }
    }
    r
}

/// One file of a snapshot: its bytes and times.
pub struct Snap {
    bytes: Vec<u8>,
    atime: std::time::SystemTime,
    mtime: std::time::SystemTime,
}

/// `snapshotDir(dir)`: the editor's own files under `dir` and their
/// folders' times.
#[derive(Default)]
pub struct DirSnapshot {
    files: IndexMap<PathBuf, Snap>,
    folders: IndexMap<PathBuf, (std::time::SystemTime, std::time::SystemTime)>,
}

fn times(p: &Path) -> Option<(std::time::SystemTime, std::time::SystemTime)> {
    let st = std::fs::metadata(p).ok()?;
    Some((st.accessed().ok()?, st.modified().ok()?))
}

/// `snapshotDir(dir)`.
pub fn snapshot_dir(dir: &Path) -> DirSnapshot {
    let mut out = DirSnapshot::default();
    for p in own_files(dir) {
        let (Ok(bytes), Some((atime, mtime))) = (std::fs::read(&p), times(&p)) else { continue };
        out.files.insert(p.clone(), Snap { bytes, atime, mtime });
        if let Some(parent) = p.parent() {
            if let Some(t) = times(parent) {
                out.folders.insert(parent.to_path_buf(), t);
            }
        }
    }
    if dir.exists() {
        if let Some(t) = times(dir) {
            out.folders.insert(dir.to_path_buf(), t);
        }
    }
    out
}

fn set_times(p: &Path, atime: std::time::SystemTime, mtime: std::time::SystemTime) -> std::io::Result<()> {
    let f = std::fs::File::options().write(true).open(p).or_else(|_| std::fs::File::open(p))?;
    f.set_times(std::fs::FileTimes::new().set_accessed(atime).set_modified(mtime))
}

/// `restoreWritten(was, wrote)`: what this run wrote put back; the files
/// that could not be, and those changed since.
pub fn restore_written(was: &DirSnapshot, wrote: &Wrote) -> (Vec<String>, Vec<String>) {
    let mut failed = vec![];
    let mut skipped = vec![];
    let base = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    for (p, h) in wrote {
        let st = std::fs::symlink_metadata(p).ok();
        if st.as_ref().map(|s| s.file_type().is_symlink()).unwrap_or(false) {
            skipped.push(base(p));
            continue;
        }
        let cur = if st.as_ref().map(|s| s.is_file()).unwrap_or(false) { std::fs::read(p).ok().map(|b| sha256_hex(&b)) } else { None };
        if cur != *h {
            skipped.push(base(p));
            continue;
        }
        let r = match was.files.get(p) {
            Some(old) => {
                if let Some(d) = p.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                write_whole(p, &old.bytes).map_err(|_| ()).and_then(|_| set_times(p, old.atime, old.mtime).map_err(|_| ()))
            }
            None => match std::fs::remove_file(p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(()),
                _ => Ok(()),
            },
        };
        if r.is_err() {
            failed.push(base(p));
        }
    }
    if !wrote.is_empty() {
        for (p, old) in &was.files {
            if wrote.contains_key(p) {
                continue;
            }
            if let Ok(st) = std::fs::symlink_metadata(p) {
                if st.is_file() && st.modified().ok() != Some(old.mtime) && std::fs::read(p).map(|b| b == old.bytes).unwrap_or(false) && set_times(p, old.atime, old.mtime).is_err() {
                    failed.push(base(p));
                }
            }
        }
        for (dir, (a, m)) in &was.folders {
            let _ = set_times(dir, *a, *m);
        }
    }
    (failed, skipped)
}

/// Why `writeWhole` did not write: a refusal (a folder or a pipe, device or
/// socket at the path), or a failed file operation and the path it names.
#[derive(Debug)]
pub enum WriteError {
    Refused(super::err::AErr),
    Io(std::io::Error, std::path::PathBuf),
}

impl From<WriteError> for super::err::Fail {
    fn from(e: WriteError) -> Self {
        match e {
            WriteError::Refused(a) => super::err::Fail::A(a),
            WriteError::Io(e, _) => plain(e.to_string()),
        }
    }
}

/// `writeWhole(file, text)` (`_palette.mjs`) without the record: a temp file
/// beside it, renamed into place, so a link there is replaced, never
/// written through, and a stopped write leaves the old file. The same bytes
/// already there are not written again.
// TEMP: the editor lane adds sweepTemps and refuseIfLockLost before the write.
pub fn write_file_whole(file: &Path, bytes: &[u8]) -> Result<(), WriteError> {
    use crate::discovery::package_manager::quote_command_argument;
    let base = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let dir = file.parent().unwrap_or(Path::new(""));
    let shown = format!("{}/{}/{}", base(dir.parent().unwrap_or(Path::new(""))), base(dir), base(file));
    if std::fs::symlink_metadata(file).map(|m| m.is_dir()).unwrap_or(false) {
        return Err(WriteError::Refused(super::err::AErr {
            message: format!("{shown} is a folder, so the editor cannot write that file there. Rename or move the folder, then run the command again."),
            suggestions: vec![super::err::sugg(format!("ls -la {}", quote_command_argument(&file.to_string_lossy())), "see what is in the folder; move or rename it, then run the same command again")],
            code: "ERR_WRITE_FAILED".into(),
        }));
    }
    if let Some(kind) = crate::commands::theme_build::source::irregular_file_kind(&file.to_string_lossy()).filter(|k| *k != "a folder") {
        return Err(WriteError::Refused(super::err::AErr {
            message: format!("{shown} is {kind}, not a file, so the editor writes nothing over it. Move it, then run the command again."),
            suggestions: vec![],
            code: "ERR_WRITE_FAILED".into(),
        }));
    }
    if std::fs::symlink_metadata(file).map(|m| m.is_file() && m.len() == bytes.len() as u64).unwrap_or(false) && std::fs::read(file).map(|b| b == bytes).unwrap_or(false) {
        return Ok(());
    }
    let tmp = dir.join(format!(".{}.astryx-{}-{}.tmp", base(file), std::process::id(), random_base36(8)));
    let result = std::fs::write(&tmp, bytes).map_err(|e| WriteError::Io(e, tmp.clone())).and_then(|_| std::fs::rename(&tmp, file).map_err(|e| WriteError::Io(e, tmp.clone())));
    let _ = std::fs::remove_file(&tmp);
    result
}

/// `Math.random().toString(36).slice(2, 2 + n)`: n letters and digits.
fn random_base36(n: usize) -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    let mut x = h.finish();
    (0..n)
        .map(|_| {
            let d = (x % 36) as u32;
            x /= 36;
            std::char::from_digit(d, 36).unwrap()
        })
        .collect()
}

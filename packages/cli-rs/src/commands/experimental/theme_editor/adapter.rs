//! Port of the editor adapter's run frame (`_adapter.mjs`): each command
//! runs at the project root, holding the theme's lock, with paths in its
//! reply that work from where it ran; and `themeCacheRoot`
//! (`_project.mjs`), where the locks and caches live.

use super::err::{aerr, sugg, Fail, R};
use super::jsr;
use super::project::{project_root, refuse_plug_and_play, rel, s};
use crate::discovery::package_manager::quote_command_argument;
use std::path::{Path, PathBuf};

/// `nodeModulesRoot(dir)`.
pub fn node_modules_root(dir: &Path) -> Option<PathBuf> {
    let mut d = crate::js::resolve::normalize(&std::env::current_dir().unwrap_or_default().join(dir));
    loop {
        if d.join("node_modules").exists() {
            return Some(d);
        }
        match d.parent() {
            Some(u) if u != d => d = u.to_path_buf(),
            _ => return None,
        }
    }
}

/// `themeCacheRoot(dir)`.
pub fn theme_cache_root(dir: &Path) -> Option<PathBuf> {
    if super::project::plug_and_play_above(dir) {
        return None;
    }
    let core = PathBuf::from(crate::discovery::paths::find_project_core_dir(&s(dir))?);
    let scope = core.parent()?;
    let modules = scope.parent()?;
    if scope.file_name().map(|n| n == "@astryxdesign").unwrap_or(false) && modules.file_name().map(|n| n == "node_modules").unwrap_or(false) {
        return Some(modules.join(".cache").join("astryx-theme"));
    }
    node_modules_root(dir).map(|own| own.join("node_modules").join(".cache").join("astryx-theme"))
}

/// `lockName(name)`.
pub fn lock_name(name: &str) -> String {
    let cleaned = jsr::replace("[^a-z0-9-]", "gi", name, "_");
    format!("theme-{}", jsr::slice16(&cleaned, 0, 80))
}

/// `lockDir(root)`.
fn lock_dir(root: &Path) -> R<Option<PathBuf>> {
    if crate::discovery::release::is_outside_project(&s(root)) {
        return Ok(None);
    }
    let Some(cache) = theme_cache_root(root) else { return Ok(None) };
    let dir = cache.join("locks");
    let made = std::fs::create_dir_all(&dir).and_then(|_| {
        let c = std::ffi::CString::new(s(&dir)).unwrap_or_default();
        if unsafe { libc::access(c.as_ptr(), libc::W_OK) } != 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    });
    match made {
        Ok(()) => Ok(Some(dir)),
        Err(e) => Err(aerr(
            format!(
                "Could not write {} ({}), where the lock that keeps two commands on one theme apart is kept. Fix its permission, then run the command again. Nothing was changed.",
                rel(root, &dir),
                io_code(&e)
            ),
            vec![sugg(format!("ls -ld {}", quote_command_argument(&s(&dir))), "see who owns the lock folder")],
            "ERR_WRITE_FAILED",
        )),
    }
}

/// Node's error code for an I/O error (`EACCES`, `ENOENT`...).
pub fn io_code(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(libc::EACCES) => "EACCES",
        Some(libc::EPERM) => "EPERM",
        Some(libc::ENOENT) => "ENOENT",
        Some(libc::ENOSPC) => "ENOSPC",
        Some(libc::EROFS) => "EROFS",
        Some(libc::EIO) => "EIO",
        Some(libc::ENOTDIR) => "ENOTDIR",
        Some(libc::EEXIST) => "EEXIST",
        Some(libc::EISDIR) => "EISDIR",
        _ => match e.kind() {
            std::io::ErrorKind::PermissionDenied => "EACCES",
            std::io::ErrorKind::NotFound => "ENOENT",
            _ => "EIO",
        },
    }
    .to_string()
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").map(|s| s.trim_end_matches('\n').to_string()).unwrap_or_default()
}

/// Whether a lock folder is held by a command still running: its owner a
/// live process on this host, or on another host. Any other was left by a
/// command that stopped, and is taken over.
fn held_by_live(lock: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(lock.join("owner.json")) else { return true };
    let Ok(owner) = serde_json::from_str::<serde_json::Value>(&text) else { return true };
    let pid = owner.get("pid").and_then(|p| p.as_i64()).unwrap_or(0);
    let host = owner.get("host").and_then(|h| h.as_str()).unwrap_or("");
    host != hostname() || (pid > 0 && Path::new(&format!("/proc/{pid}")).exists())
}

/// The command's own words, for a refusal of a busy lock that suggests
/// running it again.
pub enum Again {
    None,
    Line(String),
    /// Its words are not cloned yet: the busy refusal is not cloned either.
    Unported,
}

/// `withFolderLock(lock, fn)`: take the lock folder (waiting up to 30
/// seconds for another command to end), run, and remove it.
fn with_folder_lock<T>(lock: &Path, again: &Again, root: &Path, name: &str, f: impl FnOnce() -> R<T>) -> R<T> {
    let mut waited = 0u64;
    loop {
        match std::fs::create_dir(lock) {
            Ok(()) => break,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if !held_by_live(lock) {
                    let _ = std::fs::remove_dir_all(lock);
                    continue;
                }
                if waited > 30_000 {
                    let what = jsr::replace("^theme-", "", name, "");
                    let suggestions = match again {
                        Again::None => vec![],
                        Again::Line(a) => vec![sugg(run_line(root, a), "run it again once the other command ends")],
                        Again::Unported => return Err(Fail::NotCloned("experimental theme editor: a busy lock's refusal for this command".into())),
                    };
                    return Err(aerr(
                        format!("Another command has been changing {what} for 30 seconds. Nothing was changed; run this command again once the other one ends. If no astryx command is running, the lock is left from one that stopped: remove the folder {}.", s(lock)),
                        suggestions,
                        "ERR_THEME_BUSY",
                    ));
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
                waited += 50;
            }
            Err(e) => {
                return Err(aerr(
                    format!("Could not take the lock {} ({}). Nothing was changed; fix the folder, then run the command again.", s(lock), io_code(&e)),
                    vec![sugg(format!("ls -ld {}", quote_command_argument(&s(lock.parent().unwrap_or(lock)))), "see who owns the lock folder")],
                    "ERR_WRITE_FAILED",
                ))
            }
        }
    }
    let owner = format!("{{\"pid\":{},\"host\":{},\"at\":{}}}", std::process::id(), serde_json::Value::String(hostname()), crate::json::js_number_to_string(now_ms()));
    let _ = std::fs::write(lock.join("owner.json"), owner);
    let r = f();
    let _ = std::fs::remove_dir_all(lock);
    r
}

/// `runLine(root, again)`: the command again, as the project runs it.
fn run_line(root: &Path, again: &str) -> String {
    format!("{} {again}", crate::cli::env::cli_invocation(root))
}

/// `withLock(root, name, fn, bestEffort, again)`: `fn` gets whether the
/// lock is held.
pub fn with_lock<T>(root: &Path, name: &str, best_effort: bool, again: &Again, f: impl FnOnce(bool) -> R<T>) -> R<T> {
    if !crate::discovery::release::is_outside_project(&s(root)) {
        refuse_plug_and_play(root)?;
    }
    let dir = match lock_dir(root) {
        Ok(d) => d,
        Err(e) => {
            if best_effort {
                return f(false);
            }
            return Err(e);
        }
    };
    let Some(dir) = dir else { return f(true) };
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let key = {
        use sha2::{Digest, Sha256};
        let r = rel(&real(&dir), &real(root));
        let h = Sha256::digest(r.as_bytes());
        h.iter().map(|b| format!("{b:02x}")).collect::<String>()[..16].to_string()
    };
    let lock = dir.join(format!("{key}-{name}.lock"));
    with_folder_lock(&lock, again, root, name, || f(true))
}

/// `inProject(options, lock, fn, bestEffort, again)`: run at the project
/// root, holding `lock` when named (`fn` gets the root and whether it runs
/// read-only), with refusals' preview commands rebased onto the folder it
/// ran in.
pub fn in_project<T>(from: &Path, lock: Option<&str>, best_effort: bool, again: &Again, f: impl FnOnce(&Path, bool) -> R<T>) -> R<T> {
    let root = project_root(from)?;
    let r = match lock {
        Some(name) => with_lock(&root, name, best_effort, again, |locked| f(&root, !locked)),
        None => f(&root, false),
    };
    r.map_err(|e| from_caller(e, &root, from))
}

/// Whether the command ran below the project root (`path.resolve(from) !==
/// root`).
pub fn ran_below_root(root: &Path, from: &Path) -> bool {
    crate::js::resolve::normalize(&std::env::current_dir().unwrap_or_default().join(from)) != root
}

/// `fromCaller(e, root, from)`.
fn from_caller(e: Fail, root: &Path, from: &Path) -> Fail {
    match e {
        Fail::A(a) if ran_below_root(root, from) && a.suggestions.iter().any(|s| s.name.contains("astryx experimental theme preview ")) => Fail::NotCloned("experimental theme editor: preview commands rebased onto a subfolder".into()),
        e => e,
    }
}

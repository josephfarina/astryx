//! The lock that keeps two commands on one theme (or one preview) apart:
//! ports of api/theme-edit/_adapter.mjs `withLock` and `lockDir`, and of
//! foundation/release/folder-lock.mjs `withFolderLock` with the leased
//! `tryLock`, `lockIdentity` and lease of release/cache.mjs and
//! release/lock-lease.mjs.

use super::context::{refuse_plug_and_play, theme_cache_root};
use crate::cli::command::Suggestion;
use crate::commands::template::ApiError;
use crate::discovery::nodepath as np;
use crate::discovery::package_manager::quote_command_argument;
use crate::json::{Map, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LEASE_RENEW_MS: u64 = 10_000;
const SILENT_MS: f64 = 3.0 * LEASE_RENEW_MS as f64;
const STALE_LOCK_MS: f64 = 30.0 * 60_000.0;
const UNOWNED_LOCK_MS: f64 = 10_000.0;
const FOREIGN_LOCK_MS: f64 = 20.0 * 60_000.0;
const WAIT_MS: u64 = 30_000;

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
}

/// `os.hostname()`.
fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").map(|s| s.trim_end_matches('\n').to_string()).unwrap_or_default()
}

/// `pidSpace()`.
fn pid_space() -> Option<String> {
    std::fs::read_link("/proc/self/ns/pid").ok().map(|p| p.to_string_lossy().into_owned())
}

/// `isAlive(pid)`.
fn is_alive(pid: i64) -> bool {
    pid > 0 && Path::new(&format!("/proc/{pid}")).exists()
}

fn read_owner(file: &str) -> Option<Value> {
    np::read_json(file).filter(|v| v.is_object())
}

fn owner_text(lock: &str) -> String {
    std::fs::read_to_string(np::join2(lock, "owner.json")).unwrap_or_default()
}

fn mtime_ms(p: &str) -> Option<f64> {
    let m = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(m.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0))
}

/// `lockIdentity(lockDir)`: device, inode, creation time and owner record.
fn lock_identity(lock: &str) -> Option<String> {
    let st = std::fs::metadata(lock).ok()?;
    let (dev, ino) = crate::host::fs::identity(lock).ok()?;
    let birth = st.created().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    Some(format!("{dev}:{ino}:{birth}:{}", owner_text(lock)))
}

fn integer_pid(owner: &Value) -> Option<i64> {
    owner.get("pid").and_then(|v| v.as_f64()).filter(|f| f.fract() == 0.0 && f.is_finite()).map(|f| f as i64)
}

/// `foreignLockIsSilent`: a lock whose record stood unchanged for the window.
struct Observed(HashMap<String, (String, f64)>);

impl Observed {
    fn silent(&mut self, lock: &str, now: f64, window: f64) -> bool {
        let text = owner_text(lock);
        match self.0.get(lock) {
            Some((seen, since)) if *seen == text => now - since >= window,
            _ => {
                self.0.insert(lock.to_string(), (text, now));
                false
            }
        }
    }
}

/// `lockIsStale(lockDir, now, leased)`.
fn lock_is_stale(lock: &str, now: f64, observed: &mut Observed) -> bool {
    let Some(mtime) = mtime_ms(lock) else { return false };
    let age = now - mtime;
    if age > STALE_LOCK_MS {
        return true;
    }
    let Some(owner) = read_owner(&np::join2(lock, "owner.json")) else { return age > UNOWNED_LOCK_MS };
    let host = owner.get("host").and_then(|v| v.as_str()).unwrap_or("");
    let Some(pid) = integer_pid(&owner).filter(|_| host == hostname()) else {
        return age > FOREIGN_LOCK_MS || observed.silent(lock, now, 60_000.0);
    };
    if is_alive(pid) {
        return false;
    }
    let ns = pid_space();
    let owner_ns = owner.get("ns").and_then(|v| v.as_str());
    if ns.is_none() || owner_ns.is_none() || owner_ns == ns.as_deref() {
        return true;
    }
    mtime_ms(&np::join2(lock, "owner.json")).map_or(true, |m| now - m > 3.0 * LEASE_RENEW_MS as f64)
}

fn random_tag() -> String {
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0) as u64;
    let mut x = seed ^ ((crate::host::process::id() as u64) << 17) | 1;
    (0..6)
        .map(|_| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            std::char::from_digit(((x >> 33) % 36) as u32, 36).unwrap()
        })
        .collect()
}

/// `tryLock(lockDir, {leased: true})`.
fn try_lock(lock: &str, observed: &mut Observed) -> std::io::Result<bool> {
    std::fs::create_dir_all(np::dirname(lock))?;
    if let Err(e) = std::fs::create_dir(lock) {
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(e);
        }
        let Some(judged) = lock_identity(lock) else { return Ok(false) };
        if !lock_is_stale(lock, now_ms(), observed) {
            return Ok(false);
        }
        let aside = format!("{lock}.stale-{}-{}", crate::host::process::id(), random_tag());
        if std::fs::rename(lock, &aside).is_err() {
            return Ok(false);
        }
        if lock_identity(&aside).as_deref() != Some(judged.as_str()) {
            let _ = std::fs::rename(&aside, lock);
            return Ok(false);
        }
        // A theme lock records no install, so there is none to end.
        let _ = std::fs::remove_dir_all(&aside);
        if std::fs::create_dir(lock).is_err() {
            return Ok(false);
        }
    }
    let mut owner = Map::new();
    owner.insert("pid".into(), Value::from(crate::host::process::id()));
    owner.insert("host".into(), Value::String(hostname()));
    owner.insert("at".into(), crate::json::num(now_ms()));
    if let Some(ns) = pid_space() {
        owner.insert("ns".into(), Value::String(ns));
    }
    let _ = std::fs::write(np::join2(lock, "owner.json"), crate::json::stringify(&Value::Object(owner), 0));
    Ok(true)
}

/// `takeOver(lockDir, judged)`: a silent foreign lock moved aside and removed.
fn take_over(lock: &str, judged: &str) {
    let aside = format!("{lock}.silent-{}-{}", crate::host::process::id(), random_tag());
    if std::fs::rename(lock, &aside).is_err() {
        return;
    }
    if lock_identity(&aside).as_deref() != Some(judged) {
        let _ = std::fs::rename(&aside, lock);
        return;
    }
    let _ = std::fs::remove_dir_all(&aside);
}

/// `aliveHere(owner)`.
fn alive_here(owner: Option<&Value>) -> bool {
    let Some(o) = owner else { return false };
    if o.get("host").and_then(|v| v.as_str()) != Some(hostname().as_str()) {
        return false;
    }
    let Some(pid) = integer_pid(o) else { return false };
    let ns = pid_space();
    if let (Some(a), Some(b)) = (o.get("ns").and_then(|v| v.as_str()), ns.as_deref()) {
        if a != b {
            return false;
        }
    }
    is_alive(pid)
}

/// The record of who holds a lock: `[pid, host, at]`.
fn holder_of(owner_file: &str) -> String {
    let o = read_owner(owner_file);
    let get = |k: &str| o.as_ref().and_then(|o| o.get(k)).cloned().unwrap_or(Value::Null);
    crate::json::stringify(&Value::Array(vec![get("pid"), get("host"), get("at")]), 0)
}

/// `renewLock(lockDir)`: one more beat in the owner record.
fn renew_lock(lock: &str) {
    let file = np::join2(lock, "owner.json");
    let Some(Value::Object(mut owner)) = read_owner(&file) else { return };
    let beat = owner.get("beat").and_then(|v| v.as_f64()).filter(|f| !f.is_nan()).unwrap_or(0.0) + 1.0;
    owner.insert("beat".into(), crate::json::num(beat));
    let tmp = format!("{file}.{}.tmp", crate::host::process::id());
    if std::fs::write(&tmp, crate::json::stringify(&Value::Object(owner), 0)).is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
}

/// Why a lock could not be taken.
pub enum LockError {
    /// Another live command held it the whole wait: its owner record and how
    /// long it has held the lock, in seconds.
    Busy(Option<Value>, Option<i64>),
    /// The folder could not be made.
    Io(std::io::Error),
}

thread_local! {
    /// `holding`: the locks the running work holds, innermost last (the
    /// JS's AsyncLocalStorage store), each its owner file and this run's
    /// record in it.
    static HOLDING: std::cell::RefCell<Vec<(String, Option<Value>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `stillHolds()`: whether the work running under a folder lock still holds
/// it (true outside one): another run takes a lock over while this one is
/// stopped.
pub fn still_holds() -> bool {
    HOLDING.with(|h| match h.borrow().last() {
        None => true,
        Some((file, mine)) => match (read_owner(file), mine) {
            (Some(o), Some(m)) => o.get("pid") == m.get("pid") && o.get("host") == m.get("host") && o.get("at") == m.get("at"),
            _ => false,
        },
    })
}

/// `withFolderLock(lockDir, fn, {onBusy})`: run `f` holding the lock folder,
/// renewing its lease while it runs, and remove the folder after.
pub fn with_folder_lock<T>(lock: &str, f: impl FnOnce() -> T) -> Result<T, LockError> {
    let owner_file = np::join2(lock, "owner.json");
    let held = || {
        read_owner(&owner_file).and_then(|o| o.get("at").and_then(|v| v.as_f64())).map(|at| ((now_ms() - at) / 1000.0).round().max(0.0) as i64)
    };
    let mut observed = Observed(HashMap::new());
    let mut holder = holder_of(&owner_file);
    let mut waited: u64 = 0;
    loop {
        match try_lock(lock, &mut observed) {
            Ok(true) => break,
            Ok(false) => {}
            Err(e) => return Err(LockError::Io(e)),
        }
        if let Some(judged) = lock_identity(lock) {
            if observed.silent(lock, now_ms(), SILENT_MS) && !alive_here(read_owner(&owner_file).as_ref()) {
                take_over(lock, &judged);
                continue;
            }
        }
        let now = holder_of(&owner_file);
        if now != holder {
            holder = now;
            waited = 0;
        }
        if waited > WAIT_MS {
            return Err(LockError::Busy(read_owner(&owner_file), held()));
        }
        std::thread::sleep(Duration::from_millis(50));
        waited += 50;
    }
    let mine = read_owner(&owner_file);
    let same = {
        let mine = mine.clone();
        move |o: Option<Value>| match (&o, &mine) {
            (Some(o), Some(m)) => o.get("pid") == m.get("pid") && o.get("host") == m.get("host") && o.get("at") == m.get("at"),
            _ => false,
        }
    };
    let done = Arc::new(AtomicBool::new(false));
    // The lease renews in the background while `f` runs; where there are no
    // threads (WASI) it is not renewed until `f` ends.
    let lease = {
        let done = done.clone();
        let lock = lock.to_string();
        let owner_file = owner_file.clone();
        let same = same.clone();
        crate::host::threads::background(move || {
            let mut last = Instant::now();
            while !done.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(50));
                if last.elapsed() >= Duration::from_millis(LEASE_RENEW_MS) {
                    last = Instant::now();
                    if same(read_owner(&owner_file)) {
                        renew_lock(&lock);
                    }
                }
            }
        })
    };
    HOLDING.with(|h| h.borrow_mut().push((owner_file.clone(), mine.clone())));
    let result = f();
    HOLDING.with(|h| h.borrow_mut().pop());
    done.store(true, Ordering::Relaxed);
    if let Some(lease) = lease {
        let _ = lease.join();
    }
    if same(read_owner(&owner_file)) {
        let _ = std::fs::remove_dir_all(lock);
    }
    Ok(result)
}

/// `lockDir(root)`: the project's lock folder in the cache beside Core, or
/// none outside a project or without Core.
fn lock_dir(root: &str) -> Result<Option<String>, ApiError> {
    if crate::discovery::release::is_outside_project(root) {
        return Ok(None);
    }
    let Some(cache) = theme_cache_root(root) else { return Ok(None) };
    let dir = np::join2(&cache, "locks");
    let made = std::fs::create_dir_all(&dir).and_then(|_| {
        let c = std::ffi::CString::new(dir.as_str()).map_err(|_| std::io::Error::from_raw_os_error(libc::ENOENT))?;
        // SAFETY: access(2) reads the NUL-terminated path only.
        if unsafe { libc::access(c.as_ptr(), libc::W_OK) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
    });
    match made {
        Ok(()) => Ok(Some(dir)),
        Err(e) => Err(ApiError::with(
            &format!(
                "Could not write {} ({}), where the lock that keeps two commands on one theme apart is kept. Fix its permission, then run the command again. Nothing was changed.",
                np::relative(root, &dir),
                io_code(&e)
            ),
            vec![Suggestion::new(format!("ls -ld {}", quote_command_argument(&dir)), "see who owns the lock folder")],
            "ERR_WRITE_FAILED",
        )),
    }
}

/// Node's error code for an I/O error (`EACCES`, `ENOSPC`, …).
pub fn io_code(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(libc::EPERM) => "EPERM",
        Some(libc::ENOENT) => "ENOENT",
        Some(libc::EIO) => "EIO",
        Some(libc::EACCES) => "EACCES",
        Some(libc::EEXIST) => "EEXIST",
        Some(libc::ENOTDIR) => "ENOTDIR",
        Some(libc::EISDIR) => "EISDIR",
        Some(libc::ENOSPC) => "ENOSPC",
        Some(libc::EROFS) => "EROFS",
        _ => "EUNKNOWN",
    }
    .to_string()
}

/// `createHash('sha256').update(text).digest('hex').slice(0, 16)`.
fn short_hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let d = Sha256::digest(text.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect::<String>()[..16].to_string()
}

/// `withLock(root, name, fn, bestEffort, again)`: run `f` holding the lock
/// named `name` for the project at `root`; `f` is told whether the lock is
/// held (a best-effort command runs without it, read-only).
pub fn with_lock<T>(root: &str, name: &str, best_effort: bool, again: Option<&str>, f: impl FnOnce(bool) -> Result<T, ApiError>) -> Result<T, ApiError> {
    let again = again.map(String::from).or_else(|| (name == "preview").then(|| "experimental theme preview list".to_string()));
    if !crate::discovery::release::is_outside_project(root) {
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
    let real = |p: &str| np::realpath(p).unwrap_or_else(|| np::resolve1(p));
    let key = short_hash(&np::relative(&real(&dir), &real(root)));
    let lock = np::join2(&dir, &format!("{key}-{name}.lock"));
    let mut f = Some(f);
    match with_folder_lock(&lock, || (f.take().expect("once"))(true)) {
        Ok(r) => r,
        Err(LockError::Busy(o, held)) => {
            let who = o
                .map(|o| {
                    let pid = o.get("pid").map(|v| crate::json::stringify(v, 0)).unwrap_or_else(|| "undefined".into());
                    let host = o.get("host").and_then(|v| v.as_str()).unwrap_or("undefined").to_string();
                    format!(" (process {pid} on {host}{})", held.map(|h| format!(", holding it {h} s")).unwrap_or_default())
                })
                .unwrap_or_default();
            let what = name.strip_prefix("theme-").unwrap_or(name);
            Err(ApiError::with(
                &format!("Another command has been changing {what} for 30 seconds{who}. Nothing was changed; run this command again once the other one ends. If no astryx command is running, the lock is left from one that stopped: remove the folder {lock}."),
                again
                    .map(|a| vec![Suggestion::new(format!("{} {a}", crate::cli::env::cli_invocation(Path::new(root))), "run it again once the other command ends")])
                    .unwrap_or_default(),
                "ERR_THEME_BUSY",
            ))
        }
        Err(LockError::Io(e)) => {
            if best_effort {
                return (f.take().expect("not run"))(false);
            }
            Err(ApiError::with(
                &format!("Could not take the lock {lock} ({}). Nothing was changed; fix the folder, then run the command again.", io_code(&e)),
                vec![Suggestion::new(format!("ls -ld {}", quote_command_argument(&np::dirname(&lock))), "see who owns the lock folder")],
                "ERR_WRITE_FAILED",
            ))
        }
    }
}

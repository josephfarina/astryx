//! The client side of esbuild's service protocol: a port of the part of
//! esbuild's own JavaScript API (`esbuild/lib/main.js`) a render uses. The
//! JS CLI builds a page's script with esbuild, a dependency of the CLI: its
//! API starts the esbuild executable the package installs (`--service`) and
//! talks to it over stdin and stdout in esbuild's binary packet format. This
//! module starts the same executable and speaks the same protocol, so the
//! bundle is esbuild's own, byte for byte: `build` with plugins (their
//! `onResolve`, `onLoad` and `resolve` calls), and `transform`.
//!
//! Where there are threads, one thread reads the service's packets and each
//! request the service sends runs on a thread of its own, as the JS API
//! answers them on its event loop. Without threads, the thread that waits
//! for a response reads the packets and answers the service's requests in
//! between, until its response comes.

use std::collections::HashMap;
use std::io::{Read, Write};
use crate::host::process::{spawn_piped, PipeIn, PipeOut, Piped};
use crate::host::threads;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

/// The esbuild release this protocol port speaks; the executable must report
/// the same version.
pub const VERSION: &str = "0.28.2";

/// A value in esbuild's packet format.
#[derive(Debug, Clone, PartialEq)]
pub enum V {
    Null,
    Bool(bool),
    Int(i32),
    Str(String),
    Bytes(Vec<u8>),
    Arr(Vec<V>),
    Obj(Vec<(String, V)>),
}

impl V {
    pub fn get(&self, key: &str) -> Option<&V> {
        match self {
            V::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(V::Str(s)) => Some(s),
            _ => None,
        }
    }
    pub fn int(&self, key: &str) -> Option<i32> {
        match self.get(key) {
            Some(V::Int(n)) => Some(*n),
            _ => None,
        }
    }
    pub fn bool(&self, key: &str) -> Option<bool> {
        match self.get(key) {
            Some(V::Bool(b)) => Some(*b),
            _ => None,
        }
    }
    pub fn arr(&self, key: &str) -> &[V] {
        match self.get(key) {
            Some(V::Arr(a)) => a,
            _ => &[],
        }
    }
    pub fn bytes(&self, key: &str) -> Option<&[u8]> {
        match self.get(key) {
            Some(V::Bytes(b)) => Some(b),
            _ => None,
        }
    }
}

/// `{key: value, ...}` in insertion order.
pub fn obj(pairs: Vec<(&str, V)>) -> V {
    V::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

pub fn s(v: impl Into<String>) -> V {
    V::Str(v.into())
}

fn write_value(buf: &mut Vec<u8>, value: &V) {
    let bytes = |buf: &mut Vec<u8>, b: &[u8]| {
        buf.extend_from_slice(&(b.len() as u32).to_le_bytes());
        buf.extend_from_slice(b);
    };
    match value {
        V::Null => buf.push(0),
        V::Bool(b) => {
            buf.push(1);
            buf.push(*b as u8);
        }
        V::Int(n) => {
            buf.push(2);
            buf.extend_from_slice(&(*n as u32).to_le_bytes());
        }
        V::Str(s) => {
            buf.push(3);
            bytes(buf, s.as_bytes());
        }
        V::Bytes(b) => {
            buf.push(4);
            bytes(buf, b);
        }
        V::Arr(items) => {
            buf.push(5);
            buf.extend_from_slice(&(items.len() as u32).to_le_bytes());
            for item in items {
                write_value(buf, item);
            }
        }
        V::Obj(pairs) => {
            buf.push(6);
            buf.extend_from_slice(&(pairs.len() as u32).to_le_bytes());
            for (k, v) in pairs {
                bytes(buf, k.as_bytes());
                write_value(buf, v);
            }
        }
    }
}

/// `encodePacket(packet)`.
pub fn encode_packet(id: u32, is_request: bool, value: &V) -> Vec<u8> {
    let mut buf = vec![0, 0, 0, 0];
    buf.extend_from_slice(&((id << 1) | (!is_request as u32)).to_le_bytes());
    write_value(&mut buf, value);
    let len = (buf.len() - 4) as u32;
    buf[..4].copy_from_slice(&len.to_le_bytes());
    buf
}

struct Reader<'a> {
    buf: &'a [u8],
    ptr: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        if self.ptr + n > self.buf.len() {
            return Err("Invalid packet".into());
        }
        self.ptr += n;
        Ok(&self.buf[self.ptr - n..self.ptr])
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn bytes(&mut self) -> Result<Vec<u8>, String> {
        let n = self.u32()? as usize;
        Ok(self.take(n)?.to_vec())
    }
    fn value(&mut self) -> Result<V, String> {
        Ok(match self.u8()? {
            0 => V::Null,
            1 => V::Bool(self.u8()? != 0),
            2 => V::Int(self.u32()? as i32),
            3 => V::Str(String::from_utf8_lossy(&self.bytes()?).into_owned()),
            4 => V::Bytes(self.bytes()?),
            5 => {
                let n = self.u32()?;
                let mut items = Vec::with_capacity(n as usize);
                for _ in 0..n {
                    items.push(self.value()?);
                }
                V::Arr(items)
            }
            6 => {
                let n = self.u32()?;
                let mut pairs = Vec::with_capacity(n as usize);
                for _ in 0..n {
                    let k = String::from_utf8_lossy(&self.bytes()?).into_owned();
                    pairs.push((k, self.value()?));
                }
                V::Obj(pairs)
            }
            _ => return Err("Invalid packet".into()),
        })
    }
}

/// `decodePacket(bytes)`: the id, whether it is a request, and its value.
pub fn decode_packet(bytes: &[u8]) -> Result<(u32, bool, V), String> {
    let mut r = Reader { buf: bytes, ptr: 0 };
    let id = r.u32()?;
    let is_request = id & 1 == 0;
    let value = r.value()?;
    if r.ptr != bytes.len() {
        return Err("Invalid packet".into());
    }
    Ok((id >> 1, is_request, value))
}

/// A location in an esbuild message.
#[derive(Debug, Clone, Default)]
pub struct Location {
    pub file: String,
    pub namespace: String,
    pub line: i32,
    pub column: i32,
    pub length: i32,
    pub line_text: String,
    pub suggestion: String,
}

/// An error or warning esbuild reports.
#[derive(Debug, Clone, Default)]
pub struct Message {
    pub id: String,
    pub plugin_name: String,
    pub text: String,
    pub location: Option<Location>,
    pub notes: Vec<Note>,
    /// The detail a plugin attached, by the id the build's stash gave it.
    pub detail: i32,
}

#[derive(Debug, Clone, Default)]
pub struct Note {
    pub text: String,
    pub location: Option<Location>,
}

fn location_of(v: Option<&V>) -> Option<Location> {
    let v = v?;
    if *v == V::Null {
        return None;
    }
    Some(Location {
        file: v.str("file").unwrap_or("").into(),
        namespace: v.str("namespace").unwrap_or("").into(),
        line: v.int("line").unwrap_or(0),
        column: v.int("column").unwrap_or(0),
        length: v.int("length").unwrap_or(0),
        line_text: v.str("lineText").unwrap_or("").into(),
        suggestion: v.str("suggestion").unwrap_or("").into(),
    })
}

fn messages_of(v: &[V]) -> Vec<Message> {
    v.iter()
        .map(|m| Message {
            id: m.str("id").unwrap_or("").into(),
            plugin_name: m.str("pluginName").unwrap_or("").into(),
            text: m.str("text").unwrap_or("").into(),
            location: location_of(m.get("location")),
            notes: m
                .arr("notes")
                .iter()
                .map(|n| Note { text: n.str("text").unwrap_or("").into(), location: location_of(n.get("location")) })
                .collect(),
            detail: m.int("detail").unwrap_or(-1),
        })
        .collect()
}

fn location_value(l: &Option<Location>) -> V {
    match l {
        None => V::Null,
        Some(l) => obj(vec![
            ("file", s(l.file.clone())),
            ("namespace", s(l.namespace.clone())),
            ("line", V::Int(l.line)),
            ("column", V::Int(l.column)),
            ("length", V::Int(l.length)),
            ("lineText", s(l.line_text.clone())),
            ("suggestion", s(l.suggestion.clone())),
        ]),
    }
}

/// A message a plugin returns: `sanitizeMessages` with the build's stash.
#[derive(Debug, Clone, Default)]
pub struct PluginMessage {
    pub text: String,
    pub location: Option<Location>,
    pub notes: Vec<Note>,
    /// A detail kept on this side; esbuild carries only its id.
    pub detail: Option<String>,
}

/// The arguments of an `onResolve` callback.
#[derive(Debug, Clone, Default)]
pub struct ResolveArgs {
    pub path: String,
    pub importer: String,
    pub namespace: String,
    pub resolve_dir: String,
    pub kind: String,
    /// Whether the call carries the plugin data the plugin's own `resolve`
    /// passes (`{astryx: true}` in the JS).
    pub plugin_data: bool,
}

/// What an `onResolve` callback returns.
#[derive(Debug, Clone, Default)]
pub struct ResolveResult {
    pub path: Option<String>,
    pub namespace: Option<String>,
    pub suffix: Option<String>,
    pub external: Option<bool>,
    pub side_effects: Option<bool>,
    pub errors: Option<Vec<PluginMessage>>,
    pub warnings: Option<Vec<PluginMessage>>,
}

/// The arguments of an `onLoad` callback.
#[derive(Debug, Clone, Default)]
pub struct LoadArgs {
    pub path: String,
    pub namespace: String,
    pub suffix: String,
}

/// What an `onLoad` callback returns.
#[derive(Debug, Clone, Default)]
pub struct LoadResult {
    pub contents: Option<Vec<u8>>,
    pub resolve_dir: Option<String>,
    pub loader: Option<String>,
    pub errors: Option<Vec<PluginMessage>>,
}

/// What a plugin's `build.resolve()` answers.
#[derive(Debug, Clone, Default)]
pub struct Resolved {
    pub errors: Vec<Message>,
    pub warnings: Vec<Message>,
    pub path: String,
    pub external: bool,
    pub side_effects: bool,
    pub namespace: String,
    pub suffix: String,
}

/// A plugin's `build.resolve(path, options)`.
#[derive(Debug, Clone, Default)]
pub struct ResolveOptions {
    pub kind: String,
    pub resolve_dir: Option<String>,
    pub importer: Option<String>,
    pub namespace: Option<String>,
    /// Pass the plugin data that marks the plugin's own call.
    pub plugin_data: bool,
}

pub type OnResolve = Box<dyn Fn(&ResolveArgs, &BuildCtx) -> Option<ResolveResult> + Send + Sync>;
pub type OnLoad = Box<dyn Fn(&LoadArgs, &BuildCtx) -> Option<LoadResult> + Send + Sync>;

/// A plugin: its name and its callbacks, each with a filter (a Go regular
/// expression, as `jsRegExpToGoRegExp` gives it) and a namespace.
pub struct Plugin {
    pub name: String,
    pub on_resolve: Vec<(String, String, OnResolve)>,
    pub on_load: Vec<(String, String, OnLoad)>,
}

/// A JS regular expression's source and flags as esbuild's Go side reads
/// them (`jsRegExpToGoRegExp`).
pub fn go_regexp(source: &str, flags: &str) -> String {
    if flags.is_empty() {
        source.to_string()
    } else {
        format!("(?{flags}){source}")
    }
}

/// What a plugin callback sees of the build: its `resolve`.
pub struct BuildCtx {
    service: Arc<Shared>,
    key: i32,
    plugin_name: String,
}

impl BuildCtx {
    /// `build.resolve(path, options)`.
    pub fn resolve(&self, path: &str, o: &ResolveOptions) -> Result<Resolved, String> {
        let mut req = vec![
            ("command", s("resolve")),
            ("path", s(path)),
            ("key", V::Int(self.key)),
            ("pluginName", s(self.plugin_name.clone())),
        ];
        if let Some(v) = &o.importer {
            req.push(("importer", s(v.clone())));
        }
        if let Some(v) = &o.namespace {
            req.push(("namespace", s(v.clone())));
        }
        if let Some(v) = &o.resolve_dir {
            req.push(("resolveDir", s(v.clone())));
        }
        req.push(("kind", s(o.kind.clone())));
        if o.plugin_data {
            req.push(("pluginData", V::Int(PLUGIN_DATA_ID)));
        }
        let r = self.service.request(obj(req))?;
        Ok(Resolved {
            errors: messages_of(r.arr("errors")),
            warnings: messages_of(r.arr("warnings")),
            path: r.str("path").unwrap_or("").into(),
            external: r.bool("external").unwrap_or(false),
            side_effects: r.bool("sideEffects").unwrap_or(false),
            namespace: r.str("namespace").unwrap_or("").into(),
            suffix: r.str("suffix").unwrap_or("").into(),
        })
    }
}

/// The stash id the one piece of plugin data a render passes is stored
/// under: the first the build stores.
const PLUGIN_DATA_ID: i32 = 0;

struct BuildState {
    plugins: Vec<Plugin>,
    /// Each callback id: the plugin it belongs to, and its place in that
    /// plugin's resolve or load list.
    resolve_ids: HashMap<i32, (usize, usize)>,
    load_ids: HashMap<i32, (usize, usize)>,
    /// Details plugins attached to messages, by stash id.
    details: Mutex<HashMap<i32, String>>,
    next_detail: Mutex<i32>,
}

struct Shared {
    stdin: Mutex<PipeIn>,
    /// Without threads: the service's output, read by the request that waits.
    stdout: Mutex<Option<PipeOut>>,
    /// With threads: the requests that wait, by id.
    pending: Mutex<HashMap<u32, Sender<Result<V, String>>>>,
    /// Without threads: responses read while another request waited.
    responses: Mutex<HashMap<u32, Result<V, String>>>,
    next_id: AtomicU32,
    builds: Mutex<HashMap<i32, Arc<BuildState>>>,
    closed: Mutex<Option<String>>,
}

impl Shared {
    fn send(&self, bytes: &[u8]) -> Result<(), String> {
        let mut stdin = self.stdin.lock().unwrap();
        stdin.write_all(bytes).and_then(|_| stdin.flush()).map_err(|e| format!("The service was stopped: {e}"))
    }

    /// `sendRequest`: a request, and the response it gets.
    fn request(self: &Arc<Self>, value: V) -> Result<V, String> {
        if let Some(reason) = self.closed.lock().unwrap().clone() {
            return Err(format!("The service is no longer running{reason}"));
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if !threads::SUPPORTED {
            self.send(&encode_packet(id, true, &value))?;
            return self.read_until(id);
        }
        let (tx, rx) = channel();
        self.pending.lock().unwrap().insert(id, tx);
        self.send(&encode_packet(id, true, &value))?;
        rx.recv().map_err(|_| "The service was stopped".to_string())?
    }

    /// Without threads: reads packets until the response to request `id`
    /// comes, and answers each request of the service on the way. An answer
    /// can send requests of its own, which read on until their responses
    /// come; a response to an outer request waits in `responses`.
    fn read_until(self: &Arc<Self>, id: u32) -> Result<V, String> {
        loop {
            if let Some(answer) = self.responses.lock().unwrap().remove(&id) {
                return answer;
            }
            if let Some(reason) = self.closed.lock().unwrap().clone() {
                return Err(format!("The service was stopped{reason}"));
            }
            let packet = self.stdout.lock().unwrap().as_mut().and_then(read_packet);
            match packet.as_deref().map(decode_packet) {
                Some(Ok((rid, true, request))) => handle_request(self, rid, request),
                Some(Ok((rid, false, value))) => {
                    self.responses.lock().unwrap().insert(rid, answer_of(value));
                }
                Some(Err(_)) | None => self.close(String::new()),
            }
        }
    }

    fn respond(&self, id: u32, value: &V) {
        let _ = self.send(&encode_packet(id, false, value));
    }

    fn close(&self, reason: String) {
        *self.closed.lock().unwrap() = Some(reason.clone());
        for (_, tx) in self.pending.lock().unwrap().drain() {
            let _ = tx.send(Err(format!("The service was stopped{reason}")));
        }
    }
}

/// One packet of the service's output: its bytes after the length, or None
/// at the end of the output.
fn read_packet(stdout: &mut PipeOut) -> Option<Vec<u8>> {
    let mut len = [0u8; 4];
    stdout.read_exact(&mut len).ok()?;
    let mut body = vec![0u8; u32::from_le_bytes(len) as usize];
    stdout.read_exact(&mut body).ok()?;
    Some(body)
}

/// A response, or the error it carries.
fn answer_of(value: V) -> Result<V, String> {
    match value.str("error") {
        Some(e) if !e.is_empty() => Err(e.to_string()),
        _ => Ok(value),
    }
}

/// A running esbuild service.
pub struct Service {
    shared: Arc<Shared>,
    child: Piped,
    next_build: i32,
}

/// The output of a build.
#[derive(Debug, Clone, Default)]
pub struct BuildResult {
    pub errors: Vec<Message>,
    pub warnings: Vec<Message>,
    pub output_files: Vec<(String, Vec<u8>)>,
    /// The metafile, as esbuild's JSON text.
    pub metafile: Option<String>,
    /// Details plugins attached to the errors, by stash id.
    pub details: HashMap<i32, String>,
}

/// The output of a transform.
#[derive(Debug, Clone, Default)]
pub struct TransformResult {
    pub errors: Vec<Message>,
    pub code: String,
}

/// Where the esbuild executable of an installed `esbuild` package is
/// (`generateBinPath`): `ESBUILD_BINARY_PATH`, else the platform package's
/// binary as Node resolves it from the esbuild package, else the copy its
/// install step downloaded beside its API.
pub fn binary_path(esbuild_package_dir: &str) -> Option<String> {
    use crate::discovery::nodepath as np;
    if let Ok(p) = std::env::var("ESBUILD_BINARY_PATH") {
        if !p.is_empty() && p != "/usr/bin/esbuild" && np::exists(&p) {
            return Some(p);
        }
    }
    let (pkg, subpath) = platform_package()?;
    // Node resolves from the real path of the API's module.
    let lib = np::join2(&np::real_or_resolve(esbuild_package_dir), "lib");
    if let Some((dir, _)) = crate::discovery::paths::find_node_modules_package(&lib, pkg) {
        let bin = np::join2(&dir, subpath);
        if std::path::Path::new(&bin).is_file() {
            return Some(np::real_or_resolve(&bin));
        }
    }
    let downloaded = np::join2(&lib, &format!("downloaded-{}-{}", pkg.replace('/', "-"), np::basename(subpath)));
    if np::exists(&downloaded) {
        return Some(downloaded);
    }
    None
}

/// `pkgAndSubpathForCurrentPlatform()` for the platforms this binary runs on.
/// Under WASI the platform is that of the host that runs the module.
fn platform_package() -> Option<(&'static str, &'static str)> {
    let (os, arch) = crate::host::process::platform()?;
    Some(match (os.as_str(), arch.as_str()) {
        ("linux", "x64") => ("@esbuild/linux-x64", "bin/esbuild"),
        ("linux", "arm64") => ("@esbuild/linux-arm64", "bin/esbuild"),
        ("linux", "ia32") => ("@esbuild/linux-ia32", "bin/esbuild"),
        ("linux", "arm") => ("@esbuild/linux-arm", "bin/esbuild"),
        ("darwin", "x64") => ("@esbuild/darwin-x64", "bin/esbuild"),
        ("darwin", "arm64") => ("@esbuild/darwin-arm64", "bin/esbuild"),
        ("freebsd", "x64") => ("@esbuild/freebsd-x64", "bin/esbuild"),
        ("freebsd", "arm64") => ("@esbuild/freebsd-arm64", "bin/esbuild"),
        ("win32", "x64") => ("@esbuild/win32-x64", "esbuild.exe"),
        ("win32", "arm64") => ("@esbuild/win32-arm64", "esbuild.exe"),
        ("win32", "ia32") => ("@esbuild/win32-ia32", "esbuild.exe"),
        _ => return None,
    })
}

impl Service {
    /// `ensureServiceIsRunning()`: start `<binary> --service=<version>
    /// --ping` in `cwd`, and check the version it reports.
    pub fn start(binary: &str, cwd: &str) -> Result<Service, String> {
        let args = [format!("--service={VERSION}"), "--ping".to_string()];
        let mut child = spawn_piped(binary, &args, Some(cwd)).map_err(|e| format!("spawn {binary} {e}"))?;
        let stdin = child.take_stdin().ok_or("no stdin")?;
        let mut stdout = child.take_stdout().ok_or("no stdout")?;
        let shared = Arc::new(Shared {
            stdin: Mutex::new(stdin),
            stdout: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            responses: Mutex::new(HashMap::new()),
            next_id: AtomicU32::new(0),
            builds: Mutex::new(HashMap::new()),
            closed: Mutex::new(None),
        });
        let stopped = || "The service was stopped".to_string();
        let version = if threads::SUPPORTED {
            let (version_tx, version_rx) = channel::<Result<String, String>>();
            let reader = Arc::clone(&shared);
            std::thread::spawn(move || {
                let mut first = true;
                while let Some(bytes) = read_packet(&mut stdout) {
                    if first {
                        first = false;
                        let _ = version_tx.send(Ok(String::from_utf8_lossy(&bytes).into_owned()));
                        continue;
                    }
                    let Ok((id, is_request, value)) = decode_packet(&bytes) else { break };
                    if is_request {
                        let shared = Arc::clone(&reader);
                        std::thread::spawn(move || handle_request(&shared, id, value));
                    } else if let Some(tx) = reader.pending.lock().unwrap().remove(&id) {
                        let _ = tx.send(answer_of(value));
                    }
                }
                if first {
                    let _ = version_tx.send(Err(stopped()));
                }
                reader.close(String::new());
            });
            version_rx.recv().map_err(|_| stopped())??
        } else {
            let version = read_packet(&mut stdout).map(|b| String::from_utf8_lossy(&b).into_owned()).ok_or_else(stopped)?;
            *shared.stdout.lock().unwrap() = Some(stdout);
            version
        };
        if version != VERSION {
            child.kill();
            return Err(format!(
                "Cannot start service: Host version \"{VERSION}\" does not match binary version {}",
                crate::json::stringify(&crate::json::Value::String(version), 0)
            ));
        }
        Ok(Service { shared, child, next_build: 0 })
    }

    /// `build(options)` with `write: false`: `flags` as `flagsForBuildOptions`
    /// gives them, the entry points, the working folder and the plugins.
    pub fn build(&mut self, flags: Vec<String>, entries: Vec<(String, String)>, abs_working_dir: &str, plugins: Vec<Plugin>) -> Result<BuildResult, String> {
        let key = self.next_build;
        self.next_build += 1;
        let mut next_callback = 0;
        let mut resolve_ids = HashMap::new();
        let mut load_ids = HashMap::new();
        let mut request_plugins = vec![];
        for (pi, p) in plugins.iter().enumerate() {
            let mut on_resolve = vec![];
            for (i, (filter, namespace, _)) in p.on_resolve.iter().enumerate() {
                resolve_ids.insert(next_callback, (pi, i));
                on_resolve.push(obj(vec![("id", V::Int(next_callback)), ("filter", s(filter.clone())), ("namespace", s(namespace.clone()))]));
                next_callback += 1;
            }
            let mut on_load = vec![];
            for (i, (filter, namespace, _)) in p.on_load.iter().enumerate() {
                load_ids.insert(next_callback, (pi, i));
                on_load.push(obj(vec![("id", V::Int(next_callback)), ("filter", s(filter.clone())), ("namespace", s(namespace.clone()))]));
                next_callback += 1;
            }
            request_plugins.push(obj(vec![
                ("name", s(p.name.clone())),
                ("onStart", V::Bool(false)),
                ("onEnd", V::Bool(false)),
                ("onResolve", V::Arr(on_resolve)),
                ("onLoad", V::Arr(on_load)),
            ]));
        }
        let has_plugins = !plugins.is_empty();
        let state = Arc::new(BuildState {
            plugins,
            resolve_ids,
            load_ids,
            details: Mutex::new(HashMap::new()),
            next_detail: Mutex::new(PLUGIN_DATA_ID + 1),
        });
        self.shared.builds.lock().unwrap().insert(key, Arc::clone(&state));
        let mut request = vec![
            ("command", s("build")),
            ("key", V::Int(key)),
            ("entries", V::Arr(entries.into_iter().map(|(a, b)| V::Arr(vec![s(a), s(b)])).collect())),
            ("flags", V::Arr(flags.into_iter().map(s).collect())),
            ("write", V::Bool(false)),
            ("stdinContents", V::Null),
            ("stdinResolveDir", V::Null),
            ("absWorkingDir", s(abs_working_dir)),
            ("nodePaths", V::Arr(vec![])),
            ("context", V::Bool(false)),
        ];
        if has_plugins {
            request.push(("plugins", V::Arr(request_plugins)));
        }
        let response = self.shared.request(obj(request));
        self.shared.builds.lock().unwrap().remove(&key);
        let response = response?;
        let details = state.details.lock().unwrap().clone();
        Ok(BuildResult {
            errors: messages_of(response.arr("errors")),
            warnings: messages_of(response.arr("warnings")),
            output_files: response
                .arr("outputFiles")
                .iter()
                .map(|f| (f.str("path").unwrap_or("").to_string(), f.bytes("contents").unwrap_or(&[]).to_vec()))
                .collect(),
            metafile: response.bytes("metafile").filter(|b| !b.is_empty()).map(|b| String::from_utf8_lossy(b).into_owned()),
            details,
        })
    }

    /// `transform(input, options)`: `flags` as `flagsForTransformOptions`
    /// gives them.
    pub fn transform(&mut self, input: &str, flags: Vec<String>) -> Result<TransformResult, String> {
        let response = self.shared.request(obj(vec![
            ("command", s("transform")),
            ("flags", V::Arr(flags.into_iter().map(s).collect())),
            ("inputFS", V::Bool(false)),
            ("input", V::Bytes(input.as_bytes().to_vec())),
        ]))?;
        let code = match response.get("code") {
            Some(V::Str(c)) => c.clone(),
            Some(V::Bytes(b)) => String::from_utf8_lossy(b).into_owned(),
            _ => String::new(),
        };
        Ok(TransformResult { errors: messages_of(response.arr("errors")), code })
    }
}

impl Drop for Service {
    /// `stop()`.
    fn drop(&mut self) {
        self.child.kill();
        self.child.wait();
    }
}

/// `pushLogFlags` for a call with no color, a log level and no limit.
pub fn log_flags(level: &str) -> Vec<String> {
    vec![format!("--log-level={level}"), "--log-limit=0".to_string()]
}

fn plugin_messages(state: &BuildState, messages: &[PluginMessage], plugin_name: &str) -> V {
    V::Arr(
        messages
            .iter()
            .map(|m| {
                let detail = match &m.detail {
                    None => -1,
                    Some(d) => {
                        let mut next = state.next_detail.lock().unwrap();
                        let id = *next;
                        *next += 1;
                        state.details.lock().unwrap().insert(id, d.clone());
                        id
                    }
                };
                obj(vec![
                    ("id", s("")),
                    ("pluginName", s(plugin_name)),
                    ("text", s(m.text.clone())),
                    ("location", location_value(&m.location)),
                    (
                        "notes",
                        V::Arr(
                            m.notes
                                .iter()
                                .map(|n| obj(vec![("text", s(n.text.clone())), ("location", location_value(&n.location))]))
                                .collect(),
                        ),
                    ),
                    ("detail", V::Int(detail)),
                ])
            })
            .collect(),
    )
}

/// `handleRequest`: a request the service sends: a ping, or a plugin
/// callback of a running build.
fn handle_request(shared: &Arc<Shared>, id: u32, request: V) {
    let command = request.str("command").unwrap_or("");
    if command == "ping" {
        shared.respond(id, &V::Obj(vec![]));
        return;
    }
    let Some(key) = request.int("key") else {
        shared.respond(id, &obj(vec![("errors", V::Arr(vec![]))]));
        return;
    };
    let Some(state) = shared.builds.lock().unwrap().get(&key).cloned() else { return };
    let ids: Vec<i32> = request.arr("ids").iter().filter_map(|v| if let V::Int(n) = v { Some(*n) } else { None }).collect();
    let mut response = V::Obj(vec![]);
    match command {
        // The render's plugin registers no onStart callback; the answer is
        // the empty one `handlePlugins` gives then.
        "on-start" => {
            response = obj(vec![("errors", V::Arr(vec![])), ("warnings", V::Arr(vec![]))]);
        }
        "on-resolve" => {
            let args = ResolveArgs {
                path: request.str("path").unwrap_or("").into(),
                importer: request.str("importer").unwrap_or("").into(),
                namespace: request.str("namespace").unwrap_or("").into(),
                resolve_dir: request.str("resolveDir").unwrap_or("").into(),
                kind: request.str("kind").unwrap_or("").into(),
                plugin_data: request.int("pluginData") == Some(PLUGIN_DATA_ID),
            };
            for cb in ids {
                let Some(&(pi, i)) = state.resolve_ids.get(&cb) else { continue };
                let plugin = &state.plugins[pi];
                let ctx = BuildCtx { service: Arc::clone(shared), key, plugin_name: plugin.name.clone() };
                if let Some(r) = (plugin.on_resolve[i].2)(&args, &ctx) {
                    let mut out = vec![("id", V::Int(cb))];
                    if let Some(v) = r.path {
                        out.push(("path", s(v)));
                    }
                    if let Some(v) = r.namespace {
                        out.push(("namespace", s(v)));
                    }
                    if let Some(v) = r.suffix {
                        out.push(("suffix", s(v)));
                    }
                    if let Some(v) = r.external {
                        out.push(("external", V::Bool(v)));
                    }
                    if let Some(v) = r.side_effects {
                        out.push(("sideEffects", V::Bool(v)));
                    }
                    if let Some(errors) = r.errors {
                        out.push(("errors", plugin_messages(&state, &errors, &plugin.name)));
                    }
                    if let Some(warnings) = r.warnings {
                        out.push(("warnings", plugin_messages(&state, &warnings, &plugin.name)));
                    }
                    response = obj(out);
                    break;
                }
            }
        }
        "on-load" => {
            let args = LoadArgs {
                path: request.str("path").unwrap_or("").into(),
                namespace: request.str("namespace").unwrap_or("").into(),
                suffix: request.str("suffix").unwrap_or("").into(),
            };
            for cb in ids {
                let Some(&(pi, i)) = state.load_ids.get(&cb) else { continue };
                let plugin = &state.plugins[pi];
                let ctx = BuildCtx { service: Arc::clone(shared), key, plugin_name: plugin.name.clone() };
                if let Some(r) = (plugin.on_load[i].2)(&args, &ctx) {
                    let mut out = vec![("id", V::Int(cb))];
                    if let Some(v) = r.contents {
                        out.push(("contents", V::Bytes(v)));
                    }
                    if let Some(v) = r.resolve_dir {
                        out.push(("resolveDir", s(v)));
                    }
                    if let Some(v) = r.loader {
                        out.push(("loader", s(v)));
                    }
                    if let Some(errors) = r.errors {
                        out.push(("errors", plugin_messages(&state, &errors, &plugin.name)));
                    }
                    response = obj(out);
                    break;
                }
            }
        }
        _ => {
            response = obj(vec![(
                "errors",
                plugin_messages(&state, &[PluginMessage { text: format!("Invalid command: {command}"), ..Default::default() }], ""),
            )]);
        }
    }
    shared.respond(id, &response);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packets_round_trip() {
        let v = obj(vec![("a", V::Int(-3)), ("b", V::Arr(vec![V::Null, V::Bool(true), s("x"), V::Bytes(vec![1, 2])]))]);
        let bytes = encode_packet(7, true, &v);
        assert_eq!(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize, bytes.len() - 4);
        let (id, req, back) = decode_packet(&bytes[4..]).unwrap();
        assert_eq!((id, req), (7, true));
        assert_eq!(back, v);
    }
}


//! Parallel source preparation. When the loader parses a module, the files
//! its static imports resolve to are read and handed to worker threads,
//! which strip TypeScript and JSX, apply the source rewrites and parse each
//! module as the loader would, then queue the files that module imports in
//! turn. The loader thread adopts a finished parse
//! (`Module::from_unanalyzed`: the names move to the engine's interner and
//! the scope analysis runs there) instead of doing the work itself, one file
//! after another in import order.
//!
//! A result is a pure function of the file's text and the load's flavor.
//! The loader resolves every import itself, reads the file again when it
//! loads it, and uses a result only for the same path, flavor and text. It
//! does the work itself whenever a worker could not (a syntax error, a
//! source whose module kind needs a trial parse), so every error comes from
//! the path it always came from. A file queued by mistake (a resolution a
//! worker made differently) is never used.

use super::resolve::{self, Mode, Profile, Resolved};
use super::transform;
use boa_engine::interner::Interner;
use boa_engine::Source;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// What a preparation depends on besides the text.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub path: PathBuf,
    pub mode: Mode,
    pub jsx: bool,
    pub jsx_auto: bool,
}

/// Every file queued for one loader, by key. An entry stays after the
/// loader takes it, so a file is queued once.
#[derive(Default)]
pub(super) struct Queued(Mutex<HashMap<Key, Arc<Slot>>>);

impl Queued {
    pub fn get(&self, key: &Key) -> Option<Arc<Slot>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get(key).cloned()
    }
}

/// How the files of one module graph load: the loader's flavor and
/// resolution profile.
#[derive(Clone)]
pub(super) struct Graph {
    pub mode: Mode,
    pub jsx: bool,
    pub jsx_auto: bool,
    pub profile: Arc<Profile>,
    pub queued: Arc<Queued>,
}

/// A module parsed without scope analysis, with the interner its names are in.
pub(super) struct Parsed {
    pub module: boa_engine::ast::Module,
    pub source: boa_engine::ast::SourceText,
    pub interner: Interner,
}

// SAFETY: the reference-counted parts of a `Parsed` (the AST's scopes and
// strings) are all made by the one parse that made the value, and nothing
// else holds a reference to them: the parser is dropped and the interner
// moves with the value. The value moves to the loader thread whole, and
// only that thread touches it afterwards.
unsafe impl Send for Parsed {}

/// A CommonJS module's wrapped source (see [`cjs_wrapped`]) parsed as a
/// script without scope analysis, with the interner its names are in.
pub(super) struct ParsedScript {
    pub wrapped: String,
    pub script: boa_engine::ast::Script,
    pub source: boa_engine::ast::SourceText,
    pub interner: Interner,
}

// SAFETY: as for `Parsed`.
unsafe impl Send for ParsedScript {}

/// What a worker made of one file.
pub(super) struct Outcome {
    pub esm: bool,
    /// The prepared text (see `engine::Prepared`).
    pub text: String,
    /// The parse, for an ES module that parsed.
    pub parsed: Option<Parsed>,
    /// The parse of the wrapped source, for a CommonJS module that parsed.
    pub script: Option<ParsedScript>,
}

/// The source `require` runs for a CommonJS module's text: the exponent
/// operator rewritten, a hashbang line dropped, and Node's module wrapper
/// around it.
pub(super) fn cjs_wrapped(text: String) -> String {
    let text = transform::rewrite_pow(&text, false).unwrap_or(text);
    let text = text.strip_prefix("#!").map(|t| t.split_once('\n').map(|x| x.1).unwrap_or("")).unwrap_or(&text);
    format!("(function (exports, require, module, __filename, __dirname) {{{text}\n}})")
}

/// One file's work, with the text it was done for.
pub(super) struct Done {
    pub original: String,
    /// `None` when the loader must prepare the file itself.
    pub outcome: Option<Outcome>,
}

/// One file's place in the queue, and its result once made.
pub(super) struct Slot {
    state: Mutex<State>,
    ready: Condvar,
}

enum State {
    Queued(Job),
    Running,
    Done(Done),
    Taken,
}

impl Slot {
    /// Takes the file's result: does the work here when no worker has
    /// started it, else waits for the worker. `None` once taken.
    pub fn take(&self) -> Option<Done> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match std::mem::replace(&mut *state, State::Taken) {
                State::Queued(job) => {
                    drop(state);
                    return Some(work(job));
                }
                State::Done(done) => return Some(done),
                State::Taken => return None,
                State::Running => {
                    *state = State::Running;
                    state = self.ready.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            }
        }
    }

    /// A worker's turn: does the work unless the loader took it first.
    fn run(&self) {
        let job = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            match std::mem::replace(&mut *state, State::Running) {
                State::Queued(job) => job,
                other => {
                    *state = other;
                    return;
                }
            }
        };
        let original = job.original.clone();
        // A worker that fails leaves the work to the loader.
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(job)))
            .unwrap_or(Done { original, outcome: None });
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = State::Done(done);
        self.ready.notify_all();
    }
}

/// One file to prepare.
struct Job {
    path: PathBuf,
    original: String,
    graph: Graph,
}

/// The queue. Workers take the newest file first: the loader loads a
/// module's imports depth first, so the files queued last are the ones it
/// needs soonest.
struct Pool {
    queue: Mutex<Vec<Arc<Slot>>>,
    more: Condvar,
}

fn pool() -> Option<&'static Pool> {
    static POOL: OnceLock<Option<&'static Pool>> = OnceLock::new();
    *POOL.get_or_init(|| {
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).saturating_sub(1).clamp(0, 8);
        if workers == 0 {
            return None;
        }
        let pool: &'static Pool = Box::leak(Box::new(Pool { queue: Mutex::new(Vec::new()), more: Condvar::new() }));
        for _ in 0..workers {
            // The parser recurses on nested code; give it the room the
            // loader thread has.
            let spawned = std::thread::Builder::new().stack_size(32 << 20).spawn(move || loop {
                let slot = {
                    let mut queue = pool.queue.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if let Some(slot) = queue.pop() {
                            break slot;
                        }
                        queue = pool.more.wait(queue).unwrap_or_else(|e| e.into_inner());
                    }
                };
                slot.run();
            });
            if spawned.is_err() {
                return None;
            }
        }
        Some(pool)
    })
}

/// Queues the files that `specifiers`, imported by `from`, resolve to, as
/// the loader resolves a static import of the graph.
pub(super) fn queue_imports<'s>(specifiers: impl Iterator<Item = &'s str>, from: &Path, graph: &Graph) {
    let files = specifiers.filter_map(|spec| {
        if graph.profile.virtuals.iter().any(|(s, _)| s == spec) {
            return None;
        }
        match resolve::resolve_with(spec, from, graph.mode, &graph.profile) {
            Ok(Resolved::File(path)) => Some(path),
            _ => None,
        }
    });
    queue_files(files, graph);
}

/// Queues module files (real paths) of the graph.
pub(super) fn queue_files(files: impl Iterator<Item = PathBuf>, graph: &Graph) {
    let Some(pool) = pool() else { return };
    let mut slots = Vec::new();
    for path in files {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !matches!(ext, "mjs" | "js" | "cjs" | "ts" | "mts" | "cts" | "tsx" | "jsx")
            || (graph.mode == Mode::Esm && matches!(ext, "tsx" | "jsx"))
            || (graph.mode == Mode::Cjs && !matches!(ext, "js" | "cjs" | "ts" | "cts"))
        {
            continue;
        }
        let key = Key { path, mode: graph.mode, jsx: graph.jsx, jsx_auto: graph.jsx_auto };
        if graph.queued.0.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&key) {
            continue;
        }
        let Ok(original) = super::vfs::read_to_string(&key.path) else { continue };
        let slot = Arc::new(Slot {
            state: Mutex::new(State::Queued(Job { path: key.path.clone(), original, graph: graph.clone() })),
            ready: Condvar::new(),
        });
        let mut queued = graph.queued.0.lock().unwrap_or_else(|e| e.into_inner());
        if queued.contains_key(&key) {
            continue;
        }
        queued.insert(key, Arc::clone(&slot));
        drop(queued);
        slots.push(slot);
    }
    if slots.is_empty() {
        return;
    }
    // In reverse, so the first import is on top of the stack.
    let n = slots.len();
    pool.queue.lock().unwrap_or_else(|e| e.into_inner()).extend(slots.into_iter().rev());
    for _ in 0..n {
        pool.more.notify_one();
    }
}

/// Whether a module source is an ES module, as far as the path, the
/// package's `"type"` and a look at the text tell; `None` when only a trial
/// parse can (Node's syntax detection), which the loader does.
pub(super) fn esm_without_parse(path: &Path, text: &str) -> Option<bool> {
    match path.extension().and_then(|e| e.to_str()) {
        Some("mjs" | "mts") => return Some(true),
        Some("cjs" | "cts") => return Some(false),
        _ => {}
    }
    if let Some((_, pj)) = path.parent().and_then(resolve::nearest_package_json) {
        match pj.get("type").and_then(|t| t.as_str()) {
            Some("module") => return Some(true),
            Some("commonjs") => return Some(false),
            _ => {}
        }
    }
    // No "type": Node tries CommonJS and falls back to ESM on ESM syntax.
    // A statement-start `import`/`export` is the only way ESM syntax shows.
    let esm_like = text.lines().any(|l| {
        let l = l.trim_start();
        (l.starts_with("import") && !l.starts_with("import(")) || l.starts_with("export ")
            || l.starts_with("export{") || l.starts_with("export*")
    }) || text.contains("import.meta");
    if esm_like {
        None
    } else {
        Some(false)
    }
}

/// Whether a file's preparation strips TypeScript or JSX.
pub(super) fn strips(path: &Path, jsx: bool) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    transform::is_typescript(path) || jsx || ext == "jsx"
}

/// Parser identifiers for the workers' parses. An identifier only has to be
/// unique per parse (it tags template objects); the engine counts its own
/// from zero, so these start at the top half.
fn next_identifier() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1 << 31);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn work(job: Job) -> Done {
    let outcome = prepare(&job);
    match &outcome {
        Some(Outcome { parsed: Some(p), .. }) => {
            let specs: Vec<String> = p
                .module
                .items()
                .requests()
                .iter()
                .map(|s| p.interner.resolve_expect(*s).to_string())
                .collect();
            queue_imports(specs.iter().map(String::as_str), &job.path, &job.graph);
        }
        Some(Outcome { esm: false, text, .. }) => {
            // `require` calls with a literal specifier, as `require` resolves
            // them (a guess: any the module never makes are never used).
            let graph = Graph {
                mode: Mode::Cjs,
                jsx: false,
                jsx_auto: false,
                profile: Arc::new(Profile::default()),
                queued: Arc::clone(&job.graph.queued),
            };
            queue_imports(literal_requires(text).into_iter(), &job.path, &graph);
        }
        _ => {}
    }
    Done { original: job.original, outcome }
}

/// The specifiers of `require("…")` calls with a plain string literal.
fn literal_requires(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("require(") {
        let before = rest[..i].chars().next_back();
        rest = &rest[i + "require(".len()..];
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.') {
            continue;
        }
        let r = rest.trim_start();
        let Some(q) = r.chars().next().filter(|c| *c == '"' || *c == '\'') else { continue };
        let body = &r[1..];
        let Some(end) = body.find(|c| c == q || c == '\n' || c == '\\') else { continue };
        if body[end..].starts_with(q) && body[end + 1..].trim_start().starts_with(')') {
            out.push(&body[..end]);
        }
    }
    out
}

/// The steps of `Loader::prepare`, then the parse.
fn prepare(job: &Job) -> Option<Outcome> {
    let g = &job.graph;
    if g.mode == Mode::Cjs {
        // `require`'s own reading of a file: TypeScript stripped, nothing else.
        let text = if transform::is_typescript(&job.path) {
            transform::strip(&job.original, &job.path, false, false).ok()?
        } else {
            job.original.clone()
        };
        let script = parse_script(&job.path, &text);
        return Some(Outcome { esm: false, text, parsed: None, script });
    }
    // Node's own refusals of a TypeScript file are the engine's to raise.
    if g.mode != Mode::Jiti && transform::is_typescript(&job.path) && super::engine::native_strip_check(&job.path, &job.original).is_err() {
        return None;
    }
    let text = if strips(&job.path, g.jsx) {
        transform::strip(&job.original, &job.path, g.jsx, g.jsx_auto).ok()?
    } else {
        job.original.clone()
    };
    let esm = esm_without_parse(&job.path, &text)?;
    if !esm {
        let script = parse_script(&job.path, &text);
        return Some(Outcome { esm, text, parsed: None, script });
    }
    let text = transform::rewrite_pow(&text, true).unwrap_or(text);
    let text = if g.mode == Mode::Jiti { transform::jiti_import_reads(&text).unwrap_or(text) } else { text };
    let mut interner = Interner::default();
    let mut parser = boa_engine::parser::Parser::new(Source::from_bytes(text.as_bytes()).with_path(&job.path));
    parser.set_identifier(next_identifier());
    let parsed = parser
        .parse_module_unanalyzed(&mut interner)
        .ok()
        .map(|(module, source)| Parsed { module, source, interner });
    Some(Outcome { esm, text, parsed, script: None })
}

/// Parses a CommonJS module's wrapped source as a sloppy-mode script.
fn parse_script(path: &Path, text: &str) -> Option<ParsedScript> {
    let wrapped = cjs_wrapped(text.to_string());
    let mut interner = Interner::default();
    let mut parser = boa_engine::parser::Parser::new(Source::from_bytes(wrapped.as_bytes()).with_path(path));
    parser.set_identifier(next_identifier());
    let (script, source) = parser.parse_script_unanalyzed(&mut interner).ok()?;
    Some(ParsedScript { wrapped, script, source, interner })
}

//! Threads, where the target has them. WebAssembly without the threads
//! proposal has none: work meant for several threads runs on the calling
//! thread, in order, and nothing runs in the background.

/// Whether this target can start threads.
pub const SUPPORTED: bool = !cfg!(all(target_family = "wasm", not(target_feature = "atomics")));

/// How many threads to use at most: the machine's parallelism, `unknown`
/// when the machine does not say, and 1 where there are no threads.
pub fn parallelism(unknown: usize) -> usize {
    if !SUPPORTED {
        return 1;
    }
    std::thread::available_parallelism().map_or(unknown, |n| n.get())
}

/// Runs `a` and `b` and returns both results: `a` on a thread of its own
/// while `b` runs on this one, or `a` then `b` where there are no threads.
pub fn join<A, B, RA, RB>(a: A, b: B) -> (RA, RB)
where
    A: FnOnce() -> RA + Send,
    B: FnOnce() -> RB,
    RA: Send,
{
    if !SUPPORTED {
        let ra = a();
        return (ra, b());
    }
    std::thread::scope(|scope| {
        let handle = scope.spawn(a);
        let rb = b();
        (handle.join().expect("joined thread"), rb)
    })
}

/// Runs `worker` on `count` threads at once and waits for all of them. Each
/// worker takes its own items from a shared queue, so one worker on the
/// calling thread does the same work where there are no threads.
pub fn workers(count: usize, worker: impl Fn() + Sync) {
    workers_with_stack(count, None, worker)
}

/// [`workers`] with `stack` bytes of stack for each thread.
pub fn workers_with_stack(count: usize, stack: Option<usize>, worker: impl Fn() + Sync) {
    if !SUPPORTED || count <= 1 && stack.is_none() {
        worker();
        return;
    }
    std::thread::scope(|scope| {
        for _ in 0..count.max(1) {
            let mut builder = std::thread::Builder::new();
            if let Some(size) = stack {
                builder = builder.stack_size(size);
            }
            builder.spawn_scoped(scope, &worker).expect("spawn a worker thread");
        }
    });
}

/// Runs `f` on a thread with `stack` bytes of stack and waits for it.
/// Without threads `f` runs on the calling thread, whose stack the
/// WebAssembly link sets to the largest size the CLI asks for here
/// (`.cargo/config.toml`).
pub fn with_stack<R: Send>(stack: usize, f: impl FnOnce() -> R + Send) -> R {
    if !SUPPORTED {
        return f();
    }
    std::thread::scope(|scope| {
        std::thread::Builder::new().stack_size(stack).spawn_scoped(scope, f).expect("spawn a thread").join().expect("joined thread")
    })
}

/// Starts `f` in the background, where there are threads.
pub fn background(f: impl FnOnce() + Send + 'static) -> Option<std::thread::JoinHandle<()>> {
    if !SUPPORTED {
        return None;
    }
    Some(std::thread::spawn(f))
}

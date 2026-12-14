//! Processes: this one's identity, whether another one is running, and
//! running a program to its end. WASI has no processes: a WebAssembly build
//! reads process facts from `/proc` where the host shows the machine's
//! files (Linux), and asks its host to run programs and for the platform it
//! runs on (`imports.rs`).

use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Duration;

/// `process.pid`. Under WASI, the id of the host process that runs the
/// module where `/proc` shows it, else a number drawn once per run.
pub fn id() -> u32 {
    #[cfg(not(target_os = "wasi"))]
    {
        std::process::id()
    }
    #[cfg(target_os = "wasi")]
    {
        static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *ID.get_or_init(|| {
            std::fs::read_link("/proc/self").ok().and_then(|p| p.to_str()?.parse().ok()).unwrap_or_else(|| {
                use std::hash::{BuildHasher, Hasher};
                // The hasher's keys come from WASI's random source.
                let bits = std::collections::hash_map::RandomState::new().build_hasher().finish();
                (bits % 4_000_000) as u32 + 1_000
            })
        })
    }
}

/// `process.kill(pid, 0)` succeeds or fails with EPERM: the process is
/// running. Where WASI shows no `/proc`, nothing tells, and the process
/// counts as running.
pub fn is_alive(pid: i64) -> bool {
    #[cfg(not(target_os = "wasi"))]
    {
        // SAFETY: signal 0 only checks that the process exists.
        unsafe { libc::kill(pid as i32, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
    }
    #[cfg(target_os = "wasi")]
    {
        !proc_shown() || pid > 0 && std::path::Path::new(&format!("/proc/{pid}")).exists()
    }
}

/// `process.kill(pid, 0)` fails with ESRCH: no such process. Where WASI
/// shows no `/proc`, nothing tells, and the process does not count as gone.
pub fn is_gone(pid: i64) -> bool {
    #[cfg(not(target_os = "wasi"))]
    {
        // SAFETY: signal 0 only checks that the process exists.
        unsafe { libc::kill(pid as i32, 0) != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) }
    }
    #[cfg(target_os = "wasi")]
    {
        proc_shown() && !std::path::Path::new(&format!("/proc/{pid}")).exists()
    }
}

#[cfg(target_os = "wasi")]
fn proc_shown() -> bool {
    std::path::Path::new("/proc/self").exists()
}

/// The path of the running program. WASI has no path of its own for a
/// module: there it is the module path the host passes as the first
/// argument, made absolute.
pub fn current_exe() -> std::io::Result<PathBuf> {
    #[cfg(not(target_os = "wasi"))]
    {
        std::env::current_exe()
    }
    #[cfg(target_os = "wasi")]
    {
        let first = std::env::args_os().next().filter(|a| !a.is_empty());
        let Some(first) = first else { return Err(std::io::Error::from(std::io::ErrorKind::Unsupported)) };
        let path = PathBuf::from(first);
        Ok(if path.is_absolute() { path } else { std::env::current_dir()?.join(path) })
    }
}

/// A program to run to its end.
pub struct Command<'a> {
    pub program: &'a str,
    pub args: &'a [String],
    pub cwd: Option<&'a str>,
    /// Variables set on top of this process's environment.
    pub env: &'a [(String, String)],
    /// Stopped (killed) when it runs longer.
    pub timeout: Option<Duration>,
    /// Pass this process's standard output and error through instead of
    /// collecting them.
    pub inherit_output: bool,
}

/// How a program ended.
pub struct Output {
    /// The exit code, or None when a signal or the timeout stopped it.
    pub code: Option<i32>,
    pub timed_out: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Output {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }
}

/// Why a program did not start.
#[derive(Debug)]
pub enum StartError {
    /// No such program (ENOENT).
    NotFound,
    /// The program is there but may not run (EACCES and the rest).
    Denied,
    /// This build cannot run programs: its host offers none.
    Unsupported,
}

/// Runs `cmd` with no input and waits for it to end.
pub fn run(cmd: &Command) -> Result<Output, StartError> {
    #[cfg(not(target_os = "wasi"))]
    {
        native::run(std::process::Command::new(cmd.program), cmd)
    }
    #[cfg(target_os = "wasi")]
    {
        super::imports::run(cmd, false)
    }
}

/// Runs this CLI again with `cmd.args` (`cmd.program` is not read): the
/// same binary natively, a fresh instance of the same module under WASI.
pub fn run_self(cmd: &Command) -> Result<Output, StartError> {
    #[cfg(not(target_os = "wasi"))]
    {
        let exe = current_exe().map_err(|_| StartError::NotFound)?;
        native::run(std::process::Command::new(exe), cmd)
    }
    #[cfg(target_os = "wasi")]
    {
        super::imports::run(cmd, true)
    }
}

/// `process.platform` and `process.arch`, by Node's names: the machine's,
/// natively; under WASI, those of the host that runs the module, or None
/// when the host does not say.
pub fn platform() -> Option<(String, String)> {
    #[cfg(not(target_os = "wasi"))]
    {
        let os = match std::env::consts::OS {
            "macos" => "darwin",
            "windows" => "win32",
            os => os,
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            "x86" => "ia32",
            "powerpc64" => "ppc64",
            arch => arch,
        };
        Some((os.to_string(), arch.to_string()))
    }
    #[cfg(target_os = "wasi")]
    {
        super::imports::platform()
    }
}

/// A program that runs beside this one, with its standard input and output
/// piped to this process and its standard error passed through.
pub struct Piped {
    #[cfg(not(target_os = "wasi"))]
    child: std::process::Child,
    #[cfg(target_os = "wasi")]
    id: u64,
    #[cfg(target_os = "wasi")]
    stdin: bool,
    #[cfg(target_os = "wasi")]
    stdout: bool,
}

/// The write end of a piped program's standard input. Dropping it closes
/// the pipe: the program reads the end of its input.
pub struct PipeIn {
    #[cfg(not(target_os = "wasi"))]
    pipe: std::process::ChildStdin,
    #[cfg(target_os = "wasi")]
    id: u64,
}

/// The read end of a piped program's standard output. A read blocks until
/// the program writes bytes or closes its output.
pub struct PipeOut {
    #[cfg(not(target_os = "wasi"))]
    pipe: std::process::ChildStdout,
    #[cfg(target_os = "wasi")]
    id: u64,
    #[cfg(target_os = "wasi")]
    buf: Vec<u8>,
    #[cfg(target_os = "wasi")]
    pos: usize,
}

/// Starts `program` with `args` in `cwd`, its standard input and output
/// piped. The error is the operating system's, natively; under WASI it
/// carries the host's error code, and `Unsupported` means that the host
/// cannot start programs.
pub fn spawn_piped(program: &str, args: &[String], cwd: Option<&str>) -> std::io::Result<Piped> {
    #[cfg(not(target_os = "wasi"))]
    {
        use std::process::Stdio;
        let mut c = std::process::Command::new(program);
        c.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        if let Some(dir) = cwd {
            c.current_dir(dir);
        }
        Ok(Piped { child: c.spawn()? })
    }
    #[cfg(target_os = "wasi")]
    {
        let id = super::imports::spawn(program, args, cwd)?;
        Ok(Piped { id, stdin: true, stdout: true })
    }
}

impl Piped {
    /// The program's standard input, once.
    pub fn take_stdin(&mut self) -> Option<PipeIn> {
        #[cfg(not(target_os = "wasi"))]
        {
            self.child.stdin.take().map(|pipe| PipeIn { pipe })
        }
        #[cfg(target_os = "wasi")]
        {
            std::mem::take(&mut self.stdin).then_some(PipeIn { id: self.id })
        }
    }

    /// The program's standard output, once.
    pub fn take_stdout(&mut self) -> Option<PipeOut> {
        #[cfg(not(target_os = "wasi"))]
        {
            self.child.stdout.take().map(|pipe| PipeOut { pipe })
        }
        #[cfg(target_os = "wasi")]
        {
            std::mem::take(&mut self.stdout).then_some(PipeOut { id: self.id, buf: Vec::new(), pos: 0 })
        }
    }

    /// Stops the program (SIGKILL).
    pub fn kill(&mut self) {
        #[cfg(not(target_os = "wasi"))]
        {
            let _ = self.child.kill();
        }
        #[cfg(target_os = "wasi")]
        {
            super::imports::pipe_op("kill", self.id);
        }
    }

    /// Waits for the program to end; its exit code, or None when a signal
    /// stopped it.
    pub fn wait(&mut self) -> Option<i32> {
        #[cfg(not(target_os = "wasi"))]
        {
            self.child.wait().ok().and_then(|s| s.code())
        }
        #[cfg(target_os = "wasi")]
        {
            super::imports::pipe_op("wait", self.id).and_then(|a| a["code"].as_i64()).map(|c| c as i32)
        }
    }
}

impl Write for PipeIn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        #[cfg(not(target_os = "wasi"))]
        {
            self.pipe.write(buf)
        }
        #[cfg(target_os = "wasi")]
        {
            super::imports::pipe_write(self.id, buf)?;
            Ok(buf.len())
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        #[cfg(not(target_os = "wasi"))]
        {
            self.pipe.flush()
        }
        #[cfg(target_os = "wasi")]
        {
            Ok(())
        }
    }
}

#[cfg(target_os = "wasi")]
impl Drop for PipeIn {
    fn drop(&mut self) {
        super::imports::pipe_op("close", self.id);
    }
}

impl Read for PipeOut {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        #[cfg(not(target_os = "wasi"))]
        {
            self.pipe.read(out)
        }
        #[cfg(target_os = "wasi")]
        {
            if self.pos == self.buf.len() {
                // The host answers with every byte it holds, so one request
                // serves many small reads.
                self.buf = super::imports::pipe_read(self.id)?;
                self.pos = 0;
            }
            let n = out.len().min(self.buf.len() - self.pos);
            out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }
}

#[cfg(not(target_os = "wasi"))]
mod native {
    use super::{Command, Output, StartError};
    use std::io::Read;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    pub fn run(mut c: std::process::Command, cmd: &Command) -> Result<Output, StartError> {
        c.args(cmd.args).stdin(Stdio::null());
        if let Some(dir) = cmd.cwd {
            c.current_dir(dir);
        }
        for (k, v) in cmd.env {
            c.env(k, v);
        }
        if !cmd.inherit_output {
            c.stdout(Stdio::piped()).stderr(Stdio::piped());
        }
        let mut child = c.spawn().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { StartError::NotFound } else { StartError::Denied })?;
        // Read both pipes while the program runs, so a full pipe never
        // blocks it.
        let drain = |pipe: Option<Box<dyn Read + Send>>| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                if let Some(mut p) = pipe {
                    let _ = p.read_to_end(&mut buf);
                }
                buf
            })
        };
        let out = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
        let err = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
        let start = Instant::now();
        let mut timed_out = false;
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) => {
                    if cmd.timeout.is_some_and(|t| start.elapsed() > t) {
                        let _ = child.kill();
                        let _ = child.wait();
                        timed_out = true;
                        break None;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break None,
            }
        };
        Ok(Output {
            code: status.and_then(|s| s.code()),
            timed_out,
            stdout: out.join().unwrap_or_default(),
            stderr: err.join().unwrap_or_default(),
        })
    }
}

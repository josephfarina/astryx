//! What the CLI asks of the machine it runs on.
//!
//! A native build calls the operating system. The WebAssembly build
//! (`wasm32-wasip1`) gets files, clocks, the environment and the standard
//! streams from WASI. WASI has no processes, no network and no threads:
//! network requests and other programs come from the program that hosts the
//! module, through the `astryx_host` imports (`imports.rs`), and work that
//! runs on several threads natively runs on the calling thread there.

pub mod fs;
pub mod net;
pub mod process;
pub mod threads;

#[cfg(target_os = "wasi")]
mod imports;

/// Start-up that the platform needs before any command runs. WASI has no
/// working folder of its own: the host passes the folder the command runs
/// in as `PWD`, the variable a POSIX shell keeps for it.
pub fn init() {
    #[cfg(target_os = "wasi")]
    if let Some(dir) = std::env::var_os("PWD") {
        let _ = std::env::set_current_dir(dir);
    }
}

# The WebAssembly build

`astryx.wasm` is the same Rust CLI built for WebAssembly with WASI preview 1
(`wasm32-wasip1`). It must print what the native binary prints; the
conformance suite runs it under Node and under wasmtime (`--bin` given one of
the runners below).

## Build

    rustup target add wasm32-wasip1
    WASI_SDK_PATH=/path/to/wasi-sdk cargo build --release --target wasm32-wasip1

The module is `target/wasm32-wasip1/release/astryx.wasm`. wasi-sdk supplies the
C compiler for the vendored zlib (the one Node bundles); for WebAssembly it
builds zlib's portable path, which emits the same deflate stream as Node's.

## Run

Put `astryx.wasm` beside the files in this folder.

- Node: `node astryx.mjs <command> ...` (the file is also executable).
- wasmtime: `astryx-wasmtime <command> ...`. `wasmtime compile astryx.wasm -o
  astryx.cwasm` compiles the module ahead of time for that wasmtime, so it
  starts without compiling it again.

## What the host gives the module

- Files: the machine's files from `/` (one WASI preopen).
- The working folder, as `PWD`: WASI has none of its own.
- The program path, as the first argument: the CLI finds its own package
  (`packages/cli` beside this crate) from it, as the native binary does from
  its executable.
- Two imports, `astryx_host.request(kind, body) -> length | -1` and
  `astryx_host.take(buffer)`, for what WASI lacks. A request is a kind and a
  JSON body; -1 means the host does not offer that kind.
  - `fetch` `{url, headers, timeoutMs, redirects, maxBody}` →
    `{status, headers, body, bodyError?}` (body in base64) or
    `{error: "timeout" | "failed"}`.
  - `run` `{program | self: true, args, cwd, env, timeoutMs, inheritOutput}` →
    `{code, timedOut, stdout, stderr}` or `{error: "ENOENT" | ...}`.

  `astryx.mjs` answers both with Node's `fetch` and `child_process`.
  `host-none.wat` answers -1 to both: under it the CLI behaves as on a machine
  with no network that cannot start programs.

The module has no threads: work the native binary spreads over threads runs
on one, and the link reserves a 64 MiB stack for the deep recursion that
native builds give large thread stacks (`.cargo/config.toml`).

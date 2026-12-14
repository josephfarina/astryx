# The Astryx CLI in a browser

A small demo that runs the WebAssembly build of the CLI (`astryx.wasm`) in a
browser, over an in-memory project, for `search`, `component` and `docs`.
There is no server and no network: the page holds the module and the files
the commands read.

| File                     | What it does                                                                                                                                                                                     |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `wasi.mjs`               | WASI preview 1 over an in-memory file system (directories, files, symbolic links, times, writes), and the file pack format. The `astryx_host` imports offer nothing, as `../host-none.wat` does. |
| `runner.mjs`             | Unpacks the files, compiles the module once, runs each command in a fresh instance.                                                                                                              |
| `worker.mjs`             | The Web Worker around `runner.mjs`. A page whose content security policy refuses workers runs `runner.mjs` on its own thread, and stops responding while a command runs.                         |
| `index.html`, `page.mjs` | The page: a command box, example buttons, the output and each command's time.                                                                                                                    |
| `demo.mjs`               | The example commands, the in-memory layout and the environment.                                                                                                                                  |
| `pack.mjs`               | Traces the example commands under Node's WASI and packs what they read into `files.bin.gz`.                                                                                                      |
| `build.mjs`              | Builds one self-contained HTML file: page, worker and pack inline.                                                                                                                               |
| `check.mjs`              | Runs the examples in headless Chromium, compares the page's output with the native CLI's, byte for byte, and takes screenshots.                                                                  |

## The in-memory tree

| Path            | Holds                                                                                                                                                                      |
| --------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `/astryx`       | the files of the checkout the commands read, with the module at the same place as on disk (`packages/cli-rs/<dir>/astryx.wasm`), so the CLI finds its root, `packages/cli` |
| `/project`      | the project the commands run in (the working folder), with `@astryxdesign/core` in `node_modules`                                                                          |
| `/home`, `/tmp` | empty                                                                                                                                                                      |

`pack.mjs` finds the files by running each command under strace: it keeps
every path a run reached in the checkout and the project, and every entry
of a directory the CLI listed. Other commands may need files the pack does
not hold; pass them with `--command` to pack them too.

## Build and run

Build the module first (`cargo build --release --target wasm32-wasip1` in
`packages/cli-rs`) and copy it, with `../astryx.mjs`, into a folder under
`packages/cli-rs` of a checkout with built packages. Then, from this folder
(Linux, with strace):

```sh
node pack.mjs --module <checkout>/packages/cli-rs/<dir>/astryx.wasm --project <project> --out files.bin.gz
node build.mjs --pack files.bin.gz --out astryx-demo.html
```

Open `astryx-demo.html` from disk, or serve this folder with `files.bin.gz`
in it and open `index.html`.

To check it against the native build of the CLI:

```sh
node check.mjs --chromium <chromium> --native <checkout>/target/release/astryx \
  --project <project> --shots shots --html astryx-demo.html
```

## Limits

- No processes and no network: commands that need either answer as on an
  offline machine that cannot start programs.
- Standard input is empty; standard output and standard error are not a
  terminal.
- `poll_oneoff` supports clock subscriptions only, and waits by spinning.
- A file the CLI writes stays in memory until the page reloads.

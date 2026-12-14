# Conformance suite

Compares the Rust clone with the JS CLI: stdout, stderr, exit code and every
file a run creates, changes or deletes. The goldens come from the JS CLI in
`packages/cli` of the same checkout.

## Reference

The goldens are the JS CLI's behavior on the Node release the repository pins
in `.nvmrc`, the official nodejs.org build, with the npm it ships. Node's own
messages, number formatting and bundled zlib reach the output, so every script
here refuses to run on another Node version.

Goldens are not committed: `record.mjs` writes them to `golden/` from the
checkout's JS CLI, and `golden/META.json` names the commit they come from.
Record them again whenever `packages/cli` changes.

## Run it

```sh
pnpm build   # the fixtures copy the built packages
node packages/cli-rs/conformance/record.mjs        # goldens from the JS CLI
node packages/cli-rs/conformance/run.mjs --bin <worktree>/target/release/astryx \
  [--command search,docs] [--case <id>[,<id>]] [--jobs 16] [--show-diff] [--max-diffs 50] [--failed]
```

- Prints pass/total per command and the first diffs; writes `conformance/report.json`
  (every failure with want/got). `--failed` reruns only the last report's failures.
- `--command` names a cases file (`cases/<command>.json`); `root` holds the
  bare `astryx`, `--help`, `--version` and unknown-command cases.
- The clone's CLI root is found from the binary path (the `packages/cli` of the
  checkout that holds it); override with `--cli-root`.
- Exit 0 only when every selected case passes.

## Case format

`cases/<command>.json` (generated, rewritten by `gen-cases.mjs`: never edit it) and
`cases/<command>.<name>.json` (hand-written; use one file per lane, e.g.
`cases/docs.docs-lane.json`) are JSON arrays of cases. Ids are unique per command
across its files.

```json
{"id": "component_Button_--json", "args": ["component", "Button", "--json"], "fixture": "app"}
```

| field      | required | meaning                                                                       |
| ---------- | -------- | ----------------------------------------------------------------------------- |
| `id`       | yes      | unique in its file; also the golden's file name                                |
| `args`     | yes      | argv after `astryx`                                                           |
| `fixture`  | no       | project to run in (default `app`), see below                                  |
| `cwd`      | no       | folder to run in, relative to the work root (default: the fixture's folder)   |
| `stdin`    | no       | text written to stdin (default: empty, closed; stdin is never a TTY)           |
| `tty`      | no       | `true`: run under a pseudo-terminal (`script`); stdout and stderr arrive merged in `stdout`, with CRLF |
| `pre`      | no       | list of argv arrays run first with the same binary in the same work tree (output and exit ignored), e.g. `[["theme","add","neutral"]]` before `theme remove neutral`; a `{"write": <path>, "text": <text>}` step writes that file, relative to the case's folder |
| `env`      | no       | extra environment variables, added to the pinned set; `null` unsets one       |
| `timeoutMs`| no       | default 20000 in run.mjs (`--timeout`), 120000 in record.mjs; record.mjs retries a timeout and never keeps one as a golden |
| `gen`      | no       | `true` on generated cases                                                      |

stdout and stderr are regular files (not pipes, not TTYs) unless `tty` is set: Node can exit with pipe
writes pending, which cut long outputs short at random.

To add cases: put them in your own `cases/<command>.<name>.json`, then record
their goldens from the JS CLI: `node record.mjs --command <command> --missing`.
Commit the cases.

A golden, `golden/<command>/<id>.json`, holds `stdout`, `stderr`, `exit` and
`files`: `[{path, status: created|changed|deleted, text | base64 | sha256+size | link}]`,
sorted by path. Paths are relative to the work root (`home/...` is `$HOME`).
Files under `tmp/` (`$TMPDIR`) and `home/.npm/` (npm's own cache and logs, from
commands that run `npm pack`) are not compared, nor is `node_modules/.cache/jiti`
at any depth, nor `home/.cache/astryx/transpiled` (or `astryx/transpiled` under the `XDG_CACHE_HOME` a case sets: the JS CLI's copies of what jiti
transpiles for it): the clone loads modules without jiti.

## Environment (identical for both binaries)

- Work root `/tmp/astryx-conformance/work` (an empty mount point; the fixtures,
  scratch folders and download cache live in `~/.cache/astryx-conformance`, or
  `$ASTRYX_CONFORMANCE_DATA`). Each case runs in a private mount
  and network namespace: the fixtures are a read-only lower layer and the
  case's writes go to its own overlay upper layer. So every case sees the same
  absolute paths, cases (and lanes) run in parallel, and nothing a case does
  touches the shared fixtures or the network.
- Fixtures (`setup.mjs`, real copies of the published files of each package;
  it refuses a package whose entry points are not built):
  - `app`: `@astryxdesign/core` installed; `src/App.tsx`.
  - `empty`: an empty folder, outside any project.
  - `integration`: `app` plus `@acme/kit`, an integration with a component
    (`.doc.mjs` and a TypeScript `.doc.ts`), a block template, a docs topic and a theme.
  - `author`: the cwd is an integration package being authored (`@acme/widgets`).
  - `large`: core plus every first-party integration, build and every first-party theme.
  - `nocore`: declares core, not installed. `brokencore`: core's package.json is invalid JSON.
  - `plain`: a project that does not use Astryx.
  - `inputs`: shared input files (`palette.config.json`, `not-json.json`, `page.tsx`).
- Env: only `PATH=<conformance bin>:/usr/bin:/bin` (the bin folder holds the
  pinned `node`, `npm` and `npx`),
  `HOME=<work>/home` (empty), `TMPDIR=<work>/tmp`, `USER=astryx`, `LANG=C.UTF-8`,
  `TERM=dumb`, `NO_COLOR=1`, `FORCE_COLOR=0`, `COLUMNS=100`, `TZ=UTC`,
  `NO_UPDATE_NOTIFIER=1` (the CLI's own switch for its latest-version check and
  update notices), `CI=1` (test runs never count as real use).
- Wall clock: `LD_PRELOAD` of `shim/fixedtime.c` makes every realtime clock read
  (`clock_gettime(CLOCK_REALTIME)`, `gettimeofday`, `time`) return
  2026-11-10T00:00:00Z, so timestamps the CLI writes (e.g. `notifiedAt` in
  `~/.config/astryx/state.json`) are reproducible. Monotonic clocks are real.
  The clone must read the wall clock through libc (Rust's `SystemTime` does).
- The only normalization: each CLI's package root (and its realpath) is written
  as `<cli>` in stdout, stderr and file contents.

## Scripts

- `setup.mjs`: builds the fixtures (atomic; skipped when the stamp matches).
- `gen-cases.mjs`: regenerates the `gen` cases from `astryx manifest --json`
  (every command and subcommand: `--help`, `-h`, `help <cmd>`, bare, `--json`,
  each documented example, each flag, each choice value, bad and missing values,
  unknown flag, extra arguments, unknown subcommand, other fixtures) plus entity
  sweeps (every component, hook, template, docs topic and section, theme, theme
  target; many search/build/discover queries with typos and several words) and
  TTY/stdin cases.
- `record.mjs [--command x] [--case id] [--missing] [--stale] [--once] [--jobs n]`: records
  goldens from the JS CLI, running each case twice. A case whose two runs differ
  runs three more times; the most complete output (the JS CLI sometimes cuts
  stderr short when it exits with a write pending) is kept, marked
  `"nondeterministic": true` and listed in `golden/NONDETERMINISTIC.json`.
- `run.mjs`: as above.
- `bench.mjs --bin <astryx>`: times the JS CLI and the clone on a representative
  set of cases in the same sandbox and writes `bench.md`.
- `runtime-bench.mjs --bin <astryx> --wasm-dir <dist> [--wasm-opt <wasm-opt>] [--runs 5]`:
  compares the JS CLI, the native clone and the WebAssembly build under Node and
  wasmtime (compiled each run, precompiled, and with wasmtime's compile cache):
  download and install sizes, cold and warm times, and peak memory, in the same
  sandbox. With `--wasm-opt` it also optimizes the module (`-Oz`, `-O3`) and checks
  that each optimized module prints the same output. Writes `runtime-bench.json`
  and `runtime-bench.md` (the file header lists the dist layout).
- `stress.mjs --bin <astryx> --command <file> [--case ids] [--runs 300 | --per-case n] [--jobs 64]`:
  runs cases many times in parallel to catch hangs and flaky output under load,
  each run compared with its golden as `run.mjs` compares it (files included);
  a run that times out gets the stacks of its live processes before it is
  killed. A nondeterministic golden is run but not judged.

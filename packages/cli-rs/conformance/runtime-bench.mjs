#!/usr/bin/env node
// Compares the ways the CLI can run: the JS CLI, the native clone, and the
// WebAssembly build under Node and under wasmtime (compiled each run, from a
// precompiled .cwasm, and with wasmtime's compile cache). Measures download
// and install sizes, cold and warm times, and peak memory, in the sandbox
// run.mjs uses (overlay over the fixtures, no network, pinned env).
//
// Usage: node runtime-bench.mjs --bin <native astryx> --wasm-dir <dist> [--wasm-opt <wasm-opt>]
//          [--fixture app] [--runs 5] [--query button] [--topic tokens] [--request "..."]
//          [--theme themes:themes/ocean.ts] [--only <text>] [--merge <json>] [--json <file>] [--md <file>]
//
// <dist> holds astryx.wasm, astryx.cwasm, the files of packages/cli-rs/wasm and a
// `wasmtime`. It must sit inside the checkout, like the native binary: the clone
// finds its CLI root from its own path. With --wasm-opt, the module is also
// optimized with -Oz and -O3 into sibling folders (<dist>-Oz, <dist>-O3), each
// checked for output identical to the unoptimized module.
//
// Commands run in --fixture, except `theme build`, which builds the theme
// source --theme names (<fixture>:<file>) to its default output. --only times
// the commands whose arguments contain the text. --merge adds this run's times
// to an earlier report and keeps its sizes (and its optimized dists, which
// must still be on disk), so one command can be added or re-timed alone.
//
// Cold is the first run of a runtime with nothing cached for it: a fresh temp
// and cache folder (TMPDIR, XDG_CACHE_HOME), which hold the JS CLI's compile
// and transpile caches, the CLI's kept catalogs and wasmtime's compile cache.
// Warm is the median of --runs runs after it with the same folders kept. The
// operating system's page cache is not dropped, so the files are in memory
// for every run.

import {spawn, spawnSync} from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {checkArgs, cloneCliRoot, ensureDirs, ensureTimer, jsBin, SCRATCH, timeCase, WORK} from './lib.mjs';
import {HERE, setup} from './setup.mjs';

const argv = process.argv.slice(2);
checkArgs(argv, {
  values: ['bin', 'wasm-dir', 'wasm-opt', 'fixture', 'runs', 'query', 'topic', 'request', 'theme', 'only', 'merge', 'json', 'md'],
  flags: [],
  usage: 'usage: node runtime-bench.mjs --bin <astryx> --wasm-dir <dist> [--wasm-opt <wasm-opt>] [--fixture app] [--runs 5] [--json file] [--md file]',
});
const opt = name => {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 ? argv[i + 1] : undefined;
};
if (!opt('bin') || !opt('wasm-dir')) {
  console.error('usage: node runtime-bench.mjs --bin <astryx> --wasm-dir <dist> [--wasm-opt <wasm-opt>]');
  process.exit(2);
}
const NATIVE = path.resolve(opt('bin'));
const DIST = path.resolve(opt('wasm-dir'));
const WASM_OPT = opt('wasm-opt') ? path.resolve(opt('wasm-opt')) : null;
const FIXTURE = opt('fixture') ?? 'app';
const RUNS = Number(opt('runs') ?? 5);
const [THEME_FIXTURE, THEME_FILE] = (opt('theme') ?? 'themes:themes/ocean.ts').split(':');
const MERGE = opt('merge') ? JSON.parse(fs.readFileSync(path.resolve(opt('merge')), 'utf8')) : null;
const COMMANDS = [
  {fixture: FIXTURE, args: ['--help']},
  {fixture: FIXTURE, args: ['search', opt('query') ?? 'button']},
  {fixture: FIXTURE, args: ['component', 'Button']},
  {fixture: FIXTURE, args: ['docs', opt('topic') ?? 'tokens']},
  {fixture: FIXTURE, args: ['build', opt('request') ?? 'settings page with a profile form']},
  {fixture: FIXTURE, args: ['doctor']},
  {fixture: THEME_FIXTURE, args: ['theme', 'build', THEME_FILE]},
]
  .map(c => ({...c, key: c.args.join(' ')}))
  .filter(c => !opt('only') || c.key.includes(opt('only')));
/** Commands whose peak memory the report lists, with theme build. */
const MEMORY_COMMANDS = ['search', 'doctor'];

const run = (cmd, args, opts = {}) => {
  const r = spawnSync(cmd, args, {maxBuffer: 1 << 30, ...opts});
  if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')} failed: ${r.stderr}`);
  return r.stdout;
};

// --- WebAssembly module sections --------------------------------------------

/** Reads unsigned LEB128 numbers from buf, starting at `at`. */
function reader(buf, at) {
  const r = {
    at,
    uleb() {
      let n = 0;
      let shift = 0;
      let byte;
      do {
        byte = buf[r.at++];
        n += (byte & 0x7f) * 2 ** shift;
        shift += 7;
      } while (byte & 0x80);
      return n;
    },
    name() {
      const len = r.uleb();
      const text = buf.subarray(r.at, r.at + len).toString();
      r.at += len;
      return text;
    },
  };
  return r;
}

/** The sections of a module: [{id, name, start, end, size}]; start and size include the header. */
function sections(buf) {
  const out = [];
  const r = reader(buf, 8);
  while (r.at < buf.length) {
    const start = r.at;
    const id = buf[r.at++];
    const size = r.uleb();
    const body = r.at;
    const name = id === 0 ? r.name() : null;
    out.push({id, name, start, body, end: body + size, size: body + size - start});
    r.at = body + size;
  }
  return out;
}

/** The module without its custom sections (names, producers, target features). */
function stripCustom(buf) {
  return Buffer.concat([buf.subarray(0, 8), ...sections(buf).filter(s => s.id !== 0).map(s => buf.subarray(s.start, s.end))]);
}

// LLVM and binaryen name one feature differently.
const BINARYEN_FEATURE = {'nontrapping-fptoint': 'nontrapping-float-to-int'};

/** The features the module's target_features section enables, as wasm-opt flags. */
function featureFlags(buf) {
  const s = sections(buf).find(x => x.name === 'target_features');
  if (!s) return [];
  const r = reader(buf, s.body);
  r.name();
  const flags = [];
  for (let count = r.uleb(); count > 0; count--) {
    const prefix = String.fromCharCode(buf[r.at++]);
    const name = r.name();
    if (prefix === '+') flags.push(`--enable-${BINARYEN_FEATURE[name] ?? name}`);
  }
  return flags;
}

const SECTION_NAMES = {1: 'type', 2: 'import', 3: 'function', 4: 'table', 5: 'memory', 6: 'global', 7: 'export', 8: 'start', 9: 'element', 10: 'code', 11: 'data', 12: 'datacount'};
const sectionSizes = buf => Object.fromEntries(sections(buf).map(s => [s.id === 0 ? `custom:${s.name}` : SECTION_NAMES[s.id] ?? `id${s.id}`, s.size]));

// --- Sizes -------------------------------------------------------------------

/** The byte length of what `cmd args` writes for buf on its standard input. */
function outputLength(cmd, args, buf) {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, {stdio: ['pipe', 'pipe', 'inherit']});
    let n = 0;
    child.stdout.on('data', d => {
      n += d.length;
    });
    child.on('error', reject);
    child.on('close', code => (code === 0 ? resolve(n) : reject(new Error(`${cmd} exited ${code}`))));
    child.stdin.end(buf);
  });
}

/** Raw and compressed sizes of a file's bytes; the compressors run at once. */
async function compressed(buf) {
  const [gzip9, brotli11, zstd19] = await Promise.all([
    outputLength('gzip', ['-9', '-c', '-n'], buf),
    outputLength('brotli', ['-q', '11', '-c'], buf),
    outputLength('zstd', ['-19', '-c', '-q'], buf),
  ]);
  return {raw: buf.length, gzip9, brotli11, zstd19};
}

async function wasmSizes(file) {
  const buf = fs.readFileSync(file);
  const [all, stripped] = await Promise.all([compressed(buf), compressed(stripCustom(buf))]);
  return {file: path.basename(file), sections: sectionSizes(buf), ...all, stripped};
}

async function nativeSizes(file) {
  const buf = fs.readFileSync(file);
  const tmp = path.join(os.tmpdir(), `runtime-bench-strip-${process.pid}`);
  run('strip', ['-o', tmp, file]);
  const stripped = fs.readFileSync(tmp);
  fs.rmSync(tmp);
  const gz = b => outputLength('gzip', ['-9', '-c', '-n'], b);
  const [gzip9, strippedGzip9] = await Promise.all([gz(buf), gz(stripped)]);
  return {raw: buf.length, gzip9, stripped: stripped.length, strippedGzip9};
}

/** Bytes of every file under dir, symlinks not followed, nested node_modules skipped. */
function treeBytes(dir, {skipNodeModules}) {
  let total = 0;
  let files = 0;
  const walk = d => {
    for (const e of fs.readdirSync(d, {withFileTypes: true})) {
      if (skipNodeModules && e.name === 'node_modules') continue;
      const p = path.join(d, e.name);
      if (e.isDirectory()) walk(p);
      else if (e.isFile()) {
        total += fs.statSync(p).size;
        files++;
      }
    }
  };
  walk(dir);
  return {bytes: total, files};
}

/**
 * The JS CLI as npm would install it: the files `npm pack` puts in its
 * package, plus every package of its production dependency tree (dependencies
 * and the optional dependencies this platform installs), resolved the way Node
 * resolves them from the checkout's installed node_modules. Each package
 * counts once, its own files only.
 */
function jsInstallSize() {
  const cliDir = jsBin().cliRoot;
  const pack = JSON.parse(run('npm', ['pack', '--dry-run', '--json', '--ignore-scripts'], {cwd: cliDir, encoding: 'utf8'}))[0];
  const seen = new Map();
  const missingOptional = [];
  const resolveFrom = (fromDir, name) => {
    let d = fromDir;
    while (true) {
      const candidate = path.join(d, 'node_modules', name);
      if (fs.existsSync(path.join(candidate, 'package.json'))) return fs.realpathSync(candidate);
      const up = path.dirname(d);
      if (up === d) return null;
      d = up;
    }
  };
  const visit = (pkgDir, deps, optional) => {
    for (const [name, isOptional] of [...Object.keys(deps).map(n => [n, false]), ...Object.keys(optional).map(n => [n, true])]) {
      const dir = resolveFrom(pkgDir, name);
      if (!dir) {
        if (isOptional) missingOptional.push(name);
        else throw new Error(`cannot resolve ${name} from ${pkgDir}`);
        continue;
      }
      if (seen.has(dir)) continue;
      const pkg = JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8'));
      seen.set(dir, {name: pkg.name, version: pkg.version, ...treeBytes(dir, {skipNodeModules: true})});
      visit(dir, pkg.dependencies ?? {}, pkg.optionalDependencies ?? {});
    }
  };
  const cliPkg = JSON.parse(fs.readFileSync(path.join(cliDir, 'package.json'), 'utf8'));
  visit(cliDir, cliPkg.dependencies ?? {}, cliPkg.optionalDependencies ?? {});
  const deps = [...seen.values()];
  const depBytes = deps.reduce((n, d) => n + d.bytes, 0);
  const depFiles = deps.reduce((n, d) => n + d.files, 0);
  const biggest = [...deps].sort((a, b) => b.bytes - a.bytes).slice(0, 5).map(d => ({name: d.name, bytes: d.bytes}));
  return {
    method: 'npm pack --dry-run of packages/cli plus its production dependency tree as installed in the checkout',
    package: {tarball: pack.size, unpacked: pack.unpackedSize, files: pack.entryCount},
    dependencies: {packages: deps.length, bytes: depBytes, files: depFiles, biggest, optionalNotInstalled: missingOptional.length},
    installedBytes: pack.unpackedSize + depBytes,
  };
}

// --- Dists -------------------------------------------------------------------

const DIST_FILES = ['astryx.mjs', 'astryx-wasmtime', 'host-none.wat'];

/** Runs a command to its end without blocking; rejects on failure. */
function runAsync(cmd, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, {stdio: ['ignore', 'ignore', 'inherit']});
    child.on('error', reject);
    child.on('close', code => (code === 0 ? resolve() : reject(new Error(`${cmd} ${args.join(' ')} exited ${code}`))));
  });
}

/** A sibling dist, <dist>-<level>, whose astryx.wasm is the module optimized at `level`, with its own .cwasm. */
async function optimize(level) {
  const dir = `${DIST}-${level}`;
  fs.rmSync(dir, {recursive: true, force: true});
  fs.mkdirSync(dir);
  for (const f of DIST_FILES) fs.copyFileSync(path.join(DIST, f), path.join(dir, f));
  fs.symlinkSync(fs.realpathSync(path.join(DIST, 'wasmtime')), path.join(dir, 'wasmtime'));
  const src = path.join(DIST, 'astryx.wasm');
  const module = path.join(dir, 'astryx.wasm');
  const flags = featureFlags(fs.readFileSync(src));
  const t = process.hrtime.bigint();
  await runAsync(WASM_OPT, [...flags, `-${level}`, src, '-o', module]);
  const seconds = Number(process.hrtime.bigint() - t) / 1e9;
  await runAsync(path.join(dir, 'wasmtime'), ['compile', module, '-o', path.join(dir, 'astryx.cwasm')]);
  return {dir, seconds, flags};
}

// --- Runtimes ----------------------------------------------------------------

/** wasmtime run with the flags astryx-wasmtime passes, for a run in `cwd`. */
const wasmtime = (dist, extra, module, cwd) => [
  path.join(dist, 'wasmtime'),
  'run',
  ...extra,
  '--dir',
  '/::/',
  '-S',
  'inherit-env',
  '--env',
  `PWD=${cwd}`,
  '--argv0',
  path.join(dist, 'astryx.wasm'),
  '--preload',
  `astryx_host=${path.join(dist, 'host-none.wat')}`,
  path.join(dist, module),
];

/** Each runtime: a name and its command for a state folder and a working folder. */
function runtimes(dist, tag = '') {
  return [
    {name: `wasm-node${tag}`, cmd: () => [process.execPath, '--disable-warning=ExperimentalWarning', path.join(dist, 'astryx.mjs')]},
    // wasmtime caches compiled modules by default where it finds a cache folder; cache=n compiles every run.
    {name: `wasmtime-wasm${tag}`, cmd: (state, cwd) => wasmtime(dist, ['-C', 'cache=n'], 'astryx.wasm', cwd)},
    {name: `wasmtime-cwasm${tag}`, cmd: (state, cwd) => wasmtime(dist, ['--allow-precompiled'], 'astryx.cwasm', cwd)},
    {
      name: `wasmtime-cache${tag}`,
      cmd: (state, cwd) => {
        const config = path.join(state, 'wasmtime-cache.toml');
        fs.writeFileSync(config, `[cache]\ndirectory = ${JSON.stringify(path.join(state, 'wasmtime-cache'))}\n`);
        return wasmtime(dist, ['-C', 'cache=y', '-C', `cache-config=${config}`], 'astryx.wasm', cwd);
      },
    },
  ];
}

const median = xs => {
  const s = [...xs].sort((a, b) => a - b);
  return s[Math.floor(s.length / 2)];
};

let stateSeq = 0;
/** One cold run and RUNS warm runs of a command, in a fresh state folder. */
async function measure(rt, {fixture, args}) {
  const state = path.join(SCRATCH, `runtime-bench-${process.pid}-${++stateSeq}`);
  fs.mkdirSync(path.join(state, 'tmp'), {recursive: true});
  fs.mkdirSync(path.join(state, 'cache'), {recursive: true});
  const c = {fixture, args, env: {TMPDIR: path.join(state, 'tmp'), XDG_CACHE_HOME: path.join(state, 'cache')}};
  const cmd = rt.cmd(state, path.join(WORK, fixture));
  const all = [];
  for (let k = 0; k <= RUNS; k++) all.push(await timeCase(c, cmd, {timeoutMs: 120000}));
  fs.rmSync(state, {recursive: true, force: true});
  const warm = all.slice(1);
  const last = all.at(-1);
  const norm = s => s.split(state).join('<state>');
  return {
    coldMs: all[0].ms,
    warmMs: median(warm.map(r => r.ms)),
    warmRuns: warm.map(r => r.ms),
    coldRssKib: all[0].rssKib,
    warmRssKib: median(warm.map(r => r.rssKib)),
    exit: last.exit,
    out: {stdout: norm(last.stdout), stderr: norm(last.stderr), exit: last.exit},
    coldSameAsWarm: norm(all[0].stdout) === norm(last.stdout) && all[0].exit === last.exit,
  };
}

const roots = [jsBin().cliRoot, cloneCliRoot(NATIVE)].flatMap(r => [r, fs.realpathSync(r)]).sort((a, b) => b.length - a.length);
const normRoot = s => roots.reduce((t, r) => t.split(r).join('<cli>'), s);

/** The first line where two runs differ, CLI roots normalized: {stream, line, native, got}. */
function firstDifference(want, got) {
  if (want.exit !== got.exit) return {stream: 'exit', native: want.exit, got: got.exit};
  for (const stream of ['stdout', 'stderr']) {
    const a = normRoot(want[stream]).split('\n');
    const b = normRoot(got[stream]).split('\n');
    const i = a.findIndex((line, k) => line !== b[k]);
    if (i >= 0 || a.length !== b.length) {
      const at = i >= 0 ? i : Math.min(a.length, b.length);
      return {stream, line: at + 1, native: a[at] ?? null, got: b[at] ?? null};
    }
  }
  return null;
}

// --- Main --------------------------------------------------------------------

await setup();
ensureDirs();
ensureTimer();

const report = {
  generatedAt: new Date().toISOString(),
  commit: spawnSync('git', ['rev-parse', '--short', 'HEAD'], {cwd: HERE, encoding: 'utf8'}).stdout.trim(),
  machine: {cores: os.cpus().length, cpu: os.cpus()[0]?.model, memGiB: Math.round(os.totalmem() / 2 ** 30), loadBefore: fs.readFileSync('/proc/loadavg', 'utf8').trim()},
  versions: {
    node: process.version,
    wasmtime: run(path.join(DIST, 'wasmtime'), ['--version'], {encoding: 'utf8'}).trim(),
    wasmOpt: WASM_OPT ? run(WASM_OPT, ['--version'], {encoding: 'utf8'}).trim() : null,
  },
  runs: RUNS,
  commands: [],
  sizes: {},
  optimize: {},
  timings: {},
  identity: {},
  ...(MERGE ? {sizes: MERGE.sizes, optimize: MERGE.optimize, merged: [...(MERGE.merged ?? []), {generatedAt: MERGE.generatedAt, commit: MERGE.commit, machine: MERGE.machine}]} : {}),
};

const dists = {base: DIST};
if (MERGE) {
  for (const level of Object.keys(MERGE.optimize)) dists[level] = `${DIST}-${level}`;
} else {
  process.stderr.write('sizes\n');
  if (WASM_OPT) {
    const levels = ['Oz', 'O3'];
    const done = await Promise.all(levels.map(optimize));
    levels.forEach((level, i) => {
      dists[level] = done[i].dir;
      report.optimize[level] = {seconds: done[i].seconds, flags: done[i].flags};
    });
  }
  const fromEntries = async pairs => Object.fromEntries(await Promise.all(pairs.map(async ([k, p]) => [k, await p])));
  const entries = Object.entries(dists);
  [report.sizes.wasm, report.sizes.cwasm, report.sizes.native] = await Promise.all([
    fromEntries(entries.map(([k, d]) => [k, wasmSizes(path.join(d, 'astryx.wasm'))])),
    fromEntries(entries.map(([k, d]) => [k, compressed(fs.readFileSync(path.join(d, 'astryx.cwasm')))])),
    nativeSizes(NATIVE),
  ]);
  report.sizes.js = jsInstallSize();
}

// Native first: every other runtime's output is compared with it.
const all = [
  {name: 'native', cmd: () => [NATIVE]},
  {name: 'js', cmd: () => jsBin().cmd},
  ...runtimes(DIST),
  ...Object.entries(dists)
    .filter(([k]) => k !== 'base')
    .flatMap(([k, d]) => runtimes(d, `-${k}`)),
];

// Commands outer, runtimes inner: a change in load hits every runtime alike.
for (const command of COMMANDS) {
  const {key} = command;
  report.timings[key] = {};
  report.identity[key] = {};
  const outputs = {};
  for (const rt of all) {
    const m = await measure(rt, command);
    process.stderr.write(`${rt.name.padEnd(22)} ${key.padEnd(44)} cold ${m.coldMs.toFixed(0).padStart(6)} warm ${m.warmMs.toFixed(0).padStart(6)} rss ${m.warmRssKib}\n`);
    outputs[rt.name] = m.out;
    const native = outputs.native;
    const unoptimized = outputs[rt.name.replace(/-O\w+$/, '')];
    const {out, ...rest} = m;
    report.timings[key][rt.name] = rest;
    const same = (a, b) => a && a.exit === b.exit && normRoot(a.stdout) === normRoot(b.stdout) && normRoot(a.stderr) === normRoot(b.stderr);
    const exact = (a, b) => a && a.exit === b.exit && a.stdout === b.stdout && a.stderr === b.stderr;
    const sameAsNative = rt.name === 'native' || same(native, out);
    report.identity[key][rt.name] = {
      sameAsNative,
      ...(sameAsNative ? {} : {firstDifference: firstDifference(native, out)}),
      // An optimized module against the unoptimized one in the same runtime, byte for byte.
      ...(/-O\w+$/.test(rt.name) ? {byteIdenticalToUnoptimized: exact(unoptimized, out)} : {}),
      coldSameAsWarm: m.coldSameAsWarm,
    };
  }
}
report.machine.loadAfter = fs.readFileSync('/proc/loadavg', 'utf8').trim();
report.commands = COMMANDS.map(({key, fixture, args}) => ({key, fixture, args}));
if (MERGE) {
  // The earlier report's commands this run did not time keep their numbers.
  const kept = MERGE.commands.filter(c => !report.timings[c.key]);
  report.commands = [...kept, ...report.commands];
  for (const c of kept) {
    report.timings[c.key] = MERGE.timings[c.key];
    report.identity[c.key] = MERGE.identity[c.key];
  }
  report.timings = Object.fromEntries(report.commands.map(c => [c.key, report.timings[c.key]]));
  report.identity = Object.fromEntries(report.commands.map(c => [c.key, report.identity[c.key]]));
}

// --- Markdown ----------------------------------------------------------------

const kb = n => (n >= 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${(n / 1e3).toFixed(0)} kB`);
const ms = n => (n === Infinity ? 'timeout' : n < 10 ? n.toFixed(1) : String(Math.round(n)));
const mib = k => (k == null ? '—' : `${Math.round(k / 1024)}`);
const memoryCommands = report.commands.filter(c => MEMORY_COMMANDS.includes(c.args[0]) || c.key.startsWith('theme build'));
const md = [
  '# CLI runtimes: sizes, times, memory',
  '',
  `Commit ${report.commit}, ${report.machine.cores} cores. Load before: ${report.machine.loadBefore}; after: ${report.machine.loadAfter}.`,
  ...(report.merged ?? []).map(m => `Merged with an earlier run: ${m.generatedAt}, commit ${m.commit}, load before ${m.machine.loadBefore}, after ${m.machine.loadAfter}.`),
  `${report.versions.node}, ${report.versions.wasmtime}${report.versions.wasmOpt ? `, ${report.versions.wasmOpt}` : ''}.`,
  'Cold: first run with empty temp and cache folders. Warm: median of the next ' + RUNS + ' runs (ms). Page cache not dropped.',
  '',
  '## Sizes',
  '',
  '| artifact | raw | gzip -9 | brotli 11 | zstd 19 | stripped raw | stripped brotli |',
  '| --- | ---: | ---: | ---: | ---: | ---: | ---: |',
  ...Object.entries(report.sizes.wasm).map(
    ([k, s]) => `| astryx.wasm (${k === 'base' ? 'as built' : `wasm-opt -${k}`}) | ${kb(s.raw)} | ${kb(s.gzip9)} | ${kb(s.brotli11)} | ${kb(s.zstd19)} | ${kb(s.stripped.raw)} | ${kb(s.stripped.brotli11)} |`,
  ),
  ...Object.entries(report.sizes.cwasm).map(([k, s]) => `| astryx.cwasm (${k === 'base' ? 'as built' : `-${k}`}) | ${kb(s.raw)} | ${kb(s.gzip9)} | ${kb(s.brotli11)} | ${kb(s.zstd19)} | | |`),
  `| native binary | ${kb(report.sizes.native.raw)} | ${kb(report.sizes.native.gzip9)} | | | ${kb(report.sizes.native.stripped)} | gzip ${kb(report.sizes.native.strippedGzip9)} |`,
  `| JS CLI installed (package + ${report.sizes.js.dependencies.packages} deps) | ${kb(report.sizes.js.installedBytes)} | tarball ${kb(report.sizes.js.package.tarball)} (package only) | | | | |`,
  '',
  '## Times (ms, cold / warm)',
  '',
  `| runtime | ${report.commands.map(c => `${c.fixture}: \`${c.key}\``).join(' | ')} |`,
  `| --- | ${report.commands.map(() => '---:').join(' | ')} |`,
  ...all.map(rt => `| ${rt.name} | ${report.commands.map(c => {
    const t = report.timings[c.key][rt.name];
    return `${ms(t.coldMs)} / ${ms(t.warmMs)}`;
  }).join(' | ')} |`),
  '',
  '## Peak memory (MiB RSS of the largest process, cold / warm median)',
  '',
  `| runtime | ${memoryCommands.map(c => `\`${c.key}\``).join(' | ')} |`,
  `| --- | ${memoryCommands.map(() => '---:').join(' | ')} |`,
  ...all.map(rt => `| ${rt.name} | ${memoryCommands.map(c => {
    const t = report.timings[c.key][rt.name];
    return `${mib(t.coldRssKib)} / ${mib(t.warmRssKib)}`;
  }).join(' | ')} |`),
  '',
];
const differ = Object.entries(report.identity).flatMap(([k, v]) => Object.entries(v).filter(([, x]) => !x.sameAsNative || x.byteIdenticalToUnoptimized === false).map(([rt]) => `${rt} on \`${k}\``));
md.push(`Output differing from native (CLI root normalized) or, for optimized modules, from the unoptimized module: ${differ.length ? differ.join(', ') : 'none'}.`, '');

const json = opt('json') ?? path.join(HERE, 'runtime-bench.json');
const mdFile = opt('md') ?? path.join(HERE, 'runtime-bench.md');
fs.writeFileSync(json, `${JSON.stringify(report, null, 2)}\n`);
fs.writeFileSync(mdFile, md.join('\n'));
console.log(md.join('\n'));

#!/usr/bin/env node
// Packs the files the demo commands read into one gzip-compressed file,
// for the in-memory file system of the browser demo.
//
//   node pack.mjs --module <checkout>/packages/cli-rs/<dir>/astryx.wasm \
//     --project <project> --out files.bin.gz [--command "search button"]...
//
// The module must sit in a checkout (its CLI root is the `packages/cli` of
// the checkout that holds it) with `astryx.mjs` beside it. The script runs
// each command (default: the demo's examples) under Node's WASI, traced
// with strace, and keeps every file, directory and symbolic link the run
// reached in the checkout, the project and the home folder. A directory
// the CLI listed keeps all its entries; a listed subdirectory it never
// entered is kept empty. Paths move to the demo's layout (`demo.mjs`), so
// the in-memory tree mirrors the disk the runs saw. Needs Linux and strace.

import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import {ENV, EXAMPLES, LAYOUT, parseCommand} from './demo.mjs';
import {encodePack} from './wasi.mjs';

const TRACED = '%file,readlink,readlinkat,getdents64';

function parseArgs(argv) {
  const opts = {commands: []};
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    const value = argv[++i];
    if (value === undefined) usage(`${flag} needs a value`);
    if (flag === '--module') opts.module = value;
    else if (flag === '--project') opts.project = value;
    else if (flag === '--out') opts.out = value;
    else if (flag === '--command') opts.commands.push(parseCommand(value));
    else usage(`unknown option ${flag}`);
  }
  if (!opts.module || !opts.project || !opts.out)
    usage('--module, --project and --out are required');
  if (opts.commands.length === 0) opts.commands = EXAMPLES;
  return opts;
}

function usage(message) {
  console.error(
    `pack.mjs: ${message}\nusage: node pack.mjs --module <astryx.wasm> --project <dir> --out <file> [--command <cmd>]...`,
  );
  process.exit(2);
}

/** The checkout that holds `file`: the first ancestor with packages/cli/package.json. */
function checkoutOf(file) {
  for (
    let dir = path.dirname(file);
    dir !== path.dirname(dir);
    dir = path.dirname(dir)
  ) {
    if (fs.existsSync(path.join(dir, 'packages/cli/package.json'))) return dir;
  }
  throw new Error(`no checkout holds ${file}`);
}

/** Runs one command under strace; returns the trace files' text. */
function trace(runner, project, home, tmp, args) {
  const out = fs.mkdtempSync(path.join(os.tmpdir(), 'astryx-trace-'));
  const env = {
    ...ENV,
    PATH: `${path.dirname(process.execPath)}:${ENV.PATH}`,
    HOME: home,
    TMPDIR: tmp,
  };
  const r = spawnSync(
    'strace',
    [
      '-f',
      '-ff',
      '-qq',
      '-y',
      '-s',
      '65536',
      '-o',
      path.join(out, 't'),
      '-e',
      `trace=${TRACED}`,
      process.execPath,
      '--disable-warning=ExperimentalWarning',
      runner,
      ...args,
    ],
    {cwd: project, env, encoding: 'utf8', maxBuffer: 1 << 30},
  );
  if (r.error) throw r.error;
  if (r.status !== 0 && r.status !== 1)
    throw new Error(`astryx ${args.join(' ')} exited ${r.status}: ${r.stderr}`);
  const text = fs
    .readdirSync(out)
    .map(f => fs.readFileSync(path.join(out, f), 'utf8'))
    .join('\n');
  fs.rmSync(out, {recursive: true});
  return text;
}

/** Decodes a C string literal as strace prints it. */
function unquote(literal) {
  const bytes = [];
  for (let i = 0; i < literal.length; i++) {
    const c = literal[i];
    if (c !== '\\') {
      bytes.push(...Buffer.from(c));
      continue;
    }
    const n = literal[++i];
    const simple = {n: 10, t: 9, r: 13, v: 11, f: 12, '\\': 92, '"': 34};
    if (n in simple) bytes.push(simple[n]);
    else if (n === 'x') {
      bytes.push(parseInt(literal.slice(i + 1, i + 3), 16));
      i += 2;
    } else {
      const m = /^[0-7]{1,3}/.exec(literal.slice(i));
      bytes.push(parseInt(m[0], 8));
      i += m[0].length - 1;
    }
  }
  return Buffer.from(bytes).toString('utf8');
}

const STRING = /"((?:[^"\\]|\\.)*)"/;
const FD_PATH = /^(?:AT_FDCWD|\d+)<((?:[^>\\]|\\.)*)>/;

/** The paths each successful call in a trace reached: `{reached, listed}`. */
function parseTrace(text) {
  const reached = new Set();
  const listed = new Set();
  for (const line of text.split('\n')) {
    const m = /^(\w+)\((.*)\)\s+=\s+(-?\d+)/.exec(line);
    if (!m || m[3].startsWith('-')) continue;
    const [, call, args] = m;
    const fd = FD_PATH.exec(args);
    if (call === 'getdents64') {
      if (fd) listed.add(path.normalize(unquote(fd[1])));
      continue;
    }
    const str = STRING.exec(args);
    if (!str) continue;
    let p = unquote(str[1]);
    if (p === '' && fd) p = unquote(fd[1]);
    else if (!p.startsWith('/') && fd) p = path.join(unquote(fd[1]), p);
    if (p.startsWith('/')) reached.add(path.normalize(p));
  }
  return {reached, listed};
}

function main() {
  const opts = parseArgs(process.argv.slice(2));
  const module = fs.realpathSync(opts.module);
  const checkout = checkoutOf(module);
  const runner = path.join(path.dirname(module), 'astryx.mjs');
  if (!fs.existsSync(runner))
    throw new Error(`astryx.mjs must sit beside ${module}`);
  const project = fs.realpathSync(opts.project);
  const home = fs.realpathSync(
    fs.mkdtempSync(path.join(os.tmpdir(), 'astryx-home-')),
  );
  const tmp = fs.realpathSync(
    fs.mkdtempSync(path.join(os.tmpdir(), 'astryx-tmp-')),
  );

  const roots = [
    [checkout, LAYOUT.checkout],
    [project, LAYOUT.project],
    [home, LAYOUT.home],
    [tmp, LAYOUT.tmp],
  ];
  const toVirtual = p => {
    for (const [real, virtual] of roots) {
      if (p === real) return virtual;
      if (p.startsWith(`${real}/`)) return virtual + p.slice(real.length);
    }
    return null;
  };

  const reached = new Set([module]);
  const listed = new Set();
  for (const args of opts.commands) {
    const t = parseTrace(trace(runner, project, home, tmp, args));
    t.reached.forEach(p => reached.add(p));
    t.listed.forEach(p => listed.add(p));
  }

  const entries = new Map();
  const add = real => {
    const virtual = toVirtual(real);
    if (virtual === null || entries.has(virtual)) return;
    let st;
    try {
      st = fs.lstatSync(real, {bigint: true});
    } catch {
      // Gone, or written and removed by the run itself.
      return;
    }
    const parent = path.dirname(real);
    if (toVirtual(parent) !== null) add(parent);
    const mtime = st.mtimeNs;
    if (st.isSymbolicLink()) {
      const target = fs.readlinkSync(real);
      entries.set(virtual, {path: virtual, type: 'l', mtime, target});
      add(path.resolve(parent, target));
    } else if (st.isDirectory()) {
      entries.set(virtual, {path: virtual, type: 'd', mtime});
    } else if (st.isFile()) {
      entries.set(virtual, {
        path: virtual,
        type: 'f',
        mtime,
        data: fs.readFileSync(real),
      });
    }
  };
  for (const [real] of roots) add(real);
  for (const p of reached) add(p);
  for (const dir of listed) {
    if (toVirtual(dir) === null) continue;
    for (const name of fs.readdirSync(dir)) add(path.join(dir, name));
  }

  const sorted = [...entries.values()].sort((a, b) =>
    a.path < b.path ? -1 : a.path > b.path ? 1 : 0,
  );
  const meta = {module: toVirtual(module), cwd: LAYOUT.project};
  const packed = encodePack(sorted, meta);
  const gz = zlib.gzipSync(packed, {level: 9});
  fs.writeFileSync(opts.out, gz);
  fs.rmSync(home, {recursive: true});
  fs.rmSync(tmp, {recursive: true});
  const counts = {d: 0, f: 0, l: 0};
  sorted.forEach(e => counts[e.type]++);
  console.log(
    `${opts.out}: ${counts.f} files, ${counts.d} directories, ${counts.l} links; ` +
      `${packed.length} bytes, ${gz.length} compressed; module at ${meta.module}`,
  );
}

main();

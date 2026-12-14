// Shared case runner for record.mjs and run.mjs.
//
// Every case runs in a private mount namespace: a fresh reflink copy of its
// fixture is bind-mounted at WORK, so every case sees the same absolute paths
// (WORK/<fixture>, WORK/home) and many cases and lanes can run at once.

import {spawn, spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {DATA, FIXTURES, HERE, JS_CLI, REPO, ROOT} from './setup.mjs';

export const WORK = path.join(ROOT, 'work');
export const SCRATCH = path.join(DATA, 'scratch');
export const BIN_DIR = path.join(ROOT, 'bin');
export const CASES_DIR = path.join(HERE, 'cases');
export const GOLDEN_DIR = path.join(HERE, 'golden');
export const HERE_REPORT = path.join(HERE, 'report.json');
export const JS_CLI_ROOT = path.join(REPO, 'packages/cli');
const UID = process.getuid();
const GID = process.getgid();
const INLINE_LIMIT = 256 * 1024;
// Folders whose contents are scratch, never part of a case's result: $TMPDIR,
// and npm's own cache and logs (npm pack runs under some commands).
// The JS CLI's own copies of the code jiti transpiles for it (its per-user
// `transpiled` cache folder): an artifact of the JS implementation's module
// loader, like jiti's cache below; the clone loads modules without jiti.
const IGNORED = new Set(['tmp', 'home/.npm', 'home/.cache/astryx/transpiled']);
// jiti's transpile cache, which the JS CLI writes when it loads TS/ESM modules
// through jiti: an artifact of the JS implementation, at any depth.
const IGNORED_SUFFIX = 'node_modules/.cache/jiti';

/**
 * The JS CLI's `transpiled` folder for a case, relative to the work root: it follows an absolute
 * XDG_CACHE_HOME the case sets (user-dirs.mjs); null when it is outside the work root.
 */
function transpiledDir(c) {
  const xdg = c?.env?.XDG_CACHE_HOME;
  if (typeof xdg !== 'string' || !path.isAbsolute(xdg)) return null;
  const rel = path.relative(WORK, path.join(xdg, 'astryx', 'transpiled'));
  return rel && !rel.startsWith('..') && !path.isAbsolute(rel) ? rel : null;
}

/** Whether a path (relative to the work root) is outside what a case compares. */
export function isIgnored(rel, c) {
  const moved = transpiledDir(c);
  if (moved && (rel === moved || rel.startsWith(`${moved}/`))) return true;
  for (const dir of IGNORED) if (rel === dir || rel.startsWith(`${dir}/`)) return true;
  return rel === IGNORED_SUFFIX || rel.endsWith(`/${IGNORED_SUFFIX}`) || rel.includes(`/${IGNORED_SUFFIX}/`) || rel.startsWith(`${IGNORED_SUFFIX}/`);
}

export const SHIM = path.join(BIN_DIR, 'fixedtime.so');

/** Build the wall-clock shim (shim/fixedtime.c) when it is missing or stale. */
function ensureShim() {
  const src = path.join(HERE, 'shim', 'fixedtime.c');
  const text = fs.readFileSync(src, 'utf8');
  const tag = `${SHIM}.src`;
  if (fs.existsSync(SHIM) && fs.existsSync(tag) && fs.readFileSync(tag, 'utf8') === text) return;
  const tmp = `${SHIM}.${process.pid}`;
  const r = spawnSync('gcc', ['-shared', '-fPIC', '-O2', '-o', tmp, src, '-ldl'], {stdio: 'inherit'});
  if (r.status !== 0) throw new Error('could not build the fixed-time shim');
  fs.renameSync(tmp, SHIM);
  fs.writeFileSync(tag, text);
}

/** Point `link` at `target`, replacing a stale link. */
function ensureLink(link, target) {
  try {
    if (fs.readlinkSync(link) === target) return;
  } catch {}
  fs.rmSync(link, {force: true});
  try {
    fs.symlinkSync(target, link);
  } catch (e) {
    if (e.code !== 'EEXIST') throw e;
  }
}

export function ensureDirs() {
  // Every script runs on the Node release the repository pins (.nvmrc): the
  // goldens are the JS CLI's behavior on it (Node's own messages, number
  // formatting and zlib reach the output), and bin/node, shared by every run
  // on the machine, must not change under a running suite.
  const pinned = fs.readFileSync(path.join(REPO, '.nvmrc'), 'utf8').trim().replace(/^v/, '');
  if (process.version !== `v${pinned}`) {
    console.error(`run the conformance scripts with Node ${pinned} (the repository's .nvmrc), not ${process.version}`);
    process.exit(2);
  }
  fs.mkdirSync(WORK, {recursive: true});
  fs.mkdirSync(SCRATCH, {recursive: true});
  fs.mkdirSync(BIN_DIR, {recursive: true});
  // The Node release that runs the harness, with the npm it ships: commands
  // that run `npm pack` get that npm, not whatever npm the machine has.
  ensureLink(path.join(BIN_DIR, 'node'), process.execPath);
  for (const tool of ['npm', 'npx']) {
    const shipped = path.join(path.dirname(process.execPath), tool);
    if (fs.existsSync(shipped)) ensureLink(path.join(BIN_DIR, tool), fs.realpathSync(shipped));
  }
  ensureShim();
  // Scratch folders of runs that died (named <pid>-<n>).
  for (const name of fs.readdirSync(SCRATCH)) {
    const pid = Number(name.split('-')[0]);
    if (!pid || pid === process.pid) continue;
    try {
      process.kill(pid, 0);
    } catch {
      removeScratchSync(path.join(SCRATCH, name));
    }
  }
}

/**
 * Load cases: {command: [case...]}. `cases/<command>.json` holds the generated
 * cases; `cases/<command>.<anything>.json` holds hand-written ones (one file
 * per lane avoids merge conflicts). Ids are unique per command.
 */
export function loadCases({command, caseId} = {}) {
  const out = {};
  const seen = new Map();
  for (const file of fs.readdirSync(CASES_DIR).filter(f => f.endsWith('.json')).sort()) {
    const name = file.split('.')[0];
    if (command && !command.split(',').includes(name)) continue;
    let cases = JSON.parse(fs.readFileSync(path.join(CASES_DIR, file), 'utf8'));
    for (const c of cases) {
      const key = `${name}/${c.id}`;
      if (seen.has(key)) throw new Error(`case id ${key} is in both ${seen.get(key)} and ${file}`);
      seen.set(key, file);
    }
    if (caseId) cases = cases.filter(c => caseId.split(',').includes(c.id));
    if (cases.length) (out[name] ??= []).push(...cases);
  }
  return out;
}

/** The pinned environment every case runs with. */
export function caseEnv(c) {
  const env = {
    PATH: `${BIN_DIR}:/usr/bin:/bin`,
    HOME: path.join(WORK, 'home'),
    TMPDIR: path.join(WORK, 'tmp'),
    USER: 'astryx',
    LANG: 'C.UTF-8',
    TERM: 'dumb',
    NO_COLOR: '1',
    FORCE_COLOR: '0',
    COLUMNS: '100',
    TZ: 'UTC',
    // The CLI's own switch for its latest-version check and update notices.
    NO_UPDATE_NOTIFIER: '1',
    // Marks every run as CI, so test traffic is never counted as real use.
    CI: '1',
    // Every wall-clock read returns 2026-11-10T00:00:00Z (shim/fixedtime.c).
    LD_PRELOAD: SHIM,
    ...(c.env ?? {}),
  };
  // A null value in a case's env unsets the variable.
  for (const k of Object.keys(env)) if (env[k] === null) delete env[k];
  return env;
}

function fileRecord(abs, replace) {
  const buf = fs.readFileSync(abs);
  const sha = createHash('sha256').update(buf).digest('hex');
  const text = buf.toString('utf8');
  if (Buffer.from(text, 'utf8').equals(buf)) {
    const norm = replace(text);
    if (norm.length <= INLINE_LIMIT) return {text: norm};
    return {sha256: createHash('sha256').update(norm).digest('hex'), size: buf.length};
  }
  if (buf.length <= INLINE_LIMIT) return {base64: buf.toString('base64')};
  return {sha256: sha, size: buf.length};
}

/** Every file under dir (relative paths), for a deleted folder's contents. */
function listFiles(root, rel, out) {
  let entries;
  try {
    entries = fs.readdirSync(path.join(root, rel), {withFileTypes: true});
  } catch {
    return out;
  }
  for (const e of entries) {
    const r = `${rel}/${e.name}`;
    if (e.isDirectory()) listFiles(root, r, out);
    else out.push(r);
  }
  return out;
}

/**
 * Created, changed and deleted files, read from the overlay's upper folder:
 * it holds exactly what the run wrote. A whiteout (a 0:0 character device)
 * marks a deleted path.
 */
function diffUpper(upper, replace, c, rel = '', files = []) {
  let entries;
  try {
    entries = fs.readdirSync(path.join(upper, rel), {withFileTypes: true});
  } catch {
    return files;
  }
  for (const e of entries) {
    const r = rel ? `${rel}/${e.name}` : e.name;
    if (isIgnored(r, c)) continue;
    const abs = path.join(upper, r);
    const lower = path.join(FIXTURES, r);
    if (e.isCharacterDevice()) {
      let st = null;
      try {
        st = fs.lstatSync(lower);
      } catch {}
      if (st?.isDirectory()) for (const f of listFiles(FIXTURES, r, [])) files.push({path: f, status: 'deleted'});
      else if (st) files.push({path: r, status: 'deleted'});
    } else if (e.isDirectory()) {
      diffUpper(upper, replace, c, r, files);
    } else if (e.isSymbolicLink()) {
      const link = fs.readlinkSync(abs);
      let old = null;
      try {
        old = fs.readlinkSync(lower);
      } catch {}
      if (old !== link) files.push({path: r, status: old === null && !fs.existsSync(lower) ? 'created' : 'changed', link: replace(link)});
    } else if (e.isFile()) {
      let old = null;
      try {
        old = fs.readFileSync(lower);
      } catch {}
      if (old === null) files.push({path: r, status: 'created', ...fileRecord(abs, replace)});
      else if (!old.equals(fs.readFileSync(abs))) files.push({path: r, status: 'changed', ...fileRecord(abs, replace)});
    }
  }
  if (!rel) files.sort((x, y) => (x.path < y.path ? -1 : x.path > y.path ? 1 : 0));
  return files;
}

function makeReplacer(cliRoots) {
  const roots = [];
  for (const r of cliRoots) {
    roots.push(r);
    try {
      roots.push(fs.realpathSync(r));
    } catch {}
  }
  const uniq = [...new Set(roots)].sort((a, b) => b.length - a.length);
  return text => {
    for (const r of uniq) text = text.split(r).join('<cli>');
    return text;
  };
}

function shQuote(s) {
  return `'${String(s).replace(/'/g, `'\\''`)}'`;
}

let seq = 0;
/**
 * Run one case.
 * @param {object} c the case
 * @param {{cmd: string[], cliRoot: string, timeoutMs?: number}} bin
 */
export async function runCase(c, bin) {
  const fixture = c.fixture ?? 'app';
  const scratch = path.join(SCRATCH, `${process.pid}-${++seq}`);
  const upper = path.join(scratch, 'u');
  fs.mkdirSync(path.join(upper, 'home'), {recursive: true});
  fs.mkdirSync(path.join(upper, 'tmp'), {recursive: true});
  fs.mkdirSync(path.join(scratch, 'w'), {recursive: true});
  const cwd = path.join(WORK, c.cwd ?? fixture);
  const argv = [...bin.cmd, ...c.args];
  const cmdline = argv.map(shQuote).join(' ');
  // Steps run first with the same binary, in the same work tree; their output
  // and exit codes are discarded. A `{write, text}` step writes a file there
  // (a hand edit, such as a damaged settings file).
  const pre = (c.pre ?? [])
    .map(step =>
      Array.isArray(step)
        ? `${[...bin.cmd, ...step].map(shQuote).join(' ')} >/dev/null 2>&1 </dev/null; `
        : `mkdir -p ${shQuote(path.posix.dirname(step.write))} && printf %s ${shQuote(step.text)} > ${shQuote(step.write)}; `,
    )
    .join('');
  let inner;
  if (c.tty) {
    // A pseudo-terminal: stdout and stderr arrive merged, as a terminal shows them.
    inner = ['/usr/bin/script', '-qefc', `${pre}stty cols ${caseEnv(c).COLUMNS} rows 40 2>/dev/null; exec ${cmdline}`, '/dev/null'];
  } else if (pre) {
    inner = ['/bin/sh', '-c', `${pre}exec ${cmdline}`];
  } else inner = argv;
  // WORK = the fixtures (read-only lower layer) + this case's writes (upper).
  // volatile: no sync of the upper layer at unmount (each case's writes are
  // read right away and then thrown away); a synced unmount cost ~300 ms.
  const script = `mount -t overlay overlay -o "lowerdir=${FIXTURES},upperdir=$1/u,workdir=$1/w,userxattr,volatile" "$2" && cd "$3" && shift 3 && exec unshare -U --map-user=${UID} --map-group=${GID} "$@"`;
  // -n: no network, so nothing a case runs can reach the outside world.
  const full = ['-rmn', 'sh', '-c', script, 'sh', scratch, WORK, cwd, ...inner];
  const started = Date.now();
  // stdout and stderr go to files, not pipes: Node writes to a pipe
  // asynchronously and can exit with output still pending, which cut long
  // outputs short at random. Files, like terminals, are written synchronously.
  const outFile = path.join(scratch, 'stdout');
  const errFile = path.join(scratch, 'stderr');
  const outFd = fs.openSync(outFile, 'w');
  const errFd = fs.openSync(errFile, 'w');
  const res = await new Promise(resolve => {
    const child = spawn('/usr/bin/unshare', full, {env: caseEnv(c), stdio: ['pipe', outFd, errFd]});
    let timedOut = false;
    let stacks;
    const timer = setTimeout(() => {
      timedOut = true;
      // Keep the stacks of everything still running, then kill the whole tree.
      const tree = [child.pid, ...descendants(child.pid)];
      if (bin.stacks !== false) stacks = stacksOf(tree);
      for (const p of tree.reverse()) {
        try {
          process.kill(p, 'SIGKILL');
        } catch {}
      }
    }, c.timeoutMs ?? bin.timeoutMs ?? 30000);
    child.stdin.on('error', () => {});
    if (c.stdin != null) child.stdin.end(c.stdin);
    else child.stdin.end();
    child.on('close', (code, signal) => {
      clearTimeout(timer);
      resolve({code, signal, timedOut, stacks});
    });
  });
  fs.closeSync(outFd);
  fs.closeSync(errFd);
  res.stdout = fs.readFileSync(outFile, 'utf8');
  res.stderr = fs.readFileSync(errFile, 'utf8');
  const replace = makeReplacer([bin.cliRoot]);
  const result = {
    stdout: replace(res.stdout),
    stderr: replace(res.stderr),
    exit: res.timedOut ? 'timeout' : res.code ?? `signal:${res.signal}`,
    files: diffUpper(upper, replace, c),
    ms: Date.now() - started,
  };
  if (res.stacks) result.stacks = res.stacks;
  await rmrf(scratch);
  return result;
}

// overlayfs leaves folders under its workdir with mode 000 (work/, and
// work/incompat/volatile/ for a volatile mount); open them before removing.
function openWorkdir(dir) {
  const open = d => {
    try {
      fs.chmodSync(d, 0o700);
      for (const e of fs.readdirSync(d, {withFileTypes: true})) if (e.isDirectory()) open(path.join(d, e.name));
    } catch {}
  };
  open(path.join(dir, 'w'));
}

function removeScratchSync(dir) {
  openWorkdir(dir);
  try {
    fs.rmSync(dir, {recursive: true, force: true});
  } catch {}
}

/** Every live descendant of pid, depth first. */
function descendants(pid) {
  const out = [];
  const r = spawnSync('pgrep', ['-P', String(pid)], {encoding: 'utf8'});
  for (const c of (r.stdout ?? '').split('\n').filter(Boolean)) out.push(Number(c), ...descendants(Number(c)));
  return out;
}

/** Stacks (eu-stack) of the processes in a timed-out case, but the sandbox's own sh/unshare/script. */
function stacksOf(pids) {
  const parts = [];
  for (const p of pids) {
    let comm = '?';
    let cmdline = '';
    try {
      comm = fs.readFileSync(`/proc/${p}/comm`, 'utf8').trim();
      cmdline = fs.readFileSync(`/proc/${p}/cmdline`, 'utf8').split('\0').join(' ').trim();
    } catch {
      continue;
    }
    if (['sh', 'unshare', 'script'].includes(comm)) continue;
    // Thread states and wait channels work without ptrace (R: running, S: sleeping
    // on wchan, D: stuck in I/O); eu-stack adds user stacks where ptrace is allowed.
    const threads = [];
    try {
      for (const t of fs.readdirSync(`/proc/${p}/task`)) {
        const stat = fs.readFileSync(`/proc/${p}/task/${t}/stat`, 'utf8');
        const state = stat.slice(stat.lastIndexOf(')') + 2).split(' ')[0];
        let wchan = '';
        try {
          wchan = fs.readFileSync(`/proc/${p}/task/${t}/wchan`, 'utf8');
        } catch {}
        let name = '';
        try {
          name = fs.readFileSync(`/proc/${p}/task/${t}/comm`, 'utf8').trim();
        } catch {}
        threads.push(`  tid ${t} ${name} state=${state} wchan=${wchan || '-'}`);
      }
    } catch {}
    const r = spawnSync('eu-stack', ['-p', String(p), '-n', '60'], {encoding: 'utf8', timeout: 20000});
    parts.push(`--- pid ${p} (${comm}) ${cmdline}\n${threads.join('\n')}\n${(r.stdout || '').replace(/::h[0-9a-f]{16}/g, '')}${r.stderr ? `\n${r.stderr}` : ''}`);
  }
  return parts.join('\n');
}

function rmrf(dir) {
  openWorkdir(dir);
  return fs.promises.rm(dir, {recursive: true, force: true}).catch(() => {});
}

/** A clone binary's CLI root: packages/cli of the checkout that holds the binary. */
export function cloneCliRoot(bin) {
  let dir = path.dirname(bin);
  while (dir !== path.dirname(dir)) {
    const candidate = path.join(dir, 'packages', 'cli');
    if (fs.existsSync(path.join(candidate, 'package.json'))) return candidate;
    dir = path.dirname(dir);
  }
  throw new Error(`no packages/cli above ${bin}: build the clone inside a checkout, or pass --cli-root`);
}

export function jsBin() {
  return {cmd: [process.execPath, JS_CLI], cliRoot: JS_CLI_ROOT};
}

/** Run tasks with a concurrency limit; onDone(i, result) after each. */
export async function pool(items, jobs, fn, onDone) {
  let next = 0;
  const results = new Array(items.length);
  async function worker() {
    while (next < items.length) {
      const i = next++;
      results[i] = await fn(items[i], i);
      onDone?.(i, results[i]);
    }
  }
  await Promise.all(Array.from({length: Math.min(jobs, items.length)}, worker));
  return results;
}

export function goldenPath(command, id) {
  return path.join(GOLDEN_DIR, command, `${id}.json`);
}

/** The four compared parts of a result, as stored in a golden. */
export function comparable(r) {
  return {stdout: r.stdout, stderr: r.stderr, exit: r.exit, files: r.files};
}

export function sameResult(a, b) {
  return JSON.stringify(comparable(a)) === JSON.stringify(comparable(b));
}

/**
 * Checks a script's own options before it does anything: `--help` prints the
 * usage, and an option the script does not take, a missing value or a stray
 * word stops it. A script that writes goldens must never run on a mistyped
 * option.
 * @param {string[]} argv
 * @param {{values?: string[], flags?: string[], usage: string}} spec
 */
export function checkArgs(argv, {values = [], flags = [], usage}) {
  if (argv.includes('--help') || argv.includes('-h')) {
    console.log(usage);
    process.exit(0);
  }
  const fail = message => {
    console.error(`${message}\n${usage}`);
    process.exit(2);
  };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    const name = arg.startsWith('--') ? arg.slice(2) : null;
    if (name !== null && values.includes(name)) {
      if (i + 1 >= argv.length || argv[i + 1].startsWith('--')) fail(`--${name} needs a value`);
      i++;
    } else if (name === null || !flags.includes(name)) {
      fail(name === null ? `unexpected argument ${arg}` : `unknown option ${arg}`);
    }
  }
}

/** The bench timer: times one command, see shim/benchtime.c. */
export const TIMER = path.join(BIN_DIR, 'benchtime');

/** Builds the bench timer (shim/benchtime.c) when its source changed. */
export function ensureTimer() {
  const src = path.join(HERE, 'shim', 'benchtime.c');
  const tag = `${TIMER}.src`;
  const text = fs.readFileSync(src, 'utf8');
  if (fs.existsSync(TIMER) && fs.existsSync(tag) && fs.readFileSync(tag, 'utf8') === text) return;
  const tmp = `${TIMER}.${process.pid}`;
  const r = spawnSync('gcc', ['-O2', '-o', tmp, src], {stdio: 'inherit'});
  if (r.status !== 0) throw new Error('could not build the bench timer');
  fs.renameSync(tmp, TIMER);
  fs.writeFileSync(tag, text);
}

let benchSeq = 0;
/**
 * Times one case in the sandbox run.mjs uses; only the CLI process is timed.
 * Returns {ms, rssKib, exit, stdout, stderr}; rssKib is the peak resident set
 * size of the largest process the command ran.
 */
export async function timeCase(c, cmd, {timeoutMs = 60000} = {}) {
  const scratch = path.join(SCRATCH, `bench-${process.pid}-${++benchSeq}`);
  fs.mkdirSync(path.join(scratch, 'u', 'home'), {recursive: true});
  fs.mkdirSync(path.join(scratch, 'u', 'tmp'), {recursive: true});
  fs.mkdirSync(path.join(scratch, 'w'), {recursive: true});
  const cwd = path.join(WORK, c.cwd ?? c.fixture ?? 'app');
  const uid = process.getuid();
  const gid = process.getgid();
  const script = `mount -t overlay overlay -o "lowerdir=${FIXTURES},upperdir=$1/u,workdir=$1/w,userxattr" "$2" && cd "$3" && shift 3 && exec unshare -U --map-user=${uid} --map-group=${gid} "$@"`;
  const full = ['-rmn', 'sh', '-c', script, 'sh', scratch, WORK, cwd, TIMER, ...cmd, ...c.args];
  const res = await new Promise(resolve => {
    const child = spawn('/usr/bin/unshare', full, {env: caseEnv(c), stdio: ['pipe', 'pipe', 'pipe', 'pipe']});
    const out = [];
    const err = [];
    const t = [];
    child.stdout.on('data', d => out.push(d));
    child.stderr.on('data', d => err.push(d));
    child.stdio[3].on('data', d => t.push(d));
    let timedOut = false;
    const timer = setTimeout(() => {
      timedOut = true;
      child.kill('SIGKILL');
    }, timeoutMs);
    child.stdin.on('error', () => {});
    child.stdin.end(c.stdin ?? undefined);
    child.on('close', code => {
      clearTimeout(timer);
      resolve({timedOut, code, stdout: Buffer.concat(out).toString(), stderr: Buffer.concat(err).toString(), ns: Buffer.concat(t).toString().trim()});
    });
  });
  await fs.promises.rm(scratch, {recursive: true, force: true}).catch(() => {});
  const [ns, rssKib] = res.ns.split(' ').map(Number);
  return {
    ms: res.timedOut ? Infinity : ns / 1e6,
    rssKib: res.timedOut ? null : rssKib,
    exit: res.timedOut ? 'timeout' : res.code,
    stdout: res.stdout,
    stderr: res.stderr,
  };
}

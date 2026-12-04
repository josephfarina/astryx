// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Record the files the theme editor writes for a theme, so the Rust port of
 * each writer is tested against them:
 *
 * - `settingsSource`: the generated settings module, from the settings, the
 *   compiled theme, the palette mapping and the base theme's parts;
 * - `runBuild`: the stylesheet, module and types a build of the theme
 *   source writes into the theme folder, with the build's warnings;
 * - `writeAppCopyAt`: the app copy under src/themes/<theme>/.
 *
 * The corpus is the editor's own: every `themeEditNew` and `themeEditSet`
 * call of the editor's tests whose arguments are all literals, replayed as
 * random sequences (a seeded fuzz) on fresh themes of a copy of the
 * conformance app fixture. Each writer is watched where the editor calls
 * it, through a module load hook that wraps the function; nothing in
 * packages/cli changes. Every recorded call is replayed from its recorded
 * (JSON) inputs and must give the same output, so the recording holds all
 * a writer reads.
 *
 * Usage: node scripts/record-theme-writer.mjs [--cli <packages/cli with node_modules>] [--themes N] [--steps N] [--seed N] [--raw <file>]
 * Writes src/commands/experimental/theme_editor/writer/testdata/writer.json.gz.
 */

import * as fs from 'node:fs';
import nodeModule from 'node:module';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import {fileURLToPath, pathToFileURL} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const crate = path.resolve(here, '..');
const cliAt = process.argv.indexOf('--cli');
const cliRoot = path.resolve(cliAt > 0 ? process.argv[cliAt + 1] : path.join(crate, '..', 'cli'));
const arg = (name, dflt) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? Number(process.argv[i + 1]) : dflt;
};
const THEMES = arg('themes', 24);
const STEPS = arg('steps', 8);
let seed = arg('seed', 7) >>> 0;
const rand = () => {
  // mulberry32
  seed = (seed + 0x6d2b79f5) >>> 0;
  let t = seed;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const pick = list => list[Math.floor(rand() * list.length)];

// The writers, wrapped where they are defined, so every call the editor
// makes is seen with its arguments.
const editDir = path.join(cliRoot, 'api', 'theme-edit');
const WRAPS = {
  [pathToFileURL(path.join(editDir, '_settings.mjs')).href]: ['settingsSource', 'runBuild'],
  [pathToFileURL(path.join(editDir, '_preview.mjs')).href]: ['writeAppCopyAt'],
};
nodeModule.registerHooks({
  load(url, context, next) {
    const r = next(url, context);
    const names = WRAPS[url];
    if (!names) return r;
    let source = String(r.source);
    for (const name of names) {
      const decl = new RegExp(`^(export )?(async )?function ${name}\\(`, 'm');
      const m = decl.exec(source);
      if (!m) throw new Error(`${name} is not declared in ${url}`);
      source = source.replace(decl, `${m[2] ?? ''}function ${name}__recorded(`);
      source += `\n${m[1] ?? ''}${m[2] ?? ''}function ${name}(...a) { return globalThis.__writerRecorder(${JSON.stringify(name)}, ${name}__recorded, a); }\n`;
      source += `globalThis.__writerOriginals ??= {}; globalThis.__writerOriginals[${JSON.stringify(name)}] = ${name}__recorded;\n`;
    }
    return {...r, source};
  },
});

const {FIXTURES} = await import(pathToFileURL(path.join(crate, 'conformance', 'setup.mjs')).href);
const {writeFixtureBaseTheme} = await import(
  pathToFileURL(path.join(cliRoot, 'test-utils', 'base-theme-fixture.mjs')).href
);

// A copy of the app fixture: its packages linked, the rest its own.
const scratchRoot = path.join(fs.realpathSync(process.env.TMPDIR ?? '/tmp'), 'astryx-record-theme-writer');
fs.rmSync(scratchRoot, {recursive: true, force: true});
const cwd = path.join(scratchRoot, 'project');
fs.mkdirSync(path.join(cwd, 'node_modules', '@astryxdesign'), {recursive: true});
const app = path.join(FIXTURES, 'app');
fs.copyFileSync(path.join(app, 'package.json'), path.join(cwd, 'package.json'));
fs.cpSync(path.join(app, 'src'), path.join(cwd, 'src'), {recursive: true});
for (const n of fs.readdirSync(path.join(app, 'node_modules'))) {
  if (n.startsWith('.')) continue;
  if (n.startsWith('@')) {
    fs.mkdirSync(path.join(cwd, 'node_modules', n), {recursive: true});
    for (const m of fs.readdirSync(path.join(app, 'node_modules', n)))
      fs.symlinkSync(path.join(app, 'node_modules', n, m), path.join(cwd, 'node_modules', n, m));
  } else fs.symlinkSync(path.join(app, 'node_modules', n), path.join(cwd, 'node_modules', n));
}
const BASES = ['neutral', 'butter', 'stone'];
for (const b of BASES) writeFixtureBaseTheme(cwd, b);
process.env.HOME = path.join(scratchRoot, 'home');
fs.mkdirSync(process.env.HOME, {recursive: true});

const json = v => JSON.parse(JSON.stringify(v ?? null));
const rel = f => path.relative(cwd, f).split(path.sep).join('/');
/** Every file under a folder, by its path from cwd. */
const filesUnder = dir => {
  const out = {};
  const walk = d => {
    if (!fs.existsSync(d)) return;
    for (const e of fs.readdirSync(d, {withFileTypes: true}).sort((a, b) => (a.name < b.name ? -1 : 1))) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) walk(p);
      else if (e.isFile()) out[rel(p)] = fs.readFileSync(p, 'utf8');
    }
  };
  walk(dir);
  return out;
};
const baseVersionAt = like => {
  const f = path.join(scratchRoot, 'node_modules', '@astryxdesign', `theme-${like}`, 'package.json');
  return fs.existsSync(f) ? JSON.parse(fs.readFileSync(f, 'utf8')).version : null;
};

/** The base parts settingsSource reads: each state object a written rule has. */
const prunedBaseParts = (theme, baseParts) => {
  if (!baseParts) return baseParts ?? null;
  const out = {};
  for (const [target, keys] of Object.entries(theme?.components ?? {}))
    for (const [key, rule] of Object.entries(keys ?? {}))
      for (const k of Object.keys(rule && typeof rule === 'object' ? rule : {})) {
        const own = baseParts[target]?.[key]?.[k];
        if (k.startsWith(':') && own !== undefined) ((out[target] ??= {})[key] ??= {})[k] = own;
      }
  return out;
};

const rec = {settingsSource: [], runBuild: [], appCopy: []};
const seen = new Set();
const once = (kind, value) => {
  const key = `${kind}\0${JSON.stringify(value)}`;
  if (seen.has(key)) return;
  seen.add(key);
  rec[kind].push(value);
};
let current = null;

globalThis.__writerRecorder = (name, fn, a) => {
  if (name === 'settingsSource') {
    const [slug, data, theme, pal, at, baseParts] = a;
    const out = fn(...a);
    const themeTs = path.join(cwd, 'themes', slug, `${slug}.theme.ts`);
    const entry = {
      slug,
      data: json(data),
      theme: json(theme),
      // (The mapping's own fields settingsSource reads; not the palette it
      // was generated from.)
      pal: pal ? json({tokens: pal.tokens, stored: pal.stored, lift: pal.lift}) : null,
      cwd: Boolean(at),
      themeTs: at && fs.existsSync(themeTs) ? fs.readFileSync(themeTs, 'utf8') : null,
      baseVersion: data.like ? baseVersionAt(data.like) : null,
      baseParts: prunedBaseParts(theme, baseParts),
      out,
    };
    // The recorded inputs alone give the same module.
    if (pal && 'tokens' in pal === false) throw new Error('a palette mapping without tokens');
    const again = fn(slug, entry.data, entry.theme, entry.pal, at, entry.baseParts);
    if (again !== out) throw new Error(`settingsSource of ${slug}: the recorded inputs give another module`);
    once('settingsSource', entry);
    return out;
  }
  if (name === 'runBuild') {
    const [, slug, data] = a;
    const dir = path.join(cwd, 'themes', slug);
    // The theme folder as the build sees it and leaves it: not the
    // settings, history, pictures or pages, which it never reads.
    const folder = () =>
      Object.fromEntries(
        Object.entries(filesUnder(dir)).filter(
          ([p]) => !/\.(png|html)$|\.(settings|history|pictures)\.json$|palette\.config\.json$/.test(p),
        ),
      );
    const before = folder();
    const finish = (receipt, error) =>
      once('runBuild', {
        slug,
        mode: data?.mode ?? null,
        before,
        after: folder(),
        warnings: (receipt?.data?.warnings ?? []).map(String),
        notices: (receipt?.data?.notices ?? []).map(String),
        error,
      });
    return fn(...a).then(
      r => {
        finish(r, null);
        return r;
      },
      e => {
        finish(null, String(e?.message ?? e));
        throw e;
      },
    );
  }
  if (name === 'writeAppCopyAt') {
    const [at, slug, fontsCss] = a;
    const dir = path.join(at, 'themes', slug);
    const copy = path.join(at, 'src', 'themes', slug);
    const inputs = {...filesUnder(dir), ...filesUnder(copy)};
    const result = fn(...a);
    once('appCopy', {
      slug,
      fontsCss: json(fontsCss),
      // (Its own files and the build's: not the settings, history or pictures.)
      inputs: Object.fromEntries(
        Object.entries(inputs).filter(([p]) => !/\.(png|html)$|\.(settings|history|pictures)\.json$/.test(p)),
      ),
      result: result == null ? null : rel(result),
      outputs: filesUnder(copy),
    });
    return result;
  }
  return fn(...a);
};

// The corpus: the literal calls of the editor's tests.
const tests = fs.readdirSync(editDir).filter(n => n.endsWith('.test.mjs'));
const text = tests.map(n => fs.readFileSync(path.join(editDir, n), 'utf8')).join('\n');
const opts = s =>
  Object.fromEntries(
    [...(s ?? '').matchAll(/([a-zA-Z]+):\s*('[^']*'|true|false)/g)].map(([, k, v]) => [
      k,
      v === 'true' ? true : v === 'false' ? false : v.slice(1, -1),
    ]),
  );
const OPT = String.raw`\{cwd((?:,\s*[a-zA-Z]+:\s*(?:'[^']*'|true|false))*)\s*\}`;
const sets = [
  ...text.matchAll(new RegExp(String.raw`themeEditSet\(\s*'[^']*',\s*'([^']*)',\s*'([^']*)',\s*${OPT}\s*\)`, 'g')),
]
  .map(([, thing, value, o]) => ({thing, value, ...opts(o)}))
  .filter(s => !s.png);
const news = [...text.matchAll(new RegExp(String.raw`themeEditNew\(\s*'[^']*',\s*${OPT}\s*\)`, 'g'))]
  .map(([, o]) => opts(o))
  .filter(o => !o.like || BASES.includes(o.like));
console.error(`corpus: ${sets.length} sets, ${news.length} news`);

// Fuzzed values beside the literal ones: colors and the dials' own words.
const hex = () => `#${Math.floor(rand() * 0xffffff).toString(16).padStart(6, '0')}`;
const fuzz = s => {
  const r = rand();
  if (r < 0.15 && /^#[0-9a-f]{3,8}$/i.test(s.value)) return {...s, value: hex()};
  if (r < 0.25) return {...s, mode: pick(['light', 'dark'])};
  return s;
};

const theme = await import(pathToFileURL(path.join(editDir, 'theme-edit.mjs')).href);
const quiet = async fn => {
  const {log, error, warn} = console;
  console.log = console.error = console.warn = () => {};
  try {
    return await fn();
  } catch (e) {
    return e;
  } finally {
    Object.assign(console, {log, error, warn});
  }
};
// --raw <file>: the calls recorded before, read back (the replay takes
// minutes); written there after a replay.
const rawAt = process.argv.indexOf('--raw') > 0 ? process.argv[process.argv.indexOf('--raw') + 1] : null;
const reuse = rawAt && fs.existsSync(rawAt);
if (reuse) Object.assign(rec, JSON.parse(fs.readFileSync(rawAt, 'utf8')));
for (let t = 0; t < (reuse ? 0 : THEMES); t++) {
  const slug = `w${t}`;
  current = slug;
  const n = pick(news);
  const made = await quiet(() => theme.themeEditNew(slug, {...n, cwd}));
  if (made instanceof Error) {
    console.error(`new ${slug} ${JSON.stringify(n)}: ${made.message.split('\n')[0]}`);
    continue;
  }
  for (let i = 0; i < STEPS; i++) {
    const {thing, value, ...o} = fuzz(pick(sets));
    await quiet(() => theme.themeEditSet(slug, thing, value, {...o, cwd}));
  }
  if (rand() < 0.3) await quiet(() => theme.themeEditUndo(slug, {cwd}));
  console.error(
    `${slug}: ${rec.settingsSource.length} modules, ${rec.runBuild.length} builds, ${rec.appCopy.length} copies`,
  );
}

// The base theme packages beside the project, which the settings modules
// built on them import.
rec.bases = filesUnder(path.join(scratchRoot, 'node_modules'));
if (rawAt && !reuse) fs.writeFileSync(rawAt, JSON.stringify(rec));

// Each long text, and each JSON input, is kept once (`@blob:<n>` names
// text n, `@json:<n>` the value text n holds), most as the lines they
// change from an earlier text (one setting more, one shade moved).
const texts = new Map();
const stored = (v, asJson = false) => {
  if (asJson && v !== null && typeof v === 'object') {
    const t = JSON.stringify(v, null, 1);
    if (!texts.has(t)) texts.set(t, null);
    return {ref: t, json: true};
  }
  if (typeof v === 'string' && v.length >= 256) {
    if (!texts.has(v)) texts.set(v, null);
    return {ref: v, json: false};
  }
  if (Array.isArray(v)) return v.map(x => stored(x));
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, stored(x)]));
  return v;
};
const shaped = {
  settingsSource: rec.settingsSource.map(e => ({
    ...stored(e),
    data: stored(e.data, true),
    theme: stored(e.theme, true),
    pal: stored(e.pal, true),
    baseParts: stored(e.baseParts, true),
  })),
  runBuild: rec.runBuild.map(e => stored(e)),
  appCopy: rec.appCopy.map(e => stored(e)),
  bases: rec.bases,
};
// In the order first seen: a theme's next module or build follows its last.
const order = [...texts.keys()];
order.forEach((t, i) => texts.set(t, i));
const named = v => {
  if (v && typeof v === 'object' && 'ref' in v && Object.keys(v).length === 2)
    return `@${v.json ? 'json' : 'blob'}:${texts.get(v.ref)}`;
  if (Array.isArray(v)) return v.map(named);
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, named(x)]));
  return v;
};
/**
 * The edit from lines `a` to lines `b` (Myers): a number n > 0 keeps the
 * next n lines of `a`, -n drops them, a string is a line of `b`.
 */
const delta = (a, b) => {
  const n = a.length, m = b.length, max = n + m;
  const v = new Map([[1, 0]]);
  const trace = [];
  outer: for (let d = 0; d <= max; d++) {
    trace.push(new Map(v));
    for (let k = -d; k <= d; k += 2) {
      let x = k === -d || (k !== d && (v.get(k - 1) ?? -1) < (v.get(k + 1) ?? -1)) ? v.get(k + 1) : v.get(k - 1) + 1;
      let y = x - k;
      while (x < n && y < m && a[x] === b[y]) x++, y++;
      v.set(k, x);
      if (x >= n && y >= m) break outer;
    }
  }
  const ops = [];
  let x = n, y = m;
  for (let d = trace.length - 1; d >= 0; d--) {
    const vd = trace[d];
    const k = x - y;
    const down = k === -d || (k !== d && (vd.get(k - 1) ?? -1) < (vd.get(k + 1) ?? -1));
    const pk = down ? k + 1 : k - 1;
    const px = vd.get(pk) ?? 0, py = px - pk;
    while (x > px && y > py) ops.push(['keep']), x--, y--;
    if (d > 0) down ? (ops.push(['add', b[y - 1]]), y--) : (ops.push(['drop']), x--);
  }
  ops.reverse();
  const out = [];
  for (const [op, line] of ops) {
    const last = out[out.length - 1];
    if (op === 'keep') typeof last === 'number' && last > 0 ? (out[out.length - 1] = last + 1) : out.push(1);
    else if (op === 'drop') typeof last === 'number' && last < 0 ? (out[out.length - 1] = last - 1) : out.push(-1);
    else out.push(line);
  }
  return out;
};
// Each text as an edit of the nearest earlier text of its kind (the same
// first words), when that is shorter: `{b: <earlier text>, d: <edit>}`.
const kind = t => t.slice(0, 20);
const lineCache = order.map(t => t.split('\n'));
const blobs = order.map((t, i) => {
  let best = t;
  let size = t.length * 0.7;
  let tried = 0;
  for (let j = i - 1; j >= 0 && tried < 6; j--) {
    if (kind(order[j]) !== kind(t)) continue;
    tried++;
    const d = delta(lineCache[j], lineCache[i]);
    const n = JSON.stringify(d).length;
    if (n < size) (best = {b: j, d}), (size = n);
  }
  return best;
});
// The texts as the test reads them back.
const read = [];
for (const b of blobs) {
  if (typeof b === 'string') {
    read.push(b);
    continue;
  }
  const base = read[b.b].split('\n');
  const lines = [];
  let at = 0;
  for (const op of b.d)
    if (typeof op === 'string') lines.push(op);
    else if (op > 0) lines.push(...base.slice(at, (at += op)));
    else at -= op;
  read.push(lines.join('\n'));
}
if (read.some((t, i) => t !== order[i])) throw new Error('an edit does not give back its text');
const compact = {...named(shaped), blobs};
const out = path.join(crate, 'src', 'commands', 'experimental', 'theme_editor', 'writer', 'testdata', 'writer.json.gz');
fs.mkdirSync(path.dirname(out), {recursive: true});
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify(compact), {level: 9}));
console.error(`wrote ${path.relative(crate, out)} (${fs.statSync(out).size} bytes)`);

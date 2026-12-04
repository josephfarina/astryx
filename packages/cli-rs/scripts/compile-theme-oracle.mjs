// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only: record compileTheme (api/theme-edit/_settings.mjs) for
 * a large corpus of themes, so the Rust port (theme_editor/compile) is
 * tested against it.
 *
 * It records the themes of the editor's corpus (editor-corpus.mjs: settings
 * made by the editor's own check, alone, on every base and in seeded random
 * themes, some with a theme source of their own beside them (own tokens,
 * part rules, padding), and some with radii kept from an earlier build).
 * Then command flows (`new`, then up to four `set`s of those settings'
 * words) run by the JS CLI in the conformance sandbox with
 * compile-theme-hook.mjs, which records each call the CLI makes with the
 * theme's folder as the editor wrote it (its source, settings module and
 * build) and its kept stops and radii.
 *
 * The recording, theme_editor/compile/testdata/recording.json.gz, holds each
 * input whole (bases and source files once, by hash), the sha256 of each
 * result's JSON (the theme and its notes, or the error), and every result
 * whole for one call in SAMPLE_EVERY and for every error. The Rust test runs
 * compile_theme on each input in its own copy of the fixture and compares.
 *
 * Usage: node scripts/compile-theme-oracle.mjs [--conformance <suite dir>] [--scratch <dir>] [--limit n] [--flows n]
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {corpus} from './editor-corpus.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const crate = path.resolve(here, '..');
const arg = (name, dflt) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : dflt;
};
const suite = path.resolve(arg('--conformance', path.join(crate, 'conformance')));
const scratchRoot = path.resolve(arg('--scratch', '/tmp/compile-theme-oracle'));
const limit = Number(arg('--limit', '0'));
const flows = Number(arg('--flows', '160'));
const SAMPLE_EVERY = 25;
const out = path.join(crate, 'src', 'commands', 'experimental', 'theme_editor', 'compile', 'testdata', 'recording.json.gz');

const {sha, cwd, ctx, rand, sample, empty, words, themes, prevCwd, baseResolved, compileTheme, themeFiles} = await corpus({suite, scratchRoot});

// Record.
const bases = new Map();
const baseOf = async like => {
  if (!bases.has(like ?? '')) bases.set(like ?? '', await baseResolved(ctx.project, like));
  return bases.get(like ?? '');
};
const blobs = new Map();
const blob = text => {
  const k = sha(text);
  blobs.set(k, text);
  return k;
};
const dir = themeFiles(cwd, 'brand').dir;
const entries = [];
let n = 0;
for (const {data, own, keepRadii} of limit ? themes.slice(0, limit) : themes) {
  fs.rmSync(dir, {recursive: true, force: true});
  fs.mkdirSync(dir, {recursive: true});
  for (const [f, text] of Object.entries(own ?? {})) fs.writeFileSync(path.join(dir, f), text);
  const base = await baseOf(data.like);
  ctx.keepStops = null;
  ctx.keepRadii = keepRadii ?? null;
  const input = structuredClone(data);
  let result;
  try {
    const theme = compileTheme(ctx, structuredClone(data), base);
    result = {out: theme, sizeNotes: ctx.sizeNotes ?? [], compileNotes: ctx.compileNotes ?? []};
  } catch (e) {
    result = {error: String(e?.message), code: e?.code ? String(e.code) : null};
  }
  const text = JSON.stringify(result);
  const keep = 'error' in result || n % SAMPLE_EVERY === 0;
  entries.push({
    data: input,
    base: blob(JSON.stringify(base)),
    ...(own ? {own: Object.fromEntries(Object.entries(own).map(([f, t]) => [f, blob(t)]))} : {}),
    ...(keepRadii ? {keepRadii} : {}),
    expect: sha(text),
    ...(keep ? {result} : {}),
  });
  if (++n % 500 === 0) console.log(`${n}/${themes.length}`);
}
process.chdir(prevCwd);

// Command flows: `new` then `set`s run by the JS CLI in the suite's
// sandbox, each compileTheme call recorded as the CLI makes it (with the
// theme's folder as the editor wrote it, its kept stops and radii).
if (flows) {
  const lib = await import(pathToFileURL(path.join(suite, 'lib.mjs')).href);
  lib.ensureDirs();
  const hook = pathToFileURL(path.join(here, 'compile-theme-hook.mjs')).href;
  const raw = path.join(scratchRoot, 'flows');
  fs.mkdirSync(raw, {recursive: true});
  const P = ['experimental', 'theme', 'editor'];
  const setArgs = w => [...P, 'set', 'brand', w.thing, w.value, ...Object.entries(w.flags).flatMap(([k, v]) => (v === true ? [`--${k}`] : [`--${k}`, String(v)]))];
  const cases = [];
  for (let i = 0; i < flows; i++) {
    const steps = sample(words.filter(w => !/^(accent|neutral|success|warning|danger|info|vibrancy)$/.test(w.thing) || i % 3 === 0), 1 + Math.floor(rand() * 4));
    const all = [[...P, 'new', 'brand'], ...steps.map(setArgs)];
    cases.push({id: `flow${i}`, fixture: 'large', pre: all.slice(0, -1), args: all.at(-1), env: {NODE_OPTIONS: `--import=${hook}`, COMPILE_THEME_RECORD: path.join(raw, `flow${i}`)}, timeoutMs: 400000});
  }
  let done = 0;
  await lib.pool(cases, 48, c => lib.runCase(c, {...lib.jsBin(), stacks: false}), () => {
    if (++done % 25 === 0) console.log(`flows ${done}/${cases.length}`);
  });
  const seen = new Set();
  for (const dir of fs.readdirSync(raw).sort())
    for (const f of fs.readdirSync(path.join(raw, dir)).sort())
      for (const line of fs.readFileSync(path.join(raw, dir, f), 'utf8').split('\n')) {
        if (!line) continue;
        const {input, result: recorded} = JSON.parse(line);
        if (path.relative(lib.WORK, input.cwd) !== 'large') continue;
        // (The hook's mark of an undefined value in the theme is no part of
        // the result.)
        const {undef: _undef, ...result} = recorded;
        const own = {};
        for (const [rel, file] of Object.entries(input.folder))
          // (The modules and data a theme source can read; never the pages,
          // pictures, stylesheets or history.)
          if ('text' in file && /\.(?:[cm]?[jt]sx?|json)$/.test(rel) && !/\.history\.json$/.test(rel)) own[rel] = file.text;
        const key = sha(JSON.stringify([input.data, input.base, input.keepStops, input.keepRadii, own]));
        if (seen.has(key)) continue;
        seen.add(key);
        const text = JSON.stringify(result);
        entries.push({
          data: input.data,
          base: blob(JSON.stringify(input.base)),
          own: Object.fromEntries(Object.entries(own).map(([f, t]) => [f, blob(t)])),
          ...(input.keepStops ? {keepStops: input.keepStops} : {}),
          ...(input.keepRadii ? {keepRadii: input.keepRadii} : {}),
          expect: sha(text),
          ...('error' in result || n++ % SAMPLE_EVERY === 0 ? {result} : {}),
        });
      }
  console.log(`flows: ${seen.size} distinct calls`);
}
const doc = {node: process.version, fixture: 'large', sampleEvery: SAMPLE_EVERY, blobs: Object.fromEntries([...blobs].sort(([a], [b]) => (a < b ? -1 : 1))), entries};
fs.mkdirSync(path.dirname(out), {recursive: true});
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify(doc), {level: 9}));
const errors = entries.filter(e => e.result && 'error' in e.result).length;
console.log(`recorded ${entries.length} calls (${errors} errors), ${blobs.size} blobs, ${fs.statSync(out).size} bytes in ${path.relative(crate, out)}`);

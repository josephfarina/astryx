// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only: record the editor's missed list, missedSteps
 * (api/theme-edit/_missed.mjs) and the count a change's answer gives of it,
 * missedSummary (api/theme-edit/_edit.mjs), so the Rust port
 * (theme_editor/missed) is tested against them.
 *
 * The themes are the editor's corpus (editor-corpus.mjs). Each is compiled
 * by compileTheme, and its tokens are the base's with the theme's own
 * written over them, each light-dark() pair split by mode and each var()
 * that names another token read through. missedSteps and missedSummary run
 * on them, missedSummary on three in twelve: with the theme before it as
 * the prior one, with an empty prior one, and with none. Then command
 * flows (`new`, then up to four `set`s) run by the JS CLI in the conformance
 * sandbox with missed-hook.mjs, which records each call the CLI makes with
 * the tokens the build resolved.
 *
 * The recording, theme_editor/missed/testdata/recording.json.gz, holds each
 * input whole (bases and resolved tokens once, by hash; a corpus theme's
 * tokens as what differs from its base), the sha256 of each result's JSON,
 * and every result whole for one call in SAMPLE_EVERY. The Rust test runs
 * the port on each input in its own copy of the fixture and compares.
 *
 * Usage: node scripts/missed-oracle.mjs [--conformance <suite dir>] [--scratch <dir>] [--limit n] [--flows n] [--sample-every n]
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import {fileURLToPath, pathToFileURL} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
await import(pathToFileURL(path.join(here, 'missed-hook.mjs')).href);
const {corpus} = await import('./editor-corpus.mjs');

const crate = path.resolve(here, '..');
const arg = (name, dflt) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : dflt;
};
const suite = path.resolve(arg('--conformance', path.join(crate, 'conformance')));
const scratchRoot = path.resolve(arg('--scratch', '/tmp/missed-oracle'));
const limit = Number(arg('--limit', '0'));
const flows = Number(arg('--flows', '120'));
const SAMPLE_EVERY = Number(arg('--sample-every', '25'));
const out = path.join(crate, 'src', 'commands', 'experimental', 'theme_editor', 'missed', 'testdata', 'recording.json.gz');

const {sha, cwd, ctx, imp, rand, sample, words, themes, prevCwd, baseResolved, compileTheme, themeFiles} = await corpus({suite, scratchRoot});
const {missedSteps} = await imp('api/theme-edit/_missed.mjs');
const {__missedSummary: missedSummary} = await imp('api/theme-edit/_edit.mjs');
const {splitTop} = await imp('api/theme-edit/_color.mjs');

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

/**
 * The theme's tokens in a mode: the base's, with the theme's own over
 * them, a light-dark() pair as its half, and a var() naming another token
 * read through.
 */
const tokensOf = (base, theme, m) => {
  const res = Object.fromEntries(Object.entries(base[m] ?? {}).map(([k, v]) => [k, String(v)]));
  for (const [k, v] of Object.entries(theme?.tokens ?? {})) {
    if (typeof v !== 'string') continue;
    const pair = /^light-dark\((.*)\)$/is.exec(v.trim());
    const halves = pair ? splitTop(pair[1], ',') : null;
    res[k] = halves?.length === 2 ? halves[m === 'light' ? 0 : 1].trim() : v;
  }
  for (let pass = 0; pass < 4; pass++)
    for (const [k, v] of Object.entries(res)) {
      const to = /^var\(\s*(--[\w-]+)\s*\)$/.exec(v)?.[1];
      if (to && to !== k && to in res) res[k] = res[to];
    }
  return res;
};
/** What differs from the base in a mode (the Rust test writes it over the base again). */
const diffOf = (base, res) => Object.fromEntries(Object.entries(res).filter(([k, v]) => String(base?.[k]) !== v || !(k in (base ?? {}))));

const dir = themeFiles(cwd, 'brand').dir;
const entries = [];
let n = 0;
let prev = null;
const run = async (fn, input) => {
  try {
    return {out: await fn()};
  } catch (e) {
    return {error: String(e?.message)};
  }
};
for (const {data, own} of limit ? themes.slice(0, limit) : themes) {
  fs.rmSync(dir, {recursive: true, force: true});
  fs.mkdirSync(dir, {recursive: true});
  for (const [f, text] of Object.entries(own ?? {})) fs.writeFileSync(path.join(dir, f), text);
  const base = await baseOf(data.like);
  ctx.keepStops = null;
  ctx.keepRadii = null;
  let theme;
  try {
    theme = compileTheme(ctx, structuredClone(data), base);
  } catch {
    continue;
  }
  const res = {light: tokensOf(base, theme, 'light'), dark: tokensOf(base, theme, 'dark')};
  const themeSettings = ctx.themeSettings ?? null;
  const steps = await run(() => missedSteps(ctx, data, res, base));
  // (missedSummary, which reads the base again each time, for three themes
  // in twelve: with the theme before as the prior one, with an empty prior
  // one, and with none.)
  const which = n % 12;
  const prior = which === 0 && prev ? prev : which === 1 ? {data: {...data, settings: []}, res} : null;
  ctx.themeSettings = themeSettings;
  const rec = {steps};
  if (which < 3) rec.summary = await run(() => missedSummary(ctx, 'brand', data, res, prior ?? undefined));
  const text = JSON.stringify(rec);
  entries.push({
    data,
    base: blob(JSON.stringify(base)),
    diff: {light: diffOf(base.light, res.light), dark: diffOf(base.dark, res.dark)},
    themeSettings,
    ...(prior ? {prior: prior === prev ? {entry: prev.entry} : {empty: true}} : {}),
    expect: sha(text),
    ...(which >= 3 ? {summary: false} : {}),
    ...(n % SAMPLE_EVERY === 0 || 'error' in steps || 'error' in (rec.summary ?? {}) ? {result: rec} : {}),
  });
  prev = {data, res, entry: entries.length - 1};
  if (++n % 500 === 0) console.log(`${n}/${themes.length}`);
}
process.chdir(prevCwd);

// Command flows, each call recorded as the CLI makes it.
let flowCalls = 0;
if (flows) {
  const lib = await import(pathToFileURL(path.join(suite, 'lib.mjs')).href);
  lib.ensureDirs();
  const hook = pathToFileURL(path.join(here, 'missed-hook.mjs')).href;
  const raw = path.join(scratchRoot, 'flows');
  fs.mkdirSync(raw, {recursive: true});
  const P = ['experimental', 'theme', 'editor'];
  const setArgs = w => [...P, 'set', 'brand', w.thing, w.value, ...Object.entries(w.flags).flatMap(([k, v]) => (v === true ? [`--${k}`] : [`--${k}`, String(v)]))];
  // (The words that change what missedSteps looks at most: colors, corners,
  // borders, heights, surfaces.)
  const telling = words.filter(w => /^(accent|neutral|success|warning|danger|info|vibrancy|corners|surfaces|--border-width|--radius-[\w-]+|--color-background-[\w-]+|height|--size-element-\w+)$/.test(w.thing));
  const cases = [];
  for (let i = 0; i < flows; i++) {
    const steps = sample(i % 2 ? telling : words, 1 + Math.floor(rand() * 4));
    const all = [[...P, 'new', 'brand'], ...steps.map(setArgs)];
    cases.push({id: `flow${i}`, fixture: 'large', pre: all.slice(0, -1), args: all.at(-1), env: {NODE_OPTIONS: `--import=${hook}`, MISSED_RECORD: path.join(raw, `flow${i}`)}, timeoutMs: 400000});
  }
  let done = 0;
  await lib.pool(cases, 48, c => lib.runCase(c, {...lib.jsBin(), stacks: false}), () => {
    if (++done % 25 === 0) console.log(`flows ${done}/${cases.length}`);
  });
  const seen = new Set();
  for (const d of fs.existsSync(raw) ? fs.readdirSync(raw).sort() : [])
    for (const f of fs.readdirSync(path.join(raw, d)).sort())
      for (const line of fs.readFileSync(path.join(raw, d, f), 'utf8').split('\n')) {
        if (!line) continue;
        const {input, result} = JSON.parse(line);
        if (path.relative(lib.WORK, input.cwd) !== 'large') continue;
        // (A call with no tokens of its own reads the built theme again: the
        // test has no build to read.)
        if (input.fn === 'missedSummary' && (!Object.keys(input.res?.light ?? {}).length || (input.prior?.res && !Object.keys(input.prior.res.light).length))) continue;
        const key = sha(JSON.stringify(input));
        if (seen.has(key)) continue;
        seen.add(key);
        const text = JSON.stringify(result);
        entries.push({
          fn: input.fn,
          data: input.data,
          ...(input.slug ? {slug: input.slug} : {}),
          ...(input.base ? {base: blob(JSON.stringify(input.base))} : {}),
          res: {light: blob(JSON.stringify(input.res.light)), dark: blob(JSON.stringify(input.res.dark))},
          themeSettings: input.themeSettings,
          ...(input.prior ? {prior: {data: input.prior.data, res: input.prior.res ? {light: blob(JSON.stringify(input.prior.res.light)), dark: blob(JSON.stringify(input.prior.res.dark))} : null}} : {}),
          expect: sha(text),
          ...(n++ % SAMPLE_EVERY === 0 || 'error' in result ? {result} : {}),
        });
        flowCalls++;
      }
}
const doc = {node: process.version, fixture: 'large', sampleEvery: SAMPLE_EVERY, blobs: Object.fromEntries([...blobs].sort(([a], [b]) => (a < b ? -1 : 1))), entries};
fs.mkdirSync(path.dirname(out), {recursive: true});
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify(doc), {level: 9}));
const missed = entries.filter(e => !e.fn).length;
console.log(`recorded ${entries.length} calls (${missed} corpus themes, ${flowCalls} from flows), ${blobs.size} blobs, ${fs.statSync(out).size} bytes in ${path.relative(crate, out)}`);

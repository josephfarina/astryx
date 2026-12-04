// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only: record the pieces of the editor's `show` that are pure
 * reads of a theme, so the Rust port (theme_editor/show) is tested against
 * them: colorsReport (the colors, their notes and the failing pairings),
 * unreachedParts, missedParts with their lines (count false: each step
 * followed as `set` checks it), and the source of the sheet of every
 * component renderSheet renders (whole, and each section).
 *
 * The themes are the editor's corpus (editor-corpus.mjs). Each is compiled
 * by compileTheme, and its tokens are the base's with the theme's own
 * written over them (each light-dark() pair split by mode, each var() that
 * names another token read through), as missed-oracle.mjs reads them. The
 * theme's settings file and its own source, when it has one, are written in
 * its folder, since the palette and the lines read them there.
 * colorsReport and unreachedParts run on every theme, missedParts on one in
 * MISSED_EVERY, the sheet's source on one in SHEET_EVERY (each section).
 *
 * The recording, theme_editor/show/testdata/recording.json.gz, holds each
 * input (bases once, by hash; a theme's tokens as what differs from its
 * base), the sha256 of each piece's result JSON, and every result whole for one
 * call in SAMPLE_EVERY. The Rust test runs the port on each input in its own
 * copy of the fixture and compares.
 *
 * Usage: node --import ./scripts/show-hook.mjs scripts/show-oracle.mjs [--conformance <suite dir>] [--scratch <dir>] [--limit n] [--missed-every n] [--sheet-every n] [--sample-every n]
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import {fileURLToPath, pathToFileURL} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
await import(pathToFileURL(path.join(here, 'show-hook.mjs')).href);
const {corpus} = await import('./editor-corpus.mjs');
// The editor runs through its adapter (it finds the built-in themes), as the
// CLI loads it: without it a theme does not load, and set's line checks
// would stop there.
await import(pathToFileURL(path.join(here, '..', '..', 'cli', 'api', 'theme-edit', '_adapter.mjs')).href);

const crate = path.resolve(here, '..');
const arg = (name, dflt) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : dflt;
};
const suite = path.resolve(arg('--conformance', path.join(crate, 'conformance')));
const scratchRoot = path.resolve(arg('--scratch', '/tmp/show-oracle'));
const limit = Number(arg('--limit', '0'));
const MISSED_EVERY = Number(arg('--missed-every', '6'));
const SHEET_EVERY = Number(arg('--sheet-every', '150'));
const SAMPLE_EVERY = Number(arg('--sample-every', '25'));
const out = path.join(crate, 'src', 'commands', 'experimental', 'theme_editor', 'show', 'testdata', 'recording.json.gz');

const {sha, cwd, ctx, imp, themes, prevCwd, baseResolved, compileTheme, themeFiles} = await corpus({suite, scratchRoot});
const {__colorsReport: colorsReport, __unreachedParts: unreachedParts, __missedParts: missedParts} = await imp('api/theme-edit/_edit.mjs');
const {splitTop} = await imp('api/theme-edit/_color.mjs');
const {paletteMapping} = await imp('api/theme-edit/_palette.mjs');
const {ownSourceTokenValues} = await imp('api/theme-edit/_settings.mjs');
const {showcaseItems, themeImports} = await imp('api/theme-edit/_preview.mjs');
const {pageSource} = await imp('api/theme-edit/_catalog.mjs');
const {renderDir} = await imp('api/theme-edit/_parts.mjs');
const {SHOWCASE_GROUPS} = await imp('api/theme-edit/_tables.mjs');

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

/** The theme's tokens in a mode, as missed-oracle.mjs reads them. */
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
const diffOf = (base, res) => Object.fromEntries(Object.entries(res).filter(([k, v]) => String(base?.[k]) !== v || !(k in (base ?? {}))));

const run = async fn => {
  try {
    return {out: await fn()};
  } catch (e) {
    return {error: String(e?.message)};
  }
};

const dir = themeFiles(cwd, 'brand').dir;
const entries = [];
let n = 0;
const counts = {colors: 0, unreached: 0, missed: 0, sheet: 0};
for (const {data, own} of limit ? themes.slice(0, limit) : themes) {
  fs.rmSync(dir, {recursive: true, force: true});
  fs.mkdirSync(dir, {recursive: true});
  for (const [f, text] of Object.entries(own ?? {})) fs.writeFileSync(path.join(dir, f), text);
  fs.writeFileSync(path.join(dir, 'brand.settings.json'), `${JSON.stringify(data, null, 2)}\n`);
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
  const rec = {};
  rec.colors = await run(() => {
    const pal = paletteMapping(cwd, 'brand', data, base, ctx.project.core.tokenDefaults);
    let ownTokens = {};
    try {
      ownTokens = ownSourceTokenValues(cwd, 'brand');
    } catch {}
    return colorsReport(pal, data, res, 'brand', ownTokens);
  });
  counts.colors++;
  rec.unreached = await run(() => unreachedParts(ctx, data, res, base));
  counts.unreached++;
  if (n % MISSED_EVERY === 0) {
    ctx.base = base;
    rec.missed = await run(() => missedParts(ctx, 'brand', data, res, base));
    counts.missed++;
  }
  if (n % SHEET_EVERY === 0) {
    rec.sheet = {};
    for (const group of [undefined, ...SHOWCASE_GROUPS]) {
      const r = await run(() => {
        const {items, imports} = showcaseItems(ctx.project, group);
        return sha(
          pageSource({
            items,
            imports,
            theme: themeImports(ctx, 'brand', data, renderDir(ctx.project)),
            layout: 'sheet',
            section: group,
            title: `brand: every component${group ? ` (${group})` : ''}`,
          }),
        );
      });
      rec.sheet[group ?? ''] = r;
    }
    counts.sheet++;
  }
  const expect = Object.fromEntries(Object.entries(rec).map(([k, v]) => [k, sha(JSON.stringify(v))]));
  entries.push({
    data,
    ...(own ? {own} : {}),
    base: blob(JSON.stringify(base)),
    diff: {light: diffOf(base.light, res.light), dark: diffOf(base.dark, res.dark)},
    expect,
    ...(n % SAMPLE_EVERY === 0 || 'error' in rec.colors || 'error' in rec.unreached || (rec.missed && 'error' in rec.missed) ? {result: rec} : {}),
  });
  if (++n % 500 === 0) console.log(`${n}/${themes.length}`);
}
process.chdir(prevCwd);

const doc = {node: process.version, fixture: 'large', missedEvery: MISSED_EVERY, sheetEvery: SHEET_EVERY, sampleEvery: SAMPLE_EVERY, blobs: Object.fromEntries([...blobs].sort(([a], [b]) => (a < b ? -1 : 1))), entries};
fs.mkdirSync(path.dirname(out), {recursive: true});
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify(doc), {level: 9}));
console.log(`recorded ${entries.length} themes (colorsReport ${counts.colors}, unreachedParts ${counts.unreached}, missedParts ${counts.missed}, sheet sources ${counts.sheet}), ${blobs.size} blobs, ${fs.statSync(out).size} bytes in ${path.relative(crate, out)}`);

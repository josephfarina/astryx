// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only: record the editor's checks of a whole-theme dial given
 * a scope (checkSetting, api/theme-edit/_check.mjs, for a dial with --on,
 * --when, --state, --only or --mode, set and undone), so the Rust port
 * (theme_editor/dial_scope) is tested against them.
 *
 * The project is the editor's corpus fixture (editor-corpus.mjs). Every dial
 * is called with values that pass and values it refuses, steps (more, less)
 * included, on parts, groups, roles and part names it does not know, with a
 * variant, a state or --only; on an empty theme, a theme that sets dials on
 * parts already, and a dark-only theme; with and without the base theme the
 * set command reads (ctx.base), on each base. A seeded order keeps it the
 * same on every run.
 *
 * The recording, theme_editor/testdata/check-dial.json.gz, holds each call
 * (theme data, base, thing, value, flags, unset) and its answer whole: the
 * setting, or the refusal's code, message and suggestions.
 *
 * Usage: node scripts/check-dial-oracle.mjs [--conformance <suite dir>] [--scratch <dir>]
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import {fileURLToPath, pathToFileURL} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const {corpus} = await import('./editor-corpus.mjs');

const crate = path.resolve(here, '..');
const arg = (name, dflt) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : dflt;
};
const suite = path.resolve(arg('--conformance', path.join(crate, 'conformance')));
const scratchRoot = path.resolve(arg('--scratch', '/tmp/check-dial-oracle'));
const out = path.join(crate, 'src', 'commands', 'experimental', 'theme_editor', 'testdata', 'check-dial.json.gz');

const {ctx, imp, prevCwd, baseResolved} = await corpus({suite, scratchRoot});
// The editor runs through its adapter, as the CLI loads it.
await import(pathToFileURL(path.join(here, '..', '..', 'cli', 'api', 'theme-edit', '_adapter.mjs')).href);
const {checkSetting} = await imp('api/theme-edit/_check.mjs');

const entries = [];
const call = (data, base, thing, value, flags, unset) => {
  let result;
  try {
    result = {out: checkSetting(ctx, 'brand', structuredClone(data), thing, value, flags, unset)};
  } catch (e) {
    if (!e || typeof e.code !== 'string') throw e;
    result = {error: {code: e.code, message: String(e.message), suggestions: e.suggestions ?? []}};
  }
  entries.push({data, base, thing, value: value ?? null, flags, unset, result});
};

const VALUES = {
  corners: ['pill', 'square', 'small', 'large', 'round', 'medium', 'more', 'less', '6px', '0', '12px', '9999px', '1rem', 'pil', 'banana', 'rounded'],
  spacing: ['tight', 'compact', 'roomy', 'spacious', 'medium', 'more', 'less', '4px', '0.75', 'none', 'roomie', 'banana'],
  'text-size': ['small', 'large', 'larger', '18', '18px', 'more', 'less', 'banana'],
  font: ['inter', 'mono', 'serif', 'system', 'Georgia', 'Inter, sans-serif', 'bold 16px Inter', 'caption', 'inherit', 'banana.woff2', 'banana'],
  vibrancy: ['50', 'more', 'banana'],
  accent: ['red', '#e11d48', 'banana'],
  neutral: ['#64748b'],
  headings: ['bold', 'tight', 'banana'],
  surfaces: ['raised', 'banana'],
  buttons: ['soft'],
  badges: ['soft'],
  type: ['compact'],
  mode: ['dark-only'],
  base: ['neutral', 'chocolate', 'banana'],
};
const SCOPES = [];
for (const on of ['button', 'card', 'avatar', 'badge', 'text-input', 'inputs', 'controls', 'heading', 'body', 'code', 'tab', 'radio-indicator', 'checkbox', 'dialog', 'cardd'])
  for (const extra of [{}, {when: 'variant:primary'}, {when: 'size:sm'}, {state: 'hover'}, {only: true}, {mode: 'dark'}]) SCOPES.push({on, ...extra});
SCOPES.push({when: 'size:sm'}, {state: 'hover'}, {mode: 'dark'}, {only: true});

const empty = {name: 'brand', mode: 'both', settings: []};
const parts = {
  name: 'brand',
  mode: 'both',
  settings: [
    {thing: 'corners', value: 'small', source: 'dial', on: 'button'},
    {thing: 'spacing', value: 'roomy', source: 'dial', on: 'card'},
    {thing: 'corners', value: '6px', source: 'dial'},
    {thing: 'border-radius', value: '10px', source: 'property', on: 'card'},
    {thing: 'corners', value: 'pill', source: 'dial', on: 'inputs'},
    {thing: 'spacing', value: 'spacious', source: 'dial', on: 'button', when: 'size:sm'},
  ],
};
const dark = {name: 'brand', mode: 'dark-only', settings: []};

for (const [data, like] of [[empty, undefined], [parts, undefined], [dark, undefined], [{...parts, like: 'chocolate'}, 'chocolate']])
  for (const withBase of [false, true]) {
    ctx.base = withBase ? await baseResolved(ctx.project, like) : undefined;
    for (const [thing, values] of Object.entries(VALUES))
      for (const flags of SCOPES) {
        for (const value of values) call(data, withBase, thing, value, flags, false);
        call(data, withBase, thing, undefined, flags, true);
      }
  }
process.chdir(prevCwd);

const doc = {fixture: 'large', entries};
fs.mkdirSync(path.dirname(out), {recursive: true});
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify(doc), {level: 9}));
const refused = entries.filter(e => e.result.error).length;
console.log(`${entries.length} calls (${refused} refused) -> ${path.relative(crate, out)} (${fs.statSync(out).size} bytes)`);

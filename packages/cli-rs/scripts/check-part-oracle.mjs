// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only: record the editor's checks of a setting on a part and
 * of a part property (checkSetting, api/theme-edit/_check.mjs, for a CSS
 * property with or without --on, and the part, group, state and variant
 * --on, --state and --when name), so the Rust port (theme_editor/check_part)
 * is tested against them.
 *
 * The project is the editor's corpus fixture (editor-corpus.mjs). The calls
 * are made from words: properties of every kind on every part, with values
 * that pass and values each check refuses (no value of the grammar, no
 * color, a var() of a token, a typo of one, an unknown variable, a fallback
 * of the wrong kind, a placeholder); every part's states and variants and
 * typos of them; part names as people write them (another case, a class
 * name, a component, a plural, a list, a typo, a state or variant after the
 * name); groups; property names as people write them; a part or a label
 * typed in the value; on themes that hold settings already, in each mode,
 * set and undone. A seeded PRNG keeps it the same on every run.
 *
 * The recording, theme_editor/testdata/check-part.json.gz, holds each call
 * (theme data, thing, value, flags, unset) and its answer whole: the
 * setting, or the refusal's code, message and suggestions.
 *
 * Usage: node scripts/check-part-oracle.mjs [--conformance <suite dir>] [--scratch <dir>]
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import {fileURLToPath} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const {corpus} = await import('./editor-corpus.mjs');

const crate = path.resolve(here, '..');
const arg = (name, dflt) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : dflt;
};
const suite = path.resolve(arg('--conformance', path.join(crate, 'conformance')));
const scratchRoot = path.resolve(arg('--scratch', '/tmp/check-part-oracle'));
const out = path.join(crate, 'src', 'commands', 'experimental', 'theme_editor', 'testdata', 'check-part.json.gz');

const {ctx, C, imp, targets, rand, pick, sample, prevCwd} = await corpus({suite, scratchRoot});
const {checkSetting} = await imp('api/theme-edit/_check.mjs');
const {partStates} = await imp('api/theme-edit/_settings.mjs');
const {GROUP_ROLES, DIALS} = await imp('api/theme-edit/_tables.mjs');

const groups = Object.keys(ctx.project.groups ?? {}).length ? Object.keys(ctx.project.groups) : [...GROUP_ROLES];

const empty = {name: 'brand', mode: 'both', settings: []};
const entries = [];
const call = (data, thing, value, flags = {}, unset = false) => {
  let result;
  try {
    result = {out: checkSetting(ctx, 'brand', structuredClone(data), thing, value, flags, unset)};
  } catch (e) {
    if (!e || typeof e.code !== 'string') throw e;
    result = {error: {code: e.code, message: String(e.message), suggestions: e.suggestions ?? []}};
  }
  entries.push({data, thing, value: value ?? null, flags, unset, result});
};

// Values: the ones that pass and the ones a check refuses.
const PROPS = {
  color: ['#7c3aed', 'var(--color-text-secondary)', 'light-dark(#111, #eee)', '12px', 'banana', 'rd', 'var(--color-txt-secondary)', 'hsl(0, 100, 50)'],
  'background-color': ['#fef3c7', 'transparent', 'var(--color-background-muted)', '#fff #111', 'linear-gradient(red, blue)', 'var(--x, 12px)', 'var(--x, red)', 'var(--nothing-here)'],
  background: ['#fef3c7', 'linear-gradient(90deg, #7c3aed, #0284c7)', 'none', 'url(x.png) banana'],
  border: ['1px solid #e5e7eb', '2px dashed var(--color-accent)', 'none', 'thick wobbly red'],
  'border-color': ['#7c3aed', '#ddd #ddd transparent', '#ddd #ddd #ddd #ddd #ddd', '12px', 'var(--color-accent)', 'var(--color-acent)'],
  'border-width': ['2px', 'red'],
  'border-radius': ['8px', '4px 8px', '10px / 20px', '0', '9999px', 'pill', 'var(--radius-container)', 'var(--color-accent)'],
  padding: ['8px', '4px 8px', 'calc(4px + 2px) 12px', '1px 2px 3px 4px', '0', 'initial', 'banana', '<value>', 'var(--spacing-4)', 'var(--color-accent)', 'more'],
  'padding-inline': ['16px', '8px 12px'],
  'padding-left': ['10px', '-4px'],
  'box-shadow': ['0 1px 2px rgba(0, 0, 0, 0.2)', 'none', 'inset 0 0 0 1px #000', '2px'],
  'font-size': ['14px', '1.25rem', 'huge', 'var(--font-size-lg)'],
  'font-weight': ['600', 'bold', 'heavy', '650'],
  'font-family': ['Georgia, serif', 'Inter sans-serif', 'mono'],
  'letter-spacing': ['0.02em', 'wide'],
  'line-height': ['1.6', 'tall'],
  'text-transform': ['uppercase', 'upper'],
  outline: ['2px solid #7c3aed', 'none'],
  'outline-color': ['#7c3aed'],
  'outline-offset': ['2px'],
  opacity: ['0.8', '80%', 'half'],
  height: ['40px', 'auto'],
  gap: ['12px', 'red'],
  'white-space': ['nowrap'],
  'text-decoration': ['underline', 'underline red'],
};
const propList = Object.entries(PROPS);

// Every part: properties alone and in its variants, states and modes.
for (const t of targets) {
  const variants = Object.entries(C.variantValues(t) ?? {}).flatMap(([p, vs]) => (vs ?? []).map(v => `${p}:${v}`));
  let states = [];
  try {
    states = partStates(ctx, t);
  } catch {}
  for (const [p, vs] of sample(propList, 4)) {
    call(empty, p, vs[0], {on: t, sides: true});
    call(empty, p, pick(vs), {on: t});
    call(empty, p, pick(vs), {on: t, mode: pick(['light', 'dark'])});
    if (variants.length) call(empty, p, vs[0], {on: t, when: pick(variants)});
    if (states.length) call(empty, p, vs[0], {on: t, state: pick(states)});
  }
  if (states.length) {
    const st = pick(states);
    for (const typo of [st.slice(0, -1), st.toUpperCase(), st.replace(/-(\w)/g, (_, c) => c.toUpperCase()), `un${st}`, `${st},${pick(states)}`, `${st}+${pick(states)}`, 'pressed', 'selected', 'hovr'])
      call(empty, pick(propList)[0], '#7c3aed', {on: t, state: typo});
  }
  if (variants.length) {
    const [p, v] = pick(variants).split(':');
    for (const w of [`${p}:${v.slice(0, -1)}`, `${p[0].toUpperCase()}${p.slice(1)}: ${v}`, `${p}=${v}`, `nope:${v}`, p, `${p}:${v}+${p}:${v}`])
      call(empty, 'color', '#7c3aed', {on: t, when: w});
  }
}
// All of every property on a few parts.
for (const t of sample(targets, 12))
  for (const [p, vs] of propList) for (const v of vs) call(empty, p, v, {on: t, sides: true});

// Part names as people write them.
const named = sample(targets, 30);
for (const t of named) {
  const camel = t.replace(/(^|-)(\w)/g, (_, d, c) => c.toUpperCase());
  for (const on of [t.toUpperCase(), `.astryx-${t}`, `<${camel}>`, camel, `${t}s`, `${t},`, t.replace(/-/g, ' '), `${t.slice(0, -1)}`, `${t}x`, `${t}-hover`, `${t}-primary`, `${t}-title`])
    call(empty, 'padding', '12px', {on});
}
for (const on of ['button, card', 'button/card', 'button and text-input', 'page', 'body', 'nosuchthing', 'cards', 'sidebar', 'checkboxes', ' ', ''])
  call(empty, 'background-color', '#fef3c7', {on});

// Groups, with states and variants.
for (const g of groups) {
  call(empty, 'padding', '12px', {on: g});
  call(empty, 'color', '#7c3aed', {on: g, state: 'hover'});
  call(empty, 'color', '#7c3aed', {on: g, state: 'hovr'});
  call(empty, 'color', '#7c3aed', {on: g, state: 'unhovered'});
  call(empty, 'color', '#7c3aed', {on: g, when: 'size:sm'});
  call(empty, 'color', '#7c3aed', {on: g, when: 'variant:nope'});
}

// Property names as people write them.
for (const thing of ['paddng', 'Padding', 'padding_left', 'paddingLeft', 'padding-left:', 'backgroundColor', 'background color', 'motion', 'tempo', 'like', 'shadows', 'color-accent', 'primary-color', 'Font', 'accent-color', 'radius', 'rounded', 'nothing-like-it'])
  for (const on of [undefined, 'card']) call(empty, thing, '12px', on ? {on} : {});

// No --on, and a part or a label in the value.
for (const [p, vs] of propList) call(empty, p, vs[0]);
for (const [thing, value] of [
  ['padding', 'card: 20px'],
  ['background-color', 'button = red'],
  ['card', 'padding 20px'],
  ['button', 'background-color: #2563eb'],
  ['card', "'padding: 20px'"],
  ['color', 'red on button'],
])
  call(empty, thing, value);
for (const [thing, value] of [
  ['padding', 'hover: 4px'],
  ['padding', 'margin: 8px'],
  ['color', 'dark: #fff'],
  ['color', 'state: hover'],
  ['color', 'mobile: red'],
  ['background-color', 'light: #fff, dark: #000'],
  ['background-color', '#fff / #000'],
  ['background-color', 'black/5'],
  ['font-family', 'Inter:wght@400;600'],
  ['font-family', '600'],
  ['padding', '4px;color:red'],
  ['color', 'NaN'],
  ['color', 'undefined'],
])
  call(empty, thing, value, {on: 'button'});

// Themes that hold settings, in each mode; set and undone.
const held = [
  {thing: 'padding', value: '20px', source: 'property', on: 'card'},
  {thing: 'background-color', value: '#2563eb', source: 'property', on: 'button'},
  {thing: 'background-color', value: '#1d4ed8', source: 'property', on: 'button', state: 'hover'},
  {thing: 'border', value: 'none', source: 'property', on: 'card'},
  {thing: '--color-accent', value: 'var(--color-border)', source: 'token', on: 'card'},
];
for (const mode of ['both', 'light-only', 'dark-only']) {
  const data = {name: 'brand', mode, settings: held};
  for (const [p, vs] of sample(propList, 10)) call(data, p, pick(vs), {on: pick(['card', 'button', 'text-input'])});
  call(data, 'border-color', '#e5e7eb', {on: 'card'});
  call(data, 'background-color', 'light-dark(#fff, #000)', {on: 'card'});
  call(data, 'background-color', '#fff #000', {on: 'card'});
  call(data, 'color', 'dark: #fff', {on: 'card'});
  for (const s of held) if (s.source === 'property') call(data, s.thing, undefined, {on: s.on, ...(s.state ? {state: s.state} : {})}, true);
  call(data, 'padding', undefined, {on: 'crad'}, true);
}
process.chdir(prevCwd);

const doc = {fixture: 'large', entries};
fs.mkdirSync(path.dirname(out), {recursive: true});
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify(doc), {level: 9}));
const refused = entries.filter(e => e.result.error).length;
console.log(`${entries.length} calls (${refused} refused) -> ${path.relative(crate, out)} (${fs.statSync(out).size} bytes)`);

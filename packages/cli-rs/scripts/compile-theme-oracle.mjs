// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only: record compileTheme (api/theme-edit/_settings.mjs) for
 * a large corpus of themes, so the Rust port (theme_editor/compile) is
 * tested against it.
 *
 * It runs in a copy of the conformance suite's `large` fixture (Core, every
 * first-party theme), with the icon package the bases import added so each
 * base loads. The settings are made by the editor's own check
 * (checkSetting), from words: every dial with every rung and edge values,
 * on the whole theme and on parts; every Core token with values of its type,
 * per mode and on parts; CSS properties on every part, with its variants,
 * states and modes; plus saved settings the check would refuse (the build
 * leaves them out). Then each setting alone, the dials on every base, and
 * seeded random themes of several settings in each mode on each base, some
 * with a theme source of their own beside them (own tokens, part rules,
 * padding), and some with radii kept from an earlier build. Then command
 * flows (`new`, then up to four `set`s of those settings' words) run by the
 * JS CLI in the conformance sandbox with compile-theme-hook.mjs, which
 * records each call the CLI makes with the theme's folder as the editor
 * wrote it (its source, settings module and build) and its kept stops and
 * radii.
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
import {createHash} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {fileURLToPath, pathToFileURL} from 'node:url';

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

const setup = await import(pathToFileURL(path.join(suite, 'setup.mjs')).href);
const cli = path.join(setup.REPO, 'packages', 'cli');
const sha = text => createHash('sha256').update(text).digest('hex');

// The project: the fixture, copied, with the bases' icon package.
const cwd = path.join(scratchRoot, 'large');
fs.rmSync(scratchRoot, {recursive: true, force: true});
fs.mkdirSync(scratchRoot, {recursive: true});
execFileSync('cp', ['-a', path.join(setup.FIXTURES, 'large'), cwd]);
const lucide = fs.realpathSync(path.join(setup.REPO, 'packages', 'themes', 'neutral', 'node_modules', 'lucide-react'));
execFileSync('cp', ['-a', lucide, path.join(cwd, 'node_modules', 'lucide-react')]);

const imp = rel => import(pathToFileURL(path.join(cli, rel)).href);
const {context} = await imp('api/theme-edit/_context.mjs');
const {baseResolved} = await imp('api/theme-edit/_project.mjs');
const {compileTheme, partStates, themeFiles} = await imp('api/theme-edit/_settings.mjs');
const {checkSetting} = await imp('api/theme-edit/_check.mjs');
const {DIALS, CORNERS, SPACING, TEXT_SIZE, TYPE_STYLES, HEADING_WEIGHTS, HEADING_TRACKING, SURFACES, FONTS, OPEN_FONTS, GROUP_ROLES, GROUPS_OF_PARTS} =
  await imp('api/theme-edit/_tables.mjs');

const prevCwd = process.cwd();
process.chdir(cwd);
const ctx = await context(cwd);
const C = ctx.C;
const targets = [...ctx.project.target.keys()].sort();
// Every installed base that loads.
const LIKES = [undefined];
for (const n of fs.readdirSync(path.join(cwd, 'node_modules', '@astryxdesign')).sort())
  if (n.startsWith('theme-'))
    try {
      await baseResolved(ctx.project, n.slice(6));
      LIKES.push(n.slice(6));
    } catch {}
console.log(`bases: ${LIKES.slice(1).join(', ')}`);

// A seeded PRNG, so the corpus is the same on every run.
let seed = 0x2f6e2b1;
const rand = () => {
  seed = (seed * 1103515245 + 12345) >>> 0;
  return seed / 4294967296;
};
const pick = list => list[Math.floor(rand() * list.length)];
const sample = (list, n) => {
  const copy = [...list];
  const outList = [];
  while (copy.length && outList.length < n) outList.push(copy.splice(Math.floor(rand() * copy.length), 1)[0]);
  return outList;
};

const empty = {name: 'brand', mode: 'both', settings: []};
/** @type {any[]} */
const pool = [];
/** The words of each accepted setting, for the command flows. */
const words = [];
let refused = 0;
const accept = (thing, value, flags = {}) => {
  try {
    pool.push(checkSetting(ctx, 'brand', structuredClone(empty), thing, value, flags));
    words.push({thing, value, flags});
  } catch {
    refused++;
  }
};

// Dials.
const sizes = ['0px', '2px', '6px', '13px', '24px', '999px', '1000px', '4.5px', '0.5rem'];
const colors = ['#7c3aed', 'rebeccapurple', '#64748b', '#16a34a', '#f59e0b', '#dc2626', '#0284c7', '#fef3c7', '#111827', 'oklch(0.62 0.19 260)'];
const dialWords = {
  corners: [...CORNERS.map(([n]) => n), ...sizes],
  spacing: SPACING.map(([n]) => n),
  'text-size': [...TEXT_SIZE.map(([n]) => n), '10', '15', '18', '32'],
  type: Object.keys(TYPE_STYLES),
  headings: [...Object.keys(HEADING_WEIGHTS), ...Object.keys(HEADING_TRACKING)],
  surfaces: Object.keys(SURFACES),
  buttons: ['solid', 'outline', 'soft', 'caps'],
  badges: ['solid', 'soft', 'outline'],
  font: [...Object.keys(FONTS), ...Object.keys(OPEN_FONTS), 'Inter', 'Fraunces', 'Inter, Helvetica, sans-serif', 'Georgia, serif', 'Lora', 'JetBrains Mono'],
  accent: colors,
  neutral: colors,
  success: colors,
  warning: colors,
  danger: colors,
  info: colors,
  vibrancy: ['0', '30', '50', '70', '100'],
};
for (const [dial, words] of Object.entries(dialWords)) {
  if (!(dial in DIALS)) continue;
  for (const w of words) accept(dial, w);
}
const someParts = sample(targets, 24);
for (const t of [...someParts, ...GROUP_ROLES.slice(0, 6), 'heading', 'body', 'code']) {
  for (const w of dialWords.corners) accept('corners', w, {on: t});
  for (const w of dialWords.spacing) accept('spacing', w, {on: t});
  for (const w of dialWords.font.slice(0, 6)) accept('font', w, {on: t});
}

// Tokens.
const TOKENS = ctx.project.core.tokenDefaults;
const valuesOf = k => {
  const type = C.typeOf(k);
  if (/^--color-|^--syntax-|^--focus-outline-color$/.test(k) || type === 'color')
    return ['#7c3aed', '#0f172a', 'rgb(10 20 30 / 50%)', 'light-dark(#ffffff, #000000)', 'var(--color-accent)', 'transparent', 'oklch(0.6 0.2 250)'];
  if (/shadow/.test(k)) return ['0 1px 2px rgba(0, 0, 0, 0.2)', 'none', '0 0 0 3px var(--color-accent)'];
  if (/weight/.test(k)) return ['600', '300', 'var(--font-weight-bold)'];
  if (/font-family/.test(k)) return ['"Inter", sans-serif', 'Georgia, serif'];
  if (/radius/.test(k)) return ['12px', '0', '9999px'];
  if (/^--(spacing|size)-/.test(k)) return ['12px', '0.75rem', 'calc(4px + 2px)', '40px'];
  if (/^--text-|^--font-size|line-height|tracking|letter/.test(k)) return ['18px', '1.125rem', '1.5', '-0.01em'];
  if (/duration|motion|ease/.test(k)) return ['200ms', 'ease-in-out'];
  return [String(TOKENS[k])];
};
for (const k of Object.keys(TOKENS)) {
  for (const v of valuesOf(k)) accept(k, v);
  const v = pick(valuesOf(k));
  accept(k, v, {mode: 'light'});
  accept(k, v, {mode: 'dark'});
  accept(k, v, {on: pick(targets)});
}

// Properties on parts.
const PROPS = {
  color: ['#7c3aed', 'var(--color-text-secondary)', 'light-dark(#111, #eee)'],
  'background-color': ['#fef3c7', 'transparent', 'var(--color-background-muted)'],
  background: ['#fef3c7', 'linear-gradient(90deg, #7c3aed, #0284c7)', 'linear-gradient(red, blue) no-repeat center / cover, ivory', 'none'],
  'background-image': ['linear-gradient(#fff, #eee)'],
  border: ['1px solid #e5e7eb', '2px dashed var(--color-accent)', 'none'],
  'border-color': ['#7c3aed'],
  'border-width': ['2px'],
  'border-radius': ['8px', '4px 8px', '10px / 20px', '0', '9999px', '4px 8px 12px 16px'],
  padding: ['8px', '4px 8px', 'calc(4px + 2px) 12px', '1px 2px 3px 4px', '0', 'initial'],
  'padding-inline': ['16px', '8px 12px'],
  'padding-block': ['4px'],
  'padding-left': ['10px'],
  'padding-top': ['6px'],
  'padding-inline-start': ['12px'],
  'box-shadow': ['0 1px 2px rgba(0, 0, 0, 0.2)', 'none', 'inset 0 0 0 1px #000'],
  'font-size': ['14px', '1.25rem'],
  'font-weight': ['600', 'bold'],
  'font-family': ['Georgia, serif'],
  'letter-spacing': ['0.02em'],
  'line-height': ['1.6'],
  'text-transform': ['uppercase'],
  outline: ['2px solid #7c3aed', 'none'],
  'outline-offset': ['2px'],
  opacity: ['0.8'],
  height: ['40px'],
  gap: ['12px'],
};
const propList = Object.entries(PROPS);
for (const t of targets) {
  const variants = Object.entries(C.variantValues(t) ?? {}).flatMap(([p, vs]) => (vs ?? []).map(v => `${p}:${v}`));
  let states = [];
  try {
    states = partStates(ctx, t);
  } catch {}
  for (const [p, vs] of sample(propList, 6)) {
    accept(p, vs[0], {on: t});
    accept(p, pick(vs), {on: t, mode: pick(['light', 'dark'])});
    if (variants.length) accept(p, pick(vs), {on: t, when: pick(variants)});
    if (states.length) accept(p, pick(vs), {on: t, state: pick(states)});
    if (variants.length && states.length) accept(p, pick(vs), {on: t, when: pick(variants), state: pick(states)});
  }
}
// Saved settings the check would refuse: the build leaves them out.
const raw = [
  {thing: 'color', value: 'url(javascript:alert(1))', source: 'property', on: 'button'},
  {thing: '--color-accent', value: 'expression(1)', source: 'token'},
  {thing: 'padding', value: '4px;color:red', source: 'property', on: 'card'},
  {thing: 'corners', value: 'banana', source: 'dial'},
  {thing: 'color', value: 'red', source: 'property', on: 'button', state: 'Hover'},
  {thing: 'color', value: 'red', source: 'property', on: 'nosuchpart'},
  {thing: '--color-text', value: '', source: 'token'},
  {thing: 'background', value: 'red', source: 'property', on: 'button', when: 'variant:primary', state: 'hover+focus-visible'},
];
pool.push(...raw);
console.log(`${pool.length} settings (${refused} refused by the check)`);

// Theme sources of their own, beside some themes.
const OWN = [
  null,
  {
    'brand.theme.ts': `import {defineTheme} from '@astryxdesign/core/theme';\n\nexport const brandTheme = defineTheme({\n  name: 'brand',\n  tokens: {'--color-accent': '#0055ff', '--spacing-4': '1.25rem', '--radius-element': '3px'},\n  components: {card: {base: {padding: '20px', paddingInlineStart: '8px'}}, button: {base: {borderRadius: '2px'}, 'variant:primary': {paddingInline: '30px'}}},\n});\n`,
  },
  {
    'brand.theme.ts': `import {defineTheme} from '@astryxdesign/core/theme';\nimport {toks} from './tokens';\n\nexport const brandTheme = defineTheme({name: 'brand', tokens: {...toks, '--color-text-secondary': '#555555'}});\n`,
    'tokens.ts': `export const toks = {'--color-background-surface': '#fafaf9', '--size-element-md': '44px'};\n`,
  },
  {
    'brand.theme.ts': `export * from './impl';\n`,
    'impl.ts': `import {defineTheme} from '@astryxdesign/core/theme';\nconst all = {tokens: {'--color-border': '#d4d4d8'}};\nconst {tokens} = all;\nexport const brandTheme = defineTheme({name: 'brand', tokens, components: {input: {base: {padding: '6px 10px'}}}});\n`,
  },
  {'brand.theme.ts': `this is not ( valid typescript\n`},
];

// The themes.
const themes = [];
for (const s of pool) themes.push({data: {...empty, settings: [s]}});
for (const like of LIKES.slice(1))
  for (const s of pool.filter(x => x.source === 'dial' && !x.on)) themes.push({data: {...empty, like, settings: [s]}});
for (let i = 0; i < 2500; i++) {
  const like = pick(LIKES);
  const n = 2 + Math.floor(rand() * 9);
  themes.push({
    data: {name: 'brand', ...(like ? {like} : {}), mode: pick(['both', 'both', 'light-only', 'dark-only']), settings: sample(pool, n)},
    own: rand() < 0.15 ? pick(OWN.slice(1)) : null,
  });
}
// Radii kept from an earlier build (a corners dial keeps them).
for (const s of pool.filter(x => x.thing === 'corners' && !x.on).slice(0, 40))
  themes.push({data: {...empty, settings: [s]}, keepRadii: {'--radius-element': '7px', '--radius-inner': '4px', '--radius-container': '13px', '--radius-page': '21px'}});
console.log(`${themes.length} themes`);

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

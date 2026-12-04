// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only: record the checks of a theme's own source that every
 * editor build runs first (api/theme-edit/_settings.mjs
 * `themeSourceParseError` and `themeSourceProblem`, and
 * api/theme-edit/_edit.mjs `editorOwnTokenRefusal`, the refusal
 * `ownTokenProblems` gives), and the part style-key checks they read
 * (api/theme/build/style-keys.mjs `partKeyProblem`), so the Rust ports
 * (theme_editor/own_check, own_tokens, style_keys) are tested against them.
 *
 * The project is the conformance suite's `app` fixture with a theme `brand`
 * made by the editor. Each source is the editor's module with fields of the
 * author's own: token values that pass and that `set` refuses, in the
 * page's tokens, local tokens, surfaces, adaptation rules and parts; part
 * keys of every kind; typography and radius fields; themes the export
 * extends; values read from a file beside the theme; and sources that do
 * not parse, name another theme or lose the settings.
 *
 * The recording, theme_editor/testdata/own-source.json.gz, holds the theme's
 * files after `new`, each source with its answers, and each key's answer.
 *
 * Usage: node scripts/own-source-oracle.mjs [--conformance <suite dir>] [--scratch <dir>]
 */

import {execFileSync} from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import {fileURLToPath, pathToFileURL} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const crate = path.resolve(here, '..');
const arg = (name, dflt) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : dflt;
};
if (process.argv.includes('--help')) {
  console.log('usage: node scripts/own-source-oracle.mjs [--conformance <suite dir>] [--scratch <dir>]');
  process.exit(0);
}
const suite = path.resolve(arg('--conformance', path.join(crate, 'conformance')));
const scratchRoot = path.resolve(arg('--scratch', '/tmp/own-source-oracle'));
const out = path.join(crate, 'src', 'commands', 'experimental', 'theme_editor', 'testdata', 'own-source.json.gz');

const setup = await import(pathToFileURL(path.join(suite, 'setup.mjs')).href);
const cli = path.join(setup.REPO, 'packages', 'cli');
const cwd = path.join(scratchRoot, 'app');
fs.rmSync(scratchRoot, {recursive: true, force: true});
fs.mkdirSync(scratchRoot, {recursive: true});
execFileSync('cp', ['-a', path.join(setup.FIXTURES, 'app'), cwd]);
execFileSync(process.execPath, [path.join(cli, 'clients/cli/bin/astryx.mjs'), 'experimental', 'theme', 'editor', 'new', 'brand'], {cwd, stdio: 'ignore'});
const dir = path.join(cwd, 'themes', 'brand');
const files = Object.fromEntries(
  fs.readdirSync(dir, {recursive: true}).filter(f => fs.statSync(path.join(dir, f)).isFile()).sort().map(f => [f, fs.readFileSync(path.join(dir, f), 'utf8')]),
);

const imp = rel => import(pathToFileURL(path.join(cli, rel)).href);
const {themeSourceParseError, themeSourceProblem} = await imp('api/theme-edit/_settings.mjs');
const {editorOwnTokenRefusal} = await imp('api/theme-edit/_edit.mjs');
const {partKeyProblem} = await imp('api/theme/build/style-keys.mjs');
process.chdir(cwd);

const HEAD = `import {defineTheme} from '@astryxdesign/core/theme';
import {brandSettings} from './brand.settings';
`;
const theme = fields => `${HEAD}
export const brandTheme = defineTheme({
  extends: brandSettings,
  name: 'brand',
${fields}
});
`;

/** @type {Array<{name: string, source: string, beside?: Record<string, string>}>} */
const sources = [];
const add = (name, source, beside) => sources.push({name, source, ...(beside ? {beside} : {})});

// Token values in the page's tokens.
const TOKENS = ['--color-accent', '--radius-container', '--spacing-4', '--font-weight-bold', '--color-background-body', '--colr-accent', '--my-own', '--_private'];
const VALUES = [`'12px'`, `'banana'`, `'#7c3aed'`, `'var(--color-acent)'`, `'var(--nothing)'`, `'light-dark(#fff, #000)'`, '12', 'null', 'undefined', 'true', `['#fff', '#000']`, `['#fff']`, `['1', '2']`, `{a: 1}`, `''`, '0'];
for (const t of TOKENS) for (const v of VALUES) add(`token ${t} ${v}`, theme(`  tokens: {'${t}': ${v}},`));
add('not a token', theme(`  tokens: {color: 'red'},`));
add('tokens twice', theme(`  tokens: {'--color-accent': '#111'},\n  tokens: {'--radius-container': 'banana'},`));
add('spread tokens', theme(`  tokens: {...{'--radius-container': 'banana'}, '--spacing-4': '8px'},`));
add('computed key', theme(`  tokens: {['--radius-' + 'container']: 'banana'},`));
add('const tokens', `${HEAD}const mine = {'--radius-container': 'banana'};\nexport const brandTheme = defineTheme({extends: brandSettings, name: 'brand', tokens: mine});\n`);
add('local cycle', theme(`  localTokens: {'--a': 'var(--b)', '--b': 'var(--a)'},`));
add('local self', theme(`  localTokens: {'--a': 'var(--a)'},`));
add('local reads unknown', theme(`  localTokens: {'--a': 'var(--nope)'},`));
add('local part var', theme(`  localTokens: {'--button-height': '40px'},`));
add('token reads local', theme(`  localTokens: {'--mine': '12px'},\n  tokens: {'--radius-container': 'var(--mine)'},`));
add('token cycle', theme(`  tokens: {'--color-accent': 'var(--color-text-primary)', '--color-text-primary': 'var(--color-accent)'},`));
// Fields.
add('unknown field', theme(`  colr: 'red',`));
add('typo field', theme(`  tokns: {'--color-accent': 'red'},`));
for (const v of ['0', `'x'`, `{base: 4}`, `{base: 4, multiplier: 'x'}`, `{base: 4, multiplier: 1}`, `{base: 'big', multiplier: 1}`, 'false', `''`])
  add(`radius ${v}`, theme(`  radius: ${v},`));
// Surfaces and adaptation rules.
add('onDark bad', theme(`  onDark: {tokens: {'--color-text-primary': '12px'}},`));
add('onDark field', theme(`  onDark: {colr: 1},`));
add('onLight ok', theme(`  onLight: {tokens: {'--color-text-primary': '#111'}},`));
add('onDark part', theme(`  onDark: {components: {card: {base: {padding: 'banana'}}}},`));
add('rule bad', theme(`  adaptations: {rules: [{when: {pointer: 'coarse'}, value: {tokens: {'--spacing-4': 'banana'}}}]},`));
add('rule field', theme(`  adaptations: {rules: [{when: {pointr: 'coarse'}, value: {tokens: {'--spacing-4': '8px'}}}]},`));
// Parts.
const PART = [
  `card: {base: {padding: '12px'}}`, `card: {base: {padding: 'banana'}}`, `card: {base: {padding: 12}}`, `card: {base: {padding: 0}}`, `card: {base: {padding: 1 / 0}}`,
  `card: {base: {colr: 'red'}}`, `card: {base: {WebkitTransform: 'none'}}`, `card: {base: {webkitTransform: 'none'}}`, `card: {base: {'-webkit-foo': 'x'}}`,
  `card: {base: {':hovr': {color: 'red'}}}`, `card: {base: {':hover, :focus': {color: 'red'}}}`, `card: {base: {hover: {color: 'red'}}}`,
  `card: {base: {'::befor': {color: 'red'}}}`, `card: {base: {':is(::before)': {color: 'red'}}}`, `card: {base: {'::before::after': {color: 'red'}}}`,
  `card: {base: {':HOVER': {color: 'red'}}}`, `card: {base: {':hover(': {color: 'red'}}}`, `card: {base: {'@dark': {color: '12px'}}}`,
  `card: {base: {'@dark': {':hover': {color: 'red'}}}}`, `card: {base: {':hover': {':focus': {color: 'red'}}}}`, `card: {base: {box: {color: 'red'}}}`,
  `card: {base: {variant: {primary: {color: 'red'}}}}`, `card: {base: {'--card-bg': 'red'}}`, `card: {base: {'--Foo': '1px'}}`, `card: {base: {'--': '1px'}}`,
  `card: {base: {'': 'red'}}`, `card: {base: {color: 'var(--mine)'}}`, `card: {base: {fontFamily: 'Inter sans-serif'}}`, `card: {base: {font: 'bold 12px Inter sans-serif'}}`,
  `card: {base: {color: null}}`, `card: {base: {color: undefined}}`, `card: {base: {color: ['red', 'blue']}}`, `card: {base: {color: {a: 1}}}`,
  `'.astryx-card': {base: {color: 'red'}}`, `crd: {base: {color: 'red'}}`, `card: null`, `card: 'red'`, `card: {base: null}`, `card: {base: 'red'}`,
  `button: {base: {borderRadius: '2px'}}`, `button: {base: {'--button-height': 'banana'}}`, `button: {base: {'--button-hieght': '40px'}}`, `button: {'variant:primary': {color: '12px'}}`,
  `card: {base: {':nth-child(2n of .x)': {color: 'red'}}}`, `card: {base: {'::selection:hover': {color: 'red'}}}`, `card: {base: {'::before:hover': {color: 'red'}}}`,
  `card: {base: {"[data-x='a,b']": {color: 'red'}}}`, `card: {base: {':hover': {colr: 'red'}}}`, `card: {base: {'::placeholder': {color: 'red'}}}`,
];
for (const p of PART) add(`part ${p}`, theme(`  components: {${p}},`));
add('part reads local', theme(`  localTokens: {'--mine': 'banana'},\n  components: {card: {base: {padding: 'var(--mine)'}}},`));
// Typography.
const TYPO = [
  `{body: {family: 'Inter'}}`, `{body: {family: '"Lato"'}}`, `{body: {famly: 'Inter'}}`, `{scale: {base: 16}}`, `{scale: {base: 16, ratio: 1.2}}`, `{scale: {ratio: 9}}`,
  `{heading: {weight: 700}}`, `{heading: {weight: '700'}}`, `{heading: {weight: 'heavy'}}`, `{body: {weight: '500'}}`, `{body: {fallbacks: 'serif'}}`, `{heading: {fallbacks: 'serif'}}`,
  `'Inter'`, `[1]`, `{heading: {weights: {7: '700'}}, scale: {base: 16, ratio: 1.2}}`, `{heading: {weights: {'01': '600', 1: '700'}}, scale: {base: 16, ratio: 1.2}}`,
  `{code: {family: 'Lato,serif'}}`, `{body: 'Inter'}`, `{body: {family: 'Inter', fallbacks: 'banana sans'}}`, `{scale: {base: 16, ratio: 1.2}, body: {weight: 'heavy'}}`,
];
for (const t of TYPO) add(`typography ${t}`, theme(`  typography: ${t},`));
// The theme's shape.
add('as written', `${HEAD}
export const brandTheme = defineTheme({
  extends: brandSettings,
  name: 'brand',
});
`);
add('parse error', `${HEAD}export const brandTheme = defineTheme({;\n`);
add('parse error 2', `${HEAD}export const brandTheme = defineTheme({extends: brandSettings, name: 'brand', tokens: {'--a': }});\n`);
add('no import', `import {defineTheme} from '@astryxdesign/core/theme';\nexport const brandTheme = defineTheme({name: 'brand'});\n`);
add('no extends', `${HEAD}export const brandTheme = defineTheme({name: 'brand'});\n`);
add('other name', `${HEAD}export const brandTheme = defineTheme({extends: brandSettings, name: 'other'});\n`);
add('two exports', `${HEAD}export const a = defineTheme({extends: brandSettings, name: 'other'});\nexport const brandTheme = defineTheme({extends: brandSettings, name: 'brand'});\n`);
add('replaced tokens', `${HEAD}const t = defineTheme({extends: brandSettings, name: 'brand'});\nexport const brandTheme = {...t, tokens: {'--color-accent': '#111'}};\n`);
add('chain', `${HEAD}const mid = defineTheme({extends: brandSettings, name: 'mid', tokens: {'--radius-container': 'banana'}});\nexport const brandTheme = defineTheme({extends: mid, name: 'brand'});\n`);
add('chain part', `${HEAD}const mid = defineTheme({extends: brandSettings, name: 'mid', components: {card: {base: {padding: 'banana'}}}});\nexport const brandTheme = defineTheme({extends: mid, name: 'brand'});\n`);
add('beside tokens', `${HEAD}import {mine} from './mine';\nexport const brandTheme = defineTheme({extends: brandSettings, name: 'brand', tokens: mine});\n`, {'mine.ts': `export const mine = {\n  '--radius-container': 'banana',\n};\n`});
add('beside part', `${HEAD}import {parts} from './parts';\nexport const brandTheme = defineTheme({extends: brandSettings, name: 'brand', components: parts});\n`, {'parts.ts': `export const parts = {\n  card: {base: {padding: 'banana'}},\n};\n`});
add('beside chain', `${HEAD}import {mid} from './mid';\nexport const brandTheme = defineTheme({extends: mid, name: 'brand'});\n`, {'mid.ts': `import {defineTheme} from '@astryxdesign/core/theme';\nimport {brandSettings} from './brand.settings';\nexport const mid = defineTheme({\n  extends: brandSettings,\n  name: 'mid',\n  tokens: {'--radius-container': 'banana'},\n});\n`});
add('many', theme(`  tokens: {'--radius-container': 'banana', '--spacing-4': 'red', '--color-accent': '12px', '--font-weight-bold': 'heavy'},`));

const entries = [];
const err = e => (e ? {message: String(e.message), suggestions: e.suggestions ?? [], code: e.code ?? null} : null);
for (const s of sources) {
  for (const f of fs.readdirSync(dir)) if (!(f in files) && fs.statSync(path.join(dir, f)).isFile()) fs.rmSync(path.join(dir, f));
  fs.writeFileSync(path.join(dir, 'brand.theme.ts'), s.source);
  for (const [f, text] of Object.entries(s.beside ?? {})) fs.writeFileSync(path.join(dir, f), text);
  const parse = themeSourceParseError(cwd, 'brand');
  const problem = parse ? null : await themeSourceProblem(cwd, 'brand');
  const refusal = parse || problem ? null : err(await editorOwnTokenRefusal(cwd, 'brand'));
  entries.push({...s, parse, problem, refusal});
}

// The part style keys, by the block they are in.
const KEYS = [':hover', ':hovr', ':hover, :focus', ':hover(', ':is(::before)', '::before::after', ':HOVER', ':Active:hover', '::befor', '::before', '::selection:hover', '::before:hover',
  ':nth-child(2n of .x)', ":not('a)", ':hover /* x', '::part(x):hover', '::highlight(x):hover', ':hover,', ', :hover', ':h\\over', '::-webkit-scrollbar', ':-moz-focusring',
  '@light', '@dark', '@media (hover: hover)', 'variant', 'variants', 'selectors', '--x', '--Foo', '--', '', ' ', 'color', 'Color', 'webkitTransform', 'WebkitTransform', '-webkit-', 'msOverflowStyle', 'BACKGROUND',
  ':where(:hover, ::after)', ':has(> img)', '::file-selector-button:hover', '::scroll-marker:target-current', '::search-text:current', ':focus-visble'];
const VALS = [{color: 'red'}, 'red', {primary: {color: 'red'}, ghost: {color: 'blue'}}, {variant: {primary: {color: 'red'}}}, {}];
const keys = [];
for (const key of KEYS) for (const kind of ['style', 'mode', 'pseudo']) for (const value of VALS) keys.push({key, kind, value, answer: partKeyProblem(key, value, kind)});

fs.mkdirSync(path.dirname(out), {recursive: true});
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify({fixture: 'app', files, entries, keys})));
console.log(`wrote ${path.relative(process.cwd(), out)}: ${entries.length} sources (${entries.filter(e => e.parse || e.problem || e.refusal).length} refused), ${keys.length} keys`);

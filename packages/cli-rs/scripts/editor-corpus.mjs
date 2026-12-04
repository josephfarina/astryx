// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only: the corpus the theme editor's oracles record from
 * (compile-theme-oracle.mjs, missed-oracle.mjs). It copies the conformance
 * suite's `large` fixture (Core, every first-party theme), with the icon
 * package the bases import added so each base loads, and makes the settings
 * with the editor's own check (checkSetting), from words: every dial with
 * every rung and edge values, on the whole theme and on parts; every Core
 * token with values of its type, per mode and on parts; CSS properties on
 * every part, with its variants, states and modes; plus saved settings the
 * check would refuse. The themes: each setting alone, the dials on every
 * base, and seeded random themes of several settings in each mode on each
 * base, some with a theme source of their own beside them, and some with
 * radii kept from an earlier build. A seeded PRNG keeps it the same on
 * every run.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import {createHash} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {pathToFileURL} from 'node:url';

/**
 * @param {{suite: string, scratchRoot: string}} opts
 */
export async function corpus({suite, scratchRoot}) {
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

  return {setup, cli, sha, cwd, imp, ctx, C, targets, LIKES, rand, pick, sample, empty, pool, words, refused, themes, prevCwd, baseResolved, compileTheme, themeFiles};
}

// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only: records what the JS CLI's palette code answers for a
 * fixed corpus, so the Rust port is tested against it. Two recordings:
 *
 * - src/commands/theme_build/palette/testdata/palette-oracle.jsonl.zz: the
 *   generator (`generateTonalPalette`) and the look's seeds
 *   (`lookSeeds`, `statusSeeds`, `tintStops`, `isLookFamily`,
 *   `cvdClashes`).
 * - src/commands/experimental/theme_editor/testdata/palette-oracle.jsonl.zz:
 *   the theme editor's palette (`_palette.mjs`): `paletteMapping` with its
 *   notes, `syncPalette` step by step with every file it writes, the stops
 *   module (`paletteRefsSource`), `keepShades` (`_settings.mjs`), and the
 *   small readers (`lookCollapsed`, `paletteDialOf`, `mappingRows`,
 *   `derivedStatusWords`, `paletteMadeFromKey`, `paletteColorKey`).
 *
 * Each line is `{"f": name, "in": [...], "out": value}` or `{"f", "in",
 * "err": {...}}` for a refusal. The corpus comes from a seeded generator,
 * so a run writes the same files. The base themes are the ones Core and
 * the official themes resolve, read from a project that installs them.
 * Files are raw DEFLATE (crate::zlib::inflate_raw reads them). To keep
 * them small, a value whose JSON is longer than SHRINK characters is kept as
 * `{"sha256", "length"}` of that JSON, which the test compares with the
 * hash of its own; `--full <dir>` also writes every value whole there, to
 * read a difference.
 *
 * Usage: node scripts/palette-oracle.mjs --project <dir with Core and themes>
 *          [--cli <packages/cli with node_modules>] [--full <dir>]
 */

import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import {createHash} from 'node:crypto';
import {fileURLToPath, pathToFileURL} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const crate = path.resolve(here, '..');
const arg = name => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : null;
};
const cliRoot = path.resolve(arg('--cli') ?? path.join(crate, '..', 'cli'));
const projectDir = arg('--project');
if (!projectDir) throw new Error('--project <dir> is required');
const load = rel => import(pathToFileURL(path.join(cliRoot, rel)).href);

const generator = await load('api/theme/palette/generate/generator.mjs');
const look = await load('api/theme/palette/generate/derive-look.mjs');
const pal = await load('api/theme-edit/_palette.mjs');
const project = await load('api/theme-edit/_project.mjs');

// --- seeded draws ---------------------------------------------------------
let state = 0x5eed2029;
const rand = () => {
  state |= 0;
  state = (state + 0x6d2b79f5) | 0;
  let t = Math.imul(state ^ (state >>> 15), 1 | state);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const below = n => Math.floor(rand() * n);
const pick = list => list[below(list.length)];
const chance = p => rand() < p;
const hex2 = n => n.toString(16).padStart(2, '0');
const randomHex = () => `#${hex2(below(256))}${hex2(below(256))}${hex2(below(256))}`;

const EDGE = [
  '#000000', '#ffffff', '#808080', '#7f7f7f', '#ff0000', '#00ff00', '#0000ff',
  '#ffff00', '#00ffff', '#ff00ff', '#7a7f86', '#64748b', '#78716c', '#fefefe',
  '#f5f0e6', '#050505', '#0b1020', '#facc15', '#1877f2', '#0074e2', '#d62830',
  '#358a3a', '#f8c723', '#980fb2', '#b10e69', '#0c7365', '#eab308', '#22c55e',
  '#ef4444', '#3b82f6', '#a855f7', '#ec4899', '#14b8a6', '#f97316', '#111827',
  '#e5e7eb', '#9ca3af', '#4b5563', '#fde68a', '#1e3a8a', '#065f46', '#7c2d12',
  '#c0ffee', '#bada55', '#123456', '#abcdef', '#010101', '#fdfdfd', '#808081',
];
const seed = () => (chance(0.35) ? pick(EDGE) : randomHex());
/** A color dial value as a person types one: hex forms, CSS functions, names. */
const dialValue = () => {
  const s = seed();
  return pick([
    () => s,
    () => s,
    () => s.toUpperCase(),
    () => `#${s[1]}${s[3]}${s[5]}`,
    () => `rgb(${parseInt(s.slice(1, 3), 16)} ${parseInt(s.slice(3, 5), 16)} ${parseInt(s.slice(5), 16)})`,
    () => `oklch(${(0.3 + rand() * 0.6).toFixed(3)} ${(rand() * 0.3).toFixed(3)} ${below(360)})`,
    () => pick(['rebeccapurple', 'teal', 'tomato', 'slategray', 'gold', 'white', 'black']),
    () => 'color(display-p3 1 0 0)',
    () => 'oklch(0.7 0.4 150)',
    () => `${s}80`,
    () => 'var(--brand)',
  ])();
};

// --- recording ------------------------------------------------------------
const SHRINK = 2000;
const fullDir = arg('--full');
let shrinking = true;
const plain = v => JSON.parse(JSON.stringify(v ?? null));
/** A value as kept: whole, or the hash of its JSON when long. */
const shrink = v => {
  const text = JSON.stringify(v ?? null);
  return !shrinking || text.length <= SHRINK
    ? JSON.parse(text)
    : {sha256: createHash('sha256').update(text).digest('hex'), length: text.length};
};
const errOf = e => ({
  message: String(e?.message ?? e),
  ...(e?.code ? {code: e.code} : {}),
  ...(Array.isArray(e?.suggestions) ? {suggestions: plain(e.suggestions)} : {}),
});
const lines = {pure: [], editor: []};
const full = {pure: [], editor: []};
/** One line: `out` shrunk in the kept file, whole in the full one. */
const push = (file, line, shrinkOut = v => shrink(v)) => {
  full[file].push(JSON.stringify(line));
  lines[file].push(JSON.stringify('out' in line ? {...line, out: shrinkOut(line.out)} : line));
};
const record = (file, f, input, run) => {
  let line;
  try {
    line = {f, in: plain(input), out: plain(run())};
  } catch (e) {
    line = {f, in: plain(input), err: errOf(e)};
  }
  push(file, line);
};

// --- the generator ----------------------------------------------------------
const STOPS = [
  undefined,
  generator.COMPACT_11_STOPS,
  [0, 12.5, 25, 37.5, 50, 62.5, 75, 87.5, 100],
  [0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 65, 70, 75, 80, 85, 90, 95, 100],
  [0, 10, 20, 25, 30, 40, 50, 60, 70, 75, 80, 90, 100],
];
const anchorFor = (stops, mode) => {
  const inner = (stops ?? generator.DEFAULT_21_STOPS).filter(s => s > 0 && s < 100);
  const policy = pick(['exact', 'exact', 'bounded', 'flexible']);
  return {
    mode,
    stop: pick(inner),
    color: seed(),
    policy,
    ...(policy === 'bounded' ? {maxDeltaE: pick([0, 1, 2.5, 5, 12])} : {}),
  };
};
const genConfig = () => {
  const stops = pick(STOPS);
  const modeStrategy = pick([undefined, 'light-only', 'dark-only', 'light-and-dark', 'light-and-dark']);
  const modes = modeStrategy === 'light-only' ? ['light'] : modeStrategy === 'dark-only' ? ['dark'] : ['light', 'dark'];
  const ids = ['accent', 'neutral', 'success', 'warning', 'danger', 'info', 'red', 'blue'];
  const n = 1 + below(4);
  const families = [];
  for (let i = 0; i < n; i++) {
    const id = ids[(i + below(3)) % ids.length];
    if (families.some(f => f.id === id)) continue;
    const kind = pick([undefined, undefined, 'chromatic', 'neutral']);
    const anchors = [];
    for (const m of modes)
      if (chance(0.4)) {
        const a = anchorFor(stops, m);
        if (!anchors.some(x => x.mode === a.mode && x.stop === a.stop)) anchors.push(a);
      }
    families.push({
      id,
      ...(chance(0.3) ? {name: id.toUpperCase()} : {}),
      seed: chance(0.1) ? seed().toUpperCase() : seed(),
      ...(kind ? {kind} : {}),
      ...(anchors.length ? {anchors} : {}),
    });
  }
  const taper =
    chance(0.15) && modes.includes('dark')
      ? {
          edgeMultiplier: pick([0, 0.4, 0.75, 1]),
          throughStop: 20,
          recoverAtStop: 50,
          ...(chance(0.5) && families.some(f => f.kind !== 'neutral')
            ? {familyMultipliers: {[families.find(f => f.kind !== 'neutral').id]: 0.5}}
            : {}),
        }
      : undefined;
  return {
    ...(chance(0.7) ? {recipe: pick(generator.PALETTE_RECIPES)} : {}),
    ...(chance(0.7) ? {vibrancy: pick([0, 12, 25, 40, 50, 63, 88, 100, 37.5])} : {}),
    ...(chance(0.3) ? {neutralProfile: pick(['neutral-v1', 'warm-v1', 'cool-v1', 'custom'])} : {}),
    ...(modeStrategy ? {modeStrategy} : {}),
    ...(taper && (!stops || stops.includes(20)) ? {darkChromaTaper: taper} : {}),
    ...(stops ? {stops} : {}),
    families,
  };
};
for (let i = 0; i < 500; i++) {
  const config = genConfig();
  record('pure', 'generateTonalPalette', [config], () => generator.generateTonalPalette(config));
}
const BAD = [
  null,
  [],
  {},
  {families: []},
  {families: [{id: 'a', seed: '#123456'}], recipe: 'astryx-oklch-v9'},
  {families: [{id: 'a', seed: '#123456'}], recipe: 'nope'},
  {families: [{id: 'a', seed: '#123456'}], recipe: 2},
  {families: [{id: 'a', seed: '#123456'}], modeStrategy: 'both'},
  {families: [{id: 'a', seed: '#123456'}], stops: [0, 50, 50, 100]},
  {families: [{id: 'a', seed: '#123456'}], stops: [0, 101]},
  {families: [{id: 'a', seed: '#123456'}], stops: 'x'},
  {families: [{id: 'A', seed: '#123456'}]},
  {families: [{id: 'black', seed: '#123456'}]},
  {families: [{id: 'a', seed: '#123456'}, {id: 'a', seed: '#654321'}]},
  {families: [{id: 'a', seed: 'red'}]},
  {families: [{id: 'a', seed: '#123456', kind: 'gray'}]},
  {families: [{id: 'a', seed: '#123456', anchors: {}}]},
  {families: [{id: 'a', seed: '#123456', anchors: [{mode: 'dim', stop: 50, color: '#000', policy: 'exact'}]}]},
  {modeStrategy: 'light-only', families: [{id: 'a', seed: '#123456', anchors: [{mode: 'dark', stop: 50, color: '#000', policy: 'exact'}]}]},
  {families: [{id: 'a', seed: '#123456', anchors: [{mode: 'light', stop: 52, color: '#000', policy: 'exact'}]}]},
  {families: [{id: 'a', seed: '#123456', anchors: [{mode: 'light', stop: 50, color: '#000', policy: 'loose'}]}]},
  {families: [{id: 'a', seed: '#123456', anchors: [{mode: 'light', stop: 50, color: '#000', policy: 'bounded'}]}]},
  {families: [{id: 'a', seed: '#123456', anchors: [{mode: 'light', stop: 50, color: '#000', policy: 'exact', maxDeltaE: 2}]}]},
  {families: [{id: 'a', seed: '#123456', anchors: [{mode: 'light', stop: 0, color: '#111', policy: 'exact'}]}]},
  {families: [{id: 'a', seed: '#123456', anchors: [{mode: 'light', stop: 100, color: '#fff', policy: 'exact'}]}]},
  {families: [{id: 'a', seed: '#123456', anchors: [{mode: 'light', stop: 20, color: '#ffffff', policy: 'exact'}, {mode: 'light', stop: 80, color: '#000000', policy: 'exact'}]}]},
  {families: [{id: 'a', seed: '#123456', anchors: [{mode: 'light', stop: 50, color: '#111', policy: 'exact'}, {mode: 'light', stop: 50, color: '#222', policy: 'exact'}]}]},
  {families: [{id: 'a', seed: '#123456'}], neutralProfile: 'gray'},
  {families: [{id: 'a', seed: '#123456'}], vibrancy: 101},
  {families: [{id: 'a', seed: '#123456'}], vibrancy: '50'},
  {families: [{id: 'a', seed: '#123456'}], darkChromaTaper: 3},
  {families: [{id: 'a', seed: '#123456'}], darkChromaTaper: {edgeMultiplier: 0.5, throughStop: 20, recoverAtStop: 50, extra: 1}},
  {families: [{id: 'a', seed: '#123456'}], darkChromaTaper: {edgeMultiplier: 2, throughStop: 20, recoverAtStop: 50}},
  {families: [{id: 'a', seed: '#123456'}], darkChromaTaper: {edgeMultiplier: 0.5, throughStop: 22, recoverAtStop: 50}},
  {families: [{id: 'a', seed: '#123456'}], darkChromaTaper: {edgeMultiplier: 0.5, throughStop: 50, recoverAtStop: 20}},
  {families: [{id: 'a', seed: '#123456'}], darkChromaTaper: {edgeMultiplier: 0.5, throughStop: 20, recoverAtStop: 50, familyMultipliers: []}},
  {families: [{id: 'a', seed: '#123456'}], darkChromaTaper: {edgeMultiplier: 0.5, throughStop: 20, recoverAtStop: 50, familyMultipliers: {b: 1}}},
  {families: [{id: 'a', seed: '#123456', kind: 'neutral'}], darkChromaTaper: {edgeMultiplier: 0.5, throughStop: 20, recoverAtStop: 50, familyMultipliers: {a: 1}}},
  {families: [{id: 'a', seed: '#123456'}], darkChromaTaper: {edgeMultiplier: 0.5, throughStop: 20, recoverAtStop: 50, familyMultipliers: {a: 'x'}}},
];
for (const config of BAD)
  record('pure', 'generateTonalPalette', [config], () => generator.generateTonalPalette(config));

// --- the look's seeds ------------------------------------------------------
for (let i = 0; i < 150; i++) {
  const accent = chance(0.1) ? null : seed();
  const neutral = chance(0.4) ? null : seed();
  record('pure', 'lookSeeds', [accent, neutral], () => look.lookSeeds(accent, neutral));
  record('pure', 'tintStops', [accent], () => look.tintStops(accent));
  const base = {};
  for (const id of ['info', 'success', 'warning', 'danger']) if (chance(0.7)) base[id] = seed();
  record('pure', 'statusSeeds', [base, accent], () => look.statusSeeds(base, accent));
  const fills = {};
  for (const id of ['info', 'success', 'warning', 'error']) if (chance(0.8)) fills[id] = chance(0.05) ? 'red' : seed();
  record('pure', 'cvdClashes', [fills], () => look.cvdClashes(fills));
}
const seeds = look.lookSeeds('#1877f2', '#64748b');
for (const [id, s] of Object.entries({...look.HUE_SEEDS, ...seeds})) {
  for (const f of [
    {id, name: id, seed: s},
    {id, seed: s},
    {id, name: id, seed: s, kind: 'chromatic'},
    {id, name: id, seed: seed()},
    {id, name: id, seed: 'red'},
    {id: 'accent', name: 'Accent', seed: s},
  ])
    record('pure', 'isLookFamily', [f], () => look.isLookFamily(f));
}

// --- the editor's palette ------------------------------------------------
const proj = await project.openProject(projectDir);
const tokenDefaults = proj.core.tokenDefaults;
const BASES = {'': await project.baseResolved(proj, undefined)};
for (const like of ['neutral', 'gothic', 'butter', 'matcha', 'chocolate'])
  try {
    BASES[like] = await project.baseResolved(proj, like);
  } catch {
    // Not installed in this project.
  }
push('editor', {f: 'bases', out: plain(BASES)}, v => v);
push('editor', {f: 'tokenDefaults', out: plain(tokenDefaults)}, v => v);

/** The tokens a theme's own source sets, as the case gives them. */
let OWN = {};
pal.setOwnTokenReader(() => OWN);

const DIALS = ['accent', 'neutral', 'success', 'warning', 'danger', 'info'];
const TOKENS = [
  '--color-accent', '--color-success', '--color-error', '--color-warning', '--color-info',
  '--color-background-surface', '--color-background-body', '--color-text-secondary',
  '--color-on-accent', '--color-accent-muted', '--color-text-accent', '--color-syntax-background',
  '--color-background-blue', '--color-data-categorical-blue', '--color-success-muted',
  '--color-background-card', '--color-overlay-hover',
];
const tokenValue = () =>
  pick([
    () => seed(),
    () => seed(),
    () => `${seed()}${pick(['80', 'cc', '33'])}`,
    () => `light-dark(${seed()}, ${seed()})`,
    () => `var(${pick(TOKENS)})`,
    () => `var(--nope, ${seed()})`,
    () => `color-mix(in oklab, ${seed()} 50%, var(--color-accent))`,
    () => 'color-mix(in srgb, red 30%, blue)',
    () => 'transparent',
    () => 'currentColor',
    () => `rgb(0 0 0 / 0.1)`,
  ])();
const settingsCase = () => {
  const settings = [];
  const n = below(5);
  const order = [...DIALS].sort(() => rand() - 0.5);
  for (let i = 0; i < n; i++) settings.push({thing: order[i], value: dialValue(), source: 'dial'});
  if (chance(0.3)) settings.push({thing: 'vibrancy', value: String(pick([0, 20, 50, 75, 100])), source: 'dial'});
  if (chance(0.05)) settings.push({thing: 'vibrancy', value: 'high', source: 'dial'});
  const t = below(4);
  for (let i = 0; i < t; i++)
    settings.push({
      thing: pick(TOKENS),
      value: tokenValue(),
      source: 'token',
      ...(chance(0.25) ? {mode: pick(['light', 'dark'])} : {}),
    });
  if (chance(0.15)) settings.push({thing: 'accent', value: seed(), source: 'dial', on: 'button'});
  if (chance(0.1)) settings.push({thing: '--color-accent', value: seed(), source: 'token', on: 'card'});
  if (chance(0.1)) settings.push({thing: 'corners', value: 'pill', source: 'dial'});
  return settings;
};
const modeOf = () => pick(['both', 'both', 'both', 'light-only', 'dark-only']);
const ownCase = () => {
  const own = {};
  if (chance(0.15)) own[pick(['--color-accent', '--color-success', '--color-info'])] = chance(0.5) ? seed() : `light-dark(${seed()}, ${seed()})`;
  if (chance(0.05)) own['--color-background-surface'] = seed();
  if (chance(0.05)) own['--color-text-secondary'] = seed();
  return own;
};

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'palette-oracle-'));
let dirN = 0;
const freshDir = () => {
  const d = path.join(tmp, `p${dirN++}`);
  fs.mkdirSync(path.join(d, 'themes', 'x'), {recursive: true});
  return d;
};
/** Every file under a theme folder, by path from the project. */
const filesOf = dir => {
  const out = {};
  const walk = rel => {
    const abs = path.join(dir, rel);
    for (const n of fs.readdirSync(abs).sort()) {
      const r = path.posix.join(rel, n);
      const st = fs.lstatSync(path.join(dir, r));
      if (st.isDirectory()) walk(r);
      else out[r] = fs.readFileSync(path.join(dir, r), 'utf8');
    }
  };
  if (fs.existsSync(path.join(dir, 'themes'))) walk('themes');
  return out;
};
const writeFiles = (dir, files) => {
  for (const [rel, text] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(dir, rel)), {recursive: true});
    fs.writeFileSync(path.join(dir, rel), text);
  }
};
/** A hand-written palette.config.json, or a damaged one. */
const handConfig = () => {
  const fams = [];
  for (const id of DIALS.slice(0, below(4)))
    fams.push({
      id,
      ...(chance(0.3) ? {name: `My ${id}`} : {}),
      seed: seed(),
      ...(chance(0.2) ? {kind: pick(['neutral', 'chromatic'])} : {}),
      ...(chance(0.3) ? {anchors: [{mode: pick(['light', 'dark']), stop: pick([20, 40, 60, 80]), color: seed(), policy: 'exact'}]} : {}),
      ...(chance(0.1) ? {note: 'mine'} : {}),
    });
  if (chance(0.3)) fams.push({id: 'brand', seed: seed()});
  if (chance(0.15)) fams.push({id: 'red', name: 'Red', seed: look.HUE_SEEDS.red});
  const config = {
    ...(chance(0.5) ? {recipe: pick(['astryx-oklch-v1', 'astryx-oklch-v2'])} : {}),
    ...(chance(0.3) ? {vibrancy: pick([30, 70])} : {}),
    ...(chance(0.2) ? {neutralProfile: 'warm-v1'} : {}),
    ...(chance(0.2) ? {modeStrategy: pick(['light-only', 'dark-only', 'light-and-dark'])} : {}),
    ...(chance(0.1) ? {stops: pick([generator.COMPACT_11_STOPS, [0, 50, 100], [0, 10, 20, 30, 40, 50, 100], ['a', 0, 100], [0, 12.5, 25, 37.5, 50, 62.5, 75, 87.5, 100]])} : {}),
    ...(chance(0.1) ? {comment: 'kept'} : {}),
    ...(chance(0.05) ? {families: 'none'} : {families: fams}),
  };
  return chance(0.08) ? '{"families": [' : `${JSON.stringify(config, null, 2)}\n`;
};

// paletteMapping, with the notes each dial gives.
for (let i = 0; i < 260; i++) {
  const like = pick(Object.keys(BASES));
  const data = {name: 'x', mode: modeOf(), settings: settingsCase()};
  OWN = ownCase();
  const files = {};
  if (chance(0.2)) files['themes/x/palette.config.json'] = handConfig();
  if (chance(0.15))
    files['themes/x/x.settings.json'] = `${JSON.stringify({name: 'x', mode: modeOf(), settings: settingsCase()}, null, 2)}\n`;
  const dir = freshDir();
  writeFiles(dir, files);
  const input = {like, data, own: OWN, files};
  let made = null;
  record('editor', 'paletteMapping', [input], () => {
    made = pal.paletteMapping(dir, 'x', data, BASES[like], tokenDefaults);
    return made;
  });
  if (made) {
    const modes = pal.modesOf(data);
    const runs = chance(0.5);
    const notes = {};
    for (const dial of DIALS)
      notes[dial] = {
        notes: pal.paletteNotes(made, dial, 'x', modes, runs),
        failures: pal.paletteFailures(made, dial, modes),
      };
    push('editor', {f: 'paletteNotes', in: [i, runs], out: plain({notes, failed: [...pal.paletteFailedKeys(made)]})}, v => ({
      notes: Object.fromEntries(Object.entries(v.notes).map(([d, n]) => [d, shrink(n)])),
      failed: shrink(v.failed),
    }));
  }
}

// syncPalette, step by step, with the settings file each step saves and
// the hand edits between steps.
/** A hand edit between steps; gives the file it wrote, by path. */
const handEdit = dir => {
  const f = pal.paletteFiles('x');
  const wrote = rel => ({[rel]: fs.readFileSync(path.join(dir, rel), 'utf8')});
  const op = below(7);
  if (op === 0 && fs.existsSync(path.join(dir, f.config))) {
    const c = JSON.parse(fs.readFileSync(path.join(dir, f.config), 'utf8'));
    if (chance(0.5)) c.vibrancy = 77;
    if (chance(0.5) && Array.isArray(c.families) && c.families[0]) c.families[0].seed = seed();
    if (chance(0.3)) c.extra = true;
    fs.writeFileSync(path.join(dir, f.config), `${JSON.stringify(c, null, 2)}\n`);
    return wrote(f.config);
  }
  if (op === 1 && fs.existsSync(path.join(dir, f.palette))) {
    const t = fs.readFileSync(path.join(dir, f.palette), 'utf8');
    fs.writeFileSync(path.join(dir, f.palette), chance(0.5) ? t.replace(/#[0-9a-f]{6}/, '#123456') : t.replace(/;\n/g, '\n'));
    return wrote(f.palette);
  }
  if (op === 2) {
    fs.writeFileSync(path.join(dir, f.config), '{not json');
    return wrote(f.config);
  }
  // A palette a newer CLI made (its recipe), or one no CLI makes.
  if ((op === 3 || op === 4) && fs.existsSync(path.join(dir, f.config))) {
    let c;
    try {
      c = JSON.parse(fs.readFileSync(path.join(dir, f.config), 'utf8'));
    } catch {
      return null;
    }
    c.recipe = op === 3 || chance(0.5) ? 'astryx-oklch-v3' : 'nope';
    fs.writeFileSync(path.join(dir, f.config), `${JSON.stringify(c, null, 2)}\n`);
    return wrote(f.config);
  }
  return null;
};
for (let i = 0; i < 110; i++) {
  const like = pick(Object.keys(BASES));
  const dir = freshDir();
  OWN = chance(0.8) ? {} : ownCase();
  const steps = [];
  let mode = modeOf();
  let settings = settingsCase();
  let palette;
  for (let s = 0; s < 4; s++) {
    if (s > 0) {
      const r = below(4);
      if (r === 0) settings = settingsCase();
      else if (r === 1) settings = [...settings, {thing: pick(DIALS), value: dialValue(), source: 'dial'}];
      else if (r === 2) settings = settings.slice(0, -1);
      else mode = modeOf();
    }
    const edit = s > 0 && chance(0.45) ? handEdit(dir) : null;
    const data = {name: 'x', mode, settings: plain(settings), ...(palette ? {palette} : {})};
    const before = plain(data);
    const step = {data: before, edit};
    try {
      step.notes = pal.syncPalette(dir, 'x', data, BASES[like]);
      step.palette = data.palette ?? null;
      palette = data.palette;
      fs.writeFileSync(
        path.join(dir, 'themes', 'x', 'x.settings.json'),
        `${JSON.stringify({name: 'x', mode, settings, ...(palette ? {palette} : {})}, null, 2)}\n`,
      );
    } catch (e) {
      step.err = errOf(e);
    }
    step.files = filesOf(dir);
    try {
      step.kept = pal.paletteKeptAsSaved(dir, 'x', data, BASES[like]);
    } catch (e) {
      step.kept = errOf(e);
    }
    steps.push(step);
  }
  const files = fs2 => fs2 && Object.fromEntries(Object.entries(fs2).map(([k, t]) => [k, shrink(t)]));
  const inputs = steps.map(st => ({data: st.data, edit: st.edit}));
  push('editor', {f: 'syncPalette', in: [{like, own: OWN, steps: inputs}], out: plain(steps)}, v =>
    v.map(step => ({...step, files: files(step.files)})),
  );
}

// keepShades (not exported: read from its module source, which it depends on alone).
const settingsSource = fs.readFileSync(path.join(cliRoot, 'api/theme-edit/_settings.mjs'), 'utf8');
const start = settingsSource.indexOf('function keepShades(');
let depth = 0;
let end = settingsSource.indexOf('{', start);
for (; end < settingsSource.length; end++) {
  if (settingsSource[end] === '{') depth++;
  if (settingsSource[end] === '}' && --depth === 0) break;
}
const keepShades = new Function(`return (${settingsSource.slice(start, end + 1)})`)();
for (let i = 0; i < 80; i++) {
  const like = pick(Object.keys(BASES));
  const data = {name: 'x', mode: 'both', settings: [{thing: 'accent', value: seed(), source: 'dial'}, ...(chance(0.5) ? [{thing: 'neutral', value: seed(), source: 'dial'}] : [])]};
  OWN = {};
  const made = pal.paletteMapping(freshDir(), 'x', data, BASES[like], tokenDefaults);
  if (chance(0.2)) made.stored = true;
  const kept = {};
  for (const [k, v] of Object.entries(made.tokens)) {
    if (!chance(0.5)) continue;
    const half = h => {
      const r = pick([
        () => ({family: 'mapped', stop: 0}),
        () => ({family: h.family ?? v.family, stop: h.stop, ...(h.alpha ? {alpha: h.alpha} : {})}),
        () => ({family: v.family, stop: pick([5, 12.5, 50, 95])}),
        () => ({family: 'literal', stop: 0, color: seed()}),
        () => ({family: 'literal', stop: 0, base: true}),
        () => ({family: pick(['white', 'black']), stop: 0}),
        () => ({family: 'nosuch', stop: 50}),
      ])();
      return r;
    };
    kept[k] = {light: half(v.light), dark: half(v.dark)};
  }
  if (chance(0.3)) kept['--color-made-up'] = {light: {family: 'accent', stop: 50}, dark: {family: 'literal', stop: 0, color: '#123456'}};
  if (chance(0.5)) kept['lifted parts'] = {light: {family: 'mapped', stop: 0}, dark: {family: 'mapped', stop: 0}};
  record('editor', 'keepShades', [{data, stored: Boolean(made.stored), kept, like}], () => keepShades(made, kept, BASES[like]));
}

// The stops module a settings source reads.
for (let i = 0; i < 40; i++) {
  let candidate = null;
  while (!candidate)
    try {
      candidate = generator.generateTonalPalette(genConfig());
    } catch {
      // A config the generator refuses: draw another.
    }
  const fams = Object.keys(candidate.palette);
  const reads = [];
  for (let k = 0; k < below(8); k++) {
    const fam = pick([...fams, 'gone', 'my-brand']);
    const stop = pick([...candidate.stops, 12.5, 3]);
    reads.push(
      chance(0.7)
        ? `palette.${fam.replace(/-/g, '_')}.${pick(['light', 'dark'])}[${stop}]`
        : `palette["${fam}"].${pick(['light', 'dark'])}[${stop}]`,
    );
  }
  if (chance(0.3)) reads.push('palette.black');
  if (chance(0.3)) reads.push('palette.white');
  const source = `export const s = {a: ${reads.join(', b: ')}};\n`;
  const slug = pick(['x', 'my-theme', 'a--b', 'theme-2x']);
  record('editor', 'paletteRefsSource', [slug, candidate, source], () => pal.paletteRefsSource(slug, candidate, source));
}

// The small readers.
for (const dial of [...DIALS, 'other']) record('editor', 'mappingRows', [dial], () => pal.mappingRows(dial));
for (const token of [...pal.PALETTE_TOKENS, '--color-text-primary', '--nope'])
  record('editor', 'paletteDialOf', [token], () => pal.paletteDialOf(token));
for (let i = 0; i < 60; i++) {
  const settings = settingsCase();
  if (chance(0.3)) settings.push({thing: '--color-accent', value: seed(), source: 'token', ...(chance(0.5) ? {mode: 'dark'} : {})});
  const d = {name: 'x', mode: modeOf(), like: chance(0.5) ? 'neutral' : null, settings};
  record('editor', 'derivedStatusWords', [d], () => pal.derivedStatusWords(d));
  record('editor', 'paletteMadeFromKey', [d], () => pal.paletteMadeFromKey(d));
  record('editor', 'paletteColorKey', [d], () => pal.paletteColorKey(d));
  const ls = [
    '--color-background-blue (light): #a -> #b',
    '--color-data-categorical-red (dark): #a -> #b',
    '--color-syntax-keyword: x',
    '--color-overlay (light): a',
    '--color-success-muted (dark): a',
    '--color-on-error: a',
    'corners: pill',
    '--color-text-gray (light): a',
  ].filter(() => chance(0.6));
  const words = pal.derivedStatusWords(d);
  const exact = pal.exactTokens(d);
  record('editor', 'lookCollapsed', [ls, words, exact], () => pal.lookCollapsed(ls, words, exact));
}

fs.rmSync(tmp, {recursive: true, force: true});
const write = (rel, list) => {
  const file = path.join(crate, rel);
  fs.mkdirSync(path.dirname(file), {recursive: true});
  fs.writeFileSync(file, zlib.deflateRawSync(Buffer.from(`${list.join('\n')}\n`), {level: 9}));
  console.log(`${rel}: ${list.length} lines, ${fs.statSync(file).size} bytes`);
};
write('src/commands/theme_build/palette/testdata/palette-oracle.jsonl.zz', lines.pure);
write('src/commands/experimental/theme_editor/testdata/palette-oracle.jsonl.zz', lines.editor);
if (fullDir) {
  fs.mkdirSync(fullDir, {recursive: true});
  fs.writeFileSync(path.join(fullDir, 'pure.jsonl'), `${full.pure.join('\n')}\n`);
  fs.writeFileSync(path.join(fullDir, 'editor.jsonl'), `${full.editor.join('\n')}\n`);
}

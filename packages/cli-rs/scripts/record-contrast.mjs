// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Record the theme editor's contrast problems from the JS CLI, for the Rust
 * port's test (src/commands/experimental/theme_editor/contrast/recording.rs).
 *
 * For every built-in theme and none, it makes themes in a copy of the
 * conformance `app` fixture and edits them with the commands below; every
 * call of contrastProblems that a `new`, `set` or `undo` makes is recorded by
 * contrast-hook.mjs. The calls are written, with the projects and base
 * themes they read, to theme_editor/contrast/testdata/recording.json.deflate
 * (raw deflate of one JSON document).
 *
 * Usage: node scripts/record-contrast.mjs [--cli <packages/cli>] [--jobs <n>] [--keep <dir> [--reuse]]
 *   (the built-in themes are read from packages/themes beside packages/cli)
 */

import {execFile} from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {promisify} from 'node:util';
import {deflateRawSync} from 'node:zlib';
import {fileURLToPath} from 'node:url';
import {fixtureDirs} from './_fixtures.mjs';

const run = promisify(execFile);
const here = path.dirname(fileURLToPath(import.meta.url));
const crate = path.resolve(here, '..');
const arg = name => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : null;
};
// The JS CLI (a packages/cli with its node_modules installed) and the
// checkout that holds it and the built-in themes.
const cliRoot = path.resolve(arg('--cli') ?? path.join(crate, '..', 'cli'));
const repo = path.resolve(cliRoot, '..', '..');
const cli = path.join(cliRoot, 'clients', 'cli', 'bin', 'astryx.mjs');
const hook = path.join(here, 'contrast-hook.mjs');
const jobs = Number(arg('--jobs') ?? os.cpus().length);
const LIKES = process.env.ONLY_LIKE ? [process.env.ONLY_LIKE] : ['none', 'neutral', 'stone', 'matcha', 'y2k', 'gothic', 'chocolate', 'butter'];

// Edits made one after another on one theme: colors on parts and tokens,
// in a variant, a state or one mode, borders, sizes, and the dials.
const PART_EDITS = [
  "background-color '#1e3a8a' --on side-nav",
  "background-color '#fde047' --on button --when variant:primary",
  "color '#9ca3af' --on button --when variant:secondary",
  "background-color '#111827' --on app-shell-header",
  "--color-text-secondary '#bbbbbb'",
  "--color-text-secondary '#555555' --mode dark",
  "background-color '#f3e8ff' --on button --when variant:ghost --state hover",
  "background-color '#f9f9f9' --on table-row --when parity:odd",
  "color '#eeeeee' --on card",
  "background-color '#222222' --on card",
  "--color-accent '#ffff66'",
  "border-color '#eeeeee' --on text-input",
  "--color-border '#f5f5f5'",
  "background-color '#ffffff' --on progress-bar-fill",
  "--color-background-body '#0b0b0b' --mode light",
  "height 24px --on app-shell-header",
  "padding-block 20px --on button",
  "color '#ffffff' --on toast",
  "background-color '#ffffff' --on tooltip",
  "--color-background-popover '#333333'",
  "background-color '#fafafa' --on menus",
  "color '#cccccc' --on side-nav-item --state selected",
  "background-color '#e0e7ff' --on segmented-control-item --state selected",
  "background-color '#fecaca' --on badge",
  "color '#fef08a' --on link",
  "background-color 'rgba(255, 255, 255, 0.4)' --on top-nav",
  "background 'linear-gradient(90deg, #111111, #eeeeee)' --on banner",
  "--color-on-accent '#dddddd'",
  "background-color '#f4f4f5' --on slider-thumb",
  "background-color '#fafafa' --on switch --state checked",
  "border-color '#ffffff' --on card",
  "--color-text-primary '#777777' --on card",
  "color '#a3a3a3' --on tab --state selected",
  "background-color '#000000' --on checkbox-indicator --state checked",
];
const DIAL_EDITS = [
  "accent '#22c55e'",
  "neutral '#78716c'",
  'surfaces raised',
  "danger '#fca5a5'",
  'buttons caps',
  'badges soft',
  'surfaces glass',
  'buttons outline',
  'text-size large',
  'spacing tight',
  'corners pill',
  "warning '#fde68a'",
  'vibrancy 95',
  'mode dark-only',
  'surfaces outlined',
  'badges outline',
  'mode light-only',
  'buttons soft',
];
// Edits that reach the checks after the text pairs: a fill and on-color set
// inside a part, text set on a bar, a panel as pale as the page, a button
// color inside a toast, a faint placeholder, the button styles, a primary
// button drawn like the destructive one, and fills no one color reads.
const EDGE_EDITS = [
  "--color-accent '#fef08a' --on top-nav",
  "--color-accent '#fde047' --on card",
  "--color-text-primary '#f5f5f5' --on app-shell-header",
  "--color-text-secondary '#eeeeee' --on top-nav",
  "box-shadow none --on popover",
  "background-color 'var(--color-background-body)' --on popover",
  "border none --on dialog",
  "color '#ffffff' --on button",
  "background-color '#333333' --on toast",
  "--color-skeleton '#fbfbfb'",
  'buttons outline',
  "--color-text-accent '#fde68a'",
  'buttons soft',
  "background-color '#dc2626' --on button --when variant:primary",
  "background 'url(a.png)' --on card",
  "background 'linear-gradient(#ffffff, #fafafa)' --on table-row --state hover",
  "background-color 'rgba(0, 0, 0, 0.05)' --on side-nav-item --state selected",
  "color '#ffffff' --on side-nav-item --state selected",
  "--color-border 'light-dark(#fefefe, #111111)'",
  "border-color '#fafafa #fafafa transparent' --on text-input",
  "outline-color '#ffffff' --on button",
  "height 30px --on top-nav",
  "padding-block 12px --on top-nav",
  'badges solid',
  "--color-warning '#fff7cc'",
];
const THEMES = [
  {name: 'parts', flags: '', edits: PART_EDITS, undo: 3},
  {name: 'dials', flags: "--accent '#ffe600' --vibrancy 90 --surfaces glass --buttons soft", edits: DIAL_EDITS, undo: 2},
  {name: 'dark', flags: "--mode dark-only --accent '#1d4ed8'", edits: PART_EDITS.slice(0, 18), undo: 0},
  {name: 'edge', flags: '', edits: EDGE_EDITS, undo: 2},
  {name: 'one', flags: "--mode light-only --surfaces flat --accent '#facc15'", edits: [...EDGE_EDITS.slice(0, 12), ...PART_EDITS.slice(0, 6)], undo: 1},
  {name: 'mixed', flags: "--neutral '#334155' --accent '#f97316' --surfaces outlined", edits: [...DIAL_EDITS.slice(0, 6), ...PART_EDITS.slice(18)], undo: 1},
];

/** Words of a command line, as a shell splits single-quoted words. */
const words = line => [...line.matchAll(/'([^']*)'|(\S+)/g)].map(m => m[1] ?? m[2]);

const out = arg('--keep') ?? fs.mkdtempSync(path.join(os.tmpdir(), 'contrast-rec-'));
const recDir = path.join(out, 'calls');
if (!process.argv.includes('--reuse')) fs.rmSync(recDir, {recursive: true, force: true});
fs.mkdirSync(recDir, {recursive: true});
fs.chmodSync(out, 0o777);
fs.chmodSync(recDir, 0o777);
const app = (await fixtureDirs()).find(f => f.name === 'app').dir;

/** One app copy for one built-in theme, the built-in themes installed. */
function appFor(like) {
  const dir = path.join(out, `app-${like}`);
  fs.rmSync(dir, {recursive: true, force: true});
  fs.cpSync(app, dir, {recursive: true, verbatimSymlinks: true});
  const scope = path.join(dir, 'node_modules', '@astryxdesign');
  for (const t of LIKES.slice(1))
    fs.symlinkSync(path.join(repo, 'packages', 'themes', t), path.join(scope, `theme-${t}`));
  return dir;
}

async function cmd(dir, argv) {
  try {
    await run(process.execPath, ['--import', hook, cli, 'experimental', 'theme', 'editor', ...argv], {
      cwd: dir,
      env: {...process.env, CONTRAST_RECORD_DIR: recDir},
      maxBuffer: 64 << 20,
    });
    return true;
  } catch (e) {
    lastError = String(e.stderr || e.stdout || e.message).split('\n').slice(0, 8).join(' | ');
    return false;
  }
}

const failed = [];
let lastError = '';
async function lane(like, theme) {
  const dir = appFor(`${like}-${theme.name}`);
  // (The CLI may run as another user than this script: the copy is theirs
  // to write too.)
  await run('chmod', ['-R', 'a+rwX', dir]);
  const t = `${theme.name}-${like}`;
  const like_ = like === 'none' ? [] : ['--like', like];
  if (!(await cmd(dir, ['new', t, ...like_, ...words(theme.flags)]))) {
    failed.push(`new ${t}: ${lastError}`);
    return;
  }
  for (const e of theme.edits) if (!(await cmd(dir, ['set', t, ...words(e)]))) failed.push(`${t}: set ${e}: ${lastError}`);
  for (let i = 0; i < theme.undo; i++) await cmd(dir, ['undo', t]);
}

// (--reuse: the calls a run with --keep recorded in that folder, again.)
const work = process.argv.includes('--reuse') ? [] : LIKES.flatMap(like => THEMES.map(theme => () => lane(like, theme)));
await Promise.all(
  Array.from({length: Math.min(jobs, work.length)}, async () => {
    while (work.length) await work.shift()();
  }),
);

// One document: the project (the census and Core's docs, the same in every
// app copy: the hook writes them once), the base themes, each problem once,
// and the calls. A call that read what an earlier one read (the settings
// before a change are those after the one before) is kept once. A call's
// tokens are written as the ones that differ from those of the call before
// it on the same theme, else from its base theme's (`changed`), the ones it
// lacks (`gone`) and, when the order differs, every name in order; its
// problems as indexes. The calls of one theme stay in the order made.
const files = fs.readdirSync(recDir).sort();
const read = f => JSON.parse(fs.readFileSync(path.join(recDir, f), 'utf8'));
const bases = {};
const raw = [];
let project = null;
for (const f of files) {
  const r = read(f);
  if (f === 'project.json') {
    // (Core's docs name the folders of its sources: written from the app
    // folder on, so the recording does not depend on this machine.)
    const {cwd, ...rest} = r;
    project = JSON.parse(JSON.stringify(rest).split(JSON.stringify(cwd).slice(1, -1)).join('<app>'));
  }
  else if (f.startsWith('base-')) bases[r.like ?? 'none'] = r.base;
  else raw.push(r);
}
/** @param {Record<string, string>} now @param {Record<string, string>} was */
const delta = (now, was) => ({
  changed: Object.fromEntries(Object.entries(now).filter(([k, v]) => was[k] !== v)),
  gone: Object.keys(was).filter(k => !(k in now)),
  order: Object.keys(now).join() === Object.keys(was).join() ? null : Object.keys(now),
});
const problems = [];
const problemIndex = new Map();
const seen = new Set();
const calls = [];
const last = new Map();
for (const r of raw) {
  const k = JSON.stringify([r.data, r.res, r.palette]);
  if (seen.has(k)) continue;
  seen.add(k);
  const was = last.get(r.data.name)?.res ?? bases[r.data.like ?? 'none'];
  const wasParts = last.get(r.data.name)?.res.parts;
  const wasPalette = last.get(r.data.name)?.palette;
  last.set(r.data.name, r);
  calls.push({
    data: r.data,
    light: delta(r.res.light, was.light),
    dark: delta(r.res.dark, was.dark),
    // (The tokens each part sets, and the palette config, only where they
    // differ from the call before on the same theme.)
    parts: wasParts !== undefined && JSON.stringify(wasParts) === JSON.stringify(r.res.parts) ? 'same' : r.res.parts,
    palette: wasPalette !== undefined && wasPalette === r.palette ? 'same' : r.palette,
    out: r.out.map(x => {
      const pk = JSON.stringify(x);
      if (!problemIndex.has(pk)) {
        problemIndex.set(pk, problems.length);
        problems.push(x);
      }
      return problemIndex.get(pk);
    }),
  });
}
const doc = {project, bases, problems, calls};
const target = path.join(crate, 'src', 'commands', 'experimental', 'theme_editor', 'contrast', 'testdata');
fs.mkdirSync(target, {recursive: true});
const text = JSON.stringify(doc);
fs.writeFileSync(path.join(target, 'recording.json.deflate'), deflateRawSync(Buffer.from(text), {level: 9}));
const listed = calls.reduce((n, c) => n + c.out.length, 0);
console.log(
  `recorded ${calls.length} calls (${listed} problems listed, ${problems.length} different) over ${Object.keys(bases).length} bases; ${text.length} bytes of JSON` +
    (failed.length ? `\nrefused (no record): ${failed.length}\n  ${failed.join('\n  ')}` : ''),
);

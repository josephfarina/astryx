// Copyright (c) Meta Platforms, Inc. and affiliates.

// Test oracle only, loaded with `node --import` by record-contrast.mjs: it
// wraps the theme editor's contrastProblems, as the CLI loads it, so each
// call writes what it read and what it answered to CONTRAST_RECORD_DIR.
// The CLI's files are not changed: the wrapper is added as the module loads.
//
// Each call writes one JSON file: the theme's settings, its resolved tokens,
// the palette config the theme folder holds, the base theme it builds on
// (once per base) and the problems. The first call of a process also writes
// the project it reads: Core's docs, the census, the token types and
// defaults, and the states each part took from the census.
import {registerHooks} from 'node:module';
import * as fs from 'node:fs';
import * as path from 'node:path';

const SETTINGS = /\/api\/theme-edit\/_settings\.mjs$/;

registerHooks({
  load(url, context, nextLoad) {
    const r = nextLoad(url, context);
    if (!SETTINGS.test(new URL(url).pathname)) return r;
    const src = String(r.source).replace(
      'export async function contrastProblems(ctx, data, res) {',
      'async function contrastProblemsRecorded(ctx, data, res) {',
    );
    if (src === String(r.source)) throw new Error('contrast hook: contrastProblems not found');
    return {
      ...r,
      source: `${src}
export async function contrastProblems(ctx, data, res) {
  const out = await contrastProblemsRecorded(ctx, data, res);
  await globalThis.__contrastRecord?.(ctx, data, res, out, {baseResolved, censusStatesOf});
  return out;
}
`,
    };
  },
});

const dir = process.env.CONTRAST_RECORD_DIR;
let count = 0;
const projects = new Set();
const bases = new Map();

/** A JSON copy of a value, its Maps and Sets as objects and arrays. */
const plain = v =>
  JSON.parse(
    JSON.stringify(v, (_k, x) =>
      x instanceof Map ? Object.fromEntries(x) : x instanceof Set ? [...x] : x,
    ),
  );

/** Writes a file unless another process wrote it first. */
const writeOnce = (file, text) => {
  try {
    fs.writeFileSync(file, text, {flag: 'wx'});
  } catch (e) {
    if (e.code !== 'EEXIST') throw e;
  }
};

globalThis.__contrastRecord = async (ctx, data, res, out, {baseResolved, censusStatesOf}) => {
  if (!dir) return;
  const p = ctx.project;
  // (Named by time first: sorted by name, the calls of one theme are in the
  // order its commands made them.)
  const tag = `${Date.now()}-${process.pid}-${String(count++).padStart(4, '0')}`;
  // (Once for the whole recording: every app copy reads the same project.)
  const projectFile = path.join(dir, 'project.json');
  if (!projects.has(p.cwd) && !fs.existsSync(projectFile)) {
    projects.add(p.cwd);
    const tokens = new Set([
      ...Object.keys(p.core.tokenDefaults ?? {}),
      ...Object.keys(res.light),
      ...Object.keys(res.dark),
    ]);
    const types = {};
    for (const t of tokens) types[t] = ctx.C.typeOf(t);
    const censusStates = {};
    for (const t of p.targets) {
      const s = censusStatesOf(p, t.key);
      if (s.length) censusStates[t.key] = s;
    }
    writeOnce(
      projectFile,
      JSON.stringify({
        cwd: p.cwd,
        docs: {
          targets: p.targets.map(({stateValues, ...t}) => t),
          vars: p.vars,
          components: p.components,
        },
        targets: p.targets,
        parts: plain(ctx.parts),
        types,
        tokenDefaults: p.core.tokenDefaults ?? {},
        censusStates,
      }),
    );
  }
  const like = data.like ?? null;
  const baseFile = path.join(dir, `base-${like ?? 'none'}.json`);
  if (!bases.has(like) && !fs.existsSync(baseFile)) {
    bases.set(like, true);
    writeOnce(
      baseFile,
      JSON.stringify({cwd: p.cwd, like, base: plain(await baseResolved(p, data.like))}),
    );
  }
  const config = path.join(p.cwd, 'themes', data.name, 'palette.config.json');
  fs.writeFileSync(
    path.join(dir, `call-${tag}.json`),
    JSON.stringify({
      cwd: p.cwd,
      data: plain({name: data.name, like: data.like, mode: data.mode, settings: data.settings}),
      res: {light: res.light, dark: res.dark, parts: plain(res.parts ?? {})},
      palette: fs.existsSync(config) ? fs.readFileSync(config, 'utf8') : null,
      out: plain(out),
    }),
  );
};

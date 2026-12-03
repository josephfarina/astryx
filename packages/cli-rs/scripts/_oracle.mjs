// Copyright (c) Meta Platforms, Inc. and affiliates.

// Where a test oracle writes what it recorded: src/<module>/testdata/<name>.json,
// committed, so the Rust test always runs and never depends on this machine.
//
// A recording is {inputs, fixtures, value}. `inputs` holds every file and
// empty folder the oracle made in its scratch folder; the Rust test makes
// them again in a fresh folder. Paths in the value are written with
// placeholders the test fills in: <scratch> (that folder), <fixtures> (the
// conformance fixtures folder, by its hashed name under the harness data
// folder) and <repo> (the checkout that holds packages/cli).
import {createHash} from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

const crate = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

/** The JS CLI the oracles record: argv[2], or packages/cli beside the crate. */
export const cliRoot = path.resolve(process.argv[2] ?? path.join(crate, '..', 'cli'));
export const repo = path.resolve(cliRoot, '..', '..');

/** A fresh, empty scratch folder for oracle `name`. */
export function scratch(name) {
  const dir = path.join(fs.realpathSync(os.tmpdir()), `astryx-oracle-${name}`);
  fs.rmSync(dir, {recursive: true, force: true});
  fs.mkdirSync(dir, {recursive: true});
  return dir;
}

function walk(root) {
  const files = {};
  const dirs = [];
  const visit = rel => {
    const entries = fs.readdirSync(path.join(root, rel), {withFileTypes: true}).sort((a, b) => (a.name < b.name ? -1 : 1));
    if (rel && entries.length === 0) dirs.push(rel);
    for (const e of entries) {
      const r = rel ? `${rel}/${e.name}` : e.name;
      if (e.isDirectory()) visit(r);
      else if (e.isFile()) files[r] = fs.readFileSync(path.join(root, r), 'utf8');
      else throw new Error(`oracle scratch holds ${r}, which is neither a file nor a folder`);
    }
  };
  visit('');
  return {files, dirs};
}

/** The first 16 hex digits of a text's SHA-256, as the Rust tests compute it. */
export const sha256 = text => createHash('sha256').update(text).digest('hex').slice(0, 16);

/**
 * A function that writes the machine paths in a text as placeholders.
 * `escape` matches the paths as they appear inside a JSON string.
 * @param {string} [scratchDir]
 */
export async function placeholders(scratchDir) {
  const {FIXTURES} = await import(pathToFileURL(path.join(crate, 'conformance', 'setup.mjs')).href);
  const places = [[scratchDir, '<scratch>'], [FIXTURES, '<fixtures>'], [repo, '<repo>']].filter(([p]) => p);
  const hide = (text, escape = true) => {
    for (const [from, to] of places) {
      const written = escape ? JSON.stringify(from).slice(1, -1) : from;
      if (to === '<fixtures>' && text.includes(written)) hide.usedFixtures = path.basename(FIXTURES);
      text = text.split(written).join(to);
    }
    return text;
  };
  hide.usedFixtures = null;
  return hide;
}

/**
 * A large result as its hash, keeping the value itself for every
 * `every`-th case when it is short, so a failure can show a diff.
 * @param {(text: string) => string} hide
 */
export function digest(hide, value, index, every = 64) {
  const text = hide(JSON.stringify(value));
  return index % every === 0 && text.length <= 4096 ? {sha256: sha256(text), value: JSON.parse(text)} : {sha256: sha256(text)};
}

/**
 * Write the recording for oracle `name`.
 * @param {string} name
 * @param {unknown} value
 * @param {{scratch?: string, hide?: (text: string, escape?: boolean) => string, module?: string}} [where]
 *   `module`: the crate folder under src/ whose testdata holds it (default discovery)
 */
export async function record(name, value, where = {}) {
  const hide = where.hide ?? (await placeholders(where.scratch));
  const inputs = where.scratch ? walk(where.scratch) : {files: {}, dirs: []};
  for (const rel of Object.keys(inputs.files)) inputs.files[rel] = hide(inputs.files[rel], false);
  const out = {inputs, fixtures: null, value: JSON.parse(hide(JSON.stringify(value), true))};
  out.fixtures = hide.usedFixtures;
  const file = path.join(crate, 'src', ...(where.module ?? 'discovery').split('/'), 'testdata', `${name}.json`);
  fs.mkdirSync(path.dirname(file), {recursive: true});
  // One case a line keeps a long recording readable and its diffs small.
  const lines = Array.isArray(out.value) ? `[\n${out.value.map(v => JSON.stringify(v)).join(',\n')}\n]` : JSON.stringify(out.value, null, 1);
  const text = `{"inputs": ${JSON.stringify(out.inputs)},\n"fixtures": ${JSON.stringify(out.fixtures)},\n"value": ${lines}}\n`;
  for (const leak of [os.homedir(), os.userInfo().username]) {
    if (leak.length > 3 && text.includes(leak)) {
      throw new Error(`${name}: the recording names ${leak}; write such paths under a placeholder`);
    }
  }
  fs.writeFileSync(file, text);
  return file;
}

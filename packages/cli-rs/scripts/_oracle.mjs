// Copyright (c) Meta Platforms, Inc. and affiliates.

// Where a test oracle writes what it recorded: src/discovery/testdata/<name>.json,
// committed, so the Rust test always runs and never depends on this machine.
//
// A recording is {inputs, fixtures, value}. `inputs` holds every file and
// empty folder the oracle made in its scratch folder; the Rust test makes
// them again in a fresh folder. Paths in the value are written with
// placeholders the test fills in: <scratch> (that folder), <fixtures> (the
// conformance fixtures folder, by its hashed name under the harness data
// folder) and <repo> (the checkout that holds packages/cli).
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

/**
 * Write the recording for oracle `name`.
 * @param {string} name
 * @param {unknown} value
 * @param {{scratch?: string}} [where]
 */
export async function record(name, value, where = {}) {
  const {FIXTURES} = await import(pathToFileURL(path.join(crate, 'conformance', 'setup.mjs')).href);
  const places = [[where.scratch, '<scratch>'], [FIXTURES, '<fixtures>'], [repo, '<repo>']].filter(([p]) => p);
  const usedFixtures = [];
  // Paths become placeholders in values (JSON-escaped) and in input files.
  const hide = (text, escape) => {
    for (const [from, to] of places) {
      const written = escape ? JSON.stringify(from).slice(1, -1) : from;
      if (to === '<fixtures>' && text.includes(written)) usedFixtures.push(from);
      text = text.split(written).join(to);
    }
    return text;
  };
  const inputs = where.scratch ? walk(where.scratch) : {files: {}, dirs: []};
  for (const rel of Object.keys(inputs.files)) inputs.files[rel] = hide(inputs.files[rel], false);
  const out = {inputs, fixtures: null, value: JSON.parse(hide(JSON.stringify(value), true))};
  if (usedFixtures.length) out.fixtures = path.basename(FIXTURES);
  const file = path.join(crate, 'src', 'discovery', 'testdata', `${name}.json`);
  fs.mkdirSync(path.dirname(file), {recursive: true});
  const text = JSON.stringify(out, null, 1) + '\n';
  for (const leak of [os.homedir(), fs.realpathSync(os.tmpdir()) + '/', os.userInfo().username]) {
    if (leak.length > 3 && text.includes(leak)) {
      throw new Error(`${name}: the recording names ${leak}; write such paths under a placeholder`);
    }
  }
  fs.writeFileSync(file, text);
  return file;
}

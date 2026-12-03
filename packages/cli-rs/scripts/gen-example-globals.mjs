// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Compile the JavaScript and browser global names a component example may use
 * without an import (the `builtin` and `browser` sets of the `globals`
 * package, at the version the CLI pins) into the JSON the Rust
 * `doctor integration` example check embeds, so the binary never reads the
 * CLI's own node_modules at run time.
 *
 * Usage: node scripts/gen-example-globals.mjs [--check]
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import {createRequire} from 'node:module';
import {fileURLToPath} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
// The CLI to read: this checkout's, or another checkout with its node_modules.
const cliRoot = process.env.ASTRYX_CLI_ROOT ?? path.resolve(here, '../../cli');
const out = path.resolve(
  here,
  '../src/commands/doctor/integration/example-globals.json',
);

const require = createRequire(path.join(cliRoot, 'package.json'));
const pinned = JSON.parse(
  fs.readFileSync(path.join(cliRoot, 'package.json'), 'utf8'),
).dependencies.globals;
let globalsPackage;
try {
  globalsPackage = require.resolve('globals/package.json');
} catch {
  // Exit 2: nothing to compare against, as a test reads it.
  console.error(
    `globals is not installed for the CLI at ${cliRoot}: install its dependencies, or set ASTRYX_CLI_ROOT`,
  );
  process.exit(2);
}
const installed = JSON.parse(fs.readFileSync(globalsPackage, 'utf8')).version;
if (installed !== pinned) {
  console.error(
    `globals ${installed} is installed, but the CLI pins ${pinned}: install the CLI's dependencies first`,
  );
  process.exit(1);
}
const sets = require('globals');
const names = [
  ...new Set([...Object.keys(sets.builtin), ...Object.keys(sets.browser)]),
].sort();
const text = `${JSON.stringify({version: pinned, names})}\n`;
if (process.argv.includes('--check')) {
  const current = fs.existsSync(out) ? fs.readFileSync(out, 'utf8') : '';
  if (current !== text) {
    console.error(`${out} is stale: run node scripts/gen-example-globals.mjs`);
    process.exit(1);
  }
  console.log('example globals are current');
} else {
  fs.writeFileSync(out, text);
  console.log(`wrote ${out} (globals ${pinned}, ${names.length} names)`);
}

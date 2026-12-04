// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Compile the XHTML entities @babel/parser decodes in JSX text and attribute
 * strings ahead of time into one JSON file the Rust binary embeds, from the
 * @babel/parser the CLI pins. A unit test fails when it is stale.
 *
 * Usage: node scripts/gen-jsx-entities.mjs [--cli <packages/cli with node_modules>]
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import {createRequire} from 'node:module';
import {fileURLToPath} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const crate = path.resolve(here, '..');
const argIdx = process.argv.indexOf('--cli');
const cliRoot =
  argIdx > 0 ? path.resolve(process.argv[argIdx + 1]) : path.resolve(crate, '..', 'cli');
const fromCli = createRequire(path.join(cliRoot, 'package.json'));
const fromCore = createRequire(fromCli.resolve('@babel/core'));
const parserFile = fromCore.resolve('@babel/parser');
const text = fs.readFileSync(parserFile, 'utf8');
const start = text.indexOf('const entities = {');
const end = text.indexOf('\n};', start);
// The table is an object literal of string literals only.
const entities = new Function(`return ${text.slice(start + 'const entities = '.length, end + 2)}`)();
const out = {
  babelParser: JSON.parse(fs.readFileSync(path.join(path.dirname(parserFile), '..', 'package.json'), 'utf8')).version,
  entities: Object.fromEntries(Object.entries(entities)),
};
const dest = path.join(crate, 'src', 'js', 'babel_print', 'jsx_entities.json');
fs.writeFileSync(dest, `${JSON.stringify(out, null, 1)}\n`);
console.log(`wrote ${path.relative(crate, dest)}: ${Object.keys(out.entities).length} entities`);

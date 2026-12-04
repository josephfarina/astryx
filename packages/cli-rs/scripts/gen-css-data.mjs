// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Compile the CSS data theme build asks css-tree about ahead of time into one
 * JSON file the Rust binary embeds: the property names css-tree's lexer knows
 * (`name in lexer.properties`), and the value syntaxes `<color>` reaches, from
 * the css-tree and mdn-data the CLI pins. A unit test fails when it is stale.
 *
 * Usage: node scripts/gen-css-data.mjs [--cli <packages/cli with node_modules>]
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import {createRequire} from 'node:module';
import {fileURLToPath, pathToFileURL} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const crate = path.resolve(here, '..');
const argIdx = process.argv.indexOf('--cli');
const cliRoot =
  argIdx > 0 ? path.resolve(process.argv[argIdx + 1]) : path.resolve(crate, '..', 'cli');
const require = createRequire(path.join(cliRoot, 'package.json'));
const cssTreeDir = path.dirname(require.resolve('css-tree/package.json'));
const {default: data} = await import(
  pathToFileURL(path.join(cssTreeDir, 'lib', 'data.js')).href
);

// The types `<color>` names, and the types they name, by their syntax.
/** @type {Record<string, string>} */
const types = {};
const queue = ['color'];
while (queue.length) {
  const name = /** @type {string} */ (queue.pop());
  if (name in types || typeof data.types[name] !== 'string') continue;
  types[name] = data.types[name];
  for (const m of data.types[name].matchAll(/<([^>\s]+)>/g)) queue.push(m[1]);
}

// mdn-data's property records, as css-tree resolves them: the `computed`
// list of each property that has one.
const fromCssTree = createRequire(path.join(cssTreeDir, 'package.json'));
const mdnProperties = fromCssTree('mdn-data/css/properties.json');
/** @type {Record<string, string[]>} */
const computed = {};
for (const [name, record] of Object.entries(mdnProperties))
  if (Array.isArray(record?.computed)) computed[name] = record.computed;

const out = {
  cssTree: JSON.parse(fs.readFileSync(path.join(cssTreeDir, 'package.json'), 'utf8')).version,
  properties: Object.keys(data.properties),
  types: Object.fromEntries(Object.entries(types).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))),
  computed,
};
const dest = path.join(crate, 'src', 'commands', 'theme_build', 'css_data.json');
fs.writeFileSync(dest, `${JSON.stringify(out, null, 1)}\n`);
console.log(`wrote ${path.relative(crate, dest)}: ${out.properties.length} properties, ${Object.keys(out.types).length} types, ${Object.keys(out.computed).length} computed lists`);

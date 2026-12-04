// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Compile the data css-tree's lexer is built from into one JSON file the
 * Rust port (src/css/lexer) embeds: mdn-data's syntaxes, properties and
 * at-rules at the version css-tree pins (only the fields css-tree and the
 * CLI read), css-tree's own patch, and the current specifications' patches
 * the theme editor forks css-tree's lexer with. The Rust side does what
 * css-tree's lib/data.js and fork() do with them. A unit test fails when
 * this file is stale.
 *
 * Usage: node scripts/gen-css-lexer-data.mjs [--cli <packages/cli with node_modules>]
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
const require = createRequire(path.join(cliRoot, 'package.json'));
const cssTreePkg = require.resolve('css-tree/package.json');
const cssTreeDir = path.dirname(cssTreePkg);
const fromCssTree = createRequire(cssTreePkg);
const patchesPkg = require.resolve('@csstools/css-syntax-patches-for-csstree/package.json');
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));

/** @param {Record<string, any>} record @param {string[]} fields */
const pick = (record, fields) =>
  Object.fromEntries(fields.filter(f => f in record).map(f => [f, record[f]]));

const syntaxes = fromCssTree('mdn-data/css/syntaxes.json');
const properties = fromCssTree('mdn-data/css/properties.json');
const atrules = fromCssTree('mdn-data/css/at-rules.json');

const out = {
  cssTree: read(cssTreePkg).version,
  mdnData: read(fromCssTree.resolve('mdn-data/package.json')).version,
  syntaxPatches: read(patchesPkg).version,
  mdn: {
    syntaxes: Object.fromEntries(
      Object.entries(syntaxes).map(([k, v]) => [k, pick(v, ['syntax'])]),
    ),
    properties: Object.fromEntries(
      Object.entries(properties).map(([k, v]) => [
        k,
        pick(v, ['syntax', 'initial', 'computed', 'status']),
      ]),
    ),
    atrules: Object.fromEntries(
      Object.entries(atrules).map(([k, v]) => [
        k,
        {
          ...pick(v, ['syntax']),
          ...(v.descriptors
            ? {
                descriptors: Object.fromEntries(
                  Object.entries(v.descriptors).map(([d, r]) => [d, pick(r, ['syntax'])]),
                ),
              }
            : {}),
        },
      ]),
    ),
  },
  patch: read(path.join(cssTreeDir, 'data', 'patch.json')),
  next: read(path.join(path.dirname(patchesPkg), 'dist', 'index.json')).next,
};
const dest = path.join(crate, 'src', 'css', 'lexer_data.json');
fs.writeFileSync(dest, `${JSON.stringify(out)}\n`);
console.log(
  `wrote ${path.relative(crate, dest)}: ${Object.keys(out.mdn.properties).length} properties, ${Object.keys(out.mdn.syntaxes).length} syntaxes, ${Object.keys(out.mdn.atrules).length} at-rules`,
);

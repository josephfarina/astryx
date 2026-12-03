// Copyright (c) Meta Platforms, Inc. and affiliates.

// Test oracle only: cutCss and layerOrderOf (foundation/render/css-cut.mjs)
// over the stylesheets of the conformance fixtures' installed Astryx
// packages, each cut to every `every`-th of its own class names (sorted;
// 0: none). Each cut is kept as its hash (see digest in _oracle.mjs). Usage:
//   node scripts/css-cut-oracle.mjs [<js-cli-root>]
import * as fs from 'node:fs';
import * as path from 'node:path';
import {pathToFileURL} from 'node:url';
import {cliRoot, digest, placeholders, record} from './_oracle.mjs';

const {cutCss, layerOrderOf} = await import(pathToFileURL(path.join(cliRoot, 'foundation/render/css-cut.mjs')).href);
const {fixtureDirs} = await import(new URL('./_fixtures.mjs', import.meta.url).href);
const fixtures = path.dirname((await fixtureDirs())[0].dir);

const files = [];
const walk = dir => {
  for (const e of fs.readdirSync(dir, {withFileTypes: true}).sort((a, b) => (a.name < b.name ? -1 : 1))) {
    const f = path.join(dir, e.name);
    if (e.isDirectory() && e.name !== 'node_modules') walk(f);
    else if (e.isFile() && e.name.endsWith('.css')) files.push(f);
  }
};
for (const app of ['app', 'large']) {
  const scope = path.join(fixtures, app, 'node_modules', '@astryxdesign');
  for (const pkg of fs.readdirSync(scope).sort()) walk(path.join(scope, pkg));
}

const hide = await placeholders();
const cases = [];
for (const file of files) {
  const css = fs.readFileSync(file, 'utf8');
  cases.push({file, layer: layerOrderOf(css)});
  const names = [...new Set([...css.matchAll(/\.(-?[A-Za-z_][\w-]*)/g)].map(m => m[1]))].sort();
  for (const every of [0, 7, 2, 1]) {
    const used = every === 0 ? [] : names.filter((_, i) => i % every === 0);
    let result;
    try { result = {out: cutCss(css, new Set(used))}; } catch (e) { result = {error: e.message}; }
    cases.push({file, every, result: digest(hide, result, cases.length, 8)});
  }
}
await record('css-cut', cases, {hide, module: 'commands/experimental/render'});
console.log(files.length, 'stylesheets,', cases.length, 'cases');

// Copyright (c) Meta Platforms, Inc. and affiliates.

// Test oracle only: readStaticDescriptorValue (foundation/discovery/
// static-descriptor.mjs) over the CLI's icon definitions and the icon-set
// descriptors of the conformance fixtures. Each value is kept as its hash
// (see digest in _oracle.mjs). Usage:
//   node scripts/descriptor-oracle.mjs [<js-cli-root>]
import * as fs from 'node:fs';
import * as path from 'node:path';
import {pathToFileURL} from 'node:url';
import {cliRoot, digest, placeholders, record} from './_oracle.mjs';

const {readStaticDescriptorValue} = await import(pathToFileURL(path.join(cliRoot, 'foundation/discovery/static-descriptor.mjs')).href);
const {fixtureDirs} = await import(new URL('./_fixtures.mjs', import.meta.url).href);
const fixtures = path.dirname((await fixtureDirs())[0].dir);

const reads = [];
const definitions = path.join(cliRoot, 'assets/icons/definitions');
for (const f of fs.readdirSync(definitions).filter(f => f.endsWith('.doc.mjs')).sort()) {
  reads.push([path.join(definitions, f), 'IconDefinitionDoc', true]);
}
const walk = dir => {
  for (const e of fs.readdirSync(dir, {withFileTypes: true}).sort((a, b) => (a.name < b.name ? -1 : 1))) {
    const f = path.join(dir, e.name);
    if (e.isDirectory()) walk(f);
    else if (e.isFile() && e.name.endsWith('.doc.mjs') && path.basename(path.dirname(path.dirname(f))) === 'icon-sets') {
      reads.push([f, 'IconSetDoc', false]);
    }
  }
};
for (const name of fs.readdirSync(fixtures).sort()) {
  const sets = path.join(fixtures, name, 'icon-sets');
  if (fs.existsSync(sets)) walk(sets);
}

const hide = await placeholders();
const cases = reads.map(([file, type, data], i) => {
  let result;
  try { result = {value: readStaticDescriptorValue(file, 'L', type, {data})}; } catch (e) { result = {error: e.message}; }
  return {file, type, data, result: digest(hide, result, i, 16)};
});
await record('descriptor', cases, {hide, module: 'commands/theme'});
console.log(cases.length, 'descriptors,', cases.filter(c => !c.result.sha256).length);

// Test oracle only: what PnP's patched fs reports for virtual and zipped
// paths in the yarnpnpzip conformance fixture. Usage: node scripts/zipfs-oracle.mjs
import {spawnSync} from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {digest, placeholders, record} from './_oracle.mjs';
const {fixtureDirs} = await import(new URL('./_fixtures.mjs', import.meta.url).href);
const fixture = path.join(path.dirname((await fixtureDirs())[0].dir), 'yarnpnpzip');
const probe = `
const fs = require('fs');
const path = require('path');
const pnp = require('pnpapi');
const core = pnp.resolveToUnqualified('@astryxdesign/core', process.cwd() + '/');
const zip = fs.readdirSync('.yarn/cache').filter(f => f.endsWith('.zip')).map(f => path.resolve('.yarn/cache', f))[0];
const probes = [core, core + 'package.json', core + 'src', core + 'src/Button', core + 'src/Button/Button.doc.mjs', core + 'missing', zip, zip + '/node_modules', zip + '/node_modules/@astryxdesign/core/src/Button/Button.doc.mjs', zip + '/nope'];
const res = probes.map(p => {
  let kind = null, text = null, list = null;
  try { const s = fs.statSync(p); kind = s.isDirectory() ? 'dir' : s.isFile() ? 'file' : 'other'; } catch {}
  if (kind === 'file') text = fs.readFileSync(p, 'utf8');
  if (kind === 'dir') list = fs.readdirSync(p, {withFileTypes: true}).map(d => [d.name, d.isDirectory()]).sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0);
  return {path: p, exists: fs.existsSync(p), kind, text, list};
});
console.log(JSON.stringify(res));
`;
const r = spawnSync(process.execPath, ['-e', probe], {cwd: fixture, encoding: 'utf8', env: {...process.env, NODE_OPTIONS: `--require ${fixture}/.pnp.cjs`}, maxBuffer: 1 << 28});
if (r.status !== 0) throw new Error(r.stderr);
// A file's text is kept as its hash (see digest in _oracle.mjs).
const hide = await placeholders();
const res = JSON.parse(r.stdout.trim().split('\n').pop()).map(p => ({...p, text: p.text == null ? null : digest(hide, p.text, 0, 1)}));
await record('zipfs', res, {hide});
console.log('ok');

#!/usr/bin/env node
// Builds the demo into one self-contained HTML file: the page, the worker
// and the gzip-compressed file pack (module included) all inline. The page
// unpacks the pack with DecompressionStream and starts the worker from a
// blob URL, so the file runs from disk with no server.
//
//   node build.mjs --pack files.bin.gz --out astryx-demo.html

import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import * as esbuild from 'esbuild';

const here = path.dirname(fileURLToPath(import.meta.url));

function parseArgs(argv) {
  const opts = {};
  for (let i = 0; i < argv.length; i += 2) {
    const [flag, value] = [argv[i], argv[i + 1]];
    if (flag === '--pack') opts.pack = value;
    else if (flag === '--out') opts.out = value;
    else throw new Error(`unknown option ${flag}`);
  }
  if (!opts.pack || !opts.out)
    throw new Error(
      'usage: node build.mjs --pack <files.bin.gz> --out <file.html>',
    );
  return opts;
}

async function bundle(entry, define = {}) {
  const r = await esbuild.build({
    entryPoints: [path.join(here, entry)],
    bundle: true,
    format: 'iife',
    target: 'es2022',
    minify: true,
    write: false,
    define,
  });
  const text = r.outputFiles[0].text;
  if (/<\/script/i.test(text))
    throw new Error(`${entry}: the bundle holds "</script"`);
  return text;
}

const opts = parseArgs(process.argv.slice(2));
const worker = await bundle('worker.mjs');
// The single file has no module URL: the page takes the worker and the
// pack from its own elements, and never resolves a URL against it.
const page = await bundle('page.mjs', {'import.meta.url': 'location.href'});
const pack = fs.readFileSync(opts.pack).toString('base64');
const html = fs.readFileSync(path.join(here, 'index.html'), 'utf8');
const tag = '<script type="module" src="./page.mjs"></script>';
if (!html.includes(tag)) throw new Error(`index.html lacks ${tag}`);
const inline =
  `<script id="worker-source" type="text/plain">${worker}</script>\n` +
  `<script id="pack" type="application/octet-stream">${pack}</script>\n` +
  `<script>${page}</script>`;
fs.writeFileSync(
  opts.out,
  html.replace(tag, () => inline),
);
console.log(`${opts.out}: ${fs.statSync(opts.out).size} bytes`);

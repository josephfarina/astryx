// Runs the Astryx CLI (astryx.wasm) for the demo page, in a Web Worker
// (worker.mjs) or, where the page may not start one, in the page itself.

import {ENV} from './demo.mjs';
import {decodePack, readFile, run} from './wasi.mjs';

async function gunzip(bytes) {
  const stream = new Blob([bytes])
    .stream()
    .pipeThrough(new DecompressionStream('gzip'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

/**
 * The CLI runner: `load(pack)` unpacks the files and compiles the module;
 * `run(args)` runs one command. The module compiles once; every command
 * runs in a fresh instance (a WASI module starts once) over the same
 * in-memory file system, so files a command writes stay for the next one.
 */
export function createRunner() {
  let state = null;
  return {
    async load(pack) {
      const loaded = await load(pack);
      state = loaded.state;
      return loaded.info;
    },
    run: args => runCommand(state, args),
  };
}

async function load(pack) {
  const t0 = performance.now();
  const {root, meta} = decodePack(await gunzip(pack));
  const t1 = performance.now();
  const module = await WebAssembly.compile(readFile(root, meta.module));
  const t2 = performance.now();
  let files = 0;
  const count = node => {
    if (node.kind === 'dir') node.entries.forEach(count);
    else files++;
  };
  count(root);
  return {
    state: {root, meta, module},
    info: {unpackMs: t1 - t0, compileMs: t2 - t1, files},
  };
}

async function runCommand(state, args) {
  const {root, meta, module} = state;
  const t0 = performance.now();
  const r = await run(module, {
    root,
    args: [meta.module, ...args],
    env: {...ENV, PWD: meta.cwd},
  });
  const ms = performance.now() - t0;
  // The page shows the text; keeping a leading byte-order mark keeps it lossless.
  const text = new TextDecoder('utf-8', {ignoreBOM: true});
  return {
    code: r.code,
    stdout: text.decode(r.stdout),
    stderr: text.decode(r.stderr),
    ms,
  };
}

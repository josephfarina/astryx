// The demo page: a command box, example buttons and an output pane, with
// the CLI running in a Web Worker (worker.mjs).
//
// The page works two ways. Served as files, it starts `worker.mjs` as a
// module worker and fetches `files.bin.gz`. Built into one HTML file
// (build.mjs), it finds the worker's source and the pack in the page
// itself: `<script id="worker-source">` and `<script id="pack">` (base64).
//
// A page whose content security policy refuses workers runs the CLI on its
// own thread (runner.mjs): the page then stops responding while a command
// runs.

import {EXAMPLES, parseCommand} from './demo.mjs';
import {createRunner} from './runner.mjs';

const $ = id => document.getElementById(id);
const status = $('status');
const input = $('command');
const runButton = $('run');

function startWorker() {
  const embedded = $('worker-source');
  if (embedded) {
    const url = URL.createObjectURL(
      new Blob([embedded.textContent], {type: 'text/javascript'}),
    );
    return new Worker(url);
  }
  return new Worker(new URL('./worker.mjs', import.meta.url), {type: 'module'});
}

async function packBytes() {
  const embedded = $('pack');
  if (embedded) {
    const text = embedded.textContent.trim();
    if (Uint8Array.fromBase64) return Uint8Array.fromBase64(text);
    const binary = atob(text);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    return bytes;
  }
  const res = await fetch(new URL('./files.bin.gz', import.meta.url));
  if (!res.ok) throw new Error(`files.bin.gz: HTTP ${res.status}`);
  return new Uint8Array(await res.arrayBuffer());
}

/** A worker that did not start: the page runs the CLI itself instead. */
class WorkerRefused extends Error {}

/**
 * Loads the pack in a worker. Resolves to `{info, run}` once the module is
 * compiled; rejects with WorkerRefused when the worker cannot start.
 */
function workerEngine(pack) {
  let worker;
  try {
    worker = startWorker();
  } catch (error) {
    return Promise.reject(new WorkerRefused(error.message));
  }
  const pending = new Map();
  let nextId = 1;
  return new Promise((resolve, reject) => {
    let started = false;
    worker.onmessage = ({data}) => {
      if (data.type === 'ready') {
        started = true;
        resolve({info: data, run});
      } else if (data.type === 'done') {
        pending.get(data.id)?.resolve(data);
      } else if (data.type === 'error') {
        (data.id ? pending.get(data.id) : {reject})?.reject(
          new Error(data.message),
        );
      }
      if (data.id) pending.delete(data.id);
    };
    worker.onerror = event => {
      const message = event.message || 'the worker did not start';
      if (!started) reject(new WorkerRefused(message));
      pending.forEach(p => p.reject(new Error(message)));
    };
    // A copy, not a transfer: the page keeps the bytes in case the worker
    // cannot start.
    worker.postMessage({type: 'load', pack});
  });

  function run(args) {
    const id = nextId++;
    return new Promise((resolve, reject) => {
      pending.set(id, {resolve, reject});
      worker.postMessage({type: 'run', id, args});
    });
  }
}

/** Loads the pack on the page's own thread. */
async function pageEngine(pack) {
  const runner = createRunner();
  const info = await runner.load(pack);
  // Let the page show the command as running before the thread blocks.
  const painted = () =>
    new Promise(r => requestAnimationFrame(() => setTimeout(r)));
  return {info, run: args => painted().then(() => runner.run(args))};
}

const fmt = ms => `${ms < 10 ? ms.toFixed(1) : Math.round(ms)} ms`;
const seen = new Set();
let engine = null;
let readyText = '';
let busy = false;

function setBusy(value) {
  busy = value;
  runButton.disabled = value;
  document.querySelectorAll('#examples button').forEach(b => {
    b.disabled = value;
  });
}

async function runLine(line) {
  const args = parseCommand(line);
  if (args.length === 0 || busy || !engine) return;
  setBusy(true);
  const key = args.join('\0');
  const temperature = seen.has(key) ? 'warm' : 'cold';
  const shown = `astryx ${args.join(' ')}`;
  status.textContent = `Running ${shown}…`;
  try {
    const r = await engine.run(args);
    seen.add(key);
    const result = $('result');
    result.hidden = false;
    $('ran').textContent = `$ ${shown}`;
    $('meta').textContent = `exit ${r.code} · ${fmt(r.ms)} · ${temperature}`;
    result.dataset.code = String(r.code);
    result.dataset.ms = r.ms.toFixed(1);
    result.dataset.temperature = temperature;
    result.dataset.args = JSON.stringify(args);
    $('stdout').textContent = r.stdout;
    $('stderr').textContent = r.stderr;
    const item = document.createElement('li');
    item.textContent = `${shown} — ${fmt(r.ms)} (${temperature}), exit ${r.code}`;
    $('log').prepend(item);
    status.textContent = readyText;
  } catch (error) {
    status.textContent = `Failed: ${error.message}`;
  } finally {
    setBusy(false);
  }
}

for (const args of EXAMPLES) {
  const button = document.createElement('button');
  button.type = 'button';
  button.textContent = args.join(' ');
  button.disabled = true;
  button.addEventListener('click', () => {
    input.value = args.join(' ');
    runLine(input.value);
  });
  $('examples').append(button);
}

$('form').addEventListener('submit', event => {
  event.preventDefault();
  runLine(input.value);
});

(async () => {
  try {
    const pack = await packBytes();
    let where = 'in a Web Worker';
    try {
      engine = await workerEngine(pack);
    } catch (error) {
      if (!(error instanceof WorkerRefused)) throw error;
      engine = await pageEngine(pack);
      where = 'on the page (this page may not start workers)';
    }
    const {files, unpackMs, compileMs} = engine.info;
    readyText = `Ready, running ${where}. ${files} files unpacked in ${fmt(unpackMs)}; module compiled in ${fmt(compileMs)}.`;
    status.textContent = readyText;
    document.body.dataset.ready = 'true';
    document.body.dataset.engine = where.startsWith('in a') ? 'worker' : 'page';
    document.body.dataset.compileMs = compileMs.toFixed(1);
    document.body.dataset.unpackMs = unpackMs.toFixed(1);
    setBusy(false);
    input.focus();
  } catch (error) {
    status.textContent = `Could not start: ${error.message}`;
    document.body.dataset.ready = 'failed';
  }
})();

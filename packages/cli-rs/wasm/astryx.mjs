#!/usr/bin/env -S node --disable-warning=ExperimentalWarning
// Runs the WebAssembly build of the Astryx CLI, astryx.wasm beside this
// file, under Node's WASI (preview 1).
//
// The module sees the machine's files from `/`, this process's environment,
// and the working folder as PWD: WASI has no working folder of its own. Its
// first argument is the module's own path, which the CLI reads as its
// program path. What WASI lacks the module asks for through its
// `astryx_host` imports, answered here: "fetch" (an HTTP GET, made with
// Node's fetch) and "run" (a program run to its end, with child_process).
//
// The module runs on a worker thread with a large stack: deep parser and
// JavaScript recursion needs one. Node marks WASI experimental; the shebang
// keeps that notice off the CLI's standard error.

import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import {fileURLToPath} from 'node:url';
import {WASI} from 'node:wasi';
import {MessageChannel, Worker, isMainThread, parentPort, receiveMessageOnPort, workerData} from 'node:worker_threads';

const RUNNER = fileURLToPath(import.meta.url);
const MODULE = fileURLToPath(new URL('./astryx.wasm', import.meta.url));
/** The stack of the thread the module runs on, in MiB. */
const STACK_MB = 256;
/** The exit code of a Rust panic in a native build; in WebAssembly a panic traps. */
const PANIC_EXIT = 101;

/** Runs the module to its end and returns its exit code. */
function runModule({args, cwd}) {
  const wasi = new WASI({
    version: 'preview1',
    args: [MODULE, ...args],
    env: {...process.env, PWD: cwd},
    preopens: {'/': '/'},
    returnOnExit: true,
  });
  let memory;
  const host = hostImports(() => memory, cwd);
  const module = new WebAssembly.Module(fs.readFileSync(MODULE));
  const instance = new WebAssembly.Instance(module, {...wasi.getImportObject(), astryx_host: host});
  memory = instance.exports.memory;
  try {
    return wasi.start(instance);
  } catch (error) {
    if (!(error instanceof WebAssembly.RuntimeError)) throw error;
    // The panic message is already on standard error.
    return PANIC_EXIT;
  }
}

/** The `astryx_host` imports of a module whose memory `memoryOf` returns. */
function hostImports(memoryOf, cwd) {
  const decoder = new TextDecoder();
  const bytes = () => new Uint8Array(memoryOf().buffer);
  let answer = null;
  return {
    request(kindPtr, kindLen, bodyPtr, bodyLen) {
      const mem = bytes();
      const kind = decoder.decode(mem.subarray(kindPtr, kindPtr + kindLen));
      const body = JSON.parse(decoder.decode(mem.subarray(bodyPtr, bodyPtr + bodyLen)));
      const result = kind === 'fetch' ? fetchSync(body) : kind === 'run' ? runSync(body, cwd) : null;
      if (result === null) return -1;
      answer = Buffer.from(JSON.stringify(result));
      return answer.length;
    },
    take(ptr, len) {
      bytes().set(answer.subarray(0, len), ptr);
      answer = null;
    },
  };
}

/** A program run to its end; `self` runs this CLI again, in a fresh module. */
function runSync({program, self, args, cwd, env, timeoutMs, inheritOutput}, here) {
  const r = spawnSync(self ? process.execPath : program, self ? [...process.execArgv, RUNNER, ...args] : args, {
    cwd: cwd ?? here,
    env: {...process.env, ...env},
    stdio: inheritOutput ? ['ignore', 'inherit', 'inherit'] : ['ignore', 'pipe', 'pipe'],
    timeout: timeoutMs ?? undefined,
    killSignal: 'SIGKILL',
    maxBuffer: Infinity,
  });
  const timedOut = r.error?.code === 'ETIMEDOUT';
  if (r.error && !timedOut) return {error: r.error.code ?? 'EACCES'};
  return {
    code: r.status,
    timedOut,
    stdout: r.stdout ? r.stdout.toString('base64') : '',
    stderr: r.stderr ? r.stderr.toString('base64') : '',
  };
}

let fetcher = null;

/** One HTTP GET with Node's fetch, made on a helper thread while this one waits. */
function fetchSync(request) {
  if (!fetcher) {
    const {port1, port2} = new MessageChannel();
    const signal = new Int32Array(new SharedArrayBuffer(4));
    const worker = new Worker(FETCH_WORKER, {eval: true, workerData: {port: port2, signal}, transferList: [port2]});
    worker.unref();
    fetcher = {port: port1, signal};
  }
  Atomics.store(fetcher.signal, 0, 0);
  fetcher.port.postMessage(request);
  Atomics.wait(fetcher.signal, 0, 0);
  return receiveMessageOnPort(fetcher.port).message;
}

const FETCH_WORKER = `
const {workerData} = require('node:worker_threads');
const {port, signal} = workerData;
const isTimeout = e => e?.name === 'TimeoutError' || e?.name === 'AbortError' || e?.cause?.name === 'TimeoutError';
port.on('message', async req => {
  let answer;
  try {
    const res = await fetch(req.url, {
      headers: req.headers,
      redirect: req.redirects > 0 ? 'follow' : 'manual',
      signal: AbortSignal.timeout(req.timeoutMs),
    });
    const chunks = [];
    let size = 0;
    let bodyError;
    try {
      if (res.body) {
        for await (const chunk of res.body) {
          chunks.push(chunk);
          size += chunk.length;
          if (size >= req.maxBody) break;
        }
      }
    } catch (e) {
      bodyError = isTimeout(e) ? 'timeout' : 'failed';
    }
    const body = Buffer.concat(chunks).subarray(0, req.maxBody);
    answer = {status: res.status, headers: Object.fromEntries(res.headers), body: body.toString('base64'), bodyError};
  } catch (e) {
    answer = {error: isTimeout(e) ? 'timeout' : 'failed'};
  }
  port.postMessage(answer);
  Atomics.store(signal, 0, 1);
  Atomics.notify(signal, 0);
});
`;

// Last, so every declaration above is initialized when the module runs.
if (isMainThread) {
  const worker = new Worker(RUNNER, {
    workerData: {args: process.argv.slice(2), cwd: process.cwd()},
    resourceLimits: {stackSizeMb: STACK_MB},
  });
  worker.on('message', code => {
    process.exitCode = code;
  });
  worker.on('error', error => {
    process.stderr.write(`${error?.stack ?? error}\n`);
    process.exitCode = PANIC_EXIT;
  });
} else {
  parentPort.postMessage(runModule(workerData));
}

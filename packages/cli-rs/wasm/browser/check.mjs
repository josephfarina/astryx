#!/usr/bin/env node
// Proves the demo in headless Chromium: runs each example command in the
// page (twice: cold, then warm), compares what the page shows with the
// native CLI's output for the same command in the same project on disk,
// byte for byte, and takes screenshots at desktop and phone width.
//
//   node check.mjs --chromium <chromium binary> --native <astryx binary> \
//     --project <dir> --shots <dir> (--html <astryx-demo.html> [--csp <policy>] | --pack <files.bin.gz>)
//
// With --html the check opens the single-file build from disk; with --pack
// it serves this folder (with the pack as files.bin.gz) on a local port.
// With --csp it draws the single file as a host that frames documents
// would: in a sandboxed `srcdoc` frame (scripts only, opaque origin) under
// that content security policy, to see whether the page runs there.
// Exit 0 only when every output matches.

import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {chromium} from 'playwright';
import {ENV, EXAMPLES} from './demo.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const VIEWPORTS = {
  desktop: {viewport: {width: 1280, height: 900}, deviceScaleFactor: 1},
  phone: {
    viewport: {width: 390, height: 844},
    deviceScaleFactor: 2,
    isMobile: true,
    hasTouch: true,
  },
};

function parseArgs(argv) {
  const opts = {};
  for (let i = 0; i < argv.length; i += 2)
    opts[argv[i].replace(/^--/, '')] = argv[i + 1];
  for (const k of ['chromium', 'native', 'project', 'shots'])
    if (!opts[k]) throw new Error(`--${k} is required`);
  if (!opts.html === !opts.pack)
    throw new Error('give one of --html and --pack');
  if (opts.csp && !opts.html) throw new Error('--csp needs --html');
  return opts;
}

/** The native CLI's output for `args`, run in `project` with the demo's environment. */
function native(bin, project, args) {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'astryx-home-'));
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'astryx-tmp-'));
  const r = spawnSync(bin, args, {
    cwd: project,
    env: {...ENV, HOME: home, TMPDIR: tmp},
    maxBuffer: 1 << 30,
  });
  fs.rmSync(home, {recursive: true});
  fs.rmSync(tmp, {recursive: true});
  if (r.error) throw r.error;
  return {code: r.status, stdout: r.stdout, stderr: r.stderr};
}

function serve(pack) {
  const types = {
    '.html': 'text/html',
    '.mjs': 'text/javascript',
    '.gz': 'application/octet-stream',
  };
  const server = http.createServer((req, res) => {
    const name = new URL(req.url, 'http://x').pathname.slice(1) || 'index.html';
    const file =
      name === 'files.bin.gz' ? pack : path.join(here, path.basename(name));
    if (!fs.existsSync(file)) {
      res.writeHead(404).end();
      return;
    }
    res.writeHead(200, {
      'content-type': types[path.extname(file)] ?? 'application/octet-stream',
    });
    fs.createReadStream(file).pipe(res);
  });
  return new Promise(resolve =>
    server.listen(0, '127.0.0.1', () => resolve(server)),
  );
}

/** Serves a host page that frames `html` in a sandboxed frame under `csp`. */
function serveFramed(html, csp) {
  const meta = `<meta http-equiv="Content-Security-Policy" content="${csp.replaceAll('"', '&quot;')}">`;
  const doc = html.replace('<head>', () => `<head>${meta}`);
  const host =
    '<!doctype html><body style="margin:0">' +
    '<iframe id="demo" sandbox="allow-scripts" style="width:100vw;height:100vh;border:0"></iframe>' +
    "<script>fetch('/doc').then(r => r.text()).then(t => { document.getElementById('demo').srcdoc = t; });</script>";
  const server = http.createServer((req, res) => {
    const isDoc = req.url === '/doc';
    res.writeHead(200, {'content-type': isDoc ? 'text/plain' : 'text/html'});
    res.end(isDoc ? doc : host);
  });
  return new Promise(resolve =>
    server.listen(0, '127.0.0.1', () => resolve(server)),
  );
}

/** Clicks the example button for `args` and returns what the page (or frame) shows. */
async function runExample(page, args) {
  const before = await page.locator('#log li').count();
  await page.getByRole('button', {name: args.join(' '), exact: true}).click();
  await page.waitForFunction(
    n => document.querySelectorAll('#log li').length > n,
    before,
    {timeout: 120000},
  );
  return page.evaluate(() => {
    const result = document.getElementById('result');
    return {
      args: JSON.parse(result.dataset.args),
      code: Number(result.dataset.code),
      ms: Number(result.dataset.ms),
      temperature: result.dataset.temperature,
      stdout: document.getElementById('stdout').textContent,
      stderr: document.getElementById('stderr').textContent,
    };
  });
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  fs.mkdirSync(opts.shots, {recursive: true});
  const server = opts.pack
    ? await serve(path.resolve(opts.pack))
    : opts.csp
      ? await serveFramed(fs.readFileSync(opts.html, 'utf8'), opts.csp)
      : null;
  const mode = opts.pack ? 'served' : opts.csp ? 'framed' : 'file';
  const url = server
    ? `http://127.0.0.1:${server.address().port}/${opts.pack ? 'index.html' : ''}`
    : pathToFileURL(path.resolve(opts.html)).href;
  const browser = await chromium.launch({
    executablePath: opts.chromium,
    args: ['--no-sandbox'],
  });
  const report = {mode, commands: {}, viewports: {}};
  let ok = true;
  try {
    for (const [name, context] of Object.entries(VIEWPORTS)) {
      const ctx = await browser.newContext(context);
      const page = await ctx.newPage();
      const errors = [];
      page.on('pageerror', e => errors.push(String(e)));
      page.on('console', m => m.type() === 'error' && errors.push(m.text()));
      const t0 = Date.now();
      await page.goto(url);
      const demo =
        mode === 'framed'
          ? await (await page.waitForSelector('#demo')).contentFrame()
          : page;
      await demo.waitForFunction(() => document.body.dataset.ready, null, {
        timeout: 180000,
      });
      const ready = await demo.evaluate(() => ({...document.body.dataset}));
      if (ready.ready !== 'true')
        throw new Error(
          `${name}: ${await demo.locator('#status').textContent()} ${errors.join(' ')}`,
        );
      report.viewports[name] = {
        engine: ready.engine,
        loadMs: Date.now() - t0,
        compileMs: Number(ready.compileMs),
        unpackMs: Number(ready.unpackMs),
      };
      for (const args of EXAMPLES) {
        const key = args.join(' ');
        const cold = await runExample(demo, args);
        await page.screenshot({
          path: path.join(opts.shots, `${name}-${args.join('-')}.png`),
          fullPage: mode !== 'framed',
        });
        const warm = await runExample(demo, args);
        const want = native(opts.native, opts.project, args);
        const same = r =>
          r.code === want.code &&
          Buffer.from(r.stdout).equals(want.stdout) &&
          Buffer.from(r.stderr).equals(want.stderr);
        const entry = (report.commands[key] ??= {
          nativeBytes: want.stdout.length,
          runs: {},
        });
        entry.runs[name] = {
          coldMs: cold.ms,
          warmMs: warm.ms,
          coldMatches: same(cold),
          warmMatches: same(warm),
        };
        if (!same(cold) || !same(warm)) {
          ok = false;
          fs.writeFileSync(
            path.join(opts.shots, `${name}-${args.join('-')}.page.txt`),
            cold.stdout + cold.stderr,
          );
        }
      }
      await ctx.close();
    }
  } finally {
    await browser.close();
    server?.close();
  }
  report.allMatch = ok;
  fs.writeFileSync(
    path.join(opts.shots, 'report.json'),
    `${JSON.stringify(report, null, 2)}\n`,
  );
  console.log(JSON.stringify(report, null, 2));
  process.exit(ok ? 0 : 1);
}

main().catch(error => {
  console.error(error);
  process.exit(1);
});

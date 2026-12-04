#!/usr/bin/env node
// Runs suite cases many times in parallel, in the suite sandbox, to catch
// hangs and flaky output that show up only under load. Each run is compared
// with its golden on stdout, stderr, exit code and files, as run.mjs compares
// it; a run that times out gets the stacks of its live processes before it is
// killed (lib.mjs runCase).
//
// Usage: node stress.mjs --bin <astryx> --command <file> [--case <id>[,<id>]]
//          [--runs 300 | --per-case n] [--jobs 64] [--timeout 20000] [--out stress-report.txt]
//
// --per-case n runs every selected case n times (instead of --runs in all).
// A case whose golden is marked nondeterministic is run but not judged.
// Exit 0 only when every judged run matched its golden.

import * as fs from 'node:fs';
import * as path from 'node:path';
import {checkArgs, cloneCliRoot, ensureDirs, goldenPath, loadCases, pool, runCase, sameResult, SCRATCH} from './lib.mjs';
import {setup} from './setup.mjs';

const argv = process.argv.slice(2);
checkArgs(argv, {
  values: ['bin', 'case', 'command', 'jobs', 'out', 'per-case', 'runs', 'timeout'],
  usage: 'usage: node stress.mjs --bin <astryx> --command <file> [--case ids] [--runs n | --per-case n] [--jobs n] [--timeout ms] [--out file]',
});
const opt = name => {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 ? argv[i + 1] : undefined;
};
const bin = opt('bin') && path.resolve(opt('bin'));
if (!bin || !opt('command')) {
  console.error('usage: node stress.mjs --bin <astryx> --command <file> [--case ids] [--runs n | --per-case n] [--jobs n] [--timeout ms]');
  process.exit(2);
}
const JOBS = Number(opt('jobs') ?? 64);
const TIMEOUT = Number(opt('timeout') ?? 20000);
const OUT = path.resolve(opt('out') ?? path.join(SCRATCH, `stress-${process.pid}.txt`));
const RS = {cmd: [bin], cliRoot: cloneCliRoot(bin), timeoutMs: TIMEOUT};

await setup();
ensureDirs();
const cases = Object.values(loadCases({command: opt('command'), caseId: opt('case')}))
  .flat()
  .filter(c => fs.existsSync(goldenPath(opt('command'), c.id)));
if (!cases.length) {
  console.error('no cases with a golden selected');
  process.exit(2);
}
const goldens = new Map(cases.map(c => [c.id, JSON.parse(fs.readFileSync(goldenPath(opt('command'), c.id), 'utf8'))]));
const perCase = opt('per-case') ? Number(opt('per-case')) : null;
const RUNS = perCase != null ? perCase * cases.length : Number(opt('runs') ?? 300);
const items = Array.from({length: RUNS}, (_, i) => cases[i % cases.length]);
const report = [];
let hangs = 0;
let diffs = 0;
let unjudged = 0;
const times = [];

/** Which parts of a run differ from its golden. */
function differing(r, g) {
  const parts = [];
  for (const k of ['stdout', 'stderr', 'exit']) if (String(r[k]) !== String(g[k])) parts.push(k);
  if (JSON.stringify(r.files) !== JSON.stringify(g.files)) {
    const key = f => `${f.path}:${f.status}:${f.sha256 ?? ''}${f.text != null ? `:${f.text.length}` : ''}`;
    const want = new Set(g.files.map(key));
    const got = new Set(r.files.map(key));
    parts.push(`files (want only: ${[...want].filter(k => !got.has(k)).join(' ') || '-'}; got only: ${[...got].filter(k => !want.has(k)).join(' ') || '-'})`);
  }
  return parts;
}

await pool(items, JOBS, async c => {
  const r = await runCase(c, RS);
  times.push(r.ms);
  const g = goldens.get(c.id);
  // A case whose golden is a timeout (a --watch run) is judged like any other.
  if (r.exit === 'timeout' && g.exit !== 'timeout') {
    hangs++;
    report.push(`=== HANG ${c.id} after ${r.ms} ms (stdout ${r.stdout.length} B, stderr ${r.stderr.length} B)\n${r.stacks ?? ''}`);
  } else if (!sameResult(r, g)) {
    if (g.nondeterministic) {
      unjudged++;
      return;
    }
    diffs++;
    report.push(`=== DIFF ${c.id}: ${differing(r, g).join(', ')}\nexit ${r.exit} (want ${g.exit})\nstdout:\n${r.stdout.slice(0, 2000)}\nstderr:\n${r.stderr.slice(0, 2000)}`);
  }
}, () => {});
times.sort((a, b) => a - b);
fs.writeFileSync(OUT, report.join('\n\n'));
console.log(
  `${RUNS} runs of ${cases.length} case(s) at --jobs ${JOBS}: ${hangs} hung, ${diffs} differed${unjudged ? `, ${unjudged} differed on nondeterministic goldens (not judged)` : ''}; median ${times[times.length >> 1]} ms, max ${times[times.length - 1]} ms`,
);
if (report.length) console.log(`details: ${OUT}`);
process.exit(hangs || diffs ? 1 : 0);

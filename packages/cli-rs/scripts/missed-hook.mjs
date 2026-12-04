// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only (see missed-oracle.mjs): a Node `--import` hook for the
 * editor's missed list. It exports missedSummary from api/theme-edit/_edit.mjs
 * (a module-private function) as `__missedSummary`, and, with
 * `$MISSED_RECORD` set, wraps missedSteps and missedSummary so each call
 * appends one JSON line to `$MISSED_RECORD/<pid>.jsonl` with what it read and
 * what it gave. packages/cli is not changed.
 */

import {isMainThread} from 'node:worker_threads';
import {register} from 'node:module';

if (isMainThread) register(import.meta.url);

const RECORD = `
import * as __recFs from 'node:fs';
import * as __recPath from 'node:path';
function __recWrite(rec) {
  const dir = process.env.MISSED_RECORD;
  if (!dir) return;
  __recFs.mkdirSync(dir, {recursive: true});
  __recFs.appendFileSync(__recPath.join(dir, process.pid + '.jsonl'), JSON.stringify(rec) + '\\n');
}
const __recRes = r => (r ? {light: r.light ?? {}, dark: r.dark ?? {}} : null);
`;

const STEPS = `
export function missedSteps(ctx, data, res, base) {
  if (!process.env.MISSED_RECORD) return missedSteps__recorded(ctx, data, res, base);
  const input = {fn: 'missedSteps', cwd: ctx.project.cwd, data, res: __recRes(res), base, themeSettings: ctx.themeSettings ?? null};
  let result;
  try {
    const out = missedSteps__recorded(ctx, data, res, base);
    result = {out};
    return out;
  } catch (e) {
    result = {error: String(e && e.message)};
    throw e;
  } finally {
    __recWrite({input, result});
  }
}
`;

const SUMMARY = `
async function missedSummary(ctx, slug, data, res, prior) {
  if (!process.env.MISSED_RECORD) return missedSummary__recorded(ctx, slug, data, res, prior);
  const input = {fn: 'missedSummary', cwd: ctx.project.cwd, slug, data, res: __recRes(res), prior: prior ? {data: prior.data ?? null, res: __recRes(prior.res)} : null, themeSettings: ctx.themeSettings ?? null};
  let result;
  try {
    const out = await missedSummary__recorded(ctx, slug, data, res, prior);
    result = {out};
    return out;
  } catch (e) {
    result = {error: String(e && e.message)};
    throw e;
  } finally {
    __recWrite({input, result});
  }
}
export {missedSummary as __missedSummary};
`;

/** @param {string} src @param {string} head @param {string} renamed @param {string} add */
const wrap = (src, head, renamed, add) => {
  if (!src.includes(head)) throw new Error(`${head} not found`);
  return src.replace(head, renamed) + RECORD + add;
};

/** The loader. */
export async function load(url, context, next) {
  const r = await next(url, context);
  if (url.endsWith('/api/theme-edit/_missed.mjs'))
    return {...r, source: wrap(String(r.source), 'export function missedSteps(', 'function missedSteps__recorded(', STEPS)};
  if (url.endsWith('/api/theme-edit/_edit.mjs'))
    return {...r, source: wrap(String(r.source), 'async function missedSummary(', 'async function missedSummary__recorded(', SUMMARY)};
  return r;
}

// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only (see show-oracle.mjs): a Node `--import` hook that
 * exports the pieces of `show` that api/theme-edit/_edit.mjs keeps
 * module-private, colorsReport, unreachedParts and missedParts, as
 * `__colorsReport`, `__unreachedParts` and `__missedParts`. packages/cli is
 * not changed.
 */

import {isMainThread} from 'node:worker_threads';
import {register} from 'node:module';

if (isMainThread) register(import.meta.url);

const EXPORTS = `
export {colorsReport as __colorsReport, unreachedParts as __unreachedParts, missedParts as __missedParts};
`;

/** The loader. */
export async function load(url, context, next) {
  const r = await next(url, context);
  if (url.endsWith('/api/theme-edit/_edit.mjs')) {
    const src = String(r.source);
    for (const f of ['function colorsReport(', 'function unreachedParts(', 'async function missedParts('])
      if (!src.includes(f)) throw new Error(`${f} not found`);
    return {...r, source: src + EXPORTS};
  }
  return r;
}

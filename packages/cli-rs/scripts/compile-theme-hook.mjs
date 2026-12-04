// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only (see compile-theme-oracle.mjs): a Node `--import` hook
 * that records every compileTheme call the JS CLI makes, wrapping it as
 * the module loads (compile-theme-wrap.mjs); packages/cli is not changed.
 */

import {isMainThread} from 'node:worker_threads';
import {register} from 'node:module';
import {wrapCompileTheme} from './compile-theme-wrap.mjs';

if (isMainThread) register(import.meta.url);

/** The loader: compileTheme wrapped in the editor's settings module. */
export async function load(url, context, next) {
  const r = await next(url, context);
  if (!url.endsWith('/api/theme-edit/_settings.mjs')) return r;
  return {...r, source: wrapCompileTheme(String(r.source))};
}

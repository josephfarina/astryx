// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Test oracle only (see compile-theme-oracle.mjs): the source of the
 * editor's settings module with compileTheme wrapped, so each call appends
 * one JSON line to `$COMPILE_THEME_RECORD/<pid>.jsonl` with what it read
 * (the theme data, the base, the kept stops and radii, the theme folder's
 * files) and what it gave (the theme, its notes, or its error).
 */

const WRAPPER = `
import * as __recFs from 'node:fs';
import * as __recPath from 'node:path';
function __recFolder(dir, rel = '', out = {}) {
  let entries;
  try { entries = __recFs.readdirSync(__recPath.join(dir, rel), {withFileTypes: true}); } catch { return out; }
  for (const e of entries) {
    const r = rel ? rel + '/' + e.name : e.name;
    const abs = __recPath.join(dir, r);
    if (e.isDirectory()) __recFolder(dir, r, out);
    else if (e.isSymbolicLink()) out[r] = {link: __recFs.readlinkSync(abs)};
    else if (e.isFile()) {
      const buf = __recFs.readFileSync(abs);
      if (buf.length > 262144 || /\\.(png|jpe?g|webp|gif)$/i.test(e.name)) { out[r] = {skipped: buf.length}; continue; }
      const text = buf.toString('utf8');
      out[r] = Buffer.from(text, 'utf8').equals(buf) ? {text} : {base64: buf.toString('base64')};
    }
  }
  return out;
}
function __recUndefined(v, seen = new Set()) {
  if (v === undefined) return true;
  if (!v || typeof v !== 'object' || seen.has(v)) return false;
  seen.add(v);
  return Object.values(v).some(x => __recUndefined(x, seen));
}
export function compileTheme(ctx, data, base) {
  const dir = process.env.COMPILE_THEME_RECORD;
  if (!dir) return compileTheme__recorded(ctx, data, base);
  const input = JSON.stringify({
    cwd: ctx.project.cwd,
    data,
    base,
    keepStops: ctx.keepStops ?? null,
    keepRadii: ctx.keepRadii ?? null,
    folder: __recFolder(__recPath.join(ctx.project.cwd, 'themes', String(data.name))),
  });
  let rec;
  try {
    const out = compileTheme__recorded(ctx, data, base);
    rec = {out, undef: __recUndefined(out), sizeNotes: ctx.sizeNotes ?? [], compileNotes: ctx.compileNotes ?? []};
    return out;
  } catch (e) {
    rec = {error: String(e && e.message), code: e && e.code ? String(e.code) : null};
    throw e;
  } finally {
    __recFs.mkdirSync(dir, {recursive: true});
    __recFs.appendFileSync(__recPath.join(dir, process.pid + '.jsonl'), '{"input":' + input + ',"result":' + JSON.stringify(rec) + '}\\n');
  }
}
`;

/**
 * The module's source with compileTheme wrapped.
 * @param {string} src the source of api/theme-edit/_settings.mjs
 */
export function wrapCompileTheme(src) {
  const head = 'export function compileTheme(';
  if (!src.includes(head)) throw new Error('compileTheme not found in _settings.mjs');
  return src.replace(head, 'function compileTheme__recorded(') + WRAPPER;
}

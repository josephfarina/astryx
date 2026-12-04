// Records how Node's own loader answers TypeScript files it strips (Node 24:
// type stripping, strip-only), for the clone's `strip_types` check and its
// test (src/js/tests.rs `strip_types_match_node`). Run with the Node the JS
// CLI runs on:
//
//   node strip-types-oracle.mjs > strip_types.json
//
// The corpus: valid sources, every syntax strip-only mode refuses, sources
// that are not TypeScript, and each base source cut short after every token.
// A cut case keeps its base and length, not its text.

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {pathToFileURL} from 'node:url';

const BASES = {
  config: `import type {Config} from './types.ts';
import {helper} from './lib.ts';
interface Opts<T = string> { name: T; size?: number }
type Mode = 'light' | 'dark';
const mode: Mode = 'light' as Mode;
function pick<T extends object>(xs: T[], i: number): T | undefined { return xs[i]!; }
export default {
  integrations: ['@acme/kit'] as string[],
  theme: { mode, size: pick([1, 2], 0) satisfies number | undefined, helper },
} satisfies Config;
`,
  classes: `abstract class Base<T> {
  abstract get(): T;
  declare tag: string;
  #secret: number = 1;
  static readonly count: number = 0;
  protected name?: string;
  constructor(name: string) { this.name = name; }
}
class Impl extends Base<number> implements Iterable<number> {
  get(): number { return 1; }
  *[Symbol.iterator](): Iterator<number> { yield this.get(); }
  override toString(this: Impl): string { return \`impl \${this.get()}\`; }
}
let ready!: boolean;
export const value = new Impl('x');
export default { integrations: [] as const };
`,
  types: `type Keys = keyof typeof table;
type Mapped<T> = { readonly [K in keyof T]?: T[K] extends string ? \`--\${K & string}\` : never };
type Tuple = [first: string, second?: number, ...rest: boolean[]];
declare const table: Record<string, { label: string }>;
declare module './lib.ts' { export const extra: number; }
declare global { interface Window { astryx?: unknown } }
export type { Tuple as Pair };
function overload(a: string): string;
function overload(a: number): number;
function overload(a: any): any { return a; }
const id = <T,>(x: T): T => x;
export const shape = { id: id(1), name: overload('n') as unknown as Keys };
export default { integrations: [] };
`,
  functions: `export async function load(path?: string, ...rest: Array<string | number>): Promise<void> {
  const parts = rest.map((p): string => String(p));
  for (const p of parts) { if (p satisfies string) continue; }
  label: for (let i = 0 as number; i < 2; i++) { break label; }
  const fn = function <U>(this: void, u: U): U { return u; };
  const value = path?.length ?? fn<number>(0);
  return void value;
}
export default { integrations: ['a', 'b'].filter((x): x is string => typeof x === 'string') };
`,
  exports: `import type * as Types from './types.ts';
import {type Opts, helper as h} from './lib.ts';
export type Theme = Types.Config & { name: string };
export interface Named { name: string }
export { h };
export * from './lib.ts';
export const theme: Theme = { name: 'night', mode: 'dark' } as Theme;
export default { integrations: [], theme } satisfies { integrations: string[]; theme: Theme };
`,
  objects: `const base = { ...defaults, 'quoted-key': 1, [computed + 1]: 2, 0x1f: 3 };
const list = [1, , ...rest, base?.a?.[0] ?? null];
const pattern = /a[b-c]+\/d/giu;
const big = 10n ** 2n;
const tagged = String.raw\`x\${base}y\`;
export default {
  get size(): number { return list.length; },
  async load(): Promise<string> { return await Promise.resolve('x'); },
  *ids(): Generator<number> { yield* [1, 2]; },
  check: (v: unknown): v is string => typeof v === 'string',
  pick({ a, b: [c] = [] }: { a: number; b?: number[] }, ...more: number[]) { return a + c + more.length; },
  label: \`size \${list.length > 2 ? 'big' : 'small'}\`,
  integrations: [] as string[],
};
`,
  statements: `let total = 0;
outer: for (const [key, value] of Object.entries({ a: 1 })) {
  if (key === 'a') { total += value as number; continue outer; } else if (!key) break;
  switch (value) { case 1: total++; break; default: total--; }
}
while (total > 10) total /= 2;
do { total -= 1; } while (total > 100);
try { JSON.parse('{}'); } catch (error: unknown) { total = -1; } finally { total ||= 0; }
for (let i = 0, j = 10; i < j; i++, j--) total += i;
const done = total >= 0 && total !== 3 || (total & 1) === 0;
export default { integrations: [], done };
`,
  more_types: `type Fn = (a: number, b?: string) => void;
type Ctor = abstract new (...args: any[]) => object;
type Lib = typeof import('./lib.ts');
type Item = Lib['helper'];
type Deep<T> = T extends Array<infer U> ? Deep<U> : T;
type Obj = { (x: number): string; new (x: string): Obj; readonly [key: string]: unknown; method?(): void };
type Lit = 'a' | -1 | \`p-\${string}\` | null | undefined;
function guard(x: unknown): asserts x is string {}
const holder: { value: Fn | null } = { value: null };
export default { integrations: [] as Array<string>, holder } satisfies { integrations: string[] } as const;
`,
  theme: `// A theme source, as an app writes one.
import {helper as accent} from './lib.ts';
/** The palette. */
const palette: Record<'brand' | 'muted', string> = { brand: '#7c3aed', muted: \`#\${'9'.repeat(3)}\` };
class Scale { static step = 4; constructor(public base = 1) {} }
const sizes = Array.from({ length: 3 }, (_, i): string => \`\${(i + 1) * 4}px\`);
let found: string | undefined;
search: for (const key in palette) { for (const ch of key) { if (ch === 'm') { found = key; break search; } } }
export const theme = {
  name: 'night',
  tokens: { '--color-accent': palette.brand, '--radius-md': sizes[1] ?? '8px', ...(found ? { '--x': found } : {}) },
  get mode(): 'dark' { return 'dark'; },
  [\`--size-\${accent}\`]: 10n.toString(),
} as const;
export default { integrations: [] satisfies string[] };
`,
  config3: `/* astryx config */
import type {AstryxConfig} from './types.ts';
const env = (name: string, fallback = ''): string => process.env[name] ?? fallback;
const flags = new Set<string>(['a', 'b']);
export default {
  integrations: env('KIT') ? [env('KIT')] : [],
  docs: { lang: 'en', skip: [...flags].filter(f => f !== 'b').map((f, i) => ({ f, i })) },
  async ready() { await new Promise<void>((resolve) => setTimeout(resolve, 0)); return true; },
} satisfies Partial<AstryxConfig> & Record<string, unknown>;
`,
};

const VALID = {
  plain: 'export default {integrations: []};\n',
  annotated: 'const x: number = 1;\nexport default {integrations: [] as string[], x};\n',
  cjs_style: 'const x: number = 1;\nmodule.exports = {integrations: [], x};\n',
  declare_enum: 'declare enum Mode { Light }\nexport default {};\n',
  type_namespace: 'namespace Types { export type A = string; }\nexport default {};\n',
  declare_namespace: 'declare namespace NS { const x: number; }\nexport default {};\n',
  angle_assertion: 'const x = <number>(1 as unknown);\nexport default {x};\n',
  import_ext: "import {helper} from './lib.ts';\nexport default {helper};\n",
  import_type_only: "import type {Opts} from './lib';\nexport default {};\n",
  definite: 'let a!: number;\nexport default {};\n',
};

const REFUSED = {
  enum: 'enum Mode { Light, Dark }\nexport default {};\n',
  const_enum: 'const enum Mode { Light }\nexport default {};\n',
  namespace_value: 'namespace N { export const x = 1; }\nexport default {};\n',
  module_value: 'module M { export const x = 1; }\nexport default {};\n',
  nested_namespace: 'namespace A.B { export const x = 1; }\nexport default {};\n',
  param_property: 'class K { constructor(private a: number) {} }\nexport default {};\n',
  param_readonly: 'class K { constructor(readonly a: number) {} }\nexport default {};\n',
  param_public: 'class K { constructor(public a = 1) {} }\nexport default {};\n',
  import_equals: "import fs = require('node:fs');\nexport default {};\n",
  import_alias: 'namespace N { export type T = 1; }\nimport T = N.T;\nexport default {};\n',
  export_import: 'namespace N { export type T = 1; }\nexport import T = N.T;\nexport default {};\n',
  export_assign: 'const x = {};\nexport = x;\n',
  decorator: 'function d(x: any) { return x; }\n@d class K {}\nexport default {};\n',
  enum_after_error: 'enum E { A }\nconst = 1;\n',
  two_refusals: 'namespace N { export const x = 1; }\nenum E { A }\nexport default {};\n',
  jsx: 'const x = <div>hi</div>;\nexport default {x};\n',
  extensionless: "import {helper} from './lib';\nexport default {helper};\n",
  missing_init: 'const a: number;\nexport default {};\n',
  bad_token: 'export default {a: 1 @@};\n',
  unclosed_string: "const s: string = 'abc\nexport default {};\n",
  unclosed_template: 'const s = `abc ${1}\nexport default {};\n',
  type_after_value: 'const x = 1: number;\nexport default {};\n',
  generic_call_error: 'const y = f<number>(;\nexport default {};\n',
  interface_bad: 'interface I { a: }\nexport default {};\n',
  arrow_bad: 'const f = (a: number) => ;\nexport default {};\n',
};

/** Token ends a cut can fall after. */
function cuts(src) {
  const out = new Set();
  const re = /[A-Za-z_$][\w$]*|\d+|'[^'\n]*'|`[^`]*`|\s+|./g;
  let m;
  while ((m = re.exec(src))) out.add(m.index + m[0].length);
  return [...out].filter(c => c > 0 && c < src.length).sort((a, b) => a - b);
}

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'strip-types-'));
fs.writeFileSync(path.join(dir, 'package.json'), '{"name":"strip-types-corpus","version":"1.0.0"}\n');
fs.writeFileSync(path.join(dir, 'lib.ts'), 'export const helper: number = 1;\nexport type Opts = {a: 1};\n');
fs.writeFileSync(path.join(dir, 'types.ts'), 'export type Config = {integrations: string[]};\n');

const warnings = [];
process.removeAllListeners('warning');
process.on('warning', w => warnings.push(w.code ?? w.name));

let n = 0;
async function answer(source) {
  const file = path.join(dir, `case${n++}.ts`);
  fs.writeFileSync(file, source);
  warnings.length = 0;
  let result;
  try {
    await import(pathToFileURL(file).href);
    result = {code: null, message: null};
  } catch (e) {
    result = {code: e.code ?? null, message: String(e.message).split(file).join('<file>').split(dir).join('<dir>')};
  }
  await new Promise(resolve => setImmediate(resolve));
  result.typelessWarning = warnings.includes('MODULE_TYPELESS_PACKAGE_JSON');
  return result;
}

const cases = [];
for (const [name, source] of Object.entries(VALID)) cases.push({name, source, ...(await answer(source))});
for (const [name, source] of Object.entries(REFUSED)) cases.push({name, source, ...(await answer(source))});
for (const [base, source] of Object.entries(BASES)) {
  cases.push({name: base, base, cut: source.length, ...(await answer(source))});
  for (const cut of cuts(source)) cases.push({name: `${base}@${cut}`, base, cut, ...(await answer(source.slice(0, cut)))});
}
fs.rmSync(dir, {recursive: true, force: true});
process.stdout.write(`${JSON.stringify({node: process.version, bases: BASES, cases}, null, 1)}\n`);

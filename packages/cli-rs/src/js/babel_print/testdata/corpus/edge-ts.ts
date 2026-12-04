/* Block comment at top. */
'use strict';
import {defineTheme, type Theme} from '@astryxdesign/core/theme';
import palette from './palette.js';
export type {Theme};
export * from './more';
export * as ns from './ns';

declare const DEBUG: boolean;

abstract class Base<T> {
  private readonly items: T[] = [];
  count?: number;
  #secret = 1;
  protected constructor(name: string) { this.items.push(name as T); }
  abstract render(): string;
  get size(): number { return this.items.length; }
  static create<U>(this: void, v: U): U { return v!; }
}

function pick<T extends object, K extends keyof T>(o: T, k: K): T[K] {
  return o[k] as T[K];
}

const n1 = 0x1F, n2 = 1e3, n3 = 1_000, n4 = .5, n5 = 5., n6 = 0.10;
const s1 = "double", s2 = 'single \'q\'', s3 = `tmpl ${n1 + n2} end`;
const re = /ab+c/gi;
const big = 10n;
let a = (1, 2), b = (n1 || n2) ?? n3, c = -(-n4), d = +(+n5), e = typeof (n6);
const f = async function* gen() { yield* [1]; await null; };
const g = (x => x)?.(1);
const h = new (class {})();
const obj = { 'quoted-key': 1, plain, [computed]: 2, method() {}, get v() { return 1; }, ...rest };
for (const k in obj) if (k) continue; else break;
label: for (let i = 0; i < 3; i++) { if (i) break label; }
do { a++; } while (a < 3);
switch (a) { case 1: b = 2; break; default: c = 3; }
try { throw new Error('x'); } catch { } finally { d = 1; }
try { x(); } catch (err: unknown) { console.log(err); }
export const theme: Theme = defineTheme({
  name: 'edge', // trailing line comment
  tokens: {
    '--color-accent': palette.accent /* inline */,
  },
  // dangling
});
export default theme satisfies Theme;
interface Props { a: string }
type Alias = string;
declare function helper(x: number): void;
export { Props, Alias };
export type { Theme as T2 } from '@astryxdesign/core/theme';
export { defineTheme as define };

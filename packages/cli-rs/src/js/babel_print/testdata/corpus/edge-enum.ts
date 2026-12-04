export enum Tone {
  Neutral,
  Accent = 'accent',
}
const enum Flags { A = 1 << 0, B = 1 << 1 }
/** Directions. */
enum Dir { Up = 'UP', Down = `DOWN`, Left = Up + '-L' }
const BASE = 4;
export enum Size { S = BASE, M, L = M * 2, Neg = -1, Big = 1e21, Inf = Infinity, Not = NaN, Bits = ~0 >>> 1 }
enum Dir { Right = 'R' }
export const pick = (d: Dir) => d === Dir.Up ? Size.S : Size.L;

// Test oracle only: records the bit patterns of the reference Node's Math
// functions for the inputs that src/js/jsmath_oracle.rs generates.
// The two generators must stay identical: both draw from SplitMix64 with the
// same seed and map draws to inputs in the same order.
//
// Usage: node scripts/jsmath-oracle.mjs [out]      write the oracle file
//        node scripts/jsmath-oracle.mjs --only <fn>  print one function's lines
//        node scripts/jsmath-oracle.mjs --dump <fn> <first> <last>
//                                                  print inputs and results
//
// Math.pow calls the C library's pow, whose results depend on the host's C
// library and CPU, so the file leaves pow out; the cargo test compares pow
// with this script (--only pow) on the same machine.
import * as fs from 'node:fs';

const SEED = 0x6a736d6174680001n;
const COUNT = 131072;
const CHUNK = 4096;
const SAMPLE_STRIDE = 4096;
const MASK = (1n << 64n) - 1n;
const NAN_BITS = 0x7ff8000000000000n;

const buf = new DataView(new ArrayBuffer(8));
const toBits = x => (buf.setFloat64(0, x), buf.getBigUint64(0));
const fromBits = b => (buf.setBigUint64(0, b & MASK), buf.getFloat64(0));
const canon = x => (Number.isNaN(x) ? NAN_BITS : toBits(x));
const hex = b => b.toString(16).padStart(16, '0');

class Rng {
  constructor(seed) {
    this.s = seed;
  }
  next() {
    this.s = (this.s + 0x9e3779b97f4a7c15n) & MASK;
    let z = this.s;
    z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & MASK;
    z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & MASK;
    return z ^ (z >> 31n);
  }
  below(n) {
    return Number(this.next() % BigInt(n));
  }
  unit() {
    return Number(this.next() >> 11n) * 2 ** -53;
  }
  sign() {
    return (this.next() & 1n) << 63n;
  }
}

const SPECIALS = [
  0, -0, Infinity, -Infinity, NaN, 1, -1, 0.5, -0.5, 2, -2, 3, -3, 10, 0.1,
  Number.MIN_VALUE, -Number.MIN_VALUE, Number.MAX_VALUE, -Number.MAX_VALUE,
  2 ** -1022, -(2 ** -1022), 1 - 2 ** -53, 1 + 2 ** -52, -1 + 2 ** -53, -1 - 2 ** -52,
  Math.PI, -Math.PI, Math.PI / 2, -Math.PI / 2, Math.PI / 4, Math.E, Math.LN2,
  709.782712893384, -745.1332191019411, 2 ** 31, 2 ** 52, 2 ** 53, 2 ** 1023,
];

const POW_EXPONENTS = [
  0, -0, 1, -1, 2, -2, 3, -3, 0.5, -0.5, 0.25, 1 / 3, 2.4, 1 / 2.4, 1075, -1075,
  1e10, -1e10, 2 ** 53, 2 ** 53 + 2, 2 ** 63, -(2 ** 63), 2 ** 64, 2 ** -65, 2 ** -70,
  Infinity, -Infinity, NaN, Number.MAX_VALUE, Number.MIN_VALUE,
];

const withBits = (r, sign, exponent) => fromBits(sign | (BigInt(exponent) << 52n) | (r.next() & ((1n << 52n) - 1n)));

/** One input for a one-argument function. */
function value(r) {
  switch (r.below(16)) {
    case 0:
    case 1:
    case 2:
    case 3:
      return fromBits(r.next());
    case 4:
      return fromBits(r.sign() | (r.next() & ((1n << 52n) - 1n)));
    case 5:
      return SPECIALS[r.below(SPECIALS.length)];
    case 6: {
      const m = 1 + r.below(60);
      const k = Number(r.next() >> BigInt(64 - m));
      const near = (k * Math.PI) / 2;
      const bits = toBits(near) + BigInt(r.below(9)) - 4n;
      const x = near === 0 ? fromBits(BigInt(r.below(5))) : fromBits(bits);
      return r.below(2) === 0 ? x : -x;
    }
    case 7:
      return withBits(r, r.sign(), 1000 + r.below(1047));
    case 8:
      return withBits(r, r.sign(), 1 + r.below(60));
    case 9:
    case 10:
    case 11: {
      const a = 2 ** (r.below(12) - 4);
      return (2 * r.unit() - 1) * a;
    }
    case 12:
    case 13:
      return withBits(r, r.sign(), 1023 - 40 + r.below(81));
    case 14:
      return 1 + (r.unit() - 0.5) * 2 ** -r.below(50);
    default:
      return (r.below(200) - 100) / 2;
  }
}

/** One exponent for Math.pow. */
function exponent(r) {
  switch (r.below(4)) {
    case 0:
      return value(r);
    case 1:
      return r.below(2) === 0 ? r.below(2001) - 1000 : Number(r.next() >> BigInt(r.below(64)));
    case 2:
      return POW_EXPONENTS[r.below(POW_EXPONENTS.length)];
    default:
      return r.below(201) - 100 + (r.unit() - 0.5) * 2 ** -r.below(40);
  }
}

const FUNCTIONS = {
  pow: [r => [value(r), exponent(r)], (x, y) => Math.pow(x, y)],
  cbrt: [r => [value(r)], Math.cbrt],
  atan2: [r => [value(r), value(r)], Math.atan2],
  atan: [r => [value(r)], Math.atan],
  sin: [r => [value(r)], Math.sin],
  cos: [r => [value(r)], Math.cos],
  hypot: [r => Array.from({length: 1 + r.below(4)}, () => value(r)), (...a) => Math.hypot(...a)],
  exp: [r => [value(r)], Math.exp],
  expm1: [r => [value(r)], Math.expm1],
  log: [r => [value(r)], Math.log],
  log1p: [r => [value(r)], Math.log1p],
  log2: [r => [value(r)], Math.log2],
  log10: [r => [value(r)], Math.log10],
};

/** Each function draws from its own stream: SEED mixed with its position. */
function* cases(name) {
  const index = Object.keys(FUNCTIONS).indexOf(name);
  const r = new Rng(SEED ^ (BigInt(index + 1) << 56n));
  const [draw, f] = FUNCTIONS[name];
  for (let i = 0; i < COUNT; i++) {
    const args = draw(r);
    yield [i, args, f(...args)];
  }
}

const mix = (h, bits) => ((h ^ bits) * 0x100000001b3n) & MASK;
const FNV_OFFSET = 0xcbf29ce484222325n;

const argv = process.argv.slice(2);
if (argv[0] === '--dump') {
  const [, name, first, last = first] = argv;
  for (const [i, args, y] of cases(name)) {
    if (i < Number(first)) continue;
    if (i > Number(last)) break;
    console.log(i, args.map(a => hex(canon(a))).join(','), hex(canon(y)), args.join(','), y);
  }
} else {
  const only = argv[0] === '--only' ? [argv[1]] : null;
  const lines = [
    `# Math results of the reference Node ${process.version} (V8 ${process.versions.v8}).`,
    '# Written by scripts/jsmath-oracle.mjs; inputs come from src/js/jsmath_oracle.rs.',
    `# count ${COUNT} chunk ${CHUNK}`,
    '# <fn> <hash of all results> <hash of each chunk>',
    '# sample <fn> <index> <argument bits> <result bits>',
  ];
  for (const name of only ?? Object.keys(FUNCTIONS).filter(n => n !== 'pow')) {
    let all = FNV_OFFSET;
    let chunk = FNV_OFFSET;
    const chunks = [];
    const samples = [];
    for (const [i, args, y] of cases(name)) {
      const bits = canon(y);
      all = mix(all, bits);
      chunk = mix(chunk, bits);
      if ((i + 1) % CHUNK === 0) {
        chunks.push(hex(chunk));
        chunk = FNV_OFFSET;
      }
      if (i % SAMPLE_STRIDE === SAMPLE_STRIDE - 1) samples.push(`sample ${name} ${i} ${args.map(a => hex(canon(a))).join(',')} ${hex(bits)}`);
    }
    lines.push(`${name} ${hex(all)} ${chunks.join(' ')}`, ...samples);
  }
  const text = lines.join('\n') + '\n';
  if (argv[0] && !only) fs.writeFileSync(argv[0], text);
  else process.stdout.write(text);
}

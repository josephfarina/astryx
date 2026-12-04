// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Record the number patterns `Intl.NumberFormat` writes for the percent and
 * unit styles, from the Node the JS CLI runs on (Node 24.22.1, its ICU and
 * CLDR data), into the table the vendored JS engine reads: ICU4X carries no
 * percent or unit pattern data. One line per language subtag Node has data
 * for: the percent pattern, and each sanctioned unit at each unit display
 * for each plural category (`*` when one pattern serves them all), with
 * `{0}` where the number goes.
 *
 * Usage: node scripts/gen-intl-number-patterns.mjs [--check]
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import {fileURLToPath} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const out = path.resolve(
  here,
  '../vendor/boa_engine/src/builtins/intl/number_format/patterns.tsv',
);

const NUMBER_PARTS = new Set(['integer', 'decimal', 'fraction', 'group', 'minusSign', 'plusSign']);

/** A formatted value's parts with its number as `{0}`. */
const pattern = parts =>
  parts
    .map(p => (NUMBER_PARTS.has(p.type) ? '\u0000' : p.value))
    .join('')
    .replace(/\u0000+/g, '{0}');

const letters = [...'abcdefghijklmnopqrstuvwxyz'];
const subtags = [
  ...letters.flatMap(a => letters.map(b => a + b)),
  ...letters.flatMap(a => letters.flatMap(b => letters.map(c => a + b + c))),
];
const languages = Intl.NumberFormat.supportedLocalesOf(subtags).filter(
  l => new Intl.Locale(l).language === l,
);
// Numbers that reach every plural category a language has.
const SAMPLES = [0, 1, 2, 3, 4, 5, 6, 7, 11, 12, 20, 21, 22, 100, 101, 102, 1000000, 0.5, 1.5];

const lines = [];
for (const lang of languages) {
  lines.push([lang, 'percent', '*', pattern(new Intl.NumberFormat(lang, {style: 'percent'}).formatToParts(0.5))].join('\t'));
  const rules = new Intl.PluralRules(lang);
  for (const unit of Intl.supportedValuesOf('unit'))
    for (const display of ['short', 'narrow', 'long']) {
      const f = new Intl.NumberFormat(lang, {style: 'unit', unit, unitDisplay: display});
      const byCategory = new Map();
      for (const n of SAMPLES) {
        const category = rules.select(n);
        if (!byCategory.has(category)) byCategory.set(category, pattern(f.formatToParts(n)));
      }
      // One pattern for every category is written once, as category `*`.
      const each = [...byCategory].sort(([a], [b]) => (a < b ? -1 : 1));
      if (new Set(each.map(([, p]) => p)).size === 1) lines.push([lang, `${unit}/${display}`, '*', each[0][1]].join('\t'));
      else for (const [category, p] of each) lines.push([lang, `${unit}/${display}`, category, p].join('\t'));
    }
}
const text = `${lines.join('\n')}\n`;
if (process.argv.includes('--check')) {
  if (fs.readFileSync(out, 'utf8') !== text) {
    console.error(`${path.relative(process.cwd(), out)} is out of date: run node scripts/gen-intl-number-patterns.mjs`);
    process.exit(1);
  }
} else {
  fs.writeFileSync(out, text);
  console.log(`wrote ${path.relative(process.cwd(), out)} (${languages.length} languages)`);
}

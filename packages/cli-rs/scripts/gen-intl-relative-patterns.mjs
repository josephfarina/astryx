// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Record the patterns `Intl.RelativeTimeFormat` writes, from the Node the JS
 * CLI runs on (Node 24.22.1, its ICU and CLDR data), into the table the JS
 * engine's RelativeTimeFormat reads (Boa has none). One line per language
 * subtag Node has data for, style, unit and kind: `past:<category>` and
 * `future:<category>` patterns (`*` when one serves every category) with
 * `{0}` where the number goes, and the
 * `auto:<value>` phrases numeric `auto` writes instead (yesterday, now).
 *
 * Usage: node scripts/gen-intl-relative-patterns.mjs [--check]
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import {fileURLToPath} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const out = path.resolve(here, '../src/js/relative_time.tsv');

const NUMBER_PARTS = new Set(['integer', 'decimal', 'fraction', 'group', 'minusSign', 'plusSign']);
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
const languages = Intl.RelativeTimeFormat.supportedLocalesOf(subtags).filter(
  l => new Intl.Locale(l).language === l,
);
const UNITS = ['second', 'minute', 'hour', 'day', 'week', 'month', 'quarter', 'year'];
const SAMPLES = [0, 1, 2, 3, 4, 5, 6, 7, 11, 12, 20, 21, 22, 100, 101, 102, 1000000, 0.5, 1.5];
const AUTO = [-2, -1, -0, 0, 1, 2];

const lines = [];
for (const lang of languages) {
  const rules = new Intl.PluralRules(lang);
  for (const style of ['long', 'short', 'narrow']) {
    const always = new Intl.RelativeTimeFormat(lang, {style, numeric: 'always'});
    const auto = new Intl.RelativeTimeFormat(lang, {style, numeric: 'auto'});
    for (const unit of UNITS) {
      for (const [sign, side] of [[-1, 'past'], [1, 'future']]) {
        const byCategory = new Map();
        for (const n of SAMPLES) {
          const category = rules.select(n);
          if (!byCategory.has(category)) byCategory.set(category, pattern(always.formatToParts(sign * n || (sign < 0 ? -0 : 0), unit)));
        }
        // One pattern for every category is written once, as category `*`.
        const each = [...byCategory].sort(([a], [b]) => (a < b ? -1 : 1));
        if (new Set(each.map(([, p]) => p)).size === 1) lines.push([lang, style, unit, `${side}:*`, each[0][1]].join('\t'));
        else for (const [category, p] of each) lines.push([lang, style, unit, `${side}:${category}`, p].join('\t'));
      }
      for (const v of AUTO) {
        const phrase = auto.format(v, unit);
        if (phrase !== always.format(v, unit)) lines.push([lang, style, unit, `auto:${Object.is(v, -0) ? '-0' : v}`, phrase].join('\t'));
      }
    }
  }
}
const text = `${lines.join('\n')}\n`;
if (process.argv.includes('--check')) {
  if (fs.readFileSync(out, 'utf8') !== text) {
    console.error(`${path.relative(process.cwd(), out)} is out of date: run node scripts/gen-intl-relative-patterns.mjs`);
    process.exit(1);
  }
} else {
  fs.writeFileSync(out, text);
  console.log(`wrote ${path.relative(process.cwd(), out)} (${languages.length} languages)`);
}

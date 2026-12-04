// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Record what the JS CLI's setting-effects reader answers for each case of
 * src/commands/theme_build/setting_effects_cases.json (a list of component
 * rule lists, as Core generates them, and hand-written edge cases), so the
 * Rust port is tested against it: `declarationsOf(rules)`, and the issues
 * `settingEffectIssues` finds with a fixed `writtenAt`, as
 * `settingIssueEntries` reports them.
 *
 * Usage: node scripts/record-setting-effects.mjs [--cli <packages/cli with node_modules>]
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const crate = path.resolve(here, '..');
const argIdx = process.argv.indexOf('--cli');
const cliRoot =
  argIdx > 0 ? path.resolve(process.argv[argIdx + 1]) : path.resolve(crate, '..', 'cli');
const effects = await import(
  pathToFileURL(path.join(cliRoot, 'api', 'theme', 'build', 'setting-effects.mjs')).href
);

/** @param {string} p */
const camel = p =>
  p.startsWith('--')
    ? p
    : p.replace(/^-([a-z])/, (_, c) => c.toUpperCase()).replace(/-([a-z])/g, (_, c) => c.toUpperCase());

/**
 * The fixed answer of where a declaration is written: at its block's key
 * path; by the theme's own source (0) at rest, by the theme it extends (1)
 * in a variant or state, and by no source when its value reads a variable.
 * @param {any} at
 */
const writtenAt = at =>
  at.value.includes('var(')
    ? null
    : {
        path: [
          'components',
          at.part,
          at.key,
          ...(at.state || at.element ? [`${at.state ?? ''}${at.element ?? ''}`] : []),
          camel(at.property),
        ],
        layer: at.key === 'base' && !at.state ? 0 : 1,
      };

const file = path.join(crate, 'src', 'commands', 'theme_build', 'setting_effects_cases.json');
const {cases} = JSON.parse(fs.readFileSync(file, 'utf8'));
const out = cases.map(({name, rules}) => ({
  name,
  rules,
  decls: effects.declarationsOf(rules).map(d => ({...d, at: {...d.at, attrs: [...d.at.attrs]}})),
  entries: effects.settingIssueEntries(effects.settingEffectIssues(rules, writtenAt)),
}));
fs.writeFileSync(file, `${JSON.stringify({cases: out})}\n`);
console.log(`recorded ${out.length} cases in ${path.relative(crate, file)}`);

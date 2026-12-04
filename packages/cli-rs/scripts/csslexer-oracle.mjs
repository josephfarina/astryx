// Copyright (c) Meta Platforms, Inc. and affiliates.

// Record css-tree's own answers for the Rust port in src/css (its value
// parser, its definition syntax and its lexer) into
// src/css/testdata/csslexer.json: a hash of the answers for each property
// and each type, with a sample of answers in full. The Rust test makes the
// same inputs and compares.
//
// Inputs: every property of css-tree's lexer and of its fork with the
// current specifications' grammar, matched against a pool of values
// (numbers, units, colors, var(), calc(), fonts, keywords, typos, broken
// values), its own grammar's keywords with typos of them, and values made
// from its grammar; every type against the pool; every grammar parsed and
// written back.
//
// Usage: node scripts/csslexer-oracle.mjs [packages/cli] [--full <file>]
//   --full also writes every answer, one a line, for a diff.

import {createHash} from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {createRequire} from 'node:module';
import {fileURLToPath} from 'node:url';

const crate = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const fullAt = args.indexOf('--full');
const fullFile = fullAt >= 0 ? args.splice(fullAt, 2)[1] : null;
const cliRoot = path.resolve(args[0] ?? path.join(crate, '..', 'cli'));
const require = createRequire(path.join(cliRoot, 'package.json'));
const csstree = require('css-tree');
const patches = require('@csstools/css-syntax-patches-for-csstree').next;
const {definitionSyntax} = csstree;
const base = csstree.lexer;
const current = csstree.fork(patches).lexer;

const sha = text => createHash('sha256').update(text).digest('hex').slice(0, 16);
const J = JSON.stringify;

// --- the value pool, shared by the Rust test (src/css/testdata/pool.txt) ---
const pool = fs
  .readFileSync(path.join(crate, 'src', 'css', 'testdata', 'pool.txt'), 'utf8')
  .split('\n')
  .filter(l => l !== '')
  .map(l => JSON.parse(l));

// --- answers, written the same way by the Rust test ---

/** Each node of a parsed value, in order, numbered. */
function numbering(ast) {
  const ids = new Map();
  const visit = n => {
    ids.set(n, ids.size);
    if (n.children) n.children.forEach(visit);
  };
  visit(ast);
  return ids;
}

const syn = s => (s ? `${s.type}:${s.name ?? definitionSyntax.generate(s)}` : '_');
const pos = p => `${p.offset},${p.line},${p.column}`;

function tree(m, ids) {
  if (m.match) return `{${syn(m.syntax)}${m.match.map(c => tree(c, ids)).join('')}}`;
  return `(${syn(m.syntax)} ${J(m.token)} ${m.node ? ids.get(m.node) : '-'})`;
}

function answer(fn, ast) {
  let r;
  try {
    r = fn(ast);
  } catch (e) {
    return `T ${J(String(e.message))}`;
  }
  const it = r.iterations === undefined ? '-' : r.iterations;
  if (r.error) {
    const e = r.error;
    if (e.name === 'SyntaxMatchError')
      return `E ${e.name} ${it} ${J(e.rawMessage)} ${J(e.syntax)} ${J(e.css)} ${e.mismatchOffset} ${e.mismatchLength} ${pos(e.loc.start)} ${pos(e.loc.end)}`;
    if (e.name === 'SyntaxReferenceError') return `E ${e.name} ${it} ${J(e.message)} ${J(e.reference ?? null)}`;
    return `E ${e.name} ${it} ${J(e.message)}`;
  }
  return `M ${it} ${tree(r.matched, numbering(ast))}`;
}

const parsed = new Map();
function parse(v) {
  if (!parsed.has(v)) {
    let ast = null;
    try {
      ast = csstree.parse(v, {context: 'value'});
    } catch {}
    parsed.set(v, ast);
  }
  return parsed.get(v);
}

function matchLine(fn, v) {
  const ast = parse(v);
  return ast ? answer(fn, ast) : 'P';
}

// --- per-property inputs ---

/** Each keyword a grammar reaches, through the types and properties it names. */
function keywords(lexer, syntax) {
  const seen = new Set();
  const words = new Set();
  const walk = s => {
    if (!s) return;
    definitionSyntax.walk(s, n => {
      if (n.type === 'Keyword') words.add(n.name);
      else if ((n.type === 'Type' || n.type === 'Property') && !seen.has(`${n.type}:${n.name}`)) {
        seen.add(`${n.type}:${n.name}`);
        walk((n.type === 'Type' ? lexer.types : lexer.properties)[n.name]?.syntax);
      }
    });
  };
  walk(syntax);
  return [...words];
}

/** The keyword inputs of a property: its first 24 keywords and three typos of each of the first 8. */
function keywordInputs(words) {
  const out = words.slice(0, 24);
  for (const w of words.slice(0, 8)) out.push(w.toUpperCase(), w.slice(0, -1), `${w}s`);
  return out;
}

// Values made from a grammar, by a seeded walk.
let seed = 1;
const rand = n => {
  seed = (seed * 1103515245 + 12345) % 2147483648;
  return seed % n;
};
const SAMPLE = {
  length: ['0', '1px', '2em', '-3rem', '50vw'],
  'length-percentage': ['10%', '4px'],
  percentage: ['25%', '100%'],
  number: ['0', '1.5', '-2'],
  integer: ['1', '3', '-1'],
  angle: ['45deg', '1turn'],
  time: ['200ms', '1s'],
  color: ['red', '#0af', 'rgb(1 2 3)', 'transparent'],
  string: ['"a"'],
  url: ['url(x.png)'],
  'custom-ident': ['foo', 'bar-baz'],
  'dashed-ident': ['--x'],
  ident: ['ident'],
  image: ['url(a.png)', 'linear-gradient(red, blue)'],
  'family-name': ['Arial', '"Open Sans"'],
  'generic-family': ['serif', 'monospace'],
};
function make(lexer, s, depth) {
  if (!s) return '';
  switch (s.type) {
    case 'Group': {
      if (s.combinator === '|') return make(lexer, s.terms[rand(s.terms.length)], depth);
      const terms = s.combinator === ' ' ? s.terms : s.terms.filter(() => rand(3) > 0);
      const use = terms.length ? terms : s.terms.slice(0, 1);
      return use.map(t => make(lexer, t, depth)).filter(Boolean).join(' ');
    }
    case 'Multiplier': {
      const n = Math.max(s.min, Math.min(s.max || s.min + 2, s.min + rand(3)));
      const parts = [];
      for (let i = 0; i < n; i++) parts.push(make(lexer, s.term, depth));
      return parts.filter(Boolean).join(s.comma ? ', ' : ' ');
    }
    case 'Keyword':
      return s.name;
    case 'Function':
      return `${s.name}(`;
    case 'Token':
    case 'String':
      return s.type === 'String' ? s.value.slice(1, -1) : s.value;
    case 'Comma':
      return ',';
    case 'Type':
    case 'Property': {
      const own = s.type === 'Type' && SAMPLE[s.name];
      if (own) return own[rand(own.length)];
      if (depth > 6) return '';
      const d = (s.type === 'Type' ? lexer.types : lexer.properties)[s.name];
      return d?.syntax ? make(lexer, d.syntax, depth + 1) : '';
    }
    default:
      return '';
  }
}
function madeValues(lexer, syntax) {
  const out = new Set();
  for (let i = 0; i < 24 && out.size < 10; i++) {
    const v = make(lexer, syntax, 0).replace(/\(\s+/g, '(').replace(/\s+\)/g, ')').trim();
    if (v) out.add(v);
  }
  return [...out];
}

// --- the recording ---

const full = [];
const groups = [];
function group(name, lines) {
  full.push(`## ${name}`, ...lines);
  groups.push({name, sha256: sha(lines.join('\n')), lines: lines.length, sample: lines[1]?.slice(0, 160) ?? ''});
}

// Definition syntax: every grammar both lexers hold, parsed and written back.
for (const [label, lexer] of [
  ['base', base],
  ['current', current],
]) {
  for (const dict of ['types', 'properties']) {
    const lines = [];
    for (const [name, d] of Object.entries(lexer[dict])) {
      let line;
      try {
        const s = d.syntax;
        if (!s) line = `${name} -`;
        else {
          const kinds = [];
          definitionSyntax.walk(s, n => kinds.push(n.type));
          line = `${name} ${J(definitionSyntax.generate(s))} ${J(definitionSyntax.generate(s, {compact: true}))} ${kinds.join(',')}`;
        }
      } catch (e) {
        line = `${name} T ${J(e.message)}`;
      }
      lines.push(line);
    }
    group(`syntax ${label} ${dict}`, lines);
  }
}

// Values: each pool value parsed with positions and written back.
{
  const lines = [];
  for (const v of pool) {
    let ast;
    try {
      ast = csstree.parse(v, {context: 'value', positions: true});
    } catch (e) {
      lines.push('P');
      continue;
    }
    const parts = [];
    const visit = n => {
      const loc = n.loc ? `${pos(n.loc.start)}-${pos(n.loc.end)}` : '-';
      const own = n.name ?? n.value ?? '';
      parts.push(`${n.type}${n.unit !== undefined ? `/${n.unit}` : ''} ${J(own)} ${loc}`);
      if (n.children) n.children.forEach(visit);
    };
    visit(ast);
    lines.push(`${J(csstree.generate(ast))} ${parts.join(' ')}`);
  }
  group('parse', lines);
}

// Properties.
const names = [...new Set([...Object.keys(base.properties), ...Object.keys(current.properties)])];
const extra = {};
for (const name of names) {
  const lines = [];
  const words = keywords(base, base.properties[name]?.syntax);
  const made = base.properties[name]?.syntax ? madeValues(base, base.properties[name].syntax) : [];
  extra[name] = made;
  lines.push(`keywords ${J(words)}`);
  const inputs = [...pool, ...keywordInputs(words), ...made];
  for (const v of inputs) lines.push(matchLine(ast => base.matchProperty(name, ast), v));
  const cur = current.properties[name]?.syntax;
  const own = base.properties[name]?.syntax;
  if (cur && (!own || definitionSyntax.generate(cur) !== definitionSyntax.generate(own)))
    for (const v of inputs) lines.push(matchLine(ast => current.matchProperty(name, ast), v));
  // lexer.match with the grammar as text, for the first values of the pool.
  if (base.properties[name]?.syntax) {
    const text = definitionSyntax.generate(base.properties[name].syntax);
    for (const v of pool.slice(0, 40)) lines.push(matchLine(ast => base.match(text, ast), v));
  }
  group(`property ${name}`, lines);
}

// Types.
for (const name of Object.keys(current.types)) {
  const lines = [];
  for (const v of pool) lines.push(matchLine(ast => base.matchType(name, ast), v));
  if (current.types[name] !== undefined && name in base.types) {
    const a = current.types[name].syntax;
    const b = base.types[name].syntax;
    if (a && b && definitionSyntax.generate(a) !== definitionSyntax.generate(b))
      for (const v of pool) lines.push(matchLine(ast => current.matchType(name, ast), v));
  } else for (const v of pool) lines.push(matchLine(ast => current.matchType(name, ast), v));
  group(`type ${name}`, lines);
}

// Unknown names and odd property names.
{
  const lines = [];
  for (const p of ['colour', '--x', '-webkit-box-shadow', '-moz-margin-start', '*zoom', '_width', 'COLOR', 'Margin', '-webkit-', 'unknown'])
    for (const v of ['red', '1px', 'inherit', 'auto'])
      lines.push(matchLine(ast => base.matchProperty(p, ast), v));
  for (const ty of ['nope', 'Color', 'length()'])
    lines.push(matchLine(ast => base.matchType(ty, ast), '1px'));
  for (const g of ['<length> | auto', '[ a | b ]#', 'a && b && c && d && e && f && g', 'a || b || c || d || e || f || g', '<number [0,1]>', '<nope>', '<length>{2,}', 'foo( <number> )'])
    for (const v of ['1px', 'a b', 'g f e d c b a', 'a, b', '0.5', '2', 'foo(1)', 'auto', '1px 2px 3px'])
      lines.push(matchLine(ast => base.match(g, ast), v));
  // Strings, not trees: the lexer tokenizes them itself.
  for (const v of ['1px solid red', 'red', 'bold 12px/1.5 serif', ''])
    lines.push(answer(s => base.matchProperty('border', s), v), answer(s => base.matchProperty('font', s), v));
  // Positions: a mismatch's place from the nodes' locations.
  for (const v of pool.slice(0, 120)) {
    let ast;
    try {
      ast = csstree.parse(v, {context: 'value', positions: true});
    } catch {
      lines.push('P');
      continue;
    }
    lines.push(answer(a => base.matchProperty('font', a), ast), answer(a => base.matchProperty('margin', a), ast));
  }
  group('misc', lines);
}

// Grammars that do not parse.
{
  const lines = [];
  for (const g of ['a |', '| a', 'a | | b', '<length', "<'color", '[ a ', 'a{1', "'x", '<number [0,]>', '<x [a,1]>', 'a&b', 'a ]', '{1}', '<boolean-expr[ <test> ]>', 'a+#', 'a{1,2}?', 'a#?', 'f( a b ) c', "<'a'>#", '@media x', '<number [-∞,∞]>', '<angle [-90deg,90deg]>'])
    try {
      const s = definitionSyntax.parse(g);
      lines.push(`${J(definitionSyntax.generate(s))}`);
    } catch (e) {
      lines.push(`T ${J(e.rawMessage ?? e.message)} ${e.offset}`);
    }
  group('definition syntax', lines);
}

const out = {
  cssTree: require('css-tree/package.json').version,
  made: extra,
  groups,
};
const file = path.join(crate, 'src', 'css', 'testdata', 'csslexer.json');
fs.writeFileSync(file, `{"cssTree": ${J(out.cssTree)},\n"made": ${J(out.made)},\n"groups": [\n${groups.map(g => J(g)).join(',\n')}\n]}\n`);
if (fullFile) fs.writeFileSync(fullFile, `${full.join('\n')}\n`);
console.log(`wrote ${path.relative(crate, file)}: ${groups.length} groups, ${groups.reduce((n, g) => n + g.lines, 0)} answers`);

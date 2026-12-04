// Copyright (c) Meta Platforms, Inc. and affiliates.

// Test oracle only: compiles every source under
// src/js/babel_print/testdata/corpus with @babel/core as theme build compiles
// a local TypeScript or JSX module (api/theme/build/self-contained.mjs
// compileOptions, and its import rewrite with the map in rewrites.json), and
// records each result, so the Rust unit test can prove babel_print equal.
// Usage: node scripts/babel-oracle.mjs [--cli <packages/cli with node_modules>]
import * as fs from 'node:fs';
import * as path from 'node:path';
import {createRequire} from 'node:module';
import {fileURLToPath} from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const crate = path.resolve(here, '..');
const argIdx = process.argv.indexOf('--cli');
const cliRoot =
  argIdx > 0 ? path.resolve(process.argv[argIdx + 1]) : path.resolve(crate, '..', 'cli');
const require = createRequire(path.join(cliRoot, 'package.json'));
const babel = require('@babel/core');
const plugins = {
  typescript: require.resolve('@babel/plugin-transform-typescript'),
  jsx: require.resolve('@babel/plugin-transform-react-jsx'),
};

const data = path.join(crate, 'src', 'js', 'babel_print', 'testdata');
const corpus = path.join(data, 'corpus');
const rewritesFile = path.join(data, 'rewrites.json');
const rewrites = fs.existsSync(rewritesFile) ? JSON.parse(fs.readFileSync(rewritesFile, 'utf8')) : {};

function rewriteImports(rewrite) {
  return () => ({
    visitor: {
      StringLiteral(p) {
        const to = rewrite.get(p.node.value);
        if (!to) return;
        const parent = p.parent;
        const isSource =
          ((parent.type === 'ImportDeclaration' ||
            parent.type === 'ExportNamedDeclaration' ||
            parent.type === 'ExportAllDeclaration') &&
            parent.source === p.node) ||
          parent.type === 'ImportExpression' ||
          (parent.type === 'CallExpression' && parent.callee?.type === 'Import');
        if (isSource) p.node.value = to;
      },
    },
  });
}

const out = {};
for (const name of fs.readdirSync(corpus).sort()) {
  const file = path.join(corpus, name);
  const jsx = /\.(?:tsx|jsx)$/i.test(file);
  const source = fs.readFileSync(file, 'utf8');
  const rewrite = new Map(Object.entries(rewrites[name] ?? {}));
  try {
    const result = babel.transformSync(source, {
      filename: file,
      babelrc: false,
      configFile: false,
      browserslistConfigFile: false,
      sourceType: 'module',
      compact: false,
      plugins: [
        ...(/\.[cm]?tsx?$/i.test(file)
          ? [[plugins.typescript, {isTSX: jsx, allExtensions: true, onlyRemoveTypeImports: false}]]
          : []),
        ...(jsx ? [[plugins.jsx, {runtime: 'automatic'}]] : []),
        rewriteImports(rewrite),
      ],
    });
    out[name] = {code: result?.code ?? ''};
  } catch (e) {
    out[name] = {error: String(e.message).split('\n')[0].replace(file, name)};
  }
}
fs.writeFileSync(path.join(data, 'expected.json'), `${JSON.stringify(out, null, 1)}\n`);
console.log(`recorded ${Object.keys(out).length} sources`);

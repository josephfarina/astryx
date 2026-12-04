// Discovery: ignore files whose patterns use bracket expressions, and
// integration packages whose manifest declares a themeProvider (usable, with
// parts this CLI drops, or wholly unusable), one project per subfolder.
import * as fs from 'node:fs';
import * as path from 'node:path';

const THEME_DOC =
  "/** @type {import('@astryxdesign/cli/authoring').ThemeDoc} */\nexport default {type: 'theme', name: 'ocean', displayName: 'Ocean', description: 'A zorblax blue.', maintained: true};\n";

const MANIFESTS = {
  // Every part usable: theme add shows the wiring that passes the theme.
  tp: "export default {\n  themes: './themes',\n  themeProvider: {export: 'TpProvider', from: '@acme/tp/provider', themeProp: 'theme', modeProp: 'mode'},\n};\n",
  // Parts this CLI drops, an inner key it does not know, and a bad installGuidance.
  tpparts: "export default {\n  themes: './themes',\n  themeProvider: {export: 'TpProvider', from: '@acme/tp/provider', themeProp: '1theme', modeProp: 'mode', extra: true},\n  installGuidance: '',\n  logo: {light: './logo.svg'},\n};\n",
  // A modeProp with no themeProp beside it.
  tpmode: "export default {\n  themes: './themes',\n  themeProvider: {export: 'TpProvider', from: '@acme/tp/provider', modeProp: 'mode'},\n};\n",
  // An export that names no component: the whole hint is dropped.
  tpdrop: "export default {\n  themes: './themes',\n  themeProvider: {export: 'tpProvider', from: '@acme/tp/provider'},\n};\n",
  // Not an object at all.
  tpnone: "export default {\n  themes: './themes',\n  themeProvider: 'TpProvider',\n};\n",
};

/** The `@acme/tp` package files, with the given manifest. */
function tpFiles(manifest) {
  return {
    'package.json': JSON.stringify({
      name: '@acme/tp',
      version: '1.0.0',
      exports: {'./provider': './provider.js', './themes/ocean': './themes/ocean/ocean.js', './themes/ocean.css': './themes/ocean/ocean.css'},
    }),
    'astryx.integration.mjs': manifest,
    'provider.js': 'export function TpProvider({children}) { return children; }\n',
    'themes/ocean/oceanTheme.ts': 'export const oceanTheme = {};\n',
    'themes/ocean/oceanTheme.doc.mjs': THEME_DOC,
    'themes/ocean/ocean.js': "import './ocean.css';\nexport const oceanTheme = {name: 'ocean'};\n",
    'themes/ocean/ocean.css': '[data-astryx-theme="ocean"] { --color-primary: #0a6cff; }\n',
    'logo.svg': '<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>\n',
  };
}

// Each pattern is anchored to the root CLAUDE.md, so .claude/CLAUDE.md stays
// unignored: init keeps that copy exactly when the root one is ignored.
const IGNORES = {
  // A reversed range keeps its lower bound, as git reads it.
  igrange: '/CLAUDE.m[d-a]\n',
  // A POSIX class name.
  igclass: '/CLAUDE[[:punct:]]md\n',
  // A `]` right after `[` is a member, not the end.
  igbracket: '/[]C]LAUDE.md\n',
  // An unknown class, and an unterminated bracket, match nothing.
  ignomatch: '/CLAUDE[[:nope:]]md\n/CLAUDE.md[\n',
  // A negated class in a negation takes the file back.
  ignegated: '/CLAUDE.md\n!/[!a-z]LAUDE.md\n',
  // An escaped ordinary letter is that letter.
  igescape: '/CLAU\\DE.md\n',
};

export default async function (dir, h) {
  for (const [name, manifest] of Object.entries(MANIFESTS)) {
    // An app that depends on the package (autolinked).
    const d = path.join(dir, name);
    h.makeApp(d, {name});
    const pj = JSON.parse(fs.readFileSync(path.join(d, 'package.json'), 'utf8'));
    pj.dependencies['@acme/tp'] = '1.0.0';
    h.writeJson(path.join(d, 'package.json'), pj);
    for (const [rel, text] of Object.entries(tpFiles(manifest))) h.writeFile(path.join(d, 'node_modules/@acme/tp', rel), text);
    // The package itself, as its author works in it.
    const a = path.join(dir, `${name}-author`);
    for (const [rel, text] of Object.entries(tpFiles(manifest))) h.writeFile(path.join(a, rel), text);
    h.copyPackage(h.PKG('core'), path.join(a, 'node_modules/@astryxdesign/core'));
  }
  for (const [name, gitignore] of Object.entries(IGNORES)) {
    const root = path.join(dir, name);
    h.writeJson(path.join(root, 'package.json'), {name, version: '1.0.0', dependencies: {'@astryxdesign/core': h.CORE_VERSION}});
    h.writeFile(path.join(root, 'CLAUDE.md'), '# Notes\n\n<!-- ASTRYX:START -->\nold\n<!-- ASTRYX:END -->\n');
    h.writeFile(path.join(root, '.claude/CLAUDE.md'), '<!-- ASTRYX:START -->\nold\n<!-- ASTRYX:END -->\n');
    h.writeFile(path.join(root, '.gitignore'), gitignore);
  }
}

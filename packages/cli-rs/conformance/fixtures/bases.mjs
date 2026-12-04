// Projects whose run reads a base other than Core, one per folder:
// - onlybase: no Core; one installed base (@acme/base) with an integration
//   that builds on it (@acme/addon) and one that builds on Core (@acme/corekit).
// - withcore: Core and the same packages; Core answers unless --base names the base.
// - twobases: two bases and no Core, so no base resolves without --base.
// - authoring: the cwd is an integration package that builds on @acme/base.
// - selfbase: the cwd is the base package itself.
// - broken: a base whose manifest does not load, and a package that declares no base.
import * as path from 'node:path';

function writeBase(nodeModules, h, name, {version = '2.0.0', extraManifest = ''} = {}) {
  const dir = path.join(nodeModules, ...name.split('/'));
  h.writeJson(path.join(dir, 'package.json'), {name, version, exports: {'.': './components/index.mjs'}});
  h.writeFile(
    path.join(dir, 'astryx.integration.mjs'),
    `export default {base: {adapters: {themes: './adapters/themes.mjs', nope: './x.mjs'}}, components: './components', docs: './docs', templates: './templates'${extraManifest}};\n`,
  );
  h.writeFile(path.join(dir, 'adapters/themes.mjs'), 'export function compile() { return null; }\n');
  h.writeFile(path.join(dir, 'components/index.mjs'), "export {BaseButton} from './BaseButton.mjs';\n");
  h.writeFile(path.join(dir, 'components/BaseButton.mjs'), 'export function BaseButton() { return null; }\n');
  h.writeFile(
    path.join(dir, 'components/BaseButton.doc.mjs'),
    "export default {type: 'component', name: 'BaseButton', displayName: 'Base Button', category: 'Actions', usage: {description: 'A button from the base. See {@link generic:theme} and {@link generic:base-guide}.'}, props: [{name: 'label', type: 'string', description: 'The label.'}]};\n",
  );
  h.writeFile(
    path.join(dir, 'docs/base-guide.doc.mjs'),
    "export default {type: 'generic', name: 'base-guide', title: 'Base guide', description: 'How to build with the base. See {@link generic:spacing}.', sections: [{title: 'Overview', content: [{type: 'prose', text: 'Use {@link component:BaseButton}; Core topics such as {@link generic:tokens} are not here.'}]}]};\n",
  );
  h.writeFile(path.join(dir, 'templates/base-hero.tsx'), "import {BaseButton} from '@acme/base';\n\nexport default function BaseHero() { return <BaseButton label=\"Go\" />; }\n");
  h.writeFile(path.join(dir, 'templates/base-hero.doc.mjs'), "export default {type: 'block', name: 'Base hero', description: 'A hero block made of base parts.', componentsUsed: ['BaseButton']};\n");
}

function writeAddon(nodeModules, h, name, peers) {
  const dir = path.join(nodeModules, ...name.split('/'));
  h.writeJson(path.join(dir, 'package.json'), {name, version: '1.0.0', ...(peers ? {peerDependencies: peers} : {})});
  h.writeFile(path.join(dir, 'astryx.integration.mjs'), "export default {components: './components', docs: './docs'};\n");
  const component = name.endsWith('addon') ? 'AddonPanel' : 'CoreKitCard';
  h.writeFile(path.join(dir, `components/${component}.tsx`), `export function ${component}() { return null; }\n`);
  h.writeFile(
    path.join(dir, `components/${component}.doc.mjs`),
    `export default {type: 'component', name: '${component}', category: 'Layout', usage: {description: 'A panel from ${name}.'}, props: []};\n`,
  );
  const topic = name.endsWith('addon') ? 'addon-notes' : 'corekit-notes';
  h.writeFile(
    path.join(dir, `docs/${topic}.doc.mjs`),
    `export default {type: 'generic', name: '${topic}', title: 'Notes from ${name}', description: 'Notes.', sections: [{title: 'Overview', content: [{type: 'prose', text: 'Hello.'}]}]};\n`,
  );
}

function writeProject(dir, h, {core, deps}) {
  if (core) h.makeApp(dir, {name: path.basename(dir)});
  else h.writeFile(path.join(dir, 'src/App.tsx'), "import {BaseButton} from '@acme/base';\n\nexport default function App() {\n  return <BaseButton label=\"Hi\" />;\n}\n");
  h.writeJson(path.join(dir, 'package.json'), {
    name: path.basename(dir),
    version: '1.0.0',
    private: true,
    dependencies: {...(core ? {'@astryxdesign/core': h.CORE_VERSION} : {}), ...deps},
  });
}

export default function (root, h) {
  const deps = {'@acme/base': '2.0.0', '@acme/addon': '1.0.0', '@acme/corekit': '1.0.0'};
  for (const [folder, core] of [['onlybase', false], ['withcore', true]]) {
    const dir = path.join(root, folder);
    writeProject(dir, h, {core, deps});
    const nm = path.join(dir, 'node_modules');
    writeBase(nm, h, '@acme/base');
    writeAddon(nm, h, '@acme/addon', {'@acme/base': '^2.0.0'});
    writeAddon(nm, h, '@acme/corekit', null);
  }

  const two = path.join(root, 'twobases');
  writeProject(two, h, {core: false, deps: {'@acme/base': '2.0.0', '@other/base': '1.0.0'}});
  writeBase(path.join(two, 'node_modules'), h, '@acme/base');
  writeBase(path.join(two, 'node_modules'), h, '@other/base', {version: '1.0.0'});

  const authoring = path.join(root, 'authoring');
  h.writeJson(path.join(authoring, 'package.json'), {name: '@acme/widgets', version: '0.1.0', peerDependencies: {'@acme/base': '^2.0.0'}});
  h.writeFile(path.join(authoring, 'astryx.integration.mjs'), "export default {components: './src/components'};\n");
  h.writeFile(path.join(authoring, 'src/components/WidgetCard.tsx'), 'export function WidgetCard() { return null; }\n');
  h.writeFile(path.join(authoring, 'src/components/WidgetCard.doc.mjs'), "export default {type: 'component', name: 'WidgetCard', category: 'Layout', usage: {description: 'A widget card.'}, props: []};\n");
  writeBase(path.join(authoring, 'node_modules'), h, '@acme/base');
  h.copyPackage(h.PKG('core'), path.join(authoring, 'node_modules/@astryxdesign/core'));

  const selfbase = path.join(root, 'selfbase');
  writeBase(path.dirname(selfbase), h, 'selfbase');
  h.copyPackage(h.PKG('core'), path.join(selfbase, 'node_modules/@astryxdesign/core'));

  const broken = path.join(root, 'broken');
  writeProject(broken, h, {core: true, deps: {'@acme/badbase': '1.0.0', '@acme/plain': '1.0.0'}});
  const bad = path.join(broken, 'node_modules/@acme/badbase');
  h.writeJson(path.join(bad, 'package.json'), {name: '@acme/badbase', version: '1.0.0'});
  h.writeFile(path.join(bad, 'astryx.integration.mjs'), "export default {base: {adapters: 'nope'}};\n");
  const plain = path.join(broken, 'node_modules/@acme/plain');
  h.writeJson(path.join(plain, 'package.json'), {name: '@acme/plain', version: '1.0.0'});
  h.writeFile(path.join(plain, 'astryx.integration.mjs'), "export default {docs: './docs'};\n");
  h.writeFile(path.join(plain, 'docs/plain-notes.doc.mjs'), "export default {type: 'generic', name: 'plain-notes', title: 'Plain notes', description: 'Notes.', sections: [{title: 'Overview', content: [{type: 'prose', text: 'Hi.'}]}]};\n");
}

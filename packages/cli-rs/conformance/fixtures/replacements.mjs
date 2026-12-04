// An integration (@rep/kit, opted in to component replacements) whose
// components replace Core components, one valid and one that names no Core
// component, read inside a project with Core and in a folder outside any
// project, where doctor reads no Core.
import * as path from 'node:path';

function writeKit(nodeModules, h) {
  const dir = path.join(nodeModules, '@rep', 'kit');
  h.writeJson(path.join(dir, 'package.json'), {name: '@rep/kit', version: '1.0.0', peerDependencies: {'@astryxdesign/cli': '>=0.6.7'}});
  h.writeFile(path.join(dir, 'astryx.integration.mjs'), "export default {components: './components'};\n");
  const component = (name, replaces) => {
    h.writeFile(path.join(dir, 'components', `${name}.tsx`), `export function ${name}() { return null; }\n`);
    h.writeFile(
      path.join(dir, 'components', `${name}.doc.mjs`),
      `export default {type: 'component', name: '${name}', category: 'Navigation', replaces: ${JSON.stringify(replaces)}, usage: {description: 'The kit ${name}.'}, props: []};\n`,
    );
  };
  component('KitNav', 'SideNav');
  component('KitThing', 'NoSuchCoreThing');
  component('KitBad', '');
}

export default function (root, h) {
  const inproj = path.join(root, 'inproj');
  h.makeApp(inproj, {name: 'inproj'});
  h.writeJson(path.join(inproj, 'package.json'), {
    name: 'inproj',
    version: '1.0.0',
    private: true,
    dependencies: {'@astryxdesign/core': h.CORE_VERSION, '@rep/kit': '1.0.0'},
  });
  writeKit(path.join(inproj, 'node_modules'), h);

  const outside = path.join(root, 'outside');
  h.writeJson(path.join(outside, 'package.json'), {name: 'outside', version: '1.0.0', private: true, dependencies: {'@rep/kit': '1.0.0'}});
  writeKit(path.join(outside, 'node_modules'), h);
}

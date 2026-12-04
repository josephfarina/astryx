// Core props judged with the project's own TypeScript: a page whose props
// Core takes, unknown props with and without a near documented name, a
// project whose config or build compiles JSX with another runtime, pages
// that find no installed Core, and a project without React's types. Each
// folder is its own project.
import * as fs from 'node:fs';
import * as path from 'node:path';

export default async function (dir, h) {
  const tsconfig = JSON.stringify({compilerOptions: {strict: true, jsx: 'react-jsx', module: 'esnext', moduleResolution: 'bundler', target: 'es2022', skipLibCheck: true}}, null, 2);
  const project = async (name, files, {core = true, config = tsconfig, types = true} = {}) => {
    const d = path.join(dir, name);
    if (core) {
      h.makeApp(d, {name: `props-${name}`});
      fs.rmSync(path.join(d, 'src/App.tsx'));
    } else {
      await h.writeJson(path.join(d, 'package.json'), {name: `props-${name}`, version: '1.0.0', private: true, dependencies: {'@astryxdesign/core': h.CORE_VERSION}});
    }
    h.installDeps(h.REPO, path.join(d, 'node_modules'), types ? ['typescript', '@types/react'] : ['typescript']);
    if (config) await h.writeFile(path.join(d, 'tsconfig.json'), `${config}\n`);
    for (const [rel, text] of Object.entries(files)) await h.writeFile(path.join(d, rel), text);
  };
  await project('pass', {
    'src/App.tsx': "import {Button, Text} from '@astryxdesign/core';\n\nexport default function App() {\n  return (\n    <>\n      <Button label=\"Save\" variant=\"primary\" disabled aria-describedby=\"hint\" />\n      <Text>Saved.</Text>\n    </>\n  );\n}\n",
  });
  await project('unknown', {
    'src/App.tsx': "import {Button} from '@astryxdesign/core';\nimport {Icon} from '@astryxdesign/core/Icon';\n\nexport default function App() {\n  return (\n    <div>\n      <Button label=\"Add\" iconOnly icon={<Icon icon=\"plus\" />} />\n      <Button label=\"Go\" tone=\"loud\" />\n    </div>\n  );\n}\n",
    'src/Other.tsx': "import * as Core from '@astryxdesign/core';\n\nexport function Other() {\n  return <Core.Button label=\"More\" sizes=\"lg\" />;\n}\n",
    'src/App.test.tsx': "import {Button} from '@astryxdesign/core';\n\nexport const t = <Button label=\"x\" nope />;\n",
  }, {config: null});
  await project('runtime', {
    'src/App.tsx': "import {Button} from '@astryxdesign/core';\n\nexport default function App() {\n  return <Button label=\"Hi\" css={{color: 'red'}} />;\n}\n",
  }, {config: JSON.stringify({compilerOptions: {strict: true, jsx: 'react-jsx', jsxImportSource: '@emotion/react', module: 'esnext', moduleResolution: 'bundler'}}, null, 2)});
  await project('build', {
    'src/App.tsx': "import {Button} from '@astryxdesign/core';\n\nexport default function App() {\n  return <Button label=\"Hi\" tone=\"loud\" />;\n}\n",
    'vite.config.ts': "export default {esbuild: {jsxImportSource: '@emotion/react'}};\n",
  });
  await project('notypes', {
    'src/App.tsx': "import {Button} from '@astryxdesign/core';\n\nexport default function App() {\n  return <Button label=\"Hi\" tone=\"loud\" />;\n}\n",
  }, {types: false});
  await project('nocore', {
    'src/App.tsx': "import {Button} from '@astryxdesign/core';\n\nexport default function App() {\n  return <Button label=\"Hi\" tone=\"loud\" />;\n}\n",
  }, {core: false});
}

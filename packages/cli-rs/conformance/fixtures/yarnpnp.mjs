// A Yarn Plug'n'Play app (Yarn 4, `nodeLinker: pnp`): no node_modules; Core
// is linked from vendor/core and found through the project's .pnp.cjs. The
// Yarn release comes from _npm.mjs. Cases run the CLI as a PnP process: env
// NODE_OPTIONS="--require <fixture>/.pnp.cjs", as `yarn` does.
import * as path from 'node:path';
import {run, YARN_VERSION as YARN, yarnBin, yarnEnv} from './_npm.mjs';

function yarnInstall(dir, h) {
  run(process.execPath, [yarnBin(h), 'install'], {cwd: dir, env: yarnEnv(h)});
}

export default function (dir, h) {
  h.copyPackage(h.PKG('core'), path.join(dir, 'vendor/core'));
  h.writeJson(path.join(dir, 'package.json'), {
    name: 'pnp-app',
    version: '1.0.0',
    private: true,
    packageManager: `yarn@${YARN}`,
    dependencies: {'@astryxdesign/core': 'link:./vendor/core'},
  });
  h.writeFile(path.join(dir, '.yarnrc.yml'), 'nodeLinker: pnp\nenableTelemetry: false\n');
  h.writeFile(
    path.join(dir, 'src/App.tsx'),
    "import {Button} from '@astryxdesign/core';\n\nexport default function App() {\n  return <Button label=\"Hi\" />;\n}\n",
  );
  // A folder the project's PnP ignores, and a nested PnP project that does
  // not declare Core.
  h.writeFile(path.join(dir, '.yarn/sdks/README.md'), 'sdks\n');
  yarnInstall(dir, h);
  const nested = path.join(dir, 'tools/other');
  h.writeJson(path.join(nested, 'package.json'), {name: 'other', version: '1.0.0', private: true, packageManager: `yarn@${YARN}`});
  h.writeFile(path.join(nested, '.yarnrc.yml'), 'nodeLinker: pnp\nenableTelemetry: false\n');
  h.writeFile(path.join(nested, 'yarn.lock'), '');
  yarnInstall(nested, h);
}

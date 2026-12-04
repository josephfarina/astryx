// A Yarn Plug'n'Play app whose @astryxdesign/core 0.7.5 lives zipped in
// .yarn/cache, Yarn's default: the CLI reads it through PnP's virtual and
// zip paths. Core's own dependencies are dropped from the packed copy so the
// install needs no registry; its peers make Yarn give it a virtual path.
// Cases run the CLI as Yarn does: NODE_OPTIONS="--require <fixture>/.pnp.cjs
// --experimental-loader <fixture>/.pnp.loader.mjs".
import * as fs from 'node:fs';
import * as path from 'node:path';
import {packedTarball, run, YARN_VERSION as YARN, yarnBin, yarnEnv} from './_npm.mjs';

const CORE = '0.7.5';

export default function (dir, h) {
  const tgz = packedTarball(h, '@astryxdesign/core', CORE);
  const pkgDir = path.join(dir, 'vendor/pkg');
  fs.mkdirSync(pkgDir, {recursive: true});
  run('tar', ['-xzf', tgz, '-C', pkgDir, '--strip-components=1']);
  const pj = JSON.parse(fs.readFileSync(path.join(pkgDir, 'package.json'), 'utf8'));
  delete pj.dependencies;
  delete pj.devDependencies;
  delete pj.scripts;
  fs.writeFileSync(path.join(pkgDir, 'package.json'), `${JSON.stringify(pj, null, 2)}\n`);
  // The tarball's bytes name Yarn's locator hash, and so the cache zip's
  // file name: pack it the same on every build (no clock, owner or umask).
  const tar = path.join(dir, 'vendor/core.tar');
  run('tar', ['-cf', tar, '-C', path.join(dir, 'vendor'), '--sort=name', '--mtime=@499162500', '--owner=0', '--group=0', '--numeric-owner', '--mode=a+rX,u+w,go-w', '--transform', 's,^pkg,package,', 'pkg']);
  run('gzip', ['-n', tar]);
  fs.renameSync(`${tar}.gz`, path.join(dir, 'vendor/core.tgz'));
  fs.rmSync(pkgDir, {recursive: true, force: true});
  h.writeJson(path.join(dir, 'package.json'), {
    name: 'pnpzip-app',
    version: '1.0.0',
    private: true,
    packageManager: `yarn@${YARN}`,
    dependencies: {'@astryxdesign/core': 'file:./vendor/core.tgz'},
  });
  h.writeFile(path.join(dir, '.yarnrc.yml'), 'nodeLinker: pnp\nenableTelemetry: false\n');
  h.writeFile(
    path.join(dir, 'src/App.tsx'),
    "import {Button} from '@astryxdesign/core';\n\nexport default function App() {\n  return <Button label=\"Hi\" />;\n}\n",
  );
  run(process.execPath, [yarnBin(h), 'install'], {cwd: dir, env: yarnEnv(h)});
}

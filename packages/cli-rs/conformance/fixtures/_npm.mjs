// Published npm packages some fixtures need (older Core releases, Yarn),
// cached as tarballs under the conformance data folder. They come from the
// public npm registry, whatever registry the machine's npm config names, so
// every machine builds the same fixtures.
import {spawnSync} from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';

const REGISTRY = 'https://registry.npmjs.org/';
export const YARN_VERSION = '4.5.0';

/** The cache folder, under the conformance data folder. */
export function npmCache(h) {
  return path.join(h.DATA, 'npm-cache');
}

export function run(cmd, args, opts) {
  const r = spawnSync(cmd, args, {encoding: 'utf8', ...opts});
  if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')} failed: ${r.stdout}${r.stderr}`);
  return r;
}

/** The tarball of `name@version`, downloaded once. */
export function packedTarball(h, name, version) {
  const cache = npmCache(h);
  const file = path.join(cache, `${name.replace(/^@/, '').replace('/', '-')}-${version}.tgz`);
  if (fs.existsSync(file)) return file;
  fs.mkdirSync(cache, {recursive: true});
  run('npm', ['pack', `${name}@${version}`, '--silent', '--registry', REGISTRY, '--pack-destination', cache]);
  if (!fs.existsSync(file)) throw new Error(`npm pack ${name}@${version} wrote no ${path.basename(file)}`);
  return file;
}

/** Unpack a package tarball's contents into `dest`. */
export function unpack(tgz, dest) {
  fs.mkdirSync(dest, {recursive: true});
  run('tar', ['-xzf', tgz, '-C', dest, '--strip-components=1']);
}

/** The Yarn release the Plug'n'Play fixtures install with: its bin/yarn.js. */
export function yarnBin(h) {
  const dir = path.join(npmCache(h), `yarn-${YARN_VERSION}`);
  const bin = path.join(dir, 'bin/yarn.js');
  if (fs.existsSync(bin)) return bin;
  unpack(packedTarball(h, '@yarnpkg/cli-dist', YARN_VERSION), dir);
  return bin;
}

/** The environment a fixture's `yarn install` runs with. */
export function yarnEnv(h) {
  return {
    ...process.env,
    YARN_ENABLE_TELEMETRY: '0',
    YARN_ENABLE_IMMUTABLE_INSTALLS: 'false',
    YARN_ENABLE_GLOBAL_CACHE: 'false',
    YARN_ENABLE_PROGRESS_BARS: 'false',
    YARN_GLOBAL_FOLDER: path.join(npmCache(h), 'yarn-global'),
  };
}

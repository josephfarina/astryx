// Projects whose template copies need packages they lack:
// - guided: an integration (@acme/guided) gives `installGuidance`, so the
//   install step is its line, not the package manager's command.
// - ambiguous: two lockfiles leave the package manager undecided.
// - plain: neither, for the package manager's own command.
import * as path from 'node:path';

const TEMPLATE = `import {Button} from '@astryxdesign/core';
import padStart from 'left-pad';
import {format} from 'date-fns';

export default function Fancy() {
  return <Button label={padStart(format(new Date(0), 'yyyy'), 6)} />;
}
`;

function writeIntegration(dir, h, guidance) {
  const pkg = path.join(dir, 'node_modules', '@acme', 'guided');
  h.writeJson(path.join(pkg, 'package.json'), {name: '@acme/guided', version: '1.0.0'});
  h.writeFile(
    path.join(pkg, 'astryx.integration.mjs'),
    `export default {templates: './templates'${guidance ? `, installGuidance: ${JSON.stringify(guidance)}` : ''}};\n`,
  );
  h.writeFile(path.join(pkg, 'templates', 'fancy.tsx'), TEMPLATE);
  h.writeFile(path.join(pkg, 'templates', 'fancy.doc.mjs'), "export default {type: 'block', name: 'Fancy', description: 'A fancy block.', componentsUsed: ['Button']};\n");
}

function writeApp(dir, h, {guidance, lockfiles}) {
  h.makeApp(dir, {name: path.basename(dir)});
  h.writeJson(path.join(dir, 'package.json'), {
    name: path.basename(dir),
    version: '1.0.0',
    private: true,
    dependencies: {'@astryxdesign/core': h.CORE_VERSION, '@acme/guided': '1.0.0'},
  });
  writeIntegration(dir, h, guidance);
  for (const file of lockfiles) h.writeFile(path.join(dir, file), file.endsWith('.json') ? '{}\n' : '\n');
}

export default function (root, h) {
  writeApp(path.join(root, 'guided'), h, {guidance: 'acme-pm add {packages} --save', lockfiles: []});
  writeApp(path.join(root, 'ambiguous'), h, {guidance: null, lockfiles: ['package-lock.json', 'yarn.lock']});
  writeApp(path.join(root, 'plain'), h, {guidance: null, lockfiles: ['pnpm-lock.yaml']});
}

// Two icon-set packages (glyphs, and marks, whose map also names home) and
// project source that uses the placeholder for a missing icon, imports
// icons from the backup set and from packages that are not installed. Each
// folder is its own project with its own astryx.config.
import * as fs from 'node:fs';
import * as path from 'node:path';

const PLACEHOLDER = `import * as React from 'react';

export const first = MissingIcon;

export function Page() {
  return (
    <div>
      <MissingIcon /* missing icon: calendar, clock */ aria-label="when" />
      <MissingIcon />
    </div>
  );
}

/** Stands in for an icon that no icon set in this project has. Replace each use with a real icon. */
function MissingIcon(props: React.SVGProps<SVGSVGElement>) {
  const labelled =
    props["aria-label"] != null || props['aria-labelledby'] != null;
  return (
    <svg viewBox="0 0 24 24" width="1em" height="1em" fill="none" stroke="currentColor" strokeWidth={1.5}
      aria-hidden={labelled ? undefined : true} role={labelled ? 'img' : undefined} {...props}>
      <rect x="4" y="4" width="16" height="16" rx="2" strokeDasharray="3 2.33" />
    </svg>
  );
}
`;

const IMPORTS = `import {SearchIcon, HomeIcon, TrashSolidIcon} from '@acme/marks';
import type {XIcon} from '@acme/glyphs';
import {GhostIcon} from 'ghost-icons';
import {Thing} from 'unknown-lib';
export {StarIcon} from 'not-there';

export function Bar() {
  return <div><SearchIcon /><HomeIcon /><TrashSolidIcon /><GhostIcon /><Thing /></div>;
}
`;

export default async function (dir, h) {
  const {writeIconPackage, glyphsData} = await import(path.join(h.PKG('cli'), 'test-utils', 'icon-set-fixture.mjs'));
  const project = (name, experimental, files) => {
    const d = path.join(dir, name);
    h.makeApp(d, {name: `icons-${name}`});
    writeIconPackage(path.join(d, 'node_modules', '@acme', 'glyphs'), {});
    const marks = glyphsData();
    writeIconPackage(path.join(d, 'node_modules', '@acme', 'marks'), {name: '@acme/marks', data: {...marks, module: '@acme/marks', map: {...marks.map, home: 'home'}}});
    const pj = JSON.parse(fs.readFileSync(path.join(d, 'package.json'), 'utf8'));
    h.writeJson(path.join(d, 'package.json'), {...pj, dependencies: {...pj.dependencies, '@acme/glyphs': '1.0.0', '@acme/marks': '1.0.0'}});
    h.writeFile(path.join(d, 'astryx.config.mjs'), `export default ${JSON.stringify({integrations: ['@acme/glyphs', '@acme/marks'], experimental})};\n`);
    for (const [rel, text] of Object.entries(files)) h.writeFile(path.join(d, rel), text);
  };
  const files = {'src/Missing.tsx': PLACEHOLDER, 'src/Icons.tsx': IMPORTS};
  project('backup', {iconSet: ['glyphs', 'marks']}, files);
  project('look', {iconSet: ['glyphs', 'marks'], iconVariant: 'solid'}, files);
  project('badlook', {iconSet: ['glyphs', 'marks'], iconVariant: 'bold'}, {});
  project('unlisted', {iconSet: 'glyphs'}, files);
  project('missing', {iconSet: ['glyphs', 'nope']}, {});
  project('clean', {iconSet: ['marks', 'glyphs']}, {'src/Icons.tsx': "import {SearchIcon} from '@acme/marks';\n\nexport const s = <SearchIcon />;\n"});
}

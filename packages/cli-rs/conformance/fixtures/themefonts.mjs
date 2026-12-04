// Apps whose themes name fonts they do not load, one per folder, for the
// next/font recipe theme build prints: an App Router root layout that loads
// next/font itself, one that loads it through a module of its own, one that
// reaches that module through a tsconfig path alias, a Pages Router custom
// App that loads a geist/font entry, and an app with no next/font. Each has a
// small theme family; `broken` has a theme source that imports a package the
// app does not install.
import * as path from 'node:path';

const BASE = `import {defineTheme} from '@astryxdesign/core/theme';
export const fontsBaseTheme = defineTheme({
  name: 'fonts-base',
  tokens: {'--font-family-body': "'Inter', sans-serif", '--font-family-code': "'Geist Mono', monospace"},
});
export default fontsBaseTheme;
`;
const CHILD = `import {defineTheme} from '@astryxdesign/core/theme';
import {fontsBaseTheme} from './base.mjs';
export const fontsDeepTheme = defineTheme({name: 'fonts-deep', extends: fontsBaseTheme, tokens: {'--font-family-heading': "'Lora', serif"}});
export default fontsDeepTheme;
`;

export default function (root, h) {
  const app = (folder, files) => {
    const dir = path.join(root, folder);
    h.makeApp(dir, {name: folder});
    h.writeFile(path.join(dir, 'themes/base.mjs'), BASE);
    h.writeFile(path.join(dir, 'themes/deep.mjs'), CHILD);
    for (const [rel, text] of Object.entries(files)) h.writeFile(path.join(dir, rel), text);
  };
  app('direct', {
    'app/layout.tsx': "import {Inter} from 'next/font/google';\nconst inter = Inter({subsets: ['latin']});\nexport default function RootLayout({children}) { return <html className={inter.className}><body>{children}</body></html>; }\n",
  });
  app('viafile', {
    'src/app/layout.tsx': "import {sans} from './fonts';\nexport default function RootLayout({children}) { return <html className={sans.className}><body>{children}</body></html>; }\n",
    'src/app/fonts.ts': "export {GeistSans as sans} from 'geist/font/sans';\n",
  });
  app('alias', {
    'tsconfig.json': JSON.stringify({compilerOptions: {baseUrl: '.', paths: {'@/*': ['./src/*']}}}, null, 2) + '\n',
    'src/app/layout.tsx': "import {sans} from '@/app/fonts';\nexport default function RootLayout({children}) { return <html className={sans.className}><body>{children}</body></html>; }\n",
    'src/app/fonts.ts': "import localFont from 'next/font/local';\nexport const sans = localFont({src: './Sans.woff2'});\n",
  });
  app('pages', {
    'pages/_app.tsx': "import {GeistSans} from 'geist/font';\nexport default function App({Component, pageProps}) { return <main className={GeistSans.className}><Component {...pageProps} /></main>; }\n",
  });
  app('commented', {
    'app/layout.tsx': "// import {Inter} from 'next/font/google';\nconst note = \"next/font/google\";\nexport default function RootLayout({children}) { return <html><body>{children}</body></html>; }\n",
  });
  app('broken', {
    'themes/needs.mjs': "import {shade} from 'acme-color-helpers';\nexport default {name: 'needs', tokens: {'--color-accent': shade('#123456')}};\n",
  });
}

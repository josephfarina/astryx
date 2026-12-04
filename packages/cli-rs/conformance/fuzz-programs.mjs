// Inputs for fuzz.mjs that put user JavaScript through both CLIs' module
// loaders: generated theme sources (JS and TS, local modules, extends),
// astryx.config files, integration manifests and doc files, written by the
// case's `pre` steps and then read by a command. The values stay plausible so
// most inputs get past validation; the syntax that builds them varies (getters,
// spread, computed keys, template literals, classes, labeled loops, regex
// flags, BigInt, optional chaining, generators, async functions). With
// `broken`, a few sources are also cut short, so the parse errors the two
// CLIs print are compared too.

/** @param {{chance: (p: number) => boolean, pick: <T>(a: T[]) => T, int: (lo: number, hi: number) => number, broken?: boolean}} r */
export function makePrograms({chance, pick, int, broken = false}) {
  /** Cut a source short (a parse error), when broken sources are on. */
  const maybeCut = (text, p) => (broken && chance(p) ? text.slice(0, int(1, text.length - 1)) : text);
  let n = 0;
  const id = p => `${p}${++n}`;

  // ---- string expressions: one value, many spellings ----
  const q = s => pick([`'${s.replace(/\\/g, '\\\\').replace(/'/g, "\\'")}'`, JSON.stringify(s), `\`${s.replace(/[`\\$]/g, c => `\\${c}`)}\``]);
  /** An expression whose value is the string s; decls collects the statements it needs. */
  function strExpr(s, decls, depth = 0) {
    if (depth > 2 || chance(0.35)) return q(s);
    const half = Math.max(1, Math.floor(s.length / 2));
    const a = s.slice(0, half);
    const b = s.slice(half);
    switch (int(0, 21)) {
      case 0:
        return `(${strExpr(a, decls, depth + 1)} + ${strExpr(b, decls, depth + 1)})`;
      case 1:
        return `\`${a.replace(/[`\\$]/g, c => `\\${c}`)}\${${strExpr(b, decls, depth + 1)}}\``;
      case 2: {
        const c = id('C');
        decls.push(`const ${c} = ${strExpr(s, decls, depth + 1)};`);
        return c;
      }
      case 3:
        return `(() => ${strExpr(s, decls, depth + 1)})()`;
      case 4:
        return `[${[...s].map(ch => q(ch)).join(', ')}].join('')`;
      case 5:
        return `({ get v() { return ${strExpr(s, decls, depth + 1)}; } }).v`;
      case 6: {
        const k = id('K');
        decls.push(`class ${k} { static v = ${q(s)}; #p = ${q(b)}; get w() { return ${q(a)} + this.#p; } }`);
        return chance(0.5) ? `${k}.v` : `new ${k}().w`;
      }
      case 7:
        return `(({ a: { b: undefined } })?.a?.b?.c ?? ${strExpr(s, decls, depth + 1)})`;
      case 8:
        return `(1n + ${int(1, 9)}n > 1n ? ${strExpr(s, decls, depth + 1)} : 'x')`;
      case 9: {
        const flags = pick(['g', 'gi', 'iu', 'gs', 'y', 'gd', 'gm', 'u', 'v']);
        return `${q(`@@${s}`)}.replace(/@{2}/${flags}, '')`;
      }
      case 10: {
        const v = id('s');
        return `(() => { let ${v} = ''; outer: for (const ch of ${q(s)}) { for (;;) { ${v} += ch; continue outer; } } return ${v}; })()`;
      }
      case 11:
        return `String.raw\`${s.replace(/[`\\$]/g, c => (c === '\\' ? '\\\\' : `\\${c}`))}\``;
      case 12:
        return `[...(function* () { yield ${q(a)}; yield ${q(b)}; })()].join('')`;
      case 13:
        return `JSON.parse(${q(JSON.stringify(s))})`;
      case 14:
        return `new Map([[${q('k')}, ${strExpr(s, decls, depth + 1)}]]).get('k')`;
      case 15: {
        const v = id('d');
        decls.push(`const {${v} = ${q(s)}} = {};`);
        return v;
      }
      case 16:
        return `(${q(s.toUpperCase())}.toLowerCase() === ${q(s.toLowerCase())} && ${q(s.toUpperCase())} === ${q(s.toUpperCase())} ? ${q(s)} : '')`;
      case 17:
        return `Object.freeze({ v: ${q(s)} }).v`;
      case 18:
        return `((t, ...xs) => t.raw.join('') + xs.join(''))\`${a.replace(/[`\\$]/g, c => `\\${c}`)}\${''}${b.replace(/[`\\$]/g, c => `\\${c}`)}\``;
      case 19:
        return `${q(s)}.padStart(${s.length + int(0, 3)}, ' ').trim()`;
      case 20: {
        const f = id('f');
        decls.push(`function ${f}(x = ${q(s)}) { switch (typeof x) { case 'string': return x; default: return String(x); } }`);
        return `${f}()`;
      }
      default:
        return `Array.from(${q(s)}, (c, i) => c).filter(Boolean).reduce((p, c) => p + c, '')`;
    }
  }

  /** A CSS length whose number is computed (JS number printing reaches the output). */
  function lenExpr(decls) {
    const px = int(0, 64);
    switch (int(0, 7)) {
      case 0:
        return `\`\${${px / 4} * 4}px\``;
      case 1:
        return `String(${px}n) + 'px'`;
      case 2:
        return `(${px} / 16).toFixed(${int(0, 4)}) + 'rem'`;
      case 3:
        return `\`\${Math.max(${px}, ${int(0, 64)})}px\``;
      case 4:
        return `${(px / 3).toPrecision(int(1, 6))} + 'px'`;
      case 5:
        return `(0.1 + 0.2) * ${px} + 'px'`;
      default:
        return strExpr(`${px}px`, decls);
    }
  }

  const COLORS = ['#0064e0', '#ffffff', '#000', '#1c2b33', 'rgb(12 34 56)', 'hsl(210 50% 40%)', 'oklch(0.7 0.1 250)', 'transparent', 'red', 'light-dark(#fff, #111)', 'var(--color-accent)', 'color-mix(in srgb, red 30%, blue)', '#12345678', '#ggg', 'notacolor'];
  const FONTS = ['"Inter", system-ui, sans-serif', "'Fira Sans', sans-serif", 'Georgia, serif', 'JetBrains Mono, monospace', '-apple-system, BlinkMacSystemFont, sans-serif', 'Lobster'];
  const TOKENS = ['--color-accent', '--color-bg', '--color-background-body', '--color-text-primary', '--color-border', '--spacing-4', '--radius-md', '--font-family-body', '--font-family-heading', '--font-family-code', '--shadow-md', '--_private', '--not-a-token', '--color-accent-hover'];
  const COMPONENTS = ['button', 'text', 'heading', 'card', 'badge', 'input', 'link', 'buton', 'dialog', 'avatar'];
  const PROPS = ['backgroundColor', 'color', 'borderRadius', 'paddingBlock', 'paddingInline', 'fontFamily', 'fontWeight', 'boxShadow', 'borderColor', 'gap', 'notACssProp', '--_local'];
  const KEYS = ['base', 'variant:primary', 'variant:secondary', 'size:large', 'size:jumbo', 'tone:fancy', 'type:hero', ':hover', 'variant:primary+size:large', 'type:hero+level:1'];
  const NAMES = ['ocean', 'reef', 'brand', 'my-theme', 'Sunset', 'a/b', '../up', 'théme', 'x'.repeat(40), 'night-v2.1', 'alpha'];

  function tokenValue(tok, decls) {
    if (/font/.test(tok)) return strExpr(pick(FONTS), decls);
    if (/spacing|radius/.test(tok)) return lenExpr(decls);
    if (/shadow/.test(tok)) return strExpr('0 1px 2px rgba(0,0,0,.2)', decls);
    if (chance(0.15)) return `[${strExpr(pick(COLORS), decls)}, ${strExpr(pick(COLORS), decls)}]`;
    return strExpr(pick(COLORS), decls);
  }

  /** Object literal text from [keyText, valueText] pairs, with computed keys, spread and getters. */
  function objText(pairs, decls) {
    const parts = [];
    for (const [k, v] of pairs) {
      const r = int(0, 9);
      if (r === 0) parts.push(`[${strExpr(k, decls)}]: ${v}`);
      else if (r === 1) parts.push(`get ${JSON.stringify(k)}() { return ${v}; }`);
      else if (r === 2) parts.push(`...{ ${JSON.stringify(k)}: ${v} }`);
      else if (r === 3 && /^[A-Za-z_$][\w$]*$/.test(k)) {
        const c = id('v');
        decls.push(`const ${c} = ${v};`);
        parts.push(chance(0.5) ? `${k}: ${c}` : `${JSON.stringify(k)}: ${c}`);
      } else parts.push(`${/^[A-Za-z_$][\w$]*$/.test(k) && chance(0.6) ? k : JSON.stringify(k)}: ${v}`);
    }
    return `{ ${parts.join(', ')} }`;
  }

  function stylesText(decls) {
    const pairs = [];
    for (let i = int(1, 3); i > 0; i--) {
      const p = pick(PROPS);
      pairs.push([p, /radius|padding|gap/i.test(p) ? lenExpr(decls) : /font/i.test(p) ? strExpr(pick(FONTS), decls) : strExpr(pick(COLORS), decls)]);
    }
    if (chance(0.15)) pairs.push([':hover', objText([[pick(PROPS), strExpr(pick(COLORS), decls)]], decls)]);
    return objText(pairs, decls);
  }

  function themeObjectText(decls, {name, extendsExpr}) {
    const pairs = [];
    if (extendsExpr) pairs.push(['extends', extendsExpr]);
    if (name != null) pairs.push(['name', strExpr(name, decls)]);
    const toks = [];
    for (let i = int(chance(0.1) ? 0 : 1, 5); i > 0; i--) {
      const t = pick(TOKENS);
      toks.push([t, tokenValue(t, decls)]);
    }
    if (toks.length || chance(0.8)) pairs.push(['tokens', objText(toks, decls)]);
    if (chance(0.5)) {
      const comps = [];
      for (let i = int(1, 3); i > 0; i--) {
        const variants = [];
        for (let j = int(1, 2); j > 0; j--) variants.push([pick(KEYS), stylesText(decls)]);
        comps.push([pick(COMPONENTS), objText(variants, decls)]);
      }
      pairs.push(['components', objText(comps, decls)]);
    }
    if (chance(0.15)) pairs.push(['typography', `{ heading: { family: ${strExpr(pick(['Playfair Display', 'Inter', 'Lobster']), decls)}, fallbacks: 'Georgia, serif' } }`]);
    if (chance(0.15)) pairs.push(['radius', `{ base: ${int(0, 16)} }`]);
    if (chance(0.1)) pairs.push(['motion', `{ speed: ${q(pick(['fast', 'slow', 'normal', 'warp']))} }`]);
    if (chance(0.1)) pairs.push(['color', `{ accent: ${strExpr(pick(COLORS), decls)} }`]);
    if (chance(0.15)) pairs.push(['onDark', `{ tokens: ${objText([[pick(TOKENS), strExpr(pick(COLORS), decls)]], decls)} }`]);
    if (chance(0.12)) {
      pairs.push([
        'adaptations',
        `{ widthBreakpoints: { md: ${int(300, 900)}, lg: ${int(900, 1600)} }, rules: [{ when: ${pick(["{ contrast: 'more' }", "{ motion: 'reduce' }", "{ width: { from: 'md' } }", "{ pointer: 'coarse', width: { below: 'lg' } }", "{ nope: 1 }"])}, value: { tokens: ${objText([[pick(TOKENS), tokenValue('--spacing-4', decls)]], decls)} } }] }`,
      ]);
    }
    if (chance(0.03)) pairs.push(['extends', String(int(0, 9))]);
    return objText(pairs, decls);
  }

  const TS_HEAD = [
    'type Tokens = Record<string, string | readonly [string, string]>;\n',
    'interface Named { name?: string }\n',
    'enum Mode { Light = "light", Dark = "dark" }\nconst modeName: string = Mode.Light;\n',
    'declare const unused: number;\n',
    'namespace Util { export const id = <T,>(x: T): T => x; }\n',
    'abstract class Base<T> { abstract get(): T; }\n',
  ];

  /**
   * A theme module's text. `ts` adds type syntax; `imports` are lines placed first;
   * `objWrap` turns the object text into the exported expression.
   */
  function themeModule({ts, name, extendsImport, helper}) {
    const decls = [];
    const imports = [];
    let extendsExpr = null;
    if (extendsImport) {
      imports.push(extendsImport.line);
      extendsExpr = extendsImport.expr;
    }
    if (helper) {
      imports.push(helper.line);
      decls.push(`const helperValue = ${helper.expr};`);
    }
    const useDefine = chance(0.45);
    if (useDefine) imports.push(chance(0.85) ? "import {defineTheme} from '@astryxdesign/core/theme';" : "import * as T from '@astryxdesign/core/theme';\nconst {defineTheme} = T;");
    let body = themeObjectText(decls, {name, extendsExpr});
    if (helper) body = body.replace(/^\{ /, "{ ...{ tokens: { '--color-border': helperValue } }, ");
    if (ts && chance(0.5)) body = `(${body}${pick([' as const', ' satisfies Named', ' as any', ''])})`;
    const expr = useDefine ? `defineTheme(${body})` : body;
    let head = ts ? pick(TS_HEAD) : '';
    if (chance(0.15)) head += pick(['"use strict";\n', '// leading comment\n', '/* block */\n', '#!/usr/bin/env node\n'.replace(/.*/, '// not a shebang')]);
    if (chance(0.1)) decls.push(pick(['async function later() { await null; return 1; }', 'const p = (async () => 2)();', 'let i = 0; while (i < 3) { i++; if (i === 2) break; }', 'const sym = Symbol.for("x");', 'const big = 2n ** 64n;', 'const wr = new WeakRef({});', "const re = /(?<word>\\w+)/dg.exec('ab cd');"]));
    let exportText;
    const style = int(0, 5);
    const tsType = ts && chance(0.3) ? ': any' : '';
    if (style === 0) exportText = `export default ${expr};`;
    else if (style === 1) exportText = `const theme${tsType} = ${expr};\nexport default theme;`;
    else if (style === 2) exportText = `export const ${pick(['ocean', 'brand', 'my'])}Theme${tsType} = ${expr};`;
    else if (style === 3) exportText = `const t${tsType} = ${expr};\nexport {t as default};`;
    else if (style === 4) exportText = `export const answer = 42;\nexport const otherTheme${tsType} = ${expr};`;
    else exportText = `function make()${ts ? ': any' : ''} { return ${expr}; }\nexport default make();`;
    let text = `${head}${imports.join('\n')}${imports.length ? '\n' : ''}${decls.join('\n')}${decls.length ? '\n' : ''}${exportText}\n`;
    text = maybeCut(text, 0.03);
    if (chance(0.02)) text = `throw new ${pick(['Error', 'TypeError', 'RangeError'])}(${q(pick(['boom', 'no theme here', '']))});\n${text}`;
    return text;
  }

  /** A theme build (or compile) input in the themes fixture. */
  function themeBuild(experimental) {
    const ts = chance(0.45);
    const ext = ts ? pick(['.ts', '.ts', '.mts', '.tsx']) : pick(['.mjs', '.mjs', '.js']);
    const dir = pick(['gen', 'src/themes', 'themes/gen', 'a b']);
    const file = `${dir}/${id('t')}${ext}`;
    const pre = [];
    let extendsImport = null;
    let helper = null;
    if (chance(0.3)) {
      const pts = chance(0.5);
      const parent = `${dir}/parent${pts ? '.ts' : '.mjs'}`;
      pre.push({write: parent, text: themeModule({ts: pts, name: pick(NAMES)})});
      const spec = `./parent${chance(0.5) ? (pts ? (chance(0.5) ? '.ts' : '') : '.mjs') : ''}`;
      extendsImport = chance(0.5) ? {line: `import parent from '${spec}';`, expr: 'parent'} : {line: `import * as P from '${spec}';`, expr: 'P.default'};
      if (!pts && !spec.endsWith('.mjs')) extendsImport = {line: `import parent from './parent.mjs';`, expr: 'parent'};
    }
    if (chance(0.25)) {
      const hts = chance(0.5);
      const h = `${dir}/lib/values${hts ? '.ts' : '.mjs'}`;
      const d = [];
      const v = strExpr(pick(COLORS), d);
      pre.push({write: h, text: `${hts ? 'export type V = string;\n' : ''}${d.join('\n')}${d.length ? '\n' : ''}export const border${hts ? ': string' : ''} = ${v};\nexport default { border };\n`});
      const spec = `./lib/values${hts ? '' : '.mjs'}`;
      helper = pick([{line: `import {border} from '${spec}';`, expr: 'border'}, {line: `import values from '${spec}';`, expr: 'values.border'}, {line: `import {border as b} from '${spec}';`, expr: 'b'}]);
    }
    pre.push({write: file, text: themeModule({ts, name: chance(0.9) ? pick(NAMES) : null, extendsImport, helper})});
    const files = [file];
    if (chance(0.15)) files.push(pick(['themes/alpha.mjs', 'themes/ocean.ts', pre[0].write, 'nope.mjs']));
    const args = experimental ? ['experimental', 'theme', 'compile', ...files] : ['theme', 'build', ...files];
    if (chance(0.35)) args.push('-o', pick(['out', 'out/x.css', 'dist/']));
    if (chance(0.2)) args.push('--check');
    if (chance(0.08)) args.push('--family');
    if (chance(0.2)) args.push('--json');
    return {args, fixture: 'themes', pre};
  }

  // ---- astryx.config ----
  function configModule(ts) {
    const decls = [];
    const pairs = [];
    if (chance(0.5)) pairs.push(['integrations', `[${pick([["'@acme/kit'"], [], ["'@acme/kit'", "'@acme/kit'"], ["'nope-pkg'"], ["'@astryxdesign/lab'"], ['42']]).map(x => (x.startsWith("'") ? strExpr(x.slice(1, -1), decls) : x)).join(', ')}]`]);
    if (chance(0.3)) pairs.push(['issuesUrl', strExpr(pick(['https://example.com/issues', 'not a url', 'http://x', 'https://github.com/acme/kit/issues/new']), decls)]);
    if (chance(0.3)) pairs.push(['skills', `{ to: ${pick(["'skills'", "'agents-md'", "['skills', './team']", "'./x'", "'bogus'", '7'])} }`]);
    if (chance(0.2)) pairs.push(['experimental', `{ iconSet: ${pick(["'glyphs'", "['glyphs', 'outline']", "'nope'", '[]'])}${chance(0.3) ? ", iconVariant: 'outline'" : ''}${chance(0.2) ? ', xle: { components: { X: { from: 1 } } }' : ''} }`]);
    if (chance(0.15)) pairs.push(['hooks', `{ postCodemod: [{ name: 'fmt', buildCommand: ({files}) => null }] }`]);
    if (chance(0.1)) pairs.push(['debug', '() => {}']);
    if (chance(0.1)) pairs.push(['unknownKey', 'true']);
    if (chance(0.05)) pairs.push(['discover', 'async () => ({ integrations: [] })']);
    const body = objText(pairs, decls);
    const head = ts ? pick(['', "import type {AstryxConfig} from '@astryxdesign/cli';\n", 'type Cfg = {integrations?: string[]};\n']) : '';
    const tsType = ts && head.includes('AstryxConfig') ? ': AstryxConfig' : ts && head.includes('Cfg') ? ': Cfg' : '';
    const exp = pick([`export default ${body};`, `const config${tsType} = ${body};\nexport default config;`, `export default (() => (${body}))();`, `export const config = ${body};`]);
    let text = `${head}${decls.join('\n')}${decls.length ? '\n' : ''}${exp}\n`;
    text = maybeCut(text, 0.04);
    return text;
  }

  function configInput() {
    const ts = chance(0.5);
    const name = `astryx.config.${ts ? pick(['ts', 'mts']) : pick(['mjs', 'js', 'mjs'])}`;
    const fixture = pick(['app', 'app', 'integration', 'large']);
    const pre = [{write: name, text: configModule(ts)}];
    if (chance(0.1)) pre.push({write: `astryx.config.${ts ? 'mjs' : 'ts'}`, text: configModule(!ts)});
    const args = pick([['doctor'], ['component', 'Button'], ['component', '--list'], ['swizzle', 'Button'], ['init'], ['docs'], ['search', 'button'], ['discover'], ['gap-report', 'Button', '--reason', 'x'], ['template', '--list'], ['upgrade', '--from', '0.6.0'], ['experimental', 'icon'], ['theme', 'list']]);
    return {args: [...args, ...(chance(0.25) ? ['--json'] : [])], fixture, pre};
  }

  // ---- integration manifests and doc files ----
  function docModule(kind, name, ts) {
    const decls = [];
    let pairs;
    if (kind === 'component') {
      pairs = [
        ['type', q('component')],
        ['name', strExpr(name, decls)],
        ['category', strExpr(pick(['Layout', 'Actions', 'Data Display', 'Nope']), decls)],
        ['usage', `{ description: ${strExpr(pick(['A widget card.', 'Shows a thing with {@link component:Button}.', 'é ü 按钮', '']), decls)} }`],
        ['props', `[${chance(0.7) ? `{ name: 'title', type: ${q("'a' | 'b'")}, description: ${strExpr('Heading text.', decls)}${chance(0.3) ? ', required: true' : ''} }` : ''}]`],
      ];
      if (chance(0.3)) pairs.push(['keywords', `[${['zorblax', 'card'].map(k => strExpr(k, decls)).join(', ')}]`]);
      if (chance(0.15)) pairs.push(['displayName', strExpr(`${name} Display`, decls)]);
    } else {
      pairs = [
        ['type', q('generic')],
        ['name', strExpr(name, decls)],
        ['title', strExpr(pick(['Widgets', 'Guide ü', '']), decls)],
        ['description', strExpr('Widget guide.', decls)],
        ['sections', `[{ title: ${strExpr('Intro', decls)}, content: [{ type: 'prose', text: ${strExpr(pick(['Hello.', 'See {@link generic:tokens}.', 'Use `code`.']), decls)} }${chance(0.3) ? ", { type: 'code', code: 'x', lang: 'tsx' }" : ''}] }]`],
      ];
    }
    if (chance(0.08)) pairs.pop();
    const body = objText(pairs, decls);
    const exp = pick([`export default ${body};`, `const doc${ts ? ': any' : ''} = ${body};\nexport default doc;`, `export const doc = ${body};`]);
    let text = `${kind === 'component' && !ts ? "/** @type {import('@astryxdesign/cli/authoring').ComponentDoc} */\n" : ''}${decls.join('\n')}${decls.length ? '\n' : ''}${exp}\n`;
    text = maybeCut(text, 0.03);
    return text;
  }

  function manifestModule(ts) {
    const decls = [];
    const pairs = [['components', strExpr(pick(['./src/components', './src/components', './components', './nope']), decls)]];
    if (chance(0.7)) pairs.push(['docs', strExpr(pick(['./docs', './docs', './documentation']), decls)]);
    if (chance(0.2)) pairs.push(['templates', q('./templates')]);
    if (chance(0.1)) pairs.push(['themes', q('./themes')]);
    if (chance(0.1)) pairs.push(['issuesUrl', q(pick(['https://example.com/i', 'nope']))]);
    if (chance(0.08)) pairs.push(['bogus', '1']);
    const body = objText(pairs, decls);
    const exp = pick([`export default ${body};`, `const manifest${ts ? ': any' : ''} = ${body};\nexport default manifest;`, `export default Object.freeze(${body});`]);
    let text = `${decls.join('\n')}${decls.length ? '\n' : ''}${exp}\n`;
    text = maybeCut(text, 0.03);
    return text;
  }

  function integrationInput() {
    const pre = [];
    const authoring = chance(0.6);
    const name = pick(['WidgetCard', 'FancyList', 'Zorb', 'widget-card', 'Ü']);
    const ts = chance(0.4);
    if (authoring) {
      if (chance(0.6)) {
        const mts = chance(0.3);
        pre.push({write: mts ? 'astryx.integration.ts' : 'astryx.integration.mjs', text: manifestModule(mts)});
      }
      if (chance(0.8)) {
        pre.push({write: `src/components/${name}/${name}.tsx`, text: `export function ${name.replace(/\W/g, '')}() { return null; }\n`});
        pre.push({write: `src/components/${name}/${name}.doc.${ts ? 'ts' : 'mjs'}`, text: docModule('component', name, ts)});
      }
      if (chance(0.5)) pre.push({write: `docs/${id('topic')}.doc.${ts ? 'ts' : 'mjs'}`, text: docModule('generic', pick(['widgets', 'guide', 'widgets-two']), ts)});
      const args = pick([['doctor'], ['integration', 'check'], ['integration', 'check', '--strict'], ['integration', 'verify'], ['doctor', 'integration', 'validate', '.'], ['component', name], ['component', '--list'], ['docs'], ['integration', 'pack', '--check']]);
      return {args: [...args, ...(chance(0.25) ? ['--json'] : [])], fixture: 'author', pre};
    }
    const kit = 'node_modules/@acme/kit';
    if (chance(0.5)) pre.push({write: `${kit}/astryx.integration.mjs`, text: manifestModule(false).replace(/\.\/src\/components/g, './components')});
    pre.push({write: `${kit}/components/${name}.doc.${ts ? 'ts' : 'mjs'}`, text: docModule('component', name, ts)});
    if (chance(0.4)) pre.push({write: `${kit}/docs/${id('topic')}.doc.mjs`, text: docModule('generic', pick(['acme-guide', 'acme-more', 'tokens']), false)});
    const args = pick([['component', name], ['component', '--list'], ['docs'], ['search', 'zorblax'], ['doctor'], ['doctor', 'integration', 'validate', '@acme/kit'], ['doctor', 'integration', 'components', '@acme/kit'], ['build', 'a card page']]);
    return {args: [...args, ...(chance(0.25) ? ['--json'] : [])], fixture: 'integration', pre};
  }

  /** One generated input: {args, fixture, pre}, and the command words it runs. */
  return function programInput(experimental) {
    if (experimental) return themeBuild(true);
    const r = int(0, 9);
    if (r < 5) return themeBuild(false);
    if (r < 7) return configInput();
    return integrationInput();
  };
}

// Copyright (c) Meta Platforms, Inc. and affiliates.

/**
 * Compile the theme editor's own data tables (the dials, the part groups,
 * the CSS property names its checks know, the editor CommandDocs' options
 * and examples) into the JSON the Rust `experimental theme editor` embeds.
 * Only data fixed by the CLI's own files goes here: what depends on the
 * project or the installed packages (the built-in themes, the base dial's
 * words) is read at run time.
 *
 * Usage: node scripts/gen-editor-tables.mjs [--check]
 */

import * as fs from 'node:fs';
import {register} from 'node:module';
import * as path from 'node:path';
import {fileURLToPath} from 'node:url';

// The value gate's documented readings and word tables are module-private
// registries (filled as their modules load): a load hook exports them from
// the modules that hold them, so they are read as the CLI fills them.
const PRIVATE = {
  'api/theme-edit/_normal.mjs': ['READINGS', 'NUMERIC_TABLES', 'RANGES', 'TYPO_WORDS', 'DECLARED_VALUES'],
  'api/theme-edit/_check.mjs': ['DIAL_WORDS', 'NO_ROUNDING', 'NO_SPACE', 'CSS_SIZE_KEYWORDS', 'GENERIC_FAMILIES', 'OBSOLETE_KEYWORDS', 'WHOLE_THEME_EQUIVALENT', 'DEVICE_WORDS', 'COLOR_DIAL_WORDS', 'DIAL_VALUE_WORDS'],
  'api/theme-edit/_tables.mjs': ['ONE_SYSTEM_FAMILIES'],
  'api/theme-edit/_css.mjs': ['UNIT_TYPES'],
};
register(
  `data:text/javascript,${encodeURIComponent(`
    const PRIVATE = ${JSON.stringify(PRIVATE)};
    export async function load(url, context, next) {
      const r = await next(url, context);
      const rel = Object.keys(PRIVATE).find(k => url.endsWith('/' + k));
      if (!rel) return r;
      const src = String(r.source ?? '');
      return {...r, source: src + '\\nexport {' + PRIVATE[rel].join(', ') + '};\\n'};
    }
  `)}`,
);

const here = path.dirname(fileURLToPath(import.meta.url));
const cliRoot = process.env.ASTRYX_CLI_ROOT ?? path.resolve(here, '../../cli');
const out = path.resolve(
  here,
  '../src/commands/experimental/theme_editor/tables.json',
);
const imp = rel => import(path.join(cliRoot, rel));

const tables = await imp('api/theme-edit/_tables.mjs');
const css = await imp('api/theme-edit/_css.mjs');
const {NAME_RULE} = await imp('api/theme-edit/_name-rule.mjs');
const catalog = await imp('api/theme-edit/_catalog.mjs');
const layers = await imp('foundation/render/layers.mjs');
// The registries are filled by every module the editor command loads: the
// command's own module graph is loaded first.
await imp('clients/cli/commands/experimental/theme.mjs');
const normal = await imp('api/theme-edit/_normal.mjs');
const mapping = await imp('api/theme/palette/generate/mapping.mjs');
const check = await imp('api/theme-edit/_check.mjs');
const palette = await imp('api/theme-edit/_palette.mjs');
const fontWarning = await imp('api/theme/build/font-warning.mjs');
const cssTreeRuntime = await imp('foundation/runtime/css-tree.mjs');

const docNames = {
  editor: 'experimental-theme-editor',
  new: 'experimental-theme-editor-new',
  set: 'experimental-theme-editor-set',
  show: 'experimental-theme-editor-show',
  undo: 'experimental-theme-editor-undo',
  how: 'experimental-theme-editor-how',
};
const docs = {};
for (const [key, file] of Object.entries(docNames)) {
  const {doc} = await imp(`clients/cli/commands/${file}.doc.mjs`);
  docs[key] = {
    name: doc.name,
    options: (doc.options ?? []).map(o => ({
      flag: String(o.flag),
      ...(o.param != null ? {param: o.param} : {}),
    })),
    examples: (doc.examples ?? []).map(e => ({label: e.label, cli: e.cli})),
  };
}

// The base dial's words name the installed built-in themes: read at run time.
const dials = {};
for (const [name, d] of Object.entries(tables.DIALS)) {
  if (name === 'base') {
    dials[name] = {examples: d.examples, words: d.words};
    continue;
  }
  dials[name] = {
    help: d.help,
    values: d.values,
    ...(d.unit ? {unit: d.unit} : {}),
    examples: d.examples,
    words: d.words,
  };
}

const data = {
  nameRule: NAME_RULE,
  dials,
  families: tables.FAMILIES,
  groups: tables.GROUPS,
  corners: tables.CORNERS,
  typeStyles: tables.TYPE_STYLES,
  headingWeights: tables.HEADING_WEIGHTS,
  headingTracking: tables.HEADING_TRACKING,
  // The value gate (`readsTyped`): the documented readings of a value, the
  // numeric tables and ranges a number reads in, the words a typo may
  // name, and the values a setting documents as fallbacks.
  gate: {
    readings: [...normal.READINGS].map(([k, v]) => [k, [...v]]),
    // (An open end of a domain, Infinity, is written as its name.)
    numericTables: normal.NUMERIC_TABLES.map(t => ({...t, domain: t.domain.map(x => (Number.isFinite(x) ? x : String(x)))})),
    ranges: normal.RANGES,
    typoWords: [...normal.TYPO_WORDS],
    declaredValues: normal.DECLARED_VALUES,
    weightWords: normal.WEIGHT_WORDS,
    // The CSS units a number joins across a space (`20 px`), and the
    // properties whose numbers are all whole (a comma there groups
    // thousands).
    units: Object.keys(css.UNIT_TYPES),
    unitTypes: css.UNIT_TYPES,
    wholeNumberProperties: [...css.cssProperties()].filter(p => css.takesWholeNumbersOnly(p)),
  },
  dialWords: check.DIAL_WORDS,
  // The words of the scaled dials' checks.
  spacing: tables.SPACING,
  textSize: tables.TEXT_SIZE,
  tailwindRadius: normal.TAILWIND_RADIUS,
  noRounding: check.NO_ROUNDING,
  noSpace: check.NO_SPACE,
  cssSizeKeywords: check.CSS_SIZE_KEYWORDS,
  // The color dials, each the seed of a palette.
  paletteDials: [...mapping.PALETTE_DIALS],
  // What compileTheme reads: the looks the dials write, the fonts, the part
  // lists it treats apart, and the parts secondary text is lifted on.
  compile: {
    surfaces: tables.SURFACES,
    floatingSurfaces: tables.FLOATING_SURFACES,
    floatingPanels: tables.FLOATING_PANELS,
    surfaceParts: tables.SURFACE_PARTS,
    fonts: tables.FONTS,
    openFonts: tables.OPEN_FONTS,
    cardLike: tables.CARD_LIKE,
    wrappedParts: tables.WRAPPED_PARTS,
    groupRoles: tables.GROUP_ROLES,
    colorPropParts: tables.COLOR_PROP_PARTS,
    autoSpread: tables.AUTO_SPREAD,
    commonStates: tables.COMMON_STATES,
    liftParts: palette.LIFT_PARTS,
  },
  // What the checks of a setting on a part and of a part property read.
  part: {
    colorProps: tables.COLOR_PROPS.source,
    obsoleteKeywords: check.OBSOLETE_KEYWORDS,
    propertyWords: normal.PROPERTY_WORDS,
    stateWords: check.STATE_WORDS,
    deviceWords: check.DEVICE_WORDS,
    stateSynonyms: tables.STATE_SYNONYMS,
    wholeThemeEquivalent: check.WHOLE_THEME_EQUIVALENT,
    colorDialWords: [...check.COLOR_DIAL_WORDS],
    dialValueWords: check.DIAL_VALUE_WORDS.map(x => ({...x, words: x.words.source})),
    density: tables.DENSITY,
    direct: tables.DIRECT,
  },
  // What the checks of a theme's own source read: the pseudo names browsers
  // know (the editor's tables and MDN's selector data) and the vendor
  // properties css-tree's data lists.
  own: {
    pseudoClasses: [...tables.CSS_PSEUDO_CLASSES],
    pseudoElements: [...tables.CSS_PSEUDO_ELEMENTS],
    oneColonPseudoElements: [...tables.ONE_COLON_PSEUDO_ELEMENTS],
    mdnSelectors: Object.keys(cssTreeRuntime.mdnCssSelectors()),
    vendorProperties: [...css.vendorProperties()],
  },
  showcaseGroups: [...tables.SHOWCASE_GROUPS],
  // The font dial's presets and the families the font readers know.
  cssWideKeywords: tables.CSS_WIDE_KEYWORDS,
  fontGenerics: check.GENERIC_FAMILIES,
  systemFamilies: fontWarning.systemFontFamilies(),
  oneSystemFamilies: [...tables.ONE_SYSTEM_FAMILIES],
  cssProperties: [...css.cssProperties()],
  docs,
  // The pages the editor renders: their sample trees and the sheet's own
  // CSS and grouping functions, which the generated page holds as text.
  catalog: {
    samplePage: catalog.SAMPLE_PAGE,
    sampleSearchItems: catalog.SAMPLE_SEARCH_ITEMS,
    openScenes: catalog.OPEN_SCENES,
    sheetCss: catalog.SHEET_CSS,
    sheetOrder: catalog.SHEET_ORDER,
    sampleControls: catalog.sampleControls(),
    topBarComponents: catalog.TOP_BAR_COMPONENTS,
    pageFunctions: [String(catalog.openGroupOf), String(catalog.sheetGroups), String(catalog.sheetSectionClass)],
    layerGlobal: layers.LAYER_GLOBAL,
    // The page module's closing part, as pageSource writes it.
    pageBody: (() => {
      const src = catalog.pageSource({items: [], imports: {}, theme: null, layout: 'catalog'});
      return src.slice(src.indexOf('const h = React.createElement;'), -1);
    })(),
  },
};

const text = `${JSON.stringify(data, null, 1)}\n`;
if (process.argv.includes('--check')) {
  const now = fs.existsSync(out) ? fs.readFileSync(out, 'utf8') : '';
  if (now !== text) {
    console.error(`${path.relative(process.cwd(), out)} is stale: run node scripts/gen-editor-tables.mjs`);
    process.exit(1);
  }
} else {
  fs.writeFileSync(out, text);
  console.log(`wrote ${path.relative(process.cwd(), out)}`);
}

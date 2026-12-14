// What the demo runs, shared by the page, the worker, the pack script and
// the check: the example commands, the in-memory layout and the
// environment the CLI sees.

/** The example commands (argv after `astryx`). */
export const EXAMPLES = [
  ['search', 'button'],
  ['component', 'Button'],
  ['docs', 'tokens'],
];

/** Where the pack puts each tree in the in-memory file system. */
export const LAYOUT = {
  checkout: '/astryx',
  project: '/project',
  home: '/home',
  tmp: '/tmp',
};

/**
 * The environment of every run, in the browser and natively. `PATH` holds
 * nothing the CLI can start: the browser host offers no processes.
 */
export const ENV = {
  PATH: '/usr/bin:/bin',
  HOME: LAYOUT.home,
  TMPDIR: LAYOUT.tmp,
  USER: 'astryx',
  LANG: 'C.UTF-8',
  TERM: 'dumb',
  NO_COLOR: '1',
  FORCE_COLOR: '0',
  COLUMNS: '100',
  TZ: 'UTC',
  NO_UPDATE_NOTIFIER: '1',
  CI: '1',
};

/**
 * Splits a command line into words: whitespace separates them, single and
 * double quotes group them, and a backslash escapes the next character
 * outside single quotes. A leading `astryx`, or `npx @astryxdesign/cli`
 * as the CLI prints its own commands, is dropped.
 */
export function parseCommand(line) {
  const words = [];
  let word = null;
  let quote = null;
  for (let i = 0; i < line.length; i++) {
    const c = line[i];
    if (quote === "'") {
      if (c === "'") quote = null;
      else word += c;
    } else if (c === '\\' && i + 1 < line.length) {
      word = (word ?? '') + line[++i];
    } else if (quote === '"') {
      if (c === '"') quote = null;
      else word += c;
    } else if (c === '"' || c === "'") {
      quote = c;
      word ??= '';
    } else if (/\s/.test(c)) {
      if (word !== null) words.push(word);
      word = null;
    } else {
      word = (word ?? '') + c;
    }
  }
  if (word !== null) words.push(word);
  if (words[0] === 'npx') words.shift();
  if (words[0] === 'astryx' || /^@astryxdesign\/cli(@|$)/.test(words[0] ?? ''))
    words.shift();
  return words;
}

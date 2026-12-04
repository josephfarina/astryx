//! The script text a rendered file carries besides the page's own modules:
//! the constants of `foundation/render/client-bundle.mjs`, as the browser
//! runs them. They are the file's content, never run here.

/// `IN_A_VIEWER`: links out open a new tab and forms submit through their event in a sandboxed frame.
pub const IN_A_VIEWER: &str = r###"{
const out = /^(https?:|mailto:|tel:|\/\/)/i;
const typed = /^(text|search|url|tel|email|password|date|month|week|time|datetime-local|number)$/;
const elsewhere = (form, submitter) =>
  out.test(((submitter && submitter.getAttribute('formaction')) ?? form.getAttribute('action') ?? '').trim());
const submit = (form, submitter) => {
  if (!form.noValidate && !(submitter && submitter.formNoValidate) && !form.reportValidity()) return;
  form.dispatchEvent(typeof SubmitEvent === 'function'
    ? new SubmitEvent('submit', {bubbles: true, cancelable: true, submitter})
    : new Event('submit', {bubbles: true, cancelable: true}));
};
document.addEventListener('click', event => {
  if (event.defaultPrevented || !(event.target instanceof Element)) return;
  const link = event.target.closest('a[href]');
  if (link) {
    if (!link.hasAttribute('target') && out.test(link.getAttribute('href').trim())) {
      link.target = '_blank';
      link.rel = [...new Set([...link.rel.split(/\s+/).filter(Boolean), 'noopener', 'noreferrer'])].join(' ');
    }
    return;
  }
  const button = event.target.closest('button, input');
  if (!button || !button.form || (button.type !== 'submit' && button.type !== 'image')) return;
  if (elsewhere(button.form, button)) return;
  event.preventDefault();
  submit(button.form, button);
});
document.addEventListener('keydown', event => {
  const field = event.target;
  if (event.key !== 'Enter' || event.defaultPrevented || event.isComposing) return;
  if (!(field instanceof HTMLInputElement) || !field.form || !typed.test(field.type)) return;
  const controls = [...field.form.elements];
  if (controls.some(c => c.type === 'submit' || c.type === 'image')) return;
  if (controls.filter(c => c instanceof HTMLInputElement && typed.test(c.type)).length !== 1) return;
  if (elsewhere(field.form, null)) return;
  event.preventDefault();
  submit(field.form, null);
});
}"###;

/// `VIEWER_MOVES`: the move to a place in the page (`#id`) in a frame whose address is not the document's own.
pub const VIEWER_MOVES: &str = r###"{
// Whether a click on this link is one the file moves itself: a link to a
// place in the page, in a frame whose address is not the document's own.
const movesInFile = (event, link) => {
  const href = link.getAttribute('href').trim();
  return (
    href.startsWith('#') &&
    !link.hasAttribute('target') &&
    !link.hasAttribute('download') &&
    event.button === 0 &&
    !(event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) &&
    document.baseURI.split('#')[0] !== location.href.split('#')[0]
  );
};
// The browser moves to the place against the frame's own address, so it
// scrolls, sets :target, fires hashchange, moves focus and adds a history
// entry as in a tab. The same address again is replaced, which a browser also
// treats as a move to the place, never a load of the file again.
const moveTo = link => {
  const place = new URL(link.getAttribute('href').trim(), location.href).href;
  if (place !== location.href) location.href = place;
  else location.replace(place);
};
// The move is decided after every click listener the page has, even one it
// adds later: a capture listener on the window, which runs first, adds a
// listener for this click that runs last and is removed once it decides. A page that stops the click on its way (a
// card's handler that calls stopPropagation) has the browser's own move held
// at that point, and the file decides once every handler has run: it moves
// unless the page cancelled the click, by preventDefault, `returnValue =
// false` or an onclick handler that returns false.
//
// This runs before any of the page's own modules. A cancel made before the
// click reaches this script's listener on the window, or before it reaches its
// marker on the document, comes from the frame that hosts the file (a viewer
// that scrolls to the place itself and leaves the address alone), not from the
// page: it holds the browser's own move, and the file still moves, so a page
// that routes on its address sees the new place. A viewer may add its document
// listener from a DOMContentLoaded listener, after this script ran, so the
// marker goes on the document at that point: after the viewer's listener, and
// before the listeners the page adds once it is mounted. A cancel from the
// page's own listeners keeps the page's way. A click listener the page adds on
// the document or the window while the document loads (from its modules, an
// `import()` or a promise callback) comes before that marker too, so it runs
// marked as the page's while it handles the click.
const add = EventTarget.prototype.addEventListener;
const pastHost = new WeakSet();
const markPastHost = () => add.call(document, 'click', event => pastHost.add(event), true);
// The file's script runs before DOMContentLoaded whether it is a classic
// script (the document still loading) or a module script (parsed, so
// readyState is already 'interactive').
const beforeLoaded = document.readyState !== 'complete';
if (beforeLoaded) add.call(document, 'DOMContentLoaded', markPastHost, {once: true});
else markPastHost();
let inPage = 0;
// The page's modules load until the document has loaded: this capture listener
// on the window runs before any listener a viewer adds on the document for the
// same event, and after every module and promise callback that ran while the
// document was still loading (an `import()` included).
let loading = beforeLoaded;
if (loading) add.call(window, 'DOMContentLoaded', () => {
  loading = false;
}, {capture: true, once: true});
// One wrapper per click handler. Once a handler has one, every later click add
// and remove of it uses that wrapper, so a handler added at load and again
// once mounted registers once, as in a tab. Only `click` is wrapped.
const asPage = new WeakMap();
for (const target of [document, window]) {
  const remove = target.removeEventListener;
  target.addEventListener = function (type, listener, options) {
    if (type !== 'click' || !listener) return add.call(this, type, listener, options);
    let marked = asPage.get(listener);
    if (!marked) {
      if (!loading) return add.call(this, type, listener, options);
      marked = function (event) {
        inPage += 1;
        try {
          return typeof listener === 'function' ? listener.call(this, event) : listener.handleEvent(event);
        } finally {
          inPage -= 1;
        }
      };
      asPage.set(listener, marked);
    }
    return add.call(this, type, marked, options);
  };
  target.removeEventListener = function (type, listener, options) {
    return remove.call(this, type, (type === 'click' && listener && asPage.get(listener)) || listener, options);
  };
}
add.call(window, 'click', event => {
  const link = event.target instanceof Element ? event.target.closest('a[href]') : null;
  if (!link || !movesInFile(event, link)) return;
  const cancel = Event.prototype.preventDefault;
  let cancelled = false;
  let hostHeld = event.defaultPrevented;
  let stopped = false;
  let decided = false;
  // An onclick handler's `return false` cancels without calling
  // preventDefault, so each one on the click's way is read as it returns.
  const onclicks = event.composedPath().flatMap(node => {
    const handler = node.onclick;
    if (typeof handler !== 'function') return [];
    const read = function (...args) {
      const result = handler.apply(this, args);
      if (result === false) cancelled = true;
      return result;
    };
    node.onclick = read;
    return [[node, handler, read]];
  });
  const restore = () => {
    for (const [node, handler, read] of onclicks) if (node.onclick === read) node.onclick = handler;
  };
  const decide = () => {
    if (decided) return;
    decided = true;
    window.removeEventListener('click', last);
    restore();
    if (cancelled || (event.defaultPrevented && !hostHeld && !stopped)) return;
    cancel.call(event);
    moveTo(link);
  };
  const byHost = () =>
    event.eventPhase === Event.CAPTURING_PHASE && event.currentTarget === document && !pastHost.has(event);
  event.preventDefault = function () {
    if (!inPage && byHost()) hostHeld = true;
    else cancelled = true;
    return cancel.call(this);
  };
  const returnValue = Object.getOwnPropertyDescriptor(Event.prototype, 'returnValue');
  Object.defineProperty(event, 'returnValue', {
    get() {
      return returnValue.get.call(this);
    },
    set(value) {
      if (!value) this.preventDefault();
    },
  });
  for (const name of ['stopPropagation', 'stopImmediatePropagation']) {
    const stop = Event.prototype[name];
    event[name] = function () {
      stop.call(this);
      if (decided || stopped) return;
      stopped = true;
      cancel.call(event);
      setTimeout(decide);
    };
  }
  // The old way to stop a click, `cancelBubble = true`, stops it the same way.
  const bubble = Object.getOwnPropertyDescriptor(Event.prototype, 'cancelBubble');
  Object.defineProperty(event, 'cancelBubble', {
    get() {
      return bubble.get.call(this);
    },
    set(value) {
      if (value) this.stopPropagation();
    },
  });
  const last = later => {
    // A click the page dispatches while this one is still on its way (a
    // handler that clicks another element first) leaves it waiting.
    if (later === event) decide();
    else if (event.eventPhase === Event.NONE && !decided) {
      decided = true;
      window.removeEventListener('click', last);
      restore();
    }
  };
  window.addEventListener('click', last);
}, true);
}"###;

/// `VIEWER_STORAGE`: storage a viewer's frame blocks, filled in.
pub const VIEWER_STORAGE: &str = r###"for (const name of ['localStorage', 'sessionStorage']) {
  let usable = true;
  try {
    window[name].getItem('');
  } catch {
    usable = false;
  }
  if (usable) continue;
  const items = new Map();
  const methods = {
    get length() {
      return items.size;
    },
    key: index => [...items.keys()][index] ?? null,
    getItem: key => (items.has(String(key)) ? items.get(String(key)) : null),
    setItem: (key, value) => {
      items.set(String(key), String(value));
    },
    removeItem: key => {
      items.delete(String(key));
    },
    clear: () => {
      items.clear();
    },
  };
  const storage = new Proxy(methods, {
    get: (target, key, receiver) =>
      key in target || typeof key !== 'string' ? Reflect.get(target, key, receiver) : items.get(key),
    set: (target, key, value) => {
      if (typeof key === 'string' && !(key in target)) items.set(key, String(value));
      return true;
    },
    has: (target, key) => (typeof key === 'string' && items.has(key)) || key in target,
    deleteProperty: (target, key) => {
      if (typeof key === 'string' && !(key in target)) items.delete(key);
      return true;
    },
    ownKeys: () => [...items.keys()],
    getOwnPropertyDescriptor: (target, key) =>
      typeof key === 'string' && items.has(key)
        ? {value: items.get(key), writable: true, enumerable: true, configurable: true}
        : undefined,
  });
  try {
    Object.defineProperty(window, name, {configurable: true, enumerable: true, get: () => storage});
  } catch {
    // A window that refuses the property keeps the storage it has.
  }
}"###;

/// `VIEWER_CLIPBOARD`: a clipboard a viewer's frame blocks, filled in.
pub const VIEWER_CLIPBOARD: &str = r###"{
const refused = message => new DOMException(message, 'NotAllowedError');
const copy = text =>
  new Promise((resolve, reject) => {
    if (navigator.userActivation?.isActive === false) {
      reject(refused('The copy command runs only in a click or a key press.'));
      return;
    }
    let written = false;
    const write = event => {
      if (event.clipboardData == null) return;
      event.clipboardData.setData('text/plain', String(text));
      event.preventDefault();
      event.stopImmediatePropagation();
      written = true;
    };
    window.addEventListener('copy', write, true);
    let copied = false;
    try {
      copied = document.execCommand('copy');
    } catch {
      copied = false;
    } finally {
      window.removeEventListener('copy', write, true);
    }
    if (copied && written) resolve();
    else reject(refused('The browser did not copy the text.'));
  });
const policy = document.permissionsPolicy ?? document.featurePolicy;
const writeAllowed = () =>
  typeof policy?.allowsFeature === 'function' ? policy.allowsFeature('clipboard-write') : true;
const clipboard = navigator.clipboard;
if (clipboard == null) {
  const fallback = {
    writeText: copy,
    readText: () => Promise.reject(refused('This frame does not let a page read the clipboard.')),
  };
  try {
    Object.defineProperty(navigator, 'clipboard', {configurable: true, enumerable: true, get: () => fallback});
  } catch {
    // A navigator that refuses the property keeps what it has.
  }
} else if (typeof clipboard.writeText === 'function') {
  const writeText = clipboard.writeText;
  try {
    clipboard.writeText = function (text) {
      if (!writeAllowed()) return copy(text);
      let asked;
      try {
        asked = writeText.call(this, text);
      } catch {
        return copy(text);
      }
      return Promise.resolve(asked).catch(error =>
        error instanceof DOMException && error.name === 'NotAllowedError'
          ? copy(text).catch(() => Promise.reject(error))
          : Promise.reject(error),
      );
    };
  } catch {
    // A clipboard that refuses the property keeps its own writeText.
  }
}
}"###;

/// `SINKS`: the image-sink installer, with the srcset reader and the image rule it uses (`compactSource` of each function), as one expression that takes a builder of the carried map.
pub const SINKS: &str = r###"(build => ((parse, format, shows) => (function installImageSinks(carried, parse, format, shows) {
const g =  (globalThis);
const lookup = address => {
const whole = address.trim();
return carried.get(whole) ?? carried.get(whole.split('#')[0]);
};
const one = value => (typeof value === 'string' && lookup(value)) || value;
const set = value => {
if (typeof value !== 'string') return value;
let found = false;
const candidates = parse(value).map(candidate => {
const uri = lookup(candidate.url);
if (!uri) return candidate;
found = true;
return {url: uri, descriptor: candidate.descriptor};
});
return found ? format(candidates) : value;
};
const css = value =>
typeof value !== 'string'
? value
: value.replace(
/url\(\s*(["']?)([^"')\s]+)\1\s*\)/g,
(whole, _quote, url) => {
const uri = lookup(url);
return uri ? `url("${uri}")` : whole;
},
);
const forAttribute = (element, name, value) => {
const attr = String(name).toLowerCase();
if (attr === 'style') return css(value);
if (!shows(String(element.localName), attr)) return value;
return attr === 'srcset' ? set(value) : one(value);
};
const element = g.Element.prototype;
const setAttribute = element.setAttribute;
element.setAttribute = function (
name,
value,
) {
return setAttribute.call(this, name, forAttribute(this, name, value));
};
const setAttributeNS = element.setAttributeNS;
element.setAttributeNS = function (
ns,
name,
value,
) {
return setAttributeNS.call(this, ns, name, forAttribute(this, name, value));
};
const wrap = (start, prop, map) => {
for (let at = start; at; at = Object.getPrototypeOf(at)) {
const descriptor = Object.getOwnPropertyDescriptor(at, prop);
if (!descriptor) continue;
const setter = descriptor.set;
if (setter) {
Object.defineProperty(at, prop, {
...descriptor,
set( value) {
setter.call(this, map(value));
},
});
}
return;
}
};
for (const [type, tag] of  ([
[g.HTMLImageElement, 'img'],
[g.HTMLInputElement, 'input'],
[g.HTMLSourceElement, 'source'],
[g.HTMLVideoElement, 'video'],
])) {
for (const prop of ['src', 'srcset', 'poster']) {
if (type && shows(tag, prop)) wrap(type.prototype, prop, prop === 'srcset' ? set : one);
}
}
const restyle = node => {
const written = node.getAttribute?.('style');
if (!written || !/url\(\s*(?!["']?data:)/i.test(written)) return;
const swapped = css(written);
if (swapped !== written) setAttribute.call(node, 'style', swapped);
};
if (g.MutationObserver && g.document) {
new g.MutationObserver(( records) => {
for (const record of records) {
if (record.type === 'attributes') restyle(record.target);
for (const node of record.addedNodes ?? []) {
if (node.nodeType !== 1) continue;
restyle(node);
for (const styled of node.querySelectorAll('[style]')) restyle(styled);
}
}
}).observe(g.document, {subtree: true, childList: true, attributes: true, attributeFilter: ['style']});
}
})(build(parse), parse, format, shows))(function parseSrcset(value) {
const candidates = [];
const space = ( c) => /\s/.test(c);
let i = 0;
while (i < value.length) {
while (i < value.length && (space(value[i]) || value[i] === ',')) i++;
if (i >= value.length) break;
const start = i;
while (i < value.length && !space(value[i])) i++;
let url = value.slice(start, i);
let descriptor = '';
if (url.endsWith(',')) {
url = url.replace(/,+$/, '');
} else {
let depth = 0;
const begin = i;
while (i < value.length) {
const c = value[i];
if (c === '(') depth++;
else if (c === ')') depth = Math.max(0, depth - 1);
else if (c === ',' && depth === 0) break;
i++;
}
descriptor = value.slice(begin, i).trim();
if (value[i] === ',') i++;
}
if (url) candidates.push({url, descriptor});
}
return candidates;
}, function formatSrcset(candidates) {
return candidates
.map(({url, descriptor}) => (descriptor ? `${url} ${descriptor}` : url))
.join(', ');
}, function showsImage(tag, attr) {
return (
(attr === 'src' && (tag === 'img' || tag === 'input')) ||
(attr === 'srcset' && (tag === 'img' || tag === 'source')) ||
(attr === 'poster' && tag === 'video')
);
}))"###;

/// `compactSource(parseSrcset)`: the srcset reader as the file's script runs it.
pub const PARSE_SRCSET: &str = r###"function parseSrcset(value) {
const candidates = [];
const space = ( c) => /\s/.test(c);
let i = 0;
while (i < value.length) {
while (i < value.length && (space(value[i]) || value[i] === ',')) i++;
if (i >= value.length) break;
const start = i;
while (i < value.length && !space(value[i])) i++;
let url = value.slice(start, i);
let descriptor = '';
if (url.endsWith(',')) {
url = url.replace(/,+$/, '');
} else {
let depth = 0;
const begin = i;
while (i < value.length) {
const c = value[i];
if (c === '(') depth++;
else if (c === ')') depth = Math.max(0, depth - 1);
else if (c === ',' && depth === 0) break;
i++;
}
descriptor = value.slice(begin, i).trim();
if (value[i] === ',') i++;
}
if (url) candidates.push({url, descriptor});
}
return candidates;
}"###;

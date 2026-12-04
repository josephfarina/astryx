//! The render's open overlays: ports of `foundation/render/layers.mjs`
//! (`layerDocument`, `openLayerMarkup`, `settled`, `countQueuedImmediates`)
//! and page-worker.mjs's `drawLayers`, `drawOpenLayers` and `nestedLayers`,
//! as the worker glue runs them in the native document (dom.rs).

/// The module run before the page loads, on its own: it counts the
/// immediates the thread queues (so a read knows when React has no task
/// left), gives the page the global that asks for a part drawn open in
/// place, and loads React DOM's client with a document in place
/// (`withLoadDocument`), as the client reads what the document supports as
/// it loads.
pub const LAYER_PRE: &str = r#"const g = globalThis;
const COUNTED = Symbol.for('astryx.render.counted-immediate');
const nativeImmediate = g.setImmediate;
const nativeClearImmediate = g.clearImmediate;
const st = g.__astryxLayerState = {queued: 0, nativeImmediate, layers: [], had: null, timeStamp: undefined};
if (!g.setImmediate[COUNTED]) {
  const counted = (fn, ...args) => {
    st.queued++;
    let ran = false;
    const settle = () => {
      if (!ran) {
        ran = true;
        st.queued--;
      }
    };
    const handle = nativeImmediate(() => {
      settle();
      fn(...args);
    });
    handle[COUNTED] = settle;
    return handle;
  };
  counted[COUNTED] = true;
  g.setImmediate = counted;
  g.clearImmediate = handle => {
    handle?.[COUNTED]?.();
    return nativeClearImmediate(handle);
  };
}
g.__astryxRenderLayer = (element, how = false) =>
  `<astryx-layer data-layer="${st.layers.push({element, ifOpen: how === true, mounted: how === 'mounted'}) - 1}"></astryx-layer>`;
st.had = {window: Object.getOwnPropertyDescriptor(g, 'window'), document: Object.getOwnPropertyDescriptor(g, 'document')};
st.timeStamp = Object.getOwnPropertyDescriptor(console, 'timeStamp');
console.timeStamp = undefined;
// React DOM's client, loaded now, with the document in place; the globals
// as they were after it.
export async function run(clientSpec) {
  try {
    const window = g.__astryxDom.install();
    if (!('oninput' in window.document)) window.document.oninput = null;
    g.window = window;
    g.document = window.document;
    await import(clientSpec);
  } catch {
    // No client to load (no react-dom): nothing is drawn with it either.
  } finally {
    if (st.had.window) Object.defineProperty(g, 'window', st.had.window);
    else delete g.window;
    if (st.had.document) Object.defineProperty(g, 'document', st.had.document);
    else delete g.document;
    if (st.timeStamp) Object.defineProperty(console, 'timeStamp', st.timeStamp);
    else delete console.timeStamp;
  }
  return true;
}
"#;

/// The layer drawing, run after the server render. Needs `chartDocument`
/// (charts.rs CHART_DRAW) in the same module.
pub const LAYER_DRAW: &str = r#"const LAYER_PLACEHOLDER = /<astryx-layer data-layer="(\d+)"><\/astryx-layer>/g;
const MOST_NESTED = 24;
const SETTLE_TURNS = 50;
function layerDocument() {
  chartDocument();
  const g = globalThis;
  const proto = g.window.Element.prototype;
  const rect = {x: 0, y: 0, top: 0, left: 0, right: 0, bottom: 0, width: 0, height: 0};
  proto.getClientRects = function () {
    return [{...rect, right: 1, bottom: 1, width: 1, height: 1}];
  };
  proto.getBoundingClientRect ??= function () {
    return {...rect, right: 1, bottom: 1, width: 1, height: 1};
  };
  proto.showPopover = function () {
    this.__astryxPopoverOpen = true;
  };
  proto.hidePopover = function () {
    this.__astryxPopoverOpen = false;
  };
  proto.togglePopover = function () {
    this.__astryxPopoverOpen = !this.__astryxPopoverOpen;
  };
  proto.getAnimations = () => [];
  const dialog = g.window.HTMLDialogElement?.prototype;
  if (dialog) {
    dialog.show ??= function () {
      this.setAttribute('open', '');
    };
    dialog.showModal ??= dialog.show;
    dialog.close ??= function () {
      this.removeAttribute('open');
    };
  }
  g.window.matchMedia = g.matchMedia = query => ({
    matches: g.__astryxDom.desktopMatches(String(query)),
    media: query,
    addEventListener() {},
    removeEventListener() {},
    addListener() {},
    removeListener() {},
  });
  for (const name of ['HTMLInputElement', 'HTMLTextAreaElement']) {
    const field = g.window[name]?.prototype;
    if (!field) continue;
    field.setSelectionRange ??= function () {};
    field.setRangeText ??= function () {};
    field.select ??= function () {};
  }
  proto.scrollIntoView = () => {};
  const matches = proto.matches;
  proto.matches = function (selector) {
    if (String(selector).includes(':popover-open')) return this.__astryxPopoverOpen === true;
    try {
      return matches.call(this, selector);
    } catch {
      return false;
    }
  };
  g.document.getAnimations = () => [];
  for (const name of ['Node', 'Element', 'HTMLElement', 'HTMLInputElement', 'HTMLSelectElement', 'HTMLTextAreaElement', 'HTMLIFrameElement', 'Event', 'CustomEvent', 'KeyboardEvent', 'MouseEvent', 'FocusEvent']) {
    if (g.window[name]) g[name] ??= g.window[name];
  }
  for (const name of ['ShadowRoot']) g[name] ??= g.window[name] ?? class {};
  for (const name of ['MutationObserver', 'IntersectionObserver']) {
    g[name] ??= class {
      observe() {}
      unobserve() {}
      disconnect() {}
      takeRecords() {
        return [];
      }
    };
    g.window[name] ??= g[name];
  }
}
async function settled() {
  const st = globalThis.__astryxLayerState;
  await new Promise(resolve => setTimeout(resolve, 0));
  for (let i = 0; i < SETTLE_TURNS && st.queued > 0; i++) await new Promise(resolve => st.nativeImmediate(resolve));
}
async function openLayerMarkup(host, flushSync) {
  const g = globalThis;
  const tick = settled;
  const seen = new Set();
  const out = [];
  const keep = () => {
    for (const layer of g.document.querySelectorAll('[data-astryx-layer-root]')) {
      const html = layer.outerHTML;
      if (!seen.has(html)) {
        seen.add(html);
        out.push(html);
      }
    }
  };
  const send = (target, type, init = {}) => {
    const event = new g.window.Event(type, {bubbles: true, cancelable: true});
    Object.assign(event, init);
    try {
      flushSync(() => target.dispatchEvent(event));
    } catch {
      // An event this document cannot carry through React leaves the control as it was.
    }
  };
  await tick();
  keep();
  const CLOSED = '[aria-haspopup][aria-expanded="false"], [role="combobox"][aria-expanded="false"]';
  const pressed = new Set();
  const queue = [...host.querySelectorAll(CLOSED)];
  let nested = 0;
  while (queue.length) {
    const control = queue.shift();
    if (pressed.has(control) || !control.isConnected) continue;
    pressed.add(control);
    for (const layer of g.document.querySelectorAll('[data-astryx-layer-root][popover="auto"]'))
      if (layer.__astryxPopoverOpen === true && !layer.contains(control)) {
        layer.hidePopover();
        for (const type of ['beforetoggle', 'toggle']) send(layer, type, {oldState: 'open', newState: 'closed'});
      }
    for (const type of ['pointerdown', 'mousedown', 'focusin', 'pointerup', 'mouseup', 'click']) {
      send(control, type, {button: 0, pointerType: 'mouse', detail: 1});
      if (control.getAttribute('aria-expanded') === 'true') break;
    }
    await tick();
    if (control.getAttribute('aria-expanded') !== 'true' && control.tagName === 'INPUT') {
      Object.getOwnPropertyDescriptor(Object.getPrototypeOf(control), 'value')?.set?.call(control, 'a');
      send(control, 'input');
    }
    await tick();
    keep();
    if (control.getAttribute('aria-expanded') === 'true' && !control.closest('[data-astryx-layer-root]')) {
      const part = host.cloneNode(true);
      for (const layer of part.querySelectorAll('[data-astryx-layer-root]')) layer.remove();
      const html = String(part.innerHTML).replace(/<template><\/template>/g, '');
      if (html && !seen.has(html)) {
        seen.add(html);
        out.push(html);
      }
    }
    if (control.getAttribute('aria-expanded') === 'true')
      for (const layer of g.document.querySelectorAll('[data-astryx-layer-root]'))
        if (layer.__astryxPopoverOpen === true) {
          const inside = [...layer.querySelectorAll(CLOSED)].filter(c => !pressed.has(c));
          nested += inside.length;
          if (nested <= MOST_NESTED) queue.unshift(...inside);
        }
  }
  let target = host.firstElementChild;
  while (target?.firstElementChild) target = target.firstElementChild;
  if (!out.length && target && host.querySelector('template')) {
    send(target, 'contextmenu', {button: 2, clientX: 1, clientY: 1});
    await tick();
    keep();
  }
  return out;
}
function nestedLayers(open) {
  const parentOf = layer => {
    const ids = new Set([layer, ...layer.querySelectorAll('[id]')].map(e => e.id).filter(Boolean));
    return open.find(other => other !== layer && !layer.contains(other) && [...other.querySelectorAll('[aria-controls]')].some(c => ids.has(c.getAttribute('aria-controls')))) ?? null;
  };
  const parents = new Map(open.map(layer => [layer, parentOf(layer)]));
  const draw = layer => {
    const kids = open.filter(o => parents.get(o) === layer);
    if (!kids.length) return layer.outerHTML;
    const own = layer.cloneNode(true);
    for (const inner of own.querySelectorAll('[data-astryx-layer-root]')) inner.remove();
    return `<div data-astryx-layer-nest="">${own.outerHTML}${kids.map(draw).join('')}</div>`;
  };
  return open.filter(layer => !parents.get(layer)).map(draw).join('');
}
async function drawLayers(markup, server, client, flushSync) {
  const g = globalThis;
  const layers = g.__astryxLayerState.layers;
  let ok = true;
  try {
    layerDocument();
  } catch {
    ok = false;
  }
  const drawings = [];
  for (const {element, ifOpen, mounted} of layers) {
    let out = null;
    if (ok && client) {
      const host = g.document.createElement('div');
      g.document.body.appendChild(host);
      const root = client.createRoot(host, {onUncaughtError: () => {}, onRecoverableError: () => {}});
      try {
        flushSync(() => root.render(element));
        if (mounted) {
          await settled();
          out = host.innerHTML.replace(/<template><\/template>/g, '') || null;
        } else {
          await openLayerMarkup(host, flushSync);
          const open = [...g.document.querySelectorAll('[data-astryx-layer-root]')].filter(layer => layer.__astryxPopoverOpen === true);
          if (open.length) {
            const part = host.cloneNode(true);
            for (const layer of part.querySelectorAll('[data-astryx-layer-root]')) layer.remove();
            out = part.innerHTML.replace(/<template><\/template>/g, '') + nestedLayers(open);
          }
        }
      } catch {
        out = null;
      }
      try {
        root.unmount();
      } catch {
        // A part that failed to draw unmounts as nothing.
      }
      host.remove();
    }
    if (out == null && ifOpen) out = '';
    if (out == null)
      try {
        out = server.renderToStaticMarkup(element);
      } catch {
        out = '';
      }
    drawings.push(out);
  }
  return markup.replace(LAYER_PLACEHOLDER, (_, i) => drawings[Number(i)] ?? '');
}
async function drawOpenLayers(elements, React, client, flushSync) {
  const g = globalThis;
  try {
    layerDocument();
  } catch {
    return '';
  }
  if (!client) return '';
  class Alone extends React.Component {
    state = {failed: false};
    static getDerivedStateFromError() {
      return {failed: true};
    }
    render() {
      return this.state.failed ? null : this.props.children;
    }
  }
  const layers = [];
  for (const element of elements) {
    const host = g.document.createElement('div');
    g.document.body.appendChild(host);
    const root = client.createRoot(host, {onUncaughtError: () => {}, onRecoverableError: () => {}});
    try {
      flushSync(() => root.render(React.createElement(Alone, null, element)));
      const box = g.document.createElement('div');
      box.innerHTML = (await openLayerMarkup(host, flushSync)).join('');
      const drawn = nestedLayers([...box.children]);
      if (drawn) layers.push(drawn);
    } catch {
      // A part that cannot be drawn there adds no overlays.
    }
    try {
      root.unmount();
    } catch {
      // Unmounting a part that failed to draw changes nothing.
    }
    host.remove();
  }
  return layers.length ? `<div data-astryx-open-layers="">${layers.join('')}</div>` : '';
}
async function drawAllLayers(markup, {mod, React, server, client, flushSync, openLayers}) {
  const c = globalThis.console;
  const keys = ['log', 'info', 'warn', 'error', 'debug', 'trace', 'dir', 'table'];
  const saved = keys.map(k => c[k]);
  for (const k of keys) c[k] = () => {};
  try {
    if (openLayers) markup += await drawOpenLayers(typeof mod.openLayerElements === 'function' ? mod.openLayerElements() : [React.createElement(mod.default)], React, client, flushSync);
    if (globalThis.__astryxLayerState.layers.length > 0) markup = await drawLayers(markup, server, client, flushSync);
  } finally {
    keys.forEach((k, i) => { c[k] = saved[i]; });
  }
  return markup;
}
"#;

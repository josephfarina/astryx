// The DOM classes and events a render's document gives page code, as
// linkedom gives them: its Event classes and event dispatch (a target's
// listeners, then each parent's when the event bubbles, with no capture
// phase), and the element properties its classes define. The node tree,
// attributes, selectors and markup are native (dom.rs).
(function boot(win, doc, P, registerTag) {
  const NONE = 0, CAPTURING_PHASE = 1, AT_TARGET = 2, BUBBLING_PHASE = 3;
  class Event {
    static get BUBBLING_PHASE() { return BUBBLING_PHASE; }
    static get AT_TARGET() { return AT_TARGET; }
    static get CAPTURING_PHASE() { return CAPTURING_PHASE; }
    static get NONE() { return NONE; }
    constructor(type, eventInitDict = {}) {
      this.type = type;
      this.bubbles = !!eventInitDict.bubbles;
      this.cancelBubble = false;
      this._stopImmediatePropagationFlag = false;
      this.cancelable = !!eventInitDict.cancelable;
      this.eventPhase = this.NONE;
      this.timeStamp = Date.now();
      this.defaultPrevented = false;
      this.originalTarget = null;
      this.returnValue = null;
      this.srcElement = null;
      this.target = null;
      this._path = [];
    }
    get BUBBLING_PHASE() { return BUBBLING_PHASE; }
    get AT_TARGET() { return AT_TARGET; }
    get CAPTURING_PHASE() { return CAPTURING_PHASE; }
    get NONE() { return NONE; }
    preventDefault() { this.defaultPrevented = true; }
    composedPath() { return this._path.map(ev => ev.currentTarget); }
    stopPropagation() { this.cancelBubble = true; }
    stopImmediatePropagation() {
      this.stopPropagation();
      this._stopImmediatePropagationFlag = true;
    }
  }
  class CustomEvent extends Event {
    constructor(type, eventInitDict = {}) {
      super(type, eventInitDict);
      this.detail = eventInitDict.detail;
    }
  }
  class InputEvent extends Event {
    constructor(type, inputEventInit = {}) {
      super(type, inputEventInit);
      this.inputType = inputEventInit.inputType;
      this.data = inputEventInit.data;
      this.dataTransfer = inputEventInit.dataTransfer;
      this.isComposing = inputEventInit.isComposing || false;
      this.ranges = inputEventInit.ranges;
    }
  }

  // Each target's listeners: type -> listener -> options.
  const wm = new WeakMap();
  const listenersOf = target => {
    let map = wm.get(target);
    if (!map) wm.set(target, (map = new Map()));
    return map;
  };
  function dispatch(event, listener) {
    if (typeof listener === 'function') listener.call(event.target, event);
    else listener.handleEvent(event);
    return event._stopImmediatePropagationFlag;
  }
  function invokeListeners({currentTarget, target}) {
    const map = wm.get(currentTarget);
    if (map && map.has(this.type)) {
      const listeners = map.get(this.type);
      this.eventPhase = currentTarget === target ? this.AT_TARGET : this.BUBBLING_PHASE;
      this.currentTarget = currentTarget;
      this.target = target;
      for (const [listener, options] of listeners) {
        if (options && options.once) listeners.delete(listener);
        if (dispatch(this, listener)) break;
      }
      delete this.currentTarget;
      delete this.target;
      return this.cancelBubble;
    }
  }
  const eventTarget = {
    addEventListener(type, listener, options) {
      const map = listenersOf(this);
      if (!map.has(type)) map.set(type, new Map());
      map.get(type).set(listener, options);
    },
    removeEventListener(type, listener) {
      const map = listenersOf(this);
      if (map.has(type)) {
        const listeners = map.get(type);
        if (listeners.delete(listener) && !listeners.size) map.delete(type);
      }
    },
    dispatchEvent(event) {
      let node = this;
      event.eventPhase = event.CAPTURING_PHASE;
      while (node) {
        if (node.dispatchEvent) event._path.push({currentTarget: node, target: this});
        node = event.bubbles && node._getParent && node._getParent();
      }
      event._path.some(invokeListeners, event);
      event._path = [];
      event.eventPhase = event.NONE;
      return !event.defaultPrevented;
    },
    _getParent() {
      return null;
    },
  };
  const define = (proto, name, desc) => Object.defineProperty(proto, name, {configurable: true, enumerable: false, ...desc});
  const method = (proto, name, fn) => define(proto, name, {value: fn, writable: true});
  for (const name of ['addEventListener', 'removeEventListener', 'dispatchEvent']) method(P.node, name, eventTarget[name]);
  method(P.node, '_getParent', function () {
    return this.parentNode;
  });

  // The window's own target, made when page code first reaches it; the
  // document's events bubble to it from then on.
  let windowTarget = null;
  const windowEvents = () => {
    if (!windowTarget) {
      windowTarget = {};
      for (const name of ['addEventListener', 'removeEventListener', 'dispatchEvent', '_getParent'])
        windowTarget[name] = eventTarget[name].bind(windowTarget);
    }
    return windowTarget;
  };
  for (const name of ['addEventListener', 'removeEventListener', 'dispatchEvent'])
    define(win, name, {get: () => windowEvents()[name], set: value => { windowEvents()[name] = value; }});
  method(P.document, '_getParent', () => windowTarget);
  for (const [name, value] of Object.entries({Event, CustomEvent, InputEvent})) win[name] = value;
  method(P.document, 'createEvent', function (name) {
    const event = Object.create((name === 'Event' ? new Event('') : new CustomEvent('')));
    event.initEvent = event.initCustomEvent = (type, canBubble = false, cancelable = false, detail) => {
      event.bubbles = !!canBubble;
      Object.defineProperties(event, {
        type: {value: type},
        canBubble: {value: canBubble},
        cancelable: {value: cancelable},
        detail: {value: detail},
      });
    };
    return event;
  });

  // Node.compareDocumentPosition, as linkedom answers it: by depth, then by
  // place among this node's parent's children.
  const depthOf = node => {
    let count = 0;
    for (let p = node.parentNode; p; p = p.parentNode) count++;
    return count;
  };
  for (const [name, value] of Object.entries({
    DOCUMENT_POSITION_DISCONNECTED: 0x01,
    DOCUMENT_POSITION_PRECEDING: 0x02,
    DOCUMENT_POSITION_FOLLOWING: 0x04,
    DOCUMENT_POSITION_CONTAINS: 0x08,
    DOCUMENT_POSITION_CONTAINED_BY: 0x10,
    DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC: 0x20,
  }))
    define(P.node, name, {value});
  method(P.node, 'compareDocumentPosition', function (target) {
    let result = 0;
    if (this !== target) {
      const self = depthOf(this);
      const other = depthOf(target);
      if (self < other) {
        result += 0x04;
        if (this.contains(target)) result += 0x10;
      } else if (other < self) {
        result += 0x02;
        if (target.contains(this)) result += 0x08;
      } else if (self && other) {
        const {childNodes} = this.parentNode;
        if (childNodes.indexOf(this) < childNodes.indexOf(target)) result += 0x04;
        else result += 0x02;
      }
      if (!self || !other) {
        result += 0x20;
        result += 0x01;
      }
    }
    return result;
  });

  // ParentNode and ChildNode: nodes and strings (as text) put in place.
  const asNodes = (self, nodes) => nodes.map(n => (typeof n === 'string' ? (self.ownerDocument ?? doc).createTextNode(n) : n));
  for (const proto of [P.element, P.document, P.fragment]) {
    method(proto, 'append', function (...nodes) {
      for (const n of asNodes(this, nodes)) this.appendChild(n);
    });
    method(proto, 'prepend', function (...nodes) {
      const first = this.firstChild;
      for (const n of asNodes(this, nodes)) this.insertBefore(n, first);
    });
    method(proto, 'replaceChildren', function (...nodes) {
      while (this.firstChild) this.removeChild(this.firstChild);
      this.append(...nodes);
    });
  }
  for (const proto of [P.element, P.text, P.comment]) {
    method(proto, 'before', function (...nodes) {
      const parent = this.parentNode;
      if (parent) for (const n of asNodes(this, nodes)) parent.insertBefore(n, this);
    });
    method(proto, 'after', function (...nodes) {
      const parent = this.parentNode;
      if (!parent) return;
      const next = this.nextSibling;
      for (const n of asNodes(this, nodes)) parent.insertBefore(n, next);
    });
    method(proto, 'replaceWith', function (...nodes) {
      const parent = this.parentNode;
      if (!parent) return;
      const next = this.nextSibling;
      this.remove();
      for (const n of asNodes(this, nodes)) parent.insertBefore(n, next);
    });
  }

  // Attribute-backed properties (linkedom's shared/attributes.js).
  const booleanAttribute = (proto, prop, name = prop) =>
    define(proto, prop, {
      get() { return this.hasAttribute(name); },
      set(value) { if (value) this.setAttribute(name, ''); else this.removeAttribute(name); },
    });
  const stringAttribute = (proto, prop, name = prop) =>
    define(proto, prop, {
      get() { return this.getAttribute(name) || ''; },
      set(value) { this.setAttribute(name, value); },
    });
  const numericAttribute = (proto, prop, name = prop) =>
    define(proto, prop, {
      get() { return parseFloat(this.getAttribute(name) || 0); },
      set(value) { this.setAttribute(name, value); },
    });
  const plainAttribute = (proto, prop, name = prop) =>
    define(proto, prop, {
      get() { return this.getAttribute(name); },
      set(value) { this.setAttribute(name, value); },
    });

  // Element.
  method(P.element, 'focus', function () {
    this.dispatchEvent(new Event('focus'));
  });
  define(P.element, 'tabIndex', {
    get() { return parseFloat(this.getAttribute('tabindex') || 0) || -1; },
    set(value) { this.setAttribute('tabindex', value); },
  });
  stringAttribute(P.element, 'slot');
  stringAttribute(P.element, 'nonce');
  method(P.element, 'toggleAttribute', function (name, force) {
    if (this.hasAttribute(name)) {
      if (!force) {
        this.removeAttribute(name);
        return false;
      }
      return true;
    } else if (force || arguments.length === 1) {
      this.setAttribute(name, '');
      return true;
    }
    return false;
  });
  // dataset: the data- attributes by camelCase name.
  const datasets = new WeakMap();
  const camel = name => name.replace(/-([a-z])/g, (_, c) => c.toUpperCase());
  const hyphen = name => 'data-' + name.replace(/([A-Z])/g, '-$1').toLowerCase();
  define(P.element, 'dataset', {
    get() {
      let d = datasets.get(this);
      if (!d) {
        const el = this;
        d = new Proxy({}, {
          get: (_, name) => (typeof name === 'string' ? (el.getAttribute(hyphen(name)) ?? undefined) : undefined),
          set: (_, name, value) => { el.setAttribute(hyphen(name), value); return true; },
          deleteProperty: (_, name) => { el.removeAttribute(hyphen(name)); return true; },
          has: (_, name) => el.hasAttribute(hyphen(name)),
          ownKeys: () => el.getAttributeNames().filter(n => n.startsWith('data-')).map(n => camel(n.slice(5))),
          getOwnPropertyDescriptor: (_, name) => (el.hasAttribute(hyphen(name)) ? {configurable: true, enumerable: true, writable: true, value: el.getAttribute(hyphen(name))} : undefined),
        });
        datasets.set(this, d);
      }
      return d;
    },
  });
  // classList: the class attribute's tokens, written back as one value.
  const classLists = new WeakMap();
  define(P.element, 'classList', {
    get() {
      let list = classLists.get(this);
      if (!list) {
        const el = this;
        const tokens = () => (el.getAttribute('class') || '').split(/\s+/).filter(Boolean);
        const write = set => el.setAttribute('class', [...set].join(' '));
        list = {
          get length() { return tokens().length; },
          get value() { return tokens().join(' '); },
          item: i => tokens()[i] ?? null,
          contains: t => tokens().includes(t),
          add(...ts) { const s = new Set(tokens()); for (const t of ts) if (t) s.add(t); write(s); },
          remove(...ts) { const s = new Set(tokens()); for (const t of ts) s.delete(t); write(s); },
          toggle(t, force) {
            const s = new Set(tokens());
            const on = force === undefined ? !s.has(t) : !!force;
            if (on) s.add(t); else s.delete(t);
            write(s);
            return on;
          },
          replace(a, b) { const s = new Set(tokens()); if (!s.has(a)) return false; s.delete(a); s.add(b); write(s); return true; },
          forEach(fn, self) { tokens().forEach(fn, self); },
          [Symbol.iterator]() { return tokens()[Symbol.iterator](); },
        };
        classLists.set(this, list);
      }
      return list;
    },
  });

  // HTMLElement.
  method(P.html, 'blur', function () {
    this.dispatchEvent(new Event('blur'));
  });
  method(P.html, 'click', function () {
    const clickEvent = new Event('click', {bubbles: true, cancelable: true});
    clickEvent.button = 0;
    this.dispatchEvent(clickEvent);
  });
  define(P.html, 'isContentEditable', {get() { return this.hasAttribute('contenteditable'); }});
  booleanAttribute(P.html, 'contentEditable', 'contenteditable');
  booleanAttribute(P.html, 'draggable');
  booleanAttribute(P.html, 'hidden');
  booleanAttribute(P.html, 'spellcheck');
  stringAttribute(P.html, 'accessKey', 'accesskey');
  stringAttribute(P.html, 'dir');
  stringAttribute(P.html, 'lang');
  stringAttribute(P.html, 'title');

  // The classes linkedom gives a tag of its own, with their properties.
  const tag = (name, className, build) => {
    const proto = Object.create(P.html);
    build(proto);
    const ctor = function () { throw new TypeError('Illegal constructor'); };
    ctor.prototype = proto;
    define(proto, 'constructor', {value: ctor, writable: true});
    if (!(className in win)) win[className] = ctor;
    registerTag(name, proto);
    return proto;
  };
  tag('input', 'HTMLInputElement', p => {
    define(p, 'autofocus', {
      get() { return this.hasAttribute('autofocus') || -1; },
      set(value) { if (value) this.setAttribute('autofocus', ''); else this.removeAttribute('autofocus'); },
    });
    booleanAttribute(p, 'disabled');
    plainAttribute(p, 'name');
    plainAttribute(p, 'placeholder');
    plainAttribute(p, 'type');
    stringAttribute(p, 'value');
  });
  tag('button', 'HTMLButtonElement', p => {
    booleanAttribute(p, 'disabled');
    plainAttribute(p, 'name');
    plainAttribute(p, 'type');
  });
  tag('select', 'HTMLSelectElement', p => {
    define(p, 'options', {get() { return this.querySelectorAll('option'); }});
    booleanAttribute(p, 'disabled');
    plainAttribute(p, 'name');
    define(p, 'value', {get() { return this.querySelector('option[selected]')?.value; }});
  });
  tag('option', 'HTMLOptionElement', p => {
    stringAttribute(p, 'value');
    define(p, 'selected', {
      get() { return this.hasAttribute('selected'); },
      set(value) {
        const option = this.parentElement?.querySelector('option[selected]');
        if (option && option !== this) option.selected = false;
        if (value) this.setAttribute('selected', ''); else this.removeAttribute('selected');
      },
    });
  });
  tag('textarea', 'HTMLTextAreaElement', p => {
    booleanAttribute(p, 'disabled');
    plainAttribute(p, 'name');
    plainAttribute(p, 'placeholder');
    plainAttribute(p, 'type');
    define(p, 'value', {
      get() { return this.textContent; },
      set(content) { this.textContent = content; },
    });
  });
  tag('a', 'HTMLAnchorElement', p => {
    define(p, 'href', {
      get() { return encodeURI(decodeURI(this.getAttribute('href') || '')).trim(); },
      set(value) { this.setAttribute('href', decodeURI(value)); },
    });
    define(p, 'download', {
      get() { return encodeURI(decodeURI(this.getAttribute('download') || '')); },
      set(value) { this.setAttribute('download', decodeURI(value)); },
    });
    stringAttribute(p, 'target');
    stringAttribute(p, 'type');
    stringAttribute(p, 'rel');
  });
  tag('img', 'HTMLImageElement', p => {
    stringAttribute(p, 'alt');
    stringAttribute(p, 'sizes');
    stringAttribute(p, 'src');
    stringAttribute(p, 'srcset');
    stringAttribute(p, 'title');
    numericAttribute(p, 'width');
    numericAttribute(p, 'height');
  });
  for (const [name, className] of [
    ['div', 'HTMLDivElement'],
    ['span', 'HTMLSpanElement'],
    ['label', 'HTMLLabelElement'],
    ['details', 'HTMLDetailsElement'],
    ['template', 'HTMLTemplateElement'],
  ])
    tag(name, className, () => {});
});

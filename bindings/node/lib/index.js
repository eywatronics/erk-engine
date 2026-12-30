// Erk from JavaScript and TypeScript: an app, its document's elements and
// their events, over the low level (lowlevel.js), which stays one import
// away. The same meaning as the Python and Go bindings (M6 plan,
// decisions 7, 8 and 11).

import * as ll from "./lowlevel.js";

export { ErkError } from "./lowlevel.js";
export * as lowlevel from "./lowlevel.js";
export {
  BUTTON_MIDDLE,
  BUTTON_PRIMARY,
  BUTTON_SECONDARY,
  KEY_ARROW_DOWN,
  KEY_ARROW_LEFT,
  KEY_ARROW_RIGHT,
  KEY_ARROW_UP,
  KEY_BACKSPACE,
  KEY_CHARACTER,
  KEY_DELETE,
  KEY_END,
  KEY_ENTER,
  KEY_ESCAPE,
  KEY_F1,
  KEY_F10,
  KEY_F11,
  KEY_F12,
  KEY_F13,
  KEY_F14,
  KEY_F15,
  KEY_F16,
  KEY_F17,
  KEY_F18,
  KEY_F19,
  KEY_F2,
  KEY_F20,
  KEY_F21,
  KEY_F22,
  KEY_F23,
  KEY_F24,
  KEY_F3,
  KEY_F4,
  KEY_F5,
  KEY_F6,
  KEY_F7,
  KEY_F8,
  KEY_F9,
  KEY_HOME,
  KEY_OTHER,
  KEY_SPACE,
  KEY_TAB,
  LOG_DEBUG,
  LOG_ERROR,
  LOG_INFO,
  LOG_WARNING,
  MOD_ALT,
  MOD_CONTROL,
  MOD_META,
  MOD_SHIFT,
  RESOURCE_FONT,
  RESOURCE_IMAGE,
  RESOURCE_STYLESHEET,
} from "./constants.js";

/** Event names, as DOM spells them, and their kinds. */
export const EVENTS = Object.freeze({
  click: ll.EVENT_CLICK,
  input: ll.EVENT_INPUT,
  change: ll.EVENT_CHANGE,
  submit: ll.EVENT_SUBMIT,
  keydown: ll.EVENT_KEY_DOWN,
  keyup: ll.EVENT_KEY_UP,
  focus: ll.EVENT_FOCUS,
  blur: ll.EVENT_BLUR,
  toggle: ll.EVENT_TOGGLE,
  beforetoggle: ll.EVENT_BEFORETOGGLE,
  cancel: ll.EVENT_CANCEL,
  close: ll.EVENT_CLOSE,
  command: ll.EVENT_COMMAND,
});
const eventNames = new Map(Object.entries(EVENTS).map(([name, kind]) => [kind, name]));

const NO_LIMIT = 0xffff_ffff_ffff_ffffn;

// How often run() turns the window, never waiting in a turn (M6 plan,
// decision 6). Below 15.6 ms on purpose: Node on Windows keeps the system's
// 15.6 ms timer steps, and there a 16 ms setTimeout often waits two of them
// (measured: 37 turns a second); 14 ms waits one (58), and is 14 ms in Bun
// and elsewhere. The costs are in the plan's notes.
const TURN_MS = 14;

/** Calls `fn`; null when Erk says there is nothing (NOT_FOUND). */
function orNull(fn) {
  try {
    return fn();
  } catch (error) {
    if (error instanceof ll.ErkError && error.code === "NOT_FOUND") {
      return null;
    }
    throw error;
  }
}

/** An Erk app on this thread, which becomes its UI thread.
 *
 * With `headless: true` there is no window: `tick` paints frames that
 * `frame` returns, and `click`, `type` and `press` send input, for tests
 * and pictures. `embeddedFonts: true` uses only Erk's own fonts, so a frame
 * is the same on every machine. A window draws on the GPU where there is
 * one: `cpu: true` draws it on the CPU instead, which takes far less
 * memory, and `gl: true` uses OpenGL rather than the platform's own
 * graphics API (on Windows DX12); `cpu` wins. `resource(request)` is asked for each
 * image, stylesheet and font the page names, and answers with
 * `request.complete(bytes)` or `request.fail()`, now or later;
 * `log(level, message)` gets Erk's messages from `logLevel` up.
 *
 * `destroy()` ends the app; so does leaving a `using` block. */
export class App {
  #handle;
  // run()'s: the next turn's timer, and how its promise settles.
  #timer = undefined;
  #settle = undefined;

  constructor({
    width = 800,
    height = 600,
    title = "",
    scale = 0,
    headless = false,
    embeddedFonts = false,
    cpu = false,
    gl = false,
    resource,
    log,
    logLevel = 0,
  } = {}) {
    const flags =
      (headless ? ll.APP_HEADLESS : 0) |
      (embeddedFonts ? ll.APP_EMBEDDED_FONTS : 0) |
      (cpu ? ll.APP_CPU : 0) |
      (gl ? ll.APP_GL : 0);
    this.#handle = ll.appCreate({
      width,
      height,
      title,
      scale,
      flags,
      logLevel,
      log,
      resource:
        resource &&
        ((request, kind, url) => {
          resource(new Request(this, request, kind, url));
        }),
    });
  }

  /** The app for `lowlevel`; throws once it is destroyed. */
  get handle() {
    if (this.#handle === null) {
      const error = new Error("the app is destroyed");
      error.code = "ERR_ERK_DESTROYED";
      throw error;
    }
    return this.#handle;
  }

  /** End the app: every subscription ends, every element goes stale. A
   * second call does nothing. */
  destroy() {
    if (this.#handle !== null) {
      ll.appDestroy(this.#handle);
      this.#handle = null;
      // The window is gone with the app: run() has ended.
      this.#ended()?.resolve();
    }
  }

  [Symbol.dispose]() {
    this.destroy();
  }

  // The window.

  /** A turn of the window from your own loop, waiting at most `timeoutMs`
   * for something to happen (null or Infinity: no limit); false once the
   * window has closed. The first turn opens it. */
  pump(timeoutMs = 0) {
    const ns =
      timeoutMs === null || timeoutMs === Infinity
        ? NO_LIMIT
        : BigInt(Math.max(0, Math.round(timeoutMs * 1e6)));
    return ll.appPump(this.handle, ns);
  }

  /** Open the window and turn it from JavaScript's own event loop until it
   * closes: a promise that resolves then, or rejects with what a callback
   * threw (which closed the window) or what a turn failed with. Each turn
   * handles what happened and paints, without waiting; between turns
   * JavaScript's timers, promises and I/O run. */
  run() {
    if (this.#settle) {
      const error = new Error("the window is running already");
      error.code = "ERR_ERK_RUNNING";
      return Promise.reject(error);
    }
    const handle = this.handle;
    return new Promise((resolve, reject) => {
      this.#settle = { resolve, reject };
      const turn = () => {
        this.#timer = undefined;
        let open;
        try {
          open = ll.appPump(handle, 0n);
        } catch (error) {
          this.#ended()?.reject(error);
          return;
        }
        if (!open) {
          this.#ended()?.resolve();
        } else if (this.#settle) {
          this.#timer = setTimeout(turn, TURN_MS);
        }
      };
      turn();
    });
  }

  // run() has ended: no more turns; how its promise settles, if it ran.
  #ended() {
    clearTimeout(this.#timer);
    this.#timer = undefined;
    const settle = this.#settle;
    this.#settle = undefined;
    return settle;
  }

  /** Close the window at the end of this turn; from a callback too. */
  close() {
    ll.appClose(this.handle);
  }

  /** Run `fn()` on the UI thread before the next frame. */
  post(fn) {
    ll.appPost(this.handle, fn);
  }

  // DevTools and hot reload.

  /** Bind Erk's DevTools to the app: `key` (F12, as in Chrome) opens and
   * closes it in a window of its own and never reaches the page;
   * KEY_OTHER binds no key, for toggleDevTools alone. Once per app, not
   * from a callback. */
  enableDevTools(key = ll.KEY_F12) {
    ll.devtoolsEnable(this.handle, key);
  }

  /** Open DevTools if it is closed, close it if it is open. From a
   * callback too (a button of your own), at the end of the turn. */
  toggleDevTools() {
    ll.devtoolsToggle(this.handle);
  }

  /** Resource `url`'s content changed (your file watcher saw it): Erk asks
   * `resource` for it again and applies it in place, a style sheet
   * without losing the page's state. Whether the page had asked for
   * `url`; any other URL is ignored. */
  resourceChanged(url) {
    return ll.resourceChanged(this.handle, url);
  }

  // Headless.

  /** A turn of a headless app at `nowNs` on your clock: what arrived is
   * handled and a frame painted if anything that shows changed. */
  tick(nowNs = 0) {
    ll.appTick(this.handle, nowNs);
  }

  /** When the page next changes by itself (a caret's blink, a
   * transition's frame) on `tick`'s clock; null while nothing moves. */
  nextTick() {
    return orNull(() => ll.appNextTick(this.handle));
  }

  /** A headless app's last frame: premultiplied RGBA8, row by row. */
  frame() {
    return ll.appFrame(this.handle);
  }

  /** A primary button's press and release at (x, y), in CSS pixels. */
  click(x, y) {
    for (const kind of [ll.INPUT_POINTER_DOWN, ll.INPUT_POINTER_UP]) {
      ll.appInput(this.handle, { kind, x, y, button: ll.BUTTON_PRIMARY });
    }
  }

  /** A key's press and release (KEY_*); `text` for KEY_CHARACTER. */
  press(key, text = "", modifiers = 0) {
    for (const kind of [ll.INPUT_KEY_DOWN, ll.INPUT_KEY_UP]) {
      ll.appInput(this.handle, { kind, key, text, modifiers });
    }
  }

  /** `text` typed a key at a time, as `press` sends them. */
  type(text) {
    for (const character of text) {
      if (character === " ") {
        this.press(ll.KEY_SPACE, " ");
      } else {
        this.press(ll.KEY_CHARACTER, character);
      }
    }
  }

  /** Where the focused text field's caret is; null without one. */
  caretRect() {
    return orNull(() => ll.appCaretRect(this.handle));
  }

  /** The host's clipboard: `read()` gives its text (null: none), `write`
   * takes copied text. Until set the app has its own. */
  setClipboard(read, write) {
    ll.appSetClipboard(this.handle, read, write);
  }

  // The document.

  /** Replace the document with `html`; every element goes stale. */
  loadHtml(html) {
    ll.loadHtml(this.handle, html);
  }

  /** The document itself, whose child is the `html` element. */
  get root() {
    return new Element(this, ll.documentRoot(this.handle));
  }

  /** The first element matching `selector`, or null. */
  query(selector) {
    return this.element(ll.query(this.handle, ll.NODE_NONE, selector));
  }

  /** Every element matching `selector`, in document order. */
  queryAll(selector) {
    return ll.queryAll(this.handle, ll.NODE_NONE, selector).map((id) => new Element(this, id));
  }

  /** A new element, outside the document until appended. */
  create(tag) {
    return new Element(this, ll.nodeCreate(this.handle, tag));
  }

  /** A new text node, outside the document until appended. */
  createText(text) {
    return new Element(this, ll.textCreate(this.handle, text));
  }

  /** No frame shows the document until `fn` returns: a group of changes
   * appears at once. Nests. No rollback: what `fn` changed before it
   * threw stays. Returns what `fn` returns. */
  transaction(fn) {
    ll.transactionBegin(this.handle);
    try {
      return fn();
    } finally {
      ll.transactionCommit(this.handle);
    }
  }

  /** Changes gathered and applied in one call (`Batch.apply`). */
  batch() {
    return new Batch(this);
  }

  /** The topmost element at (x, y) in the last frame, or null. */
  inspectAt(x, y) {
    return this.element(ll.inspectAt(this.handle, x, y));
  }

  /** Outline `element`'s boxes over the page; null clears. */
  highlight(element) {
    ll.highlight(this.handle, element ? element.id : ll.NODE_NONE);
  }

  /** How long the last painted frame's stages took; null before one. */
  lastFrameTimings() {
    return orNull(() => ll.lastFrameTimings(this.handle));
  }

  /** The element for a node id, or null for NODE_NONE (0n). */
  element(id) {
    return id === 0n ? null : new Element(this, id);
  }
}

/** A resource the page asked for: answer it once, now or later. */
export class Request {
  constructor(app, id, kind, url) {
    this.app = app;
    this.id = id;
    this.kind = kind;
    this.url = url;
  }

  /** The resource's bytes (a Uint8Array, an ArrayBuffer or a string), and
   * their MIME type if known. */
  complete(data, mime = "") {
    const bytes = typeof data === "string" ? new TextEncoder().encode(data) : data;
    ll.resourceComplete(this.app.handle, this.id, ll.OK, mime, bytes);
  }

  /** No resource: the page draws without it. */
  fail(status = ll.ERR_NOT_FOUND) {
    ll.resourceComplete(this.app.handle, this.id, status);
  }
}

/** A node of an app's document: an id and the app, nothing more. Two
 * elements with the same id are the same node: `a.equals(b)`, or compare
 * `a.id === b.id`. Reading or changing it after it was removed throws
 * ErkError with code "STALE_NODE". */
export class Element {
  constructor(app, id) {
    this.app = app;
    this.id = id;
  }

  equals(other) {
    return other instanceof Element && other.app === this.app && other.id === this.id;
  }

  toString() {
    return `Element(${this.id})`;
  }

  // What it is.

  /** The element's tag, lower case; empty for other nodes. */
  get tag() {
    return orNull(() => ll.nodeTag(this.app.handle, this.id)) ?? "";
  }

  /** NODE_ELEMENT, NODE_TEXT, ... from `lowlevel`. */
  get kind() {
    return ll.nodeKind(this.app.handle, this.id);
  }

  get parent() {
    return this.app.element(ll.nodeParent(this.app.handle, this.id));
  }

  get children() {
    const handle = this.app.handle;
    const count = ll.nodeChildCount(handle, this.id);
    const children = [];
    for (let index = 0; index < count; index++) {
      children.push(new Element(this.app, ll.nodeChildAt(handle, this.id, index)));
    }
    return children;
  }

  /** Its border box in the last frame, in CSS pixels; null if not shown. */
  get box() {
    const box = orNull(() => ll.nodeBox(this.app.handle, this.id));
    return box && { x: box.x, y: box.y, width: box.width, height: box.height };
  }

  // What it holds.

  /** Its text, as DOM's `textContent`; setting it replaces its children
   * with that text. */
  get text() {
    return ll.nodeText(this.app.handle, this.id);
  }

  set text(value) {
    ll.nodeSetText(this.app.handle, this.id, value);
  }

  /** A form control's value, as DOM's `value`. */
  get value() {
    return ll.nodeValue(this.app.handle, this.id);
  }

  set value(value) {
    ll.nodeSetValue(this.app.handle, this.id, value);
  }

  /** A checkbox's or radio button's state, or an option's selection. */
  get checked() {
    return ll.nodeChecked(this.app.handle, this.id);
  }

  set checked(value) {
    ll.nodeSetChecked(this.app.handle, this.id, value);
  }

  /** Attribute `name`'s value, or null without one. */
  getAttribute(name) {
    return orNull(() => ll.nodeAttr(this.app.handle, this.id, name));
  }

  setAttribute(name, value) {
    ll.nodeSetAttr(this.app.handle, this.id, name, value);
  }

  hasAttribute(name) {
    return this.getAttribute(name) !== null;
  }

  /** Take attribute `name` away; nothing happens without one. */
  removeAttribute(name) {
    orNull(() => ll.nodeRemoveAttr(this.app.handle, this.id, name));
  }

  /** Its attributes as [name, value] pairs, in the order written. */
  get attributes() {
    const handle = this.app.handle;
    const count = ll.nodeAttributeCount(handle, this.id);
    const pairs = [];
    for (let index = 0; index < count; index++) {
      pairs.push(ll.nodeAttributeAt(handle, this.id, index));
    }
    return pairs;
  }

  /** Its classes, as DOM's `classList`. */
  get classList() {
    return new ClassList(this);
  }

  /** Its inline style, as CSSOM's `style` declaration. */
  get style() {
    return new Style(this);
  }

  /** Its computed style, as `name: value;` lines. */
  get computedStyle() {
    return ll.nodeComputedStyle(this.app.handle, this.id);
  }

  // The tree.

  /** The first element inside this one matching `selector`, or null. */
  query(selector) {
    return this.app.element(ll.query(this.app.handle, this.id, selector));
  }

  queryAll(selector) {
    return ll.queryAll(this.app.handle, this.id, selector).map((id) => new Element(this.app, id));
  }

  /** Put `child` last in this element; returns it. */
  append(child) {
    ll.nodeAppend(this.app.handle, this.id, child.id);
    return child;
  }

  /** Put `child` in this element before `before` (null: last). */
  insertBefore(child, before) {
    ll.nodeInsertBefore(this.app.handle, this.id, child.id, before ? before.id : ll.NODE_NONE);
    return child;
  }

  /** Take it out of the document with everything in it: they go stale and
   * their subscriptions end. */
  remove() {
    ll.nodeRemove(this.app.handle, this.id);
  }

  focus() {
    ll.nodeFocus(this.app.handle, this.id);
  }

  // Dialogs and popovers, as DOM's methods, without their events.

  show() {
    ll.dialogShow(this.app.handle, this.id);
  }

  showModal() {
    ll.dialogShowModal(this.app.handle, this.id);
  }

  /** Close a dialog; `returnValue` becomes its return value if given. */
  close(returnValue) {
    ll.dialogClose(this.app.handle, this.id, returnValue);
  }

  get returnValue() {
    return ll.dialogReturnValue(this.app.handle, this.id);
  }

  showPopover() {
    ll.popoverShow(this.app.handle, this.id);
  }

  hidePopover() {
    ll.popoverHide(this.app.handle, this.id);
  }

  // Events.

  /** Call `fn(event)` when `event` ("click", "input", ...) reaches this
   * element: at its target and bubbling up, or with `{ capture: true }`
   * on the way down. Ends with `off()`, or when the element is removed. */
  on(event, fn, { capture = false } = {}) {
    const kind = EVENTS[event];
    if (kind === undefined) {
      throw new TypeError(`no event "${event}"; Erk has ${Object.keys(EVENTS).join(", ")}`);
    }
    const app = this.app;
    const subscribe = capture ? ll.onCapture : ll.on;
    const id = subscribe(app.handle, this.id, kind, (raw) => fn(new Event(app, raw)));
    return new Subscription(app, id);
  }
}

/** A subscription: `off()` ends it. */
export class Subscription {
  constructor(app, id) {
    this.app = app;
    this.id = id;
  }

  off() {
    ll.off(this.app.handle, this.id);
  }
}

/** An event, as its subscription's function gets it. `preventDefault` and
 * `stopPropagation` work while the function runs. */
export class Event {
  #app;
  #raw;

  constructor(app, raw) {
    this.#app = app;
    this.#raw = raw;
  }

  /** Its name: "click", "keydown", ... */
  get type() {
    return eventNames.get(this.#raw.kind) ?? String(this.#raw.kind);
  }

  /** Where it happened. */
  get target() {
    return new Element(this.#app, this.#raw.target);
  }

  /** Whose subscription this is. */
  get currentTarget() {
    return new Element(this.#app, this.#raw.currentTarget);
  }

  /** PHASE_CAPTURE, PHASE_TARGET or PHASE_BUBBLE from `lowlevel`. */
  get phase() {
    return this.#raw.phase;
  }

  get x() {
    return this.#raw.x;
  }

  get y() {
    return this.#raw.y;
  }

  /** A key event's key: KEY_*. */
  get key() {
    return this.#raw.key;
  }

  /** A key event's text, or an input event's value. */
  get text() {
    return this.#raw.text;
  }

  get modifiers() {
    return this.#raw.modifiers;
  }

  /** A command event's command. */
  get command() {
    return this.#raw.command;
  }

  /** A command event's invoker, or null. */
  get source() {
    return this.#app.element(this.#raw.source);
  }

  preventDefault() {
    ll.eventPreventDefault(this.#app.handle);
  }

  stopPropagation() {
    ll.eventStopPropagation(this.#app.handle);
  }
}

/** An element's classes, as DOM's `classList`. */
export class ClassList {
  #element;

  constructor(element) {
    this.#element = element;
  }

  contains(name) {
    return ll.nodeHasClass(this.#element.app.handle, this.#element.id, name);
  }

  add(...names) {
    for (const name of names) {
      ll.nodeAddClass(this.#element.app.handle, this.#element.id, name);
    }
  }

  /** Take the names out; nothing happens for one that was not there. */
  remove(...names) {
    for (const name of names) {
      ll.nodeRemoveClass(this.#element.app.handle, this.#element.id, name);
    }
  }

  /** Add `name` if absent and take it out if present, or, with `force`,
   * make it so; whether it is there after. */
  toggle(name, force) {
    const on = force === undefined ? !this.contains(name) : force;
    if (on) {
      this.add(name);
    } else {
      this.remove(name);
    }
    return on;
  }

  *[Symbol.iterator]() {
    const names = (this.#element.getAttribute("class") ?? "").split(/\s+/).filter(Boolean);
    yield* new Set(names);
  }
}

/** An element's inline style, as CSSOM's declaration. */
export class Style {
  #element;

  constructor(element) {
    this.#element = element;
  }

  /** Set `name` to `value`: a shorthand sets its longhands, `--name` is a
   * custom property, "" removes it. ErkError INVALID_ARGUMENT for a name
   * Erk does not know or a value it does not take. */
  setProperty(name, value) {
    ll.nodeSetStyleProperty(this.#element.app.handle, this.#element.id, name, value);
  }

  /** `name`'s value as CSSOM serializes it; "" when not set. */
  getPropertyValue(name) {
    return orNull(() => ll.nodeStyleProperty(this.#element.app.handle, this.#element.id, name)) ?? "";
  }

  removeProperty(name) {
    ll.nodeRemoveStyleProperty(this.#element.app.handle, this.#element.id, name);
  }
}

/** Changes gathered, then applied in one call: `create` and `createText`
 * give the new node's place in the batch, which the later changes of the
 * same batch name it by. `apply()` returns the created elements, in the
 * order they were created. A change that fails stops the batch: the ones
 * before it stay, and its ErkError has `failedAt`, its position. */
export class Batch {
  #app;
  #count = 0;
  #kinds = new Uint32Array(64);
  #nodes = new BigUint64Array(192);
  #lengths = new Int32Array(128);
  #parts = [];
  #creates = [];

  constructor(app) {
    this.#app = app;
  }

  #push(kind, node = 0n, parent = 0n, before = 0n, name = undefined, value = undefined) {
    // Checked before anything is kept: a refused change leaves no trace.
    checkText(name);
    checkText(value);
    const i = this.#count++;
    if (i === this.#kinds.length) {
      const kinds = new Uint32Array(2 * i);
      kinds.set(this.#kinds);
      this.#kinds = kinds;
      const nodes = new BigUint64Array(6 * i);
      nodes.set(this.#nodes);
      this.#nodes = nodes;
      const lengths = new Int32Array(4 * i);
      lengths.set(this.#lengths);
      this.#lengths = lengths;
    }
    this.#kinds[i] = kind;
    this.#nodes[3 * i] = node;
    this.#nodes[3 * i + 1] = parent;
    this.#nodes[3 * i + 2] = before;
    this.#lengths[2 * i] = this.#text(name);
    this.#lengths[2 * i + 1] = this.#text(value);
    return i;
  }

  // A name or value goes into the batch's one string; its length in it, or
  // -1 for none.
  #text(text) {
    if (text === undefined) {
      return -1;
    }
    this.#parts.push(text);
    return text.length;
  }

  /** A new element; its id in this batch. */
  create(tag) {
    const i = this.#push(ll.MUTATION_CREATE_ELEMENT, 0n, 0n, 0n, undefined, tag);
    this.#creates.push(i);
    return BigInt(ll.NEW_NODE + i);
  }

  /** A new text node; its id in this batch. */
  createText(text) {
    const i = this.#push(ll.MUTATION_CREATE_TEXT, 0n, 0n, 0n, undefined, text);
    this.#creates.push(i);
    return BigInt(ll.NEW_NODE + i);
  }

  append(parent, child) {
    this.#push(ll.MUTATION_APPEND, idOf(child), idOf(parent));
    return this;
  }

  insertBefore(parent, child, before) {
    this.#push(ll.MUTATION_INSERT_BEFORE, idOf(child), idOf(parent), before ? idOf(before) : 0n);
    return this;
  }

  remove(node) {
    this.#push(ll.MUTATION_REMOVE, idOf(node));
    return this;
  }

  setText(node, text) {
    this.#push(ll.MUTATION_SET_TEXT, idOf(node), 0n, 0n, undefined, text);
    return this;
  }

  setAttribute(node, name, value) {
    this.#push(ll.MUTATION_SET_ATTR, idOf(node), 0n, 0n, name, value);
    return this;
  }

  removeAttribute(node, name) {
    this.#push(ll.MUTATION_REMOVE_ATTR, idOf(node), 0n, 0n, name);
    return this;
  }

  addClass(node, name) {
    this.#push(ll.MUTATION_ADD_CLASS, idOf(node), 0n, 0n, undefined, name);
    return this;
  }

  removeClass(node, name) {
    this.#push(ll.MUTATION_REMOVE_CLASS, idOf(node), 0n, 0n, undefined, name);
    return this;
  }

  setStyleProperty(node, name, value) {
    this.#push(ll.MUTATION_SET_STYLE_PROPERTY, idOf(node), 0n, 0n, name, value);
    return this;
  }

  removeStyleProperty(node, name) {
    this.#push(ll.MUTATION_REMOVE_STYLE_PROPERTY, idOf(node), 0n, 0n, name);
    return this;
  }

  /** How many changes it holds. */
  get length() {
    return this.#count;
  }

  /** Apply them all in one call; the batch is empty after. */
  apply() {
    const count = this.#count;
    const kinds = this.#kinds.subarray(0, count);
    const nodes = this.#nodes.subarray(0, 3 * count);
    const lengths = this.#lengths.subarray(0, 2 * count);
    const text = this.#parts.join("");
    const creates = this.#creates;
    this.#count = 0;
    this.#parts = [];
    this.#creates = [];
    const created = ll.apply(this.#app.handle, kinds, nodes, lengths, text);
    return creates.map((i) => new Element(this.#app, created[i]));
  }
}

function checkText(text) {
  if (text !== undefined && typeof text !== "string") {
    throw new TypeError(`expected a string, got ${text === null ? "null" : typeof text}`);
  }
}

function idOf(node) {
  return node instanceof Element ? node.id : node;
}

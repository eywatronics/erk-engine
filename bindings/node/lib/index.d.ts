// Erk's object layer (index.js): an app, its elements, their events.

import type { AppHandle, Frame, FrameTimings, NodeId, Rect } from "./lowlevel.js";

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
export type { Frame, FrameTimings, NodeId, Rect } from "./lowlevel.js";

export type EventName =
  | "click"
  | "input"
  | "change"
  | "submit"
  | "keydown"
  | "keyup"
  | "focus"
  | "blur"
  | "toggle"
  | "beforetoggle"
  | "cancel"
  | "close"
  | "command";

export declare const EVENTS: Readonly<Record<EventName, number>>;

export interface AppOptions {
  width?: number;
  height?: number;
  title?: string;
  scale?: number;
  /** No window: tick, frame and input instead. */
  headless?: boolean;
  /** Only Erk's own fonts: the same frame on every machine. */
  embeddedFonts?: boolean;
  /** Draw the window on the CPU, not the GPU: far less memory. */
  cpu?: boolean;
  /** Draw the window through OpenGL rather than the platform's own
   * graphics API (on Windows DX12); `cpu` wins. */
  gl?: boolean;
  resource?: (request: Request) => void;
  log?: (level: number, message: string) => void;
  logLevel?: number;
}

export declare class App implements Disposable {
  constructor(options?: AppOptions);
  /** The app for `lowlevel`; throws once destroyed. */
  readonly handle: AppHandle;
  destroy(): void;
  [Symbol.dispose](): void;

  /** A turn of the window, waiting at most `timeoutMs` (null or Infinity:
   * no limit); false once it has closed. */
  pump(timeoutMs?: number | null): boolean;
  /** Open the window and turn it from JavaScript's event loop until it
   * closes; rejects with what a callback threw. */
  run(): Promise<void>;
  close(): void;
  post(fn: () => void): void;
  /** Bind Erk's DevTools to the app: `key` (KEY_F12, as in Chrome;
   * KEY_OTHER: none) opens and closes it and never reaches the page. */
  enableDevTools(key?: number): void;
  /** Open DevTools if it is closed, close it if it is open; from a
   * callback, at the end of the turn. */
  toggleDevTools(): void;
  /** Resource `url`'s content changed (hot reload): whether the page had
   * asked for it. */
  resourceChanged(url: string): boolean;

  tick(nowNs?: bigint | number): void;
  nextTick(): number | null;
  frame(): Frame;
  click(x: number, y: number): void;
  press(key: number, text?: string, modifiers?: number): void;
  type(text: string): void;
  caretRect(): Rect | null;
  setClipboard(read: () => string | null | undefined, write: (text: string) => void): void;

  loadHtml(html: string): void;
  readonly root: Element;
  query(selector: string): Element | null;
  queryAll(selector: string): Element[];
  create(tag: string): Element;
  createText(text: string): Element;
  transaction<T>(fn: () => T): T;
  batch(): Batch;
  inspectAt(x: number, y: number): Element | null;
  highlight(element: Element | null): void;
  lastFrameTimings(): FrameTimings | null;
  element(id: NodeId): Element | null;
}

export declare class Request {
  readonly app: App;
  readonly id: bigint;
  /** RESOURCE_IMAGE, RESOURCE_STYLESHEET or RESOURCE_FONT. */
  readonly kind: number;
  readonly url: string;
  complete(data: Uint8Array | ArrayBuffer | string, mime?: string): void;
  fail(status?: number): void;
}

export declare class Element {
  constructor(app: App, id: NodeId);
  readonly app: App;
  readonly id: NodeId;
  equals(other: unknown): boolean;

  readonly tag: string;
  readonly kind: number;
  readonly parent: Element | null;
  readonly children: Element[];
  readonly box: Rect | null;

  text: string;
  value: string;
  checked: boolean;
  getAttribute(name: string): string | null;
  setAttribute(name: string, value: string): void;
  hasAttribute(name: string): boolean;
  removeAttribute(name: string): void;
  readonly attributes: Array<[name: string, value: string]>;
  readonly classList: ClassList;
  readonly style: Style;
  readonly computedStyle: string;

  query(selector: string): Element | null;
  queryAll(selector: string): Element[];
  append<T extends Element>(child: T): T;
  insertBefore<T extends Element>(child: T, before: Element | null): T;
  remove(): void;
  focus(): void;

  show(): void;
  showModal(): void;
  close(returnValue?: string): void;
  readonly returnValue: string;
  showPopover(): void;
  hidePopover(): void;

  on(event: EventName, fn: (event: Event) => void, options?: { capture?: boolean }): Subscription;
}

export declare class Subscription {
  readonly app: App;
  readonly id: bigint;
  off(): void;
}

export declare class Event {
  readonly type: EventName | string;
  readonly target: Element;
  readonly currentTarget: Element;
  readonly phase: number;
  readonly x: number;
  readonly y: number;
  readonly key: number;
  readonly text: string;
  readonly modifiers: number;
  readonly command: string;
  readonly source: Element | null;
  preventDefault(): void;
  stopPropagation(): void;
}

export declare class ClassList implements Iterable<string> {
  contains(name: string): boolean;
  add(...names: string[]): void;
  remove(...names: string[]): void;
  toggle(name: string, force?: boolean): boolean;
  [Symbol.iterator](): Iterator<string>;
}

export declare class Style {
  setProperty(name: string, value: string): void;
  getPropertyValue(name: string): string;
  removeProperty(name: string): void;
}

/** A node in a batch: an element, or what `create` gave. */
export type BatchNode = Element | bigint;

export declare class Batch {
  create(tag: string): bigint;
  createText(text: string): bigint;
  append(parent: BatchNode, child: BatchNode): this;
  insertBefore(parent: BatchNode, child: BatchNode, before: BatchNode | null): this;
  remove(node: BatchNode): this;
  setText(node: BatchNode, text: string): this;
  setAttribute(node: BatchNode, name: string, value: string): this;
  removeAttribute(node: BatchNode, name: string): this;
  addClass(node: BatchNode, name: string): this;
  removeClass(node: BatchNode, name: string): this;
  setStyleProperty(node: BatchNode, name: string, value: string): this;
  removeStyleProperty(node: BatchNode, name: string): this;
  readonly length: number;
  /** The created elements, in the order they were created. */
  apply(): Element[];
}

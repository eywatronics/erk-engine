// erk.h, function for function (lowlevel.js). Node ids, subscriptions and
// resource requests are bigints; a u64 argument also takes a whole number.

export * from "./constants.js";

/** A node id: `index | generation << 32`; 0n is no node. */
export type NodeId = bigint;
export type U64 = bigint | number;

/** An app from appCreate: an opaque handle. */
export interface AppHandle {
  readonly __erkApp: unique symbol;
}

export declare class ErkError extends Error {
  constructor(status: number, functionName: string);
  /** The status's name: "STALE_NODE", "INVALID_ARGUMENT", ... */
  readonly code: string;
  readonly status: number;
  /** The C function that returned it. */
  readonly function: string;
  /** apply's failing mutation. */
  readonly failedAt?: number;
}

/** The platform packages' names, by `${process.platform}-${process.arch}`:
 * the addon comes from one of them unless it was built from source. */
export declare const PLATFORM_PACKAGES: Readonly<Record<string, string>>;

export interface AppOptions {
  width?: number;
  height?: number;
  scale?: number;
  title?: string;
  /** APP_HEADLESS, APP_EMBEDDED_FONTS, ... */
  flags?: number;
  resource?: (request: bigint, kind: number, url: string) => void;
  log?: (level: number, message: string) => void;
  logLevel?: number;
}

export interface RawEvent {
  kind: number;
  phase: number;
  target: NodeId;
  currentTarget: NodeId;
  x: number;
  y: number;
  modifiers: number;
  text: string;
  key: number;
  command: string;
  source: NodeId;
}

export interface Input {
  kind: number;
  x?: number;
  y?: number;
  dx?: number;
  dy?: number;
  button?: number;
  key?: number;
  text?: string;
  modifiers?: number;
  caret?: number;
}

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Box extends Rect {
  margin: [number, number, number, number];
  border: [number, number, number, number];
  padding: [number, number, number, number];
}

export interface Frame {
  width: number;
  height: number;
  /** Premultiplied RGBA8, row by row; a copy. */
  rgba: Uint8Array;
}

export interface FrameTimings {
  frame: number;
  styleNs: number;
  layoutNs: number;
  displayListNs: number;
  rasterNs: number;
}

export interface AccessNode extends Rect {
  role: number;
  node: NodeId;
  flags: number;
  level: number;
  name: string;
  value: string;
  childCount: number;
}

export declare function abiVersion(): number;
/** The ABI erk.h had when the addon was built. */
export declare const builtAbiVersion: number;
/** How many JS functions Erk holds: 0 once every subscription has ended. */
export declare function callbackCount(): number;

export declare function appCreate(options: AppOptions): AppHandle;
export declare function appDestroy(app: AppHandle): void;
export declare function appRun(app: AppHandle): void;
/** A turn of the window; whether it is still open. */
export declare function appPump(app: AppHandle, timeoutNs: U64): boolean;
export declare function appClose(app: AppHandle): void;
export declare function appPost(app: AppHandle, fn: () => void): void;
export declare function resourceComplete(
  app: AppHandle,
  request: U64,
  result: number,
  mime?: string,
  data?: Uint8Array | ArrayBuffer,
): void;
export declare function appTick(app: AppHandle, nowNs: U64): void;
export declare function appNextTick(app: AppHandle): number;
export declare function appCaretRect(app: AppHandle): Rect;
export declare function appSetClipboard(
  app: AppHandle,
  read: () => string | null | undefined,
  write: (text: string) => void,
): void;
export declare function appInput(app: AppHandle, input: Input): void;
export declare function appFrame(app: AppHandle): Frame;
export declare function nodeFocus(app: AppHandle, node: NodeId): void;
export declare function loadHtml(app: AppHandle, html: string): void;
export declare function documentRoot(app: AppHandle): NodeId;
/** The first match inside `scope` (0: the document), or 0n. */
export declare function query(app: AppHandle, scope: U64, selector: string): NodeId;
export declare function transactionBegin(app: AppHandle): void;
export declare function transactionCommit(app: AppHandle): void;
export declare function nodeSetText(app: AppHandle, node: NodeId, value: string): void;
export declare function nodeText(app: AppHandle, node: NodeId): string;
export declare function nodeCreate(app: AppHandle, tag: string): NodeId;
export declare function textCreate(app: AppHandle, value: string): NodeId;
export declare function nodeAppend(app: AppHandle, parent: NodeId, child: NodeId): void;
export declare function nodeInsertBefore(
  app: AppHandle,
  parent: NodeId,
  child: NodeId,
  before: U64,
): void;
export declare function nodeRemove(app: AppHandle, node: NodeId): void;
export declare function nodeSetAttr(app: AppHandle, node: NodeId, name: string, value: string): void;
export declare function dialogShow(app: AppHandle, node: NodeId): void;
export declare function dialogShowModal(app: AppHandle, node: NodeId): void;
export declare function dialogClose(app: AppHandle, node: NodeId, returnValue?: string): void;
export declare function dialogReturnValue(app: AppHandle, node: NodeId): string;
export declare function popoverShow(app: AppHandle, node: NodeId): void;
export declare function popoverHide(app: AppHandle, node: NodeId): void;
export declare function nodeRemoveAttr(app: AppHandle, node: NodeId, name: string): void;
export declare function nodeAttr(app: AppHandle, node: NodeId, name: string): string;
export declare function nodeValue(app: AppHandle, node: NodeId): string;
export declare function nodeSetValue(app: AppHandle, node: NodeId, value: string): void;
export declare function nodeChecked(app: AppHandle, node: NodeId): boolean;
export declare function nodeSetChecked(app: AppHandle, node: NodeId, checked: boolean): void;
export declare function nodeSetStyleProperty(
  app: AppHandle,
  node: NodeId,
  name: string,
  value: string,
): void;
export declare function nodeRemoveStyleProperty(app: AppHandle, node: NodeId, name: string): void;
export declare function nodeStyleProperty(app: AppHandle, node: NodeId, name: string): string;
export declare function nodeAddClass(app: AppHandle, node: NodeId, name: string): void;
export declare function nodeRemoveClass(app: AppHandle, node: NodeId, name: string): void;
export declare function nodeHasClass(app: AppHandle, node: NodeId, name: string): boolean;
export declare function queryAll(app: AppHandle, scope: U64, selector: string): NodeId[];
/** Mutation i: kinds[i]; node, parent, before at nodes[3i..3i+2]; name and
 * value the next pieces of `text`, lengths[2i] and lengths[2i+1] UTF-16
 * code units long (-1: none). The created ids, one a mutation. */
export declare function apply(
  app: AppHandle,
  kinds: Uint32Array,
  nodes: BigUint64Array,
  lengths: Int32Array,
  text: string,
): BigUint64Array;
export declare function on(
  app: AppHandle,
  node: NodeId,
  kind: number,
  fn: (event: RawEvent) => void,
): bigint;
export declare function onCapture(
  app: AppHandle,
  node: NodeId,
  kind: number,
  fn: (event: RawEvent) => void,
): bigint;
export declare function off(app: AppHandle, subscription: bigint): void;
export declare function eventStopPropagation(app: AppHandle): void;
export declare function eventPreventDefault(app: AppHandle): void;
export declare function nodeParent(app: AppHandle, node: NodeId): NodeId;
export declare function nodeChildAt(app: AppHandle, node: NodeId, index: number): NodeId;
export declare function nodeChildCount(app: AppHandle, node: NodeId): number;
export declare function nodeKind(app: AppHandle, node: NodeId): number;
export declare function nodeTag(app: AppHandle, node: NodeId): string;
export declare function nodeAttributeCount(app: AppHandle, node: NodeId): number;
export declare function nodeAttributeAt(
  app: AppHandle,
  node: NodeId,
  index: number,
): [name: string, value: string];
export declare function nodeBox(app: AppHandle, node: NodeId): Box;
export declare function nodeComputedStyle(app: AppHandle, node: NodeId): string;
export declare function inspectAt(app: AppHandle, x: number, y: number): NodeId;
export declare function highlight(app: AppHandle, node: U64): void;
export declare function lastFrameTimings(app: AppHandle): FrameTimings;
export declare function accessTree(app: AppHandle): number;
export declare function accessNode(app: AppHandle, index: number): AccessNode;
export declare function accessChild(app: AppHandle, index: number, at: number): number;
/** Resource `url`'s content changed (hot reload): whether the document had
 * asked for it. */
export declare function resourceChanged(app: AppHandle, url: string): boolean;
/** Bind DevTools to the app on `key` (KEY_F12; KEY_OTHER: none). */
export declare function devtoolsEnable(app: AppHandle, key: number): void;
/** Open DevTools if it is closed, close it if it is open. */
export declare function devtoolsToggle(app: AppHandle): void;

// erk.h, function for function: the addon (src/erk_node.c) and the error it
// throws. Node ids, subscriptions and resource requests are BigInts; a
// status other than OK throws ErkError. The object layer, index.js, is
// built on this and is what most programs want.

import { createRequire } from "node:module";

import * as constants from "./constants.js";

const codes = new Map(
  Object.entries(constants)
    .filter(([name]) => name.startsWith("ERR_"))
    .map(([name, value]) => [value, name.slice("ERR_".length)]),
);

/** A call into Erk failed: `code` is the status's name ("STALE_NODE"),
 * `status` its number, `function` the C function that returned it. */
export class ErkError extends Error {
  constructor(status, functionName) {
    const code = codes.get(status) ?? `STATUS_${status}`;
    super(`${functionName}: ${code.toLowerCase().replaceAll("_", " ")} (status ${status})`);
    this.name = "ErkError";
    this.code = code;
    this.status = status;
    this.function = functionName;
  }
}

const addon = createRequire(import.meta.url)("../build/erk.node");
addon.setErrorClass(ErkError);

export const {
  abiVersion,
  builtAbiVersion,
  callbackCount,
  appCreate,
  appDestroy,
  appRun,
  appPump,
  appClose,
  appPost,
  resourceComplete,
  appTick,
  appNextTick,
  appCaretRect,
  appSetClipboard,
  appInput,
  appFrame,
  nodeFocus,
  loadHtml,
  documentRoot,
  query,
  transactionBegin,
  transactionCommit,
  nodeSetText,
  nodeText,
  nodeCreate,
  textCreate,
  nodeAppend,
  nodeInsertBefore,
  nodeRemove,
  nodeSetAttr,
  dialogShow,
  dialogShowModal,
  dialogClose,
  dialogReturnValue,
  popoverShow,
  popoverHide,
  nodeRemoveAttr,
  nodeAttr,
  nodeValue,
  nodeSetValue,
  nodeChecked,
  nodeSetChecked,
  nodeSetStyleProperty,
  nodeRemoveStyleProperty,
  nodeStyleProperty,
  nodeAddClass,
  nodeRemoveClass,
  nodeHasClass,
  queryAll,
  apply,
  on,
  onCapture,
  off,
  eventStopPropagation,
  eventPreventDefault,
  nodeParent,
  nodeChildAt,
  nodeChildCount,
  nodeKind,
  nodeTag,
  nodeAttributeCount,
  nodeAttributeAt,
  nodeBox,
  nodeComputedStyle,
  inspectAt,
  highlight,
  lastFrameTimings,
  accessTree,
  accessNode,
  accessChild,
} = addon;

export * from "./constants.js";

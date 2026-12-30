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

// The addon and erk_ffi beside it: built from source into build/ (a
// checkout, `node build.mjs`), or else the platform's package, which npm
// and Bun install with this one as an optional dependency (M6.5). The
// packages' names, platform by platform, are PLATFORM_PACKAGES's.
export const PLATFORM_PACKAGES = Object.freeze({
  "win32-x64": "erk-engine-win32-x64",
  "linux-x64": "erk-engine-linux-x64-gnu",
});

function loadAddon() {
  const require = createRequire(import.meta.url);
  const tried = [];
  const attempt = (specifier) => {
    let path;
    try {
      path = require.resolve(specifier);
    } catch {
      tried.push(`${specifier}: not there`);
      return null;
    }
    return require(path);
  };
  const built = attempt("../build/erk.node");
  if (built) {
    return built;
  }
  const platform = `${process.platform}-${process.arch}`;
  const name = PLATFORM_PACKAGES[platform];
  if (name) {
    const packaged = attempt(`${name}/erk.node`);
    if (packaged) {
      return packaged;
    }
  }
  const error = new Error(
    `no Erk addon for ${platform}` +
      (name ? `: install ${name} (an optional dependency of erk-engine)` : ", which has no package") +
      ` or build one from source; tried ${tried.join("; ")}`,
  );
  error.code = "ERR_ERK_NO_ADDON";
  throw error;
}

const addon = loadAddon();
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
  resourceChanged,
  devtoolsEnable,
  devtoolsToggle,
} = addon;

export * from "./constants.js";

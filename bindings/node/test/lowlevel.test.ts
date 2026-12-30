// The low level, erk.h function for function: the ABI check, the
// constants, the addon's argument checks and ErkError, and the functions
// the object layer does not reach. Runs under `node --test` and
// `bun test` alike.

import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { afterEach, beforeEach, test } from "node:test";
import { fileURLToPath } from "node:url";

import { ErkError, lowlevel as ll } from "erk-engine";
import type { AppHandle, NodeId } from "erk-engine/lowlevel";
import { generate } from "../tools/constgen.mjs";
import { redPng } from "./png.ts";

const here = dirname(fileURLToPath(import.meta.url));

let app: AppHandle;

beforeEach(() => {
  app = ll.appCreate({ width: 200, height: 120, flags: ll.APP_HEADLESS | ll.APP_EMBEDDED_FONTS });
  ll.loadHtml(
    app,
    `<body style="margin: 0">
       <p id="p" style="margin: 4px 0 0 8px; padding: 2px; width: 50px; height: 10px">metin</p>
       <dialog id="d"><button id="ok">Tamam</button></dialog>
       <div id="pop" popover>açılır</div>
     </body>`,
  );
  ll.appTick(app, 1);
});

afterEach(() => {
  ll.appDestroy(app);
});

function find(selector: string): NodeId {
  const node = ll.query(app, 0, selector);
  assert.notEqual(node, 0n, `no ${selector}`);
  return node;
}

test("the addon was built for the library's ABI, erk.h's", () => {
  assert.equal(ll.abiVersion(), ll.ABI_VERSION);
  assert.equal(ll.builtAbiVersion, ll.ABI_VERSION);
});

test("the platform packages are the ones the README names", () => {
  // Their names are what users install; renaming one is a breaking change.
  assert.deepEqual(ll.PLATFORM_PACKAGES, {
    "win32-x64": "erk-engine-win32-x64",
    "linux-x64": "erk-engine-linux-x64-gnu",
  });
});

test("the constants are erk.h's", () => {
  // The staged binding has erk.h beside it (../erk); the repository has it
  // at its root.
  const header = [join(here, "..", "..", "erk", "erk.h"), join(here, "..", "..", "..", "include", "erk.h")].find(
    existsSync,
  );
  assert.ok(header, "no erk.h beside the binding");
  const { js, dts } = generate(readFileSync(header, "utf8"));
  assert.equal(readFileSync(join(here, "..", "lib", "constants.js"), "utf8"), js);
  assert.equal(readFileSync(join(here, "..", "lib", "constants.d.ts"), "utf8"), dts);
});

test("a failed call throws ErkError with its status, code and function", () => {
  const node = find("#p");
  ll.nodeRemove(app, node);
  assert.throws(
    () => ll.nodeText(app, node),
    (error: unknown) =>
      error instanceof ErkError &&
      error instanceof Error &&
      error.code === "STALE_NODE" &&
      error.status === ll.ERR_STALE_NODE &&
      error.function === "erk_node_text" &&
      /erk_node_text: stale node/.test(error.message),
  );
  assert.throws(() => ll.nodeAttr(app, find("dialog"), "lang"), { code: "NOT_FOUND" });
});

test("the addon checks its arguments before Erk sees them", () => {
  const fake = {} as AppHandle;
  assert.throws(() => ll.loadHtml(fake, "x"), TypeError);
  assert.throws(() => ll.nodeText(app, -1n), RangeError);
  assert.throws(() => ll.nodeText(app, 1.5), RangeError);
  assert.throws(() => ll.nodeText(app, 2 ** 64 as unknown as bigint), RangeError);
  assert.throws(() => ll.loadHtml(app, 5 as unknown as string), TypeError);
  assert.throws(() => ll.on(app, find("#p"), ll.EVENT_CLICK, "f" as unknown as () => void), TypeError);
  assert.throws(() => ll.appInput(app, { kind: -1 }), RangeError);
  const one = Uint32Array.of(ll.MUTATION_CREATE_ELEMENT);
  assert.throws(() => ll.apply(app, one, new BigUint64Array(2), Int32Array.of(-1, 3), "div"), RangeError);
  assert.throws(() => ll.apply(app, one, new BigUint64Array(3), Int32Array.of(-1), "div"), RangeError);
  assert.throws(
    () => ll.apply(app, [1] as unknown as Uint32Array, new BigUint64Array(3), Int32Array.of(-1, 3), "div"),
    TypeError,
  );
  assert.throws(
    () => ll.apply(app, one, new BigUint64Array(3), [-1, 3] as unknown as Int32Array, "div"),
    TypeError,
  );
  assert.throws(
    () => ll.apply(app, one, new BigUint64Array(3), Int32Array.of(-1, 3), ["div"] as unknown as string),
    TypeError,
  );
  assert.throws(() => (ll.loadHtml as (app: AppHandle) => void)(app), TypeError);
});

test("node ids are BigInts, and a whole Number below 2^53 is taken too", () => {
  const node = find("#p");
  assert.equal(typeof node, "bigint");
  assert.equal(ll.nodeText(app, Number(node) as unknown as bigint), "metin");
  // A slot used again gets a new generation: the old id goes stale.
  const made = ll.nodeCreate(app, "i");
  ll.nodeRemove(app, made);
  const again = ll.nodeCreate(app, "b");
  assert.notEqual(again, made);
  assert.equal(again & 0xffff_ffffn, made & 0xffff_ffffn);
  assert.ok(again >> 32n > 0n);
  assert.throws(() => ll.nodeTag(app, made), { code: "STALE_NODE" });
  assert.equal(ll.nodeTag(app, again), "b");
});

test("a long string is read whole", () => {
  const node = find("#p");
  const long = "uzun metin ".repeat(1000);
  ll.nodeSetText(app, node, long);
  assert.equal(ll.nodeText(app, node), long);
  ll.nodeSetAttr(app, node, "data-long", long);
  assert.equal(ll.nodeAttr(app, node, "data-long"), long);
});

test("queryAll past its first buffer", () => {
  const body = find("body");
  for (let i = 0; i < 100; i++) {
    const node = ll.nodeCreate(app, "span");
    ll.nodeAppend(app, body, node);
  }
  assert.equal(ll.queryAll(app, 0, "span").length, 100);
});

test("a box, its edges, and the node under a point", () => {
  const p = find("#p");
  const box = ll.nodeBox(app, p);
  assert.deepEqual([box.x, box.y, box.width, box.height], [8, 4, 54, 14]);
  assert.deepEqual(box.margin, [4, 0, 0, 8]);
  assert.deepEqual(box.padding, [2, 2, 2, 2]);
  // Inside the paragraph: it, or its text.
  const hit = ll.inspectAt(app, 12, 9);
  assert.ok(hit === p || ll.nodeParent(app, hit) === p, `hit ${hit}`);
  const outside = ll.inspectAt(app, 150, 9);
  assert.ok(outside !== p && (outside === 0n || ll.nodeParent(app, outside) !== p));
  ll.highlight(app, p);
  ll.highlight(app, 0);
});

test("the frame is a copy, and its timings are kept", () => {
  const frame = ll.appFrame(app);
  assert.equal(frame.rgba.length, frame.width * frame.height * 4);
  frame.rgba.fill(7);
  assert.notEqual(ll.appFrame(app).rgba[0], 7);
  const timings = ll.lastFrameTimings(app);
  assert.ok(timings.frame >= 1);
  assert.equal(typeof timings.styleNs, "number");
});

test("a dialog's return value and a popover", () => {
  const dialog = find("#d");
  ll.dialogShowModal(app, dialog);
  assert.ok(ll.nodeAttr(app, dialog, "open") === "");
  ll.dialogClose(app, dialog, "evet");
  assert.equal(ll.dialogReturnValue(app, dialog), "evet");
  ll.dialogShow(app, dialog);
  ll.dialogClose(app, dialog);
  assert.equal(ll.dialogReturnValue(app, dialog), "evet");
  assert.throws(() => ll.dialogShow(app, find("#p")), { code: "INVALID_ARGUMENT" });
  const pop = find("#pop");
  ll.popoverShow(app, pop);
  ll.appTick(app, 2);
  assert.ok(ll.nodeBox(app, pop).width > 0);
  ll.popoverHide(app, pop);
});

test("the accessibility tree", () => {
  const count = ll.accessTree(app);
  assert.ok(count > 1);
  const root = ll.accessNode(app, 0);
  assert.equal(root.role, ll.ROLE_DOCUMENT);
  assert.ok(root.childCount > 0);
  const child = ll.accessChild(app, 0, 0);
  assert.ok(child > 0 && child < count);
  assert.throws(() => ll.accessNode(app, count), { code: "NOT_FOUND" });
});

test("an attribute by position, the computed style, the node's kind", () => {
  const p = find("#p");
  assert.equal(ll.nodeAttributeCount(app, p), 2);
  assert.deepEqual(ll.nodeAttributeAt(app, p, 0), ["id", "p"]);
  assert.throws(() => ll.nodeAttributeAt(app, p, 2), { code: "NOT_FOUND" });
  assert.match(ll.nodeComputedStyle(app, p), /^width: 50px;$/m);
  assert.equal(ll.nodeKind(app, p), ll.NODE_ELEMENT);
  assert.equal(ll.nodeChildCount(app, p), 1);
  assert.equal(ll.nodeKind(app, ll.nodeChildAt(app, p, 0)), ll.NODE_TEXT);
  assert.equal(ll.nodeChildAt(app, p, 1), 0n);
  assert.equal(ll.nodeParent(app, ll.documentRoot(app)), 0n);
});

test("classes, style properties and checked at the low level", () => {
  const p = find("#p");
  ll.nodeAddClass(app, p, "a");
  assert.equal(ll.nodeHasClass(app, p, "a"), true);
  ll.nodeRemoveClass(app, p, "a");
  assert.equal(ll.nodeHasClass(app, p, "a"), false);
  ll.nodeSetStyleProperty(app, p, "--x", "1");
  assert.equal(ll.nodeStyleProperty(app, p, "--x"), "1");
  ll.nodeRemoveStyleProperty(app, p, "--x");
  assert.throws(() => ll.nodeStyleProperty(app, p, "--x"), { code: "NOT_FOUND" });
  ll.nodeRemoveAttr(app, p, "style");
  assert.throws(() => ll.nodeRemoveAttr(app, p, "style"), { code: "NOT_FOUND" });
  assert.throws(() => ll.nodeChecked(app, p), { code: "NOT_FOUND" });
  assert.throws(() => ll.nodeSetValue(app, p, "x"), { code: "INVALID_ARGUMENT" });
  assert.throws(() => ll.nodeValue(app, p), { code: "NOT_FOUND" });
  ll.nodeInsertBefore(app, find("body"), ll.textCreate(app, "baş"), p);
  ll.nodeFocus(app, find("#ok"));
});

test("an event's fields cross whole, and capture subscriptions come first", () => {
  const ok = find("#ok");
  ll.dialogShowModal(app, find("#d"));
  ll.appTick(app, 2);
  const seen: Array<[string, ll.RawEvent]> = [];
  const later = ll.on(app, ok, ll.EVENT_CLICK, (event) => seen.push(["bubble", event]));
  ll.onCapture(app, find("#d"), ll.EVENT_CLICK, (event) => seen.push(["capture", event]));
  const box = ll.nodeBox(app, ok);
  ll.appInput(app, { kind: ll.INPUT_POINTER_DOWN, x: box.x + 2, y: box.y + 2, button: ll.BUTTON_PRIMARY });
  ll.appInput(app, { kind: ll.INPUT_POINTER_UP, x: box.x + 2, y: box.y + 2, button: ll.BUTTON_PRIMARY });
  assert.deepEqual(
    seen.map(([phase]) => phase),
    ["capture", "bubble"],
  );
  const event = seen[1][1];
  assert.equal(event.kind, ll.EVENT_CLICK);
  assert.equal(event.target, ok);
  assert.equal(event.currentTarget, ok);
  assert.equal(event.phase, ll.PHASE_TARGET);
  assert.ok(Math.abs(event.x - (box.x + 2)) < 0.01);
  assert.equal(event.source, 0n);
  ll.off(app, later);
  assert.throws(() => ll.off(app, later), { code: "NOT_FOUND" });
});

test("a posted function's exception comes out of the tick that ran it", () => {
  ll.appPost(app, () => {
    throw new SyntaxError("posted");
  });
  let ran = false;
  ll.appPost(app, () => {
    ran = true;
  });
  assert.throws(() => ll.appTick(app, 2), { name: "SyntaxError", message: "posted" });
  assert.ok(ran);
  ll.appTick(app, 3);
});

test("a resource answer takes its bytes as a Uint8Array or an ArrayBuffer", () => {
  const asked: Array<[bigint, string]> = [];
  const page = ll.appCreate({
    width: 20,
    height: 10,
    flags: ll.APP_HEADLESS | ll.APP_EMBEDDED_FONTS,
    resource: (request, kind, url) => {
      assert.equal(kind, ll.RESOURCE_IMAGE);
      asked.push([request, url]);
    },
  });
  try {
    ll.loadHtml(
      page,
      '<body style="margin: 0; display: flex"><img src="a.png" style="width: 10px; height: 10px">' +
        '<img src="b.png" style="width: 10px; height: 10px">',
    );
    ll.appTick(page, 1);
    assert.deepEqual(asked.map(([, url]) => url).sort(), ["a.png", "b.png"]);
    const id = (url: string) => asked.find(([, u]) => u === url)![0];
    assert.equal(typeof id("a.png"), "bigint");
    const png = redPng();
    ll.resourceComplete(page, id("a.png"), ll.OK, "image/png", png);
    ll.resourceComplete(page, id("b.png"), ll.OK, "", png.slice().buffer);
    assert.throws(
      () => ll.resourceComplete(page, id("a.png"), ll.OK, "", "x" as unknown as Uint8Array),
      TypeError,
    );
    let rgba = new Uint8Array(0);
    for (let now = 2; now < 50; now++) {
      ll.appTick(page, now);
      rgba = ll.appFrame(page).rgba;
      if (rgba[0] === 255 && rgba[4 * 15] === 255) {
        break;
      }
    }
    // Both images drawn red: at x 0 and at x 15.
    assert.deepEqual([...rgba.subarray(0, 4)], [255, 0, 0, 255]);
    assert.deepEqual([...rgba.subarray(60, 64)], [255, 0, 0, 255]);
  } finally {
    ll.appDestroy(page);
  }
});

test("a log function gets Erk's messages: a refused image warns", () => {
  const messages: Array<[number, string]> = [];
  const page = ll.appCreate({
    width: 20,
    height: 20,
    flags: ll.APP_HEADLESS | ll.APP_EMBEDDED_FONTS,
    resource: (request) => ll.resourceComplete(page, request, ll.OK, "image/png", new Uint8Array([1, 2, 3])),
    log: (level, message) => messages.push([level, message]),
    logLevel: ll.LOG_DEBUG,
  });
  try {
    ll.loadHtml(page, '<img src="bozuk.png">');
    for (let now = 1; now < 10 && !messages.length; now++) {
      ll.appTick(page, now);
    }
  } finally {
    ll.appDestroy(page);
  }
  assert.ok(
    messages.some(([level, message]) => level === ll.LOG_WARNING && message.includes("bozuk.png")),
    JSON.stringify(messages),
  );
});

test("a destroyed app's handle is refused", () => {
  const page = ll.appCreate({ width: 10, height: 10, flags: ll.APP_HEADLESS });
  ll.appDestroy(page);
  assert.throws(() => ll.appTick(page, 1), { code: "ERR_ERK_DESTROYED" });
  assert.throws(() => ll.appDestroy(page), { code: "ERR_ERK_DESTROYED" });
});

test("an app is made only with what Erk takes", () => {
  assert.throws(() => ll.appCreate({ width: -1, height: 10 }), RangeError);
  assert.throws(() => ll.appCreate({ width: 10, height: 10, log: 3 as unknown as () => void }), TypeError);
  const before = ll.callbackCount();
  const page = ll.appCreate({ width: 10, height: 10, flags: ll.APP_HEADLESS, title: "başlık ".repeat(100) });
  ll.appDestroy(page);
  assert.equal(ll.callbackCount(), before);
});

test("apply's strings are pieces of one, UTF-16 lengths made UTF-8 whole", () => {
  const body = find("body");
  // A text node from each piece, appended: Turkish, a surrogate pair, an
  // empty string, a lone surrogate (U+FFFD, as Node-API makes it).
  const pieces = ["çğış", "😀 yüz", "", "a\uD800b"];
  const count = 2 * pieces.length;
  const kinds = new Uint32Array(count);
  const nodes = new BigUint64Array(3 * count);
  const lengths = new Int32Array(2 * count).fill(-1);
  pieces.forEach((piece, i) => {
    kinds[2 * i] = ll.MUTATION_CREATE_TEXT;
    lengths[4 * i + 1] = piece.length;
    kinds[2 * i + 1] = ll.MUTATION_APPEND;
    nodes[3 * (2 * i + 1)] = BigInt(ll.NEW_NODE + 2 * i);
    nodes[3 * (2 * i + 1) + 1] = body;
  });
  const created = ll.apply(app, kinds, nodes, lengths, pieces.join(""));
  assert.equal(created.length, count);
  const texts = pieces.map((_, i) => ll.nodeText(app, created[2 * i]));
  assert.deepEqual(texts, ["çğış", "😀 yüz", "", "a�b"]);
  // The created ids of the appends are none.
  assert.equal(created[1], 0n);
});

test("apply's lengths must cut the string whole", () => {
  const one = Uint32Array.of(ll.MUTATION_CREATE_TEXT);
  const three = new BigUint64Array(3);
  const before = ll.nodeChildCount(app, find("body"));
  for (const [lengths, text] of [
    [Int32Array.of(-1, 2), "abc"],
    [Int32Array.of(-1, 4), "abc"],
    [Int32Array.of(-2, 3), "abc"],
    [Int32Array.of(-1, -1), "abc"],
    [Int32Array.of(2, 2147483647), "abc"],
  ] as const) {
    assert.throws(() => ll.apply(app, one, three, lengths, text), RangeError, `${lengths}`);
  }
  // A text node is made only by the whole cut; none is appended anyway.
  const [made] = ll.apply(app, one, three, Int32Array.of(-1, 3), "abc");
  assert.equal(ll.nodeText(app, made), "abc");
  assert.equal(ll.nodeChildCount(app, find("body")), before);
});

test("DevTools takes its key from the page, once per app", () => {
  const keys: number[] = [];
  ll.on(app, find("body"), ll.EVENT_KEY_DOWN, (event) => keys.push(event.key));
  const press = (key: number) => {
    for (const kind of [ll.INPUT_KEY_DOWN, ll.INPUT_KEY_UP]) {
      ll.appInput(app, { kind, key, text: "", modifiers: 0 });
    }
  };
  assert.throws(() => ll.devtoolsToggle(app), { code: "NOT_FOUND" });
  press(ll.KEY_F12);
  assert.throws(() => ll.devtoolsEnable(app, ll.KEY_CHARACTER), { code: "INVALID_ARGUMENT" });
  ll.devtoolsEnable(app, ll.KEY_F12);
  assert.throws(() => ll.devtoolsEnable(app, ll.KEY_F12), { code: "INVALID_ARGUMENT" });
  press(ll.KEY_F12);
  press(ll.KEY_F11);
  assert.deepEqual(keys, [ll.KEY_F12, ll.KEY_F11]);
  ll.devtoolsToggle(app);
  ll.devtoolsToggle(app);
});

test("a changed style sheet is asked for again and applied", () => {
  const asked: Array<[bigint, string]> = [];
  const page = ll.appCreate({
    width: 40,
    height: 20,
    flags: ll.APP_HEADLESS | ll.APP_EMBEDDED_FONTS,
    resource: (request, _kind, url) => asked.push([request, url]),
  });
  try {
    ll.loadHtml(page, '<link rel="stylesheet" href="page.css"><p id="p">x</p>');
    ll.appTick(page, 1);
    ll.resourceComplete(page, asked[0][0], ll.OK, "text/css", new TextEncoder().encode("p { color: rgb(255, 0, 0) }"));
    ll.appTick(page, 2);
    const p = ll.query(page, 0, "#p");
    assert.match(ll.nodeComputedStyle(page, p), /^color: rgb\(255, 0, 0\);$/m);
    assert.equal(ll.resourceChanged(page, "page.css"), true);
    assert.equal(ll.resourceChanged(page, "other.css"), false);
    ll.appTick(page, 3);
    assert.deepEqual(
      asked.map(([, url]) => url),
      ["page.css", "page.css"],
    );
    ll.resourceComplete(page, asked[1][0], ll.OK, "text/css", new TextEncoder().encode("p { color: rgb(0, 0, 255) }"));
    ll.appTick(page, 4);
    assert.match(ll.nodeComputedStyle(page, p), /^color: rgb\(0, 0, 255\);$/m);
  } finally {
    ll.appDestroy(page);
  }
});

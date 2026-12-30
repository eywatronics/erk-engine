// The object layer: App, Element, events and their subscriptions,
// attributes, classes, style, text and value, batches and transactions, and
// the app's life, headless. The same cases as the Python binding's
// test_objects.py (M6 plan, decision 11). Runs under `node --test` and
// `bun test` alike.

import assert from "node:assert/strict";
import { afterEach, beforeEach, test } from "node:test";

import {
  App,
  Element,
  ErkError,
  EVENTS,
  KEY_CHARACTER,
  KEY_ENTER,
  KEY_F11,
  KEY_F12,
  MOD_SHIFT,
  RESOURCE_IMAGE,
  lowlevel as ll,
  type Event,
  type Request,
} from "erk-engine";
import { redPng } from "./png.ts";

const PAGE = `
<body style="margin: 0">
  <div id="outer">
    <button id="b" class="big primary big" style="display: block; width: 100px; height: 40px">Tıkla</button>
    <p id="label" title="etiket">bekliyor</p>
  </div>
  <input id="field" value="ilk">
  <input id="box" type="checkbox">
</body>
`;

let app: App;

beforeEach(() => {
  app = new App({ width: 320, height: 200, headless: true, embeddedFonts: true });
  app.loadHtml(PAGE);
  app.tick(1);
});

afterEach(() => {
  app.destroy();
});

function get(selector: string): Element {
  const element = app.query(selector);
  assert.ok(element, `no ${selector}`);
  return element;
}

function click(element: Element): void {
  const box = element.box;
  assert.ok(box, "not shown");
  app.click(box.x + box.width / 2, box.y + box.height / 2);
}

// Finding elements.

test("query finds an element or null", () => {
  assert.equal(get("#b").tag, "button");
  assert.equal(app.query("#none"), null);
});

test("two elements of the same node are equal", () => {
  assert.ok(get("#b").equals(app.query("button")));
  assert.equal(get("#b").id, get("button").id);
  assert.ok(!get("#b").equals(get("#label")));
});

test("elements of two apps are not equal", () => {
  using other = new App({ width: 10, height: 10, headless: true, embeddedFonts: true });
  other.loadHtml(PAGE);
  const there = other.query("#b");
  assert.ok(there);
  assert.ok(!get("#b").equals(there));
  // The same id in another app is another node.
  const sameId = new Element(other, get("#b").id);
  assert.equal(sameId.id, get("#b").id);
  assert.ok(!get("#b").equals(sameId));
  assert.ok(sameId.equals(new Element(other, get("#b").id)));
});

test("queryAll and scoped queries", () => {
  assert.deepEqual(
    app.queryAll("input").map((e) => e.getAttribute("id")),
    ["field", "box"],
  );
  assert.equal(get("#outer").queryAll("*").length, 2);
  assert.equal(get("#outer").query("input"), null);
});

test("the tree", () => {
  const outer = get("#outer");
  assert.deepEqual(
    outer.children.filter((c) => c.kind === ll.NODE_ELEMENT).map((c) => c.tag),
    ["button", "p"],
  );
  assert.ok(get("#b").parent?.equals(outer));
  assert.equal(app.root.kind, ll.NODE_DOCUMENT);
  assert.equal(app.root.parent, null);
  assert.equal(app.root.tag, "");
});

// What an element holds.

test("text reads and replaces, a string copied both ways", () => {
  const label = get("#label");
  assert.equal(label.text, "bekliyor");
  let text = "çğış ".repeat(200);
  label.text = text;
  text = "changed afterwards";
  assert.equal(label.text, "çğış ".repeat(200));
});

test("value and checked", () => {
  const field = get("#field");
  assert.equal(field.value, "ilk");
  field.value = "ikinci";
  assert.equal(field.value, "ikinci");
  const box = get("#box");
  assert.equal(box.checked, false);
  box.checked = true;
  assert.equal(box.checked, true);
});

test("attributes", () => {
  const label = get("#label");
  assert.equal(label.getAttribute("title"), "etiket");
  assert.equal(label.getAttribute("lang"), null);
  label.setAttribute("lang", "tr");
  assert.ok(label.hasAttribute("lang"));
  assert.deepEqual(label.attributes, [
    ["id", "label"],
    ["title", "etiket"],
    ["lang", "tr"],
  ]);
  label.removeAttribute("lang");
  label.removeAttribute("lang");
  assert.equal(label.hasAttribute("lang"), false);
});

test("classList", () => {
  const classes = get("#b").classList;
  assert.deepEqual([...classes], ["big", "primary"]);
  assert.ok(classes.contains("big"));
  classes.add("wide");
  classes.remove("big", "none");
  assert.deepEqual([...classes], ["primary", "wide"]);
  assert.equal(classes.toggle("wide"), false);
  assert.equal(classes.toggle("bold", true), true);
  assert.deepEqual([...classes], ["primary", "bold"]);
});

test("style: inline properties", () => {
  const style = get("#label").style;
  assert.equal(style.getPropertyValue("color"), "");
  style.setProperty("color", "red");
  assert.equal(style.getPropertyValue("color"), "red");
  assert.throws(
    () => style.setProperty("colour", "red"),
    (error: ErkError) => error.code === "INVALID_ARGUMENT",
  );
  style.removeProperty("color");
  assert.equal(style.getPropertyValue("color"), "");
  assert.match(get("#label").computedStyle, /^display: block;$/m);
});

test("create, append, insertBefore and remove", () => {
  const outer = get("#outer");
  const first = outer.insertBefore(app.create("em"), get("#b"));
  const last = outer.append(app.create("strong"));
  last.append(app.createText("son"));
  const tags = outer.children.filter((c) => c.kind === ll.NODE_ELEMENT).map((c) => c.tag);
  assert.deepEqual(tags, ["em", "button", "p", "strong"]);
  assert.equal(last.text, "son");
  first.remove();
  assert.throws(
    () => first.tag && first.kind,
    (error: ErkError) => error instanceof ErkError && error.code === "STALE_NODE",
  );
});

test("a transaction shows its changes at once, and returns what its function does", () => {
  const label = get("#label");
  const before = app.frame().rgba.slice();
  const result = app.transaction(() => {
    label.text = "bir";
    app.tick(2);
    assert.deepEqual(app.frame().rgba, before);
    label.text = "iki";
    return 42;
  });
  assert.equal(result, 42);
  app.tick(3);
  assert.notDeepEqual(app.frame().rgba, before);
});

test("a transaction ends when its function throws too", () => {
  assert.throws(() =>
    app.transaction(() => {
      get("#label").text = "yarım";
      throw new RangeError("inside");
    }),
  RangeError);
  // It is closed: committing again has nothing to close.
  assert.throws(
    () => ll.transactionCommit(app.handle),
    (error: ErkError) => error.code === "INVALID_ARGUMENT",
  );
});

// Batches.

test("a batch builds in one call; later changes name new nodes by place", () => {
  const batch = app.batch();
  const row = batch.create("div");
  batch.setAttribute(row, "class", "row").append(get("#outer"), row);
  const span = batch.create("span");
  batch.setText(span, "içinde 😀").addClass(span, "on").append(row, span);
  batch.setStyleProperty(span, "color", "blue");
  const text = batch.createText("!");
  batch.append(row, text);
  assert.equal(batch.length, 10);
  const created = batch.apply();
  assert.equal(created.length, 3);
  const [made, inner, bang] = created;
  assert.ok(made.equals(app.query(".row")));
  assert.equal(made.text, "içinde 😀!");
  assert.ok(inner.classList.contains("on"));
  assert.equal(inner.style.getPropertyValue("color"), "blue");
  assert.equal(bang.kind, ll.NODE_TEXT);
  assert.equal(batch.length, 0);
});

test("a batch stops at the change that fails, the ones before it applied", () => {
  const batch = app.batch();
  batch.setText(get("#label"), "önce");
  const gone = app.create("i");
  gone.remove();
  batch.setText(gone, "sonra");
  batch.setText(get("#label"), "hiç");
  assert.throws(
    () => batch.apply(),
    (error: ErkError) => error.code === "STALE_NODE" && error.failedAt === 1,
  );
  assert.equal(get("#label").text, "önce");
});

test("a batch takes strings only; a refused change leaves no trace", () => {
  const batch = app.batch();
  batch.setText(get("#label"), "ilk");
  assert.throws(() => batch.setText(get("#label"), 5 as unknown as string), TypeError);
  assert.throws(() => batch.setAttribute(get("#label"), "lang", null as unknown as string), TypeError);
  assert.throws(() => batch.create(null as unknown as string), TypeError);
  assert.equal(batch.length, 1);
  batch.setAttribute(get("#label"), "lang", "tr");
  batch.apply();
  assert.equal(get("#label").text, "ilk");
  assert.equal(get("#label").getAttribute("lang"), "tr");
});

// Events.

test("on calls with an event of elements", () => {
  const seen: Event[] = [];
  const button = get("#b");
  get("#outer").on("click", (event) => seen.push(event));
  click(button);
  assert.equal(seen.length, 1);
  const [event] = seen;
  assert.equal(event.type, "click");
  assert.ok(event.target.equals(button));
  assert.ok(event.currentTarget.equals(get("#outer")));
  assert.equal(event.phase, ll.PHASE_BUBBLE);
});

test("capture comes first, and stopPropagation stops", () => {
  const order: string[] = [];
  const outer = get("#outer");
  const button = get("#b");
  outer.on("click", () => order.push("outer bubble"));
  outer.on("click", () => order.push("outer capture"), { capture: true });
  button.on("click", (event) => {
    order.push("button");
    event.stopPropagation();
  });
  click(button);
  assert.deepEqual(order, ["outer capture", "button"]);
});

test("preventDefault keeps a key out of the field", () => {
  const field = get("#field");
  field.value = "";
  field.focus();
  const keys: Array<[string, number, string]> = [];
  field.on("keydown", (event) => {
    keys.push([event.type, event.key, event.text]);
    if (event.text === "x") {
      event.preventDefault();
    }
  });
  app.type("axb");
  app.tick(2);
  assert.equal(field.value, "ab");
  assert.deepEqual(
    keys,
    [..."axb"].map((c) => ["keydown", KEY_CHARACTER, c]),
  );
});

test("an unknown event name is a TypeError", () => {
  assert.throws(() => get("#b").on("clik" as "click", () => {}), /clik/);
});

test("off and removal end subscriptions", () => {
  const before = ll.callbackCount();
  const calls: Event[] = [];
  const button = get("#b");
  const subscription = button.on("click", (e) => calls.push(e));
  button.on("click", (e) => calls.push(e));
  assert.equal(ll.callbackCount(), before + 2);
  subscription.off();
  click(button);
  assert.equal(calls.length, 1);
  assert.equal(ll.callbackCount(), before + 1);
  button.remove();
  assert.equal(ll.callbackCount(), before);
});

test("ten thousand subscriptions leave the table empty", () => {
  const before = ll.callbackCount();
  const button = get("#b");
  for (let i = 0; i < 10_000; i++) {
    button.on("click", () => {}).off();
  }
  assert.equal(ll.callbackCount(), before);
});

test("an exception in a function comes out of the call that ran it", () => {
  const calls: Event[] = [];
  const button = get("#b");
  button.on("click", () => {
    throw new RangeError("callback");
  });
  button.on("click", (e) => calls.push(e));
  assert.throws(() => click(button), { name: "RangeError", message: "callback" });
  // The other subscription still got the event.
  assert.equal(calls.length, 1);
  // The next call is clean.
  app.tick(5);
});

test("of a call's exceptions the first comes out", () => {
  const button = get("#b");
  button.on("click", () => {
    throw new RangeError("first");
  });
  button.on("click", () => {
    throw new TypeError("second");
  });
  assert.throws(() => click(button), { name: "RangeError", message: "first" });
  app.tick(5);
});

// Headless input.

test("type and press reach a focused field", () => {
  const field = get("#field");
  field.value = "";
  field.focus();
  app.type("a b");
  app.press(KEY_CHARACTER, "C", MOD_SHIFT);
  app.tick(2);
  assert.equal(field.value, "a bC");
});

test("nextTick is null until something moves", () => {
  assert.equal(app.nextTick(), null);
  get("#field").focus();
  app.tick(2);
  // A focused field's caret blinks.
  assert.equal(typeof app.nextTick(), "number");
  assert.ok(app.caretRect());
});

test("post runs at the next tick", () => {
  const ran: number[] = [];
  app.post(() => ran.push(1));
  assert.deepEqual(ran, []);
  app.tick(2);
  assert.deepEqual(ran, [1]);
});

test("the clipboard is the host's once set", () => {
  const written: string[] = [];
  app.setClipboard(
    () => "yapıştır",
    (text) => written.push(text),
  );
  const field = get("#field");
  field.value = "";
  field.focus();
  app.press(KEY_CHARACTER, "v", ll.MOD_CONTROL);
  app.tick(2);
  assert.equal(field.value, "yapıştır");
  app.press(KEY_CHARACTER, "a", ll.MOD_CONTROL);
  app.press(KEY_CHARACTER, "c", ll.MOD_CONTROL);
  assert.deepEqual(written, ["yapıştır"]);
});

// Resources.

test("a request is answered, now or later", async () => {
  const asked: Array<[number, string]> = [];
  using page = new App({
    width: 40,
    height: 20,
    headless: true,
    embeddedFonts: true,
    resource: (request: Request) => {
      asked.push([request.kind, request.url]);
      if (request.url.endsWith("red.png")) {
        setTimeout(() => request.complete(redPng(), "image/png"), 10);
      } else {
        request.fail();
      }
    },
  });
  page.loadHtml(
    '<body style="margin: 0"><img src="red.png" style="width: 20px; height: 20px">' +
      '<img src="none.png" style="width: 20px; height: 20px">',
  );
  let pixel: number[] = [];
  for (let now = 1; now < 200; now++) {
    page.tick(now);
    pixel = [...page.frame().rgba.subarray(0, 4)];
    if (pixel.join() === "255,0,0,255") {
      break;
    }
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
  assert.deepEqual(asked.sort(), [
    [RESOURCE_IMAGE, "none.png"],
    [RESOURCE_IMAGE, "red.png"],
  ]);
  assert.deepEqual(pixel, [255, 0, 0, 255]);
});

// The app's life.

test("a destroyed app says so", () => {
  const gone = new App({ width: 40, height: 20, headless: true, embeddedFonts: true });
  gone.loadHtml("<p id=p>x</p>");
  const element = gone.query("#p");
  assert.ok(element);
  gone.destroy();
  gone.destroy();
  assert.throws(() => element.text, { code: "ERR_ERK_DESTROYED" });
  assert.throws(() => gone.query("p"), /destroyed/);
});

test("destroy ends every subscription, log and resource too", () => {
  const before = ll.callbackCount();
  {
    using page = new App({
      width: 40,
      height: 20,
      headless: true,
      embeddedFonts: true,
      log: () => {},
      resource: (request) => request.fail(),
    });
    page.loadHtml("<button>b</button>");
    page.query("button")?.on("click", () => {});
    assert.equal(ll.callbackCount(), before + 3);
  }
  assert.equal(ll.callbackCount(), before);
});

test("a headless app has no window to pump or run", async () => {
  assert.throws(() => app.pump(0), (error: ErkError) => error.code === "PLATFORM");
  await assert.rejects(app.run(), { code: "PLATFORM" });
  // Refused, it did not stay running: a second run is refused the same way.
  await assert.rejects(app.run(), { code: "PLATFORM" });
});

test("the package exports erk.h's keys, modifiers and events", () => {
  assert.equal(KEY_ENTER, ll.KEY_ENTER);
  assert.equal(MOD_SHIFT, ll.MOD_SHIFT);
  const kinds = Object.entries(ll)
    .filter(([name]) => name.startsWith("EVENT_"))
    .map(([, value]) => value);
  assert.deepEqual(Object.values(EVENTS).sort(), kinds.sort());
});

// DevTools and hot reload.

test("F12 opens DevTools and never reaches the page", () => {
  const keys: number[] = [];
  get("#field").on("keydown", (event: Event) => keys.push(event.key));
  get("#field").focus();
  app.press(KEY_F12);
  assert.throws(() => app.toggleDevTools(), { code: "NOT_FOUND" });
  app.enableDevTools();
  app.press(KEY_F12);
  app.press(KEY_F11);
  assert.deepEqual(keys, [KEY_F12, KEY_F11]);
  assert.throws(() => app.enableDevTools(), { code: "INVALID_ARGUMENT" });
});

test("a button of the host toggles DevTools, even from its callback", () => {
  app.enableDevTools(ll.KEY_OTHER);
  const statuses: string[] = [];
  get("#b").on("click", () => {
    app.toggleDevTools();
    statuses.push("ok");
  });
  click(get("#b"));
  app.tick(2);
  assert.deepEqual(statuses, ["ok"]);
});

test("a changed style sheet keeps what was typed", () => {
  const requests: Request[] = [];
  using page = new App({
    width: 120,
    height: 40,
    headless: true,
    embeddedFonts: true,
    resource: (request: Request) => requests.push(request),
  });
  page.loadHtml('<link rel="stylesheet" href="page.css"><input id="f">');
  page.tick(1);
  requests[0].complete("input { color: rgb(255, 0, 0) }", "text/css");
  page.tick(2);
  const field = page.query("#f");
  assert.ok(field);
  field.focus();
  page.type("abc");
  assert.equal(page.resourceChanged("page.css"), true);
  assert.equal(page.resourceChanged("none.css"), false);
  page.tick(3);
  assert.equal(requests.length, 2);
  requests[1].complete("input { color: rgb(0, 0, 255) }", "text/css");
  page.tick(4);
  assert.equal(field.value, "abc");
  assert.match(ll.nodeComputedStyle(page.handle, field.id), /^color: rgb\(0, 0, 255\);$/m);
});

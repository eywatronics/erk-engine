// Code that touches a removed node gets ErkError with code "STALE_NODE",
// and the process and the app go on (M6.5): from the program, from a
// callback, after the document is replaced, and after the node's slot is
// used again.

import assert from "node:assert/strict";
import { afterEach, beforeEach, test } from "node:test";

import { App, type Element, ErkError } from "erk-engine";

const PAGE = `<body style="margin:0">
  <button id="b" style="display:block;width:100px;height:40px">b</button>
  <p id="out">0</p>
  <div id="gone" class="x"><span>içi</span></div>
</body>`;

let app: App;

beforeEach(() => {
  app = new App({ width: 200, height: 120, headless: true, embeddedFonts: true });
  app.loadHtml(PAGE);
  app.tick(0);
});

afterEach(() => {
  app.destroy();
});

function get(selector: string): Element {
  const element = app.query(selector);
  assert.ok(element, `no ${selector}`);
  return element;
}

const stale = (error: unknown) =>
  error instanceof ErkError && error.code === "STALE_NODE" && error.status === 2;

/** The app still answers: a query, a change, a click and its callback. */
function stillWorks(): void {
  const out = get("#out");
  let clicks = 0;
  const subscription = get("#b").on("click", () => clicks++);
  app.click(50, 20);
  app.tick(0);
  assert.equal(clicks, 1);
  subscription.off();
  out.text = "hâlâ";
  assert.equal(out.text, "hâlâ");
}

test("every use of a removed element is STALE_NODE", () => {
  const gone = get("#gone");
  const inner = get("#gone span");
  gone.remove();
  const uses: Array<[string, () => unknown]> = [
    ["tag", () => gone.tag],
    ["text", () => gone.text],
    ["text =", () => (gone.text = "x")],
    ["parent", () => gone.parent],
    ["children", () => gone.children],
    ["getAttribute", () => gone.getAttribute("id")],
    ["setAttribute", () => gone.setAttribute("title", "x")],
    ["classList.add", () => gone.classList.add("y")],
    ["classList.contains", () => gone.classList.contains("x")],
    ["style.setProperty", () => gone.style.setProperty("color", "red")],
    ["query", () => gone.query("span")],
    ["append", () => gone.append(app.create("i"))],
    ["appended", () => get("#out").append(gone)],
    ["remove", () => gone.remove()],
    ["on", () => gone.on("click", () => {})],
    ["focus", () => gone.focus()],
    // The removed element's children went with it.
    ["a child's text", () => inner.text],
  ];
  for (const [name, use] of uses) {
    assert.throws(use, stale, name);
  }
  stillWorks();
});

test("replacing the document makes the old elements stale", () => {
  const old = get("#out");
  app.loadHtml(PAGE);
  app.tick(0);
  assert.throws(() => old.text, stale);
  // The new document's element is a new one, not the old one again.
  assert.equal(get("#out").equals(old), false);
  stillWorks();
});

test("a removed element stays stale when its slot is used again", () => {
  const gone = get("#gone");
  gone.remove();
  const made: Element[] = [];
  for (let i = 0; i < 100; i++) {
    made.push(get("#out").append(app.create("i")));
  }
  assert.throws(() => gone.tag, stale);
  assert.ok(made.every((element) => !element.equals(gone)));
  stillWorks();
});

test("a callback that touches a removed element: the error comes out of the call that ran it, and the app goes on", () => {
  const gone = get("#gone");
  const subscription = get("#b").on("click", () => {
    gone.text = "boşa";
  });
  gone.remove();
  // Headless, the click runs its callbacks itself.
  assert.throws(() => app.click(50, 20), stale);
  subscription.off();
  stillWorks();
});

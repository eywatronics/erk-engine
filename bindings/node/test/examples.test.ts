// The examples (M6.5), headless. TodoMVC is driven as the Rust example's
// test drives it (crates/erk/tests/todomvc.rs), and its frame halfway
// through is that test's golden image, pixel for pixel (M6 plan, decision
// 11): a binding that behaved differently would show here. The golden
// image is the Rust one: beside the tests where the binding is staged or
// installed (test/golden/), in the repository otherwise.

import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { App, type Element, KEY_BACKSPACE, KEY_ENTER, KEY_ESCAPE, lowlevel as ll } from "erk-engine";

import { mount } from "../examples/counter.ts";
import { Todos } from "../examples/todomvc.ts";
import { decodePng, unpremultiply } from "./png.ts";

const here = dirname(fileURLToPath(import.meta.url));

function headless(width: number, height: number): App {
  return new App({ width, height, headless: true, embeddedFonts: true });
}

function find(app: App, selector: string, scope?: Element): Element {
  const element = (scope ?? app.root).query(selector);
  assert.ok(element, `no ${selector}`);
  return element;
}

/** Clicks the middle of element's box, and paints the change. */
function click(app: App, element: Element): void {
  const box = element.box;
  assert.ok(box, "clicked something not shown");
  app.click(box.x + box.width / 2, box.y + box.height / 2);
  app.tick(0);
}

test("the counter counts clicks", () => {
  using app = headless(360, 160);
  mount(app);
  app.tick(0);
  const out = find(app, "#out");
  assert.equal(out.text, "Henüz gönderilmedi.");
  click(app, find(app, "#send"));
  click(app, find(app, "#send"));
  assert.equal(out.text, "2 kez gönderildi.");
});

function goldenFrame(app: App): void {
  const path = [join(here, "golden", "todomvc.png"), join(here, "..", "..", "..", "crates", "erk", "tests", "golden", "todomvc.png")].find(
    existsSync,
  );
  assert.ok(path, "no golden image: stage the binding");
  const golden = decodePng(readFileSync(path));
  const frame = app.frame();
  assert.deepEqual([frame.width, frame.height], [golden.width, golden.height]);
  const actual = unpremultiply(frame.rgba);
  let differ = 0;
  for (let at = 0; at < actual.length; at += 4) {
    if (
      actual[at] !== golden.rgba[at] ||
      actual[at + 1] !== golden.rgba[at + 1] ||
      actual[at + 2] !== golden.rgba[at + 2] ||
      actual[at + 3] !== golden.rgba[at + 3]
    ) {
      differ++;
    }
  }
  assert.equal(differ, 0, `the frame differs from Rust's golden image in ${differ} pixels`);
}

// Bun stops a test after 5 s unless told otherwise; with the debug library
// CI's runners need up to 9 s for TodoMVC's frames (macOS).
test("TodoMVC is the Rust one, pixel for pixel", { timeout: 60_000 }, () => {
  const before = ll.callbackCount();
  const app = headless(520, 560);
  const list = new Todos(app);
  app.tick(0);
  const type = (text: string) => {
    app.type(text);
    app.tick(0);
  };
  const press = (key: number) => {
    app.press(key);
    app.tick(0);
  };
  const add = (title: string) => {
    type(title);
    press(KEY_ENTER);
  };
  const isShown = (element: Element) => element.box !== null;
  const rows = () => app.queryAll(".todo");
  const label = (row: Element) => find(app, ".label", row).text;
  const shown = () => rows().filter(isShown).map(label);
  const row = (title: string) => {
    const found = rows().find((each) => label(each) === title);
    assert.ok(found, `no row ${title}`);
    return found;
  };
  const field = find(app, ".new-todo");
  const counter = find(app, ".todo-count");
  // Nothing yet: no footer.
  assert.equal(isShown(find(app, ".footer")), false, "a footer for no tasks");

  // Typing goes to the field once it has the focus.
  click(app, field);
  add("Süt al");
  add("Ekmek");
  // White space alone is no task.
  type("   ");
  press(KEY_ENTER);
  // Backspace takes back what was typed.
  type("Kitap okx");
  press(KEY_BACKSPACE);
  add("u");
  assert.deepEqual(
    list.todos.map((todo) => todo.title),
    ["Süt al", "Ekmek", "Kitap oku"],
  );
  assert.deepEqual(shown(), ["Süt al", "Ekmek", "Kitap oku"]);
  assert.equal(counter.text, "3 görev kaldı");
  assert.equal(field.text, "Ne yapılacak?");

  // Tick one off; the clear button appears.
  const ekmek = row("Ekmek");
  click(app, find(app, ".toggle", ekmek));
  assert.ok(ekmek.classList.contains("completed"));
  assert.equal(counter.text, "2 görev kaldı");
  assert.ok(isShown(find(app, ".clear-completed")), "no clear button");

  // The click took the focus from the field: typing goes nowhere until the
  // field has it again.
  type("kayıp");
  assert.equal(field.text, "Ne yapılacak?");
  click(app, field);
  // A task half typed, one ticked off: the golden image.
  type("Yeni gö");
  assert.equal(field.text, "Yeni gö");
  goldenFrame(app);
  press(KEY_ESCAPE);
  assert.equal(field.text, "Ne yapılacak?");

  // The filters.
  click(app, find(app, "#active"));
  assert.equal(list.filter, "active");
  assert.deepEqual(shown(), ["Süt al", "Kitap oku"]);
  click(app, find(app, "#completed"));
  assert.deepEqual(shown(), ["Ekmek"]);
  assert.ok(find(app, "#completed").classList.contains("selected"));
  assert.ok(!find(app, "#all").classList.contains("selected"));
  click(app, find(app, "#all"));
  assert.deepEqual(shown(), ["Süt al", "Ekmek", "Kitap oku"]);

  // Remove one, then clear the completed one.
  click(app, find(app, ".destroy", row("Süt al")));
  assert.deepEqual(shown(), ["Ekmek", "Kitap oku"]);
  click(app, find(app, ".clear-completed"));
  assert.deepEqual(
    list.todos.map((todo) => todo.title),
    ["Kitap oku"],
  );
  assert.deepEqual(shown(), ["Kitap oku"]);
  assert.equal(counter.text, "1 görev kaldı");
  assert.equal(isShown(find(app, ".clear-completed")), false, "a clear button for none completed");

  // The last one, and the footer goes with it.
  click(app, find(app, ".destroy", row("Kitap oku")));
  assert.equal(list.todos.length, 0);
  assert.equal(isShown(find(app, ".footer")), false);
  // The rows' subscriptions went with them: only the page's own are left
  // (the field's, the clear button's and three filters').
  assert.equal(ll.callbackCount() - before, 5);
  app.destroy();
  assert.equal(ll.callbackCount(), before);
});

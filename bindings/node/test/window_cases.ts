// The window's cases, one per process (window.test.ts runs them): winit
// allows one event loop in a process, and wants it on the main thread.
//
//     node test/window_cases.ts <case>
//     bun test/window_cases.ts <case>
//
// Each prints its name and "ok" when it held.

import assert from "node:assert/strict";

import { App, lowlevel as ll } from "../lib/index.js";

const PAGE = '<body style="margin: 0"><p>pencere</p></body>';

function window(): App {
  const app = new App({ width: 240, height: 120, title: "erk node test" });
  app.loadHtml(PAGE);
  return app;
}

// Open the window and let the events of its opening pass: until three
// turns in a row wait out their 50 ms. A fixed count of turns was not
// enough under Xvfb for the Python binding, where the opening's events kept
// coming after a second.
function settle(app: App): void {
  const deadline = performance.now() + 15_000;
  let quiet = 0;
  while (quiet < 3) {
    assert.ok(performance.now() < deadline, "the window never went idle");
    const start = performance.now();
    assert.equal(app.pump(50), true);
    quiet = performance.now() - start >= 40 ? quiet + 1 : 0;
  }
}

function drain(app: App): void {
  app.close();
  const deadline = performance.now() + 15_000;
  while (app.pump(50)) {
    assert.ok(performance.now() < deadline, "the window never closed");
  }
}

const CASES: Record<string, () => void> = {
  // `run` opens the window and turns until it closes, here from posted
  // work. The window is run's: a turn of it is refused, as erk.h says.
  run_returns_when_closed() {
    using app = window();
    app.post(() => app.close());
    const start = performance.now();
    ll.appRun(app.handle);
    assert.ok(performance.now() - start < 30_000);
    assert.throws(() => app.pump(0), { code: "PLATFORM" });
  },

  // The timeout crosses as nanoseconds: turns of 200 ms for 1.5 s are a
  // handful. Counted, not timed one by one: under Xvfb a settled window
  // still gets bursts of events, each ending a turn at once. A turn that
  // did not wait would spin tens of thousands of times.
  a_turn_waits_as_long_as_it_is_told() {
    using app = window();
    settle(app);
    const start = performance.now();
    let turns = 0;
    while (performance.now() - start < 1500) {
      assert.equal(app.pump(200), true);
      turns += 1;
    }
    assert.ok(turns < 300, `${turns} turns`);
    // Posted work ends a turn without a limit.
    let ran = false;
    app.post(() => {
      ran = true;
    });
    const posted = performance.now();
    while (!ran) {
      assert.equal(app.pump(null), true);
      assert.ok(performance.now() - posted < 30_000);
    }
    drain(app);
  },

  // A callback's exception closes the window and comes out of `run`, the
  // exception itself, not an ErkError.
  an_exception_comes_out_of_run() {
    using app = window();
    app.post(() => {
      throw new RangeError("from the window");
    });
    const start = performance.now();
    assert.throws(() => ll.appRun(app.handle), { name: "RangeError", message: "from the window" });
    assert.ok(performance.now() - start < 30_000);
  },

  // The same from a turn: the exception comes out of the turn that ran it.
  an_exception_comes_out_of_a_turn() {
    using app = window();
    settle(app);
    app.post(() => {
      throw new SyntaxError("from a turn");
    });
    const deadline = performance.now() + 30_000;
    assert.throws(() => {
      while (performance.now() < deadline) {
        app.pump(50);
      }
    }, { name: "SyntaxError", message: "from a turn" });
    drain(app);
  },
};

export const NAMES = Object.keys(CASES);

const name = process.argv[2];
if (name !== undefined) {
  const run = CASES[name];
  if (!run) {
    console.error(`no case ${name}; the cases: ${NAMES.join(", ")}`);
    process.exit(2);
  }
  run();
  console.log(`${name} ok`);
}

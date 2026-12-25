// The window's cases, one per process (window.test.ts runs them): winit
// allows one event loop in a process, and wants it on the main thread.
//
//     node test/window_cases.ts <case>
//     bun test/window_cases.ts <case>
//
// Each prints its name and "ok" when it held.

import assert from "node:assert/strict";

import { App, type AppOptions, ErkError, lowlevel as ll } from "erk-engine";

const PAGE = '<body style="margin: 0"><p>pencere</p></body>';

function window(options: AppOptions = {}): App {
  const app = new App({ width: 240, height: 120, title: "erk node test", ...options });
  app.loadHtml(PAGE);
  return app;
}

// Erk says how it draws a window once its GPU path has started or failed
// (an Info message); asked for the CPU it never tries the GPU and says
// nothing. Starting the GPU took 3.7 s with DX12 and 1.8 s with GL on the
// machine these cases were written on.
const RASTER = ["drawing on the GPU: ", "drawing on the CPU: "];

// Open a window with `options` and turn it until it says how it draws, or
// for 10 s: the raster messages and how many frames it painted.
// How many frames the window has painted: none until its first.
function painted(app: App): number {
  try {
    return ll.lastFrameTimings(app.handle).frame;
  } catch (error) {
    if (error instanceof ErkError && error.code === "NOT_FOUND") return 0;
    throw error;
  }
}

// Without a GPU the raster's message can come before the first frame: turn
// until both, or for 10 s.
function rasterMessages(options: AppOptions): { messages: string[]; frames: number } {
  const messages: string[] = [];
  const log = (_level: number, message: string) => {
    if (RASTER.some((start) => message.startsWith(start))) messages.push(message);
  };
  using app = window({ ...options, log, logLevel: ll.LOG_INFO });
  const deadline = performance.now() + 10_000;
  while ((messages.length === 0 || painted(app) === 0) && performance.now() < deadline) {
    assert.equal(app.pump(50), true);
  }
  const frames = painted(app);
  drain(app);
  return { messages, frames };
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

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

// The process's CPU time over `ms`, as a share of one core.
async function cpuShare(ms: number) {
  const before = process.cpuUsage();
  const start = performance.now();
  await sleep(ms);
  const used = process.cpuUsage(before);
  return (used.user + used.system) / 1000 / (performance.now() - start);
}

// Opening a window takes a few seconds of CPU (the GPU, fonts) before it
// is idle: wait for a quiet second, at most 20 s.
async function quiet() {
  const deadline = performance.now() + 20_000;
  while ((await cpuShare(1000)) >= 0.1) {
    assert.ok(performance.now() < deadline, "the process never went quiet");
  }
}

const CASES: Record<string, () => void | Promise<void>> = {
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

  // app.run(): the window turned from JavaScript's event loop. Closed by a
  // timer, which could fire only because run() does not hold the loop.
  async run_resolves_when_the_window_closes() {
    using app = window();
    setTimeout(() => app.close(), 300);
    const start = performance.now();
    await app.run();
    const took = performance.now() - start;
    assert.ok(took >= 250 && took < 30_000, `${took} ms`);
    assert.equal(app.pump(0), false);
  },

  // While it runs, timers, promises and posted work run, and the window
  // turns: posted work runs in a turn.
  async timers_and_turns_go_on_while_it_runs() {
    using app = window();
    const running = app.run();
    let ticks = 0;
    const timer = setInterval(() => ticks++, 5);
    let posted = 0;
    for (let i = 0; i < 20; i++) {
      app.post(() => posted++);
      await sleep(50);
    }
    clearInterval(timer);
    // 1 s of a 5 ms interval: at least one a 15.6 ms Windows step.
    assert.ok(ticks >= 30, `${ticks} ticks`);
    assert.equal(posted, 20);
    app.close();
    await running;
  },

  // Idle, it does not spin: a turn every 14 ms costs about a percent of a
  // core; a loop that did not wait would take all of one.
  async an_idle_run_does_not_spin() {
    using app = window();
    const running = app.run();
    await quiet();
    const share = await cpuShare(3000);
    assert.ok(share < 0.25, `${(share * 100).toFixed(1)}% of a core`);
    app.close();
    await running;
  },

  // A callback's exception closes the window and rejects run() with it.
  async an_exception_rejects_run() {
    using app = window();
    setTimeout(() => {
      app.post(() => {
        throw new RangeError("from run");
      });
    }, 200);
    await assert.rejects(app.run(), { name: "RangeError", message: "from run" });
    assert.equal(app.pump(0), false);
  },

  // One run at a time; destroying the app ends it.
  async a_second_run_is_refused_and_destroy_ends_it() {
    const app = window();
    const running = app.run();
    await assert.rejects(app.run(), { code: "ERR_ERK_RUNNING" });
    setTimeout(() => app.destroy(), 200);
    await running;
    assert.throws(() => app.handle, { code: "ERR_ERK_DESTROYED" });
  },

  // Without `cpu`, Erk starts its GPU path and says how it went.
  a_window_tries_the_gpu_by_default() {
    const { messages, frames } = rasterMessages({});
    assert.ok(messages.length > 0, "no word of the GPU in 10 s");
    assert.ok(frames > 0);
  },

  // With `cpu: true` the GPU is never tried: no word of it in 10 s, and
  // the window paints.
  cpu_draws_on_the_cpu() {
    const { messages, frames } = rasterMessages({ cpu: true });
    assert.deepEqual(messages, []);
    assert.ok(frames > 0);
  },

  // With `gl: true` the GPU path, where it starts, is OpenGL's.
  gl_draws_through_opengl() {
    const { messages, frames } = rasterMessages({ gl: true });
    assert.ok(messages.length > 0, "no word of the GPU in 10 s");
    if (messages[0].startsWith(RASTER[0])) assert.ok(messages[0].endsWith("(Gl)"), messages[0]);
    assert.ok(frames > 0);
  },
  // TEMPORARY: how turns of 200 ms and turns of 0 ms are spread under CI.
  turn_census() {
    const born = performance.now();
    let rasterAt = Number.NaN;
    const log = (_level: number, message: string) => {
      if (RASTER.some((start) => message.startsWith(start))) rasterAt = performance.now();
    };
    using app = window({ log, logLevel: ll.LOG_INFO });
    settle(app);
    const settled = performance.now();
    const out: string[] = [`settled at ${(settled - born).toFixed(0)} ms`];
    for (let round = 0; round < 3; round++) {
      const start = performance.now();
      const short: number[] = [];
      const buckets = [0, 0, 0, 0, 0];
      let turns = 0;
      while (performance.now() - start < 1500) {
        const s = performance.now();
        app.pump(200);
        const d = performance.now() - s;
        turns += 1;
        buckets[d < 1 ? 0 : d < 10 ? 1 : d < 100 ? 2 : d < 190 ? 3 : 4] += 1;
        if (d < 10) short.push(s - start);
      }
      const zero = performance.now();
      let spins = 0;
      while (performance.now() - zero < 1500) {
        app.pump(0);
        spins += 1;
      }
      const span = short.length ? `${short[0].toFixed(0)}..${short[short.length - 1].toFixed(0)} ms` : "-";
      out.push(`round ${round}: ${turns} turns [<1 <10 <100 <190 >=190 ms] = [${buckets.join(" ")}], short turns at ${span}; pump(0) ${spins} turns`);
    }
    out.push(`raster message at ${(rasterAt - settled).toFixed(0)} ms after settling`);
    console.log(`CENSUS ${process.platform} ${process.versions.bun ? "bun" : "node"}: ${out.join("; ")}`);
    drain(app);
  },
};

export const NAMES = Object.keys(CASES).filter((name) => name !== "turn_census");

const name = process.argv[2];
if (name !== undefined) {
  const run = CASES[name];
  if (!run) {
    console.error(`no case ${name}; the cases: ${NAMES.join(", ")}`);
    process.exit(2);
  }
  await run();
  console.log(`${name} ok`);
}

// app.run()'s measurements (M6 plan, decision 6): what a window turned from
// JavaScript's event loop costs, and how quickly it answers.
//
// - idle CPU: the process's CPU time while run() turns an idle window, as
//   a share of one core (decision 6: under 1%);
// - click to callback: a real click of the system's (Windows: SendInput,
//   through click.ps1; Linux: xdotool) until the JS callback runs (p95 at
//   most 16.7 ms). On Windows from the moment the click went in, on
//   click.ps1's clock set against ours, at a random moment between timer
//   ticks as a person's click would be; elsewhere from just before the
//   click is asked for, the asking included (an upper bound);
// - a timer's lateness: setTimeout(fn, 10) fires how much later than 10 ms,
//   with no window and while the window paints a transition every frame
//   (at most one frame, 16.7 ms, later).
//
//   node bench/run.mjs [idle seconds] [clicks]     # from the binding, built
//   bun bench/run.mjs [idle seconds] [clicks]
//
// Where clicks cannot be sent (macOS, no xdotool, a covered or locked
// screen) it says so and measures the rest; with ERK_RUN_CLICKS=1 that is a
// failure, as is a click that never reaches its callback. It moves the mouse and clicks: the click lands
// only on its own window, which it checks before every click.

import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { App } from "../lib/index.js";

const idleSeconds = Number(process.argv[2] ?? 30);
const clicks = Number(process.argv[3] ?? 100);
if (!(idleSeconds > 0) || !Number.isInteger(clicks) || clicks < 0) {
  console.error("usage: run.mjs [idle seconds] [clicks]");
  process.exit(2);
}

const TITLE = "erk run measurement";
const PAGE = `
<style>
  html, body { margin: 0; height: 100% }
  button { display: block; width: 100%; height: 100%; font-size: 24px }
  #bar { position: absolute; left: 0; top: 0; width: 40px; height: 8px; background: teal;
         transition: transform 1s linear }
  #bar.there { transform: translateX(200px) }
</style>
<body><div id="bar"></div><button id="target">Erk</button></body>`;
const runtime = typeof Bun === "undefined" ? "Node" : "Bun";
const here = dirname(fileURLToPath(import.meta.url));
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function quantile(values, q) {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * q) - 1)];
}
const summary = (values) =>
  `p50 ${quantile(values, 0.5).toFixed(2)} p95 ${quantile(values, 0.95).toFixed(2)} ` +
  `max ${quantile(values, 1).toFixed(2)} ms`;

async function timerLateness(n) {
  const late = [];
  for (let i = 0; i < n; i++) {
    const start = performance.now();
    await sleep(10);
    late.push(performance.now() - start - 10);
  }
  return late;
}

// Lines in, lines out, one answer a line.
function lineProcess(command, args) {
  const child = spawn(command, args, { stdio: ["pipe", "pipe", "inherit"] });
  const lines = createInterface({ input: child.stdout });
  const waiting = [];
  lines.on("line", (line) => waiting.shift()?.(line.trim()));
  const next = () => new Promise((resolve) => waiting.push(resolve));
  return {
    first: next(),
    ask(line) {
      const answer = next();
      child.stdin.write(`${line}\n`);
      return answer;
    },
    end: () => child.stdin.end(),
  };
}

// A clicker: aim() once, then click(); both say "ok" or why not.
async function clicker() {
  if (process.platform === "win32") {
    const ps = lineProcess("powershell", [
      "-NoProfile",
      "-ExecutionPolicy",
      "Bypass",
      "-File",
      join(here, "click.ps1"),
      "-Title",
      TITLE,
    ]);
    if ((await ps.first) !== "ready") return null;
    // Where click.ps1's clock stands to ours (process.hrtime): from the
    // round trip that took least, to within half of it.
    let best = null;
    for (let i = 0; i < 30; i++) {
      const before = process.hrtime.bigint();
      const theirs = BigInt(await ps.ask("now"));
      const after = process.hrtime.bigint();
      if (!best || after - before < best.trip) {
        best = { trip: after - before, offset: theirs - (before + after) / 2n };
      }
    }
    return {
      aim: () => ps.ask("aim"),
      // A click 0 to 20 ms after it is asked for: anywhere between ticks.
      click: () => ps.ask(`click ${Math.floor(Math.random() * 20_000)}`),
      offset: best.offset,
      end: ps.end,
    };
  }
  if (process.platform === "linux") {
    const run = (args) =>
      new Promise((resolve) => {
        const child = spawn("xdotool", args, { stdio: ["ignore", "pipe", "ignore"] });
        let out = "";
        child.stdout.on("data", (data) => (out += data));
        child.on("error", () => resolve({ code: -1, out }));
        child.on("close", (code) => resolve({ code, out }));
      });
    let window = "";
    return {
      async aim() {
        const found = await run(["search", "--name", TITLE]);
        window = found.out.trim().split("\n")[0] ?? "";
        if (found.code !== 0 || !window) return "no xdotool, or no window titled " + TITLE;
        return "ok";
      },
      async click() {
        const done = await run(["mousemove", "--window", window, "120", "60", "click", "1"]);
        return done.code === 0 ? "ok" : `xdotool: ${done.code}`;
      },
      end() {},
    };
  }
  return null;
}

const quiet = await timerLateness(200);

const app = new App({ width: 240, height: 120, title: TITLE });
app.loadHtml(PAGE);
const running = app.run();

// Idle, once opening the window (a few seconds of CPU: the GPU, fonts) is
// over: after a quiet second, at most 20 s.
async function cpuShare(ms) {
  const before = process.cpuUsage();
  const start = performance.now();
  await sleep(ms);
  const used = process.cpuUsage(before);
  return (used.user + used.system) / 1000 / (performance.now() - start);
}
const settleDeadline = performance.now() + 20_000;
while ((await cpuShare(1000)) >= 0.1 && performance.now() < settleDeadline) {}
const idleShare = await cpuShare(idleSeconds * 1000);

// Clicks.
const latencies = [];
const fromClick = [];
let missed = 0;
let clickNote = "";
let waiting = null;
app.query("#target").on("click", () => {
  if (waiting) {
    waiting.resolve({ ms: performance.now() - waiting.start, at: process.hrtime.bigint() });
    waiting = null;
  }
});
const mouse = clicks > 0 ? await clicker() : null;
if (clicks === 0) {
  clickNote = "none asked for";
} else if (!mouse) {
  clickNote = `no way to click on ${process.platform}`;
} else {
  const aimed = await mouse.aim();
  if (aimed !== "ok") {
    clickNote = aimed;
  } else {
    await sleep(300);
    for (let i = 0; i < clicks && !clickNote; i++) {
      // Apart by a random time, so that clicks land anywhere between turns.
      await sleep(40 + Math.random() * 80);
      const got = new Promise((resolve) => {
        waiting = { start: performance.now(), resolve };
      });
      const answer = await mouse.click();
      if (!answer.startsWith("ok")) {
        clickNote = answer;
        break;
      }
      const arrived = await Promise.race([got, sleep(2000).then(() => null)]);
      if (arrived === null) {
        waiting = null;
        missed++;
      } else {
        latencies.push(arrived.ms);
        const wentIn = answer.split(" ")[1];
        if (wentIn) {
          fromClick.push(Number(arrived.at - (BigInt(wentIn) - mouse.offset)) / 1e6);
        }
      }
    }
  }
  mouse.end();
}

// A timer while the window paints: the bar crosses the window and back,
// a frame every turn.
const bar = app.query("#bar");
const toggle = setInterval(() => bar.classList.toggle("there"), 1000);
bar.classList.toggle("there");
const frameBefore = app.lastFrameTimings()?.frame ?? 0;
const paintStart = performance.now();
const painting = await timerLateness(200);
const frames = ((app.lastFrameTimings()?.frame ?? 0) - frameBefore) / ((performance.now() - paintStart) / 1000);
clearInterval(toggle);

app.close();
await running;
app.destroy();

console.log(`run ${runtime} idle CPU ${(idleShare * 100).toFixed(2)}% of a core (${idleSeconds} s)`);
if (latencies.length) {
  // Where the click's moment is known, from it; elsewhere the asking is
  // included (on Windows that holds the random wait, and says nothing).
  const [how, values] = fromClick.length
    ? ["from the click", fromClick]
    : ["asking included", latencies];
  console.log(
    `run ${runtime} click to callback, ${how} ${summary(values)} ` +
      `(${latencies.length} clicks, ${missed} missed)` +
      (clickNote ? `; stopped: ${clickNote}` : ""),
  );
} else {
  console.log(`run ${runtime} click to callback: not measured (${clickNote || `${missed} missed`})`);
}
console.log(`run ${runtime} setTimeout(10) late, no window ${summary(quiet)}`);
console.log(`run ${runtime} setTimeout(10) late, painting ${summary(painting)} (${frames.toFixed(0)} frames/s)`);
if (missed > 0 || (process.env.ERK_RUN_CLICKS === "1" && latencies.length === 0)) {
  process.exitCode = 1;
}

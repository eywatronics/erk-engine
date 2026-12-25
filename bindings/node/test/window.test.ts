// The window, pumped from JavaScript: run, a turn's timeout, and a
// callback's exception out of run or a turn. Each case runs in a process of
// its own (window_cases.ts), under the runtime running these tests: node
// or bun.
//
// A window needs a display. CI has one on Linux (Xvfb) and Windows and sets
// ERK_WINDOW_TESTS=1 there; elsewhere the cases are skipped. On CI's Linux
// and Windows they may not be: a missing ERK_WINDOW_TESTS fails instead.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { NAMES } from "./window_cases.ts";

const here = dirname(fileURLToPath(import.meta.url));
const enabled = process.env.ERK_WINDOW_TESTS === "1";
if (!enabled && process.env.CI && (process.platform === "linux" || process.platform === "win32")) {
  throw new Error("CI runs the window cases on Linux and Windows: set ERK_WINDOW_TESTS=1");
}

for (const name of NAMES) {
  // A case may take seconds: bun test's own limit is 5 s a test.
  const options = { skip: enabled ? false : "needs a display: set ERK_WINDOW_TESTS=1", timeout: 130_000 };
  test(`window: ${name}`, options, () => {
    const done = spawnSync(process.execPath, [join(here, "window_cases.ts"), name], {
      encoding: "utf8",
      timeout: 120_000,
    });
    const output = `${done.stdout}${done.stderr}${done.error ?? ""}`;
    assert.equal(done.status, 0, output);
    assert.ok(done.stdout.includes(`${name} ok`), output);
  });
}

// TEMPORARY: the turn census, five processes, its numbers in the failure.
test("window: turn census", { skip: !enabled, timeout: 600_000 }, () => {
  const lines: string[] = [];
  for (let i = 0; i < 5; i++) {
    const done = spawnSync(process.execPath, [join(here, "window_cases.ts"), "turn_census"], {
      encoding: "utf8",
      timeout: 120_000,
    });
    lines.push(`${done.status} ${done.stdout.split("\n").filter((l) => l.startsWith("CENSUS")).join("")}${done.status === 0 ? "" : done.stderr}`);
  }
  let others = "";
  try {
    others = readFileSync(join(process.env.RUNNER_TEMP ?? tmpdir(), "erk-census.txt"), "utf8");
  } catch {}
  assert.fail(`${lines.join("\n")}\n--- python and go:\n${others}`);
});

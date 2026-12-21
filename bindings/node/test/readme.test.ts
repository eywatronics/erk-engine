// The README's example is examples/counter.ts, character for character: the
// examples' test runs that file, so the README cannot drift from what runs.
// Here, not in the installed packages' tests: it reads the source tree.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

test("the README's example is examples/counter.ts", () => {
  const readme = readFileSync(join(root, "README.md"), "utf8");
  const block = /```ts\n([\s\S]*?)```/.exec(readme);
  assert.ok(block, "no ts block in the README");
  assert.equal(block[1], readFileSync(join(root, "examples", "counter.ts"), "utf8"));
});

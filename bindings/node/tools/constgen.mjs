// Writes lib/constants.js and lib/constants.d.ts from erk.h's #defines
// (M6 plan, decision 10: every language's constants come from erk.h and a
// test keeps them current). ERK_EVENT_CLICK becomes EVENT_CLICK.
//
//   node tools/constgen.mjs <erk.h>            write them
//   node tools/constgen.mjs <erk.h> --check    exit 1 if they differ

import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

export function generate(header) {
  const constants = [];
  for (const line of header.split(/\r?\n/)) {
    const match = /^#define ERK_([A-Z0-9_]+) (-?[0-9]+)$/.exec(line);
    if (match) {
      constants.push([match[1], Number(match[2])]);
    }
  }
  if (constants.length < 50) {
    throw new Error(`found ${constants.length} constants in erk.h: the pattern no longer matches it`);
  }
  const head = "// Generated from erk.h by tools/constgen.mjs: do not edit.\n";
  const js = head + constants.map(([name, value]) => `export const ${name} = ${value};\n`).join("");
  const dts =
    head + constants.map(([name, value]) => `export declare const ${name}: ${value};\n`).join("");
  return { js, dts };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [headerPath, mode] = process.argv.slice(2);
  if (!headerPath) {
    console.error("usage: node tools/constgen.mjs <erk.h> [--check]");
    process.exit(2);
  }
  const lib = join(dirname(fileURLToPath(import.meta.url)), "..", "lib");
  const { js, dts } = generate(readFileSync(headerPath, "utf8"));
  const files = [
    [join(lib, "constants.js"), js],
    [join(lib, "constants.d.ts"), dts],
  ];
  if (mode === "--check") {
    const stale = files.filter(([path, text]) => readFileSync(path, "utf8") !== text);
    if (stale.length) {
      console.error(`stale: ${stale.map(([path]) => path).join(", ")}; run tools/constgen.mjs`);
      process.exit(1);
    }
  } else {
    for (const [path, text] of files) {
      writeFileSync(path, text);
    }
  }
}

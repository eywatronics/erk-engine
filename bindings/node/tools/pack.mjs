// The npm packages (M6.5): erk-engine, the JavaScript and its types, and
// this platform's package, the addon and erk_ffi beside it, which npm and
// Bun install as an optional dependency of erk-engine on that platform
// only (`os`, `cpu`, `libc`).
//
//   node tools/pack.mjs <erk directory> <new output directory>
//
// The erk directory is the one build.mjs built against (erk.h, erk_ffi,
// the licences); build/ holds the addon. Each package is laid out in
// <out>/stage/<name> and packed with `npm pack` into <out>; what the
// tarball holds must be exactly the files expected, and erk-engine's
// optional dependencies must be every platform's package at its version.
//
// The packages are private: publishing them, and taking their names on
// npm, is the project owner's decision (M6 plan, open questions).

import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { PLATFORM_PACKAGES } from "../lib/lowlevel.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const [erk, out] = process.argv.slice(2);
if (!erk || !out) {
  console.error("usage: node tools/pack.mjs <erk directory> <new output directory>");
  process.exit(2);
}
if (existsSync(out)) {
  console.error(`${out} exists: the packages go into a new directory`);
  process.exit(1);
}

function fail(message) {
  console.error(`pack: ${message}`);
  process.exit(1);
}

const source = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
const { version } = source;
const platform = `${process.platform}-${process.arch}`;
const platformName = PLATFORM_PACKAGES[platform];
if (!platformName) {
  fail(`no package for ${platform}; the packages are ${Object.keys(PLATFORM_PACKAGES).join(", ")}`);
}
const library = process.platform === "win32" ? "erk_ffi.dll" : "liberk_ffi.so";
const licences = ["LICENSE-MIT", "LICENSE-APACHE"];
// npm is a script on Windows (npm.cmd), which only a shell runs.
const npm = process.platform === "win32" ? ["cmd.exe", ["/d", "/s", "/c", "npm"]] : ["npm", []];

const common = {
  version,
  license: source.license,
  repository: { type: "git", url: "git+https://github.com/eywatronics/erk-engine.git", directory: "bindings/node" },
  private: true,
};

// erk-engine: the JavaScript, its types and the README.
const libFiles = readdirSync(join(root, "lib"))
  .filter((name) => /\.(js|d\.ts)$/.test(name))
  .sort();
const main = {
  dir: join(out, "stage", source.name),
  manifest: {
    name: source.name,
    description: source.description,
    ...common,
    type: source.type,
    main: source.main,
    types: source.types,
    exports: source.exports,
    engines: source.engines,
    optionalDependencies: Object.fromEntries(Object.values(PLATFORM_PACKAGES).map((name) => [name, version])),
  },
  files: [...libFiles.map((name) => [join(root, "lib", name), `lib/${name}`]), [join(root, "README.md"), "README.md"]],
};

// The platform's package: the addon and erk_ffi beside it.
const [os, cpu] = platform.split("-");
const platformPackage = {
  dir: join(out, "stage", platformName),
  manifest: {
    name: platformName,
    description: `Erk's Node-API addon and C ABI library for ${platform}: installed by erk-engine`,
    ...common,
    os: [os],
    cpu: [cpu],
    ...(os === "linux" ? { libc: ["glibc"] } : {}),
    exports: { "./erk.node": "./erk.node", "./package.json": "./package.json" },
  },
  readme: `# ${platformName}\n\nErk's Node-API addon (\`erk.node\`) and its C ABI library (\`${library}\`) for ${platform}. Install \`erk-engine\`, not this: it comes with it on ${platform}.\n`,
  files: [
    [join(root, "build", "erk.node"), "erk.node"],
    [join(root, "build", library), library],
  ],
};

for (const pkg of [main, platformPackage]) {
  for (const name of licences) {
    pkg.files.push([join(erk, name), name]);
  }
}

// erk-engine's optional dependencies: every platform's package, at this
// version, and nothing else.
const wanted = Object.values(PLATFORM_PACKAGES).sort();
const optional = main.manifest.optionalDependencies;
if (JSON.stringify(Object.keys(optional).sort()) !== JSON.stringify(wanted)) {
  fail(`erk-engine's optional dependencies are ${Object.keys(optional)}, not ${wanted}`);
}
for (const [name, at] of Object.entries(optional)) {
  if (at !== version) {
    fail(`${name} is wanted at ${at}, erk-engine is ${version}`);
  }
}

mkdirSync(out, { recursive: true });
for (const pkg of [main, platformPackage]) {
  mkdirSync(pkg.dir, { recursive: true });
  for (const [from, to] of pkg.files) {
    if (!existsSync(from)) {
      fail(`no ${from}`);
    }
    mkdirSync(dirname(join(pkg.dir, to)), { recursive: true });
    copyFileSync(from, join(pkg.dir, to));
  }
  if (pkg.readme) {
    writeFileSync(join(pkg.dir, "README.md"), pkg.readme);
    pkg.files.push([null, "README.md"]);
  }
  writeFileSync(join(pkg.dir, "package.json"), `${JSON.stringify(pkg.manifest, null, 2)}\n`);

  // npm pack, and the tarball holds exactly what was staged: no file npm
  // adds or leaves out on its own.
  const report = JSON.parse(
    execFileSync(npm[0], [...npm[1], "pack", "--json", "--pack-destination", out], {
      cwd: pkg.dir,
      encoding: "utf8",
    }),
  )[0];
  const packed = report.files.map((file) => file.path).sort();
  const expected = [...new Set(["package.json", ...pkg.files.map(([, to]) => to)])].sort();
  if (JSON.stringify(packed) !== JSON.stringify(expected)) {
    fail(`${pkg.manifest.name}'s tarball holds ${packed.join(", ")}; expected ${expected.join(", ")}`);
  }
  console.log(`packed ${join(out, report.filename)} (${report.files.length} files, ${report.size} bytes)`);
}

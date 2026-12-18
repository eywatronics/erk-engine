// Builds the addon, src/erk_node.c, into build/erk.node, with erk_ffi
// beside it: one compiler command a system, as examples/c/hello.c is
// built in CI, and no Rust (M6 plan, decisions 2 and 5).
//
//   node build.mjs <erk directory> [--asan]
//
// The erk directory holds erk.h and the shared library (erk_ffi.dll and,
// for clang, erk_ffi.dll.lib; liberk_ffi.so; liberk_ffi.dylib), as the
// staged binding has it. The compiler is $CC, else clang on Windows and
// cc elsewhere; Node-API's headers come from node-api-headers.
//
// - Windows: node.exe exports Node-API; the import library naming it is
//   made from node-api-headers' .def file with dlltool (gcc) or
//   llvm-dlltool (clang). Bun loads the same addon: it answers for node.exe.
// - Linux and macOS: Node-API's symbols are left for the process to give
//   (macOS: -undefined dynamic_lookup); erk_ffi is found beside the addon
//   ($ORIGIN, @loader_path).
// - --asan: built under AddressSanitizer (Linux), for the tests in CI.

import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const asan = args.includes("--asan");
const [erkDir] = args.filter((arg) => !arg.startsWith("--"));
if (!erkDir || !existsSync(join(erkDir, "erk.h"))) {
  console.error("usage: node build.mjs <directory with erk.h and erk_ffi> [--asan]");
  process.exit(2);
}
const erk = resolve(erkDir);
const headers = createRequire(import.meta.url)("node-api-headers");
const out = join(here, "build");
mkdirSync(out, { recursive: true });

const windows = process.platform === "win32";
const mac = process.platform === "darwin";
const cc = process.env.CC || (windows ? "clang" : "cc");
const gcc = /gcc/.test(cc);

const flags = [
  "-std=c11",
  "-O2",
  "-Wall",
  "-Wextra",
  "-Werror",
  "-shared",
  `-I${headers.include_dir}`,
  `-I${erk}`,
];
if (asan) {
  flags.push("-fsanitize=address", "-fno-omit-frame-pointer", "-g");
}
const inputs = [join(here, "src", "erk_node.c")];

function run(command, commandArgs, cwd = undefined) {
  console.log([command, ...commandArgs].join(" "));
  execFileSync(command, commandArgs, { stdio: "inherit", cwd });
}

if (windows) {
  const library = join(erk, "erk_ffi.dll");
  copyFileSync(library, join(out, "erk_ffi.dll"));
  const def = headers.def_paths.node_api_def;
  const nodeLibName = gcc ? "node_api.a" : "node_api.lib";
  const nodeLib = join(out, nodeLibName);
  const dlltool = process.env.DLLTOOL || (gcc ? "dlltool" : "llvm-dlltool");
  // Run where the library goes, named without its directory: GNU dlltool
  // names its temporary files after the output path, and a long one went
  // past Windows' 260-character limit.
  run(dlltool, ["-m", "i386:x86-64", "-d", def, "-D", "node.exe", "-l", nodeLibName], out);
  // MinGW's ld links the DLL itself; clang links its import library.
  inputs.push(gcc ? library : join(erk, "erk_ffi.dll.lib"), nodeLib);
} else {
  const name = mac ? "liberk_ffi.dylib" : "liberk_ffi.so";
  copyFileSync(join(erk, name), join(out, name));
  flags.push("-fPIC", `-L${out}`);
  inputs.push("-lerk_ffi");
  if (mac) {
    flags.push("-undefined", "dynamic_lookup", "-Wl,-rpath,@loader_path");
  } else {
    flags.push("-Wl,-rpath,$ORIGIN");
  }
}

run(cc, [...flags, ...inputs, "-o", join(out, "erk.node")]);
console.log(`built ${join(out, "erk.node")}`);

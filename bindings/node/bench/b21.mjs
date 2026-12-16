// B21 from Node (M6 plan, "Ölçüm: B21" and decision 5): B1's page built
// by the host, as examples/c/b21.c builds it, with the same 32 000
// changes, through two ways of calling C:
//
// - addon: b21_addon.c, the smallest Node-API addon over erk.h;
// - koffi: koffi (MIT) calling erk_ffi directly, with ErkStr and
//   ErkMutation declared as structs.
//
// Both offer this file the same functions with the same conventions (node
// ids as BigInt), so that the difference is the call's. Each builds the
// page by single calls and by one apply of the batch, made inside the
// time; 3 runs to warm up, then `runs` (20 by default). The page is
// checked after every run.
//
//   node b21.mjs <b21_addon.node> <koffi's directory> <erk_ffi library> [runs]
//
// The addon is built with node-api-headers (MIT) and linked to erk_ffi:
//
//   gcc -std=c11 -O2 -Wall -Wextra -Werror -shared -fPIC \
//     -I<node-api-headers>/include -I<dir of erk.h> b21_addon.c \
//     -L<dir of erk_ffi> -lerk_ffi -o b21_addon.node
//
// On Windows also an import library for node.exe, made from
// node-api-headers' def/node_api.def (`dlltool -d node_api.def -D node.exe
// -l node_api.a`), linked after the sources.

import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
import path from "node:path";

const [addonPath, koffiDir, libraryPath, runsArg] = process.argv.slice(2);
if (!addonPath || !koffiDir || !libraryPath) {
  console.error("usage: node b21.mjs <b21_addon.node> <koffi's directory> <erk_ffi library> [runs]");
  process.exit(2);
}
const runs = runsArg ? Number(runsArg) : 20;
if (!Number.isInteger(runs) || runs < 1) {
  console.error("runs: a positive integer");
  process.exit(2);
}

const ROWS = 2000;
const CHANGES = ROWS * 16;
const WARM_UP = 3;
// The last row's first text, written out: not made by text(), which a
// mistake there would change too.
const LAST_TEXT = "satır 1999";
const PAGE =
  "<style>body { margin: 0; font-family: 'Noto Sans'; font-size: 12px } " +
  ".row { display: flex; gap: 4px } .on { color: #dc2626 }</style><body>";
const WORDS = ["bir", "iki", "üç"];
// erk.h's: ERK_APP_HEADLESS | ERK_APP_EMBEDDED_FONTS, ERK_NEW_NODE, kinds.
const FLAGS = 1 | 2;
const NEW_NODE = 1n;
const CREATE_ELEMENT = 1;
const APPEND = 3;
const SET_TEXT = 6;
const SET_ATTR = 7;
const OK = 0;
const BUFFER_TOO_SMALL = 4;

const require = createRequire(import.meta.url);

function addonApi() {
  return require(path.resolve(addonPath));
}

async function koffiApi() {
  const koffi = (await import(pathToFileURL(path.join(koffiDir, "index.js")).href)).default;
  const lib = koffi.load(libraryPath);
  koffi.opaque("ErkApp");
  koffi.struct("ErkStr", { ptr: "const char *", len: "size_t" });
  koffi.struct("ErkConfig", {
    struct_size: "uint32_t",
    width: "uint32_t",
    height: "uint32_t",
    scale: "float",
    title: "ErkStr",
    resource: "void *",
    resource_user_data: "void *",
    log: "void *",
    log_user_data: "void *",
    log_level: "uint32_t",
    flags: "uint32_t",
  });
  const ErkMutation = koffi.struct("ErkMutation", {
    struct_size: "uint32_t",
    kind: "uint32_t",
    node: "uint64_t",
    parent: "uint64_t",
    before: "uint64_t",
    name: "ErkStr",
    value: "ErkStr",
  });
  const c = {
    create: lib.func("int erk_app_create(const ErkConfig *config, _Out_ ErkApp **out)"),
    destroy: lib.func("int erk_app_destroy(ErkApp *app)"),
    loadHtml: lib.func("int erk_load_html(ErkApp *app, ErkStr html)"),
    query: lib.func("int erk_query(ErkApp *app, uint64_t scope, ErkStr selector, _Out_ uint64_t *out)"),
    queryAll: lib.func(
      "int erk_query_all(ErkApp *app, uint64_t scope, ErkStr selector, uint64_t *out, size_t cap, _Out_ size_t *len)",
    ),
    text: lib.func("int erk_node_text(ErkApp *app, uint64_t node, _Out_ uint8_t *buf, size_t cap, _Out_ size_t *len)"),
    create_element: lib.func("int erk_node_create(ErkApp *app, ErkStr tag, _Out_ uint64_t *out)"),
    setText: lib.func("int erk_node_set_text(ErkApp *app, uint64_t node, ErkStr value)"),
    setAttr: lib.func("int erk_node_set_attr(ErkApp *app, uint64_t node, ErkStr name, ErkStr value)"),
    append: lib.func("int erk_node_append(ErkApp *app, uint64_t parent, uint64_t child)"),
    apply: lib.func(
      "int erk_apply(ErkApp *app, const ErkMutation *mutations, size_t count, uint64_t *created, size_t *failed_at)",
    ),
  };
  const s = (text) => ({ ptr: text, len: Buffer.byteLength(text) });
  const check = (status, name) => {
    if (status !== OK) {
      throw Object.assign(new Error(name), { code: String(status) });
    }
  };
  const id = (value) => BigInt(value);
  const mutationSize = koffi.sizeof(ErkMutation);
  return {
    create(width, height, flags) {
      const out = [null];
      check(
        c.create(
          { struct_size: koffi.sizeof("ErkConfig"), width, height, scale: 0, title: s(""), resource: null,
            resource_user_data: null, log: null, log_user_data: null, log_level: 0, flags },
          out,
        ),
        "erk_app_create",
      );
      return out[0];
    },
    destroy: (app) => check(c.destroy(app), "erk_app_destroy"),
    loadHtml: (app, html) => check(c.loadHtml(app, s(html)), "erk_load_html"),
    query(app, selector) {
      const out = [0n];
      check(c.query(app, 0n, s(selector), out), "erk_query");
      return id(out[0]);
    },
    count(app, selector) {
      const len = [0];
      const status = c.queryAll(app, 0n, s(selector), null, 0, len);
      if (status !== OK && status !== BUFFER_TOO_SMALL) check(status, "erk_query_all");
      return Number(len[0]);
    },
    text(app, node) {
      const buf = Buffer.alloc(256);
      const len = [0];
      check(c.text(app, node, buf, buf.length, len), "erk_node_text");
      return buf.toString("utf8", 0, Number(len[0]));
    },
    createElement(app, tag) {
      const out = [0n];
      check(c.create_element(app, s(tag), out), "erk_node_create");
      return id(out[0]);
    },
    setText: (app, node, text) => check(c.setText(app, node, s(text)), "erk_node_set_text"),
    setAttr: (app, node, name, value) => check(c.setAttr(app, node, s(name), s(value)), "erk_node_set_attr"),
    append: (app, parent, child) => check(c.append(app, parent, child), "erk_node_append"),
    apply(app, mutations) {
      const batch = mutations.map((m) => ({
        struct_size: mutationSize,
        kind: m.kind,
        node: m.node ?? 0n,
        parent: m.parent ?? 0n,
        before: 0n,
        name: s(m.name ?? ""),
        value: s(m.value ?? ""),
      }));
      check(c.apply(app, batch, batch.length, null, null), "erk_apply");
    },
  };
}

function text(i, j) {
  return j === 0 ? `satır ${i}` : WORDS[j - 1];
}

function byCalls(api, app) {
  const body = api.query(app, "body");
  for (let i = 0; i < ROWS; i++) {
    const row = api.createElement(app, "div");
    api.setAttr(app, row, "class", "row");
    api.append(app, body, row);
    for (let j = 0; j < 4; j++) {
      const span = api.createElement(app, "span");
      api.setText(app, span, text(i, j));
      api.append(app, row, span);
      if (j === 0) api.setAttr(app, span, "id", `s${i}`);
    }
  }
}

function byApply(api, app) {
  const body = api.query(app, "body");
  const batch = [];
  for (let i = 0; i < ROWS; i++) {
    const row = NEW_NODE + BigInt(batch.length);
    batch.push({ kind: CREATE_ELEMENT, value: "div" });
    batch.push({ kind: SET_ATTR, node: row, name: "class", value: "row" });
    batch.push({ kind: APPEND, node: row, parent: body });
    for (let j = 0; j < 4; j++) {
      const span = NEW_NODE + BigInt(batch.length);
      batch.push({ kind: CREATE_ELEMENT, value: "span" });
      batch.push({ kind: SET_TEXT, node: span, value: text(i, j) });
      batch.push({ kind: APPEND, node: span, parent: row });
      if (j === 0) batch.push({ kind: SET_ATTR, node: span, name: "id", value: `s${i}` });
    }
  }
  api.apply(app, batch);
}

function check(api, app) {
  const rows = api.count(app, ".row");
  const spans = api.count(app, ".row > span");
  const last = api.query(app, "#s1999");
  const got = last === 0n ? "" : api.text(app, last);
  if (rows !== ROWS || spans !== 4 * ROWS || got !== LAST_TEXT) {
    throw new Error(`not B1's page: ${rows} rows, ${spans} spans, last text ${JSON.stringify(got)}`);
  }
}

function measure(api, app, label, build) {
  const times = [];
  for (let run = 0; run < WARM_UP + runs; run++) {
    api.loadHtml(app, PAGE);
    const start = process.hrtime.bigint();
    build(api, app);
    const took = Number(process.hrtime.bigint() - start) / 1e6;
    check(api, app);
    if (run >= WARM_UP) times.push(took);
  }
  times.sort((a, b) => a - b);
  const median = times[Math.floor(runs / 2)];
  const p95 = times[Math.ceil((runs * 95) / 100) - 1];
  const runtime = typeof Bun === "undefined" ? "Node" : "Bun";
  console.log(
    `B21 ${runtime} ${label.padEnd(12)} median ${median.toFixed(2).padStart(8)} ms  ` +
      `p95 ${p95.toFixed(2).padStart(8)} ms  ${((median * 1e6) / CHANGES).toFixed(0).padStart(6)} ns a change  ` +
      `(${runs} runs)`,
  );
}

for (const [name, load] of [
  ["addon", addonApi],
  ["koffi", koffiApi],
]) {
  const api = await load();
  const app = api.create(800, 600, FLAGS);
  measure(api, app, `${name} calls`, byCalls);
  measure(api, app, `${name} apply`, byApply);
  api.destroy(app);
}

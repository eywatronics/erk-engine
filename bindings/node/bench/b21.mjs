// B21 from Node and Bun (M6 plan, "Ölçüm: B21"): B1's page built by the
// host, as examples/c/b21.c builds it, with the same 32 000 changes.
//
// Four ways, as Python's b21.py: single calls through the objects a host
// writes with (app.create, el.setAttribute, el.text, el.append); the same
// changes as one Batch of them; single calls through `lowlevel`, the
// binding's floor; and one `lowlevel.apply` of typed arrays (kinds, node
// ids, the strings' lengths) and one string, made inside the time, as the
// Batch makes them. Each runs 3 times to warm up, then `runs` times (20 by default),
// and prints the median and the 95th percentile; the page is checked
// after every run.
//
//   node bench/b21.mjs [runs]     # from the binding, built
//   bun bench/b21.mjs [runs]

import { App, lowlevel as ll } from "../lib/index.js";

const runs = process.argv[2] ? Number(process.argv[2]) : 20;
if (!Number.isInteger(runs) || runs < 1) {
  console.error("usage: b21.mjs [runs], a positive integer");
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

function text(i, j) {
  return j === 0 ? `satır ${i}` : WORDS[j - 1];
}

function byObjects(app) {
  const body = app.query("body");
  for (let i = 0; i < ROWS; i++) {
    const row = app.create("div");
    row.setAttribute("class", "row");
    body.append(row);
    for (let j = 0; j < 4; j++) {
      const span = app.create("span");
      span.text = text(i, j);
      row.append(span);
      if (j === 0) span.setAttribute("id", `s${i}`);
    }
  }
}

function byBatch(app) {
  const body = app.query("body");
  const batch = app.batch();
  for (let i = 0; i < ROWS; i++) {
    const row = batch.create("div");
    batch.setAttribute(row, "class", "row").append(body, row);
    for (let j = 0; j < 4; j++) {
      const span = batch.create("span");
      batch.setText(span, text(i, j)).append(row, span);
      if (j === 0) batch.setAttribute(span, "id", `s${i}`);
    }
  }
  batch.apply();
}

function byLowlevel(app) {
  const handle = app.handle;
  const body = ll.query(handle, 0, "body");
  for (let i = 0; i < ROWS; i++) {
    const row = ll.nodeCreate(handle, "div");
    ll.nodeSetAttr(handle, row, "class", "row");
    ll.nodeAppend(handle, body, row);
    for (let j = 0; j < 4; j++) {
      const span = ll.nodeCreate(handle, "span");
      ll.nodeSetText(handle, span, text(i, j));
      ll.nodeAppend(handle, row, span);
      if (j === 0) ll.nodeSetAttr(handle, span, "id", `s${i}`);
    }
  }
}

function byApply(app) {
  const handle = app.handle;
  const body = ll.query(handle, 0, "body");
  const kinds = new Uint32Array(CHANGES);
  const nodes = new BigUint64Array(3 * CHANGES);
  const lengths = new Int32Array(2 * CHANGES);
  const parts = [];
  let n = 0;
  const piece = (text) => {
    if (text === undefined) return -1;
    parts.push(text);
    return text.length;
  };
  const change = (kind, node, parent, name, value) => {
    kinds[n] = kind;
    nodes[3 * n] = node;
    nodes[3 * n + 1] = parent;
    lengths[2 * n] = piece(name);
    lengths[2 * n + 1] = piece(value);
    return BigInt(ll.NEW_NODE + n++);
  };
  for (let i = 0; i < ROWS; i++) {
    const row = change(ll.MUTATION_CREATE_ELEMENT, 0n, 0n, undefined, "div");
    change(ll.MUTATION_SET_ATTR, row, 0n, "class", "row");
    change(ll.MUTATION_APPEND, row, body);
    for (let j = 0; j < 4; j++) {
      const span = change(ll.MUTATION_CREATE_ELEMENT, 0n, 0n, undefined, "span");
      change(ll.MUTATION_SET_TEXT, span, 0n, undefined, text(i, j));
      change(ll.MUTATION_APPEND, span, row);
      if (j === 0) change(ll.MUTATION_SET_ATTR, span, 0n, "id", `s${i}`);
    }
  }
  if (n !== CHANGES) throw new Error(`${n} changes, not ${CHANGES}`);
  ll.apply(handle, kinds, nodes, lengths, parts.join(""));
}

function check(app) {
  const rows = app.queryAll(".row").length;
  const spans = app.queryAll(".row > span").length;
  const got = app.query("#s1999")?.text ?? "";
  if (rows !== ROWS || spans !== 4 * ROWS || got !== LAST_TEXT) {
    throw new Error(`not B1's page: ${rows} rows, ${spans} spans, last text ${JSON.stringify(got)}`);
  }
}

function measure(app, label, build) {
  const times = [];
  for (let run = 0; run < WARM_UP + runs; run++) {
    app.loadHtml(PAGE);
    const start = process.hrtime.bigint();
    build(app);
    const took = Number(process.hrtime.bigint() - start) / 1e6;
    check(app);
    if (run >= WARM_UP) times.push(took);
  }
  times.sort((a, b) => a - b);
  const median = times[Math.floor(runs / 2)];
  const p95 = times[Math.ceil((runs * 95) / 100) - 1];
  const runtime = typeof Bun === "undefined" ? "Node" : "Bun";
  console.log(
    `B21 ${runtime.padEnd(4)} ${label.padEnd(9)} median ${median.toFixed(2).padStart(8)} ms  ` +
      `p95 ${p95.toFixed(2).padStart(8)} ms  ${((median * 1e6) / CHANGES).toFixed(0).padStart(6)} ns a change  ` +
      `(${runs} runs)`,
  );
}

const app = new App({ width: 800, height: 600, headless: true, embeddedFonts: true });
try {
  measure(app, "objects", byObjects);
  measure(app, "batch", byBatch);
  measure(app, "lowlevel", byLowlevel);
  measure(app, "apply", byApply);
} finally {
  app.destroy();
}

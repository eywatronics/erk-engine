# Erk for Node.js and Bun

JavaScript and TypeScript bindings for
[Erk](https://github.com/eywatronics/erk-engine), an embedded HTML/CSS UI
engine written in Rust. Your program is the host: it loads a page, changes
the document by node id and handles its events; Erk lays the page out,
paints it in a window (or headless) and reports what the user did. Erk has
no JavaScript engine of its own and never runs a page's `<script>`: the
logic is your program's, in Node.js or Bun.

The package is a Node-API addon in C over Erk's C ABI (`erk.h`), with
TypeScript types. The same build loads in Node.js (22.18 or later) and in
Bun (1.2 or later).

## Example

A window with a button that counts its clicks:

```js
import { App } from "erk-engine";

const page = `
<body style="font-family: sans-serif; margin: 24px">
  <button id="send">Gönder</button>
  <p id="out">Henüz gönderilmedi.</p>
</body>
`;

using app = new App({ width: 360, height: 160, title: "Merhaba Erk" });
app.loadHtml(page);
const out = app.query("#out");
let clicks = 0;
app.query("#send").on("click", () => {
  clicks += 1;
  out.text = `${clicks} kez gönderildi.`;
});
await app.run();
```

`run()` opens the window and turns it from JavaScript's own event loop: a
turn every 14 ms handles what happened and paints, never waiting, and
between turns your timers, promises and I/O run as usual. It resolves when
the window closes, and rejects with what a callback threw (which closes
the window). An idle window costs about a percent of a core
(`bench/run.mjs` measures it, with click latency and timer lateness).

`pump(timeoutMs)` is a single turn, for a loop of your own: it waits at
most `timeoutMs` for something to happen (`null`: until something does),
holding JavaScript's event loop meanwhile, and gives false once the window
has closed.

## Building

The package is not on npm yet. It builds from this directory against
Erk's release archive: `erk.h` and the library (`liberk_ffi.so`,
`liberk_ffi.dylib`, or `erk_ffi.dll` with its import library
`erk_ffi.dll.lib`).

```sh
npm ci --ignore-scripts
node build.mjs /path/to/erk          # build/erk.node, the library beside it
node --test test/*.test.ts           # or: bun test ./test
```

`npm ci` fetches the build's only dependencies: Node-API's headers
(`node-api-headers`, MIT) and TypeScript (Apache-2.0) for the types'
check. `build.mjs` runs one compiler command; set `CC` to choose the
compiler.

- **Windows:** clang (LLVM's, with `llvm-dlltool`) by default; MinGW-w64's
  gcc with `CC=gcc`. An import library for `node.exe` is made from
  `node-api-headers`; Bun loads the same addon.
- **Linux and macOS:** the system's `cc`. The library's directory is built
  into the addon, so it is found when it loads.
- **Linux:** the window needs `libxkbcommon-x11` (Wayland needs nothing
  more).

The addon refuses a library of another ABI (an error with code
`ERR_ERK_ABI`): until 1.0 every minor version of Erk's C ABI may break, so
the binding and the library must be of the same release.

## The API

Two layers, both typed:

- `erk-engine`: `App`, `Element`, `Event`, `Batch`, as close to the DOM as
  Erk's model allows.
- `erk-engine/lowlevel`: `erk.h` function for function (`ll.nodeSetText(app,
  node, text)` is `erk_node_set_text`), its constants without their prefix
  (`EVENT_CLICK`, `KEY_ENTER`, `APP_HEADLESS`), generated from `erk.h`.

```js
const list = app.query("#list");
const item = list.append(app.create("li"));
item.text = "bir";
item.classList.add("new");
item.style.setProperty("color", "teal");
const subscription = item.on("click", (event) => event.target.remove());
subscription.off();
```

- **Elements are ids:** an `Element` holds its app and a node id (a
  `bigint`), nothing more. Two elements of the same node are `equals`.
- **Queries:** `query` gives `null` when nothing matches, as
  `getAttribute` does for a missing attribute.
- **Errors:** a failed call throws an `ErkError` holding the C function,
  its status and the status's name as `code` (`"STALE_NODE"`,
  `"INVALID_ARGUMENT"`). A removed node is an error, never a crash. A
  destroyed app throws with code `ERR_ERK_DESTROYED`.
- **Exceptions in callbacks:** an exception thrown by your callback comes
  out of the call that ran it (a click, a tick, `pump`); in a window it
  closes the window first. Of several, the first comes out.
- **Batches:** `app.batch()` gathers changes (`create`, `setText`,
  `append`, ...) and applies them in one call; the ids `create` gives name
  the new nodes in later changes of the same batch. `transaction(fn)`
  holds the frames until `fn` returns.
- **Headless:** with `headless: true`, `tick` paints a frame on your clock,
  `frame` gives its pixels, and `click`, `press` and `type` send the input
  a user would.
- **Resources:** images, stylesheets and fonts are yours to load: the
  `resource` option gets each `Request`, which you `complete` with its
  bytes, now or later, or `fail`.
- **The end:** `destroy()` (or `using`) ends the app and every
  subscription; their functions are released.

## Licence

MIT or Apache-2.0, at your option.

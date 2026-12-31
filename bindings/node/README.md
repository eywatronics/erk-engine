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

## Installing

On Windows x64 and Linux x64 (glibc 2.28 or later):

```sh
npm install erk-engine        # or: bun add erk-engine
```

`erk-engine` is the JavaScript and its types; the addon and Erk's library
come in a package for your platform (`erk-engine-win32-x64`,
`erk-engine-linux-x64-gnu`), which npm and Bun install with it as an
optional dependency on that platform only. The packages are not on npm
yet: CI builds them (`node tools/pack.mjs`), and their tarballs install
the same way, `npm install ./erk-engine-0.21.0.tgz
./erk-engine-linux-x64-gnu-0.21.0.tgz`. On Linux the window needs
`libxkbcommon-x11` (Wayland needs nothing more).

## Example

A window with a button that counts its clicks (`examples/counter.ts`):

```ts
// A counter with a TypeScript host (M6.5): a button, and a paragraph that
// counts its clicks. The same file runs in Node.js and in Bun.
//
//   node examples/counter.ts
//   bun examples/counter.ts

import { App } from "erk-engine";

const PAGE = `
<body style="font-family: sans-serif; margin: 24px">
  <button id="send">Gönder</button>
  <p id="out">Henüz gönderilmedi.</p>
</body>
`;

/** The page, and the click that counts. */
export function mount(app: App): void {
  app.loadHtml(PAGE);
  const out = app.query("#out");
  const send = app.query("#send");
  if (!out || !send) {
    throw new Error("the page has no #out or #send");
  }
  let clicks = 0;
  send.on("click", () => {
    clicks += 1;
    out.text = `${clicks} kez gönderildi.`;
  });
}

if (import.meta.main) {
  using app = new App({ width: 360, height: 160, title: "Merhaba Erk" });
  mount(app);
  app.enableDevTools(); // F12
  await app.run();
}
```

TypeScript runs as it is: Node.js strips the types, Bun runs it natively.
The examples use `using` and `import.meta.main`, which need Node.js 24.2
or later; the package itself runs on 22.18. `examples/todomvc.ts` is TodoMVC, whose headless frame
is pixel for pixel the Rust example's.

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

## Building from source

The addon builds from this directory against Erk's release archive: `erk.h` and the library (`liberk_ffi.so`,
`liberk_ffi.dylib`, or `erk_ffi.dll` with its import library
`erk_ffi.dll.lib`).

```sh
npm ci --ignore-scripts
node build.mjs /path/to/erk          # build/erk.node, the library beside it
node --test test/*.test.ts           # or: bun test ./test
```

A build in `build/` is loaded before a platform package.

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
- **How a window draws:** on the GPU where there is one; `cpu: true` draws
  it on the CPU, with far less memory (41.5 MB rather than 105.1 for the
  example in Node, 135.3 rather than 208.9 in Bun, measured on Windows),
  and `gl: true` through OpenGL.
- **Resources:** images, stylesheets and fonts are yours to load: the
  `resource` option gets each `Request`, which you `complete` with its
  bytes, now or later, or `fail`.
- **The end:** `destroy()` (or `using`) ends the app and every
  subscription; their functions are released.

## DevTools and hot reload

```js
app.enableDevTools(); // F12 opens and closes DevTools, as in Chrome
```

DevTools comes with the library and stays off until you enable it: then
F12 opens it in a window of its own (with `headless: true`, a headless
app), and the page never gets the key. `enableDevTools(KEY_F1)` binds
another key, `enableDevTools(KEY_OTHER)` none; `toggleDevTools()` opens
and closes it from a button of yours, even inside its callback. Once an
app, not from inside a callback. DevTools listens on no port: it is
reached only from the app's own window.

When your file watcher sees a file of the page change, call
`app.resourceChanged("style.css")`: Erk asks your `resource` function for
it again and applies it in place, a style sheet without losing what was
typed, the focus or the selection. It returns whether the page had asked
for that URL.

## Licence

MIT or Apache-2.0, at your option.

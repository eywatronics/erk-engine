# Erk Engine

```
┌──────────────────────────────────────────────────────┐
│                      ERK ENGINE                      │
│                                                      │
│   HTML/CSS → desktop UI, drawn by Erk itself         │
│   Rust · MIT OR Apache-2.0 · no WebView · no JS core │
└──────────────────────────────────────────────────────┘
```

**Erk** is an embeddable HTML/CSS UI engine for desktop applications, written
in Rust. You design the interface in standard HTML and CSS; your application,
in its own language, owns the logic and drives the document. Erk styles it,
lays it out, paints it and reports what the user did. There is no WebView,
no browser process and no JavaScript engine inside it, ever.

![A page rendered by Erk: a highlighted phrase and an inline-block button](docs/images/example.png)

*Rendered by Erk, not a browser: `cargo run -p erk-renderer --example png`.*

## At a glance

Private memory of the whole process tree, each page in an 800 × 600 window
(`tests/memory-compare/compare.ps1`, Windows 11, Electron 45.4.1, measured
2026-12-09):

| Page | Rendering | Erk | Electron | Erk / Electron |
|---|---|---:|---:|---:|
| `examples/m2-demo.html`, a small UI | CPU | 23.6 MB | 105.8 MB | **22%** |
| `examples/erk-10000.html`, 10,000 cards | CPU | 89.9 MB | 201.3 MB | **45%** |
| `examples/m2-demo.html`, a small UI | GPU (DX12) | 117.0 MB | 137.7 MB | 85% |
| `examples/erk-10000.html`, 10,000 cards | GPU (DX12) | 177.1 MB | 223.5 MB | 79% |

- **Drawn on the CPU, Erk takes less than a quarter of Electron's memory
  on a small page** and less than half on a page of 10,000 cards.
- **Drawn on the GPU, it takes four fifths of Electron's.** Most of that is
  a fixed cost of the DX12 path, the driver's and wgpu's share of the
  process: 87–94 MB more than the CPU path on both pages. Erk lets Windows
  choose the GPU, as Chrome and Electron do: on a laptop with two, the
  power-saving one.
- **The project's bar is half of Electron's memory in the worst case. It
  holds on the CPU and not on the GPU.** A memory diet (M5.13) took the
  10,000-card page from 437 MB of live heap to 57 MB, and its private
  memory from 472 MB to 90 MB on the CPU and from 793 MB to 177 MB on the
  GPU. Bringing the GPU path down is open work.

> **Erk is early.** It renders pages to a window or a PNG; takes pointer,
> wheel, keyboard and IME input; and can be embedded from Rust, C, Python,
> Go, Node.js or Bun. A host
> loads a page, finds nodes, builds and changes the document (one call at a
> time or in batches) and subscribes to events. Rendering is incremental: a
> change restyles, lays out and repaints only what it touches. Text fields
> with selection and the clipboard, checkboxes, radio buttons, buttons,
> `select`, `<details>`, `<dialog>` and popovers work, as do an
> accessibility tree for screen readers and CSS transitions. A TodoMVC with
> its host in Rust runs on it (`cargo run -p erk --example todomvc`). See
> [current limitations](#current-limitations).

## Why Erk?

- **No WebView, no JavaScript engine, ever.** Erk is the renderer: the same
  page draws the same pixels on every machine, and `<script>` in HTML is
  never run. Content cannot execute code. CI fails if a JavaScript engine
  enters the dependency tree.
- **Your language drives the UI.** Rust, C, Python, Go and
  JavaScript/TypeScript (Node.js and Bun), every one of them through the C
  ABI: see [Host languages](#host-languages). JavaScript drives Erk from outside, like any other host
  language. The host addresses the document by opaque node ids and sends
  batched changes; Erk sends back events.
- **A core that cannot reach your system.** The engine core does no file,
  network or process I/O and reads no clock or environment variable.
  Resources and time come from the host. No telemetry, no network. CI
  enforces this.
- **Standard CSS, measured.** A clearly bounded subset of CSS, styled by
  Stylo (Firefox's style engine). What is supported, planned or never
  planned is listed in [docs/css-support.md](docs/css-support.md), every
  supported row names its test, and every reference page is compared with
  Chrome pixel by pixel and box by box.
- **Built on mature Rust components**, with original work where none of
  them reach: html5ever, Stylo, Taffy, Parley and Vello; Erk's own inline
  layout, embedding API, incremental rendering and form controls.
- **Small enough to aim at small machines.** Industrial panels, kiosks and
  boards are short on memory, and a WebView brings a browser's worth of it.
  Erk has not been measured on embedded hardware yet; the numbers above are
  from a desktop.

## What Erk is not

- **Not a browser.** It does not run websites, JavaScript, WebGL, WebRTC
  or `<video>`, and never will run scripts.
- **Not a drop-in Electron or Tauri replacement.** It has its own API, and
  the host writes the logic in Rust or C today; `erk-shell` is a
  development shell, and packaging comes with M8.
- **Not all of CSS.** Floats, tables, multi-column layout and print are
  never planned; see [docs/css-support.md](docs/css-support.md).

## How Erk compares

Each of these is a good tool; they make different trade-offs.

| | Erk | Electron | Tauri | Sciter | Blitz |
|---|---|---|---|---|---|
| Renderer | Its own: Stylo, Taffy, Parley, Vello | Chromium | The operating system's WebView (WebView2, WKWebView, WebKitGTK) | Its own, in C++ | Its own: Stylo, Taffy, Parley, Vello |
| Scripting | None, ever; `<script>` is never run | JavaScript (Node.js and V8) | JavaScript (any web framework) | Built in (JavaScript) | None; driven from Rust (Dioxus) |
| Host languages | Rust, C, Python, Go, JavaScript/TypeScript (Node.js, Bun) | JavaScript | Rust backend, web frontend | C API, many bindings | Rust |
| CSS | Standard, a documented subset | The full web platform | The WebView's full web platform | Standard CSS plus its own extensions | Standard |
| Same pixels on every OS | Yes (embedded fonts, one CPU renderer) | Largely: one Chromium, each OS's fonts and text rendering | No: each WebView renders differently | Own renderer; graphics backend varies by platform | Own renderer |
| Licence | MIT OR Apache-2.0 | MIT | MIT OR Apache-2.0 | Proprietary | MIT OR Apache-2.0 |
| Maturity | Early | Production | Production | Production | Pre-release |

- **Choose Electron or Tauri** to build the UI with the web ecosystem
  (React, Vue, npm).
- **Choose Sciter** if you need a mature embedded HTML engine today.
- **Choose Blitz** to write the UI in Rust with Dioxus.
- **Erk is for** an HTML/CSS interface driven from Rust, C, Python, Go or
  JavaScript/TypeScript, without a WebView or a JavaScript stack:
  installers, launchers, tray and settings panels, internal tools,
  industrial panels. Once it is ready.

Erk shares Blitz's foundation and adapts parts of its code (MIT OR
Apache-2.0); the differences are the embedding contract, the host-driven
API and the I/O-free core.

## Architecture

```
host application (Rust; C, Python, Go, Node.js, Bun)   logic, state, files
        │   ▲
        │   │  node ids, batched mutations, events
        ▼   │
erk (Rust API) ── erk-ffi (C ABI, erk.h) ── bindings/ (Python, Go, Node.js and Bun)
        │
engine core: erk-dom · erk-invalidation · erk-style · erk-renderer   no I/O, no clock
        │
window: winit; vello_cpu + softbuffer, or wgpu + vello_hybrid
```

The document lives on the UI thread; rasterizing runs on its own thread and
receives a plain-data display list. Details: [ARCHITECTURE.md](ARCHITECTURE.md)
and the embedding contract, [p1-contract.md](docs/design/p1-contract.md)
(Turkish).

## Example

A host loads a page, finds a node, subscribes to clicks on it and changes
the page from the callback
([`crates/erk/examples/hello.rs`](crates/erk/examples/hello.rs)):

```rust
use erk::{App, Config, EventKind};

let mut app = App::new(Config { title: "Hello".to_owned(), ..Config::default() })?;
app.load_html(r#"<button id="b">Click</button><p id="label">Not yet.</p>"#);
let button = app.query(None, "#b")?.expect("the page has a button");
let label = app.query(None, "#label")?.expect("the page has a label");
app.on(button, EventKind::Click, move |cx, _event| {
    cx.set_text(label, "Clicked.").unwrap();
})?;
app.run()?;
```

The same from C, through `include/erk.h`
([`examples/c/hello.c`](examples/c/hello.c)):

```c
ErkApp *app;
erk_app_create(&config, &app);
erk_load_html(app, page);
erk_query(app, ERK_NODE_NONE, selector, &button);
erk_on(app, button, ERK_EVENT_CLICK, on_click, user_data, on_destroy, &subscription);
erk_app_run(app);
erk_app_destroy(app);
```

Both examples also run without a window (`App::headless`,
`ERK_APP_HEADLESS`), clicking the button themselves; CI runs them on
Linux, Windows and macOS.

```sh
cargo run -p erk --example hello              # without a window
cargo run -p erk --example hello -- --window  # in a window
cargo run -p erk-shell -- examples/m2-demo.html
```

## Host languages

Every language drives Erk through the C ABI (`include/erk.h` and the
`erk_ffi` shared library); none links Erk's Rust API. Touching a removed
element is an error in the host's own terms (`StaleNodeError`,
`erk.ErrStaleNode`, `ErkError` with `code: "STALE_NODE"`), and the program
goes on.

| Language | Through | Get it | Example |
|---|---|---|---|
| Rust | the `erk` crate | this workspace | [`crates/erk/examples/hello.rs`](crates/erk/examples/hello.rs) |
| C | `erk.h` | `cargo build --release -p erk-ffi` | [`examples/c/hello.c`](examples/c/hello.c) |
| Python 3.11+ | cffi | `erk-engine` wheels for Windows x64 and Linux x86_64 | [`bindings/python`](bindings/python) |
| Go | cgo | `erk.h`, the library and `erk.pc` | [`bindings/go`](bindings/go) |
| Node.js 22.18+ and Bun | a Node-API addon | `erk-engine` npm packages for Windows x64 and Linux x64 | [`bindings/node`](bindings/node) |

DevTools comes with every host and stays off until the host enables it;
then F12 opens it in a window of its own, as in Chrome:

| Host | Open DevTools on F12 |
|---|---|
| Rust | `erk_devtools::enable(&mut app, Options::default())` |
| C | `erk_devtools_enable(app, ERK_KEY_F12)` |
| Python | `app.enable_devtools()` |
| Go | `app.EnableDevTools()` |
| JavaScript | `app.enableDevTools()` |

The wheels and npm packages are built and installed into clean
environments in CI, and kept as CI artifacts; they are not on PyPI or npm
yet.

The bindings' README example, a button and a paragraph in a 360 × 160
window, in each language, three seconds after the window shows
(`tests/hosts/memory.ps1`, Windows 11, medians of five rounds,
2026-12-21), private memory / working set:

| Host | CPU | GPU (DX12) | The runtime alone |
|---|---:|---:|---:|
| C | 10.8 / 30.1 MB | 75.3 / 101.2 MB | |
| Python 3.14 | 22.6 / 43.4 MB | 86.1 / 113.3 MB | 11.9 / 19.3 MB |
| Go 1.26 | 22.2 / 32.0 MB | 85.9 / 98.3 MB | 16.4 / 12.7 MB |
| Node.js 25.9 | 41.5 / 82.9 MB | 105.1 / 152.6 MB | 36.9 / 64.8 MB |
| Bun 1.4.5 | 135.3 / 50.1 MB | 208.9 / 120.9 MB | 81.1 / 26.5 MB |

- **Erk and its binding add 18–24 MB of working set to every runtime.**
  In Python they add 10.7 MB of private memory to the interpreter's
  11.9, about what Erk takes on its own in C (10.8). The other runtimes'
  heaps grow differently once Erk is loaded, so their private memory less
  the runtime's is not Erk's share.
- **Drawing on the GPU costs 64 MB more of private memory** (74 in Bun),
  the DX12 path's fixed share. `cpu=True` in Python, `cpu: true` in
  JavaScript and `erk.AppCPU` in Go draw on the CPU.
- **Bun commits far more memory than it uses**, with Erk or without: its
  private memory is about three times its working set.

Building the 10,000-element page of B1 from the host, 32,000 changes
(B21, `tests/hosts/b21.ps1`, every language in the same session, median
time a change):

| Host | One call at a time | The object layer | One batch |
|---|---:|---:|---:|
| C | 409 ns | | 530 ns |
| Node.js | 632 ns | 713 ns | 656 ns |
| Bun | 732 ns | 796 ns | 497 ns |
| Go | | 856 ns | 829 ns |
| Python | 3,827 ns | 4,505 ns | 6,006 ns |

## Current limitations

Today Erk does **not**:

- decode images other than PNG and JPEG, follow `@import` in a linked
  stylesheet, or load web fonts (`@font-face`) (later);
- draw dotted, dashed or double borders (drawn solid), or inset shadows;
- take a paragraph's direction from CSS `direction`: right-to-left text
  is drawn, but a paragraph's direction comes from its first letter;
- stay within half of Electron's memory: see [At a glance](#at-a-glance).

Never planned: floats, table layout, multi-column, print, `<script>` and
any browser-compatible JavaScript environment. The full list is in
[docs/css-support.md](docs/css-support.md).

## Measurements

Measured, not claimed. Windows 11, Intel i7-10750H, release build, CPU
rendering (`vello_cpu`) at 800 × 600 unless the row says otherwise; frame
times are from the benchmark (`cargo run --release -p erk --example bench`),
every frame checked against a full recompute in the tests:

| What | Result |
|---|---|
| Scrolling a 10,000-card page (B15) | 7.3 ms a frame at p95, within 120 Hz; 709 ms before incremental rendering. On the GPU (GTX 1650) the raster takes 1.5–4.6 ms |
| One text changes among 10,000 elements (B1) | 18.6 ms median a frame; 454 ms at p95 before M5 |
| A text field's caret blinks on a 5000-element page (B17) | 3.8 ms median, 4.7 ms p95: no styling, no layout, only the changed tiles repainted |
| Repaint after a change | only the 32 px tiles that changed: about 2 ms of raster for one changed text |
| DevTools open (`cargo run --release -p erk-devtools --example devtools_bench`) | On Elements it adds nothing measurable to a scrolled frame of the 10,000-card page (B22); on 10,000 elements it opens in 21 ms and its tree scrolls in 14 ms a frame, both at p95 (B23). The Performance panel, which draws every frame's bar, adds 15–25 ms at p95 while it shows. Closed, it takes no memory that can be measured; open, 10–12 MB of private memory on the CPU and 83–87 MB on the GPU, where its window has a device of its own (`tests/hosts/memory.ps1`, 2026-12-31) |
| Memory | See [At a glance](#at-a-glance). Live heap of the 10,000-card page (B16, `cargo run --release -p erk --example memory`): 57 MB, about 1.9 KB an element (437 MB before M5.13), held under a budget in CI |
| Release binary, default profile (Windows) | 16.2 MB (measured at M3; the Linux binary is held under a 42.2 MB budget in CI) |

The [Web Platform Tests](https://web-platform-tests.org/) reftests run in
CI against a recorded baseline: 1,559 of the 3,498 tests Erk runs pass
(44.6 %): 72.1 % of `css/CSS2/normal-flow` (538 of 746), 59.3 % of
`css/css-flexbox` (600 of 1012), 24.4 % of `css/css-text` (364 of 1489) and
22.7 % of `css/css-position` (57 of 251). Most failing tests use something
Erk does not support yet (external stylesheets, web fonts, block-in-inline)
or never will (tables, floats, script). A result that falls needs a written
reason. Fuzz jobs feed the renderer random pages and the API random
sequences of host calls on every change, and check every frame against the
page recomputed from nothing.

Similarity to Chrome 157 on the reference pages: every element box matches
within 1 CSS pixel on all 30 pages, and pixel scores range from 48 % on
text-heavy pages (glyph antialiasing differs) to 100 % on boxes; the scores
are in [expectations.txt](crates/erk-renderer/tests/reference/expectations.txt)
and may only rise unless a written reason says otherwise.

## Roadmap

| Milestone | Scope | Status |
|---|---|---|
| M0 | First pixel | Done |
| M0.5 | The embedding contract | Done |
| M1 | Static UI: inline layout, flexbox, positioning, borders, images, system fonts | Done |
| M2 | Input, hit testing, scrolling, GPU rendering; the counter demo | Done |
| M3 | Rust API and C ABI | Done |
| M4 | Mutable DOM and events, gradients, 2D transforms; TodoMVC | Done |
| M5 | Incremental rendering, forms, IME, accessibility | Done: a key typed into a field on 10,000 elements takes 7 ms at p95 (the target is a 60 Hz frame); focus and form values, text fields with selection, the clipboard and IME, the top layer (`<details>`, `<dialog>`, popovers), checkboxes, radio buttons, buttons and `select`, an accessibility tree, transitions and the memory diet (M5.13) |
| M6 | Bindings: Python, Go, JavaScript/TypeScript (Node.js, Bun) | Done: Python (cffi), Go (cgo), Node.js and Bun (one Node-API addon), all over the C ABI; wheels and npm packages tested from clean installs; each language's memory and B21 in [Host languages](#host-languages) |
| M7 | Developer tools, written with Erk | Done: DevTools on F12 in every host language (Elements, Styles, Computed, Layout, Events, Performance, Console, Resources, Accessibility), with CSS hot reload; tried in all of them with a real mouse and keyboard (`tests/hosts/devtools.ps1`) |
| M8 | Packaging, ABI 1.0 | Planned |
| M9–M12 | Compositor, host GPU surfaces, SVG and media, components | Planned |

Every milestone ends with something demonstrable and an acceptance test; the
project gives no dates. Full roadmap: [roadmap.md](docs/plans/roadmap.md)
(Turkish).

## Design philosophy

- **A rule not enforced by CI does not exist.** Architectural rules (no
  `unsafe` outside named crates, no I/O in the core, no JavaScript engine,
  plain-data messages between threads) are checked by guard scripts, each
  tried against a deliberate violation.
- **Tests, not eyes.** Rendering is checked by golden images and by
  comparison with Chrome; a test must break when what it protects breaks,
  and every new test is tried against a mutation that breaks it.
- **Measure before promising.** Size, memory and frame-time numbers come
  from measurements on a named machine, never from targets.
- **A subset, not a dialect.** Erk leaves out parts of CSS, but what it
  supports behaves as the standard says.

## Building

Requirements:

- A recent stable [Rust toolchain](https://rustup.rs/); the exact version is
  pinned in `rust-toolchain.toml`
- On Windows: the MSVC Build Tools with the C++ workload
- Python 3 (used by Stylo's build script)

```sh
cargo build
cargo test
```

Open a local HTML file in a window, or paint it to a PNG:

```sh
cargo run -p erk-shell -- examples/merhaba.html
cargo run -p erk-shell -- --screenshot out.png examples/merhaba.html
```

The window draws on the GPU (wgpu and vello_hybrid) when the machine can,
and says so on stderr; `--cpu` draws with vello_cpu instead. `--gl` draws
on the GPU through OpenGL rather than the platform's own API (DX12 on
Windows): less memory, slower painting. Screenshots, golden images and the
reference tests always use vello_cpu.

The page's images and style sheets come from its directory, and nothing
outside it. `--watch` shows the page's files as they are saved (hot
reload):

```sh
cargo run -p erk-shell -- --watch examples/merhaba.html
```

A changed style sheet or image keeps the page's state: the text typed in
a field, the focus and the selection stay, and only what the sheet's rules
match is styled again. A changed HTML file loads the page again. The shell
polls the files four times a second from its own loop, with the watcher in
`erk-devtools` (`erk_devtools::watch`), which any host serving files can
use. F12 opens DevTools; `--help` lists the flags.

## Project layout

```
crates/
  erk/           the Rust API: an app, its document, its raster (M3)
  erk-ffi/       the C ABI (include/erk.h), which every other language binds
  erk-shell/     window, event loop, the demo host
  erk-renderer/  the engine (layout, display list) and the raster
  erk-style/     CSS styling with Stylo
  erk-invalidation/ what changed since the last frame, and what it makes dirty
  erk-dom/       arena DOM and HTML parsing
  erk-wpt/       runs the Web Platform Tests reftests against the baseline
bindings/
  python/        the erk-engine package: cffi over erk.h, wheels
  go/            cgo over erk.h
  node/          a Node-API addon for Node.js and Bun, npm packages
examples/c/      the C ABI from C
docs/
  design/        architecture decisions (Turkish)
  plans/         roadmap and milestone plans (Turkish)
  css-support.md what CSS works, is planned, or is not planned
```

## Contributing

Contributions are welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md) and our
[Code of Conduct](CODE_OF_CONDUCT.md) first.

## License

Erk Engine is dual-licensed under either:

* MIT License ([LICENSE-MIT](LICENSE-MIT) or http://opensource.org/licenses/MIT)
* Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or http://www.apache.org/licenses/LICENSE-2.0)

at your option.

The embedded Noto Sans font files in `crates/erk-renderer/assets/fonts` are
licensed under the [SIL Open Font License 1.1](crates/erk-renderer/assets/fonts/OFL.txt).

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.

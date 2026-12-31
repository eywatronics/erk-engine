# Erk for Go

Go bindings for [Erk](https://github.com/eywatronics/erk-engine), an embedded
HTML/CSS UI engine written in Rust. Your Go program is the host: it loads a
page, changes the document by node id and handles its events; Erk lays the
page out, paints it in a window (or headless) and reports what the user did.
There is no JavaScript engine in Erk: the logic is Go.

The package is a thin layer over Erk's C ABI (`erk.h`) built with cgo.

## Example

A window with a button that counts its clicks:

```go
package main

import (
	"fmt"
	"log"

	erk "github.com/eywatronics/erk-engine/bindings/go"
)

const page = `
<body style="font-family: sans-serif; margin: 24px">
  <button id="send">Gönder</button>
  <p id="out">Henüz gönderilmedi.</p>
</body>
`

func mount(app *erk.App) error {
	if err := app.LoadHTML(page); err != nil {
		return err
	}
	out, err := app.Find("#out")
	if err != nil {
		return err
	}
	clicks := 0
	_, err = app.OnClick("#send", func(erk.Event) {
		clicks++
		app.SetText(out, fmt.Sprintf("%d kez gönderildi.", clicks))
	})
	return err
}

func main() {
	app, err := erk.NewApp(erk.Config{Width: 360, Height: 160, Title: "Merhaba Erk"})
	if err != nil {
		log.Fatal(err)
	}
	defer app.Destroy()
	if err := mount(app); err != nil {
		log.Fatal(err)
	}
	if err := app.EnableDevTools(); err != nil { // F12
		log.Fatal(err)
	}
	if err := app.Run(); err != nil {
		log.Fatal(err)
	}
}
```

Run it with `go run ./examples/hello`.

## Installing

The module is source; the engine is a shared library that comes beside it
in Erk's release archive: `erk.h`, the library (`liberk_ffi.so`,
`liberk_ffi.dylib` or `erk_ffi.dll`) and `erk.pc` for pkg-config.

```sh
go get github.com/eywatronics/erk-engine/bindings/go
export PKG_CONFIG_PATH=/path/to/erk
export CGO_CFLAGS="$(pkg-config --cflags erk)" CGO_LDFLAGS="$(pkg-config --libs erk)"
```

Without pkg-config, set `CGO_CFLAGS=-I/path/to/erk` and
`CGO_LDFLAGS=-L/path/to/erk`. On Linux and macOS `erk.pc` builds the
library's directory into the program, so it is found when the program runs.

- **Windows:** cgo needs MinGW-w64's gcc (for example WinLibs, or MSYS2's
  `mingw-w64-x86_64-gcc`). MinGW links `erk_ffi.dll` directly; the DLL
  must be beside the program, or on `PATH`, when it runs.
- **Linux:** the window needs `libxkbcommon-x11` (Wayland needs nothing
  more).

The package refuses a library of another ABI: until 1.0 every minor
version of Erk's C ABI may break, so the binding and the library must be
of the same release.

## The API

Each method of `App` is a function of `erk.h` with Go's types: `string` for
text, `NodeID` and `Subscription` for ids, a return value for an out
parameter and an `error` for a failed call. The constants are `erk.h`'s
without their prefix (`EventClick`, `KeyEnter`, `AppHeadless`).

```go
app, err := erk.NewApp(erk.Config{Width: 800, Height: 600, Title: "Erk"})
err = app.LoadHTML(`<ul id="list"></ul>`)
list, err := app.Find("#list")
item, err := app.CreateElement("li")
err = app.SetText(item, "bir")
err = app.Append(list, item)
sub, err := app.On(item, erk.EventClick, func(event erk.Event) { ... })
err = app.Run()
```

- **Selectors:** `Query` gives `NodeNone` when nothing matches; `Find`,
  `OnClick` and `OnSelector` give an error matching `ErrNotFound`.
- **Errors:** a failed call is an `*erk.Error` holding the C function and
  its status; test it with `errors.Is(err, erk.ErrStaleNode)`. A removed
  node is an error, never a crash.
- **Batches:** `Transaction` holds the frames until its function returns;
  `Apply` applies many changes in one call.
- **Your own loop:** `Run` is Erk's event loop. `Pump(timeout)` is one turn
  of it from yours, returning false once the window has closed.
- **Headless:** with `AppHeadless`, `Tick` paints a frame on your clock,
  `Frame` gives its pixels, and `Click`, `Press`, `Type` and `Input` send
  the input a user would.
- **How a window draws:** on the GPU where there is one; `Flags: AppCPU`
  draws it on the CPU, with far less memory (22.2 MB rather than 85.9 for
  the example, measured on Windows), and `AppGL` through OpenGL.

## DevTools and hot reload

```go
err = app.EnableDevTools() // F12 opens and closes DevTools, as in Chrome
```

DevTools comes with the library and stays off until you enable it: then
F12 opens it in a window of its own (with `AppHeadless`, a headless app),
and the page never gets the key. `DevToolsEnable(erk.KeyF1)` binds
another key, `DevToolsEnable(erk.KeyOther)` none; `DevToolsToggle` opens
and closes it from a button of yours, even inside its callback. Once an
app, not from inside a callback. DevTools listens on no port: it is
reached only from the app's own window.

When your file watcher sees a file of the page change, call
`app.ResourceChanged("style.css")`: Erk asks your `Resource` callback for
it again and applies it in place, a style sheet without losing what was
typed, the focus or the selection. It reports whether the page had asked
for that URL.

## The UI thread

An app belongs to the OS thread that created it. The package locks the main
goroutine to the main thread, so an app made in `main` just works. An app
made in another goroutine needs `runtime.LockOSThread()` first. A call from
any other thread fails with `ErrWrongThread` and does nothing; `app.Post`
is how work done elsewhere comes back, from any goroutine.

## Callbacks

Callbacks run on the UI thread between frames and may change the document.
Erk never holds a Go pointer: it holds a `cgo.Handle`, deleted when the
subscription ends (`Off`, its node removed, the document replaced, the app
destroyed). A callback's panic does not cross into C: it comes out of the
call that ran the callback (`Tick`, `Pump`, `Run`, `Input`), and inside
`Run` it closes the window first.

## Licence

MIT or Apache-2.0, as Erk.

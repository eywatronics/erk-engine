# Erk for Python

Erk is an embedded HTML/CSS UI engine written in Rust. Your Python program
is the host: it loads a page, finds its elements and changes them, and Erk
draws the page and tells it about clicks and keys. The page runs no script,
ever; the logic is yours, in Python.

The package is `erk-engine` (the name `erk` is taken on PyPI); you import
`erk`. It calls Erk's C ABI (`erk.h`) through cffi, with the library built
for your platform inside the wheel: installing needs no compiler and no
Rust.

```
pip install erk-engine
```

Python 3.11 or newer, on Windows (x64) or Linux (x86_64, glibc 2.28 or
newer). On Linux a window needs libxkbcommon-x11, which desktop
distributions have (`apt install libxkbcommon-x11-0` on a bare system).

## A window and a button

```python
import erk

PAGE = """
<body style="font-family: sans-serif; margin: 24px">
  <button id="send">Gönder</button>
  <p id="out">Henüz gönderilmedi.</p>
</body>
"""


def mount(app):
    app.load_html(PAGE)
    out = app.query("#out")
    clicks = 0

    def sent(event):
        nonlocal clicks
        clicks += 1
        out.text = f"{clicks} kez gönderildi."

    app.query("#send").on("click", sent)


if __name__ == "__main__":
    with erk.App(width=360, height=160, title="Merhaba Erk") as app:
        mount(app)
        app.enable_devtools()  # F12
        app.run()
```

`app.query` finds an element by a CSS selector; `on` subscribes to its
events; setting `text` changes the page, and the next frame shows it.
`app.run()` keeps the window open until it is closed, or until Ctrl+C.

## What there is

- `erk.App(width, height, title=...)`: the app, and its window. `run()`,
  or `pump(timeout)` a turn at a time from your own loop; `close()`;
  `post(fn)` from another thread. `headless=True` for no window: `tick()`,
  `frame()`, and `click`, `type` and `press` for input. A window draws on
  the GPU where there is one; `cpu=True` draws it on the CPU, with far
  less memory (22.6 MB rather than 86.1 for the example above, measured
  on Windows), and `gl=True` through OpenGL.
- `app.query(selector)`, `app.query_all(selector)`, `app.create(tag)`,
  `app.root`; `with app.transaction():` shows a group of changes at once.
- `erk.Element`: `text`, `value`, `checked`, `attrs` (a dictionary),
  `classes` (a set), `style` (a dictionary of inline properties),
  `append`, `insert_before`, `remove`, `query`, `parent`, `children`,
  `box`, `focus`, and `on(event, fn)`.
- An error is an `erk.ErkError`, of the class its status names: touching
  a removed element raises `erk.StaleNodeError`, and your program goes on.
  An exception in your event function comes out of `run()` (or the call
  that ran it).
- `erk.lowlevel` is `erk.h` one function at a time, for what the layer
  above leaves out.

## DevTools and hot reload

```python
app.enable_devtools()  # F12 opens and closes DevTools, as in Chrome
```

DevTools comes with the library and stays off until you enable it: then
F12 opens it in a window of its own (with `headless=True`, a headless
app), and the page never gets the key. `enable_devtools(erk.KEY_F1)`
binds another key, `enable_devtools(erk.KEY_OTHER)` none;
`app.toggle_devtools()` opens and closes it from a button of yours, even
inside its event function. Once an app, not from inside an event
function. DevTools listens on no port: it is reached only from the
app's own window.

When your file watcher sees a file of the page change, call
`app.resource_changed("style.css")`: Erk asks your `resource` function
for it again and applies it in place, a style sheet without losing what
was typed, the focus or the selection. It returns whether the page had
asked for that URL.

`examples/todomvc.py` is TodoMVC with a Python host.

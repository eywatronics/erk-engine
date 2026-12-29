"""Erk, an embedded HTML/CSS UI engine, from Python, over its C ABI.

Python is the host: it loads a page, finds its elements and changes them,
and Erk draws the page and reports its events. There is no script in the
page and never will be.

    import erk

    with erk.App(width=320, height=160, title="Merhaba") as app:
        app.load_html('<button id="send">Gönder</button><p id="out"></p>')
        out = app.query("#out")
        app.query("#send").on("click", lambda event: setattr(out, "text", "Gönderildi"))
        app.run()

`App` and `Element` are built on `erk.lowlevel`, erk.h one function at a
time (M6.1), which stays there for anything this layer leaves out. An
element is a node id and its app, nothing more: two elements with the same
id are equal, and the page holds no Python object (M6 plan, decision 8).
A status other than OK is raised as the `ErkError` subclass of its name;
touching a removed element raises `StaleNodeError`, and the process goes on.
"""

from __future__ import annotations

import contextlib
from collections.abc import Callable, Iterator, MutableMapping
from typing import NamedTuple

from . import lowlevel as _ll
from .lowlevel import (
    ABI_VERSION,
    AbiMismatchError,
    BufferTooSmallError,
    ErkError,
    Frame,
    InvalidArgumentError,
    NotFoundError,
    PanicError,
    PlatformError,
    PoisonedError,
    ReentrantError,
    StaleNodeError,
    WrongThreadError,
)

__all__ = [
    "ABI_VERSION",
    "AbiMismatchError",
    "App",
    "Box",
    "BufferTooSmallError",
    "Element",
    "ErkError",
    "Event",
    "EVENTS",
    "Frame",
    "InvalidArgumentError",
    "NotFoundError",
    "PanicError",
    "PlatformError",
    "PoisonedError",
    "ReentrantError",
    "Request",
    "StaleNodeError",
    "Subscription",
    "WrongThreadError",
]

# erk.h's key and modifier constants, for `App.press` and `Event.key`:
# `erk.KEY_ENTER`, `erk.MOD_CONTROL`.
for _name in dir(_ll):
    if _name.startswith(("KEY_", "MOD_")) and isinstance(getattr(_ll, _name), int):
        globals()[_name] = getattr(_ll, _name)
        __all__.append(_name)
del _name

# Event names as DOM spells them, and erk.h's kinds.
EVENTS: dict[str, int] = {
    "click": _ll.EVENT_CLICK,
    "input": _ll.EVENT_INPUT,
    "change": _ll.EVENT_CHANGE,
    "submit": _ll.EVENT_SUBMIT,
    "keydown": _ll.EVENT_KEY_DOWN,
    "keyup": _ll.EVENT_KEY_UP,
    "focus": _ll.EVENT_FOCUS,
    "blur": _ll.EVENT_BLUR,
    "toggle": _ll.EVENT_TOGGLE,
    "beforetoggle": _ll.EVENT_BEFORETOGGLE,
    "cancel": _ll.EVENT_CANCEL,
    "close": _ll.EVENT_CLOSE,
    "command": _ll.EVENT_COMMAND,
}
_EVENT_NAMES = {kind: name for name, kind in EVENTS.items()}

# How long a turn of `App.run` waits at most: Python handles signals between
# turns, so this is how late Ctrl+C can be (M6 plan, decision 6).
TURN = 0.1


class Box(NamedTuple):
    """An element's border box in CSS pixels, from the last frame."""

    x: float
    y: float
    width: float
    height: float


class App:
    """An Erk app on this thread, which becomes its UI thread.

    With `headless=True` there is no window: `tick` paints frames that
    `frame` returns and `click`, `type` and `press` send input, for tests
    and pictures. `embedded_fonts=True` uses only Erk's own fonts, so that a
    frame is the same on every machine. A window draws on the GPU where
    there is one: `cpu=True` draws it on the CPU instead, which takes far
    less memory, and `gl=True` uses OpenGL rather than the platform's own
    graphics API (on Windows DX12); `cpu` wins. `resource(request)` is asked for
    each image, stylesheet and font the page names and answers with
    `request.complete(...)` or `request.fail()`, now or from another thread;
    `log(level, message)` gets Erk's messages from `log_level` up.

    `destroy` ends the app; leaving a `with` block does too.
    """

    def __init__(
        self,
        width: int = 800,
        height: int = 600,
        *,
        title: str = "",
        scale: float = 0.0,
        headless: bool = False,
        embedded_fonts: bool = False,
        cpu: bool = False,
        gl: bool = False,
        resource: Callable[[Request], object] | None = None,
        log: Callable[[int, str], object] | None = None,
        log_level: int = 0,
    ):
        flags = (
            (_ll.APP_HEADLESS if headless else 0)
            | (_ll.APP_EMBEDDED_FONTS if embedded_fonts else 0)
            | (_ll.APP_CPU if cpu else 0)
            | (_ll.APP_GL if gl else 0)
        )
        answer = None
        if resource is not None:

            def answer(_app, request, kind, url):
                resource(Request(self, request, kind, url))

        self._handle = _ll.app_create(
            width,
            height,
            title=title,
            scale=scale,
            flags=flags,
            resource=answer,
            log=log,
            log_level=log_level,
        )

    # The app's life.

    @property
    def handle(self):
        """The `ErkApp *` for `erk.lowlevel`; ValueError once destroyed."""
        if self._handle is None:
            raise ValueError("the app is destroyed")
        return self._handle

    def destroy(self) -> None:
        """End the app: every subscription ends, every element goes stale.
        A second call does nothing."""
        if self._handle is not None:
            _ll.app_destroy(self._handle)
            self._handle = None

    def __enter__(self) -> App:
        return self

    def __exit__(self, *_exc) -> None:
        self.destroy()

    # The window.

    def run(self) -> None:
        """Open the window and run until it closes. Ctrl+C closes it too.

        The window is pumped from Python, a turn at most `TURN` seconds
        long, so Python's signals and other threads' posted work get their
        turn while the window is open. An exception a callback raised comes
        out of here.
        """
        try:
            while self.pump(TURN):
                pass
        except KeyboardInterrupt:
            self.close()
            while self.pump(TURN):
                pass

    def pump(self, timeout: float | None = 0.0) -> bool:
        """A turn of the window from your own loop, waiting at most
        `timeout` seconds for something to happen (None: no limit); False
        once the window has closed. The first turn opens it."""
        return _ll.app_pump(self.handle, timeout)

    def close(self) -> None:
        """Close the window at the end of this turn; from a callback too."""
        _ll.app_close(self.handle)

    def post(self, function: Callable[[], object]) -> None:
        """Run `function()` on the UI thread before the next frame. The one
        call any thread may make; how work done elsewhere gets back."""
        _ll.app_post(self.handle, lambda _app: function())

    # DevTools and hot reload.

    def enable_devtools(self, key: int = _ll.KEY_F12) -> None:
        """Bind Erk's DevTools to the app: `key` (F12, as in Chrome) opens
        and closes it in a window of its own and never reaches the page;
        `KEY_OTHER` binds no key, for `toggle_devtools` alone. Once per
        app, not from a callback."""
        _ll.devtools_enable(self.handle, key)

    def toggle_devtools(self) -> None:
        """Open DevTools if it is closed, close it if it is open. From a
        callback too (a button of your own), at the end of the turn."""
        _ll.devtools_toggle(self.handle)

    def resource_changed(self, url: str) -> bool:
        """Resource `url`'s content changed (your file watcher saw it): Erk
        asks `resource` for it again and applies it in place, a style
        sheet without losing the page's state. Whether the page had asked
        for `url`; any other URL is ignored."""
        return _ll.resource_changed(self.handle, url)

    # Headless.

    def tick(self, now_ns: int = 0) -> None:
        """A turn of a headless app at `now_ns` on your clock: what arrived
        is handled and a frame painted if anything that shows changed."""
        _ll.app_tick(self.handle, now_ns)

    def next_tick(self) -> int | None:
        """When the page next changes by itself (a caret's blink, a
        transition's frame) on `tick`'s clock; None while nothing moves."""
        try:
            return _ll.app_next_tick(self.handle)
        except NotFoundError:
            return None

    def frame(self) -> Frame:
        """A headless app's last frame: premultiplied RGBA8, row by row."""
        return _ll.app_frame(self.handle)

    def click(self, x: float, y: float) -> None:
        """A primary button's press and release at (x, y), in CSS pixels."""
        for kind in (_ll.INPUT_POINTER_DOWN, _ll.INPUT_POINTER_UP):
            _ll.app_input(self.handle, kind, x=x, y=y, button=_ll.BUTTON_PRIMARY)

    def press(self, key: int, text: str = "", modifiers: int = 0) -> None:
        """A key's press and release (`erk.KEY_*`); `text` for
        `KEY_CHARACTER`."""
        for kind in (_ll.INPUT_KEY_DOWN, _ll.INPUT_KEY_UP):
            _ll.app_input(self.handle, kind, key=key, text=text, modifiers=modifiers)

    def type(self, text: str) -> None:
        """`text` typed a key at a time, as `press` sends them."""
        for character in text:
            if character == " ":
                self.press(_ll.KEY_SPACE, " ")
            else:
                self.press(_ll.KEY_CHARACTER, character)

    # The document.

    def load_html(self, html: str) -> None:
        """Replace the document with `html`; every element goes stale."""
        _ll.load_html(self.handle, html)

    @property
    def root(self) -> Element:
        """The document itself, whose child is the `html` element."""
        return Element(self, _ll.document_root(self.handle))

    def query(self, selector: str) -> Element | None:
        """The first element matching `selector`, or None."""
        return self._element(_ll.query(self.handle, _ll.NODE_NONE, selector))

    def query_all(self, selector: str) -> list[Element]:
        """Every element matching `selector`, in document order."""
        return [Element(self, node) for node in _ll.query_all(self.handle, _ll.NODE_NONE, selector)]

    def create(self, tag: str) -> Element:
        """A new element, outside the document until appended."""
        return Element(self, _ll.node_create(self.handle, tag))

    def create_text(self, text: str) -> Element:
        """A new text node, outside the document until appended."""
        return Element(self, _ll.text_create(self.handle, text))

    @contextlib.contextmanager
    def transaction(self) -> Iterator[None]:
        """No frame shows the document until the block ends: a group of
        changes appears at once. Nests. There is no rollback: an exception
        ends the block, and what was changed before it stays."""
        _ll.transaction_begin(self.handle)
        try:
            yield
        finally:
            _ll.transaction_commit(self.handle)

    def _element(self, node: int) -> Element | None:
        return None if node == _ll.NODE_NONE else Element(self, node)


class Request(NamedTuple):
    """A resource the page asked for: answer it once, now or later, from
    any thread."""

    app: App
    id: int
    kind: int
    url: str

    def complete(self, data: bytes, mime: str = "") -> None:
        """The resource's bytes, and their MIME type if known."""
        _ll.resource_complete(self.app.handle, self.id, _ll.OK, mime, data)

    def fail(self, status: int = _ll.ERR_NOT_FOUND) -> None:
        """No resource: the page draws without it."""
        _ll.resource_complete(self.app.handle, self.id, status)


class Element:
    """A node of an app's document: an id and the app, nothing more.

    Reading or changing it after it was removed raises `StaleNodeError`.
    """

    __slots__ = ("app", "node")

    def __init__(self, app: App, node: int):
        self.app = app
        self.node = node

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, Element):
            return NotImplemented
        return self.app is other.app and self.node == other.node

    def __hash__(self) -> int:
        return hash((id(self.app), self.node))

    def __repr__(self) -> str:
        return f"<erk.Element {self.node}>"

    # What it is.

    @property
    def tag(self) -> str:
        """The element's tag, lower case; empty for other nodes."""
        try:
            return _ll.node_tag(self.app.handle, self.node)
        except NotFoundError:
            return ""

    @property
    def kind(self) -> int:
        """`erk.lowlevel.NODE_ELEMENT`, `NODE_TEXT`, ..."""
        return _ll.node_kind(self.app.handle, self.node)

    @property
    def parent(self) -> Element | None:
        return self.app._element(_ll.node_parent(self.app.handle, self.node))

    @property
    def children(self) -> list[Element]:
        handle = self.app.handle
        return [
            Element(self.app, _ll.node_child_at(handle, self.node, index))
            for index in range(_ll.node_child_count(handle, self.node))
        ]

    @property
    def box(self) -> Box:
        """Its border box in the last frame; NotFoundError if not shown."""
        found = _ll.node_box(self.app.handle, self.node)
        return Box(found.x, found.y, found.width, found.height)

    # What it holds.

    @property
    def text(self) -> str:
        """Its text, as DOM's `textContent`; setting it replaces its
        children with that text."""
        return _ll.node_text(self.app.handle, self.node)

    @text.setter
    def text(self, value: str) -> None:
        _ll.node_set_text(self.app.handle, self.node, value)

    @property
    def value(self) -> str:
        """A form control's value, as DOM's `value`."""
        return _ll.node_value(self.app.handle, self.node)

    @value.setter
    def value(self, value: str) -> None:
        _ll.node_set_value(self.app.handle, self.node, value)

    @property
    def checked(self) -> bool:
        """A checkbox's or radio button's state."""
        return _ll.node_checked(self.app.handle, self.node)

    @checked.setter
    def checked(self, value: bool) -> None:
        _ll.node_set_checked(self.app.handle, self.node, value)

    @property
    def attrs(self) -> Attributes:
        """Its attributes, as a dictionary: `el.attrs["href"] = "#top"`."""
        return Attributes(self)

    @property
    def classes(self) -> Classes:
        """Its classes, as a set: `el.classes.add("done")`."""
        return Classes(self)

    @property
    def style(self) -> Style:
        """Its inline style's properties: `el.style["color"] = "red"`."""
        return Style(self)

    # The tree.

    def query(self, selector: str) -> Element | None:
        """The first element inside this one matching `selector`, or None."""
        return self.app._element(_ll.query(self.app.handle, self.node, selector))

    def query_all(self, selector: str) -> list[Element]:
        return [
            Element(self.app, node)
            for node in _ll.query_all(self.app.handle, self.node, selector)
        ]

    def append(self, child: Element) -> Element:
        """Put `child` last in this element; returns it."""
        _ll.node_append(self.app.handle, self.node, child.node)
        return child

    def insert_before(self, child: Element, before: Element | None) -> Element:
        """Put `child` in this element before `before` (None: last)."""
        _ll.node_insert_before(
            self.app.handle, self.node, child.node, _ll.NODE_NONE if before is None else before.node
        )
        return child

    def remove(self) -> None:
        """Take it out of the document with everything in it: they go
        stale and their subscriptions end."""
        _ll.node_remove(self.app.handle, self.node)

    def focus(self) -> None:
        _ll.node_focus(self.app.handle, self.node)

    # Events.

    def on(
        self, event: str, function: Callable[[Event], object], *, capture: bool = False
    ) -> Subscription:
        """Call `function(event)` when `event` ("click", "input", ...)
        reaches this element: at its target and bubbling up, or with
        `capture=True` on the way down. Ends with `off`, or when the
        element is removed."""
        try:
            kind = EVENTS[event]
        except KeyError:
            raise ValueError(f"no event {event!r}; Erk has {', '.join(EVENTS)}") from None
        app = self.app

        def deliver(_handle, raw: _ll.Event) -> None:
            function(Event(app, raw))

        subscribe = _ll.on_capture if capture else _ll.on
        return Subscription(app, subscribe(app.handle, self.node, kind, deliver))


class Subscription(NamedTuple):
    app: App
    id: int

    def off(self) -> None:
        """End it: its function is not called again."""
        _ll.off(self.app.handle, self.id)


class Event:
    """An event, as its subscription's function gets it. `prevent_default`
    and `stop_propagation` work while the function runs."""

    __slots__ = ("app", "_raw")

    def __init__(self, app: App, raw: _ll.Event):
        self.app = app
        self._raw = raw

    def __repr__(self) -> str:
        return f"<erk.Event {self.type} at {self.target!r}>"

    @property
    def type(self) -> str:
        """Its name: "click", "keydown", ..."""
        return _EVENT_NAMES.get(self._raw.kind, str(self._raw.kind))

    @property
    def target(self) -> Element:
        """Where it happened."""
        return Element(self.app, self._raw.target)

    @property
    def current_target(self) -> Element:
        """Whose subscription this is."""
        return Element(self.app, self._raw.current_target)

    @property
    def phase(self) -> int:
        return self._raw.phase

    @property
    def x(self) -> float:
        return self._raw.x

    @property
    def y(self) -> float:
        return self._raw.y

    @property
    def key(self) -> int:
        """A key event's key (`erk.KEY_*`)."""
        return self._raw.key

    @property
    def text(self) -> str:
        """A key event's text (`KEY_CHARACTER`), or what an input event typed."""
        return self._raw.text

    @property
    def modifiers(self) -> int:
        """`erk.MOD_*` bits."""
        return self._raw.modifiers

    @property
    def command(self) -> str:
        """A command event's command."""
        return self._raw.command

    @property
    def source(self) -> Element | None:
        """A command event's button."""
        return self.app._element(self._raw.source)

    def prevent_default(self) -> None:
        _ll.event_prevent_default(self.app.handle)

    def stop_propagation(self) -> None:
        _ll.event_stop_propagation(self.app.handle)


class Attributes(MutableMapping):
    """An element's attributes as a dictionary of strings."""

    __slots__ = ("_element",)

    def __init__(self, element: Element):
        self._element = element

    def __getitem__(self, name: str) -> str:
        element = self._element
        try:
            return _ll.node_attr(element.app.handle, element.node, name)
        except NotFoundError:
            raise KeyError(name) from None

    def __setitem__(self, name: str, value: str) -> None:
        element = self._element
        _ll.node_set_attr(element.app.handle, element.node, name, value)

    def __delitem__(self, name: str) -> None:
        element = self._element
        try:
            _ll.node_remove_attr(element.app.handle, element.node, name)
        except NotFoundError:
            raise KeyError(name) from None

    def __iter__(self) -> Iterator[str]:
        element = self._element
        handle = element.app.handle
        names = [
            _ll.node_attribute_at(handle, element.node, index)[0]
            for index in range(_ll.node_attribute_count(handle, element.node))
        ]
        return iter(names)

    def __len__(self) -> int:
        return _ll.node_attribute_count(self._element.app.handle, self._element.node)

    def __repr__(self) -> str:
        return f"<erk.Attributes {dict(self)!r}>"


class Classes:
    """An element's classes as a set, as DOM's `classList`."""

    __slots__ = ("_element",)

    def __init__(self, element: Element):
        self._element = element

    def __contains__(self, name: str) -> bool:
        element = self._element
        return _ll.node_has_class(element.app.handle, element.node, name)

    def add(self, name: str) -> None:
        element = self._element
        _ll.node_add_class(element.app.handle, element.node, name)

    def discard(self, name: str) -> None:
        """Take `name` out; nothing happens if it was not there."""
        element = self._element
        _ll.node_remove_class(element.app.handle, element.node, name)

    def toggle(self, name: str, on: bool | None = None) -> bool:
        """Add `name` if absent and take it out if present, or, with `on`,
        make it so; whether it is there after."""
        if on is None:
            on = name not in self
        (self.add if on else self.discard)(name)
        return on

    def __iter__(self) -> Iterator[str]:
        try:
            names = self._element.attrs["class"].split()
        except KeyError:
            return iter(())
        return iter(dict.fromkeys(names))

    def __len__(self) -> int:
        return sum(1 for _ in self)

    def __repr__(self) -> str:
        return f"<erk.Classes {list(self)!r}>"


class Style(MutableMapping):
    """An element's inline style properties, as a dictionary of strings."""

    __slots__ = ("_element",)

    def __init__(self, element: Element):
        self._element = element

    def __getitem__(self, name: str) -> str:
        element = self._element
        try:
            return _ll.node_style_property(element.app.handle, element.node, name)
        except NotFoundError:
            raise KeyError(name) from None

    def __setitem__(self, name: str, value: str) -> None:
        """InvalidArgumentError for a property Erk does not know or a value
        it does not take; nothing changes then."""
        element = self._element
        _ll.node_set_style_property(element.app.handle, element.node, name, value)

    def __delitem__(self, name: str) -> None:
        element = self._element
        if name not in self:
            raise KeyError(name)
        _ll.node_remove_style_property(element.app.handle, element.node, name)

    def __iter__(self) -> Iterator[str]:
        try:
            declarations = self._element.attrs["style"]
        except KeyError:
            return iter(())
        names = (part.split(":", 1)[0].strip() for part in declarations.split(";"))
        return iter(dict.fromkeys(name for name in names if name))

    def __len__(self) -> int:
        return sum(1 for _ in self)

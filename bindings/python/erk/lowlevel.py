"""Erk's C ABI from Python, one function for each of erk.h's (M6.1).

Each function is the C function of the same name without its `erk_`
prefix, with Python's types: `str` (or UTF-8 bytes) for `ErkStr`, `int`
for node ids and subscriptions, a return value for an out parameter. A
status other than `ERK_OK` is raised as the `ErkError` subclass of its
name (`StaleNodeError`, `WrongThreadError`, ...). The constants are
erk.h's, without their `ERK_` prefix (`EVENT_CLICK`, `APP_HEADLESS`).

Callbacks are Python callables. The C side never holds one: it holds a
key into this module's table, and the destroy Erk calls once per
subscription takes it out (decision 8). An exception a callback raises
does not cross into C: it is kept, the event still goes to the other
subscriptions, and the call into Erk that ran the callback raises it when
it returns (`app_tick`, `app_pump`, `app_run`, `app_input`, ...), as
Rust's resume_unwind does with a panic (decision 7).

The object layer (`App`, `Element`) is built on this one in M6.2.
"""

from __future__ import annotations

import itertools
import os
import sys
import threading
from dataclasses import dataclass
from pathlib import Path
from typing import Callable, NamedTuple, Sequence, Union

from ._erk_cffi import ffi

# The ABI this module was written for: `(major << 16) | minor`. Until 1.0
# every minor version may break (p1-contract §9), so the library's must be
# exactly this (decision 9).
ABI_VERSION = (0 << 16) | 22

Text = Union[str, bytes, bytearray, memoryview]

_LIBRARY_NAMES = {"win32": "erk_ffi.dll", "darwin": "liberk_ffi.dylib"}

# The package's own library, by its full path: never one found on a search
# path, which another copy of Erk, or anything named like it, could win.
LIBRARY = str(Path(__file__).resolve().with_name(_LIBRARY_NAMES.get(sys.platform, "liberk_ffi.so")))


class AbiMismatchError(ImportError):
    """The library, or the header it was described with, is of another ABI."""


def _version(abi: int) -> str:
    return f"{abi >> 16}.{abi & 0xFFFF}"


def _check_abi(library, header_version: int) -> None:
    """Refuse a header or a library of another ABI before any other call."""
    if header_version != ABI_VERSION:
        raise AbiMismatchError(
            f"erk.h is ABI {_version(header_version)}, this binding ABI {_version(ABI_VERSION)}"
        )
    found = library.erk_abi_version()
    if found != ABI_VERSION:
        raise AbiMismatchError(
            f"{LIBRARY} is ABI {_version(found)}, this binding ABI {_version(ABI_VERSION)}"
        )


# GetModuleHandleExW's flag that keeps a module loaded until the process
# ends, whatever FreeLibrary is called after.
_GET_MODULE_HANDLE_EX_FLAG_PIN = 0x1


def _pin_windows(path: str) -> None:
    import ctypes
    from ctypes import wintypes

    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    get = kernel32.GetModuleHandleExW
    get.argtypes = (wintypes.DWORD, wintypes.LPCWSTR, ctypes.POINTER(wintypes.HMODULE))
    get.restype = wintypes.BOOL
    module = wintypes.HMODULE()
    if not get(_GET_MODULE_HANDLE_EX_FLAG_PIN, path, ctypes.byref(module)):
        raise ctypes.WinError(ctypes.get_last_error())


def _load():
    # The library stays loaded until the process ends. cffi unloads it when
    # its object is collected, at the interpreter's exit at the latest, and
    # Erk's threads (Stylo's pool, the raster thread) outlive the app: the
    # library unloaded under them crashed the process at exit (M6.2).
    if sys.platform == "win32":
        library = ffi.dlopen(LIBRARY)
        _pin_windows(LIBRARY)
    else:
        library = ffi.dlopen(LIBRARY, os.RTLD_NOW | os.RTLD_NODELETE)
    _check_abi(library, library.ERK_ABI_VERSION)
    return library


lib = _load()

# Each C function's name, for the errors of the helpers that take the
# function (in ABI mode cffi's functions carry no name).
_FUNCTION_NAMES = {getattr(lib, name): name for name in dir(lib) if name.startswith("erk_")}

# erk.h's constants, without their prefix: EVENT_CLICK, ERR_STALE_NODE.
for _name in dir(lib):
    if _name.startswith("ERK_"):
        globals()[_name[len("ERK_"):]] = getattr(lib, _name)
del _name


# Errors.


class ErkError(Exception):
    """A status other than `ERK_OK`: `status` is the code, `function` the C call."""

    def __init__(self, status: int, function: str):
        self.status = status
        self.function = function
        super().__init__(f"{function}: {_STATUS_NAMES.get(status, 'unknown status')} ({status})")


class InvalidArgumentError(ErkError):
    """A null pointer, bad UTF-8, a value out of range."""


class StaleNodeError(ErkError):
    """The node was removed, belongs to a replaced document or to another app."""


class WrongThreadError(ErkError):
    """Called from a thread other than the app's UI thread; nothing was done."""


class BufferTooSmallError(ErkError):
    """The caller's buffer was too small (the binding sizes its own)."""


class NotFoundError(ErkError):
    """No such thing: no attribute, no frame yet, no subscription."""


class ReentrantError(ErkError):
    """Not allowed inside a callback."""


class PanicError(ErkError):
    """The call panicked; the app is now poisoned."""


class PoisonedError(ErkError):
    """An earlier call panicked; only app_destroy works."""


class PlatformError(ErkError):
    """The platform could not make the window or run its event loop."""


_STATUS_CLASSES = {
    lib.ERK_ERR_INVALID_ARGUMENT: InvalidArgumentError,
    lib.ERK_ERR_STALE_NODE: StaleNodeError,
    lib.ERK_ERR_WRONG_THREAD: WrongThreadError,
    lib.ERK_ERR_BUFFER_TOO_SMALL: BufferTooSmallError,
    lib.ERK_ERR_NOT_FOUND: NotFoundError,
    lib.ERK_ERR_REENTRANT: ReentrantError,
    lib.ERK_ERR_PANIC: PanicError,
    lib.ERK_ERR_POISONED: PoisonedError,
    lib.ERK_ERR_PLATFORM: PlatformError,
}
_STATUS_NAMES = {
    getattr(lib, name): name[len("ERK_ERR_"):]
    for name in dir(lib)
    if name.startswith("ERK_ERR_")
}


def error(status: int, function: str) -> ErkError:
    """The exception for `status`: its own class, or ErkError for one unknown."""
    return _STATUS_CLASSES.get(status, ErkError)(status, function)


# Exceptions raised by callbacks, kept until the call that ran them returns
# on this thread (the app's UI thread, where its callbacks run).
_raised = threading.local()


def _keep(exception: BaseException) -> None:
    pending = getattr(_raised, "pending", None)
    if pending is None:
        pending = _raised.pending = []
    pending.append(exception)


def _raise_kept() -> None:
    pending = getattr(_raised, "pending", None)
    if not pending:
        return
    first, rest = pending[0], len(pending) - 1
    pending.clear()
    if rest:
        first.add_note(f"{rest} more exception(s) raised by callbacks in the same call were dropped")
    raise first


def _check(status: int, function: str) -> None:
    _raise_kept()
    if status != lib.ERK_OK:
        raise error(status, function)


# Strings.


class _In:
    """Text going in as an ErkStr: UTF-8, alive as long as this object."""

    __slots__ = ("data", "pointer")

    def __init__(self, text: Text):
        data = text.encode("utf-8") if isinstance(text, str) else bytes(text)
        self.data = ffi.new("char[]", data) if data else ffi.NULL
        self.pointer = ffi.new("ErkStr *", (self.data, len(data)))

    @property
    def value(self):
        return self.pointer[0]


def _lent(text) -> str:
    """An ErkStr Erk lends, copied out."""
    if text.len == 0:
        return ""
    return ffi.unpack(text.ptr, text.len).decode("utf-8")


def _taken(text) -> str:
    """An ErkString Erk gives, copied out and given back."""
    try:
        return "" if text.len == 0 else ffi.unpack(text.ptr, text.len).decode("utf-8")
    finally:
        lib.erk_string_free(text)


def _read(call, *args) -> str:
    """Text Erk writes into a buffer: whole or not at all, `*len` the size it needs."""
    length = ffi.new("size_t *")
    capacity = 256
    while True:
        buffer = ffi.new("char[]", capacity)
        status = call(*args, buffer, capacity, length)
        if status == lib.ERK_ERR_BUFFER_TOO_SMALL and length[0] > capacity:
            capacity = length[0]
            continue
        _check(status, _FUNCTION_NAMES[call])
        return ffi.unpack(buffer, length[0]).decode("utf-8")


def _sized(ctype: str):
    out = ffi.new(ctype + " *")
    out.struct_size = ffi.sizeof(ctype)
    return out


# The callback table (decision 8). Keys go to C as user_data; a destroy
# takes its key out. Each entry is the callable and what C needs kept alive
# while it holds the key (a clipboard's last text).


class _Entry:
    __slots__ = ("function", "keep", "app")

    def __init__(self, function, app=None):
        self.function = function
        self.keep = None
        self.app = app


_table: dict[int, _Entry] = {}
_keys = itertools.count(1)
# The keys an app's configuration holds (its resource and log callbacks),
# which no destroy takes out: they go with the app.
_owned: dict[int, list[int]] = {}


def callback_count() -> int:
    """How many callbacks C holds keys to: every subscription, posted work,
    clipboard and configuration callback not yet destroyed."""
    return len(_table)


def _register(function, app=None):
    key = next(_keys)
    _table[key] = _Entry(function, app)
    return key, ffi.cast("void *", key)


def _entry(user_data) -> _Entry | None:
    return _table.get(int(ffi.cast("uintptr_t", user_data)))


def _address(app) -> int:
    return int(ffi.cast("uintptr_t", app))


@ffi.callback("void(void *)")
def _destroy(user_data):
    _table.pop(int(ffi.cast("uintptr_t", user_data)), None)


def _run(function, *args):
    try:
        return function(*args)
    except BaseException as exception:  # noqa: BLE001: kept and raised after the call
        _keep(exception)
        return None


@dataclass(frozen=True)
class Event:
    """An ErkEvent, copied: the C one is valid only during the callback."""

    kind: int
    phase: int
    target: int
    current_target: int
    x: float
    y: float
    modifiers: int
    text: str
    key: int
    command: str
    source: int


@ffi.callback("void(void *, ErkApp *, const ErkEvent *)")
def _on_event(user_data, app, event):
    entry = _entry(user_data)
    if entry is None:
        return
    copied = Event(
        kind=event.kind,
        phase=event.phase,
        target=event.target,
        current_target=event.current_target,
        x=event.x,
        y=event.y,
        modifiers=event.modifiers,
        text=_lent(event.text),
        key=event.key,
        command=_lent(event.command),
        source=event.source,
    )
    _run(entry.function, app, copied)


@ffi.callback("void(void *, ErkApp *)")
def _on_post(user_data, app):
    entry = _entry(user_data)
    if entry is not None:
        _run(entry.function, app)


@ffi.callback("void(void *, ErkApp *, uint64_t, uint32_t, ErkStr)")
def _on_resource(user_data, app, request, kind, url):
    entry = _entry(user_data)
    if entry is not None:
        _run(entry.function, app, request, kind, _lent(url))


@ffi.callback("void(void *, uint32_t, ErkStr)")
def _on_log(user_data, level, message):
    entry = _entry(user_data)
    if entry is not None:
        _run(entry.function, level, _lent(message))


@ffi.callback("ErkStatus(void *, ErkStr *)", error=lib.ERK_ERR_NOT_FOUND)
def _on_clipboard_read(user_data, text):
    entry = _entry(user_data)
    if entry is None:
        return lib.ERK_ERR_NOT_FOUND
    read = entry.function[0]
    value = _run(read)
    if value is None:
        return lib.ERK_ERR_NOT_FOUND
    # Erk copies it before the call that asked returns; it lives here until
    # the next read.
    entry.keep = _In(value)
    text[0] = entry.keep.value
    return lib.ERK_OK


@ffi.callback("void(void *, ErkStr)")
def _on_clipboard_write(user_data, text):
    entry = _entry(user_data)
    if entry is not None:
        _run(entry.function[1], _lent(text))


# The app.


def abi_version() -> int:
    return lib.erk_abi_version()


def app_create(
    width: int,
    height: int,
    *,
    title: Text = "",
    scale: float = 0.0,
    flags: int = 0,
    resource: Callable | None = None,
    log: Callable | None = None,
    log_level: int = 0,
):
    """An app on this thread, which becomes its UI thread.

    `resource(app, request, kind, url)` is asked for each resource and
    answers with `resource_complete`, now or later; `log(level, message)`
    gets Erk's messages from `log_level` up.
    """
    config = _sized("ErkConfig")
    config.width = width
    config.height = height
    config.scale = scale
    title_in = _In(title)
    config.title = title_in.value
    config.flags = flags
    config.log_level = log_level
    keys = []
    if resource is not None:
        key, config.resource_user_data = _register(resource)
        config.resource = _on_resource
        keys.append(key)
    if log is not None:
        key, config.log_user_data = _register(log)
        config.log = _on_log
        keys.append(key)
    out = ffi.new("ErkApp **")
    try:
        _check(lib.erk_app_create(config, out), "erk_app_create")
    except BaseException:
        for key in keys:
            _table.pop(key, None)
        raise
    _owned[_address(out[0])] = keys
    return out[0]


def app_destroy(app) -> None:
    """End the app: every subscription's destroy runs, and its ids go stale."""
    status = lib.erk_app_destroy(app)
    if status == lib.ERK_OK:
        for key in _owned.pop(_address(app), []):
            _table.pop(key, None)
    _check(status, "erk_app_destroy")


def app_run(app) -> None:
    """Erk's event loop: open the window and run until it closes."""
    _check(lib.erk_app_run(app), "erk_app_run")


def app_pump(app, timeout: float | None) -> bool:
    """A turn of Erk's window from the host's loop, waiting at most `timeout`
    seconds (None: until something happens); False once the window closed."""
    if timeout is None:
        nanoseconds = 2**64 - 1
    elif timeout < 0:
        raise ValueError("a turn cannot wait less than nothing")
    else:
        nanoseconds = min(int(timeout * 1e9), 2**64 - 2)
    running = ffi.new("uint32_t *")
    _check(lib.erk_app_pump(app, nanoseconds, running), "erk_app_pump")
    return running[0] != 0


def app_close(app) -> None:
    """Close the window at the end of this turn; from a callback too."""
    _check(lib.erk_app_close(app), "erk_app_close")


def app_post(app, function: Callable) -> None:
    """Run `function(app)` on the app's UI thread before its next frame.
    Any thread; its exception comes out of the tick or turn that ran it."""
    key, user_data = _register(function)
    status = lib.erk_app_post(app, _on_post, user_data, _destroy)
    if status != lib.ERK_OK:
        _table.pop(key, None)
    _check(status, "erk_app_post")


def resource_complete(app, request: int, result: int, mime: Text = "", data: bytes = b"") -> None:
    """Answer resource request `request`: `OK` with the bytes and their MIME
    type (empty: from the bytes), another status for none. Any thread."""
    mime_in = _In(mime)
    buffer = ffi.from_buffer(data) if data else ffi.NULL
    _check(
        lib.erk_resource_complete(app, request, result, mime_in.value, buffer, len(data)),
        "erk_resource_complete",
    )


def app_tick(app, now_ns: int) -> None:
    """A turn of a headless app at `now_ns`."""
    _check(lib.erk_app_tick(app, now_ns), "erk_app_tick")


def app_next_tick(app) -> int:
    """When the page next changes by itself, on the tick's clock;
    NotFoundError while nothing moves."""
    out = ffi.new("uint64_t *")
    _check(lib.erk_app_next_tick(app, out), "erk_app_next_tick")
    return out[0]


class Rect(NamedTuple):
    x: float
    y: float
    width: float
    height: float


def app_caret_rect(app) -> Rect:
    """The focused text field's caret, as of the last frame."""
    out = _sized("ErkRect")
    _check(lib.erk_app_caret_rect(app, out), "erk_app_caret_rect")
    return Rect(out.x, out.y, out.width, out.height)


def app_set_clipboard(app, read: Callable | None, write: Callable | None) -> None:
    """The host's clipboard: `read()` gives its text or None, `write(text)`
    takes a copy or a cut. Neither may call Erk. None for both: no clipboard."""
    if read is None and write is None:
        _check(lib.erk_app_set_clipboard(app, ffi.NULL, ffi.NULL, ffi.NULL, ffi.NULL),
               "erk_app_set_clipboard")
        return
    key, user_data = _register((read or (lambda: None), write or (lambda text: None)))
    status = lib.erk_app_set_clipboard(
        app, _on_clipboard_read, _on_clipboard_write, user_data, _destroy
    )
    if status != lib.ERK_OK:
        _table.pop(key, None)
    _check(status, "erk_app_set_clipboard")


def app_input(
    app,
    kind: int,
    *,
    x: float = 0.0,
    y: float = 0.0,
    dx: float = 0.0,
    dy: float = 0.0,
    button: int = 0,
    key: int = 0,
    text: Text = "",
    modifiers: int = 0,
    caret: int = 0,
) -> None:
    """Input for a headless app, in CSS pixels (`INPUT_*`)."""
    event = _sized("ErkInput")
    event.kind = kind
    event.x, event.y, event.dx, event.dy = x, y, dx, dy
    event.button = button
    event.key = key
    text_in = _In(text)
    event.text = text_in.value
    event.modifiers = modifiers
    event.caret = caret
    _check(lib.erk_app_input(app, event), "erk_app_input")


class Frame(NamedTuple):
    width: int
    height: int
    # Premultiplied RGBA8, a row after another, copied out of Erk.
    rgba: bytes


def app_frame(app) -> Frame:
    """A headless app's last frame; NotFoundError before the first."""
    out = _sized("ErkFrame")
    _check(lib.erk_app_frame(app, out), "erk_app_frame")
    return Frame(out.width, out.height, ffi.buffer(out.rgba, out.len)[:])


# The document.


def node_focus(app, node: int) -> None:
    _check(lib.erk_node_focus(app, node), "erk_node_focus")


def load_html(app, html: Text) -> None:
    """Show `html` instead of the document; the old ids go stale."""
    html_in = _In(html)
    _check(lib.erk_load_html(app, html_in.value), "erk_load_html")


def resource_changed(app, url: Text) -> bool:
    """Resource `url`'s content changed (hot reload): Erk asks for it again.
    Whether the document had asked for it; any other URL is ignored."""
    url_in = _In(url)
    asked = ffi.new("uint32_t *")
    _check(lib.erk_resource_changed(app, url_in.value, asked), "erk_resource_changed")
    return asked[0] != 0


def _node_out(call, *args) -> int:
    out = ffi.new("ErkNodeId *")
    _check(call(*args, out), _FUNCTION_NAMES[call])
    return out[0]


def document_root(app) -> int:
    return _node_out(lib.erk_document_root, app)


def query(app, scope: int, selector: Text) -> int:
    """The first element inside `scope` (NODE_NONE: the document) matching
    `selector`, or NODE_NONE."""
    selector_in = _In(selector)
    return _node_out(lib.erk_query, app, scope, selector_in.value)


def query_all(app, scope: int, selector: Text) -> list[int]:
    """Every element inside `scope` matching `selector`, in document order."""
    selector_in = _In(selector)
    length = ffi.new("size_t *")
    capacity = 64
    while True:
        out = ffi.new("ErkNodeId[]", capacity)
        status = lib.erk_query_all(app, scope, selector_in.value, out, capacity, length)
        if status == lib.ERK_ERR_BUFFER_TOO_SMALL and length[0] > capacity:
            capacity = length[0]
            continue
        _check(status, "erk_query_all")
        return list(out[0:length[0]])


def transaction_begin(app) -> None:
    _check(lib.erk_transaction_begin(app), "erk_transaction_begin")


def transaction_commit(app) -> None:
    _check(lib.erk_transaction_commit(app), "erk_transaction_commit")


def node_set_text(app, node: int, value: Text) -> None:
    value_in = _In(value)
    _check(lib.erk_node_set_text(app, node, value_in.value), "erk_node_set_text")


def node_text(app, node: int) -> str:
    """`node`'s text as `textContent`."""
    return _read(lib.erk_node_text, app, node)


def node_create(app, tag: Text) -> int:
    """A new element, not in the document yet."""
    tag_in = _In(tag)
    return _node_out(lib.erk_node_create, app, tag_in.value)


def text_create(app, value: Text) -> int:
    """A new text node, not in the document yet."""
    value_in = _In(value)
    return _node_out(lib.erk_text_create, app, value_in.value)


def node_append(app, parent: int, child: int) -> None:
    _check(lib.erk_node_append(app, parent, child), "erk_node_append")


def node_insert_before(app, parent: int, child: int, before: int) -> None:
    _check(lib.erk_node_insert_before(app, parent, child, before), "erk_node_insert_before")


def node_remove(app, node: int) -> None:
    """Remove `node` and everything in it; their subscriptions end."""
    _check(lib.erk_node_remove(app, node), "erk_node_remove")


def node_set_attr(app, node: int, name: Text, value: Text) -> None:
    name_in, value_in = _In(name), _In(value)
    _check(lib.erk_node_set_attr(app, node, name_in.value, value_in.value), "erk_node_set_attr")


def dialog_show(app, node: int) -> None:
    _check(lib.erk_dialog_show(app, node), "erk_dialog_show")


def dialog_show_modal(app, node: int) -> None:
    _check(lib.erk_dialog_show_modal(app, node), "erk_dialog_show_modal")


def dialog_close(app, node: int, return_value: Text) -> None:
    value_in = _In(return_value)
    _check(lib.erk_dialog_close(app, node, value_in.value), "erk_dialog_close")


def dialog_return_value(app, node: int) -> str:
    return _read(lib.erk_dialog_return_value, app, node)


def popover_show(app, node: int) -> None:
    _check(lib.erk_popover_show(app, node), "erk_popover_show")


def popover_hide(app, node: int) -> None:
    _check(lib.erk_popover_hide(app, node), "erk_popover_hide")


def node_remove_attr(app, node: int, name: Text) -> None:
    name_in = _In(name)
    _check(lib.erk_node_remove_attr(app, node, name_in.value), "erk_node_remove_attr")


def node_attr(app, node: int, name: Text) -> str:
    """Attribute `name`'s value; NotFoundError without one."""
    name_in = _In(name)
    return _read(lib.erk_node_attr, app, node, name_in.value)


def node_value(app, node: int) -> str:
    return _read(lib.erk_node_value, app, node)


def node_set_value(app, node: int, value: Text) -> None:
    value_in = _In(value)
    _check(lib.erk_node_set_value(app, node, value_in.value), "erk_node_set_value")


def node_checked(app, node: int) -> bool:
    out = ffi.new("uint32_t *")
    _check(lib.erk_node_checked(app, node, out), "erk_node_checked")
    return out[0] != 0


def node_set_checked(app, node: int, checked: bool) -> None:
    _check(lib.erk_node_set_checked(app, node, 1 if checked else 0), "erk_node_set_checked")


def node_set_style_property(app, node: int, name: Text, value: Text) -> None:
    name_in, value_in = _In(name), _In(value)
    _check(
        lib.erk_node_set_style_property(app, node, name_in.value, value_in.value),
        "erk_node_set_style_property",
    )


def node_remove_style_property(app, node: int, name: Text) -> None:
    name_in = _In(name)
    _check(
        lib.erk_node_remove_style_property(app, node, name_in.value),
        "erk_node_remove_style_property",
    )


def node_style_property(app, node: int, name: Text) -> str:
    name_in = _In(name)
    return _read(lib.erk_node_style_property, app, node, name_in.value)


def node_add_class(app, node: int, name: Text) -> None:
    name_in = _In(name)
    _check(lib.erk_node_add_class(app, node, name_in.value), "erk_node_add_class")


def node_remove_class(app, node: int, name: Text) -> None:
    name_in = _In(name)
    _check(lib.erk_node_remove_class(app, node, name_in.value), "erk_node_remove_class")


def node_has_class(app, node: int, name: Text) -> bool:
    name_in = _In(name)
    out = ffi.new("uint32_t *")
    _check(lib.erk_node_has_class(app, node, name_in.value, out), "erk_node_has_class")
    return out[0] != 0


@dataclass(frozen=True)
class Mutation:
    """One change of a batch for `apply` (`MUTATION_*`); `node`, `parent`
    and `before` are node ids or `NEW_NODE + i`."""

    kind: int
    node: int = 0
    parent: int = 0
    before: int = 0
    name: Text = ""
    value: Text = ""


def apply(app, mutations: Sequence[Mutation]) -> list[int]:
    """Apply `mutations` in order, in one call; the ids each created
    (NODE_NONE for the rest). The first that fails stops the batch, the
    ones before it stay applied: its error's `failed_at` is its position."""
    count = len(mutations)
    batch = ffi.new("ErkMutation[]", max(count, 1))
    texts = []
    for item, mutation in zip(batch, mutations):
        name_in, value_in = _In(mutation.name), _In(mutation.value)
        texts.append((name_in, value_in))
        item.struct_size = ffi.sizeof("ErkMutation")
        item.kind = mutation.kind
        item.node = mutation.node
        item.parent = mutation.parent
        item.before = mutation.before
        item.name = name_in.value
        item.value = value_in.value
    created = ffi.new("ErkNodeId[]", max(count, 1))
    failed_at = ffi.new("size_t *")
    status = lib.erk_apply(app, batch, count, created, failed_at)
    try:
        _check(status, "erk_apply")
    except ErkError as stopped:
        stopped.failed_at = failed_at[0]
        raise
    return list(created[0:count])


# Events.


def _subscribe(call, app, node: int, kind: int, function: Callable) -> int:
    key, user_data = _register(function)
    out = ffi.new("ErkSubscription *")
    status = call(app, node, kind, _on_event, user_data, _destroy, out)
    if status != lib.ERK_OK:
        # A call that fails takes nothing: the key is still the binding's.
        _table.pop(key, None)
    _check(status, _FUNCTION_NAMES[call])
    return out[0]


def on(app, node: int, kind: int, function: Callable) -> int:
    """Call `function(app, event)` when an event of `kind` (`EVENT_*`)
    reaches `node` at its target or bubbling up; a subscription for `off`."""
    return _subscribe(lib.erk_on, app, node, kind, function)


def on_capture(app, node: int, kind: int, function: Callable) -> int:
    """`on` in the capture phase."""
    return _subscribe(lib.erk_on_capture, app, node, kind, function)


def off(app, subscription: int) -> None:
    _check(lib.erk_off(app, subscription), "erk_off")


def event_stop_propagation(app) -> None:
    _check(lib.erk_event_stop_propagation(app), "erk_event_stop_propagation")


def event_prevent_default(app) -> None:
    _check(lib.erk_event_prevent_default(app), "erk_event_prevent_default")


# Reading the document.


def node_parent(app, node: int) -> int:
    return _node_out(lib.erk_node_parent, app, node)


def node_child_at(app, node: int, index: int) -> int:
    """`node`'s child at `index`; NODE_NONE past the last."""
    return _node_out(lib.erk_node_child_at, app, node, index)


def node_child_count(app, node: int) -> int:
    out = ffi.new("size_t *")
    _check(lib.erk_node_child_count(app, node, out), "erk_node_child_count")
    return out[0]


def node_kind(app, node: int) -> int:
    """`NODE_*`."""
    out = ffi.new("uint32_t *")
    _check(lib.erk_node_kind(app, node, out), "erk_node_kind")
    return out[0]


def node_tag(app, node: int) -> str:
    return _read(lib.erk_node_tag, app, node)


def node_attribute_count(app, node: int) -> int:
    out = ffi.new("size_t *")
    _check(lib.erk_node_attribute_count(app, node, out), "erk_node_attribute_count")
    return out[0]


def node_attribute_at(app, node: int, index: int) -> tuple[str, str]:
    """An element's attribute at `index`, in the order written: (name, value)."""
    name = ffi.new("ErkString *")
    value = ffi.new("ErkString *")
    status = lib.erk_node_attribute_at(app, node, index, name, value)
    # Both are Erk's, given back even when the call failed (null is ignored).
    taken = (_taken(name[0]), _taken(value[0]))
    _check(status, "erk_node_attribute_at")
    return taken


class Box(NamedTuple):
    x: float
    y: float
    width: float
    height: float
    # Each side: top, right, bottom, left.
    margin: tuple[float, float, float, float]
    border: tuple[float, float, float, float]
    padding: tuple[float, float, float, float]


def node_box(app, node: int) -> Box:
    """`node`'s border box in the last frame, relative to the viewport."""
    out = _sized("ErkBox")
    _check(lib.erk_node_box(app, node, out), "erk_node_box")
    return Box(out.x, out.y, out.width, out.height,
               tuple(out.margin), tuple(out.border), tuple(out.padding))


def node_computed_style(app, node: int) -> str:
    """`node`'s computed style as `name: value;` lines."""
    out = ffi.new("ErkString *")
    status = lib.erk_node_computed_style(app, node, out)
    taken = _taken(out[0])
    _check(status, "erk_node_computed_style")
    return taken


def inspect_at(app, x: float, y: float) -> int:
    """The topmost node at `x`, `y` in the last frame, or NODE_NONE."""
    return _node_out(lib.erk_inspect_at, app, x, y)


def highlight(app, node: int) -> None:
    """Highlight `node`'s boxes over the page; NODE_NONE clears."""
    _check(lib.erk_highlight(app, node), "erk_highlight")


class FrameTimings(NamedTuple):
    frame: int
    style_ns: int
    layout_ns: int
    display_list_ns: int
    raster_ns: int


def last_frame_timings(app) -> FrameTimings:
    out = _sized("ErkFrameTimings")
    _check(lib.erk_last_frame_timings(app, out), "erk_last_frame_timings")
    return FrameTimings(out.frame, out.style_ns, out.layout_ns, out.display_list_ns, out.raster_ns)


# The accessibility tree.


def access_tree(app) -> int:
    """Take the last frame's accessibility tree; how many nodes it has."""
    out = ffi.new("size_t *")
    _check(lib.erk_access_tree(app, out), "erk_access_tree")
    return out[0]


class AccessNode(NamedTuple):
    role: int
    node: int
    flags: int
    level: int
    name: str
    value: str
    x: float
    y: float
    width: float
    height: float
    child_count: int


def access_node(app, index: int) -> AccessNode:
    out = _sized("ErkAccessNode")
    _check(lib.erk_access_node(app, index, out), "erk_access_node")
    return AccessNode(out.role, out.node, out.flags, out.level, _lent(out.name), _lent(out.value),
                      out.x, out.y, out.width, out.height, out.child_count)


def access_child(app, index: int, at: int) -> int:
    """The position in the tree of child `at` of the node at `index`."""
    out = ffi.new("size_t *")
    _check(lib.erk_access_child(app, index, at, out), "erk_access_child")
    return out[0]


# DevTools.


def devtools_enable(app, key: int) -> None:
    """Bind DevTools to the app: `key` (`KEY_F12`; `KEY_OTHER`: none) opens
    and closes it and never reaches the page. Once per app; not from a
    callback."""
    _check(lib.erk_devtools_enable(app, key), "erk_devtools_enable")


def devtools_toggle(app) -> None:
    """Open DevTools if it is closed, close it if it is open; from a
    callback, at the end of the turn. NotFoundError before devtools_enable."""
    _check(lib.erk_devtools_toggle(app), "erk_devtools_toggle")

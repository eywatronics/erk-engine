"""The low-level binding (M6.1): what hello.c checks from C, from Python.

A windowless app opens a page, the host builds part of it, clicks its
button and gets the event; strings cross whole and as UTF-8; each
subscription's destroy runs once and the binding's callback table empties;
a callback's exception comes out of the call that ran it; every status is
an exception of its own class.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import threading
from pathlib import Path

import pytest

from erk import lowlevel as ll

PAGE = (
    '<body style="margin: 0"><button id="b" style="display: block; '
    'width: 100px; height: 40px">Tıkla</button><p id="label">bekliyor</p>'
)


def make(width: int = 320, height: int = 200, **config):
    return ll.app_create(width, height, flags=ll.APP_HEADLESS | ll.APP_EMBEDDED_FONTS, **config)


@pytest.fixture
def app():
    app = make()
    ll.load_html(app, PAGE)
    ll.app_tick(app, 1)
    yield app
    ll.app_destroy(app)


def click(app, node: int) -> None:
    box = ll.node_box(app, node)
    x, y = box.x + box.width / 2, box.y + box.height / 2
    ll.app_input(app, ll.INPUT_POINTER_DOWN, x=x, y=y, button=ll.BUTTON_PRIMARY)
    ll.app_input(app, ll.INPUT_POINTER_UP, x=x, y=y, button=ll.BUTTON_PRIMARY)


def key(app, code: int, text: str = "", modifiers: int = 0) -> None:
    ll.app_input(app, ll.INPUT_KEY_DOWN, key=code, text=text, modifiers=modifiers)
    ll.app_input(app, ll.INPUT_KEY_UP, key=code, text=text, modifiers=modifiers)


# Loading.


def test_the_library_is_the_packages_own_loaded_by_its_full_path():
    path = Path(ll.LIBRARY)
    assert path.is_absolute()
    assert path.parent == Path(ll.__file__).resolve().parent
    assert path.is_file()


STAYS_LOADED = """
import ctypes, os, sys
from erk import lowlevel as ll
ll.ffi.dlclose(ll.lib)
if sys.platform == "win32":
    kernel32 = ctypes.WinDLL("kernel32")
    kernel32.GetModuleHandleW.argtypes = (ctypes.c_wchar_p,)
    kernel32.GetModuleHandleW.restype = ctypes.c_void_p
    loaded = bool(kernel32.GetModuleHandleW(ll.LIBRARY))
else:
    try:
        ctypes.CDLL(ll.LIBRARY, mode=os.RTLD_NOW | os.RTLD_NOLOAD)
        loaded = True
    except OSError:
        loaded = False
print("loaded" if loaded else "unloaded")
"""


def test_the_library_stays_loaded_until_the_process_ends():
    """cffi unloads a library when its object is collected, at the
    interpreter's exit at the latest. Erk's threads (Stylo's pool, the
    raster thread) outlive the app and run the library's code: unloaded
    under them, the process crashed at exit (M6.2, the window cases). The
    library is pinned; closing it, in a process of its own, leaves it."""
    import erk

    env = dict(os.environ)
    env["PYTHONPATH"] = os.pathsep.join(
        [str(Path(erk.__file__).resolve().parent.parent), env.get("PYTHONPATH", "")]
    )
    done = subprocess.run(
        [sys.executable, "-c", STAYS_LOADED], capture_output=True, text=True, timeout=60, env=env
    )
    assert done.returncode == 0, done.stdout + done.stderr
    assert done.stdout.strip() == "loaded"


def test_the_abi_version_is_the_one_the_binding_was_written_for():
    assert ll.ABI_VERSION == (0 << 16) | 22
    assert ll.abi_version() == ll.ABI_VERSION
    assert ll.lib.ERK_ABI_VERSION == ll.ABI_VERSION


class _Library:
    """A library that answers only erk_abi_version, and notes every call."""

    def __init__(self, version: int):
        self.version = version
        self.calls: list[str] = []

    def __getattr__(self, name):
        self.calls.append(name)
        if name == "erk_abi_version":
            return lambda: self.version
        raise AssertionError(f"{name} called before the ABI was checked")


def test_a_library_of_another_abi_is_refused_before_any_other_call():
    library = _Library(20)
    with pytest.raises(ll.AbiMismatchError) as raised:
        ll._check_abi(library, header_version=22)
    assert library.calls == ["erk_abi_version"]
    assert "0.20" in str(raised.value) and "0.22" in str(raised.value)


def test_a_header_of_another_abi_is_refused_without_calling_the_library():
    library = _Library(22)
    with pytest.raises(ll.AbiMismatchError) as raised:
        ll._check_abi(library, header_version=23)
    assert library.calls == []
    assert "0.23" in str(raised.value) and "0.22" in str(raised.value)


def test_every_constant_of_erk_h_is_the_bindings():
    header = Path(ll.__file__).with_name("erk.h").read_text(encoding="utf-8")
    defines = re.findall(r"^#define (ERK_[A-Z0-9_]+) (-?[0-9]+)$", header, re.MULTILINE)
    assert len(defines) > 100
    for name, value in defines:
        assert getattr(ll, name[len("ERK_"):]) == int(value), name


# What hello.c checks.


def test_a_page_without_a_window_is_ticked_and_its_frame_read(app):
    button = ll.query(app, ll.NODE_NONE, "#b")
    label = ll.query(app, ll.NODE_NONE, "#label")
    assert button != ll.NODE_NONE and label != ll.NODE_NONE and button != label
    frame = ll.app_frame(app)
    assert (frame.width, frame.height) == (320, 200)
    assert isinstance(frame.rgba, bytes) and len(frame.rgba) == 320 * 200 * 4
    # The button's grey face, left of its text, is not the white canvas.
    at = (20 * 320 + 4) * 4
    assert frame.rgba[at:at + 4] != b"\xff\xff\xff\xff"
    assert frame.rgba[(150 * 320 + 300) * 4:(150 * 320 + 300) * 4 + 4] == b"\xff\xff\xff\xff"


def test_the_host_builds_part_of_the_page(app):
    body = ll.query(app, ll.NODE_NONE, "body")
    note = ll.node_create(app, "p")
    note_text = ll.text_create(app, "Python'dan eklendi")
    ll.node_append(app, note, note_text)
    ll.node_set_attr(app, note, "id", "note")
    ll.node_append(app, body, note)
    assert ll.query(app, ll.NODE_NONE, "body > p#note") == note
    assert ll.node_text(app, note) == "Python'dan eklendi"
    with pytest.raises(ll.InvalidArgumentError):
        ll.node_append(app, note, note)
    first = ll.node_create(app, "span")
    ll.node_insert_before(app, note, first, note_text)
    assert ll.node_child_at(app, note, 0) == first

    ll.node_set_style_property(app, note, "margin", "4px 8px")
    with pytest.raises(ll.InvalidArgumentError):
        ll.node_set_style_property(app, note, "width", "red")
    assert ll.node_style_property(app, note, "margin-left") == "8px"
    ll.node_remove_style_property(app, note, "margin")
    with pytest.raises(ll.NotFoundError):
        ll.node_style_property(app, note, "margin-left")


def test_form_controls_hold_a_value_and_a_check(app):
    field = ll.node_create(app, "input")
    ll.node_set_attr(app, field, "value", "eski")
    long_value = "değer " * 40
    ll.node_set_value(app, field, long_value)
    assert ll.node_value(app, field) == long_value
    assert ll.node_attr(app, field, "value") == "eski"
    checkbox = ll.node_create(app, "input")
    ll.node_set_attr(app, checkbox, "type", "checkbox")
    assert ll.node_checked(app, checkbox) is False
    ll.node_set_checked(app, checkbox, True)
    assert ll.node_checked(app, checkbox) is True
    with pytest.raises(ll.NotFoundError):
        ll.node_checked(app, field)


def test_a_batch_names_what_it_created_and_says_where_it_stopped(app):
    body = ll.query(app, ll.NODE_NONE, "body")
    new = ll.NEW_NODE
    batch = [
        ll.Mutation(ll.MUTATION_CREATE_ELEMENT, value="ul"),
        ll.Mutation(ll.MUTATION_CREATE_ELEMENT, value="li"),
        ll.Mutation(ll.MUTATION_SET_TEXT, node=new + 1, value="toplu"),
        ll.Mutation(ll.MUTATION_APPEND, parent=new + 0, node=new + 1),
        ll.Mutation(ll.MUTATION_APPEND, parent=body, node=new + 0),
        ll.Mutation(ll.MUTATION_SET_ATTR, node=new + 0, name="class", value="liste"),
    ]
    ll.transaction_begin(app)
    created = ll.apply(app, batch)
    ll.transaction_commit(app)
    with pytest.raises(ll.InvalidArgumentError):
        ll.transaction_commit(app)
    assert len(created) == 6 and created[3] == ll.NODE_NONE
    assert ll.query_all(app, ll.NODE_NONE, "ul.liste > li") == [created[1]]
    assert ll.node_text(app, created[1]) == "toplu"

    # The third fails: the two before it stay applied, and it says where.
    stopped = [
        ll.Mutation(ll.MUTATION_ADD_CLASS, node=created[0], value="bir"),
        ll.Mutation(ll.MUTATION_ADD_CLASS, node=created[0], value="iki"),
        ll.Mutation(ll.MUTATION_APPEND, parent=created[0], node=created[0]),
        ll.Mutation(ll.MUTATION_ADD_CLASS, node=created[0], value="üç"),
    ]
    with pytest.raises(ll.InvalidArgumentError) as raised:
        ll.apply(app, stopped)
    assert raised.value.failed_at == 2
    assert ll.node_has_class(app, created[0], "iki") is True
    assert ll.node_has_class(app, created[0], "üç") is False


def test_many_nodes_come_back_from_query_all(app):
    body = ll.query(app, ll.NODE_NONE, "body")
    made = []
    for i in range(300):
        item = ll.node_create(app, "i")
        ll.node_append(app, body, item)
        made.append(item)
    assert ll.query_all(app, body, "i") == made
    assert ll.query_all(app, body, "table") == []


def test_strings_cross_whole_and_as_utf8(app):
    label = ll.query(app, ll.NODE_NONE, "#label")
    for text in ["", "ğüşiöç ıİ — ∑ 🙂", "uzun " * 5000]:
        ll.node_set_text(app, label, text)
        assert ll.node_text(app, label) == text
    # Bytes are taken as UTF-8, a bytearray as it is at the call.
    data = bytearray("bayt ğ".encode())
    ll.node_set_text(app, label, data)
    data[0:4] = b"xxxx"
    assert ll.node_text(app, label) == "bayt ğ"
    with pytest.raises(ll.InvalidArgumentError):
        ll.node_set_text(app, label, b"\xff\xfe")


def test_a_click_reaches_its_callback_with_the_event(app):
    button = ll.query(app, ll.NODE_NONE, "#b")
    label = ll.query(app, ll.NODE_NONE, "#label")
    events = []
    inside = []

    def on_click(app, event):
        events.append(event)
        # Inside a callback the document may change; the loop may not run.
        ll.node_set_text(app, label, "tıklandı")
        with pytest.raises(ll.ReentrantError):
            ll.app_tick(app, 0)
        inside.append(True)

    subscription = ll.on(app, button, ll.EVENT_CLICK, on_click)
    assert subscription != 0
    click(app, button)
    assert inside == [True]
    (event,) = events
    assert (event.kind, event.phase) == (ll.EVENT_CLICK, ll.PHASE_TARGET)
    assert event.target == button and event.current_target == button
    assert event.x > 0 and event.y > 0
    assert ll.node_text(app, label) == "tıklandı"

    # The press focused the button: Enter clicks it, unless a subscription
    # prevents what the key does by default.
    with pytest.raises(ll.InvalidArgumentError):
        ll.event_prevent_default(app)
    keys = []

    def on_key(app, event):
        keys.append(event.key)
        ll.event_prevent_default(app)

    key_subscription = ll.on(app, button, ll.EVENT_KEY_DOWN, on_key)
    key(app, ll.KEY_ENTER)
    assert keys == [ll.KEY_ENTER] and len(events) == 1
    ll.off(app, key_subscription)
    key(app, ll.KEY_ENTER)
    assert len(events) == 2


def test_capture_runs_before_bubbling_and_can_stop_it(app):
    body = ll.query(app, ll.NODE_NONE, "body")
    button = ll.query(app, ll.NODE_NONE, "#b")
    order = []

    def capture(app, event):
        order.append(("capture", event.phase, event.current_target))

    def bubble(app, event):
        order.append(("bubble", event.phase, event.current_target))
        ll.event_stop_propagation(app)

    ll.on_capture(app, body, ll.EVENT_CLICK, capture)
    ll.on(app, button, ll.EVENT_CLICK, bubble)
    ll.on(app, body, ll.EVENT_CLICK, bubble)
    click(app, button)
    assert order == [
        ("capture", ll.PHASE_CAPTURE, body),
        ("bubble", ll.PHASE_TARGET, button),
    ]


def test_each_destroy_runs_once_and_the_table_empties():
    app = make()
    ll.load_html(app, PAGE)
    start = ll.callback_count()
    button = ll.query(app, ll.NODE_NONE, "#b")

    def nothing(app, event):
        pass

    # Cancelled.
    subscription = ll.on(app, button, ll.EVENT_CLICK, nothing)
    assert ll.callback_count() == start + 1
    ll.off(app, subscription)
    assert ll.callback_count() == start
    with pytest.raises(ll.NotFoundError):
        ll.off(app, subscription)
    # Its node removed.
    ll.on(app, button, ll.EVENT_CLICK, nothing)
    ll.node_remove(app, button)
    assert ll.callback_count() == start
    # Its document replaced.
    ll.load_html(app, PAGE)
    ll.on(app, ll.query(app, ll.NODE_NONE, "#b"), ll.EVENT_CLICK, nothing)
    ll.load_html(app, "<p>yeni</p>")
    assert ll.callback_count() == start
    # The app ended, with work posted and a clipboard set too.
    ll.on(app, ll.query(app, ll.NODE_NONE, "p"), ll.EVENT_CLICK, nothing)
    ll.app_post(app, lambda app: None)
    ll.app_set_clipboard(app, lambda: None, lambda text: None)
    assert ll.callback_count() == start + 3
    ll.app_destroy(app)
    assert ll.callback_count() == start


def test_ten_thousand_subscriptions_leave_nothing_behind(app):
    button = ll.query(app, ll.NODE_NONE, "#b")
    start = ll.callback_count()
    for _ in range(10_000):
        ll.off(app, ll.on(app, button, ll.EVENT_CLICK, lambda app, event: None))
    assert ll.callback_count() == start


def test_a_failed_subscription_takes_nothing(app):
    start = ll.callback_count()
    with pytest.raises(ll.StaleNodeError):
        ll.on(app, 0xDEAD_0000_0001, ll.EVENT_CLICK, lambda app, event: None)
    assert ll.callback_count() == start


# A callback's exception.


def test_a_callbacks_exception_comes_out_of_the_call_that_ran_it(app):
    button = ll.query(app, ll.NODE_NONE, "#b")
    reached = []

    def fails(app, event):
        raise ValueError("geri atılmalı")

    ll.on(app, button, ll.EVENT_CLICK, fails)
    ll.on(app, button, ll.EVENT_CLICK, lambda app, event: reached.append(event.kind))
    box = ll.node_box(app, button)
    x, y = box.x + 5, box.y + 5
    ll.app_input(app, ll.INPUT_POINTER_DOWN, x=x, y=y, button=ll.BUTTON_PRIMARY)
    with pytest.raises(ValueError, match="geri atılmalı"):
        ll.app_input(app, ll.INPUT_POINTER_UP, x=x, y=y, button=ll.BUTTON_PRIMARY)
    # The event still reached the other subscription, and nothing is left
    # to raise from the next call.
    assert reached == [ll.EVENT_CLICK]
    ll.app_tick(app, 2)


def test_a_posted_functions_exception_comes_out_of_the_tick(app):
    def fails(app):
        raise KeyError("tick")

    ll.app_post(app, fails)
    with pytest.raises(KeyError, match="tick"):
        ll.app_tick(app, 2)
    ll.app_tick(app, 3)


def test_the_first_of_several_exceptions_is_raised_and_the_rest_noted(app):
    button = ll.query(app, ll.NODE_NONE, "#b")

    def first(app, event):
        raise ValueError("birinci")

    def second(app, event):
        raise RuntimeError("ikinci")

    ll.on(app, button, ll.EVENT_CLICK, first)
    ll.on(app, button, ll.EVENT_CLICK, second)
    with pytest.raises(ValueError, match="birinci") as raised:
        click(app, button)
    assert any("1 more" in note for note in raised.value.__notes__)


# Threads.


def test_work_posted_from_another_thread_runs_on_the_ui_thread(app):
    start = ll.callback_count()
    ran = []
    thread = threading.Thread(target=lambda: ll.app_post(app, lambda app: ran.append(threading.get_ident())))
    thread.start()
    thread.join(timeout=10)
    assert not thread.is_alive()
    assert ran == []
    ll.app_tick(app, 2)
    assert ran == [threading.get_ident()]
    assert ll.callback_count() == start


def test_a_call_from_another_thread_is_refused(app):
    raised = []

    def touch():
        try:
            ll.load_html(app, "<p>başka</p>")
        except ll.ErkError as error:
            raised.append(error)

    thread = threading.Thread(target=touch)
    thread.start()
    thread.join(timeout=10)
    assert not thread.is_alive()
    (error,) = raised
    assert isinstance(error, ll.WrongThreadError)
    assert error.status == ll.ERR_WRONG_THREAD
    assert ll.query(app, ll.NODE_NONE, "#b") != ll.NODE_NONE


# Errors.


def test_a_removed_node_is_an_error_not_a_crash(app):
    label = ll.query(app, ll.NODE_NONE, "#label")
    ll.load_html(app, "<p>yeni</p>")
    with pytest.raises(ll.StaleNodeError) as raised:
        ll.node_text(app, label)
    assert isinstance(raised.value, ll.ErkError)
    assert raised.value.status == ll.ERR_STALE_NODE
    assert raised.value.function == "erk_node_text"
    assert "STALE_NODE" in str(raised.value)


def test_every_status_has_its_class():
    for name in ["INVALID_ARGUMENT", "STALE_NODE", "WRONG_THREAD", "BUFFER_TOO_SMALL",
                 "NOT_FOUND", "REENTRANT", "PANIC", "POISONED", "PLATFORM"]:
        status = getattr(ll, "ERR_" + name)
        error = ll.error(status, "erk_x")
        assert type(error) is not ll.ErkError and isinstance(error, ll.ErkError)
        assert type(error).__name__ == "".join(p.title() for p in name.split("_")) + "Error"
        assert error.status == status
    unknown = ll.error(1000, "erk_x")
    assert type(unknown) is ll.ErkError and unknown.status == 1000


def test_a_headless_app_has_no_window_to_pump_or_run(app):
    with pytest.raises(ll.PlatformError):
        ll.app_pump(app, 0.01)
    with pytest.raises(ll.PlatformError):
        ll.app_run(app)
    ll.app_close(app)


# The rest of the ABI.


# A 1 x 1 opaque red PNG.
RED = bytes.fromhex(
    "89504e470d0a1a0a0000000d4948445200000001000000010802000000907753"
    "de0000000c4944415408d763f8cfc000000301010018dd8db00000000049454e"
    "44ae426082"
)


def test_resources_are_asked_of_the_host_and_answered_from_any_thread():
    asked = []
    logs = []
    start = ll.callback_count()
    app = make(
        resource=lambda app, request, kind, url: asked.append((request, kind, url)),
        log=lambda level, message: logs.append((level, message)),
        log_level=ll.LOG_DEBUG,
    )
    try:
        ll.load_html(
            app,
            '<body style="margin: 0"><img src="kırmızı.png" style="display: block; '
            'width: 20px; height: 20px"><img src="bozuk.png">',
        )
        ll.app_tick(app, 0)
        assert [(kind, url) for _, kind, url in asked] == [
            (ll.RESOURCE_IMAGE, "kırmızı.png"),
            (ll.RESOURCE_IMAGE, "bozuk.png"),
        ]
        (red, _, _), (broken, _, _) = asked
        answers = []
        thread = threading.Thread(target=lambda: answers.extend([
            ll.resource_complete(app, red, ll.OK, "image/png", RED),
            ll.resource_complete(app, broken, ll.OK, "", b"png degil"),
        ]))
        thread.start()
        thread.join(timeout=10)
        assert answers == [None, None]
        # Answered once: a second answer finds no request.
        with pytest.raises(ll.NotFoundError):
            ll.resource_complete(app, red, ll.OK, "", RED)
        ll.app_tick(app, 1)
        frame = ll.app_frame(app)
        at = (10 * frame.width + 10) * 4
        assert frame.rgba[at:at + 3] == bytes([255, 0, 0])
        # The bytes that are no image are told to the log.
        assert any(level <= ll.LOG_WARNING and "bozuk.png" in message for level, message in logs)
    finally:
        ll.app_destroy(app)
    # The configuration's callbacks went with the app.
    assert ll.callback_count() == start


def test_the_clipboard_is_the_hosts(app):
    written = []
    ll.app_set_clipboard(app, lambda: "yapıştırılan", written.append)
    field = ll.node_create(app, "input")
    ll.node_append(app, ll.query(app, ll.NODE_NONE, "body"), field)
    ll.node_set_value(app, field, "kopya")
    ll.app_tick(app, 2)
    ll.node_focus(app, field)
    key(app, ll.KEY_CHARACTER, "a", ll.MOD_CONTROL)
    key(app, ll.KEY_CHARACTER, "c", ll.MOD_CONTROL)
    assert written == ["kopya"]
    key(app, ll.KEY_CHARACTER, "v", ll.MOD_CONTROL)
    assert ll.node_value(app, field) == "yapıştırılan"
    ll.app_tick(app, 3)
    caret = ll.app_caret_rect(app)
    assert caret.height > 0
    assert ll.app_next_tick(app) > 3


def test_the_document_can_be_walked_and_inspected(app):
    root = ll.document_root(app)
    assert ll.node_kind(app, root) == ll.NODE_DOCUMENT
    button = ll.query(app, ll.NODE_NONE, "#b")
    body = ll.node_parent(app, button)
    assert ll.node_tag(app, body) == "body"
    assert ll.node_child_count(app, body) == 2
    assert ll.node_child_at(app, body, 0) == button
    assert ll.node_child_at(app, body, 2) == ll.NODE_NONE
    assert ll.node_kind(app, ll.node_child_at(app, button, 0)) == ll.NODE_TEXT
    assert ll.node_attribute_count(app, button) == 2
    assert ll.node_attribute_at(app, button, 0) == ("id", "b")
    with pytest.raises(ll.NotFoundError):
        ll.node_attribute_at(app, button, 2)
    ll.node_remove_attr(app, button, "id")
    with pytest.raises(ll.NotFoundError):
        ll.node_attr(app, button, "id")

    box = ll.node_box(app, button)
    assert (box.width, box.height) == (100, 40) and len(box.margin) == 4
    assert ll.inspect_at(app, 50, 20) in (button, ll.node_child_at(app, button, 0))
    assert ll.inspect_at(app, 310, 190) != button
    ll.highlight(app, button)
    ll.highlight(app, ll.NODE_NONE)
    ll.app_tick(app, 2)
    timings = ll.last_frame_timings(app)
    assert timings.frame >= 1
    with pytest.raises(ll.NotFoundError):
        ll.node_computed_style(app, root)


def test_a_screen_reader_finds_the_button_by_its_name(app):
    button = ll.query(app, ll.NODE_NONE, "#b")
    count = ll.access_tree(app)
    assert count > 1
    found = []
    todo = [0]
    while todo:
        index = todo.pop()
        node = ll.access_node(app, index)
        if node.node == button:
            found.append(node)
        todo.extend(ll.access_child(app, index, at) for at in range(node.child_count))
    (node,) = found
    assert node.role == ll.ROLE_BUTTON and node.flags & ll.ACCESS_HAS_NAME
    assert node.name == "Tıkla"
    with pytest.raises(ll.NotFoundError):
        ll.access_node(app, count)


def test_dialogs_and_popovers_open_and_close(app):
    ll.load_html(app, '<dialog id="d">diyalog</dialog><div id="p" popover>açılır</div>')
    dialog = ll.query(app, ll.NODE_NONE, "#d")
    popover = ll.query(app, ll.NODE_NONE, "#p")
    ll.dialog_show(app, dialog)
    assert ll.node_attr(app, dialog, "open") == ""
    ll.dialog_close(app, dialog, "tamam")
    assert ll.dialog_return_value(app, dialog) == "tamam"
    ll.dialog_show_modal(app, dialog)
    ll.dialog_close(app, dialog, "")
    with pytest.raises(ll.NotFoundError):
        ll.node_attr(app, dialog, "open")
    ll.popover_show(app, popover)
    ll.popover_hide(app, popover)
    ll.node_add_class(app, popover, "a")
    assert ll.node_has_class(app, popover, "a") is True
    ll.node_remove_class(app, popover, "a")
    assert ll.node_has_class(app, popover, "a") is False


# DevTools and hot reload (ABI 22).


def test_devtools_takes_its_key_from_the_page(app):
    keys = []
    ll.on(app, ll.query(app, ll.NODE_NONE, "body"), ll.EVENT_KEY_DOWN,
          lambda app, event: keys.append(event.key))
    # Function keys come with values of their own.
    key(app, ll.KEY_F12)
    assert keys == [ll.KEY_F12] and ll.KEY_F12 == ll.KEY_F1 + 11
    with pytest.raises(ll.NotFoundError):
        ll.devtools_toggle(app)
    ll.devtools_enable(app, ll.KEY_F12)
    # It opens and closes DevTools; the page gets neither half of it.
    key(app, ll.KEY_F12)
    ll.app_tick(app, 2)
    key(app, ll.KEY_F12)
    key(app, ll.KEY_F11)
    assert keys == [ll.KEY_F12, ll.KEY_F11]
    # Once per app.
    with pytest.raises(ll.InvalidArgumentError):
        ll.devtools_enable(app, ll.KEY_F12)
    ll.devtools_toggle(app)
    ll.app_tick(app, 3)
    ll.devtools_toggle(app)
    ll.app_tick(app, 4)


def test_devtools_without_a_key_leaves_every_key_to_the_page(app):
    with pytest.raises(ll.InvalidArgumentError):
        ll.devtools_enable(app, ll.KEY_CHARACTER)
    keys = []
    ll.on(app, ll.query(app, ll.NODE_NONE, "body"), ll.EVENT_KEY_DOWN,
          lambda app, event: keys.append(event.key))
    ll.devtools_enable(app, ll.KEY_OTHER)
    ll.devtools_toggle(app)
    ll.app_tick(app, 2)
    key(app, ll.KEY_F12)
    assert keys == [ll.KEY_F12]


def test_a_changed_style_sheet_is_asked_for_again_and_applied():
    asked = []
    app = make(resource=lambda app, request, kind, url: asked.append((request, kind, url)))
    try:
        ll.load_html(app, '<link rel="stylesheet" href="sayfa.css"><p id="p">metin</p>')
        ll.app_tick(app, 0)
        assert [(kind, url) for _, kind, url in asked] == [(ll.RESOURCE_STYLESHEET, "sayfa.css")]
        ll.resource_complete(app, asked[0][0], ll.OK, "text/css", b"p { color: rgb(255, 0, 0) }")
        ll.app_tick(app, 1)
        p = ll.query(app, ll.NODE_NONE, "#p")
        assert "color: rgb(255, 0, 0);" in ll.node_computed_style(app, p)
        assert ll.resource_changed(app, "sayfa.css") is True
        # A file the page never named is no error.
        assert ll.resource_changed(app, "başka.css") is False
        ll.app_tick(app, 2)
        assert [(kind, url) for _, kind, url in asked[1:]] == [(ll.RESOURCE_STYLESHEET, "sayfa.css")]
        ll.resource_complete(app, asked[1][0], ll.OK, "text/css", b"p { color: rgb(0, 0, 255) }")
        ll.app_tick(app, 3)
        assert "color: rgb(0, 0, 255);" in ll.node_computed_style(app, p)
    finally:
        ll.app_destroy(app)

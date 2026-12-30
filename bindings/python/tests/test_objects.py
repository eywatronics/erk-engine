"""The object layer (M6.2): App, Element, events and their subscriptions,
attributes, classes, style, text and value, transactions, and the app's
life, headless. The window's own tests are in test_window.py.
"""

from __future__ import annotations

import struct
import threading
import zlib

import pytest

import erk
from erk import lowlevel as ll

PAGE = """
<body style="margin: 0">
  <div id="outer">
    <button id="b" class="big primary big" style="display: block; width: 100px; height: 40px">Tıkla</button>
    <p id="label" title="etiket">bekliyor</p>
  </div>
  <input id="field" value="ilk">
  <input id="box" type="checkbox">
</body>
"""


@pytest.fixture
def app():
    with erk.App(320, 200, headless=True, embedded_fonts=True) as app:
        app.load_html(PAGE)
        app.tick(1)
        yield app


def click(app: erk.App, element: erk.Element) -> None:
    box = element.box
    app.click(box.x + box.width / 2, box.y + box.height / 2)


# Finding elements.


def test_query_finds_an_element_or_none(app):
    button = app.query("#b")
    assert isinstance(button, erk.Element)
    assert button.tag == "button"
    assert app.query("#nothing") is None
    root = app.root
    assert root.kind == ll.NODE_DOCUMENT
    assert root.tag == ""
    assert [child.tag for child in root.children if child.kind == ll.NODE_ELEMENT] == ["html"]
    assert root.query("button") == button


def test_two_elements_of_the_same_node_are_equal(app):
    assert app.query("#b") == app.query("button")
    assert hash(app.query("#b")) == hash(app.query("button"))
    assert app.query("#b") != app.query("#label")
    assert len({app.query("#b"), app.query("button"), app.query("#label")}) == 2


def test_elements_of_two_apps_are_not_equal(app):
    with erk.App(320, 200, headless=True, embedded_fonts=True) as other:
        mine = app.query("#b")
        assert erk.Element(other, mine.node) != mine
        assert erk.Element(app, mine.node) == mine


def test_query_all_and_scoped_queries(app):
    outer = app.query("#outer")
    assert [element.tag for element in app.query_all("input")] == ["input", "input"]
    assert outer.query("p") == app.query("#label")
    assert outer.query("input") is None
    assert outer.query_all("*") == [app.query("#b"), app.query("#label")]


def test_the_tree(app):
    outer = app.query("#outer")
    button = app.query("#b")
    assert button.parent == outer
    assert [child for child in outer.children if child.kind == ll.NODE_ELEMENT] == [
        button,
        app.query("#label"),
    ]


# What an element holds.


def test_text_reads_and_replaces(app):
    label = app.query("#label")
    assert label.text == "bekliyor"
    label.text = "değişti ✓"
    assert label.text == "değişti ✓"


def test_value_and_checked(app):
    field = app.query("#field")
    assert field.value == "ilk"
    field.value = "ikinci"
    assert field.value == "ikinci"
    box = app.query("#box")
    assert box.checked is False
    box.checked = True
    assert box.checked is True


def test_attrs_is_a_dictionary(app):
    attrs = app.query("#label").attrs
    assert attrs["title"] == "etiket"
    assert "title" in attrs and "href" not in attrs
    with pytest.raises(KeyError):
        attrs["href"]
    attrs["data-n"] = "3"
    assert attrs["data-n"] == "3"
    assert dict(attrs) == {"id": "label", "title": "etiket", "data-n": "3"}
    assert len(attrs) == 3
    del attrs["title"]
    assert "title" not in attrs
    with pytest.raises(KeyError):
        del attrs["title"]
    assert attrs.pop("missing", None) is None


def test_classes_is_a_set(app):
    classes = app.query("#b").classes
    # Each once, as classList has them.
    assert list(classes) == ["big", "primary"]
    assert "big" in classes and "small" not in classes
    classes.add("small")
    classes.discard("big")
    classes.discard("never-there")
    assert list(classes) == ["primary", "small"]
    assert classes.toggle("primary") is False
    assert "primary" not in classes
    assert classes.toggle("primary") is True
    assert classes.toggle("primary", True) is True
    assert classes.toggle("small", False) is False
    assert list(classes) == ["primary"]
    assert len(classes) == 1
    assert list(app.query("#label").classes) == []


def test_style_is_a_dictionary_of_inline_properties(app):
    style = app.query("#b").style
    assert style["width"] == "100px"
    style["color"] = "red"
    assert style["color"] == "red"
    assert list(style) == ["display", "width", "height", "color"]
    del style["color"]
    assert "color" not in style
    with pytest.raises(KeyError):
        style["color"]
    with pytest.raises(KeyError):
        del style["color"]
    with pytest.raises(erk.InvalidArgumentError):
        style["no-such-property"] = "1"


# Building.


def test_create_append_insert_and_remove(app):
    outer = app.query("#outer")
    first = app.create("span")
    first.text = "bir"
    assert first.parent is None
    assert outer.append(first) is first
    second = outer.insert_before(app.create("em"), first)
    assert outer.query_all("span, em") == [second, first]
    last = outer.insert_before(app.create("i"), None)
    assert outer.children[-1] == last
    text = outer.append(app.create_text("düz"))
    assert text.kind == ll.NODE_TEXT
    assert text.text == "düz"
    first.remove()
    assert outer.query("span") is None
    # A removed element is stale, and saying so is an error, not a crash.
    with pytest.raises(erk.StaleNodeError):
        first.text
    with pytest.raises(erk.StaleNodeError):
        first.classes.add("x")
    assert app.query("#label").text == "bekliyor"


def test_a_transaction_shows_its_changes_at_once(app):
    label = app.query("#label")
    before = app.frame().rgba
    with app.transaction():
        label.text = "yarım"
        app.tick(2)
        # No frame while the transaction is open.
        assert app.frame().rgba == before
    app.tick(3)
    assert app.frame().rgba != before


def test_a_transaction_ends_with_an_exception_too(app):
    label = app.query("#label")
    before = app.frame().rgba
    with pytest.raises(RuntimeError):
        with app.transaction():
            label.text = "yarım"
            raise RuntimeError("bozuldu")
    app.tick(2)
    assert app.frame().rgba != before
    # And it is closed: committing another fails.
    with pytest.raises(erk.InvalidArgumentError):
        ll.transaction_commit(app.handle)


# Events.


def test_on_calls_with_an_event_of_elements(app):
    seen = []
    button = app.query("#b")
    app.query("#outer").on("click", seen.append)
    click(app, button)
    (event,) = seen
    assert event.type == "click"
    assert event.target == button
    assert event.current_target == app.query("#outer")
    assert event.phase == ll.PHASE_BUBBLE
    assert event.app is app


def test_capture_comes_first_and_stop_propagation_stops(app):
    order = []
    outer, button = app.query("#outer"), app.query("#b")
    outer.on("click", lambda event: order.append("outer bubble"))
    outer.on("click", lambda event: order.append("outer capture"), capture=True)

    def at_button(event):
        order.append("button")
        event.stop_propagation()

    button.on("click", at_button)
    click(app, button)
    assert order == ["outer capture", "button"]


def test_prevent_default_keeps_a_key_out_of_the_field(app):
    field = app.query("#field")
    field.value = ""
    field.focus()
    keys = []

    def no_x(event):
        keys.append((event.type, event.key, event.text))
        if event.text == "x":
            event.prevent_default()

    field.on("keydown", no_x)
    app.type("axb")
    app.tick(2)
    assert field.value == "ab"
    assert keys == [("keydown", erk.KEY_CHARACTER, c) for c in "axb"]


def test_an_unknown_event_name_is_a_value_error(app):
    with pytest.raises(ValueError, match="clik"):
        app.query("#b").on("clik", print)


def test_off_and_removal_end_subscriptions(app):
    before = ll.callback_count()
    calls = []
    button = app.query("#b")
    subscription = button.on("click", calls.append)
    button.on("click", calls.append)
    assert ll.callback_count() == before + 2
    subscription.off()
    click(app, button)
    assert len(calls) == 1
    assert ll.callback_count() == before + 1
    button.remove()
    assert ll.callback_count() == before


def test_ten_thousand_subscriptions_leave_the_table_empty(app):
    before = ll.callback_count()
    button = app.query("#b")
    for _ in range(10_000):
        button.on("click", print).off()
    assert ll.callback_count() == before


def test_an_exception_in_a_function_comes_out_of_the_call_that_ran_it(app):
    calls = []

    def broken(event):
        raise LookupError("callback")

    button = app.query("#b")
    button.on("click", broken)
    button.on("click", calls.append)
    with pytest.raises(LookupError, match="callback"):
        click(app, button)
    # The other subscription still got the event.
    assert len(calls) == 1


# Headless input.


def test_type_and_press_reach_a_focused_field(app):
    field = app.query("#field")
    field.value = ""
    field.focus()
    app.type("a b")
    app.press(erk.KEY_BACKSPACE)
    app.tick(2)
    assert field.value == "a "


def test_run_pumps_in_turns_short_enough_for_ctrl_c(app, monkeypatch):
    # Python handles a signal only between calls into Erk. A turn with no
    # limit would hold Ctrl+C until the window's next event, and one of
    # no time would spin. The window cases see this only when no stray
    # event comes along to end the turn anyway.
    turns = []

    def pump(self, timeout=0.0):
        turns.append(timeout)
        return len(turns) < 3

    monkeypatch.setattr(erk.App, "pump", pump)
    app.run()
    assert len(turns) == 3
    assert all(turn is not None and 0 < turn <= 0.5 for turn in turns), turns


def test_a_typed_space_is_the_space_key(app):
    # A focused checkbox toggles on Space, as a keyboard sends it: a named
    # key, not the character " ".
    box = app.query("#box")
    box.focus()
    app.type(" ")
    app.tick(2)
    assert box.checked is True


def test_next_tick_is_none_until_something_moves(app):
    assert app.next_tick() is None
    app.query("#field").focus()
    app.tick(2)
    # A focused field's caret blinks.
    assert isinstance(app.next_tick(), int)


# Work from other threads, and resources.


def test_post_runs_on_the_ui_thread_at_the_next_tick(app):
    ran = []
    ui = threading.get_ident()
    worker = threading.Thread(target=app.post, args=(lambda: ran.append(threading.get_ident()),))
    worker.start()
    worker.join(10)
    assert ran == []
    app.tick(2)
    assert ran == [ui]


def red_png() -> bytes:
    def chunk(kind: bytes, body: bytes) -> bytes:
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    pixels = b"".join(b"\x00" + bytes([255, 0, 0]) * 2 for _ in range(2))
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(pixels))
        + chunk(b"IEND", b"")
    )


def test_a_request_is_answered_from_another_thread():
    asked = []

    def resource(request):
        asked.append((request.kind, request.url))
        if request.url.endswith("red.png"):
            threading.Thread(target=request.complete, args=(red_png(), "image/png")).start()
        else:
            request.fail()

    with erk.App(40, 20, headless=True, embedded_fonts=True, resource=resource) as app:
        app.load_html(
            '<body style="margin: 0"><img src="red.png" style="width: 20px; height: 20px">'
            '<img src="none.png" style="width: 20px; height: 20px">'
        )
        for now in range(1, 200):
            app.tick(now)
            frame = app.frame()
            if frame.rgba[0:4] == bytes([255, 0, 0, 255]):
                break
        assert sorted(asked) == [(ll.RESOURCE_IMAGE, "none.png"), (ll.RESOURCE_IMAGE, "red.png")]
        assert frame.rgba[0:4] == bytes([255, 0, 0, 255])


# The app's life.


def test_a_destroyed_app_says_so():
    app = erk.App(40, 20, headless=True, embedded_fonts=True)
    app.load_html("<p id=p>x</p>")
    element = app.query("#p")
    app.destroy()
    app.destroy()
    with pytest.raises(ValueError, match="destroyed"):
        element.text
    with pytest.raises(ValueError, match="destroyed"):
        app.query("p")


def test_destroy_ends_every_subscription():
    before = ll.callback_count()
    with erk.App(40, 20, headless=True, embedded_fonts=True, log=lambda level, text: None) as app:
        app.load_html("<button>b</button>")
        app.query("button").on("click", print)
        assert ll.callback_count() == before + 2
    assert ll.callback_count() == before


def test_a_headless_app_has_no_window_to_run(app):
    with pytest.raises(erk.PlatformError):
        app.run()
    with pytest.raises(erk.PlatformError):
        app.pump(0)


def test_the_package_exports_erk_hs_keys_and_modifiers():
    assert erk.KEY_ENTER == ll.KEY_ENTER
    assert erk.MOD_SHIFT == ll.MOD_SHIFT
    assert set(erk.EVENTS.values()) == {
        value for name, value in vars(ll).items() if name.startswith("EVENT_")
    }


# DevTools and hot reload.


def test_f12_opens_devtools_and_never_reaches_the_page(app):
    keys = []
    app.query("body").on("keydown", lambda event: keys.append(event.key))
    app.press(erk.KEY_F12)
    assert keys == [erk.KEY_F12]
    app.enable_devtools()
    app.press(erk.KEY_F12)
    app.tick(2)
    app.press(erk.KEY_F12)
    app.press(erk.KEY_F1)
    assert keys == [erk.KEY_F12, erk.KEY_F1]
    app.toggle_devtools()
    app.tick(3)
    with pytest.raises(erk.InvalidArgumentError):
        app.enable_devtools()


def test_a_button_of_the_host_toggles_devtools(app):
    app.enable_devtools(erk.KEY_OTHER)
    toggled = []

    def toggle(event):
        app.toggle_devtools()
        toggled.append(True)

    app.query("#b").on("click", toggle)
    click(app, app.query("#b"))
    app.tick(2)
    assert toggled == [True]


def test_a_changed_style_sheet_keeps_what_was_typed():
    sheets = {"sayfa.css": b"input { color: rgb(255, 0, 0) }"}
    requests = []

    def resource(request):
        requests.append(request.url)
        request.complete(sheets[request.url], "text/css")

    with erk.App(200, 100, headless=True, embedded_fonts=True, resource=resource) as app:
        app.load_html('<link rel="stylesheet" href="sayfa.css"><input id="field">')
        app.tick(1)
        field = app.query("#field")
        field.focus()
        app.type("yazı")
        sheets["sayfa.css"] = b"input { color: rgb(0, 0, 255) }"
        assert app.resource_changed("sayfa.css") is True
        assert app.resource_changed("yok.css") is False
        app.tick(2)
        assert requests == ["sayfa.css", "sayfa.css"]
        assert field.value == "yazı"
        assert "color: rgb(0, 0, 255);" in ll.node_computed_style(app.handle, field.node)

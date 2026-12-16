"""The examples, headless (M6.2): README's hello and TodoMVC.

TodoMVC is driven as the Rust example's test drives it
(crates/erk/tests/todomvc.rs), and the frame halfway through is that
test's golden image, pixel for pixel (M6 plan, decision 11): a binding that
behaved differently would show here. The golden image is the Rust one,
copied in by .github/scripts/stage-python-binding.sh.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

import pytest

import erk

from png_reader import read_rgba, unpremultiply

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "examples"))

import hello  # noqa: E402
import todomvc  # noqa: E402


def headless(width: int, height: int) -> erk.App:
    return erk.App(width, height, headless=True, embedded_fonts=True)


def click(app: erk.App, element: erk.Element) -> None:
    """Click the middle of `element`'s box, and paint the change."""
    box = element.box
    app.click(box.x + box.width / 2, box.y + box.height / 2)
    app.tick(0)


# README's example.


def test_the_readme_shows_hello_py_as_it_is():
    readme = (HERE.parent / "README.md").read_text(encoding="utf-8")
    blocks = re.findall(r"```python\n(.*?)```", readme, re.S)
    assert blocks, "README.md has no python block"
    assert blocks[0] == (HERE.parent / "examples" / "hello.py").read_text(encoding="utf-8")


def test_hello_answers_each_click():
    with headless(360, 160) as app:
        hello.mount(app)
        app.tick(0)
        out = app.query("#out")
        assert out.text == "Henüz gönderilmedi."
        click(app, app.query("#send"))
        assert out.text == "1 kez gönderildi."
        click(app, app.query("#send"))
        assert out.text == "2 kez gönderildi."


# TodoMVC, step by step as the Rust test.


def type_text(app: erk.App, text: str) -> None:
    app.type(text)
    app.tick(0)


def press(app: erk.App, key: int) -> None:
    app.press(key)
    app.tick(0)


def add(app: erk.App, title: str) -> None:
    type_text(app, title)
    press(app, erk.KEY_ENTER)


def shown(app: erk.App) -> list[str]:
    """The titles of the rows shown: a hidden row has no box."""
    titles = []
    for row in app.query_all(".todo"):
        try:
            row.box
        except erk.NotFoundError:
            continue
        titles.append(row.query(".label").text)
    return titles


def row(app: erk.App, title: str) -> erk.Element:
    for found in app.query_all(".todo"):
        if found.query(".label").text == title:
            return found
    raise AssertionError(f"no row {title!r}")


def is_shown(element: erk.Element) -> bool:
    try:
        element.box
    except erk.NotFoundError:
        return False
    return True


def golden_frame(app: erk.App) -> None:
    golden = HERE / "golden" / "todomvc.png"
    assert golden.is_file(), f"no golden image at {golden}: stage the binding"
    width, height, expected = read_rgba(golden.read_bytes())
    frame = app.frame()
    assert (frame.width, frame.height) == (width, height)
    # The frame is premultiplied, the PNG straight, as Rust's to_png makes it.
    actual = unpremultiply(frame.rgba)
    if actual != expected:
        differ = sum(
            1 for at in range(0, len(expected), 4) if actual[at : at + 4] != expected[at : at + 4]
        )
        pytest.fail(f"the frame differs from Rust's golden image in {differ} pixels")


def test_todomvc_is_the_rust_one_pixel_for_pixel():
    before = erk.lowlevel.callback_count()
    with headless(520, 560) as app:
        todos = todomvc.Todos(app)
        app.tick(0)
        field = app.query(".new-todo")
        counter = app.query(".todo-count")
        # Nothing yet: no footer.
        assert not is_shown(app.query(".footer"))

        # Typing goes to the field once it has the focus.
        click(app, field)
        add(app, "Süt al")
        add(app, "Ekmek")
        # White space alone is no task.
        type_text(app, "   ")
        press(app, erk.KEY_ENTER)
        # Backspace takes back what was typed.
        type_text(app, "Kitap okx")
        press(app, erk.KEY_BACKSPACE)
        add(app, "u")
        assert [todo.title for todo in todos.todos] == ["Süt al", "Ekmek", "Kitap oku"]
        assert shown(app) == ["Süt al", "Ekmek", "Kitap oku"]
        assert counter.text == "3 görev kaldı"
        assert field.text == "Ne yapılacak?"

        # Tick one off; the clear button appears.
        ekmek = row(app, "Ekmek")
        click(app, ekmek.query(".toggle"))
        assert "completed" in ekmek.classes
        assert counter.text == "2 görev kaldı"
        assert is_shown(app.query(".clear-completed"))

        # The click took the focus from the field: typing goes nowhere
        # until the field has it again.
        type_text(app, "kayıp")
        assert field.text == "Ne yapılacak?"
        click(app, field)
        # A task half typed, one ticked off: the golden image.
        type_text(app, "Yeni gö")
        assert field.text == "Yeni gö"
        golden_frame(app)
        press(app, erk.KEY_ESCAPE)
        assert field.text == "Ne yapılacak?"

        # The filters.
        click(app, app.query("#active"))
        assert todos.filter == "active"
        assert shown(app) == ["Süt al", "Kitap oku"]
        click(app, app.query("#completed"))
        assert shown(app) == ["Ekmek"]
        assert "selected" in app.query("#completed").classes
        assert "selected" not in app.query("#all").classes
        click(app, app.query("#all"))
        assert shown(app) == ["Süt al", "Ekmek", "Kitap oku"]

        # Remove one, then clear the completed one.
        click(app, row(app, "Süt al").query(".destroy"))
        assert shown(app) == ["Ekmek", "Kitap oku"]
        click(app, app.query(".clear-completed"))
        assert [todo.title for todo in todos.todos] == ["Kitap oku"]
        assert shown(app) == ["Kitap oku"]
        assert counter.text == "1 görev kaldı"
        assert not is_shown(app.query(".clear-completed"))

        # The last one, and the footer goes with it.
        click(app, row(app, "Kitap oku").query(".destroy"))
        assert todos.todos == []
        assert not is_shown(app.query(".footer"))
        # The rows' subscriptions went with them: only the page's own are
        # left (the field's, the clear button's and three filters').
        assert erk.lowlevel.callback_count() == before + 5
    assert erk.lowlevel.callback_count() == before

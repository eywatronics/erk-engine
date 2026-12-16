"""The window's cases, one per process (test_window.py runs them): winit
allows one event loop in a process, and wants it on the main thread.

    python window_cases.py <case>

Each prints its name and "ok" when it held.
"""

from __future__ import annotations

import signal
import sys
import threading
import time

import erk

PAGE = '<body style="margin: 0"><p>pencere</p></body>'


def window() -> erk.App:
    app = erk.App(240, 120, title="erk python test")
    app.load_html(PAGE)
    return app


def settle(app: erk.App) -> None:
    """Open the window and let the events of its opening pass: until three
    turns in a row wait out their 0.05 s. A fixed count of turns was not
    enough under Xvfb, where the opening's events kept coming after a
    second."""
    deadline = time.monotonic() + 15
    quiet = 0
    while quiet < 3:
        assert time.monotonic() < deadline, "the window never went idle"
        start = time.monotonic()
        assert app.pump(0.05)
        quiet = quiet + 1 if time.monotonic() - start >= 0.04 else 0


def run_returns_when_closed() -> None:
    """`run` pumps until the window closes, here from another thread's
    posted work."""
    with window() as app:
        threading.Timer(0.5, app.post, args=(app.close,)).start()
        start = time.monotonic()
        app.run()
        assert time.monotonic() - start < 30
        # Closed for good: a turn says so at once.
        assert app.pump(None) is False


def ctrl_c_closes_the_window() -> None:
    """SIGINT, as Ctrl+C sends it, is handled between turns: it closes the
    window and `run` returns, within a turn or two of the signal. It comes
    once the window is idle: while it opens, events end every turn anyway,
    and a turn with no limit would let the signal through too."""
    with window() as app:
        settle(app)
        sent: list[float] = []

        def interrupt() -> None:
            sent.append(time.monotonic())
            signal.raise_signal(signal.SIGINT)

        threading.Timer(0.5, interrupt).start()
        app.run()
        # A turn with no limit would wait for the window's next event.
        assert time.monotonic() - sent[0] < 2, time.monotonic() - sent[0]
        assert app.pump(0) is False


def a_turn_waits_as_long_as_it_is_told() -> None:
    """The timeout crosses as nanoseconds: turns of 0.2 s for 1.5 s are a
    handful, and turns without a limit are few while waiting for posted
    work. Counted, not timed one by one: under Xvfb a settled window
    still gets bursts of events, each ending a turn at once (five turns
    once took 0.8 ms). A turn that did not wait would spin tens of
    thousands of times."""
    with window() as app:
        settle(app)
        start = time.monotonic()
        turns = 0
        while time.monotonic() - start < 1.5:
            assert app.pump(0.2)
            turns += 1
        assert turns < 300, turns

        woken = threading.Event()
        threading.Timer(0.3, app.post, args=(woken.set,)).start()
        start = time.monotonic()
        turns = 0
        while not woken.is_set():
            assert app.pump(None)
            turns += 1
        waited = time.monotonic() - start
        assert turns < 300, turns
        assert 0.25 <= waited < 30, waited

        app.close()
        while app.pump(0.05):
            pass


def an_exception_comes_out_of_run() -> None:
    """A callback's exception ends `run`, raised from it."""
    with window() as app:

        def broken() -> None:
            raise LookupError("from the window")

        threading.Timer(0.5, app.post, args=(broken,)).start()
        try:
            app.run()
        except LookupError as error:
            assert str(error) == "from the window"
        else:
            raise AssertionError("run returned")
        app.close()
        while app.pump(0.05):
            pass


CASES = {
    case.__name__: case
    for case in (
        run_returns_when_closed,
        ctrl_c_closes_the_window,
        a_turn_waits_as_long_as_it_is_told,
        an_exception_comes_out_of_run,
    )
}

if __name__ == "__main__":
    name = sys.argv[1]
    CASES[name]()
    print(name, "ok")

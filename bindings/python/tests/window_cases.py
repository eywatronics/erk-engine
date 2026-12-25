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


def window(**options) -> erk.App:
    app = erk.App(240, 120, title="erk python test", **options)
    app.load_html(PAGE)
    return app


# Erk says how it draws a window once its GPU path has started or failed
# (an Info message); asked for the CPU it never tries the GPU and says
# nothing. Starting the GPU took 3.7 s with DX12 and 1.8 s with GL on the
# machine these cases were written on.
RASTER = ("drawing on the GPU: ", "drawing on the CPU: ")


def painted(app: erk.App) -> int:
    """How many frames the window has painted: none until its first."""
    try:
        return erk.lowlevel.last_frame_timings(app.handle).frame
    except erk.lowlevel.NotFoundError:
        return 0


def raster_messages(**options) -> tuple[list[str], int]:
    """Open a window with `options` and turn it until it says how it draws
    and has painted, or for 10 s; the raster messages and how many frames
    it painted. Without a GPU the message can come before the first
    frame."""
    messages: list[str] = []

    def log(_level: int, message: str) -> None:
        if message.startswith(RASTER):
            messages.append(message)

    with window(log=log, log_level=erk.lowlevel.LOG_INFO, **options) as app:
        deadline = time.monotonic() + 10
        while (not messages or not painted(app)) and time.monotonic() < deadline:
            assert app.pump(0.05)
        frames = painted(app)
        app.close()
        while app.pump(0.05):
            pass
    return messages, frames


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


# Fewer turns than this in 1.5 s, the mean turn at least 1.5 ms: what a
# turn that waits keeps to. On CI a burst of Xvfb events once ended 399
# turns; a turn that does not wait took 110,000 to 340,000, and turns of
# 0.2 s passed as 200 us took 6,400 on Linux and 2,700 on Windows, where
# winit's timer stretches such a wait to about 0.55 ms.
TURNS = 1000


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
    handful (8 to 13 on CI), and turns without a limit are few while
    waiting for posted work. Counted, not timed one by one: under Xvfb a
    settled window still gets bursts of events, each ending a turn at once
    (five turns once took 0.8 ms, 399 turns once came in 1.5 s). TURNS is
    2.5 times the largest burst seen and below the count of a turn that
    waits microseconds or not at all."""
    with window() as app:
        settle(app)
        start = time.monotonic()
        turns = 0
        while time.monotonic() - start < 1.5:
            assert app.pump(0.2)
            turns += 1
        assert turns < TURNS, turns

        woken = threading.Event()
        threading.Timer(0.3, app.post, args=(woken.set,)).start()
        start = time.monotonic()
        turns = 0
        while not woken.is_set():
            assert app.pump(None)
            turns += 1
        waited = time.monotonic() - start
        assert turns < TURNS, turns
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


def a_window_tries_the_gpu_by_default() -> None:
    """Without `cpu`, Erk starts its GPU path and says how it went."""
    messages, frames = raster_messages()
    assert messages, "no word of the GPU in 10 s"
    assert frames > 0


def cpu_draws_on_the_cpu() -> None:
    """With `cpu=True` the GPU is never tried: no word of it in 10 s, and
    the window paints."""
    messages, frames = raster_messages(cpu=True)
    assert messages == [], messages
    assert frames > 0


def gl_draws_through_opengl() -> None:
    """With `gl=True` the GPU path, where it starts, is OpenGL's."""
    messages, frames = raster_messages(gl=True)
    assert messages, "no word of the GPU in 10 s"
    if messages[0].startswith(RASTER[0]):
        assert messages[0].endswith("(Gl)"), messages
    assert frames > 0


CASES = {
    case.__name__: case
    for case in (
        run_returns_when_closed,
        ctrl_c_closes_the_window,
        a_turn_waits_as_long_as_it_is_told,
        an_exception_comes_out_of_run,
        a_window_tries_the_gpu_by_default,
        cpu_draws_on_the_cpu,
        gl_draws_through_opengl,
    )
}

if __name__ == "__main__":
    name = sys.argv[1]
    CASES[name]()
    print(name, "ok")

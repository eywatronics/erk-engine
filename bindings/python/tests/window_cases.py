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


def turn_census() -> None:
    """TEMPORARY: how turns of 0.2 s and turns of 0 s are spread under CI."""
    born = time.monotonic()
    raster_at = [float("nan")]

    def log(_level: int, message: str) -> None:
        if message.startswith(RASTER):
            raster_at[0] = time.monotonic()

    with window(log=log, log_level=erk.lowlevel.LOG_INFO) as app:
        settle(app)
        settled = time.monotonic()
        out = [f"settled at {(settled - born) * 1000:.0f} ms"]
        for round_ in range(3):
            start = time.monotonic()
            short: list[float] = []
            buckets = [0, 0, 0, 0, 0]
            turns = 0
            while time.monotonic() - start < 1.5:
                s = time.monotonic()
                app.pump(0.2)
                d = (time.monotonic() - s) * 1000
                turns += 1
                buckets[0 if d < 1 else 1 if d < 10 else 2 if d < 100 else 3 if d < 190 else 4] += 1
                if d < 10:
                    short.append((s - start) * 1000)
            zero = time.monotonic()
            spins = 0
            while time.monotonic() - zero < 1.5:
                app.pump(0)
                spins += 1
            span = f"{short[0]:.0f}..{short[-1]:.0f} ms" if short else "-"
            out.append(
                f"round {round_}: {turns} turns [<1 <10 <100 <190 >=190 ms] = "
                f"[{' '.join(map(str, buckets))}], short turns at {span}; pump(0) {spins} turns"
            )
        out.append(f"raster message at {(raster_at[0] - settled) * 1000:.0f} ms after settling")
        print(f"CENSUS {sys.platform} python: {'; '.join(out)}")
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
        a_window_tries_the_gpu_by_default,
        cpu_draws_on_the_cpu,
        gl_draws_through_opengl,
    )
}
CENSUS = {"turn_census": turn_census}

if __name__ == "__main__":
    name = sys.argv[1]
    {**CASES, **CENSUS}[name]()
    print(name, "ok")

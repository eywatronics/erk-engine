"""The window, pumped from Python (M6.2): `App.run`, Ctrl+C, the turn's
timeout, and an exception out of `run`. Each case runs in a process of its
own (window_cases.py), with the same `erk` these tests import.

A window needs a display. CI has one on Linux (Xvfb) and Windows and sets
ERK_WINDOW_TESTS=1 there; elsewhere the cases are skipped. On CI's Linux and
Windows they may not be: a missing ERK_WINDOW_TESTS fails instead of skipping.
"""

from __future__ import annotations

import os
import subprocess
import sys
from pathlib import Path

import pytest

import erk
from window_cases import CASES

HERE = Path(__file__).resolve().parent

if os.environ.get("ERK_WINDOW_TESTS") != "1":
    if os.environ.get("CI") and sys.platform in ("linux", "win32"):
        raise RuntimeError("CI runs the window cases on Linux and Windows: set ERK_WINDOW_TESTS=1")
    pytest.skip("needs a display: set ERK_WINDOW_TESTS=1", allow_module_level=True)


@pytest.mark.parametrize("case", sorted(CASES))
def test_window(case):
    env = dict(os.environ)
    env["PYTHONPATH"] = os.pathsep.join(
        [str(Path(erk.__file__).resolve().parent.parent), env.get("PYTHONPATH", "")]
    )
    done = subprocess.run(
        [sys.executable, str(HERE / "window_cases.py"), case],
        capture_output=True,
        text=True,
        timeout=120,
        env=env,
    )
    assert done.returncode == 0, done.stdout + done.stderr
    assert f"{case} ok" in done.stdout


def test_turn_census():
    """TEMPORARY: the turn census, five processes, its numbers in the failure."""
    env = dict(os.environ)
    env["PYTHONPATH"] = os.pathsep.join(
        [str(Path(erk.__file__).resolve().parent.parent), env.get("PYTHONPATH", "")]
    )
    lines = []
    for _ in range(5):
        done = subprocess.run(
            [sys.executable, str(HERE / "window_cases.py"), "turn_census"],
            capture_output=True,
            text=True,
            timeout=120,
            env=env,
        )
        census = "".join(line for line in done.stdout.splitlines() if line.startswith("CENSUS"))
        lines.append(f"{done.returncode} {census}{'' if done.returncode == 0 else done.stderr}")
    import tempfile

    folder = os.environ.get("RUNNER_TEMP", tempfile.gettempdir())
    with open(os.path.join(folder, "erk-census.txt"), "a", encoding="utf8") as file:
        file.write("\n".join(lines) + "\n")

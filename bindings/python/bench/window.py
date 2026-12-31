"""The README example's window (examples/hello.py), for the host languages'
memory measurement (M6.6, tests/hosts/memory.ps1): the same page, the same
mount, the same 360 x 160 window, drawn as asked.

    python bench/window.py          # on the GPU where there is one
    python bench/window.py --cpu    # on the CPU
    python bench/window.py --gl     # through OpenGL
    python bench/window.py --bare   # Python alone: no Erk, sleeps

`--bare` never imports erk: it is the interpreter's own share, measured
with the same wait as the window.
"""

from __future__ import annotations

import sys
from pathlib import Path


def main() -> None:
    mode = sys.argv[1] if len(sys.argv) > 1 else ""
    if mode not in ("", "--cpu", "--gl", "--bare"):
        raise SystemExit("usage: window.py [--cpu | --gl | --bare]")
    if mode == "--bare":
        import time

        time.sleep(3600)
        return

    # The binding beside bench/, as b21.py finds it, and the example.
    package = Path(__file__).resolve().parent.parent
    sys.path[:0] = [str(package), str(package / "examples")]
    import erk
    from hello import mount

    with erk.App(
        width=360, height=160, title="Merhaba Erk", cpu=mode == "--cpu", gl=mode == "--gl"
    ) as app:
        mount(app)
        app.enable_devtools()  # F12, as the example
        app.run()


if __name__ == "__main__":
    main()

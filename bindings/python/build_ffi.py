"""Generate erk/_erk_cffi.py, cffi's description of the C ABI, from erk.h.

cffi's out-of-line ABI mode: the declarations are parsed here, once, and
written out as a plain Python module that loads the library with dlopen.
No C compiler runs, at build time or install time, and importing erk does
not parse the header again (parsing it takes about half a second).

The declarations are erk.h itself, not a copy written by hand: its
preprocessor lines are dropped, keeping integer #defines (the constants),
and the C++ guard around the functions with them. Run from this
directory, with erk/erk.h beside the package's code:

    python build_ffi.py
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
HEADER = HERE / "erk" / "erk.h"

_DEFINE = re.compile(r"#define ERK_[A-Z0-9_]+ -?[0-9]+")


def cdef_from_header(text: str) -> str:
    """erk.h's declarations in the subset of C that cffi parses."""
    lines = []
    in_cplusplus = False
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("#ifdef __cplusplus"):
            in_cplusplus = True
            continue
        if in_cplusplus:
            if stripped.startswith("#endif"):
                in_cplusplus = False
            continue
        if stripped.startswith("#"):
            if _DEFINE.fullmatch(stripped):
                lines.append(stripped)
            elif not stripped.startswith(("#ifndef ERK_H", "#define ERK_H", "#endif",
                                          "#include <stddef.h>", "#include <stdint.h>")):
                raise ValueError(f"erk.h has a preprocessor line cffi cannot take: {stripped}")
            continue
        lines.append(line)
    if in_cplusplus:
        raise ValueError("erk.h's C++ guard is not closed")
    return "\n".join(lines)


def main() -> int:
    import cffi

    builder = cffi.FFI()
    builder.cdef(cdef_from_header(HEADER.read_text(encoding="utf-8")))
    builder.set_source("erk._erk_cffi", None)
    builder.compile(tmpdir=str(HERE))
    return 0


if __name__ == "__main__":
    sys.exit(main())

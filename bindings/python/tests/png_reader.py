"""Just enough PNG to read a golden image: 8-bit RGBA, not interlaced, as
Erk's `Frame::to_png` writes them. The standard library has zlib and no
PNG, and a test dependency for this is not worth it."""

from __future__ import annotations

import struct
import zlib

SIGNATURE = b"\x89PNG\r\n\x1a\n"


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c


def _f32(value: float) -> float:
    return struct.unpack("<f", struct.pack("<f", value))[0]


def unpremultiply(rgba: bytes) -> bytes:
    """Premultiplied RGBA8 as Erk's PNGs store it straight: vello_common's
    `Pixmap::take_unpremultiplied`, whose arithmetic is f32's. Each step is
    rounded to f32 here; rounding f64's exact sum, product or quotient of
    f32 values to f32 gives f32's own result (53 >= 2 * 24 + 2)."""
    out = bytearray(rgba)
    for at in range(3, len(out), 4):
        alpha = out[at]
        if alpha in (0, 255):
            continue
        scale = _f32(255.0 / alpha)
        for channel in range(at - 3, at):
            out[channel] = int(_f32(_f32(out[channel] * scale) + 0.5))
    return bytes(out)


def read_rgba(data: bytes) -> tuple[int, int, bytes]:
    """(width, height, straight RGBA8 row by row) of a PNG."""
    if not data.startswith(SIGNATURE):
        raise ValueError("not a PNG")
    at = len(SIGNATURE)
    header = None
    compressed = bytearray()
    while at < len(data):
        (length,) = struct.unpack(">I", data[at : at + 4])
        kind = data[at + 4 : at + 8]
        body = data[at + 8 : at + 8 + length]
        at += 12 + length
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            compressed += body
        elif kind == b"IEND":
            break
    if header is None:
        raise ValueError("no IHDR")
    width, height, depth, color, _compression, _filter, interlace = header
    if (depth, color, interlace) != (8, 6, 0):
        raise ValueError(f"only 8-bit RGBA without interlacing, not {header}")
    raw = zlib.decompress(bytes(compressed))
    stride = width * 4
    out = bytearray(stride * height)
    previous = bytearray(stride)
    for y in range(height):
        start = y * (stride + 1)
        method = raw[start]
        line = bytearray(raw[start + 1 : start + 1 + stride])
        for x in range(stride):
            left = line[x - 4] if x >= 4 else 0
            up = previous[x]
            corner = previous[x - 4] if x >= 4 else 0
            if method == 1:
                line[x] = (line[x] + left) & 0xFF
            elif method == 2:
                line[x] = (line[x] + up) & 0xFF
            elif method == 3:
                line[x] = (line[x] + (left + up) // 2) & 0xFF
            elif method == 4:
                line[x] = (line[x] + _paeth(left, up, corner)) & 0xFF
            elif method != 0:
                raise ValueError(f"filter {method}")
        out[y * stride : (y + 1) * stride] = line
        previous = line
    return width, height, bytes(out)

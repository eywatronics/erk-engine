// The golden images' decoder and unpremultiplying, on their own: the
// TodoMVC image uses only three of PNG's five filters and few pixels that
// are not opaque, so the examples' test alone would not see every fault.

import assert from "node:assert/strict";
import { deflateSync } from "node:zlib";
import { test } from "node:test";

import { decodePng, unpremultiply } from "./png.ts";

/** An 8-bit RGBA PNG of `rgba`, row y filtered with filter y % 5, each
 * filter as the PNG specification writes it. */
function encode(width: number, height: number, rgba: Uint8Array): Uint8Array {
  const stride = width * 4;
  const raw: number[] = [];
  const at = (x: number, y: number) => (x < 0 || y < 0 ? 0 : rgba[y * stride + x]);
  for (let y = 0; y < height; y++) {
    const filter = y % 5;
    raw.push(filter);
    for (let x = 0; x < stride; x++) {
      const [a, b, c] = [at(x - 4, y), at(x, y - 1), at(x - 4, y - 1)];
      const p = a + b - c;
      const paeth =
        Math.abs(p - a) <= Math.abs(p - b) && Math.abs(p - a) <= Math.abs(p - c)
          ? a
          : Math.abs(p - b) <= Math.abs(p - c)
            ? b
            : c;
      const predicted = [0, a, b, Math.floor((a + b) / 2), paeth][filter];
      raw.push((at(x, y) - predicted + 256) % 256);
    }
  }
  const u32 = (n: number) => [(n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255];
  const bytes: number[] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  const chunk = (kind: string, body: number[]) => {
    // The decoder does not check CRCs: zeros will do.
    bytes.push(...u32(body.length), ...[...kind].map((ch) => ch.charCodeAt(0)), ...body, 0, 0, 0, 0);
  };
  chunk("IHDR", [...u32(width), ...u32(height), 8, 6, 0, 0, 0]);
  chunk("IDAT", [...deflateSync(new Uint8Array(raw))]);
  chunk("IEND", []);
  return new Uint8Array(bytes);
}

test("the decoder undoes each of PNG's five filters", () => {
  const [width, height] = [7, 10];
  const rgba = new Uint8Array(width * height * 4);
  // Not smooth, so that every predictor is wrong by something.
  let seed = 12345;
  for (let i = 0; i < rgba.length; i++) {
    seed = (seed * 1103515245 + 12345) % 2 ** 31;
    rgba[i] = seed >>> 23;
  }
  const decoded = decodePng(encode(width, height, rgba));
  assert.deepEqual([decoded.width, decoded.height], [width, height]);
  assert.deepEqual(decoded.rgba, rgba);
});

test("unpremultiplying is float32's, as Erk's PNGs are", () => {
  // Where float32 and doubles round differently: 7 of 14 is 127 in float32
  // (vello_common's arithmetic), 128 in doubles.
  const cases: Array<[number, number, number]> = [
    [7, 14, 127],
    [25, 50, 128],
    [45, 50, 230],
    [0, 0, 0],
    [200, 255, 200],
  ];
  for (const [colour, alpha, straight] of cases) {
    const [r, g, b, a] = unpremultiply(new Uint8Array([colour, colour, colour, alpha]));
    assert.deepEqual([r, g, b, a], [straight, straight, straight, alpha], `${colour} of ${alpha}`);
  }
});

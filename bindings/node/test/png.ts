// PNGs for the tests: a 2x2 red one made here (resource requests are
// answered with it), and a decoder for the golden images.

import { deflateSync, inflateSync } from "node:zlib";

function crc32(bytes: Uint8Array): number {
  let crc = 0xffffffff;
  for (const byte of bytes) {
    crc ^= byte;
    for (let k = 0; k < 8; k++) {
      crc = crc & 1 ? (crc >>> 1) ^ 0xedb88320 : crc >>> 1;
    }
  }
  return (crc ^ 0xffffffff) >>> 0;
}

export function redPng(): Uint8Array {
  const parts: number[] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  const u32 = (n: number) => [(n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255];
  const chunk = (kind: string, body: number[]) => {
    const typed = new Uint8Array([...kind].map((c) => c.charCodeAt(0)).concat(body));
    parts.push(...u32(body.length), ...typed, ...u32(crc32(typed)));
  };
  chunk("IHDR", [...u32(2), ...u32(2), 8, 2, 0, 0, 0]);
  const row = [0, 255, 0, 0, 255, 0, 0];
  chunk("IDAT", [...deflateSync(new Uint8Array([...row, ...row]))]);
  chunk("IEND", []);
  return new Uint8Array(parts);
}

/** An 8-bit RGBA, non-interlaced PNG (Erk's golden images) as it is
 * stored: straight RGBA, row by row. */
export function decodePng(file: Uint8Array): { width: number; height: number; rgba: Uint8Array } {
  const view = new DataView(file.buffer, file.byteOffset, file.byteLength);
  let width = 0;
  let height = 0;
  const data: Uint8Array[] = [];
  for (let at = 8; at < file.length; ) {
    const length = view.getUint32(at);
    const kind = String.fromCharCode(...file.subarray(at + 4, at + 8));
    const body = file.subarray(at + 8, at + 8 + length);
    if (kind === "IHDR") {
      width = view.getUint32(at + 8);
      height = view.getUint32(at + 12);
      const [depth, colour, , , interlace] = body.subarray(8, 13);
      if (depth !== 8 || colour !== 6 || interlace !== 0) {
        throw new Error(`not 8-bit RGBA without interlacing: ${depth}, ${colour}, ${interlace}`);
      }
    } else if (kind === "IDAT") {
      data.push(body);
    }
    at += 12 + length;
  }
  const raw = inflateSync(Buffer.concat(data));
  const stride = width * 4;
  const rgba = new Uint8Array(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    const line = raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1));
    for (let x = 0; x < stride; x++) {
      const left = x >= 4 ? rgba[y * stride + x - 4] : 0;
      const up = y > 0 ? rgba[(y - 1) * stride + x] : 0;
      const corner = x >= 4 && y > 0 ? rgba[(y - 1) * stride + x - 4] : 0;
      let predicted: number;
      switch (filter) {
        case 0:
          predicted = 0;
          break;
        case 1:
          predicted = left;
          break;
        case 2:
          predicted = up;
          break;
        case 3:
          predicted = (left + up) >> 1;
          break;
        case 4: {
          const p = left + up - corner;
          const [pa, pb, pc] = [Math.abs(p - left), Math.abs(p - up), Math.abs(p - corner)];
          predicted = pa <= pb && pa <= pc ? left : pb <= pc ? up : corner;
          break;
        }
        default:
          throw new Error(`filter ${filter}`);
      }
      rgba[y * stride + x] = (line[x] + predicted) & 255;
    }
  }
  return { width, height, rgba };
}

/** Premultiplied RGBA8 as Erk's PNGs store it straight: vello_common's
 * Pixmap::take_unpremultiplied, whose arithmetic is float32's (each step
 * rounded with Math.fround; the conversion to a byte truncates). */
export function unpremultiply(rgba: Uint8Array): Uint8Array {
  const out = rgba.slice();
  for (let at = 3; at < out.length; at += 4) {
    const alpha = out[at];
    if (alpha === 0 || alpha === 255) {
      continue;
    }
    const scale = Math.fround(255 / alpha);
    for (let channel = at - 3; channel < at; channel++) {
      out[channel] = Math.trunc(Math.fround(Math.fround(out[channel] * scale) + 0.5));
    }
  }
  return out;
}

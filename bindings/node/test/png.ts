// A 2x2 red PNG, made here: the tests answer resource requests with it.

import { deflateSync } from "node:zlib";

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

// macOS 正本 icon.icns から Windows マルチ解像度 icon.ico (16/32/48/64 DIB + 256 PNG) を生成する契約テスト。
import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { buildIcoFromIcns, parseIcoDirectory } from "./build-ico";

const HERE = dirname(fileURLToPath(import.meta.url));
const ICNS_PATH = join(HERE, "../../apps/desktop/native/assets/icon.icns");

describe("Windows multi-resolution ICO builder", () => {
  test("generates valid 16/32/48/64 DIB + 256 PNG entries from official icon.icns", () => {
    const icnsBytes = readFileSync(ICNS_PATH);
    const icoBytes = buildIcoFromIcns(icnsBytes);

    // ICONDIR header: reserved=0, type=1 (ICO), count=5
    expect(icoBytes.readUInt16LE(0)).toBe(0);
    expect(icoBytes.readUInt16LE(2)).toBe(1);
    expect(icoBytes.readUInt16LE(4)).toBe(5);

    const entries = parseIcoDirectory(icoBytes);
    expect(entries.map((e) => [e.width, e.height, e.format])).toEqual([
      [16, 16, "dib"],
      [32, 32, "dib"],
      [48, 48, "dib"],
      [64, 64, "dib"],
      [256, 256, "png"],
    ]);

    for (const entry of entries) {
      expect(entry.bitCount).toBe(32);
      expect(entry.planes).toBe(1);
      expect(entry.offset + entry.byteLength).toBeLessThanOrEqual(icoBytes.length);
      if (entry.format === "dib") {
        // BITMAPINFOHEADER size=40, width=w, height=2*h (XOR + AND mask), bitCount=32
        const slice = icoBytes.subarray(entry.offset, entry.offset + entry.byteLength);
        expect(slice.readUInt32LE(0)).toBe(40);
        expect(slice.readInt32LE(4)).toBe(entry.width);
        expect(slice.readInt32LE(8)).toBe(entry.height * 2);
        expect(slice.readUInt16LE(12)).toBe(1);
        expect(slice.readUInt16LE(14)).toBe(32);
      } else {
        const slice = icoBytes.subarray(entry.offset, entry.offset + entry.byteLength);
        expect(slice[0]).toBe(0x89);
        expect(slice.subarray(1, 4).toString()).toBe("PNG");
        expect(slice.readUInt32BE(16)).toBe(256);
        expect(slice.readUInt32BE(20)).toBe(256);
      }
    }
  });
});

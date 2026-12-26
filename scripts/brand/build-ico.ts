#!/usr/bin/env bun
/**
 * `apps/desktop/native/assets/icon.icns` 内の無劣化 PNG チャンクから
 * Windows 用マルチ解像度 `apps/desktop/native/assets/icon.ico`
 * （16x16 / 32x32 / 48x48 / 64x64 32-bit BGRA DIB + 256x256 PNG）を生成する。
 *
 * 実行:
 *   bun scripts/brand/build-ico.ts
 */
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { inflateSync } from "node:zlib";

const HERE = dirname(fileURLToPath(import.meta.url));
export const DEFAULT_ICNS_PATH = resolve(HERE, "../../apps/desktop/native/assets/icon.icns");
export const DEFAULT_ICO_PATH = resolve(HERE, "../../apps/desktop/native/assets/icon.ico");

export interface IcoDirectoryEntry {
  width: number;
  height: number;
  planes: number;
  bitCount: number;
  byteLength: number;
  offset: number;
  format: "dib" | "png";
}

function extractPngChunksFromIcns(icns: Buffer): Map<number, Buffer> {
  if (icns.length < 8 || icns.subarray(0, 4).toString("ascii") !== "icns") {
    throw new Error("有効な ICNS ファイルではありません");
  }
  const bySize = new Map<number, Buffer>();
  let offset = 8;
  while (offset + 8 <= icns.length) {
    const chunkLen = icns.readUInt32BE(offset + 4);
    if (chunkLen < 8 || offset + chunkLen > icns.length) break;
    const payload = icns.subarray(offset + 8, offset + chunkLen);
    if (
      payload.length > 24 &&
      payload[0] === 0x89 &&
      payload[1] === 0x50 &&
      payload[2] === 0x4e &&
      payload[3] === 0x47
    ) {
      const w = payload.readUInt32BE(16);
      const h = payload.readUInt32BE(20);
      if (w === h && !bySize.has(w)) {
        bySize.set(w, Buffer.from(payload));
      }
    }
    offset += chunkLen;
  }
  return bySize;
}

function paethPredictor(a: number, b: number, c: number): number {
  const p = a + b - c;
  const pa = Math.abs(p - a);
  const pb = Math.abs(p - b);
  const pc = Math.abs(p - c);
  if (pa <= pb && pa <= pc) return a;
  if (pb <= pc) return b;
  return c;
}

/** 8-bit non-interlaced RGBA (colorType=6) PNG を RGBA ピクセル配列へ展開する。 */
function decodeRgbaPng(png: Buffer): { width: number; height: number; rgba: Uint8Array } {
  let width = 0;
  let height = 0;
  const idatParts: Buffer[] = [];
  let offset = 8;
  while (offset + 8 <= png.length) {
    const len = png.readUInt32BE(offset);
    const type = png.subarray(offset + 4, offset + 8).toString("ascii");
    const data = png.subarray(offset + 8, offset + 8 + len);
    if (type === "IHDR") {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      const bitDepth = data[8];
      const colorType = data[9];
      const interlace = data[12];
      if (bitDepth !== 8 || colorType !== 6 || interlace !== 0) {
        throw new Error(
          `未対応の PNG 形式です (bitDepth=${bitDepth}, colorType=${colorType}, interlace=${interlace})`,
        );
      }
    } else if (type === "IDAT") {
      idatParts.push(data);
    } else if (type === "IEND") {
      break;
    }
    offset += 12 + len;
  }
  if (width <= 0 || height <= 0 || idatParts.length === 0) {
    throw new Error("PNG の IHDR / IDAT が不正です");
  }

  const inflated = inflateSync(Buffer.concat(idatParts));
  const stride = width * 4;
  if (inflated.length < height * (1 + stride)) {
    throw new Error("PNG 展開データの長さが不足しています");
  }

  const rgba = new Uint8Array(width * height * 4);
  for (let y = 0; y < height; y++) {
    const filter = inflated[y * (1 + stride)];
    const srcRow = y * (1 + stride) + 1;
    const dstRow = y * stride;
    const prevRow = (y - 1) * stride;

    for (let i = 0; i < stride; i++) {
      const raw = inflated[srcRow + i];
      const left = i >= 4 ? rgba[dstRow + i - 4] : 0;
      const up = y > 0 ? rgba[prevRow + i] : 0;
      const upLeft = y > 0 && i >= 4 ? rgba[prevRow + i - 4] : 0;
      let recon = raw;
      switch (filter) {
        case 0:
          recon = raw;
          break;
        case 1:
          recon = (raw + left) & 0xff;
          break;
        case 2:
          recon = (raw + up) & 0xff;
          break;
        case 3:
          recon = (raw + ((left + up) >> 1)) & 0xff;
          break;
        case 4:
          recon = (raw + paethPredictor(left, up, upLeft)) & 0xff;
          break;
        default:
          throw new Error(`未知の PNG フィルタ種別です: ${filter}`);
      }
      rgba[dstRow + i] = recon;
    }
  }
  return { width, height, rgba };
}

/** 面積平均（premultiplied alpha 加重）で正方形 RGBA 画像を縮小する。 */
function downscaleSquareRgba(src: Uint8Array, srcSize: number, dstSize: number): Uint8Array {
  if (srcSize === dstSize) return new Uint8Array(src);
  const dst = new Uint8Array(dstSize * dstSize * 4);
  const scale = srcSize / dstSize;

  for (let dy = 0; dy < dstSize; dy++) {
    const sy0 = dy * scale;
    const sy1 = (dy + 1) * scale;
    const iy0 = Math.floor(sy0);
    const iy1 = Math.min(srcSize - 1, Math.ceil(sy1) - 1);

    for (let dx = 0; dx < dstSize; dx++) {
      const sx0 = dx * scale;
      const sx1 = (dx + 1) * scale;
      const ix0 = Math.floor(sx0);
      const ix1 = Math.min(srcSize - 1, Math.ceil(sx1) - 1);

      let sumWeight = 0;
      let sumPremulR = 0;
      let sumPremulG = 0;
      let sumPremulB = 0;
      let sumA = 0;

      for (let sy = iy0; sy <= iy1; sy++) {
        const wy = Math.min(sy + 1, sy1) - Math.max(sy, sy0);
        for (let sx = ix0; sx <= ix1; sx++) {
          const wx = Math.min(sx + 1, sx1) - Math.max(sx, sx0);
          const w = wx * wy;
          const idx = (sy * srcSize + sx) * 4;
          const a = src[idx + 3] / 255;
          sumWeight += w;
          sumA += src[idx + 3] * w;
          sumPremulR += src[idx] * a * w;
          sumPremulG += src[idx + 1] * a * w;
          sumPremulB += src[idx + 2] * a * w;
        }
      }

      const outIdx = (dy * dstSize + dx) * 4;
      const avgA = sumWeight > 0 ? sumA / sumWeight : 0;
      const alphaNorm = avgA / 255;
      if (alphaNorm > 1e-6 && sumWeight > 0) {
        dst[outIdx] = Math.min(255, Math.round(sumPremulR / (sumWeight * alphaNorm)));
        dst[outIdx + 1] = Math.min(255, Math.round(sumPremulG / (sumWeight * alphaNorm)));
        dst[outIdx + 2] = Math.min(255, Math.round(sumPremulB / (sumWeight * alphaNorm)));
        dst[outIdx + 3] = Math.min(255, Math.round(avgA));
      }
    }
  }
  return dst;
}

/** Win32 ICO 標準の 32-bpp BGRA bottom-up DIB + 1-bpp AND マスクを構築する。 */
function encodeIcoDib32(size: number, rgba: Uint8Array): Buffer {
  const xorBytes = size * size * 4;
  const maskRowBytes = ((size + 31) >> 5) * 4;
  const andBytes = maskRowBytes * size;
  const buf = Buffer.alloc(40 + xorBytes + andBytes);

  // BITMAPINFOHEADER (40 bytes)
  buf.writeUInt32LE(40, 0);
  buf.writeInt32LE(size, 4);
  buf.writeInt32LE(size * 2, 8); // XOR + AND mask 合算高さ
  buf.writeUInt16LE(1, 12); // planes
  buf.writeUInt16LE(32, 14); // bitCount
  buf.writeUInt32LE(0, 16); // BI_RGB
  buf.writeUInt32LE(xorBytes + andBytes, 20);

  // Bottom-up BGRA XOR bitmap + 1-bpp AND mask (alpha == 0 の画素を 1 に設定)
  const maskOffset = 40 + xorBytes;
  for (let y = 0; y < size; y++) {
    const srcY = size - 1 - y;
    const dstRowOffset = 40 + y * size * 4;
    const dstMaskRow = maskOffset + y * maskRowBytes;
    for (let x = 0; x < size; x++) {
      const s = (srcY * size + x) * 4;
      const d = dstRowOffset + x * 4;
      buf[d] = rgba[s + 2]; // B
      buf[d + 1] = rgba[s + 1]; // G
      buf[d + 2] = rgba[s]; // R
      buf[d + 3] = rgba[s + 3]; // A
      if (rgba[s + 3] === 0) {
        buf[dstMaskRow + (x >> 3)] |= 0x80 >> (x & 7);
      }
    }
  }
  return buf;
}

export function buildIcoFromIcns(icns: Buffer): Buffer {
  const pngBySize = extractPngChunksFromIcns(icns);
  const png256 = pngBySize.get(256);
  if (!png256) {
    throw new Error("ICNS 内に 256x256 PNG チャンクが見つかりません");
  }
  const decoded256 = decodeRgbaPng(png256);

  const dibSizes = [16, 32, 48, 64] as const;
  const images: Array<{ size: number; data: Buffer }> = [];

  for (const sz of dibSizes) {
    const exactPng = pngBySize.get(sz);
    const rgba = exactPng
      ? decodeRgbaPng(exactPng).rgba
      : downscaleSquareRgba(decoded256.rgba, 256, sz);
    images.push({ size: sz, data: encodeIcoDib32(sz, rgba) });
  }
  images.push({ size: 256, data: png256 });

  const headerBytes = 6 + images.length * 16;
  const totalBytes = headerBytes + images.reduce((acc, img) => acc + img.data.length, 0);
  const out = Buffer.alloc(totalBytes);

  // ICONDIR
  out.writeUInt16LE(0, 0);
  out.writeUInt16LE(1, 2); // type = 1 (ICO)
  out.writeUInt16LE(images.length, 4);

  let dataOffset = headerBytes;
  images.forEach((img, idx) => {
    const entryOffset = 6 + idx * 16;
    out[entryOffset] = img.size === 256 ? 0 : img.size;
    out[entryOffset + 1] = img.size === 256 ? 0 : img.size;
    out[entryOffset + 2] = 0; // colorCount
    out[entryOffset + 3] = 0; // reserved
    out.writeUInt16LE(1, entryOffset + 4); // planes
    out.writeUInt16LE(32, entryOffset + 6); // bitCount
    out.writeUInt32LE(img.data.length, entryOffset + 8);
    out.writeUInt32LE(dataOffset, entryOffset + 12);
    img.data.copy(out, dataOffset);
    dataOffset += img.data.length;
  });

  return out;
}

export function parseIcoDirectory(ico: Buffer): IcoDirectoryEntry[] {
  const count = ico.readUInt16LE(4);
  const entries: IcoDirectoryEntry[] = [];
  for (let i = 0; i < count; i++) {
    const off = 6 + i * 16;
    const width = ico[off] === 0 ? 256 : ico[off];
    const height = ico[off + 1] === 0 ? 256 : ico[off + 1];
    const planes = ico.readUInt16LE(off + 4);
    const bitCount = ico.readUInt16LE(off + 6);
    const byteLength = ico.readUInt32LE(off + 8);
    const offset = ico.readUInt32LE(off + 12);
    const isPng =
      ico[offset] === 0x89 &&
      ico[offset + 1] === 0x50 &&
      ico[offset + 2] === 0x4e &&
      ico[offset + 3] === 0x47;
    entries.push({
      width,
      height,
      planes,
      bitCount,
      byteLength,
      offset,
      format: isPng ? "png" : "dib",
    });
  }
  return entries;
}

if (import.meta.main) {
  const icnsPath = process.argv[2] ? resolve(process.argv[2]) : DEFAULT_ICNS_PATH;
  const icoPath = process.argv[3] ? resolve(process.argv[3]) : DEFAULT_ICO_PATH;
  const ico = buildIcoFromIcns(readFileSync(icnsPath));
  writeFileSync(icoPath, ico);
  console.log(`Generated ${icoPath} (${ico.length} bytes, 16/32/48/64 DIB + 256 PNG)`);
}

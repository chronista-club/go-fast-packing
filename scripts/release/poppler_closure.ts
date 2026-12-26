#!/usr/bin/env bun
/**
 * 同梱する Windows Poppler の bin 一式（desktop.ts の POPPLER_BIN_FILES）を出し直す保守用ツール。
 *
 * 外部パッケージ（pefile 等）に依存せず、PE32 / PE32+ ヘッダの Import Table および
 * Delay-Import Table を直接走査して同じディレクトリ内の DLL 閉包を算出する。
 *
 *   bun scripts/release/poppler_closure.ts <poppler の Library/bin ディレクトリ>
 */
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

export const TOOLS = ["pdfinfo.exe", "pdftotext.exe", "pdftoppm.exe"] as const;

function rvaToOffset(
  rva: number,
  sections: Array<{ virtualAddr: number; virtualSize: number; rawOffset: number; rawSize: number }>,
): number | null {
  for (const s of sections) {
    const span = Math.max(s.virtualSize, s.rawSize);
    if (rva >= s.virtualAddr && rva < s.virtualAddr + span) {
      return s.rawOffset + (rva - s.virtualAddr);
    }
  }
  return null;
}

function readAsciiZ(buf: Buffer, offset: number): string {
  let end = offset;
  while (end < buf.length && buf[end] !== 0) end++;
  return buf.subarray(offset, end).toString("ascii");
}

/** PE32 / PE32+ バイナリから Import (entry 1) と Delay-Import (entry 13) の参照 DLL 名を抽出する。 */
export function parsePeImportedDlls(pe: Buffer): string[] {
  if (pe.length < 0x40 || pe.readUInt16LE(0) !== 0x5a4d) return [];
  const peOffset = pe.readUInt32LE(0x3c);
  if (peOffset + 24 > pe.length || pe.readUInt32LE(peOffset) !== 0x00004550) return [];

  const numSections = pe.readUInt16LE(peOffset + 6);
  const optHeaderSize = pe.readUInt16LE(peOffset + 20);
  const optOffset = peOffset + 24;
  const magic = pe.readUInt16LE(optOffset);
  const isPe32Plus = magic === 0x20b;
  if (magic !== 0x10b && !isPe32Plus) return [];

  const numRvaAndSizes = pe.readUInt32LE(optOffset + (isPe32Plus ? 108 : 92));
  const dataDirsOffset = optOffset + (isPe32Plus ? 112 : 96);
  const secTableOffset = optOffset + optHeaderSize;

  const sections: Array<{
    virtualAddr: number;
    virtualSize: number;
    rawOffset: number;
    rawSize: number;
  }> = [];
  for (let i = 0; i < numSections; i++) {
    const off = secTableOffset + i * 40;
    if (off + 40 > pe.length) break;
    sections.push({
      virtualSize: pe.readUInt32LE(off + 8),
      virtualAddr: pe.readUInt32LE(off + 12),
      rawSize: pe.readUInt32LE(off + 16),
      rawOffset: pe.readUInt32LE(off + 20),
    });
  }

  const dlls: string[] = [];

  // 1. Standard Import Directory (index 1, 20 bytes/entry, Name RVA at +12)
  if (numRvaAndSizes > 1) {
    const importRva = pe.readUInt32LE(dataDirsOffset + 1 * 8);
    const importSize = pe.readUInt32LE(dataDirsOffset + 1 * 8 + 4);
    if (importRva > 0 && importSize >= 20) {
      let off = rvaToOffset(importRva, sections);
      while (off !== null && off + 20 <= pe.length) {
        const origFirstThunk = pe.readUInt32LE(off);
        const nameRva = pe.readUInt32LE(off + 12);
        const firstThunk = pe.readUInt32LE(off + 16);
        if (origFirstThunk === 0 && nameRva === 0 && firstThunk === 0) break;
        const nameOff = rvaToOffset(nameRva, sections);
        if (nameOff !== null) dlls.push(readAsciiZ(pe, nameOff).toLowerCase());
        off += 20;
      }
    }
  }

  // 2. Delay-Load Import Directory (index 13, 32 bytes/entry, DllNameRVA at +4)
  if (numRvaAndSizes > 13) {
    const delayRva = pe.readUInt32LE(dataDirsOffset + 13 * 8);
    const delaySize = pe.readUInt32LE(dataDirsOffset + 13 * 8 + 4);
    if (delayRva > 0 && delaySize >= 32) {
      let off = rvaToOffset(delayRva, sections);
      while (off !== null && off + 32 <= pe.length) {
        const attrs = pe.readUInt32LE(off);
        const dllNameRva = pe.readUInt32LE(off + 4);
        if (attrs === 0 && dllNameRva === 0) break;
        const nameOff = rvaToOffset(dllNameRva, sections);
        if (nameOff !== null) dlls.push(readAsciiZ(pe, nameOff).toLowerCase());
        off += 32;
      }
    }
  }

  return dlls;
}

export function closure(
  binDir: string,
  roots: readonly string[] = TOOLS,
): { needed: string[]; present: Map<string, string> } {
  const present = new Map<string, string>();
  for (const entry of readdirSync(binDir, { withFileTypes: true })) {
    if (entry.isFile()) {
      present.set(entry.name.toLowerCase(), join(binDir, entry.name));
    }
  }

  const todo = roots.map((r) => r.toLowerCase());
  const need = new Set<string>();
  while (todo.length > 0) {
    const name = todo.pop()!;
    if (need.has(name) || !present.has(name) || name.startsWith("api-ms-win-")) {
      continue;
    }
    need.add(name);
    const peBytes = readFileSync(present.get(name)!);
    for (const imported of parsePeImportedDlls(peBytes)) {
      todo.push(imported);
    }
  }

  return { needed: [...need].sort(), present };
}

if (import.meta.main) {
  const binDir = process.argv[2];
  if (!binDir) {
    console.error("使い方: bun scripts/release/poppler_closure.ts <poppler の bin ディレクトリ>");
    process.exit(1);
  }
  const { needed, present } = closure(binDir);
  for (const name of needed) {
    console.log(name);
  }
  const sizeMb = Math.floor(
    needed.reduce((acc, n) => acc + statSync(present.get(n)!).size, 0) / (1024 * 1024),
  );
  const totalMb = Math.floor(
    [...present.values()].reduce((acc, p) => acc + statSync(p).size, 0) / (1024 * 1024),
  );
  console.error(`--- ${needed.length} files, ${sizeMb} MB（bin 全体 ${totalMb} MB）`);
}

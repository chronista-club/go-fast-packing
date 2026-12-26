#!/usr/bin/env bun
/**
 * 両 OS の配布物を組み立てる（GPUI ネイティブ版正本、Bun + TypeScript）。公開・版付けは行わない。
 *
 * - Windows: gfp-gpui.exe + MCP 3 本 + 同梱 Poppler (CJK CMap・GPL ライセンス一式) を Inno Setup でパッケージング
 *   （Direct3D 11 ネイティブ描画のため WebView2 Bootstrapper の同梱・導入は不要）
 * - macOS: GFP.app (4 バイナリ + Homebrew Poppler dylib 閉包) を署名・DMG 化（任意で公証・staple）
 */
import { createHash } from "node:crypto";
import {
  chmodSync,
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateRawSync, inflateRawSync } from "node:zlib";

import {
  defaultOtoolRunner,
  defaultPrefix,
  machOFiles,
  stagePopplerMac,
  type OtoolRunner,
} from "./mac_poppler";

const HERE = dirname(fileURLToPath(import.meta.url));
export const ROOT = resolve(HERE, "../..");

export const MAC_BINARIES = ["gfp-app", "gfp-estimate", "gfp-plan", "gfp-law"] as const;
export const WINDOWS_BINARIES = [
  "gfp-gpui.exe",
  "gfp-estimate.exe",
  "gfp-plan.exe",
  "gfp-law.exe",
] as const;
export const LEGAL_FILES = [
  "LICENSE",
  "NOTICE",
  "DISCLAIMER.md",
  "THIRD-PARTY-NOTICES.md",
] as const;

export const POPPLER_VERSION = "26.07.0-0";
export const POPPLER_URL = `https://github.com/oschwartz10612/poppler-windows/releases/download/v${POPPLER_VERSION}/Release-${POPPLER_VERSION}.zip`;
export const POPPLER_SHA256 = "a711b0563b06edc488583d28198b6734c5a494afbbd1b9d87d3d2866062fb7e2";
export const POPPLER_BIN_FILES = [
  "pdfinfo.exe",
  "pdftotext.exe",
  "pdftoppm.exe",
  "poppler.dll",
  "deflate.dll",
  "freetype.dll",
  "icudt78.dll",
  "icuuc78.dll",
  "jpeg8.dll",
  "lcms2.dll",
  "lerc.dll",
  "libcrypto-3-x64.dll",
  "libcurl.dll",
  "liblzma.dll",
  "libpng16.dll",
  "libssh2.dll",
  "openjp2.dll",
  "psl-5.dll",
  "tiff.dll",
  "zlib.dll",
  "zstd.dll",
  "msvcp140.dll",
  "vcruntime140.dll",
  "vcruntime140_1.dll",
] as const;

export interface PopplerComponent {
  name: string;
  package: string;
  version: string;
  estimated: boolean;
  license: string;
  files: readonly string[];
  source: string;
}

export const POPPLER_COMPONENTS: readonly PopplerComponent[] = [
  {
    name: "Poppler",
    package: "poppler",
    version: "26.07.0",
    estimated: false,
    license: "GPL-2.0-or-later",
    files: ["pdfinfo.exe", "pdftotext.exe", "pdftoppm.exe", "poppler.dll"],
    source: "https://poppler.freedesktop.org/poppler-26.07.0.tar.xz",
  },
  {
    name: "libdeflate",
    package: "libdeflate",
    version: "1.26",
    estimated: true,
    license: "MIT",
    files: ["deflate.dll"],
    source: "https://github.com/ebiggers/libdeflate",
  },
  {
    name: "FreeType",
    package: "freetype",
    version: "2.14.3",
    estimated: false,
    license: "FTL OR GPL-2.0-only",
    files: ["freetype.dll"],
    source: "https://freetype.org/",
  },
  {
    name: "ICU",
    package: "icu",
    version: "78.3",
    estimated: false,
    license: "Unicode-3.0 (MIT 互換)",
    files: ["icudt78.dll", "icuuc78.dll"],
    source: "https://github.com/unicode-org/icu",
  },
  {
    name: "libjpeg-turbo",
    package: "libjpeg-turbo",
    version: "3.2.0",
    estimated: false,
    license: "IJG AND BSD-3-Clause AND Zlib",
    files: ["jpeg8.dll"],
    source: "https://github.com/libjpeg-turbo/libjpeg-turbo",
  },
  {
    name: "Little CMS",
    package: "lcms2",
    version: "2.19",
    estimated: false,
    license: "MIT",
    files: ["lcms2.dll"],
    source: "https://github.com/mm2/Little-CMS",
  },
  {
    name: "LERC",
    package: "lerc",
    version: "4.2.0",
    estimated: true,
    license: "Apache-2.0",
    files: ["lerc.dll"],
    source: "https://github.com/Esri/lerc",
  },
  {
    name: "OpenSSL",
    package: "openssl",
    version: "3.6.4",
    estimated: false,
    license: "Apache-2.0",
    files: ["libcrypto-3-x64.dll"],
    source: "https://www.openssl.org/source/",
  },
  {
    name: "curl",
    package: "libcurl",
    version: "8.22.0",
    estimated: false,
    license: "curl",
    files: ["libcurl.dll"],
    source: "https://curl.se/",
  },
  {
    name: "XZ Utils (liblzma)",
    package: "liblzma",
    version: "5.8.3",
    estimated: false,
    license: "0BSD",
    files: ["liblzma.dll"],
    source: "https://tukaani.org/xz/",
  },
  {
    name: "libpng",
    package: "libpng",
    version: "1.6.58",
    estimated: true,
    license: "libpng-2.0",
    files: ["libpng16.dll"],
    source: "http://www.libpng.org/pub/png/libpng.html",
  },
  {
    name: "libssh2",
    package: "libssh2",
    version: "1.11.1",
    estimated: false,
    license: "BSD-3-Clause",
    files: ["libssh2.dll"],
    source: "https://libssh2.org/",
  },
  {
    name: "OpenJPEG",
    package: "openjpeg",
    version: "2.5.4",
    estimated: true,
    license: "BSD-2-Clause",
    files: ["openjp2.dll"],
    source: "https://github.com/uclouvain/openjpeg",
  },
  {
    name: "libpsl",
    package: "libpsl",
    version: "0.23.1",
    estimated: true,
    license: "MIT",
    files: ["psl-5.dll"],
    source: "https://github.com/rockdaboot/libpsl",
  },
  {
    name: "LibTIFF",
    package: "libtiff",
    version: "4.7.2",
    estimated: false,
    license: "libtiff (HPND)",
    files: ["tiff.dll"],
    source: "https://libtiff.gitlab.io/libtiff/",
  },
  {
    name: "zlib",
    package: "libzlib",
    version: "1.3.2",
    estimated: false,
    license: "Zlib",
    files: ["zlib.dll"],
    source: "https://zlib.net/",
  },
  {
    name: "Zstandard",
    package: "zstd",
    version: "1.5.7",
    estimated: false,
    license: "BSD-3-Clause",
    files: ["zstd.dll"],
    source: "https://github.com/facebook/zstd",
  },
  {
    name: "Microsoft Visual C++ 2015-2022 Runtime",
    package: "vc14_runtime",
    version: "14.51.36247",
    estimated: false,
    license: "Microsoft Software License Terms（再頒布可）",
    files: ["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"],
    source: "https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist",
  },
];

export const LICENSES_DIR = join(ROOT, "scripts/release/poppler-licenses");

export function licenseDir(component: PopplerComponent): string {
  return `${component.package}-${component.version}`;
}

function sha256Hex(buf: Buffer | Uint8Array): string {
  return createHash("sha256").update(buf).digest("hex");
}

function isFile(p: string): boolean {
  try {
    return statSync(p).isFile();
  } catch {
    return false;
  }
}

// ───────────────────── Minimal ZIP reader & test builder (Store + Deflate) ─────────────────────

const CRC32_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) {
      c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    table[i] = c >>> 0;
  }
  return table;
})();

function crc32(buf: Uint8Array): number {
  let crc = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    crc = CRC32_TABLE[(crc ^ buf[i]) & 0xff] ^ (crc >>> 8);
  }
  return (crc ^ 0xffffffff) >>> 0;
}

export interface ZipEntry {
  filename: string;
  isDir: boolean;
  read: () => Buffer;
}

export function readZipEntries(zipBytes: Buffer): ZipEntry[] {
  // Find End of Central Directory (0x06054b50) searching backwards up to 64KB comment limit
  let eocdOffset = -1;
  const minPos = Math.max(0, zipBytes.length - 65557);
  for (let i = zipBytes.length - 22; i >= minPos; i--) {
    if (zipBytes.readUInt32LE(i) === 0x06054b50) {
      eocdOffset = i;
      break;
    }
  }
  if (eocdOffset < 0) {
    throw new Error("不正な ZIP アーカイブです (EOCD が見つかりません)");
  }

  const entryCount = zipBytes.readUInt16LE(eocdOffset + 10);
  const cdOffset = zipBytes.readUInt32LE(eocdOffset + 16);
  const entries: ZipEntry[] = [];

  let ptr = cdOffset;
  for (let i = 0; i < entryCount; i++) {
    if (ptr + 46 > zipBytes.length || zipBytes.readUInt32LE(ptr) !== 0x02014b50) {
      throw new Error("不正な ZIP Central Directory ヘッダです");
    }
    const method = zipBytes.readUInt16LE(ptr + 10);
    const compressedSize = zipBytes.readUInt32LE(ptr + 20);
    const uncompressedSize = zipBytes.readUInt32LE(ptr + 24);
    const nameLen = zipBytes.readUInt16LE(ptr + 28);
    const extraLen = zipBytes.readUInt16LE(ptr + 30);
    const commentLen = zipBytes.readUInt16LE(ptr + 32);
    const localHeaderOffset = zipBytes.readUInt32LE(ptr + 42);
    const filename = zipBytes.subarray(ptr + 46, ptr + 46 + nameLen).toString("utf-8");
    const isDir = filename.endsWith("/");

    entries.push({
      filename,
      isDir,
      read: () => {
        if (
          localHeaderOffset + 30 > zipBytes.length ||
          zipBytes.readUInt32LE(localHeaderOffset) !== 0x04034b50
        ) {
          throw new Error(`不正な ZIP Local File ヘッダです: ${filename}`);
        }
        const lNameLen = zipBytes.readUInt16LE(localHeaderOffset + 26);
        const lExtraLen = zipBytes.readUInt16LE(localHeaderOffset + 28);
        const dataStart = localHeaderOffset + 30 + lNameLen + lExtraLen;
        const raw = zipBytes.subarray(dataStart, dataStart + compressedSize);
        if (method === 0) {
          return Buffer.from(raw);
        }
        if (method === 8) {
          const out = inflateRawSync(raw);
          if (out.length !== uncompressedSize) {
            throw new Error(`ZIP 展開サイズが一致しません: ${filename}`);
          }
          return out;
        }
        throw new Error(`未対応の ZIP 圧縮方式です (method=${method}): ${filename}`);
      },
    });

    ptr += 46 + nameLen + extraLen + commentLen;
  }
  return entries;
}

export function createZipBuffer(
  files: Array<{ name: string; data: Buffer; compress?: boolean }>,
): Buffer {
  const localParts: Buffer[] = [];
  const cdParts: Buffer[] = [];
  let offset = 0;

  for (const file of files) {
    const nameBuf = Buffer.from(file.name, "utf-8");
    const method = file.compress ? 8 : 0;
    const payload = file.compress ? deflateRawSync(file.data) : file.data;
    const sum = crc32(file.data);

    const local = Buffer.alloc(30 + nameBuf.length);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(0, 6);
    local.writeUInt16LE(method, 8);
    local.writeUInt16LE(0, 10);
    local.writeUInt16LE(0, 12);
    local.writeUInt32LE(sum, 14);
    local.writeUInt32LE(payload.length, 18);
    local.writeUInt32LE(file.data.length, 22);
    local.writeUInt16LE(nameBuf.length, 26);
    local.writeUInt16LE(0, 28);
    nameBuf.copy(local, 30);

    const cd = Buffer.alloc(46 + nameBuf.length);
    cd.writeUInt32LE(0x02014b50, 0);
    cd.writeUInt16LE(20, 4);
    cd.writeUInt16LE(20, 6);
    cd.writeUInt16LE(0, 8);
    cd.writeUInt16LE(method, 10);
    cd.writeUInt16LE(0, 12);
    cd.writeUInt16LE(0, 14);
    cd.writeUInt32LE(sum, 16);
    cd.writeUInt32LE(payload.length, 20);
    cd.writeUInt32LE(file.data.length, 24);
    cd.writeUInt16LE(nameBuf.length, 28);
    cd.writeUInt16LE(0, 30);
    cd.writeUInt16LE(0, 32);
    cd.writeUInt16LE(0, 34);
    cd.writeUInt16LE(0, 36);
    cd.writeUInt32LE(0, 38);
    cd.writeUInt32LE(offset, 42);
    nameBuf.copy(cd, 46);

    localParts.push(local, payload);
    cdParts.push(cd);
    offset += local.length + payload.length;
  }

  const cdBuf = Buffer.concat(cdParts);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(files.length, 8);
  eocd.writeUInt16LE(files.length, 10);
  eocd.writeUInt32LE(cdBuf.length, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);

  return Buffer.concat([...localParts, cdBuf, eocd]);
}

// ───────────────────── Apple Info.plist XML writer & reader ─────────────────────

function escapeXml(s: string): string {
  return s
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

export function writePlistXml(dict: Record<string, string | boolean>): string {
  const lines = [
    '<?xml version="1.0" encoding="UTF-8"?>',
    '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">',
    '<plist version="1.0">',
    "<dict>",
  ];
  for (const [key, val] of Object.entries(dict)) {
    lines.push(`  <key>${escapeXml(key)}</key>`);
    if (typeof val === "boolean") {
      lines.push(val ? "  <true/>" : "  <false/>");
    } else {
      lines.push(`  <string>${escapeXml(val)}</string>`);
    }
  }
  lines.push("</dict>", "</plist>", "");
  return lines.join("\n");
}

export function parsePlistXml(xmlText: string): Record<string, string | boolean> {
  const out: Record<string, string | boolean> = {};
  const pairRe = /<key>([^<]+)<\/key>\s*(?:<string>([^<]*)<\/string>|<(true|false)\s*\/>)/g;
  for (const m of xmlText.matchAll(pairRe)) {
    const key = m[1].trim();
    if (m[3] === "true") out[key] = true;
    else if (m[3] === "false") out[key] = false;
    else out[key] = m[2] ?? "";
  }
  return out;
}

// ───────────────────── Poppler staging (Windows) ─────────────────────

export function writeNotices(dest: string, digest: string): void {
  const lines: string[] = [
    "GFP に同梱した Poppler（pdfinfo / pdftotext / pdftoppm）と、それが使うライブラリの一覧です。",
    "これらは GFP 本体とは別のソフトウェアで、それぞれのライセンスに従って再頒布しています。",
    "ライセンス本文は licenses/ に、poppler-data（share/poppler）のライセンスは share/poppler/COPYING* にあります。",
    "",
    `入手元: ${POPPLER_URL}`,
    `sha256: ${digest}`,
    "Windows 向けビルドの構成: https://github.com/oschwartz10612/poppler-windows（conda-forge のパッケージから構成）",
    "",
  ];
  for (const c of POPPLER_COMPONENTS) {
    const ver =
      c.version +
      (c.estimated ? "（推定: DLL に版情報が無く、ビルド日時点の conda-forge 最新版）" : "");
    lines.push(
      `■ ${c.name} ${ver}`,
      `  ライセンス: ${c.license}`,
      `  ファイル: ${c.files.join(", ")}`,
      `  ソース: ${c.source}`,
      `  conda-forge: https://github.com/conda-forge/${c.package}-feedstock`,
      `  ライセンス本文: licenses/${licenseDir(c)}/`,
      "",
    );
  }
  lines.push(
    "This software is based in part on the work of the Independent JPEG Group.",
    "（libjpeg-turbo の IJG ライセンスが求める表示）",
    "",
  );
  writeFileSync(join(dest, "THIRD-PARTY-NOTICES.txt"), lines.join("\n"), "utf-8");
}

export function stagePoppler(
  archivePath: string,
  dest: string,
  expectedSha256: string = POPPLER_SHA256,
  requiredBinFiles: readonly string[] = POPPLER_BIN_FILES,
): string {
  const zipBytes = readFileSync(archivePath);
  const digest = sha256Hex(zipBytes);
  if (digest !== expectedSha256) {
    throw new Error(`Poppler の zip が想定と違います: sha256=${digest}`);
  }
  if (existsSync(dest)) {
    throw new Error(`既存の成果物を上書きしません: ${dest}`);
  }

  const wanted = new Set(requiredBinFiles.map((f) => f.toLowerCase()));
  const entries = readZipEntries(zipBytes);
  const plan: Array<{ entry: ZipEntry; target: string }> = [];

  for (const entry of entries) {
    const normalized = entry.filename.replaceAll("\\", "/");
    if (entry.isDir) continue;
    if (isAbsolute(normalized) || normalized.startsWith("/")) {
      throw new Error(`不正なパスを含む zip です: ${entry.filename}`);
    }
    const parts = normalized.split("/").filter((p) => p.length > 0);
    if (parts.includes("..")) {
      throw new Error(`不正なパスを含む zip です: ${entry.filename}`);
    }
    if (parts.length < 3) continue;

    if (parts[1] === "Library" && parts[2] === "bin" && parts.length === 4) {
      const lower = parts[3].toLowerCase();
      if (wanted.has(lower)) {
        // conda-forge の poppler.dll は DLL の場所から 2 階層上 (../../share/poppler) に CJK CMap を探すため、
        // Library/bin と share/poppler の階層関係をそのまま保つ。
        plan.push({ entry, target: join(dest, "Library", "bin", parts[3]) });
        wanted.delete(lower);
      }
    } else if (parts[1] === "share" && parts[2] === "poppler" && parts.length >= 4) {
      plan.push({ entry, target: join(dest, "share", "poppler", ...parts.slice(3)) });
    }
  }

  if (wanted.size > 0) {
    throw new Error(`Poppler の zip に必要なファイルがありません: ${[...wanted].sort().join(", ")}`);
  }

  for (const { entry, target } of plan) {
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, entry.read());
  }
  for (const comp of POPPLER_COMPONENTS) {
    const dirName = licenseDir(comp);
    cpSync(join(LICENSES_DIR, dirName), join(dest, "licenses", dirName), { recursive: true });
  }
  writeNotices(dest, digest);
  return dest;
}

export function fetchPopplerSync(outputDir: string): string {
  mkdirSync(outputDir, { recursive: true });
  const archive = join(outputDir, `poppler-${POPPLER_VERSION}.zip`);
  if (!existsSync(archive)) {
    console.log(`▶ Poppler (${POPPLER_VERSION}) を取得中: ${POPPLER_URL}`);
    const curlBin = process.platform === "win32" ? "curl.exe" : "curl";
    const proc = Bun.spawnSync([curlBin, "-fL", "--retry", "3", "-o", archive, POPPLER_URL], {
      stdout: "inherit",
      stderr: "inherit",
    });
    if (proc.exitCode !== 0) {
      throw new Error(`Poppler の取得に失敗しました (exit ${proc.exitCode})`);
    }
  }
  return archive;
}

// ───────────────────── macOS .app assembly & codesign ─────────────────────

export interface AssembleMacOptions {
  binariesDir: string;
  outputDir: string;
  version: string;
  iconPath: string | null;
  popplerPrefix?: string | null;
  repoRoot?: string;
  otoolRunner?: OtoolRunner;
}

export function assembleMac(opts: AssembleMacOptions): string {
  const repoRoot = opts.repoRoot ?? ROOT;
  for (const name of MAC_BINARIES) {
    const p = join(opts.binariesDir, name);
    if (!isFile(p)) throw new Error(`バイナリが見つかりません: ${p}`);
  }
  for (const legal of LEGAL_FILES) {
    const p = join(repoRoot, legal);
    if (!isFile(p)) throw new Error(`法務文書が見つかりません: ${p}`);
  }
  const app = join(opts.outputDir, "GFP.app");
  if (existsSync(app)) {
    throw new Error(`既存の成果物を上書きしません: ${app}`);
  }
  const macosDir = join(app, "Contents/MacOS");
  const resourcesDir = join(app, "Contents/Resources");
  mkdirSync(macosDir, { recursive: true });
  mkdirSync(resourcesDir, { recursive: true });

  for (const name of MAC_BINARIES) {
    const dst = join(macosDir, name);
    copyFileSync(join(opts.binariesDir, name), dst);
    chmodSync(dst, 0o755);
  }
  for (const legal of LEGAL_FILES) {
    copyFileSync(join(repoRoot, legal), join(resourcesDir, legal));
  }
  if (opts.popplerPrefix) {
    stagePopplerMac(
      opts.popplerPrefix,
      join(resourcesDir, "poppler"),
      opts.otoolRunner ?? defaultOtoolRunner,
    );
  }
  const info: Record<string, string | boolean> = {
    CFBundleName: "GFP",
    CFBundleDisplayName: "GFP",
    CFBundleIdentifier: "works.gfp.app",
    CFBundleExecutable: "gfp-app",
    CFBundleVersion: opts.version,
    CFBundleShortVersionString: opts.version,
    CFBundlePackageType: "APPL",
    LSMinimumSystemVersion: "13.0",
    NSHighResolutionCapable: true,
  };
  if (opts.iconPath) {
    copyFileSync(opts.iconPath, join(resourcesDir, "icon.icns"));
    info.CFBundleIconFile = "icon";
  }
  writeFileSync(join(app, "Contents/Info.plist"), writePlistXml(info), "utf-8");
  return app;
}

export type ExecRunner = (cmd: string[]) => void;

const defaultExecRunner: ExecRunner = (cmd) => {
  const proc = Bun.spawnSync(cmd, {
    cwd: ROOT,
    stdin: "inherit",
    stdout: "inherit",
    stderr: "inherit",
  });
  if (proc.exitCode !== 0) {
    throw new Error(`コマンド失敗 (exit ${proc.exitCode}): ${cmd.join(" ")}`);
  }
};

export function signMac(app: string, identity: string, runner: ExecRunner = defaultExecRunner): void {
  const popplerDir = join(app, "Contents/Resources/poppler");
  const popplerTargets = existsSync(popplerDir) ? machOFiles(popplerDir) : [];
  const targets = [
    ...popplerTargets,
    ...MAC_BINARIES.map((n) => join(app, "Contents/MacOS", n)),
  ];
  for (const target of targets) {
    runner(["codesign", "--force", "--options", "runtime", "--timestamp", "--sign", identity, target]);
  }
  runner(["codesign", "--force", "--options", "runtime", "--timestamp", "--sign", identity, app]);
  runner(["codesign", "--verify", "--deep", "--strict", app]);
}

function macPopplerInfo(app: string): { version: string | null; components: string[] } | null {
  const compPath = join(app, "Contents/Resources/poppler/components.json");
  if (!isFile(compPath)) return null;
  const info = JSON.parse(readFileSync(compPath, "utf-8")) as {
    version?: string | null;
    components?: Array<{ name: string; version: string }>;
  };
  return {
    version: info.version ?? null,
    components: (info.components ?? []).map((c) => `${c.name} ${c.version}`),
  };
}

export function binaryRevision(revisionFile?: string | null, repoRoot: string = ROOT): string {
  let rev = "";
  if (revisionFile) {
    rev = readFileSync(revisionFile, "utf-8").trim();
  } else {
    const proc = Bun.spawnSync(["git", "rev-parse", "HEAD"], {
      cwd: repoRoot,
      stdout: "pipe",
      stderr: "pipe",
    });
    if (proc.exitCode !== 0) {
      throw new Error(`git rev-parse HEAD に失敗しました: ${proc.stderr.toString().trim()}`);
    }
    rev = proc.stdout.toString().trim();
  }
  if (!/^[0-9a-f]{40}$/.test(rev)) {
    throw new Error("ビルド元の完全な Git commit ID (40 桁 hex) が必要です");
  }
  return rev;
}

function sumDirectoryBytes(dir: string): number {
  let total = 0;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) total += sumDirectoryBytes(full);
    else if (entry.isFile()) total += statSync(full).size;
  }
  return total;
}

export interface DesktopMainDeps {
  repoRoot?: string;
  platform?: string;
  env?: Record<string, string | undefined>;
  popplerSha256?: string;
  popplerBinFiles?: readonly string[];
  runner?: ExecRunner;
}

interface ParsedArgs {
  binaries: string;
  output: string;
  target: "aarch64-apple-darwin" | "x86_64-pc-windows-msvc";
  notaryProfile: string | null;
  revisionFile: string | null;
  popplerZip: string | null;
  popplerPrefix: string | null;
  noPoppler: boolean;
}

function parseCliArgs(argv: string[]): ParsedArgs {
  let binaries = "";
  let output = "";
  let target = "";
  let notaryProfile: string | null = null;
  let revisionFile: string | null = null;
  let popplerZip: string | null = null;
  let popplerPrefix: string | null = null;
  let noPoppler = false;

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    const next = () => {
      if (i + 1 >= argv.length) throw new Error(`${arg} に値が必要です`);
      return argv[++i];
    };
    switch (arg) {
      case "--binaries":
        binaries = next();
        break;
      case "--output":
        output = next();
        break;
      case "--target":
        target = next();
        break;
      case "--notary-profile":
        notaryProfile = next();
        break;
      case "--revision-file":
        revisionFile = next();
        break;
      case "--poppler-zip":
        popplerZip = next();
        break;
      case "--poppler-prefix":
        popplerPrefix = next();
        break;
      case "--no-poppler":
        noPoppler = true;
        break;
      default:
        throw new Error(`未知の引数です: ${arg}`);
    }
  }

  if (!binaries || !output || !target) {
    throw new Error("--binaries, --output, --target は必須です");
  }
  if (target !== "aarch64-apple-darwin" && target !== "x86_64-pc-windows-msvc") {
    throw new Error(`未対応の target です: ${target}`);
  }
  return {
    binaries: resolve(binaries),
    output: resolve(output),
    target,
    notaryProfile,
    revisionFile: revisionFile ? resolve(revisionFile) : null,
    popplerZip: popplerZip ? resolve(popplerZip) : null,
    popplerPrefix: popplerPrefix ? resolve(popplerPrefix) : null,
    noPoppler,
  };
}

export function main(argv: string[] = process.argv.slice(2), deps: DesktopMainDeps = {}): number {
  const repoRoot = deps.repoRoot ?? ROOT;
  const platform = deps.platform ?? process.platform;
  const env = deps.env ?? process.env;
  const runner = deps.runner ?? defaultExecRunner;
  const args = parseCliArgs(argv);

  const cargoToml = Bun.TOML.parse(readFileSync(join(repoRoot, "Cargo.toml"), "utf-8")) as {
    workspace: { package: { version: string } };
  };
  const version = cargoToml.workspace.package.version;
  const revision = binaryRevision(args.revisionFile, repoRoot);

  mkdirSync(args.output, { recursive: true });
  const stem = `GFP-${version}-${args.target}`;
  let signed = false;
  let notarized = false;
  let poppler: unknown = null;
  let artifactPath = "";

  if (platform === "darwin" && args.target === "aarch64-apple-darwin") {
    const identity = env.GFP_CODESIGN_IDENTITY;
    if (!identity || !identity.startsWith("Developer ID Application:")) {
      throw new Error("GFP_CODESIGN_IDENTITY に Developer ID Application 証明書を指定してください");
    }
    const prefix = args.noPoppler ? null : (args.popplerPrefix ?? defaultPrefix());
    if (!prefix && !args.noPoppler) {
      throw new Error(
        "Homebrew の poppler が見つかりません（brew install poppler）。--poppler-prefix か --no-poppler を指定してください",
      );
    }
    const app = assembleMac({
      binariesDir: args.binaries,
      outputDir: args.output,
      version,
      iconPath: join(repoRoot, "apps/desktop/native/assets/icon.icns"),
      popplerPrefix: prefix,
      repoRoot,
    });
    signMac(app, identity, runner);
    signed = true;
    poppler = macPopplerInfo(app);

    const stage = join(args.output, "dmg-staging");
    mkdirSync(stage, { recursive: true });
    cpSync(app, join(stage, "GFP.app"), { recursive: true, verbatimSymlinks: true });
    symlinkSync("/Applications", join(stage, "Applications"));
    artifactPath = join(args.output, `${stem}.dmg`);
    const sizeMb = Math.max(512, Math.floor(sumDirectoryBytes(stage) / (1024 * 1024)) * 4 + 100);
    runner([
      "hdiutil",
      "create",
      "-size",
      `${sizeMb}m`,
      "-volname",
      "GFP",
      "-srcfolder",
      stage,
      "-format",
      "UDZO",
      artifactPath,
    ]);
    runner(["codesign", "--timestamp", "--sign", identity, artifactPath]);
    if (args.notaryProfile) {
      runner([
        "xcrun",
        "notarytool",
        "submit",
        artifactPath,
        "--keychain-profile",
        args.notaryProfile,
        "--wait",
      ]);
      runner(["xcrun", "stapler", "staple", artifactPath]);
      runner(["xcrun", "stapler", "validate", artifactPath]);
      runner([
        "spctl",
        "--assess",
        "--type",
        "open",
        "--context",
        "context:primary-signature",
        artifactPath,
      ]);
      notarized = true;
    }
  } else if (platform === "win32" && args.target === "x86_64-pc-windows-msvc") {
    for (const name of WINDOWS_BINARIES) {
      const p = join(args.binaries, name);
      if (!isFile(p)) throw new Error(`バイナリが見つかりません: ${p}`);
    }
    const expectedSha = deps.popplerSha256 ?? POPPLER_SHA256;
    const binFiles = deps.popplerBinFiles ?? POPPLER_BIN_FILES;
    const archive = args.popplerZip ?? fetchPopplerSync(args.output);
    const popplerDir = stagePoppler(archive, join(args.output, "poppler"), expectedSha, binFiles);
    poppler = { version: POPPLER_VERSION, sha256: expectedSha };

    runner([
      "iscc",
      `/DAppVersion=${version}`,
      `/DBinaryDir=${args.binaries}`,
      `/DOutputDir=${args.output}`,
      `/DPopplerDir=${popplerDir}`,
      join(ROOT, "scripts/release/windows.iss"),
    ]);
    artifactPath = join(args.output, `${stem}.exe`);
  } else {
    throw new Error(`target (${args.target}) と実行 OS (${platform}) が一致しません`);
  }

  const artifactName = artifactPath.split(/[\\/]/).pop()!;
  const digest = sha256Hex(readFileSync(artifactPath));
  writeFileSync(join(args.output, `${artifactName}.sha256`), `${digest}  ${artifactName}\n`, "utf-8");

  const manifest = {
    version,
    revision,
    target: args.target,
    artifact: artifactName,
    sha256: digest,
    signed,
    notarized,
    poppler,
    ready_for_publication: false,
    pending: ["clean-machine-pdf-test", "real-agent-smoke-test"],
  };
  writeFileSync(join(args.output, `${stem}.json`), `${JSON.stringify(manifest, null, 2)}\n`, "utf-8");
  console.log(JSON.stringify(manifest, null, 2));
  return 0;
}

if (import.meta.main) {
  try {
    process.exit(main());
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  }
}

#!/usr/bin/env bun
/**
 * 同梱 Poppler の部品ごとのライセンス文書を conda-forge から取り出す保守用ツール（GPL 対応）。
 *
 * `desktop.ts` の `POPPLER_COMPONENTS` を参照し、Bun 標準の `fetch` と `Bun.zstdDecompressSync` を用いて
 * `scripts/release/poppler-licenses/<パッケージ>-<版>/` を更新する（外部パッケージ不要）。
 *
 *   bun scripts/release/poppler_licenses.ts
 */
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

import { licenseDir, LICENSES_DIR, POPPLER_COMPONENTS, readZipEntries } from "./desktop";

const BUILD_DATE = "2026-09-04";
const EXTRA: Record<string, Record<string, string>> = {
  "libjpeg-turbo": {
    "README.ijg":
      "https://raw.githubusercontent.com/libjpeg-turbo/libjpeg-turbo/{version}/README.ijg",
  },
  lcms2: {
    LICENSE: "https://raw.githubusercontent.com/mm2/Little-CMS/lcms{version}/LICENSE",
  },
};
const SKIP_SUFFIXES = [".docx"];

interface CondaFileRecord {
  version: string;
  upload_time: string;
  download_url: string;
  basename: string;
  attrs?: { subdir?: string };
}

async function findCondaPackage(name: string, version: string): Promise<CondaFileRecord> {
  const res = await fetch(`https://api.anaconda.org/package/conda-forge/${name}/files`);
  if (!res.ok) {
    throw new Error(`conda-forge API 取得失敗 (${res.status}): ${name}`);
  }
  const files = (await res.json()) as CondaFileRecord[];
  const builds = files.filter(
    (f) =>
      f.attrs?.subdir === "win-64" &&
      f.version === version &&
      f.upload_time.slice(0, 10) <= BUILD_DATE,
  );
  if (builds.length === 0) {
    throw new Error(`conda-forge に win-64 の ${name} ${version} がありません`);
  }
  builds.sort((a, b) => b.upload_time.localeCompare(a.upload_time));
  return builds[0];
}

function extractTarEntries(tar: Uint8Array): Array<{ name: string; data: Buffer }> {
  const out: Array<{ name: string; data: Buffer }> = [];
  let off = 0;
  while (off + 512 <= tar.length) {
    const header = tar.subarray(off, off + 512);
    if (header.every((b) => b === 0)) break;
    const rawName = Buffer.from(header.subarray(0, 100)).toString("utf-8").replace(/\0.*$/, "");
    const rawPrefix = Buffer.from(header.subarray(345, 500)).toString("utf-8").replace(/\0.*$/, "");
    const name = rawPrefix ? `${rawPrefix}/${rawName}` : rawName;
    const sizeOctal = Buffer.from(header.subarray(124, 136))
      .toString("ascii")
      .replace(/\0.*$/, "")
      .trim();
    const size = sizeOctal ? Number.parseInt(sizeOctal, 8) : 0;
    const typeFlag = header[156];
    const dataStart = off + 512;
    if ((typeFlag === 0 || typeFlag === 0x30) && size > 0) {
      out.push({ name, data: Buffer.from(tar.subarray(dataStart, dataStart + size)) });
    }
    off = dataStart + Math.ceil(size / 512) * 512;
  }
  return out;
}

async function main(): Promise<void> {
  for (const comp of POPPLER_COMPONENTS) {
    const pkg = await findCondaPackage(comp.package, comp.version);
    const url = pkg.download_url.startsWith("//") ? `https:${pkg.download_url}` : pkg.download_url;
    const res = await fetch(url);
    if (!res.ok) throw new Error(`パッケージ取得失敗 (${res.status}): ${url}`);
    const archiveBytes = Buffer.from(await res.arrayBuffer());

    const dest = join(LICENSES_DIR, licenseDir(comp));
    rmSync(dest, { recursive: true, force: true });
    mkdirSync(dest, { recursive: true });
    let count = 0;

    if (!pkg.basename.endsWith(".conda")) {
      throw new Error(`未対応の conda パッケージ形式です (.conda が必要): ${pkg.basename}`);
    }
    for (const entry of readZipEntries(archiveBytes)) {
      if (entry.filename.startsWith("info-") && entry.filename.endsWith(".tar.zst")) {
        const tarBytes = Bun.zstdDecompressSync(entry.read());
        for (const member of extractTarEntries(tarBytes)) {
          if (!member.name.startsWith("info/licenses/")) continue;
          const rel = member.name.slice("info/licenses/".length).replaceAll("\\", "/");
          const parts = rel.split("/").filter((p) => p.length > 0);
          if (!rel || rel.startsWith("/") || parts.includes("..")) {
            throw new Error(`不正なライセンスアーカイブ内パスです: ${member.name}`);
          }
          if (SKIP_SUFFIXES.some((s) => rel.toLowerCase().endsWith(s))) continue;
          const outPath = join(dest, ...parts);
          mkdirSync(dirname(outPath), { recursive: true });
          writeFileSync(outPath, member.data);
          count++;
        }
      }
    }

    for (const [rel, tmpl] of Object.entries(EXTRA[comp.package] ?? {})) {
      const extraUrl = tmpl.replaceAll("{version}", comp.version);
      const extraRes = await fetch(extraUrl);
      if (!extraRes.ok) throw new Error(`追加ライセンス取得失敗 (${extraRes.status}): ${extraUrl}`);
      const outPath = join(dest, rel);
      mkdirSync(dirname(outPath), { recursive: true });
      writeFileSync(outPath, Buffer.from(await extraRes.arrayBuffer()));
      count++;
    }

    if (count === 0) {
      throw new Error(`ライセンス文書が 1 つも見つかりませんでした: ${comp.package} ${comp.version}`);
    }
    console.log(`${licenseDir(comp)}: ${count} files (${pkg.basename})`);
  }
}

if (import.meta.main) {
  main().catch((err) => {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  });
}

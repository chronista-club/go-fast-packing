#!/usr/bin/env bun
/**
 * Mac の .app に Poppler（pdfinfo / pdftotext / pdftoppm）を同梱する（design 13）。
 *
 * Homebrew の keg から 3 本と、それらが読み込む dylib の閉包を `Contents/Resources/poppler/{bin,lib}` に写し、
 * 参照先（絶対パスと @rpath）を bundle 内（実行ファイルは `@executable_path/../lib/`、dylib は `@loader_path/`）
 * へ書き換える。配る各 keg の LICENSE / COPYING を `licenses/<formula>-<版>/` に写し、
 * `THIRD-PARTY-NOTICES.txt` と `components.json` を出力する。
 */
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join, resolve } from "node:path";

export const POPPLER_TOOLS = ["pdfinfo", "pdftotext", "pdftoppm"] as const;
const SYSTEM_PREFIXES = ["/usr/lib/", "/System/"];
const LICENSE_PREFIXES = [
  "LICENSE",
  "LICENCE",
  "COPYING",
  "COPYRIGHT",
  "LGPL-",
  "GPL-",
  "AGPL-",
  "MPL-",
  "Apache-",
  "BSD-",
];
const SBOM_NOTICE_LICENSES: Record<string, string> = {
  "MPL-2.0": "https://mozilla.org/MPL/2.0/",
};
export const HOMEBREW_PREFIXES = ["/opt/homebrew/opt/poppler", "/usr/local/opt/poppler"];
const CELLAR_RE = /\/Cellar\/([^/]+)\/([^/]+)\//;

export const FONTS_CONF = `<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<!-- GFP が同梱する Poppler 用。cad-pdf が FONTCONFIG_FILE で渡す（scripts/release/mac_poppler.ts が書く） -->
<fontconfig>
\t<dir>/System/Library/Fonts</dir>
\t<dir>/Library/Fonts</dir>
\t<dir>~/Library/Fonts</dir>
\t<dir>/System/Library/AssetsV2/com_apple_MobileAsset_Font7</dir>
\t<dir>/System/Library/AssetsV2/com_apple_MobileAsset_Font8</dir>
\t<cachedir prefix="xdg">fontconfig</cachedir>
\t<cachedir>~/.fontconfig</cachedir>
</fontconfig>
`;

export type OtoolRunner = (args: string[]) => string;

export const defaultOtoolRunner: OtoolRunner = (args) => {
  const proc = Bun.spawnSync(args, { stdout: "pipe", stderr: "pipe" });
  if (proc.exitCode !== 0) {
    throw new Error(
      `${args.join(" ")} failed (exit ${proc.exitCode}): ${proc.stderr.toString().trim()}`,
    );
  }
  return proc.stdout.toString();
};

function isFile(p: string): boolean {
  try {
    return statSync(p).isFile();
  } catch {
    return false;
  }
}

function isDir(p: string): boolean {
  try {
    return statSync(p).isDirectory();
  } catch {
    return false;
  }
}

export function defaultPrefix(candidates: string[] = HOMEBREW_PREFIXES): string | null {
  for (const c of candidates) {
    if (POPPLER_TOOLS.every((t) => isFile(join(c, "bin", t)))) {
      return resolve(c);
    }
  }
  return null;
}

export function machODeps(path: string, runner: OtoolRunner = defaultOtoolRunner): string[] {
  const lines = runner(["otool", "-L", path]).split(/\r?\n/).slice(1);
  const out: string[] = [];
  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.endsWith(":")) continue;
    const first = trimmed.split(/\s+/)[0];
    if (first) out.push(first);
  }
  return out;
}

export function machORpaths(path: string, runner: OtoolRunner = defaultOtoolRunner): string[] {
  const lines = runner(["otool", "-l", path]).split(/\r?\n/);
  const rpaths: string[] = [];
  for (let i = 0; i < lines.length; i++) {
    if (lines[i].trim() === "cmd LC_RPATH") {
      for (let j = i + 1; j < Math.min(i + 4, lines.length); j++) {
        const follow = lines[j].trim();
        if (follow.startsWith("path ")) {
          rpaths.push(follow.slice(5).split(" (offset")[0]);
          break;
        }
      }
    }
  }
  return rpaths;
}

function isSystem(reference: string): boolean {
  return SYSTEM_PREFIXES.some((prefix) => reference.startsWith(prefix));
}

function resolveReference(
  reference: string,
  loader: string,
  rpaths: string[],
): string | null {
  const loaderDir = dirname(realpathSync(loader));
  const expand = (p: string) =>
    p.replaceAll("@loader_path", loaderDir).replaceAll("@executable_path", loaderDir);

  if (reference.startsWith("@rpath/")) {
    const rel = reference.slice("@rpath/".length);
    for (const rpath of rpaths) {
      const candidate = join(expand(rpath), rel);
      if (existsSync(candidate)) return realpathSync(candidate);
    }
    return null;
  }
  const candidate = expand(reference);
  return existsSync(candidate) ? realpathSync(candidate) : null;
}

export function closure(
  tools: string[],
  runner: OtoolRunner = defaultOtoolRunner,
): Map<string, string> {
  const found = new Map<string, string>();
  const queue = [...tools];
  while (queue.length > 0) {
    const loader = queue.pop()!;
    let rpaths: string[] | null = null;
    for (const reference of machODeps(loader, runner)) {
      if (isSystem(reference)) continue;
      const name = basename(reference);
      if (found.has(name)) continue;
      if (rpaths === null) {
        rpaths = machORpaths(loader, runner);
      }
      const real = resolveReference(reference, loader, rpaths);
      if (!real) {
        throw new Error(`${loader} が参照する ${reference} が見つかりません`);
      }
      if (real === realpathSync(loader)) continue;
      found.set(name, real);
      queue.push(real);
    }
  }
  return found;
}

export function kegOf(path: string): [string, string] | null {
  const normalized = path.replaceAll("\\", "/");
  const m = CELLAR_RE.exec(normalized);
  return m ? [m[1], m[2]] : null;
}

function kegRoot(path: string): string | null {
  const normalized = path.replaceAll("\\", "/");
  const m = CELLAR_RE.exec(normalized);
  if (!m || m.index === undefined) return null;
  return path.slice(0, m.index + m[0].length);
}

interface LicenseEntry {
  name: string;
  filePath?: string;
  content?: string;
}

function matchesLicenseName(fileName: string): boolean {
  return LICENSE_PREFIXES.some((prefix) => fileName.startsWith(prefix));
}

function kegLicenseEntries(formula: string, version: string, root: string): LicenseEntry[] {
  const entries = new Map<string, LicenseEntry>();
  if (isDir(root)) {
    for (const entry of readdirSync(root, { withFileTypes: true })) {
      if (entry.isFile() && matchesLicenseName(entry.name)) {
        entries.set(entry.name, { name: entry.name, filePath: join(root, entry.name) });
      }
    }
    const reuseDir = join(root, "LICENSES");
    if (isDir(reuseDir)) {
      for (const entry of readdirSync(reuseDir, { withFileTypes: true }).sort((a, b) =>
        a.name.localeCompare(b.name),
      )) {
        if (entry.isFile() && !entries.has(entry.name)) {
          entries.set(entry.name, { name: entry.name, filePath: join(reuseDir, entry.name) });
        }
      }
    }
  }
  if (entries.size > 0) {
    return [...entries.keys()].sort().map((k) => entries.get(k)!);
  }

  const sbomPath = join(root, "sbom.spdx.json");
  if (!isFile(sbomPath)) return [];
  try {
    const sbom = JSON.parse(readFileSync(sbomPath, "utf-8")) as {
      packages?: Array<{
        name?: string;
        SPDXID?: string;
        licenseConcluded?: string;
        downloadLocation?: string;
      }>;
    };
    const archive = (sbom.packages ?? []).find(
      (pkg) => pkg.name === formula && String(pkg.SPDXID ?? "").startsWith("SPDXRef-Archive-"),
    );
    if (!archive) return [];
    const lic = archive.licenseConcluded ?? "";
    const src = String(archive.downloadLocation ?? "");
    const licUrl = SBOM_NOTICE_LICENSES[lic];
    if (
      !licUrl ||
      !(src.startsWith("https://") || src.startsWith("http://") || src.startsWith("ftp://"))
    ) {
      return [];
    }
    const notice =
      `${formula} ${version}\n` +
      `License: ${lic} (${licUrl})\n` +
      `Source Code Form: ${src}\n\n` +
      `This component is distributed in Executable Form under the terms of ${lic}.\n` +
      `You may obtain a copy of the Source Code Form and the License at the URLs above.\n`;
    return [{ name: `${lic}-NOTICE.txt`, content: notice }];
  } catch {
    return [];
  }
}

export function machOFiles(dest: string): string[] {
  const libDir = join(dest, "lib");
  const binDir = join(dest, "bin");
  const libs = isDir(libDir)
    ? readdirSync(libDir)
        .filter((n) => n.endsWith(".dylib"))
        .sort()
        .map((n) => join(libDir, n))
    : [];
  const bins = isDir(binDir)
    ? readdirSync(binDir, { withFileTypes: true })
        .filter((e) => e.isFile())
        .map((e) => e.name)
        .sort()
        .map((n) => join(binDir, n))
    : [];
  return [...libs, ...bins];
}

export interface MacPopplerInfo {
  version: string | null;
  components: Array<{ name: string; version: string; licenses: string[] }>;
  tools: string[];
  libraries: string[];
}

export function stagePopplerMac(
  prefix: string,
  dest: string,
  runner: OtoolRunner = defaultOtoolRunner,
): MacPopplerInfo {
  const tools = POPPLER_TOOLS.map((t) => join(prefix, "bin", t));
  for (const t of tools) {
    if (!isFile(t)) {
      throw new Error(`Poppler の実行ファイルがありません: ${t}`);
    }
  }
  if (existsSync(dest)) {
    throw new Error(`既存の成果物を上書きしません: ${dest}`);
  }

  const libs = closure(tools, runner);
  const references = new Map<string, string[]>();
  for (const t of tools) {
    references.set(
      t,
      machODeps(t, runner).filter((r) => !isSystem(r)),
    );
  }
  for (const [name, real] of libs.entries()) {
    references.set(
      real,
      machODeps(real, runner).filter((r) => !isSystem(r) && basename(r) !== name),
    );
  }

  const binDir = join(dest, "bin");
  const libDir = join(dest, "lib");
  mkdirSync(binDir, { recursive: true });
  mkdirSync(libDir, { recursive: true });

  for (const t of tools) {
    const target = join(binDir, basename(t));
    copyFileSync(t, target);
    chmodSync(target, 0o755);
    for (const reference of references.get(t) ?? []) {
      runner([
        "install_name_tool",
        "-change",
        reference,
        `@executable_path/../lib/${basename(reference)}`,
        target,
      ]);
    }
  }

  for (const name of [...libs.keys()].sort()) {
    const real = libs.get(name)!;
    const target = join(libDir, name);
    copyFileSync(realpathOrSelf(real), target);
    chmodSync(target, 0o755);
    runner(["install_name_tool", "-id", `@loader_path/${name}`, target]);
    for (const reference of references.get(real) ?? []) {
      runner([
        "install_name_tool",
        "-change",
        reference,
        `@loader_path/${basename(reference)}`,
        target,
      ]);
    }
  }

  mkdirSync(join(dest, "etc/fonts"), { recursive: true });
  writeFileSync(join(dest, "etc/fonts/fonts.conf"), FONTS_CONF, "utf-8");

  const kegs = new Map<string, { formula: string; version: string; root: string }>();
  for (const p of [...tools, ...libs.values()]) {
    const resolved = realpathSync(p);
    const keg = kegOf(resolved);
    const root = kegRoot(resolved);
    if (keg && root) {
      kegs.set(`${keg[0]}@${keg[1]}`, { formula: keg[0], version: keg[1], root });
    }
  }

  const components: Array<{ name: string; version: string; licenses: string[] }> = [];
  const sortedKegs = [...kegs.values()].sort((a, b) =>
    a.formula === b.formula ? a.version.localeCompare(b.version) : a.formula.localeCompare(b.formula),
  );
  for (const { formula, version, root } of sortedKegs) {
    const entries = kegLicenseEntries(formula, version, root);
    if (entries.length === 0) {
      rmSync(dest, { recursive: true, force: true });
      throw new Error(`Homebrew keg にライセンス文書が見つかりません: ${formula} ${version} (${root})`);
    }
    const files: string[] = [];
    for (const entry of entries) {
      const target = join(dest, "licenses", `${formula}-${version}`, entry.name);
      mkdirSync(dirname(target), { recursive: true });
      if (entry.filePath) {
        copyFileSync(entry.filePath, target);
      } else {
        writeFileSync(target, entry.content ?? "", "utf-8");
      }
      files.push(entry.name);
    }
    components.push({ name: formula, version, licenses: files });
  }

  const popplerVersion = components.find((c) => c.name === "poppler")?.version ?? null;
  const lines = [
    "GFP が外部プロセスとして同梱する Poppler（pdfinfo / pdftotext / pdftoppm）と、それが読み込むライブラリ（Homebrew の keg から構成）。",
    "これらは GFP 本体とは別プロセスの独立したソフトウェアであり、それぞれのライセンスに従って再頒布しています。",
    "各部品のライセンス本文は licenses/<formula>-<版>/ に同梱しています。",
    "",
    popplerVersion
      ? `Poppler ソースコード入手先 (GPL-2.0-or-later): https://poppler.freedesktop.org/poppler-${popplerVersion}.tar.xz`
      : "Poppler ソースコード入手先 (GPL-2.0-or-later): https://poppler.freedesktop.org/",
    "各 Homebrew formula のビルド定義・上流ソース URL: https://github.com/Homebrew/homebrew-core/tree/HEAD/Formula",
    "",
    ...components.map(
      (c) => `- ${c.name} ${c.version}: ${c.licenses.join(", ")} (licenses/${c.name}-${c.version}/)`,
    ),
    "",
    "This software is based in part on the work of the Independent JPEG Group.",
    "（jpeg-turbo 等の IJG ライセンスが求める表示）",
  ];
  writeFileSync(join(dest, "THIRD-PARTY-NOTICES.txt"), `${lines.join("\n")}\n`, "utf-8");
  const info: MacPopplerInfo = {
    version: popplerVersion,
    components,
    tools: [...POPPLER_TOOLS],
    libraries: [...libs.keys()].sort(),
  };
  writeFileSync(join(dest, "components.json"), `${JSON.stringify(info, null, 1)}\n`, "utf-8");
  return info;
}

function realPathSafe(p: string): string {
  try {
    return realpathSync(p);
  } catch {
    return p;
  }
}

function copypathOrSelf(p: string): string {
  return realPathSafe(p);
}

const realpathOrSelf = copypathOrSelf;

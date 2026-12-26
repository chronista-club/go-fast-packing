// 両 OS 配布パッケージャ (scripts/release/desktop.ts) と Windows GPUI インストーラー契約の単体テスト。
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateRawSync } from "node:zlib";
import { describe, expect, test } from "bun:test";

import {
  assembleMac,
  binaryRevision,
  createZipBuffer,
  LEGAL_FILES,
  licenseDir,
  LICENSES_DIR,
  MAC_BINARIES,
  main as desktopMain,
  parsePlistXml,
  POPPLER_BIN_FILES,
  POPPLER_COMPONENTS,
  POPPLER_URL,
  POPPLER_VERSION,
  stagePoppler,
  WINDOWS_BINARIES,
} from "./desktop";

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(HERE, "../..");

function withTempDir(fn: (dir: string) => void): void {
  const dir = mkdtempSync(join(tmpdir(), "gfp-desktop-test-"));
  try {
    fn(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const TEST_BIN_FILES = ["pdftotext.exe", "poppler.dll", "lerc.dll"];

function makePopplerZip(destZip: string): string {
  const top = "poppler-26.07.0";
  const buf = createZipBuffer([
    { name: `${top}/Library/bin/pdftotext.exe`, data: Buffer.from("exe"), compress: true },
    { name: `${top}/Library/bin/poppler.dll`, data: Buffer.from("dll"), compress: false },
    { name: `${top}/Library/bin/Lerc.dll`, data: Buffer.from("lerc"), compress: true },
    { name: `${top}/Library/bin/glib-2.0-0.dll`, data: Buffer.from("unused") },
    { name: `${top}/Library/include/poppler/x.h`, data: Buffer.from("header") },
    { name: `${top}/Library/lib/poppler.lib`, data: Buffer.from("lib") },
    { name: `${top}/share/poppler/cMap/Adobe-Japan1/UniJIS-UTF16-H`, data: Buffer.from("cmap") },
    { name: `${top}/share/poppler/COPYING`, data: Buffer.from("license") },
  ]);
  writeFileSync(destZip, buf);
  return createHash("sha256").update(buf).digest("hex");
}

function hasFilesRecursively(dir: string): boolean {
  try {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name);
      if (entry.isFile()) return true;
      if (entry.isDirectory() && hasFilesRecursively(full)) return true;
    }
  } catch {
    return false;
  }
  return false;
}

describe("macOS .app bundle assembly", () => {
  test("contains local MCP engines, legal docs, and stable bundle identifier", () => {
    withTempDir((root) => {
      const binaries = join(root, "bin");
      mkdirSync(binaries, { recursive: true });
      for (const name of MAC_BINARIES) {
        writeFileSync(join(binaries, name), name);
      }
      const app = assembleMac({
        binariesDir: binaries,
        outputDir: join(root, "out"),
        version: "0.5.2",
        iconPath: null,
      });
      expect(statSync(app).isDirectory()).toBe(true);
      const info = parsePlistXml(readFileSync(join(app, "Contents/Info.plist"), "utf-8"));
      expect(info.CFBundleIdentifier).toBe("works.gfp.app");
      expect(info.CFBundleShortVersionString).toBe("0.5.2");
      expect(readFileSync(join(app, "Contents/MacOS/gfp-estimate"), "utf-8")).toBe("gfp-estimate");
      expect(readFileSync(join(app, "Contents/MacOS/gfp-plan"), "utf-8")).toBe("gfp-plan");
      expect(readFileSync(join(app, "Contents/MacOS/gfp-law"), "utf-8")).toBe("gfp-law");
      for (const legal of LEGAL_FILES) {
        expect(statSync(join(app, "Contents/Resources", legal)).isFile()).toBe(true);
      }
    });
  });

  test("missing engine fails closed without creating partial bundle", () => {
    withTempDir((root) => {
      writeFileSync(join(root, "gfp-app"), "app");
      expect(() =>
        assembleMac({
          binariesDir: root,
          outputDir: join(root, "out"),
          version: "0.5.2",
          iconPath: null,
        }),
      ).toThrow();
      expect(() => statSync(join(root, "out/GFP.app"))).toThrow();
    });
  });
});

describe("Windows GPUI installer packaging", () => {
  test("packages gfp-gpui.exe + 3 MCPs + Poppler without WebView2 bootstrapper", async () => {
    withTempDir((root) => {
      writeFileSync(
        join(root, "Cargo.toml"),
        '# 日本語の説明\n[workspace.package]\nversion = "0.5.2"\n',
        "utf-8",
      );
      for (const legal of LEGAL_FILES) {
        writeFileSync(join(root, legal), legal, "utf-8");
      }
      for (const name of WINDOWS_BINARIES) {
        writeFileSync(join(root, name), "binary");
      }
      const revision = join(root, "revision.txt");
      writeFileSync(revision, "a".repeat(40), "utf-8");
      const archive = join(root, "poppler.zip");
      const digest = makePopplerZip(archive);
      const out = join(root, "out");
      const artifact = join(out, "GFP-0.5.2-x86_64-pc-windows-msvc.exe");

      const calls: string[][] = [];
      const rc = desktopMain(
        [
          "--binaries",
          root,
          "--output",
          out,
          "--target",
          "x86_64-pc-windows-msvc",
          "--revision-file",
          revision,
          "--poppler-zip",
          archive,
        ],
        {
          repoRoot: root,
          platform: "win32",
          popplerSha256: digest,
          popplerBinFiles: TEST_BIN_FILES,
          runner: (cmd) => {
            calls.push(cmd);
            mkdirSync(out, { recursive: true });
            writeFileSync(artifact, "installer");
          },
        },
      );
      expect(rc).toBe(0);
      expect(WINDOWS_BINARIES[0]).toBe("gfp-gpui.exe");
      expect(calls.length).toBe(1);
      expect(calls[0][0]).toBe("iscc");
      expect(calls[0]).toContain(`/DPopplerDir=${join(resolve(out), "poppler")}`);
      expect(calls[0].some((arg) => arg.includes("WebView2"))).toBe(false);

      const manifest = JSON.parse(readFileSync(`${artifact.slice(0, -4)}.json`, "utf-8"));
      expect(manifest.version).toBe("0.5.2");
      expect(manifest.revision).toBe("a".repeat(40));
      expect(manifest.poppler).toEqual({ version: POPPLER_VERSION, sha256: digest });
      expect(manifest.webview2_bootstrapper).toBeUndefined();
      expect(statSync(join(out, "poppler/Library/bin/pdftotext.exe")).isFile()).toBe(true);
    });
  });
});

describe("Poppler bundle & GPL license closure", () => {
  test("copies only required DLL closure into Library/bin, CJK CMap data, and license texts", () => {
    withTempDir((root) => {
      const archive = join(root, "rel.zip");
      const digest = makePopplerZip(archive);
      const dest = stagePoppler(archive, join(root, "out/poppler"), digest, TEST_BIN_FILES);

      const binNames = readdirSync(join(dest, "Library/bin")).sort();
      expect(binNames).toEqual(["Lerc.dll", "pdftotext.exe", "poppler.dll"]);
      expect(
        readFileSync(join(dest, "share/poppler/cMap/Adobe-Japan1/UniJIS-UTF16-H"), "utf-8"),
      ).toBe("cmap");
      expect(statSync(join(dest, "share/poppler/COPYING")).isFile()).toBe(true);

      const note = readFileSync(join(dest, "THIRD-PARTY-NOTICES.txt"), "utf-8");
      expect(note).toContain(digest);
      expect(note).toContain(POPPLER_URL);
      expect(note).toContain("Independent JPEG Group");
      expect(note).toContain("推定");
      for (const comp of POPPLER_COMPONENTS) {
        expect(note).toContain(`${comp.name} ${comp.version}`);
        expect(note).toContain(comp.license);
        expect(hasFilesRecursively(join(dest, "licenses", licenseDir(comp)))).toBe(true);
      }
    });
  });

  test("fails closed on missing binary, bad sha256, or zip-slip traversal", () => {
    withTempDir((root) => {
      const archive = join(root, "rel.zip");
      const digest = makePopplerZip(archive);

      expect(() =>
        stagePoppler(archive, join(root, "out1"), digest, [...TEST_BIN_FILES, "pdftoppm.exe"]),
      ).toThrow();
      expect(() => statSync(join(root, "out1"))).toThrow();

      expect(() =>
        stagePoppler(archive, join(root, "out2"), "0".repeat(64), TEST_BIN_FILES),
      ).toThrow();
      expect(() => statSync(join(root, "out2"))).toThrow();

      const evilZip = join(root, "evil.zip");
      const evilBuf = createZipBuffer([
        { name: "poppler-26.07.0/Library/bin/../../../../evil.txt", data: Buffer.from("x") },
      ]);
      writeFileSync(evilZip, evilBuf);
      const evilDigest = createHash("sha256").update(evilBuf).digest("hex");
      expect(() =>
        stagePoppler(evilZip, join(root, "out3"), evilDigest, TEST_BIN_FILES),
      ).toThrow();
      expect(() => statSync(join(root, "evil.txt"))).toThrow();
    });
  });

  test("pinned POPPLER_BIN_FILES and license table stay consistent", () => {
    for (const tool of ["pdfinfo.exe", "pdftotext.exe", "pdftoppm.exe", "poppler.dll"]) {
      expect(POPPLER_BIN_FILES).toContain(tool);
    }
    expect(POPPLER_BIN_FILES.filter((n) => n.startsWith("api-ms-win-"))).toEqual([]);
    const owned = POPPLER_COMPONENTS.flatMap((c) => [...c.files]);
    expect(owned.length).toBe(new Set(owned).size);
    expect(new Set(owned)).toEqual(new Set(POPPLER_BIN_FILES));
    for (const comp of POPPLER_COMPONENTS) {
      expect(hasFilesRecursively(join(LICENSES_DIR, licenseDir(comp)))).toBe(true);
    }
  });
});

describe("binary provenance & release workflow contracts", () => {
  test("validates 40-char git revision", () => {
    withTempDir((root) => {
      const revFile = join(root, "revision.txt");
      writeFileSync(revFile, "a8cb2ce0fc4e010dbf6e95967f4e8969a80a118d\n");
      expect(binaryRevision(revFile)).toBe("a8cb2ce0fc4e010dbf6e95967f4e8969a80a118d");
      writeFileSync(revFile, "nightly\n");
      expect(() => binaryRevision(revFile)).toThrow();
    });
  });

  test("Windows release workflow, Inno Setup, and smoke script target GPUI (gfp-gpui.exe)", () => {
    const wf = readFileSync(join(REPO_ROOT, ".github/workflows/release-windows.yml"), "utf-8");
    for (const crate of [
      "-p gfp-gpui",
      "-p gfp-estimate",
      "-p cad-plan --bin gfp-plan",
      "-p gfp-law --bin gfp-law",
    ]) {
      expect(wf).toContain(crate);
    }
    expect(wf).toContain("scripts/release/desktop.ts");
    expect(wf).toContain("scripts/release/smoke_windows.ps1");
    expect(wf).toContain("gh release upload");
    expect(wf).not.toContain("setup-python");

    const smoke = readFileSync(join(REPO_ROOT, "scripts/release/smoke_windows.ps1"), "utf-8");
    const iss = readFileSync(join(REPO_ROOT, "scripts/release/windows.iss"), "utf-8");
    for (const exe of WINDOWS_BINARIES) {
      expect(smoke).toContain(exe);
      expect(iss).toContain(exe);
    }
    for (const legal of LEGAL_FILES) {
      expect(iss).toContain(legal);
      expect(smoke).toContain(legal);
    }
    expect(iss).toContain("Japanese.isl");
    expect(iss).toContain("desktopicon");
    expect(iss).toContain("icon.ico");
  });
});

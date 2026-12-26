// macOS .app への Homebrew Poppler 同梱処理 (scripts/release/mac_poppler.ts) の契約テスト。
import {
  accessSync,
  chmodSync,
  constants,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, extname, join, resolve } from "node:path";
import { describe, expect, test } from "bun:test";

import {
  closure,
  defaultPrefix,
  kegOf,
  machODeps,
  machOFiles,
  POPPLER_TOOLS,
  stagePopplerMac,
  type OtoolRunner,
} from "./mac_poppler";

function withTempDir(fn: (dir: string) => void): void {
  const dir = mkdtempSync(join(tmpdir(), "gfp-mac-poppler-test-"));
  try {
    fn(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function makeFakePrefix(root: string): string {
  const poppler = join(root, "Cellar/poppler/26.10.0");
  const freetype = join(root, "Cellar/freetype/2.15.0");
  mkdirSync(join(poppler, "bin"), { recursive: true });
  mkdirSync(join(poppler, "lib"), { recursive: true });
  mkdirSync(join(poppler, "share/poppler/cMap/Adobe-Japan1"), { recursive: true });
  writeFileSync(join(poppler, "share/poppler/cMap/Adobe-Japan1/UniJIS-UTF16-H"), "cmap");
  writeFileSync(join(poppler, "COPYING"), "GPL-2.0-or-later");
  for (const tool of ["pdfinfo", "pdftotext", "pdftoppm"]) {
    const p = join(poppler, "bin", tool);
    writeFileSync(p, tool);
    chmodSync(p, 0o555);
  }
  writeFileSync(join(poppler, "lib/libpoppler.165.0.0.dylib"), "poppler");
  symlinkSync("libpoppler.165.0.0.dylib", join(poppler, "lib/libpoppler.165.dylib"));
  mkdirSync(join(freetype, "lib"), { recursive: true });
  writeFileSync(join(freetype, "lib/libfreetype.6.dylib"), "freetype");
  writeFileSync(join(freetype, "LICENSE.TXT"), "FTL");
  mkdirSync(join(root, "opt"), { recursive: true });
  symlinkSync(poppler, join(root, "opt/poppler"), "dir");
  symlinkSync(freetype, join(root, "opt/freetype"), "dir");
  mkdirSync(join(root, "etc/fonts/conf.d"), { recursive: true });
  writeFileSync(
    join(root, "etc/fonts/fonts.conf"),
    "<fontconfig><cachedir>/opt/homebrew/var/cache/fontconfig</cachedir></fontconfig>",
  );
  return join(root, "opt/poppler");
}

function createFakeRunner(root: string): {
  runner: OtoolRunner;
  calls: string[][];
  deps: Record<string, string[]>;
} {
  const calls: string[][] = [];
  const freetype = `${root}/opt/freetype/lib/libfreetype.6.dylib`;
  const deps: Record<string, string[]> = {
    pdftoppm: ["@rpath/libpoppler.165.dylib", freetype, "/usr/lib/libSystem.B.dylib"],
    pdftotext: ["@rpath/libpoppler.165.dylib", "/usr/lib/libSystem.B.dylib"],
    pdfinfo: ["@rpath/libpoppler.165.dylib", "/usr/lib/libc++.1.dylib"],
    "libpoppler.165.0.0.dylib": [
      `${root}/opt/poppler/lib/libpoppler.165.dylib`,
      freetype,
      "/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation",
    ],
    "libfreetype.6.dylib": [freetype, "/usr/lib/libSystem.B.dylib"],
  };

  const runner: OtoolRunner = (args) => {
    calls.push([...args]);
    if (args[0] === "otool" && args[1] === "-L") {
      const name = basename(realpathSync(args[2]));
      const lines = [
        `${args[2]}:`,
        ...(deps[name] ?? []).map(
          (d) => `\t${d} (compatibility version 1.0.0, current version 1.0.0)`,
        ),
      ];
      return `${lines.join("\n")}\n`;
    }
    if (args[0] === "otool" && args[1] === "-l") {
      return extname(args[2]) === ".dylib"
        ? ""
        : "Load command 12\n          cmd LC_RPATH\n      cmdsize 32\n         path @loader_path/../lib (offset 12)\n";
    }
    return "";
  };
  return { runner, calls, deps };
}

describe("Mach-O pure parsing helpers", () => {
  test("skips fat binary headers in otool -L", () => {
    const out = machODeps("/x/pdfinfo", (args) => {
      return `${args[2]}:\n${args[2]} (architecture arm64):\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0, current version 1.0.0)\n`;
    });
    expect(out).toEqual(["/usr/lib/libSystem.B.dylib"]);
  });

  test("extracts formula and version from Homebrew Cellar path", () => {
    expect(kegOf("/opt/homebrew/Cellar/poppler/26.10.0/lib/libpoppler.165.0.0.dylib")).toEqual([
      "poppler",
      "26.10.0",
    ]);
    expect(kegOf("/usr/lib/libSystem.B.dylib")).toBeNull();
  });
});

const posixTest = process.platform === "win32" ? test.skip : test;

describe("Homebrew Poppler dylib closure & staging (POSIX)", () => {
  posixTest("resolves @rpath and absolute references while skipping system libraries", () => {
    withTempDir((root) => {
      const prefix = makeFakePrefix(root);
      const { runner } = createFakeRunner(root);
      const libs = closure(
        POPPLER_TOOLS.map((t) => join(prefix, "bin", t)),
        runner,
      );
      expect([...libs.keys()].sort()).toEqual(["libfreetype.6.dylib", "libpoppler.165.dylib"]);
      expect(libs.get("libpoppler.165.dylib")).toBe(
        realpathSync(join(root, "Cellar/poppler/26.10.0/lib/libpoppler.165.0.0.dylib")),
      );
    });
  });

  posixTest("stages tools, libraries, fonts.conf, licenses, and rewrites install_name", () => {
    withTempDir((root) => {
      const prefix = makeFakePrefix(root);
      const { runner, calls } = createFakeRunner(root);
      const dest = join(root, "out/poppler");
      const info = stagePopplerMac(prefix, dest, runner);

      expect(readdirSync(join(dest, "bin")).sort()).toEqual(["pdfinfo", "pdftoppm", "pdftotext"]);
      accessSync(join(dest, "bin/pdftoppm"), constants.X_OK);
      expect(lstatSync(join(dest, "lib/libpoppler.165.dylib")).isSymbolicLink()).toBe(false);
      expect(readFileSync(join(dest, "etc/fonts/fonts.conf"), "utf-8")).toContain(
        "<dir>/System/Library/Fonts</dir>",
      );
      expect(readFileSync(join(dest, "licenses/poppler-26.10.0/COPYING"), "utf-8")).toBe(
        "GPL-2.0-or-later",
      );
      const notices = readFileSync(join(dest, "THIRD-PARTY-NOTICES.txt"), "utf-8");
      expect(notices).toContain("poppler 26.10.0");
      expect(notices).toContain("Independent JPEG Group");
      expect(info.version).toBe("26.10.0");

      const rewrites = calls.filter((c) => c[0] === "install_name_tool");
      expect(rewrites).toContainEqual([
        "install_name_tool",
        "-change",
        "@rpath/libpoppler.165.dylib",
        "@executable_path/../lib/libpoppler.165.dylib",
        join(dest, "bin/pdftoppm"),
      ]);
      expect(machOFiles(dest).map((p) => basename(p))).toEqual([
        "libfreetype.6.dylib",
        "libpoppler.165.dylib",
        "pdfinfo",
        "pdftoppm",
        "pdftotext",
      ]);
    });
  });

  posixTest("collects SPDX/MPL SBOM notices and fails closed on missing GPL license text", () => {
    withTempDir((root) => {
      const prefix = makeFakePrefix(root);
      const glib = join(root, "Cellar/glib/2.90.2");
      const nss = join(root, "Cellar/nss/3.134");
      mkdirSync(join(glib, "lib"), { recursive: true });
      writeFileSync(join(glib, "lib/libglib-2.0.0.dylib"), "glib");
      writeFileSync(join(glib, "LGPL-2.1-or-later.txt"), "GNU LESSER GENERAL PUBLIC LICENSE");
      mkdirSync(join(nss, "lib"), { recursive: true });
      writeFileSync(join(nss, "lib/libnss3.dylib"), "nss");
      writeFileSync(
        join(nss, "sbom.spdx.json"),
        JSON.stringify({
          packages: [
            {
              SPDXID: "SPDXRef-Archive-nss-src",
              name: "nss",
              versionInfo: "3.134",
              licenseConcluded: "MPL-2.0",
              downloadLocation:
                "https://ftp.mozilla.org/pub/security/nss/releases/NSS_3_134_RTM/src/nss-3.134.tar.gz",
            },
          ],
        }),
      );
      symlinkSync(glib, join(root, "opt/glib"), "dir");
      symlinkSync(nss, join(root, "opt/nss"), "dir");

      const { runner, deps } = createFakeRunner(root);
      const glibLib = `${root}/opt/glib/lib/libglib-2.0.0.dylib`;
      const nssLib = `${root}/opt/nss/lib/libnss3.dylib`;
      deps["libpoppler.165.0.0.dylib"].push(glibLib, nssLib);
      deps["libglib-2.0.0.dylib"] = [glibLib, "/usr/lib/libSystem.B.dylib"];
      deps["libnss3.dylib"] = [nssLib, "/usr/lib/libSystem.B.dylib"];

      const dest = join(root, "out/poppler");
      stagePopplerMac(prefix, dest, runner);
      expect(readFileSync(join(dest, "licenses/nss-3.134/MPL-2.0-NOTICE.txt"), "utf-8")).toContain(
        "MPL-2.0",
      );

      writeFileSync(
        join(nss, "sbom.spdx.json"),
        JSON.stringify({
          packages: [
            {
              SPDXID: "SPDXRef-Archive-nss-src",
              name: "nss",
              licenseConcluded: "GPL-2.0-or-later",
              downloadLocation: "https://example.com/src.tar.gz",
            },
          ],
        }),
      );
      expect(() => stagePopplerMac(prefix, join(root, "out/poppler-fail"), runner)).toThrow();
    });
  });

  posixTest("detects Homebrew prefix and refuses missing tools", () => {
    withTempDir((root) => {
      expect(defaultPrefix([join(root, "none")])).toBeNull();
      const prefix = makeFakePrefix(root);
      expect(defaultPrefix([join(root, "none"), prefix])).toBe(resolve(prefix));
      unlinkSync(join(prefix, "bin/pdftotext"));
      const { runner } = createFakeRunner(root);
      expect(() => stagePopplerMac(prefix, join(root, "out/poppler"), runner)).toThrow();
    });
  });
});

// macOS ローカル .app 生成・配置タスク (scripts/release/mac.ts) の契約テスト。
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { describe, expect, test } from "bun:test";

import { LEGAL_FILES, MAC_BINARIES, parsePlistXml, writePlistXml } from "./desktop";
import { bundleMac, installMac, type MacTaskDeps } from "./mac";

function withTempDir(fn: (dir: string) => void): void {
  const dir = mkdtempSync(join(tmpdir(), "gfp-mac-task-test-"));
  try {
    fn(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function makeApp(appPath: string, bundleId = "works.gfp.app"): void {
  mkdirSync(join(appPath, "Contents/MacOS"), { recursive: true });
  mkdirSync(join(appPath, "Contents/Resources"), { recursive: true });
  for (const name of MAC_BINARIES) {
    writeFileSync(join(appPath, "Contents/MacOS", name), name);
  }
  for (const legal of LEGAL_FILES) {
    writeFileSync(join(appPath, "Contents/Resources", legal), legal);
  }
  writeFileSync(
    join(appPath, "Contents/Info.plist"),
    writePlistXml({
      CFBundleIdentifier: bundleId,
      CFBundleExecutable: "gfp-app",
    }),
  );
}

function setupFakeRepo(root: string): {
  calls: string[][];
  makeDeps: (opts?: {
    buildFail?: boolean;
    running?: boolean;
    stubborn?: boolean;
    badSignature?: boolean;
    identity?: string;
  }) => MacTaskDeps;
} {
  writeFileSync(join(root, "Cargo.toml"), '[workspace.package]\nversion = "0.5.2"\n');
  for (const legal of LEGAL_FILES) {
    writeFileSync(join(root, legal), legal);
  }
  mkdirSync(join(root, "apps/desktop/native/assets"), { recursive: true });
  writeFileSync(join(root, "apps/desktop/native/assets/icon.icns"), "icon");

  const calls: string[][] = [];
  const makeDeps = (
    opts: {
      buildFail?: boolean;
      running?: boolean;
      stubborn?: boolean;
      badSignature?: boolean;
      identity?: string;
    } = {},
  ): MacTaskDeps => {
    let isStopped = false;
    return {
      repoRoot: root,
      env: {
        GFP_CODESIGN_IDENTITY: opts.identity ?? "Developer ID Application: Test Identity",
      },
      exec: (cmd) => {
        calls.push([...cmd]);
        if (cmd[0] === "cargo" && cmd[1] === "metadata") {
          return {
            exitCode: 0,
            stdout: JSON.stringify({ target_directory: join(root, "custom target") }),
            stderr: "",
          };
        }
        if (cmd[0] === "cargo" && cmd[1] === "build") {
          if (opts.buildFail) return { exitCode: 1, stdout: "", stderr: "cargo build failed" };
          const profile = cmd.includes("--release") ? "release" : "debug";
          const binIdx = cmd.indexOf("--bin");
          const pkgIdx = cmd.indexOf("-p");
          const binName = binIdx >= 0 ? cmd[binIdx + 1] : cmd[pkgIdx + 1];
          const outBin = join(root, "custom target", profile, binName);
          mkdirSync(join(root, "custom target", profile), { recursive: true });
          writeFileSync(outBin, binName);
          return { exitCode: 0, stdout: "", stderr: "" };
        }
        if (cmd[0] === "pgrep") {
          const running = Boolean(opts.running && (!isStopped || opts.stubborn));
          return { exitCode: running ? 0 : 1, stdout: "", stderr: "" };
        }
        if (cmd[0] === "pkill") {
          isStopped = true;
          return { exitCode: 0, stdout: "", stderr: "" };
        }
        if (cmd[0] === "codesign" && opts.badSignature) {
          return { exitCode: 1, stdout: "", stderr: "bad signature" };
        }
        return { exitCode: 0, stdout: "", stderr: "" };
      },
    };
  };

  return { calls, makeDeps };
}

describe("macOS bundle & install task orchestration", () => {
  test("defaults to GPUI binary staged as gfp-app without running build-ui", () => {
    withTempDir((root) => {
      const { calls, makeDeps } = setupFakeRepo(root);
      const dest = join(root, "dist/GFP.app");
      bundleMac(
        {
          destination: dest,
          debug: true,
          noPoppler: true,
          legacyWebview: false,
        },
        makeDeps(),
      );
      expect(readFileSync(join(dest, "Contents/MacOS/gfp-app"), "utf-8")).toBe("gfp-gpui");
      expect(readFileSync(join(dest, "Contents/MacOS/gfp-estimate"), "utf-8")).toBe("gfp-estimate");
      expect(readFileSync(join(dest, "Contents/MacOS/gfp-plan"), "utf-8")).toBe("gfp-plan");
      expect(readFileSync(join(dest, "Contents/MacOS/gfp-law"), "utf-8")).toBe("gfp-law");
      const info = parsePlistXml(readFileSync(join(dest, "Contents/Info.plist"), "utf-8"));
      expect(info.CFBundleIdentifier).toBe("works.gfp.app");

      expect(calls).not.toContainEqual(["bun", "run", "build-ui"]);
      expect(calls).not.toContainEqual(["mise", "run", "build-ui"]);
      expect(calls).toContainEqual(["cargo", "build", "--locked", "-p", "gfp-gpui"]);
      const signed = calls.filter((c) => c[0] === "codesign" && c.includes("--sign"));
      expect(signed.map((c) => basename(c[c.length - 1]))).toEqual([
        "gfp-app",
        "gfp-estimate",
        "gfp-plan",
        "gfp-law",
        "GFP.app",
      ]);
    });
  });

  test("legacyWebview option runs build-ui and builds gfp-app", () => {
    withTempDir((root) => {
      const { calls, makeDeps } = setupFakeRepo(root);
      const dest = join(root, "dist/GFP.app");
      bundleMac(
        {
          destination: dest,
          debug: true,
          noPoppler: true,
          legacyWebview: true,
        },
        makeDeps(),
      );
      expect(readFileSync(join(dest, "Contents/MacOS/gfp-app"), "utf-8")).toBe("gfp-app");
      expect(calls[0]).toEqual(["bun", "run", "build-ui"]);
      expect(calls).toContainEqual(["cargo", "build", "--locked", "-p", "gfp-app"]);
    });
  });

  test("preserves previous output when build fails or app is currently running", () => {
    withTempDir((root) => {
      const { makeDeps } = setupFakeRepo(root);
      const dest = join(root, "dist/GFP.app");
      makeApp(dest);
      writeFileSync(join(dest, "previous"), "keep");

      expect(() =>
        bundleMac({ destination: dest, debug: true, noPoppler: true }, makeDeps({ buildFail: true })),
      ).toThrow();
      expect(existsSync(join(dest, "previous"))).toBe(true);

      expect(() =>
        bundleMac({ destination: dest, debug: true, noPoppler: true }, makeDeps({ running: true })),
      ).toThrow(/起動中/);
      expect(existsSync(join(dest, "previous"))).toBe(true);
    });
  });

  test("install backs up existing app, stops running app when needed, and refuses bad signatures", () => {
    withTempDir((root) => {
      const { calls, makeDeps } = setupFakeRepo(root);
      const source = join(root, "dist/GFP.app");
      const target = join(root, "Applications/GFP.app");
      makeApp(source);
      makeApp(target);
      writeFileSync(join(target, "previous"), "keep");

      expect(() => installMac(source, target, makeDeps({ badSignature: true }))).toThrow();
      expect(existsSync(join(target, "previous"))).toBe(true);

      expect(() =>
        installMac(source, target, makeDeps({ running: true, stubborn: true })),
      ).toThrow();
      expect(existsSync(join(target, "previous"))).toBe(true);

      calls.length = 0;
      installMac(source, target, makeDeps({ running: true }));
      expect(existsSync(join(target, "previous"))).toBe(false);
      const backups = readdirSync(join(root, "Applications")).filter((n) =>
        n.startsWith("GFP.backup-"),
      );
      expect(backups.length).toBe(1);
      expect(calls.some((c) => c[0] === "pkill")).toBe(true);
      expect(calls[calls.length - 1]).toEqual(["open", resolve(target)]);
    });
  });

  test("install rejects same path accessed through parent directory symlink / junction", () => {
    withTempDir((root) => {
      const { calls, makeDeps } = setupFakeRepo(root);
      const source = join(root, "dist/GFP.app");
      makeApp(source);
      const alias = join(root, "alias");
      symlinkSync(
        dirname(source),
        alias,
        process.platform === "win32" ? "junction" : "dir",
      );
      expect(() => installMac(source, join(alias, "GFP.app"), makeDeps())).toThrow(
        /別のディレクトリ/,
      );
      expect(calls.some((c) => c[0] === "open")).toBe(false);
    });
  });
});

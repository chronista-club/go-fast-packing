// 開発オンボーディング・クロスプラットフォーム起動/検証ランナー (scripts/dev.ts) の契約テスト。
import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import {
  buildCargoEnv,
  diagnoseEnvironment,
  discoverWindowsBuildDirs,
  isRustcSupported,
  parseRustcVersion,
  runApp,
  runAppWebview,
  runBuildUi,
  runBundleWin,
  runCiLocal,
  runCiRust,
  runCiWeb,
  runFormal,
} from "./dev";

function withTempDir(fn: (dir: string) => void): void {
  const dir = mkdtempSync(join(tmpdir(), "gfp-dev-test-"));
  try {
    fn(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

describe("rustc version check", () => {
  test("parses rustc output and enforces minimum 1.100.1", () => {
    expect(parseRustcVersion("rustc 1.96.0 (ac68faa20 2026-05-25)")).toEqual([1, 96, 0]);
    expect(parseRustcVersion("rustc 1.101.0 (4fe83d837 2026-12-22)")).toEqual([1, 101, 0]);
    expect(parseRustcVersion("rustc 1.102.0-nightly (abcdef123 2026-12-25)")).toEqual([1, 102, 0]);
    expect(parseRustcVersion("invalid")).toBeNull();

    expect(isRustcSupported([1, 96, 0])).toBe(false);
    expect(isRustcSupported([1, 100, 0])).toBe(false);
    expect(isRustcSupported([1, 100, 1])).toBe(true);
    expect(isRustcSupported([1, 101, 0])).toBe(true);
  });
});

describe("Windows build tool auto-discovery", () => {
  test("discovers VS bundled CMake and latest Windows Kits x64 bin without duplicating PATH", () => {
    withTempDir((tmp) => {
      const progX86 = join(tmp, "Program Files (x86)");
      const cmakeDir = join(
        progX86,
        "Microsoft Visual Studio",
        "2022",
        "BuildTools",
        "Common7",
        "IDE",
        "CommonExtensions",
        "Microsoft",
        "CMake",
        "CMake",
        "bin",
      );
      mkdirSync(cmakeDir, { recursive: true });
      writeFileSync(join(cmakeDir, "cmake.exe"), "cmake");

      const sdkOld = join(progX86, "Windows Kits", "10", "bin", "10.0.19041.0", "x64");
      const sdkNew = join(progX86, "Windows Kits", "10", "bin", "10.0.22621.0", "x64");
      for (const dir of [sdkOld, sdkNew]) {
        mkdirSync(dir, { recursive: true });
        writeFileSync(join(dir, "rc.exe"), "rc");
        writeFileSync(join(dir, "fxc.exe"), "fxc");
      }

      const found = discoverWindowsBuildDirs([progX86], "C:\\Windows\\System32");
      expect(found).toEqual([cmakeDir, sdkNew]);

      const existing = `${cmakeDir};${sdkNew};C:\\Windows\\System32`;
      expect(discoverWindowsBuildDirs([progX86], existing)).toEqual([]);
    });
  });

  test("preserves Windows Path casing and sets CARGO_NET_GIT_FETCH_WITH_CLI", () => {
    withTempDir((tmp) => {
      const progX86 = join(tmp, "Program Files (x86)");
      const cmakeDir = join(
        progX86,
        "Microsoft Visual Studio",
        "2022",
        "BuildTools",
        "Common7",
        "IDE",
        "CommonExtensions",
        "Microsoft",
        "CMake",
        "CMake",
        "bin",
      );
      mkdirSync(cmakeDir, { recursive: true });
      writeFileSync(join(cmakeDir, "cmake.exe"), "cmake");

      const env = buildCargoEnv(
        { Path: "C:\\Windows\\System32", SYSTEMROOT: "C:\\Windows" },
        "win32",
        [progX86],
      );
      expect(env.CARGO_NET_GIT_FETCH_WITH_CLI).toBe("true");
      expect("Path" in env).toBe(true);
      expect("PATH" in env).toBe(false);
      expect(env.Path?.startsWith(`${cmakeDir};`)).toBe(true);
    });
  });
});

describe("doctor environment diagnosis", () => {
  test("flags uninitialized submodule, old rustc, and missing cmake on Windows", () => {
    withTempDir((repo) => {
      const items = diagnoseEnvironment({
        repo,
        platform: "win32",
        which: (name) => (name === "protoc" ? "C:\\tools\\protoc.exe" : null),
        runVersion: (cmd) => (cmd[0] === "rustc" ? "rustc 1.96.0 (ac68faa20 2026-05-25)" : null),
        searchRoots: [],
      });
      const byName = Object.fromEntries(items.map((i) => [i.name, i]));
      expect(byName.submodule.status).toBe("error");
      expect(byName.submodule.hint).toContain("git submodule update --init --recursive");
      expect(byName.rustc.status).toBe("error");
      expect(byName.rustc.detail).toContain("1.100.1");
      expect(byName.cmake.status).toBe("error");
    });
  });

  test("flags missing MSVC C++ compiler and Windows SDK even when standalone cmake exists", () => {
    withTempDir((repo) => {
      mkdirSync(join(repo, "vendor", "agent-chat"), { recursive: true });
      writeFileSync(join(repo, "vendor", "agent-chat", "Cargo.toml"), "[package]\nname='x'\n");
      const items = diagnoseEnvironment({
        repo,
        platform: "win32",
        which: (name) =>
          name === "protoc"
            ? "C:\\tools\\protoc.exe"
            : name === "cmake"
              ? "C:\\Program Files\\CMake\\bin\\cmake.exe"
              : null,
        runVersion: (cmd) => (cmd[0] === "rustc" ? "rustc 1.101.0 (4fe83d837 2026-12-22)" : null),
        searchRoots: [],
      });
      const byName = Object.fromEntries(items.map((i) => [i.name, i]));
      expect(byName.cmake.status).toBe("ok");
      expect(byName.msvc?.status).toBe("error");
      expect(byName["windows-sdk"]?.status).toBe("error");
    });
  });

  test("passes when VS BuildTools (MSVC + bundled CMake) and Windows SDK are auto-discovered on Windows", () => {
    withTempDir((repo) => {
      mkdirSync(join(repo, "vendor", "agent-chat"), { recursive: true });
      writeFileSync(join(repo, "vendor", "agent-chat", "Cargo.toml"), "[package]\nname='x'\n");
      const progX86 = join(repo, "Program Files (x86)");
      const cmakeDir = join(
        progX86,
        "Microsoft Visual Studio",
        "2022",
        "BuildTools",
        "Common7",
        "IDE",
        "CommonExtensions",
        "Microsoft",
        "CMake",
        "CMake",
        "bin",
      );
      mkdirSync(cmakeDir, { recursive: true });
      writeFileSync(join(cmakeDir, "cmake.exe"), "cmake");

      const msvcBin = join(
        progX86,
        "Microsoft Visual Studio",
        "2022",
        "BuildTools",
        "VC",
        "Tools",
        "MSVC",
        "14.42.34433",
        "bin",
        "Hostx64",
        "x64",
      );
      mkdirSync(msvcBin, { recursive: true });
      writeFileSync(join(msvcBin, "cl.exe"), "cl");

      const sdkDir = join(progX86, "Windows Kits", "10", "bin", "10.0.22621.0", "x64");
      mkdirSync(sdkDir, { recursive: true });
      writeFileSync(join(sdkDir, "rc.exe"), "rc");
      writeFileSync(join(sdkDir, "fxc.exe"), "fxc");

      const available: Record<string, string> = {
        protoc: "C:\\scoop\\shims\\protoc.exe",
        bun: "C:\\Program Files\\WinGet\\Links\\bun.exe",
        pdftotext: "C:\\scoop\\shims\\pdftotext.exe",
        claude: "C:\\Users\\demo\\.local\\bin\\claude.exe",
      };
      const items = diagnoseEnvironment({
        repo,
        platform: "win32",
        which: (name) => available[name] ?? null,
        runVersion: (cmd) => (cmd[0] === "rustc" ? "rustc 1.101.0 (4fe83d837 2026-12-22)" : null),
        searchRoots: [progX86],
      });
      expect(items.filter((i) => i.status === "error")).toEqual([]);
      const byName = Object.fromEntries(items.map((i) => [i.name, i]));
      expect(byName.msvc.status).toBe("ok");
      expect(byName["windows-sdk"].status).toBe("ok");
      expect(byName.cmake.status).toBe("ok");
      expect(byName.cmake.detail).toContain("自動検出");
    });
  });
});

describe("app build & launch orchestration", () => {
  test("builds 4 binaries separately on Windows and stops when buildOnly is true", () => {
    const calls: string[][] = [];
    const rc = runApp({
      repo: "C:\\repo",
      platform: "win32",
      release: false,
      buildOnly: true,
      targetDir: "C:\\repo\\target",
      baseEnv: { Path: "C:\\Windows\\System32" },
      searchRoots: [],
      runner: (cmd) => {
        calls.push(cmd);
        return 0;
      },
    });
    expect(rc).toBe(0);
    expect(calls).toEqual([
      ["cargo", "build", "-p", "gfp-gpui"],
      ["cargo", "build", "-p", "gfp-estimate"],
      ["cargo", "build", "-p", "cad-plan", "--bin", "gfp-plan"],
      ["cargo", "build", "-p", "gfp-law", "--bin", "gfp-law"],
    ]);
  });

  test("launches gfp-gpui.exe after building when buildOnly is false", () => {
    const calls: string[][] = [];
    const targetDir = join("C:\\repo", "target");
    const rc = runApp({
      repo: "C:\\repo",
      platform: "win32",
      release: true,
      buildOnly: false,
      targetDir,
      baseEnv: { Path: "C:\\Windows\\System32" },
      searchRoots: [],
      runner: (cmd) => {
        calls.push(cmd);
        return 0;
      },
    });
    expect(rc).toBe(0);
    expect(calls[0]).toEqual(["cargo", "build", "--release", "-p", "gfp-gpui"]);
    expect(calls[calls.length - 1]).toEqual([join(targetDir, "release", "gfp-gpui.exe")]);
  });

  test("signs gfp-app inside resolved targetDir on macOS in runAppWebview", () => {
    const calls: string[][] = [];
    const customTarget = "/Volumes/fast-ssd/cargo-target";
    const rc = runAppWebview({
      repo: "/repo",
      platform: "darwin",
      buildOnly: false,
      targetDir: customTarget,
      baseEnv: { PATH: "/usr/bin:/bin" },
      runner: (cmd) => {
        calls.push(cmd);
        return 0;
      },
    });
    expect(rc).toBe(0);
    const expectedBin = join(customTarget, "debug", "gfp-app");
    const codesignCall = calls.find((c) => c[0] === "codesign");
    expect(codesignCall).toEqual([
      "codesign",
      "-s",
      "-",
      "--identifier",
      "works.gfp.app",
      "--force",
      expectedBin,
    ]);
    expect(calls[calls.length - 1]).toEqual([expectedBin]);
  });

  test("bundle-win builds 4 locked binaries, runs desktop.ts packager, and runs smoke_windows.ps1", () => {
    withTempDir((repo) => {
      const calls: string[][] = [];
      const rc = runBundleWin({
        repo,
        platform: "win32",
        debug: false,
        skipSmoke: false,
        targetDir: join(repo, "target"),
        baseEnv: { Path: "C:\\Windows\\System32" },
        searchRoots: [],
        runner: (cmd) => {
          calls.push(cmd);
          return 0;
        },
      });
      expect(rc).toBe(0);
      expect(calls[0]).toEqual(["cargo", "build", "--locked", "--release", "-p", "gfp-gpui"]);
      expect(calls[1]).toEqual(["cargo", "build", "--locked", "--release", "-p", "gfp-estimate"]);
      expect(calls[2]).toEqual([
        "cargo",
        "build",
        "--locked",
        "--release",
        "-p",
        "cad-plan",
        "--bin",
        "gfp-plan",
      ]);
      expect(calls[3]).toEqual([
        "cargo",
        "build",
        "--locked",
        "--release",
        "-p",
        "gfp-law",
        "--bin",
        "gfp-law",
      ]);
      expect(calls[4][0]).toBe("bun");
      expect(calls[4][1]).toBe(join(repo, "scripts", "release", "desktop.ts"));
      expect(calls[5][0]).toBe("powershell");
      expect(calls[5][calls[5].length - 1]).toBe(
        join(repo, "scripts", "release", "smoke_windows.ps1"),
      );
    });
  });

  test("build-ui runs frozen install and build inside apps/desktop/ui", () => {
    const calls: Array<{ cmd: string[]; cwd: string }> = [];
    const rc = runBuildUi({
      repo: "C:\\repo",
      platform: "win32",
      baseEnv: { Path: "C:\\Windows\\System32" },
      searchRoots: [],
      runner: (cmd, cwd) => {
        calls.push({ cmd, cwd });
        return 0;
      },
    });
    expect(rc).toBe(0);
    const uiDir = join("C:\\repo", "apps", "desktop", "ui");
    expect(calls).toEqual([
      { cmd: ["bun", "install", "--frozen-lockfile"], cwd: uiDir },
      { cmd: ["bun", "run", "build"], cwd: uiDir },
    ]);
  });

  test("ci-rust runs CI Rust suite including gfp-desktop-core and strips UPDATE_GOLDEN on golden tests", () => {
    const calls: Array<{ cmd: string[]; env: Record<string, string> }> = [];
    const rc = runCiRust({
      repo: "C:\\repo",
      platform: "win32",
      baseEnv: { Path: "C:\\Windows\\System32", UPDATE_GOLDEN: "1" },
      searchRoots: [],
      runner: (cmd, _cwd, env) => {
        calls.push({ cmd, env: { ...env } });
        return 0;
      },
    });
    expect(rc).toBe(0);
    expect(calls[0].cmd).toEqual(["cargo", "fmt", "--all", "--", "--check"]);
    expect(calls.some((c) => c.cmd.join(" ") === "cargo test -p gfp-desktop-core")).toBe(true);
    const goldenCall = calls[calls.length - 1];
    expect(goldenCall.cmd).toEqual([
      "cargo",
      "test",
      "-p",
      "cad-gltf",
      "-p",
      "cad-dxf",
      "--test",
      "golden",
    ]);
    expect("UPDATE_GOLDEN" in goldenCall.env).toBe(false);
  });

  test("ci-web runs portal tests, desktop UI build/typecheck/tests, and script contract tests", () => {
    const calls: Array<{ cmd: string[]; cwd: string }> = [];
    const repo = "C:\\repo";
    const rc = runCiWeb({
      repo,
      platform: "win32",
      baseEnv: { Path: "C:\\Windows\\System32" },
      searchRoots: [],
      runner: (cmd, cwd) => {
        calls.push({ cmd, cwd });
        return 0;
      },
    });
    expect(rc).toBe(0);
    const portalDir = join(repo, "apps", "portal");
    const uiDir = join(repo, "apps", "desktop", "ui");
    expect(calls).toEqual([
      { cmd: ["bun", "install", "--frozen-lockfile"], cwd: portalDir },
      { cmd: ["bun", "test"], cwd: portalDir },
      { cmd: ["bun", "install", "--frozen-lockfile"], cwd: uiDir },
      { cmd: ["bun", "run", "build"], cwd: uiDir },
      { cmd: ["bun", "x", "tsc", "--noEmit"], cwd: uiDir },
      { cmd: ["bun", "test"], cwd: uiDir },
      {
        cmd: [
          "bun",
          "test",
          "scripts/dev.test.ts",
          "scripts/health.test.ts",
          "scripts/brand/build-ico.test.ts",
          "scripts/release/desktop.test.ts",
          "scripts/release/mac.test.ts",
          "scripts/release/mac_poppler.test.ts",
        ],
        cwd: repo,
      },
    ]);
  });

  test("formal runs Lean 4 then Quint verification scripts", () => {
    const calls: Array<{ cmd: string[]; cwd: string }> = [];
    const repo = "C:\\repo";
    const rc = runFormal({
      repo,
      platform: "win32",
      baseEnv: { Path: "C:\\Windows\\System32" },
      searchRoots: [],
      runner: (cmd, cwd) => {
        calls.push({ cmd, cwd });
        return 0;
      },
    });
    expect(rc).toBe(0);
    expect(calls).toEqual([
      { cmd: ["bun", "formal/lean/check.ts"], cwd: repo },
      { cmd: ["bun", "formal/quint/check.ts"], cwd: repo },
    ]);
  });

  test("ci-local runs health -> check -> ci-rust -> ci-web -> formal and stops on failure", () => {
    const calls: string[][] = [];
    const rc = runCiLocal({
      repo: "C:\\repo",
      platform: "win32",
      baseEnv: { Path: "C:\\Windows\\System32" },
      searchRoots: [],
      runner: (cmd) => {
        calls.push(cmd);
        return 0;
      },
    });
    expect(rc).toBe(0);
    expect(calls[0]).toEqual(["bun", "scripts/health.ts"]);
    expect(calls[calls.length - 1]).toEqual(["bun", "formal/quint/check.ts"]);

    const failCalls: string[][] = [];
    const failRc = runCiLocal({
      repo: "C:\\repo",
      platform: "win32",
      baseEnv: { Path: "C:\\Windows\\System32" },
      searchRoots: [],
      runner: (cmd) => {
        failCalls.push(cmd);
        return 1;
      },
    });
    expect(failRc).toBe(1);
    expect(failCalls).toEqual([["bun", "scripts/health.ts"]]);
  });
});

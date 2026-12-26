#!/usr/bin/env bun
/**
 * クロスプラットフォーム開発オンボーディング・起動・検証ランナー (Windows PowerShell / macOS / Linux 共通)。
 *
 * 使い方 (PowerShell / zsh / bash 共通 — `bun run <task>` が正本):
 *   bun run doctor                             # 前提ツールの診断と不足時の導入コマンド案内
 *   bun run app [--release]                    # GPUI ネイティブ版 (gfp-gpui) + 同梱 MCP 3 本をビルドして起動
 *   bun run app -- --build-only                # 起動せず 4 バイナリのビルドだけ行う（Agent / CI 検証用）
 *   bun run app-webview                        # 旧 WebView 版 (gfp-app + SolidJS UI) をビルドして起動
 *   bun run check                              # 手元検証ゲート (UI build + gfp-gpui/gfp-app test & clippy + UI tsc/test)
 *   bun run ci-local                           # health + check + ci-rust + ci-web + formal 一括検証
 */
import { copyFileSync, existsSync, mkdirSync, readdirSync, rmSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { POPPLER_VERSION } from "./release/desktop";

export const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const MIN_RUSTC_VERSION: [number, number, number] = [1, 100, 1];
export const SCRIPT_TEST_FILES = [
  "scripts/dev.test.ts",
  "scripts/health.test.ts",
  "scripts/brand/build-ico.test.ts",
  "scripts/release/desktop.test.ts",
  "scripts/release/mac.test.ts",
  "scripts/release/mac_poppler.test.ts",
];

export interface CheckItem {
  name: string;
  label: string;
  status: "ok" | "warn" | "error";
  detail: string;
  hint?: string;
}

export function parseRustcVersion(output: string): [number, number, number] | null {
  const m = /\brustc\s+(\d+)\.(\d+)\.(\d+)/.exec(output ?? "");
  if (!m) return null;
  return [Number(m[1]), Number(m[2]), Number(m[3])];
}

export function isRustcSupported(
  version: [number, number, number],
  minVersion: [number, number, number] = MIN_RUSTC_VERSION,
): boolean {
  for (let i = 0; i < 3; i++) {
    if (version[i] > minVersion[i]) return true;
    if (version[i] < minVersion[i]) return false;
  }
  return true;
}

function versionTupleKey(name: string): number[] {
  const nums = name.match(/\d+/g);
  return nums ? nums.map((n) => Number(n)) : [0];
}

function compareNumberTuplesDesc(a: number[], b: number[]): number {
  const len = Math.max(a.length, b.length);
  for (let i = 0; i < len; i++) {
    const av = a[i] ?? 0;
    const bv = b[i] ?? 0;
    if (av !== bv) return bv - av;
  }
  return 0;
}

function normWinDir(p: string): string {
  return p.trim().replace(/[\\/]+$/, "").toLowerCase();
}

export function defaultWindowsSearchRoots(
  env: Record<string, string | undefined> = process.env,
): string[] {
  const roots: string[] = [];
  const pushUnique = (val: string | undefined) => {
    if (!val) return;
    if (!roots.some((r) => normWinDir(r) === normWinDir(val))) {
      roots.push(val);
    }
  };
  pushUnique(env["ProgramFiles(x86)"]);
  pushUnique(env.ProgramFiles);
  pushUnique("C:\\Program Files (x86)");
  pushUnique("C:\\Program Files");
  return roots;
}

function isDir(p: string): boolean {
  try {
    return statSync(p).isDirectory();
  } catch {
    return false;
  }
}

function isFile(p: string): boolean {
  try {
    return statSync(p).isFile();
  } catch {
    return false;
  }
}

/**
 * Windows で既定 PATH に未登録になりやすい Visual Studio 同梱 CMake と
 * 最新 Windows Kits 10 x64 bin (`rc.exe` / `fxc.exe`) を自動探索する。
 */
export function discoverWindowsBuildDirs(
  searchRoots: string[],
  existingPath = "",
): string[] {
  const sep = existingPath.includes(";") || existingPath.includes("\\") || process.platform === "win32"
    ? ";"
    : ":";
  const existing = new Set(
    existingPath
      .split(sep)
      .map((s) => normWinDir(s))
      .filter((s) => s.length > 0),
  );
  const discovered: string[] = [];
  const addOnce = (dir: string) => {
    const key = normWinDir(dir);
    if (!existing.has(key) && !discovered.some((d) => normWinDir(d) === key)) {
      discovered.push(dir);
    }
  };

  // 1. Visual Studio BuildTools / Community / Professional / Enterprise 同梱 CMake
  for (const root of searchRoots) {
    const vsBase = join(root, "Microsoft Visual Studio");
    if (!isDir(vsBase)) continue;
    const years = readdirSync(vsBase).sort().reverse();
    let foundCmake: string | null = null;
    for (const year of years) {
      const yearDir = join(vsBase, year);
      if (!isDir(yearDir)) continue;
      for (const edition of readdirSync(yearDir).sort()) {
        const cmakeBin = join(
          yearDir,
          edition,
          "Common7",
          "IDE",
          "CommonExtensions",
          "Microsoft",
          "CMake",
          "CMake",
          "bin",
        );
        if (isFile(join(cmakeBin, "cmake.exe"))) {
          foundCmake = cmakeBin;
          break;
        }
      }
      if (foundCmake) break;
    }
    if (foundCmake) {
      addOnce(foundCmake);
      break;
    }
  }

  // 2. Windows Kits 10 bin/<ver>/x64 (rc.exe / fxc.exe)
  const sdkCandidates: Array<{ ver: number[]; dir: string }> = [];
  for (const root of searchRoots) {
    const kitsBin = join(root, "Windows Kits", "10", "bin");
    if (!isDir(kitsBin)) continue;
    for (const verName of readdirSync(kitsBin)) {
      const x64Dir = join(kitsBin, verName, "x64");
      if (
        isDir(x64Dir) &&
        (isFile(join(x64Dir, "rc.exe")) || isFile(join(x64Dir, "fxc.exe")))
      ) {
        sdkCandidates.push({ ver: versionTupleKey(verName), dir: x64Dir });
      }
    }
  }
  if (sdkCandidates.length > 0) {
    sdkCandidates.sort((a, b) => compareNumberTuplesDesc(a.ver, b.ver));
    addOnce(sdkCandidates[0].dir);
  }

  return discovered;
}

function findWindowsMsvcCompiler(searchRoots: string[]): string | null {
  for (const root of searchRoots) {
    const vsBase = join(root, "Microsoft Visual Studio");
    if (!isDir(vsBase)) continue;
    for (const year of readdirSync(vsBase).sort().reverse()) {
      const yearDir = join(vsBase, year);
      if (!isDir(yearDir)) continue;
      for (const edition of readdirSync(yearDir).sort()) {
        const msvcRoot = join(yearDir, edition, "VC", "Tools", "MSVC");
        if (!isDir(msvcRoot)) continue;
        const versions = readdirSync(msvcRoot).sort((a, b) =>
          compareNumberTuplesDesc(versionTupleKey(a), versionTupleKey(b)),
        );
        for (const ver of versions) {
          for (const hostArch of [
            join("Hostx64", "x64"),
            join("Hostarm64", "arm64"),
            join("Hostarm64", "x64"),
          ]) {
            const clPath = join(msvcRoot, ver, "bin", hostArch, "cl.exe");
            if (isFile(clPath)) return clPath;
          }
        }
      }
    }
  }
  return null;
}

function findPathKey(env: Record<string, string | undefined>): string {
  for (const key of Object.keys(env)) {
    if (key.toUpperCase() === "PATH") return key;
  }
  return "PATH";
}

export function buildCargoEnv(
  baseEnv: Record<string, string | undefined> = process.env,
  platform: string = process.platform,
  searchRoots?: string[],
): Record<string, string> {
  const env: Record<string, string> = {};
  for (const [k, v] of Object.entries(baseEnv)) {
    if (v !== undefined) env[k] = v;
  }
  if (!env.CARGO_NET_GIT_FETCH_WITH_CLI) {
    env.CARGO_NET_GIT_FETCH_WITH_CLI = "true";
  }
  if (platform === "win32") {
    const pathKey = findPathKey(env);
    const currentPath = env[pathKey] ?? "";
    const roots = searchRoots ?? defaultWindowsSearchRoots(env);
    const extraDirs = discoverWindowsBuildDirs(roots, currentPath);
    if (extraDirs.length > 0) {
      const prefix = extraDirs.join(";");
      env[pathKey] = currentPath ? `${prefix};${currentPath}` : prefix;
    }
  }
  return env;
}

function defaultRunVersion(cmd: string[]): string | null {
  try {
    const proc = Bun.spawnSync(cmd, { stdout: "pipe", stderr: "pipe" });
    if (proc.exitCode !== 0) return null;
    const text = (proc.stdout.toString() || proc.stderr.toString()).trim();
    return text.split(/\r?\n/)[0] ?? "";
  } catch {
    return null;
  }
}

export interface DiagnoseOptions {
  repo?: string;
  platform?: string;
  which?: (name: string) => string | null;
  runVersion?: (cmd: string[]) => string | null;
  searchRoots?: string[];
}

export function diagnoseEnvironment(opts: DiagnoseOptions = {}): CheckItem[] {
  const repo = opts.repo ?? REPO_ROOT;
  const platform = opts.platform ?? process.platform;
  const isWin = platform === "win32";
  const whichFn = opts.which ?? ((name: string) => Bun.which(name));
  const runVer = opts.runVersion ?? defaultRunVersion;
  const roots = opts.searchRoots ?? (isWin ? defaultWindowsSearchRoots() : []);
  const extraWinDirs = isWin ? discoverWindowsBuildDirs(roots) : [];

  const items: CheckItem[] = [];

  // 1. vendor/agent-chat submodule
  if (isFile(join(repo, "vendor", "agent-chat", "Cargo.toml"))) {
    items.push({
      name: "submodule",
      label: "共有チャット基盤 (vendor/agent-chat)",
      status: "ok",
      detail: "初期化済み",
    });
  } else {
    items.push({
      name: "submodule",
      label: "共有チャット基盤 (vendor/agent-chat)",
      status: "error",
      detail: "submodule が未初期化です",
      hint: "git submodule update --init --recursive",
    });
  }

  // 2. Rust toolchain (>= 1.100.1)
  const minVerStr = MIN_RUSTC_VERSION.join(".");
  const rustcOut = runVer(["rustc", "--version"]);
  const parsedRustc = rustcOut ? parseRustcVersion(rustcOut) : null;
  if (!rustcOut || !parsedRustc) {
    items.push({
      name: "rustc",
      label: "Rust コンパイラ (rustc)",
      status: "error",
      detail: `未検出（${minVerStr} 以上が必要）`,
      hint: isWin
        ? "winget install Rustlang.Rustup  （導入後 PowerShell を開き直して rustup default stable）"
        : "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh",
    });
  } else if (!isRustcSupported(parsedRustc)) {
    items.push({
      name: "rustc",
      label: "Rust コンパイラ (rustc)",
      status: "error",
      detail: `${rustcOut}（creo-ui が rustc ${minVerStr} 以上を要求）`,
      hint: "rustup toolchain install stable --component rustfmt --component clippy ; rustup default stable",
    });
  } else {
    items.push({
      name: "rustc",
      label: "Rust コンパイラ (rustc)",
      status: "ok",
      detail: rustcOut,
    });
  }

  // 3. protoc
  const protocPath = whichFn("protoc");
  if (protocPath) {
    items.push({
      name: "protoc",
      label: "Protocol Buffers (protoc)",
      status: "ok",
      detail: protocPath,
    });
  } else {
    items.push({
      name: "protoc",
      label: "Protocol Buffers (protoc)",
      status: "error",
      detail: "未検出",
      hint: isWin
        ? "winget install Google.Protobuf  または  scoop install main/protoc"
        : "brew install protobuf",
    });
  }

  // 4. Windows C++ (MSVC) / Windows SDK / CMake / NASM
  if (isWin) {
    const msvcHint =
      'winget install Microsoft.VisualStudio.2022.BuildTools --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"';
    const clPath = whichFn("cl") ?? findWindowsMsvcCompiler(roots);
    if (clPath) {
      items.push({
        name: "msvc",
        label: "Visual Studio C++ Build Tools (cl.exe)",
        status: "ok",
        detail: clPath,
      });
    } else {
      items.push({
        name: "msvc",
        label: "Visual Studio C++ Build Tools (cl.exe)",
        status: "error",
        detail: "MSVC C++ コンパイラ / リンカが未検出です（Rust の Windows ビルドに必須）",
        hint: msvcHint,
      });
    }

    const sdkTool =
      whichFn("fxc") ??
      whichFn("rc") ??
      extraWinDirs
        .flatMap((d) => [join(d, "fxc.exe"), join(d, "rc.exe")])
        .find((p) => isFile(p));
    if (sdkTool) {
      items.push({
        name: "windows-sdk",
        label: "Windows 10/11 SDK (fxc.exe / rc.exe)",
        status: "ok",
        detail: sdkTool,
      });
    } else {
      items.push({
        name: "windows-sdk",
        label: "Windows 10/11 SDK (fxc.exe / rc.exe)",
        status: "error",
        detail: "Windows SDK ツールが未検出です（GPUI D3D11 シェーダ・リソースコンパイルに必須）",
        hint: msvcHint,
      });
    }

    const cmakePath = whichFn("cmake");
    const autoCmake = extraWinDirs
      .map((d) => join(d, "cmake.exe"))
      .find((p) => isFile(p));
    if (cmakePath) {
      items.push({
        name: "cmake",
        label: "CMake (aws-lc-sys ビルド用)",
        status: "ok",
        detail: cmakePath,
      });
    } else if (autoCmake) {
      items.push({
        name: "cmake",
        label: "CMake (aws-lc-sys ビルド用)",
        status: "ok",
        detail: `VS BuildTools 同梱を自動検出 (${autoCmake})`,
      });
    } else {
      items.push({
        name: "cmake",
        label: "CMake (aws-lc-sys ビルド用)",
        status: "error",
        detail: "PATH および Visual Studio BuildTools 内に cmake.exe が見つかりません",
        hint: "winget install Kitware.CMake  （C++ ビルドツール未導入なら Visual Studio Build Tools の「C++ によるデスクトップ開発」も導入）",
      });
    }

    const nasmPath = whichFn("nasm");
    if (nasmPath) {
      items.push({
        name: "nasm",
        label: "NASM アセンブラ（推奨）",
        status: "ok",
        detail: nasmPath,
      });
    } else {
      items.push({
        name: "nasm",
        label: "NASM アセンブラ（推奨）",
        status: "warn",
        detail: "未検出（環境によって aws-lc-sys が要求する場合があります）",
        hint: "winget install NASM.NASM  または  scoop install main/nasm",
      });
    }
  }

  // 5. Bun
  const bunPath = whichFn("bun");
  if (bunPath) {
    items.push({
      name: "bun",
      label: "Bun (スクリプト・検証ランナー)",
      status: "ok",
      detail: bunPath,
    });
  } else {
    items.push({
      name: "bun",
      label: "Bun (スクリプト・検証ランナー)",
      status: "warn",
      detail: "PATH 上で未検出",
      hint: isWin
        ? 'powershell -c "irm bun.sh/install.ps1 | iex"'
        : "brew install oven-sh/bun/bun",
    });
  }

  // 6. Poppler (開発時の PDF 図面読取・描画)
  const pdftotextPath = whichFn("pdftotext");
  if (pdftotextPath) {
    items.push({
      name: "poppler",
      label: "Poppler (PDF 図面読取・描画)",
      status: "ok",
      detail: pdftotextPath,
    });
  } else {
    items.push({
      name: "poppler",
      label: "Poppler (PDF 図面読取・描画)",
      status: "warn",
      detail: "未検出（手元開発ビルドで PDF 図面の目次化・下図トレースを試すときに使用）",
      hint: isWin
        ? "scoop install main/poppler  （※ 配布インストーラー版には自動同梱されます）"
        : "brew install poppler",
    });
  }

  // 7. 接続可能な Agent CLI
  const agents = ["claude", "codex", "agy"].filter((name) => Boolean(whichFn(name)));
  if (agents.length > 0) {
    items.push({
      name: "agent",
      label: "接続可能な Agent CLI",
      status: "ok",
      detail: agents.join(", "),
    });
  } else {
    items.push({
      name: "agent",
      label: "接続可能な Agent CLI",
      status: "warn",
      detail: "claude / codex / agy が未検出（アプリ起動は可能、チャット機能を使うときに導入）",
      hint: "Claude Code / OpenAI Codex CLI / Gemini CLI のいずれかを導入してログインしてください",
    });
  }

  return items;
}

export function printDoctorReport(items: CheckItem[]): number {
  const icons: Record<CheckItem["status"], string> = {
    ok: "✅",
    warn: "⚠️",
    error: "❌",
  };
  console.log("=== GFP 開発環境診断 (doctor) ===");
  for (const item of items) {
    console.log(`  ${icons[item.status]} ${item.label}: ${item.detail}`);
    if (item.hint) {
      console.log(`     └ 対処: ${item.hint}`);
    }
  }
  const errors = items.filter((i) => i.status === "error");
  console.log("");
  if (errors.length > 0) {
    console.error(
      `結果: 必須項目に ${errors.length} 件の不足があります。上の「対処」を実行してから再度 \`bun run doctor\` を実行してください。`,
    );
    return 1;
  }
  console.log("結果: GPUI 版のビルド・起動に必要な前提がすべて揃っています！");
  return 0;
}

export type CommandRunner = (
  cmd: string[],
  cwd: string,
  env: Record<string, string>,
) => number;

const defaultRunner: CommandRunner = (cmd, cwd, env) => {
  console.log(`▶ ${cmd.join(" ")}`);
  const proc = Bun.spawnSync(cmd, {
    cwd,
    env,
    stdin: "inherit",
    stdout: "inherit",
    stderr: "inherit",
  });
  return proc.exitCode;
};

function resolveCargoTargetDir(repo: string, env: Record<string, string>): string {
  if (env.CARGO_TARGET_DIR) return env.CARGO_TARGET_DIR;
  try {
    const proc = Bun.spawnSync(["cargo", "metadata", "--format-version", "1", "--no-deps"], {
      cwd: repo,
      env,
      stdout: "pipe",
      stderr: "pipe",
    });
    if (proc.exitCode === 0) {
      const parsed = JSON.parse(proc.stdout.toString()) as { target_directory?: string };
      if (parsed.target_directory) return parsed.target_directory;
    }
  } catch {
    // fallback below
  }
  return join(repo, "target");
}

export interface RunAppOptions {
  repo?: string;
  platform?: string;
  release?: boolean;
  buildOnly?: boolean;
  targetDir?: string;
  baseEnv?: Record<string, string | undefined>;
  searchRoots?: string[];
  runner?: CommandRunner;
}

export function runApp(opts: RunAppOptions = {}): number {
  const repo = opts.repo ?? REPO_ROOT;
  const platform = opts.platform ?? process.platform;
  const release = opts.release ?? false;
  const buildOnly = opts.buildOnly ?? false;
  const runner = opts.runner ?? defaultRunner;
  const env = buildCargoEnv(opts.baseEnv, platform, opts.searchRoots);

  if (platform === "darwin" && !release) {
    const rc = runner(["bash", "scripts/bundle-gpui-mac.sh"], repo, env);
    if (rc !== 0 || buildOnly) return rc;
    return runner(["open", "target/debug/GFP GPUI.app"], repo, env);
  }

  const profileArgs = release ? ["--release"] : [];
  // feature 統合による全体再コンパイルを避けるため、1 バイナリずつ個別にビルドする
  const buildSteps: string[][] = [
    ["cargo", "build", ...profileArgs, "-p", "gfp-gpui"],
    ["cargo", "build", ...profileArgs, "-p", "gfp-estimate"],
    ["cargo", "build", ...profileArgs, "-p", "cad-plan", "--bin", "gfp-plan"],
    ["cargo", "build", ...profileArgs, "-p", "gfp-law", "--bin", "gfp-law"],
  ];
  for (const step of buildSteps) {
    const rc = runner(step, repo, env);
    if (rc !== 0) return rc;
  }

  if (buildOnly) return 0;

  const targetDir = opts.targetDir ?? resolveCargoTargetDir(repo, env);
  const profileDir = release ? "release" : "debug";
  const exeName = platform === "win32" ? "gfp-gpui.exe" : "gfp-gpui";
  return runner([join(targetDir, profileDir, exeName)], repo, env);
}

function buildDesktopUi(
  repo: string,
  env: Record<string, string>,
  runner: CommandRunner,
): number {
  const uiDir = join(repo, "apps", "desktop", "ui");
  for (const step of [
    ["bun", "install", "--frozen-lockfile"],
    ["bun", "run", "build"],
  ]) {
    const rc = runner(step, uiDir, env);
    if (rc !== 0) return rc;
  }
  return 0;
}

export function runBuildUi(opts: RunAppOptions = {}): number {
  const repo = opts.repo ?? REPO_ROOT;
  const platform = opts.platform ?? process.platform;
  const runner = opts.runner ?? defaultRunner;
  const env = buildCargoEnv(opts.baseEnv, platform, opts.searchRoots);
  return buildDesktopUi(repo, env, runner);
}

export function runAppWebview(opts: RunAppOptions = {}): number {
  const repo = opts.repo ?? REPO_ROOT;
  const platform = opts.platform ?? process.platform;
  const buildOnly = opts.buildOnly ?? false;
  const runner = opts.runner ?? defaultRunner;
  const env = buildCargoEnv(opts.baseEnv, platform, opts.searchRoots);

  const uiRc = buildDesktopUi(repo, env, runner);
  if (uiRc !== 0) return uiRc;

  for (const step of [
    ["cargo", "build", "-p", "gfp-app"],
    ["cargo", "build", "-p", "gfp-estimate"],
    ["cargo", "build", "-p", "cad-plan", "--bin", "gfp-plan"],
    ["cargo", "build", "-p", "gfp-law", "--bin", "gfp-law"],
  ]) {
    const rc = runner(step, repo, env);
    if (rc !== 0) return rc;
  }

  const targetDir =
    platform === "darwin" || !buildOnly
      ? (opts.targetDir ?? resolveCargoTargetDir(repo, env))
      : undefined;

  if (platform === "darwin" && targetDir) {
    const signId = env.GFP_CODESIGN_IDENTITY || "-";
    const macBin = join(targetDir, "debug", "gfp-app");
    const rc = runner(
      ["codesign", "-s", signId, "--identifier", "works.gfp.app", "--force", macBin],
      repo,
      env,
    );
    if (rc !== 0) return rc;
  }

  if (buildOnly || !targetDir) return 0;

  const exeName = platform === "win32" ? "gfp-app.exe" : "gfp-app";
  return runner([join(targetDir, "debug", exeName)], repo, env);
}

export function runCheck(opts: RunAppOptions = {}): number {
  const repo = opts.repo ?? REPO_ROOT;
  const platform = opts.platform ?? process.platform;
  const runner = opts.runner ?? defaultRunner;
  const env = buildCargoEnv(opts.baseEnv, platform, opts.searchRoots);
  const uiDir = join(repo, "apps", "desktop", "ui");

  console.log("── WebView UI build (gfp-app 埋込用) ──────────");
  const uiRc = buildDesktopUi(repo, env, runner);
  if (uiRc !== 0) return uiRc;

  console.log("── gfp-desktop-core (Rust / 共通サービス層) ────");
  for (const step of [
    ["cargo", "test", "-p", "gfp-desktop-core"],
    ["cargo", "clippy", "-p", "gfp-desktop-core", "--all-targets", "--", "-D", "warnings"],
  ]) {
    const rc = runner(step, repo, env);
    if (rc !== 0) return rc;
  }

  console.log("── gfp-gpui (Rust / GPUI 正本) ───────────────");
  for (const step of [
    ["cargo", "test", "-p", "gfp-gpui"],
    ["cargo", "clippy", "-p", "gfp-gpui", "--all-targets", "--", "-D", "warnings"],
  ]) {
    const rc = runner(step, repo, env);
    if (rc !== 0) return rc;
  }

  console.log("── gfp-app (Rust / 旧 WebView) ───────────────");
  for (const step of [
    ["cargo", "test", "-p", "gfp-app"],
    ["cargo", "clippy", "-p", "gfp-app", "--all-targets", "--", "-D", "warnings"],
  ]) {
    const rc = runner(step, repo, env);
    if (rc !== 0) return rc;
  }

  console.log("── apps/desktop/ui (TS) ────────────────────────");
  for (const step of [
    ["bun", "x", "tsc", "--noEmit"],
    ["bun", "test"],
  ]) {
    const rc = runner(step, uiDir, env);
    if (rc !== 0) return rc;
  }

  console.log("\n✅ 手元検証を通過");
  return 0;
}

export function runCiRust(opts: RunAppOptions = {}): number {
  const repo = opts.repo ?? REPO_ROOT;
  const platform = opts.platform ?? process.platform;
  const runner = opts.runner ?? defaultRunner;
  const env = buildCargoEnv(opts.baseEnv, platform, opts.searchRoots);

  // .github/workflows/ci.yml の Rust 検証と同一順序。
  // 和文 PDF の検証にはシステムフォントが必要（macOS: Hiragino、Ubuntu: fonts-noto-cjk、Windows: Yu Gothic / MS Gothic）。
  const steps: string[][] = [
    ["cargo", "fmt", "--all", "--", "--check"],
    ["cargo", "fmt", "-p", "gfp-estimate-core", "-p", "gfp-case-format", "-p", "gfp-case-store", "--", "--check"],
    ["cargo", "test", "-p", "gfp-estimate-core"],
    ["cargo", "test", "-p", "gfp-case-format", "-p", "gfp-case-store"],
    ["cargo", "test", "-p", "cad-pdf", "--lib"],
    ["cargo", "test", "-p", "cad-plan"],
    ["cargo", "clippy", "-p", "cad-plan", "--all-targets", "--", "-D", "warnings"],
    ["cargo", "test", "-p", "cad-render"],
    ["cargo", "clippy", "-p", "cad-render", "--all-targets", "--", "-D", "warnings"],
    ["cargo", "test", "-p", "gfp-law"],
    ["cargo", "test", "-p", "gfp-desktop-core"],
    ["cargo", "clippy", "-p", "gfp-desktop-core", "--all-targets", "--", "-D", "warnings"],
    ["cargo", "build", "--release", "-p", "gfp-estimate"],
    ["cargo", "test", "-p", "gfp-estimate"],
    ["cargo", "clippy", "-p", "gfp-estimate", "--all-targets", "--", "-D", "warnings"],
    ["cargo", "test", "-p", "cad-core"],
    ["cargo", "test", "-p", "gfp-program"],
    ["cargo", "build", "-p", "cad-core", "-p", "cad-gltf", "-p", "cad-dxf"],
  ];
  for (const step of steps) {
    const rc = runner(step, repo, env);
    if (rc !== 0) return rc;
  }

  // 更新用の環境変数を引き継がず、固定した出力バイトを検証する（POSIX `env -u` 非依存）。
  const goldenEnv = { ...env };
  delete goldenEnv.UPDATE_GOLDEN;
  return runner(
    ["cargo", "test", "-p", "cad-gltf", "-p", "cad-dxf", "--test", "golden"],
    repo,
    goldenEnv,
  );
}

export function runCiWeb(opts: RunAppOptions = {}): number {
  const repo = opts.repo ?? REPO_ROOT;
  const platform = opts.platform ?? process.platform;
  const runner = opts.runner ?? defaultRunner;
  const env = buildCargoEnv(opts.baseEnv, platform, opts.searchRoots);
  const portalDir = join(repo, "apps", "portal");
  const uiDir = join(repo, "apps", "desktop", "ui");

  for (const step of [
    ["bun", "install", "--frozen-lockfile"],
    ["bun", "test"],
  ]) {
    const rc = runner(step, portalDir, env);
    if (rc !== 0) return rc;
  }

  const uiBuildRc = buildDesktopUi(repo, env, runner);
  if (uiBuildRc !== 0) return uiBuildRc;

  for (const step of [
    ["bun", "x", "tsc", "--noEmit"],
    ["bun", "test"],
  ]) {
    const rc = runner(step, uiDir, env);
    if (rc !== 0) return rc;
  }

  return runner(["bun", "test", ...SCRIPT_TEST_FILES], repo, env);
}

export function runFormal(opts: RunAppOptions = {}): number {
  const repo = opts.repo ?? REPO_ROOT;
  const platform = opts.platform ?? process.platform;
  const runner = opts.runner ?? defaultRunner;
  const env = buildCargoEnv(opts.baseEnv, platform, opts.searchRoots);

  for (const step of [
    ["bun", "formal/lean/check.ts"],
    ["bun", "formal/quint/check.ts"],
  ]) {
    const rc = runner(step, repo, env);
    if (rc !== 0) return rc;
  }
  return 0;
}

export function runCiLocal(opts: RunAppOptions = {}): number {
  const repo = opts.repo ?? REPO_ROOT;
  const platform = opts.platform ?? process.platform;
  const runner = opts.runner ?? defaultRunner;
  const env = buildCargoEnv(opts.baseEnv, platform, opts.searchRoots);

  const healthRc = runner(["bun", "scripts/health.ts"], repo, env);
  if (healthRc !== 0) return healthRc;

  for (const phase of [runCheck, runCiRust, runCiWeb, runFormal]) {
    const rc = phase(opts);
    if (rc !== 0) return rc;
  }
  return 0;
}

export interface BundleWinOptions {
  repo?: string;
  platform?: string;
  debug?: boolean;
  skipSmoke?: boolean;
  targetDir?: string;
  baseEnv?: Record<string, string | undefined>;
  searchRoots?: string[];
  runner?: CommandRunner;
}

export function runBundleWin(opts: BundleWinOptions = {}): number {
  const repo = opts.repo ?? REPO_ROOT;
  const platform = opts.platform ?? process.platform;
  if (platform !== "win32") {
    console.error("bundle-win は Windows 専用です（macOS では `bun run bundle-mac` を使用してください）");
    return 1;
  }
  const debug = opts.debug ?? false;
  const skipSmoke = opts.skipSmoke ?? false;
  const runner = opts.runner ?? defaultRunner;
  const env = buildCargoEnv(opts.baseEnv, platform, opts.searchRoots);

  const profileArgs = debug ? [] : ["--release"];
  for (const step of [
    ["cargo", "build", "--locked", ...profileArgs, "-p", "gfp-gpui"],
    ["cargo", "build", "--locked", ...profileArgs, "-p", "gfp-estimate"],
    ["cargo", "build", "--locked", ...profileArgs, "-p", "cad-plan", "--bin", "gfp-plan"],
    ["cargo", "build", "--locked", ...profileArgs, "-p", "gfp-law", "--bin", "gfp-law"],
  ]) {
    const rc = runner(step, repo, env);
    if (rc !== 0) return rc;
  }

  const targetDir = opts.targetDir ?? resolveCargoTargetDir(repo, env);
  const binariesDir = join(targetDir, debug ? "debug" : "release");
  const outDir = join(repo, "dist", "desktop");
  const cacheDir = join(repo, "dist", "cache");
  mkdirSync(cacheDir, { recursive: true });
  rmSync(outDir, { recursive: true, force: true });

  const popplerZipName = `poppler-${POPPLER_VERSION}.zip`;
  const cachedPoppler = join(cacheDir, popplerZipName);
  const popplerArgs = isFile(cachedPoppler) ? ["--poppler-zip", cachedPoppler] : [];

  const packRc = runner(
    [
      "bun",
      join(repo, "scripts", "release", "desktop.ts"),
      "--binaries",
      binariesDir,
      "--output",
      outDir,
      "--target",
      "x86_64-pc-windows-msvc",
      ...popplerArgs,
    ],
    repo,
    env,
  );
  if (packRc !== 0) return packRc;

  // 初回取得した Poppler zip を dist/cache に保持して次回以降の再ダウンロードを省く
  const downloadedPoppler = join(outDir, popplerZipName);
  if (!isFile(cachedPoppler) && isFile(downloadedPoppler)) {
    try {
      copyFileSync(downloadedPoppler, cachedPoppler);
    } catch {
      // cache failure is non-fatal
    }
  }

  if (skipSmoke) return 0;

  return runner(
    [
      "powershell",
      "-NoProfile",
      "-ExecutionPolicy",
      "Bypass",
      "-File",
      join(repo, "scripts", "release", "smoke_windows.ps1"),
    ],
    repo,
    env,
  );
}

function printUsage(): void {
  console.log(`使い方: bun run <command> [-- options]  （または bun scripts/dev.ts <command> [options]）

Commands:
  doctor                  開発環境の前提ツールを診断し、不足時の導入コマンドを表示
  app [--release]         GPUI 版 (gfp-gpui) と同梱 MCP 3 本をビルドして起動
      [--build-only]      起動せずビルドのみ実行
  app-webview             旧 WebView 版 (gfp-app) と同梱 MCP 3 本をビルドして起動
      [--build-only]      起動せずビルドのみ実行
  build-ui                旧 WebView 埋込 UI (apps/desktop/ui) をビルド
  bundle-win [--debug]    Windows インストーラーを組立・スモーク検証 (dist/desktop/)
             [--skip-smoke]
  check                   手元検証ゲート (gfp-desktop-core + gfp-gpui + gfp-app + desktop UI) を一括実行
  ci-rust                 GitHub Actions CI の Rust 検証スイートを実行
  ci-web                  GitHub Actions CI の Web / Bun TS スクリプト検証スイートを実行
  formal                  形式検証スイート (Lean 4 + Quint) を実行
  ci-local                health -> check -> ci-rust -> ci-web -> formal を一括実行`);
}

export function main(argv: string[] = process.argv.slice(2)): number {
  const [command, ...rest] = argv;
  if (!command || command === "-h" || command === "--help") {
    printUsage();
    return command ? 0 : 1;
  }
  const hasFlag = (flag: string) => rest.includes(flag);
  switch (command) {
    case "doctor":
      return printDoctorReport(diagnoseEnvironment());
    case "app":
      return runApp({
        release: hasFlag("--release"),
        buildOnly: hasFlag("--build-only"),
      });
    case "app-webview":
      return runAppWebview({
        buildOnly: hasFlag("--build-only"),
      });
    case "build-ui":
      return runBuildUi();
    case "bundle-win":
      return runBundleWin({
        debug: hasFlag("--debug"),
        skipSmoke: hasFlag("--skip-smoke"),
      });
    case "check":
      return runCheck();
    case "ci-rust":
      return runCiRust();
    case "ci-web":
      return runCiWeb();
    case "formal":
      return runFormal();
    case "ci-local":
      return runCiLocal();
    default:
      console.error(`未知のサブコマンドです: ${command}`);
      printUsage();
      return 1;
  }
}

if (import.meta.main) {
  process.exit(main());
}

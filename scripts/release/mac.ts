#!/usr/bin/env bun
/**
 * ローカル Mac の .app 生成 (`bundle`) と配置 (`install`) — Bun + TypeScript。
 * 既定で GPUI 版 (`gfp-gpui`) を `Contents/MacOS/gfp-app` としてパッケージングする。
 */
import { randomUUID } from "node:crypto";
import {
  chmodSync,
  copyFileSync,
  cpSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  statSync,
} from "node:fs";
import { homedir } from "node:os";
import { dirname, extname, join, relative, resolve } from "node:path";

import {
  assembleMac,
  LEGAL_FILES,
  MAC_BINARIES,
  parsePlistXml,
  ROOT,
  signMac,
} from "./desktop";
import { defaultPrefix, POPPLER_TOOLS } from "./mac_poppler";

export interface ExecResult {
  exitCode: number;
  stdout: string;
  stderr: string;
}

export interface MacTaskDeps {
  repoRoot?: string;
  env?: Record<string, string | undefined>;
  exec?: (cmd: string[]) => ExecResult;
}

function defaultExec(cwd: string): (cmd: string[]) => ExecResult {
  return (cmd) => {
    const capture = cmd[0] === "cargo" && cmd[1] === "metadata";
    const quietCheck = cmd[0] === "pgrep" || cmd[0] === "pkill";
    const proc = Bun.spawnSync(cmd, {
      cwd,
      stdin: "inherit",
      stdout: capture || quietCheck ? "pipe" : "inherit",
      stderr: capture || quietCheck ? "pipe" : "inherit",
    });
    return {
      exitCode: proc.exitCode,
      stdout: capture || quietCheck ? proc.stdout.toString() : "",
      stderr: capture || quietCheck ? proc.stderr.toString() : "",
    };
  };
}

function runChecked(exec: (cmd: string[]) => ExecResult, cmd: string[]): ExecResult {
  const res = exec(cmd);
  if (res.exitCode !== 0) {
    throw new Error(
      `コマンド失敗 (exit ${res.exitCode}): ${cmd.join(" ")}${res.stderr ? `\n${res.stderr}` : ""}`,
    );
  }
  return res;
}

function isFile(p: string): boolean {
  try {
    return statSync(p).isFile();
  } catch {
    return false;
  }
}

function readBundleInfo(
  appPath: string,
  exec: (cmd: string[]) => ExecResult,
): Record<string, string | boolean> {
  const plistPath = join(appPath, "Contents/Info.plist");
  const raw = readFileSync(plistPath);
  if (raw.subarray(0, 6).toString("ascii") === "bplist") {
    const res = runChecked(exec, ["plutil", "-convert", "xml1", "-o", "-", plistPath]);
    return parsePlistXml(res.stdout);
  }
  return parsePlistXml(raw.toString("utf-8"));
}

export function validateApp(appPath: string, exec: (cmd: string[]) => ExecResult): void {
  const info = readBundleInfo(appPath, exec);
  if (info.CFBundleIdentifier !== "works.gfp.app" || info.CFBundleExecutable !== "gfp-app") {
    throw new Error(`GFP のアプリではありません: ${appPath}`);
  }
  for (const name of MAC_BINARIES) {
    const p = join(appPath, "Contents/MacOS", name);
    if (!isFile(p)) throw new Error(`同梱バイナリが見つかりません: ${p}`);
  }
  for (const legal of LEGAL_FILES) {
    const p = join(appPath, "Contents/Resources", legal);
    if (!isFile(p)) throw new Error(`同梱法務文書が見つかりません: ${p}`);
  }
}

function checkDestination(destination: string, exec: (cmd: string[]) => ExecResult): void {
  if (extname(destination) !== ".app") {
    throw new Error(`配置先は symlink ではない .app パスを指定してください: ${destination}`);
  }
  try {
    if (lstatSync(destination).isSymbolicLink()) {
      throw new Error(`配置先は symlink ではない .app パスを指定してください: ${destination}`);
    }
  } catch (err) {
    if ((err as NodeJS.ErrnoException).code !== "ENOENT") throw err;
  }
  if (existsSync(destination)) {
    const info = readBundleInfo(destination, exec);
    if (
      info.CFBundleIdentifier !== "works.gfp.app" &&
      info.CFBundleIdentifier !== "works.gfp.desktop"
    ) {
      throw new Error(`配置先は GFP のアプリではありません: ${destination}`);
    }
  }
}

function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function sleepSync(ms: number): void {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

function ensureStopped(
  destination: string,
  exec: (cmd: string[]) => ExecResult,
  terminate = false,
): void {
  const executable = join(resolve(destination), "Contents/MacOS/gfp-app");
  const pattern = `^${escapeRegExp(executable)}([[:space:]]|$)`;
  let res = exec(["pgrep", "-f", pattern]);
  if (res.exitCode === 0 && terminate) {
    exec(["pkill", "-TERM", "-f", pattern]);
    for (let i = 0; i < 30; i++) {
      res = exec(["pgrep", "-f", pattern]);
      if (res.exitCode !== 0) break;
      sleepSync(100);
    }
  }
  if (res.exitCode === 0) {
    throw new Error(`起動中の GFP を終了してから再実行してください: ${destination}`);
  }
  if (res.exitCode !== 1) {
    throw new Error("GFP の稼働状態を確認できませんでした");
  }
}

function publish(
  staged: string,
  destination: string,
  exec: (cmd: string[]) => ExecResult,
): void {
  checkDestination(destination, exec);
  ensureStopped(destination, exec, false);
  let backup: string | null = null;
  if (existsSync(destination)) {
    const stem = destination.slice(0, -".app".length);
    backup = `${stem}.backup-${randomUUID().replaceAll("-", "").slice(0, 12)}.app`;
    renameSync(destination, backup);
  }
  try {
    renameSync(staged, destination);
  } catch (err) {
    if (backup && existsSync(backup)) {
      renameSync(backup, destination);
    }
    throw err;
  }
  if (backup) {
    console.log(`旧アプリの退避先: ${backup}`);
  }
  console.log(`生成/配置先: ${destination}`);
}

function resolvePopplerPrefix(
  explicit: string | null | undefined,
  noPoppler: boolean,
  env: Record<string, string | undefined>,
): string | null {
  if (noPoppler) return null;
  const fromEnv = env.GFP_POPPLER_PREFIX ? resolve(env.GFP_POPPLER_PREFIX) : null;
  const prefix = explicit ? resolve(explicit) : (fromEnv ?? defaultPrefix());
  if (!prefix || !POPPLER_TOOLS.every((t) => isFile(join(prefix, "bin", t)))) {
    throw new Error(
      `同梱する Poppler が見つかりません（brew install poppler）。--poppler-prefix か GFP_POPPLER_PREFIX で場所を、または --no-poppler を指定してください: ${prefix}`,
    );
  }
  return prefix;
}

export function stageBinaries(
  sourceDir: string,
  stagingDir: string,
  appBinary: string,
): string {
  mkdirSync(stagingDir, { recursive: true });
  for (const name of MAC_BINARIES) {
    const srcName = name === "gfp-app" ? appBinary : name;
    const src = join(sourceDir, srcName);
    if (!isFile(src)) throw new Error(`ビルド済みバイナリが見つかりません: ${src}`);
    const dst = join(stagingDir, name);
    copyFileSync(src, dst);
    chmodSync(dst, 0o755);
  }
  return stagingDir;
}

export interface BundleMacOptions {
  destination: string;
  debug?: boolean;
  notaryProfile?: string | null;
  popplerPrefix?: string | null;
  noPoppler?: boolean;
  legacyWebview?: boolean;
}

export function bundleMac(opts: BundleMacOptions, deps: MacTaskDeps = {}): void {
  const repoRoot = deps.repoRoot ?? ROOT;
  const env = deps.env ?? process.env;
  const exec = deps.exec ?? defaultExec(repoRoot);

  const destination = resolve(opts.destination);
  checkDestination(destination, exec);

  const identity = env.GFP_CODESIGN_IDENTITY;
  if (!identity || !identity.startsWith("Developer ID Application:")) {
    throw new Error("GFP_CODESIGN_IDENTITY に Developer ID Application 証明書名を設定してください");
  }
  const prefix = resolvePopplerPrefix(opts.popplerPrefix, Boolean(opts.noPoppler), env);

  let appPkg = "gfp-gpui";
  if (opts.legacyWebview) {
    runChecked(exec, ["mise", "run", "build-ui"]);
    appPkg = "gfp-app";
  }

  const profileArgs = opts.debug ? [] : ["--release"];
  for (const pkgArgs of [
    [appPkg],
    ["gfp-estimate"],
    ["cad-plan", "--bin", "gfp-plan"],
    ["gfp-law"],
  ]) {
    runChecked(exec, ["cargo", "build", "--locked", ...profileArgs, "-p", ...pkgArgs]);
  }

  const metaOut = runChecked(exec, ["cargo", "metadata", "--format-version", "1", "--no-deps"]);
  const targetDir = (JSON.parse(metaOut.stdout) as { target_directory: string }).target_directory;
  const rawBinaries = join(targetDir, opts.debug ? "debug" : "release");

  const cargoToml = Bun.TOML.parse(readFileSync(join(repoRoot, "Cargo.toml"), "utf-8")) as {
    workspace: { package: { version: string } };
  };
  const version = cargoToml.workspace.package.version;

  const destParent = dirname(destination);
  mkdirSync(destParent, { recursive: true });
  const tempDir = mkdtempSync(join(destParent, ".gfp-build-"));
  try {
    const binaries = stageBinaries(rawBinaries, join(tempDir, "bin"), appPkg);
    if (opts.notaryProfile) {
      const stamp = new Date().toISOString().replace(/[-:]/g, "").replace(/\..+$/, "").replace("T", "-");
      const output = join(destParent, `desktop-${stamp}-${randomUUID().slice(0, 8)}`);
      const popplerArgs = prefix ? ["--poppler-prefix", prefix] : ["--no-poppler"];
      runChecked(exec, [
        "bun",
        join(repoRoot, "scripts/release/desktop.ts"),
        "--binaries",
        binaries,
        "--output",
        output,
        "--target",
        "aarch64-apple-darwin",
        "--notary-profile",
        opts.notaryProfile,
        ...popplerArgs,
      ]);
      publish(join(output, "GFP.app"), destination, exec);
      console.log(`公証済み配布DMG・manifest: ${output}`);
      return;
    }

    const app = assembleMac({
      binariesDir: binaries,
      outputDir: tempDir,
      version,
      iconPath: join(repoRoot, "apps/desktop/native/assets/icon.icns"),
      popplerPrefix: prefix,
      repoRoot,
    });
    signMac(app, identity, (cmd) => {
      runChecked(exec, cmd);
    });
    publish(app, destination, exec);
  } finally {
    rmSync(tempDir, { recursive: true, force: true });
  }
}

function canonicalPath(p: string): string {
  const abs = resolve(p);
  const tail: string[] = [];
  let cur = abs;
  while (!existsSync(cur)) {
    const parent = dirname(cur);
    if (parent === cur) break;
    tail.unshift(cur.slice(parent.length).replace(/^[\\/]+/, ""));
    cur = parent;
  }
  const realBase = existsSync(cur) ? realpathSync(cur) : cur;
  return tail.length > 0 ? join(realBase, ...tail) : realBase;
}

function pathsOverlap(a: string, b: string): boolean {
  const ca = canonicalPath(a);
  const cb = canonicalPath(b);
  const relAB = relative(ca, cb);
  const relBA = relative(cb, ca);
  return (
    ca === cb ||
    (relAB !== "" && !relAB.startsWith("..") && !relAB.includes(":")) ||
    (relBA !== "" && !relBA.startsWith("..") && !relBA.includes(":"))
  );
}

export function installMac(
  sourceInput: string,
  destinationInput: string,
  deps: MacTaskDeps = {},
): void {
  const repoRoot = deps.repoRoot ?? ROOT;
  const exec = deps.exec ?? defaultExec(repoRoot);
  const source = resolve(sourceInput);
  const destination = resolve(destinationInput);

  checkDestination(destination, exec);
  if (pathsOverlap(source, destination)) {
    throw new Error("生成元と配置先は重ならない別のディレクトリを指定してください");
  }
  validateApp(source, exec);
  runChecked(exec, ["codesign", "--verify", "--deep", "--strict", source]);
  ensureStopped(destination, exec, true);

  const destParent = dirname(destination);
  mkdirSync(destParent, { recursive: true });
  const tempDir = mkdtempSync(join(destParent, ".gfp-install-"));
  try {
    const stagedApp = join(tempDir, "GFP.app");
    cpSync(source, stagedApp, { recursive: true, verbatimSymlinks: true });
    runChecked(exec, ["codesign", "--verify", "--deep", "--strict", stagedApp]);
    ensureStopped(destination, exec, true);
    publish(stagedApp, destination, exec);
  } finally {
    rmSync(tempDir, { recursive: true, force: true });
  }
  runChecked(exec, ["open", destination]);
}

export function main(argv: string[] = process.argv.slice(2)): number {
  const [command, ...rest] = argv;
  if (command === "bundle") {
    let debug = false;
    let notaryProfile: string | null = null;
    let output = join(ROOT, "dist/GFP.app");
    let popplerPrefix: string | null = null;
    let noPoppler = false;
    let legacyWebview = false;
    for (let i = 0; i < rest.length; i++) {
      const arg = rest[i];
      const next = () => {
        if (i + 1 >= rest.length) throw new Error(`${arg} に値が必要です`);
        return rest[++i];
      };
      switch (arg) {
        case "--debug":
          debug = true;
          break;
        case "--notary-profile":
          notaryProfile = next();
          break;
        case "--output":
          output = next();
          break;
        case "--poppler-prefix":
          popplerPrefix = next();
          break;
        case "--no-poppler":
          noPoppler = true;
          break;
        case "--legacy-webview":
          legacyWebview = true;
          break;
        default:
          throw new Error(`未知のオプションです: ${arg}`);
      }
    }
    bundleMac({
      destination: output,
      debug,
      notaryProfile,
      popplerPrefix,
      noPoppler,
      legacyWebview,
    });
    return 0;
  }

  if (command === "install") {
    let source = join(ROOT, "dist/GFP.app");
    let destination = join(homedir(), "Applications/GFP.app");
    for (let i = 0; i < rest.length; i++) {
      const arg = rest[i];
      const next = () => {
        if (i + 1 >= rest.length) throw new Error(`${arg} に値が必要です`);
        return rest[++i];
      };
      if (arg === "--source") source = next();
      else if (arg === "--destination") destination = next();
      else throw new Error(`未知のオプションです: ${arg}`);
    }
    installMac(source, destination);
    return 0;
  }

  throw new Error("サブコマンド bundle または install を指定してください");
}

if (import.meta.main) {
  try {
    process.exit(main());
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  }
}

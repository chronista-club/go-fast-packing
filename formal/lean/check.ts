#!/usr/bin/env bun
/**
 * Lean 4 構成的証明ゲートランナー (`formal/lean/`)
 *
 * 1. コメント除去後ソースに対する静的プリフライト（sorry / admit / axiom / native_decide /
 *    @[implemented_by / @[extern / @[csimp / run_cmd / by_elab / elab / macro / initialize /
 *    builtin_initialize / unsafe を default-deny 拒否）
 * 2. `lean -DwarningAsError=true formal/lean/KdlEditCore.lean` を実行
 * 3. ファイル内の全 `theorem` に対応する `#print axioms` 出力が存在し、すべて
 *    `does not depend on any axioms`（空公理完全ホワイトリスト）であることを機械検証する。
 */
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const LEAN_FILES = [join(HERE, "KdlEditCore.lean")];
const TOOLCHAIN_FILE = join(HERE, "lean-toolchain");

const FORBIDDEN_PATTERNS: Array<{ name: string; re: RegExp }> = [
  { name: "sorry", re: /\bsorry\b/ },
  { name: "admit", re: /\badmit\b/ },
  { name: "axiom", re: /\baxiom\b/ },
  { name: "native_decide", re: /\bnative_decide\b/ },
  { name: "@[implemented_by", re: /@\[[^\]]*\bimplemented_by\b/ },
  { name: "@[extern", re: /@\[[^\]]*\bextern\b/ },
  { name: "@[csimp", re: /@\[[^\]]*\bcsimp\b/ },
  { name: "run_cmd", re: /\brun_cmd\b/ },
  { name: "by_elab", re: /\bby_elab\b/ },
  { name: "elab", re: /(?:^|[\s;])elab\s/m },
  { name: "macro", re: /(?:^|[\s;])macro\s/m },
  { name: "initialize", re: /(?:^|[\s;])initialize\b/m },
  { name: "builtin_initialize", re: /(?:^|[\s;])builtin_initialize\b/m },
  { name: "unsafe", re: /\bunsafe\s/ },
];

/** Lean 4 のネスト付きブロックコメント `/- ... -/` と行コメント `-- ...` を除去する。 */
function stripLeanComments(src: string): string {
  let out = "";
  let i = 0;
  let blockDepth = 0;
  let inString = false;
  while (i < src.length) {
    const ch = src[i];
    const next = src[i + 1];
    if (blockDepth > 0) {
      if (ch === "/" && next === "-") {
        blockDepth++;
        i += 2;
      } else if (ch === "-" && next === "/") {
        blockDepth--;
        i += 2;
      } else {
        if (ch === "\n") out += "\n";
        i++;
      }
      continue;
    }
    if (inString) {
      out += ch;
      if (ch === "\\" && i + 1 < src.length) {
        out += src[i + 1];
        i += 2;
        continue;
      }
      if (ch === '"') inString = false;
      i++;
      continue;
    }
    if (ch === '"') {
      inString = true;
      out += ch;
      i++;
    } else if (ch === "/" && next === "-") {
      blockDepth = 1;
      i += 2;
    } else if (ch === "-" && next === "-") {
      while (i < src.length && src[i] !== "\n") i++;
    } else {
      out += ch;
      i++;
    }
  }
  return out;
}

function collectTheorems(cleanedSrc: string): string[] {
  const names: string[] = [];
  const re = /^\s*(?:private\s+)?theorem\s+([A-Za-z_][A-Za-z0-9_']*)\b/gm;
  for (const m of cleanedSrc.matchAll(re)) {
    names.push(m[1]);
  }
  return names;
}

async function runLean(file: string): Promise<{ code: number; stdout: string; stderr: string }> {
  const proc = Bun.spawn(["lean", "-DwarningAsError=true", file], {
    cwd: HERE,
    stdout: "pipe",
    stderr: "pipe",
  });
  const [stdout, stderr, code] = await Promise.all([
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
    proc.exited,
  ]);
  return { code, stdout, stderr };
}

async function main() {
  const started = performance.now();
  const expectedToolchain = readFileSync(TOOLCHAIN_FILE, "utf8").trim();
  console.log(`🔬 Lean 4 constructive proof check (toolchain=${expectedToolchain})`);

  let totalTheorems = 0;
  for (const file of LEAN_FILES) {
    const raw = readFileSync(file, "utf8");
    const cleaned = stripLeanComments(raw);

    // 1. 静的プリフライト
    for (const rule of FORBIDDEN_PATTERNS) {
      if (rule.re.test(cleaned)) {
        console.error(`❌ Preflight rejected forbidden construct \`${rule.name}\` in ${file}`);
        process.exit(1);
      }
    }

    const declared = collectTheorems(cleaned);
    if (declared.length === 0) {
      console.error(`❌ No theorems found in ${file}`);
      process.exit(1);
    }

    // 2. Lean カーネル検証 (-DwarningAsError=true)
    const res = await runLean(file);
    if (res.code !== 0) {
      console.error(`❌ Lean verification failed for ${file} (exit ${res.code}):`);
      if (res.stdout.trim()) console.error(res.stdout);
      if (res.stderr.trim()) console.error(res.stderr);
      process.exit(1);
    }

    // 3. `#print axioms` 完全ホワイトリスト検査（空公理のみ許容）
    const axiomLines = res.stdout
      .split(/\r?\n/)
      .map((l) => l.trim())
      .filter((l) => l.length > 0);
    const verifiedClean = new Set<string>();
    for (const line of axiomLines) {
      const m = /^'([^']+)' does not depend on any axioms$/.exec(line);
      if (!m) {
        console.error(`❌ Unexpected or non-empty axiom output in ${file}:\n  ${line}`);
        process.exit(1);
      }
      const fullName = m[1];
      const shortName = fullName.includes(".") ? fullName.slice(fullName.lastIndexOf(".") + 1) : fullName;
      verifiedClean.add(shortName);
    }

    for (const thm of declared) {
      if (!verifiedClean.has(thm)) {
        console.error(`❌ Missing \`#print axioms ${thm}\` verification in ${file}`);
        process.exit(1);
      }
    }
    totalTheorems += declared.length;
    console.log(`✅ ${file}: ${declared.length} theorems verified with ZERO axioms`);
  }

  const elapsed = ((performance.now() - started) / 1000).toFixed(2);
  console.log(`\n✅ Lean 4 verification PASSED (${totalTheorems} theorems, 0 axioms, ${elapsed}s)`);
}

await main();

#!/usr/bin/env bun
/**
 * GFP リポジトリ健全性セルフチェック (`bun run health` / `bun scripts/health.ts` / `mise run health`, <1s)。
 *
 * 常駐指示の一本化整合・全管理対象 Markdown のリンク/パス切れ・bun/mise タスク参照・docs 構造・
 * ワークスペース設定罠を Bun 標準 API のみで高速点検する（Windows PowerShell / macOS / Linux 共通）。
 * ※ 常駐テキストの byte 数は目安比のレポートのみとし、byte 上限で失敗させない。
 */
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ALLOWED_ROOT_DOCS = new Set([
  "README.md",
  "ARCHITECTURE.md",
  "MCP-SETUP.md",
  "GFP-BLUEPRINT.md",
]);
const RESIDENT_REF_BYTES = 3800;
const FORBIDDEN_LOCKFILES = new Set(["package-lock.json", "yarn.lock", "pnpm-lock.yaml"]);
const PRUNE_DIRS = new Set([
  ".git",
  ".vp",
  "vendor",
  "target",
  "node_modules",
  "dist",
  "__pycache__",
]);

const FENCED_CODE_RE = /```[\s\S]*?```/g;
const INLINE_CODE_RE = /`[^`\n]+`/g;
const MD_LINK_RE = /!?\[[^\]]*\]\(([^)]+)\)/g;
const MD_REF_DEF_RE = /^\s{0,3}\[([^\]^]+)\]:\s*<?([^\s>]+)>?/gm;
const MD_REF_USE_RE = /!?\[([^\]]+)\]\[([^\]]*)\]/g;
const MISE_RUN_RE = /\bmise\s+run\s+([a-zA-Z0-9_:-]+)/g;
const BUN_RUN_RE = /\bbun\s+run\s+(?!-)([a-zA-Z0-9_:-]+)(?![A-Za-z0-9_./:-])/g;
const CD_DIR_RE = /\bcd\s+["']?([A-Za-z0-9_./-]+)["']?/g;
const BACKTICK_PATH_RE = /`((?:apps|crates|docs|formal|scripts|\.mise|\.github)\/[A-Za-z0-9_./-]+)`/g;
const RETIRED_STATUS_RE = />\s*\*\*Status\*\*:\s*Retired\b/i;
const PROPRIETARY_RE = /License\*\*:\s*Proprietary|All Rights Reserved/i;
const SUBHEADING_RE = /^##+\s/m;

function stripFencedCode(text: string): string {
  return text.replace(FENCED_CODE_RE, "");
}

function toPosixRel(from: string, to: string): string {
  return relative(from, to).replaceAll("\\", "/");
}

function isUnderDir(filePath: string, parentDir: string): boolean {
  const rel = toPosixRel(parentDir, filePath);
  return rel !== "" && !rel.startsWith("../") && rel !== "..";
}

export interface HealthResult {
  errors: string[];
  summary: string;
}

export function checkRepo(repoInput: string): HealthResult {
  const t0 = performance.now();
  const repo = resolve(repoInput);
  const errors: string[] = [];

  const agentsMd = join(repo, "AGENTS.md");
  const claudeMd = join(repo, "CLAUDE.md");
  const agentsBytes = existsSync(agentsMd) ? statSync(agentsMd).size : 0;
  const claudeBytes = existsSync(claudeMd) ? statSync(claudeMd).size : 0;

  if (!existsSync(agentsMd)) {
    errors.push("AGENTS.md が存在しません");
  }
  if (!existsSync(claudeMd)) {
    errors.push("CLAUDE.md が存在しません");
  } else {
    const claudeCleaned = stripFencedCode(readFileSync(claudeMd, "utf-8"));
    if (!claudeCleaned.includes("@AGENTS.md")) {
      errors.push("CLAUDE.md に @AGENTS.md 参照が含まれていません");
    }
    if (SUBHEADING_RE.test(claudeCleaned)) {
      errors.push(
        "CLAUDE.md に独立セクション見出し (##) があります: 規約の正本は AGENTS.md に一本化してください",
      );
    }
  }

  const pkgScriptsCache = new Map<string, Set<string>>();
  function readPackageScripts(pkgPath: string): Set<string> {
    const abs = resolve(pkgPath);
    const cached = pkgScriptsCache.get(abs);
    if (cached) return cached;
    const set = new Set<string>();
    if (existsSync(abs) && statSync(abs).isFile()) {
      try {
        const parsed = JSON.parse(readFileSync(abs, "utf-8")) as {
          scripts?: Record<string, unknown>;
        };
        if (parsed.scripts && typeof parsed.scripts === "object") {
          for (const key of Object.keys(parsed.scripts)) {
            set.add(key);
          }
        }
      } catch {
        // invalid JSON is reported separately for root package.json
      }
    }
    pkgScriptsCache.set(abs, set);
    return set;
  }

  function findNearestPackageJson(startDir: string): string | null {
    let cur = resolve(startDir);
    while (true) {
      const candidate = join(cur, "package.json");
      if (existsSync(candidate) && statSync(candidate).isFile()) {
        return candidate;
      }
      if (cur === repo) break;
      const parent = dirname(cur);
      if (parent === cur || !isUnderDir(cur, repo)) break;
      cur = parent;
    }
    return null;
  }

  const rootPkgJson = join(repo, "package.json");
  const hasRootPkgJson = existsSync(rootPkgJson);
  const rootBunScripts = new Set<string>();
  if (hasRootPkgJson) {
    try {
      const rootPkg = JSON.parse(readFileSync(rootPkgJson, "utf-8")) as Record<string, unknown>;
      for (const depField of [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
      ]) {
        const deps = rootPkg[depField];
        if (deps && typeof deps === "object" && Object.keys(deps as object).length > 0) {
          errors.push(
            `ルートの package.json に依存関係 (${depField}) を持たせないでください（node_modules ゼロのタスクランナー正本として保ちます）`,
          );
        }
      }
      for (const s of readPackageScripts(rootPkgJson)) {
        rootBunScripts.add(s);
      }
    } catch (err) {
      errors.push(
        `package.json の JSON 解析に失敗しました: ${err instanceof Error ? err.message : String(err)}`,
      );
    }
  }

  function scanBunRunReferences(
    text: string,
    initialDir: string,
    includeRootScripts: boolean,
    onUndefined: (scriptName: string) => void,
  ): void {
    let curDir = resolve(initialDir);
    for (const line of text.split(/\r?\n/)) {
      const trimmed = line.trim();
      if (trimmed.startsWith("```") || trimmed === "") {
        curDir = resolve(initialDir);
        continue;
      }
      for (const m of line.matchAll(BUN_RUN_RE)) {
        const scriptName = m[1];
        const prefix = line.slice(0, m.index ?? 0);
        if (/\bbun\s+(?:--cwd|--filter)\s+\S+\s*$/.test(prefix)) {
          continue;
        }
        let effectiveDir = curDir;
        for (const cdMatch of prefix.matchAll(CD_DIR_RE)) {
          const candidateFromCur = resolve(effectiveDir, cdMatch[1]);
          const candidateFromRepo = resolve(repo, cdMatch[1]);
          effectiveDir = existsSync(candidateFromCur) ? candidateFromCur : candidateFromRepo;
        }
        const nearest = findNearestPackageJson(effectiveDir);
        const allowed = new Set<string>(nearest ? readPackageScripts(nearest) : []);
        if (includeRootScripts) {
          for (const s of rootBunScripts) allowed.add(s);
        }
        if (!allowed.has(scriptName)) {
          onUndefined(scriptName);
        }
      }
      if (!trimmed.startsWith("(")) {
        for (const cdMatch of line.matchAll(CD_DIR_RE)) {
          const candidateFromCur = resolve(curDir, cdMatch[1]);
          const candidateFromRepo = resolve(repo, cdMatch[1]);
          if (existsSync(candidateFromCur)) {
            curDir = candidateFromCur;
          } else if (existsSync(candidateFromRepo)) {
            curDir = candidateFromRepo;
          }
        }
      }
    }
  }

  const validTasks = new Set<string>();
  const miseToml = join(repo, "mise.toml");
  if (existsSync(miseToml)) {
    const miseData = Bun.TOML.parse(readFileSync(miseToml, "utf-8")) as {
      tasks?: Record<string, unknown>;
    };
    if (miseData.tasks) {
      for (const [key, rawTask] of Object.entries(miseData.tasks)) {
        validTasks.add(key);
        if (hasRootPkgJson && rawTask && typeof rawTask === "object") {
          const taskObj = rawTask as { run?: unknown; dir?: unknown };
          if (typeof taskObj.run === "string") {
            const startDir =
              typeof taskObj.dir === "string" ? join(repo, taskObj.dir) : repo;
            scanBunRunReferences(taskObj.run, startDir, false, (scriptName) => {
              errors.push(
                `mise.toml のタスク \`${key}\` が未定義の \`bun run ${scriptName}\` を参照しています`,
              );
            });
          }
        }
      }
    }
  }
  const miseTasksDir = join(repo, ".mise", "tasks");
  if (existsSync(miseTasksDir) && statSync(miseTasksDir).isDirectory()) {
    for (const entry of readdirSync(miseTasksDir, { withFileTypes: true })) {
      if (entry.isFile()) {
        validTasks.add(entry.name);
      }
    }
  }

  const allMds: string[] = [];
  function walk(dir: string): void {
    const entries = readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
      a.name.localeCompare(b.name),
    );
    for (const entry of entries) {
      const full = join(dir, entry.name);
      if (entry.isDirectory()) {
        if (!PRUNE_DIRS.has(entry.name)) {
          walk(full);
        }
        continue;
      }
      if (!entry.isFile()) continue;
      if (FORBIDDEN_LOCKFILES.has(entry.name)) {
        const relLock = toPosixRel(repo, full);
        errors.push(
          `禁止された lockfile \`${relLock}\` が存在します (bun.lock を使用してください)`,
        );
      }
      if (entry.name.endsWith(".md")) {
        allMds.push(full);
      }
    }
  }
  walk(repo);

  const entryBacktickTargets = new Set([
    resolve(repo, "AGENTS.md"),
    resolve(repo, "CLAUDE.md"),
    resolve(repo, "README.md"),
    resolve(repo, "CONTRIBUTING.md"),
    resolve(repo, "docs", "README.md"),
    resolve(repo, "docs", "ARCHITECTURE.md"),
    resolve(repo, "docs", "MCP-SETUP.md"),
  ]);

  const popplerLicensesDir = join(repo, "scripts", "release", "poppler-licenses");
  for (const md of allMds) {
    const relMd = toPosixRel(repo, md);
    const mdName = md.split(/[\\/]/).pop() ?? "";
    const raw = readFileSync(md, "utf-8");
    const cleaned = stripFencedCode(raw);

    const isThirdPartyNotice =
      mdName === "THIRD-PARTY-NOTICES.md" ||
      mdName === "CHANGELOG.md" ||
      isUnderDir(md, popplerLicensesDir);
    if (!isThirdPartyNotice && PROPRIETARY_RE.test(cleaned)) {
      errors.push(`${relMd}: 旧 Proprietary / All Rights Reserved 表記が残っています`);
    }

    const noInlineCode = cleaned.replace(INLINE_CODE_RE, "");
    const refDefs = new Map<string, string>();
    for (const m of noInlineCode.matchAll(MD_REF_DEF_RE)) {
      refDefs.set(m[1].trim().toLowerCase(), m[2].trim());
    }
    for (const m of noInlineCode.matchAll(MD_REF_USE_RE)) {
      const label = (m[2] || m[1]).trim().toLowerCase();
      if (label && !refDefs.has(label)) {
        errors.push(`${relMd}: 未定義の参照リンク [${label}]`);
      }
    }

    const rawTargets: string[] = [];
    for (const m of noInlineCode.matchAll(MD_LINK_RE)) {
      rawTargets.push(m[1].trim());
    }
    for (const v of refDefs.values()) {
      rawTargets.push(v);
    }

    const mdParent = dirname(md);
    for (const rawTarget of rawTargets) {
      if (!rawTarget) continue;
      const target = rawTarget.startsWith("<")
        ? rawTarget.slice(1).split(">", 1)[0]
        : rawTarget.replace(/^[<]+|[>]+$/g, "").split(/\s+/)[0];
      if (
        target.startsWith("http://") ||
        target.startsWith("https://") ||
        target.startsWith("mailto:") ||
        target.startsWith("#")
      ) {
        continue;
      }
      const pathPart = target.split("#", 1)[0].trim();
      if (!pathPart) continue;
      const resolved = resolve(mdParent, pathPart);
      if (!existsSync(resolved)) {
        errors.push(`${relMd}: リンク切れ [${target}]`);
      }
    }

    for (const m of raw.matchAll(MISE_RUN_RE)) {
      const taskName = m[1];
      if (!validTasks.has(taskName)) {
        errors.push(`${relMd}: 未定義の mise タスク参照 \`mise run ${taskName}\``);
      }
    }

    if (hasRootPkgJson) {
      scanBunRunReferences(raw, mdParent, true, (scriptName) => {
        errors.push(`${relMd}: 未定義の bun タスク参照 \`bun run ${scriptName}\``);
      });
    }

    if (entryBacktickTargets.has(resolve(md))) {
      for (const m of cleaned.matchAll(BACKTICK_PATH_RE)) {
        const candidate = m[1].replace(/\/+$/, "");
        if (/[*{}<>]/.test(candidate)) continue;
        const candidatePath = candidate.split(":", 1)[0];
        if (!existsSync(join(repo, candidatePath))) {
          errors.push(`${relMd}: 存在しないパス参照 \`${m[1]}\``);
        }
      }
    }
  }

  const docsDir = join(repo, "docs");
  if (existsSync(docsDir) && statSync(docsDir).isDirectory()) {
    const actualRootDocs = new Set(
      readdirSync(docsDir, { withFileTypes: true })
        .filter((e) => e.isFile() && e.name.endsWith(".md"))
        .map((e) => e.name),
    );
    const missingDocs = [...ALLOWED_ROOT_DOCS].filter((d) => !actualRootDocs.has(d)).sort();
    if (missingDocs.length > 0) {
      errors.push(`docs/ 直下の必須ファイルが不足しています: ${missingDocs.join(", ")}`);
    }
    const extraDocs = [...actualRootDocs].filter((d) => !ALLOWED_ROOT_DOCS.has(d)).sort();
    if (extraDocs.length > 0) {
      errors.push(
        `docs/ 直下に許可外の単発ファイルがあります: ${extraDocs.join(", ")} (仕様・設計・ガイドは docs/{spec,design,guide}/ に配置してください)`,
      );
    }
    const docsReadme = join(docsDir, "README.md");
    if (existsSync(docsReadme)) {
      const indexText = readFileSync(docsReadme, "utf-8");
      for (const sub of ["spec", "design", "guide"]) {
        const subDir = join(docsDir, sub);
        if (!existsSync(subDir) || !statSync(subDir).isDirectory()) continue;
        const subDocs = readdirSync(subDir, { withFileTypes: true })
          .filter((e) => e.isFile() && e.name.endsWith(".md"))
          .map((e) => e.name)
          .sort();
        for (const docName of subDocs) {
          const body = readFileSync(join(subDir, docName), "utf-8");
          if (RETIRED_STATUS_RE.test(body)) continue;
          const relFromDocs = `${sub}/${docName}`;
          if (!indexText.includes(relFromDocs)) {
            errors.push(`docs/README.md に現役文書 \`${relFromDocs}\` が掲載されていません`);
          }
        }
      }
    }
  }

  if (!existsSync(join(repo, "vendor", "agent-chat", "Cargo.toml"))) {
    errors.push(
      "vendor/agent-chat が未初期化です (`git submodule update --init --recursive` を実行してください)",
    );
  }

  const cargoToml = join(repo, "Cargo.toml");
  if (existsSync(cargoToml)) {
    const lines = readFileSync(cargoToml, "utf-8").split(/\r?\n/);
    lines.forEach((line, idx) => {
      const stripped = line.trim();
      if (stripped.startsWith("#")) return;
      if (stripped.startsWith("[patch.crates-io]")) {
        errors.push(
          `Cargo.toml:${idx + 1}: ローカル開発用の \`[patch.crates-io]\` が有効のまま残っています`,
        );
      }
    });
  }

  const elapsedMs = performance.now() - t0;
  const totalResident = agentsBytes + claudeBytes;
  const ratio = (totalResident / RESIDENT_REF_BYTES) * 100.0;
  const summary =
    `resident context: AGENTS.md=${agentsBytes} B, CLAUDE.md=${claudeBytes} B, ` +
    `total=${totalResident} B (${ratio.toFixed(1)}% of ${RESIDENT_REF_BYTES} B reference) ` +
    `[${allMds.length} markdown files checked in ${elapsedMs.toFixed(1)} ms]`;
  return { errors, summary };
}

export function main(): number {
  const repo = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const { errors, summary } = checkRepo(repo);
  console.log(summary);
  if (errors.length > 0) {
    for (const err of errors) {
      console.error(`❌ ${err}`);
    }
    return 1;
  }
  console.log("✅ health check passed");
  return 0;
}

if (import.meta.main) {
  process.exit(main());
}

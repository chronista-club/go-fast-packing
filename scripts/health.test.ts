// リポジトリ健全性セルフチェック (scripts/health.ts) の契約テスト。
import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { checkRepo } from "./health";

const REPO_ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");

function withTempDir(fn: (dir: string) => void): void {
  const dir = mkdtempSync(join(tmpdir(), "gfp-health-test-"));
  try {
    fn(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

describe("repository health check", () => {
  test("current repo passes health check", () => {
    const { errors, summary } = checkRepo(REPO_ROOT);
    expect(errors).toEqual([]);
    expect(summary).toContain("resident context:");
  });

  test("large resident text is non-blocking when contracts hold", () => {
    withTempDir((root) => {
      writeFileSync(join(root, "AGENTS.md"), `# AGENTS\n${"あ".repeat(4000)}\n`);
      writeFileSync(
        join(root, "CLAUDE.md"),
        `# CLAUDE.md\n\n@AGENTS.md\n\n${"補足の案内文。".repeat(100)}\n`,
      );
      writeFileSync(join(root, "mise.toml"), "[tasks.check]\nrun = 'true'\n");
      writeFileSync(join(root, "Cargo.toml"), "[workspace]\n");
      mkdirSync(join(root, "vendor", "agent-chat"), { recursive: true });
      writeFileSync(join(root, "vendor", "agent-chat", "Cargo.toml"), "[package]\nname='x'\n");
      mkdirSync(join(root, "docs"), { recursive: true });
      for (const req of ["README.md", "ARCHITECTURE.md", "MCP-SETUP.md", "GFP-BLUEPRINT.md"]) {
        writeFileSync(join(root, "docs", req), `# ${req}\n`);
      }

      const { errors, summary } = checkRepo(root);
      expect(errors).toEqual([]);
      expect(summary).toContain("resident context:");
    });
  });

  test("detects broken links, stray docs, forbidden lockfiles, and wrapper drift", () => {
    withTempDir((root) => {
      writeFileSync(
        join(root, "AGENTS.md"),
        "# AGENTS\n`mise run ghost-task`\n`formal/missing_check.ts`\n",
      );
      writeFileSync(
        join(root, "CLAUDE.md"),
        "# CLAUDE\n\n@AGENTS.md\n\n## 二重管理セクション\n",
      );
      writeFileSync(join(root, "mise.toml"), "[tasks.check]\nrun = 'true'\n");
      writeFileSync(
        join(root, "Cargo.toml"),
        "[workspace]\n[patch.crates-io]\nfoo = { path = '../foo' }\n",
      );
      writeFileSync(join(root, "package-lock.json"), "{}\n");
      mkdirSync(join(root, "docs", "design"), { recursive: true });
      writeFileSync(join(root, "docs", "README.md"), "# index\n");
      writeFileSync(
        join(root, "docs", "STRAY.md"),
        "**License**: Proprietary — All Rights Reserved\n",
      );
      writeFileSync(
        join(root, "docs", "design", "01-unindexed.md"),
        "# 01\n> **Status**: Active\n",
      );
      mkdirSync(join(root, "sample"), { recursive: true });
      writeFileSync(
        join(root, "sample", "README.md"),
        "[broken](missing-file.md)\n[ref][missing-ref]\n[orphan][no-such-def]\n\n[missing-ref]: missing-ref-doc.md\n",
      );

      const { errors } = checkRepo(root);
      const joined = errors.join("\n");
      expect(joined).toContain("独立セクション見出し (##)");
      expect(joined).toContain("sample/README.md: リンク切れ [missing-file.md]");
      expect(joined).toContain("sample/README.md: リンク切れ [missing-ref-doc.md]");
      expect(joined).toContain("sample/README.md: 未定義の参照リンク [no-such-def]");
      expect(joined).toContain("未定義の mise タスク参照 `mise run ghost-task`");
      expect(joined).toContain("AGENTS.md: 存在しないパス参照 `formal/missing_check.ts`");
      expect(joined).toContain("STRAY.md");
      expect(joined).toContain("Proprietary");
      expect(joined).toContain("design/01-unindexed.md");
      expect(joined).toContain("package-lock.json");
      expect(joined).toContain("vendor/agent-chat");
      expect(joined).toContain("[patch.crates-io]");
    });
  });
});

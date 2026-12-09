from __future__ import annotations

import importlib.util
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[3]
SPEC = importlib.util.spec_from_file_location("gfp_health", REPO_ROOT / "scripts" / "health.py")
assert SPEC and SPEC.loader
HEALTH = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(HEALTH)


class HealthCheckTests(unittest.TestCase):
    def test_current_repo_passes_health_check(self) -> None:
        errors, summary = HEALTH.check_repo(REPO_ROOT)
        self.assertEqual(errors, [], f"unexpected health errors: {errors}")
        self.assertIn("resident context:", summary)

    def test_large_resident_text_is_non_blocking_when_contracts_hold(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "AGENTS.md").write_text("# AGENTS\n" + ("あ" * 4000) + "\n", encoding="utf-8")
            (root / "CLAUDE.md").write_text(
                "# CLAUDE.md\n\n@AGENTS.md\n\n" + ("補足の案内文。" * 100) + "\n",
                encoding="utf-8",
            )
            (root / "mise.toml").write_text("[tasks.check]\nrun = 'true'\n", encoding="utf-8")
            (root / "Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
            (root / "vendor" / "agent-chat").mkdir(parents=True)
            (root / "vendor" / "agent-chat" / "Cargo.toml").write_text("[package]\nname='x'\n", encoding="utf-8")
            (root / "docs").mkdir()
            for req in ("README.md", "ARCHITECTURE.md", "MCP-SETUP.md", "GFP-BLUEPRINT.md"):
                (root / "docs" / req).write_text(f"# {req}\n", encoding="utf-8")

            errors, summary = HEALTH.check_repo(root)
            self.assertEqual(errors, [], f"byte size must never fail health check: {errors}")
            self.assertIn("resident context:", summary)

    def test_detects_broken_links_across_repo_stray_docs_lockfiles_and_wrapper_drift(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "AGENTS.md").write_text("# AGENTS\n`mise run ghost-task`\n", encoding="utf-8")
            (root / "CLAUDE.md").write_text("# CLAUDE\n\n@AGENTS.md\n\n## 二重管理セクション\n", encoding="utf-8")
            (root / "mise.toml").write_text("[tasks.check]\nrun = 'true'\n", encoding="utf-8")
            (root / "Cargo.toml").write_text("[workspace]\n[patch.crates-io]\nfoo = { path = '../foo' }\n", encoding="utf-8")
            (root / "package-lock.json").write_text("{}\n", encoding="utf-8")
            (root / "docs" / "design").mkdir(parents=True)
            (root / "docs" / "README.md").write_text("# index\n", encoding="utf-8")
            (root / "docs" / "STRAY.md").write_text("**License**: Proprietary — All Rights Reserved\n", encoding="utf-8")
            (root / "docs" / "design" / "01-unindexed.md").write_text("# 01\n> **Status**: Active\n", encoding="utf-8")
            (root / "sample").mkdir()
            (root / "sample" / "README.md").write_text(
                "[broken](missing-file.md)\n[ref][missing-ref]\n[orphan][no-such-def]\n\n[missing-ref]: missing-ref-doc.md\n",
                encoding="utf-8",
            )

            errors, _ = HEALTH.check_repo(root)
            joined = "\n".join(errors)
            self.assertIn("独立セクション見出し (##)", joined)
            self.assertIn("sample/README.md: リンク切れ [missing-file.md]", joined)
            self.assertIn("sample/README.md: リンク切れ [missing-ref-doc.md]", joined)
            self.assertIn("sample/README.md: 未定義の参照リンク [no-such-def]", joined)
            self.assertIn("未定義の mise タスク参照 `mise run ghost-task`", joined)
            self.assertIn("STRAY.md", joined)
            self.assertIn("Proprietary", joined)
            self.assertIn("design/01-unindexed.md", joined)
            self.assertIn("package-lock.json", joined)
            self.assertIn("vendor/agent-chat", joined)
            self.assertIn("[patch.crates-io]", joined)

    def test_detects_unauthorized_production_exclusive_lock_guard_impl(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "AGENTS.md").write_text("# AGENTS\n", encoding="utf-8")
            (root / "CLAUDE.md").write_text("# CLAUDE\n\n@AGENTS.md\n", encoding="utf-8")
            (root / "mise.toml").write_text("[tasks.check]\nrun = 'true'\n", encoding="utf-8")
            (root / "Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
            (root / "vendor" / "agent-chat").mkdir(parents=True)
            (root / "vendor" / "agent-chat" / "Cargo.toml").write_text("[package]\nname='x'\n", encoding="utf-8")
            (root / "docs").mkdir()
            for req in ("README.md", "ARCHITECTURE.md", "MCP-SETUP.md", "GFP-BLUEPRINT.md"):
                (root / "docs" / req).write_text(f"# {req}\n", encoding="utf-8")
            rogue = root / "crates" / "rogue" / "src"
            rogue.mkdir(parents=True)
            (rogue / "lib.rs").write_text(
                "#[cfg(test)]\nmod tests {}\n"
                "struct Fake;\n"
                "impl gfp_estimate_core::update::ExclusiveLockGuard for &Fake {}\n",
                encoding="utf-8",
            )
            errors, _ = HEALTH.check_repo(root)
            self.assertTrue(
                any("許可外 `ExclusiveLockGuard` 実装 (`&Fake`)" in e for e in errors),
                f"expected rogue ExclusiveLockGuard error even after #[cfg(test)] and on ref types, got: {errors}",
            )


if __name__ == "__main__":
    unittest.main()

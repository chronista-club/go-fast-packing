#!/usr/bin/env python3
"""GFP リポジトリ健全性セルフチェック (`mise run health`, <1s)。

常駐指示の一本化整合・全管理対象 Markdown のリンク/パス切れ・mise タスク参照・docs 構造・
ワークスペース設定罠を標準ライブラリのみで高速点検する。
※ 常駐テキストの byte 数は目安比のレポートのみとし、byte 上限で失敗させない。
"""

from __future__ import annotations

import os
import re
import sys
import time
import tomllib
from pathlib import Path

ALLOWED_ROOT_DOCS = {
    "README.md",
    "ARCHITECTURE.md",
    "MCP-SETUP.md",
    "GFP-BLUEPRINT.md",
}
RESIDENT_REF_BYTES = 3800
FORBIDDEN_LOCKFILES = {"package-lock.json", "yarn.lock", "pnpm-lock.yaml"}
PRUNE_DIRS = {".git", ".vp", "vendor", "target", "node_modules", "dist", "__pycache__"}

FENCED_CODE_RE = re.compile(r"```[\s\S]*?```")
INLINE_CODE_RE = re.compile(r"`[^`\n]+`")
MD_LINK_RE = re.compile(r"!?\[[^\]]*\]\(([^)]+)\)")
MD_REF_DEF_RE = re.compile(r"(?m)^\s{0,3}\[([^\]^]+)\]:\s*<?([^\s>]+)>?")
MD_REF_USE_RE = re.compile(r"!?\[([^\]]+)\]\[([^\]]*)\]")
MISE_RUN_RE = re.compile(r"\bmise\s+run\s+([a-zA-Z0-9_:-]+)")
BACKTICK_PATH_RE = re.compile(
    r"`((?:apps|crates|docs|scripts|\.mise|\.github)/[A-Za-z0-9_./-]+)`"
)
RETIRED_STATUS_RE = re.compile(r">\s*\*\*Status\*\*:\s*Retired\b", re.IGNORECASE)
PROPRIETARY_RE = re.compile(r"License\*\*:\s*Proprietary|All Rights Reserved", re.IGNORECASE)
SUBHEADING_RE = re.compile(r"(?m)^##+\s")
EXCLUSIVE_LOCK_GUARD_IMPL_RE = re.compile(
    r"\bimpl(?:\s*<[^>]*>)?\s+[A-Za-z0-9_:]*ExclusiveLockGuard\s+for\s+([A-Za-z0-9_:]+)"
)
CFG_TEST_MOD_RE = re.compile(r"(?m)^\s*#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\b")
ALLOWED_LOCK_GUARD_IMPL = (
    Path("crates/integrations/gfp-case-store/src/store.rs"),
    "ExclusiveCaseLock",
)


def strip_fenced_code(text: str) -> str:
    return FENCED_CODE_RE.sub("", text)


def check_repo(repo: Path) -> tuple[list[str], str]:
    t0 = time.perf_counter()
    errors: list[str] = []

    agents_md = repo / "AGENTS.md"
    claude_md = repo / "CLAUDE.md"
    agents_bytes = agents_md.stat().st_size if agents_md.exists() else 0
    claude_bytes = claude_md.stat().st_size if claude_md.exists() else 0
    if not agents_md.exists():
        errors.append("AGENTS.md が存在しません")
    if not claude_md.exists():
        errors.append("CLAUDE.md が存在しません")
    else:
        claude_cleaned = strip_fenced_code(claude_md.read_text(encoding="utf-8"))
        if "@AGENTS.md" not in claude_cleaned:
            errors.append("CLAUDE.md に @AGENTS.md 参照が含まれていません")
        if SUBHEADING_RE.search(claude_cleaned):
            errors.append(
                "CLAUDE.md に独立セクション見出し (##) があります: 規約の正本は AGENTS.md に一本化してください"
            )

    valid_tasks: set[str] = set()
    mise_toml = repo / "mise.toml"
    if mise_toml.exists():
        with mise_toml.open("rb") as fp:
            mise_data = tomllib.load(fp)
        valid_tasks.update(mise_data.get("tasks", {}).keys())
    mise_dir = repo / ".mise" / "tasks"
    if mise_dir.is_dir():
        for p in mise_dir.iterdir():
            if p.is_file():
                valid_tasks.add(p.name)

    all_mds: list[Path] = []
    rust_prod_files: list[Path] = []
    for dirpath, dirnames, filenames in os.walk(repo):
        dirnames[:] = sorted(d for d in dirnames if d not in PRUNE_DIRS)
        for fname in sorted(filenames):
            fpath = Path(dirpath, fname)
            if fname in FORBIDDEN_LOCKFILES:
                rel_lock = fpath.relative_to(repo)
                errors.append(
                    f"禁止された lockfile `{rel_lock}` が存在します (bun.lock を使用してください)"
                )
            if fname.endswith(".md"):
                all_mds.append(fpath)
            elif fname.endswith(".rs"):
                rel_rs = fpath.relative_to(repo)
                if (
                    rel_rs.parts
                    and rel_rs.parts[0] in {"crates", "apps"}
                    and "tests" not in rel_rs.parts
                    and not fname.endswith("_tests.rs")
                ):
                    rust_prod_files.append(fpath)

    entry_backtick_targets = {
        repo / "AGENTS.md",
        repo / "CLAUDE.md",
        repo / "README.md",
        repo / "CONTRIBUTING.md",
        repo / "docs" / "README.md",
        repo / "docs" / "ARCHITECTURE.md",
        repo / "docs" / "MCP-SETUP.md",
    }

    poppler_licenses_dir = repo / "scripts" / "release" / "poppler-licenses"
    for md in all_mds:
        rel_md = md.relative_to(repo)
        raw = md.read_text(encoding="utf-8")
        cleaned = strip_fenced_code(raw)

        is_third_party_notice = (
            md.name in {"THIRD-PARTY-NOTICES.md", "CHANGELOG.md"}
            or poppler_licenses_dir in md.parents
        )
        if not is_third_party_notice and PROPRIETARY_RE.search(cleaned):
            errors.append(f"{rel_md}: 旧 Proprietary / All Rights Reserved 表記が残っています")

        no_inline_code = INLINE_CODE_RE.sub("", cleaned)
        ref_defs = {
            m.group(1).strip().lower(): m.group(2).strip()
            for m in MD_REF_DEF_RE.finditer(no_inline_code)
        }
        for m in MD_REF_USE_RE.finditer(no_inline_code):
            label = (m.group(2) or m.group(1)).strip().lower()
            if label and label not in ref_defs:
                errors.append(f"{rel_md}: 未定義の参照リンク [{label}]")

        raw_targets = [m.group(1).strip() for m in MD_LINK_RE.finditer(no_inline_code)]
        raw_targets.extend(ref_defs.values())
        for raw_target in raw_targets:
            if not raw_target:
                continue
            target = raw_target.strip("<>").split()[0] if not raw_target.startswith("<") else raw_target[1:].split(">", 1)[0]
            if target.startswith(("http://", "https://", "mailto:", "#")):
                continue
            path_part = target.split("#", 1)[0].strip()
            if not path_part:
                continue
            resolved = (md.parent / path_part).resolve()
            if not resolved.exists():
                errors.append(f"{rel_md}: リンク切れ [{target}]")

        for m in MISE_RUN_RE.finditer(raw):
            task_name = m.group(1)
            if task_name not in valid_tasks:
                errors.append(f"{rel_md}: 未定義の mise タスク参照 `mise run {task_name}`")

        if md in entry_backtick_targets:
            for m in BACKTICK_PATH_RE.finditer(cleaned):
                candidate = m.group(1).rstrip("/")
                if any(ch in candidate for ch in ("*", "{", "}", "<", ">")):
                    continue
                candidate_path = candidate.split(":", 1)[0]
                if not (repo / candidate_path).exists():
                    errors.append(f"{rel_md}: 存在しないパス参照 `{m.group(1)}`")

    docs_dir = repo / "docs"
    if docs_dir.is_dir():
        actual_root_docs = {p.name for p in docs_dir.glob("*.md")}
        missing_docs = sorted(ALLOWED_ROOT_DOCS - actual_root_docs)
        if missing_docs:
            errors.append(f"docs/ 直下の必須ファイルが不足しています: {', '.join(missing_docs)}")
        extra_docs = sorted(actual_root_docs - ALLOWED_ROOT_DOCS)
        if extra_docs:
            errors.append(
                f"docs/ 直下に許可外の単発ファイルがあります: {', '.join(extra_docs)} "
                "(仕様・設計・ガイドは docs/{spec,design,guide}/ に配置してください)"
            )
        docs_readme = docs_dir / "README.md"
        if docs_readme.exists():
            index_text = docs_readme.read_text(encoding="utf-8")
            for sub in ("spec", "design", "guide"):
                sub_dir = docs_dir / sub
                if not sub_dir.is_dir():
                    continue
                for doc in sorted(sub_dir.glob("*.md")):
                    body = doc.read_text(encoding="utf-8")
                    if RETIRED_STATUS_RE.search(body):
                        continue
                    rel_from_docs = f"{sub}/{doc.name}"
                    if rel_from_docs not in index_text:
                        errors.append(
                            f"docs/README.md に現役文書 `{rel_from_docs}` が掲載されていません"
                        )

    if not (repo / "vendor" / "agent-chat" / "Cargo.toml").exists():
        errors.append(
            "vendor/agent-chat が未初期化です (`git submodule update --init --recursive` を実行してください)"
        )

    cargo_toml = repo / "Cargo.toml"
    if cargo_toml.exists():
        for idx, line in enumerate(cargo_toml.read_text(encoding="utf-8").splitlines(), 1):
            stripped = line.strip()
            if stripped.startswith("#"):
                continue
            if stripped.startswith("[patch.crates-io]"):
                errors.append(
                    f"Cargo.toml:{idx}: ローカル開発用の `[patch.crates-io]` が有効のまま残っています"
                )

    lock_guard_impls: list[tuple[Path, str]] = []
    for rs_file in rust_prod_files:
        rel_rs = rs_file.relative_to(repo)
        rs_raw = rs_file.read_text(encoding="utf-8")
        prod_part = CFG_TEST_MOD_RE.split(rs_raw, maxsplit=1)[0]
        prod_no_line_comments = re.sub(r"(?m)^\s*//.*$", "", prod_part)
        for m in EXCLUSIVE_LOCK_GUARD_IMPL_RE.finditer(prod_no_line_comments):
            target_ty = m.group(1)
            lock_guard_impls.append((rel_rs, target_ty))
            if (rel_rs, target_ty) != ALLOWED_LOCK_GUARD_IMPL:
                errors.append(
                    f"{rel_rs}: 本番コードでの許可外 `ExclusiveLockGuard` 実装 (`{target_ty}`) が検出されました "
                    f"(許可: `{ALLOWED_LOCK_GUARD_IMPL[0]}` の `{ALLOWED_LOCK_GUARD_IMPL[1]}` のみ)"
                )
    if (repo / ALLOWED_LOCK_GUARD_IMPL[0]).exists() and lock_guard_impls != [ALLOWED_LOCK_GUARD_IMPL]:
        errors.append(
            f"`ExclusiveLockGuard` の本番実装数が不正です: {lock_guard_impls} "
            f"(期待: `[{ALLOWED_LOCK_GUARD_IMPL}]`)"
        )

    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    total_resident = agents_bytes + claude_bytes
    ratio = (total_resident / RESIDENT_REF_BYTES) * 100.0
    summary = (
        f"resident context: AGENTS.md={agents_bytes} B, CLAUDE.md={claude_bytes} B, "
        f"total={total_resident} B ({ratio:.1f}% of {RESIDENT_REF_BYTES} B reference) "
        f"[{len(all_mds)} markdown files checked in {elapsed_ms:.1f} ms]"
    )
    return errors, summary


def main() -> int:
    repo = Path(__file__).resolve().parent.parent
    errors, summary = check_repo(repo)
    print(summary)
    if errors:
        for err in errors:
            print(f"❌ {err}", file=sys.stderr)
        return 1
    print("✅ health check passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

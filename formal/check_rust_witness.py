#!/usr/bin/env python3
"""rustdoc のコンパイラ名前解決出力を用いた Witness Trait 単一実装検査 (`mise run formal:witness`)。

正規表現によるソース文字列走査では `use ... as Alias;`・マクロ展開・`include!` 等を網羅できないため、
Rust コンパイラ自身の型解決結果である `rustdoc` 生成物 (`trait.ExclusiveLockGuard.html` /
`trait.impl/.../trait.ExclusiveLockGuard.js`) を全ワークスペースの `lib` および `bin` ターゲットに
対して検査し、`gfp_estimate_core::update::ExclusiveLockGuard` の非テスト実装が
`gfp_case_store::store::ExclusiveCaseLock` ただ 1 つであることを保証する。
"""

from __future__ import annotations

import html
import json
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

EXPECTED_CRATE = "gfp_case_store"
EXPECTED_IMPL_TEXT = "impl ExclusiveLockGuard for ExclusiveCaseLock"
EXPECTED_TRAIT_TITLE = 'title="trait gfp_estimate_core::update::ExclusiveLockGuard"'
EXPECTED_STRUCT_TITLE = 'title="struct gfp_case_store::store::ExclusiveCaseLock"'

HTML_TAG_RE = re.compile(r"<[^>]+>")
FROM_ENTRIES_PREFIX = "Object.fromEntries("


def strip_html_tags(fragment: str) -> str:
    unescaped = html.unescape(HTML_TAG_RE.sub("", fragment))
    return " ".join(unescaped.split())


def verify_trait_html(html_text: str) -> list[str]:
    """定義元クレート (`gfp_estimate_core`) 内の同一クレート実装が 0 件であることを検証する。"""
    errors: list[str] = []
    if '<div id="implementors-list"></div>' not in html_text:
        errors.append(
            "gfp_estimate_core 内に `ExclusiveLockGuard` の同一クレート実装が存在するか、"
            "`implementors-list` セクションが空ではありません"
        )
    if 'id="impl-' in html_text:
        errors.append(
            "trait.ExclusiveLockGuard.html に同一クレート実装またはブランケット実装 (`id=\"impl-...\"`) が検出されました"
        )
    return errors


def parse_trait_impl_js(js_text: str) -> tuple[dict[str, list[str]], list[str]]:
    """`trait.ExclusiveLockGuard.js` の `Object.fromEntries(...)` JSON ペイロードを厳密抽出する。"""
    idx = js_text.find(FROM_ENTRIES_PREFIX)
    if idx == -1:
        return {}, ["trait.ExclusiveLockGuard.js に `Object.fromEntries(` が見つかりません"]
    tail = js_text[idx + len(FROM_ENTRIES_PREFIX) :].lstrip()
    try:
        entries, end_pos = json.JSONDecoder().raw_decode(tail)
    except json.JSONDecodeError as exc:
        return {}, [f"trait.ExclusiveLockGuard.js の JSON 解析に失敗しました: {exc}"]
    if not tail[end_pos:].lstrip().startswith(")"):
        return {}, ["trait.ExclusiveLockGuard.js の `Object.fromEntries(...)` 閉じ括弧 `)` が見つかりません"]

    if not isinstance(entries, list):
        return {}, ["trait.ExclusiveLockGuard.js のペイロードが配列ではありません"]

    result: dict[str, list[str]] = {}
    errors: list[str] = []
    for item in entries:
        if (
            not isinstance(item, list)
            or len(item) != 2
            or not isinstance(item[0], str)
            or not isinstance(item[1], list)
        ):
            errors.append(f"不正なクレート実装エントリ形式です: {item!r}")
            continue
        crate_name, raw_impls = item
        html_list: list[str] = []
        for raw_impl in raw_impls:
            if not isinstance(raw_impl, list) or not raw_impl or not isinstance(raw_impl[0], str):
                errors.append(f"{crate_name}: 不正な impl エントリ形式です: {raw_impl!r}")
                continue
            html_list.append(raw_impl[0])
        result[crate_name] = html_list
    return result, errors


def verify_lib_implementors(js_text: str) -> list[str]:
    """全 `lib` ターゲットの横断検査: `gfp_case_store::store::ExclusiveCaseLock` 1 件のみ許可。"""
    impls_by_crate, errors = parse_trait_impl_js(js_text)
    if errors:
        return errors

    unexpected_crates = sorted(c for c in impls_by_crate if c != EXPECTED_CRATE)
    for crate_name in unexpected_crates:
        rendered = [strip_html_tags(h) for h in impls_by_crate[crate_name]]
        errors.append(
            f"許可外クレート `{crate_name}` に `ExclusiveLockGuard` 実装が検出されました: {rendered}"
        )

    allowed_impls = impls_by_crate.get(EXPECTED_CRATE, [])
    if len(allowed_impls) != 1:
        rendered = [strip_html_tags(h) for h in allowed_impls]
        errors.append(
            f"`{EXPECTED_CRATE}` 内の `ExclusiveLockGuard` 実装数が不正です "
            f"(期待: 1 件 `{EXPECTED_IMPL_TEXT}`, 実際: {len(allowed_impls)} 件 {rendered})"
        )
        return errors

    impl_html = allowed_impls[0]
    normalized_text = strip_html_tags(impl_html)
    if normalized_text != EXPECTED_IMPL_TEXT:
        errors.append(
            f"`{EXPECTED_CRATE}` の `ExclusiveLockGuard` 実装シグネチャが不正です: "
            f"`{normalized_text}` (期待: `{EXPECTED_IMPL_TEXT}`)"
        )
    if EXPECTED_STRUCT_TITLE not in impl_html or (
        'class="trait"' in impl_html and EXPECTED_TRAIT_TITLE not in impl_html
    ):
        errors.append(
            f"`{EXPECTED_CRATE}` の `ExclusiveLockGuard` 実装対象パスが "
            f"`gfp_case_store::store::ExclusiveCaseLock` と一致しません: {impl_html}"
        )
    return errors


def verify_bin_implementors(js_text: str | None) -> list[str]:
    """全 `bin` ターゲットの横断検査: バイナリクレート側の実装は 0 件であること。"""
    if js_text is None:
        return []
    impls_by_crate, errors = parse_trait_impl_js(js_text)
    if errors:
        return errors
    for crate_name, impls in sorted(impls_by_crate.items()):
        if impls:
            rendered = [strip_html_tags(h) for h in impls]
            errors.append(
                f"バイナリターゲット `{crate_name}` に許可外の `ExclusiveLockGuard` 実装が検出されました: {rendered}"
            )
    return errors


def _cargo_prefix() -> list[str]:
    if sys.platform == "darwin" and shutil.which("taskpolicy"):
        return ["taskpolicy", "-c", "utility", "cargo"]
    return ["cargo"]


def check_workspace_witness_seal(repo: Path) -> tuple[list[str], str]:
    t0 = time.perf_counter()
    exclude_args: list[str] = []
    if sys.platform.startswith("linux"):
        # Linux CI ではネイティブ GUI (tao/wry) の gfp-app はビルド対象外。
        exclude_args = ["--exclude", "gfp-app"]
    else:
        ui_index = repo / "apps" / "desktop" / "ui" / "dist" / "index.html"
        if not ui_index.is_file():
            return (
                [
                    "apps/desktop/ui/dist/index.html が未生成です。"
                    "先に `mise run build-ui` を実行してください。"
                ],
                "precondition failed",
            )

    trait_html_path = (
        repo / "target" / "doc" / "gfp_estimate_core" / "update" / "trait.ExclusiveLockGuard.html"
    )
    trait_js_path = (
        repo
        / "target"
        / "doc"
        / "trait.impl"
        / "gfp_estimate_core"
        / "update"
        / "trait.ExclusiveLockGuard.js"
    )

    errors: list[str] = []
    cargo_cmd = _cargo_prefix()
    clean_doc_cmd = [*cargo_cmd, "clean", "--doc"]
    base_cmd = [*cargo_cmd, "doc", "--no-deps", "--document-private-items", "--workspace"]

    # Pass 1: doc フィンガープリントを消去 (.rmeta キャッシュは維持) して全 lib ターゲットを再生成
    clean_proc = subprocess.run(clean_doc_cmd, cwd=repo, capture_output=True, text=True)
    if clean_proc.returncode != 0:
        return (
            [f"`{' '.join(clean_doc_cmd)}` が失敗しました:\n{clean_proc.stderr}"],
            "cargo clean --doc failed",
        )

    lib_cmd = [*base_cmd, "--lib", *exclude_args]
    lib_proc = subprocess.run(lib_cmd, cwd=repo, capture_output=True, text=True)
    if lib_proc.returncode != 0:
        return (
            [f"`{' '.join(lib_cmd)}` が失敗しました (exit {lib_proc.returncode}):\n{lib_proc.stderr}"],
            "cargo doc --lib failed",
        )

    if not trait_html_path.is_file():
        errors.append(f"rustdoc 出力が見つかりません: {trait_html_path}")
    else:
        errors.extend(verify_trait_html(trait_html_path.read_text(encoding="utf-8")))

    if not trait_js_path.is_file():
        errors.append(f"rustdoc trait.impl 出力が見つかりません: {trait_js_path}")
    else:
        errors.extend(verify_lib_implementors(trait_js_path.read_text(encoding="utf-8")))

    # Pass 2: 再び doc 出力を消去し、全 bin ターゲットのみから trait.impl が一切生成されないことを検証
    clean_proc2 = subprocess.run(clean_doc_cmd, cwd=repo, capture_output=True, text=True)
    if clean_proc2.returncode != 0:
        return (
            [f"`{' '.join(clean_doc_cmd)}` が失敗しました:\n{clean_proc2.stderr}"],
            "cargo clean --doc failed",
        )

    bin_cmd = [*base_cmd, "--bins", *exclude_args]
    bin_proc = subprocess.run(bin_cmd, cwd=repo, capture_output=True, text=True)
    if bin_proc.returncode != 0:
        return (
            [f"`{' '.join(bin_cmd)}` が失敗しました (exit {bin_proc.returncode}):\n{bin_proc.stderr}"],
            "cargo doc --bins failed",
        )

    bin_js_text = trait_js_path.read_text(encoding="utf-8") if trait_js_path.is_file() else None
    errors.extend(verify_bin_implementors(bin_js_text))

    elapsed_s = time.perf_counter() - t0
    scope = "workspace (excluding gfp-app on Linux)" if exclude_args else "all workspace crates (lib + bins)"
    summary = (
        f"rustdoc witness seal verified across {scope}: "
        f"sole implementor = gfp_case_store::store::ExclusiveCaseLock [{elapsed_s:.2f}s]"
    )
    return errors, summary


def main() -> int:
    repo = Path(__file__).resolve().parent.parent
    errors, summary = check_workspace_witness_seal(repo)
    print(summary)
    if errors:
        for err in errors:
            print(f"❌ {err}", file=sys.stderr)
        return 1
    print("✅ rustdoc witness trait seal check passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

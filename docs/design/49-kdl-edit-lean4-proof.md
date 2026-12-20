# 49. 無損失 KDL バイト編集核の Lean 4 構成的定理証明

> **Status**: Draft
> **Related**: [spec/16-cad-plan.md](../spec/16-cad-plan.md)、[design/16-cad-plan.md](16-cad-plan.md)、[design/47-case-store-witness-and-quint.md](47-case-store-witness-and-quint.md)、[design/48-plan-store-and-pdf-jobs-witness-and-quint.md](48-plan-store-and-pdf-jobs-witness-and-quint.md)、[formal/lean/README.md](../../formal/lean/README.md)、`mem_1ChoSX79q3oKZKYoHjiijX`、`mem_1CiDLAzbGnNkzdVAGLqsPo`
> **対象**: `formal/lean/{lean-toolchain, KdlEditCore.lean, check.ts, README.md}`、`crates/cad/cad-plan/src/edit/{text.rs, node.rs}`、`mise.toml`、`.github/workflows/ci.yml`

## 目的と設計方針

形式検証ロードマップ（`mem_1ChoSX79q3oKZKYoHjiijX`）の **Step 3** として、`crates/cad/cad-plan/src/edit/*` が担う無損失 KDL バイト編集の 4 つのアルゴリズム不変条件を **Lean 4 構成的定理証明（`formal/lean/KdlEditCore.lean`、空公理・外部パッケージ非依存）** と **Rust 実往復テスト** の 2 層で保証する。オンディスク `.gfp` 形式・公開 API・MCP 契約は一切変更しない。

## 1. 証明した 4 領域（全 35 定理・0 公理）

1. **改行コード最長一致（`edit/text.rs::newline_matching`）**:
   - `newlinePrefix_crlf_exact` / `newlinePrefix_sound` により `["\r\n", "\r", "\n"]` が CRLF を `\r` 単体で切り詰めないことを証明し、`naiveNewlinePrefix_truncates_crlf` で誤順の破壊を反例証明。
2. **区間置換の局所性と降順適用（`edit/text.rs`, `edit/wall.rs`）**:
   - `replaceRange_preserves_prefix` / `replaceRange_preserves_suffix` / `insertAt_remove_roundtrip` / `descending_two_edits_exact` により任意長リストでの前後バイト保存・挿入削除往復・非重複 2 区間の降順不変性を証明し、`ascending_two_edits_corrupts_offset` で昇順適用のオフセット破壊を反例証明。
3. **共有区切り `"; "` を持つ行内隣接ノードのフラット削除とコメント保存（`edit/wall.rs::remove_wall`, `edit/text.rs::remove_node`）**:
   - `removeAt_eq_filterNotSingle` に加え、フラット列上で `paired_start` 置換（`removeInlinePairedSecond`）と `tail_has_comment` 置換（`removeNodeWithTailComment`: 非セミコロン終端は `tail ++ term` 復元、セミコロン終端は `tail` のみ復元）の演算結果を証明し、`remove_inline_pair_desc_preserves_comment` で 2 段逆順削除による末尾コメント無損失保存を証明（分岐条件の真偽判定自体は Rust テスト境界）。`naiveRemoveNodeDroppingComment_loses_comment`（`tail_has_comment` 省略でコメント消失）および `remove_adjacent_inline_nodes_asc_removes_wrong_node`（昇順削除で誤ノード削除）を反例証明。
4. **KDL v2 文字列エスケープ往復無損失性（`edit/node.rs::quoted_entry`）**:
   - `unescapeKdlV2_escapeKdlV2_roundtrip` により `\0` → `\u{0}`・`'` → `'`・`"` / `\` / `\n` / `\r` / `\t` の完全往復を証明し、`rustEscapeDebug_nul_rejected_by_kdlv2` / `rustEscapeDebug_single_quote_rejected_by_kdlv2` で Rust 標準 `escape_debug` 流用時の KDL v2 違反を反例証明。

## 2. 自動検証ゲート（`mise run formal:lean` / CI）

- [formal/lean/check.ts](../../formal/lean/check.ts) が `lean --version` 版照合 → 静的プリフライト（`sorry` / `admit` / `axiom` / `native_decide` / `@[implemented_by` / `run_cmd` / `unsafe` 等を default-deny 拒否）→ `lean -DwarningAsError=true` → 全定理の完全修飾名 `#print axioms` 空公理確認を約 1 秒で実行する。
- `mise run formal`（`mise run formal:lean && mise run formal:quint`）および GitHub Actions `web` ジョブに統合し、毎 PR で常時検証する。

## やってはいけない

- `formal/lean/KdlEditCore.lean` に `sorry`・`axiom`・`Classical.choice`・`propext`・`Quot.sound`・`native_decide` を混入させない（`mise run formal:lean` で即拒否される）。
- `crates/cad/cad-plan/src/edit/{text.rs, node.rs, wall.rs}` の改行照合順・降順削除・エスケープ規則を変更した際に `formal/lean/KdlEditCore.lean` と [formal/lean/README.md](../../formal/lean/README.md) を更新せず放置しない。

## Status log

- 2026-12-21: Draft 作成（`mem_1CiDLAzbGnNkzdVAGLqsPo`）。`formal/lean/{lean-toolchain, KdlEditCore.lean, check.ts, README.md}`（35 定理・0 公理）、`cad-plan` の ASCII 全域・コメント/CRLF 往復テスト、`mise run formal:lean`・CI 統合を実装。

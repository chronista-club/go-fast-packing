# 48. 図面履歴ストア・PDF ジョブ寿命の Witness Type と Quint 状態機械モデル

> **Status**: Draft
> **Related**: [spec/16-cad-plan.md](../spec/16-cad-plan.md)、[design/16-cad-plan.md](16-cad-plan.md)、[design/03-pdf-execution.md](03-pdf-execution.md)、[design/47-case-store-witness-and-quint.md](47-case-store-witness-and-quint.md)、[formal/quint/README.md](../../formal/quint/README.md)、`mem_1ChoSX79q3oKZKYoHjiijX`、`mem_1CiCS8AHHSGmotuA6XpjKp`
> **対象**: `formal/quint/{plan_store_and_pdf_jobs.qnt, check.ts, README.md}`、`crates/cad/cad-plan/src/store.rs`、`crates/cad/cad-plan/tests/store_history.rs`、`crates/estimate/gfp-estimate/src/pdf_jobs.rs`

## 目的と設計方針

[design/47-case-store-witness-and-quint.md](47-case-store-witness-and-quint.md)（Step 1）に続く Step 2 として、従来コメントで守っていた以下の 2 領域の順序・寿命不変条件を **Rust 線形 Witness Type（証跡型）** と **Quint 状態機械モデル（`formal/quint/plan_store_and_pdf_jobs.qnt`）** の 2 層へ移す。オンディスク `.history/index.kdl`・`snapshots/*.gfp` 形式および MCP JSON 通信契約は一切変更しない。

1. **図面履歴ストア（`crates/cad/cad-plan/src/store.rs`）**: 編集クロージャ `f` の失敗時に孤立した baseline snapshot をディスクへ残さない順序不変条件、および排他ロック・`expected` 照合・検証済み履歴読取の前提強制。
2. **PDF 抽出ジョブ基盤（`crates/estimate/gfp-estimate/src/pdf_jobs.rs`）**: 応答 future のキャンセル／タイムアウト drop 後も、blocking スレッド上の子プロセス回収（`ManagedChild::drop`）と一時ファイル解放が完了するまで `OwnedSemaphorePermit` を保持し続ける寿命不変条件、および待機中に取消／期限切れとなったジョブの開始拒否。

## 1. Witness Type による強制と信頼境界

| 証跡型 | 所有モジュール | 強制する不変条件 |
|---|---|---|
| `LockedPlanWrite<'a>`（非公開） | `cad-plan::store` | `Paths::begin_write` が唯一の構築経路。排他ロック（`Paths::write_lock`）取得・現在文書読取・`check_expected` 照合・`Paths::read_verified_index` 全件検証を一体で通過した証跡のみを返し、`capture_current` / `append` / `write_index` / `publish` / `move_head` の入口を本型に限定する |
| `PreparedEdit<'a>`（非公開） | `cad-plan::store` | `LockedPlanWrite::apply_edit(self, f)` が編集クロージャ `f` の `Ok((next, change))` を得た後にのみ構築する線形証跡型。`PreparedEdit::commit` のみが `update_with_change` 経路から `capture_current` → `append` → `publish` を呼べるため、`f` 失敗時に孤立 baseline snapshot を書き込む経路を型で塞ぐ |
| `AcquiredSlot` / `PermittedOutput<T>`（非公開） | `gfp-estimate::pdf_jobs` | `PdfJobs::acquire_slot` が取得した `OwnedSemaphorePermit`・`deadline`・`cancelled` を束ね、`AcquiredSlot::spawn_blocking_work(self, work)` が `self` を消費して `permit` を `spawn_blocking` クロージャ先頭、続いて `work` をローカル束縛へ移譲する。開始前検査失敗・エラー・パニック巻き戻し時はローカル変数逆順 drop により `work`・`ManagedChild`・一時ファイルが `permit` より先に解放される。正常完了時は `PermittedOutput { value, _permit }` として `JoinHandle` へ返し、構造体フィールド宣言順 drop（`value` → `_permit`）によって応答 future がどのタイミングでキャンセル／タイムアウトしても未受領の戻り値資源（`NamedTempFile` 等）の解放完了後にのみ枠を返却する（呼出元が生存したまま受領した場合、`run_controlled` が `_permit` を解放し `value` の所有権を呼出元へ移譲する） |
| `JobControl`（`pub(crate)`・フィールド非公開） | `gfp-estimate::pdf_jobs` | `JobControl::new_checked` が唯一の構築経路であり、`AcquiredSlot::spawn_blocking_work` 内で `!cancelled && Instant::now() < deadline` 検査を通過した作業にだけ渡される。`pdf_worker::extract` / `pdf_worker::execute` は本型を必須入力とする |

## 2. Quint 状態機械モデル検査（`formal/quint/plan_store_and_pdf_jobs.qnt`）

- 5 つの設計規則フラグ（`ENFORCE_PLAN_LOCK_EXCLUSION`, `CAPTURE_BASELINE_AFTER_EDIT_OK`, `CHECK_PLAN_EXPECTED_VERSION`, `HOLD_PERMIT_UNTIL_WORKER_CLEANUP`, `RECHECK_DEADLINE_AND_CANCEL_BEFORE_WORK`）と、フラグを一切参照しない 5 つの純粋状態不変条件（`P1`〜`P3`, `J1`〜`J2`）＋ 2 件の到達性証跡（`reach_plan_undo_redo_witness`, `reach_pdf_cancel_reap_witness`）を定義。
- [formal/quint/check.ts](../../formal/quint/check.ts) に統合し、Step 1 の `case_store.qnt`（20 シナリオ）と合わせた **全 34 シナリオ** を `mise run formal`（`mise run ci-local`）および GitHub Actions `web` ジョブで常時検証する。

## やってはいけない

- `cad-plan/src/store.rs` で `LockedPlanWrite::apply_edit` の成功（`PreparedEdit`）を経ずに `update_with_change` から `capture_current` / `keep_snapshot` を呼ばない。
- `gfp-estimate/src/pdf_jobs.rs` で `OwnedSemaphorePermit` を async future 側に保持したまま `spawn_blocking` を起動したり、`JobControl` に検査抜きの公開コンストラクタを追加したりしない。
- 実コードのロック順序・snapshot 保存順・permit 移譲構造を変更した際に `formal/quint/plan_store_and_pdf_jobs.qnt` と [formal/quint/README.md](../../formal/quint/README.md) の対応表を更新せず放置しない。

## Status log

- 2026-12-20: Draft 作成（`mem_1CiCS8AHHSGmotuA6XpjKp`）。`formal/quint/plan_store_and_pdf_jobs.qnt`（14 シナリオ期待表、総計 34 シナリオ）、`cad-plan/src/store.rs` の `LockedPlanWrite` / `PreparedEdit`、`gfp-estimate/src/pdf_jobs.rs` の `AcquiredSlot` / `PermittedOutput` / `JobControl::new_checked` を実装。

# 47. 案件正本・版照合・台帳/原本検証の Witness Type と Quint 状態機械モデル

> **Status**: Draft
> **Related**: spec 23・25・27・29・36・37、[design/23-case-kdl.md](23-case-kdl.md)、[design/25-estimate-update-contract.md](25-estimate-update-contract.md)、[design/27-estimate-history-archive.md](27-estimate-history-archive.md)、[design/29-estimate-documents.md](29-estimate-documents.md)、[formal/quint/README.md](../../formal/quint/README.md)、`mem_1ChoSX79q3oKZKYoHjiijX`、`mem_1ChqbiAUcEmrget552kLcw`
> **対象**: `formal/quint/{case_store.qnt, check.ts, README.md}`、`crates/estimate/gfp-estimate-core/src/{update.rs, session/costing/guard.rs, session/review_version/guard.rs}`、`crates/integrations/gfp-case-store/src/{store.rs, store/references.rs, mutation.rs, history.rs}`、`crates/estimate/gfp-estimate/src/estimate_session/{store.rs, case_sources.rs, originals.rs}`

## 目的と設計方針

従来「1 行の日本語コメント」に依存していた排他ロック保持・現在値再読取・権限モード・単一台帳スナップショット比較・File Provider 二段検査の不変条件を、**コンパイル時 Witness Type（証跡型）** と **Quint 状態機械モデル検査（`formal/quint/`）** の 2 層へ移す。オンディスク KDL 形式および MCP JSON 通信契約は一切変更しない。

## 1. Witness Type によるコンパイル時強制

| 証跡型 | 所有モジュール | 強制する不変条件 |
|---|---|---|
| `ExclusiveLockGuard` / `ExclusiveCaseLock` | `gfp-estimate-core::update` / `gfp-case-store::store` | 共有読取ロック（`FileLock`）と排他書込ロック（`ExclusiveCaseLock`）を型で分離し、ワークスペースの本番コードでは `ExclusiveCaseLock` のみが排他証跡を発行できる（`compile_fail` doctest で検証） |
| `ExclusiveLockWitness<'lock>` | `gfp-estimate-core::update` | 排他ガードの借用寿命 `'lock` を束縛し、保存完了前にロックを解放すると借用検査でコンパイルエラーにする |
| `LockedCurrentVersion<'lock>` | `gfp-estimate-core::update` | `plan_update` の入口を生の `CurrentVersion` から `LockedCurrentVersion<'_>` に限定。読取専用の履歴鎖検査は `verify_history_chain` へ分離 |
| `LockedBefore<'lock>` / `LockedCase<'lock>` | `gfp-estimate-core::update` / `gfp-case-store::store` | 排他取得後に読み直した現在正本 `before` を `'lock` 寿命付きで包み、遷移ガード `transition` へ未ロックの古い写しを渡せないようにする |
| `CostingTarget<'a>` / `ReviewTarget<'a>` | `gfp-estimate-core::session::{costing, review_version}::guard` | 生の `Option<&str>` や `restore: bool` フラグを廃止し、`Ordinary` と専用操作（`Dedicated` / `AppendReview` / `AppendRestore`）を列挙型で明示 |
| `ValidatedCaseWrite<'lock>` | `gfp-case-store::store` | `validate`・遷移ガード・履歴鎖接続検証・KDL 往復デコード検証を通過した証跡型のみを `CaseFile::save_references` が受け付ける |
| `LoadedLedger` / `PinStatus` | `gfp-estimate::estimate_session::case_sources` | `PinStatus` のフィールドを非公開化し、単一 `sources.kdl` 読取を表す `LoadedLedger::pin_status(self, pin)` を唯一の構築経路にする |
| `PrecheckedPath` → `PostOpenCheckedFd` → `VerifiedOriginalFd` | `gfp-estimate::estimate_session::originals` | `open` 前 `symlink_metadata` 検査 → `open_read` 後 fd `metadata` 再検査 → SHA-256・読取後 `stamp` 不変確認の 3 段線形証跡を通過した fd のみから `OpenedOriginal` を構築する |

## 2. Quint 状態機械モデル検査（`formal/quint/`）

- `formal/quint/case_store.qnt`: 7 つの設計規則フラグ（`REREAD_UNDER_EXCLUSIVE_LOCK`, `ENFORCE_SETUP_BARRIER`, `CHECK_EXPECTED_AND_OP_ID`, `ENFORCE_MODE_PRIVILEGE_GUARD`, `PUBLISH_INDEX_LAST`, `SINGLE_SNAPSHOT_PIN_READ`, `RECHECK_FD_AFTER_OPEN`）と、フラグを一切参照しない 8 つの純粋状態不変条件を定義。
- `formal/quint/check.ts`: `@informalsystems/quint@0.33.1` 固定で `typecheck` と全 17 シナリオの `ok` / `ng`（`Invariant violated` + exit 1）期待表を検証する。`mise run formal`（`mise run ci-local` および GitHub Actions `web` ジョブに統合）で常時実行する。

## やってはいけない

- 本番クレートで `ExclusiveCaseLock` 以外の型（共有ロックやダミー構造体）に `ExclusiveLockGuard` を実装しない。
- `PinStatus` や `OpenedOriginal` に証跡ステップを迂回する公開コンストラクタ・`pub` フィールドを戻さない。
- Quint の不変条件（`inv_*`）の式中で `const` 設計フラグを参照したり、`check.ts` で実行時エラーやタイムアウトを `ng`（反例検出成功）として扱ったりしない。
- 実コードの分岐・ロック範囲・台帳ガードを変更した際に `formal/quint/case_store.qnt` と [formal/quint/README.md](../../formal/quint/README.md) の対応表を更新せず放置しない。

## Status log

- 2026-12-09: Draft 作成（`mem_1ChqbiAUcEmrget552kLcw`）。`formal/quint/` の先行モデル（17 シナリオ期待表）と、`gfp-estimate-core` / `gfp-case-store` / `gfp-estimate` の Witness Type 群および `compile_fail` doctest を実装。

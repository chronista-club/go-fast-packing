# 47. 案件正本・版照合・台帳/原本検証の Witness Type と Quint 状態機械モデル

> **Status**: Draft
> **Related**: spec 23・25・27・29・36・37、[design/23-case-kdl.md](23-case-kdl.md)、[design/25-estimate-update-contract.md](25-estimate-update-contract.md)、[design/27-estimate-history-archive.md](27-estimate-history-archive.md)、[design/29-estimate-documents.md](29-estimate-documents.md)、[formal/quint/README.md](../../formal/quint/README.md)、`mem_1ChoSX79q3oKZKYoHjiijX`、`mem_1ChqbiAUcEmrget552kLcw`
> **対象**: `formal/check_rust_witness.py`、`formal/quint/{case_store.qnt, check.ts, README.md}`、`crates/estimate/gfp-estimate-core/src/{update.rs, session/costing/guard.rs, session/review_version/guard.rs}`、`crates/estimate/gfp-estimate-core/tests/update_contract.rs`、`crates/integrations/gfp-case-store/src/{store.rs, store/references.rs, mutation.rs, history.rs}`、`crates/integrations/gfp-case-store/tests/{confirmations.rs, costing.rs, premises.rs, review_versions.rs, strategies.rs}`、`crates/estimate/gfp-estimate/src/estimate_session/{store.rs, case_sources.rs, originals.rs, mcp.rs}`、`apps/desktop/native/src/estimate_workspace.rs`、`scripts/health.py`、`scripts/release/tests/{test_health.py, test_check_rust_witness.py}`、`docs/{design,guide}/25-estimate-update-contract.md`

## 目的と設計方針

従来「1 行の日本語コメント」に依存していた排他ロック保持・現在値再読取・権限モード・単一台帳スナップショット比較・File Provider 二段検査の不変条件を、**コンパイル時 Witness Type（証跡型）＋ `rustdoc` 名前解決検査（`mise run formal:witness`）** と **Quint 状態機械モデル検査（`formal/quint/`）** の 2 層へ移す。オンディスク KDL 形式および MCP JSON 通信契約は一切変更しない。

## 1. Witness Type による強制と信頼境界

| 証跡型 | 所有モジュール | 強制する不変条件と検査機構 |
|---|---|---|
| `ExclusiveLockGuard` / `ExclusiveCaseLock`（非公開） | `gfp-estimate-core::update` / `gfp-case-store::store` | 共有読取ロック（`FileLock`）からの証跡偽造を拒否（`compile_fail` doctest で検証）。`ExclusiveCaseLock` は `store.rs` 非公開であり、`CaseFile::lock_and_read` で排他取得と現在値再読取・正規化正本パス記録を一体で実行する。クレート境界を跨ぐため trait 自体は型システムで封印しない `pub` であり、単一実装性は帯域外の `rustdoc` コンパイラ名前解決検査（`formal/check_rust_witness.py` / `mise run formal:witness`、`use ... as Alias`・マクロ・参照型を含め既定 feature と実行ホスト OS の `cfg` 下で全 `lib` / `bin` ターゲットを検査）で機械保証する。なおネイティブ GUI `gfp-app` は Linux CI 非対象（`AGENTS.md` §1）のため Linux GitHub Actions `check` ジョブでは `--exclude gfp-app` で残り 12 クレートを常時検査し、`gfp-app` を含む全 13 クレートは手元の macOS / Windows（`mise run formal:witness` / `mise run ci-local`）で検査する |
| `ExclusiveLockWitness<'lock>` | `gfp-estimate-core::update` | 排他ガードの借用寿命 `'lock`・正規化案件ルート・再読取スナップショット参照を一体で保持し、保存完了前にロックを解放すると借用検査でコンパイルエラーにする |
| `LockedCurrentVersion<'lock>` | `gfp-estimate-core::update` | 任意の `CurrentVersion` を包む公開コンストラクタを持たず、`from_locked_snapshot(witness, target)` で排他再読取スナップショットから直接 `(revision, head)` を導出する。`plan_update` の入口を本型に限定し、読取専用の鎖検査は `verify_history_chain` に分離 |
| `LockedBefore<'lock>` / `LockedCase<'lock>` | `gfp-estimate-core::update` / `gfp-case-store::store` | 任意の `Option<&Value>` を受けるコンストラクタを持たず、常に `ExclusiveLockGuard::locked_snapshot()`（ロック下再読取値）のみを参照して遷移ガード `transition` に渡す。さらに `Archive::{decide, prepare}` は `&LockedCase` の案件ルート一致・対象 `sessions.kdl` 正規化パス一致・既定ロック領域一致・`Kind::Sessions` 一致を検証し、`old` / `prior` を `locked` から直接抽出する（外部からの古い写し注入や同一案件内別ファイルのロック流用を拒否） |
| `CostingTarget<'a>` / `ReviewTarget<'a>` | `gfp-estimate-core::session::{costing, review_version}::guard` | 生の `Option<&str>` や `restore: bool` フラグを廃止し、`Ordinary` と専用操作（`Dedicated` / `AppendReview` / `AppendRestore`）を列挙型で明示する型安全な指定子（実際の権限境界自体は `gfp-case-store::mutation` の `pub(crate) Mode` が握り、外部クレートからの特権モード直接指定を防ぐ） |
| `ValidatedCaseWrite<'lock>` | `gfp-case-store::store` | `validate`・遷移ガード・履歴鎖接続検証・KDL 往復デコード検証を通過した証跡型のみを `CaseFile::save_references` が受け付ける |
| `LoadedLedger` / `PinStatus` | `gfp-estimate::estimate_session::case_sources` | `PinStatus` のフィールドを非公開化し、単一 `sources.kdl` 読取を表す `LoadedLedger::pin_status(self, pin)` を本番コード唯一の構築経路にする |
| `PrecheckedPath` → `PostOpenCheckedFd` → `VerifiedOriginalFd` | `gfp-estimate::estimate_session::originals` | `open` 前 `symlink_metadata` 検査 → `open_read` 後 fd `metadata` 再検査 → SHA-256・読取後 `stamp` 不変確認（同一 `(path, sha)` で 5 つ組 `Stamp` が前回検証時と一致する場合はキャッシュ短絡）の 3 段線形証跡を通過した fd のみから `OpenedOriginal` を構築する |

## 2. Quint 状態機械モデル検査（`formal/quint/`）

- `formal/quint/case_store.qnt`: 8 つの設計規則フラグ（`ENFORCE_LOCK_EXCLUSION`, `REREAD_UNDER_EXCLUSIVE_LOCK`, `ENFORCE_SETUP_BARRIER`, `CHECK_EXPECTED_AND_OP_ID`, `ENFORCE_MODE_PRIVILEGE_GUARD`, `PUBLISH_INDEX_LAST`, `SINGLE_SNAPSHOT_PIN_READ`, `RECHECK_FD_AFTER_OPEN`）と、フラグを一切参照しない 8 つの純粋状態不変条件を定義。`case_setup::prepare` の非ロック開始・`save_references` 直前のバリア再検査・`AlreadyApplied` 先行分岐・SHA 照合と独立した open 後 fd metadata 再検査を実コードに合わせてモデル化している。
- `formal/quint/check.ts`: `@informalsystems/quint@0.33.1` 固定・子プロセスタイムアウト付きで `typecheck` と全 20 シナリオ（安全不変条件 19 件 ＋ 深さ 3 到達性証跡 1 件）の `ok` / `ng`（明示的 `Invariant violated` + exit 1 のみ `ng` 判定）期待表を検証する。`mise run formal`（`mise run ci-local` および GitHub Actions `web` ジョブに統合）で常時実行する。

## やってはいけない

- 本番クレート（`lib` / `bin`）で `ExclusiveCaseLock` 以外の型に `ExclusiveLockGuard` を実装しない（`use ... as Alias` 経由を含め `mise run formal:witness` の `rustdoc` 検査で拒否される）。
- `LockedBefore`・`LockedCurrentVersion`・`Archive::prepare`・`PinStatus`・`OpenedOriginal` に任意の未検証値を注入できる公開コンストラクタや `pub` フィールドを足さない。
- Quint の不変条件（`inv_*`）の式中で `const` 設計フラグを参照したり、`check.ts` で実行時エラーやタイムアウトを `ng`（反例検出成功）として扱ったりしない。
- 実コードの分岐・ロック範囲・台帳ガードを変更した際に `formal/quint/case_store.qnt` と [formal/quint/README.md](../../formal/quint/README.md) の対応表を更新せず放置しない。

## Status log

- 2026-12-09: Draft 作成（`mem_1ChqbiAUcEmrget552kLcw`）。`formal/quint/` の先行モデル（20 シナリオ期待表）と、`gfp-estimate-core` / `gfp-case-store` / `gfp-estimate` の再読取・正本パス束縛 Witness Type 群・`compile_fail` doctest・`formal/check_rust_witness.py`（`rustdoc` 名前解決による単一実装検査）を実装。

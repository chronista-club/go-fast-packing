# Quint 状態機械モデル — 案件正本・履歴・資料台帳・原本検証 (`formal/quint/`)

案件正本（`gfp-case-store`）・積算版照合と遷移ガード（`gfp-estimate-core`）・資料台帳および原本 PDF 解決（`gfp-estimate`）における並行状態遷移・排他ロック・権限境界・TOCTOU 防御を Quint（`@informalsystems/quint@0.33.1` 固定）でモデル検査する。

## 1. 実行コマンドと合格条件

```sh
mise run formal:quint
# または直接:
bun formal/quint/check.ts
```

環境変数 `SEED`（既定 `0x5eedcafe`）・`SAMPLES`（既定 `1500`）・`STEPS`（既定 `36`）・`QUINT_JOBS`（既定 `4`）・`QUINT_TIMEOUT_MS`（既定 `60000` ms）で実行条件を上書きできる（非正整数の指定は即エラー終了）。

**合格条件**:
1. `quint typecheck formal/quint/case_store.qnt` がタイムアウトせず exit 0 で通過すること。
2. [check.ts](check.ts) の期待表 **全 20 シナリオ（10 モジュール構成・安全不変条件 19 件 ＋ 深さ 3 到達性証跡 1 件）** がすべて期待値（`ok` または `ng`）と一致すること。
   - `ok` 期待: `quint run` がタイムアウトせず `[ok]` かつ exit 0 で完了すること。
   - `ng` 期待: `quint run` が exit 1 かつ明示的な `Invariant violated` を出力すること（構文エラー・型エラー・実行時クラッシュ・`QUINT_TIMEOUT_MS` 超過のプロセス強制終了は `error` として即 FAIL 扱い）。
   - 不変条件（`inv_*`）はすべて状態変数のみから計算し、設計規則の `const` フラグを一切参照しない。

## 2. 実装との対応表

| 実コード (`path::symbol`) | モデル要素 ([case_store.qnt](case_store.qnt)) | 検証不変条件 | 規則を外した比較モード (`ng` 検証) |
|---|---|---|---|
| `crates/integrations/gfp-case-store/src/store.rs` — `CaseFile::read`, `CaseFile::try_read_lock`, `CaseFile::lock`, `CaseFile::lock_and_read` | `ENFORCE_LOCK_EXCLUSION`, `acquireSharedRead` / `releaseSharedRead` / `beginExclusiveTx` | `inv_lock_mutual_exclusion` (`I1`) | `noLockExclusion` (`ng`) |
| `crates/integrations/gfp-case-store/src/store.rs` — `ExclusiveCaseLock`, `LockedCase`, `CaseFile::transaction_mode`<br>`crates/estimate/gfp-estimate-core/src/update.rs` — `ExclusiveLockGuard`, `ExclusiveLockWitness`, `LockedCurrentVersion::from_locked_snapshot`, `plan_update`<br>`crates/integrations/gfp-case-store/src/history.rs` — `Archive::decide`, `Archive::prepare`<br>`crates/estimate/gfp-estimate/src/estimate_session/store.rs` — `EstimateSessionStore::with_write` | `REREAD_UNDER_EXCLUSIVE_LOCK`, `cacheUnlockedRead`, `beginExclusiveTx` | `inv_no_lost_update_or_broken_chain` (`I3`) | `noRereadUnderLock` (`ng`) |
| `apps/desktop/native/src/case_setup.rs` — `prepare` (`.setup-pending` 作成・解除)<br>`crates/integrations/gfp-case-store/src/store.rs` — `CaseFile::read_unlocked` (`.setup-pending` / `.kdl-migration` 検査)<br>`crates/integrations/gfp-case-store/src/store/references.rs` — `CaseFile::save_references`（`atomic` 書換直前の `read_unlocked` 再検査） | `ENFORCE_SETUP_BARRIER`, `beginCaseSetup` / `finishCaseSetup`（非ロック開始）, `acquireSharedRead` / `beginExclusiveTx` / `commitExclusiveTx`（直前再検査） | `inv_no_io_during_setup_barrier` (`I4`) | `noSetupBarrier` (`ng`) |
| `crates/estimate/gfp-estimate-core/src/update.rs` — `plan_update` (`expected` 版照合・`operation_id` 冪等再送・別内容流用拒否)<br>`crates/integrations/gfp-case-store/src/mutation.rs` — `execute_inner`（`Decision::AlreadyApplied` 先行分岐） | `CHECK_EXPECTED_AND_OP_ID`, `commitExclusiveTx`（`isAlreadyApplied` を遷移ガードより先に判定） | `inv_operation_idempotency_and_conflict` (`I5`) | `noExpectedAndOpIdCheck` (`ng`) |
| `crates/integrations/gfp-case-store/src/mutation.rs` — `Mode` (`Ordinary` / `Costing` / `Review` / `Restore`)<br>`crates/integrations/gfp-case-store/src/store.rs` — `CaseFile::save_with_hook`<br>`crates/estimate/gfp-estimate-core/src/update.rs` — `LockedBefore`<br>`crates/estimate/gfp-estimate-core/src/session/costing/guard.rs` — `CostingTarget`, `transition`<br>`crates/estimate/gfp-estimate-core/src/session/review_version/guard.rs` — `ReviewTarget`, `transition` | `ENFORCE_MODE_PRIVILEGE_GUARD`, `modeTransitionAllowed`, `commitExclusiveTx` | `inv_protected_ledger_privilege` (`I6`) | `noModePrivilegeGuard` (`ng`) |
| `crates/integrations/gfp-case-store/src/store/references.rs` — `CaseFile::save_references`（parts 先行公開 → 検証 → 最終 `atomic` 索引書換）<br>`crates/integrations/gfp-case-store/src/history.rs` — `Archive::prepare_with_request` | `PUBLISH_INDEX_LAST`, `beginExclusiveTx` / `abortExclusiveTx` / `commitExclusiveTx` | `inv_index_points_to_committed_state` (`I2`) | `noPublishIndexLast` (`ng`) |
| `crates/estimate/gfp-estimate/src/estimate_session/case_sources.rs` — `LoadedLedger`, `PinStatus`, `CaseSources::pin_status` | `SINGLE_SNAPSHOT_PIN_READ`, `rescanSources`, `checkPinAtomic`, `beginSplitPinRead` / `finishSplitPinRead` | `inv_pin_status_consistent_snapshot` (`I7`) | `noSingleLedgerPinRead` (`ng`) |
| `crates/estimate/gfp-estimate/src/estimate_session/originals.rs` — `PrecheckedPath`, `PostOpenCheckedFd`, `VerifiedOriginalFd`, `OpenedOriginal`, `probe`, `resolve_original` | `RECHECK_FD_AFTER_OPEN`（`hash_original` のサイズ上限と SHA 一致検査は維持したまま open 後 fd の `dataless` 再検査のみ切替）, `mutateDiskOriginal`, `beginOriginalProbe` / `finishOriginalProbe` | `inv_opened_original_fd_verified` (`I8`) | `noPostOpenRecheck` (`ng`) |
| 上記 8 規則すべて ＋ 到達性証跡 | `caseStoreCurrent` / `caseStoreNaive` | `inv_all_safety` / `reach_depth_3_witness` | `caseStoreCurrent` (`inv_all_safety = ok`, `reach_depth_3_witness = ng`) / `caseStoreNaive` (`inv_all_safety = ng`) |

## 3. 保証の範囲と信頼境界（Trust Boundary）

### モデルが検証するもの
- 共有読取ロックと排他書込ロックの相互排他・排他取得後の現在値再読取・`.setup-pending` バリア（読取開始時および `save_references` の `atomic` 書換直前の再検査）・`expected(revision, head)` 楽観ロック・`operation_id` 冪等再送・`Mode` 権限境界・索引の最終公開順序の組み合わせにより、並行アクター（`gui` / `mcp`）および非同期の `case_setup::prepare` との間で更新消失・履歴鎖切断・未コミット露出・準備中の未完了状態に対する通常読取および正本索引公開（コミット）・権限越境が起きないこと。
- `sources.kdl` の単一読取スナップショット（`LoadedLedger`）からの `pin` / `latest` 導出により、並行再スキャンを跨いだ矛盾判定（`pin == latest` なのに未発見と報告する異常）が起きないこと。
- File Provider 上の原本 PDF に対する `open` 前後の二段検査により、`symlink_metadata` と `open_read` の TOCTOU 窓でクラウド未ダウンロード（`dataless`）退避が起きても、SHA・サイズ一致の有無にかかわらず未検証 fd が `OpenedOriginal` として返らないこと。

### モデルが捨象しているもの（信頼境界の前提）
- **OS / ファイルシステムの原子性と未参照候補ファイル**: ローカル FS 上の `flock`（`std::fs::File::lock` / `try_lock_shared`）および同一ディレクトリ内 `renameat`（`boundary::atomic_write`）が OS 契約どおり排他・原子的に振る舞うことを前提とする（`flock` 非対応のネットワーク共有 FS 等は対象外）。`save_references` の最終 `read_unlocked()` 再検査より先に出力される内容アドレス指定の不変候補ファイル（`Archive::prepare` の snapshot/entry や `.parts` の `publish_new`）は、中断時には正本索引が切り替わらず未参照のまま残るため正本状態を汚染しない。また `case_setup::prepare` が最終 `read_unlocked()` と `atomic()` の極小命令窓に割り込む OS レベルの並走は、`case_setup` が未登録/準備前案件の入口でのみ呼ばれる運用前提に委ねている。
- **管理用の全量保存入口と代表積算案の抽象化**: `CaseFile::save` / `save_with_hook` は `plan_update`（`expected` / `operation_id` 照合、`I3`・`I5`）を介さない全量保存入口であり、金額モデル（`costing`）も確認版・復元記録（`review_versions` / `restorations`）も持たない通常案に対する履歴鎖連続性（`I3`・`I5`）は本入口の保証対象外である。一方、排他ロック下再読取スナップショットからの `LockedBefore` による `Mode::Ordinary` 遷移ガード（`I6`）は全案に適用され、`costing` または確認版・復元記録を持つ管理対象案については `CaseFile::validate_costing_history` および `Archive::preserves_history` により採用済み履歴鎖の切断・削除が拒否される。また複数積算案マップ（`sessions` / `history` の複数キー）や案削除（`deleted: true`）は、単一の代表積算案（Representative Session）上の状態遷移へ抽象化している。
- **原本検証キャッシュの `Stamp` 識別性**: `originals.rs` の `verify_content_and_stamp` は `(source_path, sha256)` に対して `(len, mtime_ns, ctime_ns, ino, dev)` の 5 つ組 `Stamp` が前回検証時と完全一致する場合に SHA-256 再計算と読取後 `stamp` 再比較を短絡する。モデルでは常に `hashAndSizeOk` 判定として抽象化しており、同一 `ino`/`dev`/`ctime_ns`/`mtime_ns`/`len` を保ったままバイト列が書き換わらないことを OS ファイルシステムの信頼前提とする。
- **暗号学的ハッシュとシリアライザ**: SHA-256 の衝突耐性、および KDL エンコーダ/デコーダ（`club-kdl` / `gfp-case-format`）のバイトレベル構文解析は整数 ID・抽象値に捨象している（KDL バイト編集の無損失性は Step 3 の Lean 4 構造モデルで別途扱う）。
- **有限状態空間の探索範囲**: アクター数（2）・操作 ID 候補（5 種 = 履歴深さ上限 5 コミット）・スナップショット世代（最大 4）の有界モデル上でのランダムシミュレーション検査（既定 1500 サンプル × 36 ステップ、`reach_depth_3_witness` で深さ 3 以上の履歴鎖への実到達を毎回確認）であり、無制限ステップに対する網羅証明や `unsafe` / ABI / メモリ安全性の証明ではない。

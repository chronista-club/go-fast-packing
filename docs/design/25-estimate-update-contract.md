# 25. 積算案の更新判定と操作再送

> **Status**: Draft
> **Related**: spec 25、guide 25、design 22・23、設計記録、設計記録
> **対象**: `crates/estimate/gfp-estimate-core/src/update.rs`、`crates/estimate/gfp-estimate-core/tests/update_contract.rs`

`gfp-estimate-core::update::plan_update`は更新の準備または採用済みの照合結果を返す純関数。
ファイル・UI・通信を持たず、既存の`EstimateSession`や保存schemaへ新しい項目を足さない。
判定メタデータの契約版1は、sessionsのschema版とは別。

## 入出力

| 型 | 役割 |
|---|---|
| `Target` | 案件IDと積算案ID。会話ID・STEP・タスクIDとは別 |
| `Version` | revisionと履歴先頭ID。旧案は明示的な`head: null` |
| `CurrentVersion` | 対象と現在版のデータ表現（読取専用の鎖検査 `verify_history_chain` で使用） |
| `ExclusiveLockWitness<'lock>` / `LockedCurrentVersion<'lock>` | 保存完了まで保持する排他ガードの寿命 `'lock` に束縛された現在版証跡（`plan_update` の必須入力） |
| `UpdateRequest` | 対象、期待版、操作ID、`Intent`を束ねた要求 |
| `Intent` | 操作種別、理由、構造化した入力。業務ルールは接続側で検証する |
| `HistoryEntry` | 履歴ID、要求全体、結果版、契約版。履歴本体の判定メタデータ |
| `Decision` | `Prepare`または`AlreadyApplied`。保存成功を表す型ではない |

操作IDと新しい履歴IDは呼出元がUUID v7で作り、関数内では生成しない。
対象ID・操作種別・理由は空を拒否し、操作内容はobjectに限る。nil UUID、revision 0、revisionの桁あふれを拒否する。
制御型は未知フィールドを拒否する。`head`は省略を拒否し、nullだけを旧案の明示値として受け付ける。
操作内容の意味・対象範囲・単位などは、後続の業務処理が扱う。

## 判定

1. 要求と現在版の対象・形を検査する。
2. 現在の`head`から、`HistoryEntry.request.expected.head`を辿る。
   各レコードのID・対象・結果版がカーソルと一致し、revisionが一つずつ増加していることを検査する。
   同じ履歴IDの再訪と、同じ操作IDが複数回採用された鎖は不正とする。
3. 鎖全体の検証後、同じ操作IDがあれば要求全体を比較する。
   一致すれば、その操作が採用された版と現在版を返す。内容・理由・期待版等が異なれば`OperationReused`。
4. 未採用なら、要求の期待版が現在版と完全一致することを検査する。
5. revisionをchecked_addで増やし、指定された履歴IDと要求から`Prepare`を作る。
   既存の同じ履歴IDが別内容なら拒否する。同じ未採用候補は再利用できるが、適用済みとは返さない。

map全体の走査や更新日時による選択は行わない。別案や未参照の候補は判定対象外。
履歴の欠落を「未適用」へ読み替えず、欠けたIDを返して止める。
旧案の履歴導入前の状態は推測せず、最初の要求が示すrevisionで鎖が終わる。
履歴を復元する操作も、新しい操作ID・現在版への期待値で新しい変更として記録する。

## 保存処理へ接続する条件（後続）

このモジュールの判定だけで、安全に保存できるとは扱わない。

- 全変更入口を共有する排他を取得してから現在版を再読する。ロック取得失敗時は書かない。
  判定から公開まで排他を保持する。現行`EstimateSessionStore`と`CaseFile`の別々のlockを、
  新しい入口だけが片方を取れば十分と解釈しない。
- 履歴本体には更新後snapshotと前版への参照を持つ。旧案の初回更新では基準snapshotも保全する。
  このメタデータはsnapshot本体のhashや業務内容の正しさを検証しない。
- 採用PDF・成果物・履歴を完成させてから現在データを最後に切り替える。
  履歴の列挙結果から現在版を再構成しない。未参照候補の自動採用・自動削除は行わない。
- 公開前に資料・snapshot・履歴の内容hashと接続を検証する。欠落・内容不一致は明示的に拒否する。
  メタデータの同一性だけを根拠に、未採用ファイルのバイト列を信頼しない。
- 応答喪失時は現在版とその履歴を読み直す。`AlreadyApplied.applied`へ復元せず、`current`を表示する。
- 新しい永続化項目の導入時にはsessionsのschemaを上げ、旧writerの書戻しを拒否する。
  明細・資料・単価を変更する既存入口も、履歴と依存成果の見直しを通すまでv2編集を有効にしない。
- 実I/Oの中断試験で、ロック不成立、履歴公開前後、現在状態切替前後、応答喪失、hash不一致を確認する。
  fsyncと置換の保証はOSごとに確認し、ローカルの排他を複数PC・Box同期の排他と見なさない。

## やってはいけない

- `Prepare`を受け取った時点で保存済み表示に進めない。
- 制御項目の欠損をserdeの既定値で埋めない。特に`Option<Uuid>`の欠損は、注記なしだとnullと同じになる。
- 操作IDだけを照合して、別内容の再送を成功にしない。期待版も含めた元の要求を保つ。
- メタデータ契約をそのまま実保存形式として公開し、snapshot・参照整合・既存更新経路の移行を飛ばさない。

## Status log

- 2026-10-31: B2-1の更新判定と決定論的な失敗状態の試験を追加。制御型の`head`欠損を拒否。
  sessions v6、実案件、アプリの保存入口は変更していない。
- 2026-11-05: design 28の確認事項更新を、採用済み履歴鎖・期待版・操作ID照合へ接続。既存writerの履歴を含めて再送を判定する。条件採用や依存再計算は未接続。
- 2026-12-09: `plan_update` の入力を `LockedCurrentVersion<'lock>` 証跡型へ昇格し、読取専用の履歴鎖検査を `verify_history_chain` に分離（[design/47-case-store-witness-and-quint.md](47-case-store-witness-and-quint.md)）。

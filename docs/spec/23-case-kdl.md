# 23. 案件正本とアプリ管理情報をKDLへ揃える

> **Status**: Draft — 実装。実案件への変換・アプリ差替えは別操作
> **Related**: spec/design 22、design/guide 23、設計記録

## 目的と対象

案件の編集・計算の正本を、人も道具も構造として読めるKDLへ揃える。
自分たちの基盤である `club-kdl` を使い、表現が不足するときは基盤の拡張を検討する。

| 対象 | 旧形式 | 新規・切替後の正本 |
|---|---|---|
| 積算 | `GFP/estimate/sessions.json` | `GFP/estimate/sessions.kdl` |
| 資料台帳 | `GFP/sources.json` | `GFP/sources.kdl` |
| 案件モデル | `GFP/project.json` | `GFP/project.kdl` |
| Box受領記録 | `GFP/box-source.json` | `GFP/box-source.kdl` |
| 案件タスク | `GFP/tasks.json` | `GFP/tasks.kdl` |
| アプリの Agent・テーマの設定 | `<app-support>/settings.json` | `<app-support>/settings.kdl` |
| 案件ごとの会話・表示設定 | `<app-support>/projects/<id>/echoes.json` | `<app-support>/projects/<id>/echoes.kdl` |

`plan.gfp` は維持する。通信JSON、外部ツールの設定形式、会話の追記ログ、`deliveries.jsonl` は対象外。
案件未紐付け時のLibrary内Projectも同じ保存規則を使う。

## 要件

- 人と道具が構造として読めるKDLを正本とし、JSON文字列で包まない。
- ID、schema版、整数、実数、null、空object/array、配列順序、資料参照を保持する。
- 通常読込の旧JSON対応と移行CLIは廃止する。開く際の明示変換は[spec 30](30-sidebar-drive-setup.md)で定義する。既存バックアップは保持する。
- 新規保存はKDLだけを作り、旧JSONや移行記録を作らない。
- KDLが壊れた場合や、旧データだけ残りKDLが無い場合は停止する。空保存や自動復旧は行わない。
- 未完了の旧切替状態は自動採用しない。既存KDLのバックアップは通常I/Oから切り離す。
- 積算の排他、原子的保存、revision、案別参照の検証を維持する。
- 読取時の派生flag更新はメモリ上だけで行う。

## 到達点

積算MCP、資料台帳、案件モデル、工程・積算画面が同じ正本を読める。
実案件の適用とWindowsでのファイル操作は、それぞれ別の実環境確認として扱う。

Box案件の登録判定はモデルの読取・保存結果と保存先を使う。
MCPにはKDLの保存先を渡す。旧JSON専用の実行ファイルとの併用はサポート対象外。

2026-11-04: 旧JSON対応・移行導線の廃止とバックアップ保持をユーザーが指定。

2026-11-06: 初期化・変換を含めた案件導線の追加をユーザーが指定。明示操作の範囲をspec 30へ分離。

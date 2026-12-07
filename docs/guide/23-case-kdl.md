# 23. KDL正本を使う

案件・アプリ管理情報の通常読込・保存はKDL専用。旧JSON読込と変換CLIは廃止した。
旧形式の案件を開く際の明示変換は[guide 30](30-sidebar-drive-setup.md)を参照。
既存のバックアップは保持する。アプリはバックアップを読込・更新せず、正本の代わりに使わない。

## 保存場所

- 案件情報: `<案件>/GFP/project.kdl`
- 資料台帳: `<案件>/GFP/sources.kdl`
- 積算: `<案件>/GFP/estimate/sessions.kdl` と `sessions.parts/`
- タスク・Box受領記録: `<案件>/GFP/tasks.kdl`、`box-source.kdl`
- Agent・テーマの設定: `<app-support>/settings.kdl`
- 会話・表示設定: `<app-support>/projects/<id>/echoes.kdl`

新規保存はKDLだけを作る。以前の `*.json/legacy.json`、`initial.kdl`、`migration.kdl` は
復旧用の控えとして保持するが、通常の読込・保存では参照しない。
通信JSON、外部ツール設定、会話の追記ログ、`deliveries.jsonl` は別の用途なので維持する。

## 正本が読めない場合

KDLが破損・欠落している場合は、バックアップや空データで自動的に埋めない。
特に旧データだけ残る場所は新規案件として初期化せず、エラーにする。
未完了の旧切替ディレクトリがある場合も停止する。

案件フォルダ全体とエラーを保持して、復旧対象を確認する。
以前の移行コマンドは現在のアプリでは実行できない。
GFPアプリと同梱の積算MCPを同じ版で使う。旧JSON専用アプリでの編集はサポートしない。

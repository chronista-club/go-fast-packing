# 09. プロジェクトを入口にするツール作業

> **Status**: Draft
> **Related**: spec 09、design 07-box-collections、設計記録
> **対象**: `crates/gfp-app/src/workflow.rs`, `app/case_view.rs`, `web-bundle/src/workflow.ts`, `components/ProjectWorkflow.tsx`, `phases.ts`

## 構成

Box 案件を開く既存処理を使い、同じ Project ID のホームから CadTool と EstimateTool を選ぶ。
画面状態が未記録なら案件ホーム。既存の資料・抽出・積算・精緻化・納品画面と、保存済みの画面状態は保持する。
CadTool は図面タスク、資料プレビュー、Agent への依頼の作業場。形状エディタはこの段階では含まない。
EstimateTool も同じタスク台帳を使い、既存の積算明細画面へ接続する。

## データと保存

`<案件>/GFP/tasks.kdl` に version=1 / revision / tasks を保存する。
タスクは UUID v7、tool(cad/estimate)、title、instructions、status(todo/doing/done)、
source(file/page/snapshot_id/sha256)、origin_task_id、作成・更新日時を持つ。
図面から積算への引継ぎは新しい estimate タスクに source と origin_task_id を保存する。
プロジェクト型と積算セッションは複製しない。

IPC は `pane/workflow`（project_id / request_id / action）。load と save を受け、
`gfp:workflow` に data または error を返す。native が ProjectStore から案件パスを解決する。
保存は版の比較、同じ案件のファイルロック、tempfile + rename を通す。
未知版・破損・不正入力・消えた案件・競合は上書きしない。状態変更はユーザーが明示する。
UI は案件別に読込結果と入力を持ち、要求 ID が違う応答を無視する。保存完了までは下書きを保つ。

Box の `GFP/box-source.kdl` があればホームに取得元と受領日を表示する。
保存先は実際のローカル GFP ディレクトリ。Box 書き戻し・更新同期は未対応と表示する。
Box 上の GFP フォルダ共有は後続で同期設計が必要（既存受領処理は Box 上 GFP を除外する）。

## やってはいけない

- ツールを変えるたびにプロジェクトや積算セッションを新規作成しない。
- 読込失敗を空の台帳に変換して保存しない。保存成功前に入力を消さない。
- 頼むボタンで自動送信・自動完了・権限変更をしない。
- CadTool の名前だけで幾何編集や CAD MCP 接続済みを示唆しない。
- ローカル保存を Box 同期済みと表示しない。

## Status log

- 2026-10-06: サイドバーの案件作成フォームを初期状態では閉じ、右上の「＋」で開閉する。名前の下書きと選択フォルダは開閉で保持し、Box 一覧は常時表示する。

- 2026-10-04: Box 受領導線を取り込み、案件ホームとツール別タスクの実装を開始。

- 2026-10-04: 台帳の原子的保存、版比較・ファイルロック、下書き保持、積算への引継ぎを実装。標準 check と WKWebView 疑似 IPC の操作テストを通過。実 Box 案件での利用者検収は未実施。使い方は [guide 09](../guide/09-project-tools.md)。

- 2026-10-04: 表示名を CHAT（説明・読み上げ名: エージェントとのチャット）へ統一。依頼ボタンは「チャットに依頼文を入れる」。保存形式・IPC の識別子は互換性のため維持。

- 2026-11-15: 読み上げ名を「Agent とのチャット」、説明を「Agent とのチャットを畳む」「Agent とのチャットを開く」に改めた（語彙の裁定、`CLAUDE.md` の「語彙」）。表示名 CHAT と、依頼ボタン「チャットに依頼文を入れる」の名前は変えていない。
  あわせて guide 09 の古い引用を直した（無くなったボタン「積算明細を開く」を外し、「EstimateTool に引き継ぐ」を今の名前「積算に引き継ぐ」にした）。

旧JSONの読取・変換は廃止し、バックアップは保持する。KDLの保存規則は [guide 23](../guide/23-case-kdl.md) を参照。

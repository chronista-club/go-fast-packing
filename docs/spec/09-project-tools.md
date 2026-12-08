# 09. Box 案件から図面・積算作業へ

> **Status**: Retired — 独立 `CadTool` / `EstimateTool` 画面と旧 Box 受領コピー導線は [spec 22](22-package-workspace.md)・[spec 24](24-estimate-workspace.md)・[spec 30](30-sidebar-drive-setup.md)・[spec 39](39-cad-workspace.md)（6 STEP 内折りたたみタスクと Box Drive 直接参照）へ移行。`<案件>/GFP/tasks.kdl` の保存契約は [design 09](../design/09-project-tools.md) で維持
> **Related**: [design 09](../design/09-project-tools.md)、[spec 22](22-package-workspace.md)、[spec 30](30-sidebar-drive-setup.md)、[spec 39](39-cad-workspace.md)

GFP 起動後、既存 Box 案件フォルダをプロジェクトとして開き、案件内の GFP を作業の入口にする。
同じ案件・資料を引き継いで CadTool の図面タスクと EstimateTool の積算タスクを進める。

- ホームに案件名・資料・GFP の保存先・利用できるツールを表示する。
- タスクに作業内容、参照資料、未着手/進行中/完了を記録し、再起動後も再開できる。
- 図面タスクから積算タスクへ参照資料と元タスクを引き継ぐ。
- 既存の積算・資料・会話を維持し、案件切替でデータを混ぜない。
- 保存失敗を明示し、下書きを保持する。

この段階の対象は作業フロー。形状編集、自動数量連携、Box への書き戻し・双方向同期は後続。
Box 受領案件はローカル保存であることを表示する。

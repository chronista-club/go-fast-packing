# docs/ 索引

Go Fast Packing (GFP) の仕様（`spec/`）・設計（`design/`）・操作ガイド（`guide/`）・設計記録の索引です。

## 全体・アーキテクチャ

| 文書 | 状態 | 内容 |
|---|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | 現役 | 現行のローカルファースト構成・状態と責務の分離・設計原則 |
| [LOCAL-FIRST.md](LOCAL-FIRST.md) | 現役 | ローカル stdio MCP・案件フォルダ保存・版ガードの設計仕様 |
| [MCP-SETUP.md](MCP-SETUP.md) | 現役 | `gfp-estimate` / `gfp-plan` / `gfp-law` ローカル MCP 接続ガイド |
| [GFP-BLUEPRINT.md](GFP-BLUEPRINT.md) | 現役 | GFP Blueprint 仕様（Schema / Format / Model、`.gfp` bundle） |
| [DESIGN-SPEC-MAPPING.md](DESIGN-SPEC-MAPPING.md) | 現役 | `design-spec.kdl` ↔ `cad-core` 突合表（`gfp-program`） |
| [spec/22-package-workspace.md](spec/22-package-workspace.md) / [design/22-package-workspace.md](design/22-package-workspace.md) | 現役 | 案件共有ワークスペース・コード配置・正本 KDL 移行方針 |
| [spec/23-case-kdl.md](spec/23-case-kdl.md) / [design/23-case-kdl.md](design/23-case-kdl.md) / [guide/23-case-kdl.md](guide/23-case-kdl.md) | 現役 | 案件正本 KDL 保存契約とバックアップ保全 |
| [spec/38-package-access.md](spec/38-package-access.md) / [design/38-package-access.md](design/38-package-access.md) | 現役 | 共通 4 機能と専門 6 パッケージの画面区分 |

## 建築 CAD・GPU 描画・法令 MCP

| 文書 | 状態 | 内容 |
|---|---|---|
| [spec/16-cad-plan.md](spec/16-cad-plan.md) / [design/16-cad-plan.md](design/16-cad-plan.md) / [guide/16-cad-plan.md](guide/16-cad-plan.md) | 現役 | 建築 CAD 正本 `plan.gfp`・平面/アクソメ/展開図・清書 PDF・`gfp-plan` MCP |
| [spec/39-cad-workspace.md](spec/39-cad-workspace.md) / [design/39-cad-workspace.md](design/39-cad-workspace.md) / [guide/39-cad-workspace.md](guide/39-cad-workspace.md) | 現役 | CAD パッケージ作業場（6 STEP・直接編集・手書き下図） |
| [spec/41-cad-render.md](spec/41-cad-render.md) / [design/41-cad-render.md](design/41-cad-render.md) | 現役 | `cad-render` による平面図表示リストの wgpu 描画 |
| [spec/42-plan-gpu-viewer.md](spec/42-plan-gpu-viewer.md) / [design/42-plan-gpu-viewer.md](design/42-plan-gpu-viewer.md) | 現役 | デスクトップ `gfp-app` での GPU 平面図表示域 |
| [spec/45-law-pageindex-mcp.md](spec/45-law-pageindex-mcp.md) / [design/45-law-pageindex-mcp.md](design/45-law-pageindex-mcp.md) | 現役 | 日本法令コーパスの PageIndex 型階層ツリー探索エンジン（`gfp-law` MCP） |

## 積算・案件資料・デスクトップシェル

| 文書 | 状態 | 内容 |
|---|---|---|
| [design/01-estimate-foundation.md](design/01-estimate-foundation.md) | 現役 | `gfp-estimate-core` と保存・MCP・表示層の責務境界 |
| [design/03-pdf-execution.md](design/03-pdf-execution.md) | 現役 | Poppler / PDF 抽出ジョブの期限・同時実行・プロセス監視 |
| [design/26-session-kdl-references.md](design/26-session-kdl-references.md) | 現役 | 積算セッション KDL の案別分割と参照解決 |
| [design/27-estimate-history-archive.md](design/27-estimate-history-archive.md) | 現役 | 積算履歴アーカイブと採用 PDF の保全 |
| [design/28-estimate-confirmations.md](design/28-estimate-confirmations.md) | 現役 | 確認事項・回答の版照合と採用履歴 |
| [PROJECT-LAYOUT.md](PROJECT-LAYOUT.md) | 現役 | 案件フォルダ構造（`<案件>/GFP/`）とアプリサポート領域 |
| [PROJECT-SOURCES.md](PROJECT-SOURCES.md) | 現役 | 資料台帳・受領スナップショット・差分検出モデル |
| [APP-UX-VISION.md](APP-UX-VISION.md) | 現役 | デスクトップ UX 設計原理 |
| [PANE-MECHANISM.md](PANE-MECHANISM.md) | 現役 | 工程 = 画面の遷移・保持仕様 |
| [design/11-shared-agent-chat.md](design/11-shared-agent-chat.md) | 現役 | `vendor/agent-chat` 共有チャット契約と `gfp-app` の統合境界 |
| [design/13-desktop-release.md](design/13-desktop-release.md) / [guide/desktop-release.md](guide/desktop-release.md) | 現役 | macOS / Windows 配布パッケージの組立・署名・スモーク検証手順 |

## Echoes（内蔵 Agent セッション基盤・設計記録）

| 文書 | 系列 | 内容 |
|---|---|---|
| [DESKTOP-APP.md](DESKTOP-APP.md) | 記録 | デスクトップ移行時の初期設計と実測記録 |
| [ECHOES-SESSIONS.md](ECHOES-SESSIONS.md) | D4 | セッション永続化・LanePool / LRU 常駐 |
| [ECHOES-CHATVIEW.md](ECHOES-CHATVIEW.md) | D5a | ChatView（思考折りたたみ・ツール表示・ゲージ） |
| [ECHOES-ENGINES.md](ECHOES-ENGINES.md) | E1 | 複数 Agent CLI エンジン対応 |
| [ECHOES-PROJECTS.md](ECHOES-PROJECTS.md) | P1 | ProjectId (UUID v7) 主キー管理 |
| [ECHOES-PERMISSION.md](ECHOES-PERMISSION.md) | C3 | ツール実行の承認カード仕様 |
| [design/07-codex-interactions.md](design/07-codex-interactions.md) / [design/08-codex-permissions.md](design/08-codex-permissions.md) | Codex | Codex app-server の承認・質問応答と会話別権限切替 |

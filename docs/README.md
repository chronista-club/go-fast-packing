# docs/ 索引

Go Fast Packing (GFP) のアーキテクチャ・仕様（`spec/`）・設計（`design/`）・操作ガイド（`guide/`）の索引です。

## 全体・アーキテクチャ・保存基盤

| 文書 | 内容 |
|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | ローカルファースト構成・状態と責務の分離・2 層保存構造（`<案件>/GFP/` vs マシン領域）・設計原則 |
| [MCP-SETUP.md](MCP-SETUP.md) | `gfp-estimate` / `gfp-plan` / `gfp-law` ローカル stdio MCP 接続ガイド・主要環境変数 |
| [GFP-BLUEPRINT.md](GFP-BLUEPRINT.md) | `cad-core` ドメインモデル（Schema / Format / Model）および `.gfp` bundle 仕様 |
| [design/14-kdl-serialization.md](design/14-kdl-serialization.md) | Blueprint と案件正本の `club-kdl` 依存・シリアライズ方針 |
| [spec/22-package-workspace.md](spec/22-package-workspace.md) / [design/22-package-workspace.md](design/22-package-workspace.md) | 共通 4 機能・専門 6 パッケージの画面構成・共通「成果品・納品」画面・コード配置・Portal 分離 |
| [spec/23-case-kdl.md](spec/23-case-kdl.md) / [design/23-case-kdl.md](design/23-case-kdl.md) / [guide/23-case-kdl.md](guide/23-case-kdl.md) | 案件正本・アプリ管理情報の KDL 専用保存契約とバックアップ保全 |
| [spec/26-session-kdl-references.md](spec/26-session-kdl-references.md) / [design/26-session-kdl-references.md](design/26-session-kdl-references.md) / [guide/26-session-kdl-references.md](guide/26-session-kdl-references.md) | 積算案ごとの内容アドレス KDL 分割保存と参照解決 |
| [design/47-case-store-witness-and-quint.md](design/47-case-store-witness-and-quint.md) | 案件正本・版照合・台帳/原本検証の Witness Type（コンパイル時証跡型）と Quint 状態機械モデル（`formal/quint/`） |
| [design/48-plan-store-and-pdf-jobs-witness-and-quint.md](design/48-plan-store-and-pdf-jobs-witness-and-quint.md) | 図面履歴ストア（`cad-plan/src/store.rs`）と PDF ジョブ寿命（`gfp-estimate/src/pdf_jobs.rs`）の Witness Type と Quint 状態機械モデル |
| [design/49-kdl-edit-lean4-proof.md](design/49-kdl-edit-lean4-proof.md) | 無損失 KDL バイト編集核（`cad-plan/src/edit/*`）の Lean 4 構成的定理証明（`formal/lean/`、35 定理・0 公理） |

## 建築 CAD・GPU 描画・法令 MCP

| 文書 | 内容 |
|---|---|
| [spec/16-cad-plan.md](spec/16-cad-plan.md) / [design/16-cad-plan.md](design/16-cad-plan.md) / [guide/16-cad-plan.md](guide/16-cad-plan.md) | 点を共有する建築 CAD 正本 `plan.gfp`・平面/アクソメ/展開図・清書 A3 PDF・`gfp-plan` MCP |
| [design/21-program-cad-contract.md](design/21-program-cad-contract.md) | `design-spec.kdl` → `gfp-program` → `cad-core` 配置変換契約・中庭 `Void`・A1〜A10 対応表 |
| [spec/39-cad-workspace.md](spec/39-cad-workspace.md) / [design/39-cad-workspace.md](design/39-cad-workspace.md) / [guide/39-cad-workspace.md](guide/39-cad-workspace.md) | CAD パッケージ 6 STEP 作業場・直接編集・手書きスケッチ下図・積算への数量引き継ぎ |
| [spec/40-cad-floor-display-list.md](spec/40-cad-floor-display-list.md) / [design/40-cad-floor-display-list.md](design/40-cad-floor-display-list.md) | 平面図の純関数表示リスト（線・塗り・文字プリミティブ） |
| [spec/41-cad-render.md](spec/41-cad-render.md) / [design/41-cad-render.md](design/41-cad-render.md) | `cad-render` による平面図表示リストの wgpu 描画 |
| [spec/42-plan-gpu-viewer.md](spec/42-plan-gpu-viewer.md) / [design/42-plan-gpu-viewer.md](design/42-plan-gpu-viewer.md) | デスクトップ `gfp-app` における GPU 平面図表示域の統合 |
| [spec/45-law-pageindex-mcp.md](spec/45-law-pageindex-mcp.md) / [design/45-law-pageindex-mcp.md](design/45-law-pageindex-mcp.md) | 日本法令コーパスの PageIndex 型階層ツリー探索エンジン（`gfp-law` MCP） |

## 積算・資料台帳・数量/単価/確認版

| 文書 | 内容 |
|---|---|
| [design/01-estimate-foundation.md](design/01-estimate-foundation.md) | `gfp-estimate-core`（純関数）と保存・MCP・表示層の責務境界 |
| [design/03-pdf-execution.md](design/03-pdf-execution.md) | Poppler / PDF 抽出ジョブの期限・同時実行・プロセス監視 |
| [design/05-estimate-pricing.md](design/05-estimate-pricing.md) | 採用単価の根拠と数量確度の分離管理 |
| [spec/17-quantity-confirmation.md](spec/17-quantity-confirmation.md) / [design/17-quantity-confirmation.md](design/17-quantity-confirmation.md) / [guide/17-quantity-confirmation.md](guide/17-quantity-confirmation.md) | 一式行から導く数量確認 |
| [spec/18-estimate-reconciliation.md](spec/18-estimate-reconciliation.md) / [design/18-estimate-reconciliation.md](design/18-estimate-reconciliation.md) / [guide/18-estimate-reconciliation.md](guide/18-estimate-reconciliation.md) | 出典を持つ図面・工事範囲・明細の照合記録 |
| [design/19-reference-pdf-reader.md](design/19-reference-pdf-reader.md) | 積算案へ登録しない比較用 PDF（`GFP/reference/`）の読取境界 |
| [design/20-estimate-mcp-file-boundary.md](design/20-estimate-mcp-file-boundary.md) | 積算 MCP のファイル境界および Claude Code チャットの図面原本 2 層保護 |
| [spec/24-estimate-workspace.md](spec/24-estimate-workspace.md) / [design/24-estimate-workspace.md](design/24-estimate-workspace.md) / [guide/24-estimate-workspace.md](guide/24-estimate-workspace.md) | 案を固定して閲覧・相談する積算 6 STEP ワークスペース |
| [spec/25-estimate-update-contract.md](spec/25-estimate-update-contract.md) / [design/25-estimate-update-contract.md](design/25-estimate-update-contract.md) / [guide/25-estimate-update-contract.md](guide/25-estimate-update-contract.md) | 積算案の期待 revision / head 更新判定と操作再送契約 |
| [spec/27-estimate-history-archive.md](spec/27-estimate-history-archive.md) / [design/27-estimate-history-archive.md](design/27-estimate-history-archive.md) / [guide/27-estimate-history-archive.md](guide/27-estimate-history-archive.md) | 積算履歴アーカイブと採用 PDF 原本の保全 |
| [spec/28-estimate-confirmations.md](spec/28-estimate-confirmations.md) / [design/28-estimate-confirmations.md](design/28-estimate-confirmations.md) / [guide/28-estimate-confirmations.md](guide/28-estimate-confirmations.md) | 確認事項・回答の版照合と採用履歴 |
| [spec/29-estimate-documents.md](spec/29-estimate-documents.md) / [design/29-estimate-documents.md](design/29-estimate-documents.md) / [guide/29-estimate-documents.md](guide/29-estimate-documents.md) | 案件全体の資料台帳（`sources.kdl`）・受領スナップショット・pin・差分と採用 PDF 閲覧 |
| [spec/32-estimate-premises.md](spec/32-estimate-premises.md) / [design/32-estimate-premises.md](design/32-estimate-premises.md) / [guide/32-estimate-premises.md](guide/32-estimate-premises.md) | 積算前提の下書き保存と採用時点の分離確認 |
| [spec/33-estimate-strategy.md](spec/33-estimate-strategy.md) / [design/33-estimate-strategy.md](design/33-estimate-strategy.md) / [guide/33-estimate-strategy.md](guide/33-estimate-strategy.md) | 積算方針の下書き保存と作業基準の固定 |
| [spec/34-estimate-quantity-readout.md](spec/34-estimate-quantity-readout.md) / [design/34-estimate-quantity-readout.md](design/34-estimate-quantity-readout.md) / [guide/34-estimate-quantity-readout.md](guide/34-estimate-quantity-readout.md) | 保存版からの数量根拠と不足項目の表示 |
| [spec/35-slab-quantity-calculation.md](spec/35-slab-quantity-calculation.md) / [design/35-slab-quantity-calculation.md](design/35-slab-quantity-calculation.md) / [guide/35-slab-quantity-calculation.md](guide/35-slab-quantity-calculation.md) | 土間 1 対象の試算候補記録と明細からの分離保存 |
| [spec/36-quantity-adoption-costing.md](spec/36-quantity-adoption-costing.md) / [design/36-quantity-adoption-costing.md](design/36-quantity-adoption-costing.md) / [guide/36-quantity-adoption-costing.md](guide/36-quantity-adoption-costing.md) | 土間試算の採用と関連金額・費用モデルの保存境界 |
| [spec/37-estimate-review-versions.md](spec/37-estimate-review-versions.md) / [design/37-estimate-review-versions.md](design/37-estimate-review-versions.md) / [guide/37-estimate-review-versions.md](guide/37-estimate-review-versions.md) | 条件付き見積確認版・CSV 出力・新しい版としての復元 |

## デスクトップシェル・Agent チャット・案件導線・配布

| 文書 | 内容 |
|---|---|
| [design/04-app-view-errors.md](design/04-app-view-errors.md) | 案件表示の制御と読取/保存失敗通知 |
| [design/05-ai-settings.md](design/05-ai-settings.md) | アプリ設定による Agent（Claude / Codex / Gemini）の選択と会話の区切り |
| [design/06-codex-estimate-mcp.md](design/06-codex-estimate-mcp.md) | Codex への案件別ローカル MCP 接続 |
| [design/06-new-conversation.md](design/06-new-conversation.md) | 同じ Agent での新規会話開始と共通指示 `rules/estimate.md` の注入契約 |
| [design/07-box-collections.md](design/07-box-collections.md) | Box Drive 案件フォルダの探索と直接オープン |
| [design/07-codex-interactions.md](design/07-codex-interactions.md) / [design/08-codex-permissions.md](design/08-codex-permissions.md) | Codex app-server の承認・質問応答と会話別権限・MCP 自動許可 |
| [design/09-project-tools.md](design/09-project-tools.md) | 案件作業タスク台帳（`<案件>/GFP/tasks.kdl`）の保存・引き継ぎ契約 |
| [design/11-shared-agent-chat.md](design/11-shared-agent-chat.md) | `vendor/agent-chat` 共有チャット基盤および Claude CLI `stdio` 承認 wire 契約 |
| [design/12-codex-input-settings.md](design/12-codex-input-settings.md) | Codex の入力設定（model / effort・実効権限・送信待機列・画像添付） |
| [design/13-desktop-release.md](design/13-desktop-release.md) / [guide/desktop-release.md](guide/desktop-release.md) | macOS / Windows 配布パッケージ（4 バイナリ + Poppler 同梱）の組立・署名・スモーク検証 |
| [design/13-logo-generator.md](design/13-logo-generator.md) / [guide/13-logo-generator.md](guide/13-logo-generator.md) | SVG を正本とする 3D Logo Generator（`scripts/brand/`） |
| [design/15-window-sidebar.md](design/15-window-sidebar.md) | ウインドウバーのサイドバー開閉トグル |
| [spec/25-appearance-editor.md](spec/25-appearance-editor.md) / [design/25-appearance-editor.md](design/25-appearance-editor.md) / [guide/25-appearance-editor.md](guide/25-appearance-editor.md) | ネイティブ外観保存とテーマ・OKLCH 背景色エディタ |
| [spec/30-sidebar-drive-setup.md](spec/30-sidebar-drive-setup.md) / [design/30-sidebar-drive-setup.md](design/30-sidebar-drive-setup.md) / [guide/30-sidebar-drive-setup.md](guide/30-sidebar-drive-setup.md) | Drive 入口・設定と案件を開く際の明示 KDL 準備 |
| [spec/31-creo-integration.md](spec/31-creo-integration.md) / [design/31-creo-integration.md](design/31-creo-integration.md) | 外部記憶 MCP（Creo Memories）との任意 OAuth 接続と案件 Atlas 紐づけ |
| [spec/43-shell-3x3.md](spec/43-shell-3x3.md) / [design/43-shell-3x3.md](design/43-shell-3x3.md) | `creo-ui` 3x3 Principal Layout に基づく共通 Shell・直結ナビ |
| [spec/44-gemini-agent.md](spec/44-gemini-agent.md) / [design/44-gemini-agent.md](design/44-gemini-agent.md) | Gemini (`agy`) Agent 対応と MCP 変更完了時の再読込 |
| [spec/46-local-control-socket.md](spec/46-local-control-socket.md) / [design/46-local-control-socket.md](design/46-local-control-socket.md) | `gfp-app` のローカル Unison Control チャネル（`--control`） |
| [design/50-gpui-native-migration.md](design/50-gpui-native-migration.md) | GFP デスクトップの GPUI ネイティブ化（`gfp-desktop-core` 分離・`cad-render` 2D/3D `wgpu` + GPUI 2 層構成・Phase 0〜5 移行ルート） |
| [guide/51-windows-getting-started.md](guide/51-windows-getting-started.md) | Windows での環境構築・GPUI 版のワンコマンド起動・Agent コピペ用オンボーディングプロンプト・開発参加手順 |

## 退役済み（Retired）文書

- `design/02-json-store-transactions.md`（旧クラウド招待・ロール JSON 保存）
- `spec/09-project-tools.md` / `guide/09-project-tools.md`（旧独立ツール画面・Box コピー導線 → `22, 24, 30, 39` へ移行）
- `spec/38-package-access.md` / `design/38-package-access.md`（旧 CreoID・Stripe / Apple パッケージ課金構想 → 画面区分と「成果品・納品」は `22, 39` へ統合）

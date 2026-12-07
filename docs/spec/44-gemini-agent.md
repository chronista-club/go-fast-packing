# 44. Gemini (agy) Agent 対応

> **Status**: Active
> **Related**: 設計記録、`docs/design/05-ai-settings.md`、`docs/design/11-shared-agent-chat.md`

## 1. 背景と目的

建設・土木の実務者が GFP で対話できる Agent として、既存の **Claude**・**Codex** に加えて **Gemini**（Google Antigravity CLI `agy`、ACP v1 接続）を選択できるようにする。

- **画面上の呼称はすべて `Gemini` に統一**する。内部の CLI 名である `agy` や開発者用語（Antigravity）は、CLI 未検出時の導入案内を除き業務画面のラベルに出さない。
- `Gemini 4 Neon`（高速対話）や `Gemini 4 Argon`（深い推論・図面読解）、思考の深さ（`thought_level`）、進め方（`mode`）をチャット画面から切り替えられるようにする。
- 利用者の個人環境（`~/.gemini/config/mcp_config.json` 等）を一切書き換えず、案件スコープで GFP の MCP サーバ（`gfp-estimate`・`gfp-plan`・`gfp-creo`）と共通積算ルール（`estimate.md`）を注入する。

## 2. 要件

1. **Agent の選択と検出**:
   - アプリ設定の「使用する Agent」に **`Claude` / `Codex` / `Gemini`** の 3 択を並べる。
   - `agy` 実行ファイルの有無を検出し、「このPCで検出済み / このPCでは未検出」を表示する（未導入時の送信では探索対象パスを含むエラーで案内する）。
2. **案件別 MCP と行動指針の非侵襲注入**:
   - ACP `session/new` および `session/load` 時に、案件の `gfp-estimate`・`gfp-plan`・`gfp-creo`（stdio）と共通積算ルール（`estimate.md`）をセッション単位で注入する。個人の `~/.gemini` 設定ファイルは変更しない。
3. **モデル・思考の深さ・進め方の切替**:
   - Gemini セッションで切り替え可能な軸（モデル `Gemini 4 Neon` / `Gemini 4 Argon` 等、思考の深さ `Low` / `Medium` / `High` / `Extra`、進め方 `Default` / `Auto` / `Plan` 等）を日本語ラベルで表示し、会話を維持したまま切り替えられる。
4. **画像添付・応答停止・会話履歴の復元**:
   - 図面や手書きスケッチの画像添付（粘贴・ドロップ・ファイル選択）、応答途中の停止（`■ 停止`）、案件切替・再起動時の会話履歴復元（`replay_log` + `session/load`）に対応する。
5. **MCP 変更系ツールのライブ反映**:
   - Gemini が `gfp-estimate` または `gfp-plan` の変更系ツールを呼び出した際も、Claude / Codex と同様にターン途中で案件の事実（積算・図面）を再読込して画面へ即座に反映する。
6. **Chat Pane 1 段ヘッダと移動可能な設定バー（`<ChatControlBar />`）**:
   - チャットパネル上部を 1 段のツールバーに統合し、設定画面を開かなくてもその場で次回送信から使う Agent（`Claude` / `Codex` / `Gemini`）を切り替えられるようにする。
   - エンジン別の設定バー（モデル・思考の深さ・進め方・権限）を独立コンポーネント `<ChatControlBar />` として切り出し、パートナーのフィードバックに応じて **下部（入力欄 `composer` 内）** と **上部（`header` 直下）** をワンクリックで移動できるようにする。

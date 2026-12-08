# 44. Gemini (agy) Agent 対応 — 設計

> **Status**: Active
> **Spec**: `docs/spec/44-gemini-agent.md`
> **Related**: 設計記録、`vendor/agent-chat/docs/design/01-acp-client-host.md`

## 1. アーキテクチャ

### 1.1 Engine 軸の拡張（`EngineKind::Agy` / `EngineId = "claude" | "codex" | "agy"`）

- Rust `EngineKind` に `Agy`（wire 表現 `"agy"`）を追加し、`EngineKind::ALL = [Claude, Codex, Agy]` とする。
- WebView 側の表示ラベルは純関数 `engineLabel(engine)` で `"claude" → "Claude"`、`"codex" → "Codex"`、`"agy" → "Gemini"` に写像する。

### 1.2 `AgyAgentHost` と `agent-chat-acp` の接続

- `apps/desktop/native/src/echoes/agy_host.rs` に `AgyAgentHost` を新設し、共有クレート `agent-chat-acp`（`vendor/agent-chat/crates/acp`）の `AcpClientHost` を包む。
- 起動コマンド: `agy acp --dangerously-skip-permissions`（作業ディレクトリ `cwd = <案件>/GFP/`）。
- `StoreRecorder` を `HostOptions::on_session` に接続し、確定した ACP `sessionId` を `echoes.json` に記録する。再開時は `resume: Some(session_id)` と `LoadFallback::NewSession` を渡し、`session/load` が失敗しても自動で新規セッションへフォールバックする。

### 1.3 個人環境を汚さない案件別 MCP・行動指針の注入

- `AgyConnector` が `agy acp` 子プロセスの `stdin` JSON-RPC 行ストリームを仲介し、`method == "session/new" || method == "session/load"` の要求に対して純関数 `enrich_session_rpc_line` で以下を注入する：
  - `params.mcpServers`: `McpInject` から抽出したアプリ所有の stdio MCP サーバ（`gfp-estimate`、`gfp-plan`、`gfp-creo`）の `McpServerStdio` 配列（`{name, command, args, env: [{name, value}]}`）。
  - `params._meta.antigravity.systemPrompt.append`: `rules/estimate.md` の内容。
- `SessionInit` イベント配信時に、注入済み MCP サーバ名を `mcp_servers: [{name, status: "connected"}]` として補完し、左サイドバーの「積算 MCP」「図面 MCP」の接続中ドットを点灯させる。

### 1.4 MCP 変更系ツール完了時のライブ更新（`mcp_local`）

- `mcp_local::is_estimate_mutation_call(name, input)` / `is_plan_mutation_call(name, input)` を追加し、従来の `mcp__<server>__<tool>` 形式に加えて：
  - `<server>_<tool>` / `<server>:<tool>` / `<server>/<tool>` 形式
  - `call_mcp_tool`（`input.ServerName` / `input.ToolName`）形式
  のいずれでも積算・図面の変更系ツールを検知し、`ToolCallUpdate`（成功時）で `echoes_emit_facts` を発火する。

### 1.5 設定面（`AcpConfigView`）と会話履歴・画像・停止

- **設定面（モデル・思考の深さ・進め方）**:
  - `agy` が返す ACP `configOptions`（`model` / `thought_level` / `mode`）を `gfp:agy-config` イベントで WebView に配信する。
  - host 未起動（初回送信前）でも選択できるよう既定の候補表（`Gemini 4 Neon` / `Gemini 4 Argon` 等）を持ち、起動前の選択は `EchoesRuntime::agy_config_intents` に保持して初回 spawn の `HostOptions::config_intent` で適用する。起動中は `AcpClientHost::set_config` で即座に反映する。
- **画像添付**:
  - WebView の添付画像配列（`{media_type, data}`、5 MiB 上限・base64 検証済み）を `agent_chat_acp::PromptImage` に変換して `AcpClientHost::submit(text, &images)` へ渡す。
- **応答停止**:
  - `{kind: "echoes", cmd: {type: "stop_turn", project_id, request_id}}` で `AgyAgentHost::interrupt()`（ACP `session/cancel`）を呼び出し、常駐プロセスを生かしたまま現在の応答だけを停止する。要求結果は `gfp:stop-turn`（`{project_id, request_id, error}`）で返し、`request_id` が一致する失敗のみ `.chat-stop-error` に表示して会話本文ログを汚さない。停止完了は `TurnCompleted` / `Error` に加え `EngineExited` でも終端する。
- **履歴復元**:
  - Codex と同様、配信イベントとユーザー発話を会話 key 別の `replay_log` に記録し、`echoes_attach` および過去会話履歴（`ai_settings::history`）で `replay_log` から復元する。

### 1.6 Chat Pane 1 段ヘッダと移動可能な `<ChatControlBar />`（Slice 2）

- **1 段ヘッダ（`.conversation-toolbar`）**:
  - 左側に Agent 切替セレクタ（`Claude` / `Codex` / `Gemini`）、`新しい会話`、`会話履歴` を配置し、右側に累計コストとコンテキスト残量ゲージ（`ctxPct`）を集約する。
- **独立 `<ChatControlBar />` と配置スロット切替**:
  - `apps/desktop/ui/src/integrations/agent-chat/components/ChatControlBar.tsx` に Claude / Codex / Gemini すべてのモデル・思考の深さ・進め方・権限コントロールを集約する。
  - 配置先を `ChatControlPlacement = "composer" | "header"`（既定 `"composer"`）と純関数 `toggleChatControlPlacement` で管理し、`placement === "composer"` のときは `Composer` 枠内のフッタースロットに、`placement === "header"` のときは上部ツールバー直下に描画する。バー右端の切替ボタン（`↑ 上へ` / `↓ 下へ`）でその場で位置を切り替えられる。

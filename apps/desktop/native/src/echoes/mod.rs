//! Echoes — 構造化会話バックエンド（VP Echoes Act II 移植、D3）
//!
//! ユーザーの claude CLI を headless stream-json で常駐 spawn し、構造化イベント
//! [`EchoesEvent`] へ翻訳して WebView（ChatWindow）へ配信する。BYO-Claude 原則
//! （アプリ内 LLM 呼び出しをしない）をバイナリレベルで保つ土台。
//!
//! 設計 SSOT: `docs/design/11-shared-agent-chat.md`。protocol・翻訳・Codex 要求台帳・
//! 起動契約は agent-chat と共有し、process lifecycle / native 履歴は GFP 側で管理する。
//!
//! ## モジュール構成
//! - [`event`]: GUI 語彙 [`EchoesEvent`]（engine 非依存）
//! - [`translate`]: claude stream-json → [`EchoesEvent`] 翻訳層（live）
//! - [`transcript`]: claude session transcript(jsonl) → [`EchoesEvent`] 翻訳層（replay-on-attach、配線は D4）
//! - [`host`]: [`EchoesAgentHost`] — headless claude を常駐駆動 + [`SessionRecorder`] seam
//! - [`claude_path`]: claude CLI パス解決（二層モデルの検出土台）
//! - [`pool`]: [`LanePool`] — project_id → host の LRU プロセスキャッシュ（D4b、複数常駐）
//! - [`engine`]: engine 軸の語彙 [`EngineKind`] + host 束ね [`ChatHost`]（E1、`docs/ECHOES-ENGINES.md`）
//! - [`codex_host`] / [`codex_rpc_translate`] / [`codex_interactions`]: codex engine（常駐 app-server。
//!   item 翻訳と要求台帳は共有 `agent-chat-host`、design 11）
//! - [`replay_log`]: transcript を持たない engine の replay 源（E1）
//! - [`workspace`]: マシン側の app support dir（`docs/PROJECT-LAYOUT.md` §3.2）
//! - [`store`]: [`ProjectStore`] — project_id(uuid) → {project.json=cad-core Project, echoes.json}
//!
//! ## VP との差分（コピー時に剥がした seam）
//! - VP `crate::agent::get_claude_cli_path` → [`claude_path::resolve`]（GFP-local）
//! - VP `crate::lane::cc_session::record` → [`SessionRecorder`] 注入（現在は `store::StoreRecorder`）
//! - VP `crate::lane::cc_session::transcript_path` → [`transcript`] 内の GFP-local resolver
//! - VP は EchoesEvent を Unison channel で vp-app に流すが、GFP は D2 の IPC 橋
//!   （`EventLoopProxy` → `evaluate_script` → `CustomEvent("gfp:echoes-event")`）を
//!   streaming 方向に再利用する。echoes_pump（unison pump）は移植しない。

pub mod agy_host;
pub mod claude_path;
pub mod cli_locate;
pub mod codex_host;
pub mod codex_interactions;
pub mod codex_permissions;
pub mod codex_rpc_translate;
pub mod engine;
pub mod event;
pub mod host;
pub mod mcp_auth;
pub mod mcp_local;
pub mod policy;
pub mod pool;
pub mod preferences;
pub mod replay_log;
pub mod store;
pub mod transcript;
pub mod translate;
pub mod turn_tracking;
pub mod workspace;

pub use agy_host::{AgyAgentHost, AgyHostConfig};
pub use codex_host::{CodexAgentHost, CodexEngine, CodexHostConfig};
pub use engine::{ChatHost, EngineKind};
pub use event::{EchoesEvent, McpServerStatus, PlanEntry};
pub use host::{
    DEFAULT_PERMISSION_MODE, EchoesAgentHost, EchoesHostConfig, NoopRecorder, PERMISSION_MODES,
    PermissionDecision, SessionRecorder, sanitize_permission_mode,
};
pub use mcp_auth::{McpAuth, McpInject};
pub use mcp_local::McpMode;
pub use pool::LanePool;
pub use store::{ProjectRow, ProjectStore, ProjectView, StoreRecorder};
pub use translate::EchoesTranslator;
pub mod codex_launch;

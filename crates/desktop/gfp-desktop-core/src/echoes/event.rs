//! 共通のイベント契約。既存 bridge の EchoesEvent 名は互換 alias として残す。
pub use agent_chat_protocol::{ConversationEvent as EchoesEvent, McpServerStatus, PlanEntry};

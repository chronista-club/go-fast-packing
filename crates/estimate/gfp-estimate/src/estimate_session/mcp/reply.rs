//! 本文の内容に依存せず、操作結果を MCP の成功/失敗へ変換する。
use rmcp::handler::server::tool::IntoCallToolResult;
use rmcp::model::{CallToolResponse, CallToolResult, ContentBlock};

#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub(super) enum ToolReply {
    Success(String),
    Failure(String),
}

impl ToolReply {
    pub(super) fn failure(message: impl Into<String>) -> Self {
        Self::Failure(message.into())
    }

    pub(super) fn into_result(self) -> CallToolResult {
        match self {
            Self::Success(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
            Self::Failure(text) => CallToolResult::error(vec![ContentBlock::text(text)]),
        }
    }
}

impl IntoCallToolResult for ToolReply {
    fn into_call_tool_result(self) -> Result<CallToolResponse, rmcp::ErrorData> {
        Ok(self.into_result().into())
    }
}

impl std::ops::Deref for ToolReply {
    type Target = str;
    fn deref(&self) -> &str {
        match self {
            Self::Success(text) | Self::Failure(text) => text,
        }
    }
}

impl std::fmt::Display for ToolReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self)
    }
}

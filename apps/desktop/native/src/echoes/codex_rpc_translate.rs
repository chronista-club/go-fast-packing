//! app-server の通知を Echoes 表示へ変換する。item 層（本文の delta と全文置換・tool・MCP 状態）は
//! 共有 `agent-chat-host` の翻訳器（design 11 / VP design 74）。thread / turn の lifecycle だけを
//! ここで持つ（process host を共有化するまで）。
use super::event::EchoesEvent;
use agent_chat_host::codex_rpc_translate::CodexRpcTranslator;
use serde_json::Value;

#[derive(Default)]
pub struct RpcTranslator {
    items: CodexRpcTranslator,
    thread: String,
}
impl RpcTranslator {
    pub fn init(&mut self, thread: &str) -> Vec<EchoesEvent> {
        self.thread = thread.into();
        // app-server の thread は model / cwd 等を運ばない → None / 空で埋める。
        vec![EchoesEvent::SessionInit {
            session_id: thread.into(),
            model: None,
            permission_mode: None,
            cwd: None,
            tools: Vec::new(),
            mcp_servers: Vec::new(),
            slash_commands: Vec::new(),
            command_docs: Default::default(),
        }]
    }
    pub fn notification(&mut self, method: &str, p: &Value) -> Vec<EchoesEvent> {
        match method {
            "turn/completed" if p["turn"]["status"] == "failed" => vec![EchoesEvent::Error {
                message: p["turn"]["error"]["message"]
                    .as_str()
                    .unwrap_or("codex turn failed")
                    .into(),
            }],
            // codex の usage は context window 総量を運ばない → ゲージ・cost は出さない。
            "turn/completed" => vec![EchoesEvent::TurnCompleted {
                session_id: self.thread.clone(),
                cost_usd: None,
                context_tokens: None,
                context_window: None,
            }],
            "error" => vec![EchoesEvent::Notice {
                message: p["error"]["message"]
                    .as_str()
                    .unwrap_or("Codex の通知")
                    .into(),
            }],
            _ => self.items.ingest(method, p),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 積算 MCP の変更系判定は tool 名（`mcp__<server>__<tool>`）に依存する。業務エラーは失敗。
    /// 常駐 app-server は turn 完了後も MCP を保持するので disconnected を出さない。
    #[test]
    fn rpc_mcp_retains_mutation_and_failure_semantics() {
        let mut t = RpcTranslator::default();
        t.init("t");
        let ev=t.notification("item/completed",&json!({"item":{"id":"m","type":"mcpToolCall","server":"gfp-estimate","tool":"AddItem","arguments":{"quantity":2},"status":"completed","result":{"content":[{"type":"text","text":"失敗"}],"isError":true}}}));
        assert!(ev.iter().any(
            |e| matches!(e,EchoesEvent::ToolCall{name,..} if super::super::mcp_local::is_estimate_mutation(name))
        ));
        assert!(
            ev.iter()
                .any(|e| matches!(e, EchoesEvent::ToolCallUpdate { is_error: true, .. }))
        );
        assert!(
            !t.notification("turn/completed", &json!({"turn":{"status":"completed"}}))
                .iter()
                .any(|e| matches!(e, EchoesEvent::McpStatus { status, .. } if status == "disconnected"))
        );
    }

    /// 本文は item 単位の delta で流れ、completed の全文で同じ item を置き換える。
    #[test]
    fn agent_message_streams_by_item_and_completes_by_replacement() {
        let mut t = RpcTranslator::default();
        assert!(
            matches!(&t.init("thread")[0], EchoesEvent::SessionInit { session_id, .. } if session_id == "thread")
        );
        let delta = t.notification(
            "item/agentMessage/delta",
            &json!({"threadId":"thread","turnId":"turn","itemId":"m","delta":"積算"}),
        );
        assert_eq!(
            delta,
            vec![EchoesEvent::CodexMessage {
                item_id: "turn/m".into(),
                text: "積算".into(),
                questions: Vec::new(),
                append: true,
            }]
        );
        let done = t.notification(
            "item/completed",
            &json!({"threadId":"thread","turnId":"turn","item":{"id":"m","type":"agentMessage","text":"積算しました"}}),
        );
        assert!(
            matches!(&done[0], EchoesEvent::CodexMessage { item_id, text, append: false, .. }
            if item_id == "turn/m" && text == "積算しました")
        );
        assert_eq!(
            t.notification(
                "turn/completed",
                &json!({"turn":{"id":"turn","status":"completed"}})
            ),
            vec![EchoesEvent::TurnCompleted {
                session_id: "thread".into(),
                cost_usd: None,
                context_tokens: None,
                context_window: None,
            }]
        );
        assert_eq!(
            t.notification(
                "turn/completed",
                &json!({"turn":{"status":"failed","error":{"message":"quota"}}})
            ),
            vec![EchoesEvent::Error {
                message: "quota".into()
            }]
        );
    }
}

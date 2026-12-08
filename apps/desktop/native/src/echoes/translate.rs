use super::event::EchoesEvent;
#[cfg(test)]
use super::event::{McpServerStatus, PlanEntry};
pub use agent_chat_host::claude_translate::{
    plan_from_todowrite, tool_result_text, unanswerable_control_request,
};

#[derive(Debug, Default)]
pub struct EchoesTranslator(agent_chat_host::claude_translate::ClaudeTranslator);
impl EchoesTranslator {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn ingest(&mut self, line: &str) -> Vec<EchoesEvent> {
        agent_chat_host::claude_translate::control_events(line)
            .unwrap_or_else(|| self.0.ingest(line).events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_contract_surfaces_command_output_without_deltas() {
        let mut translator = EchoesTranslator::new();
        let events = translator.ingest(r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Current model: opus"}]}}"#);
        assert_eq!(
            events,
            vec![EchoesEvent::MessageChunk {
                text: "Current model: opus".into()
            }]
        );
    }

    #[test]
    fn shared_contract_interrupt_finishes_without_engine_error() {
        let mut translator = EchoesTranslator::new();
        translator.ingest(r#"{"type":"user","message":{"content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#);
        let events = translator.ingest(r#"{"type":"result","is_error":true,"session_id":"existing","subtype":"error_during_execution"}"#);
        assert!(
            matches!(events.as_slice(), [EchoesEvent::TurnCompleted { session_id, .. }] if session_id == "existing")
        );
    }

    #[test]
    fn parses_can_use_tool_control_request() {
        let line = r#"{"type":"control_request","request_id":"f6f322cc-1723-4214-aedc-874202b6034f","request":{"subtype":"can_use_tool","tool_name":"Bash","display_name":"Bash","input":{"command":"touch probe.txt","description":"Create empty probe.txt file"},"description":"Create empty probe.txt file","permission_suggestions":[{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"touch probe.txt"}],"behavior":"allow","destination":"localSettings"}],"decision_reason":"This command requires approval","decision_reason_type":"other","tool_use_id":"toolu_01HMhRmvE365GXaXsGro6qkT"}}"#;
        let mut t = EchoesTranslator::new();
        let evs = t.ingest(line);
        assert_eq!(evs.len(), 1);
        match &evs[0] {
            EchoesEvent::PermissionRequest {
                request_id,
                tool_name,
                display_name,
                description,
                input,
                suggestions,
                tool_use_id,
            } => {
                assert_eq!(request_id, "f6f322cc-1723-4214-aedc-874202b6034f");
                assert_eq!(tool_name, "Bash");
                assert_eq!(display_name.as_deref(), Some("Bash"));
                assert_eq!(description.as_deref(), Some("Create empty probe.txt file"));
                assert_eq!(input["command"], "touch probe.txt");
                assert_eq!(suggestions.len(), 1);
                assert_eq!(suggestions[0]["type"], "addRules");
                assert_eq!(suggestions[0]["destination"], "localSettings");
                assert_eq!(
                    tool_use_id.as_deref(),
                    Some("toolu_01HMhRmvE365GXaXsGro6qkT")
                );
            }
            other => panic!("PermissionRequest でない: {other:?}"),
        }
        assert_eq!(unanswerable_control_request(line), None);
    }

    #[test]
    fn parses_control_cancel_request() {
        let line = r#"{"type":"control_cancel_request","request_id":"rid-9"}"#;
        let mut t = EchoesTranslator::new();
        assert_eq!(
            t.ingest(line),
            vec![EchoesEvent::PermissionCancelled {
                request_id: "rid-9".to_string()
            }]
        );
        assert_eq!(unanswerable_control_request(line), None);
    }

    #[test]
    fn unanswerable_control_requests_are_detected() {
        let dialog = r#"{"type":"control_request","request_id":"rid-dialog","request":{"subtype":"request_user_dialog","tool_name":"dialog:refusal_fallback_prompt","input":{}}}"#;
        let mut t = EchoesTranslator::new();
        assert!(
            t.ingest(dialog).is_empty(),
            "未対応 subtype は GUI に出さない"
        );
        assert_eq!(
            unanswerable_control_request(dialog),
            Some("rid-dialog".to_string())
        );

        let malformed = r#"{"type":"control_request","request_id":"rid-bad","request":{"subtype":"can_use_tool","input":{}}}"#;
        assert!(t.ingest(malformed).is_empty());
        assert_eq!(
            unanswerable_control_request(malformed),
            Some("rid-bad".to_string())
        );

        assert_eq!(
            unanswerable_control_request(r#"{"type":"system","subtype":"status"}"#),
            None
        );
        assert_eq!(unanswerable_control_request("not json"), None);
    }

    #[test]
    fn parses_session_init() {
        let line = r#"{"type":"system","subtype":"init","cwd":"/tmp/x","session_id":"sid-1","model":"claude-haiku-4-5","permissionMode":"acceptEdits","tools":["Bash","Edit"],"mcp_servers":[{"name":"vantage-point","status":"connected"}],"slash_commands":["a","b"]}"#;
        let mut t = EchoesTranslator::new();
        let evs = t.ingest(line);
        assert_eq!(evs.len(), 1);
        match &evs[0] {
            EchoesEvent::SessionInit {
                session_id,
                model,
                permission_mode,
                tools,
                mcp_servers,
                slash_commands,
                ..
            } => {
                assert_eq!(session_id, "sid-1");
                assert_eq!(model.as_deref(), Some("claude-haiku-4-5"));
                assert_eq!(permission_mode.as_deref(), Some("acceptEdits"));
                assert_eq!(tools, &["Bash", "Edit"]);
                assert_eq!(
                    mcp_servers,
                    &[McpServerStatus {
                        name: "vantage-point".into(),
                        status: "connected".into(),
                    }]
                );
                assert_eq!(slash_commands, &["a", "b"]);
            }
            other => panic!("expected SessionInit, got {other:?}"),
        }
    }

    #[test]
    fn session_init_keeps_mcp_status() {
        let line = r#"{"type":"system","subtype":"init","cwd":"/tmp/x","session_id":"sid-2","model":"claude-opus-5","tools":[],"mcp_servers":[{"name":"gfp","status":"needs-auth"},{"name":"legacy"}]}"#;
        let mut t = EchoesTranslator::new();
        let evs = t.ingest(line);
        let EchoesEvent::SessionInit { mcp_servers, .. } = &evs[0] else {
            panic!("SessionInit expected, got {:?}", evs);
        };
        assert_eq!(
            mcp_servers,
            &[
                McpServerStatus {
                    name: "gfp".into(),
                    status: "needs-auth".into(),
                },
                McpServerStatus {
                    name: "legacy".into(),
                    status: String::new(),
                },
            ]
        );
        let json = serde_json::to_value(&evs[0]).unwrap();
        assert_eq!(json["mcp_servers"][0]["status"], "needs-auth");
    }

    #[test]
    fn streams_text_and_thinking_deltas() {
        let mut t = EchoesTranslator::new();
        t.ingest(r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}}"#);
        let think = t.ingest(r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"考え"}}}"#);
        assert_eq!(
            think,
            vec![EchoesEvent::ThoughtChunk {
                text: "考え".into()
            }]
        );

        t.ingest(r#"{"type":"stream_event","event":{"type":"content_block_start","index":2,"content_block":{"type":"text","text":""}}}"#);
        let text = t.ingest(r#"{"type":"stream_event","event":{"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"hello"}}}"#);
        assert_eq!(
            text,
            vec![EchoesEvent::MessageChunk {
                text: "hello".into()
            }]
        );
    }

    #[test]
    fn assembles_tool_call_from_partial_json() {
        let mut t = EchoesTranslator::new();
        t.ingest(r#"{"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"tu-1","name":"Bash","input":{}}}}"#);
        t.ingest(r#"{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"command\":\"echo "}}}"#);
        t.ingest(r#"{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"hi\"}"}}}"#);
        let evs =
            t.ingest(r#"{"type":"stream_event","event":{"type":"content_block_stop","index":1}}"#);
        assert_eq!(evs.len(), 1);
        match &evs[0] {
            EchoesEvent::ToolCall { id, name, input } => {
                assert_eq!(id, "tu-1");
                assert_eq!(name, "Bash");
                assert_eq!(input.get("command").unwrap(), "echo hi");
            }
            other => panic!("expected ToolCall, got {other:?}"),
        }
    }

    #[test]
    fn todowrite_becomes_plan() {
        let mut t = EchoesTranslator::new();
        t.ingest(r#"{"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"tu-2","name":"TodoWrite","input":{}}}}"#);
        t.ingest(r#"{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"todos\":[{\"content\":\"step1\",\"status\":\"in_progress\",\"activeForm\":\"doing step1\"}]}"}}}"#);
        let evs =
            t.ingest(r#"{"type":"stream_event","event":{"type":"content_block_stop","index":1}}"#);
        assert_eq!(
            evs,
            vec![EchoesEvent::Plan {
                entries: vec![PlanEntry {
                    content: "step1".into(),
                    status: "in_progress".into(),
                    active_form: Some("doing step1".into()),
                }]
            }]
        );
    }

    #[test]
    fn user_tool_result_becomes_update() {
        let mut t = EchoesTranslator::new();
        let evs = t.ingest(r#"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"tu-1","type":"tool_result","content":"PERMISSION_TEST_OK","is_error":false}]}}"#);
        assert_eq!(
            evs,
            vec![EchoesEvent::ToolCallUpdate {
                tool_use_id: "tu-1".into(),
                content: "PERMISSION_TEST_OK".into(),
                is_error: false,
            }]
        );
    }

    #[test]
    fn result_becomes_turn_completed() {
        let mut t = EchoesTranslator::new();
        let evs = t.ingest(r#"{"type":"result","subtype":"success","session_id":"sid-1","is_error":false,"total_cost_usd":0.012}"#);
        assert_eq!(
            evs,
            vec![EchoesEvent::TurnCompleted {
                session_id: "sid-1".into(),
                cost_usd: Some(0.012),
                context_tokens: None,
                context_window: None,
            }]
        );
    }

    #[test]
    fn turn_completed_carries_context_gauge() {
        let mut t = EchoesTranslator::new();
        t.ingest(r#"{"type":"assistant","message":{"role":"assistant","content":[],"usage":{"input_tokens":10,"cache_read_input_tokens":100,"cache_creation_input_tokens":5,"output_tokens":1}}}"#);
        t.ingest(r#"{"type":"assistant","message":{"role":"assistant","content":[],"usage":{"input_tokens":8,"cache_read_input_tokens":200,"cache_creation_input_tokens":2,"output_tokens":1}}}"#);
        let evs = t.ingest(r#"{"type":"result","subtype":"success","session_id":"sid-1","is_error":false,"total_cost_usd":0.01,"modelUsage":{"claude-haiku-4-5-20251001":{"inputTokens":18,"cacheReadInputTokens":300,"contextWindow":200000}}}"#);
        assert_eq!(
            evs,
            vec![EchoesEvent::TurnCompleted {
                session_id: "sid-1".into(),
                cost_usd: Some(0.01),
                context_tokens: Some(210),
                context_window: Some(200000),
            }]
        );
    }

    #[test]
    fn context_window_prefers_session_model_entry() {
        let mut t = EchoesTranslator::new();
        t.ingest(r#"{"type":"system","subtype":"init","session_id":"s","model":"claude-fable-5"}"#);
        t.ingest(r#"{"type":"assistant","message":{"role":"assistant","content":[],"usage":{"input_tokens":1,"cache_read_input_tokens":1,"cache_creation_input_tokens":1}}}"#);
        let evs = t.ingest(r#"{"type":"result","subtype":"success","session_id":"s","is_error":false,"modelUsage":{"claude-haiku-4-5-20251001":{"inputTokens":999,"cacheReadInputTokens":999999,"contextWindow":1000000},"claude-fable-5":{"inputTokens":10,"cacheReadInputTokens":100,"contextWindow":200000}}}"#);
        match &evs[..] {
            [EchoesEvent::TurnCompleted { context_window, .. }] => {
                assert_eq!(*context_window, Some(200000));
            }
            other => panic!("expected TurnCompleted, got {other:?}"),
        }
    }

    #[test]
    fn ignores_noise_lines() {
        let mut t = EchoesTranslator::new();
        t.ingest(r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"snapshot"}}}"#);
        for line in [
            r#"{"type":"system","subtype":"hook_started"}"#,
            r#"{"type":"system","subtype":"status"}"#,
            r#"{"type":"system","subtype":"thinking_tokens"}"#,
            r#"{"type":"rate_limit_event"}"#,
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"snapshot"}]},"session_id":"s"}"#,
            r#"not even json"#,
        ] {
            assert!(t.ingest(line).is_empty(), "should ignore: {line}");
        }
    }

    #[test]
    fn golden_full_turn_read_edit() {
        let raw = include_str!("testdata/turn_read_edit.jsonl");
        let mut t = EchoesTranslator::new();
        let mut evs = Vec::new();
        for line in raw.lines() {
            evs.extend(t.ingest(line));
        }

        let session_inits = evs
            .iter()
            .filter(|e| matches!(e, EchoesEvent::SessionInit { .. }))
            .count();
        let tool_calls: Vec<&str> = evs
            .iter()
            .filter_map(|e| match e {
                EchoesEvent::ToolCall { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        let has_thought = evs
            .iter()
            .any(|e| matches!(e, EchoesEvent::ThoughtChunk { .. }));
        let text: String = evs
            .iter()
            .filter_map(|e| match e {
                EchoesEvent::MessageChunk { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        let turn_completed = evs
            .iter()
            .filter(|e| matches!(e, EchoesEvent::TurnCompleted { .. }))
            .count();
        let updates = evs
            .iter()
            .filter(|e| matches!(e, EchoesEvent::ToolCallUpdate { .. }))
            .count();

        assert_eq!(session_inits, 1, "init は 1 回");
        assert_eq!(
            tool_calls,
            vec!["Read", "Edit"],
            "Read→Edit の順で tool_call"
        );
        assert!(has_thought, "thinking chunk がある");
        assert!(updates >= 2, "tool_result が 2 件以上");
        assert!(
            text.to_lowercase().contains("done"),
            "最終 text に done を含む: {text:?}"
        );
        assert_eq!(turn_completed, 1, "turn_completed は 1 回");

        let ctx = evs.iter().find_map(|e| match e {
            EchoesEvent::TurnCompleted {
                context_tokens,
                context_window,
                ..
            } => Some((*context_tokens, *context_window)),
            _ => None,
        });
        assert_eq!(ctx, Some((Some(38403), Some(200000))), "context ゲージ");

        let edit_input = evs.iter().find_map(|e| match e {
            EchoesEvent::ToolCall { name, input, .. } if name == "Edit" => Some(input),
            _ => None,
        });
        let edit_input = edit_input.expect("Edit tool_call がある");
        assert_eq!(edit_input.get("old_string").unwrap(), "line two");
        assert_eq!(edit_input.get("new_string").unwrap(), "LINE TWO");
        assert!(
            edit_input
                .get("file_path")
                .and_then(|p| p.as_str())
                .is_some_and(|p| p.ends_with("sample.txt")),
            "file_path が取れている"
        );
    }
}

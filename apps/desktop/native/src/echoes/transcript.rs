use std::path::PathBuf;

use serde_json::Value;

use super::event::EchoesEvent;
use super::translate::{plan_from_todowrite, tool_result_text};

const REPLAY_EVENT_CAP: usize = 800;

pub fn replay_events(session_id: &str) -> Vec<EchoesEvent> {
    replay_events_for(session_id, false)
}

pub fn replay_events_for(session_id: &str, in_flight: bool) -> Vec<EchoesEvent> {
    wrap_replay_events(body_events(session_id), in_flight)
}

pub fn body_events(session_id: &str) -> Vec<EchoesEvent> {
    let Some(path) = transcript_path(session_id) else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(&path) else {
        tracing::warn!("transcript 読込失敗 (replay skip): {}", path.display());
        return Vec::new();
    };
    cap_replay_events(events_from_lines(&raw))
}

fn cap_replay_events(mut events: Vec<EchoesEvent>) -> Vec<EchoesEvent> {
    if events.len() > REPLAY_EVENT_CAP {
        let drop = events.len() - REPLAY_EVENT_CAP;
        tracing::debug!("transcript replay: {drop} 件の古い event を切り詰め");
        events.drain(..drop);
    }
    events
}

fn wrap_replay_events(events: Vec<EchoesEvent>, in_flight: bool) -> Vec<EchoesEvent> {
    let events = cap_replay_events(events);
    let mut out = Vec::with_capacity(events.len() + 2);
    out.push(EchoesEvent::ReplayStart);
    out.extend(events);
    out.push(EchoesEvent::ReplayEnd { in_flight });
    out
}

fn transcript_path(session_id: &str) -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    let projects = PathBuf::from(home).join(".claude").join("projects");
    let file = format!("{session_id}.jsonl");
    for entry in std::fs::read_dir(&projects).ok()?.flatten() {
        let candidate = entry.path().join(&file);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn events_from_lines(raw: &str) -> Vec<EchoesEvent> {
    raw.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .flat_map(|v| line_to_events(&v))
        .collect()
}

fn line_to_events(v: &Value) -> Vec<EchoesEvent> {
    if v.get("isSidechain").and_then(Value::as_bool) == Some(true)
        || v.get("isMeta").and_then(Value::as_bool) == Some(true)
    {
        return Vec::new();
    }
    let Some(content) = v.pointer("/message/content") else {
        return Vec::new();
    };
    match v.get("type").and_then(Value::as_str) {
        Some("assistant") => assistant_events(content),
        Some("user") => user_events(content, is_human_prompt(v)),
        _ => Vec::new(),
    }
}

fn is_human_prompt(v: &Value) -> bool {
    match v.pointer("/origin/kind").and_then(Value::as_str) {
        Some(kind) => kind == "human",
        None => v.get("origin").is_none(),
    }
}

fn assistant_events(content: &Value) -> Vec<EchoesEvent> {
    let Some(blocks) = content.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for b in blocks {
        match b.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(text) = b.get("text").and_then(Value::as_str)
                    && !text.is_empty()
                {
                    out.push(EchoesEvent::MessageChunk {
                        text: text.to_string(),
                    });
                }
            }
            Some("thinking") => {
                if let Some(text) = b.get("thinking").and_then(Value::as_str)
                    && !text.is_empty()
                {
                    out.push(EchoesEvent::ThoughtChunk {
                        text: text.to_string(),
                    });
                }
            }
            Some("tool_use") => {
                let (Some(id), Some(name), Some(input)) = (
                    b.get("id").and_then(Value::as_str),
                    b.get("name").and_then(Value::as_str),
                    b.get("input"),
                ) else {
                    continue;
                };
                if name == "TodoWrite"
                    && let Some(plan) = plan_from_todowrite(input)
                {
                    out.push(plan);
                }
                out.push(EchoesEvent::ToolCall {
                    id: id.to_string(),
                    name: name.to_string(),
                    input: input.clone(),
                });
            }
            _ => {}
        }
    }
    out
}

fn user_events(content: &Value, is_human: bool) -> Vec<EchoesEvent> {
    match content {
        Value::String(s) => {
            if is_human {
                user_text_event(s).into_iter().collect()
            } else {
                Vec::new()
            }
        }
        Value::Array(blocks) => {
            let mut out = Vec::new();
            for b in blocks {
                match b.get("type").and_then(Value::as_str) {
                    Some("text") if is_human => {
                        if let Some(t) = b.get("text").and_then(Value::as_str) {
                            out.extend(user_text_event(t));
                        }
                    }
                    Some("tool_result") => {
                        let Some(tool_use_id) = b.get("tool_use_id").and_then(Value::as_str) else {
                            continue;
                        };
                        out.push(EchoesEvent::ToolCallUpdate {
                            tool_use_id: tool_use_id.to_string(),
                            content: b.get("content").map(tool_result_text).unwrap_or_default(),
                            is_error: b.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                        });
                    }
                    _ => {}
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

fn user_text_event(text: &str) -> Option<EchoesEvent> {
    let cleaned = strip_injected_blocks(text);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(EchoesEvent::UserMessage {
        text: trimmed.to_string(),
    })
}

fn strip_injected_blocks(text: &str) -> String {
    const TAGS: [&str; 7] = [
        "system-reminder",
        "task-notification",
        "command-name",
        "command-message",
        "command-args",
        "local-command-stdout",
        "local-command-caveat",
    ];
    let mut s = text.to_string();
    for tag in TAGS {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        while let Some(start) = s.find(&open) {
            let end = match s[start..].find(&close) {
                Some(rel) => start + rel + close.len(),
                None => s.len(),
            };
            s.replace_range(start..end, "");
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assistant_blocks_map_to_events() {
        let line = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"考え中"},{"type":"text","text":"やります"},{"type":"tool_use","id":"tu_1","name":"Bash","input":{"command":"ls"}}]}}"#;
        let ev = events_from_lines(line);
        assert_eq!(
            ev,
            vec![
                EchoesEvent::ThoughtChunk {
                    text: "考え中".into()
                },
                EchoesEvent::MessageChunk {
                    text: "やります".into()
                },
                EchoesEvent::ToolCall {
                    id: "tu_1".into(),
                    name: "Bash".into(),
                    input: serde_json::json!({"command":"ls"}),
                },
            ]
        );
    }

    #[test]
    fn todowrite_derives_plan_before_toolcall() {
        let line = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_2","name":"TodoWrite","input":{"todos":[{"content":"A","status":"completed","activeForm":"Aing"}]}}]}}"#;
        let ev = events_from_lines(line);
        assert!(matches!(ev[0], EchoesEvent::Plan { .. }), "{ev:?}");
        assert!(matches!(ev[1], EchoesEvent::ToolCall { .. }));
    }

    #[test]
    fn user_string_and_tool_result_map() {
        let lines = concat!(
            r#"{"type":"user","message":{"role":"user","content":"こんにちは"}}"#,
            "\n",
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_1","content":"ok","is_error":false}]}}"#
        );
        let ev = events_from_lines(lines);
        assert_eq!(
            ev,
            vec![
                EchoesEvent::UserMessage {
                    text: "こんにちは".into()
                },
                EchoesEvent::ToolCallUpdate {
                    tool_use_id: "tu_1".into(),
                    content: "ok".into(),
                    is_error: false,
                },
            ]
        );
    }

    #[test]
    fn noise_lines_are_dropped() {
        let lines = concat!(
            r#"{"type":"user","isSidechain":true,"message":{"role":"user","content":"subagent"}}"#,
            "\n",
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"meta"}}"#,
            "\n",
            r#"{"type":"attachment","attachment":{}}"#,
            "\n",
            r#"{"type":"system","subtype":"hook"}"#,
            "\n",
            r#"{"type":"queue-operation","operation":"x"}"#
        );
        assert_eq!(events_from_lines(lines), Vec::new());
    }

    #[test]
    fn injected_blocks_are_stripped() {
        let only_injection = r#"{"type":"user","message":{"role":"user","content":"<system-reminder>\nnoise\n</system-reminder>"}}"#;
        assert_eq!(events_from_lines(only_injection), Vec::new());

        let mixed = r#"{"type":"user","message":{"role":"user","content":"<system-reminder>noise</system-reminder>本題です"}}"#;
        assert_eq!(
            events_from_lines(mixed),
            vec![EchoesEvent::UserMessage {
                text: "本題です".into()
            }]
        );
    }

    #[test]
    fn unterminated_injection_is_stripped_to_end() {
        let s = strip_injected_blocks("本題<system-reminder>切れた注入");
        assert_eq!(s.trim(), "本題");
    }

    #[test]
    fn image_block_is_ignored() {
        let line = r#"{"type":"user","message":{"role":"user","content":[{"type":"image","source":{}},{"type":"text","text":"見て"}]}}"#;
        assert_eq!(
            events_from_lines(line),
            vec![EchoesEvent::UserMessage {
                text: "見て".into()
            }]
        );
    }

    #[test]
    fn malformed_line_does_not_abort() {
        let lines = concat!(
            "not json\n",
            r#"{"type":"user","message":{"role":"user","content":"生きてる"}}"#
        );
        assert_eq!(
            events_from_lines(lines),
            vec![EchoesEvent::UserMessage {
                text: "生きてる".into()
            }]
        );
    }

    #[test]
    fn non_human_origin_user_lines_are_not_speech() {
        let task_notif = r#"{"type":"user","origin":{"kind":"task-notification"},"message":{"role":"user","content":"<task-notification>done</task-notification>"}}"#;
        assert_eq!(events_from_lines(task_notif), Vec::new());

        let slash = r#"{"type":"user","origin":{"kind":"slash-command"},"message":{"role":"user","content":"<command-name>/model</command-name>"}}"#;
        assert_eq!(events_from_lines(slash), Vec::new());

        let human = r#"{"type":"user","origin":{"kind":"human"},"message":{"role":"user","content":"やって"}}"#;
        assert_eq!(
            events_from_lines(human),
            vec![EchoesEvent::UserMessage {
                text: "やって".into()
            }]
        );
    }

    #[test]
    fn tool_result_survives_origin_gate() {
        let line = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_9","content":"out"}]}}"#;
        assert_eq!(
            events_from_lines(line),
            vec![EchoesEvent::ToolCallUpdate {
                tool_use_id: "tu_9".into(),
                content: "out".into(),
                is_error: false,
            }]
        );
    }

    #[test]
    fn redacted_thinking_produces_no_event() {
        let line = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"","signature":"EooFCok"},{"type":"text","text":"本文"}]}}"#;
        assert_eq!(
            events_from_lines(line),
            vec![EchoesEvent::MessageChunk {
                text: "本文".into()
            }]
        );
    }

    #[test]
    fn replay_events_without_transcript_returns_paired_markers() {
        let ev = replay_events("00000000-0000-4000-8000-000000000000");
        assert_eq!(
            ev,
            vec![
                EchoesEvent::ReplayStart,
                EchoesEvent::ReplayEnd { in_flight: false },
            ]
        );
    }

    #[test]
    fn wrap_replay_events_appends_replay_end_with_in_flight_state() {
        let body = events_from_lines(
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"完了済み応答"}]}}"#,
        );
        assert_eq!(
            wrap_replay_events(body.clone(), false),
            vec![
                EchoesEvent::ReplayStart,
                EchoesEvent::MessageChunk {
                    text: "完了済み応答".into()
                },
                EchoesEvent::ReplayEnd { in_flight: false },
            ]
        );
        assert_eq!(
            wrap_replay_events(body, true).last(),
            Some(&EchoesEvent::ReplayEnd { in_flight: true })
        );
    }
}

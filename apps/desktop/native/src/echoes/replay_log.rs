use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use super::event::EchoesEvent;
use super::workspace;

/// 1 session あたりのログ上限の目安。turn 境界の [`truncate_conversation`] でこれを超えた分を
/// 古い方（先頭）から捨てる。会話の replay なので直近だけ残れば十分（VP と同値 2MiB）。
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;

static WRITE_LOCK: Mutex<()> = Mutex::new(());

pub fn should_record(event: &EchoesEvent) -> bool {
    !matches!(
        event,
        EchoesEvent::Error { .. }
            | EchoesEvent::EngineExited { .. }
            | EchoesEvent::ReplayStart
            | EchoesEvent::ReplayEnd { .. }
            | EchoesEvent::McpStatus { .. }
            | EchoesEvent::CodexRequests { .. }
            | EchoesEvent::CodexQueue { .. }
            | EchoesEvent::CodexConfig { .. }
            | EchoesEvent::CodexResponse { .. }
            | EchoesEvent::CodexPermissionState { .. }
            | EchoesEvent::CodexPermissionApplied { .. }
            | EchoesEvent::SubagentTask { .. }
            | EchoesEvent::SubagentMessage { .. }
            | EchoesEvent::Question { .. }
    )
}

#[cfg(test)]
fn path_in(base: &std::path::Path, project_id: &str) -> PathBuf {
    base.join(project_id).join("sessions").join("replay.jsonl")
}

#[cfg(test)]
fn append_in(base: &std::path::Path, project_id: &str, event: &EchoesEvent) -> std::io::Result<()> {
    let _guard = WRITE_LOCK.lock().expect("replay log write lock");
    let path = path_in(base, project_id);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut line = serde_json::to_string(event).map_err(std::io::Error::other)?;
    line.push('\n');
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(line.as_bytes())
}

#[cfg(test)]
fn load_in(base: &std::path::Path, project_id: &str) -> Vec<EchoesEvent> {
    let Ok(content) = std::fs::read_to_string(path_in(base, project_id)) else {
        return Vec::new();
    };
    content
        .lines()
        .filter_map(|line| serde_json::from_str::<EchoesEvent>(line).ok())
        .collect()
}

#[cfg(test)]
fn clear_in(base: &std::path::Path, project_id: &str) -> std::io::Result<()> {
    let _guard = WRITE_LOCK.lock().expect("replay log write lock");
    match std::fs::remove_file(path_in(base, project_id)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

#[cfg(test)]
fn truncate_if_needed_in(
    base: &std::path::Path,
    project_id: &str,
    max_bytes: u64,
) -> std::io::Result<()> {
    let _guard = WRITE_LOCK.lock().expect("replay log write lock");
    let path = path_in(base, project_id);
    let len = match std::fs::metadata(&path) {
        Ok(m) => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if len <= max_bytes {
        return Ok(());
    }

    let data = std::fs::read(&path)?;
    let mut line_starts = vec![0usize];
    for (i, &b) in data.iter().enumerate() {
        if b == b'\n' && i + 1 < data.len() {
            line_starts.push(i + 1);
        }
    }
    // 末尾の行は必ず残す（単一行が上限超でも最新を捨てない）。そこから遡り、合計が max_bytes に
    // 収まる限り古い行も残す（= 最小の start を選ぶ = 直近を最大限保持）。
    let mut start = *line_starts.last().unwrap_or(&0);
    for &s in line_starts.iter().rev() {
        if (data.len() - s) as u64 <= max_bytes {
            start = s;
        } else {
            break;
        }
    }
    std::fs::write(&path, &data[start..])
}

fn conversation_path(project: &str, key: Option<&str>) -> std::io::Result<PathBuf> {
    match key {
        None => Ok(workspace::replay_log_path(project)),
        Some(key) => {
            let id = uuid::Uuid::parse_str(key)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            Ok(workspace::sessions_dir(project).join(format!("{id}.jsonl")))
        }
    }
}

pub fn append_conversation(
    project: &str,
    key: Option<&str>,
    event: &EchoesEvent,
) -> std::io::Result<()> {
    let path = conversation_path(project, key)?;
    let _guard = WRITE_LOCK.lock().expect("replay log write lock");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut line = serde_json::to_string(event).map_err(std::io::Error::other)?;
    line.push('\n');
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(line.as_bytes())
}

pub fn load_conversation(project: &str, key: Option<&str>) -> std::io::Result<Vec<EchoesEvent>> {
    let content = match std::fs::read_to_string(conversation_path(project, key)?) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(content
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect())
}

pub fn truncate_conversation(project: &str, key: Option<&str>) -> std::io::Result<()> {
    let path = conversation_path(project, key)?;
    let _guard = WRITE_LOCK.lock().expect("replay log write lock");
    let len = match std::fs::metadata(&path) {
        Ok(m) => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if len <= MAX_BYTES {
        return Ok(());
    }
    let data = std::fs::read(&path)?;
    let mut line_starts = vec![0usize];
    for (i, &b) in data.iter().enumerate() {
        if b == b'\n' && i + 1 < data.len() {
            line_starts.push(i + 1);
        }
    }
    let mut start = *line_starts.last().unwrap_or(&0);
    for &s in line_starts.iter().rev() {
        if (data.len() - s) as u64 <= MAX_BYTES {
            start = s;
        } else {
            break;
        }
    }
    std::fs::write(&path, &data[start..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(text: &str) -> EchoesEvent {
        EchoesEvent::MessageChunk {
            text: text.to_string(),
        }
    }

    fn turn() -> EchoesEvent {
        EchoesEvent::TurnCompleted {
            session_id: "s".to_string(),
            cost_usd: None,
            context_tokens: None,
            context_window: None,
        }
    }

    #[test]
    fn interrupted_codex_body_survives_replay_without_completed_item() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let project = "0198f3a2-0000-7000-8000-00000000000a";
        let events = vec![
            EchoesEvent::UserMessage {
                text: "数字を順に書いて".into(),
            },
            EchoesEvent::CodexMessage {
                item_id: "turn/message".into(),
                text: "1\n2\n".into(),
                questions: vec![],
                append: true,
            },
            EchoesEvent::CodexMessage {
                item_id: "turn/message".into(),
                text: "3\n".into(),
                questions: vec![],
                append: true,
            },
            turn(),
        ];
        for event in &events {
            if should_record(event) {
                append_in(tmp.path(), project, event).expect("record replay event");
            }
        }
        assert_eq!(
            load_in(tmp.path(), project),
            events,
            "停止までに表示した本文を、completed が無い turn でも残す"
        );
    }

    #[test]
    fn append_and_load_roundtrip_preserves_order() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let a = "0198f3a2-0000-7000-8000-00000000000a";
        let b = "0198f3a2-0000-7000-8000-00000000000b";
        append_in(tmp.path(), a, &chunk("hello ")).expect("append 1");
        append_in(tmp.path(), a, &chunk("world")).expect("append 2");
        append_in(tmp.path(), a, &turn()).expect("append 3");

        let events = load_in(tmp.path(), a);
        assert_eq!(events, vec![chunk("hello "), chunk("world"), turn()]);

        assert!(load_in(tmp.path(), b).is_empty());
    }

    #[test]
    fn load_skips_corrupt_lines() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let id = "0198f3a2-0000-7000-8000-00000000000a";
        append_in(tmp.path(), id, &chunk("good1")).expect("append");
        let path = path_in(tmp.path(), id);
        {
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .expect("open");
            f.write_all(b"not json at all\n").expect("write garbage");
            f.write_all(b"{\"kind\":\"message_chunk\",\"text\":\"good2\"}\n")
                .expect("write good2");
            f.write_all(b"{\"kind\":\"message_chunk\",\"text\":\"par")
                .expect("write partial");
        }
        let events = load_in(tmp.path(), id);
        assert_eq!(
            events,
            vec![chunk("good1"), chunk("good2")],
            "壊れた行と partial 末尾行を除いて読める分だけ返す"
        );
    }

    #[test]
    fn clear_removes_and_is_idempotent() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let id = "0198f3a2-0000-7000-8000-00000000000a";
        append_in(tmp.path(), id, &chunk("x")).expect("append");
        clear_in(tmp.path(), id).expect("clear");
        assert!(load_in(tmp.path(), id).is_empty());
        clear_in(tmp.path(), id).expect("二重 clear は Ok");
    }

    #[test]
    fn truncate_keeps_trailing_complete_lines() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let id = "0198f3a2-0000-7000-8000-00000000000a";
        for i in 0..10 {
            append_in(tmp.path(), id, &chunk(&format!("msg-{i:02}"))).expect("append");
        }
        let before = load_in(tmp.path(), id);
        assert_eq!(before.len(), 10);

        truncate_if_needed_in(tmp.path(), id, 100).expect("truncate");
        let after = load_in(tmp.path(), id);

        assert!(after.len() < before.len(), "上限超過で古い行が捨てられる");
        assert!(!after.is_empty(), "最低 1 行は残る");
        assert_eq!(
            after.last(),
            Some(&chunk("msg-09")),
            "残るのは末尾側（最新）"
        );
        let path = path_in(tmp.path(), id);
        assert!(std::fs::metadata(&path).expect("meta").len() <= 100);

        let n = after.len();
        truncate_if_needed_in(tmp.path(), id, 100).expect("truncate again");
        assert_eq!(load_in(tmp.path(), id).len(), n);
        truncate_if_needed_in(tmp.path(), "0198f3a2-0000-7000-8000-0000000000ff", 100)
            .expect("不在は no-op");
    }

    #[test]
    fn truncate_keeps_last_line_even_if_over_limit() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let id = "0198f3a2-0000-7000-8000-00000000000a";
        append_in(tmp.path(), id, &chunk("old")).expect("append old");
        append_in(tmp.path(), id, &chunk(&"z".repeat(500))).expect("append big");
        truncate_if_needed_in(tmp.path(), id, 100).expect("truncate");
        let after = load_in(tmp.path(), id);
        assert_eq!(after.len(), 1, "最新の 1 行だけ残る");
        assert_eq!(after[0], chunk(&"z".repeat(500)));
    }
}

#[cfg(test)]
mod conversation_tests {
    use super::*;
    #[test]
    fn conversation_logs_are_isolated_from_each_other_and_legacy() {
        let tmp = tempfile::tempdir().unwrap();
        let mut counts = Vec::new();
        workspace::with_env_root(tmp.path(), || {
            let a = uuid::Uuid::now_v7().to_string();
            let b = uuid::Uuid::now_v7().to_string();
            for key in [None, Some(a.as_str()), Some(b.as_str())] {
                append_conversation(
                    "p",
                    key,
                    &EchoesEvent::UserMessage {
                        text: "hello".into(),
                    },
                )
                .unwrap();
            }
            for key in [None, Some(a.as_str()), Some(b.as_str())] {
                counts.push(load_conversation("p", key).unwrap().len());
            }
        });
        assert_eq!(counts, vec![1, 1, 1]);
    }

    #[test]
    fn should_record_excludes_transient_exit_and_replay_framing() {
        assert!(!should_record(&EchoesEvent::EngineExited {
            message: "idle".into(),
        }));
        assert!(!should_record(&EchoesEvent::ReplayStart));
        assert!(!should_record(&EchoesEvent::ReplayEnd { in_flight: false }));
        assert!(!should_record(&EchoesEvent::Error {
            message: "err".into(),
        }));
        assert!(should_record(&EchoesEvent::MessageChunk {
            text: "ok".into(),
        }));
    }
}

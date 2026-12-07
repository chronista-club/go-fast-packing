//! per-project の EchoesEvent 追記ログ（disk 永続、transcript を持たない engine の replay 源）
//!
//! VP `echoes/replay_log.rs`（#789）の移植を Project 軸へ更新。key は **project_id（uuid）**。
//!
//! ## なぜ要るか（VP dogfood で発見した穴の継承）
//!
//! 会話復元（replay-on-attach）は claude では transcript(jsonl) を SSOT に再生する
//! （[`super::transcript`]）。だが codex は parse 安全な transcript を持たない
//! （rollout は形式移行中で直 parse は危険）。そのまま attach すると復元材料が無く、
//! プロジェクト切替・アプリ再起動で会話が消える。そこで **GFP が配信した EchoesEvent を
//! per-project に disk 記録**し、transcript を持たない engine の replay 源にする。
//!
//! ## 設計原則（VP と同系統）
//!
//! - 置き場: `<workspace>/projects/<project_id>/sessions/replay.jsonl`
//!   （[`super::workspace::replay_log_path`]）。**sanitize / hash は不要** — 親が uuid で一意
//!   （#51 の「日本語プロジェクト名が sanitize 縮退して衝突」という bug クラスは、identity を
//!   path から降ろしたことで構造的に消滅した）。
//! - **1 行 1 event の JSONL**（[`EchoesEvent`] を serde でそのまま）。壊れた行は読み時に skip
//!   （partial 末尾行 = クラッシュ時の書きかけも黙って落とす）
//! - **claude は書かない**: transcript が SSOT なので二重化しない（tap は codex のみ）
//! - **Error は書かない**: 一時状態で会話内容ではない（再 attach で蘇ると紛らわしい）
//! - **Codex 本文は delta も書く**: 停止時は completed が届かない。全文が届いた場合は
//!   replay の reducer が同じ item の delta を置き換える
//! - 上限は turn 境界でのみ制御（[`truncate_if_needed`]、末尾側の完全な行を残して先頭から捨てる）
//! - 書き手 = app.rs の pump tap / user 発話は submit 成功後（`UserMessage`）。
//!   破棄は project remove に配線
//!
//! data / calculations / actions:
//! - actions: append / load / clear / truncate（disk I/O。path は [`super::workspace`] が計算）

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use super::event::EchoesEvent;
use super::workspace;

/// 1 session あたりのログ上限の目安。turn 境界の [`truncate_if_needed`] でこれを超えた分を
/// 古い方（先頭）から捨てる。会話の replay なので直近だけ残れば十分（VP と同値 2MiB）。
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// write 系（append / truncate / clear）を直列化する lock。
///
/// 書き手が **pump task（配信 tap）と echoes_submit task（user 発話）の 2 系統**に跨るため、
/// truncate の read-modify-write（非 atomic な全書き換え）と append が交錯すると追記が
/// 消える lost-update が起きうる（レビュー Purple Haze #2）。write を 1 点で直列化して塞ぐ。
/// 短命な同期 I/O のみを守る（await を跨がない）ので std Mutex で足りる。
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// pump が配信する event のうち、会話の再表示に必要なものを記録する。
pub fn should_record(event: &EchoesEvent) -> bool {
    !matches!(
        event,
        EchoesEvent::Error { .. }
            | EchoesEvent::McpStatus { .. }
            | EchoesEvent::CodexRequests { .. }
            | EchoesEvent::CodexQueue { .. }
            | EchoesEvent::CodexConfig { .. }
            | EchoesEvent::CodexResponse { .. }
            | EchoesEvent::CodexPermissionState { .. }
            | EchoesEvent::CodexPermissionApplied { .. }
    )
}

/// project_id の replay log file path。base（本番 = [`workspace::projects_dir`] 由来）は
/// [`workspace::replay_log_path`] が計算する。テストは `path_in` で base を注入する。
fn path_in(base: &std::path::Path, project_id: &str) -> PathBuf {
    // テスト用の base 注入形（本番 path と同じ `<base>/<id>/sessions/replay.jsonl` 構造を作る）。
    base.join(project_id).join("sessions").join("replay.jsonl")
}

/// 1 event を JSONL 1 行として追記する（親 dir 自動作成）。
pub fn append_in(
    base: &std::path::Path,
    project_id: &str,
    event: &EchoesEvent,
) -> std::io::Result<()> {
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

/// 全行を読んで [`EchoesEvent`] 列に戻す。file 不在 / 全体が非 UTF-8 は空。
///
/// **壊れた行は skip**（JSON parse 不能 / 末尾の書きかけ partial 行）。replay 源が部分破損して
/// いても、読める分だけで会話を復元する方が「読めないから全滅」より復旧可能性が高い。
pub fn load_in(base: &std::path::Path, project_id: &str) -> Vec<EchoesEvent> {
    let Ok(content) = std::fs::read_to_string(path_in(base, project_id)) else {
        return Vec::new();
    };
    content
        .lines()
        .filter_map(|line| serde_json::from_str::<EchoesEvent>(line).ok())
        .collect()
}

/// ログを消す（file 削除、不在は no-op）。project remove の破棄配線が呼ぶ。
pub fn clear_in(base: &std::path::Path, project_id: &str) -> std::io::Result<()> {
    let _guard = WRITE_LOCK.lock().expect("replay log write lock");
    match std::fs::remove_file(path_in(base, project_id)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// file が `max_bytes` を超えていたら、**末尾側の完全な行だけ**を残して先頭から捨てる（rewrite）。
///
/// - 呼び出しは **turn 境界のみ**（`TurnCompleted` 書き込み後）。サイズ制御コストを
///   turn 頻度に抑える（append の度に走らせない）
/// - 切り口は必ず行境界（`\n` の直後）= 半端な JSON 断片を残さない
/// - 単一行が `max_bytes` を超える極端ケースでも、最低 1 行（最新の完全な行）は残す
pub fn truncate_if_needed_in(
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

    // 各行の開始 offset（0 と、末尾以外の `\n` の次の位置）を集める。append は必ず `\n` で
    // 終端するので、全 byte は完全な行の連なり = 半端な断片は残っていない前提で切れる。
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

// ---- 本番 base（workspace）での wrapper ----
//
// 本番 path は `<workspace>/projects/<id>/sessions/replay.jsonl`。テスト用の base 注入形
// （`path_in`）とは path 構築の起点が違うだけで、file レイアウトは同一。本番 wrapper は
// workspace の絶対 path を直に使うため、`path_in` を経由せず [`workspace::replay_log_path`] を引く。

/// 本番 base での append（pump tap / submit 成功時の user 発話記録から呼ぶ）。
pub fn append(project_id: &str, event: &EchoesEvent) -> std::io::Result<()> {
    append_conversation(project_id, None, event)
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

/// 本番 base での load（attach の replay 源読みから呼ぶ）。
pub fn load(project_id: &str) -> Vec<EchoesEvent> {
    load_conversation(project_id, None).unwrap_or_default()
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

/// 本番 base での clear（project remove から呼ぶ）。
pub fn clear(project_id: &str) -> std::io::Result<()> {
    let _guard = WRITE_LOCK.lock().expect("replay log write lock");
    match std::fs::remove_file(workspace::replay_log_path(project_id)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// 本番 base での truncate（pump tap が TurnCompleted 境界で呼ぶ）。
pub fn truncate_if_needed(project_id: &str) -> std::io::Result<()> {
    truncate_conversation(project_id, None)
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
    // memory: 設計記録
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

    /// 停止した turn は item/completed が無くても、配信済み本文を disk から復元できる。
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

    /// append → load の roundtrip（順序保存）。別 project は独立。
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

        // 別 project は独立（混ざらない）。
        assert!(load_in(tmp.path(), b).is_empty());
    }

    /// 壊れた行は skip し、読める行だけ返す（partial 末尾行も落ちる）。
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
            // 末尾の書きかけ partial 行（改行なし）。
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

    /// clear は file を消し、冪等（未記録の clear も Ok）。load は空に戻る。
    #[test]
    fn clear_removes_and_is_idempotent() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let id = "0198f3a2-0000-7000-8000-00000000000a";
        append_in(tmp.path(), id, &chunk("x")).expect("append");
        clear_in(tmp.path(), id).expect("clear");
        assert!(load_in(tmp.path(), id).is_empty());
        clear_in(tmp.path(), id).expect("二重 clear は Ok");
    }

    /// truncate: 上限超で末尾側の完全な行を残し、先頭から行境界で捨てる。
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

        // 上限以内なら no-op（減らない）。不在 file の truncate も Ok。
        let n = after.len();
        truncate_if_needed_in(tmp.path(), id, 100).expect("truncate again");
        assert_eq!(load_in(tmp.path(), id).len(), n);
        truncate_if_needed_in(tmp.path(), "0198f3a2-0000-7000-8000-0000000000ff", 100)
            .expect("不在は no-op");
    }

    /// 単一行が上限を超えても最新 1 行は残す（会話の最新を捨てない）。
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
    // 設計記録: 新旧会話のログが混ざらず、旧固定ログも読める。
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
}

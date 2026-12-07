//! アプリ設定と過去会話の閲覧。liveのイベント経路へ履歴を流さない。
use super::{EchoesRuntime, UserEvent};
use crate::echoes::{EchoesEvent, EngineKind, ProjectStore, replay_log, transcript};
use std::sync::{Arc, Mutex};
use tao::event_loop::EventLoopProxy;

const DISCLAIMER_MARKER_FILE: &str = "disclaimer-accepted.v1";

pub(super) fn is_disclaimer_accepted() -> bool {
    crate::echoes::workspace::root()
        .join(DISCLAIMER_MARKER_FILE)
        .is_file()
}

pub(super) fn accept_disclaimer() {
    let root = crate::echoes::workspace::root();
    if std::fs::create_dir_all(&root).is_ok() {
        let _ = std::fs::write(root.join(DISCLAIMER_MARKER_FILE), b"1\n");
    }
}

pub(super) async fn settings(
    request_id: String,
    engine: Option<EngineKind>,
    theme: Option<String>,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let (selected, theme, error) = {
        let mut rt = runtime.lock().await;
        let error = match (engine, theme) {
            (_, Some(theme)) => rt
                .preferences
                .save_theme(theme)
                .err()
                .map(|e| format!("テーマを保存できませんでした: {e}")),
            (Some(engine), None) => rt
                .preferences
                .save(engine)
                .err()
                .map(|e| format!("Agent の設定を保存できませんでした: {e}")),
            (None, None) => {
                rt.preferences = crate::echoes::preferences::Preferences::load(
                    crate::echoes::workspace::root().join("settings.kdl"),
                    rt.preferences.engine,
                );
                rt.preferences.error.clone()
            }
        };
        (rt.preferences.engine, rt.preferences.theme.clone(), error)
    };
    let installed = tokio::task::spawn_blocking(|| {
        serde_json::json!({
            "claude": crate::echoes::claude_path::is_installed(),
            "codex": crate::echoes::codex_host::is_installed(),
            "agy": crate::echoes::agy_host::is_installed(),
        })
    })
    .await;
    let (installed, error) = match installed {
        Ok(found) => (found, error),
        Err(e) => (
            serde_json::Value::Null,
            Some(format!("Agent の検出に失敗しました: {e}")),
        ),
    };
    let disclaimer_accepted = is_disclaimer_accepted();
    emit(
        "gfp:ai-settings",
        serde_json::json!({
            "request_id": request_id,
            "engine": selected,
            "theme": theme,
            "error": error,
            "installed": installed,
            "disclaimer_accepted": disclaimer_accepted,
        }),
        proxy,
    );
}

pub(super) async fn history(
    project_id: String,
    key: Option<String>,
    request_id: String,
    store: &Arc<Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let store = store.clone();
    let project = project_id.clone();
    let selected = key.clone();
    let outcome = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let conversations = {
            let store = store
                .lock()
                .map_err(|_| anyhow::anyhow!("案件情報を読めません"))?;
            anyhow::ensure!(store.view(&project).is_some(), "案件が見つかりません");
            store.conversations(&project)
        };
        let entries: Vec<_> = conversations
            .iter()
            .skip(1)
            .map(|s| {
                serde_json::json!({
                    "key":s.key.as_deref().unwrap_or("legacy"),
                    "engine":s.engine.as_deref().unwrap_or("claude"),
                    "last_active_ms":s.last_active_ms,
                })
            })
            .collect();
        let mut body = serde_json::json!({"entries":entries,"events":null,"engine":null});
        if let Some(key) = selected {
            let session = conversations
                .iter()
                .skip(1)
                .find(|s| s.key.as_deref().unwrap_or("legacy") == key)
                .ok_or_else(|| anyhow::anyhow!("会話が見つかりません"))?;
            let engine = session
                .engine
                .as_deref()
                .and_then(EngineKind::parse)
                .unwrap_or_default();
            let events = match engine {
                EngineKind::Claude => transcript::replay_events(&session.id),
                EngineKind::Codex | EngineKind::Agy => {
                    replay_log::load_conversation(&project, session.key.as_deref())?
                }
            };
            // 過去の承認要求・実行状態はUIへ運ばない。
            let events: Vec<_> = events
                .into_iter()
                .filter(|ev| {
                    !matches!(
                        ev,
                        EchoesEvent::PermissionRequest { .. }
                            | EchoesEvent::PermissionCancelled { .. }
                            | EchoesEvent::CodexRequests { .. }
                            | EchoesEvent::CodexResponse { .. }
                    )
                })
                .collect();
            body["events"] = serde_json::to_value(events)?;
            body["engine"] = serde_json::to_value(engine)?;
        }
        Ok(body)
    })
    .await
    .map_err(anyhow::Error::from)
    .and_then(|r| r);
    let mut body = match outcome {
        Ok(body) => body,
        Err(e) => serde_json::json!({"error":format!("会話履歴を読めませんでした: {e}")}),
    };
    body["project_id"] = serde_json::json!(project_id);
    body["request_id"] = serde_json::json!(request_id);
    body["key"] = serde_json::json!(key);
    emit("gfp:conversation-history", body, proxy);
}
fn emit(name: &str, detail: serde_json::Value, proxy: &EventLoopProxy<UserEvent>) {
    let _ = proxy.send_event(UserEvent::Eval(format!(
        "window.dispatchEvent(new CustomEvent({name:?},{{detail:{detail}}}));"
    )));
}

pub(super) fn emit_busy(project_id: &str, busy: bool, proxy: &EventLoopProxy<UserEvent>) {
    emit(
        "gfp:conversation-status",
        serde_json::json!({"project_id":project_id,"busy":busy}),
        proxy,
    );
}

/// 保存が成功してから旧hostを退役させる。submitと同じruntime lockで直列化する。
pub(super) async fn new_conversation(
    project_id: String,
    key: String,
    request_id: String,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let mut rt = runtime.lock().await;
    let result = store
        .lock()
        .map_err(|_| anyhow::anyhow!("案件情報を読めません"))
        .and_then(|mut s| {
            create_conversation_if_idle(&mut s, &project_id, &key, rt.activity.is_busy(&project_id))
        });
    if result.is_ok() {
        rt.activity.retire_host(&project_id);
        if let Some(mut host) = rt.pool.remove(&project_id) {
            host.stop().await;
        }
        rt.spawned_models.remove(&project_id);
        if let Ok(s) = store.lock() {
            let _ = proxy.send_event(UserEvent::Eval(super::echoes_sessions_to_js(
                &rt.active_project_id,
                &s,
            )));
        }
        let _ = proxy.send_event(UserEvent::Eval(super::echoes_event_to_js(
            &project_id,
            &EchoesEvent::ReplayStart,
        )));
        emit_busy(&project_id, false, proxy);
    }
    emit(
        "gfp:new-conversation",
        serde_json::json!({
            "project_id":project_id, "request_id":request_id, "error":result.err().map(|e| e.to_string())
        }),
        proxy,
    );
}

fn create_conversation_if_idle(
    store: &mut ProjectStore,
    project: &str,
    key: &str,
    busy: bool,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        !busy,
        "処理中です。完了または停止してから新しい会話を始めてください"
    );
    store.new_conversation(project, key)
}

#[cfg(test)]
mod new_conversation_tests {
    use super::*;
    #[test]
    fn busy_conversation_cannot_be_replaced() {
        let temp = tempfile::tempdir().unwrap();
        crate::echoes::workspace::with_env_root(temp.path(), || {
            let mut store = ProjectStore::load();
            let id = store.create("案件", Some("codex"), None);
            store.record_session(&id, "running-thread");
            assert!(create_conversation_if_idle(&mut store, &id, "legacy", true).is_err());
            assert_eq!(store.view(&id).unwrap().session_id, "running-thread");
            assert_eq!(store.conversations(&id).len(), 1);
            create_conversation_if_idle(&mut store, &id, "legacy", false).unwrap();
            assert_eq!(store.conversations(&id).len(), 2);
        });
    }

    #[test]
    fn disclaimer_acceptance_persists_in_workspace_root() {
        let temp = tempfile::tempdir().unwrap();
        crate::echoes::workspace::with_env_root(temp.path(), || {
            assert!(!is_disclaimer_accepted());
            accept_disclaimer();
            assert!(is_disclaimer_accepted());
        });
    }
}

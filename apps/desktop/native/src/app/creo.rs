//! Creo設定のIPC。ネットワーク待機中は案件ストアをlockしない。
use super::{ProjectStore, UserEvent};
use crate::creo::{self, Action, Atlas, connection::Service};
use anyhow::{Result, anyhow, ensure};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tao::event_loop::EventLoopProxy;

fn directory(store: &ProjectStore, project: &str) -> Result<Option<PathBuf>> {
    if project.is_empty() {
        return Ok(None);
    }
    let view = store
        .view(project)
        .ok_or_else(|| anyhow!("案件が見つかりません"))?;
    ensure!(view.available, "案件フォルダが見つかりません");
    let path = view
        .case_dir
        .ok_or_else(|| anyhow!("案件フォルダが未設定です"))?
        .join("GFP");
    ensure!(path.is_dir(), "案件フォルダが見つかりません");
    Ok(Some(path))
}
pub(super) async fn handle(
    request_id: String,
    project_id: String,
    action: Action,
    store: Arc<Mutex<ProjectStore>>,
    proxy: EventLoopProxy<UserEvent>,
) {
    let view = match Service::new() {
        Ok(service) => execute(&project_id, action, &store, &service).await,
        Err(error) => ConnectionView {
            connected: false,
            atlases: Vec::new(),
            selected: None,
            error: Some(error.to_string()),
            case_error: None,
        },
    };
    let detail = serde_json::json!({"request_id":request_id,"project_id":project_id,
        "connected":view.connected,"atlases":view.atlases,"selected":view.selected,"error":view.error,"case_error":view.case_error});
    let _ = proxy.send_event(UserEvent::Eval(format!(
        "window.dispatchEvent(new CustomEvent('gfp:creo',{{detail:{detail}}}));"
    )));
}

struct ConnectionView {
    connected: bool,
    atlases: Vec<Atlas>,
    selected: Option<Atlas>,
    error: Option<String>,
    case_error: Option<String>,
}

// GUI通知と資格情報ストアの構築を外側に置き、同じ処理を一時案件で検証する。
async fn execute(
    project_id: &str,
    action: Action,
    store: &Mutex<ProjectStore>,
    service: &Service,
) -> ConnectionView {
    // 案件の読取失敗は、アプリ全体の認証操作を止めない。案件更新だけは厳格に拒否する。
    let context = (|| -> Result<_> {
        let guard = store.lock().map_err(|_| anyhow!("案件を読めません"))?;
        let target = directory(&guard, project_id)?;
        let selected = target
            .as_ref()
            .map(|path| creo::selection(path, project_id))
            .transpose()?
            .flatten();
        Ok((target, selected))
    })();
    let (target, mut selected, case_error) = match context {
        Ok((target, selected)) => (target, selected, None),
        Err(error) => (None, None, Some(error.to_string())),
    };
    let operation = async {
        if matches!(action, Action::Select { .. } | Action::Clear)
            && let Some(error) = &case_error
        {
            return Err(anyhow!(error.clone()));
        }
        match action {
            Action::Connect => Ok((true, service.connect().await?)),
            Action::Disconnect => {
                service.disconnect()?;
                Ok((false, Vec::new()))
            }
            Action::Check => Ok((true, service.check().await?)),
            Action::Select { atlas_id } => {
                let atlases = service.check().await?;
                let guard = store.lock().map_err(|_| anyhow!("案件を読めません"))?;
                ensure!(
                    directory(&guard, project_id)? == target,
                    "案件フォルダが変わりました。再確認してください"
                );
                let path = target
                    .as_ref()
                    .ok_or_else(|| anyhow!("案件を選んでください"))?;
                creo::save_selection(path, project_id, Some(&atlas_id), &atlases)?;
                selected = creo::selection(path, project_id)?;
                Ok((true, atlases))
            }
            Action::Clear => {
                let guard = store.lock().map_err(|_| anyhow!("案件を読めません"))?;
                ensure!(
                    directory(&guard, project_id)? == target,
                    "案件フォルダが変わりました。再確認してください"
                );
                let path = target
                    .as_ref()
                    .ok_or_else(|| anyhow!("案件を選んでください"))?;
                creo::save_selection(path, project_id, None, &[])?;
                selected = None;
                // 解除はオフラインでも可能。接続表示は次の再確認で確定する。
                Ok((false, Vec::new()))
            }
        }
    }
    .await;
    let (connected, atlases, error) = match operation {
        Ok((connected, atlases)) => (connected, atlases, None),
        Err(error) => (false, Vec::new(), Some(format!("{error}"))),
    };
    ConnectionView {
        connected,
        atlases,
        selected,
        error,
        case_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creo::connection::{Credential, CredentialStore};
    use crate::echoes::workspace;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct MemoryCredentials {
        clears: AtomicUsize,
        fail_clear: bool,
    }
    impl CredentialStore for MemoryCredentials {
        fn load(&self) -> Result<Option<Credential>> {
            Ok(None)
        }
        fn save(&self, _: &Credential) -> Result<()> {
            unreachable!("認証fixtureは資格情報を書き込まない")
        }
        fn clear(&self) -> Result<()> {
            self.clears.fetch_add(1, Ordering::SeqCst);
            ensure!(!self.fail_clear, "fixture clear failed");
            Ok(())
        }
    }
    fn with_case(
        test: impl FnOnce(&std::path::Path, &str, Mutex<ProjectStore>, &tokio::runtime::Runtime),
    ) {
        let root = tempfile::tempdir().unwrap();
        let case = root.path().join("case");
        std::fs::create_dir_all(&case).unwrap();
        workspace::with_env_root(&root.path().join("support"), || {
            let mut store = ProjectStore::load();
            let id = store.create("fixture", None, Some(case.clone()));
            assert!(case.join("GFP/project.kdl").is_file());
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            test(&case, &id, Mutex::new(store), &runtime);
        });
    }
    // 設計記録: GUI/Keychainを使わず、実処理の分岐順を確認する。
    #[test]
    fn disconnect_still_clears_credentials_when_case_is_unmounted() {
        with_case(|case, id, store, runtime| {
            let before = std::fs::read(case.join("GFP/project.kdl")).unwrap();
            let moved = case.with_file_name("unmounted");
            std::fs::rename(case, &moved).unwrap();
            let credentials = Arc::new(MemoryCredentials::default());
            let service = Service::for_test(credentials.clone(), case.with_extension("lock"));
            let reply = runtime.block_on(execute(id, Action::Disconnect, &store, &service));
            assert_eq!(credentials.clears.load(Ordering::SeqCst), 1);
            assert!(!reply.connected);
            assert!(reply.error.is_none());
            assert!(reply.case_error.is_some());
            assert_eq!(
                std::fs::read(moved.join("GFP/project.kdl")).unwrap(),
                before
            );
            assert!(!case.exists());
        });
    }
    #[test]
    fn disconnect_still_clears_credentials_when_case_preferences_are_corrupt() {
        with_case(|case, id, store, runtime| {
            let path = case.join("GFP/creo.kdl");
            std::fs::write(&path, "broken {{{").unwrap();
            let before = std::fs::read(&path).unwrap();
            let credentials = Arc::new(MemoryCredentials::default());
            let service = Service::for_test(credentials.clone(), case.with_extension("lock"));
            let reply = runtime.block_on(execute(id, Action::Disconnect, &store, &service));
            assert_eq!(credentials.clears.load(Ordering::SeqCst), 1);
            assert!(!reply.connected);
            assert!(reply.error.is_none());
            assert!(reply.case_error.is_some());
            assert_eq!(std::fs::read(&path).unwrap(), before);
        });
    }
    #[test]
    fn broken_case_does_not_mask_connection_status_but_still_blocks_case_updates() {
        with_case(|case, id, store, runtime| {
            let path = case.join("GFP/creo.kdl");
            std::fs::write(&path, "broken {{{").unwrap();
            let before = std::fs::read(&path).unwrap();
            let credentials = Arc::new(MemoryCredentials::default());
            let service = Service::for_test(credentials.clone(), case.with_extension("lock"));
            let reply = runtime.block_on(execute(id, Action::Check, &store, &service));
            assert_eq!(reply.error.as_deref(), Some("Creoに接続してください"));
            for action in [
                Action::Clear,
                Action::Select {
                    atlas_id: "atl_fixture".into(),
                },
            ] {
                let reply = runtime.block_on(execute(id, action, &store, &service));
                assert!(reply.error.is_some());
                assert_ne!(reply.error.as_deref(), Some("Creoに接続してください"));
                assert_eq!(std::fs::read(&path).unwrap(), before);
            }
            assert_eq!(credentials.clears.load(Ordering::SeqCst), 0);
        });
    }
    #[test]
    fn credential_clear_failure_is_not_reported_as_success() {
        with_case(|case, id, store, runtime| {
            let credentials = Arc::new(MemoryCredentials {
                fail_clear: true,
                ..Default::default()
            });
            let service = Service::for_test(credentials.clone(), case.with_extension("lock"));
            let reply = runtime.block_on(execute(id, Action::Disconnect, &store, &service));
            assert_eq!(credentials.clears.load(Ordering::SeqCst), 1);
            assert!(!reply.connected);
            assert_eq!(
                reply.error.as_deref(),
                Some("Creoの認証情報を削除できませんでした")
            );
        });
    }
}

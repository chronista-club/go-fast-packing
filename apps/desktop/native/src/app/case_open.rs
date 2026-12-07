//! Box / OS picker共通。検査と準備が成功するまで登録・attachしない。
use super::*;
use crate::case_setup::{self, OpenRequest};
static OPEN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(super) async fn open(
    request: OpenRequest,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let emit = |detail: serde_json::Value| {
        let _ = proxy.send_event(UserEvent::Eval(format!(
            "window.dispatchEvent(new CustomEvent('gfp:case-open',{{detail:{detail}}}));"
        )));
    };
    let request_id = request.request_id.clone();
    let Ok(_guard) = OPEN.try_lock() else {
        emit(
            serde_json::json!({"request_id":request_id,"error":"別の案件を準備中です。完了してから開いてください。"}),
        );
        return;
    };
    let result = tokio::task::spawn_blocking(
        move || -> anyhow::Result<(std::path::PathBuf, String, case_setup::Inspection, bool)> {
            let path = request.resolve()?;
            let checked = case_setup::inspect(&path)?;
            let name = request
                .name
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| {
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                });
            if checked.legacy && !request.convert {
                return Ok((path, name, checked, false));
            }
            let fingerprint = if request.convert {
                request
                    .fingerprint
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("変換前の確認が必要です"))?
            } else {
                &checked.fingerprint
            };
            case_setup::prepare(&path, &name, fingerprint, request.convert)?;
            Ok((path, name, checked, true))
        },
    )
    .await
    .unwrap_or_else(|error| Err(error.into()));
    match result {
        Err(error) => {
            emit(serde_json::json!({"request_id":request_id,"error":format!("{error:#}")}))
        }
        Ok((path, _, checked, false)) => emit(
            serde_json::json!({"request_id":request_id,"path":path,"legacy":true,"fingerprint":checked.fingerprint}),
        ),
        Ok((path, name, _, true)) => {
            let engine = runtime.lock().await.preferences.engine.as_str().to_owned();
            let prepared = crate::box_case::Prepared {
                name,
                path,
                reused: true,
            };
            let id = store
                .lock()
                .map_err(|_| "案件情報を読めません。".to_owned())
                .and_then(|mut store| prepared.register(&mut store, &engine));
            match id {
                Ok(id) => {
                    echoes_attach(id.clone(), runtime, store, proxy).await;
                    emit(
                        serde_json::json!({"request_id":request_id,"project_id":id,"path":prepared.path}),
                    );
                }
                Err(error) => emit(serde_json::json!({"request_id":request_id,"error":error})),
            }
        }
    }
}

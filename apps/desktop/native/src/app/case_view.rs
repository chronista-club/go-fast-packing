//! 案件表示のnative adapter。資料・工程・図面のI/OとUI通知をまとめる。
use super::UserEvent;
use crate::auth::PaneCommand;
use crate::echoes::{ProjectStore, workspace};
use crate::sources::SourcesLedger;
use crate::{estimate, pages, phases, sources};
use std::sync::Arc;
use tao::event_loop::EventLoopProxy;

const RENDER_CONCURRENCY: usize = 2;

/// pane IPCの実行環境。保存は受付順に処理し、描画は別の同時実行枠で処理する。
pub(super) struct ViewHost {
    handle: tokio::runtime::Handle,
    store: Arc<std::sync::Mutex<ProjectStore>>,
    proxy: EventLoopProxy<UserEvent>,
    gate: Arc<tokio::sync::Semaphore>,
    writes: tokio::sync::mpsc::UnboundedSender<PaneWrite>,
}

struct PaneWrite {
    project_id: String,
    pane: crate::echoes::store::PaneState,
    request_id: Option<String>,
}

impl ViewHost {
    pub(super) fn new(
        handle: tokio::runtime::Handle,
        store: Arc<std::sync::Mutex<ProjectStore>>,
        proxy: EventLoopProxy<UserEvent>,
    ) -> Self {
        let (writes, mut pending) = tokio::sync::mpsc::unbounded_channel::<PaneWrite>();
        let (writer_store, writer_proxy) = (store.clone(), proxy.clone());
        handle.spawn(async move {
            while let Some(write) = pending.recv().await {
                let (store, id) = (writer_store.clone(), write.project_id.clone());
                let outcome = tokio::task::spawn_blocking(move || {
                    let mut store = store.lock().map_err(|_| anyhow::anyhow!("案件情報を読めませんでした"))?;
                    store.set_pane_state(&id, write.pane)
                }).await.map_err(|e| e.to_string()).and_then(|r| r.map_err(|e| e.to_string()));
                let error = outcome.err();
                let detail = serde_json::json!({ "project_id": write.project_id, "request_id": write.request_id, "error": error });
                let _ = writer_proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:pane-saved\",{{detail:{detail}}}));")));
            }
        });
        Self {
            handle,
            store,
            proxy,
            gate: Arc::new(tokio::sync::Semaphore::new(RENDER_CONCURRENCY)),
            writes,
        }
    }

    /// 図面文書を書く依頼（採用・取り消し・やり直し、design 39 単位 3c）。図面文書の事実を配り直してから、結果を返す
    /// （書けたときは新しい版と履歴、版の違いで書かなかったときは今の版を GUI に見せる）。
    /// 結果を先に返すと、配り直しが届くまでの間、GUI は古い形と古い版を見せ、続けて押した取り消しが古い版を前提にしてしまう。
    fn plan_write(
        &self,
        project_id: String,
        request_id: String,
        write: impl FnOnce(&std::path::Path) -> Result<(), crate::plan_edit::Failure> + Send + 'static,
    ) {
        let (store, proxy) = (self.store.clone(), self.proxy.clone());
        self.handle.spawn(async move {
            let (id, lookup) = (project_id.clone(), store.clone());
            let result = tokio::task::spawn_blocking(move || {
                let failure = |message: String| crate::plan_edit::Failure {
                    message,
                    conflict: false,
                };
                let root = case_dir_of(&id, &lookup)
                    .map_err(failure)?
                    .ok_or_else(|| failure("案件フォルダが紐付いていません".into()))?;
                write(&root)
            })
            .await
            .unwrap_or_else(|e| {
                Err(crate::plan_edit::Failure {
                    message: format!("図面文書の更新に失敗: {e}"),
                    conflict: false,
                })
            });
            echoes_emit_facts(&project_id, &store, &proxy).await;
            let _ = proxy.send_event(UserEvent::Eval(crate::plan_edit::edit_to_js(
                &project_id,
                &request_id,
                &result,
            )));
        });
    }

    pub(super) fn dispatch(&self, command: PaneCommand) {
        match command {
            PaneCommand::EstimateDocument { request } => {
                let (store, proxy, gate) =
                    (self.store.clone(), self.proxy.clone(), self.gate.clone());
                self.handle.spawn(async move {
                    let selected = request.clone();
                    let result = async {
                        let permit = gate.acquire_owned().await.map_err(|e| e.to_string())?;
                        tokio::task::spawn_blocking(move || {
                            let _permit = permit;
                            let store = store.lock().map_err(|_| anyhow::anyhow!("案件情報を読めません"))?;
                            let root = store.view(&selected.project_id).and_then(|v| v.case_dir).ok_or_else(|| anyhow::anyhow!("案件フォルダがありません"))?;
                            // 同じ案件リンクを保ったまま、対象照合とprivate copyまで完了する。
                            let pdf = crate::estimate_documents::prepare_pdf(&root, &selected)?;
                            drop(store);
                            crate::estimate_documents::render_prepared(&pdf, selected.page)
                        }).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
                    }.await;
                    let mut detail = serde_json::to_value(&request).expect("document request is serializable");
                    match result {
                        Ok(value) => detail.as_object_mut().unwrap().extend(value.as_object().unwrap().clone()),
                        Err(error) => { detail["error"] = error.into(); detail["png"] = serde_json::Value::Null; }
                    }
                    let _ = proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:estimate-document\",{{detail:{detail}}}));")));
                });
            }
            PaneCommand::ConfirmationUpdate {
                project_id,
                request_id,
                request,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let id = project_id.clone();
                    let session_id = request.target.session_id.clone();
                    let operation_id = request.operation_id;
                    let outcome = tokio::task::spawn_blocking(move || {
                        // 保存完了まで再リンクを防ぎ、要求と異なる案件へ書かない。
                        let store = store.lock().map_err(|_| anyhow::anyhow!("案件情報を読めません"))?;
                        let root = store.view(&id).and_then(|v| v.case_dir).ok_or_else(|| anyhow::anyhow!("案件フォルダがありません"))?;
                        crate::estimate_workspace::record_confirmation(&root, &request)
                    }).await.map_err(|e| e.to_string()).and_then(|r| r.map_err(|e| e.to_string()));
                    let (receipt, error) = match outcome { Ok(receipt) => (Some(receipt),None), Err(error) => (None,Some(error)) };
                    let detail = serde_json::json!({"project_id":project_id,"session_id":session_id,"request_id":request_id,"operation_id":operation_id,"receipt":receipt,"error":error});
                    let _ = proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:confirmation-saved\",{{detail:{detail}}}));")));
                });
            }
            PaneCommand::PremiseUpdate {
                project_id,
                request_id,
                request,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let id = project_id.clone();
                    let session_id = request.target.session_id.clone();
                    let operation_id = request.operation_id;
                    let outcome = tokio::task::spawn_blocking(move || {
                        // 保存完了まで再リンクを防ぎ、要求と異なる案件へ書かない。
                        let store = store.lock().map_err(|_| anyhow::anyhow!("案件情報を読めません"))?;
                        let root = store.view(&id).and_then(|v| v.case_dir).ok_or_else(|| anyhow::anyhow!("案件フォルダがありません"))?;
                        crate::estimate_workspace::record_premise(&root, &request)
                    }).await.map_err(|e| e.to_string()).and_then(|r| r.map_err(|e| e.to_string()));
                    let (receipt, error) = match outcome { Ok(receipt) => (Some(receipt),None), Err(error) => (None,Some(error)) };
                    let detail = serde_json::json!({"project_id":project_id,"session_id":session_id,"request_id":request_id,"operation_id":operation_id,"receipt":receipt,"error":error});
                    let _ = proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:premise-saved\",{{detail:{detail}}}));")));
                });
            }
            PaneCommand::StrategyUpdate {
                project_id,
                request_id,
                request,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let id = project_id.clone();
                    let session_id = request.target.session_id.clone();
                    let operation_id = request.operation_id;
                    let outcome = tokio::task::spawn_blocking(move || {
                        // 保存完了まで再リンクを防ぎ、要求と異なる案件へ書かない。
                        let store = store.lock().map_err(|_| anyhow::anyhow!("案件情報を読めません"))?;
                        let root = store.view(&id).and_then(|v| v.case_dir).ok_or_else(|| anyhow::anyhow!("案件フォルダがありません"))?;
                        crate::estimate_workspace::record_strategy(&root, &request)
                    }).await.map_err(|e| e.to_string()).and_then(|r| r.map_err(|e| e.to_string()));
                    let (receipt, error) = match outcome { Ok(receipt) => (Some(receipt),None), Err(error) => (None,Some(error)) };
                    let detail = serde_json::json!({"project_id":project_id,"session_id":session_id,"request_id":request_id,"operation_id":operation_id,"receipt":receipt,"error":error});
                    let _ = proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:strategy-saved\",{{detail:{detail}}}));")));
                });
            }
            PaneCommand::ReviewRead {
                project_id,
                request_id,
                session_id,
                query,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let (id,selected)=(project_id.clone(),session_id.clone());
                    let outcome=tokio::task::spawn_blocking(move||{
                        let store=store.lock().map_err(|_|anyhow::anyhow!("案件情報を読めません"))?;
                        let root=store.view(&id).and_then(|v|v.case_dir).ok_or_else(||anyhow::anyhow!("案件フォルダがありません"))?;
                        crate::estimate_workspace::query_review(&root,&selected,query)
                    }).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
                    let (state,error)=match outcome{Ok(v)=>(Some(v),None),Err(e)=>(None,Some(e))};
                    let detail=serde_json::json!({"project_id":project_id,"session_id":session_id,"request_id":request_id,"state":state,"error":error});
                    let _=proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:review-read\",{{detail:{detail}}}));")));
                });
            }
            PaneCommand::ReviewUpdate {
                project_id,
                request_id,
                request,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let id=project_id.clone();let session_id=request.target.session_id.clone();let operation_id=request.operation_id;
                    let outcome=tokio::task::spawn_blocking(move||{
                        let store=store.lock().map_err(|_|anyhow::anyhow!("案件情報を読めません"))?;
                        let root=store.view(&id).and_then(|v|v.case_dir).ok_or_else(||anyhow::anyhow!("案件フォルダがありません"))?;
                        crate::estimate_workspace::record_review(&root,&request)
                    }).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
                    let (receipt,error)=match outcome{Ok(v)=>(Some(v),None),Err(e)=>(None,Some(e))};
                    let detail=serde_json::json!({"project_id":project_id,"session_id":session_id,"request_id":request_id,"operation_id":operation_id,"receipt":receipt,"error":error});
                    let _=proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:review-saved\",{{detail:{detail}}}));")));
                });
            }
            PaneCommand::ReviewExport {
                project_id,
                request_id,
                session_id,
                version_id,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let (id,selected)=(project_id.clone(),session_id.clone());
                    let outcome=tokio::task::spawn_blocking(move||{
                        let store=store.lock().map_err(|_|anyhow::anyhow!("案件情報を読めません"))?;
                        let root=store.view(&id).and_then(|v|v.case_dir).ok_or_else(||anyhow::anyhow!("案件フォルダがありません"))?;
                        crate::estimate_workspace::export_review(&root,&selected,version_id)
                    }).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
                    let (receipt,error)=match outcome{Ok(v)=>(Some(v),None),Err(e)=>(None,Some(e))};
                    let detail=serde_json::json!({"project_id":project_id,"session_id":session_id,"request_id":request_id,"version_id":version_id,"receipt":receipt,"error":error});
                    let _=proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:review-exported\",{{detail:{detail}}}));")));
                });
            }
            PaneCommand::CostingUpdate {
                project_id,
                request_id,
                request,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let id = project_id.clone();
                    let session_id = request.target.session_id.clone();
                    let operation_id = request.operation_id;
                    let outcome = tokio::task::spawn_blocking(move || {
                        // 保存完了まで再リンクを防ぎ、要求と異なる案件へ書かない。
                        let store = store.lock().map_err(|_| anyhow::anyhow!("案件情報を読めません"))?;
                        let root = store.view(&id).and_then(|v| v.case_dir).ok_or_else(|| anyhow::anyhow!("案件フォルダがありません"))?;
                        crate::estimate_workspace::record_costing(&root, &request)
                    }).await.map_err(|e| e.to_string()).and_then(|r| r.map_err(|e| e.to_string()));
                    let (receipt, error) = match outcome { Ok(receipt) => (Some(receipt),None), Err(error) => (None,Some(error)) };
                    let detail = serde_json::json!({"project_id":project_id,"session_id":session_id,"request_id":request_id,"operation_id":operation_id,"receipt":receipt,"error":error});
                    let _ = proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:costing-saved\",{{detail:{detail}}}));")));
                });
            }
            PaneCommand::CostingPreview {
                project_id,
                request_id,
                session_id,
                correction,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let (id,selected)=(project_id.clone(),session_id.clone());
                    let outcome=tokio::task::spawn_blocking(move || {
                        let store=store.lock().map_err(|_|anyhow::anyhow!("案件情報を読めません"))?;
                        let root=store.view(&id).and_then(|v|v.case_dir).ok_or_else(||anyhow::anyhow!("案件フォルダがありません"))?;
                        crate::estimate_workspace::preview_costing(&root,&selected,correction)
                    }).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
                    let (state,error)=match outcome {Ok(s)=>(Some(s),None),Err(e)=>(None,Some(e))};
                    let detail=serde_json::json!({"project_id":project_id,"session_id":session_id,"request_id":request_id,"state":state,"error":error});
                    let _=proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:costing-preview\",{{detail:{detail}}}));")));
                });
            }
            PaneCommand::QuantityCalculationUpdate {
                project_id,
                request_id,
                request,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let id = project_id.clone();
                    let session_id = request.target.session_id.clone();
                    let operation_id = request.operation_id;
                    let outcome = tokio::task::spawn_blocking(move || {
                        // 保存完了まで再リンクを防ぎ、要求と異なる案件へ書かない。
                        let store = store.lock().map_err(|_| anyhow::anyhow!("案件情報を読めません"))?;
                        let root = store.view(&id).and_then(|v| v.case_dir).ok_or_else(|| anyhow::anyhow!("案件フォルダがありません"))?;
                        crate::estimate_workspace::record_quantity_calculation(&root, &request)
                    }).await.map_err(|e| e.to_string()).and_then(|r| r.map_err(|e| e.to_string()));
                    let (receipt, error) = match outcome { Ok(receipt) => (Some(receipt),None), Err(error) => (None,Some(error)) };
                    let detail = serde_json::json!({"project_id":project_id,"session_id":session_id,"request_id":request_id,"operation_id":operation_id,"receipt":receipt,"error":error});
                    let _ = proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:quantity-calculation-saved\",{{detail:{detail}}}));")));
                });
            }
            PaneCommand::EstimateRead {
                project_id,
                request_id,
                session_id,
                revision,
                compare_revision,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let (id, selected) = (project_id.clone(), session_id.clone());
                    let outcome = tokio::task::spawn_blocking(move || {
                        let root = {
                            let store = store.lock().map_err(|_| "案件情報を読めませんでした".to_string())?;
                            store.view(&id).and_then(|view| view.case_dir)
                                .ok_or_else(|| "案件フォルダが見つかりません".to_string())?
                        };
                        Ok::<_, String>(if revision.is_none() && compare_revision.is_none() {
                            crate::estimate_workspace::gather(&root, selected.as_deref())
                        } else {
                            crate::estimate_workspace::gather_version(&root, selected.as_deref(), revision, compare_revision)
                        })
                    }).await.map_err(|e| e.to_string()).and_then(|value| value);
                    let view = outcome.unwrap_or_else(|error| crate::estimate_workspace::WorkspaceView { error: Some(error), ..Default::default() });
                    let detail = serde_json::json!({"project_id":project_id,"request_id":request_id,"session_id":session_id,"revision":revision,"compare_revision":compare_revision,"view":view});
                    let _ = proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:estimate-workspace\",{{detail:{detail}}}));")));
                });
            }
            PaneCommand::Workflow {
                project_id,
                request_id,
                action,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let id = project_id.clone();
                    let result = tokio::task::spawn_blocking(move || {
                        // 解決と処理の間の再リンクを防ぐため、store のロック内で完結させる。
                        let store = store.lock().map_err(|_| "案件情報を読めませんでした".to_string())?;
                        let view = store.view(&id).ok_or_else(|| "案件が見つかりません".to_string())?;
                        let root = view.case_dir.ok_or_else(|| "案件フォルダが紐付いていません".to_string())?;
                        crate::workflow::execute(&root, action).map_err(|e| e.to_string())
                    }).await.map_err(|e| format!("タスク処理に失敗: {e}")).and_then(|r| r);
                    let detail = match result {
                        Ok(data) => serde_json::json!({"project_id":project_id,"request_id":request_id,"data":data,"error":null}),
                        Err(error) => serde_json::json!({"project_id":project_id,"request_id":request_id,"data":null,"error":error}),
                    };
                    let _ = proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent(\"gfp:workflow\",{{detail:{detail}}}));")));
                });
            }
            PaneCommand::PlanPreview {
                project_id,
                request_id,
                document,
                command,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let id = project_id.clone();
                    let result = tokio::task::spawn_blocking(move || {
                        let root = case_dir_of(&id, &store)?
                            .ok_or_else(|| "案件フォルダが紐付いていません".to_string())?;
                        crate::plan_edit::preview(&root, &document, &command)
                    })
                    .await
                    .map_err(|e| format!("プレビューの処理に失敗: {e}"))
                    .and_then(|r| r);
                    let _ = proxy.send_event(UserEvent::Eval(crate::plan_edit::preview_to_js(
                        &project_id,
                        &request_id,
                        &result,
                    )));
                });
            }
            PaneCommand::PlanAdopt {
                project_id,
                request_id,
                document,
                base_version,
                command,
            } => self.plan_write(project_id, request_id, move |root| {
                crate::plan_edit::adopt(root, &document, &base_version, &command)
            }),
            PaneCommand::PlanUndo {
                project_id,
                request_id,
                document,
                expected_version,
            } => self.plan_write(project_id, request_id, move |root| {
                crate::plan_edit::undo(root, &document, &expected_version)
            }),
            PaneCommand::PlanRedo {
                project_id,
                request_id,
                document,
                expected_version,
            } => self.plan_write(project_id, request_id, move |root| {
                crate::plan_edit::redo(root, &document, &expected_version)
            }),
            PaneCommand::ScreenChanged {
                project_id,
                pane,
                request_id,
            } => {
                if let Err(error) = self.writes.send(PaneWrite {
                    project_id,
                    pane,
                    request_id,
                }) {
                    tracing::warn!(target: "pane", "画面設定の保存受付に失敗: {error}");
                }
            }
            PaneCommand::RenderPage {
                project_id,
                file,
                page,
                dpi,
                request_id,
            } => {
                let (store, proxy, gate) =
                    (self.store.clone(), self.proxy.clone(), self.gate.clone());
                self.handle.spawn(async move {
                    let result = async {
                        let permit = gate.acquire_owned().await.map_err(|e| e.to_string())?;
                        let root = case_dir_of(&project_id, &store)?;
                        let f = file.clone();
                        tokio::task::spawn_blocking(move || {
                            let _permit = permit;
                            let cache = pages::PageCache::new(
                                workspace::page_cache_dir(),
                                pages::DEFAULT_CAP_BYTES,
                            );
                            render_page(root.as_deref(), &f, page, dpi, &cache)
                        })
                        .await
                        .map_err(|e| format!("描画タスクに失敗: {e}"))?
                    }
                    .await;
                    let _ = proxy.send_event(UserEvent::Eval(page_to_js(
                        &project_id,
                        &file,
                        page,
                        &result,
                        request_id.as_deref(),
                    )));
                });
            }
            PaneCommand::ImportSketch {
                project_id,
                request_id,
                target_path,
                data_base64,
            } => {
                let (store, proxy) = (self.store.clone(), self.proxy.clone());
                self.handle.spawn(async move {
                    let (id, lookup, rel, b64) = (
                        project_id.clone(),
                        store.clone(),
                        target_path.clone(),
                        data_base64,
                    );
                    let outcome = tokio::task::spawn_blocking(move || {
                        let root = case_dir_of(&id, &lookup)?
                            .ok_or_else(|| "案件フォルダが紐付いていません".to_string())?;
                        save_sketch_file(&root, &rel, &b64)
                    })
                    .await
                    .map_err(|e| format!("資料の保存処理に失敗: {e}"))
                    .and_then(|r| r);
                    if outcome.is_ok() {
                        echoes_scan_sources(project_id.clone(), &store, &proxy).await;
                    }
                    let (saved_path, error) = match outcome {
                        Ok(path) => (Some(path), None),
                        Err(err) => (None, Some(err)),
                    };
                    let detail = serde_json::json!({
                        "project_id": project_id,
                        "request_id": request_id,
                        "path": saved_path,
                        "error": error,
                    });
                    let _ = proxy.send_event(UserEvent::Eval(format!(
                        "window.dispatchEvent(new CustomEvent(\"gfp:sketch-imported\",{{detail:{detail}}}));"
                    )));
                });
            }
        }
    }
}

#[cfg(test)]
fn echoes_sources_to_js(
    project_id: &str,
    ledger: Option<&SourcesLedger>,
    scanning: bool,
) -> String {
    echoes_sources_event_js(project_id, ledger, scanning, None)
}

/// [`echoes_sources_to_js`] + `error`（R3 `update_snapshot` の失敗。**保存されていない**ことを UI に
/// 返す — 無反応にしない。レビュー指摘）。
fn echoes_sources_event_js(
    project_id: &str,
    ledger: Option<&SourcesLedger>,
    scanning: bool,
    error: Option<&str>,
) -> String {
    let detail = serde_json::json!({
        "project_id": project_id,
        "snapshot": ledger.and_then(SourcesLedger::latest),
        "diff": ledger.and_then(SourcesLedger::latest_diff),
        "scanning": scanning,
        "error": error,
    });
    let detail = serde_json::to_string(&detail).unwrap_or_else(|_| "null".to_string());
    format!("window.dispatchEvent(new CustomEvent(\"gfp:sources\",{{detail:{detail}}}));")
}

/// 画面 state を GUI へ返す JS（S2、`docs/PANE-MECHANISM.md` §4）。attach 時の復元だけに使う
/// （`screen_changed` の echo back はしない）。`pane` が null = 未記録（GUI は工程の現在地を出す）。
pub(super) fn pane_state_to_js(
    project_id: &str,
    pane: Option<&crate::echoes::store::PaneState>,
) -> String {
    let detail = serde_json::json!({ "project_id": project_id, "pane": pane });
    let detail = serde_json::to_string(&detail).unwrap_or_else(|_| "null".to_string());
    format!("window.dispatchEvent(new CustomEvent(\"gfp:pane-state\",{{detail:{detail}}}));")
}

/// 工程の事実を GUI へ配る JS（S2、§6）。判定（現在地・完了）は GUI の純関数。
fn phases_to_js(project_id: &str, facts: &phases::PhaseFacts, seq: u64) -> String {
    let detail = serde_json::json!({ "project_id": project_id, "facts": facts, "seq": seq });
    let detail = serde_json::to_string(&detail).unwrap_or_else(|_| "null".to_string());
    format!("window.dispatchEvent(new CustomEvent(\"gfp:phases\",{{detail:{detail}}}));")
}

/// 積算 Screen の材料（S3、[`estimate::gather`]）を GUI へ配る JS。現在のセッションの全量（明細 + flags +
/// 資料）。表示（工事種別の束ね・小計・発光）は GUI の純関数。
fn estimate_to_js(project_id: &str, view: &estimate::EstimateView, seq: u64) -> String {
    let detail = serde_json::json!({ "project_id": project_id, "view": view, "seq": seq });
    let detail = serde_json::to_string(&detail).unwrap_or_else(|_| "null".to_string());
    format!("window.dispatchEvent(new CustomEvent(\"gfp:estimate\",{{detail:{detail}}}));")
}

/// 図面文書の事実（design 16、[`crate::plan_view::gather`]）を GUI へ配る JS。CadTool の図面パネルが描く。
fn plan_to_js(project_id: &str, view: &crate::plan_view::PlanView, seq: u64) -> String {
    crate::plan_view::to_js(project_id, view, seq)
}

/// 案件フォルダの事実（工程 [`phases::gather`] + 積算 Screen [`estimate::gather`] + 図面文書）を集めて配る:
/// attach / スキャン完了 / 受領セットの確定 / turn 完了 / 積算 MCP の変更系 tool の結果（S3）。
/// 案件フォルダが無いときは空の事実。sessions.json の読取失敗は store_error で知らせる。読むのは手元の小さな
/// 3 ファイルだけなので毎 turn / 毎 tool で呼んでも安い（blocking pool で読む）。
pub(super) async fn echoes_emit_facts(
    project_id: &str,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    // 読み始める前に番号を取る（後から届いた古い読み取りを、画面が捨てられるように）。
    let (seq, outcome) = crate::plan_view::numbered(async {
        match case_dir_of(project_id, store) {
            Ok(Some(dir)) => tokio::task::spawn_blocking(move || {
                (
                    crate::session_snapshot::gather(&dir),
                    crate::plan_view::gather(&dir),
                )
            })
            .await
            .map_err(|error| format!("案件情報の読取処理に失敗: {error}")),
            Ok(None) => Ok(Default::default()),
            Err(error) => Err(error),
        }
    })
    .await;
    let (snapshot, plan) = match outcome {
        Ok((snapshot, plan)) => (Ok(snapshot), plan),
        Err(error) => (
            Err(error.clone()),
            crate::plan_view::PlanView {
                error: Some(error),
                ..Default::default()
            },
        ),
    };
    let (facts, view) = facts_result(snapshot);
    // 3 つの配信に同じ番号を付ける（同じ集めで読んだもの）。画面は種類ごとに、この番号より古い配信を捨てる。
    let _ = proxy.send_event(UserEvent::Eval(phases_to_js(project_id, &facts, seq)));
    let _ = proxy.send_event(UserEvent::Eval(estimate_to_js(project_id, &view, seq)));
    let _ = proxy.send_event(UserEvent::Eval(plan_to_js(project_id, &plan, seq)));
}

fn facts_result(
    result: Result<(phases::PhaseFacts, estimate::EstimateView), String>,
) -> (phases::PhaseFacts, estimate::EstimateView) {
    result.unwrap_or_else(|error| {
        (
            phases::PhaseFacts {
                store_error: Some(error.clone()),
                ..Default::default()
            },
            estimate::EstimateView {
                store_error: Some(error),
                ..Default::default()
            },
        )
    })
}

/// 描いた図面ページ（S3）。
#[derive(Debug)]
struct RenderedPage {
    png: Vec<u8>,
    mime: &'static str,
    /// PDF の総ページ数（pdfinfo）。取れなければ None（GUI は台帳の枚数で代用）
    pages: Option<usize>,
    dpi: u32,
    /// ディスクキャッシュの hit だったか（Q6、観測用）
    cached: bool,
}

fn path_ext_lower(path: &std::path::Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}

fn image_mime(path: &std::path::Path) -> Option<&'static str> {
    match path_ext_lower(path).as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

fn is_heif_ext(ext: &str) -> bool {
    matches!(ext, "heic" | "heif")
}

/// ISO BMFF `ftyp` ボックスを見て HEIC / HEIF コンテナかを判定する。
/// UI が推奨連番パスで `.jpg` に正規化した状態で生 HEIC バイト列を送ってきた場合や、拡張子と中身が食い違う場合も捕捉する。
fn is_heif_bytes(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || &bytes[4..8] != b"ftyp" {
        return false;
    }
    let is_brand = |b: &[u8]| {
        matches!(
            b,
            b"heic" | b"heix" | b"hevc" | b"hevx" | b"mif1" | b"msf1" | b"heif"
        )
    };
    if is_brand(&bytes[8..12]) {
        return true;
    }
    let raw_size = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let box_end = if raw_size == 0 {
        bytes.len()
    } else {
        raw_size.min(bytes.len())
    };
    box_end >= 16 && bytes[16..box_end].chunks_exact(4).any(is_brand)
}

const MAX_SKETCH_BYTES: usize = 32 * 1024 * 1024;
const MAX_HEIC_PIXELS: u64 = 64_000_000;

/// iPhone 既定の HEIC / HEIF 画像を純 Rust で展開（`irot` / `imir` / `clap` による回転・反転・切り抜き適用）し JPEG に変換する。
/// Windows の WebView2（HEIC 非対応）での原図プレビューと、Claude / Codex 等すべての Agent の視覚読取を両立させる。
fn heic_to_jpeg(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let info = heic_decoder::probe(bytes).map_err(|e| format!("HEIC 画像を読み取れません: {e}"))?;
    let display_px = (info.width as u64).saturating_mul(info.height as u64);
    let coded_px = (info.coded_width as u64).saturating_mul(info.coded_height as u64);
    if display_px == 0 || display_px > MAX_HEIC_PIXELS || coded_px > MAX_HEIC_PIXELS {
        return Err("HEIC 画像の解像度が上限（64 MP）を超えています".into());
    }
    let decoded =
        heic_decoder::decode(bytes).map_err(|e| format!("HEIC 画像の展開に失敗しました: {e}"))?;
    let (width, height, rgb_data) = if decoded.alpha.is_some() {
        let rgba = decoded
            .to_rgba8()
            .map_err(|e| format!("HEIC 画像の色変換に失敗しました: {e}"))?;
        let mut out = Vec::with_capacity(rgba.width * rgba.height * 3);
        for px in rgba.data.chunks_exact(4) {
            let a = u16::from(px[3]);
            let blend = |c: u8| -> u8 {
                if rgba.premultiplied {
                    u16::from(c).saturating_add(255 - a).min(255) as u8
                } else {
                    ((u16::from(c) * a + 255 * (255 - a) + 127) / 255) as u8
                }
            };
            out.push(blend(px[0]));
            out.push(blend(px[1]));
            out.push(blend(px[2]));
        }
        (rgba.width, rgba.height, out)
    } else {
        let rgb = decoded
            .to_rgb8()
            .map_err(|e| format!("HEIC 画像の色変換に失敗しました: {e}"))?;
        (rgb.width, rgb.height, rgb.data)
    };
    let width_u32 = u32::try_from(width).map_err(|_| "HEIC 画像の幅が不正です".to_string())?;
    let height_u32 = u32::try_from(height).map_err(|_| "HEIC 画像の高さが不正です".to_string())?;
    let mut jpeg = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 92);
    encoder
        .encode(
            &rgb_data,
            width_u32,
            height_u32,
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| format!("HEIC 画像の JPEG 変換に失敗しました: {e}"))?;
    Ok(jpeg)
}

fn tiff_to_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Tiff);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|e| format!("TIFF 画像を展開できません: {e}"))?;
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| format!("TIFF 画像の PNG 変換に失敗しました: {e}"))?;
    Ok(png)
}

/// 手書き図面・実測メモ（画像または PDF）を案件フォルダ内へ新規保存する。
/// 絶対パス・`..`・`GFP/` 配下・ドット隠しファイル・未知拡張子・既存ファイルの上書きをすべて拒否する。
/// HEIC / HEIF 画像は純 Rust で JPEG へ自動変換し、拡張子 `.jpg` として保存する。
fn save_sketch_file(
    case_dir: &std::path::Path,
    target_path: &str,
    data_base64: &str,
) -> Result<String, String> {
    use base64::Engine as _;
    use std::io::Write as _;
    use std::path::Component;

    let trimmed = target_path.trim().trim_start_matches('/');
    if trimmed.is_empty() || trimmed.contains('\\') || trimmed.contains(':') {
        return Err("保存先のファイル名が不正です".into());
    }
    let rel = std::path::Path::new(trimmed);
    let mut parts: Vec<String> = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(os) => {
                let s = os
                    .to_str()
                    .ok_or_else(|| "ファイル名に不正な文字が含まれています".to_string())?;
                if s.is_empty() || s.starts_with('.') {
                    return Err("隠しファイルやドット始まりのフォルダには保存できません".into());
                }
                parts.push(s.to_string());
            }
            _ => return Err("案件フォルダの外や相対親パスには保存できません".into()),
        }
    }
    if parts.is_empty() || parts.len() > 3 {
        return Err("保存先の階層が深すぎます".into());
    }
    if parts[0].eq_ignore_ascii_case("GFP") {
        return Err("GFP 管理フォルダの中には保存できません".into());
    }
    let ext = path_ext_lower(rel);
    if !matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "pdf"
    ) {
        return Err("対応していないファイル形式です（画像または PDF を選んでください）".into());
    }

    let payload = data_base64
        .trim()
        .split_once(";base64,")
        .map(|(_, b)| b)
        .unwrap_or_else(|| data_base64.trim());
    let mut bytes = base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|_| "ファイルデータの読み取りに失敗しました".to_string())?;
    if bytes.is_empty() {
        return Err("空のファイルは取り込めません".into());
    }
    if bytes.len() > MAX_SKETCH_BYTES {
        return Err("ファイルサイズが上限（32 MB）を超えています".into());
    }
    if is_heif_ext(&ext) || is_heif_bytes(&bytes) {
        bytes = heic_to_jpeg(&bytes)?;
        if !matches!(ext.as_str(), "jpg" | "jpeg")
            && let Some(last) = parts.last_mut()
            && let Some((stem, _)) = last.rsplit_once('.')
        {
            if stem.is_empty() || stem.starts_with('.') {
                return Err("保存先のファイル名が不正です".into());
            }
            *last = format!("{stem}.jpg");
        }
    }

    let mut current_dir = case_dir.to_path_buf();
    for dir_part in &parts[..parts.len() - 1] {
        current_dir.push(dir_part);
        if current_dir.exists() {
            let meta = std::fs::symlink_metadata(&current_dir)
                .map_err(|e| format!("フォルダを確認できません: {e}"))?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err("保存先フォルダが通常のディレクトリではありません".into());
            }
        } else {
            std::fs::create_dir(&current_dir)
                .map_err(|e| format!("フォルダを作成できません: {e}"))?;
        }
    }
    let dest = current_dir.join(parts.last().unwrap());
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&dest)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                format!("同名ファイルが既に存在します: {}", parts.join("/"))
            } else {
                format!("ファイルを保存できませんでした: {e}")
            }
        })?;
    file.write_all(&bytes)
        .map_err(|e| format!("ファイルの書き込みに失敗しました: {e}"))?;
    Ok(parts.join("/"))
}

/// 図面ページを描く（S3、`docs/PANE-MECHANISM.md` §4 `render_page`）。案件フォルダに閉じ込めて解き
/// （[`sources::resolve::resolve_in_case`]: 絶対パス / `..` / symlink / placeholder を拒否）、pdftoppm で
/// そのページの全面（領域指定なし）を描く。画像ファイル（`.jpg` / `.png` / `.webp` / `.gif` / `.bmp` はそのまま、
/// `.heic` / `.heif` / `.tif` / `.tiff` は純 Rust で変換して）返す。
/// 子プロセスを 2 回呼ぶ（pdftoppm + pdfinfo）ので blocking pool から
/// 呼ぶこと。同時実行は [`RENDER_CONCURRENCY`] で絞る（IPC 側の semaphore）。
fn render_page(
    case_dir: Option<&std::path::Path>,
    file: &str,
    page: usize,
    dpi: Option<u32>,
    cache: &pages::PageCache,
) -> Result<RenderedPage, String> {
    let Some(case_dir) = case_dir else {
        return Err("案件フォルダが見つかりません（未マウント / 外付け未接続）".to_string());
    };
    let path = sources::resolve::resolve_in_case(case_dir, file).map_err(|e| e.to_string())?;
    let dpi = dpi
        .unwrap_or(cad_pdf::render::DPI_DEFAULT)
        .clamp(cad_pdf::render::DPI_MIN, cad_pdf::render::DPI_MAX);
    let ext = path_ext_lower(&path);
    if is_heif_ext(&ext) {
        let meta = std::fs::metadata(&path).map_err(|e| format!("画像を確認できません: {e}"))?;
        if meta.len() > MAX_SKETCH_BYTES as u64 {
            return Err("画像サイズが上限（32 MB）を超えています".into());
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("画像を読めません: {e}"))?;
        let jpeg = heic_to_jpeg(&bytes)?;
        return Ok(RenderedPage {
            png: jpeg,
            mime: "image/jpeg",
            pages: Some(1),
            dpi,
            cached: false,
        });
    }
    if let Some(mime) = image_mime(&path) {
        let meta = std::fs::metadata(&path).map_err(|e| format!("画像を確認できません: {e}"))?;
        if meta.len() > MAX_SKETCH_BYTES as u64 {
            return Err("画像サイズが上限（32 MB）を超えています".into());
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("画像を読めません: {e}"))?;
        let (out_bytes, out_mime) = if is_heif_bytes(&bytes) {
            (heic_to_jpeg(&bytes)?, "image/jpeg")
        } else {
            (bytes, mime)
        };
        return Ok(RenderedPage {
            png: out_bytes,
            mime: out_mime,
            pages: Some(1),
            dpi,
            cached: false,
        });
    }
    if matches!(ext.as_str(), "tif" | "tiff") {
        let meta = std::fs::metadata(&path).map_err(|e| format!("画像を確認できません: {e}"))?;
        if meta.len() > MAX_SKETCH_BYTES as u64 {
            return Err("画像サイズが上限（32 MB）を超えています".into());
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("画像を読めません: {e}"))?;
        let png = tiff_to_png(&bytes)?;
        return Ok(RenderedPage {
            png,
            mime: "image/png",
            pages: Some(1),
            dpi,
            cached: false,
        });
    }
    if ext != "pdf" {
        return Err(
            "プレビューに対応していないファイル形式です（画像または PDF を選んでください）".into(),
        );
    }
    // Q6: キーはファイルの sha256（同じパスの差替図面を古い画像で出さない）。sha は stamp でメモ化。
    // sha が取れない（読めない）ときはキャッシュを使わず描く（描ければ描く）
    let sha = pages::file_sha256(&path).ok();
    if let Some(sha) = &sha
        && let Some(png) = cache.get(sha, page, dpi)
    {
        let pages = pages::page_count_cached(sha, &path);
        return Ok(RenderedPage {
            png,
            mime: "image/png",
            pages,
            dpi,
            cached: true,
        });
    }
    let png = cad_pdf::render::render_region(&path, page, None, dpi).map_err(|e| e.to_string())?;
    let pages = match &sha {
        Some(s) => pages::page_count_cached(s, &path),
        None => cad_pdf::index_sheets::page_count(&path).ok(),
    };
    if let Some(sha) = &sha
        && let Err(e) = cache.put(sha, page, dpi, &png)
    {
        // キャッシュに書けなくても描画結果は返す（派生物の故障で図面を止めない）
        tracing::warn!(target: "pane", "page cache 書き込み失敗 ({file} p{page}@{dpi}): {e}");
    }
    Ok(RenderedPage {
        png,
        mime: "image/png",
        pages,
        dpi,
        cached: false,
    })
}

/// 図面ページを GUI へ返す JS（S3）。`png` は data URL（`<img src>` にそのまま入る）。失敗は
/// `png: null` + `error`（GUI は図面側にその文を出す）。
fn page_to_js(
    project_id: &str,
    file: &str,
    page: usize,
    outcome: &Result<RenderedPage, String>,
    request_id: Option<&str>,
) -> String {
    use base64::Engine as _;
    let detail = match outcome {
        Ok(r) => serde_json::json!({
            "project_id": project_id,
            "file": file,
            "page": page,
            "request_id": request_id,
            "pages": r.pages,
            "dpi": r.dpi,
            "png": format!(
                "data:{};base64,{}",
                r.mime,
                base64::engine::general_purpose::STANDARD.encode(&r.png)
            ),
            "error": null,
            "cached": r.cached,
        }),
        Err(e) => serde_json::json!({
            "project_id": project_id,
            "file": file,
            "page": page,
            "request_id": request_id,
            "pages": null,
            "dpi": null,
            "png": null,
            "error": e,
        }),
    };
    let detail = serde_json::to_string(&detail).unwrap_or_else(|_| "null".to_string());
    format!("window.dispatchEvent(new CustomEvent(\"gfp:page\",{{detail:{detail}}}));")
}

/// 資料スキャンと人による確定の入口。永続化はsources::service、UI通知はここが担当する。
/// ScanGuardはblocking taskへ渡し、要求が中断されても実作業終了まで二重起動を防ぐ。
pub(super) async fn echoes_scan_sources(
    project_id: String,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let case_dir = match case_dir_of(&project_id, store) {
        Ok(Some(root)) => root,
        Ok(None) => {
            emit_sources(&project_id, None, false, None, proxy);
            return;
        }
        Err(error) => {
            emit_sources(&project_id, None, false, Some(&error), proxy);
            return;
        }
    };
    let cached = match SourcesLedger::load(&case_dir) {
        Ok(ledger) => ledger,
        Err(error) => {
            emit_sources(&project_id, None, false, Some(&error.to_string()), proxy);
            return;
        }
    };
    emit_sources(&project_id, Some(&cached), true, None, proxy);
    let Some(scan) = sources::service::ScanGuard::begin(&project_id, &case_dir) else {
        return;
    };
    let root = case_dir.clone();
    // 手元の台帳から目次キャッシュを組む。中身の変わっていない PDF は poppler を
    // 呼び直さない（88 ページの案件で毎起動 88 プロセス起きていた。2026-09-06）。
    let cache = cached.sheet_cache();
    let scanned = tokio::task::spawn_blocking(move || {
        let _scan = scan;
        let snapshot = sources::scan::scan_with_poppler(&root, &cache);
        sources::service::record(&root, snapshot)
    })
    .await
    .map_err(|error| format!("資料スキャンの処理に失敗: {error}"))
    .and_then(|result| result.map_err(|error| format!("資料台帳を更新できませんでした: {error}")));
    // 付替/削除後の旧rootの結果を現在の表示へ返さない。
    if case_dir_of(&project_id, store).ok().flatten().as_ref() != Some(&case_dir) {
        return;
    }
    match scanned {
        Ok(ledger) => emit_sources(&project_id, Some(&ledger), false, None, proxy),
        Err(error) => emit_sources(&project_id, None, false, Some(&error), proxy),
    }
    echoes_emit_facts(&project_id, store, proxy).await;
}

pub(super) async fn echoes_update_snapshot(
    project_id: String,
    snapshot_id: String,
    patch: sources::SnapshotPatch,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let case_dir = match case_dir_of(&project_id, store) {
        Ok(Some(root)) => root,
        result => {
            let error = result
                .err()
                .unwrap_or_else(|| "案件フォルダが紐付いていません".into());
            emit_sources(&project_id, None, false, Some(&error), proxy);
            return;
        }
    };
    let root = case_dir.clone();
    let outcome =
        tokio::task::spawn_blocking(move || sources::service::patch(&root, &snapshot_id, &patch))
            .await
            .map_err(|error| format!("受領情報の更新処理に失敗: {error}"))
            .and_then(|result| {
                result.map_err(|error| format!("受領情報を保存できませんでした: {error}"))
            });
    if case_dir_of(&project_id, store).ok().flatten().as_ref() != Some(&case_dir) {
        return;
    }
    let scanning = sources::service::ScanGuard::is_scanning(&project_id, &case_dir);
    match outcome {
        Ok(ledger) => emit_sources(&project_id, Some(&ledger), scanning, None, proxy),
        Err(error) => emit_sources(&project_id, None, scanning, Some(&error), proxy),
    }
    echoes_emit_facts(&project_id, store, proxy).await;
}

fn case_dir_of(
    project_id: &str,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
) -> Result<Option<std::path::PathBuf>, String> {
    let store = store
        .lock()
        .map_err(|_| "案件情報を読めませんでした".to_string())?;
    let view = store
        .view(project_id)
        .ok_or_else(|| "案件が見つかりません".to_string())?;
    if view.case_dir.as_ref().is_some_and(|root| !root.is_dir()) {
        return Err("案件フォルダが見つかりません（未マウント / 外付け未接続）".into());
    }
    Ok(view.case_dir)
}

fn emit_sources(
    project_id: &str,
    ledger: Option<&SourcesLedger>,
    scanning: bool,
    error: Option<&str>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let _ = proxy.send_event(UserEvent::Eval(echoes_sources_event_js(
        project_id, ledger, scanning, error,
    )));
}

#[cfg(test)]
mod sources_event_tests {
    use super::*;
    use crate::sources::{Confidence, FileKind, FileStatus, SheetEntry, Snapshot, SourceFile};

    /// `window.dispatchEvent(new CustomEvent("gfp:sources",{detail:…}));` から detail を取り出す。
    fn detail_of(js: &str) -> serde_json::Value {
        let start = js.find("{detail:").unwrap() + "{detail:".len();
        let end = js.rfind("}));").unwrap();
        serde_json::from_str(&js[start..end]).unwrap()
    }

    fn snap(id: &str, paths: &[(&str, &str)]) -> Snapshot {
        Snapshot {
            id: id.into(),
            taken_at: "2026-09-03T00:00:00Z".into(),
            received_at: Some("2026-06-30".into()),
            issuer: None,
            label: None,
            confidence: Confidence::Assumed,
            files: paths
                .iter()
                .map(|(p, sha)| SourceFile {
                    path: (*p).into(),
                    kind: FileKind::Pdf,
                    size: 1,
                    mtime_ms: 1,
                    sha256: Some((*sha).into()),
                    status: FileStatus::Indexed,
                })
                .collect(),
            sheets: paths
                .iter()
                .map(|(p, _)| SheetEntry {
                    file: (*p).into(),
                    page: 1,
                    drawing_no: Some(p.trim_end_matches(".pdf").into()),
                    name: Some("平面図".into()),
                    discipline: Some("意匠".into()),
                    needs_vision: false,
                })
                .collect(),
        }
    }

    /// R4: detail に最新スナップショットと差分（prev / new_sheets / duplicates）が載る。台帳無しは両方 null。
    #[test]
    fn sources_event_carries_snapshot_and_diff() {
        let mut ledger = SourcesLedger::default();
        ledger.record(snap("a", &[("A-01.pdf", "x")]));
        ledger.record(snap("b", &[("A-01.pdf", "x"), ("S-201.pdf", "y")]));
        let d = detail_of(&echoes_sources_event_js("p1", Some(&ledger), false, None));
        assert_eq!(d["project_id"], "p1");
        assert_eq!(d["snapshot"]["id"], "b");
        assert_eq!(d["diff"]["prev"]["id"], "a");
        assert_eq!(d["diff"]["new_sheets"][0]["drawing_no"], "S-201");
        assert_eq!(d["diff"]["duplicates"], serde_json::json!([]));
        assert_eq!(d["scanning"], false);
        assert!(d["error"].is_null());

        let d = detail_of(&echoes_sources_to_js("p1", None, false));
        assert!(d["snapshot"].is_null() && d["diff"].is_null());

        let d = detail_of(&echoes_sources_event_js(
            "p1",
            None,
            false,
            Some("保存できません"),
        ));
        assert_eq!(d["error"], "保存できません");

        // 保存失敗経路（`echoes_update_snapshot`）: 台帳（snapshot + diff）と error が**同時**に載る
        let d = detail_of(&echoes_sources_event_js(
            "p1",
            Some(&ledger),
            true,
            Some("保存できません"),
        ));
        assert_eq!(d["snapshot"]["id"], "b");
        assert_eq!(d["diff"]["prev"]["id"], "a");
        assert_eq!(d["error"], "保存できません");
        assert_eq!(d["scanning"], true, "スキャン中ならその状態を保つ");
    }
}

#[cfg(test)]
mod pane_event_tests {
    use super::*;

    // 設計記録: workerの失敗を正常な空案件に変換しない。
    #[test]
    fn facts_task_failure_is_visible_in_both_views() {
        let (facts, view) = facts_result(Err("worker failed".into()));
        assert_eq!(facts.store_error.as_deref(), Some("worker failed"));
        assert_eq!(view.store_error.as_deref(), Some("worker failed"));
    }

    fn detail_of(js: &str) -> serde_json::Value {
        let start = js.find("{detail:").unwrap() + "{detail:".len();
        let end = js.rfind("}));").unwrap();
        serde_json::from_str(&js[start..end]).unwrap()
    }

    /// S2: 復元イベントは `{project_id, pane|null}`。IPC の `screen` alias は書き戻しでは `last_screen`。
    #[test]
    fn pane_state_event_carries_pane_or_null() {
        let d = detail_of(&pane_state_to_js("p1", None));
        assert_eq!(d["project_id"], "p1");
        assert!(d["pane"].is_null());
        let pane = crate::echoes::store::PaneState {
            estimate_step: None,
            estimate_session_id: None,
            cad_step: None,
            last_screen: Some("estimate".into()),
            companion_open: true,
            companion_side: "left".into(),
        };
        let d = detail_of(&pane_state_to_js("p1", Some(&pane)));
        assert_eq!(d["pane"]["last_screen"], "estimate");
        assert_eq!(d["pane"]["companion_open"], true);
        assert_eq!(d["pane"]["companion_side"], "left");
    }

    /// S2: 工程の事実は `{project_id, facts, seq}`（空の案件は sources null / 配列空）。
    #[test]
    fn phases_event_carries_facts() {
        let d = detail_of(&phases_to_js("p1", &phases::PhaseFacts::default(), 7));
        assert_eq!(d["project_id"], "p1");
        // 図面文書と同じ、集め始めた順の番号（古い配信を画面が捨てる）。
        assert_eq!(d["seq"], 7);
        assert!(d["facts"]["sources"].is_null());
        assert_eq!(d["facts"]["sessions"], serde_json::json!([]));
        assert_eq!(d["facts"]["deliveries"], serde_json::json!([]));
        assert!(d["facts"].get("store_error").is_none());
    }

    /// S3: 積算 Screen の材料は `{project_id, view: {session, store_error?}, seq}`。
    #[test]
    fn estimate_event_carries_view() {
        let d = detail_of(&estimate_to_js("p1", &estimate::EstimateView::default(), 7));
        assert_eq!(d["project_id"], "p1");
        assert!(d["view"]["session"].is_null());
        assert_eq!(d["seq"], 7);
        assert!(d["view"].get("store_error").is_none());
        let v = estimate::EstimateView {
            session: None,
            store_error: Some("版が新しい".into()),
        };
        let d = detail_of(&estimate_to_js("p1", &v, 8));
        assert_eq!(d["view"]["store_error"], "版が新しい");
    }

    /// S3: 図面ページは `{project_id, file, page, pages, dpi, png: data URL | null, error}`。
    /// 成功は data URL（`<img src>` にそのまま入る）、失敗は png null + error の文。
    #[test]
    fn page_event_carries_data_url_or_error() {
        let ok = Ok(RenderedPage {
            png: vec![0x89, b'P', b'N', b'G'],
            mime: "image/png",
            pages: Some(17),
            dpi: 150,
            cached: true,
        });
        let d = detail_of(&page_to_js("p1", "01_意匠図/A-01.pdf", 3, &ok, Some("r1")));
        assert_eq!(d["request_id"], "r1");
        assert_eq!(d["project_id"], "p1");
        assert_eq!(d["file"], "01_意匠図/A-01.pdf");
        assert_eq!(d["page"], 3);
        assert_eq!(d["pages"], 17);
        assert_eq!(d["dpi"], 150);
        assert_eq!(d["png"], "data:image/png;base64,iVBORw==");
        assert!(d["error"].is_null());
        assert_eq!(d["cached"], true);

        let err: Result<RenderedPage, String> = Err("未ダウンロードの図面です".into());
        let d = detail_of(&page_to_js("p1", "x.pdf", 1, &err, Some("r2")));
        assert_eq!(d["request_id"], "r2");
        assert!(d["png"].is_null());
        assert!(d["pages"].is_null());
        assert_eq!(d["error"], "未ダウンロードの図面です");
    }

    /// 手書き図面の取り込みと画像ファイルの直接描画（poppler 不要）。
    #[test]
    fn save_sketch_and_render_image_page() {
        use base64::Engine as _;
        let tmp = tempfile::tempdir().unwrap();
        let cache = pages::PageCache::new(tmp.path().join("cache"), pages::DEFAULT_CAP_BYTES);
        let b64 = base64::engine::general_purpose::STANDARD.encode(b"\xff\xd8\xff\xe0jpeg");

        // 正常保存とサブフォルダ作成
        let saved = save_sketch_file(
            tmp.path(),
            "手書き/sketch-1F-001.jpg",
            &format!("data:image/jpeg;base64,{b64}"),
        )
        .unwrap();
        assert_eq!(saved, "手書き/sketch-1F-001.jpg");
        assert_eq!(
            std::fs::read(tmp.path().join("手書き/sketch-1F-001.jpg")).unwrap(),
            b"\xff\xd8\xff\xe0jpeg"
        );

        // 同名ファイルの上書き・GFP 管理フォルダ・親パス・隠しファイル・非対応拡張子は拒否
        assert!(
            save_sketch_file(tmp.path(), "手書き/sketch-1F-001.jpg", &b64)
                .unwrap_err()
                .contains("既に存在")
        );
        assert!(
            save_sketch_file(tmp.path(), "GFP/sketch-1F-001.jpg", &b64)
                .unwrap_err()
                .contains("GFP")
        );
        assert!(save_sketch_file(tmp.path(), "../sketch.jpg", &b64).is_err());
        assert!(save_sketch_file(tmp.path(), ".hidden.jpg", &b64).is_err());
        assert!(save_sketch_file(tmp.path(), "script.exe", &b64).is_err());

        // 画像ファイルは render_page でそのまま data:image/jpeg として返る
        let rendered = render_page(
            Some(tmp.path()),
            "手書き/sketch-1F-001.jpg",
            1,
            None,
            &cache,
        )
        .unwrap();
        assert_eq!(rendered.mime, "image/jpeg");
        assert_eq!(rendered.pages, Some(1));
        let d = detail_of(&page_to_js(
            "p1",
            "手書き/sketch-1F-001.jpg",
            1,
            &Ok(rendered),
            Some("r-img"),
        ));
        assert!(
            d["png"]
                .as_str()
                .unwrap()
                .starts_with("data:image/jpeg;base64,")
        );
    }

    /// iPhone 既定の HEIC/HEIF 写真は取り込み時に .jpg へ自動変換保存され、直置きの .heic も回転補正付き JPEG でプレビューできる。
    #[test]
    fn save_and_render_heic_converts_to_jpeg_with_orientation() {
        use base64::Engine as _;
        // macOS sips で生成した 16x8 RGB の最小有効 HEIC (532B、irot box 付き)
        const SAMPLE_HEIC_B64: &str = "AAAAJGZ0eXBoZWljAAAAAG1pZjFNaVBybWlhZk1pSEJoZWljAAABhm1ldGEAAAAAAAAAIWhkbHIAAAAAAAAAAHBpY3QAAAAAAAAAAAAAAAAAAAAAJGRpbmYAAAAcZHJlZgAAAAAAAAABAAAADHVybCAAAAABAAAADnBpdG0AAAAAAAEAAAAjaWluZgAAAAAAAQAAABVpbmZlAgAAAAABAABodmMxAAAAAOZpcHJwAAAAxWlwY28AAAATY29scm5jbHgAAgACAAaAAAAADGNsbGkAywBAAAAAFGlzcGUAAAAAAAAAEAAAAAgAAAAJaXJvdAAAAAAQcGl4aQAAAAADCAgIAAAAcWh2Y0MBA3AAAACwAAAAAAAe8AD8/fj4AAALA6AAAQAXQAEMAf//A3AAAAMAsAAAAwAAAwAecCShAAEAI0IBAQNwAAADALAAAAMAAAMAHqAUIEHAkw7iHuRZVNwICBgCogABAAlEAcBhcshAUyQAAAAZaXBtYQAAAAAAAAABAAEGgQIDBYaEAAAAHmlsb2MAAAAARAAAAQABAAAAAQAAAboAAABaAAAAAW1kYXQAAAAAAAAAagAAAFYoAa+jeRpjHbSo+kCTJpfdOUtgI7tSt3fK/BSRdtJFRtMsN/JzI78pf5y+HxyoZ6xSlfV6J8BpH/vwo1+HpHgNcYga47p/9Qpf+zhE+7wPp5rW1FIEfw==";

        let tmp = tempfile::tempdir().unwrap();
        let cache = pages::PageCache::new(tmp.path().join("cache"), pages::DEFAULT_CAP_BYTES);

        // 1. UI 側で拡張子が .jpg に正規化された target_path に生 HEIC バイト列を渡しても JPEG に変換して保存する
        let saved_jpg =
            save_sketch_file(tmp.path(), "手書き/sketch-1F-001.jpg", SAMPLE_HEIC_B64).unwrap();
        assert_eq!(saved_jpg, "手書き/sketch-1F-001.jpg");
        let jpg_bytes = std::fs::read(tmp.path().join("手書き/sketch-1F-001.jpg")).unwrap();
        assert!(jpg_bytes.starts_with(&[0xFF, 0xD8, 0xFF]));
        let decoded =
            image::load_from_memory_with_format(&jpg_bytes, image::ImageFormat::Jpeg).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (16, 8));

        // 2. .HEIC / .heif や実体が HEIC の別拡張子（.png 等）が渡された場合も .jpg へ書き換えて保存する
        let saved_from_heic =
            save_sketch_file(tmp.path(), "手書き/sketch-1F-002.HEIC", SAMPLE_HEIC_B64).unwrap();
        assert_eq!(saved_from_heic, "手書き/sketch-1F-002.jpg");
        assert!(tmp.path().join("手書き/sketch-1F-002.jpg").exists());
        assert!(!tmp.path().join("手書き/sketch-1F-002.HEIC").exists());

        let saved_from_png_named_heic =
            save_sketch_file(tmp.path(), "手書き/sketch-1F-003.png", SAMPLE_HEIC_B64).unwrap();
        assert_eq!(saved_from_png_named_heic, "手書き/sketch-1F-003.jpg");
        assert!(tmp.path().join("手書き/sketch-1F-003.jpg").exists());
        assert!(!tmp.path().join("手書き/sketch-1F-003.png").exists());

        // 3. 案件フォルダへ直置きされた .HEIC（irot=1: 90度反時計回り回転 → 8x16）も render_page で JPEG として描画できる
        let mut rotated_heic = base64::engine::general_purpose::STANDARD
            .decode(SAMPLE_HEIC_B64)
            .unwrap();
        assert_eq!(&rotated_heic[237..242], b"irot\x00");
        rotated_heic[241] = 1;
        std::fs::write(tmp.path().join("手書き/IMG_9001.HEIC"), &rotated_heic).unwrap();

        let rendered =
            render_page(Some(tmp.path()), "手書き/IMG_9001.HEIC", 1, None, &cache).unwrap();
        assert_eq!(rendered.mime, "image/jpeg");
        assert_eq!(rendered.pages, Some(1));
        let rendered_img =
            image::load_from_memory_with_format(&rendered.png, image::ImageFormat::Jpeg).unwrap();
        assert_eq!((rendered_img.width(), rendered_img.height()), (8, 16));
        // render_page は読み取り専用なので元ファイルはそのまま残る
        assert_eq!(
            std::fs::read(tmp.path().join("手書き/IMG_9001.HEIC")).unwrap(),
            rotated_heic
        );

        // 4. 壊れた HEIC は保存・プレビューともに明確なエラーで拒否する
        let bad_b64 = base64::engine::general_purpose::STANDARD.encode(b"not-a-valid-heic");
        assert!(
            save_sketch_file(tmp.path(), "手書き/bad.heic", &bad_b64)
                .unwrap_err()
                .contains("HEIC")
        );
        std::fs::write(tmp.path().join("手書き/broken.heif"), b"not-a-valid-heic").unwrap();
        assert!(
            render_page(Some(tmp.path()), "手書き/broken.heif", 1, None, &cache)
                .unwrap_err()
                .contains("HEIC")
        );
    }

    /// S3: 案件フォルダ無し / 案件外 / 無いファイルは pdftoppm を呼ばずに理由を返す（poppler 不要）。
    #[test]
    fn render_page_refuses_before_rendering() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = pages::PageCache::new(tmp.path().join("cache"), pages::DEFAULT_CAP_BYTES);
        assert!(
            render_page(None, "a.pdf", 1, None, &cache)
                .unwrap_err()
                .contains("案件フォルダ")
        );
        assert!(
            render_page(Some(tmp.path()), "../a.pdf", 1, None, &cache)
                .unwrap_err()
                .contains("案件フォルダの外")
        );
        assert!(
            render_page(Some(tmp.path()), "無い.pdf", 1, None, &cache)
                .unwrap_err()
                .contains("見つかりません")
        );
    }
    /// S3: 実 PDF（fixture）を描くと PNG（署名 `\x89PNG`）とページ数が返る。pdftoppm / pdfinfo が無い環境は skip。
    #[test]
    fn render_page_renders_fixture_pdf() {
        if std::process::Command::new("pdftoppm")
            .arg("-v")
            .output()
            .is_err()
        {
            eprintln!("pdftoppm 不在のため skip");
            return;
        }
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures/pdf/sample-drawing-ja.pdf");
        if !fixture.is_file() {
            eprintln!("fixture 不在のため skip");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("資料")).unwrap();
        std::fs::copy(&fixture, tmp.path().join("資料/guide.pdf")).unwrap();
        let cache = pages::PageCache::new(tmp.path().join("cache"), pages::DEFAULT_CAP_BYTES);
        let r = render_page(Some(tmp.path()), "資料/guide.pdf", 1, Some(72), &cache).unwrap();
        assert!(!r.cached, "初回は miss");
        assert_eq!(&r.png[..4], b"\x89PNG");
        assert_eq!(r.dpi, 72);
        assert!(r.pages.is_some_and(|n| n >= 1));
        // 範囲外のページは Err（GUI が「再試行」を出せる文）
        assert!(render_page(Some(tmp.path()), "資料/guide.pdf", 9999, Some(72), &cache).is_err());
        // Q6: 2 回目はディスクキャッシュ hit（同じ bytes、pages も返る）。dpi が違えば miss
        let again = render_page(Some(tmp.path()), "資料/guide.pdf", 1, Some(72), &cache).unwrap();
        assert!(again.cached, "2 回目は hit");
        assert_eq!(again.png, r.png);
        assert_eq!(again.pages, r.pages);
        assert!(
            cache
                .get(
                    &pages::file_sha256(&tmp.path().join("資料/guide.pdf")).unwrap(),
                    1,
                    72
                )
                .is_some()
        );
        assert!(
            !render_page(Some(tmp.path()), "資料/guide.pdf", 1, Some(100), &cache)
                .unwrap()
                .cached
        );
        // キーは内容の sha256 なので、別の案件フォルダに同じ PDF があれば 1 回目から hit（案件をまたいで共有）
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(other.path().join("図面")).unwrap();
        std::fs::copy(&fixture, other.path().join("図面/同じ図面集.pdf")).unwrap();
        let shared = render_page(
            Some(other.path()),
            "図面/同じ図面集.pdf",
            1,
            Some(72),
            &cache,
        )
        .unwrap();
        assert!(shared.cached, "別案件でも内容が同じなら hit");
        assert_eq!(shared.png, r.png);
    }
}

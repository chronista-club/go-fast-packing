//! `gfp-desktop-core` をインプロセスで駆動する Tokio バックグラウンドブリッジ。
//!
//! UI スレッド（GPUI）とは `RuntimeCmd` / `RuntimeEvent` の非同期チャネルのみで通信し、
//! ファイル I/O・Agent CLI spawn・MCP 接続が描画フレームをブロックしない構造を保つ。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gfp_case_store::review_versions::Query as ReviewQuery;
use gfp_desktop_core::box_case::Prepared as PreparedCase;
use gfp_desktop_core::box_drive;
use gfp_desktop_core::creo::{self, Atlas as CreoAtlas, connection::Service as CreoService};
use gfp_desktop_core::drive_settings;
use gfp_desktop_core::echoes::codex_host::{CodexEngine, CodexHostConfig};
use gfp_desktop_core::echoes::policy::PathPolicy;
use gfp_desktop_core::echoes::pool::{LanePool, default_cap};
use gfp_desktop_core::echoes::preferences::Preferences;
use gfp_desktop_core::echoes::transcript::body_events as transcript_body_events;
use gfp_desktop_core::echoes::turn_tracking::TurnTracking;
use gfp_desktop_core::echoes::{
    AgyAgentHost, AgyHostConfig, ChatHost, CodexAgentHost, DEFAULT_PERMISSION_MODE,
    EchoesAgentHost, EchoesEvent, EchoesHostConfig, EngineKind, McpAuth, ProjectRow, ProjectStore,
    ProjectView, StoreRecorder, replay_log, workspace,
};
use gfp_desktop_core::estimate::SessionView;
use gfp_desktop_core::estimate_workspace;
use gfp_desktop_core::phases::{self, PhaseFacts};
use gfp_desktop_core::plan_view::{self, PlanView};
use gfp_desktop_core::sources::{self, SourcesLedger};
use gfp_estimate_core::session::review_version::{ReviewInput, SavedSource};
use gfp_estimate_core::update::UpdateRequest;
use tokio::sync::{Mutex, mpsc};
use uuid::Uuid;

use crate::cad_viewport::{self, CadDocumentBundle};
use crate::chat_model::{ConversationSummary, GfpTheme, parse_engine_str};
use crate::estimate_model::{
    EstimateSessionRow, EstimateVersionRow, RestorePreviewView, ReviewPreviewView, ReviewReadView,
};

#[derive(Debug, Clone, Default)]
pub struct DriveRootStatus {
    pub path: Option<String>,
    pub available: bool,
    pub error: Option<String>,
    pub env_override: bool,
}

#[derive(Debug, Clone)]
pub enum CreoCmdAction {
    Check,
    Connect,
    Disconnect,
    Select(String),
    Clear,
}

#[derive(Debug, Clone, Default)]
pub struct CreoStatusView {
    pub project_id: String,
    pub connected: bool,
    pub atlases: Vec<CreoAtlas>,
    pub selected: Option<CreoAtlas>,
    pub error: Option<String>,
    pub case_error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum RuntimeCmd {
    LoadInitial,
    AttachProject {
        project_id: String,
    },
    SelectConversation {
        project_id: String,
        key: String,
    },
    ReloadCad {
        project_id: String,
    },
    LoadCaseDocs {
        project_id: String,
    },
    LoadEstimate {
        project_id: String,
        session_id: Option<String>,
        revision: Option<u64>,
    },
    LoadReviewState {
        project_id: String,
        session_id: String,
        generation: u64,
    },
    PreviewReviewVersion {
        project_id: String,
        session_id: String,
        input: ReviewInput,
        generation: u64,
    },
    CommitReviewVersion {
        project_id: String,
        session_id: String,
        request: Box<UpdateRequest>,
        generation: u64,
    },
    ExportReviewCsv {
        project_id: String,
        session_id: String,
        version_id: Uuid,
        generation: u64,
    },
    PreviewRestoreVersion {
        project_id: String,
        session_id: String,
        source: SavedSource,
        generation: u64,
    },
    CommitRestoreVersion {
        project_id: String,
        session_id: String,
        request: Box<UpdateRequest>,
        generation: u64,
    },
    ScanSources {
        project_id: String,
    },
    RevealInFinder {
        project_id: String,
        /// 案件フォルダ相対パス（空文字の場合は案件フォルダ自体を開く）
        rel_path: String,
    },
    SaveMaterials {
        project_id: String,
        palette: cad_plan::MaterialPalette,
    },
    Submit {
        project_id: String,
        text: String,
    },
    StopTurn {
        project_id: String,
    },
    SwitchEngine {
        engine: EngineKind,
    },
    UpdateEngineConfig {
        project_id: String,
        engine: EngineKind,
        model: String,
        thinking: String,
        mode: String,
    },
    NewConversation {
        project_id: String,
    },
    SetTheme {
        theme: GfpTheme,
        dark: bool,
    },
    OpenCaseFolder {
        path: PathBuf,
    },
    LoadDriveStatus,
    SetDriveRoot {
        path: PathBuf,
    },
    OpenDriveRootInFinder,
    CreoAction {
        generation: u64,
        project_id: String,
        action: CreoCmdAction,
    },
}

#[derive(Debug, Clone)]
pub enum RuntimeEvent {
    InitialLoaded {
        projects: Vec<ProjectRow>,
        conversations: HashMap<String, Vec<ConversationSummary>>,
        active_project_id: Option<String>,
        engine: EngineKind,
        theme: GfpTheme,
        theme_dark: bool,
        settings_error: Option<String>,
    },
    ProjectsUpdated {
        projects: Vec<ProjectRow>,
        conversations: HashMap<String, Vec<ConversationSummary>>,
        active_project_id: Option<String>,
    },
    ChatEvent {
        project_id: String,
        event: EchoesEvent,
    },
    BusyChanged {
        project_id: String,
        busy: bool,
    },
    PlanLoaded {
        project_id: String,
        generation: u64,
        view: PlanView,
    },
    CadBundleLoaded {
        project_id: String,
        generation: u64,
        bundle: Option<CadDocumentBundle>,
    },
    CaseDocsLoaded {
        project_id: String,
        generation: u64,
        ledger: SourcesLedger,
        phases: PhaseFacts,
        scanning: bool,
        error: Option<String>,
    },
    SourcesScanFinished {
        project_id: String,
        generation: u64,
        ledger: SourcesLedger,
        phases: PhaseFacts,
        error: Option<String>,
    },
    EstimateLoaded {
        project_id: String,
        generation: u64,
        sessions: Vec<EstimateSessionRow>,
        session: Option<Box<SessionView>>,
        versions: Vec<EstimateVersionRow>,
        archived: bool,
        historical: bool,
        error: Option<String>,
    },
    ReviewStateLoaded {
        project_id: String,
        session_id: String,
        generation: u64,
        state: Option<Box<ReviewReadView>>,
        error: Option<String>,
    },
    ReviewPreviewLoaded {
        project_id: String,
        session_id: String,
        generation: u64,
        preview: Option<Box<ReviewPreviewView>>,
        error: Option<String>,
    },
    RestorePreviewLoaded {
        project_id: String,
        session_id: String,
        generation: u64,
        preview: Option<Box<RestorePreviewView>>,
        error: Option<String>,
    },
    ReviewActionCompleted {
        project_id: String,
        session_id: String,
        generation: u64,
        ok: bool,
        message: String,
        exported_path: Option<String>,
    },
    EngineChanged {
        engine: EngineKind,
        error: Option<String>,
    },
    StopFailed {
        project_id: String,
        message: String,
    },
    DriveStatusLoaded {
        status: DriveRootStatus,
    },
    CaseActionNotice {
        error: bool,
        message: String,
    },
    CreoUpdated {
        generation: u64,
        view: CreoStatusView,
    },
}

#[derive(Clone)]
pub struct RuntimeHandle {
    cmd_tx: mpsc::UnboundedSender<RuntimeCmd>,
}

impl RuntimeHandle {
    pub fn send(&self, cmd: RuntimeCmd) {
        let _ = self.cmd_tx.send(cmd);
    }
}

struct BackendState {
    pool: LanePool<ChatHost>,
    activity: TurnTracking,
    preferences: Preferences,
    active_project_id: String,
    agy_config_intents: HashMap<String, Vec<(String, String)>>,
    spawned_creo: HashMap<String, Option<String>>,
}

pub fn spawn_runtime() -> anyhow::Result<(RuntimeHandle, async_channel::Receiver<RuntimeEvent>)> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<RuntimeCmd>();
    let (ev_tx, ev_rx) = async_channel::unbounded::<RuntimeEvent>();

    std::thread::Builder::new()
        .name("gfp-gpui-runtime".into())
        .spawn(move || {
            rt.block_on(async move {
                if let Err(e) = workspace::ensure_scaffold() {
                    tracing::warn!("workspace scaffold 失敗（続行）: {e}");
                }
                let mcp_auth = Arc::new(McpAuth::local(workspace::root()));
                let store = Arc::new(std::sync::Mutex::new(ProjectStore::load()));
                let prefs =
                    Preferences::load(workspace::root().join("settings.json"), EngineKind::Claude);
                let state = Arc::new(Mutex::new(BackendState {
                    pool: LanePool::new(default_cap()),
                    activity: TurnTracking::default(),
                    preferences: prefs,
                    active_project_id: String::new(),
                    agy_config_intents: HashMap::new(),
                    spawned_creo: HashMap::new(),
                }));

                while let Some(cmd) = cmd_rx.recv().await {
                    // コマンドは FIFO 逐次処理して SwitchEngine -> Submit や AttachProject の順序を保証する
                    handle_cmd(
                        cmd,
                        Arc::clone(&state),
                        Arc::clone(&store),
                        Arc::clone(&mcp_auth),
                        ev_tx.clone(),
                    )
                    .await;
                }
            });
        })?;

    Ok((RuntimeHandle { cmd_tx }, ev_rx))
}

fn project_cwd(project_id: &str, view: Option<&ProjectView>) -> String {
    view.and_then(|v| v.case_dir.as_ref())
        .map(|d| workspace::case_gfp_dir(d))
        .unwrap_or_else(|| workspace::project_dir(project_id))
        .to_string_lossy()
        .into_owned()
}

fn resolve_engine(view: Option<&ProjectView>, fallback: EngineKind) -> EngineKind {
    view.and_then(|v| v.engine.as_deref())
        .and_then(parse_engine_str)
        .unwrap_or(fallback)
}

fn collect_conversations(
    store: &std::sync::Mutex<ProjectStore>,
    projects: &[ProjectRow],
) -> HashMap<String, Vec<ConversationSummary>> {
    let Ok(s) = store.lock() else {
        return HashMap::new();
    };
    let mut map = HashMap::with_capacity(projects.len());
    for p in projects {
        let fallback_eng = parse_engine_str(&p.engine).unwrap_or(EngineKind::Claude);
        let sessions = s.conversations(&p.id);
        let mut items: Vec<ConversationSummary> = sessions
            .into_iter()
            .enumerate()
            .map(|(idx, meta)| {
                let key = meta.key.clone().unwrap_or_else(|| "legacy".to_string());
                let title = meta
                    .title
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| {
                        if idx == 0 {
                            "メインチャット".to_string()
                        } else {
                            format!("チャット {}", idx + 1)
                        }
                    });
                let engine = meta
                    .engine
                    .as_deref()
                    .and_then(parse_engine_str)
                    .unwrap_or(fallback_eng);
                ConversationSummary {
                    key,
                    title,
                    engine,
                    active: idx == 0,
                }
            })
            .collect();
        if items.is_empty() {
            items.push(ConversationSummary {
                key: "legacy".to_string(),
                title: "メインチャット".to_string(),
                engine: fallback_eng,
                active: true,
            });
        }
        map.insert(p.id.clone(), items);
    }
    map
}

async fn handle_cmd(
    cmd: RuntimeCmd,
    state: Arc<Mutex<BackendState>>,
    store: Arc<std::sync::Mutex<ProjectStore>>,
    mcp_auth: Arc<McpAuth>,
    ev_tx: async_channel::Sender<RuntimeEvent>,
) {
    match cmd {
        RuntimeCmd::LoadInitial => {
            let projects = store.lock().map(|s| s.list()).unwrap_or_default();
            let conversations = collect_conversations(&store, &projects);
            let active = projects.first().map(|p| p.id.clone());
            let (engine, theme, theme_dark, settings_error) = {
                let mut st = state.lock().await;
                if let Some(id) = &active {
                    st.active_project_id = id.clone();
                }
                let (theme, theme_dark) =
                    GfpTheme::from_saved_with_mode(st.preferences.theme.as_deref());
                (
                    st.preferences.engine,
                    theme,
                    theme_dark,
                    st.preferences.error.clone(),
                )
            };
            let _ = ev_tx
                .send(RuntimeEvent::InitialLoaded {
                    projects,
                    conversations,
                    active_project_id: active.clone(),
                    engine,
                    theme,
                    theme_dark,
                    settings_error,
                })
                .await;
            if let Some(project_id) = active {
                attach_project(project_id, state, store, ev_tx.clone()).await;
            }
            if let Ok(status) = tokio::task::spawn_blocking(current_drive_status).await {
                let _ = ev_tx.send(RuntimeEvent::DriveStatusLoaded { status }).await;
            }
        }
        RuntimeCmd::AttachProject { project_id } => {
            attach_project(project_id, state, store, ev_tx).await;
        }
        RuntimeCmd::SelectConversation { project_id, key } => {
            let (already_active, current_engine) = store
                .lock()
                .ok()
                .and_then(|s| s.view(&project_id))
                .map(|v| {
                    let cur_key = v.conversation_key.as_deref().unwrap_or("legacy");
                    let eng = v.engine.as_deref().and_then(parse_engine_str);
                    (cur_key == key, eng)
                })
                .unwrap_or((false, None));

            if already_active {
                let need_attach = {
                    let mut st = state.lock().await;
                    if let Some(eng) = current_engine
                        && st.preferences.engine != eng
                    {
                        let _ = st.preferences.save(eng);
                    }
                    st.active_project_id != project_id
                };
                if let Some(eng) = current_engine {
                    let _ = ev_tx
                        .send(RuntimeEvent::EngineChanged {
                            engine: eng,
                            error: None,
                        })
                        .await;
                }
                if need_attach {
                    attach_project(project_id, state, store, ev_tx).await;
                }
                return;
            }

            let (busy, need_attach) = {
                let st = state.lock().await;
                (
                    st.activity.is_busy(&project_id),
                    st.active_project_id != project_id,
                )
            };
            if busy {
                if need_attach {
                    attach_project(project_id.clone(), state, store, ev_tx.clone()).await;
                }
                let _ = ev_tx
                    .send(RuntimeEvent::ChatEvent {
                        project_id,
                        event: EchoesEvent::Notice {
                            message: "応答中は会話を切り替えられません。".into(),
                        },
                    })
                    .await;
                return;
            }

            let removed = {
                let mut st = state.lock().await;
                let old = st.pool.remove(&project_id);
                if old.is_some() {
                    st.activity.retire_host(&project_id);
                }
                old
            };
            if let Some(mut host) = removed {
                host.stop().await;
            }
            let selected_engine = if let Ok(mut s) = store.lock() {
                if let Err(e) = s.select_conversation(&project_id, &key) {
                    tracing::warn!("会話切替失敗: {e}");
                }
                s.view(&project_id)
                    .and_then(|v| v.engine.as_deref().and_then(parse_engine_str))
            } else {
                None
            };
            if let Some(eng) = selected_engine {
                {
                    let mut st = state.lock().await;
                    if st.preferences.engine != eng {
                        let _ = st.preferences.save(eng);
                    }
                }
                let _ = ev_tx
                    .send(RuntimeEvent::EngineChanged {
                        engine: eng,
                        error: None,
                    })
                    .await;
            }
            let projects = store.lock().map(|s| s.list()).unwrap_or_default();
            let conversations = collect_conversations(&store, &projects);
            let _ = ev_tx
                .send(RuntimeEvent::ProjectsUpdated {
                    projects,
                    conversations,
                    active_project_id: Some(project_id.clone()),
                })
                .await;
            attach_project(project_id, state, store, ev_tx).await;
        }
        RuntimeCmd::ReloadCad { project_id } => {
            spawn_cad_reload(project_id.clone(), &store, &ev_tx);
            spawn_case_docs_reload(project_id.clone(), &store, &ev_tx);
            spawn_estimate_reload(project_id, None, None, &store, &ev_tx);
        }
        RuntimeCmd::LoadCaseDocs { project_id } => {
            spawn_case_docs_reload(project_id, &store, &ev_tx);
        }
        RuntimeCmd::LoadEstimate {
            project_id,
            session_id,
            revision,
        } => {
            spawn_estimate_reload(project_id, session_id, revision, &store, &ev_tx);
        }
        RuntimeCmd::LoadReviewState {
            project_id,
            session_id,
            generation,
        } => {
            spawn_review_state_load(project_id, session_id, generation, &store, &ev_tx);
        }
        RuntimeCmd::PreviewReviewVersion {
            project_id,
            session_id,
            input,
            generation,
        } => {
            spawn_review_preview(project_id, session_id, input, generation, &store, &ev_tx);
        }
        RuntimeCmd::CommitReviewVersion {
            project_id,
            session_id,
            request,
            generation,
        } => {
            spawn_review_commit(
                project_id,
                session_id,
                *request,
                generation,
                "確認版を保存しました",
                &store,
                &ev_tx,
            );
        }
        RuntimeCmd::ExportReviewCsv {
            project_id,
            session_id,
            version_id,
            generation,
        } => {
            spawn_review_export_csv(
                project_id, session_id, version_id, generation, &store, &ev_tx,
            );
        }
        RuntimeCmd::PreviewRestoreVersion {
            project_id,
            session_id,
            source,
            generation,
        } => {
            spawn_restore_preview(project_id, session_id, source, generation, &store, &ev_tx);
        }
        RuntimeCmd::CommitRestoreVersion {
            project_id,
            session_id,
            request,
            generation,
        } => {
            spawn_review_commit(
                project_id,
                session_id,
                *request,
                generation,
                "過去版から新しい保存版として復元しました",
                &store,
                &ev_tx,
            );
        }
        RuntimeCmd::ScanSources { project_id } => {
            spawn_sources_scan(project_id, &store, &ev_tx);
        }
        RuntimeCmd::RevealInFinder {
            project_id,
            rel_path,
        } => {
            reveal_in_finder(&project_id, &rel_path, &store);
        }
        RuntimeCmd::SaveMaterials {
            project_id,
            palette,
        } => {
            let case_dir = store
                .lock()
                .ok()
                .and_then(|s| s.view(&project_id))
                .and_then(|v| v.case_dir);
            if let Some(dir) = case_dir {
                let gfp_dir = dir.join("GFP");
                let target = gfp_dir.join("materials.gfp");
                let tmp = gfp_dir.join(".materials.gfp.tmp");
                let kdl = cad_plan::format_materials_kdl(&palette);
                if let Err(e) = std::fs::create_dir_all(&gfp_dir)
                    .and_then(|_| std::fs::write(&tmp, kdl))
                    .and_then(|_| std::fs::rename(&tmp, &target))
                {
                    tracing::warn!("GFP/materials.gfp 保存失敗: {e}");
                }
            }
        }
        RuntimeCmd::Submit { project_id, text } => {
            submit_message(project_id, text, state, store, mcp_auth, ev_tx).await;
        }
        RuntimeCmd::StopTurn { project_id } => {
            let st = state.lock().await;
            match st.pool.get(&project_id) {
                Some(ChatHost::Agy(host)) => {
                    if let Err(e) = host.interrupt() {
                        let _ = ev_tx
                            .send(RuntimeEvent::StopFailed {
                                project_id,
                                message: format!("停止に失敗しました: {e}"),
                            })
                            .await;
                    }
                }
                Some(ChatHost::Codex(_)) => {
                    let _ = ev_tx
                        .send(RuntimeEvent::StopFailed {
                            project_id,
                            message: "Codex の途中停止は次フェーズで対応予定です。".into(),
                        })
                        .await;
                }
                _ => {
                    let _ = ev_tx
                        .send(RuntimeEvent::StopFailed {
                            project_id,
                            message: "停止できる応答が見つかりませんでした。".into(),
                        })
                        .await;
                }
            }
        }
        RuntimeCmd::SwitchEngine { engine } => {
            let err = {
                let mut st = state.lock().await;
                st.preferences.save(engine).err().map(|e| e.to_string())
            };
            let _ = ev_tx
                .send(RuntimeEvent::EngineChanged { engine, error: err })
                .await;
        }
        RuntimeCmd::UpdateEngineConfig {
            project_id,
            engine,
            model,
            thinking,
            mode,
        } => {
            if let Ok(mut s) = store.lock() {
                match engine {
                    EngineKind::Claude => {
                        s.set_model(&project_id, Some(model.clone()));
                        s.set_permission_mode(&project_id, Some(mode.clone()));
                    }
                    EngineKind::Codex => {
                        let conv_key = s
                            .view(&project_id)
                            .and_then(|v| v.conversation_key)
                            .unwrap_or_else(|| "legacy".to_string());
                        let sel = gfp_desktop_core::echoes::CodexSelection {
                            model: model.clone(),
                            effort: thinking.clone(),
                        };
                        if let Err(e) = s.set_codex_selection(&project_id, &conv_key, sel) {
                            tracing::warn!("Codex selection 保存失敗: {e}");
                        }
                    }
                    EngineKind::Agy => {}
                }
            }
            let mut st = state.lock().await;
            if engine == EngineKind::Agy {
                st.agy_config_intents.insert(
                    project_id.clone(),
                    vec![
                        ("model".into(), model.clone()),
                        ("thought_level".into(), thinking.clone()),
                        ("mode".into(), mode.clone()),
                    ],
                );
            }
            match st.pool.get(&project_id) {
                Some(ChatHost::Claude(host)) if engine == EngineKind::Claude => {
                    if let Err(e) = host.set_permission_mode(&mode).await {
                        tracing::warn!("Claude permission_mode 切替失敗: {e}");
                    }
                }
                Some(ChatHost::Agy(host)) if engine == EngineKind::Agy => {
                    let _ = host.set_config("model", &model).await;
                    let _ = host.set_config("thought_level", &thinking).await;
                    let _ = host.set_config("mode", &mode).await;
                }
                _ => {}
            }
        }
        RuntimeCmd::NewConversation { project_id } => {
            let removed = {
                let mut st = state.lock().await;
                if st.activity.is_busy(&project_id) {
                    let _ = ev_tx
                        .send(RuntimeEvent::ChatEvent {
                            project_id,
                            event: EchoesEvent::Notice {
                                message: "応答中は新しい会話を開始できません。".into(),
                            },
                        })
                        .await;
                    return;
                }
                let old = st.pool.remove(&project_id);
                if old.is_some() {
                    st.activity.retire_host(&project_id);
                }
                old
            };
            if let Some(mut host) = removed {
                host.stop().await;
            }
            let current_key = store
                .lock()
                .ok()
                .and_then(|s| s.view(&project_id))
                .and_then(|v| v.conversation_key)
                .unwrap_or_else(|| "legacy".to_string());
            let res = store
                .lock()
                .map_err(|_| anyhow::anyhow!("案件ストアのロックに失敗"))
                .and_then(|mut s| s.new_conversation(&project_id, &current_key));
            if let Err(e) = res {
                let _ = ev_tx
                    .send(RuntimeEvent::ChatEvent {
                        project_id,
                        event: EchoesEvent::Error {
                            message: format!("新しい会話を開始できませんでした: {e}"),
                        },
                    })
                    .await;
                return;
            }
            let projects = store.lock().map(|s| s.list()).unwrap_or_default();
            let conversations = collect_conversations(&store, &projects);
            let _ = ev_tx
                .send(RuntimeEvent::ProjectsUpdated {
                    projects,
                    conversations,
                    active_project_id: Some(project_id.clone()),
                })
                .await;
            let _ = ev_tx
                .send(RuntimeEvent::ChatEvent {
                    project_id: project_id.clone(),
                    event: EchoesEvent::ReplayStart,
                })
                .await;
            let _ = ev_tx
                .send(RuntimeEvent::ChatEvent {
                    project_id,
                    event: EchoesEvent::ReplayEnd { in_flight: false },
                })
                .await;
        }
        RuntimeCmd::SetTheme { theme, dark } => {
            let mut st = state.lock().await;
            if let Err(e) = st.preferences.save_theme(theme.saved_id(dark)) {
                tracing::warn!("テーマ保存失敗: {e}");
            }
        }
        RuntimeCmd::OpenCaseFolder { path } => {
            let engine_str = {
                let st = state.lock().await;
                st.preferences.engine.as_str().to_string()
            };
            let folder_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("新規案件")
                .to_string();
            let store_for_reg = Arc::clone(&store);
            let name_for_reg = folder_name.clone();
            let reg_res = tokio::task::spawn_blocking(move || {
                let prepared = PreparedCase {
                    name: name_for_reg.clone(),
                    path,
                    reused: false,
                };
                let mut s = store_for_reg
                    .lock()
                    .map_err(|_| "案件ストアのロックが壊れています".to_string())?;
                let project_id = prepared.register(&mut s, &engine_str)?;
                let display_name = s
                    .view(&project_id)
                    .map(|v| v.name)
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or(name_for_reg);
                Ok::<(String, String), String>((project_id, display_name))
            })
            .await
            .unwrap_or_else(|e| Err(format!("案件登録タスクが中断されました: {e}")));
            match reg_res {
                Ok((project_id, display_name)) => {
                    let projects = store.lock().map(|s| s.list()).unwrap_or_default();
                    let conversations = collect_conversations(&store, &projects);
                    let _ = ev_tx
                        .send(RuntimeEvent::ProjectsUpdated {
                            projects,
                            conversations,
                            active_project_id: Some(project_id.clone()),
                        })
                        .await;
                    let _ = ev_tx
                        .send(RuntimeEvent::CaseActionNotice {
                            error: false,
                            message: format!("案件「{display_name}」を開きました"),
                        })
                        .await;
                    attach_project(project_id, state, store, ev_tx).await;
                }
                Err(err) => {
                    let _ = ev_tx
                        .send(RuntimeEvent::CaseActionNotice {
                            error: true,
                            message: err,
                        })
                        .await;
                }
            }
        }
        RuntimeCmd::LoadDriveStatus => {
            if let Ok(status) = tokio::task::spawn_blocking(current_drive_status).await {
                let _ = ev_tx.send(RuntimeEvent::DriveStatusLoaded { status }).await;
            }
        }
        RuntimeCmd::SetDriveRoot { path } => {
            if std::env::var_os("GFP_BOX_DRIVE_ROOT").is_some() {
                let _ = ev_tx
                    .send(RuntimeEvent::CaseActionNotice {
                        error: true,
                        message: "環境変数 GFP_BOX_DRIVE_ROOT の参照先が優先されています".into(),
                    })
                    .await;
                return;
            }
            let display_path = path.display().to_string();
            let save_res = tokio::task::spawn_blocking(move || {
                let support = workspace::root();
                drive_settings::save(&support, &path).map(|()| current_drive_status())
            })
            .await
            .unwrap_or_else(|e| Err(anyhow::anyhow!("保存タスクが中断されました: {e}")));
            match save_res {
                Ok(status) => {
                    let _ = ev_tx.send(RuntimeEvent::DriveStatusLoaded { status }).await;
                    let _ = ev_tx
                        .send(RuntimeEvent::CaseActionNotice {
                            error: false,
                            message: format!("案件ルートを更新しました: {display_path}"),
                        })
                        .await;
                }
                Err(err) => {
                    let _ = ev_tx
                        .send(RuntimeEvent::CaseActionNotice {
                            error: true,
                            message: format!("案件ルートを保存できませんでした: {err}"),
                        })
                        .await;
                }
            }
        }
        RuntimeCmd::OpenDriveRootInFinder => {
            let open_res = tokio::task::spawn_blocking(|| -> Result<(), String> {
                let root = box_drive::configured_root()?;
                let _drive = box_drive::Drive::at(&root)?;
                #[cfg(target_os = "macos")]
                {
                    std::process::Command::new("open")
                        .arg(&root)
                        .spawn()
                        .map_err(|e| format!("Finder で開けませんでした: {e}"))?;
                    Ok(())
                }
                #[cfg(not(target_os = "macos"))]
                {
                    let _ = root;
                    Err("この OS では Finder 起動に対応していません".into())
                }
            })
            .await
            .unwrap_or_else(|e| Err(format!("フォルダ表示タスクが中断されました: {e}")));
            if let Err(message) = open_res {
                let _ = ev_tx
                    .send(RuntimeEvent::CaseActionNotice {
                        error: true,
                        message,
                    })
                    .await;
            }
        }
        RuntimeCmd::CreoAction {
            generation,
            project_id,
            action,
        } => {
            spawn_creo_action(generation, project_id, action, &store, &ev_tx);
        }
    }
}

fn creo_gfp_dir(store: &ProjectStore, project_id: &str) -> anyhow::Result<Option<PathBuf>> {
    if project_id.is_empty() {
        return Ok(None);
    }
    let view = store
        .view(project_id)
        .ok_or_else(|| anyhow::anyhow!("案件が見つかりません"))?;
    anyhow::ensure!(view.available, "案件フォルダが見つかりません");
    let path = view
        .case_dir
        .ok_or_else(|| anyhow::anyhow!("案件フォルダが未設定です"))?
        .join("GFP");
    anyhow::ensure!(path.is_dir(), "案件フォルダが見つかりません");
    Ok(Some(path))
}

fn spawn_creo_action(
    generation: u64,
    project_id: String,
    action: CreoCmdAction,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    ev_tx: &async_channel::Sender<RuntimeEvent>,
) {
    let store = Arc::clone(store);
    let tx = ev_tx.clone();
    tokio::spawn(async move {
        let view = execute_creo_action(&project_id, action, &store).await;
        let _ = tx
            .send(RuntimeEvent::CreoUpdated { generation, view })
            .await;
    });
}

async fn execute_creo_action(
    project_id: &str,
    action: CreoCmdAction,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
) -> CreoStatusView {
    let service = match CreoService::new() {
        Ok(s) => s,
        Err(err) => {
            return CreoStatusView {
                project_id: project_id.to_string(),
                connected: false,
                atlases: Vec::new(),
                selected: None,
                error: Some(err.to_string()),
                case_error: None,
            };
        }
    };

    let pid_ctx = project_id.to_string();
    let store_ctx = Arc::clone(store);
    let context = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let guard = store_ctx
            .lock()
            .map_err(|_| anyhow::anyhow!("案件を読めません"))?;
        let target = creo_gfp_dir(&guard, &pid_ctx)?;
        let selected = target
            .as_ref()
            .map(|path| creo::selection(path, &pid_ctx))
            .transpose()?
            .flatten();
        Ok((target, selected))
    })
    .await
    .unwrap_or_else(|e| Err(anyhow::anyhow!("Creo 設定読取が中断されました: {e}")));

    let (target, mut selected, case_error) = match context {
        Ok((target, selected)) => (target, selected, None),
        Err(err) => (None, None, Some(err.to_string())),
    };

    let op_res: anyhow::Result<(bool, Vec<CreoAtlas>)> = async {
        if matches!(action, CreoCmdAction::Select(_) | CreoCmdAction::Clear)
            && let Some(err) = &case_error
        {
            anyhow::bail!("{err}");
        }
        match action {
            CreoCmdAction::Connect => Ok((true, service.connect().await?)),
            CreoCmdAction::Disconnect => {
                tokio::task::spawn_blocking(move || service.disconnect())
                    .await
                    .map_err(|e| anyhow::anyhow!("Creo 切断タスクが中断されました: {e}"))??;
                Ok((false, Vec::new()))
            }
            CreoCmdAction::Check => Ok((true, service.check().await?)),
            CreoCmdAction::Select(atlas_id) => {
                let atlases = service.check().await?;
                let pid_save = project_id.to_string();
                let store_save = Arc::clone(store);
                let target_expected = target.clone();
                let atlases_save = atlases.clone();
                selected = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                    let guard = store_save
                        .lock()
                        .map_err(|_| anyhow::anyhow!("案件を読めません"))?;
                    anyhow::ensure!(
                        creo_gfp_dir(&guard, &pid_save)? == target_expected,
                        "案件フォルダが変わりました。再確認してください"
                    );
                    let path = target_expected
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("案件を選んでください"))?;
                    creo::save_selection(path, &pid_save, Some(&atlas_id), &atlases_save)?;
                    creo::selection(path, &pid_save)
                })
                .await
                .map_err(|e| anyhow::anyhow!("Atlas 保存が中断されました: {e}"))??;
                Ok((true, atlases))
            }
            CreoCmdAction::Clear => {
                let pid_clear = project_id.to_string();
                let store_clear = Arc::clone(store);
                let target_expected = target.clone();
                tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                    let guard = store_clear
                        .lock()
                        .map_err(|_| anyhow::anyhow!("案件を読めません"))?;
                    anyhow::ensure!(
                        creo_gfp_dir(&guard, &pid_clear)? == target_expected,
                        "案件フォルダが変わりました。再確認してください"
                    );
                    let path = target_expected
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("案件を選んでください"))?;
                    creo::save_selection(path, &pid_clear, None, &[])
                })
                .await
                .map_err(|e| anyhow::anyhow!("Atlas 解除が中断されました: {e}"))??;
                selected = None;
                match service.check().await {
                    Ok(atlases) => Ok((true, atlases)),
                    Err(_) => Ok((false, Vec::new())),
                }
            }
        }
    }
    .await;

    let (connected, atlases, error) = match op_res {
        Ok((connected, atlases)) => (connected, atlases, None),
        Err(err) => (false, Vec::new(), Some(err.to_string())),
    };

    CreoStatusView {
        project_id: project_id.to_string(),
        connected,
        atlases,
        selected,
        error,
        case_error,
    }
}

fn current_drive_status() -> DriveRootStatus {
    let env_override = std::env::var_os("GFP_BOX_DRIVE_ROOT").is_some();
    match box_drive::configured_root() {
        Ok(path) => {
            let err = box_drive::Drive::at(&path).err();
            DriveRootStatus {
                path: Some(path.display().to_string()),
                available: err.is_none(),
                error: err,
                env_override,
            }
        }
        Err(err) => DriveRootStatus {
            path: None,
            available: false,
            error: Some(err),
            env_override,
        },
    }
}

async fn attach_project(
    project_id: String,
    state: Arc<Mutex<BackendState>>,
    store: Arc<std::sync::Mutex<ProjectStore>>,
    ev_tx: async_channel::Sender<RuntimeEvent>,
) {
    let (in_flight, fallback_engine) = {
        let mut st = state.lock().await;
        st.active_project_id = project_id.clone();
        (st.activity.is_busy(&project_id), st.preferences.engine)
    };
    let view = store.lock().ok().and_then(|s| s.view(&project_id));
    let engine = resolve_engine(view.as_ref(), fallback_engine);
    let _ = ev_tx
        .send(RuntimeEvent::ChatEvent {
            project_id: project_id.clone(),
            event: EchoesEvent::ReplayStart,
        })
        .await;

    let events: Vec<EchoesEvent> = match engine {
        EngineKind::Claude => view
            .as_ref()
            .filter(|v| !v.session_id.is_empty())
            .map(|v| transcript_body_events(&v.session_id))
            .unwrap_or_default(),
        EngineKind::Codex | EngineKind::Agy => {
            let log_key = view.as_ref().and_then(|v| v.conversation_key.as_deref());
            replay_log::load_conversation(&project_id, log_key).unwrap_or_default()
        }
    };
    for event in events {
        let _ = ev_tx
            .send(RuntimeEvent::ChatEvent {
                project_id: project_id.clone(),
                event,
            })
            .await;
    }
    let _ = ev_tx
        .send(RuntimeEvent::ChatEvent {
            project_id: project_id.clone(),
            event: EchoesEvent::ReplayEnd { in_flight },
        })
        .await;
    let _ = ev_tx
        .send(RuntimeEvent::BusyChanged {
            project_id: project_id.clone(),
            busy: in_flight,
        })
        .await;

    // 案件の最新図面サマリ＋ CAD DisplayList＋資料台帳/納品事実＋積算ワークスペースをバックグラウンド読取
    spawn_cad_reload(project_id.clone(), &store, &ev_tx);
    spawn_case_docs_reload(project_id.clone(), &store, &ev_tx);
    spawn_estimate_reload(project_id, None, None, &store, &ev_tx);
}

static NEXT_CAD_RELOAD_GEN: AtomicU64 = AtomicU64::new(1);
static NEXT_DOCS_RELOAD_GEN: AtomicU64 = AtomicU64::new(1);
static NEXT_ESTIMATE_RELOAD_GEN: AtomicU64 = AtomicU64::new(1);

fn spawn_estimate_reload(
    project_id: String,
    session_id: Option<String>,
    revision: Option<u64>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    ev_tx: &async_channel::Sender<RuntimeEvent>,
) {
    let generation = NEXT_ESTIMATE_RELOAD_GEN.fetch_add(1, Ordering::Relaxed);
    let case_dir = store
        .lock()
        .ok()
        .and_then(|s| s.view(&project_id))
        .and_then(|v| v.case_dir);
    let Some(case_dir) = case_dir else {
        let _ = ev_tx.try_send(RuntimeEvent::EstimateLoaded {
            project_id,
            generation,
            sessions: Vec::new(),
            session: None,
            versions: Vec::new(),
            archived: false,
            historical: false,
            error: None,
        });
        return;
    };
    let tx = ev_tx.clone();
    tokio::task::spawn_blocking(move || {
        let list_view = estimate_workspace::gather(&case_dir, None);
        if let Some(err) = list_view.error {
            let _ = tx.try_send(RuntimeEvent::EstimateLoaded {
                project_id,
                generation,
                sessions: Vec::new(),
                session: None,
                versions: Vec::new(),
                archived: false,
                historical: false,
                error: Some(err),
            });
            return;
        }
        let sessions: Vec<EstimateSessionRow> = list_view
            .sessions
            .into_iter()
            .map(|s| EstimateSessionRow {
                id: s.id,
                project_name: s.project_name,
                revision: s.revision,
            })
            .collect();
        let matched = session_id
            .as_deref()
            .filter(|id| sessions.iter().any(|s| s.id == *id))
            .map(str::to_owned);
        let (target_id, target_revision) = match matched {
            Some(id) => (Some(id), revision),
            None => (sessions.first().map(|s| s.id.clone()), None),
        };
        let (session, versions, archived, historical, error) = match target_id {
            Some(id) => {
                let detail =
                    estimate_workspace::gather_version(&case_dir, Some(&id), target_revision, None);
                let versions = detail
                    .versions
                    .into_iter()
                    .map(|v| EstimateVersionRow {
                        revision: v.revision,
                        updated_at: v.updated_at,
                        project_name: v.project_name,
                    })
                    .collect();
                (
                    detail.session,
                    versions,
                    detail.archived,
                    detail.historical,
                    detail.error,
                )
            }
            None => (None, Vec::new(), false, false, None),
        };
        let _ = tx.try_send(RuntimeEvent::EstimateLoaded {
            project_id,
            generation,
            sessions,
            session: session.map(Box::new),
            versions,
            archived,
            historical,
            error,
        });
    });
}

fn resolve_case_dir(
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    project_id: &str,
) -> Option<PathBuf> {
    store
        .lock()
        .ok()
        .and_then(|s| s.view(project_id))
        .and_then(|v| v.case_dir)
}

fn spawn_review_state_load(
    project_id: String,
    session_id: String,
    generation: u64,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    ev_tx: &async_channel::Sender<RuntimeEvent>,
) {
    let Some(case_dir) = resolve_case_dir(store, &project_id) else {
        let _ = ev_tx.try_send(RuntimeEvent::ReviewStateLoaded {
            project_id,
            session_id,
            generation,
            state: None,
            error: Some("案件フォルダが見つかりません".into()),
        });
        return;
    };
    let tx = ev_tx.clone();
    tokio::task::spawn_blocking(move || {
        let res = estimate_workspace::query_review(&case_dir, &session_id, ReviewQuery::Current)
            .and_then(|v| serde_json::from_value::<ReviewReadView>(v).map_err(anyhow::Error::from));
        let (state, error) = match res {
            Ok(s) => (Some(Box::new(s)), None),
            Err(e) => (None, Some(e.to_string())),
        };
        let _ = tx.try_send(RuntimeEvent::ReviewStateLoaded {
            project_id,
            session_id,
            generation,
            state,
            error,
        });
    });
}

fn spawn_review_preview(
    project_id: String,
    session_id: String,
    input: ReviewInput,
    generation: u64,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    ev_tx: &async_channel::Sender<RuntimeEvent>,
) {
    let Some(case_dir) = resolve_case_dir(store, &project_id) else {
        let _ = ev_tx.try_send(RuntimeEvent::ReviewPreviewLoaded {
            project_id,
            session_id,
            generation,
            preview: None,
            error: Some("案件フォルダが見つかりません".into()),
        });
        return;
    };
    let tx = ev_tx.clone();
    tokio::task::spawn_blocking(move || {
        let res = estimate_workspace::query_review(
            &case_dir,
            &session_id,
            ReviewQuery::Preview { input },
        )
        .and_then(|v| serde_json::from_value::<ReviewPreviewView>(v).map_err(anyhow::Error::from));
        let (preview, error) = match res {
            Ok(p) => (Some(Box::new(p)), None),
            Err(e) => (None, Some(e.to_string())),
        };
        let _ = tx.try_send(RuntimeEvent::ReviewPreviewLoaded {
            project_id,
            session_id,
            generation,
            preview,
            error,
        });
    });
}

fn spawn_restore_preview(
    project_id: String,
    session_id: String,
    source: SavedSource,
    generation: u64,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    ev_tx: &async_channel::Sender<RuntimeEvent>,
) {
    let Some(case_dir) = resolve_case_dir(store, &project_id) else {
        let _ = ev_tx.try_send(RuntimeEvent::RestorePreviewLoaded {
            project_id,
            session_id,
            generation,
            preview: None,
            error: Some("案件フォルダが見つかりません".into()),
        });
        return;
    };
    let tx = ev_tx.clone();
    tokio::task::spawn_blocking(move || {
        let res = estimate_workspace::query_review(
            &case_dir,
            &session_id,
            ReviewQuery::RestorePreview { source },
        )
        .and_then(|v| serde_json::from_value::<RestorePreviewView>(v).map_err(anyhow::Error::from));
        let (preview, error) = match res {
            Ok(p) => (Some(Box::new(p)), None),
            Err(e) => (None, Some(e.to_string())),
        };
        let _ = tx.try_send(RuntimeEvent::RestorePreviewLoaded {
            project_id,
            session_id,
            generation,
            preview,
            error,
        });
    });
}

fn spawn_review_commit(
    project_id: String,
    session_id: String,
    request: UpdateRequest,
    generation: u64,
    ok_prefix: &'static str,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    ev_tx: &async_channel::Sender<RuntimeEvent>,
) {
    let Some(case_dir) = resolve_case_dir(store, &project_id) else {
        let _ = ev_tx.try_send(RuntimeEvent::ReviewActionCompleted {
            project_id,
            session_id,
            generation,
            ok: false,
            message: "案件フォルダが見つかりません".into(),
            exported_path: None,
        });
        return;
    };
    let tx = ev_tx.clone();
    let store_ref = Arc::clone(store);
    tokio::task::spawn_blocking(move || {
        match estimate_workspace::record_review(&case_dir, &request) {
            Ok(receipt) => {
                let msg = format!("{ok_prefix}（保存版 v{}）", receipt.applied.revision);
                let _ = tx.try_send(RuntimeEvent::ReviewActionCompleted {
                    project_id: project_id.clone(),
                    session_id: session_id.clone(),
                    generation,
                    ok: true,
                    message: msg,
                    exported_path: None,
                });
                // 保存・復元成功後は最新版の積算データを自動再読込する（ReviewState は UI 側で追従再読込）
                spawn_estimate_reload(project_id, Some(session_id), None, &store_ref, &tx);
            }
            Err(e) => {
                let _ = tx.try_send(RuntimeEvent::ReviewActionCompleted {
                    project_id,
                    session_id,
                    generation,
                    ok: false,
                    message: e.to_string(),
                    exported_path: None,
                });
            }
        }
    });
}

fn spawn_review_export_csv(
    project_id: String,
    session_id: String,
    version_id: Uuid,
    generation: u64,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    ev_tx: &async_channel::Sender<RuntimeEvent>,
) {
    let Some(case_dir) = resolve_case_dir(store, &project_id) else {
        let _ = ev_tx.try_send(RuntimeEvent::ReviewActionCompleted {
            project_id,
            session_id,
            generation,
            ok: false,
            message: "案件フォルダが見つかりません".into(),
            exported_path: None,
        });
        return;
    };
    let tx = ev_tx.clone();
    tokio::task::spawn_blocking(move || {
        match estimate_workspace::export_review(&case_dir, &session_id, version_id) {
            Ok(receipt) => {
                let rel = receipt.path.to_string_lossy().into_owned();
                let _ = tx.try_send(RuntimeEvent::ReviewActionCompleted {
                    project_id,
                    session_id,
                    generation,
                    ok: true,
                    message: format!("確認版 CSV を出力しました: {rel}"),
                    exported_path: Some(rel),
                });
            }
            Err(e) => {
                let _ = tx.try_send(RuntimeEvent::ReviewActionCompleted {
                    project_id,
                    session_id,
                    generation,
                    ok: false,
                    message: format!("確認版 CSV を出力できませんでした: {e}"),
                    exported_path: None,
                });
            }
        }
    });
}

fn spawn_case_docs_reload(
    project_id: String,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    ev_tx: &async_channel::Sender<RuntimeEvent>,
) {
    let generation = NEXT_DOCS_RELOAD_GEN.fetch_add(1, Ordering::Relaxed);
    let case_dir = store
        .lock()
        .ok()
        .and_then(|s| s.view(&project_id))
        .and_then(|v| v.case_dir);
    let Some(case_dir) = case_dir else {
        let _ = ev_tx.try_send(RuntimeEvent::CaseDocsLoaded {
            project_id,
            generation,
            ledger: SourcesLedger::default(),
            phases: PhaseFacts::default(),
            scanning: false,
            error: None,
        });
        return;
    };
    let tx = ev_tx.clone();
    tokio::task::spawn_blocking(move || {
        let scanning = sources::service::ScanGuard::is_scanning(&project_id, &case_dir);
        let (ledger, error) = match SourcesLedger::load(&case_dir) {
            Ok(l) => (l, None),
            Err(err) => (
                SourcesLedger::default(),
                Some(format!("資料台帳を読めませんでした: {err}")),
            ),
        };
        let phase_facts = phases::gather(&case_dir);
        let _ = tx.try_send(RuntimeEvent::CaseDocsLoaded {
            project_id,
            generation,
            ledger,
            phases: phase_facts,
            scanning,
            error,
        });
    });
}

fn spawn_sources_scan(
    project_id: String,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    ev_tx: &async_channel::Sender<RuntimeEvent>,
) {
    let case_dir = store
        .lock()
        .ok()
        .and_then(|s| s.view(&project_id))
        .and_then(|v| v.case_dir);
    let Some(case_dir) = case_dir else {
        let generation = NEXT_DOCS_RELOAD_GEN.fetch_add(1, Ordering::Relaxed);
        let _ = ev_tx.try_send(RuntimeEvent::SourcesScanFinished {
            project_id,
            generation,
            ledger: SourcesLedger::default(),
            phases: PhaseFacts::default(),
            error: Some("案件フォルダが設定されていないためスキャンできません".into()),
        });
        return;
    };
    let tx = ev_tx.clone();
    let store_for_sync = store.clone();
    tokio::task::spawn_blocking(move || {
        let Some(_guard) = sources::service::ScanGuard::begin(&project_id, &case_dir) else {
            // 既に別スキャンが進行中なら最新状態の同期イベントだけ返す
            spawn_case_docs_reload(project_id, &store_for_sync, &tx);
            return;
        };
        let cache = SourcesLedger::load(&case_dir)
            .map(|l| l.sheet_cache())
            .unwrap_or_default();
        let snapshot = sources::scan::scan_with_poppler(&case_dir, &cache);
        let (ledger, error) = match sources::service::record(&case_dir, snapshot) {
            Ok(l) => (l, None),
            Err(err) => (
                SourcesLedger::load(&case_dir).unwrap_or_default(),
                Some(format!("資料スキャン結果の保存に失敗しました: {err}")),
            ),
        };
        // record 完了後に採番することで、スキャン中に開始した古い CaseDocsLoaded に上書きされない
        let generation = NEXT_DOCS_RELOAD_GEN.fetch_add(1, Ordering::Relaxed);
        let phase_facts = phases::gather(&case_dir);
        let _ = tx.try_send(RuntimeEvent::SourcesScanFinished {
            project_id,
            generation,
            ledger,
            phases: phase_facts,
            error,
        });
    });
}

fn reveal_in_finder(project_id: &str, rel_path: &str, store: &Arc<std::sync::Mutex<ProjectStore>>) {
    let case_dir = store
        .lock()
        .ok()
        .and_then(|s| s.view(project_id))
        .and_then(|v| v.case_dir);
    let Some(case_dir) = case_dir else {
        return;
    };
    let target = if rel_path.trim().is_empty() {
        case_dir
    } else {
        match sources::resolve::resolve_in_case(&case_dir, rel_path) {
            Ok(p) => p,
            Err(err) => {
                tracing::warn!(%err, rel_path, "reveal_in_finder refused path outside case_dir");
                return;
            }
        }
    };
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        if target.is_file() {
            cmd.arg("-R");
        }
        let _ = cmd.arg(&target).spawn();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = target;
    }
}

fn spawn_cad_reload(
    project_id: String,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    ev_tx: &async_channel::Sender<RuntimeEvent>,
) {
    let generation = NEXT_CAD_RELOAD_GEN.fetch_add(1, Ordering::Relaxed);
    let case_dir = store
        .lock()
        .ok()
        .and_then(|s| s.view(&project_id))
        .and_then(|v| v.case_dir);
    let Some(case_dir) = case_dir else {
        let _ = ev_tx.try_send(RuntimeEvent::CadBundleLoaded {
            project_id,
            generation,
            bundle: None,
        });
        return;
    };
    let tx = ev_tx.clone();
    tokio::task::spawn_blocking(move || {
        let plan = plan_view::gather(&case_dir);
        let bundle = cad_viewport::load_case_cad_bundle(&case_dir);
        let _ = tx.try_send(RuntimeEvent::PlanLoaded {
            project_id: project_id.clone(),
            generation,
            view: plan,
        });
        let _ = tx.try_send(RuntimeEvent::CadBundleLoaded {
            project_id,
            generation,
            bundle,
        });
    });
}

async fn submit_message(
    project_id: String,
    text: String,
    state: Arc<Mutex<BackendState>>,
    store: Arc<std::sync::Mutex<ProjectStore>>,
    mcp_auth: Arc<McpAuth>,
    ev_tx: async_channel::Sender<RuntimeEvent>,
) {
    let mut st = state.lock().await;
    if st.activity.is_busy(&project_id) {
        match st.pool.get(&project_id) {
            Some(ChatHost::Claude(host)) => {
                if let Err(e) = host.submit(&text).await {
                    let _ = ev_tx
                        .send(RuntimeEvent::ChatEvent {
                            project_id: project_id.clone(),
                            event: EchoesEvent::Notice {
                                message: format!("応答中の送信に失敗しました: {e}"),
                            },
                        })
                        .await;
                }
            }
            Some(ChatHost::Agy(host)) => {
                if !host.is_alive() {
                    if let Some(gen_id) = st.activity.generation(&project_id) {
                        st.activity.finish(&project_id, gen_id);
                    }
                    let _ = ev_tx
                        .send(RuntimeEvent::ChatEvent {
                            project_id: project_id.clone(),
                            event: EchoesEvent::Error {
                                message:
                                    "Agent との接続が終了しています。もう一度送信してください。"
                                        .into(),
                            },
                        })
                        .await;
                    let _ = ev_tx
                        .send(RuntimeEvent::BusyChanged {
                            project_id,
                            busy: false,
                        })
                        .await;
                    return;
                }
                match host.submit(&text).await {
                    Ok(()) => {
                        let log_key = store
                            .lock()
                            .ok()
                            .and_then(|s| s.view(&project_id))
                            .and_then(|v| v.conversation_key);
                        let _ = replay_log::append_conversation(
                            &project_id,
                            log_key.as_deref(),
                            &EchoesEvent::UserMessage { text: text.clone() },
                        );
                    }
                    Err(e) => {
                        let _ = ev_tx
                            .send(RuntimeEvent::ChatEvent {
                                project_id: project_id.clone(),
                                event: EchoesEvent::Notice {
                                    message: format!("応答中の送信に失敗しました: {e}"),
                                },
                            })
                            .await;
                    }
                }
            }
            _ => {
                let _ = ev_tx
                    .send(RuntimeEvent::ChatEvent {
                        project_id: project_id.clone(),
                        event: EchoesEvent::Notice {
                            message:
                                "応答中の即時送信に対応していないため、応答後に送信してください。"
                                    .into(),
                        },
                    })
                    .await;
            }
        }
        let busy = st.activity.is_busy(&project_id);
        let _ = ev_tx
            .send(RuntimeEvent::BusyChanged { project_id, busy })
            .await;
        return;
    }

    let pref_engine = st.preferences.engine;
    let switched = store
        .lock()
        .map_err(|_| anyhow::anyhow!("案件情報を読めません"))
        .and_then(|mut s| s.switch_engine(&project_id, pref_engine));
    match switched {
        Ok(true) => {
            st.activity.retire_host(&project_id);
            let projects = store.lock().map(|s| s.list()).unwrap_or_default();
            let conversations = collect_conversations(&store, &projects);
            let _ = ev_tx
                .send(RuntimeEvent::ProjectsUpdated {
                    projects,
                    conversations,
                    active_project_id: Some(project_id.clone()),
                })
                .await;
        }
        Ok(false) => {}
        Err(e) => {
            let _ = ev_tx
                .send(RuntimeEvent::ChatEvent {
                    project_id,
                    event: EchoesEvent::Error {
                        message: format!("Agent を切り替えられませんでした: {e}"),
                    },
                })
                .await;
            return;
        }
    }

    let view = store.lock().ok().and_then(|s| s.view(&project_id));
    let engine = resolve_engine(view.as_ref(), pref_engine);
    let cwd = project_cwd(&project_id, view.as_ref());
    let _ = std::fs::create_dir_all(&cwd);

    let creo_atlas = match view
        .as_ref()
        .and_then(|v| v.case_dir.as_deref())
        .map(|dir| creo::selection(&dir.join("GFP"), &project_id))
        .transpose()
    {
        Ok(atlas) => atlas.flatten(),
        Err(err) => {
            let _ = ev_tx
                .send(RuntimeEvent::ChatEvent {
                    project_id,
                    event: EchoesEvent::Error {
                        message: format!("Creo 設定を読めませんでした: {err}"),
                    },
                })
                .await;
            return;
        }
    };

    let creo_connection = if creo_atlas.is_some() {
        match tokio::task::spawn_blocking(|| CreoService::new().and_then(|svc| svc.connection_id()))
            .await
            .map_err(|e| anyhow::anyhow!("Creo 接続確認タスクが中断されました: {e}"))
            .and_then(|r| r)
        {
            Ok(id) => id,
            Err(err) => {
                let _ = ev_tx
                    .send(RuntimeEvent::ChatEvent {
                        project_id,
                        event: EchoesEvent::Error {
                            message: format!("Creo 接続状態を確認できませんでした: {err}"),
                        },
                    })
                    .await;
                return;
            }
        }
    } else {
        None
    };

    let mut needs_spawn = match st.pool.get(&project_id) {
        None => true,
        Some(host)
            if host.engine() != engine || matches!(host, ChatHost::Agy(h) if !h.is_alive()) =>
        {
            if let Some(mut old) = st.pool.remove(&project_id) {
                st.activity.retire_host(&project_id);
                st.spawned_creo.remove(&project_id);
                old.stop().await;
            }
            true
        }
        Some(_) => false,
    };

    if !needs_spawn && st.spawned_creo.get(&project_id) != Some(&creo_connection) {
        if let Some(mut old) = st.pool.remove(&project_id) {
            st.activity.retire_host(&project_id);
            st.spawned_creo.remove(&project_id);
            old.stop().await;
        }
        needs_spawn = true;
    }

    if needs_spawn {
        let mut project_mcp =
            match mcp_auth.inject_for_project(view.as_ref().and_then(|v| v.case_dir.as_deref())) {
                Ok(m) => m,
                Err(e) => {
                    let _ = ev_tx
                        .send(RuntimeEvent::ChatEvent {
                            project_id,
                            event: EchoesEvent::Error {
                                message: e.to_string(),
                            },
                        })
                        .await;
                    return;
                }
            };
        if let Some(conn_id) = creo_connection.as_deref()
            && let Ok(exe) = std::env::current_exe()
            && let Err(err) = creo::stdio::inject(&mut project_mcp, &exe, conn_id)
        {
            tracing::warn!(%err, "Creo Memories MCP 注入をスキップしました");
        }
        let resume = view
            .as_ref()
            .filter(|v| !v.session_id.is_empty())
            .map(|v| v.session_id.clone());
        let policy = view
            .as_ref()
            .and_then(|v| v.case_dir.as_deref())
            .map(PathPolicy::for_case)
            .unwrap_or_default();
        let rules_text = std::fs::read_to_string(workspace::rules_file()).ok();
        let recorder = Arc::new(StoreRecorder::bound(Arc::clone(&store), &project_id));
        let spawned: anyhow::Result<ChatHost> = match engine {
            EngineKind::Claude => EchoesAgentHost::spawn(EchoesHostConfig {
                cwd: cwd.clone(),
                project: project_id.clone(),
                lane: "chat".to_string(),
                resume_session_id: resume,
                model: view.as_ref().and_then(|v| v.model.clone()),
                claude_cli_path: None,
                policy,
                system_prompt_file: Some(workspace::rules_file()).filter(|p| p.is_file()),
                permission_mode: view
                    .as_ref()
                    .and_then(|v| v.permission_mode.clone())
                    .unwrap_or_else(|| DEFAULT_PERMISSION_MODE.to_string()),
                mcp: project_mcp,
                recorder,
            })
            .map(|h| ChatHost::Claude(Box::new(h))),
            EngineKind::Agy => AgyAgentHost::spawn(AgyHostConfig {
                cwd: cwd.clone(),
                project: project_id.clone(),
                resume_session_id: resume,
                config_intent: st
                    .agy_config_intents
                    .get(&project_id)
                    .cloned()
                    .unwrap_or_default(),
                mcp: project_mcp,
                rules: rules_text,
                recorder,
            })
            .map(ChatHost::Agy),
            EngineKind::Codex => (|| -> anyhow::Result<ChatHost> {
                let mcp = project_mcp.as_ref().ok_or_else(|| {
                    anyhow::anyhow!(
                        "積算MCPを接続できません。gfp-estimateの配置と設定を確認してください。"
                    )
                })?;
                let rules = rules_text.as_deref().unwrap_or_default();
                let codex_engine = CodexEngine::with_context(mcp, rules)?;
                Ok(ChatHost::Codex(CodexAgentHost::spawn_with_engine(
                    CodexHostConfig {
                        cwd: cwd.clone(),
                        project: project_id.clone(),
                        lane: "chat".to_string(),
                        session_id: resume,
                        recorder,
                    },
                    codex_engine,
                )))
            })(),
        };
        match spawned {
            Ok(host) => {
                let mut rx = host.subscribe();
                let generation = st.activity.replace_host(&project_id);
                let pump_project = project_id.clone();
                let pump_state = Arc::clone(&state);
                let pump_store = Arc::clone(&store);
                let pump_tx = ev_tx.clone();
                let tap_replay = matches!(engine, EngineKind::Codex | EngineKind::Agy);
                let log_key = view.as_ref().and_then(|v| v.conversation_key.clone());
                tokio::spawn(async move {
                    loop {
                        match rx.recv().await {
                            Ok(ev) => {
                                let is_turn_completed =
                                    matches!(ev, EchoesEvent::TurnCompleted { .. });
                                if tap_replay && replay_log::should_record(&ev) {
                                    let _ = replay_log::append_conversation(
                                        &pump_project,
                                        log_key.as_deref(),
                                        &ev,
                                    );
                                    if is_turn_completed {
                                        let _ = replay_log::truncate_conversation(
                                            &pump_project,
                                            log_key.as_deref(),
                                        );
                                    }
                                }
                                let is_terminal = is_turn_completed
                                    || matches!(
                                        ev,
                                        EchoesEvent::Error { .. }
                                            | EchoesEvent::EngineExited { .. }
                                    );
                                if is_terminal {
                                    let mut guard = pump_state.lock().await;
                                    guard.activity.finish(&pump_project, generation);
                                }
                                let _ = pump_tx
                                    .send(RuntimeEvent::ChatEvent {
                                        project_id: pump_project.clone(),
                                        event: ev,
                                    })
                                    .await;
                                if is_terminal {
                                    let _ = pump_tx
                                        .send(RuntimeEvent::BusyChanged {
                                            project_id: pump_project.clone(),
                                            busy: false,
                                        })
                                        .await;
                                }
                                if is_turn_completed {
                                    spawn_cad_reload(pump_project.clone(), &pump_store, &pump_tx);
                                }
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                                let mut guard = pump_state.lock().await;
                                if guard.activity.is_current(&pump_project, generation) {
                                    guard.activity.finish(&pump_project, generation);
                                    let _ = pump_tx
                                        .send(RuntimeEvent::BusyChanged {
                                            project_id: pump_project.clone(),
                                            busy: false,
                                        })
                                        .await;
                                }
                                break;
                            }
                        }
                    }
                });
                st.spawned_creo.insert(project_id.clone(), creo_connection);
                if let Some((evicted_id, mut evicted)) = st.pool.insert(project_id.clone(), host) {
                    st.activity.retire_host(&evicted_id);
                    st.spawned_creo.remove(&evicted_id);
                    evicted.stop().await;
                }
            }
            Err(e) => {
                let _ = ev_tx
                    .send(RuntimeEvent::ChatEvent {
                        project_id,
                        event: EchoesEvent::Error {
                            message: format!("Agent の起動に失敗しました: {e}"),
                        },
                    })
                    .await;
                return;
            }
        }
    }

    let generation = st.activity.generation(&project_id);
    if !st.activity.begin(&project_id) {
        let _ = ev_tx
            .send(RuntimeEvent::BusyChanged {
                project_id,
                busy: false,
            })
            .await;
        return;
    }
    let _ = ev_tx
        .send(RuntimeEvent::BusyChanged {
            project_id: project_id.clone(),
            busy: true,
        })
        .await;

    let contextual_text = creo::chat_context(&text, creo_atlas.as_ref());
    if let Some(host) = st.pool.get(&project_id) {
        let result = match host {
            ChatHost::Codex(h) => {
                h.submit_with_images(
                    &contextual_text,
                    &serde_json::json!([]),
                    view.as_ref()
                        .map(|v| v.codex_permission)
                        .unwrap_or_default(),
                    view.as_ref().and_then(|v| v.codex_selection.clone()),
                )
                .await
            }
            ChatHost::Agy(h) => h.submit(&contextual_text).await,
            _ => host.submit(&contextual_text).await,
        };
        match result {
            Ok(()) => {
                if matches!(engine, EngineKind::Codex | EngineKind::Agy) {
                    let _ = replay_log::append_conversation(
                        &project_id,
                        view.as_ref().and_then(|v| v.conversation_key.as_deref()),
                        &EchoesEvent::UserMessage { text },
                    );
                }
            }
            Err(e) => {
                if let Some(gen_id) = generation {
                    st.activity.finish(&project_id, gen_id);
                }
                let _ = ev_tx
                    .send(RuntimeEvent::ChatEvent {
                        project_id: project_id.clone(),
                        event: EchoesEvent::Error {
                            message: format!("送信に失敗しました: {e}"),
                        },
                    })
                    .await;
                let _ = ev_tx
                    .send(RuntimeEvent::BusyChanged {
                        project_id,
                        busy: false,
                    })
                    .await;
            }
        }
    }
}

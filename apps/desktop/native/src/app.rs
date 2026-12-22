mod ai_settings;
mod case_open;
mod case_view;
mod creo;
use case_view::{
    ViewHost, echoes_emit_facts, echoes_scan_sources, echoes_update_snapshot, pane_navigate_to_js,
    pane_state_to_js,
};

use std::collections::HashMap;
use std::sync::Arc;

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

use crate::appearance_window::{self, CloseTarget, EditorWindow, PanelCommand};
use crate::auth::{EchoesCommand, IpcMessage};
use crate::echoes::codex_host::CodexHostConfig;
use crate::echoes::pool::{LanePool, default_cap};
use crate::echoes::transcript::body_events as transcript_body_events;
use crate::echoes::{
    AgyAgentHost, AgyHostConfig, ChatHost, CodexAgentHost, DEFAULT_PERMISSION_MODE,
    EchoesAgentHost, EchoesEvent, EchoesHostConfig, EngineKind, McpAuth, PermissionDecision,
    ProjectStore, ProjectView, StoreRecorder, mcp_local, replay_log, sanitize_permission_mode,
    workspace,
};

const DEFAULT_MODEL: &str = "opus";

const MAIN_HTML: &str = include_str!("../../ui/dist/index.html");

// WebView2 の NavigateToString (with_html) は 2MB 上限で E_INVALIDARG になるため Windows は custom protocol で配信し、wry 変換後の http://gfp.localhost/ も許可する。
#[cfg(target_os = "windows")]
const APP_SCHEME: &str = "gfp";
#[cfg(target_os = "windows")]
const APP_URL: &str = "gfp://localhost/";
#[cfg(target_os = "windows")]
const APP_ORIGIN: &str = "http://gfp.localhost";

// window.ipc は wry の別初期化スクリプトで注入されるため、実行順に依存しないよう送信時に遅延参照する。
const INIT_JS: &str = r#"
(function () {
  window.__GFP_NATIVE__ = true;
  const send = (level, msg) => {
    try {
      if (!window.ipc || !window.ipc.postMessage) return;
      window.ipc.postMessage(JSON.stringify({ kind: "console", level, host: location.host, msg }));
    } catch (_) {}
  };
  const fmt = (parts) =>
    parts
      .map((p) => {
        if (typeof p === "string") return p;
        try { return JSON.stringify(p); } catch (_) { return String(p); }
      })
      .join(" ");
  window.addEventListener("DOMContentLoaded", () => send("log", "console bridge alive"));
  for (const level of ["log", "warn", "error"]) {
    const orig = console[level].bind(console);
    console[level] = (...args) => { send(level, fmt(args)); orig(...args); };
  }
  window.addEventListener("error", (e) => send("error", e.message + " @ " + e.filename + ":" + e.lineno));
  window.addEventListener("unhandledrejection", (e) => {
    const r = e.reason;
    send("error", "unhandledrejection: " + ((r && (r.stack || r.message)) || String(r)));
  });
})();
"#;

enum UserEvent {
    Eval(String),
    AppearanceWindow(appearance_window::Command),
    AppearancePanel(tao::window::WindowId, PanelCommand),
    DragWindow,
    PickDataDir {
        project_id: String,
    },
    PickCaseDir,
    DriveSettings {
        request_id: String,
        action: crate::drive_settings::Action,
    },
    PlanGpu(crate::plan_gpu::Command),
}

pub fn run() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let dev_url = std::env::var("GFP_APP_DEV_URL").ok();

    match dev_url.as_deref() {
        Some(url) => tracing::info!("gfp-app starting (dev URL mode: {url})"),
        None => tracing::info!(
            "gfp-app starting (Phase C2: apps/desktop/ui baked-in, html {} bytes)",
            MAIN_HTML.len()
        ),
    }

    // WebView2 Runtime が無い PC では WebView の生成で必ず失敗し、GUI アプリは黙って終わる。
    // 先に確かめて、入手先を案内してから終える（crate::startup）。
    if crate::startup::stop_if_webview2_missing() {
        return Ok(());
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    if let Err(e) = workspace::ensure_scaffold() {
        tracing::warn!("workspace scaffold 失敗（続行）: {e}");
    }

    let mcp_auth = Arc::new(McpAuth::local(workspace::root()));
    tracing::info!(
        target: "mcp-auth",
        "積算 MCP: ローカル（stdio）{}",
        match mcp_auth.local_binary() {
            Some(b) => format!(
                "→ {} (version {})",
                b.display(),
                mcp_auth.local_version().unwrap_or_else(|| "?".into())
            ),
            None => "→ gfp-estimate が見つからない（注入なし。次の送信時に再探索）".to_string(),
        }
    );

    // ProjectStore（永続 / project_id→{project.json, echoes.json}）と実行時状態。
    // store は StoreRecorder（SessionInit 記録）と共有するため std Mutex、
    // runtime（pool / active_project_id）は submit の await 中に保持するため tokio Mutex。
    let echoes_store = Arc::new(std::sync::Mutex::new(ProjectStore::load()));
    let fallback = echoes_store
        .lock()
        .ok()
        .and_then(|s| s.list().first().and_then(|p| EngineKind::parse(&p.engine)))
        .unwrap_or_default();
    let echoes_runtime = Arc::new(tokio::sync::Mutex::new(EchoesRuntime {
        preferences: crate::echoes::preferences::Preferences::load(
            workspace::root().join("settings.kdl"),
            fallback,
        ),
        ..Default::default()
    }));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    // muda::Menu は drop すると macOS メニューバーから消えるため、イベントループ終了まで保持する。
    let _menu = crate::menu::build_menu_bar();
    #[cfg(target_os = "macos")]
    _menu.init_for_nsapp();

    let builder = WindowBuilder::new()
        .with_title("GFP")
        .with_inner_size(LogicalSize::new(1280.0, 800.0));
    #[cfg(target_os = "macos")]
    let builder = {
        use tao::platform::macos::WindowBuilderExtMacOS;
        builder
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
    };
    let window = builder.build(&event_loop)?;

    let ipc_handle = runtime.handle().clone();
    let ipc_proxy = proxy.clone();
    let ipc_echoes_store = echoes_store.clone();
    let ipc_view = ViewHost::new(ipc_handle.clone(), echoes_store.clone(), proxy.clone());
    let ipc_echoes_runtime = echoes_runtime.clone();
    let ipc_mcp_auth = mcp_auth.clone();
    let (appearance_tx, appearance_rx) = std::sync::mpsc::channel();
    let appearance_proxy = proxy.clone();
    let appearance_root = workspace::root();
    std::thread::spawn(move || {
        for command in appearance_rx {
            let detail = crate::appearance::execute(&appearance_root, command);
            let _ = appearance_proxy.send_event(UserEvent::Eval(appearance_window::event_js(
                "gfp:appearance",
                &detail,
            )));
        }
    });
    let ipc_handler = move |req: wry::http::Request<String>| {
        let body = req.into_body();
        match IpcMessage::parse(&body) {
            Some(IpcMessage::Window {
                cmd: crate::auth::WindowCommand::Drag,
            }) => {
                let _ = ipc_proxy.send_event(UserEvent::DragWindow);
            }
            Some(IpcMessage::Console { level, host, msg }) => match level.as_str() {
                "error" => tracing::warn!(target: "webview", "[{level}] {host} {msg}"),
                _ => tracing::info!(target: "webview", "[{level}] {host} {msg}"),
            },
            Some(IpcMessage::Open { url }) => {
                if url.starts_with("http://") || url.starts_with("https://") {
                    tracing::info!(target: "webview", "open-url: {url}");
                    if let Err(e) = crate::startup::open_url(&url) {
                        tracing::warn!(target: "webview", "open-url 失敗: {e}");
                    }
                } else {
                    tracing::warn!(target: "webview", "open-url 拒否 (非 http/https): {url}");
                }
            }
            Some(IpcMessage::CaseOpen { request }) => {
                let (runtime, store, proxy) = (
                    ipc_echoes_runtime.clone(),
                    ipc_echoes_store.clone(),
                    ipc_proxy.clone(),
                );
                ipc_handle.spawn(async move {
                    case_open::open(request, &runtime, &store, &proxy).await;
                });
            }
            Some(IpcMessage::DriveSettings { request_id, action }) => {
                let _ = ipc_proxy.send_event(UserEvent::DriveSettings { request_id, action });
            }
            Some(IpcMessage::PlanGpu { cmd }) => {
                let _ = ipc_proxy.send_event(UserEvent::PlanGpu(cmd));
            }
            Some(IpcMessage::Creo {
                request_id,
                project_id,
                action,
            }) => {
                let store = ipc_echoes_store.clone();
                let proxy = ipc_proxy.clone();
                ipc_handle.spawn(async move {
                    creo::handle(request_id, project_id, action, store, proxy).await;
                });
            }
            Some(IpcMessage::BoxReveal { item_id }) => {
                match crate::box_drive::Drive::configured()
                    .and_then(|drive| drive.resolve(&item_id))
                {
                    Ok(path) => {
                        if let Err(error) = crate::startup::reveal(&path) {
                            tracing::warn!("ファイルの場所を表示できません: {error}");
                        }
                    }
                    Err(error) => tracing::warn!("Box Driveの項目を表示できません: {error}"),
                }
            }
            Some(IpcMessage::BoxBrowse {
                request_id,
                folder_id,
            }) => {
                let proxy = ipc_proxy.clone();
                ipc_handle.spawn(async move {
                    let payload = match crate::box_drive::Drive::configured().and_then(|drive| drive.list_items(&folder_id)) {
                        Ok(items) => serde_json::json!({"request_id": request_id, "folder_id": folder_id, "items": items}),
                        Err(error) => serde_json::json!({"request_id": request_id, "folder_id": folder_id, "error": error}),
                    };
                    let _ = proxy.send_event(UserEvent::Eval(appearance_window::event_js("gfp:box-items", &payload)));
                });
            }
            Some(IpcMessage::Pane { cmd }) => ipc_view.dispatch(cmd),
            Some(IpcMessage::Appearance { cmd }) => {
                let _ = appearance_tx.send(cmd);
            }
            Some(IpcMessage::AppearanceWindow { cmd }) => {
                let _ = ipc_proxy.send_event(UserEvent::AppearanceWindow(cmd));
            }
            Some(IpcMessage::Echoes { cmd }) => {
                let runtime = ipc_echoes_runtime.clone();
                let store = ipc_echoes_store.clone();
                let proxy = ipc_proxy.clone();
                let mcp_auth = ipc_mcp_auth.clone();
                ipc_handle.spawn(async move {
                    match cmd {
                        EchoesCommand::SetTheme { theme, request_id } => {
                            ai_settings::settings(request_id, None, Some(theme), &runtime, &proxy)
                                .await;
                        }
                        EchoesCommand::NewConversation {
                            project_id,
                            conversation_key,
                            request_id,
                        } => {
                            ai_settings::new_conversation(
                                project_id,
                                conversation_key,
                                request_id,
                                &runtime,
                                &store,
                                &proxy,
                            )
                            .await;
                        }
                        EchoesCommand::GetSettings { request_id } => {
                            ai_settings::settings(request_id, None, None, &runtime, &proxy).await;
                        }
                        EchoesCommand::SetEngine { engine, request_id } => {
                            ai_settings::settings(request_id, Some(engine), None, &runtime, &proxy)
                                .await;
                        }
                        EchoesCommand::ConversationHistory {
                            project_id,
                            key,
                            request_id,
                        } => {
                            ai_settings::history(project_id, key, request_id, &store, &proxy).await;
                        }
                        EchoesCommand::Attach { project_id } => {
                            echoes_attach(project_id, &runtime, &store, &proxy).await;
                        }
                        EchoesCommand::Submit {
                            text,
                            project_id,
                            images,
                        } => {
                            echoes_submit(
                                text, images, project_id, &runtime, &store, &mcp_auth, &proxy,
                            )
                            .await;
                        }
                        EchoesCommand::List => {
                            echoes_list(&runtime, &store, &proxy).await;
                        }
                        EchoesCommand::Remove { project_id } => {
                            echoes_remove(project_id, &runtime, &store, &proxy).await;
                        }
                        EchoesCommand::Rename { project_id, name } => {
                            echoes_rename(project_id, name, &runtime, &store, &proxy).await;
                        }
                        EchoesCommand::SetCaseDir { project_id } => {
                            let _ = proxy.send_event(UserEvent::PickDataDir { project_id });
                        }
                        EchoesCommand::PickCaseDir => {
                            let _ = proxy.send_event(UserEvent::PickCaseDir);
                        }
                        EchoesCommand::Rescan { project_id } => {
                            echoes_scan_sources(project_id, &store, &proxy).await;
                        }
                        EchoesCommand::UpdateSnapshot {
                            project_id,
                            snapshot_id,
                            patch,
                        } => {
                            echoes_update_snapshot(project_id, snapshot_id, patch, &store, &proxy)
                                .await;
                        }
                        EchoesCommand::SetModel { model } => {
                            echoes_set_model(model, &runtime, &store).await;
                        }
                        EchoesCommand::McpStatus => {
                            emit_mcp_auth(&mcp_auth, &proxy, None);
                        }
                        EchoesCommand::RespondPermission {
                            request_id,
                            decision,
                        } => {
                            echoes_respond_permission(&request_id, &decision, &runtime).await;
                        }
                        EchoesCommand::RespondCodex {
                            project_id,
                            request_id,
                            response,
                        } => {
                            let rt = runtime.lock().await;
                            let result = match rt.pool.get(&project_id) {
                                Some(ChatHost::Codex(host)) => {
                                    host.respond(&request_id, response).await
                                }
                                _ => Err(anyhow::anyhow!("回答先の会話は終了しています")),
                            };
                            let event = EchoesEvent::CodexResponse {
                                request_id,
                                error: result.err().map(|e| e.to_string()),
                            };
                            let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                                &project_id,
                                &event,
                            )));
                        }
                        EchoesCommand::CodexConfig {
                            project_id,
                            conversation_key,
                            request_id,
                        } => {
                            echoes_codex_config(
                                &project_id,
                                &conversation_key,
                                Some(request_id),
                                None,
                                &store,
                                &proxy,
                            )
                            .await;
                        }
                        EchoesCommand::SetCodexSelection {
                            project_id,
                            conversation_key,
                            request_id,
                            model,
                            effort,
                        } => {
                            echoes_codex_config(
                                &project_id,
                                &conversation_key,
                                Some(request_id),
                                Some(agent_chat_protocol::codex_settings::CodexSelection {
                                    model,
                                    effort,
                                }),
                                &store,
                                &proxy,
                            )
                            .await;
                        }
                        EchoesCommand::CodexInput {
                            project_id,
                            conversation_key,
                            request_id,
                            thread_id,
                            action,
                        } => {
                            let controller = {
                                let rt = runtime.lock().await;
                                let view = store.lock().ok().and_then(|s| s.view(&project_id));
                                if view.as_ref().is_none_or(|v| {
                                    v.engine.as_deref() != Some("codex")
                                        || v.conversation_key.as_deref().unwrap_or("legacy")
                                            != conversation_key
                                }) {
                                    Err(anyhow::anyhow!("会話が切り替わっています"))
                                } else {
                                    match rt.pool.get(&project_id) {
                                        Some(ChatHost::Codex(host)) => Ok((
                                            host.controller(),
                                            view.as_ref()
                                                .expect("current Codex view")
                                                .codex_permission,
                                        )),
                                        _ => Err(anyhow::anyhow!(
                                            "操作できる Codex の会話がありません"
                                        )),
                                    }
                                }
                            };
                            let result = match controller {
                                Ok((controller, permission)) => tokio::time::timeout(
                                    std::time::Duration::from_secs(40),
                                    controller.control(&thread_id, action, permission),
                                )
                                .await
                                .unwrap_or_else(|_| {
                                    Err(anyhow::anyhow!(
                                        "操作結果を確認できません。応答と待機一覧を確認してください"
                                    ))
                                }),
                                Err(error) => Err(error),
                            };
                            let event = EchoesEvent::CodexQueue {
                                queue: None,
                                request_id: Some(request_id),
                                error: result.err().map(|e| e.to_string()),
                            };
                            let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                                &project_id,
                                &event,
                            )));
                        }
                        EchoesCommand::SetCodexPermission {
                            project_id,
                            conversation_key,
                            mode,
                        } => {
                            let rt = runtime.lock().await;
                            let result = store
                                .lock()
                                .map_err(|_| anyhow::anyhow!("案件情報を読めません"))
                                .and_then(|mut s| {
                                    s.set_codex_permission(&project_id, &conversation_key, mode)
                                });
                            if let Some(view) = store.lock().ok().and_then(|s| s.view(&project_id))
                            {
                                emit_codex_permission_state(
                                    &project_id,
                                    &view,
                                    &rt,
                                    &proxy,
                                    result.err().map(|e| e.to_string()),
                                );
                            }
                        }
                        EchoesCommand::SetPermissionMode { mode } => {
                            echoes_set_permission_mode(mode, &runtime, &store).await;
                        }
                        EchoesCommand::AgyConfig {
                            project_id,
                            request_id,
                        } => {
                            let rt = runtime.lock().await;
                            emit_agy_config(&project_id, request_id.as_deref(), None, &rt, &proxy);
                        }
                        EchoesCommand::SetAgyConfig {
                            project_id,
                            config_id,
                            value,
                            request_id,
                        } => {
                            echoes_set_agy_config(
                                &project_id,
                                &config_id,
                                &value,
                                request_id.as_deref(),
                                &runtime,
                                &proxy,
                            )
                            .await;
                        }
                        EchoesCommand::StopTurn {
                            project_id,
                            request_id,
                        } => {
                            let rt = runtime.lock().await;
                            let err = match rt.pool.get(&project_id) {
                                Some(ChatHost::Agy(host)) => {
                                    host.interrupt().err().map(|e| e.to_string())
                                }
                                _ => Some("停止できる Gemini の会話がありません".to_string()),
                            };
                            if let Some(message) = &err {
                                tracing::warn!(target: "echoes", "stop_turn failed: {message}");
                            }
                            let _ = proxy.send_event(UserEvent::Eval(stop_turn_to_js(
                                &project_id,
                                request_id.as_deref(),
                                err.as_deref(),
                            )));
                        }
                        EchoesCommand::AcceptDisclaimer => {
                            ai_settings::accept_disclaimer();
                        }
                    }
                });
            }
            None => {
                tracing::warn!(target: "webview", "未対応の IPC メッセージを破棄: {body}");
            }
        }
    };

    let nav_dev_url = dev_url.clone();
    // 外部遷移すると IPC を失い復帰不能になり、form submit 等は JS click ハンドラも素通りするため出口で遮断する。
    let navigation_handler = move |url: String| -> bool {
        #[cfg(target_os = "windows")]
        let is_app_origin = url.starts_with(APP_ORIGIN) || url.starts_with(APP_URL);
        #[cfg(not(target_os = "windows"))]
        let is_app_origin = false;

        let allowed = url.starts_with("about:")
            || url.starts_with("data:")
            || is_app_origin
            || nav_dev_url
                .as_deref()
                .is_some_and(|dev| url == dev || url.starts_with(dev));
        if !allowed {
            tracing::warn!(target: "webview", "遷移を拒否: {url}");
        }
        allowed
    };

    let builder = WebViewBuilder::new()
        .with_devtools(true)
        .with_initialization_script(INIT_JS)
        .with_initialization_script(if cfg!(target_os = "macos") {
            "window.__GFP_TITLEBAR__ = true;"
        } else {
            "window.__GFP_TITLEBAR__ = false;"
        })
        .with_navigation_handler(navigation_handler)
        .with_ipc_handler(ipc_handler);

    let plan_gpu_requested = crate::plan_gpu::requested();
    #[cfg(target_os = "macos")]
    let builder = builder.with_transparent(plan_gpu_requested);

    #[cfg(target_os = "windows")]
    let builder = builder.with_custom_protocol(APP_SCHEME.to_string(), |_id, _req| {
        wry::http::Response::builder()
            .header(wry::http::header::CONTENT_TYPE, "text/html; charset=utf-8")
            .body(std::borrow::Cow::Borrowed(MAIN_HTML.as_bytes()))
            .expect("静的レスポンスの組み立ては失敗しない")
    });

    let webview = match dev_url.as_deref() {
        Some(url) => builder.with_url(url),
        #[cfg(target_os = "windows")]
        None => builder.with_url(APP_URL),
        #[cfg(not(target_os = "windows"))]
        None => builder.with_html(MAIN_HTML),
    }
    .build(&window)?;

    tracing::info!("WebView created");

    #[cfg(target_os = "macos")]
    let plan_gpu_host = if plan_gpu_requested {
        use tao::platform::macos::WindowExtMacOS;
        let size = window.inner_size();
        // SAFETY: main thread。WebView を作った直後で、窓は生きている。
        #[allow(unsafe_code)]
        let attached = unsafe {
            crate::plan_gpu::host::Host::attach(window.ns_window(), size.width, size.height)
        };
        match attached {
            Ok(host) => {
                crate::plan_gpu::set_active(true);
                tracing::info!(target: "plan_gpu", "平面図の GPU の表示域を使う");
                Some(host)
            }
            Err(error) => {
                tracing::warn!(target: "plan_gpu", "GPU の表示域を使えない: {error}");
                None
            }
        }
    } else {
        None
    };
    #[cfg(not(target_os = "macos"))]
    let _ = plan_gpu_requested;

    // event_loop.run は 'static クロージャを要求するため move 用のハンドル類を先に複製し、runtime 本体は下で生存維持する。
    let pick_handle = runtime.handle().clone();
    let pick_proxy = proxy.clone();
    let pick_runtime = echoes_runtime.clone();
    let pick_store = echoes_store.clone();

    {
        let ctrl_runtime = echoes_runtime.clone();
        let ctrl_store = echoes_store.clone();
        let ctrl_mcp_auth = mcp_auth.clone();
        let ctrl_proxy = proxy.clone();
        let ctrl_root = workspace::root();
        runtime.handle().spawn(async move {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            match crate::control::spawn_server(&ctrl_root, tx).await {
                Ok(_handle) => {
                    while let Some(call) = rx.recv().await {
                        let res = handle_control_call(
                            &call.method,
                            &call.payload,
                            &ctrl_runtime,
                            &ctrl_store,
                            &ctrl_mcp_auth,
                            &ctrl_proxy,
                        )
                        .await;
                        let _ = call.reply.send(res);
                    }
                }
                Err(e) => {
                    tracing::warn!(target: "control", "Unison control サーバーを起動できませんでした: {e}");
                }
            }
        });
    }

    let _runtime = runtime;
    let mut appearance_window: Option<EditorWindow> = None;
    let mut appearance_state: Option<serde_json::Value> = None;
    event_loop.run(move |event, event_target, control_flow| {
        let _ = &_runtime;
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::AppearanceWindow(command)) => {
                match command {
                    appearance_window::Command::Open => {
                        if let Some(editor) = &appearance_window {
                            editor.window.set_visible(true);
                            editor.window.set_focus();
                        } else {
                            let panel_proxy = proxy.clone();
                            match EditorWindow::build(event_target, MAIN_HTML, move |id, command| {
                                let _ = panel_proxy.send_event(UserEvent::AppearancePanel(id, command));
                            }) {
                                Ok(editor) => {
                                    editor.window.set_focus();
                                    appearance_window = Some(editor);
                                    let _ = webview.evaluate_script(&appearance_window::event_js("gfp:appearance-window", &serde_json::json!({"open":true})));
                                }
                                Err(error) => {
                                    let _ = webview.evaluate_script(&appearance_window::event_js("gfp:appearance-window", &serde_json::json!({"open":false,"error":format!("外観の調整ウィンドウを開けませんでした: {error}")})));
                                }
                            }
                        }
                    }
                    appearance_window::Command::Close => {
                        appearance_window = None;
                        let _ = webview.evaluate_script(&appearance_window::event_js("gfp:appearance-window", &serde_json::json!({"open":false})));
                    }
                    appearance_window::Command::State { state } => {
                        if let Some(editor) = &appearance_window {
                            editor.show_state(&state);
                        }
                        appearance_state = Some(state);
                    }
                }
            }
            Event::UserEvent(UserEvent::AppearancePanel(id, command)) => {
                if appearance_window.as_ref().is_some_and(|editor| editor.window.id() == id) {
                    match command {
                        PanelCommand::Ready => {
                            let editor = appearance_window.as_mut().expect("上で確認済み");
                            editor.ready = true;
                            if let Some(state) = &appearance_state {
                                editor.show_state(state);
                            }
                        }
                        PanelCommand::Close => {
                            appearance_window = None;
                            let _ = webview.evaluate_script(&appearance_window::event_js("gfp:appearance-window", &serde_json::json!({"open":false})));
                        }
                        PanelCommand::Action { action } => {
                            let _ = webview.evaluate_script(&appearance_window::event_js("gfp:appearance-action", &serde_json::json!(action)));
                        }
                    }
                }
            }
            Event::UserEvent(UserEvent::DragWindow) => {
                if let Err(error) = window.drag_window() {
                    tracing::warn!("window drag failed: {error}");
                }
            }
            Event::UserEvent(UserEvent::Eval(js)) => {
                match webview.evaluate_script(&js) {
                    Ok(()) => {
                        tracing::debug!(target: "auth", "evaluate_script ok ({} bytes)", js.len())
                    }
                    Err(e) => tracing::warn!(target: "auth", "evaluate_script failed: {e}"),
                }
            }
            Event::UserEvent(UserEvent::PickDataDir { project_id }) => {
                match rfd::FileDialog::new().pick_folder() {
                    Some(path) => {
                        tracing::info!(
                            target: "echoes",
                            "set_case_dir: {} → project {project_id}",
                            path.display()
                        );
                        let runtime = pick_runtime.clone();
                        let store = pick_store.clone();
                        let proxy = pick_proxy.clone();
                        pick_handle.spawn(async move {
                            echoes_set_case_dir(project_id, path, &runtime, &store, &proxy).await;
                        });
                    }
                    None => tracing::info!(target: "echoes", "set_case_dir cancelled"),
                }
            }
            // NSOpenPanel (macOS) 等の同期フォルダ選択は main thread 必須のため event loop 側で開く。
            Event::UserEvent(UserEvent::DriveSettings {request_id,action}) => {
                use crate::drive_settings::{self,Action};
                let mut saved=false;
                let result=(|| -> anyhow::Result<()> {
                    match action {
                        Action::Get => {},
                        Action::Pick => {
                            anyhow::ensure!(std::env::var_os("GFP_BOX_DRIVE_ROOT").is_none(),"環境変数の参照先が優先されています");
                            if let Some(path)=rfd::FileDialog::new().set_title("Box Driveの案件ルートを選ぶ").pick_folder() {
                                drive_settings::save(&workspace::root(),&path)?;
                                saved=true;
                            }
                        }
                        Action::Reveal => {
                            let path=crate::box_drive::configured_root().map_err(anyhow::Error::msg)?;
                            crate::box_drive::Drive::at(&path).map_err(anyhow::Error::msg)?;
                            crate::startup::reveal(&path)?;
                        }
                    }
                    Ok(())
                })();
                let mut detail=drive_settings::status(&request_id);
                detail["saved"]=serde_json::json!(saved);
                if let Err(error)=result { detail["error"]=serde_json::json!(format!("{error:#}")); }
                let _=pick_proxy.send_event(UserEvent::Eval(appearance_window::event_js("gfp:drive-settings",&detail)));
            }
            Event::UserEvent(UserEvent::PickCaseDir) => {
                match rfd::FileDialog::new().pick_folder() {
                    Some(path) => {
                        let suggested = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or_default()
                            .to_string();
                        tracing::info!(
                            target: "echoes",
                            "pick_case_dir: {} (name 候補: {suggested})",
                            path.display()
                        );
                        let js =
                            echoes_case_dir_picked_to_js(&path.display().to_string(), &suggested);
                        let _ = pick_proxy.send_event(UserEvent::Eval(js));
                    }
                    None => tracing::info!(target: "echoes", "pick_case_dir cancelled"),
                }
            }
            Event::UserEvent(UserEvent::PlanGpu(command)) => {
                use crate::plan_gpu::Command;
                match command {
                    Command::Query => {
                        let _ = webview.evaluate_script(&crate::plan_gpu::status_js(
                            crate::plan_gpu::active(),
                        ));
                    }
                    #[cfg(target_os = "macos")]
                    Command::Show(show) => {
                        if let Some(host) = &plan_gpu_host {
                            host.show(show);
                        }
                    }
                    #[cfg(target_os = "macos")]
                    Command::Hide => {
                        if let Some(host) = &plan_gpu_host {
                            host.hide();
                        }
                    }
                    #[cfg(not(target_os = "macos"))]
                    Command::Show(_) | Command::Hide => {}
                }
            }
            #[cfg(target_os = "macos")]
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                window_id,
                ..
            } if window_id == window.id() => {
                if let Some(host) = &plan_gpu_host {
                    host.resize(size.width, size.height);
                }
            }
            #[cfg(target_os = "macos")]
            Event::WindowEvent {
                event: WindowEvent::ScaleFactorChanged { scale_factor, .. },
                window_id,
                ..
            } if window_id == window.id() => {
                if let Some(host) = &plan_gpu_host {
                    host.set_scale(scale_factor);
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                window_id,
                ..
            } => {
                match appearance_window::close_target(window.id(), appearance_window.as_ref().map(|editor| editor.window.id()), window_id) {
                    CloseTarget::Main => {
                        appearance_window = None;
                        tracing::info!("main window close requested, exiting");
                        *control_flow = ControlFlow::Exit;
                    }
                    CloseTarget::Editor => {
                        appearance_window = None;
                        let _ = webview.evaluate_script(&appearance_window::event_js("gfp:appearance-window", &serde_json::json!({"open":false})));
                    }
                    CloseTarget::Other => {}
                }
            }
            _ => {}
        }
    });
}

fn echoes_event_to_js(project_id: &str, event: &EchoesEvent) -> String {
    appearance_window::event_js(
        "gfp:echoes-event",
        &serde_json::json!({ "project_id": project_id, "event": event }),
    )
}

fn echoes_sessions_to_js(active_project_id: &str, store: &ProjectStore) -> String {
    let projects: Vec<serde_json::Value> = store
        .list()
        .into_iter()
        .map(|row| {
            let view = store.view(&row.id);
            serde_json::json!({
                "conversation_key": view.as_ref().and_then(|v| v.conversation_key.as_deref()),
                "id": row.id,
                "name": row.name,
                "last_active_ms": row.last_active_ms,
                "engine": row.engine,
                "model": view.as_ref().and_then(|v| v.model.as_deref()),
                "available": row.available,
            })
        })
        .collect();
    let detail = serde_json::json!({
        "active_project_id": active_project_id,
        "projects": projects,
    });
    appearance_window::event_js("gfp:echoes-sessions", &detail)
}

fn echoes_case_dir_picked_to_js(path: &str, suggested_name: &str) -> String {
    appearance_window::event_js(
        "gfp:case-dir-picked",
        &serde_json::json!({ "path": path, "suggested_name": suggested_name }),
    )
}

struct EchoesRuntime {
    preferences: crate::echoes::preferences::Preferences,
    activity: crate::echoes::turn_tracking::TurnTracking,
    pool: LanePool<ChatHost>,
    active_project_id: String,
    model_overrides: HashMap<String, Option<String>>,
    spawned_models: HashMap<String, String>,
    spawned_creo: HashMap<String, Option<String>>,
    permission_modes: HashMap<String, String>,
    agy_config_intents: HashMap<String, Vec<(String, String)>>,
}

impl Default for EchoesRuntime {
    fn default() -> Self {
        Self {
            preferences: crate::echoes::preferences::Preferences::load(
                workspace::root().join("settings.kdl"),
                EngineKind::Claude,
            ),
            activity: Default::default(),
            pool: LanePool::new(default_cap()),
            active_project_id: String::new(),
            model_overrides: HashMap::new(),
            spawned_models: HashMap::new(),
            spawned_creo: HashMap::new(),
            permission_modes: HashMap::new(),
            agy_config_intents: HashMap::new(),
        }
    }
}

fn resolve_engine(view: Option<&ProjectView>) -> EngineKind {
    view.and_then(|v| v.engine.as_deref())
        .and_then(EngineKind::parse)
        .unwrap_or_default()
}

fn resolve_model(override_choice: Option<&Option<String>>, view: Option<&ProjectView>) -> String {
    match override_choice {
        Some(choice) => choice.clone().unwrap_or_else(|| DEFAULT_MODEL.to_string()),
        None => view
            .and_then(|v| v.model.clone())
            .unwrap_or_else(|| DEFAULT_MODEL.to_string()),
    }
}

fn resolve_permission_mode(override_choice: Option<&String>, view: Option<&ProjectView>) -> String {
    let raw = override_choice
        .cloned()
        .or_else(|| view.and_then(|v| v.permission_mode.clone()))
        .unwrap_or_else(|| DEFAULT_PERMISSION_MODE.to_string());
    sanitize_permission_mode(&raw)
}

fn project_cwd(project_id: &str, view: Option<&ProjectView>) -> String {
    if let Some(case_dir) = view.and_then(|v| v.case_dir.as_deref()) {
        if case_dir.is_dir() {
            return workspace::case_gfp_dir(case_dir)
                .to_string_lossy()
                .to_string();
        }
        tracing::warn!(
            target: "echoes",
            "案件フォルダが見つからないため Library 側の cwd で起動: {}",
            case_dir.display()
        );
    }
    workspace::project_dir(project_id)
        .to_string_lossy()
        .to_string()
}

async fn echoes_codex_config(
    project_id: &str,
    key: &str,
    request_id: Option<String>,
    selection: Option<agent_chat_protocol::codex_settings::CodexSelection>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let result = async {
        let view = store
            .lock()
            .ok()
            .and_then(|s| s.view(project_id))
            .ok_or_else(|| anyhow::anyhow!("案件が見つかりません"))?;
        anyhow::ensure!(
            view.engine.as_deref() == Some("codex")
                && view.conversation_key.as_deref().unwrap_or("legacy") == key,
            "会話が切り替わっています"
        );
        let mut config =
            crate::echoes::codex_host::read_config(&project_cwd(project_id, Some(&view))).await?;
        let mut guard = store
            .lock()
            .map_err(|_| anyhow::anyhow!("案件情報を読めません"))?;
        let current = guard
            .view(project_id)
            .ok_or_else(|| anyhow::anyhow!("案件が見つかりません"))?;
        anyhow::ensure!(
            current.engine.as_deref() == Some("codex")
                && current.conversation_key.as_deref().unwrap_or("legacy") == key,
            "会話が切り替わっています"
        );
        if let Some(selection) = selection {
            agent_chat_protocol::codex_settings::validate(&config.models, &selection)
                .map_err(anyhow::Error::msg)?;
            guard.set_codex_selection(project_id, key, selection.clone())?;
            config.selection = Some(selection);
        } else {
            config = crate::echoes::codex_host::settings_view(config, current.codex_selection);
        }
        Ok::<_, anyhow::Error>(config)
    }
    .await;
    if request_id.is_none()
        && store
            .lock()
            .ok()
            .and_then(|s| s.view(project_id))
            .is_none_or(|v| {
                v.engine.as_deref() != Some("codex")
                    || v.conversation_key.as_deref().unwrap_or("legacy") != key
            })
    {
        return;
    }
    let (config, error) = match result {
        Ok(config) => (Some(config), None),
        Err(error) => (None, Some(error.to_string())),
    };
    let current = store
        .lock()
        .ok()
        .and_then(|s| s.view(project_id))
        .is_some_and(|v| {
            v.engine.as_deref() == Some("codex")
                && v.conversation_key.as_deref().unwrap_or("legacy") == key
        });
    if current {
        let snapshot = EchoesEvent::CodexConfig {
            config,
            request_id: None,
            error: error.clone(),
        };
        let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(project_id, &snapshot)));
    }
    if request_id.is_some() {
        let ack = EchoesEvent::CodexConfig {
            config: None,
            request_id,
            error,
        };
        let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(project_id, &ack)));
    }
}

// std Mutex guard を await 越しに持たないよう store は式内で短命 lock し、runtime (tokio Mutex) と混ぜない。
async fn echoes_attach(
    project_id: String,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let Some(view) = store.lock().ok().and_then(|s| s.view(&project_id)) else {
        tracing::warn!(target: "echoes", "attach: 未知の project_id を無視: {project_id}");
        return;
    };
    let resume_sid = Some(view.session_id.clone()).filter(|s| !s.is_empty());
    let resolved_engine = resolve_engine(Some(&view));
    {
        let mut rt = runtime.lock().await;
        rt.pool.touch(&project_id);
        rt.active_project_id = project_id.clone();
    }
    tracing::info!(
        target: "echoes",
        "attach project={project_id} engine={} resume={}",
        resolved_engine.as_str(),
        resume_sid.as_deref().unwrap_or("new")
    );
    // GUI は envelope を active project で絞るため、replay 配信より先に一覧・active 更新を通知する。
    if let Ok(s) = store.lock() {
        let _ = proxy.send_event(UserEvent::Eval(echoes_sessions_to_js(&project_id, &s)));
    }
    let _ = proxy.send_event(UserEvent::Eval(pane_state_to_js(
        &project_id,
        view.pane.as_ref(),
    )));
    // ライブイベントポンプ（runtime ロック下で replay_log 記録・activity 更新・send_event を不可分実行）との競合で
    // 本文二重化や TurnCompleted / EngineExited 後の古い ReplayEnd(true) が起きないよう、同一ロック下で読取・一括配信する。
    // 承認状態も ReplayStart のリセット後に届くようこの順序で送る。
    {
        let rt = runtime.lock().await;
        let in_flight = emit_replay_locked(
            &rt.activity,
            &project_id,
            || {
                load_replay_body(
                    resolved_engine,
                    &project_id,
                    resume_sid.as_deref(),
                    view.conversation_key.as_deref(),
                )
            },
            |ev| {
                let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(&project_id, &ev)));
            },
        );
        emit_permission_state(&project_id, resolved_engine, Some(&view), &rt, proxy);
        if resolved_engine == EngineKind::Agy {
            emit_agy_config(&project_id, None, None, &rt, proxy);
        }
        if let Some(ChatHost::Codex(host)) = rt.pool.get(&project_id) {
            let queue = EchoesEvent::CodexQueue {
                queue: Some(host.queue()),
                request_id: None,
                error: None,
            };
            let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(&project_id, &queue)));
            let event = EchoesEvent::CodexRequests {
                requests: host.requests(),
            };
            let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(&project_id, &event)));
        }
        ai_settings::emit_busy(&project_id, in_flight, proxy);
    }
    if resolved_engine == EngineKind::Codex {
        let (id, key, store, proxy) = (
            project_id.clone(),
            view.conversation_key
                .clone()
                .unwrap_or_else(|| "legacy".into()),
            store.clone(),
            proxy.clone(),
        );
        tokio::spawn(async move {
            echoes_codex_config(&id, &key, None, None, &store, &proxy).await;
        });
    }
    echoes_emit_facts(&project_id, store, proxy).await;
    {
        let (store, proxy) = (store.clone(), proxy.clone());
        tokio::spawn(async move {
            echoes_scan_sources(project_id, &store, &proxy).await;
        });
    }
}

async fn echoes_rename(
    project_id: String,
    name: String,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    if name.trim().is_empty() {
        tracing::warn!(target: "echoes", "rename: 空名を無視");
        return;
    }
    let active = runtime.lock().await.active_project_id.clone();
    if let Ok(mut s) = store.lock() {
        s.rename(&project_id, &name);
        let _ = proxy.send_event(UserEvent::Eval(echoes_sessions_to_js(&active, &s)));
    }
}

async fn echoes_set_case_dir(
    project_id: String,
    dir: std::path::PathBuf,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    if let Ok(mut s) = store.lock() {
        s.set_case_dir(&project_id, dir);
    }
    let active = {
        let mut rt = runtime.lock().await;
        if let Some(mut host) = rt.pool.remove(&project_id) {
            tracing::info!(target: "echoes", "set_case_dir: 旧 cwd の engine を撤収 project={project_id}");
            host.stop().await;
        }
        rt.spawned_models.remove(&project_id);
        rt.active_project_id.clone()
    };
    // GUI は envelope を active project で絞るため、replay 配信より先に一覧・active 更新を通知する。
    if let Ok(s) = store.lock() {
        let _ = proxy.send_event(UserEvent::Eval(echoes_sessions_to_js(&active, &s)));
    }
    {
        let (store, proxy) = (store.clone(), proxy.clone());
        tokio::spawn(async move {
            echoes_scan_sources(project_id, &store, &proxy).await;
        });
    }
}

async fn echoes_list(
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let active = runtime.lock().await.active_project_id.clone();
    // GUI は envelope を active project で絞るため、replay 配信より先に一覧・active 更新を通知する。
    if let Ok(s) = store.lock() {
        let _ = proxy.send_event(UserEvent::Eval(echoes_sessions_to_js(&active, &s)));
    }
}

async fn echoes_remove(
    project_id: String,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    tracing::info!(target: "echoes", "remove project={project_id}");
    let active = {
        let mut rt = runtime.lock().await;
        if let Some(mut host) = rt.pool.remove(&project_id) {
            tracing::info!(target: "echoes", "remove: stopping host for {project_id}");
            host.stop().await;
        }
        rt.spawned_models.remove(&project_id);
        rt.model_overrides.remove(&project_id);
        rt.active_project_id.clone()
    };
    // 並行する attach(次案件) と競合して削除済み案件へ巻き戻らないよう active_project_id 自体は書き換えない。
    let announce_active = if active == project_id { "" } else { &active };
    if let Ok(mut s) = store.lock() {
        s.remove(&project_id);
        let _ = proxy.send_event(UserEvent::Eval(echoes_sessions_to_js(announce_active, &s)));
    }
}

async fn handle_control_call(
    method: &str,
    payload: &serde_json::Value,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    mcp_auth: &Arc<McpAuth>,
    proxy: &EventLoopProxy<UserEvent>,
) -> Result<serde_json::Value, String> {
    match method {
        "Status" => {
            let (active_id, busy_map) = {
                let rt = runtime.lock().await;
                let active = rt.active_project_id.clone();
                let ids: Vec<String> = store
                    .lock()
                    .ok()
                    .map(|s| s.list().into_iter().map(|r| r.id).collect())
                    .unwrap_or_default();
                let mut map = std::collections::HashMap::new();
                for id in ids {
                    map.insert(id.clone(), rt.activity.is_busy(&id));
                }
                (active, map)
            };
            let projects: Vec<serde_json::Value> = {
                let s = store
                    .lock()
                    .map_err(|_| "案件情報を読めません".to_string())?;
                s.list()
                    .into_iter()
                    .map(|row| {
                        let view = s.view(&row.id);
                        serde_json::json!({
                            "id": row.id,
                            "name": row.name,
                            "engine": row.engine,
                            "available": row.available,
                            "busy": busy_map.get(&row.id).copied().unwrap_or(false),
                            "case_dir": view.as_ref().and_then(|v| v.case_dir.as_ref()).map(|p| p.to_string_lossy()),
                            "pane": view.as_ref().and_then(|v| v.pane.clone()),
                        })
                    })
                    .collect()
            };
            Ok(serde_json::json!({
                "active_project_id": active_id,
                "projects": projects,
            }))
        }
        "OpenCase" => {
            let case_dir_raw = payload
                .get("case_dir")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "case_dir が指定されていません".to_string())?;
            let path = std::path::PathBuf::from(case_dir_raw);
            if !path.is_dir() {
                return Err(format!("案件フォルダが見つかりません: {}", path.display()));
            }
            let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
            let default_name = canonical
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("無題のプロジェクト")
                .to_string();
            let name = payload
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or(default_name);
            let req_engine = payload
                .get("engine")
                .and_then(|v| v.as_str())
                .and_then(EngineKind::parse)
                .map(|e| e.as_str().to_string());
            let default_engine = runtime.lock().await.preferences.engine.as_str().to_string();
            let engine = req_engine.unwrap_or(default_engine);

            let existing_id = store.lock().ok().and_then(|s| {
                s.list().into_iter().find_map(|r| {
                    let v = s.view(&r.id)?;
                    let dir = v.case_dir?;
                    let c = dir.canonicalize().unwrap_or(dir);
                    (c == canonical).then_some(r.id)
                })
            });
            let (project_id, reused) = if let Some(id) = existing_id {
                (id, true)
            } else {
                let prepared = crate::box_case::Prepared {
                    name,
                    path: canonical,
                    reused: false,
                };
                let id = store
                    .lock()
                    .map_err(|_| "案件情報を読めません".to_string())
                    .and_then(|mut s| prepared.register(&mut s, &engine))?;
                (id, false)
            };
            echoes_attach(project_id.clone(), runtime, store, proxy).await;
            Ok(serde_json::json!({
                "project_id": project_id,
                "reused": reused,
            }))
        }
        "Attach" => {
            let project_id = payload
                .get("project_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "project_id が指定されていません".to_string())?
                .to_string();
            let exists = store
                .lock()
                .ok()
                .and_then(|s| s.view(&project_id))
                .is_some();
            if !exists {
                return Err(format!("案件が見つかりません: {project_id}"));
            }
            echoes_attach(project_id.clone(), runtime, store, proxy).await;
            Ok(serde_json::json!({ "project_id": project_id }))
        }
        "Navigate" => {
            let active = runtime.lock().await.active_project_id.clone();
            let project_id = payload
                .get("project_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or(active);
            if project_id.is_empty() {
                return Err("アクティブな案件がありません".to_string());
            }
            let current_pane = store
                .lock()
                .ok()
                .and_then(|s| s.view(&project_id))
                .and_then(|v| v.pane)
                .unwrap_or(crate::echoes::store::PaneState {
                    last_screen: None,
                    companion_open: true,
                    companion_side: "right".into(),
                    estimate_step: None,
                    estimate_session_id: None,
                    cad_step: None,
                });
            let next_pane = crate::echoes::store::PaneState {
                last_screen: payload
                    .get("screen")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or(current_pane.last_screen),
                companion_open: payload
                    .get("companion_open")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(current_pane.companion_open),
                companion_side: current_pane.companion_side,
                estimate_step: payload
                    .get("estimate_step")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or(current_pane.estimate_step),
                estimate_session_id: payload
                    .get("estimate_session_id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or(current_pane.estimate_session_id),
                cad_step: payload
                    .get("cad_step")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or(current_pane.cad_step),
            };
            store
                .lock()
                .map_err(|_| "案件情報を読めません".to_string())?
                .set_pane_state(&project_id, next_pane.clone())
                .map_err(|e| e.to_string())?;
            let _ = proxy.send_event(UserEvent::Eval(pane_navigate_to_js(
                &project_id,
                &next_pane,
            )));
            Ok(serde_json::json!({
                "project_id": project_id,
                "pane": next_pane,
            }))
        }
        "Submit" => {
            let text = payload
                .get("text")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "text が空です".to_string())?
                .to_string();
            let active = runtime.lock().await.active_project_id.clone();
            let project_id = payload
                .get("project_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or(active);
            if project_id.is_empty() {
                return Err("アクティブな案件がありません".to_string());
            }
            let exists = store
                .lock()
                .ok()
                .and_then(|s| s.view(&project_id))
                .is_some();
            if !exists {
                return Err(format!("案件が見つかりません: {project_id}"));
            }
            if runtime.lock().await.activity.is_busy(&project_id) {
                return Err("現在 Agent が実行中です。ターン完了後に送信してください".to_string());
            }
            let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                &project_id,
                &EchoesEvent::UserMessage { text: text.clone() },
            )));
            ai_settings::emit_busy(&project_id, true, proxy);
            let rt_clone = runtime.clone();
            let st_clone = store.clone();
            let mcp_clone = mcp_auth.clone();
            let px_clone = proxy.clone();
            let pid_clone = project_id.clone();
            tokio::spawn(async move {
                echoes_submit(
                    text,
                    Vec::new(),
                    Some(pid_clone),
                    &rt_clone,
                    &st_clone,
                    &mcp_clone,
                    &px_clone,
                )
                .await;
            });
            Ok(serde_json::json!({
                "project_id": project_id,
                "accepted": true,
            }))
        }
        other => Err(format!(
            "未知の control メソッドです: {other} (許可: Status / OpenCase / Attach / Navigate / Submit)"
        )),
    }
}

async fn echoes_set_model(
    model: Option<String>,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
) {
    tracing::info!(
        target: "echoes",
        "set_model: {}",
        model.as_deref().unwrap_or("(default)")
    );
    let active = {
        let mut rt = runtime.lock().await;
        let id = rt.active_project_id.clone();
        if id.is_empty() {
            tracing::warn!(target: "echoes", "set_model: active_project_id 未確定のため no-op");
            return;
        }
        let view = store.lock().ok().and_then(|s| s.view(&id));
        let engine = resolve_engine(view.as_ref());
        if !engine.model_switchable() {
            tracing::warn!(
                target: "echoes",
                "set_model: engine {} は model 切替非対応のため no-op",
                engine.as_str()
            );
            return;
        }
        rt.model_overrides.insert(id.clone(), model.clone());
        id
    };
    if let Ok(mut s) = store.lock() {
        s.set_model(&active, model);
    }
}

async fn echoes_respond_permission(
    request_id: &str,
    decision: &PermissionDecision,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
) {
    let rt = runtime.lock().await;
    let project_id = rt.active_project_id.clone();
    if project_id.is_empty() {
        tracing::warn!(target: "echoes", "respond_permission: active project 未確定のため no-op");
        return;
    }
    let Some(host) = rt.pool.get(&project_id) else {
        tracing::warn!(
            target: "echoes",
            "respond_permission: host 不在（撤収済み?）のため no-op: {project_id}"
        );
        return;
    };
    if let Err(e) = host.respond_permission(request_id, decision).await {
        tracing::warn!(target: "echoes", "respond_permission の送信に失敗: {e}");
    }
}

async fn echoes_set_permission_mode(
    mode: String,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
) {
    let mode = sanitize_permission_mode(&mode);
    tracing::info!(target: "echoes", "set_permission_mode: {mode}");
    let mut rt = runtime.lock().await;
    let project_id = rt.active_project_id.clone();
    if project_id.is_empty() {
        tracing::warn!(target: "echoes", "set_permission_mode: active project 未確定のため no-op");
        return;
    }
    let view = store.lock().ok().and_then(|s| s.view(&project_id));
    if !resolve_engine(view.as_ref()).permission_switchable() {
        tracing::warn!(target: "echoes", "set_permission_mode: この engine は非対応のため no-op");
        return;
    }
    rt.permission_modes.insert(project_id.clone(), mode.clone());
    if let Some(host) = rt.pool.get(&project_id)
        && let Err(e) = host.set_permission_mode(&mode).await
    {
        tracing::warn!(target: "echoes", "set_permission_mode の送信に失敗: {e}");
    }
    drop(rt);
    if let Ok(mut s) = store.lock() {
        s.set_permission_mode(&project_id, Some(mode));
    }
}

fn emit_codex_permission_state(
    project_id: &str,
    view: &ProjectView,
    rt: &EchoesRuntime,
    proxy: &EventLoopProxy<UserEvent>,
    error: Option<String>,
) {
    let effective = match rt.pool.get(project_id) {
        Some(ChatHost::Codex(host)) => host.effective_permission(),
        _ => None,
    };
    let event = EchoesEvent::CodexPermissionState {
        conversation_key: view
            .conversation_key
            .clone()
            .unwrap_or_else(|| "legacy".into()),
        selected: view.codex_permission,
        effective,
        error,
    };
    let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(project_id, &event)));
}

fn emit_permission_state(
    project_id: &str,
    engine: EngineKind,
    view: Option<&ProjectView>,
    rt: &EchoesRuntime,
    proxy: &EventLoopProxy<UserEvent>,
) {
    if engine == EngineKind::Codex {
        if let Some(view) = view {
            emit_codex_permission_state(project_id, view, rt, proxy, None);
        }
        return;
    }
    if engine != EngineKind::Claude {
        return;
    }
    let mode = resolve_permission_mode(rt.permission_modes.get(project_id), view);
    tracing::info!(target: "echoes", "attach permission mode: {mode}");
    let ev = EchoesEvent::PermissionMode { mode };
    let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(project_id, &ev)));
}

fn emit_agy_config(
    project_id: &str,
    request_id: Option<&str>,
    override_error: Option<String>,
    rt: &EchoesRuntime,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let intent = rt
        .agy_config_intents
        .get(project_id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut view = match rt.pool.get(project_id) {
        Some(ChatHost::Agy(host)) => host
            .config_view()
            .unwrap_or_else(|| crate::echoes::agy_host::default_config_view(intent)),
        _ => crate::echoes::agy_host::default_config_view(intent),
    };
    crate::echoes::agy_host::apply_intent_to_options(&mut view.options, intent);
    if override_error.is_some() {
        view.error = override_error;
    }
    let detail = serde_json::json!({
        "project_id": project_id,
        "request_id": request_id,
        "config": view,
    });
    let _ = proxy.send_event(UserEvent::Eval(appearance_window::event_js(
        "gfp:agy-config",
        &detail,
    )));
}

async fn echoes_set_agy_config(
    project_id: &str,
    config_id: &str,
    value: &str,
    request_id: Option<&str>,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let mut rt = runtime.lock().await;
    let intent = rt
        .agy_config_intents
        .entry(project_id.to_string())
        .or_default();
    crate::echoes::agy_host::upsert_intent(intent, config_id, value);
    let err = if let Some(ChatHost::Agy(host)) = rt.pool.get(project_id) {
        host.set_config(config_id, value)
            .await
            .err()
            .map(|e| e.to_string())
    } else {
        None
    };
    emit_agy_config(project_id, request_id, err, &rt, proxy);
}

fn echoes_mcp_auth_to_js(
    error: Option<&str>,
    local_binary: Option<&str>,
    local_version: Option<&str>,
    local_plan_binary: Option<&str>,
) -> String {
    let detail = serde_json::json!({
        "error": error,
        "local_binary": local_binary,
        "local_version": local_version,
        "local_version_ok": mcp_local::version_ok(local_version),
        "local_plan_binary": local_plan_binary,
    });
    appearance_window::event_js("gfp:echoes-mcp-auth", &detail)
}

fn stop_turn_to_js(project_id: &str, request_id: Option<&str>, error: Option<&str>) -> String {
    let detail = serde_json::json!({
        "project_id": project_id,
        "request_id": request_id,
        "error": error,
    });
    appearance_window::event_js("gfp:stop-turn", &detail)
}

fn load_replay_body(
    engine: EngineKind,
    project_id: &str,
    resume_sid: Option<&str>,
    conversation_key: Option<&str>,
) -> Vec<EchoesEvent> {
    match engine {
        EngineKind::Claude => match resume_sid {
            Some(sid) => transcript_body_events(sid),
            None => Vec::new(),
        },
        EngineKind::Codex | EngineKind::Agy => {
            replay_log::load_conversation(project_id, conversation_key).unwrap_or_else(|e| {
                vec![EchoesEvent::Error {
                    message: format!("会話履歴を読めませんでした: {e}"),
                }]
            })
        }
    }
}

fn emit_replay_locked(
    activity: &crate::echoes::turn_tracking::TurnTracking,
    project_id: &str,
    load_body: impl FnOnce() -> Vec<EchoesEvent>,
    mut emit: impl FnMut(EchoesEvent),
) -> bool {
    let in_flight = activity.is_busy(project_id);
    let body = load_body();
    emit(EchoesEvent::ReplayStart);
    for ev in body {
        emit(ev);
    }
    emit(EchoesEvent::ReplayEnd { in_flight });
    in_flight
}

fn record_and_emit_pump_event_locked(
    activity: &mut crate::echoes::turn_tracking::TurnTracking,
    project_id: &str,
    generation: u64,
    tap_replay: bool,
    log_key: Option<&str>,
    ev: &EchoesEvent,
    mut emit: impl FnMut(&EchoesEvent),
) {
    if tap_replay && replay_log::should_record(ev) {
        if let Err(e) = replay_log::append_conversation(project_id, log_key, ev) {
            tracing::warn!(target: "echoes", "replay log 記録失敗: {e}");
        }
        if matches!(ev, EchoesEvent::TurnCompleted { .. })
            && let Err(e) = replay_log::truncate_conversation(project_id, log_key)
        {
            tracing::warn!(target: "echoes", "replay log truncate 失敗: {e}");
        }
    }
    if matches!(
        ev,
        EchoesEvent::TurnCompleted { .. }
            | EchoesEvent::Error { .. }
            | EchoesEvent::EngineExited { .. }
    ) {
        activity.finish(project_id, generation);
    }
    emit(ev);
}

fn emit_mcp_auth(mcp_auth: &Arc<McpAuth>, proxy: &EventLoopProxy<UserEvent>, error: Option<&str>) {
    mcp_auth.refresh();
    let local_bin = mcp_auth
        .local_binary()
        .map(|p| p.to_string_lossy().into_owned());
    let local_version = mcp_auth.local_version();
    let local_plan_bin = mcp_auth
        .local_plan_binary()
        .map(|p| p.to_string_lossy().into_owned());
    let _ = proxy.send_event(UserEvent::Eval(echoes_mcp_auth_to_js(
        error,
        local_bin.as_deref(),
        local_version.as_deref(),
        local_plan_bin.as_deref(),
    )));
}

async fn echoes_submit(
    text: String,
    images: Vec<serde_json::Value>,
    requested_project: Option<String>,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    mcp_auth: &Arc<McpAuth>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    tracing::info!(target: "echoes", "submit ({} chars)", text.chars().count());
    let mut rt = runtime.lock().await;
    if requested_project
        .as_deref()
        .unwrap_or(&rt.active_project_id)
        .is_empty()
    {
        tracing::warn!(target: "echoes", "submit: active project 未確定のため no-op");
        return;
    }
    let project_id = requested_project.unwrap_or_else(|| rt.active_project_id.clone());
    if rt.activity.is_busy(&project_id) {
        // Claude CLI (stream-json stdin) と Gemini / Agy (ACP HostOptions::steer) は
        // 応答中の即時割り込み送信（mid-turn steer）に対応する。
        // 生存中のホストで途中送信に失敗した場合は、進行中ターンを壊さないよう Error でなく Notice で知らせる。
        // Codex はターン単位のキュー方式のため、GUI 側の応答後送信キューから次ターンとして送る。
        match rt.pool.get(&project_id) {
            Some(ChatHost::Claude(host)) => {
                let result = if !images.is_empty() {
                    Err(anyhow::anyhow!(
                        "このエンジンの画像送信は未対応です。Codex または Gemini を選択してください"
                    ))
                } else {
                    host.submit(&text).await
                };
                if let Err(e) = result {
                    tracing::error!(target: "echoes", "mid-turn steer submit error (claude): {e}");
                    let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                        &project_id,
                        &EchoesEvent::Notice {
                            message: format!("応答中の送信に失敗しました: {e}"),
                        },
                    )));
                }
            }
            Some(ChatHost::Agy(host)) => {
                if !host.is_alive() {
                    if let Some(generation) = rt.activity.generation(&project_id) {
                        rt.activity.finish(&project_id, generation);
                    }
                    let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                        &project_id,
                        &EchoesEvent::Error {
                            message: "Agent との接続が終了しています。もう一度送信してください。"
                                .into(),
                        },
                    )));
                    ai_settings::emit_busy(&project_id, false, proxy);
                    return;
                }
                match host.submit_with_images(&text, &images).await {
                    Ok(()) => {
                        // Agy は transcript 非保持かつ in_turn 中の user chunk を抑制するため、
                        // mid-turn steer 発話も replay_log へ記録して再接続・再起動時の復元源を保つ。
                        let log_key = store
                            .lock()
                            .ok()
                            .and_then(|s| s.view(&project_id))
                            .and_then(|v| v.conversation_key);
                        if let Err(e) = replay_log::append_conversation(
                            &project_id,
                            log_key.as_deref(),
                            &EchoesEvent::UserMessage { text: text.clone() },
                        ) {
                            tracing::warn!(
                                target: "echoes",
                                "replay log 記録失敗（agy mid-turn steer）: {e}"
                            );
                        }
                    }
                    Err(e) => {
                        tracing::error!(target: "echoes", "mid-turn steer submit error (agy): {e}");
                        let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                            &project_id,
                            &EchoesEvent::Notice {
                                message: format!("応答中の送信に失敗しました: {e}"),
                            },
                        )));
                    }
                }
            }
            _ => {
                tracing::warn!(
                    target: "echoes",
                    "submit while busy ignored for non-steer host: {project_id}"
                );
                let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                    &project_id,
                    &EchoesEvent::Notice {
                        message: "応答中の即時送信に対応していないため送信できませんでした。応答後に送信してください。".into(),
                    },
                )));
            }
        }
        ai_settings::emit_busy(&project_id, rt.activity.is_busy(&project_id), proxy);
        return;
    }
    if let Some(error) = &rt.preferences.error {
        let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
            &project_id,
            &EchoesEvent::Error {
                message: error.clone(),
            },
        )));
        return;
    }
    let switched = store
        .lock()
        .map_err(|_| anyhow::anyhow!("案件情報を読めません"))
        .and_then(|mut s| s.switch_engine(&project_id, rt.preferences.engine));
    let switched = match switched {
        Ok(switched) => switched,
        Err(e) => {
            let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                &project_id,
                &EchoesEvent::Error {
                    message: format!("Agent を切り替えられませんでした: {e}"),
                },
            )));
            return;
        }
    };
    if switched {
        rt.activity.retire_host(&project_id);
        rt.model_overrides.remove(&project_id);
        rt.spawned_models.remove(&project_id);
        // GUI は envelope を active project で絞るため、replay 配信より先に一覧・active 更新を通知する。
        if let Ok(s) = store.lock() {
            let _ = proxy.send_event(UserEvent::Eval(echoes_sessions_to_js(
                &rt.active_project_id,
                &s,
            )));
        }
        for event in [
            EchoesEvent::ReplayStart,
            EchoesEvent::UserMessage { text: text.clone() },
        ] {
            let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(&project_id, &event)));
        }
    }

    let view = store.lock().ok().and_then(|s| s.view(&project_id));
    let engine = resolve_engine(view.as_ref());
    if engine == EngineKind::Codex
        && let Some(view) = &view
    {
        emit_codex_permission_state(&project_id, view, &rt, proxy, None);
    }
    let resolved_model = resolve_model(rt.model_overrides.get(&project_id), view.as_ref());

    let mut project_mcp =
        match mcp_auth.inject_for_project(view.as_ref().and_then(|v| v.case_dir.as_deref())) {
            Ok(mcp) => mcp,
            Err(e) => {
                let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                    &project_id,
                    &EchoesEvent::Error {
                        message: e.to_string(),
                    },
                )));
                return;
            }
        };

    let creo_context = (|| -> anyhow::Result<_> {
        let selected = view
            .as_ref()
            .and_then(|v| v.case_dir.as_ref())
            .map(|directory| crate::creo::selection(&directory.join("GFP"), &project_id))
            .transpose()?
            .flatten();
        let connection = if selected.is_some() {
            crate::creo::connection::Service::new()?.connection_id()?
        } else {
            None
        };
        if let Some(id) = &connection {
            crate::creo::stdio::inject(&mut project_mcp, &std::env::current_exe()?, id)?;
        }
        Ok((selected, connection))
    })();
    let (creo_atlas, creo_connection) = match creo_context {
        Ok(context) => context,
        Err(error) => {
            let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                &project_id,
                &EchoesEvent::Error {
                    message: format!("Creoの案件設定を確認できません: {error}"),
                },
            )));
            return;
        }
    };
    // engine の cwd = `<案件>/GFP/`（§4.1）。view から引くのでこの順序（identity とは別値）。
    let cwd = project_cwd(&project_id, view.as_ref());
    if let Err(e) = std::fs::create_dir_all(&cwd) {
        tracing::warn!(target: "echoes", "cwd の作成に失敗（続行）: {cwd} — {e}");
    }

    let mut needs_spawn = match rt.pool.get(&project_id) {
        None => true,
        Some(host)
            if host.engine() != engine
                || matches!(host, ChatHost::Codex(h) if !h.is_alive())
                || matches!(host, ChatHost::Agy(h) if !h.is_alive()) =>
        {
            tracing::warn!(
                target: "echoes",
                "engine mismatch: {project_id} {:?} → {:?}（host 差し替え）",
                host.engine(),
                engine
            );
            rt.activity.retire_host(&project_id);
            if let Some(mut old) = rt.pool.remove(&project_id) {
                old.stop().await;
            }
            true
        }
        Some(_) => false,
    };
    if !needs_spawn
        && engine == EngineKind::Claude
        && rt.spawned_models.get(&project_id).map(String::as_str) != Some(resolved_model.as_str())
    {
        tracing::info!(
            target: "echoes",
            "model switch: {project_id} {:?} → {resolved_model}（host 差し替え）",
            rt.spawned_models.get(&project_id)
        );
        rt.activity.retire_host(&project_id);
        if let Some(mut old) = rt.pool.remove(&project_id) {
            old.stop().await;
        }
        needs_spawn = true;
    }

    if !needs_spawn && rt.spawned_creo.get(&project_id) != Some(&creo_connection) {
        rt.activity.retire_host(&project_id);
        if let Some(mut old) = rt.pool.remove(&project_id) {
            old.stop().await;
        }
        needs_spawn = true;
    }
    if !needs_spawn {
        rt.pool.touch(&project_id);
    } else {
        let resume_sid = view
            .as_ref()
            .map(|v| v.session_id.clone())
            .filter(|s| !s.is_empty());
        // --add-dir を渡すと案件全体が cwd 扱いになり図面原本の編集が承認を通らないため、PathPolicy で境界を切る。
        let policy = view
            .as_ref()
            .and_then(|v| v.case_dir.as_deref())
            .map(crate::echoes::policy::PathPolicy::for_case)
            .unwrap_or_default();
        let spawned = match engine {
            EngineKind::Claude => {
                let cfg = EchoesHostConfig {
                    cwd: cwd.clone(),
                    project: project_id.clone(),
                    lane: "chat".to_string(),
                    resume_session_id: resume_sid,
                    model: Some(resolved_model.clone()),
                    claude_cli_path: None,
                    policy: policy.clone(),
                    // ファイル不在時は渡さない（CLI が起動時に落ちるため）。
                    system_prompt_file: Some(workspace::rules_file()).filter(|p| p.is_file()),
                    permission_mode: resolve_permission_mode(
                        rt.permission_modes.get(&project_id),
                        view.as_ref(),
                    ),
                    mcp: project_mcp.clone(),
                    recorder: Arc::new(StoreRecorder::bound(store.clone(), &project_id)),
                };
                rt.spawned_models
                    .insert(project_id.clone(), resolved_model.clone());
                EchoesAgentHost::spawn(cfg).map(|h| ChatHost::Claude(Box::new(h)))
            }
            EngineKind::Codex => (|| -> anyhow::Result<ChatHost> {
                let mcp = project_mcp.as_ref().ok_or_else(|| {
                    anyhow::anyhow!(
                        "積算MCPを接続できません。gfp-estimateの配置と設定を確認してください。"
                    )
                })?;
                let rules = std::fs::read_to_string(workspace::rules_file())
                    .map_err(|e| anyhow::anyhow!("共通積算ルールを読めません: {e}"))?;
                let engine = crate::echoes::codex_host::CodexEngine::with_context(mcp, &rules)?;
                Ok(ChatHost::Codex(CodexAgentHost::spawn_with_engine(
                    CodexHostConfig {
                        cwd: cwd.clone(),
                        project: project_id.clone(),
                        lane: "chat".to_string(),
                        session_id: resume_sid,
                        recorder: Arc::new(StoreRecorder::bound(store.clone(), &project_id)),
                    },
                    engine,
                )))
            })(),
            EngineKind::Agy => {
                let rules = std::fs::read_to_string(workspace::rules_file()).ok();
                let config_intent = rt
                    .agy_config_intents
                    .get(&project_id)
                    .cloned()
                    .unwrap_or_default();
                AgyAgentHost::spawn(AgyHostConfig {
                    cwd: cwd.clone(),
                    project: project_id.clone(),
                    resume_session_id: resume_sid,
                    config_intent,
                    mcp: project_mcp.clone(),
                    rules,
                    recorder: Arc::new(StoreRecorder::bound(store.clone(), &project_id)),
                })
                .map(ChatHost::Agy)
            }
        };
        match spawned {
            Ok(host) => {
                rt.spawned_creo.insert(project_id.clone(), creo_connection);
                let generation = rt.activity.replace_host(&project_id);
                let log_key = view.as_ref().and_then(|v| v.conversation_key.clone());
                let mut rx = host.subscribe();
                let pump_proxy = proxy.clone();
                let pump_project = project_id.clone();
                let pump_store = store.clone();
                let pump_runtime = runtime.clone();
                // codex / agy は transcript を持たないため配信 event を replay log へ記録する（claude は transcript が正本のため二重化しない）。
                let tap_replay = matches!(engine, EngineKind::Codex | EngineKind::Agy);
                tokio::spawn(async move {
                    let mut estimate_mutations = std::collections::HashSet::<String>::new();
                    loop {
                        match rx.recv().await {
                            Ok(ev) => {
                                let mut emit_facts_after_lock = false;
                                {
                                    let mut current = pump_runtime.lock().await;
                                    if !current.activity.is_current(&pump_project, generation) {
                                        continue;
                                    }
                                    if let EchoesEvent::ToolCall {
                                        id, name, input, ..
                                    } = &ev
                                        && (mcp_local::is_estimate_mutation_call(name, input)
                                            || mcp_local::is_plan_mutation_call(name, input))
                                    {
                                        estimate_mutations.insert(id.clone());
                                    }
                                    if let EchoesEvent::ToolCallUpdate {
                                        tool_use_id,
                                        is_error,
                                        ..
                                    } = &ev
                                        && estimate_mutations.remove(tool_use_id)
                                        && !is_error
                                    {
                                        emit_facts_after_lock = true;
                                    }
                                    // attach 側の replay 読取・配信と同じ runtime ロック下で記録と配信を不可分に行い、本文チャンクの二重配信を防ぐ。
                                    if matches!(&ev, EchoesEvent::CodexQueue {queue:Some(queue),request_id:None,..} if queue.turn_id.is_some())
                                        && current.activity.begin(&pump_project)
                                    {
                                        ai_settings::emit_busy(&pump_project, true, &pump_proxy);
                                    }
                                    if matches!(ev, EchoesEvent::TurnCompleted { .. }) {
                                        estimate_mutations.clear();
                                        emit_facts_after_lock = true;
                                    }
                                    if let EchoesEvent::SessionInit { model, .. } = &ev {
                                        let measured = model.clone();
                                        if engine == EngineKind::Agy {
                                            emit_agy_config(
                                                &pump_project,
                                                None,
                                                None,
                                                &current,
                                                &pump_proxy,
                                            );
                                        }
                                        // 旧案件の遅延 SessionInit で画面が巻き戻らないよう、一覧通知には現在の active を使う。
                                        let active = current.active_project_id.clone();
                                        if let Ok(mut s) = pump_store.lock() {
                                            if measured.is_some() && engine == EngineKind::Claude {
                                                s.set_model(&pump_project, measured);
                                            }
                                            let _ = pump_proxy.send_event(UserEvent::Eval(
                                                echoes_sessions_to_js(&active, &s),
                                            ));
                                        }
                                    }
                                    record_and_emit_pump_event_locked(
                                        &mut current.activity,
                                        &pump_project,
                                        generation,
                                        tap_replay,
                                        log_key.as_deref(),
                                        &ev,
                                        |out_ev| {
                                            let _ = pump_proxy.send_event(UserEvent::Eval(
                                                echoes_event_to_js(&pump_project, out_ev),
                                            ));
                                        },
                                    );
                                }
                                if emit_facts_after_lock {
                                    let (p, s, x) = (
                                        pump_project.clone(),
                                        pump_store.clone(),
                                        pump_proxy.clone(),
                                    );
                                    tokio::spawn(async move {
                                        echoes_emit_facts(&p, &s, &x).await;
                                    });
                                }
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                                let mut current = pump_runtime.lock().await;
                                if current.activity.is_current(&pump_project, generation)
                                    && current.activity.is_busy(&pump_project)
                                {
                                    current.activity.finish(&pump_project, generation);
                                    let _ = pump_proxy.send_event(UserEvent::Eval(echoes_event_to_js(&pump_project, &EchoesEvent::Error {message: "Agent との接続が終了しました。もう一度送信してください。".into()})));
                                }
                                break;
                            }
                        }
                    }
                });
                if let Some((id_e, mut host_e)) = rt.pool.insert(project_id.clone(), host) {
                    tracing::info!(target: "echoes", "LRU evict: {id_e}");
                    host_e.stop().await;
                }
            }
            Err(e) => {
                tracing::warn!(target: "echoes", "spawn failed: {e}");
                let js = echoes_event_to_js(
                    &project_id,
                    &EchoesEvent::Error {
                        message: format!("エンジン起動に失敗しました: {e}"),
                    },
                );
                let _ = proxy.send_event(UserEvent::Eval(js));
                return;
            }
        }
    }

    let codex_selection = if engine == EngineKind::Codex {
        let expected_generation = rt.activity.generation(&project_id);
        drop(rt);
        let result = async {
            let config =
                crate::echoes::codex_host::read_config(&project_cwd(&project_id, view.as_ref()))
                    .await?;
            crate::echoes::codex_host::selection_for_config(
                &config,
                view.as_ref().and_then(|v| v.codex_selection.clone()),
            )
        }
        .await;
        rt = runtime.lock().await;
        let current_view = store.lock().ok().and_then(|s| s.view(&project_id));
        if rt.activity.generation(&project_id) != expected_generation
            || rt.preferences.engine != EngineKind::Codex
            || current_view
                .as_ref()
                .map(|v| (&v.conversation_key, &v.codex_selection, v.codex_permission))
                != view
                    .as_ref()
                    .map(|v| (&v.conversation_key, &v.codex_selection, v.codex_permission))
        {
            let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                &project_id,
                &EchoesEvent::Error {
                    message: "会話またはモデル設定が変わったため、入力は送信していません".into(),
                },
            )));
            return;
        }
        match result {
            Ok(selection) => selection,
            Err(error) => {
                let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                    &project_id,
                    &EchoesEvent::Error {
                        message: format!("モデル設定を確認できません: {error}"),
                    },
                )));
                return;
            }
        }
    } else {
        None
    };

    let generation = rt.activity.generation(&project_id);
    if !rt.activity.begin(&project_id) {
        return;
    }
    if let Some(host) = rt.pool.get(&project_id) {
        let contextual_text = crate::creo::chat_context(&text, creo_atlas.as_ref());
        let result = match host {
            ChatHost::Codex(host) => {
                host.submit_with_images(
                    &contextual_text,
                    &serde_json::json!(images),
                    view.as_ref()
                        .map(|v| v.codex_permission)
                        .unwrap_or_default(),
                    codex_selection,
                )
                .await
            }
            ChatHost::Agy(host) => host.submit_with_images(&contextual_text, &images).await,
            _ if !images.is_empty() => Err(anyhow::anyhow!(
                "このエンジンの画像送信は未対応です。Codex または Gemini を選択してください"
            )),
            _ => host.submit(&contextual_text).await,
        };
        match result {
            Ok(()) => {
                // live 経路は GUI が先行描画するため配信 event に UserMessage が無く、transcript 非保持 engine の唯一の復元源になる。
                if matches!(engine, EngineKind::Codex | EngineKind::Agy)
                    && let Err(e) = replay_log::append_conversation(
                        &project_id,
                        view.as_ref().and_then(|v| v.conversation_key.as_deref()),
                        &EchoesEvent::UserMessage { text: text.clone() },
                    )
                {
                    tracing::warn!(target: "echoes", "replay log 記録失敗（user 発話）: {e}");
                }
            }
            Err(e) => {
                if let Some(generation) = generation {
                    rt.activity.finish(&project_id, generation);
                }
                tracing::warn!(target: "echoes", "submit failed: {e}");
                let js = echoes_event_to_js(
                    &project_id,
                    &EchoesEvent::Error {
                        message: format!("送信に失敗しました: {e}"),
                    },
                );
                let _ = proxy.send_event(UserEvent::Eval(js));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_js_restores_saved_model_before_first_message() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut detail = serde_json::Value::Null;
        let mut saved_id = String::new();
        let mut fresh_id = String::new();
        workspace::with_env_root(tmp.path(), || {
            let mut store = ProjectStore::load();
            saved_id = store.create("saved", None, None);
            fresh_id = store.create("fresh", None, None);
            store.set_model(&saved_id, Some("claude-sonnet-5-5".into()));
            let restored = ProjectStore::load();
            let js = echoes_sessions_to_js(&saved_id, &restored);
            detail = serde_json::from_str(
                js.trim_start_matches(
                    "window.dispatchEvent(new CustomEvent(\"gfp:echoes-sessions\",{detail:",
                )
                .trim_end_matches("}));"),
            )
            .expect("sessions event JSON");
        });
        let projects = detail["projects"].as_array().expect("projects");
        let saved = projects.iter().find(|p| p["id"] == saved_id).unwrap();
        assert_eq!(saved["model"], "claude-sonnet-5-5");
        let fresh = projects.iter().find(|p| p["id"] == fresh_id).unwrap();
        assert_eq!(fresh.get("model"), Some(&serde_json::Value::Null));
    }

    fn view_with(engine: Option<&str>, model: Option<&str>) -> ProjectView {
        ProjectView {
            codex_permission: Default::default(),
            codex_selection: None,
            conversation_key: None,
            id: "0198f3a2-7c41".to_string(),
            name: "t".to_string(),
            engine: engine.map(String::from),
            model: model.map(String::from),
            permission_mode: None,
            session_id: "sid".to_string(),
            case_dir: None,
            available: true,
            pane: None,
        }
    }

    fn view_with_permission(mode: Option<&str>) -> ProjectView {
        ProjectView {
            permission_mode: mode.map(String::from),
            ..view_with(None, None)
        }
    }

    #[test]
    fn resolve_permission_mode_prefers_session_choice() {
        assert_eq!(resolve_permission_mode(None, None), DEFAULT_PERMISSION_MODE);

        let stored = view_with_permission(Some("manual"));
        assert_eq!(resolve_permission_mode(None, Some(&stored)), "manual");

        let choice = "acceptEdits".to_string();
        assert_eq!(
            resolve_permission_mode(Some(&choice), Some(&stored)),
            "acceptEdits"
        );

        let broken = view_with_permission(Some("YOLO"));
        assert_eq!(
            resolve_permission_mode(None, Some(&broken)),
            DEFAULT_PERMISSION_MODE
        );
    }

    #[test]
    fn mcp_auth_js_carries_local_binaries_and_version() {
        let js = echoes_mcp_auth_to_js(
            None,
            Some("/app/gfp-estimate"),
            Some(mcp_local::APP_VERSION),
            None,
        );
        assert!(js.starts_with("window.dispatchEvent(new CustomEvent(\"gfp:echoes-mcp-auth\","));
        assert!(js.contains("\"local_binary\":\"/app/gfp-estimate\""));
        assert!(js.contains("\"local_version_ok\":true"));
        assert!(
            js.contains("\"local_plan_binary\":null"),
            "図面 MCP が無ければ null"
        );
        let js = echoes_mcp_auth_to_js(
            None,
            Some("/app/gfp-estimate"),
            Some(mcp_local::APP_VERSION),
            Some("/app/gfp-plan"),
        );
        assert!(js.contains("\"local_plan_binary\":\"/app/gfp-plan\""));
        let js = echoes_mcp_auth_to_js(None, Some("/b"), Some("0.0.1"), None);
        assert!(
            js.contains("\"local_version_ok\":false"),
            "版違いは GUI に警告材料を渡す"
        );
        let js = echoes_mcp_auth_to_js(Some("x"), None, None, None);
        assert!(js.contains("\"error\":\"x\""));
        assert!(js.contains("\"local_binary\":null"), "見つからない = null");
        assert!(js.contains("\"local_version_ok\":null"), "不明は判定しない");
    }

    #[test]
    fn resolve_engine_reads_store_only() {
        assert_eq!(resolve_engine(None), EngineKind::Claude);
        assert_eq!(
            resolve_engine(Some(&view_with(Some("codex"), None))),
            EngineKind::Codex
        );
    }

    #[test]
    fn resolve_engine_defaults_to_claude() {
        assert_eq!(
            resolve_engine(Some(&view_with(None, None))),
            EngineKind::Claude
        );
        assert_eq!(
            resolve_engine(Some(&view_with(Some("cursor"), None))),
            EngineKind::Claude
        );
    }

    #[test]
    fn resolve_model_falls_back_to_default() {
        assert_eq!(resolve_model(None, None), DEFAULT_MODEL);
        assert_eq!(
            resolve_model(None, Some(&view_with(None, None))),
            DEFAULT_MODEL
        );
    }

    #[test]
    fn resolve_model_uses_store_measured_when_no_override() {
        assert_eq!(
            resolve_model(None, Some(&view_with(None, Some("sonnet")))),
            "sonnet"
        );
    }

    #[test]
    fn resolve_model_override_wins_over_store() {
        let override_choice = Some("fable".to_string());
        assert_eq!(
            resolve_model(
                Some(&override_choice),
                Some(&view_with(None, Some("sonnet")))
            ),
            "fable"
        );
    }

    #[test]
    fn resolve_model_explicit_default_override_beats_store() {
        let explicit_default: Option<String> = None;
        assert_eq!(
            resolve_model(
                Some(&explicit_default),
                Some(&view_with(None, Some("sonnet")))
            ),
            DEFAULT_MODEL
        );
    }

    #[test]
    fn default_model_is_opus_alias() {
        assert_eq!(DEFAULT_MODEL, "opus");
    }

    #[test]
    fn stop_turn_event_preserves_request_id_and_error() {
        let js = stop_turn_to_js("case-a", Some("req-1"), Some("停止失敗"));
        assert!(js.contains("\"gfp:stop-turn\""));
        let start = js.find("{detail:").unwrap() + "{detail:".len();
        let end = js.rfind("}));").unwrap();
        let detail: serde_json::Value = serde_json::from_str(&js[start..end]).unwrap();
        assert_eq!(detail["project_id"], "case-a");
        assert_eq!(detail["request_id"], "req-1");
        assert_eq!(detail["error"], "停止失敗");
    }

    #[test]
    fn concurrent_pump_completion_and_attach_replay_never_leave_streaming_true() {
        fn fold_state(events: &[EchoesEvent]) -> (bool, String) {
            let mut streaming = false;
            let mut text = String::new();
            for ev in events {
                match ev {
                    EchoesEvent::ReplayStart => {
                        streaming = false;
                        text.clear();
                    }
                    EchoesEvent::MessageChunk { text: chunk } => {
                        streaming = true;
                        text.push_str(chunk);
                    }
                    EchoesEvent::ThoughtChunk { .. } | EchoesEvent::CodexMessage { .. } => {
                        streaming = true;
                    }
                    EchoesEvent::ReplayEnd { in_flight } => streaming = *in_flight,
                    EchoesEvent::TurnCompleted { .. }
                    | EchoesEvent::Error { .. }
                    | EchoesEvent::EngineExited { .. } => streaming = false,
                    _ => {}
                }
            }
            (streaming, text)
        }

        #[derive(Clone, Copy, Debug)]
        enum Schedule {
            PumpFinishesBeforeAttach,
            AttachBetweenChunkAndExit,
            AttachBeforePump,
        }

        for schedule in [
            Schedule::PumpFinishesBeforeAttach,
            Schedule::AttachBetweenChunkAndExit,
            Schedule::AttachBeforePump,
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let key = uuid::Uuid::now_v7().to_string();
            let mut events = Vec::new();
            workspace::with_env_root(tmp.path(), || {
                replay_log::append_conversation(
                    "case-a",
                    Some(&key),
                    &EchoesEvent::MessageChunk {
                        text: "履歴・".into(),
                    },
                )
                .unwrap();

                let activity = Arc::new(tokio::sync::Mutex::new(
                    crate::echoes::turn_tracking::TurnTracking::default(),
                ));
                let generation = {
                    let mut guard = activity.blocking_lock();
                    let g = guard.replace_host("case-a");
                    assert!(guard.begin("case-a"));
                    g
                };
                let sink = Arc::new(std::sync::Mutex::new(Vec::<EchoesEvent>::new()));
                let chunk = EchoesEvent::MessageChunk {
                    text: "ライブ応答".into(),
                };
                let exit = EchoesEvent::EngineExited {
                    message: "done".into(),
                };

                // 同一 runtime ロックで record_and_emit_pump_event_locked と emit_replay_locked が直列化されることを全 3 順序で検証
                match schedule {
                    Schedule::PumpFinishesBeforeAttach => {
                        {
                            let mut guard = activity.blocking_lock();
                            for ev in [&chunk, &exit] {
                                record_and_emit_pump_event_locked(
                                    &mut guard,
                                    "case-a",
                                    generation,
                                    true,
                                    Some(&key),
                                    ev,
                                    |out| sink.lock().unwrap().push(out.clone()),
                                );
                            }
                        }
                        {
                            let guard = activity.blocking_lock();
                            let in_flight = emit_replay_locked(
                                &guard,
                                "case-a",
                                || replay_log::load_conversation("case-a", Some(&key)).unwrap(),
                                |ev| sink.lock().unwrap().push(ev),
                            );
                            assert!(!in_flight);
                        }
                    }
                    Schedule::AttachBetweenChunkAndExit => {
                        {
                            let mut guard = activity.blocking_lock();
                            record_and_emit_pump_event_locked(
                                &mut guard,
                                "case-a",
                                generation,
                                true,
                                Some(&key),
                                &chunk,
                                |out| sink.lock().unwrap().push(out.clone()),
                            );
                        }
                        {
                            let guard = activity.blocking_lock();
                            let in_flight = emit_replay_locked(
                                &guard,
                                "case-a",
                                || replay_log::load_conversation("case-a", Some(&key)).unwrap(),
                                |ev| sink.lock().unwrap().push(ev),
                            );
                            assert!(in_flight);
                        }
                        {
                            let mut guard = activity.blocking_lock();
                            record_and_emit_pump_event_locked(
                                &mut guard,
                                "case-a",
                                generation,
                                true,
                                Some(&key),
                                &exit,
                                |out| sink.lock().unwrap().push(out.clone()),
                            );
                        }
                    }
                    Schedule::AttachBeforePump => {
                        {
                            let guard = activity.blocking_lock();
                            let in_flight = emit_replay_locked(
                                &guard,
                                "case-a",
                                || replay_log::load_conversation("case-a", Some(&key)).unwrap(),
                                |ev| sink.lock().unwrap().push(ev),
                            );
                            assert!(in_flight);
                        }
                        {
                            let mut guard = activity.blocking_lock();
                            for ev in [&chunk, &exit] {
                                record_and_emit_pump_event_locked(
                                    &mut guard,
                                    "case-a",
                                    generation,
                                    true,
                                    Some(&key),
                                    ev,
                                    |out| sink.lock().unwrap().push(out.clone()),
                                );
                            }
                        }
                    }
                }
                events = sink.lock().unwrap().clone();
            });

            let start_idx = events
                .iter()
                .position(|e| matches!(e, EchoesEvent::ReplayStart))
                .unwrap();
            let end_idx = events
                .iter()
                .position(|e| matches!(e, EchoesEvent::ReplayEnd { .. }))
                .unwrap();
            for inner in &events[start_idx + 1..end_idx] {
                assert!(
                    !matches!(inner, EchoesEvent::EngineExited { .. }),
                    "ReplayStart..ReplayEnd の間に揮発イベントが混入しない ({schedule:?}): {events:?}"
                );
            }
            let (streaming, text) = fold_state(&events);
            assert!(
                !streaming,
                "どの順序でも終端後に streaming が残留しない ({schedule:?}): {events:?}"
            );
            assert_eq!(
                text, "履歴・ライブ応答",
                "どの順序でもライブチャンクが欠落も二重化もしない ({schedule:?}): {events:?}"
            );
        }
    }
}

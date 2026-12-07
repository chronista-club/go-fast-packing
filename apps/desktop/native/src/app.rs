//! Main EventLoop + window lifecycle (Phase C2: apps/desktop/ui/dist baked-in)
//!
//! VP の vp-app (`crates/vp-app/src/app.rs`) architecture を踏襲する:
//! tao window + wry WebView + Creo UI tokens.css inline + SlotRect IPC。
//!
//! Phase C2 では `apps/desktop/ui/dist/index.html` (esbuild + Solid + @chronista-club/creo-ui の
//! single-file output) を `include_str!` で binary に baked-in して WebView に load。
//! tokens.css / app CSS / Solid bundle はすべて apps/desktop/ui 側で inline 済。
//!
//! ネイティブ層がファイルシステム境界・ローカル MCP 解決・Agent プロセス制御を持ち、
//! WebView は描画に徹する。

mod ai_settings;
mod case_open;
mod case_view;
mod creo;
use case_view::{
    ViewHost, echoes_emit_facts, echoes_scan_sources, echoes_update_snapshot, pane_state_to_js,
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
use crate::echoes::transcript::replay_events;
use crate::echoes::{
    AgyAgentHost, AgyHostConfig, ChatHost, CodexAgentHost, DEFAULT_PERMISSION_MODE,
    EchoesAgentHost, EchoesEvent, EchoesHostConfig, EngineKind, McpAuth, McpMode,
    PermissionDecision, ProjectStore, ProjectView, StoreRecorder, mcp_local, replay_log,
    sanitize_permission_mode, workspace,
};

/// Echoes の default モデル（D5c）。**Opus 5**。
///
/// CLI alias `"opus"` を使う（**現行 opus = 5**、2026-08-29 に `--model opus` で
/// `claude-opus-5` を実測）。alias 指定なので、将来 opus が
/// 更新されても常に最新 opus に追従する（version 番号を焼き込まない）。明示選択
/// （[`EchoesRuntime::model_overrides`]）も catalog の前回実測 model も無いときの終端。
const DEFAULT_MODEL: &str = "opus";

/// gfp-app WebView root HTML — apps/desktop/ui/dist/index.html の single-file bundle。
///
/// 中身:
/// - Creo UI tokens.css (mint-dark default、@chronista-club/creo-ui@0.25.0)
/// - apps/desktop/ui/src/index.css (layout)
/// - Solid bundle (IIFE、esbuild minified)
///
/// 更新フロー: `cd apps/desktop/ui && bun run build` → dist/index.html 更新 →
/// build.rs の cargo:rerun-if-changed で gfp-app が次回 rebuild される。
const MAIN_HTML: &str = include_str!("../../ui/dist/index.html");

/// Windows で baked HTML を配信する custom protocol（scheme / 初期 URL / 実際の origin）。
///
/// WebView2 の `NavigateToString`（wry の `with_html` が使う）は **2 MB 上限**で、3 MB 超の
/// `MAIN_HTML` を渡すと WebView 生成が `E_INVALIDARG` で落ちる（2026-09-05 Win11 実機）。
/// そのため Windows だけ同じ HTML を custom protocol から返す。wry は Windows で
/// `gfp://localhost/` を `http://gfp.localhost/` に書き換えるので、遷移の関所（`navigation_handler`）
/// は書き換え後の origin も入口として許可する必要がある。
#[cfg(target_os = "windows")]
const APP_SCHEME: &str = "gfp";
#[cfg(target_os = "windows")]
const APP_URL: &str = "gfp://localhost/";
#[cfg(target_os = "windows")]
const APP_ORIGIN: &str = "http://gfp.localhost";

/// WebView 初期化スクリプト — native フラグ注入 + console → tracing ブリッジ。
///
/// - `window.__GFP_NATIVE__ = true`: デスクトップ WebView 実行環境であることを示す目印。
/// - console bridge: console.log/warn/error と未捕捉エラー / Promise 拒否を
///   JSON envelope `{kind:"console", level, host, msg}` として `window.ipc` 経由で Rust 側 log に流す。
///
/// `window.ipc` は wry が別 initialization script で注入するため、実行順に依存しない
/// よう send 時に遅延参照する (起動時ガードで早期 return すると bridge が沈黙する)。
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

/// EventLoop に投げるカスタムイベント。
///
/// 認証ブローカ (tokio タスク) は WebView を直接触れない (WebView は main スレッド固定)。
/// 実行すべき JS を [`UserEvent::Eval`] で main ループへ送り返し、そこで評価する。
enum UserEvent {
    /// WebView で評価する JS (auth の resolve / `gfp:auth-changed` dispatch)。
    Eval(String),
    AppearanceWindow(appearance_window::Command),
    AppearancePanel(tao::window::WindowId, PanelCommand),
    DragWindow,
    /// フォルダ選択ダイアログを開き、選んだパスを `project_id` の data_dirs に足す
    /// （`set_case_dir`、`docs/PROJECT-LAYOUT.md` §4.2）。
    ///
    /// macOS の NSOpenPanel は **main thread 必須**なので、IPC handler（tokio task）から
    /// 直接 picker を開けない。この variant を main event loop へ送り、そこで modal に開いて、
    /// 選択パスを store へ追加する（SPEC §4.2）。キャンセルは no-op。
    PickDataDir {
        project_id: String,
    },
    /// **プロジェクト作成前**の案件フォルダ選択（`docs/PROJECT-SOURCES.md` §3.1）。
    ///
    /// PickDataDir と同じ main thread 制約だが、project_id を持たない（未作成）。結果は store に
    /// 入れず GUI へ返す — フォルダ名を名前欄の placeholder にしたいので、作成より前に戻す。
    PickCaseDir,
    DriveSettings {
        request_id: String,
        action: crate::drive_settings::Action,
    },
    /// 平面図の GPU の表示域への指示（design 42）。描画面は main thread が持つので、ここへ回す。
    PlanGpu(crate::plan_gpu::Command),
}

pub fn run() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    // dev: GFP_APP_DEV_URL (例 http://localhost:5173) で外部 URL を load。
    // 未設定なら apps/desktop/ui/dist の baked-in HTML を読み込む。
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

    // async フローを走らせる tokio runtime（run クロージャに move して恒久生存させる）。
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    // Project 軸: マシン側の app support dir（docs/PROJECT-LAYOUT.md §3.2）の骨組みを用意する。
    if let Err(e) = workspace::ensure_scaffold() {
        tracing::warn!("workspace scaffold 失敗（続行）: {e}");
    }

    // ローカル MCP（docs/LOCAL-FIRST.md L-1）: 手元の `gfp-estimate` / `gfp-plan` / `gfp-law` を stdio で注入。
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

    // メニューバー（Edit の copy/paste/select_all）。macOS の WKWebView は Cmd+V を
    // responder chain 経由で受け取るため、標準 Edit 項目が無いと WebView 内 input に
    // paste が届かない（2026-08-26 実案件で発覚）。PredefinedMenuItem は OS 標準
    // セレクタ直結なので MenuEvent の自前処理は不要 — 構築 + 登録だけで効く。
    // `_menu` は drop するとメニューが消えるため run 中は保持し続ける。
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

    // IPC handler: JSON envelope をパースして dispatch。
    let ipc_handle = runtime.handle().clone();
    let ipc_proxy = proxy.clone();
    let ipc_echoes_store = echoes_store.clone();
    let ipc_view = ViewHost::new(ipc_handle.clone(), echoes_store.clone(), proxy.clone());
    let ipc_echoes_runtime = echoes_runtime.clone();
    let ipc_mcp_auth = mcp_auth.clone();
    // 外観I/Oは受信順に処理し、保存直後の読取や再保存を追い越さない。
    let (appearance_tx, appearance_rx) = std::sync::mpsc::channel();
    let appearance_proxy = proxy.clone();
    let appearance_root = workspace::root();
    std::thread::spawn(move || {
        for command in appearance_rx {
            let detail = crate::appearance::execute(&appearance_root, command);
            let _ = appearance_proxy.send_event(UserEvent::Eval(format!(
                "window.dispatchEvent(new CustomEvent(\"gfp:appearance\",{{detail:{detail}}}));"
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
                // console.error / unhandledrejection は warn に上げて視認性を確保。
                "error" => tracing::warn!(target: "webview", "[{level}] {host} {msg}"),
                _ => tracing::info!(target: "webview", "[{level}] {host} {msg}"),
            },
            Some(IpcMessage::Open { url }) => {
                // 外部リンクはシステムブラウザへ委譲する（WebView 内遷移は復帰不能）。
                // http/https のみ許可（scheme 偽装で `file://` 等を開かせない防波堤）。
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
            Some(IpcMessage::BoxOpen {
                request_id,
                folder_id,
            }) => {
                let (runtime, store, proxy) = (
                    ipc_echoes_runtime.clone(),
                    ipc_echoes_store.clone(),
                    ipc_proxy.clone(),
                );
                ipc_handle.spawn(async move {
                    case_open::open(
                        crate::case_setup::OpenRequest {
                            request_id,
                            folder_id: Some(folder_id),
                            path: None,
                            name: None,
                            fingerprint: None,
                            convert: false,
                        },
                        &runtime,
                        &store,
                        &proxy,
                    )
                    .await;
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
                    let _ = proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent('gfp:box-items', {{detail:{payload}}}));")));
                });
            }
            Some(IpcMessage::Box { request_id }) => {
                let proxy = ipc_proxy.clone();
                ipc_handle.spawn(async move {
                    let result = crate::box_drive::Drive::configured().and_then(|drive| drive.list_items(crate::box_drive::ROOT_ID)).map(|items| items.into_iter().filter(|item| item.kind == "folder").collect::<Vec<_>>());
                    let payload = match result {
                        Ok(folders) => serde_json::json!({"request_id": request_id, "folders": folders, "root": {"id": crate::box_drive::ROOT_ID, "name": crate::box_folders::ROOT_FOLDER_NAME}}),
                        Err(error) => serde_json::json!({"request_id": request_id, "error": error}),
                    };
                    let js = format!("window.dispatchEvent(new CustomEvent('gfp:box-folders', {{detail:{payload}}}));");
                    let _ = proxy.send_event(UserEvent::Eval(js));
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
                // 会話コマンド。engine 起動 / disk read / stdin 書き込みは blocking なので
                // tokio 上で実行し、EchoesEvent は UserEvent::Eval 経由で WebView へ返す。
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
                        EchoesCommand::CreateProject {
                            name,
                            engine,
                            case_dir,
                        } => {
                            echoes_create_project(name, engine, case_dir, &runtime, &store, &proxy)
                                .await;
                        }
                        EchoesCommand::Rename { project_id, name } => {
                            echoes_rename(project_id, name, &runtime, &store, &proxy).await;
                        }
                        EchoesCommand::SetCaseDir { project_id } => {
                            // folder picker は main thread 必須（macOS NSOpenPanel）なので、
                            // ここでは開かず main event loop へ委譲する（SPEC §4.2）。
                            let _ = proxy.send_event(UserEvent::PickDataDir { project_id });
                        }
                        EchoesCommand::PickCaseDir => {
                            // picker は main thread 必須（PickDataDir と同じ理由）。
                            let _ = proxy.send_event(UserEvent::PickCaseDir);
                        }
                        EchoesCommand::Rescan { project_id } => {
                            // R2: 手動の再スキャン。結果は差分の有無を問わず gfp:sources で返る。
                            echoes_scan_sources(project_id, &store, &proxy).await;
                        }
                        EchoesCommand::UpdateSnapshot {
                            project_id,
                            snapshot_id,
                            patch,
                        } => {
                            // R3: 受領日 / 発行元 / 表示名の確定。結果は gfp:sources で返る。
                            echoes_update_snapshot(project_id, snapshot_id, patch, &store, &proxy)
                                .await;
                        }
                        EchoesCommand::SetModel { model } => {
                            echoes_set_model(model, &runtime, &store).await;
                        }
                        EchoesCommand::McpStatus | EchoesCommand::McpLogin => {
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
                            if let Some(message) = err {
                                tracing::warn!(target: "echoes", "stop_turn failed: {message}");
                                let event = EchoesEvent::Error { message };
                                let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                                    &project_id,
                                    &event,
                                )));
                            }
                            let _ = request_id;
                        }
                        EchoesCommand::McpLogout => {
                            emit_mcp_auth(&mcp_auth, &proxy, None);
                        }
                        EchoesCommand::AcceptDisclaimer => {
                            ai_settings::accept_disclaimer();
                        }
                    }
                });
            }
            None => {
                // 旧来の非 JSON メッセージ (後方互換): そのまま流す。
                tracing::info!(target: "webview", "{body}");
            }
        }
    };

    // 遷移の関所（最後の砦）。WebView 内のトップレベル遷移を **既定で全部拒否** する。
    //
    // 単一 HTML を焼き込む構成では戻る手段も履歴も無いため、一度でも外部へ遷移すると
    // 復帰不能になりアプリ強制終了しか道が無い（2026-08-28 実機で発生）。リンクは
    // Markdown.tsx が preventDefault して `{kind:"open"}` IPC 経由で system browser に
    // 委譲する設計だが、**JS 側の抑止だけでは塞ぎきれない経路がある** — 例えば
    // `<form action="https://…">` の submit は click ハンドラ（a[href] だけを見る）を
    // 素通りし、IPC も介さずに native の遷移として発火する（security review 2026-08-28）。
    // 入口（URL 検査）ではなく出口（本ハンドラ）に関所を置くことで、今後 <meta refresh> 等
    // 新しい抜け道が見つかっても同じ場所で止まる。
    let nav_dev_url = dev_url.clone();
    let navigation_handler = move |url: String| -> bool {
        // Windows の初期ロードは custom protocol（書き換え後の http://gfp.localhost）で来る。
        #[cfg(target_os = "windows")]
        let is_app_origin = url.starts_with(APP_ORIGIN) || url.starts_with(APP_URL);
        #[cfg(not(target_os = "windows"))]
        let is_app_origin = false;

        // 初期ロード（with_html は about:blank 相当）と dev モードの dev URL のみ許可。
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

    // 平面図の GPU の表示域（design 42）。頼まれたときだけ WebView を透明にし、下に敷く描画面を穴から見せる。
    // 透明にしても、画面が背景を塗っている間は見た目は変わらない。
    let plan_gpu_requested = crate::plan_gpu::requested();
    #[cfg(target_os = "macos")]
    let builder = builder.with_transparent(plan_gpu_requested);

    // single-file bundle なのでパスは見ず、どの要求にも同じ HTML を返す。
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

    // GPU の描画面を WebView の下に差し込む。使えなければ、画面は今までどおり SVG で見せる。
    #[cfg(target_os = "macos")]
    let plan_gpu_host = if plan_gpu_requested {
        use tao::platform::macos::WindowExtMacOS;
        let size = window.inner_size();
        // SAFETY: main thread。WebView を作った直後で、窓は生きている。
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

    // D4c PickFolder 用に、event loop クロージャへ move する Echoes 依存を先に clone しておく
    // （`event_loop.run` は 'static クロージャを要求するので、move する分は run より前に用意する）。
    // runtime そのものは下の `_runtime` で move 生存させるため、ここでは handle を取っておく。
    let pick_handle = runtime.handle().clone();
    let pick_proxy = proxy.clone();
    let pick_runtime = echoes_runtime.clone();
    let pick_store = echoes_store.clone();

    // Unison `"control"` チャネル（`gfp-app-control.kdl`、spec/design 46）。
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

    // runtime を move-capture してアプリ寿命の間 generation を維持する。
    let _runtime = runtime;
    let mut appearance_window: Option<EditorWindow> = None;
    let mut appearance_state: Option<serde_json::Value> = None;
    event_loop.run(move |event, event_target, control_flow| {
        // `_runtime` を move クロージャに取り込み、tokio runtime を生存させる。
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
                // 閉じた旧窓から遅れて届いた操作は、新しい窓へ混ぜない。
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
                // JS 本体は token を含み得るので中身は出さず byte 数のみ。
                // 失敗は warn に上げる (auth resolve がページに届かない主要因の 1 つ)。
                match webview.evaluate_script(&js) {
                    Ok(()) => {
                        tracing::debug!(target: "auth", "evaluate_script ok ({} bytes)", js.len())
                    }
                    Err(e) => tracing::warn!(target: "auth", "evaluate_script failed: {e}"),
                }
            }
            // folder picker を **main thread（この event loop）で** 開く。NSOpenPanel（macOS）は
            // main thread 必須なので IPC handler から直接呼べず、SetCaseDir → PickDataDir 委譲で
            // ここに来る（SPEC §4.2）。選んだパスを project の data_dirs に足す（`--add-dir` 参照）。
            Event::UserEvent(UserEvent::PickDataDir { project_id }) => {
                // `pick_folder()` は同期 modal。ダイアログが開いている間 event loop が block
                // するのは許容する — 単一 window の対話的操作であり、ユーザーが選択 / キャンセル
                // するまで他の描画更新を待たせても実害がなく、非同期版（rfd の async API）を
                // 足すより挙動が単純で確実（platform 差の少ない modal パス）だから。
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
                    // キャンセルは no-op。
                    None => tracing::info!(target: "echoes", "set_case_dir cancelled"),
                }
            }
            // 積算 MCP の Logout 確認（docs/ECHOES-MCP-AUTH.md §3.1）。rfd の同期ダイアログは
            // **作成前**の案件フォルダ選択（PROJECT-SOURCES §3.1 の 1 段目）。PickDataDir と同じ
            // main thread 制約。違いは project_id を持たないことと、store に入れず GUI へ返すこと。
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
                let _=pick_proxy.send_event(UserEvent::Eval(format!("window.dispatchEvent(new CustomEvent('gfp:drive-settings',{{detail:{detail}}}));")));
            }
            Event::UserEvent(UserEvent::PickCaseDir) => {
                match rfd::FileDialog::new().pick_folder() {
                    Some(path) => {
                        // 名前候補 = フォルダ名。人が編集する前提の placeholder であり、正規化や
                        // sanitize はしない（identity は uuid v7 なので何が来ても壊れない）。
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
            // 窓の大きさが変わったら、下に敷いた描画面も同じ大きさにする。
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
            // 表示の倍率が違うディスプレイへ移ったら、描画面の倍率も合わせる（大きさは、続いて届く Resized で合わせる）。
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

/// EchoesEvent を WebView へ配信する JS を組み立てる（app 層の IPC 契約）。
///
/// engine 語彙 [`EchoesEvent`] を `{"kind":...}` JSON へ直列化し、その外側に **どの
/// プロジェクトの会話の増分か**を運ぶ envelope `{"project_id": ..., "event": ...}` を巻いて
/// `CustomEvent("gfp:echoes-event")` の detail として dispatch する（SPEC §4.2）。
///
/// なぜ envelope か: D4b で複数 host（複数プロジェクトの会話）が同時常駐し、background host も
/// live event を流す。GUI は detail.project_id を active と照合して「本文を fold するか（active）」
/// 「busy だけ更新するか（background）」を判断する。project_id を engine 語彙 [`EchoesEvent`] に
/// 焼き込まず app 層の envelope で運ぶことで、`echoes` モジュールは WebView 非依存のまま保たれる。
fn echoes_event_to_js(project_id: &str, event: &EchoesEvent) -> String {
    let detail = serde_json::json!({ "project_id": project_id, "event": event });
    let detail = serde_json::to_string(&detail).unwrap_or_else(|_| "null".to_string());
    format!("window.dispatchEvent(new CustomEvent(\"gfp:echoes-event\",{{detail:{detail}}}));")
}

/// sidebar 用のプロジェクト一覧を WebView へ配信する JS を組み立てる（SPEC §4.2）。
///
/// `CustomEvent("gfp:echoes-sessions")` の detail =
/// `{active_project_id, projects:[{id,name,engine,model,last_active_ms}]}`。
/// projects は [`ProjectStore::list`]（last_active 降順）から起こす。**会話 id は WebView に
/// 出さない**（会話本文の SSOT は engine 側であり、GUI が握る必要はない。索引は Rust 側 store の関心事）。
///
/// 発火点: attach 完了時 / SessionInit 観測時（pump 内）/ create・remove・rename 後。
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
                // engine 種別（未記録 = claude。GUI のバッジ / picker 表示制御用）。
                "engine": row.engine,
                // Claude の replay に SessionInit が無い場合も、保存済みモデルを選択欄へ返す。
                "model": view.as_ref().and_then(|v| v.model.as_deref()),
                // 案件フォルダが読めているか（`docs/PROJECT-LAYOUT.md` §4.2）。false は削除では
                // なく「見つからない」（オフライン / 外付け未接続 / Drive のアカウント変更）。
                "available": row.available,
            })
        })
        .collect();
    let detail = serde_json::json!({
        "active_project_id": active_project_id,
        "projects": projects,
    });
    let detail = serde_json::to_string(&detail).unwrap_or_else(|_| "null".to_string());
    format!("window.dispatchEvent(new CustomEvent(\"gfp:echoes-sessions\",{{detail:{detail}}}));")
}

/// 選んだ案件フォルダを GUI へ返す（`docs/PROJECT-SOURCES.md` §3.1）。
///
/// `suggested_name` はフォルダ名そのまま。GUI は名前欄の **placeholder** として使い、人が
/// 編集できる。導出であって決定ではない（identity は uuid v7）。
fn echoes_case_dir_picked_to_js(path: &str, suggested_name: &str) -> String {
    let detail = serde_json::json!({ "path": path, "suggested_name": suggested_name });
    let detail = serde_json::to_string(&detail).unwrap_or_else(|_| "null".to_string());
    format!("window.dispatchEvent(new CustomEvent(\"gfp:case-dir-picked\",{{detail:{detail}}}));")
}

/// 資料台帳（受領スナップショット）を GUI へ配信する JS（R2、`docs/PROJECT-SOURCES.md` §2.2）。
///
/// Echoes の実行時状態（D4b: LanePool で複数 cwd の host を LRU 常駐）。
///
/// D4a は単一 host（cwd 切替で stop → 次 submit で再 spawn）だったが、D4b は直近 N 個の
/// cwd の host を [`LanePool`] に常駐させ、切替を hit=即時 / miss=resume にする。host は
/// 捨てても会話は死なない（transcript + catalog が残る）ので、pool は純粋な高速化キャッシュ。
/// resume 対象 session_id は pool miss 時に catalog から都度引く（状態として保持しない）。
struct EchoesRuntime {
    preferences: crate::echoes::preferences::Preferences,
    activity: crate::echoes::turn_tracking::TurnTracking,
    /// project_id → engine host の LRU プール（cap 超過は insert が LRU を返し呼び元が stop）。
    /// E1: スロットは [`ChatHost`]（claude / codex とも常駐 host を透過に収める）。
    pool: LanePool<ChatHost>,
    /// active なプロジェクト（store / pool のキー、GUI へ返す active_project_id）。
    active_project_id: String,
    /// project_id → セッション中の**明示モデル選択**（D5c、picker 由来）。
    ///
    /// value の意味論:
    /// - `Some(Some(alias))` = このモデルを明示選択（例 `fable`）
    /// - `Some(None)` = 明示的に **default へ戻す**選択（store の前回実測より優先させる）
    /// - key 不在 = このプロジェクトでは未選択（store の前回実測 → DEFAULT_MODEL に委ねる）
    ///
    /// store（永続）と別に in-memory で持つ理由: 明示選択は「今このアプリ稼働中の希望」で
    /// あり、`Some(None)`（= default に戻す）を store の `model: Option` では表現できない
    /// （None は「未記録 / 保持」の意味に使っているため）。永続は [`ProjectStore::set_model`]
    /// が別途担う（再起動後は store の前回実測から復元される）。
    model_overrides: HashMap<String, Option<String>>,
    /// project_id → その host を **spawn した際に実際に使ったモデル**（D5c respawn 判定用）。
    ///
    /// pool hit でも `resolve_model` の希望と食い違えば、古いモデルで走る host を捨てて
    /// resume 付きで再 spawn する必要がある。その差分検知のため「今 pool にいる host が
    /// どのモデルで起動したか」を記録する（spawn のたび更新、evict/remove しても残置で
    /// 実害なし — 次 spawn で上書きされる）。claude のみ（codex は model 切替非対応、E1）。
    spawned_models: HashMap<String, String>,
    /// 接続の変更は次の送信前にhostへ反映する。生成中の会話は停止しない。
    spawned_creo: HashMap<String, Option<String>>,
    /// project_id → セッション中の**承認モード選択**（C3、セレクタ由来）。
    ///
    /// model_overrides と違って `Option<String>` の二重意味を持たない（mode は常に具体的な
    /// 文字列で、「default に戻す」は `auto` を選ぶことと同じ）ため素の String。
    /// spawned_* に相当する差分検知も不要 — モード変更は **host 再起動を伴わず**
    /// `set_permission_mode` control_request で走っている engine に直接効く。
    permission_modes: HashMap<String, String>,
    /// project_id → Gemini (`agy`) の設定意図 `(config_id, value)`（design 44）。
    agy_config_intents: HashMap<String, Vec<(String, String)>>,
}

impl Default for EchoesRuntime {
    fn default() -> Self {
        // cap は GFP_ECHOES_POOL_CAP（未設定 default 3）。空 pool から lazy に埋まる。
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

/// 現在の会話のengineを読む（純関数）。アプリ設定は次のsubmitで会話を切り替える。
/// attach/履歴/現在の承認はstoreに記録した会話の Agent を使う（未記録 = claude）。
fn resolve_engine(view: Option<&ProjectView>) -> EngineKind {
    view.and_then(|v| v.engine.as_deref())
        .and_then(EngineKind::parse)
        .unwrap_or_default()
}

/// 使用モデルを解決する（D5c、純関数）。優先順位:
///
/// 1. **明示選択**（`override_choice`、picker 由来）— `Some(Some(alias))` はそのモデル、
///    `Some(None)` は「明示的に default へ戻す」で [`DEFAULT_MODEL`] を返す（store の
///    前回実測を**上書き**する — ユーザーが今戻したい意思が最優先）。
/// 2. **store の前回実測**（`view.model`）— 再起動後もここから復元される。
/// 3. **[`DEFAULT_MODEL`]**（Opus 5）。
///
/// `override_choice` は `runtime.model_overrides.get(project_id)` を渡す（key 不在 = `None`）。
fn resolve_model(override_choice: Option<&Option<String>>, view: Option<&ProjectView>) -> String {
    match override_choice {
        // 明示選択あり: Some(alias) はそのまま、None は「default へ戻す」明示。
        Some(choice) => choice.clone().unwrap_or_else(|| DEFAULT_MODEL.to_string()),
        // 明示選択なし: store の前回実測 → DEFAULT_MODEL。
        None => view
            .and_then(|v| v.model.clone())
            .unwrap_or_else(|| DEFAULT_MODEL.to_string()),
    }
}

/// 承認モードを解決する（C3、純関数）: セッション選択 → store の記録 → 既定 `auto`。
///
/// 未知の文字列は [`sanitize_permission_mode`] が既定へ落とす（store に手書きされた値や
/// 旧版の値をそのまま argv へ流すと CLI が起動時に落ちて会話が始まらない）。
fn resolve_permission_mode(override_choice: Option<&String>, view: Option<&ProjectView>) -> String {
    let raw = override_choice
        .cloned()
        .or_else(|| view.and_then(|v| v.permission_mode.clone()))
        .unwrap_or_else(|| DEFAULT_PERMISSION_MODE.to_string());
    sanitize_permission_mode(&raw)
}

/// engine の cwd（physical な作業ディレクトリ）を導く（`docs/PROJECT-LAYOUT.md` §4.1）。
///
/// **案件フォルダが紐付いていれば `<案件>/GFP/`**。ここを cwd にすることで
/// (1) 成果物が指示なしで正しい場所に落ち（§1.3 の実測: Agent は cwd に書く）、
/// (2) 図面原本は cwd の外なので `acceptEdits` でも承認レイヤに来る（§1.5 ①）。
///
/// 未紐付け（L2 移行前のレコード / 案件フォルダが読めない）は app support dir 側へ倒す。
/// engine を起動できないより、Library で動かして「見つからない」を UI に出す方がよい。
fn project_cwd(project_id: &str, view: Option<&ProjectView>) -> String {
    // 案件フォルダ**自体が実在する**ときだけそこを cwd にする（レビュー指摘 H）。
    // 無いのに `create_dir_all` すると、未マウントの Drive / ネットワーク配下にゴーストの
    // `<案件>/GFP/` を掘って engine がそこで走り、成果物が虚空に落ちる。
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

/// 設定候補はスナップショット、要求結果は別の ACK で配る。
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
    // 遅延した旧会話の一覧は新しい会話へ配らない。要求付きの失敗は必ず応答する。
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

/// attach: project を active に切替え、過去会話を replay する（SPEC §4、engine で分岐）。
///
/// D4b の眼目は **pool 常駐**なので、attach は host を spawn も stop もしない:
/// - pool **hit** なら [`LanePool::touch`] で直近へ昇格 + active_project_id 更新のみ（即時切替）。
/// - pool **miss** でも spawn しない（lazy 維持）— 実 engine 起動は次の [`echoes_submit`] へ委ねる。
///
/// attachは現在の会話を読む。設定の Agent との違いは次のsubmitで適用する。
///
/// replay は attach のたび実施する（[`EchoesEvent::ReplayStart`] で GUI がクリアするので冪等）。
/// replay 源は engine で分岐する（`docs/ECHOES-ENGINES.md` §1）:
/// - claude: transcript（[`replay_events`]、session_id 指定）
/// - codex: replay log（[`replay_log::load`]、project_id 指定）— transcript を持たないため
///
/// replay は disk read のみ。Codex の設定候補は別プロセスで問い合わせる（会話は生成しない）。
/// replay event も **attach 先 project_id の
/// envelope 付き**で送る（GUI が active と照合できるように）。
///
/// ロック順序: store(std Mutex) を先に式内で取得即 drop → 以降 runtime(tokio Mutex) を
/// await ロック（デッドロック回避、D4a の規律を踏襲）。
async fn echoes_attach(
    project_id: String,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    // store view から resume 材料と engine を引く（存在しない project_id は no-op で防御）。
    let Some(view) = store.lock().ok().and_then(|s| s.view(&project_id)) else {
        tracing::warn!(target: "echoes", "attach: 未知の project_id を無視: {project_id}");
        return;
    };
    let resume_sid = Some(view.session_id.clone()).filter(|s| !s.is_empty());
    let resolved_engine = resolve_engine(Some(&view));
    {
        let mut rt = runtime.lock().await;
        // pool hit なら直近へ昇格（spawn/stop しない）。miss でも何もしない（lazy 維持）。
        rt.pool.touch(&project_id);
        rt.active_project_id = project_id.clone();
    }
    tracing::info!(
        target: "echoes",
        "attach project={project_id} engine={} resume={}",
        resolved_engine.as_str(),
        resume_sid.as_deref().unwrap_or("new")
    );
    // sessions event を **replay より先に**発火する（active_project_id 同期）。
    // 順序が肝: GUI は envelope を active でフィルタするため、native 発の attach（create /
    // remove 後）では先に active を GUI へ伝えないと直後の replay が捨てられ空ペインになる。
    // GUI 発の attach（sidebar クリック）は optimistic 更新済みなので、この順序でも冪等。
    if let Ok(s) = store.lock() {
        let _ = proxy.send_event(UserEvent::Eval(echoes_sessions_to_js(&project_id, &s)));
    }
    // S2: 画面 state の復元（PANE-MECHANISM §3）。会話状態に触らないので replay の前でよい。
    let _ = proxy.send_event(UserEvent::Eval(pane_state_to_js(
        &project_id,
        view.pane.as_ref(),
    )));
    // 過去会話を replay（無ければ ReplayStart だけ = GUI は空会話にクリア）。
    // すべて attach 先 project_id の envelope で運ぶ。
    match resolved_engine {
        EngineKind::Claude => match resume_sid {
            Some(sid) => {
                for ev in replay_events(&sid) {
                    let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(&project_id, &ev)));
                }
            }
            None => {
                let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                    &project_id,
                    &EchoesEvent::ReplayStart,
                )));
            }
        },
        EngineKind::Codex | EngineKind::Agy => {
            // codex / agy は transcript を持たない → replay log が唯一の復元源（無ければ空会話）。
            let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                &project_id,
                &EchoesEvent::ReplayStart,
            )));
            for ev in replay_log::load_conversation(&project_id, view.conversation_key.as_deref())
                .unwrap_or_else(|e| {
                    vec![EchoesEvent::Error {
                        message: format!("会話履歴を読めませんでした: {e}"),
                    }]
                })
            {
                let _ = proxy.send_event(UserEvent::Eval(echoes_event_to_js(&project_id, &ev)));
            }
        }
    }
    // 承認状態を GUI へ（**replay の後**に送る — ReplayStart が会話状態をクリアするので、
    // 先に送ると打ち消される）。engine spawn は待たない: attach 直後のセレクタが
    // 「store に保存した設定」ではなく既定値を表示する嘘を防ぐ。
    {
        let rt = runtime.lock().await;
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
        ai_settings::emit_busy(&project_id, rt.activity.is_busy(&project_id), proxy);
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
    // S2: 工程の事実（手元の 3 ファイル）を即配る。スキャン完了後にもう一度配る。
    echoes_emit_facts(&project_id, store, proxy).await;
    // 資料台帳（R2）: 手元の台帳を即返し、裏で案件フォルダをスキャンする。**attach を待たせない**
    // （図面集 4 分冊で pdftotext 100 回超 = 数十秒になりうる）。スキャンは「開いたら GFP が
    // 勝手に見る」もので、ユーザーに操作を覚えさせない（PROJECT-SOURCES §2.0）。
    {
        let (store, proxy) = (store.clone(), proxy.clone());
        tokio::spawn(async move {
            echoes_scan_sources(project_id, &store, &proxy).await;
        });
    }
}

/// create_project: 新規プロジェクトを作り、そのまま attach する（SPEC §4.1）。
///
/// `projects/<uuid>/` + project.json（cad-core Project）+ echoes.json を作る。cwd は GFP 所有
/// `case_dir` があれば `<案件>/GFP/project.json` が作られ、cwd もそこになる（§4.1）。
/// 作成直後は会話が無いので attach は ReplayStart のみを流す（空ペイン）。
/// engine は不変属性としてここで確定する。
async fn echoes_create_project(
    name: String,
    engine: Option<String>,
    case_dir: Option<String>,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    // engine 文字列を語彙で検証（不明値は無視 = claude へ倒す）。
    let engine = engine.as_deref().and_then(|s| {
        if EngineKind::parse(s).is_none() {
            tracing::warn!(target: "echoes", "create_project: 未知の engine を無視: {s}");
            None
        } else {
            Some(s.to_string())
        }
    });
    let engine = match engine {
        Some(engine) => Some(engine),
        None => Some(runtime.lock().await.preferences.engine.as_str().into()),
    };
    let name = if name.trim().is_empty() {
        "無題のプロジェクト".to_string()
    } else {
        name
    };
    // 案件フォルダ（`docs/PROJECT-LAYOUT.md` §4.1）。空文字は未指定と同じ扱い。
    let case_dir = case_dir
        .filter(|s| !s.trim().is_empty())
        .map(std::path::PathBuf::from);
    let project_id = if let Some(path) = case_dir {
        let prepared = crate::box_case::Prepared {
            name: name.clone(),
            path,
            reused: false,
        };
        match store
            .lock()
            .map_err(|_| "案件情報を読めません。".to_owned())
            .and_then(|mut store| {
                prepared.register(&mut store, engine.as_deref().unwrap_or("claude"))
            }) {
            Ok(id) => id,
            Err(error) => {
                let detail = serde_json::json!({"error":error});
                let _ = proxy.send_event(UserEvent::Eval(format!(
                    "window.dispatchEvent(new CustomEvent('gfp:case-open',{{detail:{detail}}}));"
                )));
                return;
            }
        }
    } else {
        let Ok(mut store) = store.lock() else {
            return;
        };
        store.create(&name, engine.as_deref(), None)
    };
    tracing::info!(
        target: "echoes",
        "create_project: {name} → {project_id} (engine={})",
        engine.as_deref().unwrap_or("claude")
    );
    // 作成したプロジェクトへ attach（active 切替 + 空会話の ReplayStart）。
    echoes_attach(project_id, runtime, store, proxy).await;
}

/// rename: プロジェクトの表示名を変更し、一覧を再発火する（SPEC §4.1）。identity は不変。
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

/// set_case_dir: 選んだ案件フォルダを project の錨に据え、一覧を再発火する（§4.2）。
/// picker（main thread）から呼ばれる。data_dirs は claude spawn 時に `--add-dir` で渡る。
async fn echoes_set_case_dir(
    project_id: String,
    dir: std::path::PathBuf,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    // store 更新は短命 lock（std guard を await 越しに持たない）。
    if let Ok(mut s) = store.lock() {
        s.set_case_dir(&project_id, dir);
    }
    // 走っている engine は古い cwd と古い PathPolicy を持ったまま（レビュー指摘 I）。
    // model 切替と同じく pool から落とし、次 submit で新しい cwd / policy で spawn させる。
    let active = {
        let mut rt = runtime.lock().await;
        if let Some(mut host) = rt.pool.remove(&project_id) {
            tracing::info!(target: "echoes", "set_case_dir: 旧 cwd の engine を撤収 project={project_id}");
            host.stop().await;
        }
        rt.spawned_models.remove(&project_id);
        rt.active_project_id.clone()
    };
    if let Ok(s) = store.lock() {
        let _ = proxy.send_event(UserEvent::Eval(echoes_sessions_to_js(&active, &s)));
    }
    // 付け替えた先の資料台帳を作る / 読み直す（R2）。attach と同じく待たせない。
    {
        let (store, proxy) = (store.clone(), proxy.clone());
        tokio::spawn(async move {
            echoes_scan_sources(project_id, &store, &proxy).await;
        });
    }
}

/// list: 現在の active_cwd と catalog から sessions event を発火する（spec §2.1 / §5）。
///
/// engine には一切触れない — sidebar の初期描画 / 明示リフレッシュ用に、GUI が持つべき
/// 一覧を Rust 側の SSOT（catalog）から起こして返すだけ。
///
/// ロック順序: runtime(tokio Mutex) を await ロックして active_cwd を clone → guard を
/// **式内で drop**（`.lock().await.active_cwd.clone()`）→ 以降 catalog(std Mutex) を短命 lock。
/// std guard を await 越しに持たない規律を守るため、catalog lock は runtime guard を落とした後に取る。
async fn echoes_list(
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let active = runtime.lock().await.active_project_id.clone();
    if let Ok(s) = store.lock() {
        let _ = proxy.send_event(UserEvent::Eval(echoes_sessions_to_js(&active, &s)));
    }
}

/// remove: プロジェクトを pool + store から削除する（SPEC §4.1 / §4.2）。
///
/// - pool に常駐 host があれば [`LanePool::remove`] で取り出し `stop().await` で engine を撤収する。
/// - store から [`ProjectStore::remove`] で `projects/<uuid>/` ごと消す（会話も派生物も含めて
///   丸ごと。cwd を identity から降ろしたので「索引だけ落として実体を残す」曖昧さが無い）。
/// - sessions event を発火して sidebar を追随させる。
///
/// **active_project_id は触らない**（意図的）。削除された project が active だったとしても、native は
/// 「削除だけ」を担い、後続でどこへ attach するかは **GUI が判断**して attach を送ってくる（SPEC §4.2
/// の責務分離）。ここで active を書き換えると GUI の遷移判断と二重に触って競合するため据え置く。
///
/// ロック順序: runtime(tokio Mutex) を await ロック中に pool.remove → stop().await（host は取り出して
/// あるので guard 保持のまま await して良い）→ guard を落としてから store(std Mutex) を短命 lock。
async fn echoes_remove(
    project_id: String,
    runtime: &Arc<tokio::sync::Mutex<EchoesRuntime>>,
    store: &Arc<std::sync::Mutex<ProjectStore>>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    tracing::info!(target: "echoes", "remove project={project_id}");
    // pool 常駐 host を撤収（あれば）。active は据え置き（後続 attach は GUI が送る）。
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
    // replay log は store.remove が dir ごと消すので個別 clear は不要。
    // 削除された project が active だった場合、sessions event の active は **空文字**で送る
    // （= 「native は関知しない、GUI の遷移判断を維持せよ」の意）。削除済み id を active と名乗ると、
    // GUI の optimistic 遷移（remove と attach{next} は並行 tokio task で順序不定）と交錯したとき、
    // GUI が削除済み project へ巻き戻る race になる（SPEC §4.2 注記）。
    let announce_active = if active == project_id { "" } else { &active };
    if let Ok(mut s) = store.lock() {
        s.remove(&project_id);
        let _ = proxy.send_event(UserEvent::Eval(echoes_sessions_to_js(announce_active, &s)));
    }
}

/// Unison `"control"` チャネル（`gfp-app-control.kdl`、design 46）のリクエスト処理。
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

            // 既に同じ case_dir が登録されていれば再利用する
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
            let _ = proxy.send_event(UserEvent::Eval(pane_state_to_js(
                &project_id,
                Some(&next_pane),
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
            // WebView のチャットログにユーザー発言バブルを即時描画し、実行中表示を点灯する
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

/// set_model: active project の使用モデルを変更する（D5c）。
///
/// **host は止めない** — セッション中いつでも変更でき、適用は**次メッセージから**という
/// 要件のため、実行中ターンの host には触れない。差し替え（respawn）は次の
/// [`echoes_submit`] が [`resolve_model`] の希望と host の spawn 時モデルを突き合わせて行う。
///
/// ここでは 2 つだけ行う:
/// 1. runtime の [`EchoesRuntime::model_overrides`] を更新（`model` をそのまま value に置く。
///    `Some(alias)` = 明示選択、`None` = 明示的に default へ戻す — どちらも「明示」なので
///    key を立てる）。
/// 2. store へ永続（[`ProjectStore::set_model`]、短命 lock）— 再起動後に復元されるように。
///    `Some(alias)` はその model を記録、`None`（default へ戻す）は store も `None` に戻す
///    （= 「未記録」→ 次回起動時に [`resolve_model`] が DEFAULT_MODEL へ解決 = 意図と一致）。
///
/// ロック順序: runtime(tokio Mutex) を await ロックして overrides を更新 → active を
/// clone → guard を **式内で drop** → store(std Mutex) を短命 lock（std guard を await 越しに
/// 持たない規律）。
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
    // 明示選択を runtime に記録し、active を取り出す（guard は式内で drop）。
    let active = {
        let mut rt = runtime.lock().await;
        let id = rt.active_project_id.clone();
        if id.is_empty() {
            // attach 前の set_model（通常起きない）。active が無いと適用先が定まらないので no-op。
            tracing::warn!(target: "echoes", "set_model: active_project_id 未確定のため no-op");
            return;
        }
        // model 切替は claude のみ（codex は非対応 — GUI は picker を隠すが防御も置く）。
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
    // store へ永続（Some のときだけ書く。None = default 回帰は store を None に戻して
    // 次回起動時 DEFAULT_MODEL 解決に委ねる）。
    if let Ok(mut s) = store.lock() {
        s.set_model(&active, model);
    }
}

/// 承認カードの判断を engine へ返す（C3）。
///
/// engine は応答が届くまで当該 tool を実行せず turn を止めている（実測 2026-08-28）ので、
/// この経路が届かないと会話が無言で固まる。届け先が無い（host 撤収済み / 未 spawn）場合は
/// engine 側の要求も既に消えているため no-op でよい。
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

/// 承認モードを変更する（C3）。**実行中の engine に即反映**し、プロジェクトへ永続する。
///
/// model 切替（[`echoes_set_model`]）が「次メッセージから / host 差し替え」なのに対し、
/// 承認モードは `set_permission_mode` control_request で走っている会話にそのまま効く
/// （プロセス再起動不要。2.1.250 実測）。host 未 spawn のときは runtime + store に置くだけで、
/// 次の spawn が `--permission-mode` として拾う。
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
    // 承認 control protocol は claude のみ（codex は approval 機構が別系、E1）。
    // GUI はセレクタを隠すが、防御もここに置く（store lock は await 前に手放す）。
    let view = store.lock().ok().and_then(|s| s.view(&project_id));
    if !resolve_engine(view.as_ref()).permission_switchable() {
        tracing::warn!(target: "echoes", "set_permission_mode: この engine は非対応のため no-op");
        return;
    }
    rt.permission_modes.insert(project_id.clone(), mode.clone());
    // 走っている host に即反映（無ければ次 spawn が拾う）。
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

/// Codex の会話に保存した選択と、起動中の host が適用済みの権限を分けて通知する。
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

/// attach 直後に保存済みの権限を通知する。Claude は host 起動時の値で更新し、
/// Codex は次の turn/start が受理された時点で適用済み状態を更新する。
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

/// Gemini (`agy`) の設定面（`AcpConfigView`）を WebView へ配信する（design 44）。
///
/// host が常駐していて実測の `configOptions` を持っていればそれを使い、未起動（初回送信前）
/// または初期化中なら既定の設定面（`agy_host::default_config_view`）に意図を重ねて返す。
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
    let detail = serde_json::to_string(&detail).unwrap_or_else(|_| "null".to_string());
    let js =
        format!("window.dispatchEvent(new CustomEvent(\"gfp:agy-config\",{{detail:{detail}}}));");
    let _ = proxy.send_event(UserEvent::Eval(js));
}

/// Gemini (`agy`) の設定項目 1 軸を切り替える（design 44）。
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

/// 積算 MCP の credential 状態を WebView へ配信する JS（`docs/ECHOES-MCP-AUTH.md` §3.2）。
///
/// `CustomEvent("gfp:echoes-mcp-auth")` の detail = `{credentialed, name, error}`。
/// credentialed は「Keychain にキーがあるか」（VP の credentialed/anonymous 相当）で、生きた接続の
/// 状態は別途 `SessionInit.mcp_servers` が運ぶ（GUI はこの 2 つを別々に描く）。
fn echoes_mcp_auth_to_js(
    credentialed: bool,
    name: Option<&str>,
    error: Option<&str>,
    mode: McpMode,
    local_binary: Option<&str>,
    local_version: Option<&str>,
    local_plan_binary: Option<&str>,
) -> String {
    let detail = serde_json::json!({
        "credentialed": credentialed,
        "name": name,
        "error": error,
        // local-first（docs/LOCAL-FIRST.md）: GUI は mode=local なら Login/Logout を出さず、
        // local_binary の有無で「ローカル / 見つからない」を描く。版が gfp-app と違えば警告。
        "mode": mode.as_str(),
        "local_binary": local_binary,
        "local_version": local_version,
        "local_version_ok": mcp_local::version_ok(local_version),
        // design 16: 図面 MCP（gfp-plan）が隣に見つかったか。null = 見つからない（積算だけ注入）。
        "local_plan_binary": local_plan_binary,
    });
    let detail = serde_json::to_string(&detail).unwrap_or_else(|_| "null".to_string());
    format!("window.dispatchEvent(new CustomEvent(\"gfp:echoes-mcp-auth\",{{detail:{detail}}}));")
}

/// 現在のローカル MCP 解決状態を更新して GUI へ送る。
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
        false,
        None,
        error,
        mcp_auth.mode(),
        local_bin.as_deref(),
        local_version.as_deref(),
        local_plan_bin.as_deref(),
    )));
}

/// submit: プロンプトを active project の engine に投入する（SPEC §4、D5c モデル差し替え込み）。
///
/// - active project が未確定（attach 未経由）なら no-op。
/// - **希望モデルを解決**（[`resolve_model`]: 明示選択 → store 前回実測 → [`DEFAULT_MODEL`]）。
/// - pool **hit** かつ host の spawn 時モデル（[`EchoesRuntime::spawned_models`]）が希望と**一致**
///   なら [`LanePool::touch`] で直近へ昇格して submit（既存 host を再利用）。
/// - pool **hit** だが**モデル不一致**（D5c: picker で変更した）なら、古い host を
///   [`LanePool::remove`] + `stop().await` で撤収し、下の spawn へ**フォールスルー**する。
///   会話文脈は store の session_id を `--resume` で渡すことで保持される（本文は消えない）。
/// - pool **miss** なら store の sid で resume 付き lazy spawn → pump 起動 → [`LanePool::insert`]。
///   insert が LRU evictee `Some((id_e, host_e))` を返したら、その host を `stop().await` する
///   （pool 常駐上限を超えた最古の project の engine プロセスを撤収）。
///
/// spawn 時は希望モデルを `EchoesHostConfig.model = Some(resolved)` で渡し、data_dirs を
/// `--add-dir` に載せ、[`EchoesRuntime::spawned_models`] を更新する（差分検知の土台）。
///
/// pump は **spawn 時に project_id を clone で焼き込み**、全 event を当該 project の envelope で
/// 送出する（background host の live event も GUI に届き、GUI が active と照合してフィルタする）。
/// `SessionInit` 観測時は sessions event を発火し、実測 model を store へ永続する
/// （[`ProjectStore::set_model`] — 再起動後に前回使用モデルが復元される）。
///
/// ロック順序: runtime(tokio Mutex) を await ロック中に store(std Mutex) を触るのは短命に留め、
/// evictee / respawn の stop は await するが store lock は保持しない（pump 内でも都度短命 lock）。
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
    // attach 未経由で submit された場合の防御。active project が無ければ投入先が無いので no-op。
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
        // 実行中のhostを設定変更で止めない。UIのbusyが古くてもnativeが拒否する。
        ai_settings::emit_busy(&project_id, true, proxy);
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

    // engine と希望モデルを解決する。store は短命 lock で view を clone してから resolve
    // （std guard を await 越しに持たない）。model は claude のみ意味を持つ。
    let view = store.lock().ok().and_then(|s| s.view(&project_id));
    let engine = resolve_engine(view.as_ref());
    if engine == EngineKind::Codex
        && let Some(view) = &view
    {
        emit_codex_permission_state(&project_id, view, &rt, proxy, None);
    }
    let resolved_model = resolve_model(rt.model_overrides.get(&project_id), view.as_ref());

    // 両方の Agent へ同じ案件別MCPを渡す。フォルダ作成より前に未マウントを判定する。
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
    // spawn 前に実在を保証する（作成直後は project.json 書き出しで既にできているが、
    // 案件フォルダを外して付け直した場合など GFP/ だけ無い状態がありうる）。
    if let Err(e) = std::fs::create_dir_all(&cwd) {
        tracing::warn!(target: "echoes", "cwd の作成に失敗（続行）: {cwd} — {e}");
    }

    // pool hit だが engine 不一致（防御: 通常の UI 経路では起きない）なら撤収して差し替え。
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
    // pool hit だがモデル不一致なら、古い host を撤収して spawn へフォールスルーさせる（D5c、
    // claude のみ — codex は model 切替非対応）。会話文脈は下の spawn が store の
    // session_id を resume で渡すことで保持される。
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
    // pool hit（engine / モデル一致）: 既存 host を直近へ昇格して再利用（spawn しない）。
    if !needs_spawn {
        rt.pool.touch(&project_id);
    } else {
        // spawn（miss or 差し替え）: resume 対象 session_id は上の view 由来
        // （self-heal 後の空文字は None 扱い）、engine ごとの host を lazy spawn。
        // **`--add-dir` は渡さない**（`docs/PROJECT-LAYOUT.md` §1.5 ② の実測）。
        // 渡すと案件フォルダ全体が cwd と同じ扱いになり、`acceptEdits` で図面原本の Edit すら
        // 承認レイヤに来なくなる。図面は関所（`can_use_tool`）を通して読ませる（§4.5）。
        let resume_sid = view
            .as_ref()
            .map(|v| v.session_id.clone())
            .filter(|s| !s.is_empty());
        // パスポリシー（§4.5）: 案件フォルダが紐付いていれば、その配下の Read を自動 allow /
        // Write を自動 deny する。未紐付けなら何も判断しない（全部カード）。
        let policy = view
            .as_ref()
            .and_then(|v| v.case_dir.as_deref())
            .map(crate::echoes::policy::PathPolicy::for_case)
            .unwrap_or_default();
        let spawned = match engine {
            EngineKind::Claude => {
                let cfg = EchoesHostConfig {
                    cwd: cwd.clone(),
                    project: project_id.clone(), // recorder が project_id キーで記録する
                    lane: "chat".to_string(),
                    resume_session_id: resume_sid,
                    model: Some(resolved_model.clone()),
                    claude_cli_path: None,
                    policy: policy.clone(),
                    // 共通積算ルール（§4.3、L2d）。無ければ渡さない（CLI が起動時に落ちるため）。
                    system_prompt_file: Some(workspace::rules_file()).filter(|p| p.is_file()),
                    // 承認モード（C3）: セッション選択 → store → 既定 `auto`。
                    permission_mode: resolve_permission_mode(
                        rt.permission_modes.get(&project_id),
                        view.as_ref(),
                    ),
                    // 積算 MCP（docs/LOCAL-FIRST.md）: 手元の stdio を注入。案件フォルダが実在すれば
                    // 積算セッションはその `GFP/estimate/` に置く（L-2）。未紐付けは app support 側。
                    // 紐付け済みで見つからない（未マウント）ときは**注入しない** — 黙って app support に
                    // 書くとセッションが 2 つのファイルに分裂し、Drive が戻った後に UI から消える。
                    mcp: project_mcp.clone(),
                    recorder: Arc::new(StoreRecorder::bound(store.clone(), &project_id)),
                };
                // この host がどのモデルで起動したかを記録（次回 submit の差分検知に使う）。
                rt.spawned_models
                    .insert(project_id.clone(), resolved_model.clone());
                EchoesAgentHost::spawn(cfg).map(|h| ChatHost::Claude(Box::new(h)))
            }
            EngineKind::Codex => {
                // 会話切替は上のswitch_engineで確定済み。別の Agent の会話IDは渡さない。
                // 最初の送信で app-server を起動する。初期化失敗は host の Error で通知。
                (|| -> anyhow::Result<ChatHost> {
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
                })()
            }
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
                // rx / pump は insert（host を pool へ move）前に張る（subscribe は &self）。
                // pump に project_id と store を渡し、event は project envelope、SessionInit で sessions event。
                let generation = rt.activity.replace_host(&project_id);
                let log_key = view.as_ref().and_then(|v| v.conversation_key.clone());
                let mut rx = host.subscribe();
                let pump_proxy = proxy.clone();
                let pump_project = project_id.clone();
                let pump_store = store.clone();
                let pump_runtime = runtime.clone();
                // E1: codex / agy は transcript を持たないため、配信 event を replay log へ tap する
                // （claude は transcript が SSOT なので書かない — 二重化しない）。
                let tap_replay = matches!(engine, EngineKind::Codex | EngineKind::Agy);
                tokio::spawn(async move {
                    // S3: 実行中の積算 MCP の変更系 tool（tool_use_id）。結果が返ったら明細を配り直す。
                    let mut estimate_mutations = std::collections::HashSet::<String>::new();
                    loop {
                        match rx.recv().await {
                            Ok(ev) => {
                                if !pump_runtime
                                    .lock()
                                    .await
                                    .activity
                                    .is_current(&pump_project, generation)
                                {
                                    continue;
                                }
                                // S3: 積算 MCP が セッション / 納品台帳を変えた（= local-first の
                                // SessionChanged）。tool の結果が返った時点で `sessions.json` は書き終わって
                                // いるので、ここで事実を読み直せば turn の途中でも明細が動く（発光更新）。
                                // 失敗した tool は何も変えていないので読み直さない。
                                // design 16: 図面 MCP の変更系 tool も同じ仕掛けで図面の事実を配り直す。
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
                                    let (p, s, x) = (
                                        pump_project.clone(),
                                        pump_store.clone(),
                                        pump_proxy.clone(),
                                    );
                                    tokio::spawn(async move {
                                        echoes_emit_facts(&p, &s, &x).await;
                                    });
                                }
                                // replay log tap（E1）: Error は書かない（一時状態で会話内容では
                                // ない — 再 attach で蘇ると紛らわしい）。TurnCompleted 境界で
                                // 上限制御（サイズ制御コストを turn 頻度に抑える）。
                                // 本文は delta も残す。停止で completed が来なくても途中の本文を復元し、
                                // completed が来た item は replay 時に全文で置き換える。
                                if tap_replay && replay_log::should_record(&ev) {
                                    if let Err(e) = replay_log::append_conversation(
                                        &pump_project,
                                        log_key.as_deref(),
                                        &ev,
                                    ) {
                                        tracing::warn!(target: "echoes", "replay log 記録失敗: {e}");
                                    }
                                    if matches!(ev, EchoesEvent::TurnCompleted { .. })
                                        && let Err(e) = replay_log::truncate_conversation(
                                            &pump_project,
                                            log_key.as_deref(),
                                        )
                                    {
                                        tracing::warn!(target: "echoes", "replay log truncate 失敗: {e}");
                                    }
                                }
                                // S2: turn 完了で工程の事実を配り直す（積算士がセッションを作った /
                                // 納品した可能性がある。手元の 3 ファイルを読むだけなので毎 turn で安い）
                                if matches!(ev, EchoesEvent::TurnCompleted { .. }) {
                                    // 結果が返らなかった変更系 tool の id（turn 中断等）は turn 境界で捨てる
                                    estimate_mutations.clear();
                                    let (p, s, x) = (
                                        pump_project.clone(),
                                        pump_store.clone(),
                                        pump_proxy.clone(),
                                    );
                                    tokio::spawn(async move {
                                        echoes_emit_facts(&p, &s, &x).await;
                                    });
                                }
                                // SessionInit で store が更新された（recorder が record 済み）ので
                                // sidebar を追随させる。active は **runtime の現在値**を名乗る —
                                // pump_project（この host の project）を使うと、「A で submit → 即 B へ
                                // 切替 → A の SessionInit が遅延到着」の順序で GUI の active が A に
                                // 巻き戻る（GUI は sessions event の active を無条件採用するため）。
                                // D5c: 実測 model（SessionInit.model）を store へ永続する（recorder の
                                // record とは別経路 — 再起動後に前回使用モデルが復元されるようにする
                                // ための実測記録）。set_model は pump_project に対して行う。
                                // ロック順序: runtime を await lock → guard を式内で drop →
                                // store を短命 lock（std guard を await 越しに持たない規律を維持）。
                                if let EchoesEvent::SessionInit { model, .. } = &ev {
                                    let measured = model.clone();
                                    let current = pump_runtime.lock().await;
                                    if !current.activity.is_current(&pump_project, generation) {
                                        continue;
                                    }
                                    if engine == EngineKind::Agy {
                                        emit_agy_config(
                                            &pump_project,
                                            None,
                                            None,
                                            &current,
                                            &pump_proxy,
                                        );
                                    }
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
                                let mut current = pump_runtime.lock().await;
                                if !current.activity.is_current(&pump_project, generation) {
                                    continue;
                                }
                                if matches!(&ev, EchoesEvent::CodexQueue {queue:Some(queue),request_id:None,..} if queue.turn_id.is_some())
                                    && current.activity.begin(&pump_project)
                                {
                                    ai_settings::emit_busy(&pump_project, true, &pump_proxy);
                                }
                                if matches!(
                                    ev,
                                    EchoesEvent::TurnCompleted { .. } | EchoesEvent::Error { .. }
                                ) {
                                    current.activity.finish(&pump_project, generation);
                                }
                                let _ = pump_proxy.send_event(UserEvent::Eval(echoes_event_to_js(
                                    &pump_project,
                                    &ev,
                                )));
                            }
                            // 購読が遅れてこぼした分はスキップして継続。
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                            // engine 終了で tx が閉じたら pump 終了。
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
                // pool へ登録。cap 超過なら LRU evictee が返るので stop で撤収する。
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

    // Validate a saved selection against the current catalogue before each native turn.
    // The displayed config default is explicit even when resuming an older thread.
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

    // submit（claude = stdin 直列化 / codex = turn spawn or queue）。
    // hit / 新 spawn いずれも active project の host が pool にいる。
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
                // E1: codex / agy は user 発話も replay log に記録する（transcript を持たない
                // engine の復元源 — live 経路では GUI が optimistic に user bubble を
                // 描くため配信 event に UserMessage が無く、ここが唯一の書き手）。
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
    // memory: 設計記録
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

    /// test 用の ProjectView（engine / model 指定、他はダミー）。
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

    /// 承認モード付きの ProjectView（C3 テスト用）。
    fn view_with_permission(mode: Option<&str>) -> ProjectView {
        ProjectView {
            permission_mode: mode.map(String::from),
            ..view_with(None, None)
        }
    }

    /// 承認モードは「セッション選択 → store の記録 → 既定 auto」の順で解決される（C3）。
    #[test]
    fn resolve_permission_mode_prefers_session_choice() {
        // 何も無ければ既定。bypassPermissions を既定にしないことが配布可能性の起点。
        assert_eq!(resolve_permission_mode(None, None), DEFAULT_PERMISSION_MODE);

        // store の記録を拾う（プロジェクト単位の性質として永続する）。
        let stored = view_with_permission(Some("manual"));
        assert_eq!(resolve_permission_mode(None, Some(&stored)), "manual");

        // セッション選択は store より強い（今このアプリ稼働中の希望）。
        let choice = "acceptEdits".to_string();
        assert_eq!(
            resolve_permission_mode(Some(&choice), Some(&stored)),
            "acceptEdits"
        );

        // 壊れた値（手書き / 旧版の残骸）は既定へ落ちる — そのまま argv に流すと
        // CLI が起動時に落ちて会話が始まらない。
        let broken = view_with_permission(Some("YOLO"));
        assert_eq!(
            resolve_permission_mode(None, Some(&broken)),
            DEFAULT_PERMISSION_MODE
        );
    }

    /// 積算 MCP の credential 状態 event（docs/ECHOES-MCP-AUTH.md §3.2）: detail は
    /// `{credentialed, name, error}` を運び、`gfp:echoes-mcp-auth` として dispatch される。
    #[test]
    fn mcp_auth_js_carries_credentialed_name_error() {
        let js = echoes_mcp_auth_to_js(
            true,
            Some("GFP Desktop"),
            None,
            McpMode::Live,
            None,
            None,
            None,
        );
        assert!(js.starts_with("window.dispatchEvent(new CustomEvent(\"gfp:echoes-mcp-auth\","));
        let detail: serde_json::Value = serde_json::from_str(
            js.trim_start_matches(
                "window.dispatchEvent(new CustomEvent(\"gfp:echoes-mcp-auth\",{detail:",
            )
            .trim_end_matches("}));"),
        )
        .unwrap();
        assert_eq!(detail["credentialed"], true);
        assert_eq!(detail["name"], "GFP Desktop");
        assert!(detail["error"].is_null());
        let js = echoes_mcp_auth_to_js(false, None, Some("x"), McpMode::Live, None, None, None);
        assert!(js.contains("\"credentialed\":false"));
        assert!(js.contains("\"error\":\"x\""));
        assert!(js.contains("\"mode\":\"live\""));

        // local-first（docs/LOCAL-FIRST.md）: mode と解決したバイナリを運ぶ（GUI が Login を隠す材料）。
        let js = echoes_mcp_auth_to_js(
            false,
            None,
            None,
            McpMode::Local,
            Some("/app/gfp-estimate"),
            Some(mcp_local::APP_VERSION),
            None,
        );
        assert!(js.contains("\"mode\":\"local\""));
        assert!(js.contains("\"local_binary\":\"/app/gfp-estimate\""));
        assert!(js.contains("\"local_version_ok\":true"));
        assert!(
            js.contains("\"local_plan_binary\":null"),
            "図面 MCP が無ければ null"
        );
        let js = echoes_mcp_auth_to_js(
            false,
            None,
            None,
            McpMode::Local,
            Some("/app/gfp-estimate"),
            Some(mcp_local::APP_VERSION),
            Some("/app/gfp-plan"),
        );
        assert!(js.contains("\"local_plan_binary\":\"/app/gfp-plan\""));
        let js = echoes_mcp_auth_to_js(
            false,
            None,
            None,
            McpMode::Local,
            Some("/b"),
            Some("0.0.1"),
            None,
        );
        assert!(
            js.contains("\"local_version_ok\":false"),
            "版違いは GUI に警告材料を渡す"
        );
        let js = echoes_mcp_auth_to_js(false, None, None, McpMode::Local, None, None, None);
        assert!(js.contains("\"local_binary\":null"), "見つからない = null");
        assert!(js.contains("\"local_version_ok\":null"), "不明は判定しない");
    }

    /// engine は store の記録だけを見る（view 不在 / 未記録 = claude）。
    #[test]
    fn resolve_engine_reads_store_only() {
        assert_eq!(resolve_engine(None), EngineKind::Claude);
        assert_eq!(
            resolve_engine(Some(&view_with(Some("codex"), None))),
            EngineKind::Codex
        );
    }

    /// engine 未記録 / 未知値は claude に倒す（前方互換の防御）。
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

    /// D5c: 明示選択も store 実測も無ければ DEFAULT_MODEL（opus）に解決する。
    #[test]
    fn resolve_model_falls_back_to_default() {
        assert_eq!(resolve_model(None, None), DEFAULT_MODEL);
        // store に model が無い view でも default。
        assert_eq!(
            resolve_model(None, Some(&view_with(None, None))),
            DEFAULT_MODEL
        );
    }

    /// D5c: 明示選択が無ければ store の前回実測 model を使う（再起動後の復元経路）。
    #[test]
    fn resolve_model_uses_store_measured_when_no_override() {
        assert_eq!(
            resolve_model(None, Some(&view_with(None, Some("sonnet")))),
            "sonnet"
        );
    }

    /// D5c: 明示選択（Some）は store 実測より優先される。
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

    /// D5c: 「明示的に default へ戻す」選択（Some(None)）は store 実測を上書きして
    /// DEFAULT_MODEL に解決する（ユーザーが今戻したい意思が最優先）。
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

    /// DEFAULT_MODEL は opus alias（version 番号を焼き込まず最新 opus に追従する契約）。
    #[test]
    fn default_model_is_opus_alias() {
        assert_eq!(DEFAULT_MODEL, "opus");
    }
}

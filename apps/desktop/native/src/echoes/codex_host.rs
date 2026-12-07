//! 1 会話 = 1 app-server。JSONL の読み書きと未回答要求を actor 内で直列化する。
use super::codex_permissions::CodexPermission;
use super::{
    codex_interactions::{Interactions, Request, Response},
    codex_rpc_translate::RpcTranslator,
    event::EchoesEvent,
    host::SessionRecorder,
};
use agent_chat_protocol::{codex_settings::CodexSelection, event::CodexConfigView};
use serde_json::{Value, json};
#[cfg(test)]
use std::path::Path;
#[cfg(test)]
use std::process::Stdio;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{ChildStdin, ChildStdout},
    sync::{broadcast, mpsc, oneshot},
};

/// [`CodexAgentHost`] の起動設定。
#[derive(Debug, Clone)]
pub struct CodexHostConfig {
    /// app-server の作業ディレクトリ（会話の workspace 紐付けに効く）。
    pub cwd: String,
    /// session 記録キー（GFP では cwd を入れる — [`super::catalog::CatalogRecorder`] 契約）。
    pub project: String,
    /// session 記録キー（lane label）。
    pub lane: String,
    /// 再開する thread id（指名 resume）。catalog から解決した値。
    pub session_id: Option<String>,
    /// record-from-init の記録 seam（thread id を catalog へ）。
    pub recorder: Arc<dyn SessionRecorder>,
}

#[derive(Debug, Default)]
pub struct CodexEngine {
    overrides: Vec<String>,
    #[cfg(test)]
    executable: Option<std::path::PathBuf>,
}
impl CodexEngine {
    pub fn with_context(mcp: &super::mcp_auth::McpInject, rules: &str) -> anyhow::Result<Self> {
        Ok(Self {
            overrides: super::codex_launch::config_overrides(mcp, rules)?,
            #[cfg(test)]
            executable: None,
        })
    }
    fn command(&self) -> tokio::process::Command {
        #[cfg(test)]
        if let Some(path) = &self.executable {
            return agent_chat_host::codex_process::command(path.as_os_str(), &self.overrides);
        }
        // 生成は vendor（agent-chat）側なので、受け取ってから窓を出さないフラグを立てる。
        let mut cmd = agent_chat_host::codex_process::command(
            std::ffi::OsStr::new(&resolve_cli_path()),
            &self.overrides,
        );
        crate::proc::hide_console(&mut cmd);
        cmd
    }
}

type Reply = oneshot::Sender<Result<(), String>>;
enum Command {
    Submit(Value, CodexPermission, Option<CodexSelection>, Reply),
    Control(String, Value, CodexPermission, Reply),
    Interrupt(String, String, Reply),
    Respond(String, Response, Reply),
}
struct Shared {
    requests: Mutex<Vec<Request>>,
    effective: Mutex<Option<CodexPermission>>,
    queue: Mutex<agent_chat_protocol::event::CodexQueueView>,
    dead: AtomicBool,
    events: broadcast::Sender<EchoesEvent>,
}
impl Shared {
    fn emit(&self, event: EchoesEvent) {
        let _ = self.events.send(event);
    }
    fn disconnected(&self) {
        let mut queue = self.queue.lock().unwrap();
        queue.ready = false;
        queue.turn_id = None;
        self.emit(EchoesEvent::CodexQueue {
            queue: Some(queue.clone()),
            request_id: None,
            error: None,
        });
    }
    fn snapshot(&self, requests: Vec<Request>) {
        *self.requests.lock().unwrap() = requests.clone();
        self.emit(EchoesEvent::CodexRequests { requests });
    }
    fn applied(&self, mode: CodexPermission) {
        *self.effective.lock().unwrap() = Some(mode);
        self.emit(EchoesEvent::CodexPermissionApplied { mode });
    }
}
/// A command-only handle. Cloning it never transfers process ownership.
#[derive(Clone)]
pub struct CodexController {
    commands: mpsc::Sender<Command>,
    shared: Arc<Shared>,
}
impl CodexController {
    pub async fn control(
        &self,
        thread: &str,
        action: Value,
        mode: CodexPermission,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.shared.dead.load(Ordering::SeqCst),
            "Codex host は終了しています"
        );
        let (tx, rx) = oneshot::channel();
        let command = if action["kind"] == "interrupt" {
            let turn = agent_chat_host::codex_input::field(&action, "turn_id")
                .map_err(anyhow::Error::msg)?;
            Command::Interrupt(thread.into(), turn.into(), tx)
        } else {
            Command::Control(thread.into(), action, mode, tx)
        };
        self.commands
            .send(command)
            .await
            .map_err(|_| anyhow::anyhow!("Codex host は終了しています"))?;
        rx.await
            .map_err(|_| anyhow::anyhow!("Codex への送信結果を確認できません"))?
            .map_err(anyhow::Error::msg)
    }
}

pub struct CodexAgentHost {
    commands: mpsc::Sender<Command>,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}
impl CodexAgentHost {
    pub fn spawn_with_engine(config: CodexHostConfig, engine: CodexEngine) -> Self {
        let (events, _) = broadcast::channel(512);
        let (commands, rx) = mpsc::channel(16);
        let shared = Arc::new(Shared {
            requests: Mutex::new(Vec::new()),
            effective: Mutex::new(None),
            queue: Mutex::new(Default::default()),
            dead: AtomicBool::new(false),
            events,
        });
        let state = shared.clone();
        let task = tokio::spawn(async move {
            if let Err(e) = run(config, engine, rx, &state).await {
                state.snapshot(Vec::new());
                state.emit(EchoesEvent::McpStatus {
                    server: "gfp-estimate".into(),
                    status: "disconnected".into(),
                });
                state.emit(EchoesEvent::Error {
                    message: format!(
                        "Codex との接続が終了しました: {e}。再送すると同じ会話を再開します。"
                    ),
                });
            }
            state.dead.store(true, Ordering::SeqCst);
            state.disconnected();
        });
        Self {
            commands,
            shared,
            task,
        }
    }
    pub fn subscribe(&self) -> broadcast::Receiver<EchoesEvent> {
        self.shared.events.subscribe()
    }
    pub fn is_alive(&self) -> bool {
        !self.shared.dead.load(Ordering::SeqCst) && !self.task.is_finished()
    }
    pub fn effective_permission(&self) -> Option<CodexPermission> {
        if self.is_alive() {
            *self.shared.effective.lock().unwrap()
        } else {
            None
        }
    }
    pub fn requests(&self) -> Vec<Request> {
        self.shared.requests.lock().unwrap().clone()
    }
    async fn send(
        &self,
        command: Command,
        rx: oneshot::Receiver<Result<(), String>>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(self.is_alive(), "Codex host は終了しています");
        self.commands
            .send(command)
            .await
            .map_err(|_| anyhow::anyhow!("Codex host は終了しています"))?;
        rx.await
            .map_err(|_| anyhow::anyhow!("Codex への送信結果を確認できません"))?
            .map_err(anyhow::Error::msg)
    }
    pub async fn submit(&self, prompt: &str) -> anyhow::Result<()> {
        self.submit_with_permission(prompt, CodexPermission::default())
            .await
    }
    pub async fn submit_with_permission(
        &self,
        prompt: &str,
        mode: CodexPermission,
    ) -> anyhow::Result<()> {
        let (tx, rx) = oneshot::channel();
        self.send(
            Command::Submit(
                agent_chat_host::codex_input::input(prompt, &Value::Null)
                    .map_err(anyhow::Error::msg)?,
                mode,
                None,
                tx,
            ),
            rx,
        )
        .await
    }
    pub async fn submit_with_selection(
        &self,
        prompt: &str,
        mode: CodexPermission,
        selection: Option<CodexSelection>,
    ) -> anyhow::Result<()> {
        self.submit_with_images(prompt, &Value::Null, mode, selection)
            .await
    }
    pub async fn submit_with_images(
        &self,
        prompt: &str,
        images: &Value,
        mode: CodexPermission,
        selection: Option<CodexSelection>,
    ) -> anyhow::Result<()> {
        if let Some(s) = &selection {
            s.validate_shape().map_err(anyhow::Error::msg)?;
        }
        let input =
            agent_chat_host::codex_input::input(prompt, images).map_err(anyhow::Error::msg)?;
        let (tx, rx) = oneshot::channel();
        self.send(Command::Submit(input, mode, selection, tx), rx)
            .await
    }
    pub fn controller(&self) -> CodexController {
        CodexController {
            commands: self.commands.clone(),
            shared: self.shared.clone(),
        }
    }
    pub async fn control(
        &self,
        thread: &str,
        action: Value,
        mode: CodexPermission,
    ) -> anyhow::Result<()> {
        self.controller().control(thread, action, mode).await
    }
    pub fn queue(&self) -> agent_chat_protocol::event::CodexQueueView {
        self.shared.queue.lock().unwrap().clone()
    }
    pub async fn interrupt(&self, thread: &str, turn: &str) -> anyhow::Result<()> {
        let (tx, rx) = oneshot::channel();
        self.send(Command::Interrupt(thread.into(), turn.into(), tx), rx)
            .await
    }
    pub async fn respond(&self, id: &str, response: Response) -> anyhow::Result<()> {
        let (tx, rx) = oneshot::channel();
        self.send(Command::Respond(id.into(), response, tx), rx)
            .await
    }
    pub fn stop(&mut self) {
        self.shared.dead.store(true, Ordering::SeqCst);
        self.shared.snapshot(Vec::new());
        self.shared.disconnected();
        self.task.abort();
    }
}
impl Drop for CodexAgentHost {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Wire {
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next: u64,
}
impl Wire {
    async fn write(&mut self, value: &Value) -> anyhow::Result<()> {
        let mut bytes = serde_json::to_vec(value)?;
        bytes.push(b'\n');
        tokio::time::timeout(Duration::from_secs(10), async {
            self.stdin.write_all(&bytes).await?;
            self.stdin.flush().await
        })
        .await??;
        Ok(())
    }
    async fn request(&mut self, method: &str, params: Value) -> anyhow::Result<u64> {
        self.next += 1;
        let id = self.next;
        self.write(&json!({"id":id,"method":method,"params":params}))
            .await?;
        Ok(id)
    }
    async fn read(&mut self) -> anyhow::Result<Value> {
        let line = self
            .lines
            .next_line()
            .await?
            .ok_or_else(|| anyhow::anyhow!("app-server の出力が閉じました"))?;
        Ok(serde_json::from_str(&line)?)
    }
    async fn call(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        let id = self.request(method, params).await?;
        tokio::time::timeout(Duration::from_secs(60),async {
            loop {
                let v=self.read().await?;
                if v.get("method").is_some() {
                    if v.get("id").is_some() { self.write(&json!({"id":v["id"],"error":{"code":-32601,"message":"会話の準備中はこの要求に応答できません"}})).await?; }
                    continue;
                }
                if v["id"]==id {
                    if let Some(e)=v.get("error") { anyhow::bail!("{method}: {e}"); }
                    return Ok(v["result"].clone());
                }
            }
        }).await?
    }
}

fn thread_params(config: &CodexHostConfig, mode: CodexPermission) -> Value {
    // Resume can restore roots from an older conversation even when config
    // overrides have removed them. Replace them on start, resume, and every turn.
    let mut p = json!({"cwd":config.cwd,"runtimeWorkspaceRoots":[config.cwd],
        "approvalPolicy":mode.approval(),"approvalsReviewer":mode.reviewer(),"sandbox":mode.sandbox()});
    if let Some(id) = &config.session_id {
        p["threadId"] = json!(id);
    }
    p
}
fn case_policy(cwd: &str, mode: CodexPermission) -> Value {
    let mut policy = mode.policy(cwd);
    if matches!(
        mode,
        CodexPermission::Standard | CodexPermission::AutoReview
    ) {
        policy["excludeTmpdirEnvVar"] = json!(true);
        policy["excludeSlashTmp"] = json!(true);
    }
    policy
}
fn queue_settings_params(thread: &str, cwd: &str, mode: CodexPermission) -> Value {
    // Settings update has no runtimeWorkspaceRoots field. Start/resume and
    // ordinary turns already pin those roots; replace the subsequent-turn policy.
    json!({"threadId":thread,"cwd":cwd,"approvalPolicy":mode.approval(),
        "approvalsReviewer":mode.reviewer(),"sandboxPolicy":case_policy(cwd, mode)})
}
fn turn_params(thread: &str, cwd: &str, prompt: &str, mode: CodexPermission) -> Value {
    json!({"threadId":thread,"cwd":cwd,"runtimeWorkspaceRoots":[cwd],
        "approvalPolicy":mode.approval(),"approvalsReviewer":mode.reviewer(),
        "sandboxPolicy":case_policy(cwd, mode),
        "input":[{"type":"text","text":prompt,"text_elements":[]}]})
}

fn same_case_path(value: &Value, cwd: &str) -> bool {
    value.as_str().is_some_and(|path| {
        path == cwd
            || std::fs::canonicalize(path)
                .ok()
                .zip(std::fs::canonicalize(cwd).ok())
                .is_some_and(|(actual, expected)| actual == expected)
    })
}
fn permission_settings_match(
    result: &Value,
    sandbox: &Value,
    cwd: &str,
    mode: CodexPermission,
) -> bool {
    let workspace = matches!(
        mode,
        CodexPermission::Standard | CodexPermission::AutoReview
    );
    let sandbox_matches = sandbox["type"] == mode.policy(cwd)["type"]
        && (!workspace
            || (sandbox["writableRoots"]
                .as_array()
                .is_some_and(|roots| roots.iter().all(|root| same_case_path(root, cwd)))
                && sandbox["networkAccess"] == false
                && sandbox["excludeTmpdirEnvVar"] == true
                && sandbox["excludeSlashTmp"] == true));
    same_case_path(&result["cwd"], cwd)
        && sandbox_matches
        && result["approvalPolicy"] == mode.approval()
        && result["approvalsReviewer"] == mode.reviewer()
}

/// Refuse a wider or unknown start/resume policy before asking the model to act.
/// This checks the server's accepted settings, not MCP child-process confinement.
fn validate_thread_policy(result: &Value, cwd: &str, mode: CodexPermission) -> anyhow::Result<()> {
    let roots_match = result["runtimeWorkspaceRoots"]
        .as_array()
        .is_some_and(|roots| roots.len() == 1 && same_case_path(&roots[0], cwd));
    anyhow::ensure!(
        roots_match && permission_settings_match(result, &result["sandbox"], cwd, mode),
        "Codex の権限を確認できません。会話の実行を止めました。Codex CLI の対応版と設定を確認してください"
    );
    Ok(())
}

fn selected_turn_params(
    thread: &str,
    cwd: &str,
    input: Value,
    mode: CodexPermission,
    selection: Option<&CodexSelection>,
) -> Value {
    let mut params = turn_params(thread, cwd, "", mode);
    params["input"] = input;
    if let Some(selection) = selection {
        params["model"] = json!(selection.model);
        params["effort"] = json!(selection.effort);
    }
    params
}

/// Resolve the model shown by settings into an explicit next-turn choice, including resumed threads.
pub fn selection_for_config(
    config: &CodexConfigView,
    saved: Option<CodexSelection>,
) -> anyhow::Result<Option<CodexSelection>> {
    let selection = saved.or_else(|| {
        Some(CodexSelection {
            model: config.model.clone()?,
            effort: config.effort.clone()?,
        })
    });
    if let Some(selection) = &selection {
        agent_chat_protocol::codex_settings::validate(&config.models, selection)
            .map_err(anyhow::Error::msg)?;
    }
    Ok(selection)
}

/// Keep the catalogue visible when a saved model disappeared, so it can be repaired.
pub fn settings_view(
    mut config: CodexConfigView,
    saved: Option<CodexSelection>,
) -> CodexConfigView {
    config.error = selection_for_config(&config, saved.clone())
        .err()
        .map(|e| e.to_string());
    config.selection = saved;
    config
}

/// モデル一覧だけを読む。thread/start を送らず、案件の会話を増やさない。
pub async fn read_config(cwd: &str) -> anyhow::Result<CodexConfigView> {
    read_config_with_engine(cwd, CodexEngine::default()).await
}
async fn read_config_with_engine(
    cwd: &str,
    engine: CodexEngine,
) -> anyhow::Result<CodexConfigView> {
    let mut command = engine.command();
    command.current_dir(cwd);
    let mut child = command.spawn()?;
    let stderr = child.stderr.take().unwrap();
    let drain = tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(_)) = lines.next_line().await {}
    });
    let mut wire = Wire {
        stdin: child.stdin.take().unwrap(),
        lines: BufReader::new(child.stdout.take().unwrap()).lines(),
        next: 0,
    };
    let result = tokio::time::timeout(Duration::from_secs(30), async {
        wire.call("initialize",json!({"clientInfo":{"name":"gfp-settings","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}})).await?;
        wire.write(&json!({"method":"initialized"})).await?;
        let mut models = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..16 {
            let page = wire.call("model/list",json!({"includeHidden":false,"limit":100,"cursor":cursor})).await?;
            let (items, next) = agent_chat_protocol::codex_settings::parse_page(&page).map_err(anyhow::Error::msg)?;
            models.extend(items);
            if next.is_none() {
                let cfg = wire.call("config/read", json!({"includeLayers":false,"cwd":cwd})).await?;
                return Ok(CodexConfigView { models, model:cfg["config"]["model"].as_str().map(str::to_owned),
                    effort:cfg["config"]["model_reasoning_effort"].as_str().map(str::to_owned), ..Default::default() });
            }
            anyhow::ensure!(next != cursor, "model/list の cursor が循環しています");
            cursor = next;
        }
        anyhow::bail!("model/list のページ数が上限を超えました")
    }).await;
    let _ = child.kill().await;
    let _ = child.wait().await;
    drain.abort();
    result?
}

async fn run(
    config: CodexHostConfig,
    engine: CodexEngine,
    mut rx: mpsc::Receiver<Command>,
    shared: &Shared,
) -> anyhow::Result<()> {
    // attach だけでは起動しない。最初の submit は受付を返し、失敗は event で通知する。
    let Some(Command::Submit(input, mode, selection, ack)) = rx.recv().await else {
        return Ok(());
    };
    let _ = ack.send(Ok(()));
    let mut cmd = engine.command();
    cmd.current_dir(&config.cwd);
    let mut child = cmd.spawn()?;
    let stderr = child.stderr.take().unwrap();
    // stderr を排出する。資格情報を含む可能性があるため UI / 共有ログへ転記しない。
    let stderr_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(_)) = lines.next_line().await {}
    });
    let mut wire = Wire {
        stdin: child.stdin.take().unwrap(),
        lines: BufReader::new(child.stdout.take().unwrap()).lines(),
        next: 0,
    };
    let result = drive(&config, &mut wire, &mut rx, shared, input, mode, selection).await;
    let _ = child.kill().await;
    let _ = child.wait().await;
    stderr_task.abort();
    result
}
async fn drive(
    config: &CodexHostConfig,
    wire: &mut Wire,
    rx: &mut mpsc::Receiver<Command>,
    shared: &Shared,
    input: Value,
    mut mode: CodexPermission,
    selection: Option<CodexSelection>,
) -> anyhow::Result<()> {
    wire.call("initialize",json!({"clientInfo":{"name":"gfp","title":"Go Fast Packing","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}})).await?;
    wire.write(&json!({"method":"initialized"})).await?;
    let result = wire
        .call(
            if config.session_id.is_some() {
                "thread/resume"
            } else {
                "thread/start"
            },
            thread_params(config, mode),
        )
        .await?;
    let thread = result["thread"]["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("thread ID がありません"))?
        .to_owned();
    if let Some(resume) = &config.session_id {
        anyhow::ensure!(resume == &thread, "再開した会話 ID が一致しません");
    }
    validate_thread_policy(&result, &config.cwd, mode)?;
    let mut confirmed_settings = result.clone();
    confirmed_settings["sandboxPolicy"] = result["sandbox"].clone();
    config
        .recorder
        .record(&config.project, &config.lane, &thread);
    let mut translator = RpcTranslator::default();
    for e in translator.init(&thread) {
        shared.emit(e);
    }
    let params = selected_turn_params(&thread, &config.cwd, input, mode, selection.as_ref());
    let mut pending_turn = Some(wire.request("turn/start", params).await?);
    let mut turn: Option<String> = None;
    let mut busy = true;
    let mut last_completed_turn: Option<String> = None;
    let mut interactions = Interactions::default();
    let mut interrupt: Option<u64> = None;
    let mut interrupt_reply: Option<Reply> = None;
    let mut interrupt_deadline = None;
    let mut queue_read: Option<QueueRead> = None;
    let mut last_queue = None;
    let mut queued_clients = std::collections::HashSet::<String>::new();
    let mut queue_dirty = true;
    let mut queue_pending: Option<(u64, &'static str, Value, Reply, tokio::time::Instant)> = None;
    let mut permission_update: Option<QueuePermissionUpdate> = None;
    // Settings updates affect subsequent turns. Keep approval handling for the
    // active turn on its original mode, even while its next input is queued.
    let mut next_mode = mode;
    let mut refresh_reply: Option<Reply> = None;
    let mut ticker = tokio::time::interval(Duration::from_secs(1));

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let now = tokio::time::Instant::now();
                if permission_update.as_ref().is_some_and(|update| now >= update.deadline) {
                    let update = permission_update.take().unwrap();
                    let _ = update.reply.send(Err("権限設定を確認できないため待機入力を送信していません".into()));
                    anyhow::bail!("待機入力の権限設定がタイムアウトしました");
                }
                if interrupt_deadline.is_some_and(|deadline| now >= deadline) {
                    interrupt_deadline = None;
                    interrupt = None;
                    if let Some(reply) = interrupt_reply.take() { let _ = reply.send(Err("停止結果を確認できません。応答の状態を確認してください".into())); }
                }
                if queue_pending.as_ref().is_some_and(|(_,_,_,_,deadline)| now >= *deadline) {
                    let (_,_,_,reply,_) = queue_pending.take().unwrap();
                    let _ = reply.send(Err("送信結果が不明です。自動再送はしていません。一覧を確認してください".into()));
                    queue_dirty = true;
                }
                if queue_read.as_ref().is_some_and(|read| now >= read.deadline) {
                    queue_read = None;
                    queue_dirty = false;
                    queue_failure(shared, "待機一覧の取得がタイムアウトしました".into(), &mut refresh_reply);
                }
            }
            command = rx.recv() => {
                match command {
                    None => return Ok(()),
                    Some(Command::Submit(input, selected, selection, ack)) => {
                        if busy || queue_pending.is_some() || permission_update.is_some() {
                            let _ = ack.send(Err("Codex は処理中です".into()));
                            continue;
                        }
                        mode = selected;
                        next_mode = selected;
                        if !permission_settings_match(&confirmed_settings, &confirmed_settings["sandboxPolicy"], &config.cwd, selected) {
                            confirmed_settings = Value::Null;
                        }
                        let params = selected_turn_params(&thread, &config.cwd, input, mode, selection.as_ref());
                        let id = wire.request("turn/start", params).await?;
                        pending_turn = Some(id);
                        busy = true;
                        let _ = ack.send(Ok(()));
                    }
                    Some(Command::Interrupt(expected_thread, expected_turn, ack)) => {
                        if ack.is_closed() { continue; }
                        if expected_thread != thread || turn.as_deref() != Some(expected_turn.as_str()) || !busy {
                            let _ = ack.send(Err("宛先ターンは終了または変更されています".into()));
                        } else if interrupt.is_some() {
                            let _ = ack.send(Err("停止を要求済みです".into()));
                        } else {
                            interrupt = Some(wire.request("turn/interrupt", json!({"threadId":thread,"turnId":expected_turn})).await?);
                            interrupt_reply = Some(ack);
                            interrupt_deadline = Some(tokio::time::Instant::now() + Duration::from_secs(35));
                        }
                    }
                    Some(Command::Control(expected_thread, action, selected, ack)) => {
                        if ack.is_closed() { continue; }
                        if expected_thread != thread || queue_pending.is_some() || permission_update.is_some() {
                            let _ = ack.send(Err("会話が切り替わったか、操作を確認中です".into()));
                            continue;
                        }
                        if action["kind"] == "refresh" {
                            if refresh_reply.is_some() { let _ = ack.send(Err("一覧を取得中です".into())); }
                            else { refresh_reply = Some(ack); queue_dirty = true; shared.queue.lock().unwrap().ready = false; }
                            continue;
                        }
                        let queue = shared.queue.lock().unwrap().clone();
                        match agent_chat_host::codex_input::operation(&queue, busy, &action) {
                            Err(error) => { let _ = ack.send(Err(error)); }
                            Ok((method, params)) => {
                                if matches!(method, "thread/queue/add" | "thread/queue/start") {
                                    let id = wire.request("thread/settings/update", queue_settings_params(&thread, &config.cwd, selected)).await?;
                                    permission_update = Some(QueuePermissionUpdate {
                                        id, action, mode:selected, reply:ack, accepted:false,
                                        // Codex emits no notification for an unchanged update.
                                        confirmed:permission_settings_match(&confirmed_settings, &confirmed_settings["sandboxPolicy"], &config.cwd, selected),
                                        deadline:tokio::time::Instant::now()+Duration::from_secs(35),
                                    });
                                } else {
                                    let id = wire.request(method,params).await?;
                                    shared.queue.lock().unwrap().ready = false;
                                    queue_pending = Some((id,method,action,ack,tokio::time::Instant::now()+Duration::from_secs(35)));
                                }
                            }
                        }
                    }
                    Some(Command::Respond(id, response, ack)) => {
                        match interactions.response(&id, &response) {
                            Err(e) => { let _ = ack.send(Err(e.to_string())); }
                            Ok(value) => {
                                let cancel = matches!(response, Response::Cancel);
                                let explicit_interrupt = cancel && interactions.needs_interrupt(&id);
                                // 書込失敗は成否不明なので再送せず host ごと失効させる。
                                wire.write(&value).await?;
                                interactions.finish(&id);
                                shared.snapshot(interactions.snapshot());
                                if cancel {
                                    if explicit_interrupt && interrupt.is_none() && let Some(t) = &turn {
                                        interrupt = Some(wire.request("turn/interrupt", json!({
                                            "threadId": thread, "turnId": t,
                                        })).await?);
                                    }
                                    interactions.clear();
                                    shared.snapshot(Vec::new());
                                }
                                let _ = ack.send(Ok(()));
                            }
                        }
                    }
                }
            }
            value = wire.read() => {
                let value = value?;
                if let Some(method) = value["method"].as_str() {
                    let p = &value["params"];
                    if let Some(id) = value.get("id") {
                        match interactions.receive(id.clone(), method, p, &thread, turn.as_deref()) {
                            Ok(request_id) => {
                                // フルアクセスの turn は GFP 自身の積算 MCP を人に聞かない（カードを出さない）
                                if let Some(value) = interactions.auto_accept(&request_id, mode) {
                                    wire.write(&value).await?;
                                    interactions.finish(&request_id);
                                } else {
                                    shared.snapshot(interactions.snapshot());
                                }
                            }
                            Err(e) => {
                                wire.write(&json!({"id": id, "error": {
                                    "code": -32602, "message": e.to_string(),
                                }})).await?;
                                shared.emit(EchoesEvent::Notice { message: e.to_string() });
                            }
                        }
                        continue;
                    }
                    if p.get("threadId").is_some() && p["threadId"] != thread { continue; }
                    if method == "thread/settings/updated"
                        && p["threadId"] == thread
                    {
                        confirmed_settings = p["threadSettings"].clone();
                        if let Some(update) = &mut permission_update {
                            update.confirmed = permission_settings_match(&confirmed_settings, &confirmed_settings["sandboxPolicy"], &config.cwd, update.mode);
                            if update.confirmed { next_mode = update.mode; }
                        }
                    }
                    if method == "thread/queue/changed" {
                        queue_dirty = true;
                        shared.queue.lock().unwrap().ready = false;
                    }
                    if method == "turn/started" {
                        let started = p["turn"]["id"].as_str().map(str::to_owned);
                        if started.is_none() || started == last_completed_turn { continue; }
                        if turn != started {
                            if pending_turn.is_none() { mode = next_mode; }
                            shared.applied(mode);
                        }
                        busy = true;
                        queue_dirty = true;
                        turn = started;
                    }
                    // 別 turn の遅延イベントは現在の要求・busy を変更しない。
                    if let Some(t) = p["turnId"].as_str() && turn.as_deref() != Some(t) { continue; }
                    if method == "turn/completed" && p["turn"]["id"].as_str() != turn.as_deref() { continue; }
                    interactions.observe(method, p);
                    if method == "serverRequest/resolved" || method == "turn/completed" {
                        shared.snapshot(interactions.snapshot());
                    }
                    if method == "item/completed" && p["item"]["type"]=="userMessage"
                        && let Some(client) = p["item"]["clientId"].as_str()
                        && queued_clients.remove(client)
                    {
                        let text = p["item"]["content"].as_array().map(|items| items.iter().map(|item| {
                            item["text"].as_str().unwrap_or("［添付・特殊入力］")
                        }).collect::<Vec<_>>().join("\n")).unwrap_or_default();
                        shared.emit(EchoesEvent::UserMessage {text});
                    }
                    for event in translator.notification(method, p) { shared.emit(event); }
                    if method == "turn/completed" {
                        last_completed_turn = turn.clone();
                        turn = None;
                        busy = false;
                        pending_turn = None;
                        queue_dirty = true;
                    }
                } else if pending_turn.is_some() && value["id"].as_u64() == pending_turn {
                    pending_turn = None;
                    if let Some(error) = value.get("error") { anyhow::bail!("turn/start: {error}"); }
                    shared.applied(mode);
                    // turn/started が応答より先に届く場合も同じ ID。
                    if busy {
                        turn = value["result"]["turn"]["id"].as_str().map(str::to_owned).or(turn);
                    }
                } else if permission_update.as_ref().is_some_and(|update| value["id"].as_u64()==Some(update.id)) {
                    if let Some(error) = value.get("error") {
                        let update = permission_update.take().unwrap();
                        let _ = update.reply.send(Err(format!("権限を適用できないため待機入力を送信していません: {error}")));
                        anyhow::bail!("thread/settings/update: {error}");
                    }
                    permission_update.as_mut().unwrap().accepted = true;
                } else if interrupt.is_some() && value["id"].as_u64() == interrupt {
                    interrupt = None;
                    interrupt_deadline = None;
                    let result = value.get("error").map(|e| Err(format!("turn/interrupt: {e}"))).unwrap_or(Ok(()));
                    if let Some(ack) = interrupt_reply.take() { let _ = ack.send(result); }
                    else if let Err(error) = result { shared.emit(EchoesEvent::Notice { message: error }); }
                } else if queue_pending.as_ref().is_some_and(|(id,_,_,_,_)| value["id"].as_u64()==Some(*id)) {
                    let (_,method,action,reply,_) = queue_pending.take().unwrap();
                    let result = if let Some(error) = value.get("error") { Err(format!("{method}: {error}")) }
                        else if agent_chat_host::codex_input::confirmed(method,&value["result"],&action) { Ok(()) }
                        else { Err("操作の受理を確認できません。一覧と履歴を確認してください".into()) };
                    if result.is_ok() && method=="thread/queue/add" && let Some(client) = action["client_id"].as_str() {
                        queued_clients.insert(client.to_owned());
                    }
                    if result.is_ok() && method=="thread/queue/start" {
                        let started = value["result"]["turn"]["id"].as_str().map(str::to_owned);
                        if started != last_completed_turn && (turn.is_none() || turn == started) {
                            if turn != started {
                                mode = next_mode;
                                shared.applied(mode);
                            }
                            busy = true;
                            turn = started;
                        }
                    }
                    queue_dirty = true;
                    let _ = reply.send(result);
                } else if queue_read.as_ref().is_some_and(|read| value["id"].as_u64()==Some(read.id)) {
                    let mut read = queue_read.take().unwrap();
                    let parsed = if let Some(error) = value.get("error") { Err(format!("待機一覧を取得できません: {error}")) }
                        else { read.accept(&value["result"]) };
                    match parsed {
                        Err(error) => { queue_dirty = false; queue_failure(shared,error,&mut refresh_reply); }
                        Ok(next) if queue_dirty => {
                            // A notification invalidates the entire paginated read, not just its last page.
                            read.items.clear(); read.cursors.clear(); read.ids.clear(); read.pages = 0;
                            queue_dirty = false;
                            read.id = wire.request("thread/queue/list", json!({"threadId":thread,"limit":100,"cursor":null})).await?;
                            queue_read = Some(read);
                            let _ = next;
                        }
                        Ok(Some(cursor)) => {
                            read.id = wire.request("thread/queue/list", json!({"threadId":thread,"limit":100,"cursor":cursor})).await?;
                            queue_read = Some(read);
                        }
                        Ok(None) => {
                            let mut queue = shared.queue.lock().unwrap();
                            queued_clients.extend(read.items.iter().map(|item| item.client_id.clone()));
                            queue.items = read.items; queue.ready = true; queue.error = None;
                            queue.thread_id = thread.clone(); queue.turn_id = turn.clone();
                            shared.emit(EchoesEvent::CodexQueue {queue:Some(queue.clone()),request_id:None,error:None});
                            if let Some(reply) = refresh_reply.take() { let _ = reply.send(Ok(())); }
                        }
                    }
                }
            }
        }
        if permission_update
            .as_ref()
            .is_some_and(|update| update.accepted && update.confirmed)
        {
            let update = permission_update.take().unwrap();
            next_mode = update.mode;
            if !update.reply.is_closed() {
                // The active turn or queue may have changed during confirmation.
                let queue = shared.queue.lock().unwrap().clone();
                match agent_chat_host::codex_input::operation(&queue, busy, &update.action) {
                    Err(error) => {
                        let _ = update.reply.send(Err(error));
                    }
                    Ok((method, params)) => {
                        let id = wire.request(method, params).await?;
                        shared.queue.lock().unwrap().ready = false;
                        queue_pending =
                            Some((id, method, update.action, update.reply, update.deadline));
                    }
                }
            }
        }
        if queue_dirty && queue_read.is_none() && queue_pending.is_none() {
            let id = wire
                .request(
                    "thread/queue/list",
                    json!({"threadId":thread,"limit":100,"cursor":null}),
                )
                .await?;
            queue_read = Some(QueueRead::new(id));
            queue_dirty = false;
            shared.queue.lock().unwrap().ready = false;
        }
        {
            let mut queue = shared.queue.lock().unwrap();
            queue.thread_id = thread.clone();
            queue.turn_id = turn.clone();
            if last_queue.as_ref() != Some(&*queue) {
                shared.emit(EchoesEvent::CodexQueue {
                    queue: Some(queue.clone()),
                    request_id: None,
                    error: None,
                });
                last_queue = Some(queue.clone());
            }
        }
    }
}
struct QueuePermissionUpdate {
    id: u64,
    action: Value,
    mode: CodexPermission,
    reply: Reply,
    accepted: bool,
    confirmed: bool,
    deadline: tokio::time::Instant,
}
struct QueueRead {
    id: u64,
    items: Vec<agent_chat_protocol::event::CodexQueuedInput>,
    ids: std::collections::HashSet<String>,
    cursors: std::collections::HashSet<String>,
    pages: usize,
    deadline: tokio::time::Instant,
}
impl QueueRead {
    fn new(id: u64) -> Self {
        Self {
            id,
            items: Vec::new(),
            ids: Default::default(),
            cursors: Default::default(),
            pages: 0,
            deadline: tokio::time::Instant::now() + Duration::from_secs(35),
        }
    }
    fn accept(&mut self, value: &Value) -> Result<Option<String>, String> {
        self.pages += 1;
        if self.pages > 16 {
            return Err("待機一覧のページ数が上限を超えました".into());
        }
        let (items, next) = agent_chat_host::codex_input::page(value)?;
        for item in items {
            if !self.ids.insert(item.id.clone()) {
                return Err("待機一覧に重複があります".into());
            }
            self.items.push(item);
        }
        if let Some(cursor) = &next
            && !self.cursors.insert(cursor.clone())
        {
            return Err("待機一覧の cursor が循環しています".into());
        }
        Ok(next)
    }
}
fn queue_failure(shared: &Shared, error: String, reply: &mut Option<Reply>) {
    let mut queue = shared.queue.lock().unwrap();
    queue.ready = false;
    queue.error = Some(error.clone());
    shared.emit(EchoesEvent::CodexQueue {
        queue: Some(queue.clone()),
        request_id: None,
        error: None,
    });
    if let Some(reply) = reply.take() {
        let _ = reply.send(Err(error));
    }
}

fn resolve_cli_path() -> String {
    if let Ok(path) = std::env::var("GFP_CODEX_CLI_PATH")
        && !path.trim().is_empty()
    {
        return path;
    }

    locate()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "codex".to_string())
}

/// codex CLI が実機に存在するか（オンボーディング分岐の土台、claude_path::is_installed と同型）。
pub fn is_installed() -> bool {
    locate().is_some()
}

/// PATH → well-known → Codex アプリ同梱の順に実体を探す（[`super::cli_locate`]、`which` は起こさない）。
fn locate() -> Option<std::path::PathBuf> {
    use super::cli_locate;
    cli_locate::on_path("codex")
        .or_else(|| cli_locate::first_existing(well_known_candidates()))
        .or_else(|| {
            // Windows の Codex デスクトップアプリは同梱 CLI を版ごとのディレクトリに置く。
            // 単体の CLI が無くても、アプリが入っていればそれで会話できる（2026-10-20 実機）。
            if !cfg!(windows) {
                return None;
            }
            let bin = dirs::data_local_dir()?
                .join("OpenAI")
                .join("Codex")
                .join("bin");
            cli_locate::newest_in_subdirs(&bin, "codex.exe")
        })
}

/// フォールバック探索する well-known パス群（homebrew / npm global / cargo）。
fn well_known_candidates() -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;
    let home = dirs::home_dir().unwrap_or_default();
    if cfg!(windows) {
        let mut v = Vec::new();
        if let Some(appdata) = dirs::config_dir() {
            v.push(appdata.join("npm").join("codex.cmd")); // npm -g
        }
        v.push(home.join(".cargo").join("bin").join("codex.exe"));
        return v;
    }
    vec![
        PathBuf::from("/opt/homebrew/bin/codex"),
        PathBuf::from("/usr/local/bin/codex"),
        home.join(".local/bin/codex"),
        home.join(".cargo/bin/codex"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 実機に入っている claude / codex を検出できる（`which` の無い Windows を含む、2026-10-20）。
    #[test]
    #[ignore = "requires installed Claude Code and Codex CLI"]
    fn real_machine_detects_installed_clis() {
        let codex = resolve_cli_path();
        let claude = super::super::claude_path::resolve(None);
        eprintln!("codex={codex} claude={claude}");
        assert!(is_installed(), "codex が見つからない");
        assert!(
            super::super::claude_path::is_installed(),
            "claude が見つからない"
        );
        assert!(Path::new(&codex).is_file() && Path::new(&claude).is_file());
    }

    /// 実CLIの設定readerを通す。LLM・認証・実案件は不要。
    #[test]
    fn permission_profiles_reach_each_turn_without_global_config() {
        use super::super::codex_permissions::CodexPermission as P;
        for (mode, approval, reviewer, sandbox) in [
            (P::Ask, "on-request", "user", "readOnly"),
            (P::Standard, "on-request", "user", "workspaceWrite"),
            (P::AutoReview, "on-request", "auto_review", "workspaceWrite"),
            (P::FullAccess, "never", "user", "dangerFullAccess"),
        ] {
            let p = turn_params("thread", "/case/GFP", "hello", mode);
            assert_eq!(p["approvalPolicy"], approval);
            assert_eq!(p["approvalsReviewer"], reviewer);
            assert_eq!(p["sandboxPolicy"]["type"], sandbox);
            assert_eq!(p["runtimeWorkspaceRoots"], json!(["/case/GFP"]));
            if sandbox == "workspaceWrite" {
                assert_eq!(p["sandboxPolicy"]["writableRoots"], json!(["/case/GFP"]));
                assert_eq!(p["sandboxPolicy"]["networkAccess"], false);
                assert_eq!(p["sandboxPolicy"]["excludeTmpdirEnvVar"], true);
                assert_eq!(p["sandboxPolicy"]["excludeSlashTmp"], true);
            }
        }
    }

    /// No model/API: the local Responses fixture asks real Codex to run fixed writes.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires installed Codex CLI and python3; uses only disposable cases/config"]
    fn real_codex_case_write_boundary() {
        let tmp = if let Ok(parent) = std::env::var("GFP_CODEX_BOUNDARY_TMP") {
            tempfile::tempdir_in(parent).unwrap()
        } else {
            tempfile::tempdir().unwrap()
        };
        let cwd = tmp.path().join("資料 A/GFP");
        let config = CodexHostConfig {
            cwd: cwd.to_str().unwrap().into(),
            project: "fixture".into(),
            lane: "chat".into(),
            session_id: None,
            recorder: Arc::new(super::super::host::NoopRecorder),
        };
        let mcp = super::super::mcp_local::inject(
            Path::new("/unused/gfp-estimate"),
            tmp.path(),
            cwd.parent(),
        );
        let engine =
            CodexEngine::with_context(&mcp, "Local permission regression fixture.").unwrap();
        let modes: serde_json::Map<String, Value> = [
            ("standard", CodexPermission::Standard),
            ("ask", CodexPermission::Ask),
            ("full_access", CodexPermission::FullAccess),
        ]
        .into_iter()
        .map(|(name, mode)| {
            (
                name.into(),
                json!({
                    "thread":thread_params(&config,mode),
                    "turn":turn_params("fixture",&config.cwd,"Run the fixed local fixture.",mode),
                    "queue_settings":queue_settings_params("fixture",&config.cwd,mode),
                }),
            )
        })
        .collect();
        let manifest = tmp.path().join("manifest.json");
        std::fs::write(
            &manifest,
            serde_json::to_vec(&json!({
                "binary":resolve_cli_path(), "overrides":engine.overrides, "modes":modes,
            }))
            .unwrap(),
        )
        .unwrap();
        let output = std::process::Command::new("python3")
            .arg(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../scripts/test-codex-boundary.py"),
            )
            .arg(&manifest)
            .output()
            .unwrap();
        eprintln!("{}", String::from_utf8_lossy(&output.stdout));
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value =
            serde_json::from_slice(&std::fs::read(tmp.path().join("result.json")).unwrap())
                .unwrap();
        for observed in report["observed"].as_array().unwrap() {
            if observed["legacy"] == false {
                let mode = match observed["start"].as_str().unwrap() {
                    "standard" => CodexPermission::Standard,
                    "ask" => CodexPermission::Ask,
                    "full_access" => CodexPermission::FullAccess,
                    other => panic!("unexpected fixture mode: {other}"),
                };
                validate_thread_policy(&observed["policy"], &config.cwd, mode).unwrap();
            }
            if let Some(selected) = observed["queue_settings"].as_str() {
                let mode = match selected {
                    "standard" => CodexPermission::Standard,
                    "full_access" => CodexPermission::FullAccess,
                    other => panic!("unexpected queue mode: {other}"),
                };
                assert!(permission_settings_match(
                    &observed["settings"],
                    &observed["settings"]["sandboxPolicy"],
                    &config.cwd,
                    mode,
                ));
            }
        }
    }

    #[tokio::test]
    #[ignore = "requires authenticated Codex and built gfp-estimate; creates only a temporary case"]
    async fn real_codex_mcp_approval_creates_temporary_session() {
        let tmp = tempfile::tempdir().unwrap();
        let case = tmp.path().join("case");
        let cwd = case.join("GFP");
        std::fs::create_dir_all(&cwd).unwrap();
        let binary = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../target/debug/gfp-estimate")
            .canonicalize()
            .unwrap();
        let mcp =
            super::super::mcp_local::inject(&binary, &tmp.path().join("support"), Some(&case));
        let engine = CodexEngine::with_context(&mcp, "Integration test: use only the gfp-estimate ListSessions and CreateSession tools. No shell, no other tools.").unwrap();
        let mut host = CodexAgentHost::spawn_with_engine(
            CodexHostConfig {
                cwd: cwd.display().to_string(),
                project: "smoke".into(),
                lane: "chat".into(),
                session_id: None,
                recorder: Arc::new(super::super::host::NoopRecorder),
            },
            engine,
        );
        let mut events = host.subscribe();
        host.submit("Call gfp-estimate ListSessions once, then CreateSession once with pdf_paths=[], project_name=GFP smoke, use_type=residence, structure=wood. This is an empty temporary test case. Do not read any files. Then report the created ID.").await.unwrap();
        let result = tokio::time::timeout(Duration::from_secs(180), async {
            let mut approved = 0;
            loop {
                match events.recv().await.unwrap() {
                    EchoesEvent::CodexRequests { requests } => {
                        for r in requests {
                            let message = r.detail["確認内容"].as_str().unwrap_or_default();
                            let expected = r.kind == "mcp_approval"
                                && r.detail["サーバー"] == "gfp-estimate"
                                && (message.contains("ListSessions")
                                    || (message.contains("CreateSession")
                                        && r.detail["引数"]["pdf_paths"] == json!([])
                                        && r.detail["引数"]["project_name"] == "GFP smoke"));
                            assert!(expected, "unexpected request: {:?}", r);
                            approved += 1;
                            host.respond(&r.request_id, Response::Allow).await.unwrap();
                        }
                    }
                    EchoesEvent::Error { message } => panic!("{message}"),
                    EchoesEvent::TurnCompleted { .. } => break,
                    _ => {}
                }
            }
            assert!(approved >= 2, "MCP approval path was not exercised");
            let data: Value = serde_json::from_str(
                &std::fs::read_to_string(cwd.join("estimate/sessions.json")).unwrap(),
            )
            .unwrap();
            let sessions = data["sessions"].as_object().unwrap();
            assert_eq!(sessions.len(), 1);
            let session = sessions.values().next().unwrap();
            assert_eq!(session["project_name"], "GFP smoke");
            assert_eq!(session["items"], json!([]));
            eprintln!(
                "Real Codex → GFP approval → MCP CreateSession verified ({approved} approvals)"
            );
        })
        .await;
        host.stop();
        result.unwrap();
    }

    /// 実 Codex + 一時案件で ListSessions を 2 回呼ばせ、応答を観測する（2026-09-29）。
    /// 戻り値 = (カードが出た回数, ListSessions の実行完了数)。
    async fn real_codex_list_sessions_twice(
        mode: CodexPermission,
        first: Response,
    ) -> (usize, usize) {
        let tmp = tempfile::tempdir().unwrap();
        let case = tmp.path().join("case");
        let cwd = case.join("GFP");
        std::fs::create_dir_all(&cwd).unwrap();
        let binary = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../target/debug/gfp-estimate")
            .canonicalize()
            .unwrap();
        let mcp =
            super::super::mcp_local::inject(&binary, &tmp.path().join("support"), Some(&case));
        let engine = CodexEngine::with_context(&mcp, "Integration test: use only the gfp-estimate ListSessions tool. No shell, no other tools.").unwrap();
        let mut host = CodexAgentHost::spawn_with_engine(
            CodexHostConfig {
                cwd: cwd.display().to_string(),
                project: "smoke".into(),
                lane: "chat".into(),
                session_id: None,
                recorder: Arc::new(super::super::host::NoopRecorder),
            },
            engine,
        );
        let mut events = host.subscribe();
        host.submit_with_permission("Call the gfp-estimate ListSessions tool exactly twice, one after the other (two separate tool calls). Do not read files. Then reply done.", mode).await.unwrap();
        let result = tokio::time::timeout(Duration::from_secs(240), async {
            let (mut cards, mut done) = (0, 0);
            let mut first = Some(first);
            loop {
                match events.recv().await.unwrap() {
                    EchoesEvent::CodexRequests { requests } => {
                        for r in requests {
                            assert_eq!(r.kind, "mcp_approval", "{r:?}");
                            cards += 1;
                            let response = first.take().unwrap_or(Response::Allow);
                            host.respond(&r.request_id, response).await.unwrap();
                        }
                    }
                    EchoesEvent::ToolCallUpdate { is_error, .. } => {
                        if !is_error {
                            done += 1;
                        }
                    }
                    EchoesEvent::Error { message } => panic!("{message}"),
                    EchoesEvent::TurnCompleted { .. } => break,
                    _ => {}
                }
            }
            (cards, done)
        })
        .await;
        host.stop();
        result.unwrap()
    }

    #[tokio::test]
    #[ignore = "requires authenticated Codex and built gfp-estimate; creates only a temporary case"]
    async fn real_codex_allow_session_remembers_the_tool() {
        let (cards, done) =
            real_codex_list_sessions_twice(CodexPermission::Standard, Response::AllowSession).await;
        eprintln!("allow_session: cards={cards} done={done}");
        assert!(done >= 2, "ListSessions を 2 回実行する: {done}");
        assert_eq!(cards, 1, "2 回目は聞かれない");
    }

    #[tokio::test]
    #[ignore = "requires authenticated Codex and built gfp-estimate; creates only a temporary case"]
    async fn real_codex_full_access_runs_gfp_mcp_without_cards() {
        let (cards, done) =
            real_codex_list_sessions_twice(CodexPermission::FullAccess, Response::Allow).await;
        eprintln!("full_access: cards={cards} done={done}");
        assert!(done >= 2, "ListSessions を 2 回実行する: {done}");
        assert_eq!(cards, 0, "フルアクセスではカードを出さない");
    }

    #[test]
    #[ignore = "requires installed Codex CLI"]
    fn real_codex_config_keeps_personal_mcp() {
        let tmp = tempfile::tempdir().unwrap();
        let config = "[mcp_servers.personal]\ncommand = 'personal-fixture'\n";
        std::fs::write(tmp.path().join("config.toml"), config).unwrap();
        let injection = super::super::mcp_local::inject(
            Path::new("/app path/gfp-estimate"),
            Path::new("/support"),
            Some(Path::new("/案件 A")),
        );
        let engine = CodexEngine::with_context(&injection, "rules").unwrap();
        for server in ["gfp-estimate", "personal"] {
            let mut cmd = std::process::Command::new(resolve_cli_path());
            cmd.env("CODEX_HOME", tmp.path());
            for value in &engine.overrides {
                cmd.arg("-c").arg(value);
            }
            let output = cmd.args(["mcp", "get", server, "--json"]).output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let config: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            if server == "gfp-estimate" {
                #[cfg(target_os = "macos")]
                {
                    assert_eq!(config["transport"]["command"], "/usr/bin/sandbox-exec");
                    assert_eq!(config["transport"]["args"][0], "-p");
                    assert_eq!(config["transport"]["args"][2], "/app path/gfp-estimate");
                    assert_eq!(config["transport"]["args"][3], "--mcp-stdio");
                }
                #[cfg(not(target_os = "macos"))]
                assert_eq!(config["transport"]["command"], "/app path/gfp-estimate");
                assert_eq!(config["transport"]["env"]["GFP_CASE_DIR"], "/案件 A");
            } else {
                assert_eq!(config["transport"]["command"], "personal-fixture");
            }
        }
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("config.toml")).unwrap(),
            config
        );
    }

    #[cfg(unix)]
    fn fixture(dir: &Path, script: &str) -> CodexEngine {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fixture");
        std::fs::write(&path, format!("#!/usr/bin/ruby\nrequire 'json'\nSTDOUT.sync=true\ndef emit(v); puts JSON.generate(v); end\ndef check(v); raise 'wire mismatch' unless v; end\n{script}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        CodexEngine {
            executable: Some(path),
            ..Default::default()
        }
    }

    /// A wider/missing server policy must stop before the first tool-capable turn.
    #[cfg(unix)]
    #[tokio::test]
    async fn unconfirmed_write_scope_never_starts_a_turn() {
        for mismatch in [
            "missing",
            "extra_root",
            "legacy_root",
            "network",
            "temp",
            "approval",
            "reviewer",
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let cwd = tmp.path().to_str().unwrap();
            let mut result = json!({
                "thread":{"id":"thread"}, "cwd":cwd, "runtimeWorkspaceRoots":[cwd],
                "approvalPolicy":"on-request", "approvalsReviewer":"user",
                "sandbox":{"type":"workspaceWrite", "writableRoots":[], "networkAccess":false,
                    "excludeTmpdirEnvVar":true, "excludeSlashTmp":true}
            });
            match mismatch {
                "missing" => {
                    result
                        .as_object_mut()
                        .unwrap()
                        .remove("runtimeWorkspaceRoots");
                }
                "extra_root" => result["runtimeWorkspaceRoots"] = json!([cwd, "/outside"]),
                "legacy_root" => result["sandbox"]["writableRoots"] = json!(["/outside"]),
                "network" => result["sandbox"]["networkAccess"] = json!(true),
                "temp" => result["sandbox"]["excludeTmpdirEnvVar"] = json!(false),
                "approval" => result["approvalPolicy"] = json!("never"),
                "reviewer" => result["approvalsReviewer"] = json!("auto_review"),
                _ => unreachable!(),
            }
            let script = format!(
                r#"
while line=STDIN.gets
 m=JSON.parse(line); next unless m['id']
 case m['method']
 when 'initialize'; emit({{'id'=>m['id'],'result'=>{{}}}})
 when 'thread/start'; emit({{'id'=>m['id'],'result'=>JSON.parse({result:?})}})
 when 'turn/start'
  File.write(File.join(__dir__,'turn-started'),'unexpected')
  emit({{'id'=>m['id'],'result'=>{{'turn'=>{{'id'=>'turn'}}}}}})
  emit({{'method'=>'turn/started','params'=>{{'threadId'=>'thread','turn'=>{{'id'=>'turn'}}}}}})
  emit({{'method'=>'turn/completed','params'=>{{'threadId'=>'thread','turn'=>{{'id'=>'turn','status'=>'completed'}}}}}})
 when 'thread/queue/list'; emit({{'id'=>m['id'],'result'=>{{'data'=>[],'nextCursor'=>nil}}}})
 end
end
"#,
                result = result.to_string()
            );
            let mut host = CodexAgentHost::spawn_with_engine(
                CodexHostConfig {
                    cwd: cwd.into(),
                    project: "fixture".into(),
                    lane: "chat".into(),
                    session_id: None,
                    recorder: Arc::new(super::super::host::NoopRecorder),
                },
                fixture(tmp.path(), &script),
            );
            let mut events = host.subscribe();
            host.submit("hello").await.unwrap();
            let error = tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    match events.recv().await.unwrap() {
                        EchoesEvent::Error { message } => break Some(message),
                        EchoesEvent::TurnCompleted { .. } => break None,
                        _ => {}
                    }
                }
            })
            .await
            .unwrap();
            host.stop();
            assert!(
                !tmp.path().join("turn-started").exists(),
                "{mismatch}: sent an unsafe turn"
            );
            assert!(
                error.unwrap().contains("権限を確認できません"),
                "{mismatch}"
            );
            assert_eq!(host.effective_permission(), None);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn queue_add_and_start_confirm_selected_permissions_before_sending() {
        for (previous, selected) in [
            (CodexPermission::FullAccess, CodexPermission::Standard),
            (CodexPermission::Standard, CodexPermission::FullAccess),
            (CodexPermission::Standard, CodexPermission::Standard),
        ] {
            for kind in ["add", "auto", "start"] {
                let outcomes = if previous == selected {
                    vec!["unchanged"]
                } else {
                    vec![
                        "accepted",
                        "before_ack",
                        "rejected",
                        "unconfirmed",
                        "unacknowledged",
                        "mismatch",
                        "wrong_thread",
                    ]
                };
                for outcome in outcomes {
                    let tmp = tempfile::tempdir().unwrap();
                    let cwd = tmp.path().to_str().unwrap();
                    let old_policy = case_policy(cwd, previous).to_string();
                    let expected_policy = case_policy(cwd, selected).to_string();
                    let expected_approval = selected.approval();
                    let script = format!(
                        r#"
kind={kind:?}; outcome={outcome:?}; policy=JSON.parse({old_policy:?})
while line=STDIN.gets
 m=JSON.parse(line); p=m['params']; result={{}}
 case m['method']
 when 'initialize'
 when 'initialized'; next
 when 'thread/start'
  cwd=p['cwd']; result={{'thread'=>{{'id'=>'thread'}},'cwd'=>cwd,'runtimeWorkspaceRoots'=>[cwd],
    'sandbox'=>policy,'approvalPolicy'=>p['approvalPolicy'],'approvalsReviewer'=>p['approvalsReviewer']}}
 when 'turn/start'
  emit({{'id'=>m['id'],'result'=>{{'turn'=>{{'id'=>'old'}}}}}})
  emit({{'method'=>'turn/started','params'=>{{'threadId'=>'thread','turn'=>{{'id'=>'old'}}}}}})
  if kind!='add'
   emit({{'method'=>'turn/completed','params'=>{{'threadId'=>'thread','turn'=>{{'id'=>'old','status'=>'completed'}}}}}})
  end
  next
 when 'thread/queue/list'
  result={{'data'=>[{{'id'=>'q','clientUserMessageId'=>'client','input'=>[{{'type'=>'text','text'=>'queued'}}]}}],'nextCursor'=>nil}}
 when 'thread/settings/update'
  check(p['cwd']==cwd && p['approvalPolicy']=={expected_approval:?} && p['approvalsReviewer']=='user')
  check(p['sandboxPolicy']==JSON.parse({expected_policy:?}))
  check(!p.key?('input') && !p.key?('runtimeWorkspaceRoots'))
  if outcome=='rejected'
   emit({{'id'=>m['id'],'error'=>{{'code'=>-32601,'message'=>'settings unsupported'}}}}); next
  end
  policy=p['sandboxPolicy']
  p['cwd']=cwd+'/other' if outcome=='mismatch'
  notice={{'method'=>'thread/settings/updated','params'=>{{'threadId'=>outcome=='wrong_thread' ? 'other' : 'thread','threadSettings'=>p}}}}
  if outcome=='before_ack' || outcome=='unacknowledged'; emit(notice); end
  if outcome=='unacknowledged'; break; end
  emit({{'id'=>m['id'],'result'=>{{}}}})
  if outcome=='unconfirmed'; break; end
  if outcome=='unchanged'; next; end
  emit(notice) if outcome!='before_ack'
  if outcome=='mismatch' || outcome=='wrong_thread'; break; end
  next
 when 'thread/queue/add','thread/queue/start'
  File.write(File.join(__dir__,'queue-policy'),policy['type'])
  if kind!='add'
   emit({{'method'=>'turn/started','params'=>{{'threadId'=>'thread','turn'=>{{'id'=>'next'}}}}}})
  end
  if m['method']=='thread/queue/start'
   result={{'turn'=>{{'id'=>'next'}}}}
  else
   result={{'queuedSubmission'=>{{'id'=>'q'}}}}
  end
 end
 emit({{'id'=>m['id'],'result'=>result}}) if m['id']
end
"#
                    );
                    let mut host = CodexAgentHost::spawn_with_engine(
                        CodexHostConfig {
                            cwd: tmp.path().to_str().unwrap().into(),
                            project: "fixture".into(),
                            lane: "chat".into(),
                            session_id: None,
                            recorder: Arc::new(super::super::host::NoopRecorder),
                        },
                        fixture(tmp.path(), &script),
                    );
                    let mut events = host.subscribe();
                    tokio::time::timeout(Duration::from_secs(5), async {
                        host.submit_with_permission("initial", previous)
                            .await
                            .unwrap();
                        loop {
                            if let EchoesEvent::CodexQueue { queue: Some(q), .. } =
                                events.recv().await.unwrap()
                                && q.ready
                                && (kind == "add" || q.turn_id.is_none())
                            {
                                break;
                            }
                        }
                        let action = if kind != "start" {
                            json!({"kind":"add","text":"queued","client_id":"client"})
                        } else {
                            json!({"kind":"start","id":"q"})
                        };
                        let result = host.control("thread", action, selected).await;
                        if matches!(outcome, "accepted" | "before_ack" | "unchanged") {
                            result.unwrap();
                            assert_eq!(
                                std::fs::read_to_string(tmp.path().join("queue-policy")).unwrap(),
                                case_policy(cwd, selected)["type"].as_str().unwrap(),
                                "{kind}"
                            );
                            // The active mode must survive changes in both directions.
                            assert_eq!(
                                host.effective_permission(),
                                Some(if kind == "add" { previous } else { selected })
                            );
                        } else {
                            assert!(result.is_err(), "{kind}/{outcome}");
                            assert!(
                                !tmp.path().join("queue-policy").exists(),
                                "{kind}/{outcome}: sent queue input"
                            );
                        }
                    })
                    .await
                    .unwrap();
                    host.stop();
                }
            }
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn native_input_images_queue_and_targeted_interrupt() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = fixture(
            tmp.path(),
            r#"
rows=[]; stops=0; finish=false
while line=STDIN.gets
 m=JSON.parse(line); p=m['params']; result={}
 case m['method']
 when 'initialize'
 when 'initialized'; next
 when 'thread/start'
  result={'thread'=>{'id'=>'thread'},'cwd'=>p['cwd'],'runtimeWorkspaceRoots'=>p['runtimeWorkspaceRoots'],
   'approvalPolicy'=>p['approvalPolicy'],'approvalsReviewer'=>p['approvalsReviewer'],
   'sandbox'=>{'type'=>'workspaceWrite','writableRoots'=>[],'networkAccess'=>false,'excludeTmpdirEnvVar'=>true,'excludeSlashTmp'=>true}}
 when 'turn/start'
  check(p['input'][1]=={'type'=>'image','url'=>'data:image/png;base64,aGVsbG8='})
  check(p['model']=='fixture' && p['effort']=='high')
  check(p['approvalPolicy']=='on-request' && p['approvalsReviewer']=='user' && p['sandboxPolicy']['type']=='workspaceWrite')
  emit({'id'=>m['id'],'result'=>{'turn'=>{'id'=>'turn'}}})
  emit({'method'=>'turn/started','params'=>{'threadId'=>'thread','turn'=>{'id'=>'turn'}}}); next
 when 'thread/queue/list'
  result={'data'=>rows,'nextCursor'=>nil}
  if finish
   finish=false
   emit({'method'=>'turn/completed','params'=>{'threadId'=>'thread','turn'=>{'id'=>'turn','status'=>'interrupted'}}})
  end
 when 'thread/settings/update'
  emit({'id'=>m['id'],'result'=>{}})
  emit({'method'=>'thread/settings/updated','params'=>{'threadId'=>'thread','threadSettings'=>p}}); next
 when 'thread/queue/add'
  check(p['clientUserMessageId']=='client')
  rows=[{'id'=>'q','clientUserMessageId'=>'client','input'=>p['input']}]; result={'queuedSubmission'=>rows[0]}
 when 'thread/queue/update'
  check(p['queuedSubmissionId']=='q'); rows[0]['input']=p['input']; result={'queuedSubmission'=>rows[0]}
 when 'thread/queue/reorder'; check(p['queuedSubmissionIds']==['q'])
 when 'thread/queue/delete'; check(p['queuedSubmissionId']=='q'); rows=[]; result={'deleted'=>true}
 when 'thread/queue/start'; check(p['queuedSubmissionId']=='q'); rows=[]; result={'turn'=>{'id'=>'next'}}
 when 'turn/interrupt'
  check(p=={'threadId'=>'thread','turnId'=>'turn'}); stops+=1
  if stops==1
   emit({'id'=>m['id'],'error'=>{'message'=>'retryable'}}); next
  end
  finish=true
 else; raise "unexpected #{m}"
 end
 emit({'id'=>m['id'],'result'=>result})
end
"#,
        );
        let mut host = CodexAgentHost::spawn_with_engine(
            CodexHostConfig {
                cwd: tmp.path().display().to_string(),
                project: "p".into(),
                lane: "chat".into(),
                session_id: None,
                recorder: Arc::new(super::super::host::NoopRecorder),
            },
            engine,
        );
        async fn ready(host: &CodexAgentHost) {
            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    if host.queue().ready {
                        break;
                    }
                    assert!(host.is_alive());
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
        }
        tokio::time::timeout(Duration::from_secs(10), async {
            host.submit_with_images(
                "describe",
                &json!([{"media_type":"image/png","data":"aGVsbG8="}]),
                CodexPermission::Standard,
                Some(CodexSelection {
                    model: "fixture".into(),
                    effort: "high".into(),
                }),
            )
            .await
            .unwrap();
            ready(&host).await;
            assert_eq!(host.queue().turn_id.as_deref(), Some("turn"));
            assert!(host.interrupt("other-thread", "turn").await.is_err());
            assert!(host.interrupt("thread", "old-turn").await.is_err());
            for action in [
                json!({"kind":"add","text":"waiting","client_id":"client"}),
                json!({"kind":"update","id":"q","text":"edited"}),
                json!({"kind":"reorder","ids":["q"]}),
                json!({"kind":"delete","id":"q"}),
            ] {
                host.control("thread", action, CodexPermission::Standard)
                    .await
                    .unwrap();
                ready(&host).await;
            }
            assert!(host.queue().items.is_empty());
            assert!(host.interrupt("thread", "turn").await.is_err());
            assert!(host.is_alive());
            assert_eq!(host.queue().turn_id.as_deref(), Some("turn"));
            host.interrupt("thread", "turn").await.unwrap();
            // Native acceptance is not a terminal event.
            assert_eq!(host.queue().turn_id.as_deref(), Some("turn"));
            host.control(
                "thread",
                json!({"kind":"refresh"}),
                CodexPermission::Standard,
            )
            .await
            .unwrap();
            ready(&host).await;
            assert!(host.queue().turn_id.is_none());
            assert!(host.interrupt("thread", "turn").await.is_err());
            host.control(
                "thread",
                json!({"kind":"add","text":"next input","client_id":"client"}),
                CodexPermission::Standard,
            )
            .await
            .unwrap();
            ready(&host).await;
            host.control(
                "thread",
                json!({"kind":"start","id":"q"}),
                CodexPermission::Standard,
            )
            .await
            .unwrap();
            ready(&host).await;
            assert_eq!(host.queue().turn_id.as_deref(), Some("next"));
            assert!(host.interrupt("thread", "turn").await.is_err());
        })
        .await
        .unwrap();
        let controller = host.controller();
        host.stop();
        assert!(!host.queue().ready);
        assert!(
            controller
                .control(
                    "thread",
                    json!({"kind":"interrupt","turn_id":"next"}),
                    CodexPermission::Standard
                )
                .await
                .is_err()
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn config_reads_pages_without_starting_thread() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = fixture(
            tmp.path(),
            r#"
while line=STDIN.gets
 m=JSON.parse(line); p=m['params']; result={}
 case m['method']
 when 'initialize'
 when 'initialized'; next
 when 'model/list'
  model=p['cursor'].nil? ? 'first' : 'second'
  result={'data'=>[{'model'=>model,'displayName'=>model,'defaultReasoningEffort'=>'high','supportedReasoningEfforts'=>[{'reasoningEffort'=>'high'}]}],'nextCursor'=>p['cursor'].nil? ? 'page2' : nil}
 when 'config/read'; result={'config'=>{'model'=>'second','model_reasoning_effort'=>'high'}}
 else; raise 'must not start a thread'
 end
 emit({'id'=>m['id'],'result'=>result})
end
"#,
        );
        let config = read_config_with_engine(tmp.path().to_str().unwrap(), engine)
            .await
            .unwrap();
        assert_eq!(config.models.len(), 2);
        assert_eq!(config.model.as_deref(), Some("second"));
        assert_eq!(config.effort.as_deref(), Some("high"));
        assert_eq!(
            selection_for_config(&config, None).unwrap().unwrap().model,
            "second"
        );
        assert!(
            selection_for_config(
                &config,
                Some(CodexSelection {
                    model: "removed".into(),
                    effort: "high".into()
                })
            )
            .is_err()
        );
        assert!(
            agent_chat_protocol::codex_settings::validate(
                &config.models,
                &CodexSelection {
                    model: "first".into(),
                    effort: "low".into()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn stale_selection_keeps_catalogue_for_recovery() {
        let mut config = CodexConfigView {
            model: Some("available".into()),
            effort: Some("high".into()),
            ..Default::default()
        };
        config
            .models
            .push(agent_chat_protocol::codex_settings::CodexModel {
                model: "available".into(),
                label: "Available".into(),
                efforts: vec!["high".into()],
                default_effort: "high".into(),
            });
        let saved = CodexSelection {
            model: "removed".into(),
            effort: "high".into(),
        };
        let view = settings_view(config, Some(saved.clone()));
        assert_eq!(view.models.len(), 1);
        assert_eq!(view.selection, Some(saved));
        assert!(view.error.is_some());
    }

    #[test]
    fn queue_pagination_rejects_duplicate_ids_and_cycles() {
        let mut read = QueueRead::new(1);
        let row = json!({"id":"q","clientUserMessageId":"client","input":[{"type":"text","text":"queued"}]});
        read.accept(&json!({"data":[row.clone()],"nextCursor":"next"}))
            .unwrap();
        assert!(
            read.accept(&json!({"data":[row],"nextCursor":null}))
                .is_err()
        );
        let mut read = QueueRead::new(1);
        read.accept(&json!({"data":[],"nextCursor":"next"}))
            .unwrap();
        assert!(
            read.accept(&json!({"data":[],"nextCursor":"next"}))
                .is_err()
        );
    }

    #[test]
    fn command_shape_for_fresh_turn() {
        let command = CodexEngine::default().command();
        let args: Vec<_> = command
            .as_std()
            .get_args()
            .map(|s| s.to_str().unwrap())
            .collect();
        assert_eq!(args, vec!["app-server", "--listen", "stdio://"]);
    }

    #[test]
    fn custom_executable_preserves_launch_overrides() {
        let engine = CodexEngine {
            executable: Some("/tmp/codex fixture".into()),
            overrides: vec!["mcp_servers.estimate.command=\"/tmp/tool path\"".into()],
        };
        let command = engine.command();
        assert_eq!(command.as_std().get_program(), "/tmp/codex fixture");
        let args: Vec<_> = command
            .as_std()
            .get_args()
            .map(|s| s.to_str().unwrap())
            .collect();
        assert_eq!(
            args,
            [
                "app-server",
                "--listen",
                "stdio://",
                "-c",
                "mcp_servers.estimate.command=\"/tmp/tool path\""
            ]
        );
    }

    #[tokio::test]
    #[ignore = "requires installed Codex CLI; no model or thread is started"]
    async fn real_codex_app_server_initializes() {
        let mut cmd = CodexEngine::default().command();
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = cmd.spawn().unwrap();
        let mut wire = Wire {
            stdin: child.stdin.take().unwrap(),
            lines: BufReader::new(child.stdout.take().unwrap()).lines(),
            next: 0,
        };
        let result = wire.call("initialize", json!({"clientInfo":{"name":"gfp-check","version":"1.0"},"capabilities":{"experimentalApi":true}})).await;
        let _ = child.kill().await;
        let _ = child.wait().await;
        assert!(result.unwrap().is_object());
    }
    #[test]
    fn mcp_and_rules_are_preserved_and_approval_is_human() {
        let mcp = super::super::mcp_local::inject(
            Path::new("/bin/gfp-estimate"),
            Path::new("/support"),
            Some(Path::new("/案件")),
        );
        let engine = CodexEngine::with_context(&mcp, "rules").unwrap();
        let cmd = engine.command();
        let args: Vec<_> = cmd
            .as_std()
            .get_args()
            .map(|s| s.to_string_lossy())
            .collect();
        assert!(
            args.iter()
                .any(|s| s.starts_with("mcp_servers.gfp-estimate="))
        );
        assert!(
            args.iter()
                .any(|s| s.starts_with("developer_instructions="))
        );
        let cfg = CodexHostConfig {
            cwd: "/案件/GFP".into(),
            project: "p".into(),
            lane: "chat".into(),
            session_id: Some("existing".into()),
            recorder: Arc::new(super::super::host::NoopRecorder),
        };
        let p = thread_params(&cfg, CodexPermission::Standard);
        assert_eq!(p["threadId"], "existing");
        assert_eq!(p["sandbox"], "workspace-write");
        assert_eq!(p["approvalsReviewer"], "user");
        assert_eq!(p["runtimeWorkspaceRoots"], json!(["/案件/GFP"]));
        let p = turn_params("existing", &cfg.cwd, "-hello", CodexPermission::Standard);
        assert_eq!(p["sandboxPolicy"]["writableRoots"], json!(["/案件/GFP"]));
    }

    // JSONL 実プロセス境界。モデル・認証・実案件に依存しない。
    #[cfg(unix)]
    #[tokio::test]
    async fn app_server_roundtrip_resume_questions_approval_and_interrupt() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let script = temp.path().join("app-server");
        std::fs::write(&script,r##"#!/usr/bin/ruby
require 'json'
STDOUT.sync=true
def emit(v); puts JSON.generate(v); end
def get
 loop do
  m=JSON.parse(STDIN.readline)
  if m['method']=='thread/queue/list'
   emit({'id'=>m['id'],'result'=>{'data'=>[],'nextCursor'=>nil}})
  else
   return m
  end
 end
end
def check(v); raise 'wire mismatch' unless v; end
m=get; check(m['method']=='initialize'); emit({'id'=>m['id'],'result'=>{}})
check(get['method']=='initialized')
m=get; check(m['method']=='thread/resume' && m['params']['threadId']=='existing' && m['params']['approvalsReviewer']=='user')
p=m['params']; check(p['runtimeWorkspaceRoots']==[p['cwd']])
emit({'id'=>m['id'],'result'=>{'thread'=>{'id'=>'existing'},'cwd'=>p['cwd'],'runtimeWorkspaceRoots'=>p['runtimeWorkspaceRoots'],
 'approvalPolicy'=>p['approvalPolicy'],'approvalsReviewer'=>p['approvalsReviewer'],
 'sandbox'=>{'type'=>'workspaceWrite','writableRoots'=>[],'networkAccess'=>false,'excludeTmpdirEnvVar'=>true,'excludeSlashTmp'=>true}}})
6.times do |idx|
 m=get; check(m['method']=='turn/start'); t="turn#{idx}"
 p=m['params']; check(p['runtimeWorkspaceRoots']==[p['cwd']])
 if p['sandboxPolicy']['type']=='workspaceWrite'
  check(p['sandboxPolicy']['excludeTmpdirEnvVar'] && p['sandboxPolicy']['excludeSlashTmp'])
 end
 emit({'id'=>m['id'],'result'=>{'turn'=>{'id'=>t}}})
 emit({'method'=>'turn/started','params'=>{'threadId'=>'existing','turn'=>{'id'=>t}}})
 p={'threadId'=>'existing','turnId'=>t,'itemId'=>'item'}
 if idx==0
  p['questions']=[{'id'=>'target','header'=>'対象','question'=>'図面は？','options'=>nil}]
  emit({'id'=>7,'method'=>'item/tool/requestUserInput','params'=>p})
  a=get; check(a['id']==7 && a['result']['answers']['target']['answers']==['平面図'])
  emit({'method'=>'turn/completed','params'=>{'threadId'=>'existing','turn'=>{'id'=>t,'status'=>'completed'}}})
 elsif idx==1
  p['command']='cat ../drawing.txt'; p['cwd']='/案件/GFP'
  emit({'id'=>'7','method'=>'item/commandExecution/requestApproval','params'=>p})
  a=get; check(a['id']=='7' && a['result']['decision']=='cancel')
  emit({'method'=>'turn/completed','params'=>{'threadId'=>'existing','turn'=>{'id'=>t,'status'=>'interrupted'}}})
 elsif idx==2
  p['questions']=[{'id'=>'target','header'=>'対象','question'=>'図面は？','options'=>nil}]
  emit({'id'=>'question-cancel','method'=>'item/tool/requestUserInput','params'=>p})
  a=get; check(a['id']=='question-cancel' && a['result']['answers']=={})
  m=get; check(m['method']=='turn/interrupt' && m['params']['turnId']==t)
  emit({'id'=>m['id'],'result'=>{}})
  emit({'method'=>'turn/completed','params'=>{'threadId'=>'existing','turn'=>{'id'=>t,'status'=>'interrupted'}}})
 else
  expected = idx==3 ? ['never','user','dangerFullAccess'] : ['on-request','user','workspaceWrite']
  check([m['params']['approvalPolicy'],m['params']['approvalsReviewer'],m['params']['sandboxPolicy']['type']]==expected)
  p.merge!({'serverName'=>'gfp-estimate','mode'=>'form','message'=>'Allow ListSessions?',
    '_meta'=>{'codex_approval_kind'=>'mcp_tool_call','tool_params'=>{}},
    'requestedSchema'=>{'type'=>'object','properties'=>{}}})
  emit({'id'=>'mcp','method'=>'mcpServer/elicitation/request','params'=>p})
  a=get; check(a=={'id'=>'mcp','result'=>{'action'=>['accept','decline','cancel'][idx-3]}})
  if idx==5
   m=get; check(m['method']=='turn/interrupt'); emit({'id'=>m['id'],'result'=>{}})
  end
  emit({'method'=>'turn/completed','params'=>{'threadId'=>'existing','turn'=>{'id'=>t,'status'=>'completed'}}})
 end
end
m=get; check(m['method']=='turn/start')
emit({'id'=>m['id'],'result'=>{'turn'=>{'id'=>'lost'}}})
emit({'method'=>'turn/started','params'=>{'threadId'=>'existing','turn'=>{'id'=>'lost'}}})
emit({'id'=>99,'method'=>'item/commandExecution/requestApproval','params'=>{'threadId'=>'existing','turnId'=>'lost','itemId'=>'lost-item','command'=>'echo lost'}})
# 未回答のまま通信を閉じる。
"##).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let cfg = CodexHostConfig {
            cwd: temp.path().display().to_string(),
            project: "p".into(),
            lane: "chat".into(),
            session_id: Some("existing".into()),
            recorder: Arc::new(super::super::host::NoopRecorder),
        };
        let mut host = CodexAgentHost::spawn_with_engine(
            cfg,
            CodexEngine {
                executable: Some(script),
                ..Default::default()
            },
        );
        let mut rx = host.subscribe();
        tokio::time::timeout(Duration::from_secs(15), async {
            for n in 0..6 {
                let mode = if n == 3 {
                    CodexPermission::FullAccess
                } else {
                    CodexPermission::Standard
                };
                host.submit_with_permission("hello", mode).await.unwrap();
                if mode == CodexPermission::FullAccess {
                    // フルアクセスの turn は積算 MCP の承認をカードにせず自動で accept する
                    // （偽サーバーが accept を受け取ったことを検査する）
                    loop {
                        match rx.recv().await.unwrap() {
                            EchoesEvent::CodexRequests { requests } => {
                                assert!(requests.is_empty(), "カードを出さない: {requests:?}");
                            }
                            EchoesEvent::TurnCompleted { .. } => break,
                            EchoesEvent::Error { message } => panic!("{message}"),
                            _ => {}
                        }
                    }
                    assert_eq!(host.effective_permission(), Some(mode));
                    assert!(host.requests().is_empty());
                    continue;
                }
                let id = loop {
                    match rx.recv().await.unwrap() {
                        EchoesEvent::CodexRequests { requests } if !requests.is_empty() => {
                            break requests[0].request_id.clone();
                        }
                        EchoesEvent::Error { message } => panic!("{message}"),
                        _ => {}
                    }
                };
                assert_eq!(host.effective_permission(), Some(mode));
                assert_eq!(host.requests()[0].request_id, id);
                assert!(host.respond("other-host", Response::Allow).await.is_err());
                let response = if n == 0 {
                    Response::Answer {
                        answers: std::collections::BTreeMap::from([(
                            "target".into(),
                            vec!["平面図".into()],
                        )]),
                    }
                } else if n == 4 {
                    Response::Deny
                } else {
                    Response::Cancel
                };
                host.respond(&id, response).await.unwrap();
                assert!(host.respond(&id, Response::Allow).await.is_err());
                loop {
                    match rx.recv().await.unwrap() {
                        EchoesEvent::TurnCompleted { session_id, .. } => {
                            assert_eq!(session_id, "existing");
                            break;
                        }
                        EchoesEvent::Error { message } => panic!("{message}"),
                        _ => {}
                    }
                }
                assert!(host.requests().is_empty());
            }
            host.submit("simulate disconnect").await.unwrap();
            let mut lost_request = None;
            loop {
                match rx.recv().await.unwrap() {
                    EchoesEvent::CodexRequests { requests } if !requests.is_empty() => {
                        lost_request = Some(requests[0].request_id.clone());
                    }
                    EchoesEvent::Error { .. } => break,
                    _ => {}
                }
            }
            assert!(lost_request.is_some());
            assert!(host.requests().is_empty());
            assert!(
                host.respond(&lost_request.unwrap(), Response::Allow)
                    .await
                    .is_err()
            );
        })
        .await
        .unwrap();
        host.stop();
        assert!(!host.is_alive());
    }
}

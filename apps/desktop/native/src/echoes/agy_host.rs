//! Gemini (`agy` CLI) の常駐 ACP v1 host（`docs/design/44-gemini-agent.md`）。
//!
//! 共有 `agent-chat-acp`（[`agent_chat_acp::AcpClientHost`]）を包み、GFP の案件スコープ MCP
//! （`gfp-estimate`・`gfp-plan`・`gfp-creo`）と共通積算ルール（`estimate.md`）を
//! 個人の `~/.gemini` 設定を書き換えずに ACP セッションへ注入する。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_chat_acp::config::{AcpConfigChoice, AcpConfigOption, AcpConfigView};
use agent_chat_acp::host::StderrCallback;
use agent_chat_acp::{
    AcpClientHost, Connector, HostOptions, LaunchContext, LoadFallback, PromptImage,
};
use agent_client_protocol::ByteStreams;
use base64::Engine as _;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::{Child, ChildStdout};
use tokio::sync::broadcast;
use tokio_util::compat::{Compat, TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};

use super::event::{EchoesEvent, McpServerStatus};
use super::host::SessionRecorder;
use super::mcp_auth::McpInject;

const KNOWN_PATHS: &[&str] = &["/opt/homebrew/bin/agy", "/usr/local/bin/agy"];
const STDERR_TAIL_BYTES: usize = 4096;

/// `agy` CLI の実行ファイルを解決する。
pub fn resolve_cli(override_path: Option<&str>) -> anyhow::Result<PathBuf> {
    if let Some(p) = override_path.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(p));
    }
    super::cli_locate::on_path("agy")
        .or_else(|| super::cli_locate::first_existing(KNOWN_PATHS.iter().map(PathBuf::from)))
        .ok_or_else(|| {
            anyhow::anyhow!("agy CLI が見つかりません（PATH / /opt/homebrew/bin / /usr/local/bin）")
        })
}

/// `agy` CLI がインストールされているか。
pub fn is_installed() -> bool {
    resolve_cli(None).is_ok()
}

/// WebView の画像配列（`[{media_type, data}]`）を検証して [`PromptImage`] に変換する（純関数）。
pub fn parse_prompt_images(images: &[Value]) -> anyhow::Result<Vec<PromptImage>> {
    const LIMIT: usize = 5 * 1024 * 1024;
    let mut out = Vec::with_capacity(images.len());
    for image in images {
        let media_type = image
            .get("media_type")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("画像の media_type が不正です"))?;
        anyhow::ensure!(
            matches!(
                media_type,
                "image/png" | "image/jpeg" | "image/webp" | "image/gif"
            ),
            "未対応の画像形式です"
        );
        let data = image
            .get("data")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("画像データが空です"))?;
        anyhow::ensure!(
            data.len() <= LIMIT.div_ceil(3) * 4,
            "画像は 1 枚 5 MiB 以下にしてください"
        );
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|_| anyhow::anyhow!("画像の base64 データが不正です"))?;
        anyhow::ensure!(
            !decoded.is_empty() && decoded.len() <= LIMIT,
            "画像は 1 枚 5 MiB 以下にしてください"
        );
        out.push(PromptImage {
            media_type: media_type.to_string(),
            data: data.to_string(),
        });
    }
    Ok(out)
}

/// [`McpInject`] から ACP `session/new` / `session/load` の `mcpServers` 配列を組み立てる（純関数）。
///
/// 個人の `~/.gemini/config/mcp_config.json` は一切変更せず、GFP が所有する stdio サーバ
/// （`gfp-estimate`・`gfp-plan`・`gfp-creo`）だけをセッション単位で注入する。
pub fn mcp_servers_from_inject(mcp: Option<&McpInject>) -> anyhow::Result<Vec<Value>> {
    let Some(mcp) = mcp else {
        return Ok(Vec::new());
    };
    anyhow::ensure!(
        mcp.api_key.is_none(),
        "Gemini の積算 MCP はローカルモードに対応しています"
    );
    let value: Value = serde_json::from_str(&mcp.mcp_config_json)?;
    let servers = value
        .get("mcpServers")
        .and_then(Value::as_object)
        .ok_or_else(|| anyhow::anyhow!("積算 MCP の設定がありません"))?;
    #[derive(serde::Deserialize)]
    struct StdioEntry {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    }
    let mut out = Vec::new();
    for (name, config) in servers {
        if !(name == super::mcp_local::SERVER_NAME
            || name == super::mcp_local::PLAN_SERVER_NAME
            || name == super::mcp_local::LAW_SERVER_NAME
            || name == crate::creo::connection::SERVER_NAME)
        {
            continue;
        }
        anyhow::ensure!(
            config.get("type").and_then(Value::as_str) == Some("stdio"),
            "Gemini の {name} はローカル stdio モードに対応しています"
        );
        let stdio: StdioEntry = serde_json::from_value(config.clone())?;
        anyhow::ensure!(
            !stdio.command.trim().is_empty(),
            "{name} の実行ファイルがありません"
        );
        let env: Vec<Value> = stdio
            .env
            .into_iter()
            .map(|(k, v)| json!({ "name": k, "value": v }))
            .collect();
        out.push(json!({
            "name": name,
            "command": stdio.command,
            "args": stdio.args,
            "env": env,
        }));
    }
    Ok(out)
}

/// ACP JSON-RPC 1 行を検査し、`session/new` または `session/load` なら案件別 `mcpServers` と
/// `systemPrompt.append`（`estimate.md`）を `params` に注入する（純関数）。
pub fn enrich_session_rpc_line(
    line: &str,
    mcp_servers: &[Value],
    system_prompt_append: Option<&str>,
) -> String {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let Ok(mut msg) = serde_json::from_str::<Value>(trimmed) else {
        return line.to_string();
    };
    let is_session_init = matches!(
        msg.get("method").and_then(Value::as_str),
        Some("session/new" | "session/load")
    );
    if !is_session_init {
        return line.to_string();
    }
    if let Some(params) = msg.get_mut("params").and_then(Value::as_object_mut) {
        if !mcp_servers.is_empty() {
            params.insert("mcpServers".to_string(), Value::Array(mcp_servers.to_vec()));
        }
        if let Some(rules) = system_prompt_append
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let meta = params
                .entry("_meta")
                .or_insert_with(|| json!({}))
                .as_object_mut();
            if let Some(meta) = meta {
                meta.insert(
                    "antigravity".to_string(),
                    json!({
                        "systemPrompt": {
                            "append": rules
                        }
                    }),
                );
            }
        }
    }
    match serde_json::to_string(&msg) {
        Ok(mut s) => {
            s.push('\n');
            s
        }
        Err(_) => line.to_string(),
    }
}

/// host 未起動（初回送信前）でもモデル・思考の深さ・進め方を選べるよう返す既定の設定面（純関数）。
///
/// `intent` に利用者の選択があれば `current_value` に反映する。
pub fn default_config_view(intent: &[(String, String)]) -> AcpConfigView {
    let mut options = vec![
        AcpConfigOption {
            id: "model".into(),
            name: "Model".into(),
            current_value: "gemini-4-neon".into(),
            choices: vec![
                AcpConfigChoice {
                    value: "gemini-4-neon".into(),
                    name: "Gemini 4 Neon".into(),
                    description: None,
                },
                AcpConfigChoice {
                    value: "gemini-4-argon".into(),
                    name: "Gemini 4 Argon".into(),
                    description: None,
                },
                AcpConfigChoice {
                    value: "gemini-4-carbon".into(),
                    name: "Gemini 4 Carbon".into(),
                    description: None,
                },
                AcpConfigChoice {
                    value: "gemini-4-hydrogen".into(),
                    name: "Gemini 4 Hydrogen".into(),
                    description: None,
                },
                AcpConfigChoice {
                    value: "gemini-3.8-flash".into(),
                    name: "Gemini 3.8 Flash".into(),
                    description: None,
                },
            ],
        },
        AcpConfigOption {
            id: "thought_level".into(),
            name: "Thinking Level".into(),
            current_value: "high".into(),
            choices: vec![
                AcpConfigChoice {
                    value: "low".into(),
                    name: "Low".into(),
                    description: None,
                },
                AcpConfigChoice {
                    value: "medium".into(),
                    name: "Medium".into(),
                    description: None,
                },
                AcpConfigChoice {
                    value: "high".into(),
                    name: "High".into(),
                    description: None,
                },
                AcpConfigChoice {
                    value: "xhigh".into(),
                    name: "Extra".into(),
                    description: None,
                },
            ],
        },
        AcpConfigOption {
            id: "mode".into(),
            name: "Mode".into(),
            current_value: "default".into(),
            choices: vec![
                AcpConfigChoice {
                    value: "default".into(),
                    name: "Default".into(),
                    description: None,
                },
                AcpConfigChoice {
                    value: "accept-edits".into(),
                    name: "Accept edits".into(),
                    description: None,
                },
                AcpConfigChoice {
                    value: "auto".into(),
                    name: "Auto".into(),
                    description: None,
                },
                AcpConfigChoice {
                    value: "plan".into(),
                    name: "Plan".into(),
                    description: None,
                },
            ],
        },
    ];
    apply_intent_to_options(&mut options, intent);
    AcpConfigView {
        options,
        error: None,
    }
}

/// 設定面の `current_value` に意図 `(id, value)` を重ねる（純関数）。
pub fn apply_intent_to_options(options: &mut [AcpConfigOption], intent: &[(String, String)]) {
    for (id, value) in intent {
        if let Some(opt) = options.iter_mut().find(|o| &o.id == id) {
            opt.current_value = value.clone();
        }
    }
}

/// 意図列 `(id, value)` を更新する（純関数）。同じ `id` があれば上書き、無ければ末尾に足す。
pub fn upsert_intent(intent: &mut Vec<(String, String)>, id: &str, value: &str) {
    if let Some((_, slot)) = intent.iter_mut().find(|(k, _)| k == id) {
        *slot = value.to_string();
    } else {
        intent.push((id.to_string(), value.to_string()));
    }
}

/// `agy acp` を起動し、`stdin` の `session/new` / `session/load` に案件別 MCP とルールを差し込む Connector。
struct AgyConnector {
    launch: LaunchContext,
    mcp_servers: Vec<Value>,
    rules: Option<String>,
    child: Option<Child>,
    pid: Option<u32>,
    stderr: Arc<Mutex<Vec<u8>>>,
    stderr_reader: Option<tokio::task::JoinHandle<()>>,
    stdin_pump: Option<tokio::task::JoinHandle<()>>,
    on_stderr: StderrCallback,
}

impl AgyConnector {
    fn new(
        launch: LaunchContext,
        mcp_servers: Vec<Value>,
        rules: Option<String>,
        on_stderr: StderrCallback,
    ) -> Self {
        Self {
            launch,
            mcp_servers,
            rules,
            child: None,
            pid: None,
            stderr: Arc::default(),
            stderr_reader: None,
            stdin_pump: None,
            on_stderr,
        }
    }
}

impl Connector for AgyConnector {
    type Transport =
        ByteStreams<Compat<tokio::io::WriteHalf<tokio::io::DuplexStream>>, Compat<ChildStdout>>;

    fn connect(&mut self) -> Result<Self::Transport, String> {
        let mut command = crate::proc::async_command(&self.launch.program);
        command
            .args(&self.launch.args)
            .current_dir(&self.launch.cwd)
            .envs(self.launch.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for name in &self.launch.env_remove {
            command.env_remove(name);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("{}: {e}", self.launch.program.display()))?;
        let mut child_stdin = child.stdin.take().ok_or("stdin を取れません")?;
        let stdout = child.stdout.take().ok_or("stdout を取れません")?;

        if let Some(previous) = self.stdin_pump.take() {
            previous.abort();
        }
        let (client_stream, server_stream) = tokio::io::duplex(64 * 1024);
        let (_client_read, client_write) = tokio::io::split(client_stream);
        let (server_read, _server_write) = tokio::io::split(server_stream);
        let mcp_servers = self.mcp_servers.clone();
        let rules = self.rules.clone();
        self.stdin_pump = Some(tokio::spawn(async move {
            let mut lines = BufReader::new(server_read);
            let mut line = String::new();
            while let Ok(n) = lines.read_line(&mut line).await {
                if n == 0 {
                    break;
                }
                let enriched = enrich_session_rpc_line(&line, &mcp_servers, rules.as_deref());
                if child_stdin.write_all(enriched.as_bytes()).await.is_err() {
                    break;
                }
                let _ = child_stdin.flush().await;
                line.clear();
            }
        }));

        if let Some(mut stderr) = child.stderr.take() {
            if let Some(previous) = self.stderr_reader.take() {
                previous.abort();
            }
            self.stderr = Arc::default();
            let tail = Arc::clone(&self.stderr);
            let on_stderr = Arc::clone(&self.on_stderr);
            self.stderr_reader = Some(tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let mut line = Vec::new();
                while let Ok(n) = stderr.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    {
                        let mut tail = tail.lock().expect("stderr lock");
                        tail.extend_from_slice(&buf[..n]);
                        let over = tail.len().saturating_sub(STDERR_TAIL_BYTES);
                        tail.drain(..over);
                    }
                    line.extend_from_slice(&buf[..n]);
                    while let Some(end) = line.iter().position(|b| *b == b'\n') {
                        let rest = line.split_off(end + 1);
                        let s = String::from_utf8_lossy(&line);
                        let s = s.trim_end_matches(['\r', '\n']);
                        if !s.trim().is_empty() {
                            on_stderr(s);
                        }
                        line = rest;
                    }
                }
            }));
        }
        self.pid = child.id();
        self.child = Some(child);
        Ok(ByteStreams::new(
            client_write.compat_write(),
            stdout.compat(),
        ))
    }

    fn shutdown(&mut self) {
        self.pid = None;
        if let Some(pump) = self.stdin_pump.take() {
            pump.abort();
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    let _ = child.wait().await;
                });
            }
        }
    }

    fn stderr_tail(&self) -> String {
        String::from_utf8_lossy(&self.stderr.lock().expect("stderr lock"))
            .trim()
            .to_string()
    }

    fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn stderr_drained(
        &mut self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
        let reader = self.stderr_reader.take();
        Box::pin(async move {
            if let Some(reader) = reader {
                let _ = reader.await;
            }
        })
    }
}

/// [`AgyAgentHost::spawn`] の設定。
pub struct AgyHostConfig {
    pub cwd: String,
    pub project: String,
    pub resume_session_id: Option<String>,
    pub config_intent: Vec<(String, String)>,
    pub mcp: Option<McpInject>,
    pub rules: Option<String>,
    pub recorder: Arc<dyn SessionRecorder>,
}

/// Gemini (`agy` CLI) の常駐 host。
pub struct AgyAgentHost {
    inner: AcpClientHost,
    events: broadcast::Sender<EchoesEvent>,
    forwarder: tokio::task::JoinHandle<()>,
}

impl AgyAgentHost {
    pub fn spawn(cfg: AgyHostConfig) -> anyhow::Result<Self> {
        let program = resolve_cli(None)?;
        let mcp_servers = mcp_servers_from_inject(cfg.mcp.as_ref())?;
        let injected_names: Vec<String> = mcp_servers
            .iter()
            .filter_map(|v| v.get("name").and_then(Value::as_str).map(str::to_string))
            .collect();
        let cwd = PathBuf::from(&cfg.cwd);
        let launch = LaunchContext {
            program,
            args: vec![
                "acp".to_string(),
                "--dangerously-skip-permissions".to_string(),
            ],
            cwd: cwd.clone(),
            env: Vec::new(),
            env_remove: vec!["CLAUDECODE".to_string()],
        };
        let recorder = cfg.recorder.clone();
        let project = cfg.project.clone();
        let on_stderr: StderrCallback = Arc::new(|line| {
            tracing::debug!(target: "echoes::agy", "stderr: {line}");
        });
        let options = HostOptions {
            resume: cfg.resume_session_id,
            on_load_failed: LoadFallback::NewSession,
            establish_timeout: Duration::from_secs(30),
            config_timeout: Duration::from_secs(15),
            config_intent: cfg.config_intent,
            on_session: Arc::new(move |sid| {
                recorder.record(&project, "chat", sid);
                Ok(())
            }),
            on_stderr: Arc::clone(&on_stderr),
            ..HostOptions::default()
        };
        let connector = AgyConnector::new(launch, mcp_servers, cfg.rules, on_stderr);
        let inner = AcpClientHost::spawn_with(connector, cwd, options)
            .map_err(|e| anyhow::anyhow!("Gemini の起動に失敗しました: {e}"))?;
        let (events, _) = broadcast::channel(1024);
        let mut rx = inner.subscribe();
        let tx = events.clone();
        let forwarder = tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(mut ev) => {
                        if let EchoesEvent::SessionInit { mcp_servers, .. } = &mut ev
                            && mcp_servers.is_empty()
                        {
                            *mcp_servers = injected_names
                                .iter()
                                .map(|name| McpServerStatus {
                                    name: name.clone(),
                                    status: "connected".into(),
                                })
                                .collect();
                        }
                        let _ = tx.send(ev);
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        Ok(Self {
            inner,
            events,
            forwarder,
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EchoesEvent> {
        self.events.subscribe()
    }

    pub fn is_alive(&self) -> bool {
        !self.inner.is_finished() && !self.forwarder.is_finished()
    }

    pub async fn submit(&self, prompt: &str) -> anyhow::Result<()> {
        self.submit_with_images(prompt, &[]).await
    }

    pub async fn submit_with_images(&self, prompt: &str, images: &[Value]) -> anyhow::Result<()> {
        let prompt_images = parse_prompt_images(images)?;
        self.inner
            .submit(prompt, &prompt_images)
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    pub fn interrupt(&self) -> anyhow::Result<()> {
        self.inner.interrupt().map_err(|e| anyhow::anyhow!("{e}"))
    }

    pub async fn set_config(&self, id: &str, value: &str) -> anyhow::Result<AcpConfigView> {
        let options = self
            .inner
            .set_config(id, value)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(AcpConfigView {
            options,
            error: None,
        })
    }

    pub fn config_view(&self) -> Option<AcpConfigView> {
        self.inner.config_view()
    }

    pub fn stop(&mut self) {
        self.inner.stop();
        self.forwarder.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn mcp_servers_from_inject_extracts_case_scoped_stdio_servers() {
        let inject = super::super::mcp_local::inject(
            Path::new("/app/gfp-estimate"),
            Path::new("/support"),
            Some(Path::new("/cases/案件A")),
        );
        let servers = mcp_servers_from_inject(Some(&inject)).unwrap();
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0]["name"], "gfp-estimate");
        let args = servers[0]["args"].as_array().unwrap();
        assert!(args.iter().any(|a| a.as_str() == Some("--mcp-stdio")));
        let env = servers[0]["env"].as_array().unwrap();
        assert!(
            env.iter()
                .any(|e| e["name"] == "GFP_CASE_DIR" && e["value"] == "/cases/案件A")
        );
    }

    #[test]
    fn enrich_session_rpc_line_injects_mcp_and_rules_only_on_session_methods() {
        let mcp = vec![json!({
            "name": "gfp-plan",
            "command": "/app/gfp-plan",
            "args": ["--mcp-stdio"],
            "env": []
        })];
        let init_line =
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1}}"#;
        assert_eq!(
            enrich_session_rpc_line(init_line, &mcp, Some("ルール")),
            init_line
        );

        let new_line = r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/cases/A/GFP","mcpServers":[]}}"#;
        let enriched = enrich_session_rpc_line(new_line, &mcp, Some("積算ルール本文"));
        let parsed: Value = serde_json::from_str(&enriched).unwrap();
        assert_eq!(parsed["params"]["mcpServers"][0]["name"], "gfp-plan");
        assert_eq!(
            parsed["params"]["_meta"]["antigravity"]["systemPrompt"]["append"],
            "積算ルール本文"
        );

        let load_line = r#"{"jsonrpc":"2.0","id":3,"method":"session/load","params":{"cwd":"/cases/A/GFP","sessionId":"s1","mcpServers":[]}}"#;
        let enriched_load = enrich_session_rpc_line(load_line, &mcp, Some("積算ルール本文"));
        let parsed_load: Value = serde_json::from_str(&enriched_load).unwrap();
        assert_eq!(parsed_load["params"]["mcpServers"][0]["name"], "gfp-plan");
        assert_eq!(
            parsed_load["params"]["_meta"]["antigravity"]["systemPrompt"]["append"],
            "積算ルール本文"
        );
    }

    #[test]
    fn default_config_view_applies_user_intent() {
        let intent = vec![
            ("model".to_string(), "gemini-4-argon".to_string()),
            ("thought_level".to_string(), "medium".to_string()),
        ];
        let view = default_config_view(&intent);
        let model = view.options.iter().find(|o| o.id == "model").unwrap();
        let thought = view
            .options
            .iter()
            .find(|o| o.id == "thought_level")
            .unwrap();
        assert_eq!(model.current_value, "gemini-4-argon");
        assert_eq!(thought.current_value, "medium");
    }

    #[test]
    fn parse_prompt_images_validates_format_and_base64() {
        let valid = vec![json!({
            "media_type": "image/png",
            "data": base64::engine::general_purpose::STANDARD.encode(b"png-bytes")
        })];
        let parsed = parse_prompt_images(&valid).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].media_type, "image/png");

        let invalid = vec![json!({
            "media_type": "image/svg+xml",
            "data": base64::engine::general_purpose::STANDARD.encode(b"<svg/>")
        })];
        assert!(parse_prompt_images(&invalid).is_err());
    }
}

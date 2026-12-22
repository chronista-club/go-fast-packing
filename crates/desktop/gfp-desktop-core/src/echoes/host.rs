use std::process::Stdio;
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Child;
use tokio::sync::broadcast;

use super::event::EchoesEvent;
use super::mcp_auth::McpInject;
use super::translate::EchoesTranslator;

pub trait SessionRecorder: Send + Sync + std::fmt::Debug {
    fn record(&self, project: &str, lane: &str, session_id: &str);

    /// 記録済み session id を破棄する（turn-scoped engine の resume 空振り自己修復用、claude は no-op）。
    fn clear(&self, _project: &str, _lane: &str) {}
}

#[derive(Debug, Default, Clone)]
pub struct NoopRecorder;

impl SessionRecorder for NoopRecorder {
    fn record(&self, _project: &str, _lane: &str, _session_id: &str) {}
}

#[derive(Debug, Clone)]
pub struct EchoesHostConfig {
    pub cwd: String,
    pub project: String,
    pub lane: String,
    pub resume_session_id: Option<String>,
    pub model: Option<String>,
    pub claude_cli_path: Option<String>,
    pub policy: super::policy::PathPolicy,
    pub system_prompt_file: Option<std::path::PathBuf>,
    pub mcp: Option<McpInject>,
    pub permission_mode: String,
    pub recorder: Arc<dyn SessionRecorder>,
}

pub fn mcp_cli_args(mcp: Option<&McpInject>) -> Vec<String> {
    match mcp {
        Some(m) => vec!["--mcp-config".to_string(), m.mcp_config_json.clone()],
        None => Vec::new(),
    }
}

pub const DEFAULT_PERMISSION_MODE: &str = "auto";

pub const PERMISSION_MODES: [&str; 7] = [
    "auto",
    "acceptEdits",
    "manual",
    "plan",
    "bypassPermissions",
    "default",
    "dontAsk",
];

pub fn sanitize_permission_mode(mode: &str) -> String {
    if PERMISSION_MODES.contains(&mode) {
        mode.to_string()
    } else {
        tracing::warn!(target: "echoes", "未知の permission mode {mode:?} → {DEFAULT_PERMISSION_MODE}");
        DEFAULT_PERMISSION_MODE.to_string()
    }
}

pub fn sandbox_settings_json() -> Option<String> {
    sandbox_settings_json_for(std::env::consts::OS)
}

/// Claude Code の sandbox は Windows 非対応・Linux は bubblewrap 等が要るため、`failIfUnavailable: true` は macOS 限定で注入する。
pub fn sandbox_settings_json_for(os: &str) -> Option<String> {
    if os != "macos" {
        return None;
    }
    Some(
        serde_json::json!({
            "sandbox": {
                "enabled": true,
                "allowUnsandboxedCommands": false,
                "failIfUnavailable": true
            }
        })
        .to_string(),
    )
}

pub fn system_prompt_cli_args(file: Option<&std::path::Path>) -> Vec<String> {
    match file {
        Some(p) => vec![
            "--append-system-prompt-file".to_string(),
            p.to_string_lossy().to_string(),
        ],
        None => Vec::new(),
    }
}

// 未指定時は auto (classifier 判定) に落ちて承認要求が届かなくなるため stdio 経路と mode を常に明示する。
pub fn permission_cli_args(mode: &str) -> Vec<String> {
    vec![
        "--permission-prompt-tool".to_string(),
        "stdio".to_string(),
        "--permission-mode".to_string(),
        sanitize_permission_mode(mode),
    ]
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(tag = "behavior", rename_all = "snake_case")]
pub enum PermissionDecision {
    Allow {
        #[serde(default)]
        updated_permissions: Vec<serde_json::Value>,
    },
    Deny {
        message: String,
    },
}

fn control_response_json(request_id: &str, decision: &PermissionDecision) -> String {
    let inner = match decision {
        PermissionDecision::Allow {
            updated_permissions,
        } if updated_permissions.is_empty() => serde_json::json!({ "behavior": "allow" }),
        PermissionDecision::Allow {
            updated_permissions,
        } => serde_json::json!({
            "behavior": "allow",
            "updatedPermissions": updated_permissions,
        }),
        PermissionDecision::Deny { message } => serde_json::json!({
            "behavior": "deny",
            "message": message,
        }),
    };
    serde_json::json!({
        "type": "control_response",
        "response": { "subtype": "success", "request_id": request_id, "response": inner },
    })
    .to_string()
}

fn control_error_json(request_id: &str, message: &str) -> String {
    serde_json::json!({
        "type": "control_response",
        "response": { "subtype": "error", "request_id": request_id, "error": message },
    })
    .to_string()
}

fn set_permission_mode_json(request_id: &str, mode: &str) -> String {
    serde_json::json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": "set_permission_mode", "mode": mode },
    })
    .to_string()
}

pub struct EchoesAgentHost {
    child: Child,
    /// stdin は Arc — 3 経路から書く: `submit`（プロンプト）/ `respond_permission`・
    /// `set_permission_mode`（C3、`&self`）/ **stdout ポンプの安全弁**（答えられない
    /// control_request の error 終端）。Mutex で直列化して交錯を防ぐ。
    stdin: Arc<tokio::sync::Mutex<tokio::process::ChildStdin>>,
    event_tx: broadcast::Sender<EchoesEvent>,
    pid: Option<u32>,
}

impl EchoesAgentHost {
    pub fn spawn(config: EchoesHostConfig) -> anyhow::Result<Self> {
        let claude_path = super::claude_path::resolve(config.claude_cli_path.as_deref());
        let mut cmd = crate::proc::async_command(&claude_path);
        cmd.envs(std::env::vars());
        if !config.cwd.is_empty() {
            cmd.current_dir(&config.cwd);
        }

        cmd.arg("-p")
            .arg("--input-format")
            .arg("stream-json")
            .arg("--output-format")
            .arg("stream-json")
            .arg("--include-partial-messages")
            .arg("--verbose");

        cmd.args(permission_cli_args(&config.permission_mode));
        cmd.args(system_prompt_cli_args(config.system_prompt_file.as_deref()));

        if let Some(ref model) = config.model {
            cmd.arg("--model").arg(model);
        }
        if let Some(json) = sandbox_settings_json() {
            cmd.arg("--settings").arg(json);
        }
        if let Some(ref sid) = config.resume_session_id {
            cmd.arg("--resume").arg(sid);
        }
        cmd.args(mcp_cli_args(config.mcp.as_ref()));

        cmd.stdin(Stdio::piped());
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());
        cmd.kill_on_drop(true);

        tracing::info!(
            "EchoesAgentHost spawn (project={}, lane={}, resume={:?})",
            config.project,
            config.lane,
            config.resume_session_id.as_deref().unwrap_or("new")
        );

        let mut child = cmd.spawn().map_err(|e| {
            anyhow::anyhow!("headless claude の起動に失敗（PATH に claude があるか確認）: {e}")
        })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("stdin のキャプチャに失敗"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("stdout のキャプチャに失敗"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| anyhow::anyhow!("stderr のキャプチャに失敗"))?;

        let stdin = Arc::new(tokio::sync::Mutex::new(stdin));

        let (event_tx, _rx) = broadcast::channel::<EchoesEvent>(256);

        let tx = event_tx.clone();
        let project = config.project.clone();
        let lane = config.lane.clone();
        let recorder = config.recorder.clone();
        let pump_stdin = stdin.clone();
        let spawned_mode = sanitize_permission_mode(&config.permission_mode);
        let pump_policy = config.policy.clone();
        tokio::spawn(async move {
            let mut translator = EchoesTranslator::new();
            let reader = BufReader::new(stdout);
            let mut lines = reader.lines();
            tracing::info!(target: "echoes", "permission mode: {spawned_mode}");
            let _ = tx.send(EchoesEvent::PermissionMode { mode: spawned_mode });
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(rid) = super::translate::unanswerable_control_request(&line) {
                    tracing::warn!(
                        target: "echoes",
                        "未対応 control_request を error で終端（request_id={rid}）"
                    );
                    let json = control_error_json(
                        &rid,
                        "this control_request subtype is not supported by gfp-app",
                    );
                    if let Err(e) = write_line_to(&pump_stdin, &json).await {
                        tracing::warn!(target: "echoes", "control error 応答の送信に失敗: {e}");
                    }
                    continue;
                }
                for event in translator.ingest(&line) {
                    if let EchoesEvent::SessionInit { session_id, .. } = &event {
                        recorder.record(&project, &lane, session_id);
                    }
                    if let EchoesEvent::PermissionRequest {
                        request_id,
                        tool_name,
                        input,
                        ..
                    } = &event
                    {
                        if let Some(decision) =
                            super::policy::decide(tool_name, input, &pump_policy)
                        {
                            let verdict = match &decision {
                                PermissionDecision::Allow { .. } => "allow",
                                PermissionDecision::Deny { .. } => "deny",
                            };
                            tracing::info!(
                                target: "echoes",
                                "permission auto-{verdict}: tool={tool_name} request_id={request_id} (policy)"
                            );
                            let json = control_response_json(request_id, &decision);
                            if let Err(e) = write_line_to(&pump_stdin, &json).await {
                                tracing::warn!(target: "echoes", "policy 応答の送信に失敗: {e}");
                            }
                            continue;
                        }
                        tracing::info!(
                            target: "echoes",
                            "permission request: tool={tool_name} request_id={request_id} (card)"
                        );
                    }
                    let _ = tx.send(event);
                }
            }
            tracing::debug!("EchoesAgentHost stdout ポンプ終了（project={project}, lane={lane}）");
            let _ = tx.send(EchoesEvent::Error {
                message: "エンジンとの接続が途絶しました（メッセージ送信で再起動します）"
                    .to_string(),
            });
        });

        let lane_err = config.lane.clone();
        tokio::spawn(async move {
            let reader = BufReader::new(stderr);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::warn!("headless claude stderr (lane={lane_err}): {line}");
            }
        });

        let pid = child.id();
        Ok(Self {
            child,
            stdin,
            event_tx,
            pid,
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EchoesEvent> {
        self.event_tx.subscribe()
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub async fn submit(&self, prompt: &str) -> anyhow::Result<()> {
        write_line_to(&self.stdin, &user_message_json(prompt)).await
    }

    pub async fn respond_permission(
        &self,
        request_id: &str,
        decision: &PermissionDecision,
    ) -> anyhow::Result<()> {
        tracing::info!(
            target: "echoes",
            "permission response: request_id={request_id} decision={}",
            match decision {
                PermissionDecision::Allow {
                    updated_permissions,
                } if updated_permissions.is_empty() => "allow",
                PermissionDecision::Allow { .. } => "allow+session",
                PermissionDecision::Deny { .. } => "deny",
            }
        );
        write_line_to(&self.stdin, &control_response_json(request_id, decision)).await
    }

    pub async fn set_permission_mode(&self, mode: &str) -> anyhow::Result<()> {
        let mode = sanitize_permission_mode(mode);
        let request_id = uuid::Uuid::now_v7().to_string();
        write_line_to(&self.stdin, &set_permission_mode_json(&request_id, &mode)).await?;
        let _ = self.event_tx.send(EchoesEvent::PermissionMode { mode });
        Ok(())
    }

    /// engine プロセスを停止する（drop でも kill_on_drop が効くが、明示停止用）。
    pub async fn stop(&mut self) -> anyhow::Result<()> {
        self.child.kill().await?;
        Ok(())
    }
}

async fn write_line_to(
    stdin: &tokio::sync::Mutex<tokio::process::ChildStdin>,
    json: &str,
) -> anyhow::Result<()> {
    let mut stdin = stdin.lock().await;
    stdin.write_all(json.as_bytes()).await?;
    stdin.write_all(b"\n").await?;
    stdin.flush().await?;
    Ok(())
}

fn user_message_json(text: &str) -> String {
    serde_json::json!({
        "type": "user",
        "message": {
            "role": "user",
            "content": [{ "type": "text", "text": text }]
        }
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_settings_close_every_hole() {
        let json = sandbox_settings_json_for("macos").expect("macOS では注入する");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["sandbox"]["enabled"], true);
        assert_eq!(
            v["sandbox"]["allowUnsandboxedCommands"], false,
            "escape hatch は閉じる"
        );
        assert_eq!(
            v["sandbox"]["failIfUnavailable"], true,
            "静かな退化を許さない"
        );
    }

    #[test]
    fn sandbox_is_only_injected_on_macos() {
        assert!(sandbox_settings_json_for("windows").is_none());
        assert!(sandbox_settings_json_for("linux").is_none());
        assert!(sandbox_settings_json_for("macos").is_some());
    }

    #[test]
    fn system_prompt_args_only_when_file_given() {
        assert!(system_prompt_cli_args(None).is_empty());
        let p = std::path::Path::new(
            "/Users/x/Library/Application Support/works.gfp.app/rules/estimate.md",
        );
        assert_eq!(
            system_prompt_cli_args(Some(p)),
            vec![
                "--append-system-prompt-file".to_string(),
                "/Users/x/Library/Application Support/works.gfp.app/rules/estimate.md".to_string(),
            ]
        );
    }

    #[test]
    fn permission_cli_args_always_wires_stdio() {
        assert_eq!(
            permission_cli_args("manual"),
            vec![
                "--permission-prompt-tool".to_string(),
                "stdio".to_string(),
                "--permission-mode".to_string(),
                "manual".to_string(),
            ]
        );
    }

    #[test]
    fn unknown_permission_mode_falls_back_to_default() {
        assert_eq!(sanitize_permission_mode("manual"), "manual");
        assert_eq!(
            sanitize_permission_mode("bypassPermissions"),
            "bypassPermissions"
        );
        assert_eq!(sanitize_permission_mode(""), DEFAULT_PERMISSION_MODE);
        assert_eq!(sanitize_permission_mode("YOLO"), DEFAULT_PERMISSION_MODE);
        for m in PERMISSION_MODES {
            assert_eq!(sanitize_permission_mode(m), m);
        }
    }

    #[test]
    fn default_permission_mode_is_not_bypass() {
        assert_eq!(DEFAULT_PERMISSION_MODE, "auto");
        assert!(PERMISSION_MODES.contains(&DEFAULT_PERMISSION_MODE));
    }

    #[test]
    fn control_response_json_covers_three_decisions() {
        let once = control_response_json(
            "rid-1",
            &PermissionDecision::Allow {
                updated_permissions: vec![],
            },
        );
        let v: serde_json::Value = serde_json::from_str(&once).unwrap();
        assert_eq!(v["type"], "control_response");
        assert_eq!(v["response"]["subtype"], "success");
        assert_eq!(v["response"]["request_id"], "rid-1");
        assert_eq!(v["response"]["response"]["behavior"], "allow");
        assert!(v["response"]["response"]["updatedPermissions"].is_null());

        let always = control_response_json(
            "rid-2",
            &PermissionDecision::Allow {
                updated_permissions: vec![serde_json::json!({
                    "type": "addRules",
                    "rules": [{"toolName": "Bash"}],
                    "behavior": "allow",
                    "destination": "session",
                })],
            },
        );
        let v: serde_json::Value = serde_json::from_str(&always).unwrap();
        let ups = &v["response"]["response"]["updatedPermissions"];
        assert_eq!(ups[0]["destination"], "session");
        assert_eq!(ups[0]["rules"][0]["toolName"], "Bash");

        let denied = control_response_json(
            "rid-3",
            &PermissionDecision::Deny {
                message: "この図面フォルダは触らないで".to_string(),
            },
        );
        let v: serde_json::Value = serde_json::from_str(&denied).unwrap();
        assert_eq!(v["response"]["response"]["behavior"], "deny");
        assert_eq!(
            v["response"]["response"]["message"],
            "この図面フォルダは触らないで"
        );
    }

    #[test]
    fn control_error_json_uses_error_arm() {
        let v: serde_json::Value =
            serde_json::from_str(&control_error_json("rid-x", "not supported")).unwrap();
        assert_eq!(v["response"]["subtype"], "error");
        assert_eq!(v["response"]["request_id"], "rid-x");
        assert_eq!(v["response"]["error"], "not supported");
    }

    #[test]
    fn set_permission_mode_json_is_a_control_request() {
        let v: serde_json::Value =
            serde_json::from_str(&set_permission_mode_json("rid-m", "manual")).unwrap();
        assert_eq!(v["type"], "control_request");
        assert_eq!(v["request_id"], "rid-m");
        assert_eq!(v["request"]["subtype"], "set_permission_mode");
        assert_eq!(v["request"]["mode"], "manual");
    }

    #[test]
    fn permission_decision_deserializes_from_ipc_shape() {
        let allow: PermissionDecision = serde_json::from_str(r#"{"behavior":"allow"}"#).unwrap();
        assert!(matches!(
            allow,
            PermissionDecision::Allow { ref updated_permissions } if updated_permissions.is_empty()
        ));
        let always: PermissionDecision = serde_json::from_str(
            r#"{"behavior":"allow","updated_permissions":[{"type":"addRules"}]}"#,
        )
        .unwrap();
        assert!(matches!(
            always,
            PermissionDecision::Allow { ref updated_permissions } if updated_permissions.len() == 1
        ));
        let deny: PermissionDecision =
            serde_json::from_str(r#"{"behavior":"deny","message":"やめて"}"#).unwrap();
        assert!(matches!(deny, PermissionDecision::Deny { ref message } if message == "やめて"));
    }

    #[test]
    fn mcp_cli_args_only_when_injected() {
        assert!(mcp_cli_args(None).is_empty());
        let inj = McpInject {
            mcp_config_json: "{\"mcpServers\":{}}".into(),
        };
        let args = mcp_cli_args(Some(&inj));
        assert_eq!(
            args,
            vec![
                "--mcp-config".to_string(),
                "{\"mcpServers\":{}}".to_string()
            ]
        );
    }

    #[test]
    fn user_message_json_is_valid_stream_json() {
        let json = user_message_json("こんにちは");
        let v: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(v["type"], "user");
        assert_eq!(v["message"]["role"], "user");
        assert_eq!(v["message"]["content"][0]["type"], "text");
        assert_eq!(v["message"]["content"][0]["text"], "こんにちは");
    }

    #[test]
    fn user_message_json_escapes_quotes_and_newlines() {
        let tricky = "say \"hi\"\nnext\tline \\ end";
        let json = user_message_json(tricky);
        assert!(
            !json.contains('\n'),
            "serialized JSON は 1 行（生改行なし）"
        );
        let v: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(v["message"]["content"][0]["text"], tricky);
    }

    #[tokio::test]
    #[ignore = "requires claude CLI + subscription"]
    async fn echoes_host_roundtrip() {
        use std::time::Duration;

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host = EchoesAgentHost::spawn(EchoesHostConfig {
            cwd: tmp.path().to_string_lossy().to_string(),
            project: "gfp-test".to_string(),
            lane: "spike".to_string(),
            resume_session_id: None,
            model: Some("haiku".to_string()),
            claude_cli_path: None,
            policy: super::super::policy::PathPolicy::none(),
            system_prompt_file: None,
            permission_mode: DEFAULT_PERMISSION_MODE.to_string(),
            mcp: None,
            recorder: std::sync::Arc::new(NoopRecorder),
        })
        .expect("spawn host");

        let mut rx = host.subscribe();
        host.submit("Reply with exactly: PONG")
            .await
            .expect("submit");

        let mut got_init = false;
        let mut text = String::new();
        let mut got_done = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_secs(90), rx.recv()).await {
                Ok(Ok(ev)) => match ev {
                    EchoesEvent::SessionInit { session_id, .. } => {
                        assert!(!session_id.is_empty());
                        got_init = true;
                    }
                    EchoesEvent::MessageChunk { text: t } => text.push_str(&t),
                    EchoesEvent::TurnCompleted { .. } => {
                        got_done = true;
                        break;
                    }
                    EchoesEvent::Error { message } => panic!("engine error: {message}"),
                    _ => {}
                },
                _ => break,
            }
        }
        host.stop().await.ok();

        assert!(got_init, "SessionInit を受信");
        assert!(got_done, "TurnCompleted を受信");
        assert!(
            text.to_uppercase().contains("PONG"),
            "本文に PONG を含む: {text:?}"
        );
    }
}

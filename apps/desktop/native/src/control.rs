//! Unison `"control"` チャネル（`gfp-app-control.kdl`、spec/design 46）。
//!
//! 起動中の `gfp-app` がローカルループバック（既定 `[::1]:0`）で `unison::ProtocolServer` を立ち上げ、
//! KDL プロトコルスキーマ `gfp-app-control.kdl` に基づく `"control"` チャネルを公開する。
//! バインドしたアドレスは `<app_support>/unison-control.addr` に書き出され、
//! `gfp-app --control <Method> [<json_payload>]`（`unison::ProtocolClient`）から呼び出せる。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, anyhow, bail};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use unison::{ProtocolClient, ProtocolServer, UnisonChannel};

use crate::echoes::workspace;

/// バインド先を上書きする環境変数（既定 `[::1]:0`）。
pub const ENV_CONTROL_LISTEN: &str = "GFP_CONTROL_LISTEN";
/// クライアント接続先を上書きする環境変数。
pub const ENV_CONTROL_ADDR: &str = "GFP_CONTROL_ADDR";
/// `<app_support>/unison-control.addr` のファイル名。
pub const ADDR_FILE_NAME: &str = "unison-control.addr";
/// Unison チャネル名。
pub const CHANNEL_NAME: &str = "control";

/// `"control"` チャネルが受けるリクエストを `app.rs` 側へ渡すメッセージ。
pub struct ControlCall {
    pub method: String,
    pub payload: Value,
    pub reply: oneshot::Sender<Result<Value, String>>,
}

pub type ControlSender = mpsc::UnboundedSender<ControlCall>;
pub type ControlReceiver = mpsc::UnboundedReceiver<ControlCall>;

/// `<app_support>/unison-control.addr` のパス。
pub fn addr_file_path(support_root: &Path) -> PathBuf {
    support_root.join(ADDR_FILE_NAME)
}

/// ループバックアドレスかを検査する（純関数）。外部公開（`0.0.0.0` や `[::]` 等）は拒否する。
pub fn is_loopback_listen_addr(addr: &str) -> bool {
    let trimmed = addr.trim();
    trimmed.starts_with("[::1]:")
        || trimmed.starts_with("127.0.0.1:")
        || trimmed.starts_with("localhost:")
}

/// Unison `"control"` サーバーを起動し、バインドしたアドレスを `<support_root>/unison-control.addr` に記録する。
pub async fn spawn_server(
    support_root: &Path,
    tx: ControlSender,
) -> anyhow::Result<unison::ServerHandle> {
    let listen_addr = std::env::var(ENV_CONTROL_LISTEN)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "[::1]:0".to_string());
    if !is_loopback_listen_addr(&listen_addr) {
        bail!(
            "{ENV_CONTROL_LISTEN} はループバックアドレス（[::1]:<port> または 127.0.0.1:<port>）のみ許可されます: {listen_addr}"
        );
    }

    let server =
        ProtocolServer::with_identity("gfp-app", env!("CARGO_PKG_VERSION"), "works.gfp.app");
    server
        .enable_discovery(include_str!("../gfp-app-control.kdl"))
        .await
        .map_err(|e| anyhow!("gfp-app-control.kdl の登録に失敗: {e}"))?;

    server
        .register_channel(CHANNEL_NAME, move |_ctx, stream| {
            let tx = tx.clone();
            async move {
                let channel = Arc::new(UnisonChannel::new(stream));
                while let Ok(msg) = channel.recv().await {
                    let payload: Value =
                        serde_json::from_slice(&msg.payload).unwrap_or_else(|_| json!({}));
                    let method = msg.method.clone();
                    let (reply_tx, reply_rx) = oneshot::channel();
                    let outcome = if tx
                        .send(ControlCall {
                            method: method.clone(),
                            payload,
                            reply: reply_tx,
                        })
                        .is_err()
                    {
                        Err("GFP アプリ本体の制御ループが終了しています".to_string())
                    } else {
                        match reply_rx.await {
                            Ok(res) => res,
                            Err(_) => Err("制御リクエストの応答が中断されました".to_string()),
                        }
                    };
                    let response_val = match outcome {
                        Ok(v) => v,
                        Err(e) => json!({ "error": e }),
                    };
                    if channel
                        .send_response(msg.id, &method, &response_val)
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Ok(())
            }
        })
        .await;

    let server = Arc::new(server);
    let handle = server
        .listener(&listen_addr)
        .spawn()
        .await
        .map_err(|e| anyhow!("Unison control サーバーの起動に失敗 ({listen_addr}): {e}"))?;
    let bound = handle.local_addr().to_string();
    if let Err(e) = std::fs::create_dir_all(support_root)
        .and_then(|_| std::fs::write(addr_file_path(support_root), format!("{bound}\n")))
    {
        tracing::warn!(target: "control", "unison-control.addr の書き出しに失敗: {e}");
    } else {
        tracing::info!(target: "control", "Unison control チャネル起動: {bound}");
    }
    Ok(handle)
}

/// Unison `"control"` クライアントで 1 リクエストを送受信する。
pub async fn call_remote(addr: &str, method: &str, payload: &Value) -> anyhow::Result<Value> {
    let client = ProtocolClient::insecure_localhost()
        .map_err(|e| anyhow!("Unison クライアントの初期化に失敗: {e}"))?;
    client
        .connect(addr.trim())
        .await
        .map_err(|e| anyhow!("起動中の GFP.app ({addr}) へ接続できません: {e}"))?;
    let channel = client
        .open_channel(CHANNEL_NAME)
        .await
        .map_err(|e| anyhow!("Unison '{CHANNEL_NAME}' チャネルを開けません: {e}"))?;
    let resp: Value = channel
        .request(method, payload)
        .await
        .map_err(|e| anyhow!("Unison '{method}' リクエストに失敗: {e}"))?;
    Ok(resp)
}

/// `gfp-app --control <Method> [<json_payload>]` の CLI エントリポイント。
pub fn run_cli(args: &[String]) -> anyhow::Result<()> {
    let Some(method) = args.first().map(String::as_str) else {
        bail!(
            "usage: gfp-app --control <Status|OpenCase|Attach|Navigate|Submit> ['{{\"key\":\"value\"}}']"
        );
    };
    let payload: Value = match args.get(1) {
        Some(raw) if !raw.trim().is_empty() => {
            serde_json::from_str(raw).with_context(|| format!("JSON 引数の解析に失敗: {raw}"))?
        }
        _ => json!({}),
    };
    let addr = std::env::var(ENV_CONTROL_ADDR)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::fs::read_to_string(addr_file_path(&workspace::root()))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .ok_or_else(|| {
            anyhow!(
                "起動中の GFP.app の Unison アドレスが見つかりません（{}）。GFP.app を起動してから実行してください。",
                addr_file_path(&workspace::root()).display()
            )
        })?;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let resp = rt.block_on(call_remote(&addr, method, &payload))?;
    println!("{}", serde_json::to_string_pretty(&resp)?);
    if resp.get("error").is_some() {
        std::process::exit(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_guard_rejects_wildcard_or_remote_addresses() {
        assert!(is_loopback_listen_addr("[::1]:0"));
        assert!(is_loopback_listen_addr("127.0.0.1:40090"));
        assert!(is_loopback_listen_addr("localhost:0"));
        assert!(!is_loopback_listen_addr("0.0.0.0:40090"));
        assert!(!is_loopback_listen_addr("[::]:40090"));
        assert!(!is_loopback_listen_addr("192.168.1.10:40090"));
    }

    #[tokio::test]
    async fn unison_control_channel_roundtrips_kdl_schema_requests() {
        let tmp = tempfile::tempdir().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel::<ControlCall>();
        let handle = spawn_server(tmp.path(), tx).await.unwrap();
        let saved_addr = std::fs::read_to_string(addr_file_path(tmp.path()))
            .unwrap()
            .trim()
            .to_string();
        assert!(!saved_addr.is_empty());

        tokio::spawn(async move {
            while let Some(call) = rx.recv().await {
                let res = match call.method.as_str() {
                    "Status" => Ok(json!({
                        "active_project_id": "proj-1",
                        "projects": [{"id": "proj-1", "name": "青葉様邸新築工事"}]
                    })),
                    "OpenCase" => Ok(json!({
                        "project_id": "proj-1",
                        "reused": false,
                        "case_dir": call.payload["case_dir"],
                    })),
                    other => Err(format!("unknown method: {other}")),
                };
                let _ = call.reply.send(res);
            }
        });

        let status = call_remote(&saved_addr, "Status", &json!({}))
            .await
            .unwrap();
        assert_eq!(status["active_project_id"], "proj-1");

        let opened = call_remote(
            &saved_addr,
            "OpenCase",
            &json!({"case_dir": "/tmp/aoba", "name": "青葉様邸"}),
        )
        .await
        .unwrap();
        assert_eq!(opened["project_id"], "proj-1");
        assert_eq!(opened["case_dir"], "/tmp/aoba");

        let unknown = call_remote(&saved_addr, "Unknown", &json!({}))
            .await
            .unwrap();
        assert!(
            unknown["error"]
                .as_str()
                .unwrap()
                .contains("unknown method")
        );

        handle.shutdown().await.unwrap();
    }
}

//! GFPが管理するCreo接続のstdio adapter。argv/env/平文ファイルにはtokenを載せない。
use super::{
    connection::{SERVER_NAME, Service},
    *,
};
use crate::echoes::mcp_auth::McpInject;
use std::io::{BufRead, Write};

pub fn inject(mcp: &mut Option<McpInject>, executable: &Path, connection_id: &str) -> Result<()> {
    let mut value = match mcp {
        Some(mcp) => serde_json::from_str(&mcp.mcp_config_json)?,
        None => json!({"mcpServers":{}}),
    };
    value["mcpServers"][SERVER_NAME] = json!({"type":"stdio","command":executable,
        "args":["--creo-mcp-stdio"],"env":{"GFP_CREO_CONNECTION_ID":connection_id}});
    match mcp {
        Some(mcp) => mcp.mcp_config_json = value.to_string(),
        None => {
            *mcp = Some(McpInject {
                api_key: None,
                mcp_config_json: value.to_string(),
            })
        }
    };
    Ok(())
}
pub fn run() -> Result<()> {
    let connection_id =
        std::env::var("GFP_CREO_CONNECTION_ID").map_err(|_| anyhow!("Creoの接続IDがありません"))?;
    let service = Service::new()?;
    tokio::runtime::Runtime::new()?.block_on(serve(
        &service,
        &connection_id,
        std::io::stdin().lock(),
        std::io::stdout().lock(),
    ))
}
pub(super) async fn serve(
    service: &Service,
    connection_id: &str,
    mut input: impl BufRead,
    mut output: impl Write,
) -> Result<()> {
    let mut remote = service.remote();
    loop {
        let mut raw = String::new();
        let mut bounded = std::io::Read::take(&mut input, 8 * 1024 * 1024 + 1);
        if bounded.read_line(&mut raw)? == 0 {
            break;
        }
        ensure!(raw.len() <= 8 * 1024 * 1024, "MCP要求が大きすぎます");
        let mut message: Value = match serde_json::from_str(&raw) {
            Ok(message) => message,
            Err(_) => {
                writeln!(
                    output,
                    "{}",
                    json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Invalid JSON"}})
                )?;
                output.flush()?;
                continue;
            }
        };
        if message["method"] == "initialize" {
            // このadapterはsampling/elicitation/rootsを提供しない。
            message["params"]["capabilities"] = json!({});
        }
        let result = async {
            let token = service.access_token_for(connection_id).await?;
            remote.send(&token, &message).await
        }
        .await;
        let reply=match result {
            Ok(reply)=>reply,
            Err(error)=>message.get("id").map(|id|json!({"jsonrpc":"2.0","id":id,"error":{"code":-32001,"message":error.to_string()}})),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

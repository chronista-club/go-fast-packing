// 設計記録: MCP取消通知が抽出futureに届き、保存へ進まないこと。
use super::*;
use rmcp::ServiceExt;
use std::{path::PathBuf, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

struct ReleaseOnDrop(PathBuf);
impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::write(self.0.with_extension("release"), b"");
    }
}

async fn cancelled_extraction(method: &str, inline: bool) {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("hang.pdf");
    let payload = format!("GFP_TEST_HANG:{}", pdf.display());
    std::fs::write(&pdf, &payload).unwrap();
    let cleanup = ReleaseOnDrop(pdf.clone());
    let store = Arc::new(
        EstimateSessionStore::open(dir.path().join("sessions.json"))
            .await
            .unwrap(),
    );
    let session = store
        .create("existing", vec![], vec![], vec![])
        .await
        .unwrap();
    let before = std::fs::read(dir.path().join("sessions.kdl")).unwrap();
    let mcp = EstimateMcp::new(
        store,
        super::super::new_event_bus(),
        dir.path().join("docs"),
        true,
        None,
        None,
    );
    let (server, client) = tokio::io::duplex(64 * 1024);
    let server = tokio::spawn(async move { mcp.serve(server).await.unwrap().waiting().await });
    let (read, mut write) = tokio::io::split(client);
    let mut read = BufReader::new(read);
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"pdf-cancel-test","version":"1"}
    }});
    write
        .write_all(format!("{init}\n").as_bytes())
        .await
        .unwrap();
    let mut line = String::new();
    tokio::time::timeout(Duration::from_secs(5), read.read_line(&mut line))
        .await
        .unwrap()
        .unwrap();
    let init: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert!(init.get("result").is_some(), "{init}");
    write
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
        .await
        .unwrap();

    let arguments = if method == "CreateSession" {
        json!({"pdf_paths":[pdf],"project_name":"cancelled"})
    } else if inline {
        use base64::Engine;
        json!({"session_id":session.id,"pdf_base64":base64::engine::general_purpose::STANDARD.encode(payload.as_bytes()),"filename":"hang.pdf"})
    } else {
        json!({"session_id":session.id,"pdf_path":pdf,"filename":"hang.pdf"})
    };
    let request = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":method,"arguments":arguments}});
    write
        .write_all(format!("{request}\n").as_bytes())
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !pdf.with_extension("started").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("extraction child did not start");
    let worker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(pdf.with_extension("started")).unwrap()).unwrap();
    let input = PathBuf::from(worker["input"].as_str().unwrap());
    let output = PathBuf::from(worker["output"].as_str().unwrap());
    let cancel = json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2,"reason":"user cancelled"}});
    write
        .write_all(format!("{cancel}\n").as_bytes())
        .await
        .unwrap();
    let reclaimed = tokio::time::timeout(Duration::from_secs(2), async {
        while output.exists() || (inline && input.exists()) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .is_ok();
    // MCP spec: 取消済みの requestId=2 に対する応答はサーバー側で抑制されるため、
    // 後続の tools/list (id=3) が即座に応答され、抽出がブロックせずサーバが生存していることを検証する。
    let probe = json!({"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}});
    write
        .write_all(format!("{probe}\n").as_bytes())
        .await
        .unwrap();
    line.clear();
    let response = tokio::time::timeout(Duration::from_secs(2), read.read_line(&mut line)).await;
    // 失敗時もfixtureを解放し、残ったrequestを終わらせてから検証する。
    drop(cleanup);
    write.shutdown().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        reclaimed,
        "MCPの取消通知で120秒を待たずに抽出を中止し、協調終了させずにworkerを回収して入力・出力tempを解放する"
    );
    assert!(
        response.is_ok(),
        "取消後に後続リクエストへ応答できる（取消済みの requestId=2 の応答は MCP 仕様に従い送出されない）"
    );
    let response: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(response["id"], 3);
    assert!(response["result"]["tools"].is_array(), "{response}");
    assert_eq!(
        std::fs::read(dir.path().join("sessions.kdl")).unwrap(),
        before,
        "取消されたPDFを保存しない"
    );
    assert!(
        !dir.path().join("docs").exists(),
        "取消された原本を受け入れない"
    );
    assert_eq!(
        std::fs::read_to_string(pdf).unwrap(),
        payload,
        "ローカル原本は保持する"
    );
}

#[tokio::test]
async fn create_session_honors_mcp_cancellation_during_extraction() {
    cancelled_extraction("CreateSession", false).await;
}

#[tokio::test]
async fn add_document_honors_mcp_cancellation_during_extraction() {
    cancelled_extraction("AddDocument", false).await;
}

#[tokio::test]
async fn inline_add_document_cancellation_reclaims_its_upload() {
    cancelled_extraction("AddDocument", true).await;
}

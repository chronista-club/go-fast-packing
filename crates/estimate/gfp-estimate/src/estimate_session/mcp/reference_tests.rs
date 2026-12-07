// 設計記録: 人見積の読取は積算の入力資料へ混入させない。
use super::*;
use rmcp::ServiceExt;
#[cfg(unix)]
use sha2::Digest as _;
use std::{path::Path, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};

const REFERENCE: &str = "GFP/reference/123/estimate.pdf";

struct Client {
    read: BufReader<ReadHalf<DuplexStream>>,
    write: WriteHalf<DuplexStream>,
    task: tokio::task::JoinHandle<()>,
    id: u32,
}

impl Client {
    async fn start(mcp: EstimateMcp) -> Self {
        let (server, client) = tokio::io::duplex(256 * 1024);
        let task = tokio::spawn(async move {
            mcp.serve(server).await.unwrap().waiting().await.unwrap();
        });
        let (read, write) = tokio::io::split(client);
        let mut client = Self {
            read: BufReader::new(read),
            write,
            task,
            id: 0,
        };
        let init = client
            .request(
                "initialize",
                json!({
                    "protocolVersion":"2024-11-05", "capabilities":{},
                    "clientInfo":{"name":"reference-reader-test","version":"1"}
                }),
            )
            .await;
        assert!(init.get("result").is_some(), "{init}");
        client
            .write
            .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
            .await
            .unwrap();
        client
    }

    async fn request(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        self.id += 1;
        let request = json!({"jsonrpc":"2.0", "id":self.id, "method":method, "params":params});
        self.write
            .write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
        loop {
            let mut line = String::new();
            let n = tokio::time::timeout(Duration::from_secs(15), self.read.read_line(&mut line))
                .await
                .unwrap()
                .unwrap();
            assert_ne!(n, 0, "MCP transport closed");
            let response: serde_json::Value = serde_json::from_str(&line).unwrap();
            if response["id"] == self.id {
                return response;
            }
        }
    }

    async fn call(&mut self, tool: &str, input: serde_json::Value) -> serde_json::Value {
        self.request("tools/call", json!({"name":tool,"arguments":input}))
            .await
    }

    async fn close(mut self) {
        self.write.shutdown().await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), self.task)
            .await
            .unwrap()
            .unwrap();
    }
}

#[cfg(unix)]
fn text_value(response: &serde_json::Value) -> serde_json::Value {
    assert!(
        response.get("error").is_none(),
        "registered reference reader required: {response}"
    );
    assert_ne!(response["result"]["isError"], true, "{response}");
    let text = response["result"]["content"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "text")
        .unwrap()["text"]
        .as_str()
        .unwrap();
    serde_json::from_str(text).unwrap()
}

fn assert_error(response: &serde_json::Value, message: &str) {
    assert!(
        response.get("error").is_none(),
        "tool must reject its input: {response}"
    );
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert!(
        response.to_string().contains(message),
        "expected {message}: {response}"
    );
}

fn pdf_bytes() -> Vec<u8> {
    let stream = "BT /F1 12 Tf 30 240 Td (ITEM) Tj 130 0 Td (QTY) Tj 80 0 Td (PRICE) Tj ET\nBT /F1 12 Tf 30 210 Td (DOOR) Tj 130 0 Td (2) Tj 80 0 Td (10000) Tj ET\nBT /F1 12 Tf 30 30 Td (FOOTER) Tj ET\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()),
    ];
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = pdf.len();
    pdf.push_str("xref\n0 6\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.push_str(&format!("{offset:010} 00000 n \n"));
    }
    pdf.push_str(&format!(
        "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    ));
    pdf.into_bytes()
}

async fn setup(
    root: &Path,
    local: bool,
    attached: bool,
) -> (
    Client,
    Arc<EstimateSessionStore>,
    tokio::sync::broadcast::Receiver<serde_json::Value>,
) {
    std::fs::create_dir_all(root.join("GFP/reference/123")).unwrap();
    std::fs::write(root.join(REFERENCE), pdf_bytes()).unwrap();
    std::fs::write(
        root.join("GFP/sources.json"),
        br#"{"version":1,"snapshots":[]}"#,
    )
    .unwrap();
    let store = Arc::new(
        EstimateSessionStore::open(root.join("sessions.json"))
            .await
            .unwrap(),
    );
    store
        .create("independent estimate", vec![], vec![], vec![])
        .await
        .unwrap();
    let events = super::super::new_event_bus();
    let receiver = events.subscribe();
    let case = attached.then(|| super::super::case_sources::CaseSources::new(root.to_path_buf()));
    let mcp = EstimateMcp::new(store.clone(), events, root.join("docs"), local, case, None);
    (Client::start(mcp).await, store, receiver)
}

#[cfg(unix)]
#[tokio::test]
async fn reference_table_and_image_do_not_register_or_modify_estimate_data() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut client, store, mut events) = setup(tmp.path(), true, true).await;
    let store_before = std::fs::read(tmp.path().join("sessions.kdl")).unwrap();
    let sources_before = std::fs::read(tmp.path().join("GFP/sources.json")).unwrap();
    let reply = client
        .call(
            "ExtractReferenceTable",
            json!({
                "reference_path":REFERENCE, "page":1, "x0":0, "y0":"0.0", "x1":1, "y1":0.6
            }),
        )
        .await;
    let table = text_value(&reply);
    assert_eq!(table["reference"]["path"], REFERENCE);
    assert_eq!(table["reference"]["page"], 1);
    assert_eq!(table["reference"]["comparison_only"], true);
    assert!(table.get("source_ref").is_none());
    assert!(table["reference"].get("document_id").is_none());
    let cells = table["table"]["rows"].to_string();
    assert!(cells.contains("DOOR") && cells.contains("10000"), "{table}");
    assert!(
        !cells.contains("FOOTER"),
        "requested crop must be respected: {table}"
    );
    let hash = table["reference"]["sha256"].as_str().unwrap();
    assert_eq!(hash, hex::encode(sha2::Sha256::digest(pdf_bytes())));
    let image = client
        .call(
            "RenderReferenceRegion",
            json!({
                "reference_path":REFERENCE, "expected_sha256":hash, "page":1,
                "x0":0.0, "y0":0.0, "x1":1.0, "y1":0.6, "dpi":72
            }),
        )
        .await;
    let metadata = text_value(&image);
    assert_eq!(metadata["reference"]["sha256"], hash);
    assert_eq!(metadata["reference"]["comparison_only"], true);
    assert!(metadata.get("source_ref").is_none());
    let block = image["result"]["content"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "image")
        .unwrap();
    let png = base64::engine::general_purpose::STANDARD
        .decode(block["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 400);
    assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 180);
    // server を閉じると最後の sender が drop され Closed になるため、接続中に無通知を確かめる。
    let event = events.try_recv();
    assert!(
        matches!(
            event,
            Err(tokio::sync::broadcast::error::TryRecvError::Empty)
        ),
        "unexpected event: {event:?}"
    );
    client.close().await;
    assert_eq!(
        std::fs::read(tmp.path().join("sessions.kdl")).unwrap(),
        store_before
    );
    assert_eq!(
        std::fs::read(tmp.path().join("GFP/sources.json")).unwrap(),
        sources_before
    );
    assert_eq!(
        std::fs::read(tmp.path().join(REFERENCE)).unwrap(),
        pdf_bytes()
    );
    assert!(!tmp.path().join("docs").exists());
    drop(store);
}

#[tokio::test]
async fn reference_reader_rejects_invalid_paths_and_regions() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut client, _, _) = setup(tmp.path(), true, true).await;
    for path in [
        "",
        "../secret.pdf",
        "/tmp/secret.pdf",
        "GFP/reference/123/../../secret.pdf",
        "GFP/reference-other/x.pdf",
        "drawings/input.pdf",
        "GFP\\reference\\123\\estimate.pdf",
        "GFP/reference/123/note.txt",
    ] {
        let response = client
            .call(
                "ExtractReferenceTable",
                json!({"reference_path":path,"page":1}),
            )
            .await;
        assert_error(&response, "reference");
    }
    for input in [
        json!({"reference_path":REFERENCE,"page":0}),
        json!({"reference_path":REFERENCE,"page":1,"x0":0.1}),
        json!({"reference_path":REFERENCE,"page":1,"x0":0.8,"y0":0,"x1":0.2,"y1":1}),
        json!({"reference_path":REFERENCE,"page":1,"x0":0,"y0":0,"x1":2,"y1":1}),
    ] {
        let response = client.call("ExtractReferenceTable", input).await;
        assert_error(&response, "ページ");
    }
    client.close().await;
}

#[tokio::test]
#[rstest::rstest]
#[case("ExtractReferenceTable")]
#[case("RenderReferenceRegion")]
async fn reference_reader_rejects_pages_outside_poppler_range(#[case] tool: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let (mut client, _, _) = setup(tmp.path(), true, true).await;
    for page in [u32::MAX, i32::MAX as u32 + 1] {
        let response = client
            .call(tool, json!({"reference_path":REFERENCE,"page":page}))
            .await;
        assert_eq!(
            response["result"]["isError"], true,
            "{tool} must reject page {page} instead of returning another page"
        );
        assert_error(&response, "ページ番号");
    }
    client.close().await;
}

#[tokio::test]
async fn reference_reader_requires_local_mode_and_an_attached_case() {
    for (local, attached, message) in [(false, true, "stdio"), (true, false, "案件フォルダ")]
    {
        let tmp = tempfile::tempdir().unwrap();
        let (mut client, _, _) = setup(tmp.path(), local, attached).await;
        for tool in ["ExtractReferenceTable", "RenderReferenceRegion"] {
            assert_error(
                &client
                    .call(tool, json!({"reference_path":REFERENCE,"page":1}))
                    .await,
                message,
            );
        }
        client.close().await;
    }
}

#[cfg(unix)]
#[tokio::test]
async fn reference_image_refuses_a_different_pdf_version() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut client, _, _) = setup(tmp.path(), true, true).await;
    let response = client
        .call(
            "RenderReferenceRegion",
            json!({
                "reference_path":REFERENCE,"page":1,"expected_sha256":"0".repeat(64)
            }),
        )
        .await;
    assert_error(&response, "sha256");
    client.close().await;
}

#[cfg(unix)]
#[tokio::test]
async fn reference_reader_never_follows_leaf_or_parent_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let (mut client, _, _) = setup(tmp.path(), true, true).await;
    std::fs::write(outside.path().join("secret.pdf"), pdf_bytes()).unwrap();
    std::os::unix::fs::symlink(
        tmp.path().join(REFERENCE),
        tmp.path().join("GFP/reference/same-case.pdf"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("secret.pdf"),
        tmp.path().join("GFP/reference/outside.pdf"),
    )
    .unwrap();
    std::os::unix::fs::symlink(outside.path(), tmp.path().join("GFP/reference/link")).unwrap();
    for path in [
        "GFP/reference/same-case.pdf",
        "GFP/reference/outside.pdf",
        "GFP/reference/link/secret.pdf",
    ] {
        for tool in ["ExtractReferenceTable", "RenderReferenceRegion"] {
            assert_error(
                &client
                    .call(tool, json!({"reference_path":path,"page":1}))
                    .await,
                "シンボリックリンク",
            );
        }
    }
    client.close().await;
}

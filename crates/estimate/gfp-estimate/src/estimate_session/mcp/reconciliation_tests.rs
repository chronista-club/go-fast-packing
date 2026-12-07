//! B2: 設計記録
use super::*;

#[tokio::test]
async fn mcpで記録と明細の対応を編集し読み直しで照合する() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sessions.json");
    let store = Arc::new(EstimateSessionStore::open(path.clone()).await.unwrap());
    let doc = serde_json::from_value(
        json!({"id": "doc", "filename": "架空図面.pdf", "extract": {},
        "is_primary": true, "uploaded_at": "2026-01-01T00:00:00Z"}),
    )
    .unwrap();
    let item = serde_json::from_value(
        json!({"id": "item", "name": "ホイストクレーン", "category": "設備",
        "quantity": 1.0, "unit": "台", "unit_price": 100, "source": "manual"}),
    )
    .unwrap();
    let s = store
        .create("MCP検証", vec![doc], vec![item], vec![])
        .await
        .unwrap();
    let events = super::super::new_event_bus();
    let mut receiver = events.subscribe();
    let mcp = EstimateMcp::new(
        store.clone(),
        events,
        tmp.path().join("docs"),
        true,
        None,
        None,
    );
    let reading = json!({"source": {"document_id": "doc", "page": 1, "drawing_no": "A-010"},
        "method": "vision", "text": "クレーンは本工事", "certainty": "clear"});
    let reply = mcp
        .update_session(Parameters(UpdateSessionInput {
            session_id: s.id.clone(),
            patch: serde_json::from_value(
                json!({"reconciliation": {"action": "add", "expected_revision": 1,
            "name": "クレーン本体", "drawings": [reading.clone()],
            "scope": [{"reading": reading, "status": "included"}]}}),
            )
            .unwrap(),
        }))
        .await;
    assert!(matches!(reply, ToolReply::Success(_)), "{reply}");
    let value: serde_json::Value = serde_json::from_str(&reply).unwrap();
    let id = value["reconciliation"][0]["id"].as_str().unwrap();
    assert_eq!(receiver.try_recv().unwrap()["revision"], 2);
    let before = std::fs::read(path.with_extension("kdl")).unwrap();
    let reply = mcp
        .get_session(Parameters(SessionIdInput {
            session_id: s.id.clone(),
        }))
        .await;
    let value: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert!(
        value["session"]["flags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["check"] == "scope_item_missing")
    );
    assert_eq!(std::fs::read(path.with_extension("kdl")).unwrap(), before);

    let reply = mcp
        .update_session(Parameters(UpdateSessionInput {
            session_id: s.id.clone(),
            patch: serde_json::from_value(json!({"reconciliation": {"action": "update", "id": id,
            "expected_revision": 2, "item_ids": ["item"]}}))
            .unwrap(),
        }))
        .await;
    assert!(matches!(reply, ToolReply::Success(_)), "{reply}");
    assert!(
        !store
            .get(&s.id)
            .await
            .unwrap()
            .flags
            .iter()
            .any(|f| f.check == "scope_item_missing")
    );
    let reply = mcp
        .update_item(Parameters(UpdateItemInput {
            session_id: s.id.clone(),
            item_id: "item".into(),
            patch: serde_json::from_value(json!({"name": "ホイストクレーン（仕様変更）"})).unwrap(),
        }))
        .await;
    assert!(matches!(reply, ToolReply::Success(_)));
    assert!(
        store
            .get(&s.id)
            .await
            .unwrap()
            .flags
            .iter()
            .any(|f| f.check == "reconciliation_reference")
    );
    let before = std::fs::read(path.with_extension("kdl")).unwrap();
    let stale = mcp
        .update_session(Parameters(UpdateSessionInput {
            session_id: s.id.clone(),
            patch: serde_json::from_value(json!({"reconciliation": {"action": "delete", "id": id,
            "expected_revision": 2}}))
            .unwrap(),
        }))
        .await;
    assert!(matches!(stale, ToolReply::Failure(_)));
    assert_eq!(std::fs::read(path.with_extension("kdl")).unwrap(), before);

    let reply = mcp
        .delete_document(Parameters(DeleteDocumentInput {
            session_id: s.id.clone(),
            doc_id: "doc".into(),
        }))
        .await;
    assert!(matches!(reply, ToolReply::Success(_)));
    let value: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(
        value["affected_reconciliation"], 1,
        "外した資料を参照する照合記録の数を返す"
    );
}

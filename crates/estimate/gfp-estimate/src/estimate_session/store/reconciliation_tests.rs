//! B2: 設計記録
use super::*;
use serde_json::{Value, json};

fn reading() -> Value {
    json!({"source": {"document_id": "doc", "page": 1, "drawing_no": "A-010"},
        "method": "vision", "text": "機器の記載", "certainty": "clear"})
}

async fn setup(path: &Path) -> (EstimateSessionStore, EstimateSession) {
    let store = EstimateSessionStore::open(path.to_path_buf())
        .await
        .unwrap();
    let doc = serde_json::from_value(json!({"id": "doc", "filename": "図面.pdf", "extract": {},
        "is_primary": true, "uploaded_at": "2026-01-01T00:00:00Z"}))
    .unwrap();
    let item = serde_json::from_value(json!({"id": "item", "name": "機器", "category": "設備",
        "spec": "仕様", "unit": "台", "quantity": 1.0, "unit_price": 100, "source": "manual"}))
    .unwrap();
    let session = store
        .create("検証", vec![doc], vec![item], vec![])
        .await
        .unwrap();
    (store, session)
}

async fn edit(
    store: &EstimateSessionStore,
    s: &EstimateSession,
    change: Value,
) -> anyhow::Result<u64> {
    store
        .update_session(&s.id, &json!({"reconciliation": change}))
        .await
}

async fn add(store: &EstimateSessionStore, s: &EstimateSession) -> (String, u64) {
    let revision = edit(
        store,
        s,
        json!({"action": "add", "expected_revision": s.revision,
        "name": "機器本体", "drawings": [reading()],
        "scope": [{"reading": reading(), "status": "included"}]}),
    )
    .await
    .expect("照合記録を追加できる");
    let saved = serde_json::to_value(store.get(&s.id).await.unwrap()).unwrap();
    (
        saved["reconciliation"][0]["id"].as_str().unwrap().into(),
        revision,
    )
}

#[tokio::test]
async fn 照合記録を保存して再起動後も編集できる() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.json");
    let (store, s) = setup(&path).await;
    let (id, rev) = add(&store, &s).await;
    let rev = edit(
        &store,
        &s,
        json!({"action": "update", "expected_revision": rev,
        "id": id, "item_ids": ["item"]}),
    )
    .await
    .unwrap();
    let saved: Value = super::read_stored_value(&path);
    assert_eq!(saved["version"], SESSIONS_VERSION);
    let r = &saved["sessions"][&s.id]["reconciliation"][0];
    assert_eq!(r["drawings"][0], reading());
    assert_eq!(r["links"][0]["identity"]["name"], "機器");
    let reopened = EstimateSessionStore::open(path).await.unwrap();
    let fresh = reopened.get(&s.id).await.unwrap();
    assert_eq!(fresh.revision, rev);
    assert_eq!(
        serde_json::to_value(&fresh).unwrap()["reconciliation"][0],
        *r
    );
    edit(
        &reopened,
        &fresh,
        json!({"action": "delete", "id": id, "expected_revision": rev}),
    )
    .await
    .unwrap();
    assert_eq!(
        serde_json::to_value(reopened.get(&s.id).await.unwrap()).unwrap()["reconciliation"],
        json!([])
    );
}

#[tokio::test]
async fn 古い版と不正な更新はファイルを変えない() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.json");
    let (store, s) = setup(&path).await;
    let (id, rev) = add(&store, &s).await;
    let mut bad_source = reading();
    bad_source["source"]["document_id"] = json!("missing");
    let before = std::fs::read(super::stored_path(&path)).unwrap();
    for patch in [
        json!({"action": "update", "id": id, "expected_revision": 1, "name": "古い更新"}),
        json!({"action": "update", "id": id, "expected_revision": rev, "name": " ", "item_ids": ["item"]}),
        json!({"action": "update", "id": id, "expected_revision": rev, "item_ids": ["missing"]}),
        json!({"action": "update", "id": id, "expected_revision": rev, "item_ids": ["item", "item"]}),
        json!({"action": "update", "id": id, "expected_revision": rev, "drawings": [bad_source]}),
        json!({"action": "update", "id": id, "expected_revision": rev, "decision": {"scope": "excluded", "reason": ""}}),
        json!({"action": "update", "id": id, "expected_revision": rev, "scope": [{"reading": reading(), "status": "not_read"}]}),
        json!({"action": "update", "id": id, "expected_revision": rev, "unexpected": true}),
        json!({"action": "delete", "id": id}),
        json!({"action": "delete", "id": "missing", "expected_revision": rev}),
    ] {
        assert!(edit(&store, &s, patch.clone()).await.is_err(), "{patch}");
        assert_eq!(
            std::fs::read(super::stored_path(&path)).unwrap(),
            before,
            "{patch}"
        );
    }
}

#[tokio::test]
async fn 読取を変更すると従前の範囲判断を外す() {
    let dir = tempfile::tempdir().unwrap();
    let (store, s) = setup(&dir.path().join("sessions.json")).await;
    let (id, rev) = add(&store, &s).await;
    let decision = json!({"scope": "excluded", "reason": "施主支給と確認", "sources": []});
    let rev = edit(
        &store,
        &s,
        json!({"action": "update", "id": id, "expected_revision": rev, "decision": decision}),
    )
    .await
    .unwrap();
    let rev = edit(
        &store,
        &s,
        json!({"action": "update", "id": id, "expected_revision": rev,
        "scope": [{"reading": reading(), "status": "blank"}]}),
    )
    .await
    .unwrap();
    let fresh = store.get(&s.id).await.unwrap();
    assert!(serde_json::to_value(&fresh).unwrap()["reconciliation"][0]["decision"].is_null());
    assert!(fresh.flags.iter().any(|f| f.check == "scope_undefined"));
    edit(
        &store,
        &s,
        json!({"action": "update", "id": id, "expected_revision": rev,
        "scope": [{"reading": reading(), "status": "excluded"}], "decision": decision}),
    )
    .await
    .unwrap();
    assert_eq!(
        serde_json::to_value(store.get(&s.id).await.unwrap()).unwrap()["reconciliation"][0]["decision"],
        decision
    );
}

#[tokio::test]
async fn 資料削除と明細変更の後も記録を残して再確認する() {
    let dir = tempfile::tempdir().unwrap();
    let (store, s) = setup(&dir.path().join("sessions.json")).await;
    let (id, rev) = add(&store, &s).await;
    edit(
        &store,
        &s,
        json!({"action": "update", "id": id, "expected_revision": rev, "item_ids": ["item"]}),
    )
    .await
    .unwrap();
    store
        .update_item(&s.id, "item", &json!({"name": "別の機器"}))
        .await
        .unwrap();
    assert!(
        store
            .get(&s.id)
            .await
            .unwrap()
            .flags
            .iter()
            .any(|f| f.check == "reconciliation_reference")
    );
    store.remove_document(&s.id, "doc").await.unwrap();
    let fresh = store.get(&s.id).await.unwrap();
    assert_eq!(
        serde_json::to_value(&fresh).unwrap()["reconciliation"][0]["drawings"][0],
        reading()
    );
    assert!(
        fresh
            .flags
            .iter()
            .any(|f| f.check == "reconciliation_reference")
    );
}

#[tokio::test]
async fn 対象名や図面の読取を変えたら明細の対応を確認し直す() {
    for field in ["name", "drawings"] {
        let dir = tempfile::tempdir().unwrap();
        let (store, s) = setup(&dir.path().join("sessions.json")).await;
        let (id, rev) = add(&store, &s).await;
        let rev = edit(
            &store,
            &s,
            json!({"action": "update", "id": id,
            "expected_revision": rev, "item_ids": ["item"],
            "decision": {"scope": "included", "reason": "対象を確認"}}),
        )
        .await
        .unwrap();
        let mut change = json!({"action": "update", "id": id, "expected_revision": rev});
        change[field] = if field == "name" {
            json!("機器の付属部材")
        } else {
            let mut r = reading();
            r["text"] = json!("機器本体ではなく付属部材を記載");
            json!([r])
        };
        edit(&store, &s, change).await.unwrap();
        let fresh = store.get(&s.id).await.unwrap();
        assert!(
            fresh.flags.iter().any(|f| f.check == "scope_item_missing"),
            "{field}"
        );
        assert!(serde_json::to_value(&fresh).unwrap()["reconciliation"][0]["decision"].is_null());
    }
}

#[tokio::test]
async fn 対応明細だけが参照する資料の削除も影響件数に含める() {
    let dir = tempfile::tempdir().unwrap();
    let (store, s) = setup(&dir.path().join("sessions.json")).await;
    let mut item_document = s.documents[0].clone();
    item_document.id = "item-source".into();
    item_document.filename = "機器表.pdf".into();
    store
        .add_document(&s.id, item_document, None)
        .await
        .unwrap();
    store
        .update_item(
            &s.id,
            "item",
            &json!({"sources": [{"document_id": "item-source", "page": 1}]}),
        )
        .await
        .unwrap();
    let fresh = store.get(&s.id).await.unwrap();
    let (id, rev) = add(&store, &fresh).await;
    edit(
        &store,
        &fresh,
        json!({"action": "update", "id": id, "expected_revision": rev, "item_ids": ["item"]}),
    )
    .await
    .unwrap();
    let field = format!("reconciliation.{id}");
    assert!(
        store
            .get(&s.id)
            .await
            .unwrap()
            .flags
            .iter()
            .all(|f| f.field.as_deref() != Some(&field))
    );

    let removed = store.remove_document(&s.id, "item-source").await.unwrap();
    assert_eq!(removed.affected_reconciliation, 1);
    assert_eq!(removed.affected_items, 1);
    assert_eq!(removed.pruned_sources, 1);
    let fresh = store.get(&s.id).await.unwrap();
    assert_eq!(fresh.reconciliation.len(), 1);
    assert!(
        fresh
            .flags
            .iter()
            .any(|f| f.check == "reconciliation_reference" && f.field.as_deref() == Some(&field))
    );
    assert!(
        fresh
            .flags
            .iter()
            .any(|f| f.check == "scope_item_missing" && f.field.as_deref() == Some(&field))
    );
}

#[tokio::test]
async fn 照合の出典や領域の未知キーは保存せず拒否する() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.json");
    let (store, s) = setup(&path).await;
    let (id, rev) = add(&store, &s).await;
    let before = std::fs::read(super::stored_path(&path)).unwrap();
    let region = json!({"x0": 0.1, "y0": 0.2, "x1": 0.3, "y1": 0.4});
    for source in [
        json!({"document_id": "doc", "page": 1, "regoin": region}),
        json!({"document_id": "doc", "page": 1, "future_provenance": "unknown"}),
        json!({"document_id": "doc", "page": 1,
            "region": {"x0": 0.1, "y0": 0.2, "x1": 0.3, "y1": 0.4, "rotation": 90}}),
    ] {
        let mut read = reading();
        read["source"] = source.clone();
        for (field, value) in [
            ("drawings", json!([read])),
            ("scope", json!([{"reading": read, "status": "included"}])),
            (
                "decision",
                json!({"scope": "included", "reason": "対象範囲を確認", "sources": [source]}),
            ),
        ] {
            let mut change = json!({"action": "update", "id": id, "expected_revision": rev});
            change[field] = value;
            assert!(edit(&store, &s, change.clone()).await.is_err(), "{change}");
            assert_eq!(
                std::fs::read(super::stored_path(&path)).unwrap(),
                before,
                "{change}"
            );
        }
    }

    let source = json!({"document_id": "doc", "page": 1, "drawing_no": "A-010",
        "region": region, "note": "範囲表の設備欄"});
    let mut read = reading();
    read["source"] = source.clone();
    edit(
        &store,
        &s,
        json!({"action": "update", "id": id, "expected_revision": rev,
            "drawings": [read], "scope": [{"reading": read, "status": "included"}],
            "decision": {"scope": "included", "reason": "対象範囲を確認", "sources": [source]}}),
    )
    .await
    .unwrap();
    let fresh = serde_json::to_value(store.get(&s.id).await.unwrap()).unwrap();
    let entry = &fresh["reconciliation"][0];
    assert_eq!(entry["drawings"][0]["source"], source);
    assert_eq!(entry["scope"][0]["reading"]["source"], source);
    assert_eq!(entry["decision"]["sources"][0], source);
}

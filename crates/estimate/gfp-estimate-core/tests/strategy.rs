use gfp_estimate_core::session::EstimateSession;
use serde_json::json;

fn fixture() -> EstimateSession {
    serde_json::from_value(json!({
        "id":"s","project_name":"方針検証","revision":3,
        "created_at":"2026-11-06T00:00:00Z","updated_at":"2026-11-06T00:00:00Z",
        "documents":[{"id":"pdf","filename":"図面.pdf","source_path":"図面.pdf","sha256":"a".repeat(64),"size":10,"extract":{},"is_primary":true,"uploaded_at":"2026-11-06T00:00:00Z"}],
        "items":[{"id":"floor","name":"床","category":"躯体","quantity":12,"unit":"m2","unit_price":100,"source":"manual"}],
        "confirmations":[{"id":"question","question":"床の仕様は？","evidence":"照会","item_ids":["floor"],"answer":null}],
        "premises":[{"id":"premise","draft":{"title":"床厚","statement":"確認待ち","application":"1階","scope":{"kind":"unspecified"},"status":"on_hold","evidence":"","confirmation_ids":["question"],"sources":[]},"adopted":null,"review_item_ids":[],"review_scope_unknown":true}]
    })).unwrap()
}

fn content() -> serde_json::Value {
    json!({"summary":"床を先行して確認する","work_order":["設計照会","数量根拠の整理"],"hold_policy":"仕様未回答の床は保留し、数量確定へ進めない"})
}

fn apply(s: &mut EstimateSession, kind: &str, data: serde_json::Value) -> anyhow::Result<()> {
    gfp_estimate_core::session::strategy::apply(s, kind, &data)?;
    s.revision += 1; // 実保存では共通mutationが増やす。
    Ok(())
}

fn review(s: &EstimateSession) -> serde_json::Value {
    serde_json::to_value(gfp_estimate_core::session::strategy::inspect(s)).unwrap()
}

#[test]
fn save_and_confirm_pin_the_same_unresolved_basis_without_changing_estimate() {
    let mut s = fixture();
    let before = serde_json::to_value(&s).unwrap();
    apply(&mut s, "strategy.save", json!({"content":content()})).unwrap();
    let draft = s.strategy.as_ref().unwrap().draft.clone();
    assert!(s.strategy.as_ref().unwrap().confirmed.is_none());
    assert_eq!((draft.source_revision, draft.saved_revision), (3, 4));
    apply(&mut s, "strategy.confirm", json!({})).unwrap();
    let confirmed = s.strategy.as_ref().unwrap().confirmed.as_ref().unwrap();
    assert_eq!(confirmed.draft, draft);
    assert_eq!(confirmed.revision, 5);
    let basis = serde_json::to_value(&confirmed.draft.basis).unwrap();
    assert_eq!(basis["reading_status"], "unrecorded");
    assert!(basis["premises"][0]["adopted"].is_null());
    assert_eq!(basis["premises"][0]["draft"]["status"], "on_hold");
    assert_eq!(basis["premise_reviews"][0]["scope_unknown"], true);
    assert!(basis["confirmations"][0]["answer"].is_null());
    let after = serde_json::to_value(&s).unwrap();
    for key in ["items", "flags", "premises", "confirmations", "documents"] {
        assert_eq!(before[key], after[key], "方針操作で {key} を変えない");
    }
}

#[test]
fn upstream_edits_block_confirmation_and_leave_the_confirmed_basis_immutable() {
    let mut s = fixture();
    apply(&mut s, "strategy.save", json!({"content":content()})).unwrap();
    apply(&mut s, "strategy.confirm", json!({})).unwrap();
    let confirmed = s.strategy.as_ref().unwrap().confirmed.clone();
    s.confirmations[0].answer =
        Some(serde_json::from_value(json!({"text":"120mm仮定","status":"provisional"})).unwrap());
    let before = serde_json::to_value(&s).unwrap();
    assert!(apply(&mut s, "strategy.confirm", json!({})).is_err());
    assert_eq!(serde_json::to_value(&s).unwrap(), before);
    assert_eq!(review(&s)["confirmed"]["confirmations_changed"], true);
    assert_eq!(review(&s)["draft"]["confirmations_changed"], true);
    apply(&mut s, "strategy.save", json!({"content":content()})).unwrap();
    assert_eq!(s.strategy.as_ref().unwrap().confirmed, confirmed);
    assert_eq!(review(&s)["draft"]["confirmations_changed"], false);
    assert_eq!(review(&s)["confirmed"]["confirmations_changed"], true);
    apply(&mut s, "strategy.confirm", json!({})).unwrap();
    assert_eq!(review(&s)["confirmed"]["confirmations_changed"], false);
}

#[test]
fn additions_removals_unknown_documents_and_premise_edits_require_review() {
    let mut s = fixture();
    apply(&mut s, "strategy.save", json!({"content":content()})).unwrap();
    apply(&mut s, "strategy.confirm", json!({})).unwrap();
    for field in ["documents", "premises", "confirmations", "items"] {
        let mut changed = serde_json::to_value(&s).unwrap();
        changed[field] = json!([]);
        let changed: EstimateSession = serde_json::from_value(changed).unwrap();
        assert_eq!(
            review(&changed)["confirmed"][format!("{field}_changed")],
            true,
            "削除 {field}"
        );
        let mut added = s.clone();
        match field {
            "documents" => {
                let mut x = added.documents[0].clone();
                x.id = "new".into();
                added.documents.push(x);
            }
            "premises" => {
                let mut x = added.premises[0].clone();
                x.id = "new".into();
                added.premises.push(x);
            }
            "confirmations" => {
                let mut x = added.confirmations[0].clone();
                x.id = "new".into();
                added.confirmations.push(x);
            }
            _ => {
                let mut x = added.items[0].clone();
                x.id = "new".into();
                added.items.push(x);
            }
        }
        assert_eq!(
            review(&added)["confirmed"][format!("{field}_changed")],
            true,
            "追加 {field}"
        );
    }
    s.documents[0].sha256 = None;
    assert_eq!(
        review(&s)["confirmed"]["unknown_document_ids"],
        json!(["pdf"])
    );
    s.premises[0].draft.statement = "訂正した未採用条件".into();
    assert_eq!(review(&s)["confirmed"]["premises_changed"], true);
}

#[test]
fn numeric_edits_revision_time_and_collection_order_do_not_invalidate_basis() {
    let mut s = fixture();
    let mut other = s.documents[0].clone();
    other.id = "other".into();
    s.documents.push(other);
    apply(&mut s, "strategy.save", json!({"content":content()})).unwrap();
    apply(&mut s, "strategy.confirm", json!({})).unwrap();
    let original = review(&s);
    s.revision += 5;
    s.updated_at = chrono::Utc::now();
    s.items[0].quantity = 999.0;
    s.items[0].unit_price = 5000;
    s.documents.reverse();
    assert_eq!(review(&s), original);
    let mut changed = content();
    changed["summary"] = json!("変更した作業方針");
    apply(&mut s, "strategy.save", json!({"content":changed})).unwrap();
    assert_eq!(
        review(&s)["confirmed"],
        original["confirmed"],
        "方針自身の編集で上流は失効しない"
    );
    assert_eq!(review(&s)["draft_changed"], true);
}

#[test]
fn invalid_input_and_missing_draft_are_rejected_without_partial_writes() {
    let mut s = fixture();
    let before = serde_json::to_value(&s).unwrap();
    assert!(apply(&mut s, "strategy.confirm", json!({})).is_err());
    for key in ["summary", "work_order", "hold_policy"] {
        let mut invalid = content();
        invalid[key] = if key == "work_order" {
            json!([])
        } else {
            json!("")
        };
        assert!(apply(&mut s, "strategy.save", json!({"content":invalid})).is_err());
        assert_eq!(serde_json::to_value(&s).unwrap(), before);
    }
    assert!(
        apply(
            &mut s,
            "strategy.save",
            json!({"content":content(),"basis":{}})
        )
        .is_err()
    );
}

#[test]
fn schema_ten_and_view_retain_strategy_but_old_snapshots_stay_unchanged() {
    let mut s = fixture();
    assert!(serde_json::to_value(&s).unwrap().get("strategy").is_none());
    apply(&mut s, "strategy.save", json!({"content":content()})).unwrap();
    let value = json!({"version":10,"sessions":{"s":s}});
    let encoded = gfp_case_format::encode(gfp_case_format::Kind::Sessions, &value).unwrap();
    let decoded = gfp_estimate_core::storage::decode_sessions::<EstimateSession>(&encoded).unwrap();
    assert_eq!(
        serde_json::to_value(&decoded["s"]).unwrap()["strategy"],
        value["sessions"]["s"]["strategy"]
    );
    let view =
        serde_json::to_value(gfp_estimate_core::session::session_view(&decoded["s"])).unwrap();
    assert_eq!(view["strategy"], value["sessions"]["s"]["strategy"]);
    assert_eq!(view["strategy_review"], review(&s));
    let future = gfp_case_format::encode(
        gfp_case_format::Kind::Sessions,
        &json!({"version":gfp_estimate_core::storage::SESSIONS_VERSION+1,"sessions":{}}),
    )
    .unwrap();
    assert!(gfp_estimate_core::storage::decode_sessions::<EstimateSession>(&future).is_err());
}

#[test]
fn saved_strategy_survives_roundtrip_without_becoming_confirmed() {
    let strategy = json!({
        "draft": {
            "content": {"summary":"床を先行して確認する", "work_order":["資料差分を確認", "床の数量根拠を整理"], "hold_policy":"未回答は設計照会を待つ"},
            "source_revision":3,"saved_revision":4,
            "basis":{"documents":[],"reading_status":"unrecorded","premises":[],"confirmations":[],"premise_reviews":[],"items":[]}
        },
        "confirmed":null
    });
    let input = json!({
        "id":"s","project_name":"方針検証","revision":4,
        "created_at":"2026-11-06T00:00:00Z","updated_at":"2026-11-06T00:00:00Z",
        "documents":[],"items":[],"strategy":strategy
    });
    let session: EstimateSession = serde_json::from_value(input).unwrap();
    let encoded = gfp_case_format::encode(
        gfp_case_format::Kind::Sessions,
        &json!({"version":9,"sessions":{"s":session}}),
    )
    .unwrap();
    let decoded = gfp_estimate_core::storage::decode_sessions::<EstimateSession>(&encoded).unwrap();
    let actual = serde_json::to_value(&decoded["s"]).unwrap();
    assert_eq!(
        actual["strategy"], strategy,
        "保存往復で方針の下書きと未確定状態を落とさない"
    );
}

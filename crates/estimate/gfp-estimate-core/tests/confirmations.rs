use gfp_estimate_core::session::EstimateSession;
use serde_json::json;

#[test]
fn confirmation_answer_survives_a_session_roundtrip_without_adopting_estimate_values() {
    let raw = json!({
        "id":"s", "project_name":"確認用", "revision":3,
        "created_at":"2026-11-05T00:00:00Z", "updated_at":"2026-11-05T00:00:00Z",
        "documents":[], "items":[], "flags":[], "reconciliation":[],
        "confirmations":[{"id":"01900000-0000-7000-8000-000000000001",
            "question":"土間厚さを確認したい", "evidence":"S-09と現場説明書の記載が異なる",
            "item_ids":[], "answer":{"text":"120mmを仮定。設計者へ照会中。", "status":"provisional"}}]
    });
    let decoded: EstimateSession = serde_json::from_value(raw.clone()).unwrap();
    let encoded = serde_json::to_value(decoded).unwrap();
    assert_eq!(encoded["confirmations"], raw["confirmations"]);
    assert_eq!(encoded["items"], raw["items"]);
}

#[test]
fn an_answer_cannot_claim_that_a_condition_has_been_adopted() {
    let raw = json!({
        "id":"s", "project_name":"確認用", "revision":1,
        "created_at":"2026-11-05T00:00:00Z", "updated_at":"2026-11-05T00:00:00Z",
        "items":[], "confirmations":[{"id":"01900000-0000-7000-8000-000000000001",
            "question":"土間厚さ", "evidence":"S-09", "item_ids":[],
            "answer":{"text":"120mm", "status":"adopted"}}]
    });
    assert!(serde_json::from_value::<EstimateSession>(raw).is_err());
}

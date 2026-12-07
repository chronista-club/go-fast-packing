use gfp_estimate_core::session::EstimateSession;
use serde_json::json;

fn fixture() -> EstimateSession {
    serde_json::from_value(json!({
        "id":"s","project_name":"前提検証","revision":3,
        "created_at":"2026-11-06T00:00:00Z","updated_at":"2026-11-06T00:00:00Z",
        "items":[
            {"id":"floor","name":"床","category":"躯体","quantity":12,"unit":"m2","unit_price":100,"source":"manual"},
            {"id":"wall","name":"壁","category":"躯体","quantity":20,"unit":"m2","unit_price":200,"source":"manual"},
            {"id":"other","name":"外構","category":"外構","quantity":3,"unit":"m2","unit_price":300,"source":"manual"}
        ],
        "confirmations":[{"id":"answer","question":"土間の仕様は？","evidence":"設計照会","item_ids":["floor"],
            "answer":{"text":"120mmを仮定","status":"provisional"}}],
        "documents":[{"id":"pdf","filename":"仕様.pdf","extract":{},"is_primary":true,
            "uploaded_at":"2026-11-06T00:00:00Z","sha256":"a".repeat(64),"size":10}]
    })).unwrap()
}

fn draft() -> serde_json::Value {
    json!({"title":"床の仕様","statement":"120mmを仮定する","application":"1階の床",
        "scope":{"kind":"items","ids":["floor"]},"status":"provisional","evidence":"照会回答により仮定する",
        "confirmation_ids":["answer"],"sources":[{"document_id":"pdf","page":2}]})
}

const ID: &str = "01900000-0000-7000-8000-000000000001";

#[test]
fn read_view_keeps_session_scope_live_and_reports_changed_or_missing_evidence() {
    let mut s = fixture();
    let mut all = draft();
    all["scope"] = json!({"kind":"session"});
    save(&mut s, all).unwrap();
    adopt(&mut s).unwrap();
    s.items.push(
        serde_json::from_value(json!({"id":"later","category":"躯体","name":"追加床",
        "quantity":1,"unit":"m2","unit_price":40,"source":"manual"}))
        .unwrap(),
    );
    s.confirmations[0].answer.as_mut().unwrap().text = "訂正した回答".into();
    s.documents[0].sha256 = None;
    let view = serde_json::to_value(gfp_estimate_core::session::session_view(&s)).unwrap();
    let review = &view["premise_reviews"][0];
    assert_eq!(review["changed_confirmation_ids"], json!(["answer"]));
    assert_eq!(review["changed_document_ids"], json!(["pdf"]));
    assert!(
        review["review_item_ids"]
            .as_array()
            .unwrap()
            .contains(&json!("later"))
    );
    assert_eq!(view["premises"], serde_json::to_value(&s.premises).unwrap());
    s.confirmations.clear();
    s.documents.clear();
    s.items.retain(|i| i.id != "floor");
    let view = serde_json::to_value(gfp_estimate_core::session::session_view(&s)).unwrap();
    assert_eq!(
        view["premise_reviews"][0]["missing_item_ids"],
        json!(["floor"])
    );
    assert_eq!(
        view["premise_reviews"][0]["changed_document_ids"],
        json!(["pdf"])
    );
}

#[test]
fn schema_nine_can_be_read_and_future_writer_data_is_rejected() {
    let mut s = fixture();
    save(&mut s, draft()).unwrap();
    let encoded = gfp_case_format::encode(
        gfp_case_format::Kind::Sessions,
        &json!({"version":9,"sessions":{"s":s}}),
    )
    .unwrap();
    let decoded = gfp_estimate_core::storage::decode_sessions::<EstimateSession>(&encoded).unwrap();
    assert_eq!(decoded["s"].premises.len(), 1);
    let future = gfp_case_format::encode(
        gfp_case_format::Kind::Sessions,
        &json!({"version":gfp_estimate_core::storage::SESSIONS_VERSION+1,"sessions":{"s":s}}),
    )
    .unwrap();
    assert!(gfp_estimate_core::storage::decode_sessions::<EstimateSession>(&future).is_err());
    let old = serde_json::to_value(fixture()).unwrap();
    assert!(
        old.get("premises").is_none(),
        "旧履歴snapshotに空の新キーを足さない"
    );
}

fn save(s: &mut EstimateSession, draft: serde_json::Value) -> anyhow::Result<()> {
    gfp_estimate_core::session::premise::apply(s, "premise.save", &json!({"id":ID,"draft":draft}))
}

fn adopt(s: &mut EstimateSession) -> anyhow::Result<()> {
    gfp_estimate_core::session::premise::apply(s, "premise.adopt", &json!({"id":ID}))
}

#[test]
fn adoption_pins_evidence_and_draft_edits_do_not_replace_it_or_change_calculations() {
    let mut s = fixture();
    let before = serde_json::to_value(&s).unwrap();
    save(&mut s, draft()).unwrap();
    assert!(s.premises[0].adopted.is_none());
    adopt(&mut s).unwrap();
    let adopted = serde_json::to_value(&s.premises[0].adopted).unwrap();
    assert_eq!(adopted["answers"][0]["answer"]["text"], "120mmを仮定");
    assert_eq!(adopted["documents"][0]["sha256"], "a".repeat(64));
    assert_eq!(adopted["revision"], 4);
    let mut edited = draft();
    edited["statement"] = json!("150mmへ訂正案");
    save(&mut s, edited).unwrap();
    s.confirmations[0].answer.as_mut().unwrap().text = "150mmと判明".into();
    s.documents[0].sha256 = Some("b".repeat(64));
    assert_eq!(
        serde_json::to_value(&s.premises[0].adopted).unwrap(),
        adopted
    );
    let after = serde_json::to_value(&s).unwrap();
    assert_eq!(after["items"], before["items"]);
    assert_eq!(after["flags"], before["flags"]);
    assert_eq!(s.premises[0].review_item_ids, vec!["floor"]);
}

#[test]
fn changing_scope_preserves_previous_review_targets_and_marks_unknown_impact() {
    let mut s = fixture();
    save(&mut s, draft()).unwrap();
    adopt(&mut s).unwrap();
    let mut next = draft();
    next["scope"] = json!({"kind":"items","ids":["wall"]});
    save(&mut s, next).unwrap();
    adopt(&mut s).unwrap();
    assert_eq!(s.premises[0].review_item_ids, vec!["floor", "wall"]);
    let mut unknown = draft();
    unknown["scope"] = json!({"kind":"unspecified"});
    save(&mut s, unknown).unwrap();
    adopt(&mut s).unwrap();
    assert!(s.premises[0].review_scope_unknown);
    assert!(!s.premises[0].review_item_ids.contains(&"other".to_string()));
    save(&mut s, draft()).unwrap();
    adopt(&mut s).unwrap();
    assert!(
        s.premises[0].review_scope_unknown,
        "再採用だけで影響未特定を解除しない"
    );
}

#[test]
fn held_or_missing_evidence_cannot_be_adopted_and_failed_changes_are_atomic() {
    let mut s = fixture();
    let mut held = draft();
    held["status"] = json!("on_hold");
    save(&mut s, held).unwrap();
    let before = serde_json::to_value(&s).unwrap();
    assert!(adopt(&mut s).is_err());
    assert_eq!(serde_json::to_value(&s).unwrap(), before);
    for (field, value) in [
        ("scope", json!({"kind":"items","ids":["not-in-this-plan"]})),
        ("scope", json!({"kind":"items","ids":[]})),
        ("confirmation_ids", json!(["missing"])),
        ("sources", json!([{"document_id":"pdf","page":0}])),
        (
            "sources",
            json!([{"document_id":"other-plan-pdf","page":1}]),
        ),
    ] {
        let mut bad = draft();
        bad[field] = value;
        assert!(save(&mut s, bad).is_err());
        assert_eq!(serde_json::to_value(&s).unwrap(), before);
    }
    save(&mut s, draft()).unwrap();
    s.confirmations[0].answer = None;
    assert!(adopt(&mut s).is_err());
    s.confirmations[0].answer =
        Some(serde_json::from_value(json!({"text":"回答","status":"recorded"})).unwrap());
    s.documents[0].sha256 = None;
    assert!(adopt(&mut s).is_err());
    s.documents[0].sha256 = Some("a".repeat(64));
    s.documents[0].size = None;
    assert!(adopt(&mut s).is_err());
}

#[test]
fn a_saved_premise_draft_survives_roundtrip_without_becoming_adopted() {
    let raw = json!({
        "id":"s", "project_name":"前提検証", "revision":3,
        "created_at":"2026-11-06T00:00:00Z", "updated_at":"2026-11-06T00:00:00Z",
        "documents":[], "items":[],
        "premises":[{
            "id":"01900000-0000-7000-8000-000000000001",
            "draft":{
                "title":"土間の対象範囲", "statement":"本体床を対象とし、外構は保留する",
                "application":"1階土間", "scope":{"kind":"session"},
                "status":"provisional", "evidence":"現場説明書と照合予定",
                "confirmation_ids":[], "sources":[]
            },
            "adopted":null, "review_item_ids":[]
        }]
    });
    let session: EstimateSession = serde_json::from_value(raw.clone()).unwrap();
    let encoded = serde_json::to_value(session).unwrap();
    assert_eq!(encoded["premises"], raw["premises"]);
    assert_eq!(encoded["items"], raw["items"]);
    assert!(encoded["premises"][0]["adopted"].is_null());
}

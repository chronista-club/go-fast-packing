use gfp_estimate_core::session::{EstimateSession, review_version as review};
use serde_json::json;
fn session() -> EstimateSession {
    serde_json::from_value(json!({"id":"s","project_name":"架空","revision":4,"created_at":"2026-11-07T00:00:00Z","updated_at":"2026-11-07T00:00:00Z","items":[{"id":"slab","name":"土間","category":"土間","unit":"m3","quantity":0,"unit_price":100,"source":"manual","quantity_confidence":"placeholder"}],"confirmations":[{"id":"q","question":"強度の確認","evidence":"設計未回答","item_ids":["slab"],"answer":null}]})).unwrap()
}
#[test]
fn zero_is_not_treated_as_calculated_or_excluded_and_unanswered_is_explicit() {
    let s = session();
    let result = review::summarize(&s).unwrap();
    assert_eq!(result.total, 0);
    assert_eq!(result.rows[0].quantity_status, "unrecorded");
    assert!(
        result
            .issues
            .iter()
            .any(|i| i.kind == "unanswered" && i.message.contains("強度の確認"))
    );
    assert!(
        result
            .issues
            .iter()
            .any(|i| i.kind == "quantity_confidence")
    );
    assert!(result.issues.iter().any(|i| i.kind == "price_unrecorded"));
    assert_eq!(result.revision, 4);
}
#[test]
fn review_total_is_checked_across_all_rows() {
    let mut s = session();
    s.items[0].quantity = 1.;
    s.items[0].unit_price = 5_000_000_000_000_000;
    let mut second = s.items[0].clone();
    second.id = "other".into();
    s.items.push(second);
    assert!(review::summarize(&s).is_err());
}
#[test]
fn restore_keeps_current_questions_manual_findings_and_ledger_as_new_work() {
    let source = session();
    let mut current = source.clone();
    current.revision = 8;
    current.items[0].quantity = 12.;
    current.confirmations[0].answer = Some(
        serde_json::from_value(json!({"text":"設計へ問合せ中","status":"awaiting_design"}))
            .unwrap(),
    );
    current.flags.push(serde_json::from_value(json!({"check":"manual","severity":"warn","message":"後からの指摘","field":null,"suggest_confidence":null})).unwrap());
    let restored = review::restore_candidate(&current, &source).unwrap();
    assert_eq!(restored.items[0].quantity, 0.);
    assert_eq!(restored.revision, 8);
    assert_eq!(restored.confirmations, current.confirmations);
    assert!(restored.flags.iter().any(|f| f.message == "後からの指摘"));
    assert_eq!(restored.created_at, current.created_at);
    assert!(
        review::summarize(&restored)
            .unwrap()
            .issues
            .iter()
            .any(|i| i.kind == "answer_pending")
    );
}
#[test]
fn restore_does_not_silently_drop_new_questions_with_missing_targets() {
    let source = session();
    let mut current = source.clone();
    let mut added = current.items[0].clone();
    added.id = "later".into();
    current.items.push(added);
    current.confirmations[0].item_ids = vec!["later".into()];
    assert!(review::restore_candidate(&current, &source).is_err());
}

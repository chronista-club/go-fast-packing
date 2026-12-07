// 設計記録: 通常writerで新契約を導入/除去してはならない。
use gfp_case_store::{
    codec::{self, Kind},
    store::CaseFile,
};
use serde_json::{Value, json};

fn initial() -> Value {
    json!({"version":11,"sessions":{"s":{"id":"s","project_name":"架空",
        "revision":1,"created_at":"2026-11-07T00:00:00Z","updated_at":"2026-11-07T00:00:00Z",
        "items":[{"id":"material","category":"架空","name":"材料","quantity":0.145,"unit":"m3","unit_price":100,"source":"manual"}]}}})
}
fn model() -> Value {
    json!({"id":"01900000-0000-7000-8000-000000000002",
        "draft":{"currency":"JPY","rule_version":1,"rounding":"half_up_yen","revision":1,"saved_revision":2,"content":{"calculation_id":"01900000-0000-7000-8000-000000000001","nodes":[],"unrelated":[]}},"adopted":null})
}
#[test]
fn ordinary_save_and_transaction_cannot_introduce_costing_or_exact_quantity() {
    for method in ["save", "transaction"] {
        for key in ["costing", "quantity_decimal"] {
            let dir = tempfile::tempdir().unwrap();
            let file = CaseFile::new(dir.path().join("sessions.kdl"), Kind::Sessions);
            file.save(&initial()).unwrap();
            let before = std::fs::read(file.kdl_path()).unwrap();
            let mut candidate = initial();
            if key == "costing" {
                candidate["sessions"]["s"][key] = model();
            } else {
                candidate["sessions"]["s"]["items"][0][key] = json!("0.145");
            }
            let result = if method == "save" {
                file.save(&candidate)
            } else {
                file.transaction(|_| Ok((candidate, ())))
            };
            assert!(
                result.is_err(),
                "{method} / {key} must use the new mutation"
            );
            assert_eq!(std::fs::read(file.kdl_path()).unwrap(), before);
        }
    }
}
#[test]
fn ordinary_writer_cannot_remove_model_with_old_snapshot_or_bare_map() {
    let dir = tempfile::tempdir().unwrap();
    let file = CaseFile::new(dir.path().join("sessions.kdl"), Kind::Sessions);
    let mut managed = initial();
    managed["version"] = json!(12);
    managed["sessions"]["s"]["costing"] = model();
    managed["sessions"]["s"]["revision"] = json!(2);
    // 現行writerの検査を迂回した既存正本をfixtureで再現する。実案件では実行しない。
    std::fs::write(
        file.kdl_path(),
        codec::encode(Kind::Sessions, &managed).unwrap(),
    )
    .unwrap();
    let before = std::fs::read(file.kdl_path()).unwrap();
    for candidate in [
        initial(),
        initial()["sessions"].clone(),
        json!({"version":11,"sessions":{}}),
    ] {
        assert!(file.save(&candidate).is_err());
        assert_eq!(std::fs::read(file.kdl_path()).unwrap(), before);
    }
}

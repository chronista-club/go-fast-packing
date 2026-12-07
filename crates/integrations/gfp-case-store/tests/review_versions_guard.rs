// 設計記録: 確認版は専用操作でのみ作成できる。
use gfp_case_store::{
    codec::{self, Kind},
    store::CaseFile,
};
use serde_json::{Value, json};
fn session() -> Value {
    json!({"id":"s","project_name":"架空","revision":1,"created_at":"2026-11-07T00:00:00Z","updated_at":"2026-11-07T00:00:00Z","items":[]})
}
#[test]
fn ordinary_writer_must_not_introduce_review_or_restore_records() {
    for key in ["review_versions", "restorations"] {
        let dir = tempfile::tempdir().unwrap();
        let file = CaseFile::new(dir.path().join("sessions.kdl"), Kind::Sessions)
            .with_locks(dir.path().join("locks"));
        let original = json!({"version":codec::SESSIONS_VERSION,"sessions":{"s":session()}});
        file.save(&original).unwrap();
        let before = std::fs::read(file.kdl_path()).unwrap();
        let mut modified = original.clone();
        modified["sessions"]["s"][key] = json!([{"id":"forged"}]);
        assert!(
            file.save(&modified).is_err(),
            "通常saveから{key}を挿入できてしまった"
        );
        assert_eq!(std::fs::read(file.kdl_path()).unwrap(), before);
    }
}
#[test]
fn subset_reader_must_not_silently_drop_malformed_review_records() {
    let mut raw = json!({"version":codec::SESSIONS_VERSION,"sessions":{"s":session()}});
    raw["sessions"]["s"]["review_versions"] = json!([{"id":"broken"}]);
    let kdl = codec::encode(Kind::Sessions, &raw).unwrap();
    assert!(
        gfp_estimate_core::storage::decode_sessions::<Value>(&kdl).is_err(),
        "壊れた確認版を正常に読めてしまった"
    );
}
#[test]
fn review_writers_require_schema13() {
    assert_eq!(codec::SESSIONS_VERSION, 13);
}

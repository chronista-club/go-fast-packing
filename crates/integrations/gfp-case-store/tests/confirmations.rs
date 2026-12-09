use gfp_case_store::{codec::Kind, confirmations::execute, history::Archive, store::CaseFile};
use gfp_estimate_core::update::{Intent, Target, UpdateRequest, Version};
use serde_json::{Value, json};
use std::{fs::File, path::Path};
use uuid::Uuid;

fn no_pdf(_: &Value) -> anyhow::Result<File> {
    anyhow::bail!("資料なし")
}
fn setup(root: &Path) -> (CaseFile, UpdateRequest) {
    CaseFile::new(root.join("GFP/project.kdl"), Kind::Project)
        .scoped(root)
        .save(&json!({"id":"p"}))
        .unwrap();
    let file = CaseFile::new(root.join("GFP/estimate/sessions.kdl"), Kind::Sessions).scoped(root);
    file.save(&json!({"version":7,"sessions":{"s":{
        "id":"s","project_name":"検証","revision":244,
        "created_at":"2026-11-05T00:00:00Z","updated_at":"2026-11-05T00:00:00Z",
        "documents":[],"items":[],"flags":[],"reconciliation":[]
    }}}))
    .unwrap();
    let request = UpdateRequest {
        target: Target {
            project_id: "p".into(),
            session_id: "s".into(),
        },
        expected: Version {
            revision: 244,
            head: None,
        },
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "confirmation.add".into(),
            reason: "厚さの記載差を確認".into(),
            data: json!({"id":Uuid::now_v7().to_string(),"question":"土間厚さは？","evidence":"S-09と説明書","item_ids":[]}),
        },
    };
    (file, request)
}

#[test]
fn records_answers_and_preserves_the_prior_version_on_retry_after_later_updates() {
    let dir = tempfile::tempdir().unwrap();
    let (file, add) = setup(dir.path());
    let path = file.kdl_path();
    let added = execute(dir.path(), &path, &add, no_pdf).unwrap();
    assert_eq!(added.current.revision, 245);
    let mut answer = add.clone();
    answer.operation_id = Uuid::now_v7();
    answer.expected = added.current.clone();
    answer.intent = Intent {
        kind: "confirmation.answer".into(),
        reason: "回答原文を記録".into(),
        data: json!({"id":add.intent.data["id"],"answer":{"text":"120mmで仮置き","status":"provisional"}}),
    };
    let answered = execute(dir.path(), &path, &answer, no_pdf).unwrap();
    assert_eq!(answered.current.revision, 246);
    let before = std::fs::read(&path).unwrap();
    let retry = execute(dir.path(), &path, &add, no_pdf).unwrap();
    assert!(retry.already_applied);
    assert_eq!(retry.applied.revision, 245);
    assert_eq!(retry.current, answered.current);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let value = file.read_value().unwrap().unwrap();
    let session = &value["sessions"]["s"];
    assert_eq!(
        session["confirmations"][0]["answer"]["text"],
        "120mmで仮置き"
    );
    assert_eq!(session["items"], json!([]));
    let state = serde_json::from_value(value["history"]["s"].clone()).unwrap();
    let archive = Archive::new(dir.path(), path.parent().unwrap()).unwrap();
    let versions = archive.versions(&state, &add.target).unwrap();
    assert_eq!(versions.len(), 3);
    assert_eq!(versions[2].snapshot.session["revision"], 244);
    assert!(versions[2].snapshot.session.get("confirmations").is_none());
}

#[test]
fn stale_or_reused_operations_and_duplicate_questions_leave_the_index_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let (file, add) = setup(dir.path());
    let path = file.kdl_path();
    let added = execute(dir.path(), &path, &add, no_pdf).unwrap();
    let before = std::fs::read(&path).unwrap();
    let mut stale = add.clone();
    stale.operation_id = Uuid::now_v7();
    assert!(execute(dir.path(), &path, &stale, no_pdf).is_err());
    let mut reused = add.clone();
    reused.intent.reason = "別の理由".into();
    assert!(execute(dir.path(), &path, &reused, no_pdf).is_err());
    let mut duplicate = stale.clone();
    duplicate.expected = added.current.clone();
    duplicate.intent.data["id"] = json!(Uuid::now_v7().to_string());
    assert!(execute(dir.path(), &path, &duplicate, no_pdf).is_err());
    let mut wrong = duplicate.clone();
    wrong.target.project_id = "other".into();
    assert!(execute(dir.path(), &path, &wrong, no_pdf).is_err());
    let mut unknown = duplicate;
    unknown.intent.kind = "item.update".into();
    assert!(execute(dir.path(), &path, &unknown, no_pdf).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn concurrent_writers_cannot_both_apply_from_the_same_version() {
    let dir = tempfile::tempdir().unwrap();
    let (file, add) = setup(dir.path());
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|i| {
            let root = dir.path().to_path_buf();
            let path = file.kdl_path();
            let mut request = add.clone();
            request.operation_id = Uuid::now_v7();
            request.intent.data["id"] = json!(Uuid::now_v7());
            request.intent.data["question"] = json!(format!("質問{i}"));
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                execute(&root, &path, &request, no_pdf).is_ok()
            })
        })
        .collect();
    assert_eq!(
        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .filter(|ok| *ok)
            .count(),
        1
    );
    let value = file.read_value().unwrap().unwrap();
    assert_eq!(value["sessions"]["s"]["revision"], 245);
    assert_eq!(
        value["sessions"]["s"]["confirmations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn missing_original_and_invalid_answer_leave_no_adopted_revision() {
    let dir = tempfile::tempdir().unwrap();
    let (file, add) = setup(dir.path());
    let path = file.kdl_path();
    let mut value = file.read_value().unwrap().unwrap();
    value["sessions"]["s"]["documents"] = json!([{"id":"doc","filename":"図面.pdf","extract":{},"is_primary":true,
        "uploaded_at":"2026-11-05T00:00:00Z","sha256":"0".repeat(64),"size":10,"source_path":"missing.pdf"}]);
    file.save(&value).unwrap();
    let before = std::fs::read(&path).unwrap();
    assert!(execute(dir.path(), &path, &add, no_pdf).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    value["sessions"]["s"]["documents"] = json!([]);
    file.save(&value).unwrap();
    let saved = execute(dir.path(), &path, &add, no_pdf).unwrap();
    let before = std::fs::read(&path).unwrap();
    for answer in [
        json!({"text":" ","status":"recorded"}),
        json!({"text":"120mm","status":"adopted"}),
    ] {
        let mut request = add.clone();
        request.operation_id = Uuid::now_v7();
        request.expected = saved.current.clone();
        request.intent.kind = "confirmation.answer".into();
        request.intent.data = json!({"id":add.intent.data["id"],"answer":answer});
        assert!(execute(dir.path(), &path, &request, no_pdf).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn legacy_bare_map_keeps_other_sessions_when_the_first_confirmation_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let (file, add) = setup(dir.path());
    let path = file.kdl_path();
    let mut bare = file.read_value().unwrap().unwrap()["sessions"].clone();
    let mut other = bare["s"].clone();
    other["id"] = json!("other");
    other["project_name"] = json!("別案");
    bare["other"] = other.clone();
    file.save(&bare).unwrap();
    execute(dir.path(), &path, &add, no_pdf).unwrap();
    let raw = file.read().unwrap().unwrap();
    let reopened = gfp_estimate_core::storage::decode_sessions::<Value>(&raw).unwrap();
    assert_eq!(reopened.len(), 2);
    assert_eq!(reopened.get("other"), Some(&other));
    assert_eq!(reopened["s"]["revision"], 245);
}

// 設計記録: 閲覧だけPDF実体検証を分離し、既存読取と更新は強検証を維持。
#[test]
fn metadata_context_preserves_version_while_strict_context_and_writes_reject_missing_pdf() {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (file, request) = setup(root);
    let path = file.kdl_path();
    let bytes = b"%PDF fixture";
    let sha = format!("{:x}", Sha256::digest(bytes));
    let source = root.join("source.pdf");
    std::fs::write(&source, bytes).unwrap();
    let mut seeded = file.read_value().unwrap().unwrap();
    seeded["sessions"]["s"]["documents"] = json!([{"id":"doc","filename":"source.pdf","sha256":sha,"size":bytes.len(),"extract":{},"is_primary":true,"uploaded_at":"2026-11-05T00:00:00Z"}]);
    file.save(&json!({"version":7,"sessions":{}})).unwrap();
    let archive = Archive::new(root, path.parent().unwrap()).unwrap();
    let value = file
        .transaction_locked(|locked| {
            let state = archive.prepare(
                locked,
                &request.target,
                Some(&seeded["sessions"]["s"]),
                |_| Ok(File::open(&source)?),
            )?;
            seeded["history"] = json!({"s":state});
            Ok((seeded.clone(), seeded))
        })
        .unwrap();
    let before = file.read().unwrap();
    let blob = root.join(format!("GFP/estimate/source-versions/{sha}.pdf"));
    for tampered in [true, false] {
        if tampered {
            std::fs::write(&blob, b"bad PDF").unwrap();
        } else {
            std::fs::remove_file(&blob).unwrap();
        }
        let metadata =
            gfp_case_store::confirmations::context_metadata(root, &path, &value, "s").unwrap();
        assert_eq!(metadata.target, request.target);
        assert_eq!(metadata.current, request.expected);
        assert!(gfp_case_store::confirmations::context(root, &path, &value, "s").is_err());
        assert!(gfp_case_store::confirmations::read(root, &path, "s").is_err());
        let mut opened = false;
        assert!(
            execute(root, &path, &request, |_| {
                opened = true;
                Ok(File::open(&source)?)
            })
            .is_err()
        );
        assert!(!opened, "更新は強検証で止まり、欠落原本を補修しない");
        assert_eq!(file.read().unwrap(), before);
    }
    let mut drift = value.clone();
    drift["sessions"]["s"]["revision"] = json!(999);
    assert!(gfp_case_store::confirmations::context_metadata(root, &path, &drift, "s").is_err());
    assert!(gfp_case_store::confirmations::context_metadata(root, &path, &value, "other").is_err());
}

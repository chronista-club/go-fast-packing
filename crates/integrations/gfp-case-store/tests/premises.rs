use gfp_case_store::{codec::Kind, history::Archive, premises::execute, store::CaseFile};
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
fn premise_save_adopt_reopen_and_retry_preserve_history_and_other_writers() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut request) = setup(dir.path());
    let root = dir.path();
    let path = file.kdl_path();
    request.intent.kind = "premise.save".into();
    request.intent.data = json!({"id":Uuid::now_v7(),"draft":{
        "title":"床の範囲","statement":"本体床を対象","application":"1階",
        "scope":{"kind":"session"},"status":"provisional","evidence":"回答から仮定",
        "confirmation_ids":[],"sources":[]}});
    let saved = execute(root, &path, &request, no_pdf).unwrap();
    let value = file.read_value().unwrap().unwrap();
    assert!(value["sessions"]["s"]["premises"][0]["adopted"].is_null());
    let mut adopt = request.clone();
    adopt.operation_id = Uuid::now_v7();
    adopt.expected = saved.current.clone();
    adopt.intent.kind = "premise.adopt".into();
    adopt.intent.data = json!({"id":request.intent.data["id"]});
    let adopted = execute(root, &path, &adopt, no_pdf).unwrap();
    let before = std::fs::read(&path).unwrap();
    let retry = execute(root, &path, &request, no_pdf).unwrap();
    assert!(retry.already_applied);
    assert_eq!(retry.current, adopted.current);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let mut reused = request.clone();
    reused.intent.reason = "different".into();
    assert!(execute(root, &path, &reused, no_pdf).is_err());
    reused.operation_id = Uuid::now_v7();
    assert!(execute(root, &path, &reused, no_pdf).is_err());
    let value = file.read_value().unwrap().unwrap();
    let state = serde_json::from_value(value["history"]["s"].clone()).unwrap();
    let versions = Archive::new(root, path.parent().unwrap())
        .unwrap()
        .versions(&state, &request.target)
        .unwrap();
    assert_eq!(versions.len(), 3);
    assert!(versions[2].snapshot.session.get("premises").is_none());
    assert_eq!(
        versions[0].snapshot.session["premises"][0]["adopted"]["content"]["statement"],
        "本体床を対象"
    );
    assert_eq!(
        versions[0].snapshot.session["items"],
        versions[2].snapshot.session["items"]
    );
}

#[test]
fn premise_update_rejects_tampered_or_missing_adopted_pdf_before_any_write() {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (file, mut request) = setup(root);
    request.intent.kind = "premise.save".into();
    request.intent.data = json!({"id":Uuid::now_v7(),"draft":{"title":"床","statement":"対象","application":"1階","scope":{"kind":"session"},"status":"condition","evidence":"回答","confirmation_ids":[],"sources":[]}});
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

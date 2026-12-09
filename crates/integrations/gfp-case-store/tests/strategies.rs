use gfp_case_store::{codec::Kind, history::Archive, store::CaseFile, strategies::execute};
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

fn save_request(mut request: UpdateRequest) -> UpdateRequest {
    request.intent.kind = "strategy.save".into();
    request.intent.data = json!({"content":{"summary":"床を先行","work_order":["設計照会","根拠整理"],"hold_policy":"未回答は保留"}});
    request
}

#[test]
fn save_confirm_upstream_edit_reopen_and_retry_keep_basis_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (file, question) = setup(root);
    let path = file.kdl_path();
    let request = save_request(question.clone());
    let saved = execute(root, &path, &request, no_pdf).unwrap();
    let value = file.read_value().unwrap().unwrap();
    assert_eq!(
        value["version"],
        gfp_estimate_core::storage::SESSIONS_VERSION
    );
    let draft = value["sessions"]["s"]["strategy"]["draft"].clone();
    assert_eq!(draft["source_revision"], 244);
    assert_eq!(draft["saved_revision"], 245);
    assert!(value["sessions"]["s"]["strategy"]["confirmed"].is_null());
    let mut confirm = request.clone();
    confirm.operation_id = Uuid::now_v7();
    confirm.expected = saved.current;
    confirm.intent.kind = "strategy.confirm".into();
    confirm.intent.data = json!({});
    let fixed = execute(root, &path, &confirm, no_pdf).unwrap();
    let mut question = question;
    question.expected = fixed.current;
    question.operation_id = Uuid::now_v7();
    let changed = gfp_case_store::confirmations::execute(root, &path, &question, no_pdf).unwrap();
    let read = gfp_case_store::strategies::read(root, &path, "s").unwrap();
    let read = serde_json::to_value(read).unwrap();
    assert_eq!(read["strategy"]["confirmed"]["draft"], draft);
    assert_eq!(
        read["strategy_review"]["confirmed"]["confirmations_changed"],
        true
    );
    let before = file.read().unwrap();
    let retry = execute(root, &path, &request, no_pdf).unwrap();
    assert!(retry.already_applied);
    assert_eq!(retry.current, changed.current);
    assert_eq!(file.read().unwrap(), before);
    let mut stale = confirm.clone();
    stale.operation_id = Uuid::now_v7();
    assert!(execute(root, &path, &stale, no_pdf).is_err());
    stale.expected = changed.current;
    assert!(
        execute(root, &path, &stale, no_pdf).is_err(),
        "期待版が合っても上流変更後の古い下書きを確定しない"
    );
    let mut reused = request.clone();
    reused.intent.reason = "another".into();
    assert!(execute(root, &path, &reused, no_pdf).is_err());
    let mut foreign = request.clone();
    foreign.target.project_id = "other".into();
    assert!(execute(root, &path, &foreign, no_pdf).is_err());
    assert_eq!(file.read().unwrap(), before);
    let value = file.read_value().unwrap().unwrap();
    let state = serde_json::from_value(value["history"]["s"].clone()).unwrap();
    let versions = Archive::new(root, path.parent().unwrap())
        .unwrap()
        .versions(&state, &request.target)
        .unwrap();
    assert_eq!(versions.len(), 4);
    assert!(versions[3].snapshot.session.get("strategy").is_none());
    assert_eq!(versions[2].snapshot.session["strategy"]["draft"], draft);
    assert!(versions[2].snapshot.session["strategy"]["confirmed"].is_null());
    assert_eq!(
        versions[1].snapshot.session["strategy"]["confirmed"]["draft"],
        draft
    );
}

#[test]
fn missing_or_tampered_pdf_rejects_strategy_without_writes() {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (file, request) = setup(root);
    let request = save_request(request);
    let path = file.kdl_path();
    let bytes = b"%PDF strategy fixture";
    let sha = format!("{:x}", Sha256::digest(bytes));
    let source = root.join("source.pdf");
    std::fs::write(&source, bytes).unwrap();
    let mut seeded = file.read_value().unwrap().unwrap();
    seeded["sessions"]["s"]["documents"] = json!([{"id":"pdf","filename":"source.pdf","sha256":sha,"size":bytes.len(),"extract":{},"is_primary":true,"uploaded_at":"2026-11-05T00:00:00Z"}]);
    file.save(&json!({"version":7,"sessions":{}})).unwrap();
    let archive = Archive::new(root, path.parent().unwrap()).unwrap();
    file.transaction_locked(|locked| {
        let state = archive.prepare(
            locked,
            &request.target,
            Some(&seeded["sessions"]["s"]),
            |_| Ok(File::open(&source)?),
        )?;
        seeded["history"] = json!({"s":state});
        Ok((seeded, ()))
    })
    .unwrap();
    let saved = execute(root, &path, &request, |_| Ok(File::open(&source)?)).unwrap();
    let before = file.read().unwrap();
    let mut confirm = request.clone();
    confirm.operation_id = Uuid::now_v7();
    confirm.expected = saved.current;
    confirm.intent.kind = "strategy.confirm".into();
    confirm.intent.data = json!({});
    let blob = root.join(format!("GFP/estimate/source-versions/{sha}.pdf"));
    for tamper in [true, false] {
        if tamper {
            std::fs::write(&blob, b"bad").unwrap();
        } else {
            std::fs::remove_file(&blob).unwrap();
        }
        assert!(execute(root, &path, &confirm, |_| Ok(File::open(&source)?)).is_err());
        assert!(
            execute(root, &path, &request, |_| Ok(File::open(&source)?)).is_err(),
            "同一操作の照合もPDF強検証を通す"
        );
        assert_eq!(file.read().unwrap(), before);
        assert!(
            gfp_case_store::strategies::read(root, &path, "s").is_ok(),
            "閲覧は実体欠落でも保存基準を見せる"
        );
    }
}

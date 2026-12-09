// 設計記録: 確認版固定、版対応CSV、差分復元、通常writer保全。
use gfp_case_store::{
    codec::{self, Kind},
    confirmations,
    history::Archive,
    review_versions as review,
    store::CaseFile,
};
use gfp_estimate_core::{
    session::{EstimateSession, review_version::ReviewInput},
    update::{Intent, Target, UpdateRequest},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::File,
    path::{Path, PathBuf},
};
use uuid::Uuid;
fn no_pdf(_: &Value) -> anyhow::Result<File> {
    anyhow::bail!("no pdf")
}
fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, p: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for e in std::fs::read_dir(p).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out)
            } else {
                out.insert(
                    p.strip_prefix(root).unwrap().into(),
                    std::fs::read(p).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}
fn input(name: &str) -> ReviewInput {
    ReviewInput {
        name: name.into(),
        reviewer: "担当者の入力記録".into(),
        scope: "土間のみ・設計待ち".into(),
        comment: "条件付き".into(),
        acknowledged_unresolved: true,
    }
}
fn setup(root: &Path) -> CaseFile {
    CaseFile::new(root.join("GFP/project.kdl"), Kind::Project)
        .scoped(root)
        .save(&json!({"id":"p"}))
        .unwrap();
    let s:EstimateSession=serde_json::from_value(json!({"id":"s","project_name":"架空","revision":1,"created_at":"2026-11-07T00:00:00Z","updated_at":"2026-11-07T00:00:00Z","items":[{"id":"slab","name":"土間","category":"土間","unit":"m3","quantity":9.6,"unit_price":100,"source":"manual"}],"confirmations":[{"id":"q","question":"設計確認","evidence":"仮条件","item_ids":["slab"],"answer":null}]})).unwrap();
    let raw = serde_json::to_value(s).unwrap();
    let archive = Archive::new(root, &root.join("GFP/estimate")).unwrap();
    let file = CaseFile::new(root.join("GFP/estimate/sessions.kdl"), Kind::Sessions).scoped(root);
    file.transaction_locked(|locked| {
        let state = archive.prepare(
            locked.witness(),
            &Target {
                project_id: "p".into(),
                session_id: "s".into(),
            },
            None,
            Some(&raw),
            None,
            no_pdf,
        )?;
        Ok((
            json!({"version":codec::SESSIONS_VERSION,"sessions":{"s":raw,"other":{"id":"other","revision":1}},"history":{"s":state}}),
            (),
        ))
    })
    .unwrap();
    file
}
fn create(root: &Path, path: &Path, name: &str) -> UpdateRequest {
    let p = review::preview(root, path, "s", input(name)).unwrap();
    UpdateRequest {
        target: p.target,
        expected: p.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "review.create".into(),
            reason: "条件付き記録".into(),
            data: json!({"input":p.input,"preview_digest":p.digest}),
        },
    }
}
fn change_amount(root: &Path, file: &CaseFile, q: f64) {
    file.transaction_locked(|locked| {
        let mut v = locked.cloned_current().unwrap();
        let old = v["sessions"]["s"].clone();
        v["sessions"]["s"]["items"][0]["quantity"] = json!(q);
        v["sessions"]["s"]["revision"] = json!(old["revision"].as_u64().unwrap() + 1);
        let archive = Archive::new(root, &root.join("GFP/estimate"))?;
        let prior = serde_json::from_value(v["history"]["s"].clone())?;
        v["history"]["s"] = serde_json::to_value(archive.prepare(
            locked.witness(),
            &Target {
                project_id: "p".into(),
                session_id: "s".into(),
            },
            Some(&old),
            Some(&v["sessions"]["s"]),
            Some(&prior),
            no_pdf,
        )?)?;
        Ok((v, ()))
    })
    .unwrap();
}
#[test]
fn fixed_review_csv_and_new_revision_restore_keep_later_questions_and_old_versions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = setup(root);
    let path = file.kdl_path();
    let before = tree(root);
    let a = create(root, &path, "確認A");
    assert_eq!(tree(root), before);
    let receipt = review::execute(root, &path, &a, no_pdf).unwrap();
    assert_eq!(receipt.current.revision, 2);
    let saved_a = review::read_version(root, &path, "s", a.operation_id).unwrap();
    assert_eq!(saved_a.version.summary.total, 960);
    let csv_a = review::csv(root, &path, "s", a.operation_id).unwrap();
    assert!(csv_a.contains("確認A") && csv_a.contains("設計確認") && csv_a.contains("960"));
    change_amount(root, &file, 12.0);
    let b = create(root, &path, "確認B");
    review::execute(root, &path, &b, no_pdf).unwrap();
    let context = confirmations::read(root, &path, "s").unwrap();
    let question = UpdateRequest {
        target: context.target,
        expected: context.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "confirmation.add".into(),
            reason: "後発質問".into(),
            data: json!({"id":Uuid::now_v7(),"question":"追加の設計質問","evidence":"後発資料","item_ids":["slab"]}),
        },
    };
    confirmations::execute(root, &path, &question, no_pdf).unwrap();
    assert_eq!(
        review::csv(root, &path, "s", a.operation_id).unwrap(),
        csv_a
    );
    let source = saved_a.version.source;
    let p = review::preview_restore(root, &path, "s", source.clone()).unwrap();
    assert_eq!(
        (p.before.total, p.after.total, p.difference),
        (1200, 960, -240)
    );
    assert!(
        p.after
            .issues
            .iter()
            .any(|i| i.message.contains("追加の設計質問"))
    );
    let req = UpdateRequest {
        target: p.target,
        expected: p.current.clone(),
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "review.restore".into(),
            reason: "確認Aの数量へ戻す".into(),
            data: json!({"source":source,"preview_digest":p.digest}),
        },
    };
    let old = tree(root);
    let r = review::execute(root, &path, &req, no_pdf).unwrap();
    assert_eq!(r.current.revision, p.current.revision + 1);
    let stable = tree(root);
    assert!(
        review::execute(root, &path, &req, no_pdf)
            .unwrap()
            .already_applied
    );
    assert_eq!(tree(root), stable);
    let now = file.read_value().unwrap().unwrap();
    assert_eq!(
        now["sessions"]["s"]["confirmations"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(now["sessions"]["s"]["items"][0]["quantity"], 9.6);
    assert_eq!(
        now["sessions"]["s"]["review_versions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    for (p, b) in old {
        if p != Path::new("GFP/estimate/sessions.kdl") {
            assert_eq!(stable[&p], b)
        }
    }
    assert_eq!(
        review::csv(root, &path, "s", a.operation_id).unwrap(),
        csv_a
    );
    let exported = review::export_csv(root, &path, "s", a.operation_id).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join(&exported.path)).unwrap(),
        csv_a
    );
    let exported2 = review::export_csv(root, &path, "s", a.operation_id).unwrap();
    assert_ne!(exported.path, exported2.path);
}
#[test]
fn stale_preview_reused_id_bad_source_and_legacy_writers_fail_without_any_file_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = setup(root);
    let path = file.kdl_path();
    let a = create(root, &path, "A");
    review::execute(root, &path, &a, no_pdf).unwrap();
    let stable = tree(root);
    let mut bad = a.clone();
    bad.operation_id = Uuid::now_v7();
    assert!(review::execute(root, &path, &bad, no_pdf).is_err());
    let mut reused = a.clone();
    reused.intent.reason = "違う内容".into();
    assert!(review::execute(root, &path, &reused, no_pdf).is_err());
    let mut bad = create(root, &path, "B");
    bad.intent.data["preview_digest"] = json!("bad");
    assert!(review::execute(root, &path, &bad, no_pdf).is_err());
    let saved = review::read_version(root, &path, "s", a.operation_id).unwrap();
    let mut bad_source = saved.version.source;
    bad_source.sha256 = "a".repeat(64);
    assert!(review::preview_restore(root, &path, "s", bad_source).is_err());
    for mutation in ["drop", "rewrite", "delete", "bare", "schema", "history"] {
        let mut v = file.read_value().unwrap().unwrap();
        match mutation {
            "drop" => {
                v["sessions"]["s"]
                    .as_object_mut()
                    .unwrap()
                    .remove("review_versions");
            }
            "rewrite" => {
                v["sessions"]["s"]["review_versions"][0]["input"]["reviewer"] = json!("偽")
            }
            "delete" => {
                v["sessions"].as_object_mut().unwrap().remove("s");
            }
            "bare" => v = v["sessions"].clone(),
            "schema" => v["version"] = json!(12),
            _ => {
                v.as_object_mut().unwrap().remove("history");
            }
        }
        assert!(file.save(&v).is_err(), "{mutation}");
        assert!(file.transaction(|_| Ok((v, ()))).is_err(), "{mutation}");
    }
    assert_eq!(tree(root), stable);
}
#[test]
fn legacy_without_history_can_be_reviewed_read_only_but_not_frozen() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = setup(root);
    let mut v = file.read_value().unwrap().unwrap();
    v.as_object_mut().unwrap().remove("history");
    file.save(&v).unwrap();
    let before = tree(root);
    let state = review::read(root, &file.kdl_path(), "s").unwrap();
    assert_eq!(state.summary.total, 960);
    assert!(state.history.is_empty());
    assert!(review::preview(root, &file.kdl_path(), "s", input("A")).is_err());
    assert_eq!(tree(root), before);
}
#[test]
fn confirmed_conditions_and_recorded_answers_are_in_fixed_summary_and_csv() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = setup(root);
    let path = file.kdl_path();
    let state = confirmations::read(root, &path, "s").unwrap();
    let mut request = UpdateRequest {
        target: state.target,
        expected: state.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "confirmation.answer".into(),
            reason: "回答記録".into(),
            data: json!({"id":"q","answer":{"text":"回答番号ABC-123","status":"recorded"}}),
        },
    };
    request.expected = confirmations::execute(root, &path, &request, no_pdf)
        .unwrap()
        .current;
    request.operation_id = Uuid::now_v7();
    let premise_id = Uuid::now_v7();
    request.intent = Intent {
        kind: "premise.save".into(),
        reason: "条件保存".into(),
        data: json!({"id":premise_id,"draft":{"title":"採用済み条件XYZ","statement":"強度24で算定","application":"床全体","scope":{"kind":"session"},"status":"condition","evidence":"設計回答に基づく","confirmation_ids":["q"],"sources":[]}}),
    };
    request.expected = gfp_case_store::premises::execute(root, &path, &request, no_pdf)
        .unwrap()
        .current;
    request.operation_id = Uuid::now_v7();
    request.intent.kind = "premise.adopt".into();
    request.intent.data = json!({"id":premise_id});
    gfp_case_store::premises::execute(root, &path, &request, no_pdf).unwrap();
    let create = create(root, &path, "条件付きA");
    review::execute(root, &path, &create, no_pdf).unwrap();
    let frozen = review::read_version(root, &path, "s", create.operation_id).unwrap();
    let summary = serde_json::to_value(frozen.version.summary).unwrap();
    assert_eq!(
        summary["premises"][0]["adopted"]["content"]["statement"],
        "強度24で算定"
    );
    let csv = review::csv(root, &path, "s", create.operation_id).unwrap();
    assert!(
        csv.contains("回答番号ABC-123")
            && csv.contains("採用済み条件XYZ")
            && csv.contains("強度24で算定")
    );
}
fn edit(root: &Path, file: &CaseFile, change: impl FnOnce(&mut EstimateSession)) {
    file.transaction_locked(|locked| {
        let mut value = locked.cloned_current().unwrap();
        let old = value["sessions"]["s"].clone();
        let mut s: EstimateSession = serde_json::from_value(old.clone())?;
        change(&mut s);
        s.revision += 1;
        let new = serde_json::to_value(s)?;
        let archive = Archive::new(root, &root.join("GFP/estimate"))?;
        let prior = serde_json::from_value(value["history"]["s"].clone())?;
        let state = archive.prepare(
            locked.witness(),
            &Target {
                project_id: "p".into(),
                session_id: "s".into(),
            },
            Some(&old),
            Some(&new),
            Some(&prior),
            |d| Ok(File::open(root.join(d["source_path"].as_str().unwrap()))?),
        )?;
        value["sessions"]["s"] = new;
        value["history"]["s"] = serde_json::to_value(state)?;
        Ok((value, ()))
    })
    .unwrap();
}
#[test]
fn restored_pdf_version_marks_retained_reconciliation_and_missing_bytes_never_fall_back() {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = setup(root);
    let path = file.kdl_path();
    let document = |bytes: &[u8]| json!({"id":"pdf","filename":"架空図面.pdf","source_path":"fixture.pdf","sha256":format!("{:x}",Sha256::digest(bytes)),"size":bytes.len(),"extract":{},"is_primary":true,"uploaded_at":"2026-11-07T00:00:00Z"});
    let v1 = b"%PDF fixture v1";
    std::fs::write(root.join("fixture.pdf"), v1).unwrap();
    edit(root, &file, |s| {
        s.documents = vec![serde_json::from_value(document(v1)).unwrap()]
    });
    let a = create(root, &path, "資料版A");
    review::execute(root, &path, &a, no_pdf).unwrap();
    let source = review::read_version(root, &path, "s", a.operation_id)
        .unwrap()
        .version
        .source;
    let v2 = b"%PDF fixture v2 changed";
    std::fs::write(root.join("fixture.pdf"), v2).unwrap();
    edit(root, &file, |s| {
        s.documents = vec![serde_json::from_value(document(v2)).unwrap()];
        s.reconciliation=vec![serde_json::from_value(json!({"id":"r","name":"後発照合","drawings":[],"scope":[],"links":[{"item_id":"slab","identity":{"category":"土間","name":"土間","spec":"","unit":"m3","sources":[{"document_id":"pdf","page":1}]}}],"decision":null})).unwrap()];
    });
    let p = review::preview_restore(root, &path, "s", source.clone()).unwrap();
    assert!(
        p.after
            .issues
            .iter()
            .any(|i| i.kind == "restored_document_review" && i.id == "pdf"),
        "照合のidentity出典にも資料版差分を知らせる"
    );
    let request = UpdateRequest {
        target: p.target,
        expected: p.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "review.restore".into(),
            reason: "資料版Aへ戻す".into(),
            data: json!({"source":source,"preview_digest":p.digest}),
        },
    };
    review::execute(root, &path, &request, no_pdf).unwrap();
    let current = review::read(root, &path, "s").unwrap();
    assert!(
        current
            .summary
            .issues
            .iter()
            .any(|i| i.kind == "restored_document_review")
    );
    let repeated = review::preview_restore(root, &path, "s", source.clone()).unwrap();
    assert!(
        repeated
            .after
            .issues
            .iter()
            .any(|i| i.kind == "restored_document_review"),
        "再復元してもB資料に基づく保持照合の要見直しを消さない"
    );
    let second = UpdateRequest {
        target: repeated.target,
        expected: repeated.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "review.restore".into(),
            reason: "同じ版へ再復元".into(),
            data: json!({"source":source,"preview_digest":repeated.digest}),
        },
    };
    review::execute(root, &path, &second, no_pdf).unwrap();
    assert!(
        review::read(root, &path, "s")
            .unwrap()
            .summary
            .issues
            .iter()
            .any(|i| i.kind == "restored_document_review")
    );
    let now = file.read_value().unwrap().unwrap();
    assert_eq!(
        now["sessions"]["s"]["reconciliation"][0]["name"],
        "後発照合"
    );
    assert_eq!(
        now["sessions"]["s"]["documents"][0]["sha256"],
        document(v1)["sha256"]
    );
    let reviewed = create(root, &path, "再復元後も条件付き");
    review::execute(root, &path, &reviewed, no_pdf).unwrap();
    let fixed = review::read_version(root, &path, "s", reviewed.operation_id).unwrap();
    assert!(
        fixed
            .version
            .summary
            .issues
            .iter()
            .any(|i| i.kind == "restored_document_review")
    );
    let csv = review::export_csv(root, &path, "s", reviewed.operation_id).unwrap();
    assert!(
        std::fs::read_to_string(root.join(csv.path))
            .unwrap()
            .contains("現在から保持した前提・照合記録を要見直し")
    );
    std::fs::remove_file(root.join(format!(
        "GFP/estimate/source-versions/{:x}.pdf",
        Sha256::digest(v1)
    )))
    .unwrap();
    let broken = tree(root);
    assert!(review::read_version(root, &path, "s", a.operation_id).is_err());
    assert!(review::export_csv(root, &path, "s", a.operation_id).is_err());
    assert!(review::preview_restore(root, &path, "s", source).is_err());
    assert_eq!(tree(root), broken);
    assert_eq!(std::fs::read(root.join("fixture.pdf")).unwrap(), v2);
}

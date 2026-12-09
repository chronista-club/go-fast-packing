// 設計記録: previewの版・再送・拒否前後の全ファイル保持。
use gfp_case_store::{codec::Kind, costing, store::CaseFile};
use gfp_estimate_core::{
    session::{EstimateSession, quantity_calculation, strategy},
    update::{Intent, UpdateRequest},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs::File, path::Path};
use uuid::Uuid;
const CALC: &str = "01900000-0000-7000-8000-000000000001";
fn no_pdf(_: &Value) -> anyhow::Result<File> {
    anyhow::bail!("資料なし")
}
fn tree(p: &Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
    fn visit(base: &Path, p: &Path, out: &mut BTreeMap<std::path::PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(p).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                visit(base, &p, out)
            } else {
                out.insert(
                    p.strip_prefix(base).unwrap().into(),
                    std::fs::read(p).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    visit(p, p, &mut out);
    out
}
fn setup(root: &Path) -> CaseFile {
    setup_case(root, false)
}
fn setup_case(root: &Path, with_pdf: bool) -> CaseFile {
    CaseFile::new(root.join("GFP/project.kdl"), Kind::Project)
        .scoped(root)
        .save(&json!({"id":"p"}))
        .unwrap();
    let items=[("material","m3"),("placement","m3"),("fee","式")].iter().map(|(id,u)|json!({"id":id,"name":id,"category":"架空","quantity":1,"unit":u,"unit_price":0,"source":"manual"})).collect::<Vec<_>>();
    let mut s: EstimateSession =
        serde_json::from_value(json!({"id":"s","project_name":"架空","revision":1,
        "created_at":"2026-11-07T00:00:00Z","updated_at":"2026-11-07T00:00:00Z","items":items}))
        .unwrap();
    if with_pdf {
        use sha2::{Digest, Sha256};
        let bytes = b"%PDF-1.4\nsynthetic fixture\n%%EOF\n";
        std::fs::write(root.join("fixture.pdf"), bytes).unwrap();
        s.documents.push(serde_json::from_value(json!({"id":"pdf","filename":"fixture.pdf","source_path":"fixture.pdf","sha256":format!("{:x}",Sha256::digest(bytes)),"size":bytes.len(),"extract":{},"is_primary":true,"uploaded_at":"2026-11-07T00:00:00Z"})).unwrap());
    }
    strategy::apply(
        &mut s,
        "strategy.save",
        &json!({"content":{"summary":"土間","work_order":["試算"],"hold_policy":"設計未確認"}}),
    )
    .unwrap();
    s.revision += 1;
    strategy::apply(&mut s, "strategy.confirm", &json!({})).unwrap();
    s.revision += 1;
    let d =
        |mm| json!({"mm":mm,"evidence":{"note":"架空寸法","confidence":"assumed","sources":[]}});
    quantity_calculation::apply(&mut s,"quantity_calculation.save",&json!({"id":CALC,"item_id":"material","input":{"kind":"included","model":{"width":d(10000),"length":d(8000),"thickness":d(120),"deductions":[]}}})).unwrap();
    s.revision += 1;
    quantity_calculation::apply(
        &mut s,
        "quantity_calculation.calculate",
        &json!({"id":CALC,"draft_revision":1}),
    )
    .unwrap();
    s.revision += 1;
    let mut other = s.clone();
    other.id = "other".into();
    other.project_name = "別案".into();
    let file = CaseFile::new(root.join("GFP/estimate/sessions.kdl"), Kind::Sessions).scoped(root);
    file.save(&json!({"version":11,"sessions":{"s":s,"other":other}}))
        .unwrap();
    file
}
fn model() -> Value {
    let b = || json!({"kind":"manual","confidence":"assumed","source":"架空","version":"v1","scope":"明示範囲"});
    let p = |amount| json!({"unit_price":amount,"base_price":null,"basis":b()});
    json!({"id":"01900000-0000-7000-8000-000000000002","content":{"calculation_id":CALC,"nodes":[
        {"item_id":"material","method":{"kind":"material"},"price":p(100),"scope":"明示範囲"},
        {"item_id":"placement","method":{"kind":"placement","material_item_id":"material"},"price":p(20),"scope":"明示範囲"},
        {"item_id":"fee","method":{"kind":"rate","target_ids":["material","placement"],"basis_points":1000,"basis":b()},"price":null,"scope":"明示範囲"}
    ],"unrelated":[]}})
}
#[test]
fn dedicated_adoption_is_atomic_retryable_and_preserves_other_plan_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = setup(root);
    let path = file.kdl_path();
    let initial = file.read_value().unwrap().unwrap();
    let state = costing::read(root, &path, "s").unwrap();
    let save = UpdateRequest {
        target: state.target,
        expected: state.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "costing.save".into(),
            reason: "架空依存".into(),
            data: model(),
        },
    };
    let saved = costing::execute(root, &path, &save, no_pdf).unwrap();
    let preview = costing::preview(root, &path, "s", None).unwrap();
    assert_eq!(preview.preview.after_total, 1267); // 960+192+round(1152*0.1)
    let p = &preview.preview;
    let adopt = UpdateRequest {
        target: save.target.clone(),
        expected: saved.current.clone(),
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "costing.adopt".into(),
            reason: "差分確認".into(),
            data: json!({"draft_revision":p.draft_revision,"result_id":p.result_id,"result_revision":p.result_revision,"preview_digest":p.digest,"correction":null}),
        },
    };
    let old_tree = tree(root);
    let receipt = costing::execute(root, &path, &adopt, no_pdf).unwrap();
    let adopted = file.read_value().unwrap().unwrap();
    assert_eq!(adopted["version"], gfp_case_store::codec::SESSIONS_VERSION);
    assert_eq!(adopted["sessions"]["other"], initial["sessions"]["other"]);
    assert_eq!(
        adopted["sessions"]["s"]["items"][0]["quantity_decimal"],
        "9.600"
    );
    let stable = tree(root);
    assert!(
        costing::execute(root, &path, &adopt, no_pdf)
            .unwrap()
            .already_applied
    );
    assert_eq!(tree(root), stable);
    let mut changed = adopt.clone();
    changed.operation_id = Uuid::now_v7();
    assert!(costing::execute(root, &path, &changed, no_pdf).is_err());
    changed.expected = receipt.current;
    changed.intent.data["preview_digest"] = json!("bad");
    assert!(costing::execute(root, &path, &changed, no_pdf).is_err());
    assert_eq!(tree(root), stable);
    for (p, bytes) in old_tree {
        if p != Path::new("GFP/estimate/sessions.kdl") {
            assert_eq!(stable[&p], bytes);
        }
    }
    let mut bad = adopted.clone();
    bad["sessions"]["s"]["items"][0]["unit_price"] = json!(999);
    assert!(file.transaction(|_| Ok((bad, ()))).is_err());
    assert_eq!(tree(root), stable);
    assert!(file.save(&initial).is_err());
    assert_eq!(tree(root), stable);
    let mut without_history = adopted.clone();
    without_history.as_object_mut().unwrap().remove("history");
    assert!(
        file.save(&without_history).is_err(),
        "採用記録の履歴ポインタは除去できない"
    );
    assert_eq!(tree(root), stable);
}

#[test]
fn rejected_legacy_and_missing_adopted_pdf_leave_entire_tree_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = setup_case(root, true);
    let path = file.kdl_path();
    let read = costing::read(root, &path, "s").unwrap();
    let save = UpdateRequest {
        target: read.target,
        expected: read.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "costing.save".into(),
            reason: "保存PDFを含む架空検証".into(),
            data: model(),
        },
    };
    let receipt = costing::execute(root, &path, &save, |d| {
        Ok(File::open(root.join(d["source_path"].as_str().unwrap()))?)
    })
    .unwrap();
    let before = tree(root);
    let value = file.read_value().unwrap().unwrap();
    let mut bad = value.clone();
    bad["sessions"]["s"]["items"][0]["unit_price"] = json!(999);
    assert!(file.save(&bad).is_err());
    assert_eq!(tree(root), before);
    let mut deletion = value.clone();
    deletion["sessions"].as_object_mut().unwrap().remove("s");
    assert!(file.transaction(|_| Ok((deletion, ()))).is_err());
    assert_eq!(tree(root), before);
    let pdf = before
        .keys()
        .find(|p| {
            p.extension().is_some_and(|ext| ext == "pdf") && p.as_path() != Path::new("fixture.pdf")
        })
        .unwrap();
    std::fs::remove_file(root.join(pdf)).unwrap();
    let broken = tree(root);
    let mut next = save;
    next.expected = receipt.current;
    next.operation_id = Uuid::now_v7();
    assert!(
        costing::execute(root, &path, &next, |d| Ok(File::open(
            root.join(d["source_path"].as_str().unwrap())
        )?))
        .is_err()
    );
    assert_eq!(tree(root), broken);
}

fn managed(root: &Path) -> CaseFile {
    let file = setup(root);
    let path = file.kdl_path();
    let state = costing::read(root, &path, "s").unwrap();
    let save = UpdateRequest {
        target: state.target,
        expected: state.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "costing.save".into(),
            reason: "検証".into(),
            data: model(),
        },
    };
    let receipt = costing::execute(root, &path, &save, no_pdf).unwrap();
    let p = costing::preview(root, &path, "s", None).unwrap().preview;
    let adopt = UpdateRequest {
        target: save.target,
        expected: receipt.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "costing.adopt".into(),
            reason: "検証".into(),
            data: json!({"draft_revision":p.draft_revision,"result_id":p.result_id,"result_revision":p.result_revision,"preview_digest":p.digest,"correction":null}),
        },
    };
    costing::execute(root, &path, &adopt, no_pdf).unwrap();
    file
}
#[test]
fn old_schema_cannot_be_published_for_costing_under_any_writer() {
    for writer in ["save", "transaction"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = managed(root);
        let value = file.read_value().unwrap().unwrap();
        let before = tree(root);
        for version in [0, 11] {
            let mut bad = value.clone();
            bad["version"] = json!(version);
            let result = if writer == "save" {
                file.save(&bad)
            } else {
                file.transaction(|_| Ok((bad, ())))
            };
            assert!(result.is_err(), "{writer}: schema{version}");
            assert_eq!(tree(root), before);
        }
        let bare = value["sessions"].clone();
        assert!(file.save(&bare).is_err());
        assert_eq!(tree(root), before);
    }
}
#[test]
fn metadata_edit_does_not_authorize_corrupt_or_stale_history() {
    for writer in ["save", "transaction"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = managed(root);
        let value = file.read_value().unwrap().unwrap();
        let before = tree(root);
        for state in [json!({"deleted":false}), value["history"]["s"].clone()] {
            let mut bad = value.clone();
            bad["sessions"]["s"]["project_name"] = json!("改名");
            bad["sessions"]["s"]["revision"] =
                json!(value["sessions"]["s"]["revision"].as_u64().unwrap() + 1);
            bad["history"]["s"] = state;
            let result = if writer == "save" {
                file.save(&bad)
            } else {
                file.transaction(|_| Ok((bad, ())))
            };
            assert!(
                result.is_err(),
                "{writer}: metadata change must not break history"
            );
            assert_eq!(tree(root), before);
        }
    }
}

#[test]
fn a_new_valid_baseline_cannot_cut_off_the_existing_adoption_chain() {
    for writer in ["save", "transaction"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = managed(root);
        let mut value = file.read_value().unwrap().unwrap();
        value["sessions"]["s"]["project_name"] = json!("新しいbaselineを装う");
        let rev = value["sessions"]["s"]["revision"].as_u64().unwrap();
        value["sessions"]["s"]["revision"] = json!(rev + 1);
        let archive =
            gfp_case_store::history::Archive::new(root, &root.join("GFP/estimate")).unwrap();
        let target = gfp_estimate_core::update::Target {
            project_id: "p".into(),
            session_id: "s".into(),
        };
        let rogue_snap = gfp_case_store::codec::encode(
            Kind::EstimateSnapshot,
            &json!({
                "format_version": 1,
                "target": target,
                "session": value["sessions"]["s"],
                "documents": [],
            }),
        )
        .unwrap();
        use sha2::Digest;
        let rogue_sha = format!("{:x}", sha2::Sha256::digest(rogue_snap.as_bytes()));
        let rogue_dir = root.join("GFP/estimate/history/snapshots");
        std::fs::create_dir_all(&rogue_dir).unwrap();
        std::fs::write(rogue_dir.join(format!("{rogue_sha}.kdl")), &rogue_snap).unwrap();
        let _ = archive;
        let replacement = json!({
            "current": { "sha256": rogue_sha, "size": rogue_snap.len() as u64 },
            "head": Value::Null,
            "deleted": false,
        });
        value["history"]["s"] = serde_json::to_value(replacement).unwrap();
        let before = tree(root);
        let result = if writer == "save" {
            file.save(&value)
        } else {
            file.transaction(|_| Ok((value, ())))
        };
        assert!(
            result.is_err(),
            "{writer}: a valid new baseline must not reset the chain"
        );
        assert_eq!(tree(root), before);
    }
}

// 設計記録: 採用数量・経費を復元しても後発回答を消さない。
#[test]
fn reviewed_adoption_can_be_restored_with_its_math_and_new_upstream_marked_for_review() {
    use gfp_case_store::{confirmations, review_versions as review};
    use gfp_estimate_core::session::review_version::ReviewInput;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = managed(root);
    let path = file.kdl_path();
    let p = review::preview(
        root,
        &path,
        "s",
        ReviewInput {
            name: "A".into(),
            reviewer: "架空担当".into(),
            scope: "土間と経費".into(),
            comment: "".into(),
            acknowledged_unresolved: true,
        },
    )
    .unwrap();
    let a = UpdateRequest {
        target: p.target,
        expected: p.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "review.create".into(),
            reason: "確認".into(),
            data: json!({"input":p.input,"preview_digest":p.digest}),
        },
    };
    review::execute(root, &path, &a, no_pdf).unwrap();
    let csv_a = review::csv(root, &path, "s", a.operation_id).unwrap();
    let mut price = model()["content"]["nodes"][0]["price"].clone();
    price["unit_price"] = json!(120);
    price["basis"]["version"] = json!("訂正版");
    let correction = serde_json::from_value(json!({"item_id":"material","price":price})).unwrap();
    let p = costing::preview(root, &path, "s", Some(correction)).unwrap();
    let repr = UpdateRequest {
        target: a.target.clone(),
        expected: p.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "costing.reprice".into(),
            reason: "価格訂正".into(),
            data: json!({"draft_revision":p.preview.draft_revision,"result_id":p.preview.result_id,"result_revision":p.preview.result_revision,"preview_digest":p.preview.digest,"correction":p.preview.correction}),
        },
    };
    costing::execute(root, &path, &repr, no_pdf).unwrap();
    let state = confirmations::read(root, &path, "s").unwrap();
    let question = UpdateRequest {
        target: state.target,
        expected: state.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "confirmation.add".into(),
            reason: "後発の設計質問".into(),
            data: json!({"id":Uuid::now_v7(),"question":"後発の耐久性確認","evidence":"新しい質疑","item_ids":["material"]}),
        },
    };
    confirmations::execute(root, &path, &question, no_pdf).unwrap();
    let source = review::read_version(root, &path, "s", a.operation_id)
        .unwrap()
        .version
        .source;
    let p = review::preview_restore(root, &path, "s", source.clone()).unwrap();
    assert_eq!(p.after.total, 1267);
    assert!(p.after.issues.iter().any(|i| i.kind == "costing_review"));
    let request = UpdateRequest {
        target: a.target,
        expected: p.current,
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "review.restore".into(),
            reason: "Aの採用額を新しい版へ".into(),
            data: json!({"source":source,"preview_digest":p.digest}),
        },
    };
    review::execute(root, &path, &request, no_pdf).unwrap();
    let now = file.read_value().unwrap().unwrap();
    assert_eq!(
        now["sessions"]["s"]["items"][0]["quantity_decimal"],
        "9.600"
    );
    assert_eq!(now["sessions"]["s"]["items"][0]["unit_price"], 100);
    assert_eq!(
        now["sessions"]["s"]["confirmations"][0]["question"],
        "後発の耐久性確認"
    );
    assert_eq!(
        review::csv(root, &path, "s", a.operation_id).unwrap(),
        csv_a
    );
}

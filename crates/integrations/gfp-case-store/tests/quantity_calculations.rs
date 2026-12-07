use gfp_case_store::{
    codec::Kind, history::Archive, quantity_calculations as calculations, store::CaseFile,
};
use gfp_estimate_core::{
    session::{EstimateSession, strategy},
    update::{Intent, Target, UpdateRequest, Version},
};
use serde_json::{Value, json};
use std::{fs::File, path::Path};
use uuid::Uuid;
fn no_pdf(_: &Value) -> anyhow::Result<File> {
    anyhow::bail!("資料なし")
}
fn tree(root: &Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    fn collect(
        root: &Path,
        p: &Path,
        out: &mut std::collections::BTreeMap<std::path::PathBuf, Vec<u8>>,
    ) {
        for entry in std::fs::read_dir(p).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                collect(root, &p, out)
            } else {
                out.insert(
                    p.strip_prefix(root).unwrap().to_owned(),
                    std::fs::read(p).unwrap(),
                );
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    collect(root, root, &mut out);
    out
}
fn setup(root: &Path) -> (CaseFile, UpdateRequest) {
    CaseFile::new(root.join("GFP/project.kdl"), Kind::Project)
        .scoped(root)
        .save(&json!({"id":"p"}))
        .unwrap();
    let file = CaseFile::new(root.join("GFP/estimate/sessions.kdl"), Kind::Sessions).scoped(root);
    let mut s:EstimateSession=serde_json::from_value(json!({"id":"s","project_name":"架空試算","revision":1,
      "created_at":"2026-11-07T00:00:00Z","updated_at":"2026-11-07T00:00:00Z","documents":[],
      "items":[{"id":"slab","category":"躯体","name":"床","quantity":12,"unit":"m3","unit_price":100,"source":"manual"}],
      "flags":[{"check":"manual","severity":"warn","message":"設計未確認","field":"items.slab.quantity"}]})).unwrap();
    strategy::apply(&mut s,"strategy.save",&json!({"content":{"summary":"架空の土間","work_order":["試算"],"hold_policy":"採用しない"}})).unwrap();
    s.revision += 1;
    strategy::apply(&mut s, "strategy.confirm", &json!({})).unwrap();
    s.revision += 1;
    file.save(&json!({"version":10,"sessions":{"s":s}}))
        .unwrap();
    let evidence = json!({"note":"架空入力","confidence":"assumed","sources":[]});
    let input = json!({"kind":"included","model":{"width":{"mm":10000,"evidence":evidence},"length":{"mm":8000,"evidence":evidence},"thickness":{"mm":120,"evidence":evidence},"deductions":[]}});
    let request = UpdateRequest {
        target: Target {
            project_id: "p".into(),
            session_id: "s".into(),
        },
        expected: Version {
            revision: 3,
            head: None,
        },
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "quantity_calculation.save".into(),
            reason: "試算入力".into(),
            data: json!({"id":Uuid::now_v7(),"item_id":"slab","input":input}),
        },
    };
    (file, request)
}
#[test]
fn correction_reopen_retry_and_conflict_preserve_prices_flags_and_old_history() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (file, save) = setup(root);
    let path = file.kdl_path();
    let old = file.read_value().unwrap().unwrap();
    let saved = calculations::execute(root, &path, &save, no_pdf).unwrap();
    let mut calculate = save.clone();
    calculate.expected = saved.current.clone();
    calculate.operation_id = Uuid::now_v7();
    calculate.intent.kind = "quantity_calculation.calculate".into();
    calculate.intent.data = json!({"id":save.intent.data["id"],"draft_revision":1});
    let calculated = calculations::execute(root, &path, &calculate, no_pdf).unwrap();
    let first = file.read_value().unwrap().unwrap();
    let original_result = first["sessions"]["s"]["quantity_calculations"][0]["result"].clone();
    assert_eq!(
        first["version"],
        gfp_estimate_core::storage::SESSIONS_VERSION
    );
    assert_eq!(original_result["output"]["raw_m3"], "9.6");
    let state = serde_json::from_value(first["history"]["s"].clone()).unwrap();
    let archive = Archive::new(root, path.parent().unwrap()).unwrap();
    let original_versions = archive.versions(&state, &save.target).unwrap();
    let old_history = tree(&root.join("GFP/estimate/history"));
    let mut correction = save.clone();
    correction.operation_id = Uuid::now_v7();
    correction.expected = calculated.current.clone();
    correction.intent.data["input"]["model"]["thickness"]["mm"] = json!(150);
    let corrected = calculations::execute(root, &path, &correction, no_pdf).unwrap();
    let current = serde_json::to_value(calculations::read(root, &path, "s").unwrap()).unwrap();
    assert_eq!(current["calculations"][0]["draft"]["revision"], 2);
    assert_eq!(current["calculations"][0]["result"], original_result);
    assert_eq!(current["reviews"][0]["draft_changed"], true);
    let before_retry = tree(root);
    for request in [&save, &calculate, &correction] {
        let receipt = calculations::execute(root, &path, request, no_pdf).unwrap();
        assert!(receipt.already_applied);
        assert_eq!(receipt.current, corrected.current);
    }
    assert_eq!(tree(root), before_retry);
    let mut stale = calculate.clone();
    stale.operation_id = Uuid::now_v7();
    assert!(calculations::execute(root, &path, &stale, no_pdf).is_err());
    stale.expected = corrected.current.clone();
    assert!(
        calculations::execute(root, &path, &stale, no_pdf).is_err(),
        "旧入力版で再計算しない"
    );
    let mut reused = correction.clone();
    reused.intent.reason = "別操作".into();
    assert!(calculations::execute(root, &path, &reused, no_pdf).is_err());
    assert_eq!(tree(root), before_retry);
    stale.intent.data["draft_revision"] = json!(2);
    let final_receipt = calculations::execute(root, &path, &stale, no_pdf).unwrap();
    let final_value = file.read_value().unwrap().unwrap();
    let session = &final_value["sessions"]["s"];
    assert_eq!(session["quantity_calculations"][0]["result"]["revision"], 2);
    assert_eq!(
        session["quantity_calculations"][0]["result"]["output"]["raw_m3"],
        "12"
    );
    for key in ["items", "flags", "strategy"] {
        assert_eq!(session[key], old["sessions"]["s"][key]);
    }
    let history_now = tree(&root.join("GFP/estimate/history"));
    for (p, bytes) in old_history {
        assert_eq!(history_now[&p], bytes);
    }
    let versions = archive
        .versions(
            &serde_json::from_value(final_value["history"]["s"].clone()).unwrap(),
            &save.target,
        )
        .unwrap();
    assert_eq!(versions.len(), original_versions.len() + 2);
    assert_eq!(
        versions.last().unwrap().snapshot.session,
        original_versions.last().unwrap().snapshot.session
    );
    let mut adopt = stale;
    adopt.expected = final_receipt.current;
    adopt.operation_id = Uuid::now_v7();
    adopt.intent.kind = "quantity_calculation.adopt".into();
    let before = tree(root);
    assert!(calculations::execute(root, &path, &adopt, no_pdf).is_err());
    assert_eq!(tree(root), before);
}

// 設計記録: 拒否は履歴/PDF書込より前。
use super::*;
use serde_json::json;
use std::collections::BTreeMap;
fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, p: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(p).unwrap() {
            let p = entry.unwrap().path();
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
#[tokio::test]
async fn costing_blocks_legacy_item_writers_before_any_archive_write() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("GFP/estimate/sessions.kdl");
    gfp_case_store::store::CaseFile::new(
        root.join("GFP/project.kdl"),
        gfp_case_store::codec::Kind::Project,
    )
    .scoped(root)
    .save(&json!({"id":"p"}))
    .unwrap();
    let store = EstimateSessionStore::open_scoped(path.clone(), None, Some(root.to_path_buf()))
        .await
        .unwrap();
    let row:SessionItem=serde_json::from_value(json!({"id":"material","name":"材料","category":"架空","quantity":1,"unit":"m3","unit_price":100,"source":"manual"})).unwrap();
    let s = store
        .create("架空", vec![], vec![row.clone()], vec![])
        .await
        .unwrap();
    let other = store
        .create("別案", vec![], vec![row.clone()], vec![])
        .await
        .unwrap();
    let read = store.read_costing(&s.id).await.unwrap();
    let request = gfp_estimate_core::update::UpdateRequest {
        target: read.target,
        expected: read.current,
        operation_id: uuid::Uuid::now_v7(),
        intent: gfp_estimate_core::update::Intent {
            kind: "costing.save".into(),
            reason: "依存を下書き".into(),
            data: json!({"id":uuid::Uuid::now_v7(),"content":{"calculation_id":uuid::Uuid::now_v7(),"nodes":[],"unrelated":[]}}),
        },
    };
    store.record_costing(request.clone()).await.unwrap();
    let before = tree(root);
    for patch in [
        json!({"quantity":2}),
        json!({"unit_price":120}),
        json!({"base_price":10}),
        json!({"unit":"式"}),
        json!({"quantity_decimal":"1.000"}),
    ] {
        assert!(store.update_item(&s.id, "material", &patch).await.is_err());
        assert_eq!(tree(root), before);
    }
    assert!(store.add_item(&s.id, row).await.is_err());
    assert_eq!(tree(root), before);
    assert!(store.delete_item(&s.id, "material").await.is_err());
    assert_eq!(tree(root), before);
    assert!(store.delete_session(&s.id, None).await.is_err());
    assert_eq!(tree(root), before);
    assert!(store.preview_costing(&s.id, None).await.is_err());
    assert_eq!(tree(root), before);
    assert!(store.record_costing(request).await.unwrap().already_applied);
    assert_eq!(tree(root), before);
    store
        .update_item(&other.id, "material", &json!({"unit_price":120}))
        .await
        .unwrap();
    assert_eq!(store.get(&s.id).await.unwrap().items[0].unit_price, 100);
}

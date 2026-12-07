//! B2: 設計記録 / docs/design/18-estimate-reconciliation.md
use gfp_estimate_core::estimate::CrossCheckFlag;
use gfp_estimate_core::session::{
    EstimateSession, derived_flags, recompute_derived_flags, session_view,
};
use serde_json::{Value, json};

fn reading(drawing_no: &str, text: &str) -> Value {
    json!({
        "source": {"document_id": "doc", "page": 3, "drawing_no": drawing_no},
        "method": "vision", "text": text, "certainty": "clear"
    })
}

fn row() -> Value {
    json!({"id": "item", "category": "機器工事", "name": "ホイストクレーン",
        "spec": "2.8t", "quantity": 1.0, "unit": "台", "unit_price": 0,
        "source": "manual", "confidence": "placeholder"})
}

fn link() -> Value {
    json!({"item_id": "item", "identity": {
        "category": "機器工事", "name": "ホイストクレーン", "spec": "2.8t", "unit": "台"
    }})
}

fn entry(status: Option<&str>) -> Value {
    let mut e = json!({"id": "target", "name": "ホイストクレーン本体",
        "drawings": [reading("A-030", "ホイストクレーン 2.8t")],
        "scope": [], "links": [], "decision": null});
    if let Some(status) = status {
        e["scope"] = json!([{"reading": reading("A-010", "機器工事の範囲欄"), "status": status}]);
    }
    e
}

fn session(e: Value, items: Vec<Value>) -> EstimateSession {
    serde_json::from_value(json!({
        "id": "s", "project_name": "照合検証", "revision": 1,
        "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T00:00:00Z",
        "documents": [{"id": "doc", "filename": "検証図面.pdf", "extract": {},
            "is_primary": true, "uploaded_at": "2026-01-01T00:00:00Z"}],
        "items": items, "reconciliation": [e], "flags": []
    }))
    .unwrap()
}

fn flags(s: &EstimateSession) -> Vec<CrossCheckFlag> {
    derived_flags(s)
        .into_iter()
        .filter(|f| f.field.as_deref() == Some("reconciliation.target"))
        .collect()
}

fn has(s: &EstimateSession, check: &str) -> bool {
    flags(s).iter().any(|f| f.check == check)
}

#[test]
fn 読取の出典と方法と範囲を保存し表示へ返す() {
    let e = entry(Some("blank"));
    let s = session(e.clone(), vec![]);
    assert_eq!(serde_json::to_value(&s).unwrap()["reconciliation"][0], e);
    assert_eq!(
        serde_json::to_value(session_view(&s)).unwrap()["reconciliation"][0],
        e
    );
}

#[test]
fn 図面の機器を同名の梁だけで計上済みにしない() {
    let mut beam = row();
    beam["name"] = json!("クレーン梁");
    let s = session(entry(None), vec![beam]);
    let f = flags(&s);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].check, "drawing_item_missing");
    for text in ["ホイストクレーン本体", "A-030 p3", "未読", "対応"] {
        assert!(f[0].message.contains(text), "{}", f[0].message);
    }
}

#[test]
fn 空欄と該当行なしと判読不能を別途にしない() {
    for status in ["blank", "not_listed", "unreadable"] {
        let s = session(entry(Some(status)), vec![]);
        assert!(has(&s, "scope_undefined"), "{status}");
        assert!(!has(&s, "scope_conflict"), "{status}");
        assert!(flags(&s).iter().any(|f| f.message.contains("A-010 p3")));
    }
}

#[test]
fn 範囲内の明細不足は図面の記録がなくても検出する() {
    let mut e = entry(Some("included"));
    e["drawings"] = json!([]);
    assert!(has(&session(e, vec![]), "scope_item_missing"));
}

#[test]
fn 別途の記載と図面の実体の併存を確認する() {
    let s = session(entry(Some("excluded")), vec![]);
    assert!(has(&s, "scope_conflict"));
    let f = flags(&s);
    assert!(f[0].message.contains("A-010 p3"));
    assert!(f[0].message.contains("A-030 p3"));
}

#[test]
fn 理由付きの別途確認で併存の指摘を解除する() {
    let mut e = entry(Some("excluded"));
    assert!(has(&session(e.clone(), vec![]), "scope_conflict"));
    e["decision"] =
        json!({"scope": "excluded", "reason": "施主支給の本体は見積対象外と確認", "sources": []});
    assert!(flags(&session(e.clone(), vec![])).is_empty());
    e["links"] = json!([link()]);
    assert!(
        has(&session(e, vec![row()]), "scope_conflict"),
        "別途でも計上が残れば確認する"
    );
}

#[test]
fn 明示した対応明細で不足が解消し金額や確度は変えない() {
    let mut e = entry(Some("included"));
    assert!(has(&session(e.clone(), vec![row()]), "scope_item_missing"));
    e["links"] = json!([link()]);
    let s = session(e, vec![row()]);
    let before = serde_json::to_value(&s).unwrap();
    assert!(flags(&s).is_empty());
    let _ = session_view(&s);
    assert_eq!(serde_json::to_value(&s).unwrap(), before);
}

#[test]
fn 明細の削除と同定内容の変更で再確認に戻る() {
    let mut e = entry(Some("included"));
    e["links"] = json!([link()]);
    let mut s = session(e, vec![row()]);
    s.items[0].name = "クレーン梁".into();
    assert!(has(&s, "reconciliation_reference"));
    assert!(has(&s, "scope_item_missing"));
    s.items.clear();
    assert!(has(&s, "reconciliation_reference"));
    assert!(has(&s, "scope_item_missing"));
}

#[test]
fn 数量と単価だけの変更で対応を失わない() {
    let mut e = entry(Some("included"));
    e["links"] = json!([link()]);
    let mut s = session(e, vec![row()]);
    // このチェックの存在自体は、対応前の不足で確認する。
    assert!(has(
        &session(entry(Some("included")), vec![]),
        "scope_item_missing"
    ));
    s.items[0].quantity = 2.0;
    s.items[0].unit_price = 100;
    assert!(flags(&s).is_empty());
}

#[test]
fn 明細の出典が変わったら以前の対象との対応を再確認する() {
    let mut e = entry(Some("included"));
    e["links"] = json!([link()]);
    let mut s = session(e, vec![row()]);
    s.items[0].sources =
        serde_json::from_value(json!([{"document_id": "doc", "page": 7}])).unwrap();
    assert!(has(&s, "reconciliation_reference"));
    assert!(has(&s, "scope_item_missing"));
}

#[test]
fn 対応明細があっても範囲未読を確定扱いにしない() {
    let mut e = entry(None);
    e["links"] = json!([link()]);
    assert!(has(&session(e, vec![row()]), "scope_undefined"));
}

#[test]
fn 含むと別途の記載が競合したら確認する() {
    let mut e = entry(Some("included"));
    e["scope"]
        .as_array_mut()
        .unwrap()
        .push(json!({"reading": reading("A-011", "機器は別途"), "status": "excluded"}));
    assert!(has(&session(e, vec![]), "scope_conflict"));
}

#[test]
fn 不確かな読取を実体の確定に使わない() {
    let mut e = entry(None);
    e["drawings"][0]["certainty"] = json!("uncertain");
    let s = session(e, vec![]);
    assert!(has(&s, "reconciliation_reading"));
    assert!(!has(&s, "drawing_item_missing"));
}

#[test]
fn 資料が外れた記録を消さず根拠の参照切れを知らせる() {
    let mut s = session(entry(Some("included")), vec![]);
    s.documents.clear();
    assert!(has(&s, "reconciliation_reference"));
    assert!(
        !has(&s, "scope_item_missing"),
        "無効な出典で範囲内と判定しない"
    );
    assert_eq!(
        serde_json::to_value(&s).unwrap()["reconciliation"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn 読み直しと再計算で重複せず資料由来の指摘を保つ() {
    let mut s = session(entry(None), vec![]);
    s.flags = serde_json::from_value(json!([
        {"check": "area_consistency", "severity": "warn", "message": "資料由来"},
        {"check": "scope_conflict", "severity": "warn", "message": "古い指摘"}
    ]))
    .unwrap();
    let view = session_view(&s);
    assert!(view.flags.iter().any(|f| f.check == "drawing_item_missing"));
    assert!(!view.flags.iter().any(|f| f.message == "古い指摘"));
    recompute_derived_flags(&mut s);
    let first = serde_json::to_value(&s).unwrap()["flags"].clone();
    recompute_derived_flags(&mut s);
    assert_eq!(serde_json::to_value(&s).unwrap()["flags"], first);
    assert!(s.flags.iter().any(|f| f.message == "資料由来"));
}

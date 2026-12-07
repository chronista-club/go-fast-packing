//! B1: 一式の仮置きに埋もれる数量確認。
//! 起票: 設計記録 / docs/design/17-quantity-confirmation.md

use gfp_estimate_core::estimate::{CrossCheckFlag, FlagSeverity};
use gfp_estimate_core::session::{
    EstimateSession, ItemConfidence, derived_flags, recompute_derived_flags, session_view,
};
use serde_json::{Value, json};

fn row(id: &str, category: &str, name: &str) -> Value {
    json!({
        "id": id, "category": category, "name": name,
        "quantity": 1.0, "unit": "式", "unit_price": 0,
        "confidence": "placeholder", "source": "manual",
    })
}

fn residence(items: Vec<Value>) -> EstimateSession {
    serde_json::from_value(json!({
        "id": "quantity-check", "project_name": "検証用住宅", "revision": 1,
        "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T00:00:00Z",
        "documents": [], "items": items, "flags": [],
        "use_type": "residence", "structure": "wood",
    }))
    .unwrap()
}

fn quantity_flags(s: &EstimateSession) -> Vec<CrossCheckFlag> {
    derived_flags(s)
        .into_iter()
        .filter(|f| f.check == "quantity_confirmation")
        .collect()
}

#[test]
fn 住宅の仮置き一式を明細と確認内容で示す() {
    let s = residence(vec![
        row("foundation", "基礎工事", "基礎鉄筋・型枠・アンカー"),
        row("timber", "木工事", "構造材・プレカット"),
        row("subtimber", "木工事", "羽柄材・現場加工"),
        row("erection", "木工事", "建方・大工手間"),
        row("water", "給排水衛生設備工事", "給水・排水・給湯配管"),
        row("hvac", "空調工事", "冷媒・ドレン・換気ダクト配管"),
        row("wall", "内装工事", "壁クロス・壁天井下地（天井クロス除く）"),
    ]);
    let flags = quantity_flags(&s);
    assert_eq!(flags.len(), 7, "工種名があっても未確定の数量を指摘する");
    for (item, flag) in s.items.iter().zip(&flags) {
        assert_eq!(flag.field, Some(format!("items.{}.quantity", item.id)));
        assert!(flag.message.contains(&item.name));
        assert_eq!(flag.severity, FlagSeverity::Warn);
        assert!(flag.suggest_confidence.is_none());
    }
    for detail in ["鉄筋", "型枠", "アンカー"] {
        assert!(flags[0].message.contains(detail));
    }
    assert!(flags[1].message.contains("材積"));
    assert!(flags[3].message.contains("建方"));
    assert!(flags[4].message.contains("延長"));
    assert!(flags[6].message.contains("壁面積"));
}

#[test]
fn 確認済みの一式は単価が未確定でも数量を聞き直さない() {
    let mut s = residence(vec![row("f", "基礎工事", "基礎鉄筋・型枠・アンカー")]);
    assert_eq!(quantity_flags(&s).len(), 1);

    // 数量だけ確認できた。単価は未取得なので行全体は仮置きのまま。
    s.items[0].quantity_confidence = Some(ItemConfidence::Confirmed);
    s.items[0].note = "一式の対象範囲と数量根拠は確認済み。単価回答待ち".into();
    assert_eq!(
        s.items[0].effective_confidence(),
        ItemConfidence::Placeholder
    );
    assert!(quantity_flags(&s).is_empty());
    assert!(derived_flags(&s).iter().any(|f| f.check == "confidence"));
    assert_eq!(s.items[0].quantity, 1.0);
    assert_eq!(s.items[0].unit_price, 0);
}

#[test]
fn 重大度は単価ではなく数量の確度から決まる() {
    let mut s = residence(vec![
        row("assumed", "木工事", "構造材・プレカット"),
        row("placeholder", "木工事", "建方・大工手間"),
    ]);
    s.items[0].quantity_confidence = Some(ItemConfidence::Assumed);
    let flags = quantity_flags(&s);
    assert_eq!(flags.len(), 2);
    assert_eq!(flags[0].severity, FlagSeverity::Info);
    assert_eq!(flags[1].severity, FlagSeverity::Warn);
}

#[test]
fn 別行の確定や同じ工種名は未確定行の確認を消さない() {
    let mut s = residence(vec![
        row("confirmed", "基礎工事", "基礎鉄筋"),
        row("pending", "基礎工事", "型枠・アンカー"),
    ]);
    s.items[0].quantity_confidence = Some(ItemConfidence::Confirmed);
    let flags = quantity_flags(&s);
    assert_eq!(flags.len(), 1);
    assert_eq!(flags[0].field.as_deref(), Some("items.pending.quantity"));
}

#[test]
fn 住宅以外や木造でない案件に木工の確認を持ち込まない() {
    use gfp_estimate_core::estimate::{BuildingUse, StructureType};
    let mut s = residence(vec![row("timber", "木工事", "構造材・プレカット")]);
    assert_eq!(quantity_flags(&s).len(), 1);
    for structure in [StructureType::Rc, StructureType::Steel] {
        s.structure = Some(structure);
        assert!(quantity_flags(&s).is_empty());
    }
    s.structure = Some(StructureType::Wood);
    s.use_type = Some(BuildingUse::Factory);
    assert!(quantity_flags(&s).is_empty());
    assert!(quantity_flags(&residence(vec![])).is_empty());
}

#[test]
fn 一式の諸経費や機器を必要数量の不足と決めつけない() {
    let s = residence(vec![
        row("design", "諸経費", "設計・申請・現場管理"),
        row("delivery", "木工事", "構造材運搬費"),
        row(
            "equipment",
            "給排水衛生設備工事",
            "給湯器・便器など機器一式",
        ),
        row("ceiling", "内装工事", "天井クロス"),
        row("floor", "内装工事", "床フローリング"),
        row("paint", "塗装工事", "木部塗装"),
    ]);
    assert!(quantity_flags(&s).is_empty());
}

#[test]
fn 数量単位を持つ行は一式の確認対象にしない() {
    let mut r = row("rebar", "基礎工事", "基礎鉄筋");
    r["unit"] = json!("kg");
    r["quantity"] = json!(500.0);
    assert!(quantity_flags(&residence(vec![r])).is_empty());
}

#[test]
fn 一式の表記ゆれでも数量確認を落とさない() {
    for unit in ["式", "一式", "1式", "１式", "　式　"] {
        let mut r = row("pipe", "給排水工事", "給排水配管");
        r["unit"] = json!(unit);
        r["quantity"] = json!(2.0);
        assert_eq!(quantity_flags(&residence(vec![r])).len(), 1, "{unit}");
    }
}

#[test]
fn 一式だけの工種まとめ行にも確認の手掛かりを返す() {
    let s = residence(vec![
        row("foundation", "基礎工事", "一式"),
        row("timber", "木工事", "木工事一式"),
        row("water", "給排水衛生設備工事", "給排水衛生設備工事"),
        row("interior", "内装工事", "工事一式"),
    ]);
    let flags = quantity_flags(&s);
    assert_eq!(flags.len(), 4);
    assert!(flags[0].message.contains("鉄筋"));
    assert!(flags[1].message.contains("材積"));
    assert!(flags[2].message.contains("延長"));
    assert!(flags[3].message.contains("壁面積"));
}

#[test]
fn 読取で最新の確認を返し再計算で重複や古い指摘を残さない() {
    let mut s = residence(vec![row("wall", "内装工事", "壁クロス")]);
    s.flags.push(CrossCheckFlag {
        check: "area_consistency".into(),
        severity: FlagSeverity::Warn,
        message: "抽出資料の面積差".into(),
        field: None,
        suggest_confidence: None,
    });
    let before = serde_json::to_value(&s).unwrap();
    assert!(
        session_view(&s)
            .flags
            .iter()
            .any(|f| f.check == "quantity_confirmation")
    );
    assert_eq!(
        serde_json::to_value(&s).unwrap(),
        before,
        "読むだけでは保存値を変えない"
    );

    recompute_derived_flags(&mut s);
    let once = serde_json::to_value(&s.flags).unwrap();
    recompute_derived_flags(&mut s);
    assert_eq!(serde_json::to_value(&s.flags).unwrap(), once);
    s.items[0].quantity_confidence = Some(ItemConfidence::Confirmed);
    assert!(
        !session_view(&s)
            .flags
            .iter()
            .any(|f| f.check == "quantity_confirmation")
    );
    recompute_derived_flags(&mut s);
    assert!(!s.flags.iter().any(|f| f.check == "quantity_confirmation"));
    assert!(s.flags.iter().any(|f| f.check == "area_consistency"));
}

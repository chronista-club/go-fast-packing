// 設計記録: design 36 DraftのRED準備。production実装はlead裁定後。
use gfp_estimate_core::session::SessionItem;
use serde_json::json;

fn priced_item(exact: bool) -> SessionItem {
    let mut value = json!({
        "id":"material", "category":"架空検証", "name":"土間材料",
        "quantity":0.145, "unit":"m3", "unit_price":100, "source":"manual"
    });
    if exact {
        value["quantity_decimal"] = json!("0.145");
    }
    serde_json::from_value(value).unwrap()
}

#[test]
fn adopted_decimal_quantity_rounds_half_yen_up() {
    // 145/1000 × 100 = 14.5円。floatの14.499999...に左右されない。
    let item = priced_item(true);
    assert_eq!(item.amount(), 15, "採用数量の正確値から円へ丸める");
    assert_eq!(
        serde_json::to_value(&item).unwrap()["quantity_decimal"],
        "0.145",
        "次の読取でも同じ正確数量を使う"
    );
}

#[test]
fn unadopted_legacy_item_keeps_its_existing_amount_and_shape() {
    let item = priced_item(false);
    assert_eq!(item.amount(), 14, "旧保存値の金額を無操作で変えない");
    assert!(
        serde_json::to_value(&item)
            .unwrap()
            .get("quantity_decimal")
            .is_none()
    );
}

#[test]
fn malformed_or_mismatched_exact_quantity_is_rejected_on_read() {
    for exact in [
        "",
        "NaN",
        "-0.145",
        "0.14",
        "0.1450",
        "00.145",
        "0.146",
        "1000000001.000",
    ] {
        let mut value = serde_json::to_value(priced_item(false)).unwrap();
        value["quantity_decimal"] = json!(exact);
        assert!(
            serde_json::from_value::<SessionItem>(value).is_err(),
            "{exact}"
        );
    }
}

#[test]
fn exact_amount_outside_safe_integer_is_rejected_on_read() {
    let mut value = serde_json::to_value(priced_item(false)).unwrap();
    value["quantity"] = json!(1_000_000_000);
    value["quantity_decimal"] = json!("1000000000.000");
    value["unit_price"] = json!(1_000_000_000_000i64);
    assert!(serde_json::from_value::<SessionItem>(value).is_err());
}

#[test]
fn costing_requires_schema_twelve_to_exclude_old_writers() {
    assert!(gfp_estimate_core::storage::SESSIONS_VERSION >= 12);
}

// 設計記録: schema追加の最初のRED。具体的な入力型はlead裁定後に固める。
use gfp_estimate_core::{session::EstimateSession, storage};
use serde_json::json;

fn legacy() -> EstimateSession {
    serde_json::from_value(json!({
        "id":"s", "project_name":"架空の土間試算", "revision":1,
        "created_at":"2026-11-07T00:00:00Z", "updated_at":"2026-11-07T00:00:00Z",
        "documents":[], "items":[{"id":"slab","name":"土間","category":"躯体",
          "quantity":12.0,"unit":"m3","unit_price":100,"source":"manual"}]
    }))
    .unwrap()
}

#[test]
fn calculation_schema_eleven_keeps_legacy_records_without_empty_new_keys() {
    assert_eq!(
        storage::SESSIONS_VERSION,
        13,
        "計算記録を落とす旧writerに書戻させない"
    );
    let old = serde_json::to_value(legacy()).unwrap();
    assert!(
        old.get("quantity_calculations").is_none(),
        "未導入の履歴に空の新キーを足さない"
    );
    let raw = gfp_case_format::encode(
        gfp_case_format::Kind::Sessions,
        &json!({"version":11,"sessions":{"s":old}}),
    )
    .unwrap();
    let read = storage::decode_sessions::<EstimateSession>(&raw).unwrap();
    assert_eq!(serde_json::to_value(&read["s"]).unwrap(), old);
}

fn evidence() -> serde_json::Value {
    json!({"note":"架空寸法。実図面未確認", "sources":[], "confidence":"assumed"})
}
fn input(w: u64, l: u64, t: u64) -> serde_json::Value {
    json!({"kind":"included","model":{"width":{"mm":w,"evidence":evidence()},
      "length":{"mm":l,"evidence":evidence()},"thickness":{"mm":t,"evidence":evidence()},"deductions":[]}})
}
fn deduction(id: &str, other: &str, x: u64, y: u64, w: u64, l: u64) -> serde_json::Value {
    json!({"id":id,"counterpart_item_id":other,"x_mm":x,"y_mm":y,"width_mm":w,"length_mm":l,"evidence":evidence()})
}
fn id() -> &'static str {
    "01900000-0000-7000-8000-000000000001"
}
fn apply(s: &mut EstimateSession, kind: &str, data: serde_json::Value) -> anyhow::Result<()> {
    gfp_estimate_core::session::quantity_calculation::apply(s, kind, &data)?;
    s.revision += 1;
    Ok(())
}
fn save(s: &mut EstimateSession, input: serde_json::Value) -> anyhow::Result<()> {
    apply(
        s,
        "quantity_calculation.save",
        json!({"id":id(),"item_id":"slab","input":input}),
    )
}
fn calculate(s: &mut EstimateSession, draft_revision: u64) -> anyhow::Result<()> {
    apply(
        s,
        "quantity_calculation.calculate",
        json!({"id":id(),"draft_revision":draft_revision}),
    )
}
fn prepared() -> EstimateSession {
    let mut s = legacy();
    let mut other = s.items[0].clone();
    other.id = "pit".into();
    other.name = "控除相手".into();
    s.items.push(other);
    gfp_estimate_core::session::strategy::apply(&mut s,"strategy.save",&json!({"content":{"summary":"架空の土間","work_order":["試算"],"hold_policy":"実案件へ採用しない"}})).unwrap();
    s.revision += 1;
    gfp_estimate_core::session::strategy::apply(&mut s, "strategy.confirm", &json!({})).unwrap();
    s.revision += 1;
    s
}
fn record(s: &EstimateSession) -> serde_json::Value {
    serde_json::to_value(s).unwrap()["quantity_calculations"][0].clone()
}
fn review(s: &EstimateSession) -> serde_json::Value {
    serde_json::to_value(gfp_estimate_core::session::quantity_calculation::inspect(s)).unwrap()[0]
        .clone()
}
#[test]
fn calculation_record_roundtrip_retains_draft_and_never_appears_adopted() {
    let mut s = prepared();
    save(&mut s, input(10000, 8000, 150)).unwrap();
    let value = serde_json::to_value(&s).unwrap();
    assert_eq!(record(&s)["draft"]["revision"], 1);
    assert!(record(&s)["result"].is_null());
    assert_eq!(
        record(&s)["draft"]["strategy"],
        value["strategy"]["confirmed"]
    );
    let raw = gfp_case_format::encode(
        gfp_case_format::Kind::Sessions,
        &json!({"version":11,"sessions":{"s":value}}),
    )
    .unwrap();
    let reopened = storage::decode_sessions::<EstimateSession>(&raw).unwrap();
    assert_eq!(record(&reopened["s"]), record(&s));
    assert_eq!(
        gfp_estimate_core::session::session_view(&s)
            .quantity_calculations
            .len(),
        1
    );
}
#[test]
fn two_arithmetic_paths_match_known_values_rounding_boundaries_and_maximum() {
    for (w, l, t, exact, raw, candidate) in [
        (10000, 8000, 150, "12000000000", "12", "12.000"),
        (1, 1, 1, "1", "0.000000001", "0.000"),
        (499999, 1, 1, "499999", "0.000499999", "0.000"),
        (500000, 1, 1, "500000", "0.0005", "0.001"),
        (500001, 1, 1, "500001", "0.000500001", "0.001"),
        (
            1000000,
            1000000,
            1000000,
            "1000000000000000000",
            "1000000000",
            "1000000000.000",
        ),
    ] {
        let mut s = prepared();
        let before = serde_json::to_value(&s).unwrap();
        save(&mut s, input(w, l, t)).unwrap();
        calculate(&mut s, 1).unwrap();
        let out = record(&s)["result"]["output"].clone();
        assert_eq!(out["exact_mm3"], exact);
        assert_eq!(out["raw_m3"], raw);
        assert_eq!(out["candidate_m3"], candidate);
        assert_eq!(out["check"]["exact_mm3"], exact);
        assert_eq!(out["check"]["difference_mm3"], "0");
        assert_eq!(out["check"]["tolerance_mm3"], "0");
        for key in [
            "items",
            "flags",
            "strategy",
            "premises",
            "confirmations",
            "documents",
        ] {
            assert_eq!(serde_json::to_value(&s).unwrap()[key], before[key], "{key}");
        }
    }
}
#[test]
fn deductions_are_spatial_and_zero_is_a_calculated_result() {
    let mut s = prepared();
    let mut i = input(10000, 8000, 150);
    i["model"]["deductions"] = json!([deduction("opening", "pit", 1000, 1000, 2000, 1000)]);
    save(&mut s, i).unwrap();
    calculate(&mut s, 1).unwrap();
    let out = record(&s)["result"]["output"].clone();
    assert_eq!(out["exact_mm3"], "11700000000");
    assert_eq!(out["check"]["exact_mm3"], "11700000000");
    assert_eq!(out["candidate_m3"], "11.700");
    let mut i = input(10000, 8000, 150);
    i["model"]["deductions"] = json!([deduction("all", "pit", 0, 0, 10000, 8000)]);
    save(&mut s, i).unwrap();
    calculate(&mut s, 2).unwrap();
    assert_eq!(record(&s)["result"]["output"]["raw_m3"], "0");
    assert_eq!(record(&s)["draft"]["input"]["kind"], "included");
}
#[test]
fn touching_deductions_are_allowed_but_one_mm_overlap_and_invalid_inputs_are_rejected() {
    let mut s = prepared();
    let mut other = s.items[1].clone();
    other.id = "pit2".into();
    s.items.push(other);
    // 入力検証は基準が古くても下書き保存で実行する。
    let mut touching = input(10000, 8000, 150);
    touching["model"]["deductions"] = json!([
        deduction("a", "pit", 0, 0, 1000, 1000),
        deduction("b", "pit2", 1000, 0, 1000, 1000)
    ]);
    save(&mut s, touching.clone()).unwrap();
    let mut invalid = vec![];
    let mut overlap = touching.clone();
    overlap["model"]["deductions"][1]["x_mm"] = json!(999);
    invalid.push(overlap);
    for field in ["id", "counterpart_item_id"] {
        let mut duplicate = touching.clone();
        duplicate["model"]["deductions"][1][field] =
            duplicate["model"]["deductions"][0][field].clone();
        invalid.push(duplicate);
    }
    for other in ["slab", "unknown"] {
        let mut bad = touching.clone();
        bad["model"]["deductions"][0]["counterpart_item_id"] = json!(other);
        invalid.push(bad);
    }
    let mut outside = touching.clone();
    outside["model"]["deductions"][0]["x_mm"] = json!(10000);
    invalid.push(outside);
    for value in [
        json!(0),
        json!(-1),
        json!(1.5),
        json!(1000001),
        json!("NaN"),
        json!("Infinity"),
        json!(null),
    ] {
        let mut bad = input(10000, 8000, 150);
        bad["model"]["width"]["mm"] = value;
        invalid.push(bad);
    }
    invalid.push(json!({"kind":"excluded","reason":" "}));
    let before = serde_json::to_value(&s).unwrap();
    for bad in invalid {
        assert!(save(&mut s, bad.clone()).is_err(), "{bad}");
        assert_eq!(serde_json::to_value(&s).unwrap(), before);
    }
}
#[test]
fn correction_exclusion_and_recalculation_keep_the_previous_result_separate() {
    let mut s = prepared();
    save(&mut s, input(10000, 8000, 120)).unwrap();
    calculate(&mut s, 1).unwrap();
    let prior = record(&s)["result"].clone();
    save(&mut s, input(10000, 8000, 150)).unwrap();
    assert_eq!(record(&s)["result"], prior);
    assert_eq!(review(&s)["draft_changed"], true);
    assert!(calculate(&mut s, 1).is_err());
    calculate(&mut s, 2).unwrap();
    assert_eq!(record(&s)["result"]["revision"], 2);
    assert_eq!(review(&s)["draft_changed"], false);
    assert_eq!(record(&s)["result"]["output"]["raw_m3"], "12");
    let result = record(&s)["result"].clone();
    save(
        &mut s,
        json!({"kind":"excluded","reason":"架空の対象外確認"}),
    )
    .unwrap();
    assert_eq!(record(&s)["result"], result);
    assert_eq!(review(&s)["draft_changed"], true);
    assert!(calculate(&mut s, 3).is_err());
    assert!(apply(&mut s, "quantity_calculation.adopt", json!({"id":id()})).is_err());
}
#[test]
fn unconfirmed_changed_basis_and_missing_counterparts_block_calculation_without_rewriting_result() {
    let mut unconfirmed = legacy();
    save(&mut unconfirmed, input(1000, 1000, 100)).unwrap();
    assert!(calculate(&mut unconfirmed, 1).is_err());
    let mut s = prepared();
    let mut i = input(10000, 8000, 150);
    i["model"]["deductions"] = json!([deduction("a", "pit", 0, 0, 1000, 1000)]);
    save(&mut s, i).unwrap();
    calculate(&mut s, 1).unwrap();
    let old = record(&s)["result"].clone();
    s.items.retain(|i| i.id != "pit");
    assert_eq!(review(&s)["missing_item_ids"], json!(["pit"]));
    assert!(calculate(&mut s, 1).is_err());
    assert_eq!(record(&s)["result"], old);
    let mut s = prepared();
    save(&mut s, input(1000, 1000, 100)).unwrap();
    calculate(&mut s, 1).unwrap();
    s.strategy
        .as_mut()
        .unwrap()
        .confirmed
        .as_mut()
        .unwrap()
        .revision += 1;
    assert_eq!(review(&s)["strategy_changed"], true);
    assert!(calculate(&mut s, 1).is_err());
    let mut s = prepared();
    save(&mut s, input(1000, 1000, 100)).unwrap();
    s.items[0].name = "名称を訂正".into();
    assert_eq!(review(&s)["upstream_changed"], true);
    assert!(calculate(&mut s, 1).is_err());
}

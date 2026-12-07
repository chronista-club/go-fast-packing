// 設計記録 / spec 36: 入力値から独立した既知期待金額で照合する。
use gfp_estimate_core::session::{EstimateSession, costing, quantity_calculation, strategy};
use serde_json::{Value, json};

const CALC: &str = "01900000-0000-7000-8000-000000000001";
const COST: &str = "01900000-0000-7000-8000-000000000002";

fn basis(scope: &str) -> Value {
    json!({"kind":"manual","confidence":"assumed","source":"架空の検証単価","version":"v1","scope":scope})
}
fn price(p: i64, base: i64, scope: &str) -> Value {
    json!({"unit_price":p,"base_price":base,"basis":basis(scope)})
}
fn model() -> Value {
    json!({"calculation_id":CALC,"nodes":[
        {"item_id":"material","method":{"kind":"material"},"price":price(100,0,"材料のみ"),"scope":"材料のみ"},
        {"item_id":"placement","method":{"kind":"placement","material_item_id":"material"},"price":price(20,50,"打設のみ"),"scope":"打設のみ"},
        {"item_id":"fixed","method":{"kind":"fixed"},"price":price(30,0,"固定運搬"),"scope":"固定運搬"},
        {"item_id":"fee","method":{"kind":"rate","target_ids":["material","placement","fixed"],"basis_points":1000,"basis":basis("3行のみ10%")},"price":null,"scope":"3行のみ10%"}
    ],"unrelated":[{"item_id":"other","reason":"別棟で土間変更と独立"}]})
}
fn fixture() -> EstimateSession {
    let items = ["material", "placement", "fixed", "fee", "other"]
        .iter()
        .map(|id| {
            json!({
                "id":id,"name":id,"category":"架空","quantity":1.0,
                "unit":if ["material","placement"].contains(id) {"m3"} else {"式"},
                "unit_price":0,"source":"manual","quantity_confidence":"placeholder"
            })
        })
        .collect::<Vec<_>>();
    let mut s: EstimateSession = serde_json::from_value(json!({"id":"s","project_name":"架空採用",
        "revision":1,"created_at":"2026-11-07T00:00:00Z","updated_at":"2026-11-07T00:00:00Z",
        "items":items,"flags":[{"check":"manual","severity":"warn","message":"設計回答待ち","field":"material"}]})).unwrap();
    strategy::apply(&mut s,"strategy.save",&json!({"content":{"summary":"土間限定","work_order":["計算"],"hold_policy":"設計回答待ち"}})).unwrap();
    s.revision += 1;
    strategy::apply(&mut s, "strategy.confirm", &json!({})).unwrap();
    s.revision += 1;
    slab(&mut s, 120);
    s
}
fn slab(s: &mut EstimateSession, t: u64) {
    let dim = |mm| json!({"mm":mm,"evidence":{"note":"架空","sources":[],"confidence":"assumed"}});
    quantity_calculation::apply(s,"quantity_calculation.save",&json!({"id":CALC,"item_id":"material","input":{"kind":"included","model":{"width":dim(10000),"length":dim(8000),"thickness":dim(t),"deductions":[]}}})).unwrap();
    s.revision += 1;
    let rev = s.quantity_calculations[0].draft.revision;
    quantity_calculation::apply(
        s,
        "quantity_calculation.calculate",
        &json!({"id":CALC,"draft_revision":rev}),
    )
    .unwrap();
    s.revision += 1;
}
fn save(s: &mut EstimateSession, content: Value) -> anyhow::Result<()> {
    costing::apply(s, "costing.save", &json!({"id":COST,"content":content}))?;
    s.revision += 1;
    Ok(())
}
fn commit(s: &mut EstimateSession, p: &costing::Preview, kind: &str) -> anyhow::Result<()> {
    costing::apply(
        s,
        kind,
        &json!({"draft_revision":p.draft_revision,"result_id":p.result_id,
        "result_revision":p.result_revision,"preview_digest":p.digest,"correction":p.correction}),
    )?;
    s.revision += 1;
    Ok(())
}
#[test]
fn adopts_all_costs_then_reuses_quantity_for_price_only_correction() {
    let mut s = fixture();
    let initial = serde_json::to_value(&s).unwrap();
    save(&mut s, model()).unwrap();
    assert_eq!(serde_json::to_value(&s.items).unwrap(), initial["items"]);
    let p = costing::preview(&s, None).unwrap();
    assert_eq!(
        p.rows.iter().map(|r| r.after.amount).collect::<Vec<_>>(),
        vec![960, 242, 30, 123]
    );
    assert_eq!(
        (p.before_total, p.after_total, p.difference),
        (0, 1355, 1355)
    );
    commit(&mut s, &p, "costing.adopt").unwrap();
    let first = serde_json::to_value(&s).unwrap();
    slab(&mut s, 150);
    assert!(costing::inspect(&s).unwrap().needs_review);
    assert_eq!(s.items[0].amount(), 960);
    let p = costing::preview(&s, None).unwrap();
    assert_eq!(p.after_total, 1672);
    commit(&mut s, &p, "costing.adopt").unwrap();
    let calculation = s.quantity_calculations.clone();
    let correction =
        serde_json::from_value(json!({"item_id":"material","price":price(120,0,"材料のみ")}))
            .unwrap();
    let p = costing::preview(&s, Some(correction)).unwrap();
    assert_eq!((p.after_total, p.difference), (1936, 264));
    commit(&mut s, &p, "costing.reprice").unwrap();
    assert_eq!(s.quantity_calculations, calculation);
    assert_eq!(s.items[4].amount(), 0);
    assert_eq!(
        s.items[0].quantity_confidence,
        Some(gfp_estimate_core::session::ItemConfidence::Placeholder)
    );
    assert!(s.flags.iter().any(|f| f.check == "manual"));
    assert!(!costing::inspect(&s).unwrap().needs_review);
    assert_eq!(first["items"][0]["quantity_decimal"], "9.600");
}
#[test]
fn changed_preview_and_unknown_graphs_never_adopt() {
    let mut s = fixture();
    save(&mut s, model()).unwrap();
    let p = costing::preview(&s, None).unwrap();
    s.revision += 1;
    let before = serde_json::to_value(&s).unwrap();
    assert!(commit(&mut s, &p, "costing.adopt").is_err());
    assert_eq!(serde_json::to_value(&s).unwrap(), before);
    let mut bad = Vec::new();
    let mut m = model();
    m["unrelated"] = json!([]);
    bad.push(m);
    let mut m = model();
    m["nodes"][3]["method"]["target_ids"] = json!(["missing"]);
    bad.push(m);
    let mut m = model();
    m["nodes"][3]["method"]["target_ids"] = json!(["fee"]);
    bad.push(m);
    let mut m = model();
    m["nodes"][3]["method"]["target_ids"] = json!(["material", "material"]);
    bad.push(m);
    let mut m = model();
    m["nodes"][1]["item_id"] = json!("material");
    bad.push(m);
    let mut m = model();
    m["nodes"][0]["price"] = Value::Null;
    bad.push(m);
    for m in bad {
        let mut copy = fixture();
        if save(&mut copy, m).is_ok() {
            assert!(costing::preview(&copy, None).is_err());
        }
    }
}
#[test]
fn zero_quantity_keeps_base_and_fixed_costs_and_rates_round_once() {
    // 小さい土間の四捨五入0.000を使う。全控除0も数量側で検証する。
    let mut s = fixture();
    let mut c = s.quantity_calculations[0].draft.input.clone();
    if let quantity_calculation::Input::Included { model } = &mut c {
        model.width.mm = 1;
        model.length.mm = 1;
        model.thickness.mm = 1;
    }
    quantity_calculation::apply(
        &mut s,
        "quantity_calculation.save",
        &json!({"id":CALC,"item_id":"material","input":c}),
    )
    .unwrap();
    s.revision += 1;
    let rev = s.quantity_calculations[0].draft.revision;
    quantity_calculation::apply(
        &mut s,
        "quantity_calculation.calculate",
        &json!({"id":CALC,"draft_revision":rev}),
    )
    .unwrap();
    s.revision += 1;
    for (rate, fee) in [(0, 0), (10000, 80), (625, 5)] {
        let mut m = model();
        m["nodes"][3]["method"]["basis_points"] = json!(rate);
        save(&mut s, m).unwrap();
        let p = costing::preview(&s, None).unwrap();
        assert_eq!(
            p.rows.iter().map(|r| r.after.amount).collect::<Vec<_>>(),
            vec![0, 50, 30, fee]
        );
    }
}
#[test]
fn total_overflow_and_stale_result_block_adoption() {
    let mut s = fixture();
    save(&mut s, model()).unwrap();
    s.items[4].quantity = 1e9;
    s.items[4].unit_price = 1_000_000_000_000;
    assert!(costing::preview(&s, None).is_err());
    let mut s = fixture();
    save(&mut s, model()).unwrap();
    s.quantity_calculations[0].draft.revision += 1;
    assert!(costing::preview(&s, None).is_err());
}

#[test]
fn costing_is_visible_in_session_readout() {
    let mut s = fixture();
    save(&mut s, model()).unwrap();
    let view = serde_json::to_value(gfp_estimate_core::session::session_view(&s)).unwrap();
    assert_eq!(view["costing"]["id"], COST);
    assert_eq!(view["costing_review"]["can_adopt"], true);
}

#[test]
fn saved_costing_pins_rule_and_rejects_rehashed_inconsistent_totals() {
    use sha2::{Digest, Sha256};
    let mut s = fixture();
    save(&mut s, model()).unwrap();
    let p = costing::preview(&s, None).unwrap();
    commit(&mut s, &p, "costing.adopt").unwrap();
    let raw = serde_json::to_value(&s).unwrap();
    assert_eq!(raw["costing"]["draft"]["currency"], "JPY");
    assert_eq!(raw["costing"]["draft"]["rule_version"], 1);
    for field in ["before_total", "after_total", "difference"] {
        let mut bad = s.clone();
        let preview = &mut bad
            .costing
            .as_mut()
            .unwrap()
            .adopted
            .as_mut()
            .unwrap()
            .preview;
        match field {
            "before_total" => preview.before_total += 1,
            "after_total" => preview.after_total += 1,
            _ => preview.difference += 1,
        };
        preview.digest.clear();
        preview.digest = format!("{:x}", Sha256::digest(serde_json::to_vec(preview).unwrap()));
        assert!(costing::guard::validate_saved(&bad).is_err(), "{field}");
    }
}
#[test]
fn adopted_csv_and_session_totals_match_exact_half_yen_and_graph_rates() {
    let mut s = fixture();
    save(&mut s, model()).unwrap();
    let p = costing::preview(&s, None).unwrap();
    commit(&mut s, &p, "costing.adopt").unwrap();
    let csv = gfp_estimate_core::session::session_to_csv(&s);
    assert!(csv.contains(",合計,,,,,,1355,,,"));
    assert_eq!(gfp_estimate_core::session::session_view(&s).total, 1355);
}

#[test]
fn chained_rates_use_only_direct_targets_and_safe_total_difference() {
    let mut s = fixture();
    let mut m = model();
    m["unrelated"] = json!([]);
    m["nodes"].as_array_mut().unwrap().push(json!({"item_id":"other","scope":"率行と固定費","price":null,"method":{"kind":"rate","target_ids":["fee","fixed"],"basis_points":5000,"basis":basis("率行と固定費")}}));
    save(&mut s, m).unwrap();
    let p = costing::preview(&s, None).unwrap();
    assert_eq!(p.rows[4].after.amount, 77);
    assert_eq!(p.after_total, 1432);
    // 各before/afterは±5e15で安全整数だが、差額1e16は安全整数を超える。
    let mut s = fixture();
    let mut input = s.quantity_calculations[0].draft.input.clone();
    if let quantity_calculation::Input::Included { model } = &mut input {
        model.width.mm = 1000000;
        model.length.mm = 1000000;
        model.thickness.mm = 1000000;
    }
    quantity_calculation::apply(
        &mut s,
        "quantity_calculation.save",
        &json!({"id":CALC,"item_id":"material","input":input}),
    )
    .unwrap();
    s.revision += 1;
    quantity_calculation::apply(
        &mut s,
        "quantity_calculation.calculate",
        &json!({"id":CALC,"draft_revision":2}),
    )
    .unwrap();
    s.revision += 1;
    s.items[0].quantity = -1e9;
    s.items[0].unit_price = 5000000;
    let mut m = model();
    m["nodes"][0]["price"] = price(5000000, 0, "材料のみ");
    m["nodes"][1]["price"] = price(0, 0, "打設のみ");
    m["nodes"][2]["price"] = price(0, 0, "固定運搬");
    m["nodes"][3]["method"]["basis_points"] = json!(0);
    save(&mut s, m).unwrap();
    assert!(costing::preview(&s, None).is_err());
}

#[test]
fn price_correction_records_revised_scope_and_keeps_quantity_result() {
    let mut s = fixture();
    save(&mut s, model()).unwrap();
    let p = costing::preview(&s, None).unwrap();
    commit(&mut s, &p, "costing.adopt").unwrap();
    let calculation = s.quantity_calculations.clone();
    let mut value = price(120, 0, "材料・新しい納品範囲");
    value["basis"]["version"] = json!("回答2");
    let correction = costing::PriceCorrection {
        item_id: "material".into(),
        price: serde_json::from_value(value).unwrap(),
    };
    let p = costing::preview(&s, Some(correction)).unwrap();
    commit(&mut s, &p, "costing.reprice").unwrap();
    assert_eq!(s.quantity_calculations, calculation);
    assert_eq!(
        s.costing.as_ref().unwrap().draft.content.nodes[0].scope,
        "材料・新しい納品範囲"
    );
    costing::guard::validate_saved(&s).unwrap();
}

#[test]
fn upstream_document_removal_keeps_adopted_money_but_requires_review() {
    let mut s = fixture();
    s.documents.push(serde_json::from_value(json!({"id":"pdf","filename":"架空.pdf","sha256":"a".repeat(64),"size":100,"extract":{},"is_primary":true,"uploaded_at":"2026-11-07T00:00:00Z"})).unwrap());
    strategy::apply(&mut s,"strategy.save",&json!({"content":{"summary":"資料入り架空土間","work_order":["計算"],"hold_policy":"設計未回答"}})).unwrap();
    s.revision += 1;
    strategy::apply(&mut s, "strategy.confirm", &json!({})).unwrap();
    s.revision += 1;
    slab(&mut s, 120);
    save(&mut s, model()).unwrap();
    let p = costing::preview(&s, None).unwrap();
    commit(&mut s, &p, "costing.adopt").unwrap();
    let items = serde_json::to_value(&s.items).unwrap();
    s.documents.clear();
    s.revision += 1;
    assert!(costing::inspect(&s).unwrap().needs_review);
    assert!(!costing::inspect(&s).unwrap().can_adopt);
    assert_eq!(serde_json::to_value(&s.items).unwrap(), items);
    costing::guard::validate_saved(&s).unwrap();
}

#[test]
fn reclassifying_adopted_cost_as_unrelated_keeps_exact_value_and_can_readopt() {
    let mut s = fixture();
    save(&mut s, model()).unwrap();
    let p = costing::preview(&s, None).unwrap();
    commit(&mut s, &p, "costing.adopt").unwrap();
    let fixed = serde_json::to_value(&s.items[2]).unwrap();
    let mut m = model();
    m["nodes"].as_array_mut().unwrap().remove(2);
    m["nodes"][2]["method"]["target_ids"] = json!(["material", "placement"]);
    m["nodes"][2]["scope"] = json!("材料・打設のみ");
    m["nodes"][2]["method"]["basis"]["scope"] = json!("材料・打設のみ");
    m["unrelated"]
        .as_array_mut()
        .unwrap()
        .push(json!({"item_id":"fixed","reason":"別範囲と判明したため現在額を保持"}));
    save(&mut s, m).unwrap();
    let p = costing::preview(&s, None).unwrap();
    assert_eq!(p.after_total, 1352);
    commit(&mut s, &p, "costing.adopt").unwrap();
    costing::guard::validate_saved(&s).unwrap();
    assert_eq!(serde_json::to_value(&s.items[2]).unwrap(), fixed);
    slab(&mut s, 150);
    let p = costing::preview(&s, None).unwrap();
    assert_eq!(p.after_total, 1669);
    commit(&mut s, &p, "costing.adopt").unwrap();
    costing::guard::validate_saved(&s).unwrap();
    assert_eq!(serde_json::to_value(&s.items[2]).unwrap(), fixed);
}
#[test]
fn review_summary_keeps_retired_adoption_and_explains_direct_rate_basis() {
    use gfp_estimate_core::session::review_version;
    let mut s = fixture();
    save(&mut s, model()).unwrap();
    let p = costing::preview(&s, None).unwrap();
    commit(&mut s, &p, "costing.adopt").unwrap();
    let summary = serde_json::to_value(review_version::summarize(&s).unwrap()).unwrap();
    assert!(
        summary["rows"][3]["amount_basis"]
            .as_str()
            .is_some_and(|s| s.contains("1000/10000")
                && s.contains("960")
                && s.contains("242")
                && s.contains("30")),
        "率経費の直接の基礎を示す"
    );
    let mut m = model();
    m["nodes"].as_array_mut().unwrap().remove(2);
    m["nodes"][2]["method"]["target_ids"] = json!(["material", "placement"]);
    m["unrelated"]
        .as_array_mut()
        .unwrap()
        .push(json!({"item_id":"fixed","reason":"別範囲なので保持"}));
    save(&mut s, m).unwrap();
    let p = costing::preview(&s, None).unwrap();
    commit(&mut s, &p, "costing.adopt").unwrap();
    let summary = review_version::summarize(&s).unwrap();
    let retired = &summary.rows[2];
    assert_eq!(retired.quantity_status, "retained_adoption");
    assert!(retired.inclusion.contains("別範囲なので保持"));
    assert!(
        !summary
            .issues
            .iter()
            .any(|i| i.kind == "quantity_unrecorded" && i.id == "fixed")
    );
}

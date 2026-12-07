//! 展開図からの数量（積算への接続、spec 16 REQ-PLAN-014）。積算の通常明細への引継ぎ候補を返す。

use cad_plan::mcp::{PlanMcp, QuantitiesInput, WriteInput};
use cad_plan::qty::{Confidence, quantities};
use cad_plan::{parse, validate};
use rmcp::handler::server::wrapper::Parameters;

const SURVEY: &str = include_str!("fixtures/survey-washitsu.gfp");

/// 全部測ってある 6 畳 (内法 2,730 × 3,640、天井 2,400)。全面の仕上を替え、ドアと窓も交換する
const MEASURED: &str = r#"gfp version=1
building "b" {
    floor "1F" level=0 height=2400 {
        elevation "洋室" height=2400 {
            finish "壁" "クロス張替"
            finish "天井" "クロス張替"
            finish "床" "フローリング張替"
            finish "廻り縁" "木製"
            finish "幅木" "木製"
            face "北" width=3640 {
                chain 1270 1100 1270
                opening "窓" span=2 height=1100 sill=900 kind="引違い窓" keep=#false
            }
            face "東" width=2730 {
                chain 1950 780
                opening "ドア" span=2 height=2000 kind="開き戸" keep=#false
            }
            face "南" width=3640
            face "西" width=2730
        }
    }
}
"#;

/// 和室のメモに、利用者に聞いて分かった工事の範囲 (finish) と建具の扱い (keep) を足す
fn survey_with(finishes: &str, keep: &str) -> String {
    let mut text = SURVEY.replace(
        "source=\"1792719270389.jpg\" {\n",
        &format!("source=\"1792719270389.jpg\" {{\n{finishes}"),
    );
    for o in [
        "opening span=1 height=1820",
        "opening \"窓\" span=4 height=925 sill=1050 guess=\"sill\"",
        "opening span=2 height=960 sill=650 guess=\"sill\"",
        "opening span=6 height=960 sill=650 guess=\"height sill\"",
    ] {
        assert!(text.contains(o), "{o}");
        text = text.replace(o, &format!("{o} {keep}"));
    }
    text
}

fn item<'a>(
    items: &'a [cad_plan::qty::QuantityItem],
    name: &str,
) -> &'a cad_plan::qty::QuantityItem {
    items.iter().find(|i| i.name == name).unwrap_or_else(|| {
        panic!(
            "{name} が無い: {:?}",
            items.iter().map(|i| &i.name).collect::<Vec<_>>()
        )
    })
}

#[test]
fn a_measured_room_gives_confirmed_finish_quantities() {
    let plan = parse(MEASURED).unwrap();
    let q = quantities(&plan);
    assert!(q.to_confirm.is_empty(), "{:?}", q.to_confirm);
    let items = q.items;
    // 壁: 周長 12.74 m × 2.4 = 30.576 − 窓 1.1 × 1.1 − ドア 0.78 × 2.0 = 27.806
    let wall = item(&items, "壁 仕上 (洋室)");
    assert_eq!(wall.category, "内装仕上工事");
    assert_eq!(wall.spec, "クロス張替");
    assert_eq!(wall.unit, "㎡");
    assert!((wall.quantity - 27.81).abs() < 1e-9, "{}", wall.quantity);
    assert_eq!(wall.quantity_confidence, Confidence::Confirmed);
    assert!(wall.basis.contains("開口"), "{}", wall.basis);
    // 天井・床: 南北の幅 3,640 × 東西の幅 2,730 (矩形とみなす)
    let ceiling = item(&items, "天井 仕上 (洋室)");
    assert!(
        (ceiling.quantity - 9.94).abs() < 1e-9,
        "{}",
        ceiling.quantity
    );
    assert!(ceiling.basis.contains("矩形"), "{}", ceiling.basis);
    assert!((item(&items, "床 仕上 (洋室)").quantity - 9.94).abs() < 1e-9);
    // 廻り縁 = 周長、幅木 = 周長 − 床まで届く開口 (ドア 780)
    assert!((item(&items, "廻り縁 (洋室)").quantity - 12.74).abs() < 1e-9);
    let base = item(&items, "幅木 (洋室)");
    assert_eq!(base.unit, "m");
    assert!((base.quantity - 11.96).abs() < 1e-9, "{}", base.quantity);
    // 建具: 種類と寸法ごとに箇所
    let door = item(&items, "開き戸 W780×H2,000 (洋室)");
    assert_eq!(door.category, "建具工事");
    assert_eq!((door.quantity, door.unit.as_str()), (1.0, "箇所"));
    assert_eq!(door.quantity_confidence, Confidence::Confirmed);
    assert!(
        items
            .iter()
            .any(|i| i.name == "引違い窓 W1,100×H1,100 (洋室)")
    );
}

#[test]
fn a_memo_without_the_scope_gives_questions_not_rows() {
    // メモには寸法しか無い: 何の工事か (finish) も、建具を替えるかも書いていない
    let q = quantities(&parse(SURVEY).unwrap());
    assert!(
        q.items.is_empty(),
        "{:?}",
        q.items.iter().map(|i| &i.name).collect::<Vec<_>>()
    );
    let has = |needle: &str| q.to_confirm.iter().any(|c| c.contains(needle));
    assert!(
        has("和室: 工事の範囲と仕上が書かれていない"),
        "{:?}",
        q.to_confirm
    );
    assert!(
        has("和室 東: 窓 W990×H925 は交換するか"),
        "{:?}",
        q.to_confirm
    );
    assert!(
        has("和室 西: 開口 W570×H960 は交換するか"),
        "{:?}",
        q.to_confirm
    );
    // そのまま残すふすまは聞かない
    assert!(!has("ふすま"), "{:?}", q.to_confirm);
}

#[test]
fn the_wall_excludes_the_kept_fusuma_and_only_named_parts_become_rows() {
    let text = survey_with(
        "            finish \"壁\" \"クロス張替\"\n            finish \"幅木\"\n",
        "keep=#true",
    );
    let q = quantities(&parse(&text).unwrap());
    let names: Vec<&str> = q.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["壁 仕上 (和室)", "幅木 (和室)"], "書いた部位だけ");
    // 壁 = 東 4.30845 + 南 6.5424 + 西 (6.8324 − 1.6752 − 0.7076) + 北 (6.5424 − 2.82 × 2.09)
    let wall = item(&q.items, "壁 仕上 (和室)");
    assert!((wall.quantity - 15.95).abs() < 1e-9, "{}", wall.quantity);
    assert_eq!(wall.spec, "クロス張替");
    assert_eq!(wall.quantity_confidence, Confidence::Assumed);
    assert!(
        wall.basis.contains("柱"),
        "柱の見付は仕上から引く: {}",
        wall.basis
    );
    assert!(
        wall.assumptions.iter().any(|a| a.contains("(890)")),
        "{:?}",
        wall.assumptions
    );
    assert!(
        wall.assumptions
            .iter()
            .any(|a| a.contains("ふすまの高さ (2,090)")),
        "{:?}",
        wall.assumptions
    );
    // 幅木: 周長 11.535 − 床まで届く開口 (東の左端 0.89 + 北のふすま 2.82)
    let base = item(&q.items, "幅木 (和室)");
    assert!((base.quantity - 7.83).abs() < 1e-9, "{}", base.quantity);
    // 仕様の書いていない部位は聞く。範囲と建具は分かったので聞かない
    assert_eq!(base.spec, "仕様未記入");
    assert_eq!(q.to_confirm, ["和室: 幅木の仕上 (仕様) が書かれていない"]);
}

#[test]
fn only_replaced_fittings_become_rows_and_guesses_make_them_assumed() {
    let text = survey_with(
        "            finish \"天井\" \"クロス張替\"\n",
        "keep=#false",
    );
    let q = quantities(&parse(&text).unwrap());
    // 天井: 東西が合わない (2,950 / 2,945) → 平均で、推定
    let ceiling = item(&q.items, "天井 仕上 (和室)");
    assert!(
        (ceiling.quantity - 8.31).abs() < 1e-9,
        "{}",
        ceiling.quantity
    );
    assert_eq!(ceiling.quantity_confidence, Confidence::Assumed);
    assert!(ceiling.basis.contains("平均"), "{}", ceiling.basis);
    // 建具: 高さが仮置きの開口は推定、腰高だけ仮置きの窓は寸法が測ってあるので確定
    let guessed = item(&q.items, "開口 W570×H960 (和室)");
    assert_eq!(guessed.quantity_confidence, Confidence::Assumed);
    let window = item(&q.items, "窓 W990×H925 (和室)");
    assert_eq!(window.category, "建具工事");
    assert_eq!(window.quantity_confidence, Confidence::Confirmed);
    // 左端の開口は幅が差引 (890) なので推定
    assert_eq!(
        item(&q.items, "開口 W890×H1,820 (和室)").quantity_confidence,
        Confidence::Assumed
    );
    // そのまま残すふすまは建具の行にならない
    assert!(!q.items.iter().any(|i| i.name.contains("ふすま")));
}

/// 1F と 2F に同じ名前の部屋 (WC) がある家。洋室は 1F だけ
const TWO_WCS: &str = r#"gfp version=1
building "b" {
    floor "1F" level=0 height=2400 {
        elevation "WC" height=2400 {
            finish "壁" "クロス張替"
            face "北" width=800
            face "東" width=1600
            face "南" width=800
            face "西" width=1600
        }
        elevation "洋室" height=2400 {
            finish "壁" "クロス張替"
            face "北" width=3640
            face "東" width=2730
            face "南" width=3640
            face "西" width=2730
        }
    }
    floor "2F" level=2900 height=2400 {
        elevation "WC" height=2300 {
            finish "壁" "クロス張替"
            face "北" width=800
            face "東" width=1700
            face "南" width=800
            face "西" width=1700
        }
    }
}
"#;

fn scope_report(text: &str) -> (cad_plan::Plan, serde_json::Value) {
    let (plan, report) = validate(text).unwrap();
    assert!(report.is_ok(), "{:?}", report.errors);
    (plan, serde_json::to_value(report).unwrap())
}

#[test]
fn report_and_quantities_share_scope_questions_including_same_named_rooms() {
    let two_floors = TWO_WCS.replace("finish \"壁\" \"クロス張替\"", "finish \"壁\"");
    for text in [SURVEY, MEASURED, two_floors.as_str()] {
        let (plan, report) = scope_report(text);
        let questions: Vec<_> = report["floors"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|f| f["elevations"].as_array().unwrap())
            .flat_map(|e| {
                e["quantity_scope"]["to_confirm"]
                    .as_array()
                    .expect("quantity_scopeの質問")
            })
            .cloned()
            .collect();
        assert_eq!(
            serde_json::json!(questions),
            serde_json::json!(quantities(&plan).to_confirm)
        );
    }
    let (_, report) = scope_report(&two_floors);
    assert_eq!(
        report["floors"][0]["elevations"][0]["quantity_scope"]["to_confirm"],
        serde_json::json!(["1F WC: 壁の仕上 (仕様) が書かれていない"])
    );
    assert_eq!(
        report["floors"][1]["elevations"][0]["quantity_scope"]["to_confirm"],
        serde_json::json!(["2F WC: 壁の仕上 (仕様) が書かれていない"])
    );
}

#[test]
fn finish_status_distinguishes_unspecified_parts_from_missing_specs() {
    let bare = MEASURED
        .lines()
        .filter(|l| !l.trim_start().starts_with("finish "))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("keep=#false", "keep=#true");
    for (finish, spec) in [
        ("", None),
        ("finish \"壁\"", None),
        ("finish \"壁\" \"クロス張替\"", Some("クロス張替")),
    ] {
        let text = bare.replace(
            "elevation \"洋室\" height=2400 {",
            &format!("elevation \"洋室\" height=2400 {{\n{finish}\n"),
        );
        let (plan, report) = scope_report(&text);
        let scope = &report["floors"][0]["elevations"][0]["quantity_scope"];
        let finishes = scope["finishes"].as_array().expect("5部位の記入状況");
        assert_eq!(finishes.len(), 5);
        for (entry, part) in finishes.iter().zip(["壁", "天井", "床", "廻り縁", "幅木"]) {
            assert_eq!(entry["part"], part);
            assert_eq!(entry["specified"], part == "壁" && !finish.is_empty());
            assert_eq!(
                entry["spec"],
                serde_json::json!(if part == "壁" { spec } else { None })
            );
        }
        let q = quantities(&plan);
        assert_eq!(q.items.len(), usize::from(!finish.is_empty()));
        let expected = if finish.is_empty() {
            vec![
                "洋室: 工事の範囲と仕上が書かれていない — 壁・天井・床・廻り縁・幅木のどれを何で仕上げるか",
            ]
        } else if spec.is_none() {
            assert_eq!(q.items[0].spec, "仕様未記入");
            vec!["洋室: 壁の仕上 (仕様) が書かれていない"]
        } else {
            vec![]
        };
        assert_eq!(scope["to_confirm"], serde_json::json!(expected));
    }
}

#[test]
fn opening_status_preserves_unknown_keep_and_each_unnamed_opening() {
    let text = r#"gfp version=1
building "b" {
    floor "1F" level=0 height=2400 {
        elevation "室" {
            face "東" width=4000 {
                chain 1000 1000 1000 1000
                opening span=1 height=2000
                opening span=2 height=2000
                opening "既存" span=3 height=2000 keep=#true
                opening "交換" span=4 height=2000 keep=#false
            }
        }
    }
}"#;
    let (plan, report) = scope_report(text);
    let scope = &report["floors"][0]["elevations"][0]["quantity_scope"];
    assert_eq!(
        scope["openings"],
        serde_json::json!([
            {"face":"東", "ordinal":1, "name":null, "span":1, "keep":null},
            {"face":"東", "ordinal":2, "name":null, "span":2, "keep":null},
            {"face":"東", "ordinal":3, "name":"既存", "span":3, "keep":true},
            {"face":"東", "ordinal":4, "name":"交換", "span":4, "keep":false}
        ])
    );
    let q = quantities(&plan);
    assert_eq!(q.items.len(), 1);
    assert!(q.items[0].name.starts_with("交換"));
    assert_eq!(scope["to_confirm"], serde_json::json!(q.to_confirm));
    // 同寸法・無名の問いは現行どおり重複を除くが、開口の記入状況は2件とも保持。
    assert_eq!(q.to_confirm.len(), 2);
}

#[test]
fn invalid_documents_do_not_calculate_scope_even_for_other_valid_elevations() {
    for broken in [
        TWO_WCS.replacen(
            "elevation \"WC\" height=2400",
            "elevation \"WC\" height=2400 room=\"不明\"",
            1,
        ),
        TWO_WCS.replacen("face \"北\" width=800", "face \"北\"", 1),
    ] {
        let (_, report) = validate(&broken).unwrap();
        assert!(!report.is_ok());
        let json = serde_json::to_value(&report).unwrap();
        for floor in json["floors"].as_array().unwrap() {
            for elevation in floor["elevations"].as_array().unwrap() {
                assert_eq!(
                    elevation["quantity_scope"],
                    serde_json::json!({
                        "finishes":[], "openings":[], "to_confirm":[]
                    })
                );
            }
        }
        if broken.contains("room=\"不明\"") {
            assert_eq!(json["floors"][0]["elevations"][0]["room"], "不明");
            assert!(report.errors.iter().any(|e| e.message.contains("不明")));
        }
    }
}

#[test]
fn wall_report_geometry_is_not_the_finish_quantity_after_column_deduction() {
    let text = survey_with("finish \"壁\" \"クロス張替\"\n", "keep=#true");
    let (plan, report) = scope_report(&text);
    let e = &report["floors"][0]["elevations"][0];
    assert_eq!(e["quantity_scope"]["finishes"][0]["specified"], true);
    let net = e["wall_net_m2"].as_f64().unwrap();
    let q = quantities(&plan);
    let wall = item(&q.items, "壁 仕上 (和室)");
    assert_eq!(wall.quantity, 15.95);
    // 西の柱305mm×2320mmを数量だけから引く。QuantityItemは小数2桁への丸めあり。
    assert!((net - wall.quantity - 0.305 * 2.320).abs() < 0.005);
}

#[test]
fn the_same_room_name_on_two_floors_is_told_apart_by_its_floor() {
    // 同名室を表示上区別する。積算の更新対象は、この表示名だけでなく完全item_idで照合する
    // (実機確認 2026-10-26: 青葉邸は 1F と 2F に WC がある)
    let q = quantities(&parse(TWO_WCS).unwrap());
    assert_eq!(item(&q.items, "壁 仕上 (1F WC)").quantity, 11.52);
    assert_eq!(item(&q.items, "壁 仕上 (2F WC)").quantity, 11.5);
    // 1 つの階にしか無い名前はそのまま
    assert_eq!(item(&q.items, "壁 仕上 (洋室)").quantity, 30.58);
    assert!(
        !q.items.iter().any(|i| i.name == "壁 仕上 (WC)"),
        "{:?}",
        q.items.iter().map(|i| &i.name).collect::<Vec<_>>()
    );
}

#[test]
fn a_plan_without_elevations_has_no_finish_quantities() {
    let plan = parse(include_str!("fixtures/sample-house.gfp")).unwrap();
    let q = quantities(&plan);
    assert!(q.items.is_empty() && q.to_confirm.is_empty());
}

fn assert_handoff_hint(hint: &str) {
    for term in [
        "finish",
        "keep",
        "AddItem",
        "item_id",
        "再送",
        "SourceRef",
        "unit_price",
    ] {
        assert!(hint.contains(term), "引継ぎの案内に{term}が必要: {hint}");
    }
    assert!(hint.replace(' ', "").contains("0円"), "{hint}");
    assert!(
        hint.contains("unit_priceが必須"),
        "単価が決まらない場合の手順が必要: {hint}"
    );
    assert!(
        hint.contains("price_basis.confidence=placeholder"),
        "{hint}"
    );
    assert!(
        hint.contains("金額に関わる項目の変更と行の追加"),
        "UpdateItem全体を禁止しない: {hint}"
    );
}

#[tokio::test]
async fn plan_quantities_returns_rows_for_the_estimate() {
    let case = tempfile::tempdir().unwrap();
    let m = PlanMcp::new(case.path().to_path_buf());
    m.plan_write(Parameters(WriteInput {
        path: Some("実測.gfp".into()),
        kdl: SURVEY.into(),
    }))
    .await;
    let r = m
        .plan_quantities(Parameters(QuantitiesInput {
            path: Some("実測.gfp".into()),
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let v: serde_json::Value = serde_json::from_str(&r.to_string()).unwrap();
    // 範囲が分からないうちは行を出さず、聞くことを返す (展開図の要確認と一緒に)
    assert!(v["items"].as_array().unwrap().is_empty(), "{v}");
    let (_, report) = scope_report(SURVEY);
    let elevations = report["floors"][0]["elevations"].as_array().unwrap();
    let expected: Vec<_> = elevations
        .iter()
        .flat_map(|e| {
            e["quantity_scope"]["to_confirm"]
                .as_array()
                .expect("範囲の問い")
        })
        .chain(
            elevations
                .iter()
                .flat_map(|e| e["to_confirm"].as_array().unwrap()),
        )
        .cloned()
        .collect();
    assert_eq!(
        v["to_confirm"],
        serde_json::json!(expected),
        "範囲→寸法の順で一度ずつ"
    );
    let ask: Vec<&str> = v["to_confirm"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c.as_str())
        .collect();
    assert!(
        ask.iter().any(|c| c.contains("工事の範囲と仕上")),
        "{ask:?}"
    );
    assert!(ask.iter().any(|c| c.contains("(890)")), "{ask:?}");
    let hint = v["hint"].as_str().unwrap();
    assert_handoff_hint(hint);

    // 範囲を書けば行が出る
    m.plan_write(Parameters(WriteInput {
        path: Some("実測.gfp".into()),
        kdl: survey_with("            finish \"壁\" \"クロス張替\"\n", "keep=#true"),
    }))
    .await;
    let r = m
        .plan_quantities(Parameters(QuantitiesInput {
            path: Some("実測.gfp".into()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&r.to_string()).unwrap();
    let rows = v["items"].as_array().unwrap();
    assert!(rows.iter().any(|i| i["name"] == "壁 仕上 (和室)"
        && i["category"] == "内装仕上工事"
        && i["spec"] == "クロス張替"
        && i["quantity_confidence"] == "assumed"));
    // 積算の AddItem へ渡す手がかり
    assert_handoff_hint(v["hint"].as_str().unwrap());

    // 展開図の無い文書は、何が要るかを返す
    let r = m
        .plan_write(Parameters(WriteInput {
            path: None,
            kdl: include_str!("fixtures/sample-house.gfp").into(),
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let r = m
        .plan_quantities(Parameters(QuantitiesInput { path: None }))
        .await;
    assert!(!r.is_success());
    assert!(r.to_string().contains("elevation"), "{r}");
}

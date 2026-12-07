//! 型と検証の契約 (docs/spec/16-cad-plan.md)。
//! 文書を読む → 参照を解決する → 不変条件を検証する → 面積を報告する。

use cad_plan::{Edit, check, parse, patch};

/// 設計の例: 910 モジュール、7280 × 7280 の平屋、3 室。
const SAMPLE: &str = include_str!("fixtures/sample-house.gfp");

fn room_area(report: &cad_plan::Report, floor: &str, room: &str) -> f64 {
    report
        .floors
        .iter()
        .find(|f| f.name == floor)
        .unwrap_or_else(|| panic!("階 {floor} が報告にない"))
        .rooms
        .iter()
        .find(|r| r.name == room)
        .unwrap_or_else(|| panic!("部屋 {room} が報告にない"))
        .area_m2
}

fn messages(issues: &[cad_plan::Issue]) -> String {
    issues
        .iter()
        .map(|i| i.message.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn sample_house_parses_and_reports_areas() {
    let plan = parse(SAMPLE).expect("設計の例が読める");
    let report = check(&plan);
    assert!(
        report.errors.is_empty(),
        "違反なし: {}",
        messages(&report.errors)
    );
    assert!(
        report.warnings.is_empty(),
        "警告なし: {}",
        messages(&report.warnings)
    );

    // 芯面積: 3.64 × 4.55 / 3.64 × 4.55 / 7.28 × 2.73
    assert!((room_area(&report, "1F", "LDK") - 16.562).abs() < 1e-6);
    assert!((room_area(&report, "1F", "和室") - 16.562).abs() < 1e-6);
    assert!((room_area(&report, "1F", "水回り") - 19.8744).abs() < 1e-6);
    // 床面積 = 外壁の輪 (7.28 × 7.28) = Σ部屋
    let floor = &report.floors[0];
    assert!((floor.floor_area_m2.expect("外壁の輪が閉じている") - 52.9984).abs() < 1e-6);
    assert!((floor.rooms_area_m2 - 52.9984).abs() < 1e-6);
    // 通り芯のスパン
    assert_eq!(floor.spans_x.len(), 4);
    assert!((floor.spans_x[0].1 - 1820.0).abs() < 1e-9);
}

#[test]
fn unknown_point_reference_names_wall_and_point() {
    let text = SAMPLE.replace(r#"wall "W1"   from="X3/Y1""#, r#"wall "W1"   from="X9/Y1""#);
    let report = check(&parse(&text).unwrap());
    let msg = messages(&report.errors);
    assert!(
        msg.contains("W1") && msg.contains("X9/Y1"),
        "記号名で落ちる: {msg}"
    );
}

#[test]
fn opening_outside_wall_is_an_error() {
    // W1 は 4550 mm。at=100 width=780 は from 側にはみ出す
    let text = SAMPLE.replace("at=1365 width=780", "at=100 width=780");
    let report = check(&parse(&text).unwrap());
    let msg = messages(&report.errors);
    assert!(msg.contains("D1"), "開口の記号名で落ちる: {msg}");
}

#[test]
fn overlapping_openings_on_the_same_wall_are_an_error() {
    let text = SAMPLE.replace(
        r#"window "AW1" wall="EW-S" at=1820 width=1650 height=2000 sill=0 kind="sliding""#,
        r#"window "AW1" wall="EW-S" at=1820 width=1650 height=2000 sill=0 kind="sliding"
        window "AW2" wall="EW-S" at=2500 width=1650 height=2000 sill=0 kind="sliding""#,
    );
    let report = check(&parse(&text).unwrap());
    let msg = messages(&report.errors);
    assert!(
        msg.contains("AW1") && msg.contains("AW2"),
        "両方の記号名で落ちる: {msg}"
    );
}

#[test]
fn duplicate_symbol_is_an_error() {
    let text = SAMPLE.replace(r#"wall "W2"   from="X1/Y3""#, r#"wall "W1"   from="X1/Y3""#);
    let report = check(&parse(&text).unwrap());
    assert!(messages(&report.errors).contains("W1"));
}

#[test]
fn self_intersecting_room_is_an_error() {
    let text = SAMPLE.replace(
        r#"corners "X1/Y1" "X3/Y1" "X3/Y3" "X1/Y3""#,
        r#"corners "X1/Y1" "X3/Y3" "X3/Y1" "X1/Y3""#,
    );
    let report = check(&parse(&text).unwrap());
    assert!(messages(&report.errors).contains("LDK"));
}

#[test]
fn open_exterior_loop_is_a_warning_not_an_error() {
    let text = SAMPLE.replace(
        r#"        wall "EW-W" from="X1/Y4" to="X1/Y1" kind="exterior"  thickness=150
"#,
        "",
    );
    let report = check(&parse(&text).unwrap());
    assert!(report.errors.is_empty(), "{}", messages(&report.errors));
    assert!(
        messages(&report.warnings).contains("1F"),
        "{}",
        messages(&report.warnings)
    );
    assert_eq!(report.floors[0].floor_area_m2, None);
}

#[test]
fn rooms_not_covering_the_floor_is_a_warning() {
    let text = SAMPLE.replace(
        r#"        room "水回り" use="washroom" { corners "X1/Y3" "X5/Y3" "X5/Y4" "X1/Y4" }
"#,
        "",
    );
    let report = check(&parse(&text).unwrap());
    assert!(report.errors.is_empty(), "{}", messages(&report.errors));
    assert!(!report.warnings.is_empty(), "Σ部屋 と 床面積 の差は警告");
}

#[test]
fn newer_document_version_is_refused() {
    let text = SAMPLE.replace("gfp version=1", "gfp version=99");
    let err = parse(&text).expect_err("新しい版は触らない");
    assert!(err.to_string().contains("version"), "{err}");
}

#[test]
fn syntax_error_reports_line_and_column() {
    let text = SAMPLE.replace(r#"wall "W2"   from="X1/Y3""#, r#"wall "W2   from="X1/Y3""#);
    let err = parse(&text).expect_err("構文エラー");
    assert!(err.to_string().contains("line"), "{err}");
}

#[test]
fn patch_keeps_comments_and_moves_everything_sharing_a_grid_line() {
    let edits = [Edit {
        before: r#"x "X3" 3640"#.into(),
        after: r#"x "X3" 2730"#.into(),
    }];
    let text = patch(SAMPLE, &edits).expect("1 箇所に当たる");
    assert!(
        text.contains("// 通り芯に乗らない点だけ名前を付ける"),
        "コメントが残る"
    );
    let report = check(&parse(&text).unwrap());
    assert!(report.errors.is_empty(), "{}", messages(&report.errors));
    // 壁 W1 と部屋の角が X3 を共有しているので一緒に動く
    assert!((room_area(&report, "1F", "LDK") - 2.73 * 4.55).abs() < 1e-6);
    assert!((room_area(&report, "1F", "和室") - 4.55 * 4.55).abs() < 1e-6);
    assert!((report.floors[0].floor_area_m2.unwrap() - 52.9984).abs() < 1e-6);
}

#[test]
fn patch_refuses_ambiguous_or_missing_snippets() {
    let missing = [Edit {
        before: "no such text".into(),
        after: "x".into(),
    }];
    assert!(patch(SAMPLE, &missing).is_err());
    let ambiguous = [Edit {
        before: "thickness=150".into(),
        after: "thickness=180".into(),
    }];
    assert!(patch(SAMPLE, &ambiguous).is_err(), "4 箇所に当たるので拒否");
}

#[test]
fn wall_end_inside_another_walls_opening_is_a_warning() {
    // X2 (1820) に間仕切りを立てると、南壁の窓 AW1 (995〜2645) の真ん中に端が当たる
    let text = SAMPLE.replace(
        r#"        wall "W2"   from="X1/Y3" to="X5/Y3" kind="partition" thickness=120"#,
        r#"        wall "W2"   from="X1/Y3" to="X5/Y3" kind="partition" thickness=120
        wall "W3"   from="X2/Y1" to="X2/Y3" kind="partition" thickness=120"#,
    );
    let report = check(&parse(&text).unwrap());
    assert!(report.errors.is_empty(), "{}", messages(&report.errors));
    let msg = messages(&report.warnings);
    assert!(
        msg.contains("W3") && msg.contains("AW1"),
        "壁と開口の記号名で注意: {msg}"
    );
}

#[test]
fn balcony_is_not_floor_area() {
    // 外壁の輪の外のバルコニー (use="balcony") は部屋として面積が出るが、Σ部屋 (床面積の内訳) には入らない
    let text = SAMPLE.replace(
        r#"        point "P1" x=4550 y=2730
"#,
        r#"        point "P1" x=4550 y=2730
        point "B1" x=0 y=-1200
        point "B2" x=3640 y=-1200
        room "バルコニー" use="balcony" { corners "B1" "B2" "X3/Y1" "X1/Y1" }
"#,
    );
    let report = check(&parse(&text).unwrap());
    assert!(report.errors.is_empty(), "{}", messages(&report.errors));
    let f = &report.floors[0];
    let b = f
        .rooms
        .iter()
        .find(|r| r.name == "バルコニー")
        .expect("部屋としては出る");
    assert!((b.area_m2 - 4.368).abs() < 1e-6, "{}", b.area_m2);
    assert!(!b.floor_area, "床面積に入れない用途");
    assert!(
        (f.rooms_area_m2 - f.floor_area_m2.unwrap()).abs() < 1e-6,
        "Σ部屋は床面積のまま: {}",
        f.rooms_area_m2
    );
    assert!(
        !messages(&report.warnings).contains("部屋の合計"),
        "{}",
        messages(&report.warnings)
    );
}

#[test]
fn partially_covered_room_edge_is_said_so() {
    // W2 (X1/Y3 → X5/Y3) を 2 本に割って真ん中を空ける → LDK の北辺の下に壁が「一部しかない」
    let text = SAMPLE.replace(
        r#"        wall "W2"   from="X1/Y3" to="X5/Y3" kind="partition" thickness=120
"#,
        r#"        point "Q1" x=1000 y=4550
        point "Q2" x=2000 y=4550
        wall "W2a"  from="X1/Y3" to="Q1" kind="partition" thickness=120
        wall "W2b"  from="Q2" to="X5/Y3" kind="partition" thickness=120
"#,
    );
    let report = check(&parse(&text).unwrap());
    assert!(report.errors.is_empty(), "{}", messages(&report.errors));
    let w = messages(&report.warnings);
    assert!(
        w.contains("部屋 LDK の辺 X3/Y3 → X1/Y3 の下に壁が一部しかない (73%)"),
        "{w}"
    );
    assert!(!w.contains("LDK の辺 X3/Y3 → X1/Y3 の下に壁がない"), "{w}");
}

//! 平面から展開図を起こす (spec 16 REQ-PLAN-015、Epic「建築 CAD 1st」の段 10)。
//! 部屋の芯の輪から壁の厚さの半分ずつ内側に入った内法の輪の辺が面になり、壁の上のドア・窓が面の区間に乗る。

use cad_plan::mcp::{PlanMcp, QuantitiesInput, RenderInput, UnfoldInput, WriteInput};
use cad_plan::qty::{Confidence, quantities};
use cad_plan::unfold::unfold;
use cad_plan::{parse, validate};
use rmcp::handler::server::wrapper::Parameters;

const HOUSE: &str = include_str!("fixtures/sample-house.gfp");

/// L 字の洋室と、南東の物入 (間仕切り C2 は P2 まで。物入の北の 910 は洋室へ開いている)。南に腰窓
const OPEN_AND_L: &str = r#"gfp version=1
building "b" {
    grid {
        x "X1" 0
        x "X2" 2730
        x "X3" 5460
        y "Y1" 0
        y "Y2" 1820
        y "Y3" 3640
    }
    floor "1F" level=0 height=2800 {
        point "P1" x=2730 y=1820
        point "P2" x=4550 y=1820
        wall "S"  from="X1/Y1" to="X3/Y1" kind="exterior" thickness=150
        wall "E"  from="X3/Y1" to="X3/Y3" kind="exterior" thickness=150
        wall "N"  from="X3/Y3" to="X1/Y3" kind="exterior" thickness=150
        wall "W"  from="X1/Y3" to="X1/Y1" kind="exterior" thickness=150
        wall "C"  from="X2/Y1" to="P1"    kind="partition" thickness=120
        wall "C2" from="P1"    to="P2"    kind="partition" thickness=120
        window "AW1" wall="S" at=1365 width=1650 height=1100 sill=900 kind="引違い"
        door   "D2"  wall="C" at=910 width=779 height=2000
        room "洋室" { corners "X1/Y1" "X2/Y1" "P1" "X3/Y2" "X3/Y3" "X1/Y3" }
        room "物入" { corners "X2/Y1" "X3/Y1" "X3/Y2" "P1" }
    }
}
"#;

fn block(plan: &str, floor: &str, room: &str, height: f64) -> String {
    let plan = parse(plan).unwrap();
    unfold(&plan, floor, room, height).unwrap().block
}

#[test]
fn a_room_unfolds_into_its_faces_from_north_turning_right() {
    let plan = parse(HOUSE).unwrap();
    let u = unfold(&plan, "1F", "和室", 2400.0).unwrap();
    // 芯 3,640 × 4,550。西と北は間仕切り 120、南と東は外壁 150 → 内法 3,505 × 4,415
    let faces: Vec<(&str, f64)> = u.faces.iter().map(|f| (f.0.as_str(), f.1)).collect();
    assert_eq!(
        faces,
        [
            ("北", 3505.0),
            ("東", 4415.0),
            ("南", 3505.0),
            ("西", 4415.0)
        ]
    );
    assert!((u.inner_area_mm2 - 3505.0 * 4415.0).abs() < 1.0);
    // 西の面: 部屋から西を見て左が南。D1 (W1 の Y1 から 1,365 が中心、幅 780) は内法の隅から 900〜1,680
    assert!(
        u.block
            .contains("face \"西\" width=4415 {\n        chain 900 780 2735\n        opening \"D1\" span=2 height=2000 kind=\"引き戸\"\n    }"),
        "{}",
        u.block
    );
    assert!(
        u.block
            .starts_with("elevation \"和室\" height=2400 source=\"平面 1F\" room=\"和室\" {\n")
    );
    // 建具の扱い (keep) と工事の範囲 (finish) は書かない (利用者に聞く)
    assert!(!u.block.contains("keep"), "{}", u.block);
    assert!(!u.block.contains("finish"), "{}", u.block);
    assert!(u.notes.is_empty(), "{:?}", u.notes);
}

#[test]
fn the_same_door_shows_from_both_rooms_and_windows_keep_their_sill() {
    let ldk = block(HOUSE, "1F", "LDK", 2400.0);
    // 東の面 (見て左が北): D1 は和室側の 900〜1,680 の鏡で、北の隅から 2,735〜3,515
    assert!(
        ldk.contains(
            "face \"東\" width=4415 {\n        chain 2735 780 900\n        opening \"D1\" span=2"
        ),
        "{ldk}"
    );
    // 南の面 (見て左が東): AW1 の中心 1,820 は東の内法の隅 3,580 から 1,760
    assert!(
        ldk.contains(
            "chain 935 1650 920\n        opening \"AW1\" span=2 height=2000 kind=\"引違い窓\""
        ),
        "{ldk}"
    );
    let room = block(OPEN_AND_L, "1F", "洋室", 2400.0);
    assert!(
        room.contains("opening \"AW1\" span=2 height=1100 sill=900 kind=\"引違い\""),
        "{room}"
    );
    // 幅 779 の戸の端 (580.5 / 1,359.5) は mm に丸め、列の合計が全幅 1,805 とそろう。kind が無ければ「ドア」
    assert!(
        room.contains("face \"東2\" width=1805 {\n        chain 581 779 445\n        opening \"D2\" span=2 height=2000 kind=\"ドア\""),
        "{room}"
    );
}

#[test]
fn an_edge_without_a_wall_becomes_an_open_span_kept_as_is() {
    // 洋室の P1〜X3/Y2 の辺は、間仕切り C2 が P2 まで。東の 910 (内法の隅から 835) に壁が無い
    let plan = parse(OPEN_AND_L).unwrap();
    let u = unfold(&plan, "1F", "洋室", 2400.0).unwrap();
    assert!(
        u.block
            .contains("chain 835 1880\n        opening \"壁なし\" span=1 height=2400 kind=\"壁なし\" keep=#true"),
        "{}",
        u.block
    );
    // L 字の部屋は面が 6 つ。同じ向きの面は 北1 / 北2 のように番号で分ける
    let names: Vec<&str> = u.faces.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names, ["北", "東1", "南1", "東2", "南2", "西"]);
    // 文書に入れても検証に通る
    let doc = OPEN_AND_L.replace(
        "        room \"洋室\"",
        &format!(
            "{}\n        room \"洋室\"",
            u.block
                .lines()
                .map(|l| format!("        {l}"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    );
    let (_, report) = validate(&doc).unwrap();
    assert!(report.is_ok(), "{:?}", report.errors);
}

/// LDK が南東の畳コーナーと収納を L 字に囲む (青葉邸 1F の形)。畳コーナーは LDK へ壁なしで開き、
/// 収納の前 (P2〜X3/Y2) だけ間仕切り F。入隅 P1 には壁が来ていない
const NOOK: &str = r#"gfp version=1
building "b" {
    grid {
        x "X1" 0
        x "X2" 2730
        x "X3" 5460
        y "Y1" 0
        y "Y2" 1820
        y "Y3" 3640
    }
    floor "1F" level=0 height=2800 {
        point "P1" x=2730 y=1820
        point "P2" x=4550 y=1820
        wall "S" from="X1/Y1" to="X3/Y1" kind="exterior" thickness=150
        wall "E" from="X3/Y1" to="X3/Y3" kind="exterior" thickness=150
        wall "N" from="X3/Y3" to="X1/Y3" kind="exterior" thickness=150
        wall "W" from="X1/Y3" to="X1/Y1" kind="exterior" thickness=150
        wall "F" from="P2" to="X3/Y2" kind="partition" thickness=130
        room "LDK" { corners "X1/Y1" "X2/Y1" "P1" "X3/Y2" "X3/Y3" "X1/Y3" }
    }
}
"#;

#[test]
fn a_reflex_corner_without_a_wall_does_not_grow_a_sliver_of_wall() {
    // 入隅では面が、となりの面の壁の厚さの半分だけ伸びる。となりの壁が隅まで来ていなければ、伸びた所も壁なし
    // (青葉邸 1F の LDK で、畳コーナーへ開く面に 65 mm の壁が出た — 実機確認 2026-10-26)
    let b = block(NOOK, "1F", "LDK", 2400.0);
    // 東2 (X2、畳コーナーへ開く): 南1 の F (130) の内法で 65 伸びるが、F は P1 まで来ていない
    assert!(
        b.contains("face \"東2\" width=1810 {\n        chain 1810\n        opening \"壁なし\" span=1 height=2400 kind=\"壁なし\" keep=#true\n    }"),
        "{b}"
    );
    // 南1 (X3/Y2〜P1): 収納の前 835 が壁、畳コーナーの前 1,820 が壁なし
    assert!(
        b.contains(
            "face \"南1\" width=2655 {\n        chain 835 1820\n        opening \"壁なし\" span=2"
        ),
        "{b}"
    );

    // 逆向き: X2 の壁 G (120) が P1 まで来ていない。南1 が G の内法で伸びた 60 も壁なし
    let mirrored = NOOK
        .replace(
            "        point \"P2\" x=4550 y=1820\n",
            "        point \"P3\" x=2730 y=900\n",
        )
        .replace(
            "        wall \"F\" from=\"P2\" to=\"X3/Y2\" kind=\"partition\" thickness=130\n",
            "        wall \"G\" from=\"X2/Y1\" to=\"P3\" kind=\"partition\" thickness=120\n",
        );
    let b = block(&mirrored, "1F", "LDK", 2400.0);
    assert!(
        b.contains(
            "face \"南1\" width=2715 {\n        chain 2715\n        opening \"壁なし\" span=1"
        ),
        "{b}"
    );
    assert!(
        b.contains(
            "face \"東2\" width=1745 {\n        chain 920 825\n        opening \"壁なし\" span=1"
        ),
        "{b}"
    );
    // 壁が隅まで来ている入隅 (OPEN_AND_L の P1) は、伸びた所が壁の小口なので壁のまま (上の chain 835 1880)
}

#[test]
fn a_wall_ending_at_the_face_shows_its_whole_end() {
    // 壁の端 (小口) は厚さの全部が面に見える (青葉邸 1F のホールで、北の収納の開口の脇の壁が 65 mm、
    // LDK の畳コーナー側で収納の角の壁が 65 mm 短く出た — 実機確認 2026-10-26)

    // 自由端: F が入隅 P1 から東へ。東2 (畳コーナーへ開く) から見ると、F の端が厚さ 130 の全部で見える
    let free_end = NOOK.replace(
        "wall \"F\" from=\"P2\" to=\"X3/Y2\"",
        "wall \"F\" from=\"P1\" to=\"X3/Y2\"",
    );
    let b = block(&free_end, "1F", "LDK", 2400.0);
    assert!(
        b.contains(
            "face \"東2\" width=1810 {\n        chain 130 1680\n        opening \"壁なし\" span=2"
        ),
        "{b}"
    );
    assert!(b.contains("face \"南1\" width=2655\n"), "南1 は全部 F: {b}");

    // 向こう側の L 字: 収納の西の壁 H (130) が P2 で F と交わる。南1 から見ると、H の厚さの半分だけ壁が長い
    let corner = NOOK.replace(
        "        point \"P2\" x=4550 y=1820\n",
        "        point \"P2\" x=4550 y=1820\n        point \"P4\" x=4550 y=0\n        wall \"H\" from=\"P4\" to=\"P2\" kind=\"partition\" thickness=130\n",
    );
    let b = block(&corner, "1F", "LDK", 2400.0);
    assert!(
        b.contains(
            "face \"南1\" width=2655 {\n        chain 900 1755\n        opening \"壁なし\" span=2"
        ),
        "{b}"
    );
    // 東2 は変わらない (H も F も X2 に来ていない)
    assert!(
        b.contains(
            "face \"東2\" width=1810 {\n        chain 1810\n        opening \"壁なし\" span=1"
        ),
        "{b}"
    );
}

#[test]
fn unfolding_needs_a_known_room_and_a_ceiling_below_the_openings() {
    let plan = parse(HOUSE).unwrap();
    let e = unfold(&plan, "1F", "納戸", 2400.0).unwrap_err();
    assert!(e.contains("納戸") && e.contains("和室"), "{e}");
    let e = unfold(&plan, "2F", "和室", 2400.0).unwrap_err();
    assert!(e.contains("2F"), "{e}");
    let e = unfold(&plan, "1F", "和室", 0.0).unwrap_err();
    assert!(e.contains("天井高"), "{e}");
}

/// 平面から起こした展開図に、聞いて分かった工事の範囲を書く
fn house_with(elevation: &str) -> String {
    HOUSE.replace(
        "        // 通り芯のスパン寸法",
        &format!(
            "{}\n        // 通り芯のスパン寸法",
            elevation
                .lines()
                .map(|l| format!("        {l}"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    )
}

#[test]
fn a_room_linked_elevation_takes_floor_and_ceiling_from_the_plan_room() {
    let plan = parse(OPEN_AND_L).unwrap();
    let u = unfold(&plan, "1F", "洋室", 2400.0).unwrap();
    let elevation = u.block.replacen(
        "{\n",
        "{\n    finish \"天井\" \"クロス張替\"\n    finish \"床\" \"フローリング\"\n",
        1,
    );
    let doc = OPEN_AND_L.replace(
        "        room \"洋室\"",
        &format!(
            "{}\n        room \"洋室\"",
            elevation
                .lines()
                .map(|l| format!("        {l}"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    );
    let q = quantities(&parse(&doc).unwrap());
    let floor = q.items.iter().find(|i| i.name == "床 仕上 (洋室)").unwrap();
    // L 字の内法の面積 (矩形とみなさない)
    assert!(
        (floor.quantity - (u.inner_area_mm2 / 1e6 * 100.0).round() / 100.0).abs() < 1e-9,
        "{} vs {}",
        floor.quantity,
        u.inner_area_mm2
    );
    assert_eq!(floor.quantity_confidence, Confidence::Confirmed);
    assert!(floor.basis.contains("平面の部屋 洋室"), "{}", floor.basis);
}

#[test]
fn a_room_link_must_exist_and_a_moved_wall_is_noticed() {
    let el = block(HOUSE, "1F", "和室", 2400.0);
    let (_, report) = validate(&house_with(&el)).unwrap();
    assert!(report.is_ok(), "{:?}", report.errors);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);

    let unknown = el.replace("room=\"和室\"", "room=\"客間\"");
    let (_, report) = validate(&house_with(&unknown)).unwrap();
    assert!(
        report.errors.iter().any(|e| e.message.contains("客間")),
        "{:?}",
        report.errors
    );

    // 平面の間仕切りを 910 動かしたのに、展開図は前の幅のまま → 注意
    let moved = house_with(&el).replace("x \"X3\" 3640", "x \"X3\" 2730");
    let (_, report) = validate(&moved).unwrap();
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.message.contains("和室") && w.message.contains("平面")),
        "{:?}",
        report.warnings
    );
}

#[test]
fn report_uses_explicit_room_links_instead_of_elevation_names() {
    let el = block(HOUSE, "1F", "和室", 2400.0);
    for (elevation, expected) in [
        (
            el.replace("elevation \"和室\"", "elevation \"別名の展開図\""),
            Some("和室"),
        ),
        (el.replace("room=\"和室\"", ""), None),
    ] {
        let (_, report) = validate(&house_with(&elevation)).unwrap();
        assert!(report.is_ok(), "{:?}", report.errors);
        let json = serde_json::to_value(report).unwrap();
        let e = &json["floors"][0]["elevations"][0];
        assert!(e.get("room").is_some(), "roomは未紐付けでもnullで明示");
        assert_eq!(e["room"], serde_json::json!(expected));
    }
}

#[test]
fn report_preserves_room_links_within_each_floor() {
    let mut plan = parse(&house_with(&block(HOUSE, "1F", "和室", 2400.0))).unwrap();
    let mut other = plan.building.floors[0].clone();
    other.name = "2F".into();
    other.level.0 = 3000.0;
    // 同名室・同名展開図でも、2Fの手書き図は紐付いていない。
    other.elevations[0].room = None;
    plan.building.floors.push(other);
    let report = cad_plan::check(&plan);
    assert!(report.is_ok(), "{:?}", report.errors);
    let json = serde_json::to_value(report).unwrap();
    assert_eq!(json["floors"][0]["elevations"][0]["room"], "和室");
    let last = json["floors"].as_array().unwrap().last().unwrap();
    assert!(last["elevations"][0].get("room").is_some());
    assert_eq!(last["elevations"][0]["room"], serde_json::Value::Null);
}

#[tokio::test]
async fn plan_unfold_writes_the_elevation_and_refuses_to_overwrite() {
    let case = tempfile::tempdir().unwrap();
    let m = PlanMcp::new(case.path().to_path_buf());
    let r = m
        .plan_write(Parameters(WriteInput {
            path: None,
            kdl: HOUSE.to_string(),
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let input = || UnfoldInput {
        path: None,
        floor: "1F".into(),
        room: "和室".into(),
        height: 2400.0,
        replace: None,
    };
    let r = m.plan_unfold(Parameters(input())).await;
    assert!(r.is_success(), "{r}");
    let v: serde_json::Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["elevation"], "和室");
    assert_eq!(v["faces"][0]["name"], "北");
    assert!(v["next"].as_str().unwrap().contains("finish"));
    let text = std::fs::read_to_string(case.path().join("GFP/plan.gfp")).unwrap();
    assert!(text.contains("elevation \"和室\" height=2400"), "{text}");
    // コメントは残る (テキストに足すだけ)
    assert!(text.contains("// 通り芯に乗らない点だけ名前を付ける"));

    // 2 回目は置き換えずに止める。replace=true なら置き換える (1 つのまま)
    let r = m.plan_unfold(Parameters(input())).await;
    assert!(!r.is_success(), "{r}");
    assert!(r.contains("replace"), "{r}");
    let r = m
        .plan_unfold(Parameters(UnfoldInput {
            height: 2300.0,
            replace: Some(true),
            ..input()
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let text = std::fs::read_to_string(case.path().join("GFP/plan.gfp")).unwrap();
    assert_eq!(text.matches("elevation \"和室\"").count(), 1, "{text}");
    assert!(text.contains("elevation \"和室\" height=2300"), "{text}");

    // 展開図が描け、数量は工事の範囲を聞いてくる
    let r = m
        .plan_render(Parameters(RenderInput {
            path: None,
            floor: "1F".into(),
            format: Some("svg".into()),
            view: Some("elev".into()),
            from: None,
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let r = m
        .plan_quantities(Parameters(QuantitiesInput { path: None }))
        .await;
    assert!(r.contains("工事の範囲"), "{r}");
    // 部屋が複数でも、どの部屋のどの開口かが分かる問い
    assert!(
        r.contains("和室 西: D1 (引き戸) W780×H2,000 は交換するか、そのままか"),
        "{r}"
    );
}

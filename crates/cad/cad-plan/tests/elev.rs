//! 展開図（実測メモから清書、spec 16 REQ-PLAN-013）。部屋の面を寸法の列で起こし、
//! 書いていない値（未記入・仮置き・要確認）を描き分けて返す。

use cad_plan::elev::render_elevation;
use cad_plan::mcp::{PlanMcp, RenderInput, WriteInput};
use cad_plan::svg::render_png;
use cad_plan::{check, parse};
use rmcp::handler::server::wrapper::Parameters;

const SURVEY: &str = include_str!("fixtures/survey-washitsu.gfp");

/// 1 面だけの文書（face の中身を差し替えて違反を試す）
fn one_face(attrs: &str, body: &str) -> String {
    format!(
        "gfp version=1\nbuilding \"b\" {{\n    floor \"1F\" level=0 height=2400 {{\n        elevation \"洋室\" height=2400 {{\n            face \"東\" {attrs} {{\n{body}\n            }}\n        }}\n    }}\n}}\n"
    )
}

fn errors_of(text: &str) -> Vec<String> {
    let plan = parse(text).unwrap();
    check(&plan).errors.into_iter().map(|e| e.message).collect()
}

fn warnings_of(text: &str) -> Vec<String> {
    let plan = parse(text).unwrap();
    check(&plan)
        .warnings
        .into_iter()
        .map(|e| e.message)
        .collect()
}

#[test]
fn the_survey_memo_reads_and_reports_widths_and_wall_areas() {
    let plan = parse(SURVEY).unwrap();
    let report = check(&plan);
    assert!(report.is_ok(), "{:?}", report.errors);
    let e = &report.floors[0].elevations[0];
    assert_eq!(e.name, "和室");
    let names: Vec<&str> = e.faces.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["東", "南", "西", "北"]);

    // 東: 全幅は書いてある、左端は未記入 → 差引 890
    let east = &e.faces[0];
    assert_eq!(east.width_mm, 2950.0);
    assert!(!east.width_from_chain);
    assert_eq!(east.chain_mm, [890.0, 830.0, 170.0, 990.0, 70.0]);
    assert_eq!(east.derived_segments, [1]);
    // 壁面積 = 2.95 × 2.32、開口 = 0.89 × 1.82 + 0.99 × 0.925
    assert!((east.gross_m2 - 6.844).abs() < 1e-9, "{}", east.gross_m2);
    assert!(
        (east.openings_m2 - 2.53555).abs() < 1e-9,
        "{}",
        east.openings_m2
    );
    assert!((east.net_m2 - (6.844 - 2.53555)).abs() < 1e-9);

    // 西: 全幅は書いていない → 寸法の列の合計
    let west = &e.faces[2];
    assert_eq!(west.width_mm, 2945.0);
    assert!(west.width_from_chain);
    assert!(west.derived_segments.is_empty());

    // 南・北: 列が無ければ全幅 1 区間
    assert_eq!(e.faces[1].chain_mm, [2820.0]);
    // 北: 幅いっぱいのふすま。高さは書いていないので上の帯 230 の下端まで = 2,320 − 230
    let north = &e.faces[3];
    assert!(
        (north.openings_m2 - 2.82 * 2.09).abs() < 1e-9,
        "{}",
        north.openings_m2
    );
    assert!(
        (north.net_m2 - 2.82 * 0.23).abs() < 1e-9,
        "{}",
        north.net_m2
    );
    let total: f64 = e.faces.iter().map(|f| f.net_m2).sum();
    assert!((e.wall_net_m2 - total).abs() < 1e-9);
}

#[test]
fn blanks_guesses_and_checks_become_the_to_confirm_list() {
    let plan = parse(SURVEY).unwrap();
    let report = check(&plan);
    let list = &report.floors[0].elevations[0].to_confirm;
    let has = |needle: &str| list.iter().any(|s| s.contains(needle));
    assert!(
        has("東: 左から 1 つ目の (890) は全幅 2,950 との差引"),
        "{list:?}"
    );
    assert!(has("東: 窓の腰高 1,050 は仮置き"), "{list:?}");
    assert!(has("東: パテ？"), "{list:?}");
    assert!(has("西: 全幅 2,945 は寸法の列の合計"), "{list:?}");
    assert!(
        has("西: 開口 (左から 6 つ目) の高さ 960 は仮置き"),
        "{list:?}"
    );
    assert!(has("西: 柱の上の「250 / 250」は何の寸法か"), "{list:?}");
    // 高さを書いていない開口は、上の帯からの差引
    assert!(
        has("北: ふすまの高さ (2,090) は天井高 2,320 − 上部 230 の差引"),
        "{list:?}"
    );
    // 要確認でない書き込みは入らない
    assert!(!has("開口の記載なし"), "{list:?}");
}

#[test]
fn opposite_faces_that_disagree_are_kept_and_warned() {
    let plan = parse(SURVEY).unwrap();
    let report = check(&plan);
    let w: Vec<&str> = report.warnings.iter().map(|i| i.message.as_str()).collect();
    assert!(
        w.iter()
            .any(|m| m.contains("東 2,950 と 西 2,945 が 5 mm 違う")),
        "{w:?}"
    );
    // 南北は同じ幅なので言わない
    assert!(!w.iter().any(|m| m.contains("南 2,820")), "{w:?}");
    // 要確認にも並ぶ（図の横に書く材料）
    let list = &report.floors[0].elevations[0].to_confirm;
    let pair: Vec<&String> = list.iter().filter(|s| s.contains("5 mm 違う")).collect();
    assert_eq!(pair.len(), 1, "向かい合う面の差は一覧に 1 回: {list:?}");
    assert!(pair[0].starts_with("東・西: "), "{pair:?}");
}

#[test]
fn a_chain_that_does_not_add_up_is_warned_not_fixed() {
    let text = one_face("width=2950", "                chain 1000 1000 900");
    assert!(errors_of(&text).is_empty());
    let w = warnings_of(&text);
    assert!(
        w.iter()
            .any(|m| m.contains("寸法の列の合計 2,900 と全幅 2,950 が 50 mm 違う")),
        "{w:?}"
    );
    // 位置は列のまま (全幅に合わせて伸ばさない)
    let plan = parse(&text).unwrap();
    let report = check(&plan);
    assert_eq!(
        report.floors[0].elevations[0].faces[0].chain_mm,
        [1000.0, 1000.0, 900.0]
    );
}

#[test]
fn undecidable_faces_are_violations() {
    let cases: &[(&str, &str, &str)] = &[
        ("", "", "width も chain も無い"),
        (
            "width=3000",
            "                chain #null 1000 #null",
            "未記入が 2 つ",
        ),
        (
            "",
            "                chain #null 1000",
            "全幅 (width) が無い",
        ),
        (
            "width=1500",
            "                chain #null 1000 600",
            "差引が 0 以下",
        ),
        (
            "width=2000",
            "                chain 1000 0 1000",
            "寸法の列に 0 以下",
        ),
        (
            "width=2000",
            "                chain 1000 1000\n                opening span=3 height=900",
            "span=3 が区間の外",
        ),
        (
            "width=2000",
            "                opening span=1 height=2000 sill=900",
            "上端 2,900 が天井 2,400 を超える",
        ),
        (
            "width=2000",
            "                chain 1000 1000\n                opening \"窓\" span=2 height=900\n                column \"柱\" span=2",
            "窓 と 柱 が同じ区間 2",
        ),
        (
            "width=2000",
            "                opening \"窓\" span=1 height=900 guess=\"colour\"",
            "知らない項目 \"colour\"",
        ),
        (
            "width=2000",
            "                band \"上部\" depth=2400",
            "band 上部 の depth",
        ),
        (
            "width=2000",
            "                note \"?\" span=2",
            "note の span=2 が区間の外",
        ),
        (
            "width=2000",
            "                chain 1000 1000\n                opening \"窓\" span=1 height=900\n                opening \"窓\" span=2 height=900",
            "名前 窓 が 2 回",
        ),
        (
            "width=2000",
            "                line tick=3",
            "line の tick=3 が境の外",
        ),
        ("width=2000", "                line span=1", "line は tick"),
        (
            "width=2000",
            "                line tick=1 span=1 y=900",
            "line は tick",
        ),
        (
            "width=2000",
            "                line span=1 y=2400",
            "line の y は 0 と天井 2,400 の間",
        ),
    ];
    for (attrs, body, needle) in cases {
        let errs = errors_of(&one_face(attrs, body));
        assert!(
            errs.iter().any(|m| m.contains(needle)),
            "{needle:?} を期待: {errs:?}"
        );
    }
}

#[test]
fn duplicate_rooms_and_faces_are_violations() {
    let text = SURVEY.replace("face \"南\"", "face \"東\"");
    let errs = errors_of(&text);
    assert!(errs.iter().any(|m| m.contains("面 東 が 2 回")), "{errs:?}");
}

#[test]
fn a_floor_with_only_elevations_does_not_ask_for_exterior_walls() {
    let w = warnings_of(SURVEY);
    assert!(!w.iter().any(|m| m.contains("外壁")), "{w:?}");
}

#[test]
fn the_sheet_draws_every_face_with_blanks_and_guesses_marked() {
    let plan = parse(SURVEY).unwrap();
    let svg = render_elevation(&plan, "1F", "和室").unwrap();
    // A3 原寸（印刷すると縮尺どおり）
    assert!(
        svg.contains(r#"width="420mm" height="297mm""#),
        "{}",
        &svg[..300]
    );
    assert!(svg.contains("和室 展開図"));
    assert!(
        svg.contains("1:25"),
        "2,950 × 2,320 の面 4 つは A3 に 1:25 で載る"
    );
    for f in ["東", "南", "西", "北"] {
        assert!(
            svg.contains(&format!(r#"data-kind="face" data-name="{f}""#)),
            "面 {f}"
        );
    }
    // 差引は（ ）、列の合計の全幅はそう書く
    assert!(svg.contains("(890)"));
    assert!(svg.contains("2,945（寸法列合計）"));
    // 仮置きは破線、測った開口は実線
    let window = svg
        .split("<g ")
        .find(|g| g.contains(r#"data-kind="opening" data-name="窓""#))
        .expect("窓");
    assert!(window.contains("stroke-dasharray"), "{window}");
    assert!(window.contains(r#"data-guess="sill""#));
    let solid = svg
        .split("<g ")
        .find(|g| g.contains(r#"data-kind="opening" data-name="東-1""#))
        .expect("東の左端の開口");
    assert!(!solid.contains("stroke-dasharray"), "{solid}");
    // 測った高さは寸法、仮置きの高さは寸法にしない
    assert!(svg.contains(">1,820<"));
    assert!(!svg.contains(">1,050<"), "仮置きの腰高を寸法として描かない");
    // 区間に置いた書き込みと、面の横の要確認
    assert!(svg.contains("パテ？"));
    // そのまま残す建具と、差引の高さ
    assert!(svg.contains("ふすま（そのまま）"));
    let derived = svg
        .lines()
        .find(|l| l.ends_with(">(2,090)</text>"))
        .expect("差引の高さの寸法");
    assert!(
        derived.contains(r##"fill="#9b681d""##),
        "差引は琥珀: {derived}"
    );
    assert!(svg.contains("5 mm 違う"));
    // vision 用の png にも描ける
    let png = render_png(&svg).unwrap();
    assert_eq!(&png[1..4], b"PNG");
}

#[test]
fn a_larger_room_gets_a_smaller_scale() {
    let text = one_face("width=3640", "");
    let plan = parse(&text).unwrap();
    let svg = render_elevation(&plan, "1F", "洋室").unwrap();
    assert!(svg.contains("1:30"), "3,640 は 1:25 では収まらない");
}

#[test]
fn unknown_elevation_is_an_error() {
    let plan = parse(SURVEY).unwrap();
    assert!(render_elevation(&plan, "1F", "洋室").is_err());
    assert!(render_elevation(&plan, "2F", "和室").is_err());
}

#[tokio::test]
async fn the_same_room_name_on_two_floors_gets_a_sheet_each() {
    // 1F と 2F の WC が同じ GFP/plan-展開-WC.svg に描かれ、後から描いた階が前の階を消していた
    // (実機確認 2026-10-26)。2 つの階にある名前だけ階を前に付ける (図面パネルのタブは「2F WC 展開図」)
    let two = r#"gfp version=1
building "b" {
    floor "1F" level=0 height=2400 {
        elevation "WC" height=2400 {
            face "北" width=800
            face "東" width=1600
            face "南" width=800
            face "西" width=1600
        }
        elevation "洋室" height=2400 {
            face "北" width=3640
            face "東" width=2730
            face "南" width=3640
            face "西" width=2730
        }
    }
    floor "2F" level=2900 height=2400 {
        elevation "WC" height=2300 {
            face "北" width=800
            face "東" width=1700
            face "南" width=800
            face "西" width=1700
        }
    }
}
"#;
    let case = tempfile::tempdir().unwrap();
    let gfp = case.path().join("GFP");
    std::fs::create_dir_all(&gfp).unwrap();
    // WC が 1 つの階にしか無かった時に描いた図 (もう誰の図か分からない)
    std::fs::write(gfp.join("plan-展開-WC.svg"), "<svg>old</svg>").unwrap();
    std::fs::write(gfp.join("plan-展開-WC.png"), "old").unwrap();
    let m = PlanMcp::new(case.path().to_path_buf());
    let w = m
        .plan_write(Parameters(WriteInput {
            path: None,
            kdl: two.into(),
        }))
        .await;
    assert!(w.is_success(), "{w}");
    let mut paths = Vec::new();
    for floor in ["1F", "2F"] {
        let r = m
            .plan_render(Parameters(RenderInput {
                path: None,
                floor: floor.into(),
                format: None,
                view: Some("elev".into()),
                from: None,
            }))
            .await;
        assert!(r.is_success(), "{r}");
        let v: serde_json::Value = serde_json::from_str(&r.to_string()).unwrap();
        for sheet in v["sheets"].as_array().unwrap() {
            paths.push(sheet["svg_path"].as_str().unwrap().to_string());
        }
    }
    assert_eq!(
        paths,
        [
            "GFP/plan-展開-1F WC.svg",
            "GFP/plan-展開-洋室.svg",
            "GFP/plan-展開-2F WC.svg"
        ]
    );
    for p in &paths {
        assert!(case.path().join(p).is_file(), "{p}");
    }
    assert!(!gfp.join("plan-展開-WC.svg").exists(), "前の図は消す");
    assert!(!gfp.join("plan-展開-WC.png").exists());
    // 図の題もタブと同じ呼び名
    let svg = std::fs::read_to_string(case.path().join("GFP/plan-展開-2F WC.svg")).unwrap();
    assert!(
        svg.contains("<title>2F WC 展開図</title>"),
        "{}",
        &svg[..300]
    );
    let svg = std::fs::read_to_string(case.path().join("GFP/plan-展開-洋室.svg")).unwrap();
    assert!(svg.contains("<title>洋室 展開図</title>"));
}

#[tokio::test]
async fn plan_render_with_view_elev_writes_a_sheet_per_room() {
    let case = tempfile::tempdir().unwrap();
    let m = PlanMcp::new(case.path().to_path_buf());
    let w = m
        .plan_write(Parameters(WriteInput {
            path: Some("実測.gfp".into()),
            kdl: SURVEY.into(),
        }))
        .await;
    assert!(w.is_success(), "{w}");
    // 書いた時の報告に要確認が並ぶ（Agent が利用者に聞く材料）
    assert!(w.to_string().contains("to_confirm"), "{w}");
    let r = m
        .plan_render(Parameters(RenderInput {
            path: Some("実測.gfp".into()),
            floor: "1F".into(),
            format: None,
            view: Some("elev".into()),
            from: None,
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let v: serde_json::Value = serde_json::from_str(&r.to_string()).unwrap();
    assert_eq!(v["view"], "elev");
    let sheet = &v["sheets"][0];
    assert_eq!(sheet["elevation"], "和室");
    assert_eq!(
        sheet["svg_path"], "GFP/実測-展開-和室.svg",
        "図面パネルにタブとして出る"
    );
    assert_eq!(sheet["png_path"], "GFP/実測-展開-和室.png");
    assert!(case.path().join("GFP/実測-展開-和室.png").is_file());

    // 展開図の無い階は、書き方の手がかりを返す
    let plain = tempfile::tempdir().unwrap();
    let m = PlanMcp::new(plain.path().to_path_buf());
    m.plan_write(Parameters(WriteInput {
        path: None,
        kdl: include_str!("fixtures/sample-house.gfp").into(),
    }))
    .await;
    let r = m
        .plan_render(Parameters(RenderInput {
            path: None,
            floor: "1F".into(),
            format: None,
            view: Some("elev".into()),
            from: None,
        }))
        .await;
    assert!(!r.is_success());
    assert!(r.to_string().contains("elevation"), "{r}");
}

#[test]
fn the_example_in_the_instructions_is_a_valid_survey() {
    // Agent は instructions の例を手本に書く。例そのものが検証に通ること
    let ins = cad_plan::mcp::INSTRUCTIONS;
    let start =
        ins.find("展開図の例 (実測メモ):\n").expect("例がある") + "展開図の例 (実測メモ):\n".len();
    let end = start + ins[start..].find("\n\n").expect("例の終わり");
    let text = format!(
        "gfp version=1\nbuilding \"例\" {{\n{}\n}}\n",
        &ins[start..end]
    );
    let plan = parse(&text).unwrap();
    let report = check(&plan);
    assert!(report.is_ok(), "{:?}", report.errors);
    assert!(!report.floors[0].elevations[0].to_confirm.is_empty());
}

#[test]
fn notes_in_one_span_stack_instead_of_overlapping() {
    let text = one_face(
        "width=2000",
        "                note \"パテ？\" span=1 check=#true\n                note \"縦線は柱か見切りか\" span=1 check=#true",
    );
    let plan = parse(&text).unwrap();
    let svg = render_elevation(&plan, "1F", "洋室").unwrap();
    let ys: Vec<f64> = svg
        .split(r#"<g data-kind="note">"#)
        .skip(1)
        .map(|g| {
            let at = g.find(" y=\"").unwrap() + 4;
            g[at..at + g[at..].find('"').unwrap()].parse().unwrap()
        })
        .collect();
    assert_eq!(ys.len(), 2, "{svg}");
    assert!((ys[0] - ys[1]).abs() >= 3.0, "重ならない: {ys:?}");
}

#[test]
fn lines_mark_edges_and_heights_seen_in_the_memo() {
    let text = one_face(
        "width=2000",
        "                chain 1000 1000\n                line tick=1\n                line span=2 y=900 guess=\"y\"",
    );
    let plan = parse(&text).unwrap();
    let report = check(&plan);
    assert!(report.is_ok(), "{:?}", report.errors);
    let list = &report.floors[0].elevations[0].to_confirm;
    assert!(
        list.iter()
            .any(|s| s.contains("左から 2 つ目の区間の高さ 900 の横線は仮置き")),
        "{list:?}"
    );
    let svg = render_elevation(&plan, "1F", "洋室").unwrap();
    let lines: Vec<&str> = svg
        .split("<g ")
        .filter(|g| g.starts_with(r#"data-kind="line""#))
        .collect();
    assert_eq!(lines.len(), 2, "{svg}");
    assert!(!lines[0].contains("stroke-dasharray"));
    assert!(lines[1].contains("stroke-dasharray"), "仮置きの線は破線");
}

#[test]
fn an_opening_without_height_reaches_the_band_above_it() {
    // 腰高があれば、その分も引く: 2,400 − 400 − 900 = 1,100
    let text = one_face(
        "width=1800",
        "                band \"垂れ壁\" depth=400\n                opening \"窓\" span=1 sill=900",
    );
    assert!(errors_of(&text).is_empty(), "{:?}", errors_of(&text));
    let plan = parse(&text).unwrap();
    let e = &check(&plan).floors[0].elevations[0];
    assert!((e.faces[0].openings_m2 - 1.8 * 1.1).abs() < 1e-9);
    assert!(
        e.to_confirm
            .iter()
            .any(|c| c == "東: 窓の高さ (1,100) は天井高 2,400 − 垂れ壁 400 − 腰高 900 の差引"),
        "{:?}",
        e.to_confirm
    );
    // 上に帯が無ければ高さが決まらない
    let errs = errors_of(&one_face(
        "width=1800",
        "                opening \"窓\" span=1 sill=900",
    ));
    assert!(
        errs.iter().any(|m| m.contains("窓 の height が無い")),
        "{errs:?}"
    );
}

#[test]
fn finishes_name_known_parts_once() {
    let finish = |lines: &str| {
        format!(
            "gfp version=1\nbuilding \"b\" {{\n    floor \"1F\" level=0 height=2400 {{\n        elevation \"洋室\" height=2400 {{\n{lines}\n            face \"東\" width=2730\n        }}\n    }}\n}}\n"
        )
    };
    let ok = finish("            finish \"壁\" \"クロス張替\"\n            finish \"天井\"");
    assert!(errors_of(&ok).is_empty(), "{:?}", errors_of(&ok));
    let plan = parse(&ok).unwrap();
    let svg = render_elevation(&plan, "1F", "洋室").unwrap();
    assert!(
        svg.contains("仕上: 壁 クロス張替・天井 (仕様未記入)"),
        "仕上は図の題の下に書く"
    );

    let errs = errors_of(&finish("            finish \"建具\" \"交換\""));
    assert!(
        errs.iter()
            .any(|m| m.contains("finish \"建具\" は知らない部位")),
        "{errs:?}"
    );
    let errs = errors_of(&finish(
        "            finish \"壁\" \"クロス張替\"\n            finish \"壁\" \"塗装\"",
    ));
    assert!(
        errs.iter().any(|m| m.contains("finish \"壁\" が 2 回")),
        "{errs:?}"
    );
}

#[test]
fn many_narrow_faces_take_more_columns_at_a_standard_scale() {
    // 面の多い部屋 (平面から起こしたホール等)。2 列 5 段だと標準でない縮尺 (1:117 等) になっていた。4 列 3 段で 1:50
    let faces: String = (1..=10)
        .map(|i| format!("            face \"面{i}\" width=900\n"))
        .collect();
    let doc = format!(
        "gfp version=1\nbuilding \"b\" {{\n    floor \"1F\" level=0 height=2400 {{\n        elevation \"ホール\" height=2400 {{\n{faces}        }}\n    }}\n}}\n"
    );
    let plan = parse(&doc).unwrap();
    let svg = render_elevation(&plan, "1F", "ホール").unwrap();
    assert!(svg.contains("A3・1:50（原寸印刷）"), "{}", &svg[..600]);
}

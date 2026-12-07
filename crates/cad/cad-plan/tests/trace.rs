//! 下図の取り込み (spec 16 REQ-PLAN-009〜011): `underlay` / `sketch` の型と検証、描画、`plan_trace`。
//!
//! 下図 PDF は tests/fixtures/make_house_pdf.py が作る (sample-house.gfp と同じ 7280 × 7280 を 1:100 で)。

use std::path::Path;

use cad_plan::mcp::{PlanMcp, ReadInput, RenderInput, TraceInput, WriteInput};
use cad_plan::svg::{UnderlayImage, render_floor, render_floor_with};
use cad_plan::text::insert_trace;
use cad_plan::trace::{
    TraceOptions, TraceText, dimension_chains, grid_candidate, parse_scale, to_displayed, trace_pdf,
};
use cad_plan::{check, parse};
use rmcp::handler::server::wrapper::Parameters;

const SAMPLE: &str = include_str!("fixtures/sample-house.gfp");
const PDF: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/house-1-100.pdf"
);
const PDF_ROT90: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/house-1-100-rot90.pdf"
);
/// 同じ家に、青葉邸 2F の南面と同じ窓の寸法の列 (同じ値が離れて並ぶ)
const PDF_WINDOWS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/house-1-100-windows.pdf"
);

/// 1F に underlay と sketch (2 本) を足した文書
const TRACE_BLOCK: &str = r#"underlay "設計図/house.pdf" page=15 mm-per-pt=35.2778 origin-x=100 origin-y=50
sketch source="設計図/house.pdf" page=15 {
    line x1=0 y1=0 x2=7280 y2=0 thickness=150
    line x1=3640 y1=0 x2=3640 y2=4550 thickness=120
}"#;

fn with_trace(text: &str) -> String {
    insert_trace(text, "1F", TRACE_BLOCK).expect("1F に入る")
}

fn json(reply: &str) -> serde_json::Value {
    serde_json::from_str(reply).unwrap_or_else(|e| panic!("JSON でない: {e}\n{reply}"))
}

#[test]
fn underlay_and_sketch_are_part_of_the_document() {
    let plan = parse(&with_trace(SAMPLE)).expect("読める");
    let floor = &plan.building.floors[0];
    let u = floor.underlay.as_ref().expect("underlay");
    assert_eq!(u.pdf, "設計図/house.pdf");
    assert_eq!(u.page, 15);
    assert!((u.mm_per_pt.0 - 35.2778).abs() < 1e-9);
    assert_eq!(
        (u.origin_x.0, u.origin_y.0),
        (100.0, 50.0),
        "整数でも書ける"
    );
    assert_eq!(floor.sketches.len(), 1);
    let s = &floor.sketches[0];
    assert_eq!(s.source.as_deref(), Some("設計図/house.pdf"));
    assert_eq!(s.lines.len(), 2);
    assert_eq!(s.lines[0].thickness.map(|t| t.0), Some(150.0));
    assert_eq!(s.lines[1].x2.0, 3640.0);
}

#[test]
fn sketch_does_not_change_areas_or_loops() {
    let base = check(&parse(SAMPLE).unwrap());
    let traced = check(&parse(&with_trace(SAMPLE)).unwrap());
    assert!(traced.is_ok());
    assert_eq!(
        traced.warnings.len(),
        base.warnings.len(),
        "sketch は注意を増やさない"
    );
    let (b, t) = (&base.floors[0], &traced.floors[0]);
    assert_eq!(t.floor_area_m2, b.floor_area_m2);
    assert_eq!(t.rooms.len(), b.rooms.len());
    assert_eq!(t.sketch_lines, 2);
    assert_eq!(b.sketch_lines, 0);
    assert_eq!(t.underlay.as_deref(), Some("設計図/house.pdf p.15"));
    assert!(b.underlay.is_none());
}

#[test]
fn underlay_must_have_a_valid_page_and_scale() {
    let bad_page = with_trace(SAMPLE).replace("page=15 mm-per-pt", "page=0 mm-per-pt");
    let r = check(&parse(&bad_page).unwrap());
    assert!(!r.is_ok());
    assert!(
        r.errors.iter().any(|e| e.message.contains("page")),
        "{:?}",
        r.errors
    );

    let bad_scale = with_trace(SAMPLE).replace("mm-per-pt=35.2778", "mm-per-pt=0");
    let r = check(&parse(&bad_scale).unwrap());
    assert!(!r.is_ok());
    assert!(
        r.errors.iter().any(|e| e.message.contains("mm-per-pt")),
        "{:?}",
        r.errors
    );
}

#[test]
fn sketch_lines_and_underlay_image_are_drawn() {
    let plan = parse(&with_trace(SAMPLE)).unwrap();
    let svg = render_floor(&plan, "1F").unwrap();
    assert_eq!(svg.matches("data-kind=\"sketch\"").count(), 2);
    assert!(!svg.contains("<image"), "画像が無ければ下図は描かない");

    // 200 × 100 px、72 dpi → 200 × 100 pt。origin (100, 50) pt、35.2778 → 1 pt = 35.2778 mm
    // ではなく、テストでは分かりやすく 10 mm/pt の文書にする
    let plan10 = parse(&with_trace(SAMPLE).replace("mm-per-pt=35.2778", "mm-per-pt=10")).unwrap();
    let img = UnderlayImage {
        png: b"\x89PNG\r\n\x1a\n".to_vec(),
        width_px: 200,
        height_px: 100,
        dpi: 72.0,
    };
    let svg = render_floor_with(&plan10, "1F", Some(&img)).unwrap();
    assert!(svg.contains("data-layer=\"underlay\""));
    assert!(svg.contains("href=\"data:image/png;base64,iVBORw0KGgo=\""));
    // 画像の左端は pt x=0 → mm -1000、上端は pt y=100 → mm (100-50)*10 = 500。
    // キャンバスは min_x=0 / max_y=7280 に余白 2600: x = -1000 + 2600、y = 7280 - 500 + 2600
    assert!(
        svg.contains(r#"x="1600.0" y="9380.0" width="2000.0" height="1000.0""#),
        "{svg}"
    );
    // 描く順: 部屋の塗り → 下図 → 通り芯 → sketch → 壁
    let pos = |s: &str| svg.find(s).unwrap_or_else(|| panic!("{s} が無い"));
    assert!(pos("data-layer=\"rooms\"") < pos("data-layer=\"underlay\""));
    assert!(pos("data-layer=\"underlay\"") < pos("data-layer=\"grid\""));
    assert!(pos("data-layer=\"sketch\"") < pos("data-layer=\"walls\""));
}

#[test]
fn a_floor_with_only_a_sketch_still_has_an_extent() {
    let text = r#"gfp version=1
building "下図だけ" {
    floor "1F" level=0 height=2900 {
        sketch {
            line x1=0 y1=0 x2=9100 y2=0
            line x1=0 y1=0 x2=0 y2=8190
        }
    }
}"#;
    let plan = parse(text).unwrap();
    let svg = render_floor(&plan, "1F").unwrap();
    // viewBox = 幅 9100 + 余白 2600 × 2
    assert!(svg.contains("viewBox=\"0 0 14300 13390\""), "{svg}");
}

#[test]
fn insert_trace_puts_the_block_under_the_floor_and_replaces_old_ones() {
    let once = with_trace(SAMPLE);
    let lines: Vec<&str> = once.lines().collect();
    let i = lines
        .iter()
        .position(|l| l.trim_start().starts_with("floor \"1F\""))
        .unwrap();
    assert_eq!(
        lines[i + 1],
        r#"        underlay "設計図/house.pdf" page=15 mm-per-pt=35.2778 origin-x=100 origin-y=50"#,
        "floor の直下に、子と同じ字下げで"
    );
    assert_eq!(
        lines[i + 2],
        r#"        sketch source="設計図/house.pdf" page=15 {"#
    );
    assert_eq!(
        lines[i + 3],
        r#"            line x1=0 y1=0 x2=7280 y2=0 thickness=150"#
    );
    assert!(
        once.contains("// 通り芯に乗らない点だけ名前を付ける"),
        "コメントは残る"
    );
    assert!(once.contains(r#"dim from="X1/Y1" to="X5/Y1" offset=-1200"#));

    // もう一度 (別の内容で) 入れると、前の underlay / sketch は消えて 1 組だけになる
    let twice = insert_trace(
        &once,
        "1F",
        "underlay \"a.pdf\" page=2 mm-per-pt=17.6389 origin-x=0 origin-y=0\nsketch source=\"a.pdf\" page=2 {\n    line x1=0 y1=0 x2=100 y2=0\n}",
    )
    .unwrap();
    assert_eq!(twice.matches("underlay ").count(), 1, "{twice}");
    assert_eq!(twice.matches("sketch ").count(), 1, "{twice}");
    assert!(!twice.contains("x2=7280 y2=0 thickness=150"));
    assert!(twice.contains(r#"wall "EW-S""#), "他の子は残る");
    let plan = parse(&twice).unwrap();
    assert_eq!(plan.building.floors[0].sketches[0].lines.len(), 1);

    // 無い階は入らない
    let err = insert_trace(SAMPLE, "2F", TRACE_BLOCK).unwrap_err();
    assert!(err.to_string().contains("2F"));
}

#[test]
fn insert_trace_opens_a_floor_written_without_braces() {
    // 骨だけの文書は子の無い floor を { } 無しで書ける (KDL として正しい)。そこに下図を入れられる
    // (実機確認 2026-10-26: 「階 1F の floor ノードが文書に無い」で止まっていた)
    let bare = "gfp version=1\nbuilding \"b\" {\n    floor \"1F\" level=0 height=2900\n    floor \"2F\" level=2900 height=2600 // 2 階\n}\n";
    let out = insert_trace(bare, "2F", TRACE_BLOCK).expect("{ } が無い階にも入る");
    let plan = parse(&out).unwrap_or_else(|e| panic!("{e}\n{out}"));
    let f2 = &plan.building.floors[1];
    assert_eq!(f2.name, "2F");
    assert!(f2.underlay.is_some(), "{out}");
    assert_eq!(f2.sketches[0].lines.len(), 2);
    assert!(
        plan.building.floors[0].underlay.is_none(),
        "1F には入らない"
    );
    assert!(out.contains("// 2 階"), "行末のコメントは残す: {out}");
    assert!(
        out.contains("    floor \"2F\" level=2900 height=2600 { // 2 階\n        underlay "),
        "{out}"
    );
    // 1F も (コメントなし) 入る
    let out = insert_trace(bare, "1F", TRACE_BLOCK).unwrap();
    assert!(
        parse(&out).unwrap().building.floors[0].underlay.is_some(),
        "{out}"
    );
}

#[test]
fn parse_scale_accepts_ratio_forms() {
    let mm_per_pt_100 = 25.4 / 72.0 * 100.0;
    for s in ["1:100", "1/100", "100", " S=1:100 ", "1：100"] {
        let v = parse_scale(s).unwrap_or_else(|e| panic!("{s}: {e}"));
        assert!((v - mm_per_pt_100).abs() < 1e-9, "{s}");
    }
    assert!((parse_scale("1/50").unwrap() - mm_per_pt_100 / 2.0).abs() < 1e-9);
    for bad in ["", "abc", "0", "1:0", "-100"] {
        assert!(parse_scale(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn rotation_maps_into_the_displayed_frame() {
    // 回転前 595 × 842 (縦)、/Rotate 90 → 表示 842 × 595 (横)
    let (w, h) = (595.0, 842.0);
    let at = |x: f64, y: f64, rot: i32| to_displayed((x, y), w, h, rot);
    assert_eq!(at(10.0, 20.0, 0), (10.0, 20.0));
    assert_eq!(at(0.0, 0.0, 90), (0.0, 595.0), "左下 → 左上");
    assert_eq!(at(595.0, 0.0, 90), (0.0, 0.0), "右下 → 左下");
    assert_eq!(at(0.0, 842.0, 90), (842.0, 595.0), "左上 → 右上");
    assert_eq!(at(0.0, 0.0, 180), (595.0, 842.0));
    assert_eq!(at(0.0, 0.0, 270), (842.0, 0.0), "左下 → 右下");
    assert_eq!(at(595.0, 842.0, 270), (0.0, 595.0));
}

/// 水平・垂直の壁候補 (x1,y1,x2,y2,t) から、芯が (ax,ay)-(bx,by) に近い線を探す
fn has_line(lines: &[cad_plan::SketchLine], a: (f64, f64), b: (f64, f64), tol: f64) -> bool {
    lines.iter().any(|l| {
        let p = (l.x1.0, l.y1.0);
        let q = (l.x2.0, l.y2.0);
        let near =
            |u: (f64, f64), v: (f64, f64)| (u.0 - v.0).abs() < tol && (u.1 - v.1).abs() < tol;
        (near(p, a) && near(q, b)) || (near(p, b) && near(q, a))
    })
}

#[test]
fn trace_pdf_finds_the_walls_and_scale() {
    let t = trace_pdf(Path::new(PDF), 1, &TraceOptions::default()).expect("下図を読める");
    let expect = 25.4 / 72.0 * 100.0;
    assert!(
        (t.mm_per_pt - expect).abs() < expect * 0.02,
        "1:100 を検出 (今 {})",
        t.mm_per_pt
    );
    assert_eq!(t.stats.rotate, 0);
    assert!(
        t.stats.scale_texts.iter().any(|s| s == "1/100"),
        "{:?}",
        t.stats.scale_texts
    );
    assert!(
        t.lines.len() >= 6,
        "外壁 4 + 間仕切 2 (今 {})",
        t.lines.len()
    );
    // 原点は候補の左下。南の外壁 (0,0)-(7280,0) 厚 150、間仕切 (3640,0)-(3640,4550) 厚 120
    assert!(
        has_line(&t.lines, (0.0, 0.0), (7280.0, 0.0), 80.0),
        "{:?}",
        t.lines
    );
    assert!(
        has_line(&t.lines, (3640.0, 0.0), (3640.0, 4550.0), 80.0),
        "{:?}",
        t.lines
    );
    let south = t
        .lines
        .iter()
        .find(|l| l.y1.0.abs() < 80.0 && l.y2.0.abs() < 80.0 && (l.x2.0 - l.x1.0).abs() > 7000.0)
        .unwrap();
    assert!((south.thickness.unwrap().0 - 150.0).abs() < 30.0);
    let (w, h) = t.stats.bbox_mm;
    assert!(
        (w - 7280.0).abs() < 80.0 && (h - 7280.0).abs() < 80.0,
        "{w} × {h}"
    );
}

#[test]
fn trace_pdf_handles_rotated_pages() {
    let opts = TraceOptions {
        scale: Some(parse_scale("1:100").unwrap()),
        ..TraceOptions::default()
    };
    let t = trace_pdf(Path::new(PDF_ROT90), 1, &opts).expect("回転したページも読める");
    assert_eq!(t.stats.rotate, 90);
    assert_eq!(
        (
            t.stats.page_width_pt.round(),
            t.stats.page_height_pt.round()
        ),
        (842.0, 595.0),
        "表示の寸法"
    );
    assert!(
        has_line(&t.lines, (0.0, 0.0), (7280.0, 0.0), 80.0),
        "{:?}",
        t.lines
    );
    assert!(
        has_line(&t.lines, (3640.0, 0.0), (3640.0, 4550.0), 80.0),
        "{:?}",
        t.lines
    );
    let (w, h) = t.stats.bbox_mm;
    assert!(
        (w - 7280.0).abs() < 80.0 && (h - 7280.0).abs() < 80.0,
        "{w} × {h}"
    );
}

#[test]
fn the_scale_comes_from_the_dimension_chain_when_repeated_values_mislead() {
    // 青葉邸 2F (実機確認 2026-10-26): 窓の 1,650 が離れて 3 つ並ぶと、同じ値が等間隔に並ぶとみなす推定が
    // 1:12.3 を返し、寸法の列も通り芯の候補も出なかった。寸法の列の隣り合う文字の間隔は 2 つの値の平均に
    // 当たる (各文字は区間の中点) ので、そこから縮尺を出す
    let t = trace_pdf(Path::new(PDF_WINDOWS), 1, &TraceOptions::default()).unwrap();
    let expect = parse_scale("1:100").unwrap();
    assert!(
        (t.mm_per_pt - expect).abs() < 1e-9,
        "寸法の列から 1:100 ちょうど (今 {})",
        t.mm_per_pt
    );
    assert_eq!(t.stats.scale_from, "寸法の列");
    let detected = t.stats.detected_mm_per_pt.expect("線と文字の推定も出る");
    assert!(
        (detected - expect).abs() > expect * 0.1,
        "この PDF では同じ値の並びの推定が外れる (外れなければ再現になっていない): {detected}"
    );
    assert_eq!(t.chains.len(), 1, "{:?}", t.chains);
    assert_eq!(
        t.chains[0].values,
        [
            995.0, 1650.0, 995.0, 540.0, 1650.0, 540.0, 540.0, 1650.0, 540.0
        ]
    );

    // 渡した縮尺が一番強い。寸法の列は等間隔の 1,820 でも 1:100
    let given = TraceOptions {
        scale: Some(parse_scale("1:50").unwrap()),
        ..TraceOptions::default()
    };
    let t = trace_pdf(Path::new(PDF_WINDOWS), 1, &given).unwrap();
    assert_eq!(t.stats.scale_from, "指定");
    assert!((t.mm_per_pt - parse_scale("1:50").unwrap()).abs() < 1e-9);
    let t = trace_pdf(Path::new(PDF), 1, &TraceOptions::default()).unwrap();
    assert_eq!(t.stats.scale_from, "寸法の列");
    assert!((t.mm_per_pt - expect).abs() < 1e-9, "{}", t.mm_per_pt);
}

#[test]
fn scale_from_dimensions_reads_rows_and_columns_and_needs_agreement() {
    use cad_plan::trace::{PageWord, scale_from_dimensions};
    let k = 72.0 / 25.4 / 50.0; // pt / mm (1:50)
    let word = |x: f64, y: f64, vertical: bool, v: &str| PageWord {
        x,
        y,
        vertical,
        text: v.into(),
    };
    // 縦の列 (縦書き): 3,640 / 1,820 / 3,640 の中点に文字
    let mut words = Vec::new();
    let mut at = 0.0;
    for v in [3640.0, 1820.0, 3640.0] {
        words.push(word(
            30.0,
            100.0 + (at + v / 2.0) * k,
            true,
            &format!("{v}"),
        ));
        at += v;
    }
    // 横の列: 910 / 910 / 2,730
    let mut at = 0.0;
    for v in [910.0, 910.0, 2730.0] {
        words.push(word(
            100.0 + (at + v / 2.0) * k,
            40.0,
            false,
            &format!("{v}"),
        ));
        at += v;
    }
    // 寸法でない数字 (面積の表) は外れ値
    words.push(word(500.0, 500.0, false, "12.5"));
    words.push(word(520.0, 500.0, false, "36.32"));
    let (mm_per_pt, votes) = scale_from_dimensions(&words).expect("4 組がそろう");
    assert!(
        (mm_per_pt - 1.0 / k).abs() < 1e-9,
        "1:50 ちょうど (今 {mm_per_pt})"
    );
    assert_eq!(votes, 4);

    // そろう組が 3 つに満たなければ出さない (推測しない)
    assert!(scale_from_dimensions(&words[..3]).is_none());
}

#[test]
fn trace_pdf_without_a_detectable_scale_asks_for_one() {
    // 文字を消した PDF は作れないので、region で寸法文字の無い範囲 (建物の上半分だけ) に絞る
    let opts = TraceOptions {
        region: Some(cad_plan::trace::Region {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 0.55,
        }),
        ..TraceOptions::default()
    };
    let err = trace_pdf(Path::new(PDF), 1, &opts).expect_err("縮尺が分からない");
    assert!(err.to_string().contains("scale"), "{err}");
}

fn case_with_pdf() -> (tempfile::TempDir, PlanMcp) {
    let case = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(case.path().join("設計図")).unwrap();
    std::fs::copy(PDF, case.path().join("設計図/house.pdf")).unwrap();
    let m = PlanMcp::new(case.path().to_path_buf());
    (case, m)
}

#[tokio::test]
async fn plan_trace_writes_the_sketch_and_render_embeds_the_underlay() {
    let (case, m) = case_with_pdf();
    m.plan_write(Parameters(WriteInput {
        path: None,
        kdl: SAMPLE.to_string(),
    }))
    .await;
    let r = m
        .plan_trace(Parameters(TraceInput {
            path: None,
            pdf: "設計図/house.pdf".into(),
            page: 1,
            floor: "1F".into(),
            scale: None,
            region: None,
            origin: None,
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let v = json(&r);
    assert_eq!(v["floor"], "1F");
    assert_eq!(v["scale"], "1:100");
    assert!(v["sketch_lines"].as_u64().unwrap() >= 6, "{v}");
    assert!(
        v["inserted"]
            .as_str()
            .unwrap()
            .contains("underlay \"設計図/house.pdf\" page=1")
    );

    let r = m.plan_read(Parameters(ReadInput { path: None })).await;
    let text = json(&r)["text"].as_str().unwrap().to_string();
    assert!(
        text.contains("underlay \"設計図/house.pdf\" page=1 mm-per-pt="),
        "{text}"
    );
    assert!(
        text.contains("sketch source=\"設計図/house.pdf\" page=1 {"),
        "{text}"
    );
    assert!(
        text.contains("// 通り芯に乗らない点だけ名前を付ける"),
        "コメントは残る"
    );

    let r = m
        .plan_render(Parameters(RenderInput {
            path: None,
            floor: "1F".into(),
            format: Some("svg".into()),
            view: None,
            from: None,
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let v = json(&r);
    assert!(v.get("underlay_error").is_none(), "{v}");
    let svg = v["svg"].as_str().unwrap();
    assert!(svg.contains("data-layer=\"underlay\""), "下図が埋まる");
    assert!(svg.contains("data:image/png;base64,"));
    assert!(svg.matches("data-kind=\"sketch\"").count() >= 6);
    assert!(case.path().join("GFP/plan-1F.svg").is_file());
}

#[tokio::test]
async fn plan_trace_refuses_pdfs_outside_the_case_and_unknown_floors() {
    let (_case, m) = case_with_pdf();
    m.plan_write(Parameters(WriteInput {
        path: None,
        kdl: SAMPLE.to_string(),
    }))
    .await;
    for bad in ["../house.pdf", "/etc/passwd", "設計図/../../x.pdf", ""] {
        let r = m
            .plan_trace(Parameters(TraceInput {
                path: None,
                pdf: bad.into(),
                page: 1,
                floor: "1F".into(),
                scale: None,
                region: None,
                origin: None,
            }))
            .await;
        assert!(!r.is_success(), "{bad:?} は拒否: {r}");
    }
    let r = m
        .plan_trace(Parameters(TraceInput {
            path: None,
            pdf: "設計図/none.pdf".into(),
            page: 1,
            floor: "1F".into(),
            scale: None,
            region: None,
            origin: None,
        }))
        .await;
    assert!(!r.is_success());
    assert!(r.contains("設計図/none.pdf"), "{r}");
    let r = m
        .plan_trace(Parameters(TraceInput {
            path: None,
            pdf: "設計図/house.pdf".into(),
            page: 1,
            floor: "2F".into(),
            scale: None,
            region: None,
            origin: None,
        }))
        .await;
    assert!(!r.is_success());
    assert!(
        r.contains("2F") && r.contains("1F"),
        "無い階 — ある階を教える: {r}"
    );
}

// ---- 範囲 3.5: 下図の磨き (寸法文字の位置・原点の指定・断片の結合) ----

#[test]
fn trace_pdf_reports_dimension_texts_in_mm() {
    // 寸法文字 "1820" が 4 つ、1,820 mm 間隔で建物の南 (y < 0) に並ぶ。文字の中心の mm を返す
    let t = trace_pdf(Path::new(PDF), 1, &TraceOptions::default()).unwrap();
    let mut xs: Vec<f64> = t
        .texts
        .iter()
        .filter(|x| x.text == "1820")
        .map(|x| {
            assert!(!x.vertical, "{x:?}");
            assert!(x.y > -1400.0 && x.y < -600.0, "寸法の行は建物の南: {x:?}");
            x.x
        })
        .collect();
    xs.sort_by(f64::total_cmp);
    assert_eq!(xs.len(), 4, "{:?}", t.texts);
    for w in xs.windows(2) {
        assert!((w[1] - w[0] - 1820.0).abs() < 60.0, "{xs:?}");
    }
    assert!(xs[0] > 300.0 && xs[0] < 1000.0, "{xs:?}");
    assert!(t.texts.iter().any(|x| x.text == "1/100"), "{:?}", t.texts);
}

#[test]
fn rotated_pages_report_texts_in_the_displayed_frame() {
    let opts = TraceOptions {
        scale: Some(parse_scale("1:100").unwrap()),
        ..TraceOptions::default()
    };
    let t = trace_pdf(Path::new(PDF_ROT90), 1, &opts).unwrap();
    let mut xs: Vec<f64> = t
        .texts
        .iter()
        .filter(|x| x.text == "1820")
        .map(|x| {
            assert!(x.y > -1400.0 && x.y < -600.0, "{x:?}");
            x.x
        })
        .collect();
    xs.sort_by(f64::total_cmp);
    assert_eq!(xs.len(), 4, "{:?}", t.texts);
    for w in xs.windows(2) {
        assert!((w[1] - w[0] - 1820.0).abs() < 60.0, "{xs:?}");
    }
}

#[test]
fn an_origin_can_be_given() {
    // 前回の origin_pt を補正して渡すと、候補も文字もその原点基準の mm になる (外壁芯に合わせる等)
    let k = 72.0 / 25.4 / 100.0; // pt / mm (1:100)
    let origin = (200.0 - 1000.0 * k, 150.0 - 1000.0 * k);
    let opts = TraceOptions {
        origin_pt: Some(origin),
        ..TraceOptions::default()
    };
    let t = trace_pdf(Path::new(PDF), 1, &opts).unwrap();
    assert!((t.origin_pt.0 - origin.0).abs() < 1e-9 && (t.origin_pt.1 - origin.1).abs() < 1e-9);
    assert!(
        has_line(&t.lines, (1000.0, 1000.0), (8280.0, 1000.0), 80.0),
        "{:?}",
        t.lines
    );
    let (w, h) = t.stats.bbox_mm;
    assert!(
        (w - 7280.0).abs() < 80.0 && (h - 7280.0).abs() < 80.0,
        "{w} × {h}"
    );
    let row: Vec<&cad_plan::trace::TraceText> =
        t.texts.iter().filter(|x| x.text == "1820").collect();
    assert_eq!(row.len(), 4);
    assert!(row.iter().all(|x| x.y > -400.0 && x.y < 400.0), "{row:?}");
}

#[test]
fn collinear_fragments_are_joined() {
    use cad_plan::trace::merge_collinear;
    use cad_plan::{Mm, SketchLine};
    let l = |x1: f64, y1: f64, x2: f64, y2: f64, t: f64| SketchLine {
        x1: Mm(x1),
        y1: Mm(y1),
        x2: Mm(x2),
        y2: Mm(y2),
        thickness: Some(Mm(t)),
    };
    let merged = merge_collinear(
        vec![
            l(0.0, 0.0, 3000.0, 0.0, 150.0),
            l(3200.0, 10.0, 7000.0, 10.0, 120.0), // 隙間 200、ずれ 10 → 繋ぐ
            l(8000.0, 0.0, 9000.0, 0.0, 150.0),   // 隙間 1000 → 繋がない
            l(5000.0, 2000.0, 5000.0, 6000.0, 120.0), // 縦
            l(5000.0, 6100.0, 5000.0, 7000.0, 120.0), // 隙間 100 → 繋ぐ
            l(0.0, 3000.0, 4000.0, 3000.0, 120.0), // 別の高さ → 別
        ],
        300.0,
    );
    assert_eq!(merged.len(), 4, "{merged:?}");
    assert!(
        has_line(&merged, (0.0, 0.0), (7000.0, 0.0), 11.0),
        "{merged:?}"
    );
    assert!(has_line(&merged, (8000.0, 0.0), (9000.0, 0.0), 1.0));
    assert!(has_line(&merged, (5000.0, 2000.0), (5000.0, 7000.0), 1.0));
    assert!(has_line(&merged, (0.0, 3000.0), (4000.0, 3000.0), 1.0));
    // 繋いだ線の厚さは長い方の断片のもの
    let long = merged.iter().find(|m| (m.x2.0 - m.x1.0) > 6000.0).unwrap();
    assert_eq!(long.thickness.map(|t| t.0), Some(120.0));
}

#[tokio::test]
async fn plan_trace_returns_texts_and_takes_an_origin() {
    let (_case, m) = case_with_pdf();
    m.plan_write(Parameters(WriteInput {
        path: None,
        kdl: SAMPLE.to_string(),
    }))
    .await;
    let r = m
        .plan_trace(Parameters(TraceInput {
            path: None,
            pdf: "設計図/house.pdf".into(),
            page: 1,
            floor: "1F".into(),
            scale: None,
            region: None,
            origin: None,
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let v = json(&r);
    let texts = v["texts"].as_array().expect("texts");
    assert!(
        texts
            .iter()
            .any(|t| t["text"] == "1820" && t["y"].as_f64().unwrap() < 0.0),
        "{v}"
    );
    let (ox, oy) = (
        v["origin_pt"][0].as_f64().unwrap(),
        v["origin_pt"][1].as_f64().unwrap(),
    );
    // 原点を 1,000 mm 南西へ: underlay にその原点が書かれ、候補と文字がその分ずれる
    let k = 1.0 / v["mm_per_pt"].as_f64().unwrap();
    let origin = [ox - 1000.0 * k, oy - 1000.0 * k];
    let r = m
        .plan_trace(Parameters(TraceInput {
            path: None,
            pdf: "設計図/house.pdf".into(),
            page: 1,
            floor: "1F".into(),
            scale: None,
            region: None,
            origin: Some(origin),
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let v = json(&r);
    let inserted = v["inserted"].as_str().unwrap();
    assert!(
        inserted.contains(&format!(
            "origin-x={:.2} origin-y={:.2}",
            origin[0], origin[1]
        )),
        "{inserted}"
    );
    assert!(
        inserted.contains("line x1=1000 y1=1000 x2=8280 y2=1000"),
        "{inserted}"
    );
    let row: Vec<f64> = v["texts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["text"] == "1820")
        .map(|t| t["y"].as_f64().unwrap())
        .collect();
    assert_eq!(row.len(), 4, "{v}");
    assert!(row.iter().all(|y| *y > -400.0 && *y < 400.0), "{row:?}");
}

// ---- 段 12: 寸法の列 (チェーン) から通り芯の候補 ----

fn tt(x: f64, y: f64, text: &str, vertical: bool) -> TraceText {
    TraceText {
        x,
        y,
        text: text.into(),
        vertical,
    }
}

/// 青葉邸 1F (p.15、1:50、原点を外壁の芯に補正) の寸法文字の一部 (2026-10-26 の plan_trace の texts)
fn honda_1f_texts() -> Vec<TraceText> {
    vec![
        // 北: 全体 → 通り芯 → 内側の小割 → 開口の端
        tt(4095.0, 11106.0, "8,190", false),
        tt(909.0, 10507.0, "1,820", false),
        tt(2729.0, 10507.0, "1,820", false),
        tt(4550.0, 10507.0, "1,820", false),
        tt(6822.0, 10507.0, "2,730", false),
        tt(4094.0, 10338.0, "910", false),
        tt(5004.0, 10338.0, "910", false),
        tt(168.0, 10122.0, "337.5", false),
        tt(909.0, 10122.0, "1,145", false),
        tt(1650.0, 10122.0, "337.5", false),
        tt(1862.0, 10122.0, "85", false),
        tt(2729.0, 10122.0, "1,650", false),
        tt(3597.0, 10122.0, "85", false),
        tt(4592.0, 10122.0, "85", false),
        tt(5004.0, 10122.0, "740", false),
        // 部屋の中の寸法 (1 つだけ。列にならない)
        tt(5248.0, 6721.0, "1,400", false),
        // 南: 開口の端 → 通り芯 → 全体
        tt(515.0, -683.0, "1,030", false),
        tt(2194.0, -683.0, "2,330", false),
        tt(4095.0, -683.0, "1,470", false),
        tt(5992.0, -683.0, "2,330", false),
        tt(7297.0, -683.0, "280", false),
        tt(2274.0, -1099.0, "4,550", false),
        tt(5992.0, -1099.0, "2,890", false),
        tt(7813.0, -1099.0, "750", false),
        tt(4095.0, -1675.0, "8,190", false),
        // 図枠 (日付)
        tt(12579.0, -2335.0, "2026", false),
        // 西と東 (縦書き)
        tt(-1848.0, 4548.0, "9,100", true),
        tt(-1246.0, 2729.0, "5,460", true),
        tt(-1260.0, 6139.0, "1,365", true),
        tt(-1246.0, 7960.0, "2,275", true),
        tt(11037.0, 910.0, "1,820", true),
        tt(11037.0, 3640.0, "3,640", true),
        tt(11037.0, 6368.0, "1,820", true),
        tt(11037.0, 8187.0, "1,820", true),
        tt(11636.0, 4548.0, "9,100", true),
    ]
}

#[test]
fn numbers_at_the_midpoints_of_their_spans_make_a_chain() {
    let chains = dimension_chains(&honda_1f_texts(), 17.6389);
    let north = chains
        .iter()
        .find(|c| c.axis == "x" && (c.at - 10507.0).abs() < 1.0)
        .expect("北の通り芯の列");
    assert_eq!(north.ticks, [0.0, 1820.0, 3640.0, 5460.0, 8190.0]);
    assert!(north.residual < 5.0, "{north:?}");
    // 開口の端の列: 間が抜けた (85 と 85 の間の 910 は別の行) 所で 2 つに切れる
    let opening = chains
        .iter()
        .find(|c| c.axis == "x" && (c.at - 10122.0).abs() < 1.0 && c.values.len() == 6)
        .expect("開口の端の列");
    assert_eq!(
        opening.ticks,
        [0.0, 337.5, 1482.5, 1820.0, 1905.0, 3555.0, 3640.0]
    );
    let east = chains
        .iter()
        .find(|c| c.axis == "y" && (c.at - 11037.0).abs() < 1.0)
        .expect("東の列");
    assert_eq!(east.ticks, [0.0, 1820.0, 5460.0, 7280.0, 9100.0]);
    // 1 つだけの数字 (全体の 8,190・部屋の中の 1,400・図枠の 2026) は列にしない
    assert!(chains.iter().all(|c| c.values.len() >= 2));
    assert!(!chains.iter().any(|c| c.values.contains(&2026.0)));
}

#[test]
fn the_outermost_chains_become_the_grid_candidate() {
    let chains = dimension_chains(&honda_1f_texts(), 17.6389);
    let g = grid_candidate(&chains).expect("候補");
    // 北の 1,820 / 1,820 / 1,820 / 2,730 と 南の 4,550 / 2,890 / 750 (開口の列は内側なので入らない)
    assert_eq!(g.x, [0.0, 1820.0, 3640.0, 4550.0, 5460.0, 7440.0, 8190.0]);
    // 西の 5,460 / 1,365 / 2,275 と 東の 1,820 / 3,640 / 1,820 / 1,820
    assert_eq!(g.y, [0.0, 1820.0, 5460.0, 6825.0, 7280.0, 9100.0]);
    assert!(
        g.from.iter().any(|f| f.starts_with("北の列")),
        "{:?}",
        g.from
    );
    assert!(
        g.kdl
            .starts_with("grid {\n    x \"X1\" 0\n    x \"X2\" 1820\n"),
        "{}",
        g.kdl
    );
    assert!(g.kdl.contains("    y \"Y6\" 9100\n}"), "{}", g.kdl);
    assert!(g.notes.is_empty(), "原点が芯に合っている: {:?}", g.notes);
    assert!(grid_candidate(&[]).is_none());

    // 青葉邸 2F: 北と南の列がそろって 50 から始まる → 原点が西の通り芯から 50 mm ずれている
    let shifted: Vec<TraceText> = [(1870.0, "3,640"), (5055.0, "2,730"), (7785.0, "2,730")]
        .iter()
        .map(|(x, v)| tt(*x, -1537.0, v, false))
        .collect();
    let g = grid_candidate(&dimension_chains(&shifted, 17.6389)).unwrap();
    assert_eq!(g.x, [50.0, 3690.0, 6420.0, 9150.0]);
    assert!(
        g.notes.iter().any(|n| n.contains("x の最初の刻みが 50 mm")),
        "{:?}",
        g.notes
    );

    // 青葉邸 2F を範囲なしで: 頁のほかの図の線が候補に入り、原点 (候補の左下) が建物から 2,715 mm 離れた
    // (実機確認 2026-10-26)。芯のずれとは言わず、範囲を絞るよう知らせる
    let far: Vec<TraceText> = [(4535.0, "3,640"), (7265.0, "1,820"), (9995.0, "3,640")]
        .iter()
        .map(|(y, v)| tt(-1592.0, *y, v, true))
        .collect();
    let g = grid_candidate(&dimension_chains(&far, 17.6389)).unwrap();
    assert_eq!(g.y, [2715.0, 6355.0, 8175.0, 11815.0]);
    assert!(
        g.notes
            .iter()
            .any(|n| n.contains("y の最初の刻みが 2,715 mm") && n.contains("region")),
        "{:?}",
        g.notes
    );
}

#[tokio::test]
async fn plan_trace_returns_chains_and_a_grid_candidate_without_writing_it() {
    let (case, m) = case_with_pdf();
    m.plan_write(Parameters(WriteInput {
        path: None,
        kdl: SAMPLE.to_string(),
    }))
    .await;
    let r = m
        .plan_trace(Parameters(TraceInput {
            path: None,
            pdf: "設計図/house.pdf".into(),
            page: 1,
            floor: "1F".into(),
            scale: None,
            region: None,
            origin: None,
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let v = json(&r);
    // 南の "1820" × 4 → 刻み 5 つ、1,820 おき
    let xs: Vec<f64> = v["grid_candidate"]["x"]
        .as_array()
        .expect("grid_candidate.x")
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect();
    assert_eq!(xs.len(), 5, "{v}");
    for w in xs.windows(2) {
        assert!((w[1] - w[0] - 1820.0).abs() < 1.0, "{xs:?}");
    }
    assert!(v["chains"].as_array().is_some_and(|c| !c.is_empty()));
    // 候補は文書に入れない (Agent が下図と見比べて書く)
    let text = std::fs::read_to_string(case.path().join("GFP/plan.gfp")).unwrap();
    assert_eq!(text.matches("grid {").count(), 1, "{text}");
}

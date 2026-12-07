//! 建物の俯瞰（アクソメ、spec 16 REQ-PLAN-012）。壁を開口で切った箱と部屋の床を、斜め上から平行投影で描く。

use base64::Engine as _;
use cad_plan::axo::{Camera, ScreenTri, ViewFrom, floors_up_to, rasterize, render_axo, wall_boxes};
use cad_plan::mcp::{PlanMcp, RenderInput, WriteInput};
use cad_plan::parse;
use resvg::tiny_skia;
use rmcp::handler::server::wrapper::Parameters;

const SAMPLE: &str = include_str!("fixtures/sample-house.gfp");

// 設計記録: 静止画と、GUIで見回すための形状を同じSVGで運ぶ。
fn orbit_data(svg: &str) -> serde_json::Value {
    let encoded = svg
        .split_once("<metadata id=\"gfp-orbit-scene\" data-encoding=\"base64\">")
        .expect("3D SVG に操作用の形状が入る")
        .1
        .split_once("</metadata>")
        .unwrap()
        .0;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn orbit_geometry_keeps_back_faces_openings_and_storey_heights() {
    let plan = parse(&two_storey()).unwrap();
    let se = orbit_data(&render_axo(&plan, "2F", ViewFrom::Se).unwrap());
    let nw = orbit_data(&render_axo(&plan, "2F", ViewFrom::Nw).unwrap());
    assert_eq!(se["version"], 1);
    assert_eq!(se["units"], "mm");
    assert_eq!(se["top"], "2F");
    assert_eq!(se["from"], "se");
    assert_eq!(nw["from"], "nw");
    assert_eq!(se["meshes"], nw["meshes"], "形状は初期の視点に依存しない");
    let meshes = se["meshes"].as_array().unwrap();
    for mesh in meshes.iter().filter(|m| m["kind"] == "wall") {
        assert_eq!(
            mesh["vertices"].as_array().unwrap().len(),
            36,
            "壁の箱は裏と底を含む6面"
        );
    }
    let upper = meshes
        .iter()
        .find(|m| m["kind"] == "floor" && m["name"] == "洋室")
        .unwrap();
    assert_eq!(upper["floor"], "2F");
    assert!(
        upper["vertices"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v[2] == 2902.0)
    );
    let bands: Vec<(f64, f64)> = meshes
        .iter()
        .filter(|m| m["name"] == "2S")
        .map(|m| {
            let zs: Vec<f64> = m["vertices"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v[2].as_f64().unwrap())
                .collect();
            (
                zs.iter().copied().fold(f64::INFINITY, f64::min),
                zs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            )
        })
        .collect();
    assert!(bands.contains(&(2900.0, 3800.0)), "窓の下の腰壁: {bands:?}");
    assert!(
        bands.contains(&(4900.0, 5500.0)),
        "窓の上の垂れ壁: {bands:?}"
    );
    assert_eq!(
        bands.len(),
        4,
        "窓の左右と上下の4片。開口を埋める箱は作らない"
    );

    let lower = orbit_data(&render_axo(&plan, "1F", ViewFrom::Se).unwrap());
    assert!(
        lower["meshes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["floor"] == "1F")
    );
}

/// sample-house に 2 階（X1–X3 × Y1–Y3、外壁 4 枚と窓 1 つ、部屋 1 つ）を足した文書
fn two_storey() -> String {
    SAMPLE.replace(
        "        dim from=\"X1/Y1\" to=\"X5/Y1\" offset=-1200\n    }\n",
        "        dim from=\"X1/Y1\" to=\"X5/Y1\" offset=-1200\n    }\n    floor \"2F\" level=2900 height=2600 {\n        wall \"2S\" from=\"X1/Y1\" to=\"X3/Y1\" kind=\"exterior\" thickness=150\n        wall \"2E\" from=\"X3/Y1\" to=\"X3/Y3\" kind=\"exterior\" thickness=150\n        wall \"2N\" from=\"X3/Y3\" to=\"X1/Y3\" kind=\"exterior\" thickness=150\n        wall \"2W\" from=\"X1/Y3\" to=\"X1/Y1\" kind=\"exterior\" thickness=150\n        window \"2W1\" wall=\"2S\" at=1820 width=1650 height=1100 sill=900\n        room \"洋室\" use=\"bedroom\" { corners \"X1/Y1\" \"X3/Y1\" \"X3/Y3\" \"X1/Y3\" }\n    }\n",
    )
}

#[test]
fn walls_are_cut_into_boxes_at_their_openings() {
    let plan = parse(SAMPLE).unwrap();
    let floor = &plan.building.floors[0];
    let boxes = wall_boxes(&plan, floor);
    // W1 (X3/Y1 → X3/Y3、厚 120) に引き戸 D1 (at=1365、幅 780、高 2000): 手前・垂れ壁・奥の 3 つ
    let w1: Vec<_> = boxes.iter().filter(|b| b.name == "W1").collect();
    assert_eq!(w1.len(), 3, "{w1:?}");
    let head: Vec<_> = w1.iter().filter(|b| b.z0 > 0.0).collect();
    assert_eq!(head.len(), 1, "垂れ壁は 1 つ");
    assert_eq!((head[0].z0, head[0].z1), (2000.0, 2900.0));
    assert!((head[0].length() - 780.0).abs() < 1e-6);
    // 壁の端が他の壁に当たるところは厚さの半分だけ伸ばして隅を埋める (60 + 4550 + 60)
    let total: f64 = w1
        .iter()
        .filter(|b| b.z0 == 0.0)
        .map(|b| b.length())
        .sum::<f64>()
        + 780.0;
    assert!((total - 4670.0).abs() < 1e-6, "{total}");
    // 窓 AW1 (腰 0、高 2000) は腰壁なし・垂れ壁だけ
    let ew_s: Vec<_> = boxes.iter().filter(|b| b.name == "EW-S").collect();
    assert_eq!(ew_s.len(), 3, "{ew_s:?}");
    assert!(
        ew_s.iter()
            .all(|b| b.z0 == 0.0 || (b.z0, b.z1) == (2000.0, 2900.0))
    );
}

#[test]
fn windows_with_a_sill_keep_the_wall_below() {
    let plan = parse(&two_storey()).unwrap();
    let floor = plan
        .building
        .floors
        .iter()
        .find(|f| f.name == "2F")
        .unwrap();
    let boxes: Vec<_> = wall_boxes(&plan, floor)
        .into_iter()
        .filter(|b| b.name == "2S")
        .collect();
    // 2 階の床 2900 から: 腰壁 2900–3800、垂れ壁 4900–5500
    assert!(
        boxes.iter().any(|b| (b.z0, b.z1) == (2900.0, 3800.0)),
        "{boxes:?}"
    );
    assert!(
        boxes.iter().any(|b| (b.z0, b.z1) == (4900.0, 5500.0)),
        "{boxes:?}"
    );
}

#[test]
fn upper_floors_stack_on_the_lower_ones() {
    let plan = parse(&two_storey()).unwrap();
    let names = |top: &str| -> Vec<String> {
        floors_up_to(&plan, top)
            .unwrap()
            .iter()
            .map(|f| f.name.clone())
            .collect()
    };
    assert_eq!(names("1F"), ["1F"]);
    assert_eq!(names("2F"), ["1F", "2F"]);
    let err = floors_up_to(&plan, "3F").expect_err("無い階");
    assert!(err.to_string().contains("3F"));
}

#[test]
fn the_camera_from_the_south_east_sees_that_corner_nearest_and_lowest() {
    let se = (7280.0, 0.0, 0.0);
    let nw = (0.0, 7280.0, 0.0);
    let cam = Camera::new(ViewFrom::Se);
    let (a, b) = (cam.project(se), cam.project(nw));
    assert!(a.2 < b.2, "南東の隅が手前 (奥行きが小さい)");
    assert!(a.1 < b.1, "手前は画面の下");
    let cam = Camera::new(ViewFrom::Nw);
    assert!(cam.project(nw).2 < cam.project(se).2);
    assert_eq!(ViewFrom::parse("SW"), Some(ViewFrom::Sw));
    assert_eq!(ViewFrom::parse("北東"), Some(ViewFrom::Ne));
    assert_eq!(ViewFrom::parse("up"), None);
}

#[test]
fn the_nearer_surface_wins_whatever_the_drawing_order() {
    let near = ScreenTri {
        p: [(0.0, 0.0, 1.0), (20.0, 0.0, 1.0), (0.0, 20.0, 1.0)],
        color: [200, 0, 0],
        face: 1,
        normal: 1,
    };
    let far = ScreenTri {
        p: [(0.0, 0.0, 5.0), (20.0, 0.0, 5.0), (0.0, 20.0, 5.0)],
        color: [0, 0, 200],
        face: 2,
        normal: 2,
    };
    for order in [
        vec![near.clone(), far.clone()],
        vec![far.clone(), near.clone()],
    ] {
        let frame = rasterize(&order, 20, 20);
        assert_eq!(frame.color_at(3, 3), [200, 0, 0]);
        assert_eq!(frame.color_at(19, 19), [255, 255, 255], "覆われない所は白");
    }
}

fn axo_png(svg: &str) -> Vec<u8> {
    let tag = svg.find("data-kind=\"axo\"").expect("立体の画像");
    let start = svg[tag..].find("base64,").unwrap() + tag + "base64,".len();
    let end = svg[start..].find('"').unwrap() + start;
    base64::engine::general_purpose::STANDARD
        .decode(&svg[start..end])
        .unwrap()
}

#[test]
fn the_axonometric_is_a_raster_inside_an_svg_with_a_title_and_room_names() {
    let plan = parse(&two_storey()).unwrap();
    let svg = render_axo(&plan, "2F", ViewFrom::Se).expect("描ける");
    assert!(svg.starts_with("<svg"), "{}", &svg[..80]);
    assert!(svg.contains("3D"), "題");
    assert!(svg.contains("2F まで"), "題に一番上の階");
    assert!(svg.contains("南東から"), "題に見る向き");
    assert!(svg.contains(">洋室<"), "一番上の階の部屋名");
    assert!(
        !svg.contains(">LDK<"),
        "下の階の部屋名は出さない (上の階の床に隠れる)"
    );
    let png = axo_png(&svg);
    let pixmap = tiny_skia::Pixmap::decode_png(&png).expect("png");
    assert!(pixmap.width() > 300 && pixmap.height() > 200);
    let px = |x: u32, y: u32| pixmap.pixel(x, y).unwrap();
    let corner = px(1, 1);
    assert_eq!(
        (corner.red(), corner.green(), corner.blue()),
        (255, 255, 255),
        "背景は白"
    );
    let dark = pixmap
        .pixels()
        .iter()
        .filter(|p| p.red() < 120 && p.green() < 120 && p.blue() < 120)
        .count();
    assert!(dark > 500, "輪郭線がある ({dark})");
    let tinted = pixmap
        .pixels()
        .iter()
        .filter(|p| p.red() < 250 && p.red() > 150)
        .count();
    assert!(tinted > 5000, "壁と床の面がある ({tinted})");
}

#[test]
fn unknown_floor_is_an_error() {
    let plan = parse(SAMPLE).unwrap();
    let err = render_axo(&plan, "9F", ViewFrom::Se).expect_err("無い階");
    assert!(err.to_string().contains("9F"));
}

#[tokio::test]
async fn plan_render_with_view_axo_writes_the_3d_sheet() {
    let case = tempfile::tempdir().unwrap();
    let m = PlanMcp::new(case.path().to_path_buf());
    m.plan_write(Parameters(WriteInput {
        path: None,
        kdl: two_storey(),
    }))
    .await;
    let r = m
        .plan_render(Parameters(RenderInput {
            path: None,
            floor: "2F".into(),
            format: None,
            view: Some("axo".into()),
            from: Some("nw".into()),
        }))
        .await;
    assert!(r.is_success(), "{r}");
    let v: serde_json::Value = serde_json::from_str(&r.to_string()).unwrap();
    assert_eq!(v["view"], "axo");
    assert_eq!(
        v["svg_path"], "GFP/plan-3D.svg",
        "図面パネルに 3D のタブとして出る"
    );
    assert_eq!(v["png_path"], "GFP/plan-3D.png");
    assert!(case.path().join("GFP/plan-3D.png").is_file());
    let svg = std::fs::read_to_string(case.path().join("GFP/plan-3D.svg")).unwrap();
    assert!(svg.contains("北西から"));
    let r = m
        .plan_render(Parameters(RenderInput {
            path: None,
            floor: "2F".into(),
            format: None,
            view: Some("perspective".into()),
            from: None,
        }))
        .await;
    assert!(!r.is_success());
    assert!(r.to_string().contains("axo"), "{r}");
}

#[test]
fn rooms_hidden_behind_walls_get_no_name() {
    // 南西から 1F だけ: 西の外壁の陰に入る部屋もある。見えている部屋だけ名前が出る
    let plan = parse(SAMPLE).unwrap();
    let all = render_axo(&plan, "1F", ViewFrom::Sw).unwrap();
    let labels = all.matches("data-kind=\"room-label\"").count();
    assert!(labels >= 1, "見える部屋には名前");
    // 壁を高さ 50 m にすると、どの部屋の床も壁の陰に入る
    let tall = SAMPLE.replace("height=2900", "height=50000");
    let svg = render_axo(&parse(&tall).unwrap(), "1F", ViewFrom::Sw).unwrap();
    assert!(
        svg.matches("data-kind=\"room-label\"").count() < labels,
        "隠れた部屋の名前は出さない"
    );
}

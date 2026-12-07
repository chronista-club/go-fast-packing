//! 平面図の描画 (spec 16)。Agent が「見る」ための SVG と、vision 用の png。

use cad_plan::parse;
use cad_plan::svg::{render_floor, render_png};

const SAMPLE: &str = include_str!("fixtures/sample-house.gfp");

/// `data-name="…"` を持つ要素の `points` 属性を取り出す
fn points_of(svg: &str, name: &str) -> Vec<(f64, f64)> {
    let needle = format!("data-name=\"{name}\"");
    let start = svg.find(&needle).unwrap_or_else(|| panic!("{name} が無い"));
    let tag_end = svg[start..]
        .find("/>")
        .map(|i| start + i)
        .expect("要素の終わり");
    let tag = &svg[start..tag_end];
    let p = tag.find("points=\"").expect("points 属性") + "points=\"".len();
    let q = tag[p..].find('"').unwrap() + p;
    tag[p..q]
        .split_whitespace()
        .map(|pair| {
            let (x, y) = pair.split_once(',').unwrap();
            (x.parse().unwrap(), y.parse().unwrap())
        })
        .collect()
}

#[test]
fn renders_walls_openings_rooms_grid_and_dims() {
    let plan = parse(SAMPLE).unwrap();
    let svg = render_floor(&plan, "1F").expect("1F を描ける");
    assert!(svg.starts_with("<svg") || svg.starts_with("<?xml"));
    assert!(svg.contains("viewBox="));
    assert_eq!(svg.matches("data-kind=\"wall\"").count(), 6);
    assert_eq!(svg.matches("data-kind=\"door\"").count(), 1);
    assert_eq!(svg.matches("data-kind=\"window\"").count(), 1);
    assert_eq!(svg.matches("data-kind=\"room\"").count(), 3);
    // 部屋名と面積
    assert!(svg.contains(">LDK<"), "部屋名");
    assert!(svg.contains("16.56"), "面積 (㎡)");
    // 通り芯のバブルとスパン寸法、任意寸法
    for g in ["X1", "X3", "X5", "Y1", "Y4"] {
        assert!(svg.contains(&format!(">{g}<")), "通り芯 {g}");
    }
    assert!(svg.contains(">1820<"), "スパン寸法");
    assert!(svg.contains(">7280<"), "任意寸法 X1→X5");
}

#[test]
fn north_is_up() {
    let plan = parse(SAMPLE).unwrap();
    let svg = render_floor(&plan, "1F").unwrap();
    let mean_y = |name: &str| {
        let pts = points_of(&svg, name);
        pts.iter().map(|p| p.1).sum::<f64>() / pts.len() as f64
    };
    // SVG は y が下向き。南 (y=0) の壁が北 (y=7280) の壁より下に描かれる
    assert!(mean_y("EW-S") > mean_y("EW-N"));
}

#[test]
fn unknown_floor_is_an_error() {
    let plan = parse(SAMPLE).unwrap();
    let err = render_floor(&plan, "2F").expect_err("無い階");
    assert!(err.to_string().contains("2F"));
}

#[test]
fn png_has_the_png_signature() {
    let plan = parse(SAMPLE).unwrap();
    let svg = render_floor(&plan, "1F").unwrap();
    let png = render_png(&svg).expect("png に描ける");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert!(png.len() > 1000);
}

#[test]
fn narrow_room_labels_shrink_to_fit() {
    // 幅 910 の納戸: 面積ラベルが壁にかからないよう文字を縮める。広い部屋は既定のまま
    let text = SAMPLE.replace(
        r#"        room "LDK"   use="living"   { corners "X1/Y1" "X3/Y1" "X3/Y3" "X1/Y3" }"#,
        r#"        point "P1" x=910 y=0
        point "P2" x=910 y=4550
        room "納戸" use="storage" { corners "X1/Y1" "P1" "P2" "X1/Y3" }
        room "LDK"   use="living"   { corners "P1" "X3/Y1" "X3/Y3" "P2" }"#,
    );
    let plan = parse(&text).unwrap();
    let svg = render_floor(&plan, "1F").unwrap();
    let font_of = |label: &str| -> f64 {
        let i = svg
            .find(&format!(">{label}<"))
            .unwrap_or_else(|| panic!("{label} が無い"));
        let tag = &svg[svg[..i].rfind("<text").unwrap()..i];
        let p = tag.find("font-size=\"").unwrap() + "font-size=\"".len();
        tag[p..tag[p..].find('"').unwrap() + p].parse().unwrap()
    };
    assert!(font_of("納戸") <= 340.0, "名前は収まるなら既定のまま");
    assert!(font_of("4.14 ㎡") < 200.0, "面積は 910 幅に収まる大きさ");
    assert_eq!(font_of("LDK"), 340.0, "広い部屋は既定");
    assert_eq!(font_of("12.42 ㎡"), 240.0);
}

#[test]
fn sliding_doors_are_drawn_as_panels_not_an_arc() {
    // D1 は kind="sliding": 弧ではなく、ずらした 2 枚の板で描く
    let plan = parse(SAMPLE).unwrap();
    let svg = render_floor(&plan, "1F").unwrap();
    assert!(
        svg.contains(r#"data-kind="door" data-name="D1" data-opening="sliding""#),
        "{svg}"
    );
    assert_eq!(svg.matches("<path d=\"M").count(), 0, "引き戸に弧は無い");
    let swing = SAMPLE.replace(
        r#"door   "D1"  wall="W1"   at=1365 width=780  height=2000 kind="sliding""#,
        r#"door   "D1"  wall="W1"   at=1365 width=780  height=2000 kind="swing""#,
    );
    let svg = render_floor(&parse(&swing).unwrap(), "1F").unwrap();
    assert!(
        svg.contains(r#"data-kind="door" data-name="D1" data-opening="swing""#),
        "{svg}"
    );
    assert_eq!(svg.matches("<path d=\"M").count(), 1, "開き戸は弧");
}

#[test]
fn the_title_counts_only_floor_area_rooms() {
    let text = SAMPLE.replace(
        r#"        point "P1" x=4550 y=2730
"#,
        r#"        point "P1" x=4550 y=2730
        point "B1" x=0 y=-1200
        point "B2" x=3640 y=-1200
        room "バルコニー" use="balcony" { corners "B1" "B2" "X3/Y1" "X1/Y1" }
"#,
    );
    let svg = render_floor(&parse(&text).unwrap(), "1F").unwrap();
    assert!(
        svg.contains("部屋合計 53.00 ㎡"),
        "バルコニー 4.37 ㎡ は足さない"
    );
    assert!(svg.contains(">バルコニー<"), "部屋としては描く");
}

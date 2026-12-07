//! cad-core への一方向の橋。既存の派生 (dxf / glb) をそのまま使えることを確かめる。

use cad_plan::bridge::{export_dxf, export_glb, to_building};
use cad_plan::parse;

const SAMPLE: &str = include_str!("fixtures/sample-house.gfp");

#[test]
fn maps_walls_openings_rooms_and_grid() {
    let plan = parse(SAMPLE).unwrap();
    let b = to_building(&plan);
    assert_eq!(b.name, "青葉邸");
    assert_eq!(b.grid.x_axes.len(), 5);
    assert_eq!(b.grid.y_axes.len(), 4);
    let f = b.find_floor("1F").expect("1F");
    assert_eq!(f.walls.len(), 6);
    assert_eq!(f.openings.len(), 2);
    assert_eq!(f.spaces.len(), 3);
    // 開口は壁の id に結び付く (cad-core の派生が壁を引けるように)
    for o in &f.openings {
        assert!(
            f.walls.iter().any(|w| w.id == o.wall_id),
            "開口 {} の壁",
            o.symbol
        );
    }
    let w1 = f.walls.iter().find(|w| w.symbol == "W1").unwrap();
    assert!((w1.length() - 4550.0).abs() < 1e-6);
    assert!((w1.thickness - 120.0).abs() < 1e-6);
    // 部屋は芯面積のまま
    let ldk = f.spaces.iter().find(|s| s.name == "LDK").unwrap();
    assert!((ldk.area() - 16.562).abs() < 1e-6);
    // 床面積の求積領域は外壁の輪から
    assert!((f.floor_area_from_zones() - 52.9984).abs() < 1e-6);
}

#[test]
fn dxf_and_glb_come_out_of_the_existing_derivations() {
    let plan = parse(SAMPLE).unwrap();
    let dxf = export_dxf(&plan, "jwcad").expect("dxf");
    let text = String::from_utf8_lossy(&dxf);
    assert!(text.contains("GFP_WALL_EXT"), "外壁レイヤ");
    assert!(text.contains("GFP_OPENING"), "開口");
    let glb = export_glb(&plan).expect("glb");
    assert_eq!(&glb[..4], b"glTF");
}

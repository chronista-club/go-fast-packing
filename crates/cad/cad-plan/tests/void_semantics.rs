//! plan 経路の吹抜を再現する（wire 01a1aba2-9261-77ba-b39f-4e57ba2fbf28）。
//! C2 の design-spec/program 経路とは分け、親床の穴切抜きや外壁輪の控除は扱わない。

use base64::Engine as _;
use cad_core::SpaceUseType;
use cad_plan::axo::{ViewFrom, render_axo};
use cad_plan::bridge::{export_dxf, export_glb, to_building};
use cad_plan::{Plan, check, parse};
use resvg::tiny_skia;

const FIXTURE: &str = include_str!("fixtures/room-use.gfp");
const VOIDS: [&str; 3] = ["void", "吹抜", "吹き抜け"];
const FLOORS: [&str; 5] = ["unclassified", "balcony", "porch", "バルコニー", "ポーチ"];

fn room(use_: &str) -> Plan {
    let plan = parse(&FIXTURE.replace("use=\"void\"", &format!("use=\"{use_}\""))).unwrap();
    let report = check(&plan);
    assert!(report.errors.is_empty(), "{use_}: {:?}", report.errors);
    // 壁の無い輪郭の注意は許す。外壁輪による床面積をこの試験の判定に使わない。
    assert_eq!(report.floors[0].rooms[0].area_m2, 6.0);
    plan
}

fn glb_mesh_names(plan: &Plan) -> Vec<String> {
    let bytes = export_glb(plan).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(&bytes[16..20], b"JSON");
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + len]).unwrap();
    json["meshes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap().to_owned())
        .collect()
}

fn orbit_floor_names(svg: &str) -> Vec<String> {
    orbit_mesh_names(svg, "floor")
}

fn orbit_mesh_names(svg: &str, kind: &str) -> Vec<String> {
    let encoded = svg
        .split_once("<metadata id=\"gfp-orbit-scene\" data-encoding=\"base64\">")
        .unwrap()
        .1
        .split_once("</metadata>")
        .unwrap()
        .0;
    let json: serde_json::Value = serde_json::from_slice(
        &base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap(),
    )
    .unwrap();
    json["meshes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["kind"] == kind)
        .map(|m| m["name"].as_str().unwrap().to_owned())
        .collect()
}

fn room_labels(svg: &str) -> Vec<&str> {
    svg.split("<text data-kind=\"room-label\"")
        .skip(1)
        .map(|s| {
            s.split_once('>')
                .unwrap()
                .1
                .split_once("</text>")
                .unwrap()
                .0
        })
        .collect()
}

fn mixed_rooms() -> Plan {
    let plan = parse(include_str!("fixtures/mixed-room-use.gfp")).unwrap();
    assert!(check(&plan).errors.is_empty());
    plan
}

#[test]
fn void_names_are_absent_from_static_room_labels() {
    for use_ in VOIDS {
        let svg = render_axo(&room(use_), "1F", ViewFrom::Se).unwrap();
        assert!(room_labels(&svg).is_empty(), "{use_}");
    }
}

#[test]
fn mixed_orbit_keeps_the_following_room_and_wall() {
    let plan = mixed_rooms();
    let svg = render_axo(&plan, "1F", ViewFrom::Se).unwrap();
    assert_eq!(orbit_floor_names(&svg), ["Living"]);
    let walls = orbit_mesh_names(&svg, "wall");
    assert_eq!(walls.len(), 1);
    let mut all_floors = plan;
    all_floors.building.floors[0].rooms[0].use_ = Some("living".into());
    let all_svg = render_axo(&all_floors, "1F", ViewFrom::Se).unwrap();
    assert_eq!(orbit_floor_names(&all_svg), ["Void", "Living"]);
    assert_eq!(walls, orbit_mesh_names(&all_svg, "wall"));
}

#[test]
fn mixed_static_keeps_normal_room_label_and_only_its_floor_pixels() {
    let plan = mixed_rooms();
    let svg = render_axo(&plan, "1F", ViewFrom::Se).unwrap();
    assert_eq!(room_labels(&svg), ["Living"]);
    let mut all_floors = plan.clone();
    all_floors.building.floors[0].rooms[0].use_ = Some("living".into());
    let all_svg = render_axo(&all_floors, "1F", ViewFrom::Se).unwrap();
    assert_eq!(room_labels(&all_svg), ["Void", "Living"]);
    let mut empty = plan;
    empty.building.floors[0].rooms.clear();
    empty.building.floors[0].walls.clear();
    let empty_svg = render_axo(&empty, "1F", ViewFrom::Se).unwrap();
    let pixels = painted_pixels(&svg);
    assert!(pixels > painted_pixels(&empty_svg));
    assert!(pixels < painted_pixels(&all_svg));
}

// 文字・題はSVG側なので含まない。壁も無いfixtureでは着色画素は床そのもの。
fn painted_pixels(svg: &str) -> usize {
    let encoded = svg
        .split_once("data:image/png;base64,")
        .unwrap()
        .1
        .split_once('"')
        .unwrap()
        .0;
    let png = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    tiny_skia::Pixmap::decode_png(&png)
        .unwrap()
        .pixels()
        .iter()
        .filter(|p| p.red() != 255 || p.green() != 255 || p.blue() != 255)
        .count()
}

#[test]
fn plan_report_excludes_void_but_keeps_its_outline() {
    for use_ in VOIDS {
        let report = check(&room(use_));
        assert!(!report.floors[0].rooms[0].floor_area, "{use_}");
        assert_eq!(report.floors[0].rooms_area_m2, 0.0, "{use_}");
    }
}

#[test]
fn bridge_preserves_void_use_in_all_three_spellings() {
    let actual = VOIDS.map(|u| {
        (
            u,
            to_building(&room(u)).floors[0].spaces[0].use_type.as_str(),
        )
    });
    assert_eq!(actual, VOIDS.map(|u| (u, "void")));
}

#[test]
fn bridge_void_has_zero_floor_area_without_losing_its_outline() {
    let actual = VOIDS.map(|u| {
        let b = to_building(&room(u));
        let space = &b.floors[0].spaces[0];
        (
            u,
            space.area(),
            space.floor_area(),
            b.floors[0].total_space_area(),
        )
    });
    assert_eq!(actual, VOIDS.map(|u| (u, 6.0, 0.0, 0.0)));
}

#[test]
fn exported_glb_does_not_create_a_void_floor() {
    let actual = VOIDS.map(|u| (u, glb_mesh_names(&room(u))));
    assert_eq!(actual, VOIDS.map(|u| (u, Vec::<String>::new())));
}

#[test]
fn exported_dxf_labels_void_instead_of_room_floor_quantity() {
    let actual: Vec<_> = VOIDS
        .iter()
        .flat_map(|u| {
            ["autocad", "jwcad"].map(|encoding| {
                let bytes = export_dxf(&room(u), encoding).unwrap();
                let text = String::from_utf8_lossy(&bytes);
                (*u, encoding, text.contains("VOID"), text.contains("6.0sqm"))
            })
        })
        .collect();
    assert!(
        actual.iter().all(|(_, _, void, area)| *void && !area),
        "(用途, encoding, VOID表示, 6.0sqm表示): {actual:?}"
    );
}

#[test]
fn orbit_geometry_does_not_create_a_void_floor() {
    let actual = VOIDS.map(|u| {
        let svg = render_axo(&room(u), "1F", ViewFrom::Se).unwrap();
        (u, orbit_floor_names(&svg))
    });
    assert_eq!(actual, VOIDS.map(|u| (u, Vec::<String>::new())));
}

#[test]
fn axo_static_image_does_not_paint_a_void_floor() {
    let actual = VOIDS.map(|u| {
        let svg = render_axo(&room(u), "1F", ViewFrom::Se).unwrap();
        (u, painted_pixels(&svg))
    });
    assert_eq!(actual, VOIDS.map(|u| (u, 0)));
}

#[test]
fn unknown_balcony_and_porch_keep_physical_floors() {
    for use_ in FLOORS {
        let plan = room(use_);
        let report = check(&plan);
        assert_eq!(report.floors[0].rooms[0].floor_area, use_ == "unclassified");
        let b = to_building(&plan);
        let space = &b.floors[0].spaces[0];
        assert!(!matches!(space.use_type, SpaceUseType::Void), "{use_}");
        if use_ == "unclassified" {
            assert!(matches!(space.use_type, SpaceUseType::Unknown));
        }
        assert_eq!(space.area(), 6.0, "{use_}");
        // cad-coreでの現行室集計。planのΣ部屋への不算入と床実体の有無は別の判定。
        assert_eq!(space.floor_area(), 6.0, "{use_}");
        assert_eq!(glb_mesh_names(&plan), ["Space_Patch"], "{use_}");
        for encoding in ["autocad", "jwcad"] {
            let bytes = export_dxf(&plan, encoding).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("VOID"), "{use_}/{encoding}");
            assert!(text.contains("6.0sqm"), "{use_}/{encoding}");
        }
        let svg = render_axo(&plan, "1F", ViewFrom::Se).unwrap();
        assert_eq!(orbit_floor_names(&svg), ["Patch"], "{use_}");
        assert!(painted_pixels(&svg) > 0, "{use_}");
    }
}

#[test]
fn an_empty_plan_has_no_floor_in_glb_or_either_axo_representation() {
    let mut plan = room("void");
    plan.building.floors[0].rooms.clear();
    assert!(glb_mesh_names(&plan).is_empty());
    let svg = render_axo(&plan, "1F", ViewFrom::Se).unwrap();
    assert!(orbit_floor_names(&svg).is_empty());
    assert_eq!(painted_pixels(&svg), 0);
}

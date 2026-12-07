//! spec 16 REQ-PLAN-012: 文書から選択用の3D形状を返す。
use base64::Engine as _;
use cad_plan::axo::{ViewFrom, render_axo, wall_boxes};
use cad_plan::{Plan, parse};
use serde_json::{Value, json};

const SAMPLE: &str = include_str!("fixtures/sample-house.gfp");

fn metadata(svg: &str) -> Value {
    let data = svg
        .split_once("<metadata id=\"gfp-orbit-scene\" data-encoding=\"base64\">")
        .unwrap()
        .1
        .split_once("</metadata>")
        .unwrap()
        .0;
    serde_json::from_slice(
        &base64::engine::general_purpose::STANDARD
            .decode(data)
            .unwrap(),
    )
    .unwrap()
}

fn scene_data(plan: &Plan, top: &str) -> Value {
    metadata(&render_axo(plan, top, ViewFrom::Se).unwrap())
}

fn vertices(value: &Value) -> Vec<[f64; 3]> {
    serde_json::from_value(value["vertices"].clone()).expect("有限な3D座標")
}

fn bounds(v: &[[f64; 3]]) -> ([f64; 3], [f64; 3]) {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for p in v {
        for i in 0..3 {
            assert!(p[i].is_finite());
            low[i] = low[i].min(p[i]);
            high[i] = high[i].max(p[i]);
        }
    }
    (low, high)
}

fn opening<'a>(scene: &'a Value, name: &str) -> &'a Value {
    scene["openings"]
        .as_array()
        .expect("開口を返す")
        .iter()
        .find(|o| o["name"] == name)
        .unwrap()
}

#[test]
fn metadata_adds_floors_and_preserves_every_legacy_value() {
    let plan = parse(SAMPLE).unwrap();
    let scene = scene_data(&plan, "1F");
    // ad1b62eのrender_axoで採取。公開API追加前の全メッシュと既存キーを固定する。
    let legacy: Value =
        serde_json::from_str(include_str!("fixtures/sample-orbit-v1.json")).unwrap();
    for (key, value) in legacy.as_object().unwrap() {
        assert_eq!(&scene[key], value, "既存キー {key} を維持");
    }
    assert_eq!(
        scene["floors"],
        json!([{"name":"1F", "level":0.0,"height":2900.0}])
    );
}

#[test]
fn sample_door_and_window_boxes_have_real_width_thickness_and_height() {
    let scene = scene_data(&parse(SAMPLE).unwrap(), "1F");
    assert_eq!(scene["openings"].as_array().unwrap().len(), 2);
    let door = opening(&scene, "D1");
    assert_eq!(door["floor"], "1F");
    assert_eq!(door["wall"], "W1");
    assert_eq!(door["kind"], "door");
    let v = vertices(door);
    assert_eq!(v.len(), 36);
    assert_eq!(bounds(&v), ([3580.0, 975.0, 0.0], [3700.0, 1755.0, 2000.0]));
    assert_eq!(
        &v[..6],
        &[
            [3700.0, 975.0, 2000.0],
            [3700.0, 1755.0, 2000.0],
            [3580.0, 1755.0, 2000.0],
            [3700.0, 975.0, 2000.0],
            [3580.0, 1755.0, 2000.0],
            [3580.0, 975.0, 2000.0]
        ]
    );
    let window = opening(&scene, "AW1");
    assert_eq!(window["wall"], "EW-S");
    assert_eq!(window["kind"], "window");
    assert_eq!(vertices(window).len(), 36);
    assert_eq!(
        bounds(&vertices(window)),
        ([995.0, -75.0, 0.0], [2645.0, 75.0, 2000.0])
    );
}

#[test]
fn diagonal_upper_wall_openings_include_sill_and_floor_level() {
    let plan = parse(
        r#"gfp version=1
building "斜め" {
 floor "2F" level=3000 height=2600 {
  point "A" x=0 y=0
  point "B" x=3000 y=4000
  wall "W" from="A" to="B" kind="partition" thickness=200
  door "D" wall="W" at=1250 width=500 height=2100
  window "O" wall="W" at=3500 width=1000 height=1200 sill=900
  door "missing" wall="unknown" at=1000 width=500 height=2000
  wall "broken" from="A" to="unknown" kind="partition" thickness=100
  window "unresolved" wall="broken" at=1000 width=500 height=1000
 }
}"#,
    )
    .unwrap();
    let scene = scene_data(&plan, "2F");
    assert_eq!(scene["openings"].as_array().unwrap().len(), 2);
    let d = vertices(opening(&scene, "D"));
    assert_eq!(d.len(), 36);
    assert_eq!(
        &d[..3],
        &[
            [680.0, 740.0, 5100.0],
            [980.0, 1140.0, 5100.0],
            [820.0, 1260.0, 5100.0]
        ]
    );
    assert_eq!(
        bounds(&d),
        ([520.0, 740.0, 3000.0], [980.0, 1260.0, 5100.0])
    );
    let w = vertices(opening(&scene, "O"));
    assert_eq!(w.len(), 36);
    assert_eq!(
        &w[..3],
        &[
            [1880.0, 2340.0, 5100.0],
            [2480.0, 3140.0, 5100.0],
            [2320.0, 3260.0, 5100.0]
        ]
    );
    assert_eq!(
        bounds(&w),
        ([1720.0, 2340.0, 3900.0], [2480.0, 3260.0, 5100.0])
    );
}

#[test]
fn hit_boxes_cover_only_the_gaps_actually_cut_from_the_wall() {
    let plan = parse(
        r#"gfp version=1
building "切欠き" {
 floor "1F" level=0 height=2600 {
  point "A" x=0 y=0
  point "B" x=1000 y=0
  wall "W" from="A" to="B" kind="partition" thickness=100 height=2000
  door "edge" wall="W" at=0 width=400 height=2000
  window "overlap" wall="W" at=300 width=400 height=1000 sill=1500
  window "low" wall="W" at=900 width=400 height=300 sill=-100
  door "zero" wall="W" at=600 width=100 height=0
  door "outside" wall="W" at=2000 width=100 height=2000
 }
}"#,
    )
    .unwrap();
    let scene = scene_data(&plan, "1F");
    let openings = scene["openings"].as_array().unwrap();
    assert_eq!(openings.len(), 3);
    assert_eq!(
        bounds(&vertices(opening(&scene, "edge"))),
        ([0.0, -50.0, 0.0], [200.0, 50.0, 2000.0])
    );
    assert_eq!(
        bounds(&vertices(opening(&scene, "overlap"))),
        ([200.0, -50.0, 1500.0], [500.0, 50.0, 2000.0])
    );
    assert_eq!(
        bounds(&vertices(opening(&scene, "low"))),
        ([700.0, -50.0, 0.0], [1000.0, 50.0, 200.0])
    );
    let boxes = wall_boxes(&plan, &plan.building.floors[0]);
    let mut volume = 0.0;
    for o in openings {
        let (lo, hi) = bounds(&vertices(o));
        volume += (hi[0] - lo[0]) * (hi[1] - lo[1]) * (hi[2] - lo[2]);
        for b in &boxes {
            let bx0 = b.foot.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            let bx1 = b.foot.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
            assert!(
                hi[0] <= bx0 || lo[0] >= bx1 || hi[2] <= b.z0 || lo[2] >= b.z1,
                "開口が壁に重なる: {o} {b:?}"
            );
        }
    }
    volume += boxes
        .iter()
        .map(|b| b.length() * 100.0 * (b.z1 - b.z0))
        .sum::<f64>();
    assert_eq!(
        volume,
        1000.0 * 100.0 * 2000.0,
        "壁と穴で元の箱をちょうど埋める"
    );
}

#[test]
fn public_scene_equals_svg_metadata_for_each_initial_view() {
    let plan = parse(SAMPLE).unwrap();
    for from in [ViewFrom::Se, ViewFrom::Sw, ViewFrom::Ne, ViewFrom::Nw] {
        let scene = cad_plan::axo::orbit_scene(&plan, Some("1F"), from).unwrap();
        assert_eq!(
            serde_json::to_value(scene).unwrap(),
            metadata(&render_axo(&plan, "1F", from).unwrap())
        );
    }
}

#[test]
fn floors_are_sorted_and_none_selects_the_highest_level() {
    let mut plan = parse(SAMPLE).unwrap();
    let mut upper = plan.building.floors[0].clone();
    upper.name = "2F".into();
    upper.level.0 = 2900.0;
    upper.height.0 = 2600.0;
    plan.building.floors.insert(0, upper);
    let all = cad_plan::axo::orbit_scene(&plan, None, ViewFrom::Nw).unwrap();
    assert_eq!(all.top, "2F");
    assert_eq!(all.from, "nw");
    assert_eq!(
        serde_json::to_value(&all.floors).unwrap(),
        json!([
            {"name":"1F","level":0.0,"height":2900.0},
            {"name":"2F","level":2900.0,"height":2600.0}
        ])
    );
    let lower = cad_plan::axo::orbit_scene(&plan, Some("1F"), ViewFrom::Se).unwrap();
    assert_eq!(lower.floors.len(), 1);
    assert!(lower.meshes.iter().all(|m| m.floor == "1F"));
    assert!(lower.openings.iter().all(|o| o.floor == "1F"));
    let upper_door = all
        .openings
        .iter()
        .find(|o| o.floor == "2F" && o.name == "D1")
        .unwrap();
    assert_eq!(bounds(&upper_door.vertices).0[2], 2900.0);
    assert_eq!(bounds(&upper_door.vertices).1[2], 4900.0);
    assert!(cad_plan::axo::orbit_scene(&plan, Some("missing"), ViewFrom::Se).is_err());
    plan.building.floors.clear();
    assert!(matches!(
        cad_plan::axo::orbit_scene(&plan, None, ViewFrom::Se),
        Err(cad_plan::svg::RenderError::NoSuchFloor(_))
    ));
}

#[test]
fn public_scene_keeps_void_and_unresolved_meshes_absent() {
    let mut plan = parse(include_str!("fixtures/mixed-room-use.gfp")).unwrap();
    let mut bad = plan.building.floors[0].rooms[1].clone();
    bad.name = "unresolved".into();
    bad.corners[0] = "missing".into();
    plan.building.floors[0].rooms.push(bad);
    let scene = cad_plan::axo::orbit_scene(&plan, None, ViewFrom::Se).unwrap();
    let names: Vec<_> = scene
        .meshes
        .iter()
        .filter(|m| m.kind == "floor")
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(names, ["Living"]);
    assert!(
        scene.meshes.iter().all(
            |m| m.vertices.len() % 3 == 0 && m.vertices.iter().flatten().all(|v| v.is_finite())
        )
    );
}

#[test]
fn non_finite_geometry_is_an_error_instead_of_json_null() {
    let base = parse(SAMPLE).unwrap();
    for case in 0..4 {
        let mut plan = base.clone();
        match case {
            0 => plan.building.floors[0].level.0 = f64::NAN,
            1 => plan.building.floors[0].height.0 = f64::INFINITY,
            2 => plan.building.floors[0].walls[0].thickness.0 = f64::INFINITY,
            _ => {
                plan.building.floors[0].level.0 = f64::MAX;
                plan.building.floors[0].height.0 = f64::MAX;
            }
        }
        assert!(
            cad_plan::axo::orbit_scene(&plan, None, ViewFrom::Se).is_err(),
            "case {case}"
        );
        assert!(
            render_axo(&plan, "1F", ViewFrom::Se).is_err(),
            "metadataも同じ境界: {case}"
        );
    }
}

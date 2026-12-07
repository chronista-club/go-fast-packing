//! 設計記録 / spec 40: 97169e5 の SVG をbyte単位で保つ。
#[path = "common/floor_cases.rs"]
mod floor_cases;

#[test]
fn nan_sketch_keeps_legacy_band_and_svg_bytes() {
    let plan = cad_plan::parse(include_str!("fixtures/sketch-nan.gfp")).unwrap();
    let expected = include_str!("fixtures/floor-svg/sketch-nan-0.svg");
    assert!(expected.contains("<polygon points=\"NaN,NaN"));
    assert_eq!(cad_plan::svg::render_floor(&plan, "1F").unwrap(), expected);
}

#[test]
fn every_fixture_floor_and_underlay_keeps_legacy_svg_bytes() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/floor-svg");
    for (case, plan, image) in floor_cases::cases() {
        for (i, floor) in plan.building.floors.iter().enumerate() {
            let actual =
                cad_plan::svg::render_floor_with(&plan, &floor.name, image.as_ref()).unwrap();
            let path = root.join(format!("{case}-{i}.svg"));
            let expected = std::fs::read_to_string(&path).unwrap();
            assert_eq!(actual, expected, "{case}: {}", floor.name);
        }
    }
}

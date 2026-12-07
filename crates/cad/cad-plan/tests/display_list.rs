//! 設計記録 / spec 40: 純粋な表示リスト、未丸めの配置、要素対応。
#[path = "common/floor_cases.rs"]
mod floor_cases;
use cad_plan::display_list::{self, Command, ElementKind, Shape, TextRun};
use serde_json::json;

#[test]
fn display_list_is_deterministic_serializable_and_writes_legacy_svg() {
    for (_, plan, image) in floor_cases::cases() {
        for floor in &plan.building.floors {
            let a = display_list::floor_display_list(&plan, &floor.name, image.as_ref()).unwrap();
            let b = display_list::floor_display_list(&plan, &floor.name, image.as_ref()).unwrap();
            assert_eq!(a, b);
            assert_eq!(
                serde_json::to_vec(&a).unwrap(),
                serde_json::to_vec(&b).unwrap()
            );
            assert_eq!(
                cad_plan::svg::render_display_list(&a).unwrap(),
                cad_plan::svg::render_floor_with(&plan, &floor.name, image.as_ref()).unwrap()
            );
        }
    }
}

#[test]
fn all_selection_elements_have_a_primary_display_item_with_the_same_shape() {
    for (_, plan, _) in floor_cases::cases() {
        for floor in &plan.building.floors {
            let list = display_list::floor_display_list(&plan, &floor.name, None).unwrap();
            // 表示リスト・幾何から期待値を作らず、文書の参照を解決して数と名前を確かめる。
            let points = cad_plan::check::points(&plan, floor);
            let walls: Vec<_> = floor
                .walls
                .iter()
                .filter(|w| points.resolve(&w.from).is_some() && points.resolve(&w.to).is_some())
                .collect();
            let wall_exists = |name: &str| walls.iter().any(|w| w.name == name);
            let grid = plan.building.grid.as_ref();
            let g = serde_json::to_value(list.geometry()).unwrap();
            let openings = g["openings"].as_array().unwrap();
            for (kind, mut expected_names, items) in [
                (
                    ElementKind::Point,
                    floor
                        .points
                        .iter()
                        .map(|p| p.name.as_str())
                        .collect::<Vec<_>>(),
                    g["points"].as_array().unwrap().iter().collect::<Vec<_>>(),
                ),
                (
                    ElementKind::GridX,
                    grid.into_iter()
                        .flat_map(|g| &g.x)
                        .map(|a| a.name.as_str())
                        .collect(),
                    g["grid"]["x"].as_array().unwrap().iter().collect(),
                ),
                (
                    ElementKind::GridY,
                    grid.into_iter()
                        .flat_map(|g| &g.y)
                        .map(|a| a.name.as_str())
                        .collect(),
                    g["grid"]["y"].as_array().unwrap().iter().collect(),
                ),
                (
                    ElementKind::Wall,
                    walls.iter().map(|w| w.name.as_str()).collect(),
                    g["walls"].as_array().unwrap().iter().collect(),
                ),
                (
                    ElementKind::Room,
                    floor
                        .rooms
                        .iter()
                        .filter(|r| r.corners.iter().all(|p| points.resolve(p).is_some()))
                        .map(|r| r.name.as_str())
                        .collect(),
                    g["rooms"].as_array().unwrap().iter().collect(),
                ),
                (
                    ElementKind::Door,
                    floor
                        .doors
                        .iter()
                        .filter(|d| wall_exists(&d.wall))
                        .map(|d| d.name.as_str())
                        .collect(),
                    openings.iter().filter(|o| o["kind"] == "door").collect(),
                ),
                (
                    ElementKind::Window,
                    floor
                        .windows
                        .iter()
                        .filter(|w| wall_exists(&w.wall))
                        .map(|w| w.name.as_str())
                        .collect(),
                    openings.iter().filter(|o| o["kind"] == "window").collect(),
                ),
            ] {
                expected_names.sort_unstable();
                let mut actual_names: Vec<_> = list
                    .elements
                    .iter()
                    .filter(|e| e.kind() == kind)
                    .map(|e| e.name.as_deref().unwrap())
                    .collect();
                actual_names.sort_unstable();
                assert_eq!(
                    actual_names, expected_names,
                    "{}: {kind:?} の表示項目",
                    floor.name
                );
                let mut geometry_names: Vec<_> = items
                    .iter()
                    .map(|item| item["name"].as_str().unwrap())
                    .collect();
                geometry_names.sort_unstable();
                assert_eq!(
                    geometry_names, expected_names,
                    "{}: {kind:?} の選択用幾何",
                    floor.name
                );
                for item in items {
                    let (index, element) = list
                        .elements
                        .iter()
                        .enumerate()
                        .find(|(_, e)| e.kind() == kind && json!(e.name) == item["name"])
                        .unwrap();
                    let Command::Draw(draw) = &list.commands[element.command] else {
                        panic!("primary item must draw or mark a point")
                    };
                    assert_eq!(draw.source, Some(index));
                    let rounded = |v: f64| format!("{v:.1}").parse::<f64>().unwrap();
                    match &draw.shape {
                        Shape::Point { at } => {
                            assert_eq!(json!(at.map(rounded)), json!([item["x"], item["y"]]))
                        }
                        Shape::Line { from, to } => {
                            assert_eq!(json!([from.map(rounded), to.map(rounded)]), item["line"])
                        }
                        Shape::Polygon { points } => assert_eq!(
                            json!(points.iter().map(|p| p.map(rounded)).collect::<Vec<_>>()),
                            item["polygon"]
                        ),
                        _ => panic!("unexpected primary shape"),
                    }
                }
            }
            for (i, e) in list.elements.iter().enumerate() {
                let Command::Draw(draw) = &list.commands[e.command] else {
                    panic!("element must have a shape")
                };
                assert_eq!(draw.source, Some(i));
            }
        }
    }
}

#[test]
fn fractional_coordinates_and_dimensions_are_not_rounded_in_the_display_list() {
    let plan = cad_plan::parse(include_str!("fixtures/display-details.gfp")).unwrap();
    let list = display_list::floor_display_list(&plan, "1F", None).unwrap();
    assert!((list.view_box[2] - 12600.555).abs() < 1e-9);
    let point = list
        .elements
        .iter()
        .find(|e| e.kind() == ElementKind::Point && e.name.as_deref() == Some("A&始"))
        .unwrap();
    let Command::Draw(draw) = &list.commands[point.command] else {
        panic!()
    };
    let Shape::Point { at } = draw.shape else {
        panic!()
    };
    assert!((at[0] - 4900.189).abs() < 1e-9);
    assert!((at[1] - 7218.654).abs() < 1e-9);
    assert_ne!(at[0], list.geometry().points[0].x);
    let upper = display_list::floor_display_list(&plan, "2F", None).unwrap();
    // 寸法 0.5 mm は数値のまま保持。整数の表記への丸めはSVG writerだけが行う。
    let dimensions: Vec<_> = upper
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::Draw(draw) => match &draw.shape {
                Shape::Text { runs, .. } => Some(runs),
                _ => None,
            },
            _ => None,
        })
        .flatten()
        .filter_map(|run| match run {
            TextRun::Dimension { mm } => Some(*mm),
            _ => None,
        })
        .collect();
    assert_eq!(dimensions.len(), 1);
    assert!(
        (dimensions[0] - 0.5).abs() < 1e-12,
        "未丸めの寸法: {dimensions:?}"
    );
    assert!(
        cad_plan::svg::render_display_list(&upper)
            .unwrap()
            .contains(">1</text>")
    );
}

#[test]
fn dimension_source_keeps_its_document_index_after_unresolved_items() {
    let plan = cad_plan::parse("gfp version=1\nbuilding \"test\" {\n floor \"1F\" level=0 height=2900 {\n point \"A\" x=0 y=0\n point \"B\" x=1000 y=0\n dim from=\"missing\" to=\"B\"\n dim from=\"A\" to=\"B\"\n }\n}").unwrap();
    let list = display_list::floor_display_list(&plan, "1F", None).unwrap();
    let source = list
        .elements
        .iter()
        .find(|e| e.kind() == ElementKind::Dimension)
        .unwrap();
    assert_eq!(serde_json::to_value(&source.data).unwrap()["index"], 1);
}

#[test]
fn physical_and_screen_widths_are_distinct_and_require_an_explicit_svg_scale_policy() {
    use display_list::{Length, Style};
    let plan = cad_plan::parse(include_str!("fixtures/sample-house.gfp")).unwrap();
    for (unit, key) in [
        (Length::PaperMm(0.25), "paper_mm"),
        (Length::ScreenPx(2.0), "screen_px"),
    ] {
        assert_eq!(serde_json::to_value(unit).unwrap()["unit"], key);
        let mut list = display_list::floor_display_list(&plan, "1F", None).unwrap();
        let draw = list
            .commands
            .iter_mut()
            .find_map(|c| match c {
                Command::Draw(d) if matches!(d.shape, Shape::Line { .. }) => Some(d),
                _ => None,
            })
            .unwrap();
        draw.style.push(Style::StrokeWidth(unit));
        assert_eq!(
            cad_plan::svg::render_display_list(&list),
            Err(cad_plan::svg::UnsupportedLengthUnit(unit))
        );
    }
}

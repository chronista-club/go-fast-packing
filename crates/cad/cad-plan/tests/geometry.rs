//! spec 16 REQ-PLAN-006: 選択用幾何は描画の viewBox と多角形をそのまま使う。
//! バブル: 設計記録 / 設計記録
//! 通り芯の編集位置・線分: 設計記録
//! 壁の芯: 設計記録

use cad_plan::geometry::floor_geometry;
use cad_plan::svg::{RenderError, render_floor};
use cad_plan::{Plan, parse};
use serde_json::{Value, json};

const SAMPLE: &str = include_str!("fixtures/sample-house.gfp");

fn attribute<'a>(tag: &'a str, name: &str) -> &'a str {
    let needle = format!("{name}=\"");
    tag.split_once(&needle)
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap()
}

fn escape(name: &str) -> String {
    name.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn assert_matches_svg(plan: &Plan, floor: &str) -> Value {
    let svg = render_floor(plan, floor).unwrap();
    let geometry = serde_json::to_value(floor_geometry(plan, floor).unwrap()).unwrap();
    let view_box: Vec<f64> = attribute(&svg, "viewBox")
        .split_whitespace()
        .map(|s| s.parse().unwrap())
        .collect();
    assert_eq!(geometry["view_box"], json!(view_box));
    for (field, kinds) in [
        ("walls", &["wall"][..]),
        ("openings", &["door", "window"][..]),
        ("rooms", &["room"][..]),
    ] {
        let tags: Vec<_> = svg
            .lines()
            .filter(|line| {
                line.starts_with("<polygon ")
                    && kinds
                        .iter()
                        .any(|kind| line.contains(&format!("data-kind=\"{kind}\"")))
            })
            .collect();
        let items = geometry[field].as_array().unwrap();
        assert_eq!(items.len(), tags.len(), "{field}: 要素の欠落/増加");
        for (item, tag) in items.iter().zip(tags) {
            assert_eq!(
                escape(item["name"].as_str().unwrap()),
                attribute(tag, "data-name")
            );
            if field == "openings" {
                assert_eq!(item["kind"], attribute(tag, "data-kind"));
            }
            let polygon: Vec<[f64; 2]> = attribute(tag, "points")
                .split_whitespace()
                .map(|pair| {
                    let (x, y) = pair.split_once(',').unwrap();
                    [x.parse().unwrap(), y.parse().unwrap()]
                })
                .collect();
            assert_eq!(item["polygon"], json!(polygon), "{field}: {item}");
        }
    }
    geometry
}

#[test]
fn sample_polygons_view_box_and_selection_metadata_match() {
    let g = assert_matches_svg(&parse(SAMPLE).unwrap(), "1F");
    assert_eq!(g["view_box"], json!([0.0, 0.0, 12480.0, 12480.0]));
    assert_eq!(
        g["points"],
        json!([{"name":"P1", "x":7150.0, "y":7150.0, "doc_x":4550.0, "doc_y":2730.0}])
    );
    assert_eq!(
        g["grid"]["x"][0],
        json!({"name":"X1", "x":2600.0, "at_mm":0.0, "line":[[2600.0,1300.0],[2600.0,10580.0]], "bubble":{"center":[2600.0,950.0],"radius":320.0}})
    );
    assert_eq!(
        g["grid"]["y"][0],
        json!({"name":"Y1", "y":9880.0, "at_mm":0.0, "line":[[1300.0,9880.0],[10580.0,9880.0]], "bubble":{"center":[950.0,9880.0],"radius":320.0}})
    );
    assert_eq!(g["walls"][0]["kind"], "exterior");
    assert_eq!(g["walls"][4]["kind"], "partition");
    assert_eq!(g["walls"][0]["thickness_mm"], 150.0);
    assert_eq!(g["walls"][0]["from"], "X1/Y1");
    assert_eq!(g["walls"][0]["to"], "X5/Y1");
    assert_eq!(
        g["walls"][0]["polygon"],
        json!([
            [2600.0, 9805.0],
            [9880.0, 9805.0],
            [9880.0, 9955.0],
            [2600.0, 9955.0]
        ])
    );
    assert_eq!(g["openings"][0]["wall"], "W1");
    assert_eq!(g["openings"][0]["at_mm"], 1365.0);
    assert_eq!(g["openings"][0]["width_mm"], 780.0);
    assert_eq!(
        g["openings"][1]["polygon"],
        json!([
            [3595.0, 9803.0],
            [5245.0, 9803.0],
            [5245.0, 9957.0],
            [3595.0, 9957.0]
        ])
    );
    assert_eq!(g["rooms"][0]["use"], "living");
    assert_eq!(
        g["rooms"][0]["polygon"],
        json!([
            [2600.0, 9880.0],
            [6240.0, 9880.0],
            [6240.0, 5330.0],
            [2600.0, 5330.0]
        ])
    );
    let keys: Vec<_> = g.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "grid", "openings", "origin", "points", "rooms", "view_box", "walls"
        ]
    );
}

#[test]
fn diagonal_fractional_geometry_and_sketch_extent_match() {
    let plan = parse(
        r#"gfp version=1
building "斜め" {
    floor "斜め階" level=0 height=2900 {
        point "A" x=-100.25 y=-50.75
        point "B" x=1234.56 y=2000.12
        point "C" x=-500.88 y=2020.22
        wall "壁&斜め" from="A" to="B" kind="partition" thickness=123.45
        door "同名" wall="壁&斜め" at=500.25 width=333.33 height=2000
        window "同名" wall="壁&斜め" at=1500.25 width=700.75 height=1000
        room "同名" { corners "A" "B" "C" }
        sketch { line x1=-2400.44 y1=-1000.56 x2=5000.11 y2=4567.89; }
        dim from="A" to="B" offset=999999
    }
}"#,
    )
    .unwrap();
    let g = assert_matches_svg(&plan, "斜め階");
    // 旧SVGと一致確認済みの出力を固定し、共有計算が双方で壊れても検出する。
    assert_eq!(
        g["walls"][0]["polygon"],
        json!([
            [4848.5, 7185.0],
            [6183.3, 5134.1],
            [6286.7, 5201.4],
            [4951.9, 7252.3]
        ])
    );
    assert_eq!(
        g["openings"][0]["polygon"],
        json!([
            [5028.7, 6904.3],
            [5210.6, 6624.9],
            [5317.4, 6694.4],
            [5135.6, 6973.8]
        ])
    );
    assert_eq!(
        g["openings"][1]["polygon"],
        json!([
            [5474.0, 6220.1],
            [5856.3, 5632.8],
            [5963.1, 5702.4],
            [5580.8, 6289.7]
        ])
    );
    assert_eq!(g["view_box"], json!([0.0, 0.0, 12601.0, 10768.0]));
    assert_eq!(g["rooms"][0]["use"], Value::Null);
    assert_eq!(
        g["points"][0],
        json!({"name":"A", "x":4900.2, "y":7218.6, "doc_x":-100.25, "doc_y":-50.75})
    );
    assert_eq!(g["openings"].as_array().unwrap().len(), 2);
}

#[test]
fn unresolved_walls_rooms_and_their_openings_are_skipped_like_svg() {
    let mut plan = parse(SAMPLE).unwrap();
    let floor = &mut plan.building.floors[0];
    floor.walls[0].from = "missing".into(); // AW1の親壁
    floor.doors[0].wall = "missing-wall".into();
    floor.rooms[0].corners[0] = "missing".into();
    let g = assert_matches_svg(&plan, "1F");
    assert_eq!(g["walls"].as_array().unwrap().len(), 5);
    assert_eq!(g["rooms"].as_array().unwrap().len(), 2);
    assert!(g["openings"].as_array().unwrap().is_empty());
}

#[test]
fn missing_floor_has_the_same_error_as_rendering() {
    let plan = parse(SAMPLE).unwrap();
    assert!(
        matches!(floor_geometry(&plan, "2F"), Err(RenderError::NoSuchFloor(name)) if name == "2F")
    );
}

#[test]
fn empty_and_sketch_only_floors_keep_rendering_bounds() {
    for (contents, view_box) in [
        ("", [0.0, 0.0, 6200.0, 6200.0]),
        (
            "sketch { line x1=0 y1=0 x2=9100 y2=8190; }",
            [0.0, 0.0, 14300.0, 13390.0],
        ),
    ] {
        let plan = parse(&format!("gfp version=1\nbuilding \"空\" {{\n floor \"1F\" level=0 height=2900 {{\n {contents}\n }}\n}}" )).unwrap();
        let g = assert_matches_svg(&plan, "1F");
        assert_eq!(g["view_box"], json!(view_box));
        assert_eq!(g["grid"], json!({"x":[], "y":[]}));
        assert!(g["points"].as_array().unwrap().is_empty());
    }
}

#[test]
fn selected_floor_uses_its_own_named_points_and_shapes() {
    let mut plan = parse(SAMPLE).unwrap();
    let mut upper = plan.building.floors[0].clone();
    upper.name = "2F".into();
    upper.points[0].x.0 += 1000.0;
    upper.walls.truncate(1);
    plan.building.floors.push(upper);
    let lower = assert_matches_svg(&plan, "1F");
    let upper = assert_matches_svg(&plan, "2F");
    assert_eq!(lower["walls"].as_array().unwrap().len(), 6);
    assert_eq!(upper["walls"].as_array().unwrap().len(), 1);
    assert_eq!(upper["points"][0]["x"], 8150.0);
    assert_eq!(upper["points"][0]["doc_x"], 5550.0);
    assert_eq!(upper["points"][0]["doc_y"], 2730.0);
}

fn assert_single_axis_bounds(axis: &str, expected_box: [f64; 4], expected_point: [f64; 2]) {
    for point in ["", "point \"P\" x=100 y=250"] {
        let plan = parse(&format!(
            r#"gfp version=1
building "片軸" {{
    grid {{
        {axis} "A1" 2000
        {axis} "A2" 5000
    }}
    floor "1F" level=0 height=2900 {{
        {point}
    }}
}}"#
        ))
        .unwrap();
        let geometry = floor_geometry(&plan, "1F").unwrap();
        assert!(
            geometry.view_box.iter().all(|value| value.is_finite()),
            "{geometry:?}"
        );
        assert_eq!(geometry.view_box, expected_box);
        // JSON化で非有限値がnullへ落ちる前に点座標も検証する。
        for p in &geometry.points {
            assert!(p.x.is_finite() && p.y.is_finite(), "{p:?}");
            assert_eq!([p.x, p.y], expected_point);
            assert_eq!([p.doc_x, p.doc_y], [100.0, 250.0]);
        }
        let g = assert_matches_svg(&plan, "1F");
        assert_eq!(g["view_box"], json!(expected_box));
        if !point.is_empty() {
            assert!(g["points"][0]["x"].is_number());
            assert!(g["points"][0]["y"].is_number());
        }
    }
}

#[test]
fn x_only_grid_uses_default_y_bounds() {
    assert_single_axis_bounds("x", [0.0, 0.0, 8200.0, 6200.0], [700.0, 3350.0]);
}

#[test]
fn y_only_grid_keeps_y_extent_and_uses_default_x_bounds() {
    assert_single_axis_bounds("y", [0.0, 0.0, 6200.0, 8200.0], [2700.0, 7350.0]);
}

fn assert_grid_lines_match_svg(plan: &Plan) -> Value {
    let svg = render_floor(plan, "1F").unwrap();
    let g = serde_json::to_value(floor_geometry(plan, "1F").unwrap()).unwrap();
    assert_grid_geometry_matches_svg(&svg, g)
}

fn assert_grid_geometry_matches_svg(svg: &str, g: Value) -> Value {
    let grid_layer = svg
        .split_once("<g data-layer=\"grid\"")
        .unwrap()
        .1
        .split_once("</g>")
        .unwrap()
        .0;
    let lines: Vec<_> = grid_layer
        .lines()
        .filter(|s| s.starts_with("<line "))
        .collect();
    let circles: Vec<_> = grid_layer
        .lines()
        .filter(|s| s.starts_with("<circle "))
        .collect();
    let items: Vec<_> = g["grid"]["x"]
        .as_array()
        .unwrap()
        .iter()
        .chain(g["grid"]["y"].as_array().unwrap())
        .collect();
    assert_eq!(items.len(), lines.len());
    assert_eq!(items.len(), circles.len());
    for ((item, line), circle) in items.into_iter().zip(lines).zip(circles) {
        let c = |key| attribute(circle, key).parse::<f64>().unwrap();
        let center = [c("cx"), c("cy")];
        let radius = c("r");
        assert!(center.into_iter().chain([radius]).all(f64::is_finite));
        assert_eq!(
            item["bubble"],
            json!({"center": center, "radius": radius}),
            "{item}"
        );
        let n = |key| attribute(line, key).parse::<f64>().unwrap();
        assert_eq!(
            item["line"],
            json!([[n("x1"), n("y1")], [n("x2"), n("y2")]])
        );
    }
    g
}

#[test]
fn grid_document_positions_match_sample_without_svg_conversion() {
    let plan = parse(SAMPLE).unwrap();
    let g = serde_json::to_value(floor_geometry(&plan, "1F").unwrap()).unwrap();
    for (axis, expected) in [
        ("x", vec![0.0, 1820.0, 3640.0, 5460.0, 7280.0]),
        ("y", vec![0.0, 2730.0, 4550.0, 7280.0]),
    ] {
        let positions: Vec<_> = g["grid"][axis]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["at_mm"].clone())
            .collect();
        assert_eq!(json!(positions), json!(expected));
    }
}

#[test]
fn grid_segments_and_bubbles_match_svg_including_fractional_and_single_axis_bounds() {
    assert_grid_lines_match_svg(&parse(SAMPLE).unwrap());
    for axis in ["x", "y"] {
        let plan = parse(&format!("gfp version=1\nbuilding \"片軸\" {{\n grid {{ {axis} \"B\" 5000.1234; {axis} \"A\" -2000.4567; }}\n floor \"1F\" level=0 height=2900 {{}}\n}}" )).unwrap();
        let g = assert_grid_lines_match_svg(&plan);
        assert_eq!(g["grid"][axis][0]["name"], "A");
        assert_eq!(g["grid"][axis][0]["at_mm"], -2000.4567);
        assert_eq!(g["grid"][axis][1]["at_mm"], 5000.1234);
        let other = if axis == "x" { "y" } else { "x" };
        assert_eq!(g["grid"][other], json!([]));
        for item in g["grid"][axis].as_array().unwrap() {
            for point in item["line"].as_array().unwrap() {
                assert!(
                    point
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|n| n.as_f64().is_some_and(f64::is_finite))
                );
            }
        }
    }
}

#[test]
fn moved_grid_reports_exact_input_position_on_both_axes() {
    use cad_plan::edit::{self, Axis, Command};
    for (axis, key, name, at) in [
        (Axis::X, "x", "X1", -123.456789),
        (Axis::Y, "y", "Y4", 8123.456789),
    ] {
        let text = edit::apply(
            SAMPLE,
            &Command::MoveGrid {
                axis,
                name: name.into(),
                at,
            },
        )
        .unwrap();
        let plan = parse(&text).unwrap();
        let g = serde_json::to_value(floor_geometry(&plan, "1F").unwrap()).unwrap();
        let item = g["grid"][key]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == name)
            .unwrap();
        assert_eq!(item["at_mm"], at);
        assert_grid_lines_match_svg(&plan);
    }
}

#[test]
fn grid_bubbles_follow_source_and_svg_rounding_without_recomputing_placement() {
    use cad_plan::display_list::{self, Command, ElementData, Shape};
    let mut list = display_list::floor_display_list(&parse(SAMPLE).unwrap(), "1F", None).unwrap();
    let mut circles = Vec::new();
    let mut expected = Vec::new();
    for command in &mut list.commands {
        if let Command::Draw(draw) = command
            && let Some(source) = draw.source
            && let Shape::Circle { center, radius } = &mut draw.shape
        {
            let axis = match list.elements[source].data {
                ElementData::GridX { .. } => "x",
                ElementData::GridY { .. } => "y",
                _ => continue,
            };
            *center = [123.25 + source as f64, -987.75 - source as f64];
            *radius = 42.25 + source as f64;
            let round = |v: f64| format!("{v:.1}").parse::<f64>().unwrap();
            expected.push((
                axis,
                list.elements[source].name.clone().unwrap(),
                json!({
                    "center": center.map(round), "radius": format!("{radius:.0}").parse::<f64>().unwrap()
                }),
            ));
            circles.push(draw.clone());
            draw.shape = Shape::Point { at: [0.0, 0.0] };
        }
    }
    // 円の配置順ではなくsourceで結び、描画定数や線分から逆算しない。
    list.commands
        .extend(circles.into_iter().rev().map(Command::Draw));
    let g = serde_json::to_value(list.geometry()).unwrap();
    assert_eq!(expected.len(), 9);
    for (axis, name, bubble) in expected {
        let item = g["grid"][axis]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == name)
            .unwrap();
        assert_eq!(item["bubble"], bubble, "{axis}/{name}");
    }
}

#[test]
fn grid_lines_remain_when_bubbles_are_absent() {
    use cad_plan::display_list::{self, Command, ElementData, Shape};
    let mut list = display_list::floor_display_list(&parse(SAMPLE).unwrap(), "1F", None).unwrap();
    let mut expected = serde_json::to_value(list.geometry()).unwrap();
    for axis in ["x", "y"] {
        for item in expected["grid"][axis].as_array_mut().unwrap() {
            assert!(item.as_object_mut().unwrap().remove("bubble").is_some());
        }
    }
    for command in &mut list.commands {
        if let Command::Draw(draw) = command
            && let Some(source) = draw.source
            && matches!(
                list.elements[source].data,
                ElementData::GridX { .. } | ElementData::GridY { .. }
            )
            && matches!(draw.shape, Shape::Circle { .. })
        {
            // 命令添字は維持して円を外す。通り芯の主形状の線には触らない。
            draw.shape = Shape::Point { at: [0.0, 0.0] };
        }
    }
    let actual = serde_json::to_value(list.geometry()).unwrap();
    assert_eq!(
        actual, expected,
        "線分・文書位置を保ち、bubbleの鍵だけを省く（nullでもない）"
    );
}

#[test]
fn grid_bubbles_use_the_first_circle_for_each_source() {
    use cad_plan::display_list::{self, Command, ElementData, Shape};
    let mut list = display_list::floor_display_list(&parse(SAMPLE).unwrap(), "1F", None).unwrap();
    let expected = serde_json::to_value(list.geometry()).unwrap();
    let duplicates: Vec<_> = list
        .commands
        .iter()
        .filter_map(|command| {
            let Command::Draw(draw) = command else {
                return None;
            };
            let source = draw.source?;
            if !matches!(
                list.elements[source].data,
                ElementData::GridX { .. } | ElementData::GridY { .. }
            ) || !matches!(draw.shape, Shape::Circle { .. })
            {
                return None;
            }
            let mut duplicate = draw.clone();
            duplicate.shape = Shape::Circle {
                center: [100.0, 200.0],
                radius: 999.0,
            };
            Some(Command::Draw(duplicate))
        })
        .collect();
    assert_eq!(duplicates.len(), 9);
    list.commands.extend(duplicates);
    assert_eq!(serde_json::to_value(list.geometry()).unwrap(), expected);
}

#[test]
fn fractional_bubble_radii_match_the_svg_writer() {
    use cad_plan::display_list::{self, Command, ElementData, Shape};
    for value in [320.4, 320.5, 321.5] {
        let mut list =
            display_list::floor_display_list(&parse(SAMPLE).unwrap(), "1F", None).unwrap();
        for command in &mut list.commands {
            if let Command::Draw(draw) = command
                && let Some(source) = draw.source
                && matches!(
                    list.elements[source].data,
                    ElementData::GridX { .. } | ElementData::GridY { .. }
                )
                && let Shape::Circle { radius, .. } = &mut draw.shape
            {
                *radius = value;
            }
        }
        let svg = cad_plan::svg::render_display_list(&list).unwrap();
        assert_grid_geometry_matches_svg(&svg, serde_json::to_value(list.geometry()).unwrap());
    }
}

#[test]
fn wall_end_midpoints_and_opening_first_edge_follow_from_to_in_svg_coordinates() {
    let diagonal = r#"gfp version=1
building "斜め" {
    floor "1F" level=0 height=2900 {
        point "A" x=-100.25 y=-50.75
        point "B" x=1234.56 y=2000.12
        wall "W" from="A" to="B" kind="partition" thickness=123.45
        door "D1" wall="W" at=500.25 width=333.33 height=2000
        window "AW1" wall="W" at=1500.25 width=700.75 height=1000
    }
}"#;
    for text in [SAMPLE, diagonal] {
        for reverse in [false, true] {
            let mut plan = parse(text).unwrap();
            if reverse {
                for wall in &mut plan.building.floors[0].walls {
                    std::mem::swap(&mut wall.from, &mut wall.to);
                }
            }
            let floor = &plan.building.floors[0];
            let points = cad_plan::check::points(&plan, floor);
            let geometry = floor_geometry(&plan, "1F").unwrap();
            // 壁を押した座標を from からの距離へ写す入口。頂点0/3がfrom、1/2がtoの端。
            let screen_point = |name: &str| -> [f64; 2] {
                if let Some(point) = geometry.points.iter().find(|p| p.name == name) {
                    [point.x, point.y]
                } else {
                    let (x, y) = name.split_once('/').unwrap();
                    [
                        geometry.grid.x.iter().find(|g| g.name == x).unwrap().x,
                        geometry.grid.y.iter().find(|g| g.name == y).unwrap().y,
                    ]
                }
            };
            for wall in &geometry.walls {
                let serialized = serde_json::to_value(wall).unwrap();
                assert_eq!(
                    serialized["axis"],
                    json!([screen_point(&wall.from), screen_point(&wall.to)]),
                    "壁の芯は丸めた多角形から逆算せず、from→to の解決済み端点を返す"
                );
                for (indices, name) in [([0, 3], &wall.from), ([1, 2], &wall.to)] {
                    let a = wall.polygon[indices[0]];
                    let b = wall.polygon[indices[1]];
                    let expected = screen_point(name);
                    for axis in 0..2 {
                        assert!(
                            ((a[axis] + b[axis]) / 2.0 - expected[axis]).abs() < 0.11,
                            "{} {name}: 端の中点が文書の点と一致する",
                            wall.name
                        );
                    }
                }
            }
            assert_eq!(geometry.openings.len(), 2);
            for name in ["D1", "AW1"] {
                let opening = geometry.openings.iter().find(|o| o.name == name).unwrap();
                let wall = floor.walls.iter().find(|w| w.name == opening.wall).unwrap();
                // geometry.pointsにはない通り芯の交点も、文書から独立に解決する。
                let from = points.resolve(&wall.from).unwrap();
                let to = points.resolve(&wall.to).unwrap();
                let direction = [to.x - from.x, from.y - to.y]; // SVGはy下向き
                let length = direction[0].hypot(direction[1]);
                let unit = direction.map(|v| v / length);
                let [a, b, _, _] = opening.polygon;
                let edge = [b[0] - a[0], b[1] - a[1]];
                assert!(
                    edge[0] * unit[0] + edge[1] * unit[1] > 0.0,
                    "{name}: from→toと同じ向き"
                );
                // 各頂点を小数1桁に丸める誤差は、辺の垂直成分で最大sqrt(2)*0.1mm。
                assert!(
                    (edge[0] * unit[1] - edge[1] * unit[0]).abs() < 0.15,
                    "{name}: 壁に平行"
                );
            }
        }
    }
}

#[test]
fn wall_axis_uses_unrounded_display_endpoints_with_svg_rounding() {
    use cad_plan::display_list::{ElementData, floor_display_list};
    let mut list = floor_display_list(&parse(SAMPLE).unwrap(), "1F", None).unwrap();
    for element in &mut list.elements {
        if let ElementData::Wall { axis, .. } = &mut element.data {
            // 多角形とは独立した芯を読む。0.25 は format と f64::round の差も見張る。
            *axis = [[-1.25, 320.25], [1.25, -320.25]];
        }
    }
    for wall in list.geometry().walls {
        assert_eq!(wall.axis, [[-1.2, 320.2], [1.2, -320.2]]);
    }
}

#[test]
fn origin_maps_svg_and_document_coordinates_without_relying_on_grid_or_points() {
    use cad_plan::display_list::{Command, ElementData, Shape, floor_display_list};
    // 設計記録: 空・片軸・小数の原点も同じ変換で扱える。
    for (grid, body, expected) in [
        ("", "", [-2600.0, 3600.0]),
        ("grid { x \"X\" 1234.5678; }", "", [-1365.4322, 3600.0]),
        ("grid { y \"Y\" -2345.6789; }", "", [-2600.0, 254.3211]),
        (
            "grid { x \"X\" -1234.5678; y \"Y\" 2345.6789; }",
            "point \"A\" x=0.12345 y=-2.98765",
            [-3834.5678, 4945.6789],
        ),
        (
            "",
            "sketch { line x1=-125.125 y1=-250.25 x2=700.777 y2=800.888; }",
            [-2725.125, 3400.888],
        ),
    ] {
        let grid = if grid.is_empty() {
            String::new()
        } else {
            format!("{grid};")
        };
        let body = if body.is_empty() {
            String::new()
        } else {
            format!("{body};")
        };
        let plan = parse(&format!("gfp version=1; building \"原点\" {{ {grid} floor \"1F\" level=0 height=2900 {{ {body} }} }}")).unwrap();
        let list = floor_display_list(&plan, "1F", None).unwrap();
        let g = assert_matches_svg(&plan, "1F");
        let origin: [f64; 2] = serde_json::from_value(g["origin"].clone()).expect("原点を公開する");
        assert_eq!(g["origin"], serde_json::to_value(&list).unwrap()["origin"]);
        for i in 0..2 {
            assert!((origin[i] - expected[i]).abs() < 1e-9);
        }
        for element in &list.elements {
            if let ElementData::Point { doc_x, doc_y } = element.data
                && let Command::Draw(draw) = &list.commands[element.command]
                && let Shape::Point { at } = draw.shape
            {
                assert!((origin[0] + at[0] - doc_x).abs() < 1e-9);
                assert!((origin[1] - at[1] - doc_y).abs() < 1e-9);
            }
        }
        // 任意のクリック位置の往復。元文書に point が無くても変換できる。
        let svg = [123.45678, 456.78912];
        let doc = [origin[0] + svg[0], origin[1] - svg[1]];
        assert!((doc[0] - origin[0] - svg[0]).abs() < 1e-9);
        assert!((origin[1] - doc[1] - svg[1]).abs() < 1e-9);
    }
}

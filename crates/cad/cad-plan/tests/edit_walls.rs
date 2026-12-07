//! 設計記録 / spec 16: 壁を足す・消す。既存本文と参照を保つ。
use cad_plan::edit::{Command, EditError, apply, apply_with_summary};
use cad_plan::{geometry::floor_geometry, parse, svg::render_floor};
use serde_json::{Value, json};

const SAMPLE: &str = include_str!("fixtures/sample-house.gfp");
const LAST_WALL: &str =
    "        wall \"W2\"   from=\"X1/Y3\" to=\"X5/Y3\" kind=\"partition\" thickness=120\n";

fn add() -> Value {
    json!({"op":"add_wall", "floor":"1F", "from":"X2/Y1", "to":"P1", "kind":"partition", "thickness":120})
}
fn command(value: Value) -> Command {
    serde_json::from_value(value).expect("壁のコマンドを読める")
}
fn remove(name: &str) -> Command {
    command(json!({"op":"remove_wall", "floor":"1F", "name":name}))
}

#[test]
fn add_uses_existing_points_and_returns_the_name_axis_and_polygon() {
    let cmd = command(add());
    let edited = apply_with_summary(SAMPLE, &cmd).unwrap();
    assert_eq!(edited.added(), Some("W3"));
    assert_eq!(edited.text, SAMPLE.replace(LAST_WALL, &format!("{LAST_WALL}        wall \"W3\" from=\"X2/Y1\" to=\"P1\" kind=\"partition\" thickness=120\n")));
    assert!(edited.summary().contains("W3"));
    assert!(edited.summary().contains("X2/Y1"));
    assert!(edited.summary().contains("P1"));
    let plan = parse(&edited.text).unwrap();
    let geometry = floor_geometry(&plan, "1F").unwrap();
    let wall = geometry.walls.iter().find(|w| w.name == "W3").unwrap();
    assert_eq!(wall.axis, [[4420.0, 9880.0], [7150.0, 7150.0]]);
    assert_eq!(
        wall.polygon,
        [
            [4377.6, 9837.6],
            [7107.6, 7107.6],
            [7192.4, 7192.4],
            [4462.4, 9922.4]
        ]
    );
    assert!(
        render_floor(&plan, "1F")
            .unwrap()
            .contains("data-name=\"W3\"")
    );
    assert_eq!(apply(&edited.text, &remove("W3")).unwrap(), SAMPLE);
    assert_eq!(
        serde_json::from_value::<Command>(serde_json::to_value(&cmd).unwrap()).unwrap(),
        cmd
    );
}

#[test]
fn grid_points_work_on_another_floor_and_explicit_height_is_optional() {
    let text = SAMPLE.replace("\n}\n", "\n    floor \"2F\" level=3000 height=2700 {}\n}\n");
    for height in [None, Some(2400.5)] {
        let mut input = add();
        input["floor"] = json!("2F");
        input["from"] = json!("X1/Y1");
        input["to"] = json!("X5/Y1"); // 別階の同じ端点の壁は重複ではない。
        input["kind"] = json!("exterior");
        input["height"] = json!(height);
        let edited = apply_with_summary(&text, &command(input)).unwrap();
        let plan = parse(&edited.text).unwrap();
        let wall = &plan.building.floors[1].walls[0];
        assert_eq!(wall.height.map(|v| v.0), height);
        assert_eq!(wall.kind, cad_plan::WallKind::Exterior);
        assert_eq!(plan.building.floors[0].walls.len(), 6);
        let rm = command(json!({"op":"remove_wall", "floor":"2F", "name":edited.added().unwrap()}));
        assert_eq!(apply(&edited.text, &rm).unwrap(), text);
    }
}

#[test]
fn wall_names_share_global_numbering_and_escape_explicit_names() {
    let text = SAMPLE.replace(
        "        point \"P1\"",
        "        /- point \"W4\" x=1 y=2\n        point \"W3\" x=1 y=2\n        point \"P1\"",
    );
    assert_eq!(
        apply_with_summary(&text, &command(add())).unwrap().added(),
        Some("W4")
    );
    let name = "壁\"\\\n\0名";
    let mut input = add();
    input["name"] = json!(name);
    let edited = apply_with_summary(SAMPLE, &command(input)).unwrap();
    assert_eq!(edited.added(), Some(name));
    assert!(
        parse(&edited.text).unwrap().building.floors[0]
            .walls
            .iter()
            .any(|w| w.name == name)
    );
    assert_eq!(apply(&edited.text, &remove(name)).unwrap(), SAMPLE);
    // 他階の名前も採番に含む。
    let other = SAMPLE.replace(
        "\n}\n",
        "\n floor \"2F\" level=3000 height=2700 { point \"W3\" x=1 y=2; }\n}\n",
    );
    assert_eq!(
        apply_with_summary(&other, &command(add())).unwrap().added(),
        Some("W4")
    );
}

#[test]
fn missing_ambiguous_zero_length_and_duplicate_walls_are_rejected() {
    for (key, value) in [
        ("floor", json!("missing")),
        ("from", json!("missing")),
        ("to", json!("X9/Y1")),
        ("to", json!("X1/Y9")),
    ] {
        let mut input = add();
        input[key] = value;
        assert!(matches!(
            apply(SAMPLE, &command(input)),
            Err(EditError::NotFound { .. })
        ));
    }
    for (from, to) in [("P1", "P1"), ("X3/Y1", "X3/Y3"), ("X3/Y3", "X3/Y1")] {
        let mut input = add();
        input["from"] = json!(from);
        input["to"] = json!(to);
        assert!(matches!(
            apply(SAMPLE, &command(input)),
            Err(EditError::InvalidValue { .. })
        ));
    }
    let coincident = SAMPLE.replace(
        "        point \"P1\"",
        "        point \"P2\" x=4550 y=2730\n        point \"P1\"",
    );
    let mut input = add();
    input["from"] = json!("P2");
    assert!(matches!(
        apply(&coincident, &command(input)),
        Err(EditError::InvalidValue { .. })
    ));
    let aliases = SAMPLE.replace(
        "        point \"P1\"",
        "        point \"A\" x=3640 y=0\n        point \"B\" x=3640 y=4550\n        point \"P1\"",
    );
    for (from, to) in [("A", "B"), ("B", "A")] {
        let mut input = add();
        input["from"] = json!(from);
        input["to"] = json!(to);
        assert!(matches!(
            apply(&aliases, &command(input)),
            Err(EditError::InvalidValue { .. })
        ));
    }
    let ambiguous = SAMPLE.replace(
        "        point \"P1\"",
        "        point \"P1\" x=0 y=0\n        point \"P1\"",
    );
    assert!(matches!(
        apply(&ambiguous, &command(add())),
        Err(EditError::Ambiguous { .. })
    ));
    let ambiguous_grid = SAMPLE.replace("        x \"X2\"", "        x \"X2\" 0\n        x \"X2\"");
    assert!(matches!(
        apply(&ambiguous_grid, &command(add())),
        Err(EditError::Ambiguous { .. })
    ));
    assert!(matches!(
        apply(SAMPLE, &remove("missing")),
        Err(EditError::NotFound { .. })
    ));
    let duplicate_wall = SAMPLE.replace(LAST_WALL, &format!("{LAST_WALL}{LAST_WALL}"));
    assert!(matches!(
        apply(&duplicate_wall, &remove("W2")),
        Err(EditError::Ambiguous { .. })
    ));
}

#[test]
fn invalid_names_dimensions_kinds_and_nonfinite_coordinates_are_rejected() {
    for (key, value) in [
        ("name", json!("P1")),
        ("name", json!(" \t")),
        ("kind", json!("other")),
        ("thickness", json!(0)),
        ("thickness", json!(-10)),
        ("height", json!(0)),
        ("height", json!(-10)),
    ] {
        let mut input = add();
        input[key] = value;
        assert!(
            matches!(
                apply(SAMPLE, &command(input)),
                Err(EditError::InvalidValue { .. })
            ),
            "{key}"
        );
    }
    for coord in ["#inf", "#nan"] {
        let text = SAMPLE.replace("x=4550 y=2730", &format!("x={coord} y=2730"));
        assert!(apply(&text, &command(add())).is_err());
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for field in ["thickness", "height"] {
            let mut cmd = command(add());
            if let Command::AddWall {
                thickness, height, ..
            } = &mut cmd
            {
                if field == "thickness" {
                    *thickness = value;
                } else {
                    *height = Some(value);
                }
            }
            assert!(matches!(
                apply(SAMPLE, &cmd),
                Err(EditError::InvalidValue { .. })
            ));
        }
    }
}

#[test]
fn removing_a_wall_removes_only_its_openings_and_lists_them_in_the_summary() {
    let door =
        "        door   \"D1\"  wall=\"W1\"   at=1365 width=780  height=2000 kind=\"sliding\"\n";
    let window = "        window \"AW2\" wall=\"W1\" at=3500 width=700 height=1000\n";
    let wall =
        "        wall \"W1\"   from=\"X3/Y1\" to=\"X3/Y3\" kind=\"partition\" thickness=120\n";
    let text = SAMPLE.replace(door, &format!("{door}{window}")).replace("\n}\n", "\n floor \"2F\" level=3000 height=2700 { wall \"W1\" from=\"X1/Y1\" to=\"X2/Y1\" kind=\"partition\" thickness=120; door \"D1\" wall=\"W1\" at=900 width=700 height=2000; }\n}\n");
    let edited = apply_with_summary(&text, &remove("W1")).unwrap();
    assert_eq!(edited.added(), None);
    assert_eq!(
        edited.text,
        text.replace(wall, "").replace(door, "").replace(window, "")
    );
    assert_eq!(
        edited.summary(),
        "階 1F の wall \"W1\" を消す（開口 \"D1\"・\"AW2\" も消す）"
    );
    let plan = parse(&edited.text).unwrap();
    assert!(plan.building.floors[0].doors.is_empty());
    assert_eq!(plan.building.floors[0].windows.len(), 1);
    assert_eq!(plan.building.floors[0].rooms.len(), 3);
    assert_eq!(plan.building.floors[0].dims.len(), 1);
    assert_eq!(plan.building.floors[1].doors.len(), 1);
}

#[test]
fn add_remove_preserves_bytes_and_insertion_position_in_varied_layouts() {
    let wall = "wall \"Old\" from=\"A\" to=\"C\" kind=\"partition\" thickness=100";
    let points = "point \"A\" x=0 y=0; point \"B\" x=2000 y=0; point \"C\" x=0 y=2000;";
    let added = "wall \"W1\" from=\"A\" to=\"B\" kind=\"partition\" thickness=120";
    let input = command(
        json!({"op":"add_wall", "floor":"1F", "from":"A", "to":"B", "kind":"partition", "thickness":120}),
    );
    for ending in ["", "\n", "\r\n", "\r"] {
        for (body, expected) in [
            (
                format!(" {points} {wall} "),
                format!(" {points} {wall}; {added} "),
            ),
            (
                format!(" {points} {wall}; "),
                format!(" {points} {wall}; {added}; "),
            ),
            (
                format!(" {points}\n  {wall}\n"),
                format!(" {points}\n  {wall}\n  {added}\n"),
            ),
            (
                format!(" {points}\n  {wall}; // 注記\n"),
                format!(" {points}\n  {wall}; // 注記\n  {added};\n"),
            ),
            (format!(" {points} "), format!(" {points} {added}; ")),
        ] {
            let newline = if ending.is_empty() { "\n" } else { ending };
            let body = body.replace('\n', newline);
            let expected = expected.replace('\n', newline);
            let text = format!(
                "gfp version=1; building \"家\" {{ floor \"1F\" level=0 height=2900 {{{body}}} }}{ending}"
            );
            let expected = format!(
                "gfp version=1; building \"家\" {{ floor \"1F\" level=0 height=2900 {{{expected}}} }}{ending}"
            );
            let edited = apply(&text, &input).unwrap();
            assert_eq!(edited, expected, "追加直後 {body:?} {ending:?}");
            assert_eq!(
                apply(&edited, &remove("W1")).unwrap(),
                text,
                "削除後 {body:?} {ending:?}"
            );
        }
    }
}

#[test]
fn empty_floor_accepts_grid_wall_and_roundtrips() {
    for body in ["", " ", "\n", "\r\n    ", "\n // 残す\n    "] {
        let text = format!(
            "gfp version=1\nbuilding \"家\" {{\n grid {{ x \"X1\" 0; x \"X2\" 2000; y \"Y1\" 0; }}\n floor \"1F\" level=0 height=2900 {{{body}}}\n}}\n"
        );
        let input = command(
            json!({"op":"add_wall", "floor":"1F", "from":"X1/Y1", "to":"X2/Y1", "kind":"partition", "thickness":120}),
        );
        let edited = apply(&text, &input).unwrap();
        assert_eq!(parse(&edited).unwrap().building.floors[0].walls.len(), 1);
        assert_eq!(apply(&edited, &remove("W1")).unwrap(), text, "{body:?}");
    }
}

#[test]
fn cascade_handles_inline_nodes_comments_and_openings_before_the_wall() {
    let wall = "wall \"W1\" from=\"A\" to=\"B\" kind=\"partition\" thickness=120";
    let door = "door \"D1\" wall=\"W1\" at=700 width=600 height=2000";
    let window = "window \"AW1\" wall=\"W1\" at=1500 width=400 height=1000";
    let room = "room \"部屋\" { corners \"A\" \"B\" \"C\"; }";
    let dim = "dim from=\"A\" to=\"B\" offset=100";
    for ending in ["\n", "\r\n"] {
        for body in [
            format!(" {wall}; {door}; {window}; {room}; {dim}; "),
            format!(
                "\n  {wall} // 壁注記\n  {door} // 扉注記\n  {window} /* 窓注記 */\n  {room}\n  {dim}\n"
            ),
            format!(" {window}; {door}; {wall}; {room}; {dim}; "),
        ] {
            let text = format!("gfp version=1; building \"家\" {{ floor \"1F\" level=0 height=2900 {{ point \"A\" x=0 y=0; point \"B\" x=2000 y=0; point \"C\" x=0 y=2000; {body} }} }}").replace('\n', ending);
            let edited = apply_with_summary(&text, &remove("W1")).unwrap();
            let plan = parse(&edited.text).unwrap();
            let floor = &plan.building.floors[0];
            assert!(floor.walls.is_empty() && floor.doors.is_empty() && floor.windows.is_empty());
            assert_eq!(floor.points.len(), 3);
            assert_eq!(floor.rooms.len(), 1);
            assert_eq!(floor.dims.len(), 1);
            assert!(edited.text.contains(room) && edited.text.contains(dim));
            for comment in ["// 壁注記", "// 扉注記", "/* 窓注記 */"] {
                if text.contains(comment) {
                    assert!(edited.text.contains(comment));
                }
            }
            assert!(edited.summary().contains("D1") && edited.summary().contains("AW1"));
        }
    }
}

#[test]
fn short_wall_uses_the_same_point_tolerance_as_validation() {
    for (distance, rejected) in [(0.0005, true), (0.001, false), (0.002, false)] {
        let text = format!(
            "gfp version=1; building \"家\" {{ floor \"1F\" level=0 height=2900 {{ point \"A\" x=0 y=0; point \"B\" x={distance} y=0; }} }}"
        );
        let cmd = command(
            json!({"op":"add_wall", "floor":"1F", "from":"A", "to":"B", "kind":"partition", "thickness":120}),
        );
        let result = apply(&text, &cmd);
        if rejected {
            assert!(
                matches!(result, Err(EditError::InvalidValue { .. })),
                "distance={distance}"
            );
        } else {
            let edited = result.unwrap();
            assert_eq!(apply(&edited, &remove("W1")).unwrap(), text);
        }
    }
}

#[test]
fn duplicate_wall_uses_point_tolerance_for_both_ends_and_directions() {
    for (offset, rejected) in [(1e-7, true), (0.0005, true), (0.002, false)] {
        for reverse in [false, true] {
            let text = format!(
                "gfp version=1; building \"家\" {{ floor \"1F\" level=0 height=2900 {{ point \"A\" x=0 y=0; point \"B\" x=2000 y=0; point \"C\" x=0 y={offset}; point \"D\" x=2000 y={offset}; wall \"Old\" from=\"A\" to=\"B\" kind=\"partition\" thickness=120; }} }}"
            );
            let (from, to) = if reverse { ("D", "C") } else { ("C", "D") };
            let cmd = command(
                json!({"op":"add_wall", "floor":"1F", "from":from, "to":to, "kind":"partition", "thickness":120}),
            );
            let result = apply(&text, &cmd);
            if rejected {
                assert!(
                    matches!(result, Err(EditError::InvalidValue { .. })),
                    "offset={offset}, reverse={reverse}"
                );
            } else {
                let edited = result.unwrap();
                assert_eq!(parse(&edited).unwrap().building.floors[0].walls.len(), 2);
                assert_eq!(apply(&edited, &remove("W1")).unwrap(), text);
            }
        }
    }
}

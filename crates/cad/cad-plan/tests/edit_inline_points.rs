//! 設計記録: 点と壁・部屋を一つの編集として作る。
use cad_plan::edit::{Command, EditError, apply_with_summary};
use cad_plan::{parse, store, validate};
use serde_json::{Value, json};

const BASE: &str = r#"gfp version=1
building "家" {
  grid { x "X1" 0; x "X2" 4000; y "Y1" 0; y "Y2" 4000; }
  floor "1F" level=0 height=2900 {
    point "A" x=0 y=0 // 残す
    room "LDK" use="living" { corners "X1/Y1" "X2/Y1" "X2/Y2" "X1/Y2"; }
  }
  floor "2F" level=3000 height=2900 { point "P1" x=2000 y=0; point "P3" x=1 y=2; }
}
"#;
fn endpoints(mut input: Value, from: Value, to: Value) -> Value {
    let mut points = Vec::new();
    for (key, value) in [("from", from), ("to", to)] {
        if value.is_object() {
            let name = format!("new-{key}");
            input[key] = json!(name);
            points.push(json!({"name":name,"x":value["x"],"y":value["y"]}));
        } else {
            input[key] = value;
        }
    }
    input["points"] = json!(points);
    input
}
fn wall(from: Value, to: Value) -> Value {
    endpoints(
        json!({"op":"add_wall", "floor":"1F", "kind":"partition", "thickness":120}),
        from,
        to,
    )
}
fn split(from: Value, to: Value) -> Value {
    endpoints(
        json!({"op":"split_room", "floor":"1F", "room":"LDK", "name":"LDK-2",
        "wall":{"kind":"partition", "thickness":120}}),
        from,
        to,
    )
}
fn cmd(value: Value) -> Command {
    serde_json::from_value(value).expect("座標付き端点を読み取れる")
}
fn xy(x: f64, y: f64) -> Value {
    json!({"x":x,"y":y})
}

#[test]
fn adds_points_with_global_gap_numbering_and_resolved_summary() {
    let input = wall(xy(2000.25, 0.0), xy(2000.25, 4000.0));
    let command = cmd(input.clone());
    assert_eq!(
        serde_json::to_value(&command).unwrap()["points"],
        input["points"]
    );
    let edit = apply_with_summary(BASE, &command).unwrap();
    assert_eq!(edit.added(), Some("W1"));
    let (plan, report) = validate(&edit.text).unwrap();
    assert!(report.is_ok(), "{:?}", report.errors);
    let floor = &plan.building.floors[0];
    assert_eq!(
        floor
            .points
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["A", "P2", "P4"]
    );
    assert_eq!(floor.points[1].x.0, 2000.25); // コマンド層は10 mmに丸めない。
    assert_eq!((&*floor.walls[0].from, &*floor.walls[0].to), ("P2", "P4"));
    assert!(edit.summary().contains("点 \"P2\"・\"P4\" を足す"));
    assert!(edit.summary().contains("W1"));
    assert!(edit.text.contains("point \"A\" x=0 y=0 // 残す\n"));
    assert!(
        edit.text
            .ends_with(BASE.split("  floor \"2F\"").nth(1).unwrap())
    );
    assert_eq!(edit.text, apply_with_summary(BASE, &command).unwrap().text);
}

#[test]
fn reuses_named_points_then_grid_intersections_with_strict_tolerance() {
    for (offset, expected) in [(0.0, "A"), (0.0005, "A"), (0.001, "P2"), (0.002, "P2")] {
        let edit =
            apply_with_summary(BASE, &cmd(wall(xy(offset, 0.0), xy(4000.0, 4000.0)))).unwrap();
        let plan = parse(&edit.text).unwrap();
        let floor = &plan.building.floors[0];
        assert_eq!(floor.walls[0].from, expected);
        assert_eq!(floor.walls[0].to, "X2/Y2");
        assert_eq!(floor.points.len(), if expected == "A" { 1 } else { 2 });
    }
    let edit = apply_with_summary(BASE, &cmd(wall(json!("A"), xy(1234.5, 567.8)))).unwrap();
    assert_eq!(
        parse(&edit.text).unwrap().building.floors[0].walls[0].to,
        "P2"
    );
}

#[test]
fn reserves_explicit_wall_and_new_room_names_before_point_numbering() {
    for mut input in [
        wall(xy(2000.0, 0.0), xy(2000.0, 4000.0)),
        split(xy(2000.0, 0.0), xy(2000.0, 4000.0)),
    ] {
        input["name"] = json!("P2");
        let edit = apply_with_summary(BASE, &cmd(input)).unwrap();
        let plan = parse(&edit.text).unwrap();
        assert_eq!(edit.added(), Some("P2"));
        assert_eq!(
            plan.building.floors[0]
                .points
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            ["A", "P4", "P5"]
        );
        assert!(validate(&edit.text).unwrap().1.is_ok());
    }
}

#[test]
fn split_inserts_boundary_points_and_history_restores_all_bytes_in_one_step() {
    for input in [
        wall(xy(2000.0, 0.0), xy(2000.0, 4000.0)),
        split(xy(2000.0, 0.0), xy(2000.0, 4000.0)),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("plan.gfp");
        std::fs::write(&path, BASE).unwrap();
        let command = cmd(input.clone());
        let saved = store::update_with_change(&path, None, |text| {
            let edit = apply_with_summary(text, &command)?;
            let label = edit.summary().to_owned();
            Ok::<_, EditError>((
                edit.text,
                store::Change {
                    actor: store::Actor::Gui,
                    label,
                },
            ))
        })
        .unwrap();
        assert_eq!(saved.history.entries.len(), 2);
        let (plan, report) = validate(&saved.text).unwrap();
        assert!(report.is_ok());
        assert_eq!(plan.building.floors[0].points.len(), 3);
        assert_eq!(plan.building.floors[0].walls.len(), 1);
        if input["op"] == "split_room" {
            assert_eq!(plan.building.floors[0].rooms.len(), 2);
            assert!((report.floors[0].rooms_area_m2 - 16.0).abs() < 1e-9);
            for room in &plan.building.floors[0].rooms {
                assert!(
                    room.corners.contains(&"P2".to_owned())
                        && room.corners.contains(&"P4".to_owned())
                );
            }
        }
        assert_eq!(store::undo(&path, Some(&saved.version)).unwrap().text, BASE);
        assert_eq!(store::redo(&path, None).unwrap().text, saved.text);
    }
}

#[test]
fn failed_edits_leave_no_points_or_history_and_do_not_satisfy_missing_references() {
    for input in [
        wall(xy(2000.0, 0.0), xy(2000.0005, 0.0)),
        wall(xy(2000.0, 0.0), json!("P2")),
        split(xy(2000.0, 0.0), xy(2000.0, 2000.0)),
        split(xy(1000.0, 0.0), xy(2000.0, 0.0)),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("plan.gfp");
        std::fs::write(&path, BASE).unwrap();
        let command = cmd(input);
        assert!(
            store::update_with_change(&path, None, |text| {
                let edit = apply_with_summary(text, &command)?;
                let label = edit.summary().to_owned();
                Ok::<_, EditError>((
                    edit.text,
                    store::Change {
                        actor: store::Actor::Gui,
                        label,
                    },
                ))
            })
            .is_err()
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), BASE);
        assert!(store::history(&path).unwrap().entries.is_empty());
    }
}

#[test]
fn inline_and_empty_floor_point_insertion_preserves_layout() {
    for body in ["", " ", " // 注記\n "] {
        let text = format!(
            "gfp version=1; building \"家\" {{ floor \"1F\" level=0 height=2900 {{{body}}} }}"
        );
        let edit = apply_with_summary(&text, &cmd(wall(xy(0.0, 0.0), xy(2000.0, 2000.0)))).unwrap();
        assert!(validate(&edit.text).unwrap().1.is_ok());
        assert_eq!(
            parse(&edit.text).unwrap().building.floors[0].points.len(),
            2
        );
        if !body.contains('\n') {
            assert!(!edit.text.contains('\n'));
        }
        if body.contains("// 注記") {
            assert!(edit.text.contains("// 注記"));
        }
    }
    for newline in ["\n", "\r\n", "\r"] {
        let text = BASE.replace('\n', newline);
        let edit =
            apply_with_summary(&text, &cmd(wall(xy(2000.0, 0.0), xy(2000.0, 4000.0)))).unwrap();
        assert!(!edit.text.replace(newline, "").contains(['\n', '\r']));
    }
}

#[test]
fn new_points_reject_invalid_names_duplicates_unused_entries_and_existing_references() {
    let mut inputs = Vec::new();
    let valid = wall(xy(2000.0, 0.0), xy(2000.0, 4000.0));
    for name in ["", " ", "A", "X1/Y1", "not/a-grid"] {
        let mut input = valid.clone();
        input["from"] = json!(name);
        input["points"][0]["name"] = json!(name);
        inputs.push(input);
    }
    let mut input = valid.clone();
    input["points"][1]["name"] = input["points"][0]["name"].clone();
    inputs.push(input);
    let mut input = valid.clone();
    input["points"][0]["name"] = json!("unused");
    inputs.push(input);
    for input in inputs {
        assert!(
            matches!(apply_with_summary(BASE,&cmd(input)),Err(EditError::InvalidValue {field}) if field == "points")
        );
    }
    let repeated_point = BASE.replace(
        "    point \"A\"",
        "    point \"A\" x=0 y=0\n    point \"A\"",
    );
    let repeated_grid = BASE.replace("x \"X2\" 4000", "x \"X2\" 4000; x \"X2\" 4000");
    for text in [repeated_point, repeated_grid] {
        assert!(matches!(
            apply_with_summary(&text, &cmd(wall(xy(4000.0, 0.0), xy(4000.0, 4000.0)))),
            Err(EditError::Ambiguous { .. })
        ));
    }
    assert!(matches!(
        apply_with_summary(BASE, &cmd(wall(xy(1e308, 0.0), xy(-1e308, 0.0)))),
        Err(EditError::InvalidValue { .. })
    ));
}

#[test]
fn split_can_omit_wall_and_reuse_a_boundary_endpoint() {
    let mut input = split(json!("A"), xy(2000.0, 4000.0));
    input["wall"] = Value::Null;
    let edit = apply_with_summary(BASE, &cmd(input)).unwrap();
    let (plan, report) = validate(&edit.text).unwrap();
    assert!(report.is_ok());
    assert_eq!(edit.added(), Some("LDK-2"));
    assert_eq!(plan.building.floors[0].points.len(), 2);
    assert!(plan.building.floors[0].walls.is_empty());
    assert!(edit.summary().contains("点 \"P2\" を足す"));
    assert!((report.floors[0].rooms_area_m2 - 16.0).abs() < 1e-9);
}

#[test]
fn points_validate_finite_coordinates_and_preserve_legacy_json_and_summary() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for axis in ["x", "y"] {
            let mut command = cmd(wall(xy(2000.0, 0.0), json!("A")));
            if let Command::AddWall { points, .. } = &mut command {
                if axis == "x" {
                    points[0].x = value;
                } else {
                    points[0].y = value;
                }
            }
            assert!(
                matches!(apply_with_summary(BASE,&command),Err(EditError::InvalidValue {field}) if field == "points")
            );
        }
    }
    for input in [
        wall(json!("A"), json!("X2/Y2")),
        split(json!("A"), json!("X2/Y2")),
    ] {
        let command = cmd(input.clone());
        assert!(
            serde_json::to_value(&command)
                .unwrap()
                .get("points")
                .is_none()
        );
        let mut legacy = input;
        legacy.as_object_mut().unwrap().remove("points");
        assert_eq!(command, cmd(legacy));
    }
    assert_eq!(
        cmd(wall(json!("A"), json!("X2/Y2"))).summary(),
        "階 1F に wall \"（自動採番）\" を \"A\" → \"X2/Y2\"、kind=\"partition\" thickness=120 で足す"
    );
    assert_eq!(
        cmd(split(json!("A"), json!("X2/Y2"))).summary(),
        "階 1F の部屋 \"LDK\" を \"A\" → \"X2/Y2\" で分ける（新しい部屋 \"LDK-2\"）"
    );
    assert!(
        cmd(wall(xy(1.0, 2.0), json!("A")))
            .summary()
            .contains("新設候補の点 \"new-from\"")
    );
}

#[test]
fn resolved_summary_does_not_parse_wall_words_inside_room_names() {
    for with_wall in [false, true] {
        let mut input = split(xy(2000.0, 0.0), xy(2000.0, 4000.0));
        input["name"] = json!("寝室、壁 側");
        if !with_wall {
            input["wall"] = Value::Null;
        }
        let edited = apply_with_summary(BASE, &cmd(input)).unwrap();
        let extra_wall = if with_wall {
            "、壁 \"W1\" を足す"
        } else {
            ""
        };
        assert_eq!(
            edited.summary(),
            format!(
                "階 1F の部屋 \"LDK\" を \"P2\" → \"P4\" で分ける（新しい部屋 \"寝室、壁 側\"{extra_wall}）（点 \"P2\"・\"P4\" を足す）"
            )
        );
        assert_eq!(edited.added(), Some("寝室、壁 側"));
    }
}

#[test]
fn new_split_points_use_strict_contour_tolerance_and_fail_without_writing() {
    for (offset, ok) in [(0.0005, true), (0.001, false), (0.002, false)] {
        let input = cmd(split(xy(2000.0, offset), xy(2000.0, 4000.0)));
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("plan.gfp");
        std::fs::write(&path, BASE).unwrap();
        let result = store::update_with_change(&path, None, |text| {
            let edit = apply_with_summary(text, &input)?;
            let label = edit.summary().to_owned();
            Ok::<_, EditError>((
                edit.text,
                store::Change {
                    actor: store::Actor::Gui,
                    label,
                },
            ))
        });
        assert_eq!(result.is_ok(), ok, "offset={offset}: {result:?}");
        if ok {
            assert!(validate(&result.unwrap().text).unwrap().1.is_ok());
        } else {
            assert_eq!(std::fs::read_to_string(&path).unwrap(), BASE);
            assert!(store::history(&path).unwrap().entries.is_empty());
        }
    }
}

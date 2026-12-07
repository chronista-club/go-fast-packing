//! 設計記録: 部屋を分け、必要な壁を同じ編集結果に含める。
use cad_plan::edit::{Command, EditError, apply, apply_with_summary};
use cad_plan::{parse, store, validate};
use serde_json::{Value, json};

const ROOM: &str =
    "    room \"LDK\"  use=\"living\" { corners \"A\" \"B\" \"C\" \"D\"; }; // 部屋の注記\n";
const BASE: &str = r#"gfp version=1
building "家" {
  grid { x "X1" 0; x "X2" 2000; x "X3" 4000; y "Y1" 0; y "Y3" 4000; }
  floor "1F" level=0 height=2900 {
    point "A" x=0 y=0
    point "B" x=4000 y=0
    point "C" x=4000 y=4000
    point "D" x=0 y=4000
    point "E" x=2000 y=0
    point "F" x=2000 y=4000
    point "G" x=4000 y=2000
    point "inside" x=2000 y=2000
    point "outside" x=5000 y=0
    room "LDK"  use="living" { corners "A" "B" "C" "D"; }; // 部屋の注記
    // 寸法はそのまま
    dim from="A" to="B" offset=100
  }
}
"#;

fn input(from: &str, to: &str) -> Value {
    json!({"op":"split_room", "floor":"1F", "room":"LDK", "from":from,
        "to":to, "name":"LDK-2", "wall":null})
}
fn command(value: Value) -> Command {
    serde_json::from_value(value).expect("部屋分割のコマンドを読める")
}
fn checked(text: &str, value: Value) -> cad_plan::edit::AppliedEdit {
    let (_, before) = validate(text).unwrap();
    kdl::KdlDocument::parse_v2(text).expect("元のKDLは有効");
    let edited = apply_with_summary(text, &command(value)).unwrap();
    let (plan, report) = validate(&edited.text).unwrap();
    assert!(report.is_ok(), "{:?}", report.errors);
    assert!((report.floors[0].rooms_area_m2 - before.floors[0].rooms_area_m2).abs() < 1e-9);
    assert_eq!(plan.building.floors[0].rooms.len(), 2);
    assert_eq!(edited.added(), Some("LDK-2"));
    edited
}

#[test]
fn splits_corner_edge_and_mixed_endpoints_and_preserves_the_first_corner_side() {
    for (from, to, old, new) in [
        ("A", "C", vec!["A", "B", "C"], vec!["C", "D", "A"]),
        ("E", "F", vec!["A", "E", "F", "D"], vec!["E", "B", "C", "F"]),
        ("A", "G", vec!["A", "B", "G"], vec!["G", "C", "D", "A"]),
        ("E", "G", vec!["A", "E", "G", "C", "D"], vec!["E", "B", "G"]),
        (
            "X2/Y1",
            "X2/Y3",
            vec!["A", "X2/Y1", "X2/Y3", "D"],
            vec!["X2/Y1", "B", "C", "X2/Y3"],
        ),
    ] {
        let edited = checked(BASE, input(from, to));
        let plan = parse(&edited.text).unwrap();
        let rooms = &plan.building.floors[0].rooms;
        assert_eq!(rooms[0].name, "LDK");
        assert_eq!(rooms[0].corners, old, "{from} → {to}");
        assert_eq!(rooms[1].corners, new, "{from} → {to}");
        assert!(rooms.iter().all(|r| r.use_.as_deref() == Some("living")));
        assert_eq!(edited.text, checked(BASE, input(to, from)).text);
        assert_eq!(
            command(input(from, to)),
            serde_json::from_value(serde_json::to_value(command(input(from, to))).unwrap())
                .unwrap()
        );
    }
    let no_use = BASE.replace("  use=\"living\"", "");
    let edited = checked(&no_use, input("E", "F"));
    assert!(
        parse(&edited.text).unwrap().building.floors[0]
            .rooms
            .iter()
            .all(|r| r.use_.is_none())
    );
    let rotated = BASE.replace("\"A\" \"B\" \"C\" \"D\"", "\"B\" \"C\" \"D\" \"A\"");
    let edited = checked(&rotated, input("E", "F"));
    assert_eq!(
        parse(&edited.text).unwrap().building.floors[0].rooms[0].corners,
        ["B", "C", "F", "E"]
    );
    let clockwise = BASE.replace("\"A\" \"B\" \"C\" \"D\"", "\"A\" \"D\" \"C\" \"B\"");
    let edited = checked(&clockwise, input("E", "F"));
    assert_eq!(
        parse(&edited.text).unwrap().building.floors[0].rooms[0].corners,
        ["A", "D", "F", "E"]
    );
}

#[test]
fn optional_wall_is_added_once_with_global_numbering_and_resolved_summary() {
    let mut value = input("E", "F");
    value["wall"] = json!({"kind":"partition", "thickness":120});
    let text = BASE.replace(
        "    point \"inside\"",
        "    point \"W1\" x=1 y=1\n    point \"inside\"",
    );
    let edited = checked(&text, value.clone());
    let plan = parse(&edited.text).unwrap();
    assert_eq!(plan.building.floors[0].walls.len(), 1);
    let wall = &plan.building.floors[0].walls[0];
    assert_eq!(wall.name, "W2");
    assert_eq!(wall.from, "E");
    assert_eq!(wall.to, "F");
    assert_eq!(wall.thickness.0, 120.0);
    assert_eq!(wall.kind, cad_plan::WallKind::Partition);
    for word in ["LDK", "LDK-2", "E", "F", "W2", "足す"] {
        assert!(edited.summary().contains(word), "{}", edited.summary());
    }
    for (a, b) in [("E", "F"), ("F", "E"), ("X2/Y1", "X2/Y3")] {
        let wall = format!(
            "    wall \"Existing\" from=\"{a}\" to=\"{b}\" kind=\"partition\" thickness=100\n"
        );
        let text = BASE.replace(ROOM, &format!("{wall}{ROOM}"));
        let edited = checked(&text, value.clone());
        assert_eq!(
            parse(&edited.text).unwrap().building.floors[0].walls.len(),
            1
        );
        assert!(edited.text.contains(&wall));
        assert!(!edited.summary().contains("足す"));
    }
    value["name"] = json!("W1");
    let edited = apply_with_summary(BASE, &command(value)).unwrap();
    assert_eq!(edited.added(), Some("W1"));
    assert_eq!(
        parse(&edited.text).unwrap().building.floors[0].walls[0].name,
        "W2"
    );
    let no_wall = checked(BASE, input("E", "F"));
    assert!(
        parse(&no_wall.text).unwrap().building.floors[0]
            .walls
            .is_empty()
    );
}

#[test]
fn rejects_missing_ambiguous_and_invalid_input_without_changing_the_document() {
    for (from, to) in [
        ("A", "A"),
        ("A", "B"),
        ("A", "E"),
        ("E", "B"),
        ("inside", "F"),
        ("outside", "F"),
    ] {
        assert!(
            matches!(
                apply(BASE, &command(input(from, to))),
                Err(EditError::InvalidValue { .. })
            ),
            "{from} → {to}"
        );
    }
    for (key, val) in [
        ("floor", "missing"),
        ("room", "missing"),
        ("from", "missing"),
        ("to", "X9/Y3"),
    ] {
        let mut value = input("E", "F");
        value[key] = json!(val);
        assert!(matches!(
            apply(BASE, &command(value)),
            Err(EditError::NotFound { .. })
        ));
    }
    for name in ["", "  \t", "LDK"] {
        let mut value = input("E", "F");
        value["name"] = json!(name);
        assert!(matches!(
            apply(BASE, &command(value)),
            Err(EditError::InvalidValue { .. })
        ));
    }
    for wall in [
        json!({"kind":"other", "thickness":120}),
        json!({"kind":"partition", "thickness":0}),
        json!({"kind":"partition", "thickness":-1}),
    ] {
        let mut value = input("E", "F");
        value["wall"] = wall;
        assert!(matches!(
            apply(BASE, &command(value)),
            Err(EditError::InvalidValue { .. })
        ));
    }
    let same_edge = BASE.replace(
        "    point \"inside\"",
        "    point \"Edge2\" x=1000 y=0\n    point \"inside\"",
    );
    assert!(matches!(
        apply(&same_edge, &command(input("E", "Edge2"))),
        Err(EditError::InvalidValue { .. })
    ));
    for thickness in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut cmd = command(input("E", "F"));
        if let Command::SplitRoom { wall, .. } = &mut cmd {
            *wall = Some(cad_plan::edit::SplitWall {
                kind: "partition".into(),
                thickness,
            });
        }
        assert!(matches!(
            apply(BASE, &cmd),
            Err(EditError::InvalidValue { .. })
        ));
    }
    for text in [
        BASE.replace(ROOM, &format!("{ROOM}{ROOM}")),
        BASE.replace(
            "    point \"E\"",
            "    point \"E\" x=1 y=1\n    point \"E\"",
        ),
    ] {
        assert!(matches!(
            apply(&text, &command(input("E", "F"))),
            Err(EditError::Ambiguous { .. })
        ));
    }
}

#[test]
fn names_are_scoped_to_rooms_on_the_floor_and_escaped() {
    let text = BASE.replace("\n}\n", "\n  floor \"2F\" level=3000 height=2800 { room \"LDK-2\" { corners \"X1/Y1\" \"X3/Y1\" \"X3/Y3\"; } }\n}\n");
    checked(&text, input("E", "F"));
    for name in ["LDK-2", "部屋\"\\\n\0名"] {
        let mut value = input("E", "F");
        value["name"] = json!(name);
        let edited = apply_with_summary(BASE, &command(value)).unwrap();
        assert_eq!(edited.added(), Some(name));
        assert_eq!(
            parse(&edited.text).unwrap().building.floors[0].rooms[1].name,
            name
        );
    }
    let duplicate = BASE.replace(
        ROOM,
        &format!("{ROOM}    room \"LDK-2\" {{ corners \"A\" \"B\" \"C\"; }}\n"),
    );
    assert!(matches!(
        apply(&duplicate, &command(input("E", "F"))),
        Err(EditError::InvalidValue { .. })
    ));
}

#[test]
fn concave_room_rejects_outside_chords_and_boundary_touches_but_accepts_inside() {
    // U字の切欠きを横切る線は外。下の長方形を切り出す線は内。
    let text = r#"gfp version=1; building "家" { floor "1F" level=0 height=2900 {
point "A" x=0 y=0; point "B" x=6000 y=0; point "C" x=6000 y=6000;
point "D" x=4000 y=6000; point "E" x=4000 y=2000; point "F" x=2000 y=2000;
point "G" x=2000 y=6000; point "H" x=0 y=6000;
point "I" x=0 y=1000; point "J" x=6000 y=1000;
room "LDK" { corners "A" "B" "C" "D" "E" "F" "G" "H"; }
} }"#;
    for (from, to) in [("D", "G"), ("C", "H"), ("A", "C"), ("E", "F")] {
        assert!(
            matches!(
                apply(text, &command(input(from, to))),
                Err(EditError::InvalidValue { .. })
            ),
            "{from} → {to}"
        );
    }
    checked(text, input("I", "J"));
    checked(text, input("A", "E"));
}

#[test]
fn invalid_split_lines_are_distinguished_from_invalid_original_corners() {
    // L字: M→C は輪郭を横切り、Q→P は凹角Dに触れ、N→E は辺D→Eに沿う。
    let text = r#"gfp version=1; building "家" { floor "1F" level=0 height=2900 {
point "A" x=0 y=0; point "B" x=6000 y=0; point "C" x=6000 y=2000;
point "D" x=2000 y=2000; point "E" x=2000 y=6000; point "F" x=0 y=6000;
point "M" x=0 y=4000; point "Q" x=4000 y=0; point "P" x=0 y=4000; point "N" x=2000 y=0;
room "LDK" { corners "A" "B" "C" "D" "E" "F"; }
} }"#;
    assert!(validate(text).unwrap().1.is_ok());
    // 先に全ケースを実行し、三つとも表示文言を固定する。
    let errors: Vec<_> = [("M", "C"), ("Q", "P"), ("N", "E")]
        .map(|(from, to)| {
            apply(text, &command(input(from, to)))
                .unwrap_err()
                .to_string()
        })
        .into();
    assert_eq!(
        errors,
        vec![
            "値が不正: from/to（分割線が部屋の輪郭を横切るか、角・辺に重なる）";
            3
        ]
    );

    let broken = text.replace(
        "\"A\" \"B\" \"C\" \"D\" \"E\" \"F\"",
        "\"A\" \"A\" \"C\" \"D\" \"E\" \"F\"",
    );
    assert_eq!(
        apply(&broken, &command(input("M", "C")))
            .unwrap_err()
            .to_string(),
        "値が不正: corners（面積0、自己交差、または重なった点）"
    );
}

#[test]
fn contour_and_existing_wall_use_point_tolerance_not_the_one_mm_segment_tolerance() {
    for (offset, ok) in [(0.0005, true), (0.001, false), (0.002, false), (0.5, false)] {
        let text = BASE.replace("x=2000 y=0", &format!("x=2000 y={offset}"));
        let result = apply(&text, &command(input("E", "F")));
        assert_eq!(result.is_ok(), ok, "offset {offset}: {result:?}");
        if let Ok(text) = result {
            assert!(validate(&text).unwrap().1.is_ok());
        }
    }
    let text = BASE.replace(
        "    point \"inside\"",
        "    point \"Alias\" x=0.0005 y=0\n    point \"inside\"",
    );
    assert!(matches!(
        apply(&text, &command(input("A", "Alias"))),
        Err(EditError::InvalidValue { .. })
    ));
    let edited = checked(&text, input("Alias", "C"));
    assert_eq!(
        parse(&edited.text).unwrap().building.floors[0].rooms[0].corners,
        ["A", "B", "C"]
    );
    let text = BASE.replace("    point \"inside\"", "    point \"NearE\" x=2000.0005 y=0\n    point \"NearF\" x=2000.0005 y=4000\n    wall \"Old\" from=\"NearF\" to=\"NearE\" kind=\"partition\" thickness=100\n    point \"inside\"");
    let mut value = input("E", "F");
    value["wall"] = json!({"kind":"partition", "thickness":120});
    let edited = checked(&text, value);
    assert_eq!(
        parse(&edited.text).unwrap().building.floors[0].walls.len(),
        1
    );
}

#[test]
fn local_edit_preserves_comments_formatting_other_floors_and_elevation_references() {
    for newline in ["\n", "\r\n", "\r"] {
        let room = "    room \"LDK\"  use=\"living\" {\n      // corners の注記\n      corners \"A\" /* a */ \"B\" /* b */ \"C\" /* c */ \"D\"; // 輪の注記\n    }; // 部屋の注記\n";
        let text = BASE
            .replace(ROOM, room)
            .replace(
                "  grid {",
                "  floor \"2F\" level=3000 height=2800 {}\n  grid {",
            )
            .replace('\n', newline);
        let edited = apply(&text, &command(input("A", "C"))).unwrap();
        for comment in [
            "/* a */",
            "/* b */",
            "/* c */",
            "// 輪の注記",
            "// 部屋の注記",
            "// corners の注記",
        ] {
            assert_eq!(edited.matches(comment).count(), 1, "{comment}");
        }
        let before = text.split("    room").next().unwrap();
        let after = text.split("    // 寸法").nth(1).unwrap();
        assert!(edited.starts_with(before) && edited.ends_with(after));
        if newline == "\r\n" {
            assert!(!edited.replace("\r\n", "").contains('\n'));
        }
        assert!(validate(&edited).unwrap().1.is_ok());
    }
    let sample = include_str!("fixtures/sample-house.gfp");
    let block = cad_plan::unfold::unfold(&parse(sample).unwrap(), "1F", "LDK", 2400.0)
        .unwrap()
        .block;
    let text = sample.replace("        dim ", &format!("{block}\n        dim "));
    let edited = apply(&text, &command(input("X2/Y1", "X2/Y3"))).unwrap();
    let old = parse(&text).unwrap();
    let new = parse(&edited).unwrap();
    assert!(validate(&edited).unwrap().1.is_ok());
    assert_eq!(
        serde_json::to_value(&old.building.floors[0].elevations).unwrap(),
        serde_json::to_value(&new.building.floors[0].elevations).unwrap()
    );
}

#[test]
fn one_history_undo_restores_both_room_and_wall_and_redo_reapplies_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plan.gfp");
    std::fs::write(&path, BASE).unwrap();
    let mut value = input("E", "F");
    value["wall"] = json!({"kind":"partition", "thickness":120});
    let cmd = command(value);
    let saved = store::update_with_change(&path, Some(&store::version_of(BASE)), |text| {
        let edit = apply_with_summary(text, &cmd)?;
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
    assert_eq!(saved.history.entries.len(), 2); // baseline + 1操作
    assert_eq!(
        parse(&saved.text).unwrap().building.floors[0].walls.len(),
        1
    );
    assert_eq!(store::undo(&path, Some(&saved.version)).unwrap().text, BASE);
    assert_eq!(store::redo(&path, None).unwrap().text, saved.text);
}

#[test]
fn compact_rooms_are_inserted_locally_without_introducing_newlines() {
    for terminator in ["", ";"] {
        let prefix = r#"gfp version=1; building "家" { floor "1F" level=0 height=2900 { point "A" x=0 y=0; point "B" x=4000 y=0; point "C" x=4000 y=4000; point "D" x=0 y=4000; "#;
        let text = format!(
            "{prefix}room \"LDK\" {{ corners \"A\" \"B\" \"C\" \"D\"; }}{terminator} }} }}"
        );
        let edited = checked(&text, input("A", "C"));
        assert!(edited.text.starts_with(prefix));
        assert!(edited.text.ends_with(" } }"));
        assert!(!edited.text.contains(['\n', '\r']));
        assert!(edited.text.contains("; room \"LDK-2\""));
    }
}

//! 設計記録 / spec 16 REQ-PLAN-018: 数値入力の直接編集。対象以外のバイトを保持する。
use cad_plan::edit::{Axis, Command, EditError, apply};
use cad_plan::{geometry::floor_geometry, parse};

const SAMPLE: &str = include_str!("fixtures/sample-house.gfp");

fn point(floor: &str, x: f64, y: f64) -> Command {
    Command::MovePoint {
        floor: floor.into(),
        name: "P1".into(),
        x,
        y,
    }
}
fn grid(axis: Axis, name: &str, at: f64) -> Command {
    Command::MoveGrid {
        axis,
        name: name.into(),
        at,
    }
}
fn opening(at: Option<f64>, width: Option<f64>) -> Command {
    Command::SetOpening {
        floor: "1F".into(),
        name: "D1".into(),
        at,
        width,
    }
}
fn wall(thickness: Option<f64>, kind: Option<&str>) -> Command {
    Command::SetWall {
        floor: "1F".into(),
        name: "W1".into(),
        thickness,
        kind: kind.map(Into::into),
    }
}

#[test]
fn sample_changes_only_requested_values_and_parses() {
    for (command, before, after) in [
        (
            point("1F", 4600.125, 2800.0),
            "point \"P1\" x=4550 y=2730",
            "point \"P1\" x=4600.125 y=2800",
        ),
        (
            grid(Axis::X, "X3", 3650.5),
            "x \"X3\" 3640",
            "x \"X3\" 3650.5",
        ),
        (
            opening(Some(1400.125), Some(800.0)),
            "at=1365 width=780",
            "at=1400.125 width=800",
        ),
        (
            wall(Some(125.5), Some("exterior")),
            "kind=\"partition\" thickness=120",
            "kind=\"exterior\" thickness=125.5",
        ),
    ] {
        let actual = apply(SAMPLE, &command).unwrap();
        assert_eq!(actual, SAMPLE.replacen(before, after, 1));
        parse(&actual).unwrap();
    }
    let p = parse(&apply(SAMPLE, &point("1F", 4600.125, 2800.0)).unwrap()).unwrap();
    assert_eq!(
        (
            p.building.floors[0].points[0].x.0,
            p.building.floors[0].points[0].y.0
        ),
        (4600.125, 2800.0)
    );
    let p = parse(&apply(SAMPLE, &opening(Some(1400.125), Some(800.0))).unwrap()).unwrap();
    assert_eq!(
        (
            p.building.floors[0].doors[0].at.0,
            p.building.floors[0].doors[0].width.0
        ),
        (1400.125, 800.0)
    );
    let p = parse(&apply(SAMPLE, &wall(Some(125.5), Some("exterior"))).unwrap()).unwrap();
    assert_eq!(p.building.floors[0].walls[4].thickness.0, 125.5);
    assert_eq!(
        p.building.floors[0].walls[4].kind,
        cad_plan::WallKind::Exterior
    );
}

const ODD: &str = "// 注釈\r\ngfp version=1\r\nbuilding \"家\" {\r\n grid { x \"X3\" /* 位置 */ 3640; y \"Y1\" 0; }\r\n floor \"1F\" height=2900 level=0 {\r\n  /- point \"P1\" x=9 y=9\r\n  point \"P1\" y = 2 /* 中 */ x=1 // 末尾\r\n  wall \"W1\" to=\"P1\" kind=\"partition\" from=\"X3/Y1\" // 厚さは省略\r\n  door \"D1\" width=700 wall=\"W1\" height=2000 at=1000;\r\n }\r\n floor \"2F\" level=3000 height=2600 { point \"P1\" x=1 y=2; }\r\n}\r\n";

#[test]
fn comments_crlf_order_and_other_floors_are_verbatim() {
    for (command, before, after) in [
        (
            point("1F", 1.0, 3.125),
            "y = 2 /* 中 */ x=1",
            "y = 3.125 /* 中 */ x=1",
        ),
        (
            point("2F", 7.0, 2.0),
            "point \"P1\" x=1 y=2;",
            "point \"P1\" x=7 y=2;",
        ),
        (
            grid(Axis::X, "X3", 3600.0),
            "/* 位置 */ 3640",
            "/* 位置 */ 3600",
        ),
        (opening(Some(1100.0), None), "at=1000;", "at=1100;"),
        (
            wall(Some(123.0), None),
            "from=\"X3/Y1\" //",
            "from=\"X3/Y1\" thickness=123 //",
        ),
    ] {
        assert_eq!(
            apply(ODD, &command).unwrap(),
            ODD.replacen(before, after, 1)
        );
    }
    parse(&apply(ODD, &wall(Some(123.0), None)).unwrap()).unwrap();
}

#[test]
fn grid_moves_geometry_on_every_floor() {
    let text = "gfp version=1\nbuilding \"家\" {\n grid { x \"X3\" 100; y \"Y1\" 0; }\n floor \"1F\" level=0 height=2900 { point \"P\" x=200 y=0; wall \"W\" from=\"X3/Y1\" to=\"P\" thickness=10 kind=\"partition\"; }\n floor \"2F\" level=3000 height=2600 { point \"P\" x=200 y=0; wall \"W\" from=\"X3/Y1\" to=\"P\" thickness=10 kind=\"partition\"; }\n}\n";
    let updated = parse(&apply(text, &grid(Axis::X, "X3", 125.0)).unwrap()).unwrap();
    assert_eq!(
        updated.building.grid.as_ref().unwrap().x[0].position.0,
        125.0
    );
    for name in ["1F", "2F"] {
        let old = floor_geometry(&parse(text).unwrap(), name).unwrap();
        let new = floor_geometry(&updated, name).unwrap();
        assert_ne!(
            serde_json::to_value(old).unwrap()["walls"],
            serde_json::to_value(new).unwrap()["walls"]
        );
    }
}

#[test]
fn errors_distinguish_missing_duplicate_invalid_empty_and_no_change() {
    assert!(matches!(
        apply(SAMPLE, &point("missing", 1.0, 2.0)),
        Err(EditError::NotFound { .. })
    ));
    let duplicate = SAMPLE.replace(
        "point \"P1\" x=4550 y=2730",
        "point \"P1\" x=1 y=2; point \"P1\" x=3 y=4",
    );
    assert!(matches!(
        apply(&duplicate, &point("1F", 1.0, 2.0)),
        Err(EditError::Ambiguous { .. })
    ));
    for cmd in [
        point("1F", f64::NAN, 0.0),
        grid(Axis::Y, "Y1", f64::INFINITY),
        opening(None, Some(0.0)),
        wall(Some(-1.0), None),
        wall(None, Some("unknown")),
    ] {
        assert!(
            matches!(apply(SAMPLE, &cmd), Err(EditError::InvalidValue { .. })),
            "{cmd:?}"
        );
    }
    for cmd in [opening(None, None), wall(None, None)] {
        assert!(matches!(apply(SAMPLE, &cmd), Err(EditError::EmptyCommand)));
    }
    for cmd in [
        point("1F", 4550.0, 2730.0),
        grid(Axis::Y, "Y1", 0.0),
        opening(None, Some(780.0)),
        wall(Some(120.0), Some("partition")),
    ] {
        assert!(
            matches!(apply(SAMPLE, &cmd), Err(EditError::NoChange)),
            "{cmd:?}"
        );
    }
}

#[test]
fn command_json_and_summary_use_tool_terms_and_exact_values() {
    let cmd: Command =
        serde_json::from_str(r#"{"op":"move_grid","axis":"x","name":"X3","at":3640.125}"#).unwrap();
    assert_eq!(cmd, grid(Axis::X, "X3", 3640.125));
    assert_eq!(serde_json::to_value(&cmd).unwrap()["axis"], "x");
    assert!(cmd.summary().contains("3640.125"));
    assert_eq!(
        point("1F", 4600.0, 2730.0).summary(),
        "階 1F の point \"P1\" を x=4600 y=2730 へ"
    );
}

#[test]
fn semantic_no_op_keeps_original_spelling_and_finite_extremes_round_trip() {
    let text = SAMPLE.replace("x=4550 y=2730", "x=4_550 y=2730.0");
    assert!(matches!(
        apply(&text, &point("1F", 4550.0, 2730.0)),
        Err(EditError::NoChange)
    ));
    assert_eq!(
        apply(&text, &point("1F", 4550.0, 2731.0)).unwrap(),
        text.replace("y=2730.0", "y=2731")
    );
    for value in [
        f64::MAX,
        -f64::MAX,
        f64::MIN_POSITIVE,
        f64::from_bits(1),
        0.12345678901234568,
    ] {
        let new = apply(SAMPLE, &point("1F", value, 2730.0)).unwrap();
        assert_eq!(parse(&new).unwrap().building.floors[0].points[0].x.0, value);
    }
}

#[test]
fn target_scopes_reject_ambiguity_and_window_is_editable() {
    let duplicate_floor = SAMPLE.replace(
        "floor \"1F\" level=0",
        "floor \"1F\" level=3000 height=2900; floor \"1F\" level=0",
    );
    assert!(matches!(
        apply(&duplicate_floor, &point("1F", 1.0, 2.0)),
        Err(EditError::Ambiguous { .. })
    ));
    let duplicate_grid = SAMPLE.replace("x \"X3\" 3640", "x \"X3\" 3640; x \"X3\" 4000");
    assert!(matches!(
        apply(&duplicate_grid, &grid(Axis::X, "X3", 1.0)),
        Err(EditError::Ambiguous { .. })
    ));
    let duplicate_opening = SAMPLE.replace("\"AW1\"", "\"D1\"");
    assert!(matches!(
        apply(&duplicate_opening, &opening(Some(1.0), None)),
        Err(EditError::Ambiguous { .. })
    ));
    let cmd = Command::SetOpening {
        floor: "1F".into(),
        name: "AW1".into(),
        at: Some(1850.0),
        width: Some(1660.5),
    };
    let new = apply(SAMPLE, &cmd).unwrap();
    assert_eq!(
        new,
        SAMPLE.replace("at=1820 width=1650", "at=1850 width=1660.5")
    );
    let window = &parse(&new).unwrap().building.floors[0].windows[0];
    assert_eq!((window.at.0, window.width.0), (1850.0, 1660.5));
}

#[test]
fn raw_names_slashdash_and_omitted_properties_keep_comments() {
    let text = "gfp version=1\nbuilding \"家\" { floor #\"1F\"# level=0 height=2900 {\n wall #\"W1\"# from=\"A\" to=\"B\" /- thickness=9 /* 注 */ /- { wall \"W1\" thickness=5; }\n } }\n";
    assert_eq!(
        apply(text, &wall(Some(123.0), Some("partition"))).unwrap(),
        text.replace(
            "to=\"B\" /-",
            "to=\"B\" thickness=123 kind=\"partition\" /-"
        )
    );
    assert!(matches!(
        apply(
            &SAMPLE.replace("version=1", "version=99"),
            &point("1F", 1.0, 2.0)
        ),
        Err(EditError::Document(_))
    ));
    assert!(matches!(
        apply("not { kdl", &point("1F", 1.0, 2.0)),
        Err(EditError::Document(_))
    ));
}

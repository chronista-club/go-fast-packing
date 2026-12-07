//! 設計記録: 開口の新設・削除は既存の本文を保持する。
//! 設計記録: 追加結果から確定名を受け取る。
use cad_plan::edit::{Command, EditError, apply};
use cad_plan::{geometry::floor_geometry, svg::render_floor, validate};
use serde_json::{Value, json};

const SAMPLE: &str = include_str!("fixtures/sample-house.gfp");
const LAST: &str =
    "        window \"AW1\" wall=\"EW-S\" at=1820 width=1650 height=2000 sill=0 kind=\"sliding\"\n";

fn add(kind: &str) -> Value {
    json!({"op":"add_opening", "floor":"1F", "kind":kind,
        "wall":"W1", "at":3000, "width":780, "height":2000})
}
fn command(value: Value) -> Command {
    serde_json::from_value(value).expect("開口コマンドを読める")
}
fn remove(name: &str) -> Command {
    command(json!({"op":"remove_opening", "floor":"1F", "name":name}))
}

#[test]
fn added_returns_the_resolved_name_only_for_additions() {
    use cad_plan::edit::apply_with_summary;

    for (kind, explicit, expected) in [
        ("door", None, "D2"),
        ("window", None, "AW2"),
        ("door", Some("扉\"\\\n名"), "扉\"\\\n名"),
    ] {
        let mut input = add(kind);
        if let Some(name) = explicit {
            input["name"] = json!(name);
        }
        let edited = apply_with_summary(SAMPLE, &command(input)).unwrap();
        assert_eq!(edited.added(), Some(expected));
        let removed = apply_with_summary(&edited.text, &remove(edited.added().unwrap())).unwrap();
        assert_eq!(removed.added(), None);
        assert_eq!(removed.text, SAMPLE);
    }
    for input in [
        json!({"op":"move_point", "floor":"1F", "name":"P1", "x":4600, "y":2800}),
        json!({"op":"move_grid", "axis":"x", "name":"X1", "at":10}),
        json!({"op":"set_opening", "floor":"1F", "name":"D1", "width":800}),
        json!({"op":"set_wall", "floor":"1F", "name":"W1", "thickness":110}),
    ] {
        assert_eq!(
            apply_with_summary(SAMPLE, &command(input)).unwrap().added(),
            None
        );
    }
}

#[test]
fn add_door_and_window_change_one_line_and_render_then_remove() {
    for (kind, name, extra) in [("door", "D2", ""), ("window", "AW2", " sill=700")] {
        let mut input = add(kind);
        if kind == "window" {
            input["height"] = json!(1200);
            input["sill"] = json!(700);
        }
        let cmd = command(input);
        let line = format!(
            "        {kind} \"{name}\" wall=\"W1\" at=3000 width=780 height={}{}\n",
            if kind == "window" { 1200 } else { 2000 },
            extra
        );
        let actual = apply(SAMPLE, &cmd).unwrap();
        assert_eq!(actual, SAMPLE.replace(LAST, &format!("{LAST}{line}")));
        let (plan, report) = validate(&actual).unwrap();
        assert!(report.is_ok(), "{:?}", report.errors);
        assert!(
            floor_geometry(&plan, "1F")
                .unwrap()
                .openings
                .iter()
                .any(|o| o.name == name)
        );
        assert!(
            render_floor(&plan, "1F")
                .unwrap()
                .contains(&format!("data-name=\"{name}\""))
        );
        let removed = apply(&actual, &remove(name)).unwrap();
        assert_eq!(removed, SAMPLE);
        let (plan, report) = validate(&removed).unwrap();
        assert!(report.is_ok());
        assert!(
            !render_floor(&plan, "1F")
                .unwrap()
                .contains(&format!("data-name=\"{name}\""))
        );
    }
}

#[test]
fn names_use_smallest_free_number_across_the_document_and_explicit_names_escape() {
    let with_underlay = SAMPLE.replace(
        "        point \"P1\"",
        "        underlay \"D2\" page=1 mm-per-pt=1 origin-x=0 origin-y=0\n        point \"P1\"",
    );
    cad_plan::parse(&with_underlay).unwrap();
    assert!(
        apply(&with_underlay, &command(add("door")))
            .unwrap()
            .contains("door \"D2\""),
        "下図のファイル名は要素名ではない"
    );
    let text = SAMPLE.replace("\"P1\"", "\"D2\"").replace("    grid {", "    floor \"2F\" level=3000 height=2900 { point \"D4\" x=0 y=0; point \"AW2\" x=1 y=1; }\n    grid {");
    assert!(
        apply(&text, &command(add("door")))
            .unwrap()
            .contains("door \"D3\"")
    );
    assert!(
        apply(&text, &command(add("window")))
            .unwrap()
            .contains("window \"AW3\"")
    );
    for name in ["D1", "AW1", "D2", "D4", "X1", "1F", "青葉邸", "W1", "LDK"] {
        let mut input = add("door");
        input["name"] = json!(name);
        assert!(
            matches!(
                apply(&text, &command(input)),
                Err(EditError::InvalidValue { .. })
            ),
            "{name}"
        );
    }
    let name = "扉 \"南\" \\ 新設";
    let mut input = add("door");
    input["name"] = json!(name);
    let actual = apply(SAMPLE, &command(input)).unwrap();
    let (plan, report) = validate(&actual).unwrap();
    assert!(report.is_ok());
    assert_eq!(plan.building.floors[0].doors[1].name, name);
    assert_eq!(apply(&actual, &remove(name)).unwrap(), SAMPLE);
}

#[test]
fn insertion_without_openings_follows_last_wall_and_ignores_commented_nodes() {
    let text = "gfp version=1\r\nbuilding \"家\" { floor \"1F\" level=0 height=2900 {\r\n\twall \"W1\" from=\"A\" to=\"B\" // 壁\r\n\r\n\t/- door \"D1\" wall=\"W1\" at=0 width=1 height=1\r\n\t// 部屋\r\n\troom \"R\" { corners \"A\" \"B\" \"C\"; }\r\n} }\r\n";
    let actual = apply(text, &command(add("door"))).unwrap();
    assert_eq!(
        actual,
        text.replace(
            "// 壁\r\n",
            "// 壁\r\n\tdoor \"D1\" wall=\"W1\" at=3000 width=780 height=2000\r\n"
        )
    );
    assert_eq!(apply(&actual, &remove("D1")).unwrap(), text);
}

#[test]
fn deletion_preserves_surrounding_comments_blank_lines_and_other_floors() {
    for ending in ["\n", "\r\n"] {
        let line = "  door #\"D1\"# wall=\"W1\" at=3000 width=780 height=2000";
        for (suffix, retained) in [("", ""), (" // 末尾", "  // 末尾"), (";", "")] {
            let text = format!("gfp version=1\nbuilding \"家\" {{\n floor \"1F\" level=0 height=2900 {{\n\n  // 前\n{line}{suffix}\n\n  // 後\n }}\n floor \"2F\" level=3000 height=2900 {{ door \"D1\" wall=\"W\" at=1 width=1 height=1; }}\n}}\n").replace('\n', ending);
            let actual = apply(&text, &remove("D1")).unwrap();
            let expected = text.replace(
                &format!("{line}{suffix}{ending}"),
                &if retained.is_empty() {
                    String::new()
                } else {
                    format!("{retained}{ending}")
                },
            );
            assert_eq!(actual, expected);
        }
    }
    let text = "gfp version=1; building \"家\" { floor \"1F\" level=0 height=2900 { /*前*/ door \"D1\" wall=\"W\" at=1 width=1 height=1; /*後*/ window \"AW1\" wall=\"W\" at=2 width=1 height=1; }; }";
    assert_eq!(
        apply(text, &remove("D1")).unwrap(),
        text.replace("door \"D1\" wall=\"W\" at=1 width=1 height=1;", "")
    );
    let text = "gfp version=1; building \"家\" { floor \"1F\" level=0 height=2900 { door \"D1\" wall=\"W\" at=1 width=1 height=1 /*末尾*/; window \"AW1\" wall=\"W\" at=2 width=1 height=1; }; }";
    let expected = text.replace(
        "door \"D1\" wall=\"W\" at=1 width=1 height=1 /*末尾*/;",
        "/*末尾*/",
    );
    assert_eq!(apply(text, &remove("D1")).unwrap(), expected);
    cad_plan::parse(&expected).unwrap();
    // コメント化した属性は削除対象の行に属する。別の有効ノードへ復活させない。
    let text = "gfp version=1\nbuilding \"家\" { floor \"1F\" level=0 height=2900 {\n  door \"D1\" wall=\"W\" at=1 width=1 height=1 /- width=99 // 残す注記\n} }\n";
    let expected =
        "gfp version=1\nbuilding \"家\" { floor \"1F\" level=0 height=2900 {\n  // 残す注記\n} }\n";
    assert_eq!(apply(text, &remove("D1")).unwrap(), expected);
}

#[test]
fn compact_document_and_escaped_names_round_trip_without_injection() {
    let text = "gfp version=1; building \"家\" { floor \"1F\" level=0 height=2900 { wall \"W1\" from=\"A\" to=\"B\" kind=\"partition\" thickness=120; } }";
    for name in [
        "通常",
        "quote\"\\\n\t\r",
        "nul\0and\u{1}\u{7f}",
        "x; door evil",
        "it's a door",
    ] {
        let mut input = add("door");
        input["name"] = json!(name);
        let actual = apply(text, &command(input)).unwrap();
        let plan = cad_plan::parse(&actual).unwrap();
        assert_eq!(plan.building.floors[0].doors.len(), 1);
        assert_eq!(plan.building.floors[0].doors[0].name, name);
        assert_eq!(apply(&actual, &remove(name)).unwrap(), text);
    }
}

#[test]
fn removing_inline_nodes_keeps_the_line_ending_and_leading_block_comment() {
    let door = "door \"D3\" wall=\"W1\" at=3000 width=780 height=2000";
    let window = "window \"AW1\" wall=\"W1\" at=3000 width=780 height=2000";
    for newline in ["\n", "\r\n", "\r"] {
        let text = format!("gfp version=1\nbuilding \"家\" {{ floor \"1F\" level=0 height=2900 {{\n        door \"D2\" wall=\"W1\" at=1000 width=780 height=2000; {window}\n        /* 塊 */ {door}\n    }} }}\n").replace('\n', newline);
        assert_eq!(
            apply(&text, &remove("AW1")).unwrap(),
            text.replace(window, "")
        );
        assert_eq!(apply(&text, &remove("D3")).unwrap(), text.replace(door, ""));
    }
}

#[test]
fn add_then_remove_is_byte_exact_with_semicolons_and_without_final_newline() {
    let wall = "wall \"W1\" from=\"A\" to=\"B\" kind=\"partition\" thickness=120";
    let door = "door \"D1\" wall=\"W1\" at=1000 width=780 height=2000";
    let added = "door \"D2\" wall=\"W1\" at=3000 width=780 height=2000";
    for ending in ["", "\n", "\r\n", "\r"] {
        for (body, after) in [
            (
                format!(" {wall}; {door} "),
                format!(" {wall}; {door}; {added} "),
            ),
            (
                format!(" {wall}; {door}; "),
                format!(" {wall}; {door}; {added}; "),
            ),
            (
                format!("\n    {wall};\n    {door};\n"),
                format!("\n    {wall};\n    {door};\n    {added};\n"),
            ),
            (
                format!("\n    {wall};  \n    {door};  \n"),
                format!("\n    {wall};  \n    {door};  \n    {added};\n"),
            ),
            (
                format!("\n    {wall};\n    {door}; // 末尾\n"),
                format!("\n    {wall};\n    {door}; // 末尾\n    {added};\n"),
            ),
            (
                format!(" {wall}; {door} /* 注記 */ "),
                format!(" {wall}; {door} /* 注記 */; {added} "),
            ),
        ] {
            let (body, after) = if !ending.is_empty() {
                (body.replace('\n', ending), after.replace('\n', ending))
            } else {
                (body, after)
            };
            let text = format!(
                "gfp version=1; building \"家\" {{ floor \"1F\" level=0 height=2900 {{ {body} }} }}{ending}"
            );
            let actual = apply(&text, &command(add("door"))).unwrap();
            let expected = format!(
                "gfp version=1; building \"家\" {{ floor \"1F\" level=0 height=2900 {{ {after} }} }}{ending}"
            );
            assert_eq!(actual, expected, "追加直後: {body:?}/{ending:?}");
            cad_plan::parse(&actual).unwrap();
            assert_eq!(
                apply(&actual, &remove("D2")).unwrap(),
                text,
                "{body:?}/{ending:?}"
            );
        }
    }
}

#[test]
fn non_finite_opening_dimensions_are_rejected() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for field in ["at", "width", "height", "sill"] {
            let mut cmd = command(add("window"));
            if let Command::AddOpening {
                at,
                width,
                height,
                sill,
                ..
            } = &mut cmd
            {
                match field {
                    "at" => *at = value,
                    "width" => *width = value,
                    "height" => *height = value,
                    _ => *sill = Some(value),
                }
            }
            assert!(
                matches!(apply(SAMPLE, &cmd), Err(EditError::InvalidValue { .. })),
                "{field}/{value}"
            );
        }
    }
}

#[test]
fn bad_input_and_missing_or_ambiguous_targets_are_errors() {
    for (key, value) in [
        ("sill", json!(0)),
        ("width", json!(0)),
        ("height", json!(-1)),
        ("name", json!("")),
    ] {
        let mut input = add("door");
        input[key] = value;
        assert!(
            matches!(
                apply(SAMPLE, &command(input)),
                Err(EditError::InvalidValue { .. })
            ),
            "{key}"
        );
    }
    let mut window = add("window");
    window["sill"] = json!(-1);
    assert!(matches!(
        apply(SAMPLE, &command(window)),
        Err(EditError::InvalidValue { .. })
    ));
    for field in ["floor", "wall"] {
        let mut input = add("door");
        input[field] = json!("missing");
        assert!(matches!(
            apply(SAMPLE, &command(input)),
            Err(EditError::NotFound { .. })
        ));
    }
    assert!(matches!(
        apply(SAMPLE, &remove("missing")),
        Err(EditError::NotFound { .. })
    ));
    let mut missing_floor = json!({"op":"remove_opening", "floor":"missing", "name":"D1"});
    assert!(matches!(
        apply(SAMPLE, &command(missing_floor.take())),
        Err(EditError::NotFound { .. })
    ));
    let duplicate = SAMPLE.replace("\"AW1\"", "\"D1\"");
    assert!(matches!(
        apply(&duplicate, &remove("D1")),
        Err(EditError::Ambiguous { .. })
    ));
    let duplicate = SAMPLE.replace("wall \"W2\"", "wall \"W1\"");
    assert!(matches!(
        apply(&duplicate, &command(add("door"))),
        Err(EditError::Ambiguous { .. })
    ));
}

#[test]
fn out_of_bounds_and_overlapping_openings_are_validation_errors_after_edit() {
    for (at, message) in [(0, "はみ出す"), (1365, "重なっている")] {
        let mut input = add("door");
        input["at"] = json!(at);
        let actual = apply(SAMPLE, &command(input)).unwrap();
        let (_, report) = validate(&actual).unwrap();
        assert!(
            report.errors.iter().any(|e| e.message.contains(message)),
            "{:?}",
            report.errors
        );
    }
}

#[test]
fn json_round_trips_both_commands_and_rejects_unknown_kind() {
    let mut window = add("window");
    window["sill"] = json!(700);
    window["name"] = json!("新窓");
    for input in [
        add("door"),
        window,
        json!({"op":"remove_opening", "floor":"1F", "name":"AW1"}),
    ] {
        let cmd = command(input);
        assert_eq!(
            serde_json::from_value::<Command>(serde_json::to_value(&cmd).unwrap()).unwrap(),
            cmd
        );
    }
    assert!(serde_json::from_value::<Command>(add("other")).is_err());
}

#[test]
fn resolved_summaries_and_saved_history_use_the_actual_name_and_kind() {
    use cad_plan::{
        edit::apply_with_summary,
        store::{self, Actor, Change},
    };
    let cmd = command(add("door"));
    let edited = apply_with_summary(SAMPLE, &cmd).unwrap();
    assert_eq!(
        edited.summary(),
        "階 1F に door \"D2\" を壁 \"W1\" の at=3000 width=780 で足す"
    );
    assert_eq!(edited.text, apply(SAMPLE, &cmd).unwrap());
    let deleted = apply_with_summary(SAMPLE, &remove("AW1")).unwrap();
    assert_eq!(deleted.summary(), "階 1F の window \"AW1\" を消す");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plan.gfp");
    std::fs::write(&path, SAMPLE).unwrap();
    let saved = store::update_with_change(&path, Some(&store::version_of(SAMPLE)), |text| {
        let edited = apply_with_summary(text, &cmd)?;
        let change = Change {
            actor: Actor::Gui,
            label: edited.summary().into(),
        };
        Ok::<_, EditError>((edited.text, change))
    })
    .unwrap();
    assert_eq!(
        saved.history.entries.last().unwrap().label,
        edited.summary()
    );
    assert_eq!(saved.text, edited.text);
    let index = path.with_extension("history").join("index.kdl");
    let before = std::fs::read(&index).unwrap();
    let conflict = store::update_with_change(
        &path,
        Some(&store::version_of(SAMPLE)),
        |_| -> Result<(String, Change), String> { panic!("期待版が違えば編集しない") },
    );
    assert!(matches!(
        conflict,
        Err(store::UpdateError::Store(
            store::StoreError::Conflict { .. }
        ))
    ));
    let error = store::update_with_change(&path, Some(&saved.version), |_| {
        Err::<(String, Change), _>("検証に失敗")
    });
    assert!(matches!(error, Err(store::UpdateError::Edit("検証に失敗"))));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), saved.text);
    assert_eq!(std::fs::read(&index).unwrap(), before);
    assert_eq!(
        store::undo(&path, Some(&saved.version)).unwrap().text,
        SAMPLE
    );
    assert_eq!(store::redo(&path, None).unwrap().text, edited.text);
}

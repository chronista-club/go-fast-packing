//! 設計記録 / spec 40: 描画先によらない見た目の解決と文字の書式。
#[path = "common/floor_cases.rs"]
mod floor_cases;
use cad_plan::display_list::{
    Command, DisplayList, Draw, Layer, Length, ResolveError, ResolvedStyle, Shape, Style,
    SvgMetadata, TextRun, format_text_runs,
};

fn list(commands: Vec<Command>) -> DisplayList {
    DisplayList {
        floor: "1F".into(),
        view_box: [0.0, 0.0, 100.0, 100.0],
        origin: [0.0, 100.0],
        mm_per_px: 10.0,
        font_family: "sans-serif".into(),
        elements: vec![],
        commands,
    }
}
fn draw(shape: Shape, style: Vec<Style>) -> Command {
    Command::Draw(Draw {
        layer: Layer::Labels,
        source: Some(7),
        shape,
        style,
        svg_metadata: SvgMetadata::default(),
    })
}
fn line(style: Vec<Style>) -> Command {
    draw(
        Shape::Line {
            from: [1.0, 2.0],
            to: [3.0, 4.0],
        },
        style,
    )
}
fn group(style: Vec<Style>) -> Command {
    Command::BeginGroup {
        layer: Layer::Rooms,
        style,
    }
}
fn text(runs: Vec<TextRun>, style: Vec<Style>) -> Command {
    draw(
        Shape::Text {
            at: [3.0, 4.0],
            runs,
            rotation: None,
        },
        style,
    )
}
fn fill(color: &str) -> Style {
    Style::Fill(Some(color.into()))
}
fn stroke(color: &str) -> Style {
    Style::Stroke(Some(color.into()))
}
fn mm(n: f64) -> Length {
    Length::DrawingMm(n)
}

#[test]
fn initial_style_shape_reference_and_order_are_explicit() {
    let list = list(vec![
        line(vec![]),
        draw(Shape::Point { at: [2.0, 3.0] }, vec![]),
        line(vec![]),
    ]);
    let items = list.resolved_items().unwrap();
    assert_eq!(items.len(), 2, "Pointは非描画なので省く");
    assert_eq!(
        items.iter().map(|i| i.command_index).collect::<Vec<_>>(),
        [0, 2]
    );
    assert_eq!(items[0].top_level_group, None);
    assert_eq!(items[0].source, Some(7));
    assert_eq!(items[0].layer, Layer::Labels);
    let Command::Draw(draw) = &list.commands[0] else {
        panic!()
    };
    assert!(std::ptr::eq(items[0].shape, &draw.shape));
    assert_eq!(
        items[0].style,
        ResolvedStyle {
            fill: Some([0, 0, 0]),
            fill_opacity: 1.0,
            stroke: None,
            stroke_width: mm(1.0),
            dash: vec![],
            opacity: 1.0,
            font_size: None,
            text_anchor_middle: false,
        }
    );
}

#[test]
fn inheritance_overrides_nested_groups_and_siblings_resolve_without_leaking() {
    let list = list(vec![
        group(vec![
            fill("#abc"),
            Style::FillOpacity(0.6),
            stroke("white"),
            Style::StrokeWidth(mm(12.0)),
            Style::Dash(vec![mm(8.0), mm(4.0)]),
            Style::Opacity(0.5),
            Style::FontSize(mm(240.0)),
            Style::TextAnchorMiddle,
        ]),
        line(vec![]),
        group(vec![
            fill("#123456"),
            Style::Opacity(0.2),
            Style::FontSize(mm(300.0)),
        ]),
        line(vec![
            Style::Stroke(None),
            Style::Dash(vec![]),
            Style::FillOpacity(0.9),
            Style::Opacity(0.4),
            Style::StrokeWidth(mm(18.0)),
        ]),
        // 同じ属性の最後の指定を使うのはresolverの約束。重複属性のSVGは不正なXMLになる。
        line(vec![
            fill("white"),
            Style::Opacity(0.9),
            Style::Opacity(0.8),
        ]),
        Command::EndGroup,
        line(vec![]),
        Command::EndGroup,
        line(vec![]),
    ]);
    let before = serde_json::to_value(&list).unwrap();
    let items = list.resolved_items().unwrap();
    let parent = ResolvedStyle {
        fill: Some([170, 187, 204]),
        fill_opacity: 0.6,
        stroke: Some([255, 255, 255]),
        stroke_width: mm(12.0),
        dash: vec![mm(8.0), mm(4.0)],
        opacity: 0.5,
        font_size: Some(mm(240.0)),
        text_anchor_middle: true,
    };
    assert_eq!(items[0].style, parent);
    let child = &items[1].style;
    assert_eq!(child.fill, Some([18, 52, 86]));
    assert_eq!(child.fill_opacity, 0.9);
    assert_eq!(child.stroke, None);
    assert_eq!(child.stroke_width, mm(18.0));
    assert!(child.dash.is_empty());
    assert_eq!(child.font_size, Some(mm(300.0)));
    assert!(child.text_anchor_middle);
    assert!((child.opacity - 0.04).abs() < 1e-12);
    assert_eq!(items[2].style.fill, Some([255, 255, 255]));
    assert_eq!(items[2].style.stroke, parent.stroke);
    assert_eq!(items[2].style.dash, parent.dash);
    assert!(
        (items[2].style.opacity - 0.08).abs() < 1e-12,
        "同じ項目のopacityは最後の指定だけ"
    );
    assert_eq!(items[3].style, parent, "EndGroupで親へ戻る");
    assert_eq!(items[4].style.fill, Some([0, 0, 0]));
    assert_eq!(items[4].style.opacity, 1.0);
    assert_eq!(
        serde_json::to_value(&list).unwrap(),
        before,
        "導出で元のリストを変えない"
    );
}

#[test]
fn top_level_group_numbers_keep_empty_groups_nested_groups_and_ungrouped_items_distinct() {
    let list = list(vec![
        line(vec![]),
        group(vec![]),
        line(vec![]),
        group(vec![]),
        line(vec![]),
        Command::EndGroup,
        Command::EndGroup,
        line(vec![]),
        group(vec![]),
        Command::EndGroup,
        group(vec![]),
        line(vec![]),
        Command::EndGroup,
        line(vec![]),
    ]);
    let items = list.resolved_items().unwrap();
    assert_eq!(
        items
            .iter()
            .map(|i| (i.command_index, i.top_level_group))
            .collect::<Vec<_>>(),
        [
            (0, None),
            (2, Some(0)),
            (4, Some(0)),
            (7, None),
            (11, Some(2)),
            (13, None)
        ]
    );
}

#[test]
fn colors_cover_emitted_hex_and_names_and_reject_unknown_values() {
    for (value, expected) in [
        ("#abc", [170, 187, 204]),
        ("#AbC", [170, 187, 204]),
        ("#123456", [18, 52, 86]),
        ("#ABCDEF", [171, 205, 239]),
        ("white", [255, 255, 255]),
        ("black", [0, 0, 0]),
        (" WHITE ", [255, 255, 255]),
    ] {
        let list = list(vec![line(vec![fill(value), stroke(value)])]);
        let items = list.resolved_items().unwrap();
        assert_eq!(items[0].style.fill, Some(expected), "{value}");
        assert_eq!(items[0].style.stroke, Some(expected), "{value}");
    }
    for value in [
        "#ab",
        "#abcd",
        "#12345g",
        "unknown",
        "",
        "rgb(1,2,3)",
        "#あいう",
    ] {
        assert!(
            matches!(
                list(vec![line(vec![fill(value)])]).resolved_items(),
                Err(ResolveError::UnsupportedColor { command: 0, .. })
            ),
            "{value}"
        );
    }
    assert_eq!(
        list(vec![line(vec![Style::Fill(None)])])
            .resolved_items()
            .unwrap()[0]
            .style
            .fill,
        None
    );
}

#[test]
fn opacity_is_clamped_per_element_before_multiplication() {
    let list = list(vec![
        group(vec![Style::Opacity(2.0)]),
        line(vec![Style::Opacity(0.5), Style::FillOpacity(-0.5)]),
        line(vec![Style::Opacity(-1.0)]),
        Command::EndGroup,
    ]);
    let items = list.resolved_items().unwrap();
    assert_eq!(items[0].style.opacity, 0.5);
    assert_eq!(items[0].style.fill_opacity, 0.0);
    assert_eq!(items[1].style.opacity, 0.0);
    assert!(matches!(
        super_invalid_opacity().resolved_items(),
        Err(ResolveError::InvalidOpacity { command: 0, value }) if value.is_nan()
    ));
}
fn super_invalid_opacity() -> DisplayList {
    list(vec![line(vec![Style::Opacity(f64::NAN)])])
}

#[test]
fn invalid_styles_identify_the_command_containing_the_property() {
    for property in [
        fill("unknown"),
        stroke("#nope"),
        Style::Opacity(f64::NAN),
        Style::FillOpacity(f64::INFINITY),
    ] {
        for in_group in [false, true] {
            let mut commands = vec![
                draw(Shape::Point { at: [0.0, 0.0] }, vec![]),
                group(vec![]),
                line(vec![]),
                if in_group {
                    group(vec![property.clone()])
                } else {
                    line(vec![property.clone()])
                },
            ];
            if in_group {
                commands.push(Command::EndGroup);
            }
            commands.push(Command::EndGroup);
            let list = list(commands);
            let error = list.resolved_items().unwrap_err();
            assert!(
                error.to_string().contains("command 3"),
                "{property:?}: {error}"
            );
            match (&property, error) {
                (
                    Style::Fill(Some(expected)) | Style::Stroke(Some(expected)),
                    ResolveError::UnsupportedColor { command, value },
                ) => {
                    assert_eq!(command, 3, "省かれるPointやgroupも数えたcommand添字");
                    assert_eq!(&value, expected);
                }
                (
                    Style::Opacity(expected) | Style::FillOpacity(expected),
                    ResolveError::InvalidOpacity { command, value },
                ) => {
                    assert_eq!(command, 3);
                    if expected.is_nan() {
                        assert!(value.is_nan());
                    } else {
                        assert_eq!(value, *expected);
                    }
                }
                (_, error) => panic!("違う種類のエラー: {error}"),
            }
        }
    }
}

#[test]
fn unbalanced_groups_and_unsized_text_report_errors() {
    assert!(matches!(
        list(vec![Command::EndGroup]).resolved_items(),
        Err(ResolveError::UnbalancedGroup { .. })
    ));
    assert!(matches!(
        list(vec![group(vec![]), line(vec![])]).resolved_items(),
        Err(ResolveError::UnbalancedGroup { .. })
    ));
    assert!(matches!(
        list(vec![text(vec!["字".into()], vec![])]).resolved_items(),
        Err(ResolveError::MissingFontSize { command: 0 })
    ));
    let list = list(vec![
        group(vec![Style::FontSize(mm(240.0))]),
        text(vec!["字".into()], vec![]),
        Command::EndGroup,
    ]);
    assert_eq!(
        list.resolved_items().unwrap()[0].style.font_size,
        Some(mm(240.0))
    );
}

#[test]
fn text_formatting_preserves_literals_fixed_decimals_and_dimension_rounding_before_xml_escaping() {
    let runs = vec![
        "室 & <\" / ".into(),
        TextRun::Fixed {
            value: 1.2,
            decimals: 2,
        },
        " ㎡ / ".into(),
        TextRun::Dimension { mm: 0.5 },
        " / ".into(),
        TextRun::Dimension { mm: -0.5 },
    ];
    assert_eq!(format_text_runs(&runs), "室 & <\" / 1.20 ㎡ / 1 / -1");
    assert_eq!(format_text_runs(&[]), "");
    let list = list(vec![text(runs, vec![Style::FontSize(mm(240.0))])]);
    let svg = cad_plan::svg::render_display_list(&list).unwrap();
    assert!(svg.contains(">室 &amp; &lt;&quot; / 1.20 ㎡ / 1 / -1</text>"));
}

#[test]
fn every_fixture_color_and_text_resolves_including_the_nan_sketch() {
    let mut cases = floor_cases::cases();
    cases.push((
        "sketch-nan".into(),
        cad_plan::parse(include_str!("fixtures/sketch-nan.gfp")).unwrap(),
        None,
    ));
    for (name, plan, underlay) in cases {
        for floor in &plan.building.floors {
            let list =
                cad_plan::display_list::floor_display_list(&plan, &floor.name, underlay.as_ref())
                    .unwrap();
            let items = list
                .resolved_items()
                .unwrap_or_else(|e| panic!("{name}/{}: {e}", floor.name));
            let expected_count = list
                .commands
                .iter()
                .filter(
                    |c| matches!(c, Command::Draw(d) if !matches!(d.shape, Shape::Point { .. })),
                )
                .count();
            assert_eq!(items.len(), expected_count);
            let svg = cad_plan::svg::render_display_list(&list).unwrap();
            for item in items {
                if let Shape::Text { runs, .. } = item.shape {
                    let escaped = format_text_runs(runs)
                        .replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;")
                        .replace('"', "&quot;");
                    assert!(svg.contains(&format!(">{escaped}</text>")));
                    assert!(item.style.font_size.is_some());
                }
            }
        }
    }
}

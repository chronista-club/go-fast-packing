//! 表示リストを描画の入力に写す部分の性質。GPU は使わない。

use cad_plan::display_list::{
    Command, DisplayList, Draw, Layer, Length, Shape, Style, SvgMetadata, floor_display_list,
};
use cad_render::adapter::{self, Unsupported};
use cad_render::scene;

fn fixture() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../cad-plan/tests/fixtures/sample-house.gfp");
    std::fs::read_to_string(path).expect("fixture を読めない")
}

fn sample() -> DisplayList {
    let plan = cad_plan::parse(&fixture()).expect("fixture を解釈できない");
    floor_display_list(&plan, "1F", None).unwrap()
}

/// 最初の線の終点の x を書き換える。書き換えた描画命令の番号を返す。
fn set_first_line_end(list: &mut DisplayList, x: f64) -> usize {
    for (index, command) in list.commands.iter_mut().enumerate() {
        if let Command::Draw(draw) = command
            && let Shape::Line { to, .. } = &mut draw.shape
        {
            to[0] = x;
            return index;
        }
    }
    panic!("fixture に線が無い");
}

#[test]
fn a_display_list_with_a_non_finite_number_is_refused() {
    assert!(adapter::drawing(&sample()).is_ok());

    // 無限大、NaN、単精度に収まらない大きさ、扱える上限（1,000 km）を超える大きさ。
    // どれも、何番目の描画かを添えて断る。
    for x in [f64::INFINITY, f64::NAN, 1e300, 2e9] {
        let mut list = sample();
        let index = set_first_line_end(&mut list, x);
        match adapter::drawing(&list) {
            Err(Unsupported::OutOfRange { command }) => assert_eq!(command, index),
            other => panic!("x = {x} を断らなかった: {:?}", other.map(|d| d.items.len())),
        }
    }

    // 表示範囲が数でないとき、大きすぎるとき、大きさが負のときも断る。
    for (index, value) in [(2, f64::INFINITY), (3, 2e9), (0, f64::NAN), (2, -100.0)] {
        let mut list = sample();
        list.view_box[index] = value;
        assert!(matches!(adapter::drawing(&list), Err(Unsupported::ViewBox)));
    }
}

/// 表示リストの終わりに、描画を 1 つ足す。
fn push(list: &mut DisplayList, shape: Shape, style: Vec<Style>) {
    list.commands.push(Command::Draw(Draw {
        layer: Layer::Sketch,
        source: None,
        shape,
        style,
        svg_metadata: SvgMetadata::default(),
    }));
}

#[test]
fn shapes_and_lengths_that_cannot_be_drawn_yet_are_refused() {
    // 下図の画像。
    let mut list = sample();
    push(
        &mut list,
        Shape::Image {
            at: [0.0, 0.0],
            size: [100.0, 100.0],
            png: Vec::new(),
        },
        vec![],
    );
    assert!(matches!(adapter::drawing(&list), Err(Unsupported::Image)));

    // 図面 mm 以外の長さ（線の太さ、破線、文字の大きさ）。
    let line = || Shape::Line {
        from: [0.0, 0.0],
        to: [100.0, 0.0],
    };
    let stroke = || Style::Stroke(Some("#222".into()));
    for style in [
        vec![stroke(), Style::StrokeWidth(Length::ScreenPx(1.0))],
        vec![stroke(), Style::Dash(vec![Length::PaperMm(2.0)])],
        vec![stroke(), Style::FontSize(Length::PaperMm(3.0))],
    ] {
        let mut list = sample();
        push(&mut list, line(), style.clone());
        assert!(
            matches!(adapter::drawing(&list), Err(Unsupported::Length(_))),
            "{style:?}"
        );
    }
}

#[test]
fn colors_opacity_and_arc_direction_are_carried_over() {
    let mut list = sample();
    let [ox, oy, ..] = list.view_box;
    push(
        &mut list,
        Shape::Polygon {
            points: vec![[ox, oy], [ox + 100.0, oy], [ox + 100.0, oy + 100.0]],
        },
        vec![
            Style::Fill(Some("#336699".into())),
            Style::Stroke(Some("#ff0000".into())),
            Style::FillOpacity(0.5),
            Style::Opacity(0.5),
        ],
    );
    for clockwise in [true, false] {
        push(
            &mut list,
            Shape::Arc {
                from: [ox + 100.0, oy],
                to: [ox, oy + 100.0],
                radius: 100.0,
                clockwise,
            },
            vec![Style::Stroke(Some("#222".into()))],
        );
    }
    let drawing = adapter::drawing(&list).unwrap();
    let [polygon, first, second] = &drawing.items[drawing.items.len() - 3..] else {
        panic!("足した 3 つが無い");
    };
    // 塗りの不透明度は、塗りの不透明度 × 要素の不透明度。線は要素の不透明度。
    assert_eq!(polygon.paint.fill, Some([0.2, 0.4, 0.6, 0.25]));
    assert_eq!(polygon.paint.stroke, Some([1.0, 0.0, 0.0, 0.5]));
    // 座標は、表示範囲の左上を原点にする。
    assert_eq!(
        polygon.shape,
        scene::Shape::Polygon {
            points: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]]
        }
    );
    // 円弧の回る向きは、そのまま渡す。
    let direction = |item: &scene::Item| match item.shape {
        scene::Shape::Arc { clockwise, .. } => clockwise,
        _ => panic!("円弧でない"),
    };
    assert!(direction(first));
    assert!(!direction(second));
}

#[test]
fn a_plan_with_an_infinite_coordinate_is_refused_before_any_geometry_is_built() {
    // 通り芯の位置に無限大を書いた図面文書。通り芯は破線なので、直す前は素片を作る計算が終わらなかった。
    let text = fixture().replace(r#"x "X5" 7280"#, r#"x "X5" #inf"#);
    assert!(text.contains("#inf"), "fixture の書き換えが効いていない");
    let Ok(plan) = cad_plan::parse(&text) else {
        // 図面文書の側で断るようになったら、ここまで届かない。
        return;
    };
    let Ok(list) = floor_display_list(&plan, "1F", None) else {
        return;
    };
    match adapter::drawing(&list) {
        Err(Unsupported::OutOfRange { .. } | Unsupported::ViewBox) => {}
        Err(other) => panic!("別の理由で断った: {other}"),
        Ok(drawing) => panic!(
            "無限大の座標がある図を断らなかった（描画 {} 件）",
            drawing.items.len()
        ),
    }
}

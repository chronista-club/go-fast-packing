//! GPU で実際に描いて確かめる。GPU の無い環境（CI など）では飛ばすので、出荷前に Mac で走らせる。

use cad_render::camera::Camera;
use cad_render::gpu::{OFFSCREEN_FORMAT, Renderer, headless, render_to_rgba};
use cad_render::scene::{Drawing, Item, Paint, Shape, build};
use cad_render::text::Font;
use cad_render::{adapter, scene};

const WHITE: [f64; 4] = [1.0, 1.0, 1.0, 1.0];
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn renderer() -> Option<Renderer> {
    let Some((device, queue)) = headless() else {
        eprintln!("GPU が無いので飛ばす");
        return None;
    };
    Some(Renderer::new(device, queue, OFFSCREEN_FORMAT))
}

/// 1 mm = 1 px で描く。
fn render(renderer: &mut Renderer, drawing: &Drawing) -> (Vec<u8>, u32, u32) {
    let uploaded = renderer.upload(&build(drawing));
    let (w, h) = (drawing.size[0] as u32, drawing.size[1] as u32);
    let camera = Camera::fit(drawing.size, [w as f32, h as f32]);
    (
        render_to_rgba(renderer, &uploaded, camera, w, h, WHITE),
        w,
        h,
    )
}

fn red(image: &(Vec<u8>, u32, u32), x: u32, y: u32) -> u8 {
    image.0[((y * image.1 + x) * 4) as usize]
}

fn stroke(width: f32) -> Paint {
    Paint {
        fill: None,
        stroke: Some(BLACK),
        stroke_width: width,
        ..Paint::default()
    }
}

#[test]
fn a_line_is_fully_dark_inside_and_stops_at_its_ends() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    // 幅 4 px の横線を、x = 20 から 80 まで。
    let image = render(
        &mut renderer,
        &Drawing {
            size: [100.0, 40.0],
            items: vec![Item {
                group: 0,
                shape: Shape::Line {
                    from: [20.0, 20.0],
                    to: [80.0, 20.0],
                },
                paint: stroke(4.0),
            }],
        },
    );
    assert!(
        red(&image, 50, 19) < 8,
        "線の中は線の色そのもの: {}",
        red(&image, 50, 19)
    );
    assert!(red(&image, 50, 20) < 8);
    assert_eq!(red(&image, 50, 16), 255, "幅の外は紙の色");
    assert_eq!(red(&image, 50, 23), 255);
    // 端を切り落とす: 始点の手前と終点の先には出ない。
    assert_eq!(red(&image, 17, 20), 255);
    assert_eq!(red(&image, 82, 20), 255);
    assert!(red(&image, 21, 20) < 8);
    assert!(red(&image, 78, 20) < 8);
}

#[test]
fn a_thin_line_never_gets_thinner_than_one_pixel() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    // 幅 0.05 px 相当の線でも、1 px の線として見える。
    let image = render(
        &mut renderer,
        &Drawing {
            size: [100.0, 40.0],
            items: vec![Item {
                group: 0,
                shape: Shape::Line {
                    from: [10.0, 20.5],
                    to: [90.0, 20.5],
                },
                paint: stroke(0.05),
            }],
        },
    );
    assert!(red(&image, 50, 20) < 8, "{}", red(&image, 50, 20));
}

#[test]
fn an_open_path_stops_at_its_ends_and_its_joints_are_filled() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    // 幅 8 px の折れ線。(20,20) から右へ (60,20)、そこから下へ (60,35)。
    let image = render(
        &mut renderer,
        &Drawing {
            size: [100.0, 60.0],
            items: vec![Item {
                group: 0,
                shape: Shape::Polyline {
                    points: vec![[20.0, 20.0], [60.0, 20.0], [60.0, 35.0]],
                },
                paint: stroke(8.0),
            }],
        },
    );
    // 開いた端は切り落とす: 始点の手前と終点の先には出ない（SVG と同じ）。
    assert_eq!(red(&image, 17, 20), 255, "始点の手前に出ている");
    assert_eq!(red(&image, 60, 38), 255, "終点の先に出ている");
    assert!(red(&image, 22, 20) < 8);
    assert!(red(&image, 60, 33) < 8);
    // 継ぎ目は丸めて埋める: 角の外側にすき間ができない。
    assert!(red(&image, 62, 18) < 8, "角の外側 {}", red(&image, 62, 18));
}

#[test]
fn a_filled_polygon_is_covered_and_later_groups_draw_on_top() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let square = |x: f32, color: [f32; 4], group: u32| Item {
        group,
        shape: Shape::Polygon {
            points: vec![[x, 10.0], [x + 40.0, 10.0], [x + 40.0, 30.0], [x, 30.0]],
        },
        paint: Paint {
            fill: Some(color),
            ..Paint::default()
        },
    };
    let image = render(
        &mut renderer,
        &Drawing {
            size: [100.0, 40.0],
            items: vec![
                square(10.0, BLACK, 0),
                // 半分重なる白い四角。後の group が上に描かれる。
                square(30.0, [1.0, 1.0, 1.0, 1.0], 1),
            ],
        },
    );
    assert!(red(&image, 20, 20) < 8);
    assert_eq!(red(&image, 40, 20), 255, "重なった所は後の group の色");
    assert_eq!(red(&image, 5, 20), 255);
}

#[test]
fn text_is_centered_on_its_anchor_and_follows_its_rotation() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let Some(font) = Font::system() else {
        eprintln!("フォントが無いので飛ばす");
        return;
    };
    renderer.set_font(font);
    let text = |rotation_deg: f32| Drawing {
        size: [400.0, 400.0],
        items: vec![Item {
            group: 0,
            shape: Shape::Text {
                at: [200.0, 200.0],
                text: "1820".into(),
                rotation_deg,
            },
            paint: Paint {
                fill: Some(BLACK),
                font_size: 60.0,
                anchor_middle: true,
                ..Paint::default()
            },
        }],
    };
    // 墨のある範囲（x の最小・最大、y の最小・最大）。
    let ink = |image: &(Vec<u8>, u32, u32)| {
        let (mut x0, mut x1, mut y0, mut y1) = (u32::MAX, 0, u32::MAX, 0);
        for y in 0..image.2 {
            for x in 0..image.1 {
                if red(image, x, y) < 128 {
                    (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
                }
            }
        }
        (x0 as f32, x1 as f32, y0 as f32, y1 as f32)
    };
    let (x0, x1, y0, y1) = ink(&render(&mut renderer, &text(0.0)));
    assert!(x1 > x0, "文字が描かれている");
    assert!(
        ((x0 + x1) / 2.0 - 200.0).abs() < 6.0,
        "幅の中央が基準点: {x0}..{x1}"
    );
    assert!(
        y1 <= 202.0 && y0 > 140.0,
        "数字はベースラインの上に載る: {y0}..{y1}"
    );
    assert!(x1 - x0 > y1 - y0, "横書きは横に長い");
    // -90 度（下から上へ読む向き）。縦に長くなり、基準点の左側に来る。
    let (x0, x1, y0, y1) = ink(&render(&mut renderer, &text(-90.0)));
    assert!(y1 - y0 > x1 - x0, "回すと縦に長い: {x0}..{x1} / {y0}..{y1}");
    assert!(((y0 + y1) / 2.0 - 200.0).abs() < 6.0, "長さの中央が基準点");
    assert!(
        x1 <= 202.0 && x0 > 140.0,
        "ベースラインは基準点を通る縦の線: {x0}..{x1}"
    );
}

/// 今の経路（SVG を resvg で画像にしたもの）と、線と塗りが同じ絵になることを確かめる。
/// 文字はフォントが違うので除く。
/// GPU の絵と、SVG を resvg で画像にした絵の違い。
struct Difference {
    /// 大きく違う画素（どれかの色が 64 を超えて違う）の数。
    far: u64,
    /// その割合（%）。
    far_percent: f64,
    /// 差の平均（0〜255）。
    mean: f64,
}

/// 表示リストを、GPU と SVG の両方で同じ大きさの画像にして比べる。文字はフォントが違うので除く。
/// SVG は 1 px = 10 mm の 2 倍で画像にする。
fn difference_from_svg(
    renderer: &mut Renderer,
    list: &cad_plan::display_list::DisplayList,
    drawing: &Drawing,
) -> Difference {
    let svg: String = cad_plan::svg::render_display_list(list)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with("<text"))
        .collect::<Vec<_>>()
        .join("\n");
    let reference = cad_plan::svg::render_png(&svg).unwrap();
    let reference = resvg::tiny_skia::Pixmap::decode_png(&reference).unwrap();
    let (w, h) = (reference.width(), reference.height());
    let uploaded = renderer.upload(&scene::build(drawing));
    let camera = Camera::fit(drawing.size, [w as f32, h as f32]);
    let image = render_to_rgba(renderer, &uploaded, camera, w, h, WHITE);
    let (mut far, mut sum) = (0u64, 0u64);
    for (a, b) in image.chunks(4).zip(reference.data().chunks(4)) {
        let d = (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0);
        sum += d as u64;
        far += u64::from(d > 64);
    }
    let n = (w * h) as f64;
    Difference {
        far,
        far_percent: far as f64 / n * 100.0,
        mean: sum as f64 / n,
    }
}

fn fixture(file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../cad-plan/tests/fixtures")
        .join(file);
    std::fs::read_to_string(path).expect("fixture を読めない")
}

#[test]
fn lines_and_fills_match_the_svg_rendering() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let sample = fixture("sample-house.gfp");
    // 通り芯の間が 400 mm の図面。通り芯の丸（半径 320）が重なり、後の丸の塗りが前の丸の縁を隠す。
    let close_grid = sample.replace("x \"X2\" 1820\n", "x \"X2\" 1820\n        x \"X2a\" 2220\n");
    assert_ne!(close_grid, sample, "fixture の書き換えが効いていない");
    for (name, text, floor) in [
        ("sample-house", sample.clone(), "1F"),
        ("display-details", fixture("display-details.gfp"), "1F"),
        ("display-details", fixture("display-details.gfp"), "2F"),
        ("mixed-room-use", fixture("mixed-room-use.gfp"), "1F"),
        ("sample-house + 狭い通り芯", close_grid, "1F"),
    ] {
        let plan = cad_plan::parse(&text).expect("fixture を解釈できない");
        let list = cad_plan::display_list::floor_display_list(&plan, floor, None).unwrap();
        let drawing = adapter::drawing(&list).unwrap();
        let d = difference_from_svg(&mut renderer, &list, &drawing);
        eprintln!(
            "{name} {floor}: 大きく違う画素 {} 個 ({:.4}%)、平均の差 {:.4}",
            d.far, d.far_percent, d.mean
        );
        // 実測は 0.003% と 0.05。線の濃さを半分にする誤りでは 0.19% と 0.34 になる。
        assert!(
            d.far_percent < 0.03,
            "{name} {floor}: 大きく違う画素 {:.4}%",
            d.far_percent
        );
        assert!(d.mean < 0.15, "{name} {floor}: 平均の差 {:.4}", d.mean);
    }
}

/// 白い紙の上に、決まった形だけを置いた表示リスト。
fn sheet(
    shapes: Vec<(
        cad_plan::display_list::Shape,
        Vec<cad_plan::display_list::Style>,
    )>,
) -> cad_plan::display_list::DisplayList {
    use cad_plan::display_list::{Command, Draw, Layer, Shape, Style, SvgMetadata};
    let plan = cad_plan::parse(&fixture("sample-house.gfp")).unwrap();
    let mut list = cad_plan::display_list::floor_display_list(&plan, "1F", None).unwrap();
    let draw = |shape, style| {
        Command::Draw(Draw {
            layer: Layer::Sketch,
            source: None,
            shape,
            style,
            svg_metadata: SvgMetadata::default(),
        })
    };
    list.commands = vec![draw(
        Shape::Background,
        vec![Style::Fill(Some("white".into()))],
    )];
    list.commands
        .extend(shapes.into_iter().map(|(shape, style)| draw(shape, style)));
    list
}

#[test]
fn arcs_turn_the_same_way_as_in_the_svg() {
    use cad_plan::display_list::{Length, Shape, Style};
    let Some(mut renderer) = renderer() else {
        return;
    };
    let thick = || {
        vec![
            Style::Fill(None),
            Style::Stroke(Some("#222".into())),
            Style::StrokeWidth(Length::DrawingMm(40.0)),
        ]
    };
    let quarter = |x: f64, clockwise: bool| Shape::Arc {
        from: [x + 2000.0, 1000.0],
        to: [x, 3000.0],
        radius: 2000.0,
        clockwise,
    };
    let list = sheet(vec![
        (quarter(0.0, true), thick()),
        (quarter(3000.0, false), thick()),
        // 半径が弦の半分より短い円弧。SVG は半円になるまで半径を広げる。
        (
            Shape::Arc {
                from: [1000.0, 5000.0],
                to: [3000.0, 5000.0],
                radius: 500.0,
                clockwise: true,
            },
            thick(),
        ),
    ]);
    let drawing = adapter::drawing(&list).unwrap();
    let same = difference_from_svg(&mut renderer, &list, &drawing);
    eprintln!(
        "円弧: 大きく違う画素 {} 個、平均の差 {:.4}",
        same.far, same.mean
    );
    assert!(
        same.far < 150,
        "円弧が SVG と合わない: 大きく違う画素 {} 個",
        same.far
    );
    // 回る向きを逆にすると、大きく違う絵になる（この比べ方で、向きの誤りが見つかる）。
    let mut mirrored = drawing.clone();
    for item in &mut mirrored.items {
        if let scene::Shape::Arc { clockwise, .. } = &mut item.shape {
            *clockwise = !*clockwise;
        }
    }
    let other = difference_from_svg(&mut renderer, &list, &mirrored);
    eprintln!(
        "円弧（向きを逆にしたとき）: 大きく違う画素 {} 個",
        other.far
    );
    assert!(
        other.far > 2000,
        "向きを逆にしても差が出ない: {} 個",
        other.far
    );
}

#[test]
fn a_later_fill_hides_the_earlier_outline_it_covers_in_the_same_group() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    // 白く塗って縁を引いた丸を、同じ group の中で重ねる（通り芯の記号と同じ形）。
    let bubble = |x: f32| Item {
        group: 0,
        shape: Shape::Circle {
            center: [x, 50.0],
            radius: 30.0,
        },
        paint: Paint {
            fill: Some([1.0, 1.0, 1.0, 1.0]),
            stroke: Some(BLACK),
            stroke_width: 4.0,
            ..Paint::default()
        },
    };
    let image = render(
        &mut renderer,
        &Drawing {
            size: [200.0, 100.0],
            items: vec![bubble(70.0), bubble(110.0)],
        },
    );
    // 前の丸の右端 (100, 50) は、後の丸の中。後の丸の塗りに隠れる。
    assert_eq!(
        red(&image, 100, 50),
        255,
        "前の丸の縁が、後の塗りの上に出ている"
    );
    // 後の丸の左端 (80, 50) は、前の丸の中。後から描くので見える。
    assert!(red(&image, 80, 50) < 8, "{}", red(&image, 80, 50));
    // 重なっていない所の縁は、どちらも見える。
    assert!(red(&image, 40, 50) < 8);
    assert!(red(&image, 140, 50) < 8);
}

/// 画素の色（赤、緑、青）。
fn rgb(image: &(Vec<u8>, u32, u32), x: u32, y: u32) -> [u8; 3] {
    let at = ((y * image.1 + x) * 4) as usize;
    [image.0[at], image.0[at + 1], image.0[at + 2]]
}

fn label(text: &str, x: f32, color: [f32; 4]) -> Item {
    Item {
        group: 0,
        shape: Shape::Text {
            at: [x, 150.0],
            text: text.into(),
            rotation_deg: 0.0,
        },
        paint: Paint {
            fill: Some(color),
            font_size: 120.0,
            ..Paint::default()
        },
    }
}

#[test]
fn a_later_text_is_drawn_over_an_earlier_text_of_another_color() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let Some(font) = Font::system() else {
        eprintln!("フォントが無いので飛ばす");
        return;
    };
    renderer.set_font(font);
    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const GRAY: [f32; 4] = [0.5, 0.5, 0.5, 1.0];
    // 遠くに灰の「■」。同じ場所に、黒の「●」、その後に赤の「■」。同じ group。
    // 文字を種類ごとにまとめて描くだけだと、赤の「■」は灰の「■」と一緒に先に描かれ、黒の「●」の下に回る。
    let image = render(
        &mut renderer,
        &Drawing {
            size: [400.0, 300.0],
            items: vec![
                label("■", 10.0, GRAY),
                label("●", 200.0, BLACK),
                label("■", 200.0, RED),
            ],
        },
    );
    // 2 つの文字が重なる所。後から描く赤が上に来る。
    assert_eq!(rgb(&image, 260, 100), [255, 0, 0]);
    // 遠くの灰の文字も描かれている。
    let [r, g, b] = rgb(&image, 70, 100);
    assert!(r == g && g == b && (100..160).contains(&r), "{r} {g} {b}");
}

#[test]
fn a_drawing_uploaded_before_a_font_change_is_drawn_without_its_text() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (Some(first), Some(second)) = (Font::system(), Font::system()) else {
        eprintln!("フォントが無いので飛ばす");
        return;
    };
    renderer.set_font(first);
    let drawing = Drawing {
        size: [400.0, 300.0],
        items: vec![
            label("居間和室", 10.0, BLACK),
            Item {
                group: 0,
                shape: Shape::Line {
                    from: [10.0, 250.0],
                    to: [390.0, 250.0],
                },
                paint: stroke(6.0),
            },
        ],
    };
    let camera = Camera::fit(drawing.size, [400.0, 300.0]);
    let old = renderer.upload(&build(&drawing));
    let dark = |image: &[u8]| image.chunks(4).filter(|p| p[0] < 128).count();
    let before = dark(&render_to_rgba(&renderer, &old, camera, 400, 300, WHITE));
    // フォントを替え、別の図を送る。前の図の文字は、前のフォントの輪郭を指したままになる。
    renderer.set_font(second);
    let _other = renderer.upload(&build(&Drawing {
        size: [400.0, 300.0],
        items: vec![label("a", 10.0, BLACK)],
    }));
    // 前の図を描いても落ちない。文字は描かず、線は描く。
    let after = dark(&render_to_rgba(&renderer, &old, camera, 400, 300, WHITE));
    let line_only = 380 * 6;
    assert!(
        before > line_only + 2000,
        "文字と線が描かれている: {before}"
    );
    assert!(
        (after as i64 - line_only as i64).abs() < 200,
        "フォントを替えた後は線だけ: {after}"
    );
    // 図を送り直せば、文字も戻る。
    let again = renderer.upload(&build(&drawing));
    let restored = dark(&render_to_rgba(&renderer, &again, camera, 400, 300, WHITE));
    assert_eq!(restored, before);
}

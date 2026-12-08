use cad_render::camera::Camera;
use cad_render::scene::{Drawing, Geometry, Item, Paint, Shape, build};

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

fn stroke(width: f32) -> Paint {
    Paint {
        fill: None,
        stroke: Some(RED),
        stroke_width: width,
        ..Paint::default()
    }
}

fn fill() -> Paint {
    Paint {
        fill: Some(BLUE),
        ..Paint::default()
    }
}

fn drawing(items: Vec<Item>) -> Drawing {
    Drawing {
        size: [10_000.0, 8_000.0],
        items,
    }
}

fn item(group: u32, shape: Shape, paint: Paint) -> Item {
    Item {
        group,
        shape,
        paint,
    }
}

fn fill_area(g: &Geometry, indices: std::ops::Range<u32>) -> f32 {
    g.fill_indices[indices.start as usize..indices.end as usize]
        .chunks(3)
        .map(|t| {
            let [a, b, c] = [0, 1, 2].map(|k| g.fill_vertices[t[k] as usize].position);
            ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0
        })
        .sum()
}

fn length(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
}

#[test]
fn camera_fits_the_drawing_inside_the_viewport_and_centers_it() {
    let cam = Camera::fit([1000.0, 2000.0], [800.0, 400.0]);
    assert!((cam.px_per_mm - 0.2).abs() < 1e-6);
    assert_eq!(cam.center, [500.0, 1000.0]);
    assert_eq!(cam.to_px([500.0, 1000.0], [800.0, 400.0]), [400.0, 200.0]);
    assert_eq!(cam.to_px([0.0, 0.0], [800.0, 400.0]), [300.0, 0.0]);
    assert_eq!(cam.to_px([1000.0, 2000.0], [800.0, 400.0]), [500.0, 400.0]);
    let cam = Camera::fit([1000.0, 2000.0], [100.0, 1000.0]);
    assert!((cam.px_per_mm - 0.1).abs() < 1e-6);
}

#[test]
fn a_solid_line_becomes_one_segment_with_its_width_and_color() {
    let g = build(&drawing(vec![item(
        0,
        Shape::Line {
            from: [100.0, 200.0],
            to: [600.0, 200.0],
        },
        stroke(12.0),
    )]));
    assert_eq!(g.lines.len(), 1);
    assert_eq!(g.lines[0].from, [100.0, 200.0]);
    assert_eq!(g.lines[0].to, [600.0, 200.0]);
    assert_eq!(g.lines[0].width, 12.0);
    assert_eq!(g.lines[0].color, RED);
    assert_eq!(g.lines[0].round, [0.0, 0.0], "単独の線は端を切り落とす");
    assert!(g.fill_indices.is_empty());
}

#[test]
fn a_dashed_line_is_cut_into_dashes_and_gaps_in_drawing_mm() {
    let mut paint = stroke(10.0);
    paint.dash = vec![300.0, 150.0, 60.0, 150.0];
    let g = build(&drawing(vec![item(
        0,
        Shape::Line {
            from: [0.0, 0.0],
            to: [1000.0, 0.0],
        },
        paint,
    )]));
    let spans: Vec<(f32, f32)> = g.lines.iter().map(|l| (l.from[0], l.to[0])).collect();
    assert_eq!(
        spans,
        vec![(0.0, 300.0), (450.0, 510.0), (660.0, 960.0)],
        "線の部分だけが残り、最後の空きの先には線が始まらない"
    );
}

#[test]
fn a_dash_that_crosses_the_end_is_cut_at_the_end() {
    let mut paint = stroke(10.0);
    paint.dash = vec![300.0, 100.0];
    let g = build(&drawing(vec![item(
        0,
        Shape::Line {
            from: [0.0, 0.0],
            to: [0.0, 500.0],
        },
        paint,
    )]));
    let spans: Vec<(f32, f32)> = g.lines.iter().map(|l| (l.from[1], l.to[1])).collect();
    assert_eq!(spans, vec![(0.0, 300.0), (400.0, 500.0)]);
}

#[test]
fn a_filled_polygon_is_split_into_triangles_that_cover_its_area() {
    let points = vec![
        [0.0, 0.0],
        [200.0, 0.0],
        [200.0, 100.0],
        [100.0, 100.0],
        [100.0, 200.0],
        [0.0, 200.0],
    ];
    let g = build(&drawing(vec![item(0, Shape::Polygon { points }, fill())]));
    assert!(g.lines.is_empty(), "線の色が無ければ縁は描かない");
    let area = fill_area(&g, 0..g.fill_indices.len() as u32);
    assert!((area - 30_000.0).abs() < 1.0, "面積 {area}");
    assert!(g.fill_vertices.iter().all(|v| v.color == BLUE));
}

#[test]
fn a_stroked_polygon_gets_one_rounded_segment_per_edge() {
    let points = vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]];
    let mut paint = stroke(5.0);
    paint.fill = Some(BLUE);
    let g = build(&drawing(vec![item(0, Shape::Polygon { points }, paint)]));
    assert_eq!(g.lines.len(), 3, "閉じる辺を含めて 3 本");
    assert!(
        g.lines.iter().all(|l| l.round == [1.0, 1.0]),
        "継ぎ目を埋めるため端を丸める"
    );
    assert!(!g.fill_indices.is_empty());
}

#[test]
fn a_circle_is_filled_and_outlined() {
    let mut paint = stroke(12.0);
    paint.fill = Some(BLUE);
    let g = build(&drawing(vec![item(
        0,
        Shape::Circle {
            center: [500.0, 500.0],
            radius: 300.0,
        },
        paint,
    )]));
    let area = fill_area(&g, 0..g.fill_indices.len() as u32);
    let exact = std::f32::consts::PI * 300.0 * 300.0;
    assert!((area - exact).abs() / exact < 0.01, "面積 {area} / {exact}");
    let around: f32 = g.lines.iter().map(|l| length(l.from, l.to)).sum();
    let exact = 2.0 * std::f32::consts::PI * 300.0;
    assert!(
        (around - exact).abs() / exact < 0.01,
        "周 {around} / {exact}"
    );
    for l in &g.lines {
        assert!((length(l.from, [500.0, 500.0]) - 300.0).abs() < 0.01);
    }
}

#[test]
fn an_arc_follows_the_short_way_in_the_given_direction() {
    let g = build(&drawing(vec![item(
        0,
        Shape::Arc {
            from: [100.0, 0.0],
            to: [0.0, 100.0],
            radius: 100.0,
            clockwise: true,
        },
        stroke(10.0),
    )]));
    let around: f32 = g.lines.iter().map(|l| length(l.from, l.to)).sum();
    let exact = std::f32::consts::FRAC_PI_2 * 100.0;
    assert!(
        (around - exact).abs() / exact < 0.01,
        "弧の長さ {around} / {exact}"
    );
    assert_eq!(g.lines.first().unwrap().from, [100.0, 0.0]);
    let end = g.lines.last().unwrap().to;
    assert!(length(end, [0.0, 100.0]) < 0.01);
    for l in &g.lines {
        assert!(
            (length(l.to, [0.0, 0.0]) - 100.0).abs() < 0.01,
            "{:?}",
            l.to
        );
    }
    let g = build(&drawing(vec![item(
        0,
        Shape::Arc {
            from: [100.0, 0.0],
            to: [0.0, 100.0],
            radius: 100.0,
            clockwise: false,
        },
        stroke(10.0),
    )]));
    for l in &g.lines {
        assert!(
            (length(l.to, [100.0, 100.0]) - 100.0).abs() < 0.01,
            "{:?}",
            l.to
        );
    }
}

#[test]
fn text_keeps_its_string_size_rotation_and_anchor() {
    let paint = Paint {
        fill: Some(BLUE),
        font_size: 340.0,
        anchor_middle: true,
        ..Paint::default()
    };
    let g = build(&drawing(vec![item(
        0,
        Shape::Text {
            at: [10.0, 20.0],
            text: "居間".into(),
            rotation_deg: -90.0,
        },
        paint,
    )]));
    assert_eq!(g.texts.len(), 1);
    let t = &g.texts[0];
    assert_eq!(
        (t.at, t.text.as_str(), t.size),
        ([10.0, 20.0], "居間", 340.0)
    );
    assert_eq!(
        (t.rotation_deg, t.anchor_middle, t.color),
        (-90.0, true, BLUE)
    );
}

#[test]
fn the_background_fills_the_whole_drawing() {
    let g = build(&drawing(vec![item(0, Shape::Background, fill())]));
    let area = fill_area(&g, 0..g.fill_indices.len() as u32);
    assert_eq!(area, 10_000.0 * 8_000.0);
}

#[test]
fn items_are_batched_per_group_in_input_order_as_fills_lines_texts() {
    let line = |x: f32| Shape::Line {
        from: [x, 0.0],
        to: [x, 100.0],
    };
    let square = |x: f32| Shape::Polygon {
        points: vec![[x, 0.0], [x + 10.0, 0.0], [x + 10.0, 10.0], [x, 10.0]],
    };
    let text = |s: &str| Shape::Text {
        at: [0.0, 0.0],
        text: s.into(),
        rotation_deg: 0.0,
    };
    let g = build(&drawing(vec![
        item(0, line(5000.0), stroke(1.0)),
        item(0, square(0.0), fill()),
        item(0, text("a"), fill()),
        item(0, square(50.0), fill()),
        item(1, line(2.0), stroke(1.0)),
        item(1, text("b"), fill()),
    ]));
    assert_eq!(g.batches.len(), 2);
    let (first, second) = (&g.batches[0], &g.batches[1]);
    assert_eq!(fill_area(&g, first.fill_indices.clone()), 200.0);
    assert_eq!((first.lines.clone(), first.texts.clone()), (0..1, 0..1));
    assert!(second.fill_indices.is_empty());
    assert_eq!((second.lines.clone(), second.texts.clone()), (1..2, 1..2));
    assert_eq!(g.texts[1].text, "b");
    let g = build(&drawing(vec![
        item(0, line(1.0), stroke(1.0)),
        item(1, line(2.0), stroke(1.0)),
        item(0, line(3.0), stroke(1.0)),
    ]));
    assert_eq!(g.batches.len(), 3);
}

#[test]
fn opacity_is_carried_in_the_color_alpha() {
    let paint = Paint {
        fill: Some([0.1, 0.2, 0.3, 0.12]),
        ..Paint::default()
    };
    let points = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
    let g = build(&drawing(vec![item(0, Shape::Polygon { points }, paint)]));
    assert!(
        g.fill_vertices
            .iter()
            .all(|v| v.color == [0.1, 0.2, 0.3, 0.12])
    );
}

fn build_or_abort(drawing: Drawing) -> Geometry {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(build(&drawing));
    });
    match rx.recv_timeout(std::time::Duration::from_secs(10)) {
        Ok(geometry) => geometry,
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            panic!("scene::build が途中で止まった（panic）")
        }
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            eprintln!("scene::build が 10 秒で終わらない。メモリを使い切る前に検査を止める");
            std::process::abort();
        }
    }
}

#[test]
fn items_with_non_finite_numbers_are_not_drawn() {
    let (inf, nan) = (f32::INFINITY, f32::NAN);
    let line = |to: [f32; 2]| Shape::Line {
        from: [0.0, 0.0],
        to,
    };
    let dashed = || Paint {
        dash: vec![300.0, 150.0, 60.0, 150.0],
        ..stroke(10.0)
    };
    let g = build_or_abort(drawing(vec![
        item(0, line([inf, 0.0]), stroke(10.0)),
        item(0, line([inf, 0.0]), dashed()),
        item(
            0,
            Shape::Polygon {
                points: vec![[0.0, 0.0], [inf, 0.0], [5.0, 5.0], [0.0, 9.0]],
            },
            fill(),
        ),
        item(
            0,
            Shape::Polyline {
                points: vec![[0.0, 0.0], [nan, 5.0]],
            },
            stroke(10.0),
        ),
        item(
            0,
            Shape::Circle {
                center: [0.0, 0.0],
                radius: nan,
            },
            stroke(10.0),
        ),
        item(
            0,
            Shape::Arc {
                from: [0.0, 0.0],
                to: [10.0, 0.0],
                radius: inf,
                clockwise: true,
            },
            stroke(10.0),
        ),
        item(
            0,
            Shape::Text {
                at: [nan, 0.0],
                text: "居間".into(),
                rotation_deg: 0.0,
            },
            Paint {
                font_size: 100.0,
                ..fill()
            },
        ),
        item(0, line([50.0, 0.0]), stroke(nan)),
        item(
            0,
            line([50.0, 0.0]),
            Paint {
                dash: vec![inf, 10.0],
                ..stroke(10.0)
            },
        ),
        item(0, line([100.0, 0.0]), stroke(10.0)),
    ]));
    assert_eq!(g.lines.len(), 1, "数で書ける線だけが残る");
    assert_eq!(g.lines[0].to, [100.0, 0.0]);
    assert!(g.texts.is_empty());
    assert!(g.fill_indices.is_empty());

    let unsized_drawing = Drawing {
        size: [inf, 8_000.0],
        items: vec![item(0, Shape::Background, fill())],
    };
    assert!(build_or_abort(unsized_drawing).fill_indices.is_empty());
}

#[test]
fn a_very_long_dashed_line_is_built_at_once() {
    let limit = cad_render::scene::MAX_COORDINATE;
    let g = build_or_abort(drawing(vec![item(
        0,
        Shape::Line {
            from: [0.0, 0.0],
            to: [limit, 0.0],
        },
        Paint {
            dash: vec![300.0, 150.0, 60.0, 150.0],
            ..stroke(10.0)
        },
    )]));
    assert_eq!(g.lines.len(), 1);
    assert_eq!((g.lines[0].from, g.lines[0].to), ([0.0, 0.0], [limit, 0.0]));
}

#[test]
fn a_path_with_too_many_dashes_is_drawn_solid() {
    let dashed = || Paint {
        dash: vec![1.0, 1.0],
        ..stroke(10.0)
    };
    let line = |length: f32| Shape::Line {
        from: [0.0, 0.0],
        to: [length, 0.0],
    };
    let limit = cad_render::scene::MAX_DASHES_PER_PATH;
    let at_limit = build_or_abort(drawing(vec![item(0, line(limit as f32 * 2.0), dashed())]));
    assert_eq!(at_limit.lines.len(), limit);
    let over = build_or_abort(drawing(vec![item(
        0,
        line(limit as f32 * 2.0 + 2.0),
        dashed(),
    )]));
    assert_eq!(over.lines.len(), 1);
    assert_eq!(
        (over.lines[0].from, over.lines[0].to),
        ([0.0, 0.0], [limit as f32 * 2.0 + 2.0, 0.0])
    );
}

#[test]
fn numbers_beyond_the_drawable_range_are_not_drawn() {
    let limit = cad_render::scene::MAX_COORDINATE;
    let line = |to: f32| Shape::Line {
        from: [0.0, 0.0],
        to: [to, 0.0],
    };
    let dashed = |pattern: Vec<f32>| Paint {
        dash: pattern,
        ..stroke(10.0)
    };
    let g = build_or_abort(drawing(vec![
        item(0, line(limit), stroke(10.0)),
        item(0, line(limit * 2.0), stroke(10.0)),
    ]));
    assert_eq!(g.lines.len(), 1);
    assert_eq!(g.lines[0].to, [limit, 0.0]);
    let g = build_or_abort(drawing(vec![
        item(0, line(2e19), dashed(vec![1e15, 1e15])),
        item(0, line(1e20), dashed(vec![1e17, 1e17])),
    ]));
    assert!(g.lines.is_empty());
    let g = build_or_abort(drawing(vec![
        item(0, line(100.0), stroke(limit * 2.0)),
        item(0, line(100.0), dashed(vec![limit * 2.0, 10.0])),
    ]));
    assert!(g.lines.is_empty());
}

#[test]
fn an_odd_dash_pattern_is_repeated_twice() {
    let g = build(&drawing(vec![item(
        0,
        Shape::Line {
            from: [0.0, 0.0],
            to: [150.0, 0.0],
        },
        Paint {
            dash: vec![30.0],
            ..stroke(10.0)
        },
    )]));
    let spans: Vec<(f32, f32)> = g.lines.iter().map(|l| (l.from[0], l.to[0])).collect();
    assert_eq!(spans, vec![(0.0, 30.0), (60.0, 90.0), (120.0, 150.0)]);
    let g = build(&drawing(vec![item(
        0,
        Shape::Line {
            from: [0.0, 0.0],
            to: [120.0, 0.0],
        },
        Paint {
            dash: vec![10.0, 20.0, 30.0],
            ..stroke(10.0)
        },
    )]));
    let spans: Vec<(f32, f32)> = g.lines.iter().map(|l| (l.from[0], l.to[0])).collect();
    assert_eq!(spans, vec![(0.0, 10.0), (30.0, 60.0), (70.0, 90.0)]);
}

#[test]
fn a_negative_dash_value_makes_the_line_solid() {
    let g = build(&drawing(vec![item(
        0,
        Shape::Line {
            from: [0.0, 0.0],
            to: [100.0, 0.0],
        },
        Paint {
            dash: vec![10.0, -5.0, 5.0],
            ..stroke(10.0)
        },
    )]));
    assert_eq!(g.lines.len(), 1);
    assert_eq!((g.lines[0].from, g.lines[0].to), ([0.0, 0.0], [100.0, 0.0]));
}

#[test]
fn a_self_crossing_polygon_is_filled_where_the_winding_is_not_zero() {
    let radius = 100.0_f32;
    let points: Vec<[f32; 2]> = (0..5)
        .map(|k| {
            let a = (k as f32 * 144.0 - 90.0).to_radians();
            [500.0 + radius * a.cos(), 500.0 + radius * a.sin()]
        })
        .collect();
    let g = build(&drawing(vec![item(0, Shape::Polygon { points }, fill())]));
    let inner = radius * 72.0_f32.to_radians().cos() / 36.0_f32.to_radians().cos();
    let star = 5.0 * radius * inner * 36.0_f32.to_radians().sin();
    let pentagon = 2.5 * inner * inner * 72.0_f32.to_radians().sin();
    let area = fill_area(&g, 0..g.fill_indices.len() as u32);
    assert!(
        (area - star).abs() / star < 0.01,
        "塗った面積 {area}、星の全体 {star}、中央を抜くと {}",
        star - pentagon
    );
}

#[test]
fn an_arc_with_a_radius_shorter_than_half_the_chord_becomes_a_half_circle() {
    let g = build(&drawing(vec![item(
        0,
        Shape::Arc {
            from: [0.0, 500.0],
            to: [200.0, 500.0],
            radius: 50.0,
            clockwise: true,
        },
        stroke(10.0),
    )]));
    assert!(g.lines.len() > 2);
    for l in &g.lines {
        for p in [l.from, l.to] {
            assert!(
                (length(p, [100.0, 500.0]) - 100.0).abs() < 0.01,
                "弦の中点から 100 の所にあるはず: {p:?}"
            );
        }
    }
}

#[test]
fn an_edge_without_length_is_not_drawn() {
    let at = [300.0, 300.0];
    let g = build(&drawing(vec![
        item(0, Shape::Line { from: at, to: at }, stroke(10.0)),
        item(
            0,
            Shape::Arc {
                from: at,
                to: at,
                radius: 100.0,
                clockwise: true,
            },
            stroke(10.0),
        ),
    ]));
    assert!(g.lines.is_empty());
    let g = build(&drawing(vec![item(
        0,
        Shape::Polygon {
            points: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 0.0], [100.0, 100.0]],
        },
        stroke(10.0),
    )]));
    assert_eq!(g.lines.len(), 3);
}

const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

#[test]
fn a_later_fill_that_may_cover_earlier_lines_starts_a_new_batch() {
    let bubble = |x: f32, fill_color: [f32; 4]| {
        item(
            0,
            Shape::Circle {
                center: [x, 1000.0],
                radius: 320.0,
            },
            Paint {
                fill: Some(fill_color),
                stroke: Some(RED),
                stroke_width: 12.0,
                ..Paint::default()
            },
        )
    };
    let g = build(&drawing(vec![bubble(1000.0, WHITE), bubble(1400.0, WHITE)]));
    assert_eq!(g.batches.len(), 2);
    let steps = cad_render::scene::circle_steps(320.0) as u32;
    assert_eq!(g.batches[0].lines, 0..steps);
    assert_eq!(g.batches[1].lines, steps..steps * 2);
    assert!(!g.batches[1].fill_indices.is_empty());
    let g = build(&drawing(vec![bubble(1000.0, WHITE), bubble(5000.0, WHITE)]));
    assert_eq!(g.batches.len(), 1);
    let g = build(&drawing(vec![bubble(1000.0, RED), bubble(1400.0, RED)]));
    assert_eq!(g.batches.len(), 1);
}

#[test]
fn a_later_line_that_may_cross_earlier_text_starts_a_new_batch() {
    let label = item(
        0,
        Shape::Text {
            at: [1000.0, 1000.0],
            text: "X1".into(),
            rotation_deg: 0.0,
        },
        Paint {
            font_size: 300.0,
            ..fill()
        },
    );
    let line = |y: f32, color: [f32; 4]| {
        item(
            0,
            Shape::Line {
                from: [500.0, y],
                to: [1500.0, y],
            },
            Paint {
                stroke: Some(color),
                ..stroke(10.0)
            },
        )
    };
    let g = build(&drawing(vec![label.clone(), line(1000.0, RED)]));
    assert_eq!(g.batches.len(), 2);
    assert_eq!(
        (g.batches[0].texts.clone(), g.batches[0].lines.clone()),
        (0..1, 0..0)
    );
    assert_eq!(
        (g.batches[1].texts.clone(), g.batches[1].lines.clone()),
        (1..1, 0..1)
    );
    let g = build(&drawing(vec![label.clone(), line(6000.0, RED)]));
    assert_eq!(g.batches.len(), 1);
    let g = build(&drawing(vec![label, line(1000.0, BLUE)]));
    assert_eq!(g.batches.len(), 1);
}

#[test]
fn circles_and_arcs_stay_close_to_the_true_curve() {
    use cad_render::scene::{CURVE_TOLERANCE, circle_steps};
    for radius in [40.0_f32, 320.0, 800.0, 2000.0] {
        let center = [3000.0, 3000.0];
        let g = build(&drawing(vec![
            item(0, Shape::Circle { center, radius }, stroke(10.0)),
            item(
                1,
                Shape::Arc {
                    from: [center[0] + radius, center[1]],
                    to: [center[0], center[1] + radius],
                    radius,
                    clockwise: true,
                },
                stroke(10.0),
            ),
        ]));
        assert_eq!(g.batches[0].lines.len(), circle_steps(radius));
        for l in &g.lines {
            let middle = [(l.from[0] + l.to[0]) / 2.0, (l.from[1] + l.to[1]) / 2.0];
            let inside = radius - length(middle, center);
            assert!(
                (-0.01..=CURVE_TOLERANCE + 0.01).contains(&inside),
                "半径 {radius}: 辺の中点が弧から {inside} mm"
            );
        }
    }
    assert!(circle_steps(320.0) < circle_steps(2000.0));
    assert_eq!(circle_steps(0.5), 16);
    assert_eq!(circle_steps(1.0e6), 720);
}

#[test]
fn open_paths_keep_square_ends_and_only_the_joints_are_rounded() {
    let rounds = |shape: Shape, paint: Paint| -> Vec<[f32; 2]> {
        build(&drawing(vec![item(0, shape, paint)]))
            .lines
            .iter()
            .map(|l| l.round)
            .collect()
    };
    let polyline = Shape::Polyline {
        points: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [200.0, 100.0]],
    };
    assert_eq!(
        rounds(polyline, stroke(10.0)),
        vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0]]
    );
    let arc = rounds(
        Shape::Arc {
            from: [100.0, 0.0],
            to: [0.0, 100.0],
            radius: 100.0,
            clockwise: true,
        },
        stroke(10.0),
    );
    assert_eq!(arc.first(), Some(&[0.0, 1.0]));
    assert_eq!(arc.last(), Some(&[1.0, 0.0]));
    assert!(arc[1..arc.len() - 1].iter().all(|r| *r == [1.0, 1.0]));
    let polygon = Shape::Polygon {
        points: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]],
    };
    assert_eq!(rounds(polygon, stroke(10.0)), vec![[1.0, 1.0]; 3]);
    let dashed = Paint {
        dash: vec![30.0, 30.0],
        ..stroke(10.0)
    };
    let polyline = Shape::Polyline {
        points: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]],
    };
    assert!(rounds(polyline, dashed).iter().all(|r| *r == [0.0, 0.0]));
}

#[test]
fn rooms_with_labels_stay_in_one_batch_on_a_large_plan() {
    let side = 3000.0_f32;
    let mut items = Vec::new();
    for row in 0..50 {
        for column in 0..50 {
            let (x, y) = (column as f32 * side, row as f32 * side);
            items.push(item(
                0,
                Shape::Polygon {
                    points: vec![[x, y], [x + side, y], [x + side, y + side], [x, y + side]],
                },
                fill(),
            ));
            for (text, dy, color, size) in
                [("和室", 0.0, RED, 300.0), ("16.56 ㎡", 260.0, WHITE, 180.0)]
            {
                items.push(item(
                    0,
                    Shape::Text {
                        at: [x + side / 2.0, y + side / 2.0 + dy],
                        text: text.into(),
                        rotation_deg: 0.0,
                    },
                    Paint {
                        fill: Some(color),
                        font_size: size,
                        anchor_middle: true,
                        ..Paint::default()
                    },
                ));
            }
        }
    }
    let g = build_or_abort(Drawing {
        size: [50.0 * side, 50.0 * side],
        items,
    });
    assert_eq!(g.texts.len(), 5000);
    assert_eq!(g.batches.len(), 1, "部屋ごとに分かれている");
}

#[test]
fn text_is_bounded_by_a_box_that_follows_its_rotation() {
    let label = |rotation_deg: f32| {
        item(
            0,
            Shape::Text {
                at: [5000.0, 4000.0],
                text: "2730".into(),
                rotation_deg,
            },
            Paint {
                font_size: 260.0,
                anchor_middle: true,
                ..fill()
            },
        )
    };
    let line = |from: [f32; 2], to: [f32; 2]| item(0, Shape::Line { from, to }, stroke(10.0));
    let beside = || line([5900.0, 3000.0], [5900.0, 5000.0]);
    let across = || line([4000.0, 3600.0], [6000.0, 3600.0]);
    let g = build(&drawing(vec![label(90.0), beside()]));
    assert_eq!(g.batches.len(), 1, "縦の文字の横を通る線で分かれた");
    let g = build(&drawing(vec![label(90.0), across()]));
    assert_eq!(g.batches.len(), 2, "縦の文字の上を通る線で分かれない");
    let g = build(&drawing(vec![
        label(0.0),
        line([4000.0, 3100.0], [6000.0, 3100.0]),
    ]));
    assert_eq!(g.batches.len(), 1, "横の文字の上 900 mm を通る線で分かれた");
}

#[test]
fn a_very_wide_stroke_is_built() {
    let points: Vec<[f32; 2]> = (0..=100)
        .map(|k| [k as f32 * 2000.0, (k % 2) as f32 * 100.0])
        .collect();
    let g = build_or_abort(Drawing {
        size: [200_000.0, 200_000.0],
        items: vec![
            item(0, Shape::Polyline { points }, stroke(1.0e8)),
            item(
                0,
                Shape::Text {
                    at: [100.0, 100.0],
                    text: "a".into(),
                    rotation_deg: 0.0,
                },
                fill(),
            ),
        ],
    });
    assert_eq!(g.lines.len(), 100);
    assert_eq!(g.texts.len(), 1);
}

#[test]
fn a_later_fill_that_may_cover_earlier_text_starts_a_new_batch() {
    let label = item(
        0,
        Shape::Text {
            at: [5000.0, 4000.0],
            text: "和室".into(),
            rotation_deg: 0.0,
        },
        Paint {
            fill: Some(RED),
            font_size: 300.0,
            anchor_middle: true,
            ..Paint::default()
        },
    );
    let square = |x: f32, y: f32| {
        item(
            0,
            Shape::Polygon {
                points: vec![
                    [x, y],
                    [x + 400.0, y],
                    [x + 400.0, y + 400.0],
                    [x, y + 400.0],
                ],
            },
            fill(),
        )
    };
    let g = build(&drawing(vec![label.clone(), square(4800.0, 3700.0)]));
    assert_eq!(g.batches.len(), 2);
    let g = build(&drawing(vec![label, square(8000.0, 6000.0)]));
    assert_eq!(g.batches.len(), 1);
}

#[test]
fn the_width_of_a_line_counts_when_looking_for_overlap() {
    let line = |width: f32| {
        item(
            0,
            Shape::Line {
                from: [1000.0, 1000.0],
                to: [3000.0, 1000.0],
            },
            stroke(width),
        )
    };
    let square = || {
        item(
            0,
            Shape::Polygon {
                points: vec![
                    [1500.0, 1300.0],
                    [2000.0, 1300.0],
                    [2000.0, 1600.0],
                    [1500.0, 1600.0],
                ],
            },
            fill(),
        )
    };
    let g = build(&drawing(vec![line(800.0), square()]));
    assert_eq!(g.batches.len(), 2);
    let g = build(&drawing(vec![line(10.0), square()]));
    assert_eq!(g.batches.len(), 1);
}

#[test]
fn shapes_of_the_same_color_are_not_split_even_when_their_opacity_differs() {
    let faint = [RED[0], RED[1], RED[2], 0.5];
    let bubble = |x: f32| {
        item(
            0,
            Shape::Circle {
                center: [x, 1000.0],
                radius: 320.0,
            },
            Paint {
                fill: Some(faint),
                stroke: Some(RED),
                stroke_width: 12.0,
                ..Paint::default()
            },
        )
    };
    let g = build(&drawing(vec![bubble(1000.0), bubble(1400.0)]));
    assert_eq!(g.batches.len(), 1);
}

#[test]
fn overlapping_texts_of_different_colors_are_drawn_in_input_order_by_layers() {
    let text = |x: f32, y: f32, color: [f32; 4]| {
        item(
            0,
            Shape::Text {
                at: [x, y],
                text: "和室".into(),
                rotation_deg: 0.0,
            },
            Paint {
                fill: Some(color),
                font_size: 300.0,
                ..Paint::default()
            },
        )
    };
    let g = build(&drawing(vec![
        text(1000.0, 1000.0, RED),
        text(1100.0, 1050.0, WHITE),
        text(1200.0, 1100.0, RED),
        text(7000.0, 6000.0, WHITE),
        text(7050.0, 6050.0, WHITE),
    ]));
    assert_eq!(g.batches.len(), 1);
    let layers: Vec<u32> = g.texts.iter().map(|t| t.layer).collect();
    assert_eq!(layers, vec![0, 1, 2, 0, 0]);
}

#[test]
fn ink_left_of_the_anchor_counts_as_part_of_the_text() {
    let label = item(
        0,
        Shape::Text {
            at: [5010.0, 4000.0],
            text: "j".into(),
            rotation_deg: 0.0,
        },
        Paint {
            fill: Some(RED),
            font_size: 300.0,
            ..Paint::default()
        },
    );
    let cover = item(
        0,
        Shape::Polygon {
            points: vec![
                [4900.0, 3700.0],
                [4995.0, 3700.0],
                [4995.0, 4100.0],
                [4900.0, 4100.0],
            ],
        },
        fill(),
    );
    let g = build(&drawing(vec![label, cover]));
    assert_eq!(g.batches.len(), 2);
}

#[test]
fn many_large_overlapping_texts_get_one_layer_each() {
    let items = (0..800)
        .map(|k| {
            item(
                0,
                Shape::Text {
                    at: [5000.0, 4000.0],
                    text: "和室".into(),
                    rotation_deg: 0.0,
                },
                Paint {
                    fill: Some(if k % 2 == 0 { RED } else { WHITE }),
                    font_size: 1.0e6,
                    ..Paint::default()
                },
            )
        })
        .collect();
    let g = build_or_abort(drawing(items));
    assert_eq!(g.batches.len(), 1);
    assert_eq!(g.texts.last().map(|t| t.layer), Some(799));
}

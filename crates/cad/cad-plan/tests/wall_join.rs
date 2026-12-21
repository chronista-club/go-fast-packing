use cad_plan::{geometry::floor_geometry, parse, svg::render_floor};

fn approx(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.2
}

fn bounds(poly: &[[f64; 2]; 4]) -> (f64, f64, f64, f64) {
    let min_x = poly.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let max_x = poly.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
    let min_y = poly.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let max_y = poly.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
    (min_x, max_x, min_y, max_y)
}

#[test]
fn l_corner_exterior_walls_miter_to_outer_and_inner_corners() {
    let doc = r#"
gfp version=1
building "test" use="専用住宅" structure="wood" {
    grid {
        x "X1" 0
        x "X2" 4000
        y "Y1" 0
        y "Y2" 3000
    }
    floor "1F" level=0 height=2400 {
        wall "W-N" from="X1/Y2" to="X2/Y2" kind="exterior" thickness=200
        wall "W-E" from="X2/Y2" to="X2/Y1" kind="exterior" thickness=160
    }
}
"#;
    let plan = parse(doc).unwrap();
    let g = floor_geometry(&plan, "1F").unwrap();
    let wn = g.walls.iter().find(|w| w.name == "W-N").unwrap();
    let we = g.walls.iter().find(|w| w.name == "W-E").unwrap();

    // SVG座標では y が下向き。W-N の東端、W-E の北端が角 (X2/Y2) で出会う。
    // 外角は W-E の東面 (+80) × W-N の北面 (-100) で一致し、切り欠けがなくなる。
    let x2 = g.grid.x.iter().find(|x| x.name == "X2").unwrap().x;
    let y2 = g.grid.y.iter().find(|y| y.name == "Y2").unwrap().y;

    let (_, wn_max_x, wn_min_y, wn_max_y) = bounds(&wn.polygon);
    let (we_min_x, we_max_x, we_min_y, _) = bounds(&we.polygon);

    assert!(
        approx(wn_max_x, x2 + 80.0),
        "W-N outer x={wn_max_x} expected={}",
        x2 + 80.0
    );
    assert!(
        approx(wn_min_y, y2 - 100.0),
        "W-N outer y={wn_min_y} expected={}",
        y2 - 100.0
    );
    assert!(
        approx(wn_max_y, y2 + 100.0),
        "W-N inner y={wn_max_y} expected={}",
        y2 + 100.0
    );
    assert!(
        approx(we_max_x, x2 + 80.0),
        "W-E outer x={we_max_x} expected={}",
        x2 + 80.0
    );
    assert!(
        approx(we_min_x, x2 - 80.0),
        "W-E inner x={we_min_x} expected={}",
        x2 - 80.0
    );
    assert!(
        approx(we_min_y, y2 - 100.0),
        "W-E outer y={we_min_y} expected={}",
        y2 - 100.0
    );
}

#[test]
fn t_junction_partition_trims_to_exterior_inner_face_and_draws_under_exterior() {
    let doc = r#"
gfp version=1
building "test" use="専用住宅" structure="wood" {
    grid {
        x "X1" 0
        x "X2" 1000
        x "X3" 4000
        y "Y1" 0
        y "Y2" 3000
    }
    floor "1F" level=0 height=2400 {
        wall "W-N" from="X1/Y2" to="X3/Y2" kind="exterior" thickness=200
        wall "W-P" from="X2/Y1" to="X2/Y2" kind="partition" thickness=120
    }
}
"#;
    let plan = parse(doc).unwrap();
    let g = floor_geometry(&plan, "1F").unwrap();
    let wp = g.walls.iter().find(|w| w.name == "W-P").unwrap();
    let y2 = g.grid.y.iter().find(|y| y.name == "Y2").unwrap().y;

    let (_, _, wp_min_y, _) = bounds(&wp.polygon);
    // 外壁 thickness=200 なので内面は y2 + 100。灰色の内壁が外壁に食い込まない。
    assert!(
        approx(wp_min_y, y2 + 100.0),
        "W-P should trim to exterior inner face y={} got={wp_min_y}",
        y2 + 100.0
    );

    // 描画順: partition (W-P) を先に描き、exterior (W-N) を後に描く
    let svg = render_floor(&plan, "1F").unwrap();
    let pos_p = svg.find("data-name=\"W-P\"").unwrap();
    let pos_n = svg.find("data-name=\"W-N\"").unwrap();
    assert!(pos_p < pos_n, "partition should be drawn before exterior");
}

#[test]
fn t_junction_partition_trims_to_partition_face() {
    let doc = r#"
gfp version=1
building "test" use="専用住宅" structure="wood" {
    grid {
        x "X1" 0
        x "X2" 2000
        x "X3" 4000
        y "Y1" 0
        y "Y2" 3000
    }
    floor "1F" level=0 height=2400 {
        wall "P-H" from="X1/Y2" to="X3/Y2" kind="partition" thickness=120
        wall "P-V" from="X2/Y1" to="X2/Y2" kind="partition" thickness=100
    }
}
"#;
    let plan = parse(doc).unwrap();
    let g = floor_geometry(&plan, "1F").unwrap();
    let pv = g.walls.iter().find(|w| w.name == "P-V").unwrap();
    let y2 = g.grid.y.iter().find(|y| y.name == "Y2").unwrap().y;

    let (_, _, pv_min_y, _) = bounds(&pv.polygon);
    assert!(
        approx(pv_min_y, y2 + 60.0),
        "P-V should trim to P-H face y={} got={pv_min_y}",
        y2 + 60.0
    );
}

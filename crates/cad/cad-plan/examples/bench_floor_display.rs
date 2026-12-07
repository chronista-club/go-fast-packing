//! 同じ格子状文書で平面図の導出を測る。cargo run --release -p cad-plan --example bench_floor_display -- 100
use std::{fmt::Write, hint::black_box, time::Instant};

fn measured(mut f: impl FnMut()) -> f64 {
    for _ in 0..3 {
        f();
    }
    let mut samples = (0..15)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect::<Vec<_>>();
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .unwrap_or("100".into())
        .parse()
        .unwrap();
    let mut text = String::from("gfp version=1\nbuilding \"測定\" {\n grid {\n");
    for axis in ["x", "y"] {
        for i in 0..=n {
            writeln!(text, "{axis} \"{}{i}\" {}", axis.to_uppercase(), i * 3000).unwrap();
        }
    }
    text.push_str("}\n floor \"1F\" level=0 height=2900 {\n");
    for y in 0..n {
        for x in 0..n {
            writeln!(text, "room \"室{x}-{y}\" {{ corners \"X{x}/Y{y}\" \"X{}/Y{y}\" \"X{}/Y{}\" \"X{x}/Y{}\" }}",x+1,x+1,y+1,y+1).unwrap();
        }
    }
    for (name, a, b) in [
        ("南", "X0/Y0".into(), format!("X{n}/Y0")),
        ("東", format!("X{n}/Y0"), format!("X{n}/Y{n}")),
        ("北", format!("X{n}/Y{n}"), format!("X0/Y{n}")),
        ("西", format!("X0/Y{n}"), "X0/Y0".into()),
    ] {
        writeln!(
            text,
            "wall \"{name}\" from=\"{a}\" to=\"{b}\" kind=\"exterior\" thickness=150"
        )
        .unwrap();
    }
    text.push_str("}\n}\n");
    let plan = cad_plan::parse(&text).unwrap();
    let list_ms = measured(|| {
        black_box(
            cad_plan::display_list::floor_display_list(black_box(&plan), "1F", None).unwrap(),
        );
    });
    let list = cad_plan::display_list::floor_display_list(&plan, "1F", None).unwrap();
    let resolved_ms = measured(|| {
        let items = black_box(&list).resolved_items().unwrap();
        for item in &items {
            black_box(item);
        }
    });
    let svg_write_ms = measured(|| {
        black_box(cad_plan::svg::render_display_list(black_box(&list)).unwrap());
    });
    let geometry_from_list_ms = measured(|| {
        black_box(black_box(&list).geometry());
    });
    let svg_ms = measured(|| {
        black_box(cad_plan::svg::render_floor(black_box(&plan), "1F").unwrap());
    });
    let geometry_ms = measured(|| {
        black_box(cad_plan::geometry::floor_geometry(black_box(&plan), "1F").unwrap());
    });
    println!(
        "rooms={} svg_bytes={} list_ms={list_ms:.3} resolved_ms={resolved_ms:.3} svg_write_ms={svg_write_ms:.3} svg_total_ms={svg_ms:.3} geometry_from_list_ms={geometry_from_list_ms:.3} geometry_total_ms={geometry_ms:.3}",
        n * n,
        cad_plan::svg::render_floor(&plan, "1F").unwrap().len()
    );
}

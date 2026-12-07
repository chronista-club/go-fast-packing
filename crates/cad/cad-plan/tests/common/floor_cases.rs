use cad_plan::svg::UnderlayImage;
use cad_plan::{Plan, parse};

pub fn cases() -> Vec<(String, Plan, Option<UnderlayImage>)> {
    let mut cases = Vec::new();
    for (name, text) in [
        ("sample-house", include_str!("../fixtures/sample-house.gfp")),
        (
            "mixed-room-use",
            include_str!("../fixtures/mixed-room-use.gfp"),
        ),
        ("room-use", include_str!("../fixtures/room-use.gfp")),
        (
            "survey-washitsu",
            include_str!("../fixtures/survey-washitsu.gfp"),
        ),
        (
            "display-details",
            include_str!("../fixtures/display-details.gfp"),
        ),
    ] {
        cases.push((name.into(), parse(text).unwrap(), None));
    }
    let underlay = r#"underlay "図面&元.pdf" page=2 mm-per-pt=10.125 origin-x=100.25 origin-y=-50.75
sketch { line x1=-2400.444 y1=-1000.556 x2=5000.111 y2=4567.899 thickness=123.456; line x1=0 y1=0 x2=0 y2=0 thickness=120; }"#;
    let sample = include_str!("../fixtures/sample-house.gfp");
    let traced = cad_plan::text::insert_trace(sample, "1F", underlay).unwrap();
    cases.push((
        "underlay-and-sketch".into(),
        parse(&traced).unwrap(),
        Some(image()),
    ));
    let empty = format!(
        "gfp version=1\nbuilding \"下図だけ\" {{\n floor \"1F\" level=0 height=2900 {{\n {}\n }}\n}}",
        underlay.lines().next().unwrap()
    );
    cases.push((
        "underlay-only".into(),
        parse(&empty).unwrap(),
        Some(image()),
    ));
    for axis in ["x", "y"] {
        let text = format!(
            "gfp version=1\nbuilding \"片軸\" {{\n grid {{ {axis} \"B\" 5000.1234; {axis} \"A\" -2000.4567; }}\n floor \"1F\" level=0 height=2900 {{}}\n}}"
        );
        cases.push((format!("single-{axis}"), parse(&text).unwrap(), None));
    }
    cases
}

fn image() -> UnderlayImage {
    UnderlayImage {
        png: b"\x89PNG\r\n\x1a\n".to_vec(),
        width_px: 201,
        height_px: 103,
        dpi: 72.0,
    }
}

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("出力 dir"));
    let text = include_str!("../tests/fixtures/sample-house.gfp");
    let plan = cad_plan::parse(text).unwrap();
    let report = cad_plan::check(&plan);
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    let svg = cad_plan::svg::render_floor(&plan, "1F").unwrap();
    std::fs::write(out.join("sample-1F.svg"), &svg).unwrap();
    std::fs::write(
        out.join("sample-1F.png"),
        cad_plan::svg::render_png(&svg).unwrap(),
    )
    .unwrap();
    println!("wrote {}", out.display());
}

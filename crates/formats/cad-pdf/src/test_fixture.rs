use std::path::Path;

pub(crate) fn write_rotated_fixture(dir: &Path, rotate: bool) -> std::path::PathBuf {
    let rotate_entry = if rotate { "/Rotate 90 " } else { "" };
    let content = "BT /F1 12 Tf 0 1 -1 0 40 40 Tm (TOPLEFT) Tj ET\nBT /F1 12 Tf 0 1 -1 0 500 700 Tm (TITLE) Tj ET\n";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] {rotate_entry}/Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>"
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ),
    ];
    let path = dir.join(if rotate { "rot90.pdf" } else { "rot0.pdf" });
    write_pdf(&path, &objs);
    path
}

pub(crate) fn write_mixed_geometry_fixture(dir: &Path) -> std::path::PathBuf {
    let pages = [
        (600, 800, 0),
        (500, 900, 90),
        (1000, 700, 180),
        (700, 1100, 270),
    ];
    let mut objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [4 0 R 6 0 R 8 0 R 10 0 R] /Count 4 /Rotate 90 >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for (i, (width, height, rotate)) in pages.into_iter().enumerate() {
        let (w, h) = (f64::from(width), f64::from(height));
        let (dw, dh) = if rotate % 180 == 90 { (h, w) } else { (w, h) };
        let text = |x: f64, y: f64, label: &str| {
            let tm = match rotate {
                0 => format!("1 0 0 1 {x} {}", h - y),
                90 => format!("0 1 -1 0 {y} {x}"),
                180 => format!("-1 0 0 -1 {} {y}", w - x),
                270 => format!("0 -1 1 0 {} {}", w - y, h - x),
                _ => unreachable!(),
            };
            format!("BT /F1 12 Tf {tm} Tm ({label}) Tj ET\n")
        };
        let content =
            text(40.0, 40.0, "TOPLEFT") + &text(dw * 0.80, dh * 0.85, &format!("TITLE-{}", i + 1));
        let rotation = if i == 1 {
            String::new()
        } else {
            format!("/Rotate {rotate} ")
        };
        let stream_id = objs.len() + 2;
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] {rotation}/Resources << /Font << /F1 3 0 R >> >> /Contents {stream_id} 0 R >>"
        ));
        objs.push(format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ));
    }
    let path = dir.join("mixed-geometry.pdf");
    write_pdf(&path, &objs);
    path
}

fn write_pdf(path: &Path, objs: &[String]) {
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objs.len() + 1
    ));
    for off in offsets {
        out.push_str(&format!("{off:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objs.len() + 1
    ));
    std::fs::write(path, out).unwrap();
}

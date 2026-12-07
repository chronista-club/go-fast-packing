//! 清書の PDF (spec 16 REQ-PLAN-016)。平面図と展開図を A3 横の頁にして 1 つの PDF にする。
//!
//! 図は SVG をそのまま使う (同じ図を 2 通りに描かない)。展開図は元から A3 の mm、平面図は標準の縮尺
//! (1:50 / 1:100 …) で A3 に載せた図面にする。頁は krilla でベクタと文字のまま書き (書体は使った字だけ埋め込む)、
//! 原寸 (100%) で印刷すると縮尺どおり。下図の画像と壁候補 (なぞるための補助) は清書に入れない。

use std::fmt::Write as _;

use krilla::Document;
use krilla::geom::Size;
use krilla::page::PageSettings;
use krilla_svg::{SurfaceExt, SvgSettings};
use resvg::usvg;

use crate::elev::{
    AREA_BOTTOM, AREA_TOP, FONTS, GREY, INK, LIGHT, MARGIN_X, PAPER_H, PAPER_W, esc,
    render_elevation,
};
use crate::model::Plan;
use crate::svg::{RenderError, render_floor};

/// 平面図の縮尺 (分母)。図が収まる最小の分母
const PLAN_SCALES: &[f64] = &[50.0, 100.0, 150.0, 200.0, 300.0, 500.0];
/// mm → pt
const PT_PER_MM: f32 = 72.0 / 25.4;

/// 平面図の SVG のルートの viewBox (幅, 高さ、mm)
fn view_box(svg: &str) -> Option<(f64, f64)> {
    let rest = &svg[svg.find("viewBox=\"")? + 9..];
    let vals: Vec<f64> = rest[..rest.find('"')?]
        .split_whitespace()
        .filter_map(|v| v.parse().ok())
        .collect();
    match vals[..] {
        [_, _, w, h] => Some((w, h)),
        _ => None,
    }
}

/// 階の平面図を A3 横の図面にする (標準の縮尺、題と縮尺つき)。下図と壁候補は描かない
pub fn floor_sheet(plan: &Plan, floor_name: &str) -> Result<String, RenderError> {
    Ok(floor_sheet_with_scale(plan, floor_name)?.0)
}

fn floor_sheet_with_scale(plan: &Plan, floor_name: &str) -> Result<(String, f64), RenderError> {
    // なぞるための補助 (sketch) を外した写しで描く (underlay は render_floor が敷かない)
    let mut clean = plan.clone();
    for f in clean.building.floors.iter_mut() {
        if f.name == floor_name {
            f.sketches.clear();
        }
    }
    let svg = render_floor(&clean, floor_name)?;
    let (w, h) = view_box(&svg)
        .ok_or_else(|| RenderError::Png("平面図の viewBox を読めない".to_string()))?;
    let avail_w = PAPER_W - 2.0 * MARGIN_X;
    let avail_h = AREA_BOTTOM - AREA_TOP;
    let scale = PLAN_SCALES
        .iter()
        .copied()
        .find(|s| w / s <= avail_w && h / s <= avail_h)
        .unwrap_or_else(|| (w / avail_w).max(h / avail_h).ceil());
    let (dw, dh) = (w / scale, h / scale);
    let (x, y) = (
        MARGIN_X + (avail_w - dw) / 2.0,
        AREA_TOP + (avail_h - dh) / 2.0,
    );

    // 平面図の SVG を入れ子の <svg> にして、縮尺どおりの大きさで紙に置く (書体は和文のあるものを先に)
    let body = svg
        .find('>')
        .map(|i| &svg[i + 1..])
        .unwrap_or("")
        .trim_end()
        .trim_end_matches("</svg>");
    let mut out = String::new();
    let _ = writeln!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {PAPER_W} {PAPER_H}" width="{PAPER_W}mm" height="{PAPER_H}mm" font-family="{FONTS}">"#
    );
    let _ = writeln!(out, "<title>{} 平面図</title>", esc(floor_name));
    let _ = writeln!(
        out,
        r#"<rect width="{PAPER_W}" height="{PAPER_H}" fill="white"/>"#
    );
    let _ = writeln!(
        out,
        r#"<text x="{MARGIN_X}" y="13" font-size="7" fill="{INK}">{} 平面図</text>"#,
        esc(floor_name)
    );
    let _ = writeln!(
        out,
        r#"<text x="{MARGIN_X}" y="20.5" font-size="3" fill="{GREY}">{}　北が上</text>"#,
        esc(&plan.building.name)
    );
    let right = PAPER_W - MARGIN_X;
    let _ = writeln!(
        out,
        r#"<text x="{right}" y="12" font-size="3.4" fill="{INK}" text-anchor="end">A3・1:{scale}（原寸印刷）／単位 mm</text>"#
    );
    let _ = writeln!(
        out,
        r#"<line x1="{MARGIN_X}" y1="24.5" x2="{right}" y2="24.5" stroke="{LIGHT}" stroke-width="0.3"/>"#
    );
    let _ = writeln!(
        out,
        r#"<svg x="{x:.2}" y="{y:.2}" width="{dw:.2}" height="{dh:.2}" viewBox="0 0 {w} {h}" font-family="{FONTS}">"#
    );
    out.push_str(body);
    out.push_str("</svg>\n</svg>\n");
    Ok((out, scale))
}

/// 文書の図面 (階ごとに平面図、続けてその階の展開図) を (題, SVG) で並べる
pub fn sheets(plan: &Plan) -> Result<Vec<(String, String)>, RenderError> {
    let mut out = Vec::new();
    for floor in &plan.building.floors {
        if !floor.walls.is_empty() || !floor.rooms.is_empty() {
            let (svg, scale) = floor_sheet_with_scale(plan, &floor.name)?;
            out.push((format!("{} 平面図 (1:{scale})", floor.name), svg));
        }
        for elev in &floor.elevations {
            let svg = render_elevation(plan, &floor.name, &elev.name)?;
            out.push((format!("{} {} 展開図", floor.name, elev.name), svg));
        }
    }
    Ok(out)
}

/// A3 横の SVG の図面を頁にして PDF にする
pub fn sheets_pdf(sheets: &[(String, String)]) -> Result<Vec<u8>, String> {
    let opt = usvg::Options {
        fontdb: crate::png::fonts(),
        ..Default::default()
    };
    let size = Size::from_wh(PAPER_W as f32 * PT_PER_MM, PAPER_H as f32 * PT_PER_MM)
        .ok_or("用紙の大きさが作れない")?;
    let mut doc = Document::new();
    for (title, svg) in sheets {
        let tree = usvg::Tree::from_str(svg, &opt).map_err(|e| format!("{title}: {e}"))?;
        let mut page = doc.start_page_with(PageSettings::new(size));
        let mut surface = page.surface();
        surface
            .draw_svg(&tree, size, SvgSettings::default())
            .ok_or_else(|| format!("{title}: 頁に描けない"))?;
        surface.finish();
        page.finish();
    }
    doc.finish().map_err(|e| format!("PDF を書けない: {e:?}"))
}

/// 文書の図面を全部 1 つの PDF にする (図が 1 枚も無ければ理由)
pub fn document_pdf(plan: &Plan) -> Result<Vec<u8>, String> {
    let sheets = sheets(plan).map_err(|e| e.to_string())?;
    if sheets.is_empty() {
        return Err("図が無い (平面の壁・部屋も展開図も無い)".to_string());
    }
    sheets_pdf(&sheets)
}

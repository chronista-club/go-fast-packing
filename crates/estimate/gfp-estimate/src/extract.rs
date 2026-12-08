use anyhow::Result;
use pdf_oxide::document::PdfDocument;
use pdf_oxide::elements::{PathContent, PathOperation};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Serialize, Deserialize)]
pub struct BuildingExtract {
    pub width_mm: f64,
    pub height_mm: f64,
    pub floor_area_m2: f64,
    pub scale: f64,
    pub paper_scale: String,
    pub floor_area_source: String,
    pub scale_source: String,
    pub lines: Vec<ExtractedLine>,
    pub texts: Vec<ExtractedText>,
    pub raw_line_count: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ExtractedLine {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub linewidth: f64,
    pub layer: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ExtractedText {
    pub x: f64,
    pub y: f64,
    pub text: String,
    pub height: f64,
}

fn path_to_lines(path: &PathContent) -> Vec<(f32, f32, f32, f32)> {
    let mut result = Vec::new();
    let mut current_x = 0.0f32;
    let mut current_y = 0.0f32;

    for op in &path.operations {
        match op {
            PathOperation::MoveTo(x, y) => {
                current_x = *x;
                current_y = *y;
            }
            PathOperation::LineTo(x, y) => {
                result.push((current_x, current_y, *x, *y));
                current_x = *x;
                current_y = *y;
            }
            PathOperation::Rectangle(x, y, w, h) => {
                result.push((*x, *y, x + w, *y));
                result.push((x + w, *y, x + w, y + h));
                result.push((x + w, y + h, *x, y + h));
                result.push((*x, y + h, *x, *y));
            }
            PathOperation::CurveTo(..) | PathOperation::ClosePath => {}
        }
    }
    result
}

struct RawWord {
    x: f64,
    y: f64,
    h: f64,
    text: String,
}

/// トークン群を「行テキスト」に復元する。y 中心が近いものを同じ行に集め、x 昇順で連結。
/// 図面の text 層は「1,391.69」「㎡」のように語が割れて届くため、
/// ラベルアンカリング・縮尺検出は行単位で行う必要がある。
fn reconstruct_lines(words: &[RawWord]) -> Vec<String> {
    if words.is_empty() {
        return Vec::new();
    }
    let mut idx: Vec<usize> = (0..words.len()).collect();
    idx.sort_by(|&a, &b| {
        words[a]
            .y
            .partial_cmp(&words[b].y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                words[a]
                    .x
                    .partial_cmp(&words[b].x)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });

    let mut lines: Vec<(f64, Vec<usize>)> = Vec::new();
    for &i in &idx {
        let w = &words[i];
        let tol = w.h.max(3.0) * 0.7;
        match lines.last_mut() {
            Some((ly, members)) if (w.y - *ly).abs() <= tol => {
                *ly = (*ly * members.len() as f64 + w.y) / (members.len() + 1) as f64;
                members.push(i);
            }
            _ => lines.push((w.y, vec![i])),
        }
    }

    lines
        .into_iter()
        .map(|(_, mut members)| {
            members.sort_by(|&a, &b| {
                words[a]
                    .x
                    .partial_cmp(&words[b].x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            members
                .into_iter()
                .map(|i| words[i].text.as_str())
                .collect::<Vec<_>>()
                .join("")
        })
        .collect()
}

fn detect_scale_denominator(lines: &[String]) -> Option<u32> {
    const KNOWN: [u32; 12] = [10, 20, 30, 50, 60, 100, 120, 150, 200, 250, 300, 500];
    let mut labeled: Vec<u32> = Vec::new();
    let mut plain: Vec<u32> = Vec::new();

    for line in lines {
        let chars: Vec<char> = line.chars().collect();
        let has_label = line.contains("縮尺") || line.contains('S') || line.contains('Ｓ');
        for i in 0..chars.len() {
            if chars[i] != '1' && chars[i] != '１' {
                continue;
            }
            // 直前が数字なら日付・数量の一部 (例 "04/13" の 1) なので除外
            if i > 0 && (chars[i - 1].is_ascii_digit() || ('０'..='９').contains(&chars[i - 1])) {
                continue;
            }
            let Some(&sep) = chars.get(i + 1) else {
                continue;
            };
            if !matches!(sep, '/' | '／' | ':' | '：') {
                continue;
            }
            let digits: String = chars[i + 2..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            let Ok(den) = digits.parse::<u32>() else {
                continue;
            };
            if !KNOWN.contains(&den) {
                continue;
            }
            if has_label {
                labeled.push(den);
            } else {
                plain.push(den);
            }
        }
    }

    let pick_majority = |v: &[u32]| -> Option<u32> {
        let mut best: Option<(u32, usize)> = None;
        for &d in v {
            let c = v.iter().filter(|&&x| x == d).count();
            if best.is_none_or(|(_, bc)| c > bc) {
                best = Some((d, c));
            }
        }
        best.map(|(d, _)| d)
    };
    pick_majority(&labeled).or_else(|| pick_majority(&plain))
}

fn areas_in_line(line: &str) -> Vec<f64> {
    let normalized = line.replace(['，', ','], "");
    let mut out = Vec::new();
    for marker in ["㎡", "m2"] {
        let mut rest = normalized.as_str();
        while let Some(pos) = rest.find(marker) {
            let head = &rest[..pos];
            let num: String = head
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            if let Ok(v) = num.parse::<f64>() {
                out.push(v);
            }
            rest = &rest[pos + marker.len()..];
        }
    }
    out
}

/// 面積表の行にある「W×D」表記 (m) から建物外形を拾う（bbox は複数平面図や寸法線を包んで外周が狂うため面積表を優先する）。
fn detect_dims_from_lines(lines: &[String]) -> Option<(f64, f64)> {
    for label in [
        "建築面積",
        "1階床面積",
        "１階床面積",
        "延べ床面積",
        "延床面積",
    ] {
        for line in lines {
            if !line.contains(label) {
                continue;
            }
            let normalized = line.replace(['，', ','], "");
            let chars: Vec<char> = normalized.chars().collect();
            for (i, &c) in chars.iter().enumerate() {
                if !matches!(c, '×' | 'x' | 'X') {
                    continue;
                }
                let before: String = chars[..i]
                    .iter()
                    .rev()
                    .take_while(|c| c.is_ascii_digit() || **c == '.')
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                let after: String = chars[i + 1..]
                    .iter()
                    .take_while(|c| c.is_ascii_digit() || **c == '.')
                    .collect();
                if let (Ok(w), Ok(d)) = (before.parse::<f64>(), after.parse::<f64>())
                    && (2.0..500.0).contains(&w)
                    && (2.0..500.0).contains(&d)
                {
                    return Some((w, d));
                }
            }
        }
    }
    None
}

fn detect_area_from_lines(lines: &[String]) -> Option<f64> {
    for label in ["延べ床面積", "延床面積", "建築面積"] {
        for line in lines {
            if !line.contains(label) {
                continue;
            }
            if let Some(&last) = areas_in_line(line).last()
                && (10.0..200_000.0).contains(&last)
            {
                return Some(last);
            }
        }
    }
    None
}

/// PDF図面を解析して建物データを抽出
/// 線分群の外接矩形 (min_x, min_y, max_x, max_y)。線分が無い / 座標が有限でない / 退化 (幅か高さが 0 以下) なら
/// None — f32::MAX / MIN の初期値をそのまま寸法に使わないための純関数。
pub(crate) fn segments_bbox(
    segments: &[(f32, f32, f32, f32, f32)],
) -> Option<(f32, f32, f32, f32)> {
    let (mut min_x, mut max_x) = (f32::MAX, f32::MIN);
    let (mut min_y, mut max_y) = (f32::MAX, f32::MIN);
    let mut any = false;
    for &(x0, y0, x1, y1, _) in segments {
        if ![x0, y0, x1, y1].iter().all(|v| v.is_finite()) {
            continue;
        }
        any = true;
        min_x = min_x.min(x0).min(x1);
        max_x = max_x.max(x0).max(x1);
        min_y = min_y.min(y0).min(y1);
        max_y = max_y.max(y0).max(y1);
    }
    (any && max_x > min_x && max_y > min_y).then_some((min_x, min_y, max_x, max_y))
}

pub fn extract_drawing(pdf_path: &Path) -> Result<BuildingExtract> {
    let doc = PdfDocument::open(pdf_path.to_str().unwrap())?;

    let paths = doc.extract_paths(0)?;
    let raw_line_count = paths.len();
    tracing::info!("PDF パス抽出: {} パス", raw_line_count);

    let mut all_segments: Vec<(f32, f32, f32, f32, f32)> = Vec::new();

    for path in &paths {
        let lw = path.stroke_width;
        if lw < 0.3 {
            continue;
        }
        for (x0, y0, x1, y1) in path_to_lines(path) {
            let dx = x1 - x0;
            let dy = y1 - y0;
            let length = (dx * dx + dy * dy).sqrt();
            if length < 2.0 {
                continue;
            }
            all_segments.push((x0, y0, x1, y1, lw));
        }
    }

    tracing::info!("壁線セグメント: {} 本（lw >= 0.3）", all_segments.len());

    let has_bbox = segments_bbox(&all_segments).is_some();
    let (min_x, min_y, max_x, max_y) = segments_bbox(&all_segments).unwrap_or((0.0, 0.0, 0.0, 0.0));

    // テキストを先に取り出し (pt 座標のまま)、行を復元する。
    // 縮尺・面積の検出は座標変換より前に行う必要がある (縮尺自体を text から決めるため)。
    let raw_words: Vec<RawWord> = match doc.extract_words(0) {
        Ok(words) => words
            .iter()
            .map(|w| RawWord {
                x: w.bbox.x as f64,
                y: w.bbox.y as f64,
                h: w.bbox.height as f64,
                text: w.text.clone(),
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    let text_lines = reconstruct_lines(&raw_words);

    let (scale_den, scale_source) = match detect_scale_denominator(&text_lines) {
        Some(den) => (den, "text"),
        None => (50, "default"),
    };
    let scale: f64 = 25.4 / 72.0 * scale_den as f64;
    let paper_scale = format!("1:{scale_den}");

    // 座標変換: PDF原点→建物座標（左下原点、Y上向き）
    let origin_x = min_x as f64;
    let origin_y = max_y as f64; // pdfplumber互換: Y下向き→反転

    let to_mm = |xp: f64, yp: f64| -> (f64, f64) {
        let x = (xp - origin_x) * scale;
        let y = (origin_y - yp) * scale;
        (x, y)
    };

    let mut converted_lines = Vec::new();
    for &(x0, y0, x1, y1, lw) in &all_segments {
        let (mx0, my0) = to_mm(x0 as f64, y0 as f64);
        let (mx1, my1) = to_mm(x1 as f64, y1 as f64);

        let layer = if lw >= 0.48 { "WALL-INT" } else { "WALL-EXT" };

        converted_lines.push(ExtractedLine {
            x0: mx0,
            y0: my0,
            x1: mx1,
            y1: my1,
            linewidth: lw as f64,
            layer: layer.to_string(),
        });
    }

    let bbox_width_mm = (max_x as f64 - min_x as f64) * scale;
    let bbox_height_mm = (max_y as f64 - min_y as f64) * scale;
    let bbox_area_m2 = (bbox_width_mm / 1000.0) * (bbox_height_mm / 1000.0);

    // bbox は複数平面図や寸法線も包んで外周が狂うため面積表の外形表記を優先する。
    let (width_mm, height_mm) = match detect_dims_from_lines(&text_lines) {
        Some((w, d)) => (w * 1000.0, d * 1000.0),
        None => (bbox_width_mm, bbox_height_mm),
    };

    let texts: Vec<ExtractedText> = raw_words
        .iter()
        .map(|w| {
            let (x, y) = to_mm(w.x, w.y);
            ExtractedText {
                x,
                y,
                text: w.text.clone(),
                height: (w.h * scale).max(80.0),
            }
        })
        .collect();

    let (final_area, floor_area_source) = if let Some(a) = detect_area_from_lines(&text_lines) {
        (a, "area_table")
    } else {
        let generic = text_lines
            .iter()
            .flat_map(|l| areas_in_line(l))
            .filter(|a| (50.0..10000.0).contains(a))
            .fold(None::<f64>, |acc, a| {
                Some(acc.map_or(a, |prev| prev.max(a)))
            });
        match generic {
            Some(a) => (a, "text"),
            None if has_bbox => (bbox_area_m2, "bbox"),
            None => (0.0, "none"),
        }
    };
    tracing::info!(
        floor_area_m2 = final_area,
        source = floor_area_source,
        paper_scale = %paper_scale,
        scale_source,
        "面積・縮尺の確定"
    );

    Ok(BuildingExtract {
        width_mm,
        height_mm,
        floor_area_m2: final_area,
        scale,
        paper_scale,
        floor_area_source: floor_area_source.to_string(),
        scale_source: scale_source.to_string(),
        lines: converted_lines,
        texts,
        raw_line_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(x: f64, y: f64, text: &str) -> RawWord {
        RawWord {
            x,
            y,
            h: 8.0,
            text: text.to_string(),
        }
    }

    #[test]
    fn area_table_wins_over_bbox_even_with_split_tokens() {
        let words = vec![
            w(10.0, 100.0, "延べ床面積"),
            w(60.0, 100.0, "1,320.00"),
            w(90.0, 100.0, "㎡"),
            w(100.0, 100.0, "＋"),
            w(110.0, 100.0, "71.69"),
            w(130.0, 100.0, "㎡"),
            w(140.0, 100.0, "＝"),
            w(150.0, 100.0, "1,391.69"),
            w(180.0, 100.0, "㎡"),
            w(10.0, 120.0, "建築面積"),
            w(60.0, 120.0, "1,390.00"),
            w(90.0, 120.0, "㎡"),
        ];
        let lines = reconstruct_lines(&words);
        assert_eq!(
            detect_area_from_lines(&lines),
            Some(1391.69),
            "行末の合計値を採用"
        );
    }

    #[test]
    fn area_falls_back_to_building_area() {
        let lines = vec!["建築面積 55.00×24.00 ＝ 1,390.00㎡".to_string()];
        assert_eq!(detect_area_from_lines(&lines), Some(1390.00));
    }

    #[test]
    fn scale_detected_from_split_tokens_and_title_block() {
        let words = vec![
            w(10.0, 50.0, "S＝"),
            w(20.0, 50.0, "1/200"),
            w(10.0, 300.0, "設計年月日"),
            w(60.0, 300.0, "2026/04/13"),
            w(10.0, 320.0, "縮尺"),
            w(40.0, 320.0, "1/200"),
        ];
        let lines = reconstruct_lines(&words);
        assert_eq!(detect_scale_denominator(&lines), Some(200));
    }

    #[test]
    fn scale_ignores_dates_and_unknown_denominators() {
        let lines = vec![
            "設計年月日 2026/04/13".to_string(),
            "客席 1/3 程度".to_string(),
        ];
        assert_eq!(detect_scale_denominator(&lines), None);
    }

    #[test]
    fn reconstruct_lines_groups_by_y() {
        let words = vec![w(50.0, 10.0, "B"), w(10.0, 10.5, "A"), w(10.0, 40.0, "C")];
        assert_eq!(
            reconstruct_lines(&words),
            vec!["AB".to_string(), "C".to_string()]
        );
    }

    #[test]
    fn areas_in_line_handles_comma_and_m2_notation() {
        assert_eq!(
            areas_in_line("面積 1,234.56㎡ と 78.9m2"),
            vec![1234.56, 78.9]
        );
    }

    #[test]
    fn dims_detected_from_area_table_line() {
        let lines = vec!["建築面積 55.00×24.00 ＝ 1,320.00㎡ ＋ 70.00㎡ ＝ 1,390.00㎡".to_string()];
        assert_eq!(detect_dims_from_lines(&lines), Some((55.0, 24.0)));
    }

    #[test]
    fn dims_ignore_unlabeled_lines() {
        let lines = vec!["重量シャッター W5.000×H5.000 水圧開放装置付".to_string()];
        assert_eq!(detect_dims_from_lines(&lines), None);
    }
    #[test]
    fn segments_bbox_rejects_empty_and_degenerate() {
        assert_eq!(segments_bbox(&[]), None);
        assert_eq!(segments_bbox(&[(f32::NAN, 0.0, 1.0, 1.0, 1.0)]), None);
        assert_eq!(
            segments_bbox(&[(5.0, 5.0, 5.0, 5.0, 1.0)]),
            None,
            "点は退化"
        );
        assert_eq!(
            segments_bbox(&[(0.0, 0.0, 10.0, 0.0, 1.0), (10.0, 0.0, 10.0, 20.0, 1.0)]),
            Some((0.0, 0.0, 10.0, 20.0))
        );
    }
}

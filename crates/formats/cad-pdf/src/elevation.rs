//! 立面図 PDF からの高さ情報抽出
//!
//! 立面図 PDF の特徴:
//! - 数字が **縦書き**で 1 文字ずつ分解されている (例: "4900" が "0","0","9","4" に分割)
//! - 同じ X 座標 (±2pt) のテキストを Y 座標降順でソートし結合する必要がある
//! - 横書きの寸法テキスト (例: "17000", "8500") はそのまま利用可能

use std::path::Path;

use crate::error::Result;
use crate::extract::{ExtractedText, extract_paths};

/// 立面図から抽出された情報
#[derive(Debug, Clone, Default)]
pub struct ElevationExtract {
    /// 最大高さ候補 (mm) — 縦書き結合後の数値群の最大値
    pub max_height_mm: Option<f64>,
    /// 抽出された全高さ候補 (mm)
    pub height_candidates: Vec<f64>,
    /// "GL" マーカーの出現数 (立面図の数を推定)
    pub gl_marker_count: usize,
}

/// 立面図 PDF を解析
pub fn parse_elevation(pdf_path: &Path, page_index: usize) -> Result<ElevationExtract> {
    let paths = extract_paths(pdf_path, page_index)?;
    Ok(extract_heights(&paths.texts))
}

/// テキスト群から高さ候補を抽出
pub fn extract_heights(texts: &[ExtractedText]) -> ElevationExtract {
    let mut gl_count = 0;
    let mut candidates: Vec<f64> = Vec::new();

    for t in texts {
        if t.content.contains("GL") {
            gl_count += 1;
        }
        // 横書きの数字テキスト (3 桁以上、mm 単位想定)
        if let Some(v) = parse_height_text(&t.content)
            && (1000.0..=30_000.0).contains(&v)
        {
            candidates.push(v);
        }
    }

    // 縦書き数字の結合: 同じ X 座標のグループ
    candidates.extend(collect_vertical_numbers(texts));

    // ソート & 重複除去 (近い値をまとめる)
    candidates.sort_by(|a, b| a.partial_cmp(b).unwrap());
    candidates.dedup_by(|a, b| (*a - *b).abs() < 10.0);

    let max_height_mm = candidates
        .iter()
        .cloned()
        .fold(None, |acc: Option<f64>, v| {
            Some(acc.map_or(v, |a| a.max(v)))
        });

    ElevationExtract {
        max_height_mm,
        height_candidates: candidates,
        gl_marker_count: gl_count,
    }
}

/// 横書きテキストから高さ値を抽出 (カンマ除去、数字のみ)
fn parse_height_text(s: &str) -> Option<f64> {
    let s = s.trim();
    // 「17,000」のようなカンマ区切り数字のみ
    let digits: String = s
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .filter(|c| *c != ',')
        .collect();
    if digits.is_empty() || digits.len() < 3 {
        return None;
    }
    // "4000" のような 3-5桁数字
    let v: f64 = digits.parse().ok()?;
    // テキスト全体が数字以外を含む場合 (例: "8500SDF") は除外
    let non_digit = s
        .chars()
        .filter(|c| !c.is_ascii_digit() && *c != ',' && *c != '.' && !c.is_whitespace())
        .count();
    if non_digit > 0 {
        return None;
    }
    Some(v)
}

/// 縦書き数字を結合する
///
/// 同じ X 座標 (±2pt) に 1 文字ずつ並んだテキストを Y 座標降順 (上→下) でソートし、
/// 「上桁→下桁」の順で結合する (PDF座標では Y 大きい方が上)。
fn collect_vertical_numbers(texts: &[ExtractedText]) -> Vec<f64> {
    // X 座標でグループ化 (2pt 以内)
    let mut single_digits: Vec<&ExtractedText> = texts
        .iter()
        .filter(|t| t.content.trim().len() == 1)
        .filter(|t| {
            t.content
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false)
        })
        .collect();
    single_digits.sort_by(|a, b| a.origin.x.partial_cmp(&b.origin.x).unwrap());

    let mut result = Vec::new();
    let mut i = 0;
    while i < single_digits.len() {
        let base_x = single_digits[i].origin.x;
        let mut group: Vec<&ExtractedText> = Vec::new();
        while i < single_digits.len() && (single_digits[i].origin.x - base_x).abs() <= 2.0 {
            group.push(single_digits[i]);
            i += 1;
        }
        if group.len() >= 3 {
            // Y 座標降順 (上から下)
            group.sort_by(|a, b| b.origin.y.partial_cmp(&a.origin.y).unwrap());
            // 連続性チェック: 隣接Y差が一定範囲 (3〜8pt)
            let mut is_vertical_sequence = true;
            for w in group.windows(2) {
                let dy = w[0].origin.y - w[1].origin.y;
                if !(2.0..=10.0).contains(&dy) {
                    is_vertical_sequence = false;
                    break;
                }
            }
            if is_vertical_sequence {
                let s: String = group.iter().map(|t| t.content.trim()).collect();
                if let Ok(v) = s.parse::<f64>()
                    && (1000.0..=30_000.0).contains(&v)
                {
                    result.push(v);
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::Point2D;

    fn mk_text(x: f64, y: f64, content: &str) -> ExtractedText {
        ExtractedText {
            origin: Point2D::new(x, y),
            font_size: 7.0,
            content: content.to_string(),
        }
    }

    #[test]
    fn parse_height_simple() {
        assert_eq!(parse_height_text("4000"), Some(4000.0));
        assert_eq!(parse_height_text("17,000"), Some(17000.0));
        assert_eq!(parse_height_text("8500"), Some(8500.0));
    }

    #[test]
    fn parse_height_rejects_mixed() {
        assert_eq!(parse_height_text("8500abc"), None);
        assert_eq!(parse_height_text("abc"), None);
        assert_eq!(parse_height_text("42"), None); // 2桁は短すぎ
    }

    #[test]
    fn collect_vertical_digits_forms_number() {
        // "4900" を縦書きで PDF 座標 (Y降順 = 上→下) で並べる
        let texts = vec![
            mk_text(100.0, 700.0, "4"), // 上 (千の位)
            mk_text(100.0, 696.0, "9"),
            mk_text(100.0, 692.0, "0"),
            mk_text(100.0, 688.0, "0"),
        ];
        let nums = collect_vertical_numbers(&texts);
        assert!(nums.contains(&4900.0));
    }

    #[test]
    fn vertical_requires_three_or_more_digits() {
        let texts = vec![mk_text(100.0, 700.0, "9"), mk_text(100.0, 696.0, "0")];
        let nums = collect_vertical_numbers(&texts);
        assert!(nums.is_empty());
    }

    #[test]
    fn extract_heights_finds_max() {
        let texts = vec![
            mk_text(0.0, 0.0, "GL"),
            mk_text(100.0, 100.0, "4000"),
            mk_text(200.0, 100.0, "8500"),
            mk_text(300.0, 100.0, "17,000"),
        ];
        let e = extract_heights(&texts);
        assert_eq!(e.gl_marker_count, 1);
        assert_eq!(e.max_height_mm, Some(17000.0));
    }
}

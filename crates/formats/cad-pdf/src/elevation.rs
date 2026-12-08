use std::path::Path;

use crate::error::Result;
use crate::extract::{ExtractedText, extract_paths};

#[derive(Debug, Clone, Default)]
pub struct ElevationExtract {
    pub max_height_mm: Option<f64>,
    pub height_candidates: Vec<f64>,
    pub gl_marker_count: usize,
}

pub fn parse_elevation(pdf_path: &Path, page_index: usize) -> Result<ElevationExtract> {
    let paths = extract_paths(pdf_path, page_index)?;
    Ok(extract_heights(&paths.texts))
}

pub fn extract_heights(texts: &[ExtractedText]) -> ElevationExtract {
    let mut gl_count = 0;
    let mut candidates: Vec<f64> = Vec::new();

    for t in texts {
        if t.content.contains("GL") {
            gl_count += 1;
        }
        if let Some(v) = parse_height_text(&t.content)
            && (1000.0..=30_000.0).contains(&v)
        {
            candidates.push(v);
        }
    }

    candidates.extend(collect_vertical_numbers(texts));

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

fn parse_height_text(s: &str) -> Option<f64> {
    let s = s.trim();
    let digits: String = s
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .filter(|c| *c != ',')
        .collect();
    if digits.is_empty() || digits.len() < 3 {
        return None;
    }
    let v: f64 = digits.parse().ok()?;
    let non_digit = s
        .chars()
        .filter(|c| !c.is_ascii_digit() && *c != ',' && *c != '.' && !c.is_whitespace())
        .count();
    if non_digit > 0 {
        return None;
    }
    Some(v)
}

fn collect_vertical_numbers(texts: &[ExtractedText]) -> Vec<f64> {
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
            group.sort_by(|a, b| b.origin.y.partial_cmp(&a.origin.y).unwrap());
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
        assert_eq!(parse_height_text("42"), None);
    }

    #[test]
    fn collect_vertical_digits_forms_number() {
        let texts = vec![
            mk_text(100.0, 700.0, "4"),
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

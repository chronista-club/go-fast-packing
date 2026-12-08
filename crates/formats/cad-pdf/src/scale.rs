use cad_core::Point2D;

use crate::error::{PdfError, Result};
use crate::extract::{ExtractedPaths, ExtractedText};

#[derive(Debug, Clone, Copy)]
pub struct ScaleInfo {
    pub mm_per_pt: f64,
    pub origin_pt: Point2D,
}

impl ScaleInfo {
    /// PDF 座標 (pt) から 実寸 mm 座標（左下原点、Y 上向き）に変換
    pub fn to_mm(&self, p: Point2D) -> Point2D {
        Point2D::new(
            (p.x - self.origin_pt.x) * self.mm_per_pt,
            (p.y - self.origin_pt.y) * self.mm_per_pt,
        )
    }

    pub fn length_mm(&self, length_pt: f64) -> f64 {
        length_pt * self.mm_per_pt
    }
}

#[derive(Debug, Clone)]
struct DimensionText {
    value_mm: f64,
    position: Point2D,
}

fn parse_dimension_text(t: &ExtractedText) -> Option<DimensionText> {
    let s: String = t.content.chars().filter(|c| c.is_ascii_digit()).collect();
    if s.is_empty() {
        return None;
    }
    let value = s.parse::<f64>().ok()?;

    if !(50.0..=100_000.0).contains(&value) {
        return None;
    }

    Some(DimensionText {
        value_mm: value,
        position: t.origin,
    })
}

const SCALE_MIN: f64 = 0.05;
const SCALE_MAX: f64 = 500.0;

const PLAUSIBLE_MIN: f64 = 0.1;
const PLAUSIBLE_MAX: f64 = 100.0;

pub fn detect_scale(paths: &ExtractedPaths) -> Result<ScaleInfo> {
    let dimensions: Vec<DimensionText> = paths
        .texts
        .iter()
        .filter_map(parse_dimension_text)
        .collect();

    if dimensions.len() < 2 {
        return Err(PdfError::ScaleDetection);
    }

    let mut ratios: Vec<f64> = strategy_a_repeated_dimensions(&dimensions);
    tracing::debug!("Strategy A: {} 候補", ratios.len());

    if ratios.is_empty() {
        ratios = strategy_c_nearby_lines(&dimensions, paths);
        tracing::debug!("Strategy C: {} 候補", ratios.len());
    }

    if ratios.is_empty()
        && let Some(max_dim) = dimensions
            .iter()
            .max_by(|a, b| a.value_mm.partial_cmp(&b.value_mm).unwrap())
        && let Some(longest) = paths
            .lines
            .iter()
            .filter(|l| l.linewidth >= 0.3)
            .max_by(|a, b| a.length().partial_cmp(&b.length()).unwrap())
    {
        let r = max_dim.value_mm / longest.length();
        if (PLAUSIBLE_MIN..=PLAUSIBLE_MAX).contains(&r) {
            ratios.push(r);
        }
    }

    let mm_per_pt = aggregate_ratios(ratios).ok_or(PdfError::ScaleDetection)?;

    tracing::info!("スケール推定: {:.4} mm/pt", mm_per_pt);

    let origin_pt = paths
        .lines
        .iter()
        .filter(|l| l.linewidth >= 0.3)
        .flat_map(|l| [l.start, l.end])
        .fold(Point2D::new(f64::INFINITY, f64::INFINITY), |acc, p| {
            Point2D::new(acc.x.min(p.x), acc.y.min(p.y))
        });

    if !origin_pt.x.is_finite() {
        return Err(PdfError::BuildingOutline);
    }

    Ok(ScaleInfo {
        mm_per_pt,
        origin_pt,
    })
}

fn strategy_a_repeated_dimensions(dims: &[DimensionText]) -> Vec<f64> {
    use std::collections::HashMap;

    let eps_align = 3.0;
    let mut candidates: Vec<f64> = Vec::new();

    let mut by_value: HashMap<u64, Vec<&DimensionText>> = HashMap::new();
    for d in dims {
        let key = d.value_mm.round() as u64;
        by_value.entry(key).or_default().push(d);
    }

    for group in by_value.values() {
        if group.len() < 3 {
            continue;
        }
        if group[0].value_mm < 500.0 {
            continue;
        }

        if let Some(ratio) = try_evenly_spaced(group, true, eps_align) {
            candidates.push(ratio);
        }
        if let Some(ratio) = try_evenly_spaced(group, false, eps_align) {
            candidates.push(ratio);
        }
    }

    candidates
}

fn try_evenly_spaced(group: &[&DimensionText], horizontal: bool, eps_align: f64) -> Option<f64> {
    // 水平整列: 同じ Y のもの / 垂直整列: 同じ X のもの
    // 「Y が近い」を eps_align 以内にグループ化 (最大グループを採用)
    let value_mm = group.first()?.value_mm;

    let aligned_groups = align_by(group, horizontal, eps_align);
    let biggest = aligned_groups
        .into_iter()
        .filter(|g| g.len() >= 3)
        .max_by_key(|g| g.len())?;

    let mut sorted: Vec<&DimensionText> = biggest;
    sorted.sort_by(|a, b| {
        let aa = if horizontal {
            a.position.x
        } else {
            a.position.y
        };
        let bb = if horizontal {
            b.position.x
        } else {
            b.position.y
        };
        aa.partial_cmp(&bb).unwrap()
    });

    let mut gaps: Vec<f64> = sorted
        .windows(2)
        .map(|w| {
            if horizontal {
                (w[1].position.x - w[0].position.x).abs()
            } else {
                (w[1].position.y - w[0].position.y).abs()
            }
        })
        .filter(|&g| g > 1.0)
        .collect();
    if gaps.is_empty() {
        return None;
    }
    gaps.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median_gap = gaps[gaps.len() / 2];
    if median_gap < 1e-6 {
        return None;
    }

    Some(value_mm / median_gap)
}

fn align_by<'a>(
    group: &[&'a DimensionText],
    horizontal: bool,
    eps: f64,
) -> Vec<Vec<&'a DimensionText>> {
    let key = |d: &DimensionText| -> f64 {
        if horizontal {
            d.position.y
        } else {
            d.position.x
        }
    };
    let mut sorted: Vec<&DimensionText> = group.to_vec();
    sorted.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap());

    let mut result: Vec<Vec<&DimensionText>> = Vec::new();
    let mut current: Vec<&DimensionText> = Vec::new();
    let mut anchor: Option<f64> = None;
    for d in sorted {
        let k = key(d);
        match anchor {
            Some(a) if (k - a).abs() < eps => {
                current.push(d);
            }
            _ => {
                if !current.is_empty() {
                    result.push(std::mem::take(&mut current));
                }
                anchor = Some(k);
                current.push(d);
            }
        }
    }
    if !current.is_empty() {
        result.push(current);
    }
    result
}

fn strategy_c_nearby_lines(dimensions: &[DimensionText], paths: &ExtractedPaths) -> Vec<f64> {
    let mut ratios = Vec::new();
    let eps_align = 3.0;
    for (i, a) in dimensions.iter().enumerate() {
        for b in dimensions.iter().skip(i + 1) {
            let dx = (b.position.x - a.position.x).abs();
            let dy = (b.position.y - a.position.y).abs();

            if dy < eps_align
                && dx > 20.0
                && let Some(l) = estimate_nearby_line_length(a, paths, true)
            {
                ratios.push(a.value_mm / l);
            }
            if dx < eps_align
                && dy > 20.0
                && let Some(l) = estimate_nearby_line_length(a, paths, false)
            {
                ratios.push(a.value_mm / l);
            }
        }
    }
    ratios
}

fn aggregate_ratios(ratios: Vec<f64>) -> Option<f64> {
    let valid: Vec<f64> = ratios
        .into_iter()
        .filter(|r| r.is_finite() && (SCALE_MIN..=SCALE_MAX).contains(r))
        .collect();

    if valid.is_empty() {
        return None;
    }

    let log_step = (1.05_f64).ln();
    let mut buckets: std::collections::HashMap<i64, Vec<f64>> = std::collections::HashMap::new();
    for v in &valid {
        let bin = (v.ln() / log_step).round() as i64;
        buckets.entry(bin).or_default().push(*v);
    }

    let (_, winners) = buckets
        .into_iter()
        .max_by(|a, b| a.1.len().cmp(&b.1.len()).then_with(|| b.0.cmp(&a.0)))?;

    let mut sorted = winners;
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    Some(sorted[sorted.len() / 2])
}

fn estimate_nearby_line_length(
    text: &DimensionText,
    paths: &ExtractedPaths,
    horizontal: bool,
) -> Option<f64> {
    let search_radius = 50.0;
    paths
        .lines
        .iter()
        .filter(|l| {
            let mid = Point2D::new((l.start.x + l.end.x) / 2.0, (l.start.y + l.end.y) / 2.0);
            mid.distance_to(&text.position) < search_radius
        })
        .filter(|l| {
            if horizontal {
                l.is_horizontal()
            } else {
                l.is_vertical()
            }
        })
        .map(|l| l.length())
        .filter(|&len| len > 10.0)
        .max_by(|a, b| a.partial_cmp(b).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dim(value_mm: f64, x: f64, y: f64) -> DimensionText {
        DimensionText {
            value_mm,
            position: Point2D::new(x, y),
        }
    }

    #[test]
    fn test_parse_dimension_text() {
        let t = ExtractedText {
            origin: Point2D::new(0.0, 0.0),
            font_size: 10.0,
            content: "3,640".into(),
        };
        let d = parse_dimension_text(&t).unwrap();
        assert_eq!(d.value_mm, 3640.0);
    }

    #[test]
    fn test_parse_non_dimension_text() {
        let t = ExtractedText {
            origin: Point2D::new(0.0, 0.0),
            font_size: 10.0,
            content: "LDK".into(),
        };
        assert!(parse_dimension_text(&t).is_none());
    }

    #[test]
    fn test_scale_info_to_mm() {
        let s = ScaleInfo {
            mm_per_pt: 10.0,
            origin_pt: Point2D::new(100.0, 50.0),
        };
        let p = Point2D::new(200.0, 150.0);
        let mm = s.to_mm(p);
        assert!((mm.x - 1000.0).abs() < 1e-6);
        assert!((mm.y - 1000.0).abs() < 1e-6);
    }

    #[test]
    fn test_strategy_a_repeated_dimensions() {
        let dims = vec![
            dim(1820.0, 100.0, 50.0),
            dim(1820.0, 130.0, 50.0),
            dim(1820.0, 160.0, 50.0),
        ];
        let ratios = strategy_a_repeated_dimensions(&dims);
        assert!(!ratios.is_empty(), "3 個並ぶ繰り返し寸法で候補が得られる");
        let r = ratios[0];
        assert!(
            (r - 60.666_666).abs() < 0.1,
            "1820mm / 30pt = 60.67 mm/pt, got {}",
            r
        );
    }

    #[test]
    fn test_strategy_a_ignores_when_fewer_than_three() {
        let dims = vec![
            dim(1820.0, 100.0, 50.0),
            dim(1820.0, 130.0, 50.0),
            dim(1820.0, 160.0, 200.0),
        ];
        let ratios = strategy_a_repeated_dimensions(&dims);
        assert!(
            ratios.is_empty(),
            "同じ行/列に3個未満ならグループ化せず候補から除外: got {:?}",
            ratios
        );
    }

    #[test]
    fn test_sanity_check_rejects_extreme_scale() {
        let ratios = vec![0.001, 17.6, 17.7, 1000.0];
        let result = aggregate_ratios(ratios).expect("some valid in range");
        assert!(
            (result - 17.6).abs() < 1.0,
            "妥当な 17.6 近辺が選ばれるべき: got {}",
            result
        );
    }

    #[test]
    fn test_histogram_mode_over_median() {
        let ratios = vec![10.0, 10.0, 10.0, 100.0, 150.0];
        let result = aggregate_ratios(ratios).expect("valid");
        assert!(
            (result - 10.0).abs() < 1.0,
            "多数決で 10 が選ばれるべき: got {}",
            result
        );
    }

    #[test]
    fn test_aggregate_empty() {
        assert!(aggregate_ratios(vec![]).is_none());
    }

    #[test]
    fn test_aggregate_all_invalid() {
        let ratios = vec![0.001, 1000.0, 5000.0];
        assert!(aggregate_ratios(ratios).is_none());
    }
}

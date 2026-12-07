//! スケール推定
//!
//! PDF 内の寸法テキスト（例: "3,640", "1,820"）と、それに対応する線分から
//! PDF 座標系 (pt) と実寸 (mm) の変換係数を推定する。

use cad_core::Point2D;

use crate::error::{PdfError, Result};
use crate::extract::{ExtractedPaths, ExtractedText};

/// スケール情報
#[derive(Debug, Clone, Copy)]
pub struct ScaleInfo {
    /// mm / pt — PDF 座標系 1pt が実寸何 mm に相当するか
    pub mm_per_pt: f64,
    /// 建物の左下原点 (PDF 座標、pt)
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

    /// pt の長さを mm に変換
    pub fn length_mm(&self, length_pt: f64) -> f64 {
        length_pt * self.mm_per_pt
    }
}

/// 寸法テキスト候補（数字のみの短いテキスト）
#[derive(Debug, Clone)]
struct DimensionText {
    /// 寸法値 (mm)
    value_mm: f64,
    /// PDF 座標
    position: Point2D,
}

/// テキストから寸法値らしきものを抽出
fn parse_dimension_text(t: &ExtractedText) -> Option<DimensionText> {
    // "3,640" や "1820" のような数字列
    let s: String = t.content.chars().filter(|c| c.is_ascii_digit()).collect();
    if s.is_empty() {
        return None;
    }
    let value = s.parse::<f64>().ok()?;

    // 建築図面で現れる典型的な寸法範囲 (50mm〜100m)
    if !(50.0..=100_000.0).contains(&value) {
        return None;
    }

    Some(DimensionText {
        value_mm: value,
        position: t.origin,
    })
}

/// スケールのサニティ範囲 (mm/pt)
///
/// - 下限 0.05: 超高精細印刷でも現実的ではない
/// - 上限 500: 超広域図でも現実的ではない
const SCALE_MIN: f64 = 0.05;
const SCALE_MAX: f64 = 500.0;

/// 建築図面の現実的スケール範囲 (mm/pt)
/// 用途: フォールバックで極端な値を採用しないように使う
const PLAUSIBLE_MIN: f64 = 0.1;
const PLAUSIBLE_MAX: f64 = 100.0;

/// スケール推定 (3段階戦略)
///
/// - Strategy A: 繰り返し寸法テキストの等間隔検出 (最も堅牢)
/// - Strategy C: 既存の近傍線分アプローチ (フォールバック)
///
/// 最後に [`aggregate_ratios`] でヒストグラム最頻値を選択。
pub fn detect_scale(paths: &ExtractedPaths) -> Result<ScaleInfo> {
    let dimensions: Vec<DimensionText> = paths
        .texts
        .iter()
        .filter_map(parse_dimension_text)
        .collect();

    if dimensions.len() < 2 {
        return Err(PdfError::ScaleDetection);
    }

    // Strategy A
    let mut ratios: Vec<f64> = strategy_a_repeated_dimensions(&dimensions);
    tracing::debug!("Strategy A: {} 候補", ratios.len());

    // Strategy C (A で候補が得られなかった場合のフォールバック)
    if ratios.is_empty() {
        ratios = strategy_c_nearby_lines(&dimensions, paths);
        tracing::debug!("Strategy C: {} 候補", ratios.len());
    }

    // 最終フォールバック: 最大寸法値 ÷ 最長太線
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

    // 原点推定: 最も左下の太線端点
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

/// Strategy A: 繰り返し寸法テキストの等間隔検出
///
/// 同一値のテキストが同じ行 (Y ±3pt) または列 (X ±3pt) に 3 個以上並ぶ場合、
/// テキスト中心間の間隔中央値をその寸法値に対応する長さとして採用する。
fn strategy_a_repeated_dimensions(dims: &[DimensionText]) -> Vec<f64> {
    use std::collections::HashMap;

    let eps_align = 3.0;
    let mut candidates: Vec<f64> = Vec::new();

    // 値ごとにグループ化
    let mut by_value: HashMap<u64, Vec<&DimensionText>> = HashMap::new();
    for d in dims {
        // f64 を ±1mm 精度の整数キーに
        let key = d.value_mm.round() as u64;
        by_value.entry(key).or_default().push(d);
    }

    for group in by_value.values() {
        if group.len() < 3 {
            continue;
        }
        // 小さな寸法値（壁厚 85mm 等）は等間隔で並びやすくノイズになる。
        // 建築のモジュール寸法 (910/1,820/3,640 mm 等) を使うため 500mm 以上に絞る。
        if group[0].value_mm < 500.0 {
            continue;
        }

        // 水平整列 (同じ Y) で 3 個以上
        if let Some(ratio) = try_evenly_spaced(group, true, eps_align) {
            candidates.push(ratio);
        }
        // 垂直整列 (同じ X) で 3 個以上
        if let Some(ratio) = try_evenly_spaced(group, false, eps_align) {
            candidates.push(ratio);
        }
    }

    candidates
}

/// 同じ行/列に整列していて等間隔に近い並びがあれば、 mm/pt を返す
fn try_evenly_spaced(group: &[&DimensionText], horizontal: bool, eps_align: f64) -> Option<f64> {
    // 水平整列: 同じ Y のもの / 垂直整列: 同じ X のもの
    // 「Y が近い」を eps_align 以内にグループ化 (最大グループを採用)
    let value_mm = group.first()?.value_mm;

    let aligned_groups = align_by(group, horizontal, eps_align);
    let biggest = aligned_groups
        .into_iter()
        .filter(|g| g.len() >= 3)
        .max_by_key(|g| g.len())?;

    // 整列方向でソート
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

    // 隣接間隔のメディアン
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

/// horizontal=true なら Y 座標、false なら X 座標で eps 以内にグループ化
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

/// Strategy C: 近傍線分から推定 (旧実装)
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

/// 候補の比率リストから最適スケールを集約
///
/// - サニティチェック: `SCALE_MIN..SCALE_MAX` 以外を除外
/// - ±5% バケットのヒストグラム最頻値を採用
fn aggregate_ratios(ratios: Vec<f64>) -> Option<f64> {
    let valid: Vec<f64> = ratios
        .into_iter()
        .filter(|r| r.is_finite() && (SCALE_MIN..=SCALE_MAX).contains(r))
        .collect();

    if valid.is_empty() {
        return None;
    }

    // ±5% バケット: log スケールでビン分け
    // 各値 v を bin = round(log(v) / log(1.05)) にマップ
    let log_step = (1.05_f64).ln();
    let mut buckets: std::collections::HashMap<i64, Vec<f64>> = std::collections::HashMap::new();
    for v in &valid {
        let bin = (v.ln() / log_step).round() as i64;
        buckets.entry(bin).or_default().push(*v);
    }

    // 最多バケットを探す (タイなら値が小さい方を優先)
    let (_, winners) = buckets.into_iter().max_by(|a, b| {
        a.1.len().cmp(&b.1.len()).then_with(|| b.0.cmp(&a.0)) // 同数なら小さい方 (bin 値が小さい)
    })?;

    // バケット内のメディアンを最終値に
    let mut sorted = winners;
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    Some(sorted[sorted.len() / 2])
}

/// 指定した寸法テキストの近くにある水平/垂直線の長さを推定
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

    /// "1,820" が同じ Y に等間隔3回並んでいたら、その間隔から正確なスケールが出る
    #[test]
    fn test_strategy_a_repeated_dimensions() {
        let dims = vec![
            dim(1820.0, 100.0, 50.0),
            dim(1820.0, 130.0, 50.0), // 30pt 間隔
            dim(1820.0, 160.0, 50.0),
        ];
        let ratios = strategy_a_repeated_dimensions(&dims);
        assert!(!ratios.is_empty(), "3 個並ぶ繰り返し寸法で候補が得られる");
        let r = ratios[0];
        // 1820 / 30 ≈ 60.67
        assert!(
            (r - 60.666_666).abs() < 0.1,
            "1820mm / 30pt = 60.67 mm/pt, got {}",
            r
        );
    }

    /// 同じ値が2回しか出現しない場合は候補にしない（偶然かもしれない）
    #[test]
    fn test_strategy_a_ignores_when_fewer_than_three() {
        let dims = vec![
            dim(1820.0, 100.0, 50.0),
            dim(1820.0, 130.0, 50.0),
            // 3 個目は別の Y にある → グループから外れる
            dim(1820.0, 160.0, 200.0),
        ];
        let ratios = strategy_a_repeated_dimensions(&dims);
        assert!(
            ratios.is_empty(),
            "同じ行/列に3個未満ならグループ化せず候補から除外: got {:?}",
            ratios
        );
    }

    /// サニティチェック: 極端な mm/pt は棄却
    #[test]
    fn test_sanity_check_rejects_extreme_scale() {
        // 0.001 mm/pt (小さすぎる), 1000.0 mm/pt (大きすぎる), 17.6 mm/pt (妥当)
        let ratios = vec![0.001, 17.6, 17.7, 1000.0];
        let result = aggregate_ratios(ratios).expect("some valid in range");
        // 妥当な範囲のみが残り、そこから最頻値
        assert!(
            (result - 17.6).abs() < 1.0,
            "妥当な 17.6 近辺が選ばれるべき: got {}",
            result
        );
    }

    /// 同じスケールが多数決で採用される (メディアンだとアウトライアに引っ張られるケース)
    #[test]
    fn test_histogram_mode_over_median() {
        // 10.0 が 3 回、100.0 が 1 回、150.0 が 1 回
        // メディアンなら 100、モードなら 10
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

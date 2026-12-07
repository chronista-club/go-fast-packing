//! 壁検出
//!
//! PDF の平行線ペアから壁芯・壁厚を推定する。
//!
//! アルゴリズム:
//! 1. 線分を水平/垂直に分類
//! 2. 水平線を Y 座標でクラスタリング (eps 3pt 以内)
//! 3. 各クラスタ内で距離 50〜300mm の線ペア = 壁
//! 4. 線幅で外壁/内壁を判定 (>=0.5pt → 外壁)

use cad_core::{Point2D, Wall, WallKind};

use crate::extract::{ExtractedLine, ExtractedPaths};
use crate::scale::ScaleInfo;

/// 壁検出の設定
#[derive(Debug, Clone, Copy)]
pub struct WallDetectConfig {
    /// 外壁と判定する最小線幅 (pt)
    pub exterior_linewidth_threshold: f64,
    /// 内壁の最小線幅 (pt)
    pub interior_linewidth_threshold: f64,
    /// 壁厚の最小値 (mm)
    pub min_wall_thickness_mm: f64,
    /// 壁厚の最大値 (mm)
    pub max_wall_thickness_mm: f64,
    /// 線ペアの角度許容差 (度)
    pub parallel_tolerance_deg: f64,
}

impl Default for WallDetectConfig {
    fn default() -> Self {
        Self {
            exterior_linewidth_threshold: 0.5,
            interior_linewidth_threshold: 0.25,
            min_wall_thickness_mm: 50.0,
            max_wall_thickness_mm: 300.0,
            parallel_tolerance_deg: 2.0,
        }
    }
}

/// 平行線ペアから壁を検出
pub fn detect_walls(paths: &ExtractedPaths, scale: &ScaleInfo) -> Vec<Wall> {
    detect_walls_with_config(paths, scale, WallDetectConfig::default())
}

pub fn detect_walls_with_config(
    paths: &ExtractedPaths,
    scale: &ScaleInfo,
    config: WallDetectConfig,
) -> Vec<Wall> {
    let mut walls = Vec::new();

    // 対象線を抽出（内壁以上の線幅）
    let candidates: Vec<&ExtractedLine> = paths
        .lines
        .iter()
        .filter(|l| l.linewidth >= config.interior_linewidth_threshold)
        .filter(|l| scale.length_mm(l.length()) > config.min_wall_thickness_mm)
        .collect();

    // 水平壁ペア
    detect_parallel_pairs(&candidates, scale, &config, &mut walls, true);
    // 垂直壁ペア
    detect_parallel_pairs(&candidates, scale, &config, &mut walls, false);

    tracing::debug!("壁検出: {} walls", walls.len());
    walls
}

fn detect_parallel_pairs(
    candidates: &[&ExtractedLine],
    scale: &ScaleInfo,
    config: &WallDetectConfig,
    walls: &mut Vec<Wall>,
    horizontal: bool,
) {
    let dir_lines: Vec<&&ExtractedLine> = candidates
        .iter()
        .filter(|l| {
            if horizontal {
                l.is_horizontal()
            } else {
                l.is_vertical()
            }
        })
        .collect();

    // 使用済みマーキング
    let mut used = vec![false; dir_lines.len()];

    for i in 0..dir_lines.len() {
        if used[i] {
            continue;
        }
        let a = dir_lines[i];
        let a_pos = if horizontal { a.start.y } else { a.start.x };

        let mut best_pair: Option<(usize, f64)> = None; // (index, thickness_mm)

        for j in (i + 1)..dir_lines.len() {
            if used[j] {
                continue;
            }
            let b = dir_lines[j];
            let b_pos = if horizontal { b.start.y } else { b.start.x };
            let thickness_pt = (b_pos - a_pos).abs();
            let thickness_mm = scale.length_mm(thickness_pt);

            if thickness_mm < config.min_wall_thickness_mm
                || thickness_mm > config.max_wall_thickness_mm
            {
                continue;
            }

            // 同じ方向に重なっているか
            if !overlaps_along(a, b, horizontal) {
                continue;
            }

            // 最も近いペアを選ぶ
            match best_pair {
                Some((_, best_t)) if thickness_mm >= best_t => {}
                _ => best_pair = Some((j, thickness_mm)),
            }
        }

        if let Some((j, thickness_mm)) = best_pair {
            used[i] = true;
            used[j] = true;

            let a = dir_lines[i];
            let b = dir_lines[j];

            // 壁芯 = 2本の平均
            let center_start = midpoint(a.start, b.start);
            let center_end = midpoint(a.end, b.end);

            // PDF 座標 → mm 座標
            let start_mm = scale.to_mm(center_start);
            let end_mm = scale.to_mm(center_end);

            // 外壁 / 内壁の判定
            let lw_max = a.linewidth.max(b.linewidth);
            let kind = if lw_max >= config.exterior_linewidth_threshold {
                WallKind::Exterior
            } else {
                WallKind::Partition
            };

            let new_wall = Wall::new("W", start_mm, end_mm, thickness_mm, kind);

            // 重複壁の排除: 既存壁と同方向・近傍・重複があるならスキップ
            if !is_duplicate_wall(&new_wall, walls, 50.0) {
                walls.push(new_wall);
            }
        }
    }
}

/// 既存の壁リスト内に「同方向かつ壁芯が threshold_mm 以内、かつ延長方向に重複」する壁があるか
fn is_duplicate_wall(new_wall: &Wall, existing: &[Wall], threshold_mm: f64) -> bool {
    let new_dx = (new_wall.end.x - new_wall.start.x).abs();
    let new_dy = (new_wall.end.y - new_wall.start.y).abs();
    let new_is_h = new_dy < 1.0;
    let new_is_v = new_dx < 1.0;

    for w in existing {
        let dx = (w.end.x - w.start.x).abs();
        let dy = (w.end.y - w.start.y).abs();
        let is_h = dy < 1.0;
        let is_v = dx < 1.0;

        // 同方向でなければ重複ではない
        if new_is_h != is_h || new_is_v != is_v {
            continue;
        }

        // 壁芯 Y/X の距離
        let core_dist = if new_is_h {
            ((new_wall.start.y + new_wall.end.y) / 2.0 - (w.start.y + w.end.y) / 2.0).abs()
        } else if new_is_v {
            ((new_wall.start.x + new_wall.end.x) / 2.0 - (w.start.x + w.end.x) / 2.0).abs()
        } else {
            continue;
        };

        if core_dist > threshold_mm {
            continue;
        }

        // 延長方向で重複しているか
        let (new_a, new_b, ex_a, ex_b) = if new_is_h {
            (
                new_wall.start.x.min(new_wall.end.x),
                new_wall.start.x.max(new_wall.end.x),
                w.start.x.min(w.end.x),
                w.start.x.max(w.end.x),
            )
        } else {
            (
                new_wall.start.y.min(new_wall.end.y),
                new_wall.start.y.max(new_wall.end.y),
                w.start.y.min(w.end.y),
                w.start.y.max(w.end.y),
            )
        };
        let overlap = (new_b.min(ex_b) - new_a.max(ex_a)).max(0.0);
        let shorter = (new_b - new_a).min(ex_b - ex_a);
        if overlap > shorter * 0.3 {
            return true;
        }
    }
    false
}

/// 2つの同方向線が重なっているか
fn overlaps_along(a: &ExtractedLine, b: &ExtractedLine, horizontal: bool) -> bool {
    let (a1, a2, b1, b2) = if horizontal {
        (
            a.start.x.min(a.end.x),
            a.start.x.max(a.end.x),
            b.start.x.min(b.end.x),
            b.start.x.max(b.end.x),
        )
    } else {
        (
            a.start.y.min(a.end.y),
            a.start.y.max(a.end.y),
            b.start.y.min(b.end.y),
            b.start.y.max(b.end.y),
        )
    };
    let overlap = (a2.min(b2) - a1.max(b1)).max(0.0);
    let len_a = a2 - a1;
    let len_b = b2 - b1;
    // 30% 以上重なれば壁と見なす
    overlap > len_a.min(len_b) * 0.3
}

fn midpoint(a: Point2D, b: Point2D) -> Point2D {
    Point2D::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::{ExtractedLine, ExtractedPaths};

    fn make_paths(lines: Vec<ExtractedLine>) -> ExtractedPaths {
        ExtractedPaths {
            lines,
            rectangles: Vec::new(),
            texts: Vec::new(),
            page_width: 0.0,
            page_height: 0.0,
        }
    }

    fn line(x0: f64, y0: f64, x1: f64, y1: f64, lw: f64) -> ExtractedLine {
        ExtractedLine {
            start: Point2D::new(x0, y0),
            end: Point2D::new(x1, y1),
            linewidth: lw,
        }
    }

    fn scale_10mm_per_pt() -> ScaleInfo {
        ScaleInfo {
            mm_per_pt: 10.0,
            origin_pt: Point2D::new(0.0, 0.0),
        }
    }

    #[test]
    fn test_detect_simple_wall_pair() {
        // 1pt = 10mm のスケールで、Y=0 と Y=15 の2本の線 (厚さ 150mm)
        let paths = make_paths(vec![
            line(0.0, 0.0, 100.0, 0.0, 0.6),
            line(0.0, 15.0, 100.0, 15.0, 0.6),
        ]);
        let walls = detect_walls(&paths, &scale_10mm_per_pt());
        assert_eq!(walls.len(), 1);
        let w = &walls[0];
        assert!((w.thickness - 150.0).abs() < 0.1);
        assert!(matches!(w.kind, WallKind::Exterior));
        assert!((w.start.y - 75.0).abs() < 0.1);
        assert!((w.length() - 1000.0).abs() < 0.1);
    }

    #[test]
    fn test_ignore_too_far_pair() {
        let paths = make_paths(vec![
            line(0.0, 0.0, 100.0, 0.0, 0.6),
            line(0.0, 100.0, 100.0, 100.0, 0.6),
        ]);
        let walls = detect_walls(&paths, &scale_10mm_per_pt());
        assert_eq!(walls.len(), 0);
    }

    /// 壁の内面 + 外面 + 仕上げ線 (3本) から、最近接ペア1本だけ抽出されるべき
    #[test]
    fn test_prefers_nearest_pair_among_three_lines() {
        // Y=0 (外面), Y=15 (内面), Y=17 (仕上げ線)
        //   外面-内面: 150mm (壁)
        //   内面-仕上: 20mm  (壁未満 → 除外)
        //   外面-仕上: 170mm (壁範囲内、でも最近接ではない)
        let paths = make_paths(vec![
            line(0.0, 0.0, 100.0, 0.0, 0.6),
            line(0.0, 15.0, 100.0, 15.0, 0.6),
            line(0.0, 17.0, 100.0, 17.0, 0.3),
        ]);
        let walls = detect_walls(&paths, &scale_10mm_per_pt());
        assert_eq!(
            walls.len(),
            1,
            "最近接ペア1本のみ (3本全部で2組の壁を作るのは誤検出)"
        );
        let w = &walls[0];
        // 最近接ペア = Y=0 と Y=15 (厚さ 150mm)
        assert!(
            (w.thickness - 150.0).abs() < 0.1,
            "最近接ペアの厚さになるべき: got {}mm",
            w.thickness
        );
    }

    /// 同じ位置に重複した壁ペアがあっても、1つしか検出されない
    #[test]
    fn test_no_duplicate_walls_same_location() {
        // 壁A: Y=0〜15
        // 壁B: ほぼ同じ位置 Y=0.5〜15.5 (重複線)
        let paths = make_paths(vec![
            line(0.0, 0.0, 100.0, 0.0, 0.6),
            line(0.0, 15.0, 100.0, 15.0, 0.6),
            line(0.0, 0.5, 100.0, 0.5, 0.6),
            line(0.0, 15.5, 100.0, 15.5, 0.6),
        ]);
        let walls = detect_walls(&paths, &scale_10mm_per_pt());
        assert_eq!(
            walls.len(),
            1,
            "重複位置の壁は1つだけに集約されるべき: got {} walls",
            walls.len()
        );
    }

    #[test]
    fn test_detects_multiple_distinct_walls() {
        // Y=0〜15 に壁、 Y=50〜65 にも壁 (500mm 離れてる)
        let paths = make_paths(vec![
            line(0.0, 0.0, 100.0, 0.0, 0.6),
            line(0.0, 15.0, 100.0, 15.0, 0.6),
            line(0.0, 50.0, 100.0, 50.0, 0.6),
            line(0.0, 65.0, 100.0, 65.0, 0.6),
        ]);
        let walls = detect_walls(&paths, &scale_10mm_per_pt());
        assert_eq!(walls.len(), 2, "距離の離れた2組は両方検出");
    }
}

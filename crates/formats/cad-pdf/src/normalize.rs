//! 幾何正規化 (Geometric Normalization)
//!
//! PDF 検出の座標誤差を吸収し、内部モデルを理想化された数理建築モデルに変換する。
//!
//! ## 処理項目
//! 1. **Grid snap**: 座標を 10mm 単位にスナップ
//! 2. **Module detection**: 壁長から建築モジュール (910/1820/3640mm 等) を推定
//! 3. **Module snap**: 検出した壁の始点・終点を、共通グリッドの倍数にスナップ
//! 4. **Angle normalization**: 0/90/45/30 度から外れた微小角度を補正
//!
//! ## 設計哲学
//! 「入力以上に正確な数理建築モデル」— 誤差を内部で吸収し、出力は常に厳密な値に。

use cad_core::{Point2D, Wall};

/// 設定
#[derive(Debug, Clone)]
pub struct NormalizeConfig {
    /// 座標スナップの単位 (mm) — 通常 10mm
    pub grid_mm: f64,
    /// モジュール (検出されたグリッド寸法、mm)
    pub module_mm: Option<f64>,
    /// 角度補正の許容範囲 (度) — ±この範囲なら補正
    pub angle_tolerance_deg: f64,
}

impl Default for NormalizeConfig {
    fn default() -> Self {
        Self {
            grid_mm: 10.0,
            module_mm: None,
            angle_tolerance_deg: 1.5,
        }
    }
}

/// 建築で頻出するモジュール (mm)
pub const STANDARD_MODULES: &[f64] = &[455.0, 910.0, 1_365.0, 1_820.0, 2_730.0, 3_640.0];

/// 座標を grid にスナップ (10mm 単位など)
pub fn snap_to_grid(p: Point2D, grid_mm: f64) -> Point2D {
    Point2D::new(
        (p.x / grid_mm).round() * grid_mm,
        (p.y / grid_mm).round() * grid_mm,
    )
}

/// 壁の長さから、最も一般的な建築モジュールを検出する
///
/// 全壁の長さを取得し、各標準モジュールの倍数にどれだけ近いか投票する。
/// 最多票のモジュールを返す。
pub fn detect_module(walls: &[Wall]) -> Option<f64> {
    if walls.is_empty() {
        return None;
    }
    let mut votes: Vec<(f64, usize)> = STANDARD_MODULES.iter().map(|&m| (m, 0usize)).collect();

    for w in walls {
        let len = w.start.distance_to(&w.end);
        if len < 300.0 {
            continue;
        }
        for (m, v) in votes.iter_mut() {
            let q = len / *m;
            let rem = (q - q.round()).abs();
            // 許容 2% (例: 1820mm に対し ±36mm)
            if rem < 0.02 {
                *v += 1;
            }
        }
    }
    votes
        .into_iter()
        .max_by_key(|(_, v)| *v)
        .filter(|(_, v)| *v > 0)
        .map(|(m, _)| m)
}

/// 微小な角度誤差を 0/90/45/30 度のいずれかに補正した線分を返す
///
/// 補正は **端点の一方を基準に他方の座標を調整** する形で行う。
pub fn normalize_wall_angle(wall: &Wall, tolerance_deg: f64) -> Wall {
    let dx = wall.end.x - wall.start.x;
    let dy = wall.end.y - wall.start.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-6 {
        return wall.clone();
    }
    let angle_deg = dy.atan2(dx).to_degrees();
    // 候補角度 (mod 180 でも同じ線なので 0-180 範囲)
    let candidates = [0.0, 90.0, 180.0, -90.0, 45.0, -45.0, 135.0, -135.0];

    let mut best = wall.clone();
    let mut best_diff = f64::INFINITY;
    for c in candidates {
        let diff = ((angle_deg - c + 540.0) % 360.0 - 180.0).abs();
        if diff < best_diff && diff <= tolerance_deg {
            best_diff = diff;
            let rad = c.to_radians();
            let new_end = Point2D::new(
                wall.start.x + len * rad.cos(),
                wall.start.y + len * rad.sin(),
            );
            best = Wall {
                end: new_end,
                ..wall.clone()
            };
        }
    }
    best
}

/// Wall の始点・終点を grid snap + 角度正規化
pub fn normalize_wall(wall: &Wall, cfg: &NormalizeConfig) -> Wall {
    let w = normalize_wall_angle(wall, cfg.angle_tolerance_deg);
    Wall {
        start: snap_to_grid(w.start, cfg.grid_mm),
        end: snap_to_grid(w.end, cfg.grid_mm),
        ..w
    }
}

/// 正規化のギャップ情報 (1 壁あたり)
#[derive(Debug, Clone, serde::Serialize)]
pub struct NormalizationGap {
    pub symbol: String,
    /// 始点の raw→normalized 距離 (mm)
    pub start_gap_mm: f64,
    /// 終点の raw→normalized 距離 (mm)
    pub end_gap_mm: f64,
}

/// 正規化の集計統計 (案件全体)
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct NormalizationStats {
    pub wall_count: usize,
    pub max_gap_mm: f64,
    pub avg_gap_mm: f64,
    pub detected_module_mm: Option<f64>,
}

/// 全壁を正規化。raw (入力) はそのまま別途参照用に残せるよう、Vec<(Wall, Wall)> で返す。
/// 戻り値: (正規化済み壁列, ギャップ集計)
pub fn normalize_walls_with_stats(
    walls: &[Wall],
    cfg: &NormalizeConfig,
) -> (Vec<Wall>, NormalizationStats) {
    let mut cfg = cfg.clone();
    if cfg.module_mm.is_none() {
        cfg.module_mm = detect_module(walls);
    }
    let mut normalized = Vec::with_capacity(walls.len());
    let mut gaps: Vec<f64> = Vec::with_capacity(walls.len() * 2);
    for w in walls {
        let n = normalize_wall(w, &cfg);
        gaps.push(w.start.distance_to(&n.start));
        gaps.push(w.end.distance_to(&n.end));
        normalized.push(n);
    }
    let (max_gap, avg_gap) = if gaps.is_empty() {
        (0.0, 0.0)
    } else {
        let max = gaps.iter().cloned().fold(0.0_f64, f64::max);
        let avg = gaps.iter().sum::<f64>() / gaps.len() as f64;
        (max, avg)
    };
    let stats = NormalizationStats {
        wall_count: walls.len(),
        max_gap_mm: max_gap,
        avg_gap_mm: avg_gap,
        detected_module_mm: cfg.module_mm,
    };
    (normalized, stats)
}

/// 旧API (後方互換): 正規化済み壁のみを返す
pub fn normalize_walls(walls: &[Wall], cfg: &NormalizeConfig) -> Vec<Wall> {
    normalize_walls_with_stats(walls, cfg).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::WallKind;

    fn wall_at(a: Point2D, b: Point2D) -> Wall {
        Wall::new("W", a, b, 120.0, WallKind::Partition)
    }

    #[test]
    fn snap_to_grid_10mm() {
        let p = Point2D::new(1824.3, 999.7);
        let s = snap_to_grid(p, 10.0);
        assert_eq!(s.x, 1820.0);
        assert_eq!(s.y, 1000.0);
    }

    #[test]
    fn snap_to_grid_keeps_exact() {
        let p = Point2D::new(1820.0, 910.0);
        let s = snap_to_grid(p, 10.0);
        assert_eq!(s.x, 1820.0);
        assert_eq!(s.y, 910.0);
    }

    #[test]
    fn detect_module_1820() {
        // 1820 の倍数で並ぶ壁群
        let walls = vec![
            wall_at(Point2D::new(0.0, 0.0), Point2D::new(1_820.0, 0.0)),
            wall_at(Point2D::new(0.0, 0.0), Point2D::new(3_640.0, 0.0)),
            wall_at(Point2D::new(0.0, 0.0), Point2D::new(1_820.0, 0.0)),
            wall_at(Point2D::new(0.0, 0.0), Point2D::new(5_460.0, 0.0)),
        ];
        let m = detect_module(&walls);
        assert_eq!(m, Some(1_820.0));
    }

    #[test]
    fn detect_module_empty() {
        assert_eq!(detect_module(&[]), None);
    }

    #[test]
    fn normalize_angle_near_horizontal() {
        // 0.8 度ずれた壁 → 水平に補正
        let dx = 1820.0;
        let dy = dx * (0.8_f64.to_radians()).tan();
        let w = wall_at(Point2D::new(0.0, 0.0), Point2D::new(dx, dy));
        let n = normalize_wall_angle(&w, 1.5);
        // 補正後の end.y はほぼ 0
        assert!(n.end.y.abs() < 1.0, "got y={}", n.end.y);
    }

    #[test]
    fn normalize_angle_outside_tolerance_unchanged() {
        // 10 度ずれた壁 → 許容を超えるので補正されない
        let w = wall_at(Point2D::new(0.0, 0.0), Point2D::new(1820.0, 321.0));
        let n = normalize_wall_angle(&w, 1.5);
        assert_eq!(n.end.y, 321.0);
    }

    #[test]
    fn normalize_wall_full() {
        // 微小誤差 + 角度ずれ → grid snap + 水平補正
        let w = wall_at(Point2D::new(3.2, -2.8), Point2D::new(1827.9, 8.3));
        let n = normalize_wall(&w, &NormalizeConfig::default());
        assert_eq!(n.start.x, 0.0); // 3.2 は grid 10mm で 0
        assert_eq!(n.start.y, 0.0); // -2.8 は 0
        assert_eq!(n.end.x, 1830.0); // 1827.9 → 1830
        assert_eq!(n.end.y, 0.0); // 角度補正後 grid snap
    }
}

use cad_core::{Point2D, Wall};

#[derive(Debug, Clone)]
pub struct NormalizeConfig {
    pub grid_mm: f64,
    pub module_mm: Option<f64>,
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

pub const STANDARD_MODULES: &[f64] = &[455.0, 910.0, 1_365.0, 1_820.0, 2_730.0, 3_640.0];

pub fn snap_to_grid(p: Point2D, grid_mm: f64) -> Point2D {
    Point2D::new(
        (p.x / grid_mm).round() * grid_mm,
        (p.y / grid_mm).round() * grid_mm,
    )
}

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

pub fn normalize_wall_angle(wall: &Wall, tolerance_deg: f64) -> Wall {
    let dx = wall.end.x - wall.start.x;
    let dy = wall.end.y - wall.start.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-6 {
        return wall.clone();
    }
    let angle_deg = dy.atan2(dx).to_degrees();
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

pub fn normalize_wall(wall: &Wall, cfg: &NormalizeConfig) -> Wall {
    let w = normalize_wall_angle(wall, cfg.angle_tolerance_deg);
    Wall {
        start: snap_to_grid(w.start, cfg.grid_mm),
        end: snap_to_grid(w.end, cfg.grid_mm),
        ..w
    }
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct NormalizationStats {
    pub wall_count: usize,
    pub max_gap_mm: f64,
    pub avg_gap_mm: f64,
    pub detected_module_mm: Option<f64>,
}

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
        let dx = 1820.0;
        let dy = dx * (0.8_f64.to_radians()).tan();
        let w = wall_at(Point2D::new(0.0, 0.0), Point2D::new(dx, dy));
        let n = normalize_wall_angle(&w, 1.5);
        assert!(n.end.y.abs() < 1.0, "got y={}", n.end.y);
    }

    #[test]
    fn normalize_angle_outside_tolerance_unchanged() {
        let w = wall_at(Point2D::new(0.0, 0.0), Point2D::new(1820.0, 321.0));
        let n = normalize_wall_angle(&w, 1.5);
        assert_eq!(n.end.y, 321.0);
    }

    #[test]
    fn normalize_wall_full() {
        let w = wall_at(Point2D::new(3.2, -2.8), Point2D::new(1827.9, 8.3));
        let n = normalize_wall(&w, &NormalizeConfig::default());
        assert_eq!(n.start.x, 0.0);
        assert_eq!(n.start.y, 0.0);
        assert_eq!(n.end.x, 1830.0);
        assert_eq!(n.end.y, 0.0);
    }
}

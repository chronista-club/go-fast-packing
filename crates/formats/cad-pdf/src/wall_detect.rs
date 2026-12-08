use cad_core::{Point2D, Wall, WallKind};

use crate::extract::{ExtractedLine, ExtractedPaths};
use crate::scale::ScaleInfo;

#[derive(Debug, Clone, Copy)]
pub struct WallDetectConfig {
    pub exterior_linewidth_threshold: f64,
    pub interior_linewidth_threshold: f64,
    pub min_wall_thickness_mm: f64,
    pub max_wall_thickness_mm: f64,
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

pub fn detect_walls(paths: &ExtractedPaths, scale: &ScaleInfo) -> Vec<Wall> {
    detect_walls_with_config(paths, scale, WallDetectConfig::default())
}

pub fn detect_walls_with_config(
    paths: &ExtractedPaths,
    scale: &ScaleInfo,
    config: WallDetectConfig,
) -> Vec<Wall> {
    let mut walls = Vec::new();

    let candidates: Vec<&ExtractedLine> = paths
        .lines
        .iter()
        .filter(|l| l.linewidth >= config.interior_linewidth_threshold)
        .filter(|l| scale.length_mm(l.length()) > config.min_wall_thickness_mm)
        .collect();

    detect_parallel_pairs(&candidates, scale, &config, &mut walls, true);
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

    let mut used = vec![false; dir_lines.len()];

    for i in 0..dir_lines.len() {
        if used[i] {
            continue;
        }
        let a = dir_lines[i];
        let a_pos = if horizontal { a.start.y } else { a.start.x };

        let mut best_pair: Option<(usize, f64)> = None;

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

            if !overlaps_along(a, b, horizontal) {
                continue;
            }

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

            let center_start = midpoint(a.start, b.start);
            let center_end = midpoint(a.end, b.end);

            let start_mm = scale.to_mm(center_start);
            let end_mm = scale.to_mm(center_end);

            let lw_max = a.linewidth.max(b.linewidth);
            let kind = if lw_max >= config.exterior_linewidth_threshold {
                WallKind::Exterior
            } else {
                WallKind::Partition
            };

            let new_wall = Wall::new("W", start_mm, end_mm, thickness_mm, kind);

            if !is_duplicate_wall(&new_wall, walls, 50.0) {
                walls.push(new_wall);
            }
        }
    }
}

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

        if new_is_h != is_h || new_is_v != is_v {
            continue;
        }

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

    #[test]
    fn test_prefers_nearest_pair_among_three_lines() {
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
        assert!(
            (w.thickness - 150.0).abs() < 0.1,
            "最近接ペアの厚さになるべき: got {}mm",
            w.thickness
        );
    }

    #[test]
    fn test_no_duplicate_walls_same_location() {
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

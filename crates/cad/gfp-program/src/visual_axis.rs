use cad_core::Project;
use cad_core::Space;
use cad_core::units::Point2D;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::spec::DesignSpec;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VisualAxisCheck {
    pub axes: Vec<AxisResult>,
    pub all_passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AxisResult {
    pub name: String,
    pub from: String,
    pub to: String,
    pub passes: Vec<String>,
    pub status: AxisStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AxisStatus {
    Passed,
    Blocked { obstacle: String },
    Unresolved { reason: String },
}

pub fn check_visual_axes(spec: &DesignSpec, project: &Project) -> VisualAxisCheck {
    let spaces: Vec<(f64, &Space)> = project
        .sites
        .iter()
        .flat_map(|s| s.buildings.iter())
        .flat_map(|b| b.floors.iter())
        .flat_map(|f| f.spaces.iter().map(move |sp| (f.level, sp)))
        .collect();

    let wings = crate::wing::collect_wings(spec);
    let axes: Vec<AxisResult> = spec
        .visual_axes
        .iter()
        .map(|axis| {
            let resolve_anchor = |name: &str| -> Option<Point2D> {
                project
                    .sites
                    .first()
                    .and_then(|s| crate::anchor::resolve_garden_anchor(&s.boundaries, name))
            };
            let resolve = |name: &str| {
                find_centroid(&spaces, name)
                    .or_else(|| crate::wing::resolve_wing_centroid(spec, project, name))
                    .or_else(|| resolve_anchor(name))
            };
            let from_pt = resolve(&axis.from);
            let to_pt = resolve(&axis.to);
            let unresolved_passes: Vec<_> = axis
                .passes
                .iter()
                .filter(|name| resolve(name).is_none())
                .map(String::as_str)
                .collect();
            let status = match (from_pt, to_pt) {
                _ if !unresolved_passes.is_empty() => AxisStatus::Unresolved {
                    reason: format!("passes unresolved: {}", unresolved_passes.join(", ")),
                },
                (Some(a), Some(b)) if a.x == b.x && a.y == b.y => AxisStatus::Unresolved {
                    reason: "from/to resolve to the same point (zero-length axis)".into(),
                },
                (Some(a), Some(b)) => {
                    let exempt = build_exempt_set(axis, &wings);
                    blocked_by_obstacle(a, b, &spaces, &exempt, axis.floor)
                        .map(|name| AxisStatus::Blocked { obstacle: name })
                        .unwrap_or(AxisStatus::Passed)
                }
                _ => AxisStatus::Unresolved {
                    reason: format!(
                        "from='{}' (resolved={}) / to='{}' (resolved={})",
                        axis.from,
                        from_pt.is_some(),
                        axis.to,
                        to_pt.is_some()
                    ),
                },
            };
            AxisResult {
                name: axis.name.clone(),
                from: axis.from.clone(),
                to: axis.to.clone(),
                passes: axis.passes.clone(),
                status,
            }
        })
        .collect();

    let all_passed = axes.iter().all(|a| matches!(a.status, AxisStatus::Passed));

    for ar in &axes {
        match &ar.status {
            AxisStatus::Blocked { obstacle } => {
                tracing::warn!(
                    axis = %ar.name,
                    from = %ar.from,
                    to = %ar.to,
                    obstacle = %obstacle,
                    "A6 visual axis blocked by obstacle"
                );
            }
            AxisStatus::Unresolved { reason } => {
                tracing::warn!(
                    axis = %ar.name,
                    reason = %reason,
                    "A6 visual axis unresolved or zero-length"
                );
            }
            AxisStatus::Passed => {}
        }
    }

    VisualAxisCheck { axes, all_passed }
}

fn find_centroid(spaces: &[(f64, &Space)], name: &str) -> Option<Point2D> {
    spaces
        .iter()
        .find(|(_, s)| s.name == name)
        .filter(|(_, s)| !s.boundary.points.is_empty())
        .map(|(_, s)| centroid(&s.boundary.points))
}

fn centroid(points: &[Point2D]) -> Point2D {
    let n = points.len() as f64;
    let sx: f64 = points.iter().map(|p| p.x).sum();
    let sy: f64 = points.iter().map(|p| p.y).sum();
    Point2D {
        x: sx / n,
        y: sy / n,
    }
}

fn build_exempt_set(
    axis: &crate::spec::VisualAxisSpec,
    wings: &[crate::wing::Wing],
) -> HashSet<String> {
    let mut set: HashSet<String> = std::iter::once(axis.from.clone())
        .chain(std::iter::once(axis.to.clone()))
        .chain(axis.passes.iter().cloned())
        .collect();
    for r in std::iter::once(&axis.from)
        .chain(std::iter::once(&axis.to))
        .chain(axis.passes.iter())
    {
        if let Some(wing_name) = r.strip_suffix("-wing")
            && let Some(w) = wings.iter().find(|w| w.name == wing_name)
        {
            for sp in &w.spaces {
                set.insert(sp.clone());
            }
        }
    }
    set
}

fn blocked_by_obstacle(
    a: Point2D,
    b: Point2D,
    spaces: &[(f64, &Space)],
    exempt: &HashSet<String>,
    axis_floor_m: Option<f64>,
) -> Option<String> {
    for (level, space) in spaces {
        if matches!(space.use_type, cad_core::SpaceUseType::Void) {
            continue;
        }
        let in_scope = match axis_floor_m {
            Some(f) => (level - f * 1000.0).abs() < 1e-6,
            None => *level >= 0.0,
        };
        if !in_scope {
            continue;
        }
        if exempt.contains(&space.name) {
            continue;
        }
        if segment_intersects_polygon(a, b, &space.boundary.points) {
            return Some(space.name.clone());
        }
    }
    None
}

fn segment_intersects_polygon(a: Point2D, b: Point2D, polygon: &[Point2D]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    if point_inside_polygon(a, polygon) || point_inside_polygon(b, polygon) {
        return true;
    }

    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let length_sq = dx * dx + dy * dy;
    if length_sq == 0.0 {
        return false;
    }
    let mut cuts = vec![0.0, 1.0];
    for i in 0..polygon.len() {
        let c = polygon[i];
        let d = polygon[(i + 1) % polygon.len()];
        let ex = d.x - c.x;
        let ey = d.y - c.y;
        let denom = dx * ey - dy * ex;
        if denom != 0.0 {
            let t = ((c.x - a.x) * ey - (c.y - a.y) * ex) / denom;
            let u = ((c.x - a.x) * dy - (c.y - a.y) * dx) / denom;
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                cuts.push(t);
            }
        } else if direction(a, b, c).abs() < 1e-9 {
            for p in [c, d] {
                cuts.push((((p.x - a.x) * dx + (p.y - a.y) * dy) / length_sq).clamp(0.0, 1.0));
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    cuts.windows(2).any(|interval| {
        let t = (interval[0] + interval[1]) / 2.0;
        point_inside_polygon(Point2D::new(a.x + t * dx, a.y + t * dy), polygon)
    })
}

fn point_inside_polygon(p: Point2D, polygon: &[Point2D]) -> bool {
    let mut inside = false;
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[(i + 1) % polygon.len()];
        if direction(a, b, p).abs() < 1e-9
            && (a.x.min(b.x)..=a.x.max(b.x)).contains(&p.x)
            && (a.y.min(b.y)..=a.y.max(b.y)).contains(&p.y)
        {
            return false;
        }
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (b.x - a.x) * (p.y - a.y) / (b.y - a.y) {
            inside = !inside;
        }
    }
    inside
}

/// Cormen 形式の cross product `(p2-p1) × (p3-p1)`:
/// >0 = p3 が線分 p1→p2 の左 (CCW)、<0 = 右、=0 = 共線。
fn direction(p1: Point2D, p2: Point2D, p3: Point2D) -> f64 {
    (p2.x - p1.x) * (p3.y - p1.y) - (p2.y - p1.y) * (p3.x - p1.x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Vec<Point2D> {
        vec![
            Point2D { x, y },
            Point2D { x: x + w, y },
            Point2D { x: x + w, y: y + h },
            Point2D { x, y: y + h },
        ]
    }

    #[test]
    fn segment_does_not_intersect_far_polygon() {
        assert!(!segment_intersects_polygon(
            Point2D { x: 0.0, y: 0.0 },
            Point2D { x: 10.0, y: 0.0 },
            &rect(100.0, 100.0, 10.0, 10.0)
        ));
    }

    #[test]
    fn segment_intersects_through_polygon() {
        assert!(segment_intersects_polygon(
            Point2D { x: 0.0, y: 5.0 },
            Point2D { x: 20.0, y: 5.0 },
            &rect(5.0, 0.0, 10.0, 10.0)
        ));
    }

    #[test]
    fn direction_sign_consistent() {
        let p1 = Point2D { x: 0.0, y: 0.0 };
        let p2 = Point2D { x: 10.0, y: 0.0 };
        let p3 = Point2D { x: 5.0, y: 5.0 };
        assert!(direction(p1, p2, p3) > 0.0);
    }

    fn mk_space(name: &str, points: Vec<Point2D>) -> Space {
        Space {
            id: uuid::Uuid::nil(),
            name: name.into(),
            symbol: String::new(),
            boundary: cad_core::space::Boundary::from(points),
            use_type: cad_core::SpaceUseType::Unknown,
            is_habitable: false,
            ceiling_height: None,
            level_range: None,
            interior_fire_restriction: cad_core::material::InteriorFireResistance::default(),
            finishes: cad_core::space::SpaceFinishes::default(),
            smoke_exhaust: None,
            evacuation_distance: None,
            floor_substrate: None,
            wall_ids: Vec::new(),
        }
    }

    #[test]
    fn axis_floor_filter_excludes_other_levels() {
        let genkan = mk_space("genkan", rect(5.0, 0.0, 10.0, 10.0));
        let spaces: Vec<(f64, &Space)> = vec![(0.0, &genkan)];
        let exempt = HashSet::new();
        let result = blocked_by_obstacle(
            Point2D { x: 0.0, y: 5.0 },
            Point2D { x: 20.0, y: 5.0 },
            &spaces,
            &exempt,
            Some(0.6),
        );
        assert!(
            result.is_none(),
            "axis_floor=0.6 should skip Space at level 0.0"
        );
    }

    #[test]
    fn axis_floor_none_blocks_above_ground_obstacles() {
        let genkan = mk_space("genkan", rect(5.0, 0.0, 10.0, 10.0));
        let spaces: Vec<(f64, &Space)> = vec![(0.0, &genkan)];
        let exempt = HashSet::new();
        let result = blocked_by_obstacle(
            Point2D { x: 0.0, y: 5.0 },
            Point2D { x: 20.0, y: 5.0 },
            &spaces,
            &exempt,
            None,
        );
        assert_eq!(result.as_deref(), Some("genkan"));
    }
}

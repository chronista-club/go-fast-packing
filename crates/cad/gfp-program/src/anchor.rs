use cad_core::site::Boundary;
use cad_core::units::Point2D;

pub fn resolve_garden_anchor(boundaries: &[Boundary], name: &str) -> Option<Point2D> {
    let dir = name.strip_suffix("-garden")?;
    let points: Vec<Point2D> = boundaries
        .iter()
        .flat_map(|b| b.points.iter().copied())
        .collect();
    if points.is_empty() {
        return None;
    }
    let min_x = points.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
    let max_x = points.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
    let min_y = points.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let max_y = points.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
    let mid_x = (min_x + max_x) / 2.0;
    let mid_y = (min_y + max_y) / 2.0;
    match dir {
        "south" => Some(Point2D { x: mid_x, y: min_y }),
        "north" => Some(Point2D { x: mid_x, y: max_y }),
        "east" => Some(Point2D { x: max_x, y: mid_y }),
        "west" => Some(Point2D { x: min_x, y: mid_y }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::site::BoundaryKind;

    fn boundaries_18m() -> Vec<Boundary> {
        let sw = Point2D { x: 0.0, y: 0.0 };
        let se = Point2D { x: 18000.0, y: 0.0 };
        let ne = Point2D {
            x: 18000.0,
            y: 18000.0,
        };
        let nw = Point2D { x: 0.0, y: 18000.0 };
        vec![
            Boundary::new("①", BoundaryKind::RoadBoundary, vec![sw, se]),
            Boundary::new("②", BoundaryKind::NeighborBoundary, vec![se, ne]),
            Boundary::new("③", BoundaryKind::NeighborBoundary, vec![ne, nw]),
            Boundary::new("④", BoundaryKind::NeighborBoundary, vec![nw, sw]),
        ]
    }

    #[test]
    fn four_cardinals_resolve_to_edge_midpoints() {
        let bs = boundaries_18m();
        let s = resolve_garden_anchor(&bs, "south-garden").unwrap();
        assert!((s.x - 9000.0).abs() < 1e-6 && (s.y - 0.0).abs() < 1e-6);
        let n = resolve_garden_anchor(&bs, "north-garden").unwrap();
        assert!((n.x - 9000.0).abs() < 1e-6 && (n.y - 18000.0).abs() < 1e-6);
        let e = resolve_garden_anchor(&bs, "east-garden").unwrap();
        assert!((e.x - 18000.0).abs() < 1e-6 && (e.y - 9000.0).abs() < 1e-6);
        let w = resolve_garden_anchor(&bs, "west-garden").unwrap();
        assert!((w.x - 0.0).abs() < 1e-6 && (w.y - 9000.0).abs() < 1e-6);
    }

    #[test]
    fn unmatched_names_return_none() {
        let bs = boundaries_18m();
        assert!(resolve_garden_anchor(&bs, "south-park").is_none());
        assert!(resolve_garden_anchor(&bs, "central-garden").is_none());
        assert!(resolve_garden_anchor(&bs, "south").is_none());
        assert!(resolve_garden_anchor(&[], "south-garden").is_none());
    }
}

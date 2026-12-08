use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::building::Building;
use crate::units::{Point2D, polygon_area_sqm};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Site {
    pub id: Uuid,
    pub name: String,
    pub address: Option<String>,
    pub boundaries: Vec<Boundary>,
    pub ground_level: GroundLevel,
    /// 方位（意-003）— 真北からの角度 (度, 時計回り正)
    pub north_direction_deg: f64,
    pub buildings: Vec<Building>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Boundary {
    pub id: Uuid,
    pub kind: BoundaryKind,
    pub points: Vec<Point2D>,
    pub symbol: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum BoundaryKind {
    RoadBoundary,
    NeighborBoundary,
    RiverBoundary,
    WaterwayBoundary,
}

impl Boundary {
    pub fn new(symbol: impl Into<String>, kind: BoundaryKind, points: Vec<Point2D>) -> Self {
        Self {
            id: Uuid::now_v7(),
            kind,
            points,
            symbol: symbol.into(),
        }
    }

    pub fn length(&self) -> f64 {
        if self.points.len() < 2 {
            return 0.0;
        }
        self.points
            .windows(2)
            .map(|w| w[0].distance_to(&w[1]))
            .sum()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroundLevel {
    pub elevation: f64,
    pub average_elevation: Option<f64>,
    pub symbol: String,
}

impl Default for GroundLevel {
    fn default() -> Self {
        Self {
            elevation: 0.0,
            average_elevation: None,
            symbol: "GL".to_string(),
        }
    }
}

impl Site {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::now_v7(),
            name: name.into(),
            address: None,
            boundaries: Vec::new(),
            ground_level: GroundLevel::default(),
            north_direction_deg: 0.0,
            buildings: Vec::new(),
        }
    }

    pub fn site_area(&self) -> f64 {
        let points: Vec<Point2D> = self
            .boundaries
            .iter()
            .flat_map(|b| b.points.iter().copied())
            .collect();
        polygon_area_sqm(&points)
    }

    pub fn road_frontage(&self) -> f64 {
        self.boundaries
            .iter()
            .filter(|b| matches!(b.kind, BoundaryKind::RoadBoundary))
            .map(|b| b.length())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_site_area() {
        let mut site = Site::new("テスト敷地");
        site.boundaries = vec![
            Boundary::new(
                "①",
                BoundaryKind::RoadBoundary,
                vec![Point2D::new(0.0, 0.0), Point2D::new(20_000.0, 0.0)],
            ),
            Boundary::new(
                "②",
                BoundaryKind::NeighborBoundary,
                vec![
                    Point2D::new(20_000.0, 0.0),
                    Point2D::new(20_000.0, 15_000.0),
                ],
            ),
            Boundary::new(
                "③",
                BoundaryKind::NeighborBoundary,
                vec![
                    Point2D::new(20_000.0, 15_000.0),
                    Point2D::new(0.0, 15_000.0),
                ],
            ),
            Boundary::new(
                "④",
                BoundaryKind::NeighborBoundary,
                vec![Point2D::new(0.0, 15_000.0), Point2D::new(0.0, 0.0)],
            ),
        ];

        let area = site.site_area();
        assert!(area > 0.0);

        assert!((site.road_frontage() - 20_000.0).abs() < 1e-6);
    }
}

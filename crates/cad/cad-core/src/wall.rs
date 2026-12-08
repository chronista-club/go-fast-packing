use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::{Finish, WallMaterial};
use crate::units::Point2D;

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "wall")]
pub struct Wall {
    #[kdl(skip)]
    pub id: Uuid,
    #[kdl(property)]
    pub symbol: String,
    #[kdl(child)]
    pub start: Point2D,
    #[kdl(child)]
    pub end: Point2D,
    #[kdl(property)]
    pub thickness: f64,
    #[kdl(property)]
    pub height: Option<f64>,
    #[kdl(property)]
    pub kind: WallKind,
    #[kdl(skip)]
    pub material: WallMaterial,
    #[kdl(skip)]
    pub finish_interior: Option<Finish>,
    #[kdl(skip)]
    pub finish_exterior: Option<Finish>,
    #[kdl(property(rename = "fire-resistance-minutes"))]
    pub fire_resistance_minutes: Option<u32>,
    #[kdl(skip)]
    pub opening_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
pub enum WallKind {
    #[kdl(rename = "exterior")]
    Exterior,
    #[kdl(rename = "partition")]
    Partition,
    /// 界壁 (令第114条第1項)
    #[kdl(rename = "party-wall")]
    PartyWall,
    /// 防火上主要な間仕切壁 (令第114条第2項)
    #[kdl(rename = "fire-partition")]
    FirePartition,
    /// 隔壁 (令第114条第3項)
    #[kdl(rename = "separation-wall")]
    SeparationWall,
    #[kdl(rename = "load-bearing")]
    LoadBearing,
}

impl WallKind {
    pub fn is_exterior(&self) -> bool {
        matches!(self, Self::Exterior)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Exterior => "exterior",
            Self::Partition => "partition",
            Self::PartyWall => "party-wall",
            Self::FirePartition => "fire-partition",
            Self::SeparationWall => "separation-wall",
            Self::LoadBearing => "load-bearing",
        }
    }
}

impl std::fmt::Display for WallKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Wall {
    pub fn new(
        symbol: impl Into<String>,
        start: Point2D,
        end: Point2D,
        thickness: f64,
        kind: WallKind,
    ) -> Self {
        Self {
            id: Uuid::now_v7(),
            symbol: symbol.into(),
            start,
            end,
            thickness,
            height: None,
            kind,
            material: WallMaterial::LGS,
            finish_interior: None,
            finish_exterior: None,
            fire_resistance_minutes: None,
            opening_ids: Vec::new(),
        }
    }

    pub fn length(&self) -> f64 {
        self.start.distance_to(&self.end)
    }

    pub fn gross_area(&self, floor_height: f64) -> f64 {
        let h = self.height.unwrap_or(floor_height);
        self.length() * h / 1_000_000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wall_length_and_area() {
        let wall = Wall::new(
            "EW1",
            Point2D::new(0.0, 0.0),
            Point2D::new(6_000.0, 0.0),
            150.0,
            WallKind::Exterior,
        );
        assert!((wall.length() - 6_000.0).abs() < 1e-6);
        assert!((wall.gross_area(3_000.0) - 18.0).abs() < 1e-6);
        assert!(wall.kind.is_exterior());
    }
}

use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::area_zone::{AreaZone, AreaZoneKind};
use crate::ceiling::Ceiling;
use crate::column::Column;
use crate::fire_compartment::{FireCompartment, SmokeZone};
use crate::opening::Opening;
use crate::railing::Railing;
use crate::slab::Slab;
use crate::space::Space;
use crate::wall::Wall;

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "floor")]
pub struct Floor {
    #[kdl(skip)]
    pub id: Uuid,
    #[kdl(property)]
    pub name: String,
    #[kdl(skip)]
    pub symbol: String,
    #[kdl(property)]
    pub level: f64,
    #[kdl(property)]
    pub height: f64,
    #[kdl(property(rename = "ceiling-height"))]
    pub ceiling_height: f64,

    #[kdl(children)]
    pub walls: Vec<Wall>,
    #[kdl(skip)]
    pub columns: Vec<Column>,
    #[kdl(skip)]
    pub slabs: Vec<Slab>,
    #[kdl(skip)]
    pub ceilings: Vec<Ceiling>,
    #[kdl(children)]
    pub openings: Vec<Opening>,
    #[kdl(skip)]
    pub railings: Vec<Railing>,

    #[kdl(children)]
    pub spaces: Vec<Space>,
    #[kdl(skip)]
    pub area_zones: Vec<AreaZone>,
    #[kdl(skip)]
    pub fire_compartments: Vec<FireCompartment>,
    #[kdl(skip)]
    pub smoke_zones: Vec<SmokeZone>,
}

impl Floor {
    pub fn new(name: impl Into<String>, level: f64, height: f64) -> Self {
        let name = name.into();
        Self {
            id: Uuid::now_v7(),
            symbol: name.clone(),
            name,
            level,
            height,
            ceiling_height: (height - 300.0).max(2_100.0),
            walls: Vec::new(),
            columns: Vec::new(),
            slabs: Vec::new(),
            ceilings: Vec::new(),
            openings: Vec::new(),
            railings: Vec::new(),
            spaces: Vec::new(),
            area_zones: Vec::new(),
            fire_compartments: Vec::new(),
            smoke_zones: Vec::new(),
        }
    }

    pub fn total_space_area(&self) -> f64 {
        self.spaces.iter().map(|s| s.floor_area()).sum()
    }

    pub fn floor_area_from_zones(&self) -> f64 {
        self.area_zones
            .iter()
            .filter(|z| matches!(z.kind, AreaZoneKind::FloorArea))
            .map(|z| z.area())
            .sum()
    }

    pub fn floor_area_by_use(&self) -> std::collections::HashMap<String, f64> {
        let mut result = std::collections::HashMap::new();
        for space in &self.spaces {
            if matches!(space.use_type, crate::space::SpaceUseType::Void) {
                continue;
            }
            *result
                .entry(space.use_type.display_name().to_string())
                .or_insert(0.0) += space.floor_area();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::SpaceUseType;
    use crate::units::Point2D;

    #[test]
    fn test_floor_area_by_use() {
        let mut floor = Floor::new("1F", 0.0, 3_000.0);

        floor.spaces.push(Space::new(
            "LDK",
            vec![
                Point2D::new(0.0, 0.0),
                Point2D::new(10_000.0, 0.0),
                Point2D::new(10_000.0, 10_000.0),
                Point2D::new(0.0, 10_000.0),
            ],
            SpaceUseType::LivingRoom,
        ));

        floor.spaces.push(Space::new(
            "WC",
            vec![
                Point2D::new(10_000.0, 0.0),
                Point2D::new(12_000.0, 0.0),
                Point2D::new(12_000.0, 2_000.0),
                Point2D::new(10_000.0, 2_000.0),
            ],
            SpaceUseType::Toilet,
        ));

        let by_use = floor.floor_area_by_use();
        assert!((by_use["居間"] - 100.0).abs() < 1e-6);
        assert!((by_use["便所"] - 4.0).abs() < 1e-6);
    }
}

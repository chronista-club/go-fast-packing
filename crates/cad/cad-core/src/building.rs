use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::area_zone::{AreaZone, AreaZoneKind};
use crate::connector::Connector;
use crate::floor::Floor;
use crate::grid::GridSystem;
use crate::material::StructuralMaterial;

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "building")]
pub struct Building {
    #[kdl(skip)]
    pub id: Uuid,
    #[kdl(property)]
    pub name: String,
    #[kdl(skip)]
    pub grid: GridSystem,
    #[kdl(children)]
    pub floors: Vec<Floor>,
    #[kdl(skip)]
    pub building_area_zones: Vec<AreaZone>,
    #[kdl(skip)]
    pub connectors: Vec<Connector>,
    #[kdl(skip)]
    pub metadata: BuildingMetadata,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BuildingMetadata {
    pub primary_use: Option<String>,
    pub structure: Option<StructuralMaterial>,
    pub stories_above_ground: Option<u32>,
    pub stories_below_ground: Option<u32>,
    pub max_height: Option<f64>,
    pub max_eave_height: Option<f64>,
    pub application_date: Option<String>,
    pub primary_material: Option<String>,
}

impl Building {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::now_v7(),
            name: name.into(),
            grid: GridSystem::default(),
            floors: Vec::new(),
            building_area_zones: Vec::new(),
            connectors: Vec::new(),
            metadata: BuildingMetadata::default(),
        }
    }

    pub fn add_floor(&mut self, floor: Floor) {
        self.floors.push(floor);
        self.floors
            .sort_by(|a, b| a.level.partial_cmp(&b.level).unwrap());
    }

    pub fn stories_above_ground(&self) -> usize {
        self.floors.iter().filter(|f| f.level >= 0.0).count()
    }

    pub fn stories_below_ground(&self) -> usize {
        self.floors.iter().filter(|f| f.level < 0.0).count()
    }

    pub fn building_area(&self) -> f64 {
        self.building_area_zones
            .iter()
            .filter(|z| matches!(z.kind, AreaZoneKind::BuildingArea))
            .map(|z| z.area())
            .sum()
    }

    pub fn total_floor_area(&self) -> f64 {
        self.floors.iter().map(|f| f.floor_area_from_zones()).sum()
    }

    pub fn max_height(&self) -> f64 {
        self.floors
            .iter()
            .map(|f| f.level + f.height)
            .fold(0.0f64, f64::max)
    }

    pub fn find_floor(&self, name: &str) -> Option<&Floor> {
        self.floors.iter().find(|f| f.name == name)
    }

    pub fn find_connector(&self, a: &str, b: &str) -> Option<&Connector> {
        self.connectors.iter().find(|c| {
            let from = c.from().space_name.as_str();
            let to = c.to().space_name.as_str();
            (from == a && to == b) || (from == b && to == a)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connector::{ConnectorEndpoint, Ramp};

    #[test]
    fn building_holds_ramp_connector() {
        let mut b = Building::new("中庭スタジオ");
        b.add_floor(Floor::new("1F", 0.0, 3_000.0));
        b.add_floor(Floor::new("B1F", -4_000.0, 3_000.0));

        b.connectors.push(Connector::Ramp(Ramp::new(
            ConnectorEndpoint::space_on_floor("atelier", "1F"),
            ConnectorEndpoint::space_on_floor("studio-basement", "B1F"),
        )));

        let found = b
            .find_connector("studio-basement", "atelier")
            .expect("symmetric lookup");
        assert_eq!(found.from().space_name, "atelier");
        assert_eq!(found.to().space_name, "studio-basement");
        assert!(b.find_connector("atelier", "missing").is_none());
    }
}

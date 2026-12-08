use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::{Finish, InteriorFireResistance, SmokeExhaustKind};
use crate::units::{Point2D, polygon_area_sqm, polygon_perimeter};

#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[serde(transparent)]
#[kdl(name = "boundary")]
pub struct Boundary {
    #[kdl(children)]
    pub points: Vec<Point2D>,
}

impl From<Vec<Point2D>> for Boundary {
    fn from(points: Vec<Point2D>) -> Self {
        Self { points }
    }
}
impl From<Boundary> for Vec<Point2D> {
    fn from(b: Boundary) -> Self {
        b.points
    }
}
impl std::ops::Deref for Boundary {
    type Target = Vec<Point2D>;
    fn deref(&self) -> &Self::Target {
        &self.points
    }
}
impl std::ops::DerefMut for Boundary {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.points
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "space")]
pub struct Space {
    #[kdl(skip)]
    pub id: Uuid,
    #[kdl(property)]
    pub name: String,
    #[kdl(skip)]
    pub symbol: String,
    #[kdl(child)]
    pub boundary: Boundary,
    #[kdl(property(rename = "use-type"))]
    pub use_type: SpaceUseType,
    #[kdl(property(rename = "is-habitable"))]
    pub is_habitable: bool,
    #[kdl(property(rename = "ceiling-height"))]
    pub ceiling_height: Option<f64>,
    #[kdl(skip)]
    pub level_range: Option<(f64, f64)>,
    #[kdl(skip)]
    pub interior_fire_restriction: InteriorFireResistance,
    #[kdl(skip)]
    pub finishes: SpaceFinishes,
    #[kdl(skip)]
    pub smoke_exhaust: Option<SmokeExhaustKind>,
    #[kdl(skip)]
    pub evacuation_distance: Option<f64>,
    #[kdl(skip)]
    pub floor_substrate: Option<String>,
    #[kdl(skip)]
    pub wall_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
pub enum SpaceUseType {
    #[kdl(rename = "living-room")]
    LivingRoom,
    #[kdl(rename = "bedroom")]
    Bedroom,
    #[kdl(rename = "children-room")]
    ChildrenRoom,
    #[kdl(rename = "kitchen")]
    Kitchen,
    #[kdl(rename = "dining")]
    Dining,
    #[kdl(rename = "bathroom")]
    Bathroom,
    #[kdl(rename = "washroom")]
    Washroom,
    #[kdl(rename = "toilet")]
    Toilet,
    #[kdl(rename = "entrance")]
    Entrance,
    #[kdl(rename = "entrance-hall")]
    EntranceHall,
    #[kdl(rename = "hallway")]
    Hallway,
    #[kdl(rename = "stairway")]
    Stairway,
    #[kdl(rename = "storage")]
    Storage,
    #[kdl(rename = "closet")]
    Closet,
    #[kdl(rename = "storage-room")]
    StorageRoom,
    #[kdl(rename = "earthen-floor")]
    EarthenFloor,
    #[kdl(rename = "office")]
    Office,
    #[kdl(rename = "meeting-room")]
    MeetingRoom,
    #[kdl(rename = "sales-floor")]
    SalesFloor,
    #[kdl(rename = "backyard")]
    Backyard,
    #[kdl(rename = "warehouse")]
    Warehouse,
    #[kdl(rename = "machine-room")]
    MachineRoom,
    #[kdl(rename = "parking-space")]
    ParkingSpace,
    #[kdl(rename = "pipe-space")]
    PipeSpace,
    #[kdl(rename = "electrical-shaft")]
    ElectricalShaft,
    #[kdl(rename = "duct-space")]
    DuctSpace,
    #[kdl(rename = "elevator-shaft")]
    ElevatorShaft,
    /// 中庭・吹抜など床を持たない空隙。boundary は配置上確保する領域。
    #[kdl(rename = "void")]
    Void,
    #[kdl(rename = "unknown")]
    #[default]
    Unknown,
}

impl SpaceUseType {
    pub fn requires_daylight(&self) -> bool {
        matches!(
            self,
            Self::LivingRoom
                | Self::Bedroom
                | Self::ChildrenRoom
                | Self::Dining
                | Self::Office
                | Self::MeetingRoom
                | Self::SalesFloor
        )
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::LivingRoom => "居間",
            Self::Bedroom => "寝室",
            Self::ChildrenRoom => "子供室",
            Self::Kitchen => "台所",
            Self::Dining => "食堂",
            Self::Bathroom => "浴室",
            Self::Washroom => "洗面",
            Self::Toilet => "便所",
            Self::Entrance => "玄関",
            Self::EntranceHall => "ホール",
            Self::Hallway => "廊下",
            Self::Stairway => "階段",
            Self::Storage => "収納",
            Self::Closet => "押入",
            Self::StorageRoom => "納戸",
            Self::EarthenFloor => "土間",
            Self::Office => "事務室",
            Self::MeetingRoom => "会議室",
            Self::SalesFloor => "売場",
            Self::Backyard => "バックヤード",
            Self::Warehouse => "倉庫",
            Self::MachineRoom => "機械室",
            Self::ParkingSpace => "駐車場",
            Self::PipeSpace => "PS",
            Self::ElectricalShaft => "EPS",
            Self::DuctSpace => "DS",
            Self::ElevatorShaft => "EV",
            Self::Void => "空隙",
            Self::Unknown => "その他",
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LivingRoom => "living-room",
            Self::Bedroom => "bedroom",
            Self::ChildrenRoom => "children-room",
            Self::Kitchen => "kitchen",
            Self::Dining => "dining",
            Self::Bathroom => "bathroom",
            Self::Washroom => "washroom",
            Self::Toilet => "toilet",
            Self::Entrance => "entrance",
            Self::EntranceHall => "entrance-hall",
            Self::Hallway => "hallway",
            Self::Stairway => "stairway",
            Self::Storage => "storage",
            Self::Closet => "closet",
            Self::StorageRoom => "storage-room",
            Self::EarthenFloor => "earthen-floor",
            Self::Office => "office",
            Self::MeetingRoom => "meeting-room",
            Self::SalesFloor => "sales-floor",
            Self::Backyard => "backyard",
            Self::Warehouse => "warehouse",
            Self::MachineRoom => "machine-room",
            Self::ParkingSpace => "parking-space",
            Self::PipeSpace => "pipe-space",
            Self::ElectricalShaft => "electrical-shaft",
            Self::DuctSpace => "duct-space",
            Self::ElevatorShaft => "elevator-shaft",
            Self::Void => "void",
            Self::Unknown => "unknown",
        }
    }
}

impl std::fmt::Display for SpaceUseType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpaceFinishes {
    pub floor: Option<Finish>,
    pub wall: Option<Finish>,
    pub ceiling: Option<Finish>,
}

impl Space {
    pub fn new(name: impl Into<String>, boundary: Vec<Point2D>, use_type: SpaceUseType) -> Self {
        let name = name.into();
        let is_habitable = use_type.requires_daylight();
        Self {
            id: Uuid::now_v7(),
            name,
            symbol: String::new(),
            boundary: boundary.into(),
            use_type,
            is_habitable,
            ceiling_height: None,
            level_range: None,
            interior_fire_restriction: InteriorFireResistance::None,
            finishes: SpaceFinishes::default(),
            smoke_exhaust: None,
            evacuation_distance: None,
            floor_substrate: None,
            wall_ids: Vec::new(),
        }
    }

    pub fn area(&self) -> f64 {
        polygon_area_sqm(&self.boundary.points)
    }

    /// 空間から算出する床面積 (sqm)。空隙は床を持たない。
    /// 法定の求積・不算入区分は Floor の AreaZone が別に保持する。
    pub fn floor_area(&self) -> f64 {
        if matches!(self.use_type, SpaceUseType::Void) {
            0.0
        } else {
            self.area()
        }
    }

    pub fn perimeter(&self) -> f64 {
        polygon_perimeter(&self.boundary.points)
    }

    pub fn required_daylight_area(&self) -> Option<f64> {
        if !self.is_habitable {
            return None;
        }
        let ratio = match self.use_type {
            SpaceUseType::LivingRoom
            | SpaceUseType::Bedroom
            | SpaceUseType::ChildrenRoom
            | SpaceUseType::Dining => 1.0 / 7.0,
            SpaceUseType::Office | SpaceUseType::MeetingRoom => 1.0 / 10.0,
            _ => 1.0 / 10.0,
        };
        Some(self.area() * ratio)
    }

    pub fn required_ventilation_area(&self) -> Option<f64> {
        if !self.is_habitable {
            return None;
        }
        Some(self.area() / 20.0)
    }

    /// 必要排煙面積 (sqm)
    ///
    /// 令第126条の2により、居室の床面積の 1/50 以上が必要。
    pub fn required_smoke_exhaust_area(&self) -> Option<f64> {
        if !self.is_habitable {
            return None;
        }
        Some(self.area() / 50.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_space_area_and_requirements() {
        let boundary = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(10_000.0, 0.0),
            Point2D::new(10_000.0, 10_000.0),
            Point2D::new(0.0, 10_000.0),
        ];
        let space = Space::new("主寝室", boundary, SpaceUseType::Bedroom);

        assert!((space.area() - 100.0).abs() < 1e-6);
        assert!(space.is_habitable);

        assert!((space.required_daylight_area().unwrap() - 100.0 / 7.0).abs() < 1e-6);
        assert!((space.required_ventilation_area().unwrap() - 5.0).abs() < 1e-6);
        assert!((space.required_smoke_exhaust_area().unwrap() - 2.0).abs() < 1e-6);
    }

    #[test]
    fn test_non_habitable_no_requirements() {
        let boundary = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(2_000.0, 0.0),
            Point2D::new(2_000.0, 2_000.0),
            Point2D::new(0.0, 2_000.0),
        ];
        let space = Space::new("WC", boundary, SpaceUseType::Toilet);
        assert!(!space.is_habitable);
        assert!(space.required_daylight_area().is_none());
    }

    #[test]
    fn test_display_name() {
        assert_eq!(SpaceUseType::Bedroom.display_name(), "寝室");
        assert_eq!(SpaceUseType::Kitchen.display_name(), "台所");
        assert_eq!(SpaceUseType::Unknown.display_name(), "その他");
    }

    #[test]
    fn test_space_new_defaults_level_range_none() {
        let space = Space::new("LDK", vec![], SpaceUseType::LivingRoom);
        assert_eq!(space.level_range, None);

        let mut json: serde_json::Value = serde_json::to_value(&space).unwrap();
        json.as_object_mut().unwrap().remove("level_range");
        let restored: Space = serde_json::from_value(json).unwrap();
        assert_eq!(restored.level_range, None);
    }
}

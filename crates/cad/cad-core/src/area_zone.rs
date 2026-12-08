use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::units::{Point2D, polygon_area_sqm};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AreaZone {
    pub id: Uuid,
    pub symbol: String,
    pub kind: AreaZoneKind,
    pub boundary: Vec<Point2D>,
    pub volume_ratio_target: VolumeRatioTarget,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum AreaZoneKind {
    BuildingArea,
    FloorArea,
    SiteArea,
    /// 防火区画面積（令第112条）
    FireCompartmentArea,
    /// 防煙区画面積（令第126条の2）
    SmokeCompartmentArea,
}

/// 容積率算定における取扱い（令第2条第1項第4号）
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum VolumeRatioTarget {
    Included,
    Housing,
    ElderlyHome,
    Basement,
    Elevator,
    CommonHousing,
    MechanicalParking,
    ParkingGarage,
    StorageWarehouse,
    BatteryStorage,
    PrivatePowerGeneration,
    WaterTank,
    DeliveryBox,
    /// ヲ: その他不算入部分
    NotIncluded,
}

impl VolumeRatioTarget {
    /// 算入しない場合の限度（1/N）
    ///
    /// 令第2条第3項に基づく制限。None の場合は限度なし。
    pub fn exclusion_ratio(&self) -> Option<f64> {
        match self {
            Self::Housing => Some(1.0 / 3.0),
            Self::ElderlyHome => Some(1.0 / 3.0),
            Self::ParkingGarage => Some(1.0 / 5.0),
            Self::Basement | Self::Elevator | Self::CommonHousing => None,
            Self::MechanicalParking => Some(1.0 / 50.0),
            Self::StorageWarehouse => Some(1.0 / 50.0),
            Self::BatteryStorage
            | Self::PrivatePowerGeneration
            | Self::WaterTank
            | Self::DeliveryBox => Some(1.0 / 100.0),
            Self::Included | Self::NotIncluded => None,
        }
    }
}

impl AreaZone {
    pub fn new(symbol: impl Into<String>, kind: AreaZoneKind, boundary: Vec<Point2D>) -> Self {
        Self {
            id: Uuid::now_v7(),
            symbol: symbol.into(),
            kind,
            boundary,
            volume_ratio_target: VolumeRatioTarget::Included,
            note: None,
        }
    }

    pub fn area(&self) -> f64 {
        polygon_area_sqm(&self.boundary)
    }

    pub fn formula(&self) -> String {
        if self.boundary.len() == 4 {
            let w = self.boundary[0].distance_to(&self.boundary[1]);
            let h = self.boundary[1].distance_to(&self.boundary[2]);
            format!(
                "{:.3} × {:.3} = {:.3} ㎡",
                w / 1000.0,
                h / 1000.0,
                self.area()
            )
        } else {
            format!("{:.3} ㎡", self.area())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_area_zone_formula() {
        let boundary = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(5_000.0, 0.0),
            Point2D::new(5_000.0, 4_000.0),
            Point2D::new(0.0, 4_000.0),
        ];
        let zone = AreaZone::new("①", AreaZoneKind::FloorArea, boundary);
        assert!((zone.area() - 20.0).abs() < 1e-6);
        assert!(zone.formula().contains("5.000 × 4.000 = 20.000"));
    }

    #[test]
    fn test_volume_ratio_exclusion() {
        assert!(VolumeRatioTarget::Housing.exclusion_ratio().unwrap() - 1.0 / 3.0 < 1e-9);
        assert_eq!(VolumeRatioTarget::Elevator.exclusion_ratio(), None);
    }
}

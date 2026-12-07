//! 求積領域 (意-013: 建築面積求積, 意-014: 床面積求積)

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::units::{Point2D, polygon_area_sqm};

/// 求積領域
///
/// BIMから求積図を出力する際に使う「色分けされた領域」。
/// 三斜求積図に代わる、BIM時代の求積方式。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AreaZone {
    pub id: Uuid,
    /// 符号（"①", "②", "a", "b" 等）
    pub symbol: String,
    /// 求積領域の種別
    pub kind: AreaZoneKind,
    /// 領域の輪郭（閉じたポリゴン） (mm)
    pub boundary: Vec<Point2D>,
    /// 容積率対象内外の別
    pub volume_ratio_target: VolumeRatioTarget,
    /// 備考（例: "算式: 2.5 × 4.0 = 10.0"）
    pub note: Option<String>,
}

/// 求積領域の種別
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum AreaZoneKind {
    /// 建築面積 (意-013)
    BuildingArea,
    /// 床面積 (意-014)
    FloorArea,
    /// 敷地面積
    SiteArea,
    /// 防火区画面積（令第112条）
    FireCompartmentArea,
    /// 防煙区画面積（令第126条の2）
    SmokeCompartmentArea,
}

/// 容積率算定における取扱い（令第2条第1項第4号）
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum VolumeRatioTarget {
    /// イ: 建物全体
    Included,
    /// ワ: 住宅の部分
    Housing,
    /// カ: 老人ホーム等
    ElderlyHome,
    /// ロ: 地階の住宅又は老人ホーム等
    Basement,
    /// ハ: エレベーター昇降路
    Elevator,
    /// ニ: 共同住宅等の共用廊下等
    CommonHousing,
    /// ホ: 認定機械式駐車場
    MechanicalParking,
    /// ヘ: 自動車車庫等
    ParkingGarage,
    /// ト: 備蓄倉庫
    StorageWarehouse,
    /// チ: 蓄電池の設置
    BatteryStorage,
    /// リ: 自家発電設備
    PrivatePowerGeneration,
    /// ヌ: 貯水槽
    WaterTank,
    /// ル: 宅配ボックス
    DeliveryBox,
    /// ヲ: その他不算入部分
    NotIncluded,
}

impl VolumeRatioTarget {
    /// 容積率の対象に算入するかどうか
    pub fn is_included_in_volume_ratio(&self) -> bool {
        matches!(self, Self::Included)
    }

    /// 算入しない場合の限度（1/N）
    ///
    /// 令第2条第3項に基づく制限。None の場合は限度なし。
    pub fn exclusion_ratio(&self) -> Option<f64> {
        match self {
            Self::Housing => Some(1.0 / 3.0),
            Self::ElderlyHome => Some(1.0 / 3.0),
            Self::ParkingGarage => Some(1.0 / 5.0),
            Self::Basement | Self::Elevator | Self::CommonHousing => None, // 限度なし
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

    /// 領域の面積 (sqm)
    pub fn area(&self) -> f64 {
        polygon_area_sqm(&self.boundary)
    }

    /// 算式の文字列表現（矩形の場合は "幅 × 奥行" のみ）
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
        // 5m × 4m の求積領域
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

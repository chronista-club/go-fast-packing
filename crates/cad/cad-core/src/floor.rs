//! 階 (意-005: 各階基準線)
//!
//! 建物の各階を表現。壁・柱・スラブ・開口部・空間などのエレメントを集約する。

use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::area_zone::{AreaZone, AreaZoneKind, VolumeRatioTarget};
use crate::ceiling::Ceiling;
use crate::column::Column;
use crate::fire_compartment::{FireCompartment, SmokeZone};
use crate::opening::Opening;
use crate::railing::Railing;
use crate::slab::Slab;
use crate::space::Space;
use crate::wall::Wall;

/// 階
///
/// IFC の `IfcBuildingStorey` に相当。
///
/// KDL 表現: `floor name="1F" level=0 height=5500 ceiling-height=3500 { wall...; space... }`
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "floor")]
pub struct Floor {
    #[kdl(skip)]
    pub id: Uuid,
    /// 階名（"1F", "2F", "B1F" 等）
    #[kdl(property)]
    pub name: String,
    /// 符号（"FL1" 等、意-005）
    #[kdl(skip)]
    pub symbol: String,
    /// FL レベル (mm, GL基準) — 各階基準線の高さ
    #[kdl(property)]
    pub level: f64,
    /// 階高 (mm) — 下の階のFLからこの階のFLまで
    #[kdl(property)]
    pub height: f64,
    /// 天井高 (mm) — FL から天井下端まで
    #[kdl(property(rename = "ceiling-height"))]
    pub ceiling_height: f64,

    // 構造・建築要素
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

    // 空間・区画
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
            ceiling_height: (height - 300.0).max(2_100.0), // 梁下スペースを確保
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

    /// 床面積の合計 (sqm) — 空間からの算出
    pub fn total_space_area(&self) -> f64 {
        self.spaces.iter().map(|s| s.floor_area()).sum()
    }

    /// 床面積求積からの面積合計 (sqm) — 求積図準拠
    pub fn floor_area_from_zones(&self) -> f64 {
        self.area_zones
            .iter()
            .filter(|z| matches!(z.kind, AreaZoneKind::FloorArea))
            .map(|z| z.area())
            .sum()
    }

    /// 容積率算定用の床面積 (sqm) — 不算入部分を除外
    pub fn taxable_floor_area(&self) -> f64 {
        self.area_zones
            .iter()
            .filter(|z| {
                matches!(z.kind, AreaZoneKind::FloorArea)
                    && matches!(z.volume_ratio_target, VolumeRatioTarget::Included)
            })
            .map(|z| z.area())
            .sum()
    }

    /// 用途別床面積の集計 (sqm)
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

    /// 壁の総延長 (mm) — 外壁・内壁別に集計
    pub fn wall_length_by_kind(&self) -> std::collections::HashMap<String, f64> {
        let mut result = std::collections::HashMap::new();
        for wall in &self.walls {
            let key = format!("{:?}", wall.kind);
            *result.entry(key).or_insert(0.0) += wall.length();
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

        // 10m × 10m のLDK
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

        // 2m × 2m のWC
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

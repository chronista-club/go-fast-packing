//! 建物
//!
//! 複数の階と通り芯システムを保持する。

use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::area_zone::{AreaZone, AreaZoneKind};
use crate::connector::Connector;
use crate::floor::Floor;
use crate::grid::GridSystem;
use crate::material::StructuralMaterial;

/// 建物
///
/// KDL 表現: `building name="..." { metadata ...; floor ... }`
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "building")]
pub struct Building {
    #[kdl(skip)]
    pub id: Uuid,
    /// 建物名
    #[kdl(property)]
    pub name: String,
    /// 通り芯システム（意-004）— Phase 2
    #[kdl(skip)]
    pub grid: GridSystem,
    /// 各階（下から順）
    #[kdl(children)]
    pub floors: Vec<Floor>,
    /// 建築面積求積領域（建物全体、意-013）— Phase 2
    #[kdl(skip)]
    pub building_area_zones: Vec<AreaZone>,
    /// 動線接続 (A3 ramp connector backlog)。Phase 1 は KDL 出力対象外。
    #[kdl(skip)]
    pub connectors: Vec<Connector>,
    /// メタデータ — Phase 1.5 で直接 derive 化は見送り、primary-use だけプロパティ化
    #[kdl(skip)]
    pub metadata: BuildingMetadata,
}

/// 建物のメタデータ（確認申請書に記載される情報）
///
/// Phase 1 の KDL 対応は primary-use, structure.kind, structure.grade のみ
/// (StructuralMaterial の data enum は Phase 2 で `structure { ... }` child として表現予定)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BuildingMetadata {
    /// 建物の主要用途（例: "専用住宅", "事務所", "物品販売業を営む店舗"）
    pub primary_use: Option<String>,
    /// 構造種別
    pub structure: Option<StructuralMaterial>,
    /// 階数（地上）
    pub stories_above_ground: Option<u32>,
    /// 階数（地下）
    pub stories_below_ground: Option<u32>,
    /// 最高の高さ (mm)
    pub max_height: Option<f64>,
    /// 最高の軒の高さ (mm)
    pub max_eave_height: Option<f64>,
    /// 確認申請年月日
    pub application_date: Option<String>,
    /// 素材戦略の基本素材 (A8、design-spec materials.primary 由来。
    /// 例: "cedar-formwork-concrete")。個別仕上げは Space.finishes / Wall.finish_* に持つ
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

    /// 階を追加
    pub fn add_floor(&mut self, floor: Floor) {
        self.floors.push(floor);
        // 階の順序を level 順にソート
        self.floors
            .sort_by(|a, b| a.level.partial_cmp(&b.level).unwrap());
    }

    /// 階数（地上）
    pub fn stories_above_ground(&self) -> usize {
        self.floors.iter().filter(|f| f.level >= 0.0).count()
    }

    /// 階数（地下）
    pub fn stories_below_ground(&self) -> usize {
        self.floors.iter().filter(|f| f.level < 0.0).count()
    }

    /// 建築面積 (sqm)
    ///
    /// 建築面積求積領域の合計。外壁の中心線で囲まれた水平投影面積。
    pub fn building_area(&self) -> f64 {
        self.building_area_zones
            .iter()
            .filter(|z| matches!(z.kind, AreaZoneKind::BuildingArea))
            .map(|z| z.area())
            .sum()
    }

    /// 延べ面積 (sqm) — 各階の床面積求積の合計
    pub fn total_floor_area(&self) -> f64 {
        self.floors.iter().map(|f| f.floor_area_from_zones()).sum()
    }

    /// 容積率算定用の延べ面積 (sqm) — 不算入部分を除外
    pub fn taxable_total_floor_area(&self) -> f64 {
        self.floors.iter().map(|f| f.taxable_floor_area()).sum()
    }

    /// 建物の高さ (mm) — 各階のFL + 階高の最大
    pub fn max_height(&self) -> f64 {
        self.floors
            .iter()
            .map(|f| f.level + f.height)
            .fold(0.0f64, f64::max)
    }

    /// 階名で検索
    pub fn find_floor(&self, name: &str) -> Option<&Floor> {
        self.floors.iter().find(|f| f.name == name)
    }

    /// 階名で検索（可変）
    pub fn find_floor_mut(&mut self, name: &str) -> Option<&mut Floor> {
        self.floors.iter_mut().find(|f| f.name == name)
    }

    /// 指定 Space 名のペアを繋ぐ Connector を検索 (順序非依存)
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

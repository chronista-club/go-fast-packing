//! 空間/部屋 (意-012: 各室の用途)

use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::{Finish, InteriorFireResistance, SmokeExhaustKind};
use crate::units::{Point2D, polygon_area_sqm, polygon_perimeter};

/// 空間の境界 (ポリゴン ラッパー、KDL 子ノード用)
///
/// serde (JSON) 側は `#[serde(transparent)]` で Vec<Point2D> と同等にシリアライズ
/// (既存 JSON 互換性維持)。
/// KDL 側は `boundary { point x=.. y=.. }` 形式で構造化される。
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
/// 既存コードの `boundary.iter()`/`len()` 等が透過的に動くよう Deref を提供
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

/// 空間（部屋）
///
/// IFC の `IfcSpace` に相当。物理的な壁で囲まれていなくても領域として定義可能。
///
/// KDL 表現: `space name="..." use-type="sales-floor" is-habitable=#true { boundary { point ... } }`
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "space")]
pub struct Space {
    #[kdl(skip)]
    pub id: Uuid,
    /// 室名（"LDK", "キッチン", "WC" 等）
    #[kdl(property)]
    pub name: String,
    /// 符号（"RM1" 等）
    #[kdl(skip)]
    pub symbol: String,
    /// 輪郭（閉じたポリゴン） (mm) — KDL では boundary 子ノードに包んで表現
    #[kdl(child)]
    pub boundary: Boundary,
    /// 用途種別
    #[kdl(property(rename = "use-type"))]
    pub use_type: SpaceUseType,
    /// 居室／非居室の別
    #[kdl(property(rename = "is-habitable"))]
    pub is_habitable: bool,
    /// 天井高 (mm) — None の場合は階の天井高に従う
    #[kdl(property(rename = "ceiling-height"))]
    pub ceiling_height: Option<f64>,
    /// 床レベルレンジ (mm, GL 基準 — Floor.level と同系) (A4)。
    /// 単一 Floor 内の段差レンジ（LDK 0mm..600mm 等）。正規化済み (min, max)。
    /// None = Floor.level の単一値に従う。
    #[kdl(skip)]
    pub level_range: Option<(f64, f64)>,
    /// 内装制限区分
    #[kdl(skip)]
    pub interior_fire_restriction: InteriorFireResistance,
    /// 仕上げ
    #[kdl(skip)]
    pub finishes: SpaceFinishes,
    /// 排煙設備の種別
    #[kdl(skip)]
    pub smoke_exhaust: Option<SmokeExhaustKind>,
    /// 歩行距離 (m) — 避難安全検証用
    #[kdl(skip)]
    pub evacuation_distance: Option<f64>,
    /// 床下地
    #[kdl(skip)]
    pub floor_substrate: Option<String>,
    /// この空間を囲む壁の ID
    #[kdl(skip)]
    pub wall_ids: Vec<Uuid>,
}

/// 空間の用途種別
///
/// 室名表示と内装制限・採光要件の判定に使用。
///
/// KDL 表現: すべてスカラ値 (`"living-room"`, `"sales-floor"`, `"unknown"` 等)。
/// 未分類 / LLM が当てられないケースは `Unknown` (Space.name に原ラベル保持)。
#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
pub enum SpaceUseType {
    // 住宅系
    /// 居間・リビング
    #[kdl(rename = "living-room")]
    LivingRoom,
    /// 寝室
    #[kdl(rename = "bedroom")]
    Bedroom,
    /// 子供室
    #[kdl(rename = "children-room")]
    ChildrenRoom,
    /// 台所・キッチン
    #[kdl(rename = "kitchen")]
    Kitchen,
    /// 食堂・ダイニング
    #[kdl(rename = "dining")]
    Dining,
    /// 浴室
    #[kdl(rename = "bathroom")]
    Bathroom,
    /// 脱衣室・洗面
    #[kdl(rename = "washroom")]
    Washroom,
    /// 便所・WC
    #[kdl(rename = "toilet")]
    Toilet,
    /// 玄関
    #[kdl(rename = "entrance")]
    Entrance,
    /// 玄関ホール
    #[kdl(rename = "entrance-hall")]
    EntranceHall,
    /// 廊下
    #[kdl(rename = "hallway")]
    Hallway,
    /// 階段
    #[kdl(rename = "stairway")]
    Stairway,
    /// 収納
    #[kdl(rename = "storage")]
    Storage,
    /// 押入
    #[kdl(rename = "closet")]
    Closet,
    /// 納戸
    #[kdl(rename = "storage-room")]
    StorageRoom,
    /// 土間
    #[kdl(rename = "earthen-floor")]
    EarthenFloor,
    // 非住宅系
    /// 事務室
    #[kdl(rename = "office")]
    Office,
    /// 会議室
    #[kdl(rename = "meeting-room")]
    MeetingRoom,
    /// 売場・店舗
    #[kdl(rename = "sales-floor")]
    SalesFloor,
    /// バックヤード
    #[kdl(rename = "backyard")]
    Backyard,
    /// 倉庫
    #[kdl(rename = "warehouse")]
    Warehouse,
    /// 機械室
    #[kdl(rename = "machine-room")]
    MachineRoom,
    /// 駐車場
    #[kdl(rename = "parking-space")]
    ParkingSpace,
    // 配管系
    /// パイプスペース
    #[kdl(rename = "pipe-space")]
    PipeSpace,
    /// 電気配管
    #[kdl(rename = "electrical-shaft")]
    ElectricalShaft,
    /// ダクトスペース
    #[kdl(rename = "duct-space")]
    DuctSpace,
    /// EV昇降路
    #[kdl(rename = "elevator-shaft")]
    ElevatorShaft,
    /// 中庭・吹抜など床を持たない空隙。boundary は配置上確保する領域。
    #[kdl(rename = "void")]
    Void,
    /// 未分類 / LLM が当てられなかった場合 (Space.name に原ラベル保持)
    #[kdl(rename = "unknown")]
    #[default]
    Unknown,
}

impl SpaceUseType {
    /// 採光・換気が必要な居室かどうか（法第28条）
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

    /// 内装制限対象になる用途か（キッチン等の火気使用室）
    pub fn is_fire_use_room(&self) -> bool {
        matches!(self, Self::Kitchen | Self::MachineRoom)
    }

    /// 表示用の日本語室名 (未分類は "その他" を返す — Space.name に原ラベル保持)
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

    /// 外部 API 向けの安定文字列表現 (KDL rename と一致)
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

/// 空間の仕上げ（床・壁・天井）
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

    /// 輪郭の面積 (sqm) — 空隙も含む。床集計には [`Self::floor_area`] を使う。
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

    /// 周長 (mm)
    pub fn perimeter(&self) -> f64 {
        polygon_perimeter(&self.boundary.points)
    }

    /// 必要採光面積 (sqm) — 居室のみ
    ///
    /// 法第28条・令第19条により、居室の床面積に応じた採光が必要。
    /// 用途に応じた必要率を返す（住宅の居室は 1/7）。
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

    /// 必要換気面積 (sqm) — 居室のみ
    ///
    /// 法第28条第2項により、居室の床面積の 1/20 以上が必要。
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
        // 10m × 10m = 100 sqm の寝室
        let boundary = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(10_000.0, 0.0),
            Point2D::new(10_000.0, 10_000.0),
            Point2D::new(0.0, 10_000.0),
        ];
        let space = Space::new("主寝室", boundary, SpaceUseType::Bedroom);

        assert!((space.area() - 100.0).abs() < 1e-6);
        assert!(space.is_habitable);

        // 必要採光: 100 / 7 ≈ 14.29 sqm
        assert!((space.required_daylight_area().unwrap() - 100.0 / 7.0).abs() < 1e-6);
        // 必要換気: 100 / 20 = 5 sqm
        assert!((space.required_ventilation_area().unwrap() - 5.0).abs() < 1e-6);
        // 必要排煙: 100 / 50 = 2 sqm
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
        // Unknown 時は "その他" を返す (原ラベルは Space.name に保持する設計)
        assert_eq!(SpaceUseType::Unknown.display_name(), "その他");
    }

    #[test]
    fn test_space_new_defaults_level_range_none() {
        // A4 (P4.1): level_range は明示設定しない限り None (Floor.level の単一値に従う)
        let space = Space::new("LDK", vec![], SpaceUseType::LivingRoom);
        assert_eq!(space.level_range, None);

        // serde 後方互換: level_range 無しの旧 JSON からも deserialize できる
        let mut json: serde_json::Value = serde_json::to_value(&space).unwrap();
        json.as_object_mut().unwrap().remove("level_range");
        let restored: Space = serde_json::from_value(json).unwrap();
        assert_eq!(restored.level_range, None);
    }
}
